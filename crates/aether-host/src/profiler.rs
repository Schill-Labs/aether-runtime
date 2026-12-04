//! Host profiler facade & hierarchical JSON frame snapshot builder for `/api/profiler/frame`.

use aether_core::profiler as core_prof;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub const DEFAULT_MAX_DEPTH: usize = 32;
pub const MAX_ALLOWED_DEPTH: usize = 64;

/// RAII scope guard bridging `aether_core::profiler`, `tracy-client`, and `puffin`.
pub struct ScopeGuard {
    _core: core_prof::ScopeGuard,
    #[cfg(feature = "profile-tracy")]
    _tracy: Option<tracy_client::Span>,
    #[cfg(feature = "profile-puffin")]
    _puffin: Option<puffin::ProfilerScope>,
}

#[cfg(feature = "profile-puffin")]
fn puffin_scope_id(name: &'static str) -> puffin::ScopeId {
    use std::sync::{Mutex, OnceLock};
    static IDS: OnceLock<Mutex<HashMap<&'static str, puffin::ScopeId>>> = OnceLock::new();
    let map = IDS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        if let Some(&id) = guard.get(name) {
            return id;
        }
        let id = puffin::ThreadProfiler::call(|tp| {
            tp.register_named_scope(name, "aether_host", file!(), line!())
        });
        guard.insert(name, id);
        return id;
    }
    puffin::ThreadProfiler::call(|tp| tp.register_named_scope(name, "aether_host", file!(), line!()))
}

/// Initialize profiler subsystems (including `puffin::set_scopes_on(true)` when enabled).
pub fn init() {
    core_prof::init();
}

/// Begin capturing a host frame (pairs with [`end_host_frame`]).
pub fn begin_host_frame() {
    core_prof::begin_host_frame();
}

/// End capturing a host frame, sanitizing `cpu_ms` and `gpu_ms` and advancing `frame_index`.
pub fn end_host_frame(cpu_ms: f64, gpu_ms: f64) {
    let cpu = sanitize_ms(cpu_ms);
    let gpu = sanitize_ms(gpu_ms);
    let _ = core_prof::end_host_frame(Some(cpu), Some(gpu));
}

/// Open a named profiling scope across core ring buffer and enabled external profilers.
pub fn scope(name: &'static str, category: &'static str) -> ScopeGuard {
    let core_guard = core_prof::enter_scope(name, category);
    #[cfg(feature = "profile-tracy")]
    let tracy_span = tracy_client::Client::running()
        .map(|c| c.span_alloc(Some(name), category, file!(), line!(), 0));
    #[cfg(feature = "profile-puffin")]
    let puffin_span = if puffin::are_scopes_on() {
        Some(puffin::ProfilerScope::new(puffin_scope_id(name), category))
    } else {
        None
    };
    ScopeGuard {
        _core: core_guard,
        #[cfg(feature = "profile-tracy")]
        _tracy: tracy_span,
        #[cfg(feature = "profile-puffin")]
        _puffin: puffin_span,
    }
}

#[inline]
fn sanitize_ms(v: f64) -> f64 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        0.0
    }
}

#[derive(Clone, Debug)]
struct TreeNode {
    name: String,
    category: String,
    start_ms: f64,
    total_ms: f64,
    self_ms: f64,
    depth: usize,
    thread_name: String,
    children: Vec<usize>,
}

