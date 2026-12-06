//! Sparse, multi-source cell streaming with bounded asynchronous work.

mod io;
pub use io::{ChunkFiles, Completion, Request, StreamIo, ThreadedIo};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use aether_diag::codes::{WP_CELL_IO, WP_STREAM};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::grid::{Cell, Grid};
use crate::{WorldError, WorldPos};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Representation {
    Detail,
    Proxy,
}

/// Each cell/layer pair can have a detail package and a matching HLOD package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChunkKey {
    pub cell: Cell,
    pub layer: Option<Uuid>,
    pub representation: Representation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkSpec {
    pub key: ChunkKey,
    /// Exact size of the returned immutable byte buffer.
    pub bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerState {
    Unloaded,
    Loaded,
    Activated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceTarget {
    Prefetch,
    Activate,
}

#[derive(Clone, Copy, Debug)]
pub struct StreamingSource {
    pub position: WorldPos,
    pub priority: i32,
    pub target: SourceTarget,
    pub load_radius: f64,
    pub retain_radius: f64,
    /// Outer proxy range. Proxies have the same hysteresis width as detail.
    pub proxy_radius: Option<f64>,
}

impl StreamingSource {
    fn query_radius(self) -> Result<f64, WorldError> {
        let hysteresis = self.retain_radius - self.load_radius;
        let mut outer = self.retain_radius;
        if self.target == SourceTarget::Activate {
            if let Some(radius) = self.proxy_radius {
                outer = outer.max(radius + hysteresis);
            }
        }
        if !self.position.is_finite()
            || !self.load_radius.is_finite()
            || self.load_radius < 0.0
            || !self.retain_radius.is_finite()
            || hysteresis < 0.0
            || self
                .proxy_radius
                .is_some_and(|radius| !radius.is_finite() || radius < self.retain_radius)
            || !outer.is_finite()
        {
            return Err(WorldError::new(
                &WP_STREAM,
                "invalid streaming source position or radius",
            ));
        }
        Ok(outer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamingBudget {
    pub resident_bytes: usize,
    pub max_in_flight: usize,
    pub starts_per_tick: usize,
    pub completions_per_tick: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkState {
    Unloaded,
    Loading,
    Loaded,
    Activated,
    Unloading,
    Failed,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    /// Commit the visibility delta as a batch at a frame boundary.
    pub added: Vec<ChunkKey>,
    pub removed: Vec<ChunkKey>,
    pub failures: Vec<(ChunkKey, WorldError)>,
    pub stale_completions: usize,
    pub starts: usize,
    pub completions: usize,
    pub io_backpressure: bool,
    pub skipped_for_budget: usize,
    pub reserved_bytes: usize,
    pub in_flight: usize,
}

enum Work {
    Loading(Arc<()>),
    Resident(Box<[u8]>),
    Unloading(Arc<()>),
}

#[derive(Clone, Copy)]
struct Demand {
    priority: i32,
    distance: f64,
    activate: bool,
}

/// Owns compressed/package bytes and their visibility state. Host objects have their own budgets.
pub struct WorldPartition {
    grid: Grid,
    budget: StreamingBudget,
    layers: BTreeMap<Uuid, LayerState>,
    rows: BTreeMap<i64, BTreeMap<i64, Vec<ChunkKey>>>,
    sizes: BTreeMap<ChunkKey, usize>,
    work: BTreeMap<ChunkKey, Work>,
    failed: BTreeMap<ChunkKey, WorldError>,
    visible: BTreeSet<ChunkKey>,
    reserved: usize,
    in_flight: usize,
}

impl WorldPartition {
    pub fn new(
        grid: Grid,
        budget: StreamingBudget,
        layers: impl IntoIterator<Item = (Uuid, LayerState)>,
        chunks: impl IntoIterator<Item = ChunkSpec>,
    ) -> Result<Self, WorldError> {
        if budget.resident_bytes == 0
            || budget.max_in_flight == 0
            || budget.starts_per_tick == 0
            || budget.completions_per_tick == 0
        {
            return Err(WorldError::new(
                &WP_STREAM,
                "all streaming budgets must be positive",
            ));
        }
        let mut partition = Self {
            grid,
            budget,
            layers: BTreeMap::new(),
            rows: BTreeMap::new(),
            sizes: BTreeMap::new(),
            work: BTreeMap::new(),
            failed: BTreeMap::new(),
            visible: BTreeSet::new(),
            reserved: 0,
            in_flight: 0,
        };
        for (id, layer) in layers {
            if id.is_nil() || partition.layers.insert(id, layer).is_some() {
                return Err(WorldError::new(
                    &WP_STREAM,
                    format!("invalid or duplicate data layer {id}"),
                ));
            }
        }
        for ChunkSpec { key, bytes } in chunks {
            grid.bounds(key.cell)?;
            if bytes == 0
                || bytes > budget.resident_bytes
                || bytes > isize::MAX as usize
                || key
                    .layer
                    .is_some_and(|id| !partition.layers.contains_key(&id))
                || partition.sizes.insert(key, bytes).is_some()
            {
                return Err(WorldError::new(
                    &WP_STREAM,
                    format!("invalid or duplicate chunk {key:?} ({bytes} bytes)"),
                ));
            }
            partition
                .rows
                .entry(key.cell.x)
                .or_default()
                .entry(key.cell.z)
                .or_default()
                .push(key);
        }
        Ok(partition)
    }

    pub fn set_layer(&mut self, id: Uuid, state: LayerState) -> Result<(), WorldError> {
        let layer = self
            .layers
            .get_mut(&id)
            .ok_or_else(|| WorldError::new(&WP_STREAM, format!("unknown data layer {id}")))?;
        *layer = state;
        Ok(())
    }

    pub fn state(&self, key: ChunkKey) -> ChunkState {
        match self.work.get(&key) {
            Some(Work::Loading(_)) => ChunkState::Loading,
            Some(Work::Resident(_)) if self.visible.contains(&key) => ChunkState::Activated,
            Some(Work::Resident(_)) => ChunkState::Loaded,
            Some(Work::Unloading(_)) => ChunkState::Unloading,
            None if self.failed.contains_key(&key) => ChunkState::Failed,
            None => ChunkState::Unloaded,
        }
    }

    pub fn payload(&self, key: ChunkKey) -> Option<&[u8]> {
        match self.work.get(&key) {
            Some(Work::Resident(bytes)) => Some(bytes),
            _ => None,
        }
    }

    pub fn failure(&self, key: ChunkKey) -> Option<&WorldError> {
        self.failed.get(&key)
    }

    /// Clear a failed load after the caller has repaired its source or chosen to retry.
    pub fn retry(&mut self, key: ChunkKey) -> bool {
        self.failed.remove(&key).is_some()
    }

    /// Validate the source snapshot, apply a bounded number of completions, then schedule work.
    /// All methods on the I/O adapter used here must be nonblocking.
    pub fn tick(
        &mut self,
        sources: &[StreamingSource],
        io: &mut impl StreamIo,
    ) -> Result<TickReport, WorldError> {
        for source in sources {
            source.query_radius()?;
        }
        let mut report = TickReport::default();
        while report.completions < self.budget.completions_per_tick {
            let Some(completion) = io.poll() else { break };
            report.completions += 1;
            self.complete(completion, &mut report);
        }
        report.failures.sort_unstable_by_key(|(key, _)| *key);

        let mut ranked: Vec<_> = self.collect_demands(sources).into_iter().collect();
        ranked.sort_unstable_by(|(key_a, a), (key_b, b)| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| key_a.representation.cmp(&key_b.representation))
                .then_with(|| b.activate.cmp(&a.activate))
                .then_with(|| a.distance.total_cmp(&b.distance))
                .then_with(|| key_a.cmp(key_b))
        });
        let mut available = self.budget.resident_bytes;
        ranked.retain(|(key, _)| {
            let bytes = self.sizes[key];
            if bytes > available {
                report.skipped_for_budget += 1;
                return false;
            }
            available -= bytes;
            true
        });
        let targets: BTreeSet<_> = ranked.iter().map(|(key, _)| *key).collect();
        let evict: Vec<_> = self
            .work
            .iter()
            .filter_map(|(&key, work)| {
                (matches!(work, Work::Resident(_)) && !targets.contains(&key)).then_some(key)
            })
            .collect();
        for key in evict {
            if !self.can_start(&report) {
                break;
            }
            let Some(Work::Resident(payload)) = self.work.remove(&key) else {
                unreachable!()
            };
            let request = Request::new(self.spec(key), Some(payload));
            let token = Arc::clone(&request.token);
            if let Err(request) = io.submit(request) {
                self.work.insert(
                    key,
                    Work::Resident(request.payload.expect("rejected unload")),
                );
                report.io_backpressure = true;
                break;
            }
            self.work.insert(key, Work::Unloading(token));
            self.in_flight += 1;
            report.starts += 1;
        }
        for &(key, _) in &ranked {
            if !self.can_start(&report) {
                break;
            }
            let spec = self.spec(key);
            if self.work.contains_key(&key)
                || spec.bytes > self.budget.resident_bytes - self.reserved
            {
                continue;
            }
            let request = Request::new(spec, None);
            let token = Arc::clone(&request.token);
            if io.submit(request).is_err() {
                report.io_backpressure = true;
                break;
            }
            self.work.insert(key, Work::Loading(token));
            self.reserved += spec.bytes;
            self.in_flight += 1;
            report.starts += 1;
        }

        let mut visible: BTreeSet<_> = ranked
            .into_iter()
            .filter_map(|(key, demand)| {
                (demand.activate && self.payload(key).is_some()).then_some(key)
            })
            .collect();
        let hidden_proxies: Vec<_> = visible
            .iter()
            .filter_map(|key| {
                (key.representation == Representation::Detail).then_some(ChunkKey {
                    representation: Representation::Proxy,
                    ..*key
                })
            })
            .collect();
        for proxy in hidden_proxies {
            visible.remove(&proxy);
        }
        report
            .added
            .extend(visible.difference(&self.visible).copied());
        report
            .removed
            .extend(self.visible.difference(&visible).copied());
        self.visible = visible;
        report.reserved_bytes = self.reserved;
        report.in_flight = self.in_flight;
        Ok(report)
    }

    fn spec(&self, key: ChunkKey) -> ChunkSpec {
        ChunkSpec {
            key,
            bytes: self.sizes[&key],
        }
    }

    fn can_start(&self, report: &TickReport) -> bool {
        !report.io_backpressure
            && report.starts < self.budget.starts_per_tick
            && self.in_flight < self.budget.max_in_flight
    }

    fn complete(&mut self, completion: Completion, report: &mut TickReport) {
        let key = completion.key;
        let token = match (self.work.get(&key), &completion.loaded) {
            (Some(Work::Loading(token)), Some(_)) | (Some(Work::Unloading(token)), None) => token,
            _ => {
                report.stale_completions += 1;
                return;
            }
        };
        if !Arc::ptr_eq(token, &completion.token) {
            report.stale_completions += 1;
            return;
        }
        let bytes = self.sizes[&key];
        self.in_flight -= 1;
        self.work.remove(&key);
        if let Some(loaded) = completion.loaded {
            let failure = match loaded {
                Ok(payload) if payload.len() == bytes => {
                    self.work.insert(key, Work::Resident(payload));
                    return;
                }
                Ok(payload) => format!("expected {bytes} bytes, got {}", payload.len()),
                Err(message) => message,
            };
            let error = WorldError::new(&WP_CELL_IO, format!("{key:?}: {failure}"));
            self.failed.insert(key, error.clone());
            report.failures.push((key, error));
        }
        self.reserved -= bytes;
    }

    fn collect_demands(&self, sources: &[StreamingSource]) -> BTreeMap<ChunkKey, Demand> {
        let mut demands = BTreeMap::<ChunkKey, Demand>::new();
        for source in sources {
            let radius = source.query_radius().expect("validated source");
            let [x, _, z] = source.position.0;
            let min_x = self.grid.index(x - radius).saturating_sub(1);
            let max_x = self.grid.index(x + radius);
            let min_z = self.grid.index(z - radius).saturating_sub(1);
            let max_z = self.grid.index(z + radius);
            for row in self.rows.range(min_x..=max_x).map(|(_, row)| row) {
                for keys in row.range(min_z..=max_z).map(|(_, keys)| keys) {
                    let [[lo_x, lo_z], [hi_x, hi_z]] =
                        self.grid.bounds(keys[0].cell).expect("validated cell");
                    let distance = (x - x.clamp(lo_x, hi_x)).hypot(z - z.clamp(lo_z, hi_z));
                    for &key in keys {
                        if self.failed.contains_key(&key) {
                            continue;
                        }
                        let layer = key
                            .layer
                            .map_or(LayerState::Activated, |id| self.layers[&id]);
                        if layer == LayerState::Unloaded {
                            continue;
                        }
                        let activate = source.target == SourceTarget::Activate
                            && layer == LayerState::Activated;
                        let retain = matches!(
                            self.work.get(&key),
                            Some(Work::Loading(_) | Work::Resident(_))
                        );
                        let range = match key.representation {
                            Representation::Detail if retain => source.retain_radius,
                            Representation::Detail => source.load_radius,
                            Representation::Proxy if activate => {
                                let Some(mut radius) = source.proxy_radius else {
                                    continue;
                                };
                                if retain {
                                    radius += source.retain_radius - source.load_radius;
                                }
                                radius
                            }
                            Representation::Proxy => continue,
                        };
                        if distance > range {
                            continue;
                        }
                        demands
                            .entry(key)
                            .and_modify(|demand| {
                                demand.activate |= activate;
                                if source.priority > demand.priority
                                    || (source.priority == demand.priority
                                        && distance < demand.distance)
                                {
                                    demand.priority = source.priority;
                                    demand.distance = distance;
                                }
                            })
                            .or_insert(Demand {
                                priority: source.priority,
                                distance,
                                activate,
                            });
                    }
                }
            }
        }
        demands
    }
}
