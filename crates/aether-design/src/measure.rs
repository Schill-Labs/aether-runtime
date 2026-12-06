//! Jump, step, and slope checks. The grid navmesh is used when the level is one storey.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use aether_core::GridNav;
use aether_diag::codes::{
    LVL_CEILING, LVL_CORRIDOR, LVL_COVER, LVL_DOOR, LVL_OBJECTIVE, LVL_PACING, LVL_SIGHT,
    LVL_SPAWN, LVL_TIME, LVL_UNREACHABLE,
};
use aether_diag::Diagnostic;
use serde_json::json;

use crate::brief::{LevelBrief, LinkKind, TravelSpeed};
use crate::scene::{box_bounds, GreyboxScene, LayoutEntry};

pub const WALL_T: f32 = 0.2;
pub const TREAD_M: f32 = 0.3;
pub const PACING_SPIKE: f32 = 0.75;

#[derive(Clone, Debug, serde::Serialize)]
pub struct PacePoint {
    pub id: String,
    pub space: String,
    pub intensity: f32,
    pub t_s: f32,
}

#[derive(Clone, Debug)]
pub struct Assessment {
    pub diagnostics: Vec<Diagnostic>,
    pub critical_path_s: Option<f32>,
    pub navmesh: &'static str,
    pub pacing: Vec<PacePoint>,
    pub sightlines: BTreeMap<String, f32>,
}

pub fn stair_steps(rise: f32, step: f32) -> u32 {
    let rise = rise.abs();
    if !(rise.is_finite() && step.is_finite() && step > 0.0) {
        return 1;
    }
    let mut steps = 1u32;
    while steps < 128 && rise / steps as f32 > step + 1.0e-4 {
        steps += 1;
    }
    steps
}

pub fn stair_run(rise: f32, step: f32) -> f32 {
    stair_steps(rise, step) as f32 * TREAD_M
}

pub fn link_traversable(
    kind: LinkKind,
    rise: f32,
    gap: f32,
    depth_a: f32,
    depth_b: f32,
    brief: &LevelBrief,
) -> bool {
    let m = &brief.metrics;
    let rise = rise.abs();
    let gap = gap.max(0.0);
    let step_up = rise <= m.step_height + 0.02;
    match kind {
        LinkKind::Door => {
            step_up || (rise <= m.jump_height + 0.02 && gap <= m.jump_distance + 0.02)
        }
        LinkKind::Jump => rise <= m.jump_height + 0.02 && gap <= m.jump_distance + 0.02,
        LinkKind::Stairs => step_up || stair_fits(rise, m.step_height, depth_a, depth_b),
        LinkKind::Ramp => step_up || ramp_fits(rise, m.max_slope_deg, depth_a, depth_b),
    }
}

fn stair_fits(rise: f32, step: f32, depth_a: f32, depth_b: f32) -> bool {
    let riser = rise / stair_steps(rise, step) as f32;
    riser <= step + 1.0e-3 && stair_run(rise, step) + 0.8 <= depth_a.min(depth_b)
}

fn ramp_fits(rise: f32, slope_deg: f32, depth_a: f32, depth_b: f32) -> bool {
    let tan = slope_deg.to_radians().tan();
    if tan < 1.0e-4 {
        return false;
    }
    rise / tan + 0.5 <= depth_a.min(depth_b)
}

struct Room<'a> {
    layout: &'a LayoutEntry,
}

impl Room<'_> {
    fn x(&self) -> f32 {
        self.layout.position[0]
    }
    fn y(&self) -> f32 {
        self.layout.position[1]
    }
    fn z(&self) -> f32 {
        self.layout.position[2]
    }
    fn sx(&self) -> f32 {
        self.layout.size[0]
    }
    fn sy(&self) -> f32 {
        self.layout.size[1]
    }
    fn sz(&self) -> f32 {
        self.layout.size[2]
    }
}

