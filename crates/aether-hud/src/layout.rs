//! Deterministic responsive layout engine: anchors, pivots, safe areas, flex stacks, grids,
//! constraints, DPI/aspect scaling, intrinsic text measurement, and RTL mirroring.

use std::collections::BTreeMap;

use crate::binding::DataStore;
use crate::document::HudDocument;
use crate::state_machine::WidgetStateMap;
use crate::text::{format_template, LocTable, TextMeasurer};
use crate::theme::{ResolvedStyle, ThemeSheet};
use crate::types::{Edges, Rect, ResolvedViewport, TextDirection, Viewport};
use crate::widgets::{
    Align, Axis, GridLayout, Justify, LayoutMode, SizeConstraints, SizeSpec, StackLayout,
    TrackSize, WidgetKind, WidgetNode,
};

/// Computed layout geometry and metadata for one widget node.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedNode {
    /// Widget id.
    pub id: String,
    /// Outer border-box rectangle in logical HUD pixels.
    pub rect: Rect,
    /// Inner content rectangle after applying resolved style padding.
    pub content_rect: Rect,
    /// Interactive hit rectangle after expanding by `layout.hit_padding`.
    pub hit_rect: Rect,
    /// Active scissor clip rect (intersection of ancestor clips), if any.
    pub clip_rect: Option<Rect>,
    /// True if this node (and all its ancestors) are visible.
    pub visible: bool,
    /// Resolved writing/layout direction (`Ltr` or `Rtl`).
    pub direction: TextDirection,
    /// Sibling z-index.
    pub z_index: i32,
    /// Tree depth (`0` for root).
    pub depth: u32,
    /// Parent widget id (`None` for root).
    pub parent_id: Option<String>,
    /// Direct child ids in deterministic z-sorted draw order.
    pub children_draw_order: Vec<String>,
}

/// Complete layout pass output for a frame.
#[derive(Clone, Debug)]
pub struct LayoutResult {
    /// Resolved physical/logical/canvas/safe viewport metrics.
    pub viewport: ResolvedViewport,
    /// Computed geometry for every node in the tree, keyed by widget id.
    pub nodes: BTreeMap<String, ComputedNode>,
    /// Pre-order z-sorted list of visible widget ids.
    pub draw_order: Vec<String>,
}

impl LayoutResult {
    /// Look up computed node by widget id.
    #[inline]
    pub fn get(&self, id: &str) -> Option<&ComputedNode> {
        self.nodes.get(id)
    }

    /// Hit-test topmost visible interactive/matching widget at logical pointer position `point`.
    pub fn hit_test<'a>(&self, point: [f32; 2], root: &'a WidgetNode) -> Option<&'a WidgetNode> {
        // Traverse draw_order in reverse so topmost (drawn last) wins.
        for id in self.draw_order.iter().rev() {
            let Some(cn) = self.nodes.get(id) else {
                continue;
            };
            if !cn.visible {
                continue;
            }
            if let Some(clip) = cn.clip_rect {
                if !clip.contains_point(point) {
                    continue;
                }
            }
            if cn.hit_rect.contains_point(point) {
                if let Some(widget) = root.find(id) {
                    if widget.is_interactive() && widget.enabled {
                        return Some(widget);
                    }
                }
            }
        }
        None
    }
}

/// Read-only context needed to compute intrinsic sizes and dynamic visibility during layout.
pub struct LayoutContext<'a> {
    /// Theme sheet for padding/font resolution.
    pub theme: &'a ThemeSheet,
    /// Localisation table for resolving label/button keys.
    pub locale: &'a LocTable,
    /// Live data store for visibility bindings and formatted text lengths.
    pub store: &'a DataStore,
    /// Current widget states for state-specific font/padding overrides.
    pub states: &'a WidgetStateMap,
    /// Render-agnostic text measurement callback.
    pub measurer: &'a dyn TextMeasurer,
}

/// Compute full responsive layout for `doc` at `viewport`.
pub fn compute_layout(
    doc: &HudDocument,
    viewport: &Viewport,
    ctx: &LayoutContext<'_>,
) -> LayoutResult {
    let resolved_vp = viewport.resolve(
        &doc.scale_mode,
        doc.aspect_mode,
        doc.safe_area,
        ctx.locale.active_direction(),
    );

    let mut nodes = BTreeMap::new();
    let mut draw_order = Vec::new();

    layout_subtree(
        &doc.root,
        None,
        resolved_vp.canvas_rect,
        resolved_vp.safe_rect,
        None,
        true,
        resolved_vp.direction,
        0,
        ctx,
        &mut nodes,
        &mut draw_order,
    );

    LayoutResult {
        viewport: resolved_vp,
        nodes,
        draw_order,
    }
}

