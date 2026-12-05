use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, FractureAsset, LIMIT, MAX_OPERATIONS, SETTINGS};

/// All durations are integer calls to [`Destruction::advance`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebrisPolicy {
    pub sleep_linear_speed: f64,
    pub sleep_angular_speed: f64,
    pub sleep_quiet_ticks: u32,
    pub remove_asleep_ticks: Option<u32>,
    pub max_age_ticks: Option<u32>,
}

impl Default for DebrisPolicy {
    fn default() -> Self {
        Self {
            sleep_linear_speed: 0.05,
            sleep_angular_speed: 0.1,
            sleep_quiet_ticks: 30,
            remove_asleep_ticks: None,
            max_age_ticks: None,
        }
    }
}

impl DebrisPolicy {
    pub(crate) fn validate(self, code: &'static str) -> Result<(), Error> {
        if !nonnegative(self.sleep_linear_speed)
            || !nonnegative(self.sleep_angular_speed)
            || self.sleep_quiet_ticks == 0
            || self.remove_asleep_ticks == Some(0)
            || self.max_age_ticks == Some(0)
        {
            return Err(Error::new(code, "invalid debris speed or tick limit"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Strain {
    Bond {
        id: usize,
        amount: f64,
    },
    /// Applies the amount to each bond between distinct immediate children of this cluster.
    Cluster {
        id: usize,
        amount: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub island: usize,
    pub linear_speed: f64,
    pub angular_speed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebrisEvent {
    Slept(usize),
    Woke(usize),
    Removed(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreakReport {
    pub broken_bonds: Vec<usize>,
    pub splits: Vec<Split>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub previous: usize,
    pub replacement: Vec<usize>,
}

/// A rigid island's rest geometry IDs and lifecycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Island {
    pieces: Vec<usize>,
    debris: Option<Debris>,
}

impl Island {
    /// The smallest live piece ID in this island.
    pub fn id(&self) -> usize {
        self.pieces[0]
    }

    pub fn pieces(&self) -> &[usize] {
        &self.pieces
    }

    pub fn is_debris(&self) -> bool {
        self.debris.is_some()
    }

    pub fn is_sleeping(&self) -> bool {
        self.debris.is_some_and(|state| state.asleep_ticks != 0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Debris {
    age: u32,
    quiet_ticks: u32,
    asleep_ticks: u32,
}

/// Mutable state for one instance of a shared fracture asset.
///
/// The caller owns body transforms, impacts and collision. Split and debris events identify
/// which bodies to replace, sleep, wake or remove.
pub struct Destruction<'a> {
    asset: &'a FractureAsset,
    owners: Vec<Vec<usize>>,
    strain: Vec<f64>,
    retired: Vec<bool>,
    islands: BTreeMap<usize, Island>,
}

impl<'a> Destruction<'a> {
    pub fn new(asset: &'a FractureAsset) -> Self {
        let mut state = Self {
            asset,
            owners: asset.hierarchy().bond_owners(asset.bonds()),
            strain: vec![0.0; asset.bonds().len()],
            retired: vec![false; asset.pieces().len()],
            islands: BTreeMap::new(),
        };
        state.islands = state
            .components()
            .into_iter()
            .map(|(id, pieces)| {
                (
                    id,
                    Island {
                        pieces,
                        debris: None,
                    },
                )
            })
            .collect();
        state
    }

    pub fn islands(&self) -> impl ExactSizeIterator<Item = &Island> {
        self.islands.values()
    }

    pub fn island(&self, id: usize) -> Option<&Island> {
        self.islands.get(&id)
    }

    pub fn bond_strain(&self, id: usize) -> Option<f64> {
        self.strain.get(id).copied()
    }

    /// Accumulates a batch atomically and rebuilds islands once if any bonds break.
    pub fn apply_strain(&mut self, loads: &[Strain]) -> Result<BreakReport, Error> {
        let mut pending = BTreeMap::<usize, f64>::new();
        let mut work = 0_usize;
        for load in loads {
            let (ids, amount) = match load {
                Strain::Bond { id, amount } => {
                    if *id >= self.strain.len() {
                        return Err(Error::new(SETTINGS, "unknown strain bond"));
                    }
                    (std::slice::from_ref(id), *amount)
                }
                Strain::Cluster { id, amount } => {
                    let ids = self
                        .owners
                        .get(*id)
                        .ok_or_else(|| Error::new(SETTINGS, "unknown strain cluster"))?;
                    (ids.as_slice(), *amount)
                }
            };
            if !nonnegative(amount) {
                return Err(Error::new(
                    SETTINGS,
                    "strain must be finite and nonnegative",
                ));
            }
            work = work.saturating_add(1 + ids.len());
            if work > MAX_OPERATIONS {
                return Err(Error::new(LIMIT, "strain batch exceeds the work limit"));
            }
            for &id in ids {
                let bond = self.asset.bonds()[id];
                if self.strain[id] < bond.threshold
                    && !bond.pieces.iter().any(|&piece| self.retired[piece])
                {
                    let strain = pending.entry(id).or_insert(self.strain[id]);
                    *strain = (*strain + amount).min(bond.threshold);
                }
            }
        }

        let mut report = BreakReport::default();
        for (id, strain) in pending {
            self.strain[id] = strain;
            if strain == self.asset.bonds()[id].threshold {
                report.broken_bonds.push(id);
            }
        }
        if report.broken_bonds.is_empty() {
            return Ok(report);
        }

        let components = self.components();
        let mut new_owner = vec![0; self.retired.len()];
        for (&id, pieces) in &components {
            for &piece in pieces {
                new_owner[piece] = id;
            }
        }
        let mut islands = BTreeMap::new();
        for (id, previous) in std::mem::take(&mut self.islands) {
            if components[&id].len() == previous.pieces.len() {
                islands.insert(id, previous);
                continue;
            }
            let mut replacement: Vec<_> = previous
                .pieces
                .iter()
                .map(|&piece| new_owner[piece])
                .collect();
            replacement.sort_unstable();
            replacement.dedup();
            for &next in &replacement {
                islands.insert(
                    next,
                    Island {
                        pieces: components[&next].clone(),
                        // Splitting must not extend a debris body's maximum lifetime.
                        debris: Some(Debris {
                            age: previous.debris.map_or(0, |state| state.age),
                            ..Debris::default()
                        }),
                    },
                );
            }
            report.splits.push(Split {
                previous: id,
                replacement,
            });
        }
        self.islands = islands;
        Ok(report)
    }

    /// Advances one fixed tick. Quiet motion must be supplied for each tick of the sleep delay.
    pub fn advance(&mut self, motions: &[Motion]) -> Result<Vec<DebrisEvent>, Error> {
        let mut samples = BTreeMap::new();
        let policy = self.asset.debris_policy();
        for motion in motions {
            if !self.islands.contains_key(&motion.island)
                || !nonnegative(motion.linear_speed)
                || !nonnegative(motion.angular_speed)
            {
                return Err(Error::new(
                    SETTINGS,
                    "motion requires a live island and finite nonnegative speeds",
                ));
            }
            let quiet = motion.linear_speed <= policy.sleep_linear_speed
                && motion.angular_speed <= policy.sleep_angular_speed;
            if samples.insert(motion.island, quiet).is_some() {
                return Err(Error::new(SETTINGS, "duplicate island motion"));
            }
        }
        let mut events = Vec::new();
        self.islands.retain(|&id, island| {
            let Some(state) = &mut island.debris else {
                return true;
            };
            state.age = state.age.saturating_add(1);
            if policy.max_age_ticks.is_some_and(|max| state.age >= max) {
                events.push(DebrisEvent::Removed(id));
                for &piece in &island.pieces {
                    self.retired[piece] = true;
                }
                return false;
            }

            let was_asleep = state.asleep_ticks != 0;
            match samples.get(&id) {
                Some(true) => state.quiet_ticks = state.quiet_ticks.saturating_add(1),
                Some(false) => state.quiet_ticks = 0,
                None if !was_asleep => state.quiet_ticks = 0,
                None => {}
            }
            if state.quiet_ticks >= policy.sleep_quiet_ticks {
                state.asleep_ticks = state.asleep_ticks.saturating_add(1);
                if policy
                    .remove_asleep_ticks
                    .is_some_and(|max| state.asleep_ticks >= max)
                {
                    events.push(DebrisEvent::Removed(id));
                    for &piece in &island.pieces {
                        self.retired[piece] = true;
                    }
                    return false;
                }
                if !was_asleep {
                    events.push(DebrisEvent::Slept(id));
                }
            } else if was_asleep {
                state.asleep_ticks = 0;
                events.push(DebrisEvent::Woke(id));
            }
            true
        });
        Ok(events)
    }

    fn components(&self) -> BTreeMap<usize, Vec<usize>> {
        let mut roots: Vec<_> = (0..self.retired.len()).collect();
        for (id, bond) in self.asset.bonds().iter().enumerate() {
            let [a, b] = bond.pieces;
            if self.strain[id] < bond.threshold && !self.retired[a] && !self.retired[b] {
                let (a, b) = (root(&mut roots, a), root(&mut roots, b));
                roots[a.max(b)] = a.min(b);
            }
        }
        let mut components = BTreeMap::<usize, Vec<usize>>::new();
        for (piece, retired) in self.retired.iter().enumerate() {
            if !retired {
                components
                    .entry(root(&mut roots, piece))
                    .or_default()
                    .push(piece);
            }
        }
        components
    }
}

fn nonnegative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

fn root(roots: &mut [usize], mut piece: usize) -> usize {
    while roots[piece] != piece {
        roots[piece] = roots[roots[piece]];
        piece = roots[piece];
    }
    piece
}