/// Build the hierarchical JSON snapshot returned by `GET /api/profiler/frame`.
pub fn frame_snapshot_json(requested_frame: Option<u64>, max_depth: usize) -> Value {
    let depth_limit = max_depth.min(MAX_ALLOWED_DEPTH);
    let record = core_prof::snapshot_frame(requested_frame);

    let cpu_ms = sanitize_ms(record.cpu_ms);
    let gpu_ms = sanitize_ms(record.gpu_ms);

    let min_start_ns = record
        .spans
        .iter()
        .map(|s| s.start_ns)
        .min()
        .unwrap_or(0);

    // Build flat node list + parent->children links
    let mut nodes: Vec<TreeNode> = Vec::with_capacity(record.spans.len() + 1);
    let mut seq_to_idx: HashMap<u64, usize> = HashMap::with_capacity(record.spans.len());

    // Index 0 is synthetic frame root
    nodes.push(TreeNode {
        name: "frame".to_string(),
        category: "frame".to_string(),
        start_ms: 0.0,
        total_ms: cpu_ms,
        self_ms: cpu_ms,
        depth: 0,
        thread_name: "main".to_string(),
        children: Vec::new(),
    });

    for span in &record.spans {
        let start_ms = sanitize_ms(span.start_ns.saturating_sub(min_start_ns) as f64 / 1_000_000.0);
        let total_ms = sanitize_ms(span.duration_ns as f64 / 1_000_000.0);
        let idx = nodes.len();
        seq_to_idx.insert(span.seq_id, idx);
        nodes.push(TreeNode {
            name: span.name.clone(),
            category: span.category.to_string(),
            start_ms,
            total_ms,
            self_ms: total_ms,
            depth: (span.depth as usize).saturating_add(1),
            thread_name: span.thread_name.to_string(),
            children: Vec::new(),
        });
    }

    for (i, span) in record.spans.iter().enumerate() {
        let node_idx = i + 1;
        let parent_idx = span
            .parent_seq_id
            .and_then(|pid| seq_to_idx.get(&pid).copied())
            .unwrap_or(0);
        // Recompute depth relative to actual tree parent so orphaned/re-rooted spans stay consistent
        nodes[parent_idx].children.push(node_idx);
    }

    // Sort children deterministically by start_ms and recompute exact depths and self_ms
    fix_tree_depths_and_self(&mut nodes, 0, 0);

    // Ensure root total_ms covers top-level children if cpu_ms was 0 or smaller than children sum
    let root_children_ms: f64 = nodes[0]
        .children
        .iter()
        .map(|&ci| nodes[ci].total_ms)
        .sum();
    if root_children_ms > nodes[0].total_ms {
        nodes[0].total_ms = sanitize_ms(root_children_ms);
    }
    nodes[0].self_ms = sanitize_ms((nodes[0].total_ms - root_children_ms).max(0.0));

    let root_json = serialize_tree_node(&nodes, 0, depth_limit);

    // Build flat/pre-order scopes array bounded by depth_limit
    let mut scopes_json: Vec<Value> = Vec::with_capacity(nodes.len());
    collect_scopes_preorder(&nodes, 0, depth_limit, &mut scopes_json);

    // Build per-thread scope arrays bounded by depth_limit
    let mut thread_groups: BTreeMap<(u64, String), Vec<Value>> = BTreeMap::new();
    for (i, span) in record.spans.iter().enumerate() {
        let node = &nodes[i + 1];
        if node.depth > depth_limit {
            continue;
        }
        let entry = thread_groups
            .entry((span.thread_id, span.thread_name.to_string()))
            .or_default();
        entry.push(json!({
            "name": node.name,
            "category": node.category,
            "start_ms": sanitize_ms(node.start_ms),
            "duration_ms": sanitize_ms(node.total_ms),
            "total_ms": sanitize_ms(node.total_ms),
            "self_ms": sanitize_ms(node.self_ms),
            "depth": node.depth,
            "thread": node.thread_name,
        }));
    }
    if thread_groups.is_empty() {
        thread_groups.insert(
            (1, "main".to_string()),
            vec![json!({
                "name": "frame",
                "category": "frame",
                "start_ms": 0.0,
                "duration_ms": sanitize_ms(nodes[0].total_ms),
                "total_ms": sanitize_ms(nodes[0].total_ms),
                "self_ms": sanitize_ms(nodes[0].self_ms),
                "depth": 0,
                "thread": "main",
            })],
        );
    }

    let threads_json: Vec<Value> = thread_groups
        .into_iter()
        .map(|((tid, tname), scopes)| {
            json!({
                "thread_id": tid,
                "thread_name": tname,
                "scopes": scopes,
            })
        })
        .collect();

    json!({
        "ok": true,
        "frame_index": record.frame_index,
        "cpu_ms": sanitize_ms(nodes[0].total_ms.max(cpu_ms)),
        "gpu_ms": gpu_ms,
        "puffin_enabled": core_prof::is_puffin_enabled(),
        "tracy_enabled": core_prof::is_tracy_enabled(),
        "max_depth": depth_limit,
        "root": root_json,
        "scopes": scopes_json,
        "threads": threads_json,
    })
}

fn fix_tree_depths_and_self(nodes: &mut [TreeNode], idx: usize, depth: usize) {
    nodes[idx].depth = depth;
    let mut children = std::mem::take(&mut nodes[idx].children);
    children.sort_by(|&a, &b| {
        nodes[a]
            .start_ms
            .total_cmp(&nodes[b].start_ms)
            .then_with(|| a.cmp(&b))
    });
    let mut child_sum_ms = 0.0_f64;
    for &cidx in &children {
        fix_tree_depths_and_self(nodes, cidx, depth + 1);
        child_sum_ms += nodes[cidx].total_ms;
    }
    nodes[idx].self_ms = sanitize_ms((nodes[idx].total_ms - child_sum_ms).max(0.0));
    nodes[idx].children = children;
}