/// Resolve whether `node` is currently visible considering `node.visible` and `visible_binding`.
pub fn is_node_visible(node: &WidgetNode, store: &DataStore) -> bool {
    if !node.visible {
        return false;
    }
    if let Some(path) = &node.visible_binding {
        if let Some(v) = store.get_bool(path) {
            if !v {
                return false;
            }
        }
    }
    match &node.kind {
        WidgetKind::Tooltip {
            visible_binding: Some(path),
            ..
        }
        | WidgetKind::RadialMenu {
            open_binding: Some(path),
            ..
        } => store.get_bool(path).unwrap_or(false),
        _ => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_subtree(
    node: &WidgetNode,
    parent_id: Option<&str>,
    assigned_rect: Rect,
    safe_rect: Rect,
    parent_clip: Option<Rect>,
    parent_visible: bool,
    inherited_dir: TextDirection,
    depth: u32,
    ctx: &LayoutContext<'_>,
    out_nodes: &mut BTreeMap<String, ComputedNode>,
    draw_order: &mut Vec<String>,
) {
    let visible = parent_visible && is_node_visible(node, ctx.store);
    let direction = node.layout.direction.resolve(inherited_dir);
    let state = ctx.states.get(&node.id);
    let style = ctx
        .theme
        .resolve_style(&node.style_classes, &node.style, &state);

    let effective_padding = if direction.is_rtl() && node.layout.mirror_in_rtl {
        style.padding.mirrored_rtl()
    } else {
        style.padding
    };
    let content_rect = assigned_rect.inset(effective_padding);
    let hit_rect = assigned_rect.expand(node.layout.hit_padding);

    let child_clip = if node.layout.clip_children {
        match parent_clip {
            Some(pc) => pc.intersection(assigned_rect).or(Some(Rect::new(
                assigned_rect.x,
                assigned_rect.y,
                0.0,
                0.0,
            ))),
            None => Some(assigned_rect),
        }
    } else {
        parent_clip
    };

    // Determine child rects according to this container's layout mode.
    let child_rects = match &node.layout.children_layout {
        LayoutMode::Absolute => {
            layout_children_absolute(node, content_rect, safe_rect, depth == 0, direction, ctx)
        }
        LayoutMode::Stack(stack) => {
            layout_children_stack(node, stack, content_rect, direction, ctx)
        }
        LayoutMode::Grid(grid) => layout_children_grid(node, grid, content_rect, direction, ctx),
    };

    // Sort children stably by (z_index, original_index) for deterministic draw & hit order.
    let mut ordered_indices: Vec<usize> = (0..node.children.len()).collect();
    ordered_indices.sort_by_key(|&i| (node.children[i].layout.z_index, i));

    let children_draw_order: Vec<String> = ordered_indices
        .iter()
        .map(|&i| node.children[i].id.clone())
        .collect();

    if visible {
        draw_order.push(node.id.clone());
    }

    out_nodes.insert(
        node.id.clone(),
        ComputedNode {
            id: node.id.clone(),
            rect: assigned_rect,
            content_rect,
            hit_rect,
            clip_rect: parent_clip,
            visible,
            direction,
            z_index: node.layout.z_index,
            depth,
            parent_id: parent_id.map(str::to_string),
            children_draw_order,
        },
    );

    for idx in ordered_indices {
        let child = &node.children[idx];
        let crect = child_rects[idx];
        layout_subtree(
            child,
            Some(&node.id),
            crect,
            safe_rect,
            child_clip,
            visible,
            direction,
            depth + 1,
            ctx,
            out_nodes,
            draw_order,
        );
    }
}

fn layout_children_absolute(
    parent: &WidgetNode,
    content_rect: Rect,
    safe_rect: Rect,
    is_root: bool,
    parent_dir: TextDirection,
    ctx: &LayoutContext<'_>,
) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(parent.children.len());
    for child in &parent.children {
        // Top-level children with `respect_safe_area = true` anchor inside `safe_rect`.
        let frame = if is_root && child.layout.respect_safe_area {
            safe_rect
        } else {
            content_rect
        };

        let child_dir = child.layout.direction.resolve(parent_dir);
        let mirror = child_dir.is_rtl() && child.layout.mirror_in_rtl;

        let (mut anchor, mut pivot) = child.layout.resolved_anchor_and_pivot();
        let mut offset = child.layout.offset;
        let mut margin = child.layout.margin;

        if mirror {
            anchor = anchor.mirrored_rtl();
            pivot[0] = 1.0 - pivot[0];
            offset[0] = -offset[0];
            margin = margin.mirrored_rtl();
        }

        let ax0 = frame.x + frame.w * anchor.min[0];
        let ax1 = frame.x + frame.w * anchor.max[0];
        let ay0 = frame.y + frame.h * anchor.min[1];
        let ay1 = frame.y + frame.h * anchor.max[1];

        let avail_w = if anchor.stretches_x() {
            (ax1 - ax0 - margin.horizontal()).max(0.0)
        } else {
            (frame.w - margin.horizontal()).max(0.0)
        };
        let avail_h = if anchor.stretches_y() {
            (ay1 - ay0 - margin.vertical()).max(0.0)
        } else {
            (frame.h - margin.vertical()).max(0.0)
        };

        let intrinsic = measure_intrinsic_size(child, Some(avail_w), ctx);

        let raw_w = if anchor.stretches_x()
            && matches!(
                child.layout.constraints.width,
                SizeSpec::Auto | SizeSpec::Fill
            ) {
            avail_w
        } else {
            resolve_size_spec(child.layout.constraints.width, avail_w, intrinsic[0])
        };

        let raw_h = if anchor.stretches_y()
            && matches!(
                child.layout.constraints.height,
                SizeSpec::Auto | SizeSpec::Fill
            ) {
            avail_h
        } else {
            resolve_size_spec(child.layout.constraints.height, avail_h, intrinsic[1])
        };

        let (w, h) = apply_constraints(raw_w, raw_h, child.layout.constraints);

        let x = if anchor.stretches_x() {
            ax0 + margin.left + offset[0]
        } else {
            ax0 + offset[0] - w * pivot[0] + margin.left - margin.right
        };
        let y = if anchor.stretches_y() {
            ay0 + margin.top + offset[1]
        } else {
            ay0 + offset[1] - h * pivot[1] + margin.top - margin.bottom
        };

        rects.push(Rect::new(x, y, w, h));
    }
    rects
}

fn layout_children_stack(
    parent: &WidgetNode,
    stack: &StackLayout,
    content_rect: Rect,
    parent_dir: TextDirection,
    ctx: &LayoutContext<'_>,
) -> Vec<Rect> {
    let n = parent.children.len();
    let mut rects = vec![Rect::default(); n];
    if n == 0 {
        return rects;
    }

    let is_row = stack.direction == Axis::Horizontal;
    let reverse_row = is_row && parent_dir.is_rtl() && parent.layout.mirror_in_rtl;
    let main_avail = if is_row {
        content_rect.w
    } else {
        content_rect.h
    };
    let cross_avail = if is_row {
        content_rect.h
    } else {
        content_rect.w
    };
    let gap = stack.gap.max(0.0);
    let wrap_gap = if stack.wrap_gap > 0.0 {
        stack.wrap_gap
    } else {
        gap
    };

    // Measure base sizes for every visible child (hidden children occupy 0 space in stacks).
    struct Item {
        idx: usize,
        base_main: f32,
        base_cross: f32,
        margin: Edges,
        grow: f32,
        shrink: f32,
        align: Align,
        constraints: SizeConstraints,
    }

    let mut items = Vec::with_capacity(n);
    for (idx, child) in parent.children.iter().enumerate() {
        if !is_node_visible(child, ctx.store) {
            continue;
        }
        let margin = if parent_dir.is_rtl() && child.layout.mirror_in_rtl {
            child.layout.margin.mirrored_rtl()
        } else {
            child.layout.margin
        };
        let intrinsic = measure_intrinsic_size(
            child,
            Some((content_rect.w - margin.horizontal()).max(0.0)),
            ctx,
        );
        let w = resolve_size_spec(
            child.layout.constraints.width,
            (content_rect.w - margin.horizontal()).max(0.0),
            intrinsic[0],
        );
        let h = resolve_size_spec(
            child.layout.constraints.height,
            (content_rect.h - margin.vertical()).max(0.0),
            intrinsic[1],
        );
        let (w, h) = apply_constraints(w, h, child.layout.constraints);

        let (base_main, base_cross) = if is_row { (w, h) } else { (h, w) };
        let fill_grow = if (is_row && matches!(child.layout.constraints.width, SizeSpec::Fill))
            || (!is_row && matches!(child.layout.constraints.height, SizeSpec::Fill))
        {
            child.layout.flex_grow.max(1.0)
        } else {
            child.layout.flex_grow.max(0.0)
        };
        items.push(Item {
            idx,
            base_main,
            base_cross,
            margin,
            grow: fill_grow,
            shrink: child.layout.flex_shrink.max(0.0),
            align: child.layout.align_self.unwrap_or(stack.align),
            constraints: child.layout.constraints,
        });
    }

    if items.is_empty() {
        return rects;
    }

    // Partition items into wrapped lines (or one single line when !stack.wrap).
    let mut lines: Vec<Vec<usize>> = Vec::new();
    if stack.wrap {
        let mut cur_line = Vec::new();
        let mut cur_main = 0.0_f32;
        for (i, it) in items.iter().enumerate() {
            let outer_main = it.base_main
                + if is_row {
                    it.margin.horizontal()
                } else {
                    it.margin.vertical()
                };
            let needed = if cur_line.is_empty() {
                outer_main
            } else {
                cur_main + gap + outer_main
            };
            if !cur_line.is_empty() && needed > main_avail + 1e-3 {
                lines.push(std::mem::take(&mut cur_line));
                cur_main = outer_main;
                cur_line.push(i);
            } else {
                cur_main = needed;
                cur_line.push(i);
            }
        }
        if !cur_line.is_empty() {
            lines.push(cur_line);
        }
    } else {
        lines.push((0..items.len()).collect());
    }

    let line_count = lines.len();
    let mut cross_cursor = 0.0_f32;

    for line in &lines {
        let count = line.len();
        let total_gaps = if count > 1 {
            gap * (count - 1) as f32
        } else {
            0.0
        };
        let sum_base_outer: f32 = line
            .iter()
            .map(|&i| {
                let it = &items[i];
                it.base_main
                    + if is_row {
                        it.margin.horizontal()
                    } else {
                        it.margin.vertical()
                    }
            })
            .sum();

        let free = main_avail - sum_base_outer - total_gaps;
        let mut resolved_mains = Vec::with_capacity(count);
        if free > 1e-3 {
            let total_grow: f32 = line.iter().map(|&i| items[i].grow).sum();
            for &i in line {
                let it = &items[i];
                let extra = if total_grow > 0.0 {
                    free * (it.grow / total_grow)
                } else {
                    0.0
                };
                resolved_mains.push(it.base_main + extra);
            }
        } else if free < -1e-3 {
            let deficit = -free;
            let total_shrink: f32 = line
                .iter()
                .map(|&i| items[i].shrink * items[i].base_main.max(1.0))
                .sum();
            for &i in line {
                let it = &items[i];
                let cut = if total_shrink > 0.0 {
                    deficit * (it.shrink * it.base_main.max(1.0) / total_shrink)
                } else {
                    0.0
                };
                resolved_mains.push((it.base_main - cut).max(0.0));
            }
        } else {
            for &i in line {
                resolved_mains.push(items[i].base_main);
            }
        }

        // Clamp resolved main sizes against constraints.
        for (pos, &i) in line.iter().enumerate() {
            let c = items[i].constraints;
            let (min_m, max_m) = if is_row {
                (c.min_width, c.max_width)
            } else {
                (c.min_height, c.max_height)
            };
            let mut m = resolved_mains[pos].max(0.0);
            if let Some(lo) = min_m {
                m = m.max(lo);
            }
            if let Some(hi) = max_m {
                m = m.min(hi);
            }
            resolved_mains[pos] = m;
        }

        let used_main: f32 = line
            .iter()
            .enumerate()
            .map(|(pos, &i)| {
                let it = &items[i];
                resolved_mains[pos]
                    + if is_row {
                        it.margin.horizontal()
                    } else {
                        it.margin.vertical()
                    }
            })
            .sum::<f32>()
            + total_gaps;

        let leftover = (main_avail - used_main).max(0.0);
        let (start_offset, item_gap) = match stack.justify {
            Justify::Start => (0.0, gap),
            Justify::Center => (leftover * 0.5, gap),
            Justify::End => (leftover, gap),
            Justify::SpaceBetween => {
                if count > 1 {
                    (0.0, gap + leftover / (count - 1) as f32)
                } else {
                    (0.0, gap)
                }
            }
            Justify::SpaceAround => {
                let step = leftover / count as f32;
                (step * 0.5, gap + step)
            }
            Justify::SpaceEvenly => {
                let step = leftover / (count + 1) as f32;
                (step, gap + step)
            }
        };

        let line_cross = if line_count == 1 {
            cross_avail
        } else {
            line.iter()
                .map(|&i| {
                    let it = &items[i];
                    it.base_cross
                        + if is_row {
                            it.margin.vertical()
                        } else {
                            it.margin.horizontal()
                        }
                })
                .fold(0.0_f32, f32::max)
        };

        let mut main_cursor = start_offset;
        for (pos, &i) in line.iter().enumerate() {
            let it = &items[i];
            let main_sz = resolved_mains[pos];
            let (m_start, m_end, c_start, c_end) = if is_row {
                (
                    it.margin.left,
                    it.margin.right,
                    it.margin.top,
                    it.margin.bottom,
                )
            } else {
                (
                    it.margin.top,
                    it.margin.bottom,
                    it.margin.left,
                    it.margin.right,
                )
            };

            let avail_c = (line_cross - c_start - c_end).max(0.0);
            let mut cross_sz = match it.align {
                Align::Stretch => avail_c,
                _ => it.base_cross,
            };
            // Re-apply cross-axis min/max constraints.
            let (min_c, max_c) = if is_row {
                (it.constraints.min_height, it.constraints.max_height)
            } else {
                (it.constraints.min_width, it.constraints.max_width)
            };
            if let Some(lo) = min_c {
                cross_sz = cross_sz.max(lo);
            }
            if let Some(hi) = max_c {
                cross_sz = cross_sz.min(hi);
            }

            let cross_off = match it.align {
                Align::Start | Align::Stretch => c_start,
                Align::Center => c_start + (avail_c - cross_sz) * 0.5,
                Align::End => line_cross - c_end - cross_sz,
            };

            let item_main_pos = main_cursor + m_start;
            let (x, y, w, h) = if is_row {
                let final_x = if reverse_row {
                    content_rect.right() - item_main_pos - main_sz
                } else {
                    content_rect.x + item_main_pos
                };
                (
                    final_x,
                    content_rect.y + cross_cursor + cross_off,
                    main_sz,
                    cross_sz,
                )
            } else {
                let final_x = if parent_dir.is_rtl() && parent.layout.mirror_in_rtl {
                    content_rect.right() - cross_cursor - cross_off - cross_sz
                } else {
                    content_rect.x + cross_cursor + cross_off
                };
                (final_x, content_rect.y + item_main_pos, cross_sz, main_sz)
            };

            rects[it.idx] = Rect::new(x, y, w, h);
            main_cursor += m_start + main_sz + m_end + item_gap;
        }
        cross_cursor += line_cross + wrap_gap;
    }

    rects
}

fn layout_children_grid(
    parent: &WidgetNode,
    grid: &GridLayout,
    content_rect: Rect,
    parent_dir: TextDirection,
    ctx: &LayoutContext<'_>,
) -> Vec<Rect> {
    let n = parent.children.len();
    let mut rects = vec![Rect::default(); n];
    if n == 0 {
        return rects;
    }

    let tracks: Vec<TrackSize> = if !grid.column_tracks.is_empty() {
        grid.column_tracks.clone()
    } else {
        vec![TrackSize::Fraction(1.0); grid.columns.max(1)]
    };
    let num_cols = tracks.len().max(1);
    let col_gap = grid.col_gap.max(0.0);
    let row_gap = grid.row_gap.max(0.0);

    // Resolve column widths.
    let total_col_gaps = col_gap * (num_cols.saturating_sub(1)) as f32;
    let mut col_widths = vec![0.0_f32; num_cols];
    let mut fixed_used = 0.0_f32;
    let mut total_fr = 0.0_f32;

    for (c, tr) in tracks.iter().enumerate() {
        match *tr {
            TrackSize::Fixed(px) => {
                col_widths[c] = px.max(0.0);
                fixed_used += col_widths[c];
            }
            TrackSize::Fraction(fr) => {
                total_fr += fr.max(0.0);
            }
            TrackSize::Auto => {
                // Measure widest direct child mapped to this column.
                let mut w = 0.0_f32;
                for (idx, child) in parent.children.iter().enumerate() {
                    if idx % num_cols == c && is_node_visible(child, ctx.store) {
                        let intr = measure_intrinsic_size(child, None, ctx);
                        let cw = resolve_size_spec(
                            child.layout.constraints.width,
                            content_rect.w,
                            intr[0],
                        );
                        w = w.max(cw + child.layout.margin.horizontal());
                    }
                }
                col_widths[c] = w;
                fixed_used += w;
            }
        }
    }

    let rem_w = (content_rect.w - total_col_gaps - fixed_used).max(0.0);
    if total_fr > 0.0 {
        for (c, tr) in tracks.iter().enumerate() {
            if let TrackSize::Fraction(fr) = *tr {
                col_widths[c] = rem_w * (fr.max(0.0) / total_fr);
            }
        }
    }

    // Place visible children into grid cells with col_span/row_span occupancy tracking.
    let mut occupied: Vec<Vec<bool>> = Vec::new();
    struct Placement {
        child_idx: usize,
        col: usize,
        row: usize,
        col_span: usize,
        row_span: usize,
    }
    let mut placements = Vec::new();

    for (idx, child) in parent.children.iter().enumerate() {
        if !is_node_visible(child, ctx.store) {
            continue;
        }
        let cspan = child.layout.col_span.clamp(1, num_cols);
        let rspan = child.layout.row_span.max(1);

        let mut placed = None;
        let mut r = 0usize;
        while placed.is_none() {
            while occupied.len() < r + rspan {
                occupied.push(vec![false; num_cols]);
            }
            for c in 0..=(num_cols - cspan) {
                let free = occupied[r..(r + rspan)]
                    .iter()
                    .all(|row| row[c..(c + cspan)].iter().all(|&cell| !cell));
                if free {
                    for row in &mut occupied[r..(r + rspan)] {
                        for cell in &mut row[c..(c + cspan)] {
                            *cell = true;
                        }
                    }
                    placed = Some((c, r));
                    break;
                }
            }
            r += 1;
        }
        let (col, row) = placed.unwrap();
        placements.push(Placement {
            child_idx: idx,
            col,
            row,
            col_span: cspan,
            row_span: rspan,
        });
    }

    let num_rows = occupied.len();
    let mut row_heights = vec![0.0_f32; num_rows];
    match grid.row_size {
        TrackSize::Fixed(px) => {
            row_heights.fill(px.max(0.0));
        }
        TrackSize::Fraction(_) => {
            let total_rg = row_gap * (num_rows.saturating_sub(1)) as f32;
            let each = if num_rows > 0 {
                ((content_rect.h - total_rg) / num_rows as f32).max(0.0)
            } else {
                0.0
            };
            row_heights.fill(each);
        }
        TrackSize::Auto => {
            for p in &placements {
                let child = &parent.children[p.child_idx];
                let cell_w = span_extent(&col_widths, p.col, p.col_span, col_gap);
                let intr = measure_intrinsic_size(child, Some(cell_w), ctx);
                let ch =
                    resolve_size_spec(child.layout.constraints.height, content_rect.h, intr[1])
                        + child.layout.margin.vertical();
                let per_row = ch / p.row_span as f32;
                for row_h in &mut row_heights[p.row..(p.row + p.row_span)] {
                    *row_h = row_h.max(per_row);
                }
            }
        }
    }

    // Prefix offsets for columns and rows.
    let mut col_x = vec![0.0_f32; num_cols];
    let mut cur_x = 0.0_f32;
    for c in 0..num_cols {
        col_x[c] = cur_x;
        cur_x += col_widths[c] + col_gap;
    }

    let mut row_y = vec![0.0_f32; num_rows];
    let mut cur_y = 0.0_f32;
    for r in 0..num_rows {
        row_y[r] = cur_y;
        cur_y += row_heights[r] + row_gap;
    }

    let mirror = parent_dir.is_rtl() && parent.layout.mirror_in_rtl;
    for p in placements {
        let child = &parent.children[p.child_idx];
        let cell_w = span_extent(&col_widths, p.col, p.col_span, col_gap);
        let cell_h = span_extent(&row_heights, p.row, p.row_span, row_gap);
        let margin = if mirror {
            child.layout.margin.mirrored_rtl()
        } else {
            child.layout.margin
        };
        let avail_w = (cell_w - margin.horizontal()).max(0.0);
        let avail_h = (cell_h - margin.vertical()).max(0.0);

        let w = match child.layout.constraints.width {
            SizeSpec::Auto | SizeSpec::Fill => avail_w,
            spec => resolve_size_spec(spec, avail_w, avail_w),
        };
        let h = match child.layout.constraints.height {
            SizeSpec::Auto | SizeSpec::Fill => avail_h,
            spec => resolve_size_spec(spec, avail_h, avail_h),
        };
        let (w, h) = apply_constraints(w, h, child.layout.constraints);

        let local_x = col_x[p.col] + margin.left;
        let x = if mirror {
            content_rect.right() - (col_x[p.col] + cell_w) + margin.left
        } else {
            content_rect.x + local_x
        };
        let y = content_rect.y + row_y[p.row] + margin.top;
        rects[p.child_idx] = Rect::new(x, y, w, h);
    }

    rects
}

fn span_extent(sizes: &[f32], start: usize, span: usize, gap: f32) -> f32 {
    let end = (start + span).min(sizes.len());
    let sum: f32 = sizes[start..end].iter().sum();
    let gaps = gap * (end.saturating_sub(start).saturating_sub(1)) as f32;
    sum + gaps
}

/// Measure a widget's intrinsic `[width, height]` when sized with [`SizeSpec::Auto`].
pub fn measure_intrinsic_size(
    node: &WidgetNode,
    max_width: Option<f32>,
    ctx: &LayoutContext<'_>,
) -> [f32; 2] {
    let state = ctx.states.get(&node.id);
    let style = ctx
        .theme
        .resolve_style(&node.style_classes, &node.style, &state);
    let pad_w = style.padding.horizontal();
    let pad_h = style.padding.vertical();
    let inner_max_w = max_width.map(|mw| (mw - pad_w).max(1.0));

    match &node.kind {
        WidgetKind::Label {
            text,
            loc_key,
            binding,
            wrap,
        } => {
            let resolved = resolve_label_text(
                text,
                loc_key.as_deref(),
                binding.as_ref(),
                ctx.locale,
                ctx.store,
            );
            let m = ctx.measurer.measure(
                &resolved,
                &style.font,
                if *wrap { inner_max_w } else { None },
            );
            [
                m.width + pad_w,
                m.height.max(style.font.size * style.font.line_height) + pad_h,
            ]
        }
        WidgetKind::Button {
            text,
            loc_key,
            icon,
            ..
        } => {
            let label = resolve_key_or_literal(loc_key.as_deref(), text, ctx.locale, ctx.store);
            let m = ctx.measurer.measure(&label, &style.font, None);
            let icon_w = if icon.is_some() {
                style.font.size + 8.0
            } else {
                0.0
            };
            [
                (m.width + icon_w + pad_w.max(24.0)).max(64.0),
                (m.height.max(style.font.size * style.font.line_height) + pad_h.max(16.0))
                    .max(44.0),
            ]
        }
        WidgetKind::Toggle { text, loc_key, .. } => {
            let label = resolve_key_or_literal(loc_key.as_deref(), text, ctx.locale, ctx.store);
            let m = ctx.measurer.measure(&label, &style.font, None);
            [
                (m.width + 52.0 + pad_w).max(80.0),
                (m.height + pad_h).max(44.0),
            ]
        }
        WidgetKind::Slider { text, loc_key, .. } => {
            let label = resolve_key_or_literal(loc_key.as_deref(), text, ctx.locale, ctx.store);
            let m = ctx.measurer.measure(&label, &style.font, None);
            [
                (m.width + 160.0 + pad_w).max(200.0),
                (m.height + pad_h).max(44.0),
            ]
        }
        WidgetKind::ProgressBar { .. } => [220.0, 24.0],
        WidgetKind::Image { texture_size, .. } => texture_size.unwrap_or([64.0, 64.0]),
        WidgetKind::MinimapHook { .. } => [180.0, 180.0],
        WidgetKind::Crosshair {
            base_gap,
            max_spread_px,
            arm_length,
            ..
        } => {
            let extent = (*base_gap + *max_spread_px + *arm_length) * 2.0;
            [extent.max(32.0), extent.max(32.0)]
        }
        WidgetKind::DamageNumbers { .. } => [0.0, 0.0],
        WidgetKind::AbilityIcon { .. } => [64.0, 64.0],
        WidgetKind::InventoryGrid {
            cols,
            rows,
            slot_size,
            slot_gap,
            ..
        } => {
            let w =
                *cols as f32 * *slot_size + (*cols).saturating_sub(1) as f32 * *slot_gap + pad_w;
            let h =
                *rows as f32 * *slot_size + (*rows).saturating_sub(1) as f32 * *slot_gap + pad_h;
            [w, h]
        }
        WidgetKind::Tooltip {
            title_key,
            body_key,
            title_binding,
            body_binding,
            ..
        } => {
            let title = title_binding
                .as_deref()
                .and_then(|p| ctx.store.get_str(p))
                .map(str::to_string)
                .unwrap_or_else(|| ctx.locale.format_key(title_key, ctx.store));
            let body = body_binding
                .as_deref()
                .and_then(|p| ctx.store.get_str(p))
                .map(str::to_string)
                .unwrap_or_else(|| ctx.locale.format_key(body_key, ctx.store));
            let wrap_w = inner_max_w.unwrap_or(260.0).min(320.0);
            let mt = ctx.measurer.measure(&title, &style.font, Some(wrap_w));
            let mb = ctx.measurer.measure(&body, &style.font, Some(wrap_w));
            [
                mt.width.max(mb.width) + pad_w.max(20.0),
                mt.height + mb.height + 6.0 + pad_h.max(16.0),
            ]
        }
        WidgetKind::DialogSubtitle {
            speaker_key,
            body_key,
            speaker_binding,
            body_binding,
            choices,
            ..
        } => {
            let speaker = speaker_binding
                .as_deref()
                .and_then(|p| ctx.store.get_str(p))
                .map(str::to_string)
                .unwrap_or_else(|| ctx.locale.format_key(speaker_key, ctx.store));
            let body = body_binding
                .as_deref()
                .and_then(|p| ctx.store.get_str(p))
                .map(str::to_string)
                .unwrap_or_else(|| ctx.locale.format_key(body_key, ctx.store));
            let wrap_w = inner_max_w.unwrap_or(680.0);
            let ms = ctx.measurer.measure(&speaker, &style.font, Some(wrap_w));
            let mb = ctx.measurer.measure(&body, &style.font, Some(wrap_w));
            let choices_h = choices.len() as f32 * 46.0;
            [
                ms.width.max(mb.width).min(wrap_w) + pad_w.max(28.0),
                ms.height + mb.height + choices_h + 12.0 + pad_h.max(20.0),
            ]
        }
        WidgetKind::NotificationToast {
            max_visible,
            gap,
            toast_height,
            ..
        } => {
            let h = *max_visible as f32 * *toast_height
                + (*max_visible).saturating_sub(1) as f32 * *gap;
            [320.0, h]
        }
        WidgetKind::RadialMenu { outer_radius, .. } => {
            let d = (*outer_radius * 2.0).max(120.0);
            [d, d]
        }
        WidgetKind::Panel => measure_panel_intrinsic(node, inner_max_w, &style, ctx),
    }
}

fn measure_panel_intrinsic(
    node: &WidgetNode,
    inner_max_w: Option<f32>,
    style: &ResolvedStyle,
    ctx: &LayoutContext<'_>,
) -> [f32; 2] {
    let pad_w = style.padding.horizontal();
    let pad_h = style.padding.vertical();
    match &node.layout.children_layout {
        LayoutMode::Stack(stack) => {
            let visible_children: Vec<&WidgetNode> = node
                .children
                .iter()
                .filter(|c| is_node_visible(c, ctx.store))
                .collect();
            if visible_children.is_empty() {
                return [pad_w, pad_h];
            }
            let gap = stack.gap.max(0.0);
            let mut sum_w = 0.0_f32;
            let mut max_w = 0.0_f32;
            let mut sum_h = 0.0_f32;
            let mut max_h = 0.0_f32;
            for c in &visible_children {
                let intr = measure_intrinsic_size(c, inner_max_w, ctx);
                let cw = resolve_size_spec(
                    c.layout.constraints.width,
                    inner_max_w.unwrap_or(intr[0]),
                    intr[0],
                ) + c.layout.margin.horizontal();
                let ch = resolve_size_spec(c.layout.constraints.height, intr[1], intr[1])
                    + c.layout.margin.vertical();
                let (cw, ch) = apply_constraints(cw, ch, c.layout.constraints);
                sum_w += cw;
                max_w = max_w.max(cw);
                sum_h += ch;
                max_h = max_h.max(ch);
            }
            let gaps = gap * (visible_children.len().saturating_sub(1)) as f32;
            match stack.direction {
                Axis::Horizontal => [sum_w + gaps + pad_w, max_h + pad_h],
                Axis::Vertical => [max_w + pad_w, sum_h + gaps + pad_h],
            }
        }
        LayoutMode::Grid(grid) => {
            let cols = if !grid.column_tracks.is_empty() {
                grid.column_tracks.len()
            } else {
                grid.columns.max(1)
            };
            let visible_children: Vec<&WidgetNode> = node
                .children
                .iter()
                .filter(|c| is_node_visible(c, ctx.store))
                .collect();
            if visible_children.is_empty() {
                return [pad_w, pad_h];
            }
            let mut cell_w = 0.0_f32;
            let mut cell_h = 0.0_f32;
            for c in &visible_children {
                let intr = measure_intrinsic_size(c, inner_max_w, ctx);
                cell_w = cell_w.max(resolve_size_spec(
                    c.layout.constraints.width,
                    intr[0],
                    intr[0],
                ));
                cell_h = cell_h.max(resolve_size_spec(
                    c.layout.constraints.height,
                    intr[1],
                    intr[1],
                ));
            }
            let rows = visible_children.len().div_ceil(cols);
            let w = cols as f32 * cell_w
                + cols.saturating_sub(1) as f32 * grid.col_gap.max(0.0)
                + pad_w;
            let h = rows as f32 * cell_h
                + rows.saturating_sub(1) as f32 * grid.row_gap.max(0.0)
                + pad_h;
            [w, h]
        }
        LayoutMode::Absolute => [pad_w, pad_h],
    }
}

/// Resolve a label's final formatted display string from `loc_key`, `text`, and optional `binding`.
pub fn resolve_label_text(
    literal: &str,
    loc_key: Option<&str>,
    binding: Option<&crate::binding::DataBinding>,
    locale: &LocTable,
    store: &DataStore,
) -> String {
    if let Some(key) = loc_key {
        let base = locale.format_key(key, store);
        if let Some(b) = binding {
            if !base.contains('{') {
                if let Some(val) = store.get(&b.path) {
                    let formatted = val.format_with(b.format.as_deref());
                    return if base.is_empty() {
                        formatted
                    } else {
                        format!("{base} {formatted}")
                    };
                }
            }
        }
        return base;
    }
    if !literal.is_empty() {
        return format_template(literal, store);
    }
    if let Some(b) = binding {
        if let Some(val) = store.get(&b.path) {
            return val.format_with(b.format.as_deref());
        }
    }
    String::new()
}

/// Resolve a localized key or fallback literal with template interpolation.
pub fn resolve_key_or_literal(
    loc_key: Option<&str>,
    literal: &str,
    locale: &LocTable,
    store: &DataStore,
) -> String {
    if let Some(key) = loc_key {
        locale.format_key(key, store)
    } else {
        format_template(literal, store)
    }
}

fn resolve_size_spec(spec: SizeSpec, available: f32, intrinsic: f32) -> f32 {
    match spec {
        SizeSpec::Auto => intrinsic.max(0.0),
        SizeSpec::Fixed(px) => px.max(0.0),
        SizeSpec::Percent(pct) => (available * (pct / 100.0)).max(0.0),
        SizeSpec::Fill => available.max(0.0),
    }
}

fn apply_constraints(mut w: f32, mut h: f32, c: SizeConstraints) -> (f32, f32) {
    if let Some(lo) = c.min_width {
        w = w.max(lo);
    }
    if let Some(hi) = c.max_width {
        w = w.min(hi);
    }
    if let Some(lo) = c.min_height {
        h = h.max(lo);
    }
    if let Some(hi) = c.max_height {
        h = h.min(hi);
    }
    if let Some(ar) = c.aspect_ratio {
        if ar.is_finite() && ar > 1e-4 {
            if matches!(c.height, SizeSpec::Auto) && w > 0.0 {
                h = w / ar;
            } else if matches!(c.width, SizeSpec::Auto) && h > 0.0 {
                w = h * ar;
            } else if h > 0.0 {
                let target_h = w / ar;
                if target_h <= h {
                    h = target_h;
                } else {
                    w = h * ar;
                }
            }
            if let Some(lo) = c.min_width {
                w = w.max(lo);
            }
            if let Some(hi) = c.max_width {
                w = w.min(hi);
            }
            if let Some(lo) = c.min_height {
                h = h.max(lo);
            }
            if let Some(hi) = c.max_height {
                h = h.min(hi);
            }
        }
    }
    (w.max(0.0), h.max(0.0))
}
