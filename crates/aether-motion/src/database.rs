use crate::features::{facing, RootTransform};
use crate::{ClipFrame, FeatureSchema, MotionError, TrajectorySample};
use aether_diag::codes::{MM_CLIP, MM_QUERY};
use glam::DQuat;

/// Uniformly sampled clip. A looping clip includes its cycle endpoint as the last
/// frame. That frame defines cycle root motion and is never a search candidate.
#[derive(Clone, Copy, Debug)]
pub struct Clip<'a> {
    pub id: u32,
    pub sample_interval: f32,
    pub looping: bool,
    /// Additive cost in weighted, normalized squared-distance units. Lower is preferred.
    pub cost_bias: f32,
    pub frames: &'a [ClipFrame<'a>],
}

/// Stable identity of a sample in a caller-owned clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PoseId {
    pub clip: u32,
    pub frame: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseMatch {
    pub pose: PoseId,
    pub time_seconds: f64,
    pub feature_cost: f64,
    pub cost: f64,
}

/// Two successive evaluated poses and the desired root trajectory in schema order.
#[derive(Clone, Copy, Debug)]
pub struct PoseQuery<'a> {
    pub previous: ClipFrame<'a>,
    pub current: ClipFrame<'a>,
    pub delta_seconds: f32,
    pub trajectory: &'a [TrajectorySample],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SearchOptions {
    /// The indexed pose that playback would continue into this tick, if available.
    pub continuing_pose: Option<PoseId>,
    /// Signed cost added only to that pose. Negative values favor continuation.
    pub continuing_cost_bias: f32,
}

/// Caller-owned storage. Reuse one per character or search worker.
#[derive(Debug, Default)]
pub struct SearchScratch {
    row: Vec<f64>,
}

/// Immutable, exact KD-tree over normalized pose and trajectory features.
#[derive(Debug)]
pub struct PoseDatabase {
    schema: FeatureSchema,
    poses: Vec<IndexedPose>,
    rows: Vec<f64>,
    normalization: Vec<Normalization>,
    tree: Vec<Node>,
}

#[derive(Clone, Copy, Debug)]
struct IndexedPose {
    id: PoseId,
    time_seconds: f64,
    bias: f64,
}

#[derive(Clone, Copy, Debug)]
struct Normalization {
    mean: f64,
    scale: f64,
}

#[derive(Debug)]
struct Node {
    pose: usize,
    axis: usize,
    min_bias: f64,
}

impl PoseDatabase {
    pub fn build(schema: FeatureSchema, clips: &[Clip<'_>]) -> Result<Self, MotionError> {
        if clips.is_empty() {
            return Err(MotionError::new(&MM_CLIP, "provide at least one clip"));
        }
        let stride = schema.groups().map(|(width, _)| width).sum();
        let mut clips: Vec<_> = clips.iter().collect();
        clips.sort_unstable_by_key(|clip| clip.id);
        if clips.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err(MotionError::new(&MM_CLIP, "clip IDs must be unique"));
        }

        let mut poses = Vec::new();
        let mut rows = Vec::new();
        for clip in clips {
            index_clip(&schema, clip, &mut poses, &mut rows)?;
        }
        let normalization = fit_normalization(&schema, stride, &rows, poses.len());
        for row in rows.chunks_exact_mut(stride) {
            normalize(row, &normalization);
        }
        let mut tree: Vec<_> = (0..poses.len())
            .map(|pose| Node {
                pose,
                axis: 0,
                min_bias: poses[pose].bias,
            })
            .collect();
        build_tree(&mut tree, &poses, &rows, stride);
        Ok(Self {
            schema,
            poses,
            rows,
            normalization,
            tree,
        })
    }

    pub fn schema(&self) -> &FeatureSchema {
        &self.schema
    }

    pub fn pose_count(&self) -> usize {
        self.poses.len()
    }