fn serialize_tree_node(nodes: &[TreeNode], idx: usize, depth_limit: usize) -> Value {
    let n = &nodes[idx];
    let children_json: Vec<Value> = if n.depth < depth_limit {
        n.children
            .iter()
            .map(|&cidx| serialize_tree_node(nodes, cidx, depth_limit))
            .collect()
    } else {
        Vec::new()
    };
    json!({
        "name": n.name,
        "category": n.category,
        "self_ms": sanitize_ms(n.self_ms),
        "total_ms": sanitize_ms(n.total_ms),
        "start_ms": sanitize_ms(n.start_ms),
        "duration_ms": sanitize_ms(n.total_ms),
        "depth": n.depth,
        "children": children_json,
    })
}

fn collect_scopes_preorder(
    nodes: &[TreeNode],
    idx: usize,
    depth_limit: usize,
    out: &mut Vec<Value>,
) {
    let n = &nodes[idx];
    if n.depth > depth_limit {
        return;
    }
    out.push(json!({
        "name": n.name,
        "category": n.category,
        "start_ms": sanitize_ms(n.start_ms),
        "duration_ms": sanitize_ms(n.total_ms),
        "total_ms": sanitize_ms(n.total_ms),
        "self_ms": sanitize_ms(n.self_ms),
        "depth": n.depth,
        "thread": n.thread_name,
    }));
    if n.depth < depth_limit {
        for &cidx in &n.children {
            collect_scopes_preorder(nodes, cidx, depth_limit, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn assert_all_json_numbers_finite(v: &Value) {
        match v {
            Value::Number(n) => {
                let f = n.as_f64().expect("json number as f64");
                assert!(f.is_finite(), "non-finite JSON number: {n}");
            }
            Value::Array(arr) => {
                for item in arr {
                    assert_all_json_numbers_finite(item);
                }
            }
            Value::Object(map) => {
                for val in map.values() {
                    assert_all_json_numbers_finite(val);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn host_profiler_sanitizes_non_finite_timings() {
        let _guard = TEST_LOCK.lock().unwrap();
        begin_host_frame();
        {
            let _outer = scope("host.test_outer", "host");
            let _inner = scope("host.test_inner", "host");
            std::thread::sleep(std::time::Duration::from_micros(30));
        }
        end_host_frame(f64::NAN, f64::INFINITY);

        let snap = frame_snapshot_json(None, DEFAULT_MAX_DEPTH);
        assert_eq!(snap["ok"], true);
        assert_all_json_numbers_finite(&snap);
        assert!(snap["cpu_ms"].as_f64().unwrap() >= 0.0);
        assert_eq!(snap["gpu_ms"].as_f64().unwrap(), 0.0);
    }

    #[test]
    fn host_profiler_advances_frame_index_and_clamps_depth() {
        let _guard = TEST_LOCK.lock().unwrap();
        begin_host_frame();
        {
            let _a = scope("depth_one", "sim");
            {
                let _b = scope("depth_two", "sim");
                {
                    let _c = scope("depth_three", "sim");
                }
            }
        }
        end_host_frame(2.0, 1.0);
        let idx1 = core_prof::current_frame_index();

        begin_host_frame();
        {
            let _a = scope("frame2_outer", "render");
            {
                let _b = scope("frame2_inner", "render");
            }
        }
        end_host_frame(3.0, 1.5);
        let idx2 = core_prof::current_frame_index();
        assert!(idx2 > idx1, "frame_index must advance monotonically");

        // Depth clamp = 1 should include root (depth 0) and depth 1, excluding depth 2
        let clamped = frame_snapshot_json(Some(idx2), 1);
        assert_eq!(clamped["frame_index"], idx2);
        let root_children = clamped["root"]["children"].as_array().unwrap();
        assert!(root_children.iter().any(|c| c["name"] == "frame2_outer"));
        for c in root_children {
            assert!(c["children"].as_array().unwrap().is_empty());
        }
        let flat = clamped["scopes"].as_array().unwrap();
        assert!(flat.iter().all(|s| s["depth"].as_u64().unwrap() <= 1));

        // Full depth includes nested child
        let full = frame_snapshot_json(Some(idx2), 16);
        let full_flat = full["scopes"].as_array().unwrap();
        assert!(full_flat.iter().any(|s| s["name"] == "frame2_inner" && s["depth"] == 2));
        assert!(!full["threads"].as_array().unwrap().is_empty());
    }
}