pub fn assess(brief: &LevelBrief, scene: &GreyboxScene) -> Assessment {
    let rooms = scene
        .layout
        .iter()
        .map(|layout| (layout.id.clone(), Room { layout }))
        .collect::<BTreeMap<_, _>>();
    let mut diags = Vec::new();

    for room in rooms.values() {
        let need = if room.layout.crouch {
            brief.metrics.crouch_height
        } else {
            brief.metrics.capsule_height
        };
        if room.sy() + 1.0e-3 < need {
            diags.push(
                Diagnostic::new(
                    &LVL_CEILING,
                    format!(
                        "space '{}' ceiling {:.2} m is under the {:.2} m headroom",
                        room.layout.id,
                        room.sy(),
                        need
                    ),
                )
                .with_span(room.layout.id.clone())
                .with_fix_args(json!({"space": room.layout.id, "have": room.sy(), "need": need})),
            );
        }
        if matches!(room.layout.kind.as_str(), "corridor" | "choke") {
            let clear = room.sx().min(room.sz()) - 2.0 * WALL_T;
            let need_w = brief.metrics.capsule_radius * 2.0;
            if clear + 1.0e-3 < need_w {
                diags.push(
                    Diagnostic::new(
                        &LVL_CORRIDOR,
                        format!(
                            "space '{}' interior {:.2} m is under the {:.2} m capsule",
                            room.layout.id, clear, need_w
                        ),
                    )
                    .with_span(room.layout.id.clone())
                    .with_fix_args(json!({"space": room.layout.id, "have": clear, "need": need_w})),
                );
            }
        }
    }

    let mut edges: BTreeMap<(String, String), bool> = BTreeMap::new();
    for opening in &scene.openings {
        let Some(a) = rooms.get(&opening.from) else {
            continue;
        };
        let Some(b) = rooms.get(&opening.to) else {
            continue;
        };
        let kind = parse_kind(&opening.kind);
        let gap = planar_gap(a, b);
        let ok = link_traversable(kind, b.y() - a.y(), gap, a.sz(), b.sz(), brief);
        edges.insert((opening.from.clone(), opening.to.clone()), ok);
        edges.insert((opening.to.clone(), opening.from.clone()), ok);
        let need_h = headroom(brief, a.layout.crouch || b.layout.crouch);
        let need_w = brief.metrics.capsule_radius * 2.0;
        if opening.width + 1.0e-3 < need_w || opening.height + 1.0e-3 < need_h {
            diags.push(
                Diagnostic::new(
                    &LVL_DOOR,
                    format!(
                        "opening {}→{} is {:.2}×{:.2} m, capsule needs {:.2}×{:.2} m",
                        opening.from, opening.to, opening.width, opening.height, need_w, need_h
                    ),
                )
                .with_span(opening.id.clone())
                .with_fix_args(json!({
                    "width": opening.width,
                    "height": opening.height,
                    "need_width": need_w,
                    "need_height": need_h
                })),
            );
        }
    }

    let start = player_space(brief)
        .unwrap_or_else(|| brief.paths.critical.first().cloned().unwrap_or_default());
    let reachable = bfs(&start, &edges, rooms.keys().cloned().collect());
    let mut unreachable: Vec<_> = rooms
        .keys()
        .filter(|id| !reachable.contains(id.as_str()))
        .cloned()
        .collect();
    unreachable.sort();
    for id in &unreachable {
        diags.push(
            Diagnostic::new(
                &LVL_UNREACHABLE,
                format!("space '{id}' has no traversable path from spawn"),
            )
            .with_span(id.clone())
            .with_fix_args(json!({"space": id})),
        );
    }
    for obj in &brief.objectives {
        if !reachable.contains(obj.space.as_str()) {
            diags.push(
                Diagnostic::new(
                    &LVL_OBJECTIVE,
                    format!(
                        "objective '{}' in '{}' is not reachable from spawn",
                        obj.id, obj.space
                    ),
                )
                .with_span(obj.id.clone())
                .with_fix_args(json!({"objective": obj.id, "space": obj.space})),
            );
        }
    }

    let speed = match brief.time_to_traverse.speed {
        TravelSpeed::Walk => brief.metrics.walk_speed,
        TravelSpeed::Sprint => brief.metrics.sprint_speed,
    };
    let mut critical_path_s = None;
    if let Some(message) = critical_time(brief, scene, &rooms, &edges, speed) {
        match message {
            Crit::Seconds(t) => {
                critical_path_s = Some(t);
                let over = t > brief.time_to_traverse.critical_s + 0.05;
                let under = brief
                    .time_to_traverse
                    .min_s
                    .is_some_and(|min_s| t + 0.05 < min_s);
                if over || under {
                    diags.push(
                        Diagnostic::new(
                            &LVL_TIME,
                            format!(
                                "critical path is {t:.2}s, target {:.2}s",
                                brief.time_to_traverse.critical_s
                            ),
                        )
                        .with_fix_args(json!({
                            "seconds": t,
                            "target": brief.time_to_traverse.critical_s,
                            "min": brief.time_to_traverse.min_s
                        })),
                    );
                }
            }
            Crit::Broken(msg) => {
                diags.push(Diagnostic::new(&LVL_TIME, msg));
            }
        }
    }

    let covers = cover_boxes(scene);
    cover_spacing(brief, &rooms, &covers, &mut diags);
    let sightlines = sightlines(brief, &rooms, &covers, &mut diags);
    spawn_safety(brief, scene, &covers, &rooms, &mut diags);
    let pacing = pacing(brief, scene, &rooms, &edges, speed, &mut diags);

    let navmesh = if rooms.is_empty() || !layout_fits(&rooms) {
        "unavailable"
    } else if !single_storey(brief, &rooms) {
        "skipped_vertical"
    } else if nav_blocks(brief, scene, &rooms, &covers) {
        "grid"
    } else {
        diags.push(Diagnostic::new(
            &LVL_OBJECTIVE,
            "navmesh has no walk from a player spawn to an objective",
        ));
        "grid_blocked"
    };

    Assessment {
        diagnostics: diags,
        critical_path_s,
        navmesh,
        pacing,
        sightlines,
    }
}