    pub fn search(
        &self,
        query: PoseQuery<'_>,
        options: SearchOptions,
        scratch: &mut SearchScratch,
    ) -> Result<PoseMatch, MotionError> {
        if !query.delta_seconds.is_finite()
            || query.delta_seconds <= 0.0
            || !query.previous.is_valid(&self.schema)
            || !query.current.is_valid(&self.schema)
            || !options.continuing_cost_bias.is_finite()
            || query.trajectory.len() != self.schema.trajectory.len()
            || query.trajectory.iter().any(|sample| {
                !sample.position.is_finite()
                    || !sample.facing.is_finite()
                    || (sample.facing.as_dvec2().length_squared() - 1.0).abs() > 1.0e-4
            })
        {
            return Err(MotionError::new(&MM_QUERY, "provide valid pose frames, a positive finite timestep, finite bias and one finite trajectory sample with unit facing per schema offset"));
        }
        let row = &mut scratch.row;
        row.clear();
        append_bones(
            &self.schema,
            query.previous,
            query.current,
            RootTransform::IDENTITY,
            f64::from(query.delta_seconds),
            row,
        );
        for sample in query.trajectory {
            row.extend(sample.position.as_dvec2().to_array());
            row.extend(sample.facing.as_dvec2().normalize().to_array());
        }
        normalize(row, &self.normalization);

        // Score continuation once with its adjusted cost. The tree bounds then use only static biases.
        let continuing = options
            .continuing_pose
            .and_then(|id| self.poses.binary_search_by_key(&id, |pose| pose.id).ok());
        let seed = continuing.unwrap_or(0);
        let mut best = self.score(seed, row);
        if continuing.is_some() {
            best.cost += f64::from(options.continuing_cost_bias);
        }
        self.visit(&self.tree, row, seed, 0.0, &mut best);
        Ok(best)
    }

    fn score(&self, index: usize, query: &[f64]) -> PoseMatch {
        let pose = self.poses[index];
        let feature_cost = self.rows[index * query.len()..][..query.len()]
            .iter()
            .zip(query)
            .map(|(value, target)| {
                let delta = target - value;
                delta * delta
            })
            .sum::<f64>();
        PoseMatch {
            pose: pose.id,
            time_seconds: pose.time_seconds,
            feature_cost,
            cost: feature_cost + pose.bias,
        }
    }

    fn visit(&self, tree: &[Node], query: &[f64], seed: usize, bound: f64, best: &mut PoseMatch) {
        let (left, rest) = tree.split_at(tree.len() / 2);
        let Some((node, right)) = rest.split_first() else {
            return;
        };
        if bound + node.min_bias > best.cost {
            return;
        }
        if node.pose != seed {
            let candidate = self.score(node.pose, query);
            if candidate.cost < best.cost
                || (candidate.cost == best.cost && candidate.pose < best.pose)
            {
                *best = candidate;
            }
        }
        let delta = query[node.axis] - self.rows[node.pose * query.len() + node.axis];
        let (near, far) = if delta <= 0.0 {
            (left, right)
        } else {
            (right, left)
        };
        self.visit(near, query, seed, bound, best);
        self.visit(far, query, seed, bound.max(delta * delta), best);
    }
}

fn index_clip(
    schema: &FeatureSchema,
    clip: &Clip<'_>,
    poses: &mut Vec<IndexedPose>,
    rows: &mut Vec<f64>,
) -> Result<(), MotionError> {
    let invalid = |detail| MotionError::new(&MM_CLIP, format!("clip {}: {detail}", clip.id));
    if clip.frames.len() < 2
        || u32::try_from(clip.frames.len() - 1).is_err()
        || !clip.sample_interval.is_finite()
        || clip.sample_interval <= 0.0
        || !clip.cost_bias.is_finite()
    {
        return Err(invalid(
            "need at least two frames, a positive finite sample interval and a finite bias",
        ));
    }
    if clip.frames.iter().any(|frame| !frame.is_valid(schema)) {
        return Err(invalid(
            "each frame needs a finite root and all selected joint positions",
        ));
    }
    let step = f64::from(clip.sample_interval);
    let offsets: Vec<_> = schema
        .trajectory
        .iter()
        .map(|channel| f64::from(channel.seconds) / step)
        .collect();
    let end = clip.frames.len() - 1;
    let horizon = offsets.last().copied().unwrap_or(0.0);
    if horizon + end as f64 >= (1u64 << 52) as f64 {
        return Err(invalid(
            "the sample interval is too small for the trajectory horizon",
        ));
    }
    let start_root = RootTransform::from(clip.frames[0].root);
    let end_root = RootTransform::from(clip.frames[end].root);
    let cycle = end_root.then(start_root.inverse());
    let needs_history = schema.bones.iter().any(|bone| bone.velocity_weight > 0.0);
    let first_candidate = usize::from(!clip.looping && needs_history);
    let last_exclusive = if clip.looping { end } else { end + 1 };
    let initial_count = poses.len();
    for frame in first_candidate..last_exclusive {
        let available = (end - frame) as f64;
        if !clip.looping && horizon - available > horizon * f64::from(f32::EPSILON) {
            break;
        }
        let current = clip.frames[frame];
        let (previous, previous_cycle) = if frame == 0 && clip.looping {
            (clip.frames[end - 1], cycle.inverse())
        } else {
            (
                clip.frames[frame.saturating_sub(1)],
                RootTransform::IDENTITY,
            )
        };
        append_bones(schema, previous, current, previous_cycle, step, rows);

        let root = RootTransform::from(current.root);
        let inverse_rotation = DQuat::from_rotation_y(-root.yaw);
        for &offset in &offsets {
            let time = frame as f64 + offset;
            let (loops, phase) = if clip.looping {
                ((time / end as f64).floor() as u64, time % end as f64)
            } else {
                (0, time.min(end as f64))
            };
            let left = phase.floor() as usize;
            let a = RootTransform::from(clip.frames[left].root);
            let b = RootTransform::from(clip.frames[(left + 1).min(end)].root);
            let future = cycle
                .repeat(loops)
                .then(a.interpolate(b, phase - left as f64));
            let displacement = inverse_rotation * (future.position - root.position);
            rows.extend([displacement.x, displacement.z]);
            rows.extend(facing(future.yaw - root.yaw).to_array());
        }
        poses.push(IndexedPose {
            id: PoseId {
                clip: clip.id,
                frame: frame as u32,
            },
            time_seconds: frame as f64 * step,
            bias: f64::from(clip.cost_bias),
        });
    }
    if poses.len() == initial_count {
        return Err(invalid(
            "no frame has the required pose history and future trajectory",
        ));
    }
    Ok(())
}

fn append_bones(
    schema: &FeatureSchema,
    previous: ClipFrame<'_>,
    current: ClipFrame<'_>,
    previous_cycle: RootTransform,
    dt: f64,
    row: &mut Vec<f64>,
) {
    let origin = current.root.position.as_dvec3();
    let inverse_rotation = DQuat::from_rotation_y(-RootTransform::from(current.root).yaw);
    let previous_rotation = DQuat::from_rotation_y(previous_cycle.yaw);
    for bone in &schema.bones {
        let now = current.bone_positions[bone.joint].as_dvec3();
        let before = previous_cycle.position
            + previous_rotation * previous.bone_positions[bone.joint].as_dvec3();
        row.extend((inverse_rotation * (now - origin)).to_array());
        row.extend((inverse_rotation * ((now - before) / dt)).to_array());
    }
}

fn fit_normalization(
    schema: &FeatureSchema,
    stride: usize,
    rows: &[f64],
    count: usize,
) -> Vec<Normalization> {
    // Welford's algorithm keeps low-variance channels stable with a large offset.
    let mut stats = vec![(0.0, 0.0); stride];
    for (index, row) in rows.chunks_exact(stride).enumerate() {
        for (&value, (mean, m2)) in row.iter().zip(&mut stats) {
            let delta = value - *mean;
            *mean += delta / (index + 1) as f64;
            *m2 += delta * (value - *mean);
        }
    }
    let mut groups = stats.as_slice();
    let mut output = Vec::with_capacity(stride);
    for (width, weight) in schema.groups() {
        let (group, rest) = groups.split_at(width);
        groups = rest;
        let variance = group.iter().map(|(_, m2)| m2).sum::<f64>() / count as f64 / width as f64;
        let scale = f64::from(weight).sqrt() / variance.sqrt().max(1.0e-6);
        output.extend(group.iter().map(|&(mean, _)| Normalization { mean, scale }));
    }
    output
}

fn normalize(row: &mut [f64], normalization: &[Normalization]) {
    for (value, stats) in row.iter_mut().zip(normalization) {
        *value = (*value - stats.mean) * stats.scale;
    }
}

fn build_tree(tree: &mut [Node], poses: &[IndexedPose], rows: &[f64], stride: usize) -> f64 {
    if tree.is_empty() {
        return f64::INFINITY;
    }
    if tree.len() == 1 {
        return tree[0].min_bias;
    }
    let mut axis = 0;
    let mut widest = -1.0;
    for dimension in 0..stride {
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for node in &*tree {
            let value = rows[node.pose * stride + dimension];
            min = min.min(value);
            max = max.max(value);
        }
        if max - min > widest {
            axis = dimension;
            widest = max - min;
        }
    }
    let (left, node, right) = tree.select_nth_unstable_by(tree.len() / 2, |a, b| {
        rows[a.pose * stride + axis]
            .total_cmp(&rows[b.pose * stride + axis])
            .then(a.pose.cmp(&b.pose))
    });
    node.axis = axis;
    node.min_bias = poses[node.pose]
        .bias
        .min(build_tree(left, poses, rows, stride))
        .min(build_tree(right, poses, rows, stride));
    node.min_bias
}

#[cfg(test)]
mod tests;