fn headroom(brief: &LevelBrief, crouch: bool) -> f32 {
    if crouch {
        brief.metrics.crouch_height
    } else {
        brief.metrics.capsule_height
    }
}

fn parse_kind(kind: &str) -> LinkKind {
    match kind {
        "stairs" => LinkKind::Stairs,
        "ramp" => LinkKind::Ramp,
        "jump" => LinkKind::Jump,
        _ => LinkKind::Door,
    }
}

fn planar_gap(a: &Room, b: &Room) -> f32 {
    let dx = (b.x() - a.x()).abs() - a.sx() * 0.5 - b.sx() * 0.5;
    let dz = (b.z() - a.z()).abs() - a.sz() * 0.5 - b.sz() * 0.5;
    if dx > dz {
        dx
    } else {
        dz
    }
}

fn player_space(brief: &LevelBrief) -> Option<String> {
    brief
        .spawns
        .iter()
        .find(|s| s.role == "player")
        .map(|s| s.space.clone())
}

fn bfs(
    start: &str,
    edges: &BTreeMap<(String, String), bool>,
    nodes: Vec<String>,
) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    if !nodes.iter().any(|id| id == start) {
        return seen;
    }
    let mut q = VecDeque::new();
    q.push_back(start.to_string());
    seen.insert(start.to_string());
    while let Some(id) = q.pop_front() {
        for other in &nodes {
            if seen.contains(other) {
                continue;
            }
            if edges.get(&(id.clone(), other.clone())) == Some(&true) {
                seen.insert(other.clone());
                q.push_back(other.clone());
            }
        }
    }
    seen
}

enum Crit {
    Seconds(f32),
    Broken(String),
}

fn critical_time(
    brief: &LevelBrief,
    scene: &GreyboxScene,
    rooms: &BTreeMap<String, Room>,
    edges: &BTreeMap<(String, String), bool>,
    speed: f32,
) -> Option<Crit> {
    if brief.paths.critical.is_empty() || speed <= 0.0 {
        return None;
    }
    for pair in brief.paths.critical.windows(2) {
        let ok = edges.get(&(pair[0].clone(), pair[1].clone())) == Some(&true);
        if !ok {
            return Some(Crit::Broken(format!(
                "critical path breaks between '{}' and '{}'",
                pair[0], pair[1]
            )));
        }
    }
    for id in &brief.paths.critical {
        if !rooms.contains_key(id) {
            return Some(Crit::Broken(format!(
                "critical path space '{id}' is missing from the layout"
            )));
        }
    }
    let spawn = scene
        .points
        .iter()
        .find(|p| p.role == "player")
        .map(|p| p.position);
    let last = brief.paths.critical.last().unwrap();
    let objective = scene
        .points
        .iter()
        .find(|p| p.role == "objective" && &p.space == last)
        .map(|p| p.position);
    let mut cursor = spawn.unwrap_or_else(|| {
        rooms
            .get(brief.paths.critical.first().unwrap())
            .unwrap()
            .layout
            .position
    });
    let mut length = 0.0f32;
    if brief.paths.critical.len() == 1 {
        if let Some(obj) = objective {
            length += dist3(cursor, obj);
        }
    } else {
        for id in brief.paths.critical.iter().skip(1) {
            let room = rooms.get(id).unwrap();
            let mut dest = room.layout.position;
            if id == last {
                if let Some(obj) = objective {
                    dest = obj;
                }
            }
            length += dist3(cursor, dest);
            cursor = dest;
        }
    }
    Some(Crit::Seconds(length / speed))
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

struct Cover {
    space: String,
    height: f32,
    min: [f32; 2],
    max: [f32; 2],
    center: [f32; 2],
}

fn cover_boxes(scene: &GreyboxScene) -> Vec<Cover> {
    let mut out = Vec::new();
    for brush in &scene.brushes {
        if brush.material != "greybox_cover" {
            continue;
        }
        let Some((lo, hi)) = box_bounds(brush) else {
            continue;
        };
        let space = scene
            .layout
            .iter()
            .find(|room| contains_xz(room, brush.position))
            .map(|room| room.id.clone())
            .unwrap_or_default();
        out.push(Cover {
            space,
            height: hi[1] - lo[1],
            min: [lo[0], lo[2]],
            max: [hi[0], hi[2]],
            center: [(lo[0] + hi[0]) * 0.5, (lo[2] + hi[2]) * 0.5],
        });
    }
    out
}

fn contains_xz(room: &LayoutEntry, p: [f32; 3]) -> bool {
    (p[0] - room.position[0]).abs() <= room.size[0] * 0.5 + 0.05
        && (p[2] - room.position[2]).abs() <= room.size[2] * 0.5 + 0.05
}

fn cover_spacing(
    brief: &LevelBrief,
    rooms: &BTreeMap<String, Room>,
    covers: &[Cover],
    diags: &mut Vec<Diagnostic>,
) {
    for room in rooms.values() {
        let pts: Vec<_> = covers
            .iter()
            .filter(|c| c.space == room.layout.id)
            .map(|c| c.center)
            .collect();
        if pts.len() < 2 {
            continue;
        }
        let mut nearest = f32::MAX;
        let mut farthest_nn = 0.0f32;
        for (i, a) in pts.iter().enumerate() {
            let mut best = f32::MAX;
            for (j, b) in pts.iter().enumerate() {
                if i == j {
                    continue;
                }
                best = best.min(dist2(*a, *b));
            }
            nearest = nearest.min(best);
            farthest_nn = farthest_nn.max(best);
        }
        if nearest + 1.0e-3 < brief.cover_spacing.min
            || farthest_nn > brief.cover_spacing.max + 1.0e-3
        {
            diags.push(
                Diagnostic::new(
                    &LVL_COVER,
                    format!(
                        "space '{}' cover spacing {:.2}..{:.2} m is outside {:.2}..{:.2} m",
                        room.layout.id,
                        nearest,
                        farthest_nn,
                        brief.cover_spacing.min,
                        brief.cover_spacing.max
                    ),
                )
                .with_span(room.layout.id.clone())
                .with_fix_args(json!({
                    "space": room.layout.id,
                    "nearest": nearest,
                    "farthest": farthest_nn
                })),
            );
        }
    }
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d0 = a[0] - b[0];
    let d1 = a[1] - b[1];
    (d0 * d0 + d1 * d1).sqrt()
}

fn sightlines(
    brief: &LevelBrief,
    rooms: &BTreeMap<String, Room>,
    covers: &[Cover],
    diags: &mut Vec<Diagnostic>,
) -> BTreeMap<String, f32> {
    let mut out = BTreeMap::new();
    for room in rooms.values() {
        let tall: Vec<_> = covers
            .iter()
            .filter(|c| c.space == room.layout.id && c.height >= 1.0)
            .collect();
        let open = (room.sx() * room.sx() + room.sz() * room.sz()).sqrt();
        let length = if tall.is_empty() {
            open
        } else {
            longest_gap(room, &tall).max(room.sx().min(room.sz()))
        };
        if length > brief.sightlines.max_m + 0.05 {
            diags.push(
                Diagnostic::new(
                    &LVL_SIGHT,
                    format!(
                        "space '{}' sightline {:.1} m exceeds {:.1} m",
                        room.layout.id, length, brief.sightlines.max_m
                    ),
                )
                .with_span(room.layout.id.clone())
                .with_fix_args(json!({"space": room.layout.id, "length": length, "max": brief.sightlines.max_m})),
            );
        }
        out.insert(room.layout.id.clone(), (length * 100.0).round() / 100.0);
    }
    out
}

fn longest_gap(room: &Room, covers: &[&Cover]) -> f32 {
    let along_x = room.sx() >= room.sz();
    let origin = if along_x { room.x() } else { room.z() };
    let half = if along_x { room.sx() } else { room.sz() } * 0.5;
    let short_origin = if along_x { room.z() } else { room.x() };
    let short_half = if along_x { room.sz() } else { room.sx() } * 0.25;
    let mut spans: Vec<(f32, f32)> = covers
        .iter()
        .filter(|c| {
            let cshort = if along_x { c.center[1] } else { c.center[0] };
            (cshort - short_origin).abs() <= short_half
        })
        .map(|c| {
            if along_x {
                (c.min[0], c.max[0])
            } else {
                (c.min[1], c.max[1])
            }
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let start = origin - half;
    let end = origin + half;
    let mut cursor = start;
    let mut best = 0.0f32;
    for (a, b) in spans {
        if a > cursor {
            best = best.max(a.min(end) - cursor);
        }
        cursor = cursor.max(b);
        if cursor >= end {
            break;
        }
    }
    if cursor < end {
        best = best.max(end - cursor);
    }
    best
}

fn spawn_safety(
    brief: &LevelBrief,
    scene: &GreyboxScene,
    covers: &[Cover],
    rooms: &BTreeMap<String, Room>,
    diags: &mut Vec<Diagnostic>,
) {
    let players: Vec<_> = scene.points.iter().filter(|p| p.role == "player").collect();
    let threats: Vec<_> = scene
        .points
        .iter()
        .filter(|p| {
            p.role != "player" && p.role != "objective" && p.role != "landmark" && p.role != "beat"
        })
        .collect();
    for player in &players {
        for threat in &threats {
            if (player.position[1] - threat.position[1]).abs() > 1.5 {
                continue;
            }
            let a = [player.position[0], player.position[2]];
            let b = [threat.position[0], threat.position[2]];
            let blocked = covers.iter().any(|c| {
                c.height >= 1.0 && segment_aabb(a, [b[0] - a[0], b[1] - a[1]], c.min, c.max)
            }) || ray_hits_wall(a, b, rooms, scene);
            if !blocked {
                diags.push(
                    Diagnostic::new(
                        &LVL_SPAWN,
                        format!("spawn '{}' can see '{}'", player.id, threat.id),
                    )
                    .with_span(player.id.clone())
                    .with_fix_args(json!({"from": player.id, "to": threat.id})),
                );
            }
        }
    }
    let _ = brief;
}

fn ray_hits_wall(
    a: [f32; 2],
    b: [f32; 2],
    rooms: &BTreeMap<String, Room>,
    scene: &GreyboxScene,
) -> bool {
    let steps = 24;
    for i in 1..steps {
        let t = i as f32 / steps as f32;
        let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let inside =
            rooms.values().any(|room| point_in_room(p, room)) || point_in_door(p, scene, rooms);
        if !inside {
            return true;
        }
    }
    false
}

fn point_in_room(p: [f32; 2], room: &Room) -> bool {
    (p[0] - room.x()).abs() <= room.sx() * 0.5 - WALL_T
        && (p[1] - room.z()).abs() <= room.sz() * 0.5 - WALL_T
}

fn point_in_door(p: [f32; 2], scene: &GreyboxScene, rooms: &BTreeMap<String, Room>) -> bool {
    scene.openings.iter().any(|op| {
        let Some(a) = rooms.get(&op.from) else {
            return false;
        };
        let Some(b) = rooms.get(&op.to) else {
            return false;
        };
        let (min, max) = door_rect(a, b, op.width);
        p[0] >= min[0] && p[0] <= max[0] && p[1] >= min[1] && p[1] <= max[1]
    })
}

fn door_rect(a: &Room, b: &Room, width: f32) -> ([f32; 2], [f32; 2]) {
    let dx = b.x() - a.x();
    let dz = b.z() - a.z();
    let half = width.max(0.4) * 0.5 + 0.15;
    if dx.abs() >= dz.abs() {
        let x = a.x() + a.sx() * 0.5 * dx.signum();
        let z = (a.z() + b.z()) * 0.5;
        ([x - 0.8, z - half], [x + 0.8, z + half])
    } else {
        let z = a.z() + a.sz() * 0.5 * dz.signum();
        let x = (a.x() + b.x()) * 0.5;
        ([x - half, z - 0.8], [x + half, z + 0.8])
    }
}

fn segment_aabb(p: [f32; 2], d: [f32; 2], min: [f32; 2], max: [f32; 2]) -> bool {
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    for i in 0..2 {
        if d[i].abs() < 1.0e-8 {
            if p[i] < min[i] || p[i] > max[i] {
                return false;
            }
        } else {
            let inv = 1.0 / d[i];
            let (mut ta, mut tb) = ((min[i] - p[i]) * inv, (max[i] - p[i]) * inv);
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            t0 = t0.max(ta);
            t1 = t1.min(tb);
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

fn pacing(
    brief: &LevelBrief,
    _scene: &GreyboxScene,
    rooms: &BTreeMap<String, Room>,
    edges: &BTreeMap<(String, String), bool>,
    speed: f32,
    diags: &mut Vec<Diagnostic>,
) -> Vec<PacePoint> {
    let start = player_space(brief).unwrap_or_default();
    let dist = distances(&start, rooms, edges);
    let mut out = Vec::new();
    for beat in &brief.beats {
        let meters = dist.get(&beat.space).copied().unwrap_or(-1.0);
        let t_s = if meters < 0.0 || speed <= 0.0 {
            -1.0
        } else {
            meters / speed
        };
        out.push(PacePoint {
            id: beat.id.clone(),
            space: beat.space.clone(),
            intensity: beat.intensity,
            t_s,
        });
    }
    for pair in out.windows(2) {
        if pair[0].t_s >= 0.0
            && pair[1].t_s >= 0.0
            && (pair[1].intensity - pair[0].intensity).abs() > PACING_SPIKE
        {
            diags.push(
                Diagnostic::new(
                    &LVL_PACING,
                    format!(
                        "beat '{}' jumps from {:.2} to {:.2}",
                        pair[1].id, pair[0].intensity, pair[1].intensity
                    ),
                )
                .with_span(pair[1].id.clone()),
            );
        }
    }
    out
}

fn distances(
    start: &str,
    rooms: &BTreeMap<String, Room>,
    edges: &BTreeMap<(String, String), bool>,
) -> BTreeMap<String, f32> {
    let mut best = BTreeMap::new();
    if !rooms.contains_key(start) {
        return best;
    }
    best.insert(start.to_string(), 0.0);
    let mut q = VecDeque::new();
    q.push_back(start.to_string());
    while let Some(id) = q.pop_front() {
        let here = *best.get(&id).unwrap();
        for other in rooms.keys() {
            if edges.get(&(id.clone(), other.clone())) != Some(&true) {
                continue;
            }
            let a = rooms.get(&id).unwrap();
            let b = rooms.get(other).unwrap();
            let step = dist3(a.layout.position, b.layout.position);
            let next = here + step;
            if best.get(other).is_none_or(|d| next + 1.0e-3 < *d) {
                best.insert(other.clone(), next);
                q.push_back(other.clone());
            }
        }
    }
    best
}

fn single_storey(brief: &LevelBrief, rooms: &BTreeMap<String, Room>) -> bool {
    let ys: Vec<f32> = rooms.values().map(|r| r.y()).collect();
    ys.iter()
        .all(|y| (y - ys[0]).abs() <= brief.metrics.step_height + 0.05)
}

fn layout_fits(rooms: &BTreeMap<String, Room>) -> bool {
    rooms.values().all(|r| {
        let reach_x = r.x().abs() + r.sx() * 0.5;
        let reach_z = r.z().abs() + r.sz() * 0.5;
        reach_x < 60.0 && reach_z < 60.0
    })
}

fn nav_blocks(
    brief: &LevelBrief,
    scene: &GreyboxScene,
    rooms: &BTreeMap<String, Room>,
    covers: &[Cover],
) -> bool {
    let size = 128usize;
    let mut nav = GridNav::new(size, 1.0);
    for cz in 0..size {
        for cx in 0..size {
            let p = nav.cell_to_world(cx, cz);
            let pt = [p.x, p.z];
            let walk = rooms.values().any(|room| point_in_room(pt, room))
                || point_in_door(pt, scene, rooms);
            let covered = covers.iter().any(|c| {
                pt[0] >= c.min[0] && pt[0] <= c.max[0] && pt[1] >= c.min[1] && pt[1] <= c.max[1]
            });
            if !walk || covered {
                nav.block_world(p.x, p.z, 0.0);
            }
        }
    }
    let players: Vec<_> = scene.points.iter().filter(|p| p.role == "player").collect();
    let goals: Vec<_> = scene
        .points
        .iter()
        .filter(|p| p.role == "objective")
        .collect();
    if players.is_empty() || goals.is_empty() {
        return false;
    }
    for goal in goals {
        let ok = players.iter().any(|player| {
            nav.path(
                aether_core::NavPoint::new(player.position[0], player.position[2]),
                aether_core::NavPoint::new(goal.position[0], goal.position[2]),
                20_000,
            )
            .is_some()
        });
        if !ok {
            return false;
        }
    }
    let _ = brief;
    true
}
