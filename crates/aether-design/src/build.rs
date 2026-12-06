//! Deterministic brief → greybox scene. Entity ids come from space ids, not from slot order.

use std::collections::{BTreeMap, VecDeque};

use aether_core::{GreyboxBrush, GreyboxShape};

use crate::brief::{LevelBrief, LinkKind, Space};
use crate::measure::{stair_run, stair_steps, TREAD_M, WALL_T};
use crate::scene::{
    brush_box, material_for, palette, Camera, GreyboxScene, HandEdit, LayoutEntry, Opening,
    SceneEntity, WorldPoint, SCENE_SCHEMA,
};

#[derive(Clone, Debug, Default)]
pub struct Keep {
    pub anchors: BTreeMap<String, [f32; 3]>,
    pub hand: BTreeMap<String, HandEdit>,
    pub extras: Vec<SceneEntity>,
}

#[derive(Clone, Debug)]
struct Placed {
    id: String,
    kind: String,
    pos: [f32; 3],
    size: [f32; 3],
    crouch: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    E,
    N,
    W,
    S,
}

#[derive(Clone, Copy)]
enum Side {
    N,
    S,
    E,
    W,
}

type Holes = BTreeMap<String, (Vec<[f32; 4]>, Vec<[f32; 4]>)>;

struct Piece {
    brush: GreyboxBrush,
    space: String,
    role: String,
}

#[derive(Clone)]
struct Cut {
    along0: f32,
    along1: f32,
    height: f32,
}

pub fn generate(brief: &LevelBrief, keep: &Keep) -> GreyboxScene {
    let placed = layout(brief, &keep.anchors);
    let mut pieces: Vec<Piece> = Vec::new();
    let mut openings = Vec::new();
    let mut holes: Holes = BTreeMap::new();
    // (floor holes, ceiling holes) in room-local xz: x0, x1, z0, z1
    let mut stair_side: BTreeMap<String, i32> = BTreeMap::new();

    let mut links: Vec<&crate::brief::Connection> = brief.connections.iter().collect();
    links.sort_by(|a, b| a.from.cmp(&b.from).then(a.to.cmp(&b.to)));

    for conn in links {
        let Some(a) = placed.iter().find(|r| r.id == conn.from) else {
            continue;
        };
        let Some(b) = placed.iter().find(|r| r.id == conn.to) else {
            continue;
        };
        let (width, height) = opening_size(brief, conn, a, b);
        openings.push(Opening {
            id: format!("open_{}_{}", conn.from, conn.to),
            from: conn.from.clone(),
            to: conn.to.clone(),
            kind: conn.kind.as_str().into(),
            width,
            height,
        });
        if conn.kind.stacks() {
            let (lower, upper, rise) = if a.pos[1] <= b.pos[1] {
                (a, b, b.pos[1] - a.pos[1])
            } else {
                (b, a, a.pos[1] - b.pos[1])
            };
            if rise > brief.metrics.step_height {
                let side = stair_side.entry(lower.id.clone()).or_insert(0);
                let side_n = *side;
                *side += 1;
                if let Some(shaft) =
                    shaft_local(lower.size, rise, brief.metrics.step_height, side_n)
                {
                    let world = local_rect_world(lower, shaft);
                    holes.entry(lower.id.clone()).or_default().1.push(shaft);
                    let local_upper = world_rect_local(upper, world);
                    holes
                        .entry(upper.id.clone())
                        .or_default()
                        .0
                        .push(local_upper);
                    emit_flight(brief, conn.kind, lower, upper, shaft, rise, &mut pieces);
                }
            }
        }
        if conn.kind == LinkKind::Door && planar_gap(a, b) > 0.05 {
            emit_bridge(a, b, width, &mut pieces);
        }
    }

    let mut door_cuts: BTreeMap<(String, u8), Vec<Cut>> = BTreeMap::new();
    for opening in &openings {
        if opening.kind != "door" && opening.kind != "jump" {
            continue;
        }
        let Some(a) = placed.iter().find(|r| r.id == opening.from) else {
            continue;
        };
        let Some(b) = placed.iter().find(|r| r.id == opening.to) else {
            continue;
        };
        for (room, other) in [(a, b), (b, a)] {
            let side = wall_facing(room, other);
            let along = door_along(room, other, opening.width);
            door_cuts
                .entry((room.id.clone(), side as u8))
                .or_default()
                .push(Cut {
                    along0: along.0,
                    along1: along.1,
                    height: opening.height.min(room.size[1] - 0.05).max(0.05),
                });
        }
    }

    for room in &placed {
        let (floor_holes, ceil_holes) = holes
            .get(&room.id)
            .map(|h| (h.0.clone(), h.1.clone()))
            .unwrap_or_default();
        emit_slab(
            room,
            "floor",
            &floor_holes,
            -WALL_T,
            0.0,
            brief.snap,
            &mut pieces,
        );
        emit_slab(
            room,
            "ceiling",
            &ceil_holes,
            room.size[1],
            room.size[1] + WALL_T,
            brief.snap,
            &mut pieces,
        );
        for side in [Side::N, Side::S, Side::E, Side::W] {
            let cuts = door_cuts
                .get(&(room.id.clone(), side as u8))
                .cloned()
                .unwrap_or_default();
            emit_wall(room, side, &cuts, brief.snap, &mut pieces);
        }
    }

    let points = markers(brief, &placed);
    let avoid: Vec<[f32; 3]> = points.iter().map(|p| p.position).collect();
    if brief.block_spawn_los {
        emit_los_blocks(brief, &placed, &points, brief.snap, &mut pieces);
    }
    emit_covers(brief, &placed, &avoid, &mut pieces);

    for marker in &points {
        if matches!(
            marker.role.as_str(),
            "player" | "enemy" | "objective" | "landmark"
        ) {
            let role = match marker.role.as_str() {
                "player" => "spawn",
                "enemy" => "threat",
                "objective" => "objective",
                _ => "landmark",
            };
            let pad = 0.45;
            let y = marker.position[1];
            if let Some(brush) = brush_box(
                &format!("gb_{}_{}_{}", marker.space, role, marker.id),
                [marker.position[0] - pad, y, marker.position[2] - pad],
                [marker.position[0] + pad, y + 0.08, marker.position[2] + pad],
                role,
                0.0,
            ) {
                pieces.push(Piece {
                    brush,
                    space: marker.space.clone(),
                    role: role.into(),
                });
            }
        }
    }

    apply_hand(&mut pieces, &keep.hand);
    let mut entities = Vec::new();
    for piece in &pieces {
        entities.push(entity_for(piece, brief));
    }
    for beat in &brief.beats {
        if let Some(room) = placed.iter().find(|r| r.id == beat.space) {
            entities.push(SceneEntity {
                name: format!("gb_beat_{}", beat.id),
                prefab: "drone".into(),
                material: Some(material_for("threat").into()),
                position: [room.pos[0], room.pos[1] + 1.0, room.pos[2]],
                yaw: None,
                scale: Some(1.0),
                physics: None,
                tags: vec![
                    "greybox".into(),
                    "beat".into(),
                    format!("space:{}", beat.space),
                    beat.encounter.clone(),
                ],
            });
        }
    }
    for extra in &keep.extras {
        if extra.tags.iter().any(|t| t == "hand") && entities.iter().all(|e| e.name != extra.name) {
            entities.push(extra.clone());
        }
    }

    let mut brushes: Vec<_> = pieces.into_iter().map(|p| p.brush).collect();
    brushes.sort_by(|a, b| a.id.cmp(&b.id));
    entities.sort_by(|a, b| a.name.cmp(&b.name));
    openings.sort_by(|a, b| a.id.cmp(&b.id));
    let mut points = points;
    points.sort_by(|a, b| a.id.cmp(&b.id));
    let mut layout: Vec<_> = placed
        .iter()
        .map(|r| LayoutEntry {
            id: r.id.clone(),
            kind: r.kind.clone(),
            position: r.pos,
            size: r.size,
            crouch: r.crouch,
        })
        .collect();
    layout.sort_by(|a, b| a.id.cmp(&b.id));

    GreyboxScene {
        version: 1,
        schema: SCENE_SCHEMA.into(),
        name: brief.name.clone(),
        mood: "greybox".into(),
        seed: brief.seed,
        camera: camera_for(&layout),
        entities,
        brushes,
        layout,
        openings,
        points,
        materials: palette(),
        hand: keep.hand.clone(),
    }
}

fn layout(brief: &LevelBrief, anchors: &BTreeMap<String, [f32; 3]>) -> Vec<Placed> {
    let mut by_id: BTreeMap<&str, &Space> = BTreeMap::new();
    for space in &brief.spaces {
        by_id.insert(space.id.as_str(), space);
    }
    let start = brief
        .paths
        .critical
        .iter()
        .find(|id| by_id.contains_key(id.as_str()))
        .cloned()
        .or_else(|| brief.spaces.first().map(|s| s.id.clone()));
    let Some(start) = start else {
        return Vec::new();
    };

    let mut adj: BTreeMap<String, Vec<(String, LinkKind)>> = BTreeMap::new();
    for conn in &brief.connections {
        if !by_id.contains_key(conn.from.as_str()) || !by_id.contains_key(conn.to.as_str()) {
            continue;
        }
        adj.entry(conn.from.clone())
            .or_default()
            .push((conn.to.clone(), conn.kind));
        adj.entry(conn.to.clone())
            .or_default()
            .push((conn.from.clone(), conn.kind));
    }
    for list in adj.values_mut() {
        list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.as_str().cmp(b.1.as_str())));
        list.dedup_by(|a, b| a.0 == b.0);
    }

    let mut placed: Vec<Placed> = Vec::new();
    let mut q = VecDeque::new();
    q.push_back((start, None));
    while let Some((id, via)) = q.pop_front() {
        if placed.iter().any(|r| r.id == id) {
            continue;
        }
        let Some(space) = by_id.get(id.as_str()) else {
            continue;
        };
        let pos = if let Some(anchor) = anchors.get(&id) {
            *anchor
        } else if let Some((parent, kind)) = via.as_ref().and_then(|p| {
            placed.iter().find(|r| &r.id == p).map(|r| {
                let kind = adj
                    .get(p)
                    .and_then(|list| list.iter().find(|e| e.0 == id).map(|e| e.1))
                    .unwrap_or(LinkKind::Door);
                (r.clone(), kind)
            })
        }) {
            place_child(brief, &parent, space, kind, &placed)
        } else {
            let y = space.floor.unwrap_or(0.0);
            snap3([0.0, y, 0.0], brief.snap)
        };
        placed.push(Placed {
            id: id.clone(),
            kind: space.kind.as_str().into(),
            pos,
            size: space.size,
            crouch: space.crouch,
        });
        if let Some(next) = adj.get(&id) {
            for (other, _) in next {
                if placed.iter().all(|r| &r.id != other) {
                    q.push_back((other.clone(), Some(id.clone())));
                }
            }
        }
    }
    let mut orphan = 0.0f32;
    for space in &brief.spaces {
        if placed.iter().any(|r| r.id == space.id) {
            continue;
        }
        let pos = anchors.get(&space.id).copied().unwrap_or_else(|| {
            let p = snap3([40.0 + orphan, space.floor.unwrap_or(0.0), 0.0], brief.snap);
            orphan += space.size[0] + 4.0;
            p
        });
        placed.push(Placed {
            id: space.id.clone(),
            kind: space.kind.as_str().into(),
            pos,
            size: space.size,
            crouch: space.crouch,
        });
    }
    placed
}

fn place_child(
    brief: &LevelBrief,
    parent: &Placed,
    child: &Space,
    kind: LinkKind,
    placed: &[Placed],
) -> [f32; 3] {
    if kind.stacks() {
        let y = child.floor.unwrap_or(parent.pos[1] + parent.size[1]);
        return snap3([parent.pos[0], y, parent.pos[2]], brief.snap);
    }
    let gap = if kind == LinkKind::Jump {
        let reach = brief.metrics.jump_distance;
        if reach < 0.4 {
            reach
        } else {
            (reach * 0.75).min(reach)
        }
    } else {
        0.0
    };
    let dirs = dir_order(brief.seed, &parent.id, &child.id, parent.size);
    for dir in dirs {
        let exact = offset(parent, child.size, dir, gap);
        let pos = flush(exact, dir, brief.snap, kind);
        if !overlaps(pos, child.size, placed) {
            return pos;
        }
    }
    for step in 2..12 {
        for dir in dirs {
            let mut exact = offset(parent, child.size, dir, gap);
            let extra = step as f32 * parent.size[0].max(parent.size[2]);
            match dir {
                Dir::E => exact[0] += extra,
                Dir::W => exact[0] -= extra,
                Dir::N => exact[2] -= extra,
                Dir::S => exact[2] += extra,
            }
            let pos = flush(exact, dir, brief.snap, kind);
            if !overlaps(pos, child.size, placed) {
                return pos;
            }
        }
    }
    snap3(
        [
            parent.pos[0] + parent.size[0] + child.size[0] + 4.0,
            parent.pos[1],
            parent.pos[2],
        ],
        brief.snap,
    )
}

fn dir_order(seed: u64, parent: &str, child: &str, parent_size: [f32; 3]) -> [Dir; 4] {
    let long_z = parent_size[2] >= parent_size[0];
    let mut dirs = if long_z {
        [Dir::N, Dir::S, Dir::E, Dir::W]
    } else {
        [Dir::E, Dir::W, Dir::N, Dir::S]
    };
    if mix(seed, &format!("{parent}/{child}")) % 2 == 1 {
        dirs.swap(0, 1);
    }
    dirs
}

fn offset(parent: &Placed, child: [f32; 3], dir: Dir, gap: f32) -> [f32; 3] {
    let y = parent.pos[1];
    match dir {
        Dir::E => [
            parent.pos[0] + parent.size[0] * 0.5 + child[0] * 0.5 + gap,
            y,
            parent.pos[2],
        ],
        Dir::W => [
            parent.pos[0] - parent.size[0] * 0.5 - child[0] * 0.5 - gap,
            y,
            parent.pos[2],
        ],
        Dir::N => [
            parent.pos[0],
            y,
            parent.pos[2] - parent.size[2] * 0.5 - child[2] * 0.5 - gap,
        ],
        Dir::S => [
            parent.pos[0],
            y,
            parent.pos[2] + parent.size[2] * 0.5 + child[2] * 0.5 + gap,
        ],
    }
}

/// shortcut: the axis that joins two rooms stays flush, even off the snap grid, so the doorway is not a crack.
fn flush(exact: [f32; 3], dir: Dir, snap: f32, kind: LinkKind) -> [f32; 3] {
    let mut p = snap3(exact, snap);
    if kind == LinkKind::Door {
        match dir {
            Dir::E | Dir::W => p[0] = mm(exact[0]),
            Dir::N | Dir::S => p[2] = mm(exact[2]),
        }
    }
    p
}

fn overlaps(pos: [f32; 3], size: [f32; 3], placed: &[Placed]) -> bool {
    placed.iter().any(|other| {
        let y =
            pos[1] < other.pos[1] + other.size[1] - 0.01 && pos[1] + size[1] > other.pos[1] + 0.01;
        let x = (pos[0] - other.pos[0]).abs() < (size[0] + other.size[0]) * 0.5 - 0.01;
        let z = (pos[2] - other.pos[2]).abs() < (size[2] + other.size[2]) * 0.5 - 0.01;
        x && y && z
    })
}

fn opening_size(
    brief: &LevelBrief,
    conn: &crate::brief::Connection,
    a: &Placed,
    b: &Placed,
) -> (f32, f32) {
    let m = &brief.metrics;
    let crouch = a.crouch && b.crouch;
    let need_h = if crouch {
        m.crouch_height
    } else {
        m.capsule_height
    };
    let width = conn
        .width
        .unwrap_or_else(|| (m.capsule_radius * 2.0 + 0.4).max(0.9));
    let height = conn.height.unwrap_or(need_h + 0.2);
    let room_h = a.size[1].min(b.size[1]);
    let wall = match wall_facing(a, b) {
        Side::N | Side::S => a.size[0].min(b.size[0]),
        Side::E | Side::W => a.size[2].min(b.size[2]),
    };
    (
        width.min(wall - 0.3).max(0.05),
        height.min(room_h - 0.05).max(0.05),
    )
}

fn wall_facing(from: &Placed, to: &Placed) -> Side {
    let dx = to.pos[0] - from.pos[0];
    let dz = to.pos[2] - from.pos[2];
    if dx.abs() >= dz.abs() {
        if dx >= 0.0 {
            Side::E
        } else {
            Side::W
        }
    } else if dz >= 0.0 {
        Side::S
    } else {
        Side::N
    }
}

fn door_along(room: &Placed, other: &Placed, width: f32) -> (f32, f32) {
    let side = wall_facing(room, other);
    let half = width * 0.5;
    // Center the cut on the overlap of the two rooms, in the room's local axis.
    match side {
        Side::N | Side::S => {
            let mid = (other.pos[0] - room.pos[0]).clamp(-room.size[0] * 0.25, room.size[0] * 0.25);
            (mid - half, mid + half)
        }
        Side::E | Side::W => {
            let mid = (other.pos[2] - room.pos[2]).clamp(-room.size[2] * 0.25, room.size[2] * 0.25);
            (mid - half, mid + half)
        }
    }
}

fn planar_gap(a: &Placed, b: &Placed) -> f32 {
    let dx = (b.pos[0] - a.pos[0]).abs() - a.size[0] * 0.5 - b.size[0] * 0.5;
    let dz = (b.pos[2] - a.pos[2]).abs() - a.size[2] * 0.5 - b.size[2] * 0.5;
    if dx > dz {
        dx
    } else {
        dz
    }
}

fn shaft_local(size: [f32; 3], rise: f32, step: f32, side: i32) -> Option<[f32; 4]> {
    let run = stair_run(rise, step);
    if run + 0.8 > size[2] {
        return None;
    }
    let hz = size[2] * 0.5;
    let (z0, z1) = if side % 2 == 0 {
        let z0 = -hz + 0.4;
        (z0, z0 + run)
    } else {
        let z1 = hz - 0.4;
        (z1 - run, z1)
    };
    let x_off = (side / 2) as f32 * 1.5;
    let x0 = -0.6 + x_off;
    let x1 = 0.6 + x_off;
    if x0 < -size[0] * 0.5 + 0.25 || x1 > size[0] * 0.5 - 0.25 {
        return None;
    }
    Some([x0, x1, z0, z1])
}

fn local_rect_world(room: &Placed, rect: [f32; 4]) -> [f32; 4] {
    [
        room.pos[0] + rect[0],
        room.pos[0] + rect[1],
        room.pos[2] + rect[2],
        room.pos[2] + rect[3],
    ]
}

fn world_rect_local(room: &Placed, rect: [f32; 4]) -> [f32; 4] {
    [
        rect[0] - room.pos[0],
        rect[1] - room.pos[0],
        rect[2] - room.pos[2],
        rect[3] - room.pos[2],
    ]
}

fn emit_flight(
    brief: &LevelBrief,
    kind: LinkKind,
    lower: &Placed,
    _upper: &Placed,
    shaft: [f32; 4],
    rise: f32,
    pieces: &mut Vec<Piece>,
) {
    let steps = stair_steps(rise, brief.metrics.step_height);
    let run = if kind == LinkKind::Ramp {
        let tan = brief.metrics.max_slope_deg.to_radians().tan().max(1.0e-3);
        rise / tan
    } else {
        steps as f32 * TREAD_M
    };
    let id = format!("gb_{}_{}_{}", lower.id, kind.as_str(), _upper.id);
    let position = [
        mm(lower.pos[0] + (shaft[0] + shaft[1]) * 0.5),
        mm(lower.pos[1]),
        mm(lower.pos[2] + (shaft[2] + shaft[3]) * 0.5),
    ];
    let shape = if kind == LinkKind::Ramp {
        GreyboxShape::Ramp {
            width: 1.2,
            height: rise.max(0.05),
            depth: run.max(0.05),
        }
    } else {
        GreyboxShape::Stairs {
            steps,
            width: 1.2,
            height: rise.max(0.05),
            depth: run.max(0.05),
        }
    };
    pieces.push(Piece {
        brush: GreyboxBrush {
            id,
            shape,
            position,
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.0,
            uv_scale: 1.0,
            material: material_for(kind.as_str()).into(),
        },
        space: lower.id.clone(),
        role: kind.as_str().into(),
    });
}

fn emit_bridge(a: &Placed, b: &Placed, width: f32, pieces: &mut Vec<Piece>) {
    let (from, to) = if a.id < b.id { (a, b) } else { (b, a) };
    let dx = to.pos[0] - from.pos[0];
    let dz = to.pos[2] - from.pos[2];
    let y = from.pos[1].min(to.pos[1]);
    let (min, max) = if dx.abs() >= dz.abs() {
        let x0 = from.pos[0].min(to.pos[0]);
        let x1 = from.pos[0].max(to.pos[0]);
        let z = (from.pos[2] + to.pos[2]) * 0.5;
        ([x0, y - WALL_T, z - width * 0.5], [x1, y, z + width * 0.5])
    } else {
        let z0 = from.pos[2].min(to.pos[2]);
        let z1 = from.pos[2].max(to.pos[2]);
        let x = (from.pos[0] + to.pos[0]) * 0.5;
        ([x - width * 0.5, y - WALL_T, z0], [x + width * 0.5, y, z1])
    };
    if let Some(brush) = brush_box(
        &format!("gb_link_{}_{}", from.id, to.id),
        min,
        max,
        "floor",
        0.0,
    ) {
        pieces.push(Piece {
            brush,
            space: from.id.clone(),
            role: "floor".into(),
        });
    }
}

fn emit_slab(
    room: &Placed,
    role: &str,
    holes: &[[f32; 4]],
    y0: f32,
    y1: f32,
    _snap: f32,
    pieces: &mut Vec<Piece>,
) {
    let hx = room.size[0] * 0.5;
    let hz = room.size[2] * 0.5;
    let mut rects = vec![(-hx, hx, -hz, hz)];
    for hole in holes {
        let mut next = Vec::new();
        for rect in rects {
            next.extend(split_rect(rect, *hole));
        }
        rects = next;
    }
    let token = if role == "floor" { "floor" } else { "ceil" };
    for (i, (x0, x1, z0, z1)) in rects.iter().enumerate() {
        let id = if holes.is_empty() {
            format!("gb_{room}_{token}", room = room.id)
        } else {
            format!("gb_{room}_{token}_{i}", room = room.id)
        };
        let min = [room.pos[0] + x0, room.pos[1] + y0, room.pos[2] + z0];
        let max = [room.pos[0] + x1, room.pos[1] + y1, room.pos[2] + z1];
        if let Some(brush) = brush_box(
            &id,
            min,
            max,
            if role == "floor" { "floor" } else { "wall" },
            0.0,
        ) {
            pieces.push(Piece {
                brush,
                space: room.id.clone(),
                role: role.into(),
            });
        }
    }
}

fn split_rect(rect: (f32, f32, f32, f32), hole: [f32; 4]) -> Vec<(f32, f32, f32, f32)> {
    let (minx, maxx, minz, maxz) = rect;
    let x0 = hole[0].max(minx);
    let x1 = hole[1].min(maxx);
    let z0 = hole[2].max(minz);
    let z1 = hole[3].min(maxz);
    if x1 - x0 < 1.0e-3 || z1 - z0 < 1.0e-3 {
        return vec![rect];
    }
    let mut out = Vec::new();
    if z0 - minz > 1.0e-3 {
        out.push((minx, maxx, minz, z0));
    }
    if maxz - z1 > 1.0e-3 {
        out.push((minx, maxx, z1, maxz));
    }
    if x0 - minx > 1.0e-3 {
        out.push((minx, x0, z0, z1));
    }
    if maxx - x1 > 1.0e-3 {
        out.push((x1, maxx, z0, z1));
    }
    out
}

fn emit_wall(room: &Placed, side: Side, cuts: &[Cut], _snap: f32, pieces: &mut Vec<Piece>) {
    let hx = room.size[0] * 0.5;
    let hz = room.size[2] * 0.5;
    let t = WALL_T;
    let h = room.size[1];
    let (minx, maxx, minz, maxz, along_x) = match side {
        Side::N => (-hx, hx, -hz, -hz + t, true),
        Side::S => (-hx, hx, hz - t, hz, true),
        Side::W => (-hx, -hx + t, -hz + t, hz - t, false),
        Side::E => (hx - t, hx, -hz + t, hz - t, false),
    };
    let (a0, a1) = if along_x { (minx, maxx) } else { (minz, maxz) };
    let mut spans: Vec<(f32, f32, f32)> = Vec::new();
    let mut cursor = a0;
    let mut ordered = cuts.to_vec();
    ordered.sort_by(|a, b| a.along0.total_cmp(&b.along0));
    for cut in ordered {
        let c0 = cut.along0.max(a0);
        let c1 = cut.along1.min(a1);
        if c1 - c0 < 1.0e-3 {
            continue;
        }
        if c0 - cursor > 1.0e-3 {
            spans.push((cursor, c0, h));
        }
        if h - cut.height > 1.0e-3 {
            spans.push((c0, c1, h - cut.height));
        }
        cursor = cursor.max(c1);
    }
    if a1 - cursor > 1.0e-3 {
        spans.push((cursor, a1, h));
    }
    let label = match side {
        Side::N => "n",
        Side::S => "s",
        Side::E => "e",
        Side::W => "w",
    };
    for (i, (s0, s1, span_h)) in spans.iter().enumerate() {
        let id = if spans.len() == 1 {
            format!("gb_{}_wall_{label}", room.id)
        } else {
            format!("gb_{}_wall_{label}_{i}", room.id)
        };
        let (x0, x1, z0, z1) = if along_x {
            (*s0, *s1, minz, maxz)
        } else {
            (minx, maxx, *s0, *s1)
        };
        let y0 = if *span_h < h - 1.0e-3 {
            h - span_h
        } else {
            0.0
        };
        let min = [room.pos[0] + x0, room.pos[1] + y0, room.pos[2] + z0];
        let max = [
            room.pos[0] + x1,
            room.pos[1] + y0 + span_h,
            room.pos[2] + z1,
        ];
        if let Some(brush) = brush_box(&id, min, max, "wall", 0.0) {
            pieces.push(Piece {
                brush,
                space: room.id.clone(),
                role: "wall".into(),
            });
        }
    }
}

fn markers(brief: &LevelBrief, placed: &[Placed]) -> Vec<WorldPoint> {
    let mut points = Vec::new();
    for spawn in &brief.spawns {
        let Some(room) = placed.iter().find(|r| r.id == spawn.space) else {
            continue;
        };
        let at = spawn.at.unwrap_or(if spawn.role == "player" {
            [0.2, 0.5]
        } else {
            [0.8, 0.5]
        });
        points.push(WorldPoint {
            id: spawn.id.clone(),
            role: if spawn.role == "player" {
                "player".into()
            } else {
                "enemy".into()
            },
            space: spawn.space.clone(),
            position: uv(room, at[0], at[1]),
        });
    }
    for marker in &brief.objectives {
        let Some(room) = placed.iter().find(|r| r.id == marker.space) else {
            continue;
        };
        let at = marker.at.unwrap_or([0.5, 0.55]);
        points.push(WorldPoint {
            id: marker.id.clone(),
            role: "objective".into(),
            space: marker.space.clone(),
            position: uv(room, at[0], at[1]),
        });
    }
    for marker in &brief.landmarks {
        let Some(room) = placed.iter().find(|r| r.id == marker.space) else {
            continue;
        };
        let at = marker.at.unwrap_or([0.5, 0.18]);
        points.push(WorldPoint {
            id: marker.id.clone(),
            role: "landmark".into(),
            space: marker.space.clone(),
            position: uv(room, at[0], at[1]),
        });
    }
    points
}

fn uv(room: &Placed, u: f32, v: f32) -> [f32; 3] {
    let inset = WALL_T + 0.35;
    let sx = (room.size[0] - 2.0 * inset).max(0.2);
    let sz = (room.size[2] - 2.0 * inset).max(0.2);
    [
        mm(room.pos[0] + (u - 0.5) * sx),
        mm(room.pos[1]),
        mm(room.pos[2] + (v - 0.5) * sz),
    ]
}

fn emit_los_blocks(
    brief: &LevelBrief,
    placed: &[Placed],
    points: &[WorldPoint],
    _snap: f32,
    pieces: &mut Vec<Piece>,
) {
    let players: Vec<_> = points.iter().filter(|p| p.role == "player").collect();
    let threats: Vec<_> = points.iter().filter(|p| p.role == "enemy").collect();
    for player in players {
        for threat in &threats {
            if (player.position[1] - threat.position[1]).abs() > 1.5 {
                continue;
            }
            let Some(room) = placed.iter().find(|r| r.id == player.space) else {
                continue;
            };
            let dx = threat.position[0] - player.position[0];
            let dz = threat.position[2] - player.position[2];
            let len = (dx * dx + dz * dz).sqrt();
            if len < 0.3 {
                continue;
            }
            let dist = 1.3_f32.min(len * 0.3);
            let mut x = player.position[0] + dx / len * dist;
            let mut z = player.position[2] + dz / len * dist;
            let inset = WALL_T + 0.6;
            x = x.clamp(
                room.pos[0] - room.size[0] * 0.5 + inset,
                room.pos[0] + room.size[0] * 0.5 - inset,
            );
            z = z.clamp(
                room.pos[2] - room.size[2] * 0.5 + inset,
                room.pos[2] + room.size[2] * 0.5 - inset,
            );
            let (sx, sz) = if dx.abs() >= dz.abs() {
                (0.4, 1.6)
            } else {
                (1.6, 0.4)
            };
            let y = room.pos[1];
            if let Some(brush) = brush_box(
                &format!("gb_{}_los_{}_{}", player.space, player.id, threat.id),
                [x - sx * 0.5, y, z - sz * 0.5],
                [x + sx * 0.5, y + 1.4, z + sz * 0.5],
                "cover",
                0.0,
            ) {
                pieces.push(Piece {
                    brush,
                    space: room.id.clone(),
                    role: "cover".into(),
                });
            }
        }
    }
    let _ = brief;
}

fn emit_covers(brief: &LevelBrief, placed: &[Placed], avoid: &[[f32; 3]], pieces: &mut Vec<Piece>) {
    const HEIGHTS: [f32; 3] = [0.5, 1.0, 1.4];
    for room in placed {
        let area = room.size[0] * room.size[2];
        let n = ((brief.cover_density * area) / 16.0)
            .round()
            .clamp(0.0, 8.0) as usize;
        if n == 0 {
            continue;
        }
        let cols = (n as f32).sqrt().ceil() as usize;
        let rows = n.div_ceil(cols);
        let mut extra = Vec::new();
        for i in 0..n {
            let u = (i % cols) as f32 + 1.0;
            let v = (i / cols) as f32 + 1.0;
            let p = uv(room, u / (cols as f32 + 1.0), v / (rows as f32 + 1.0));
            let crowded = avoid.iter().any(|a| dist_xz(*a, p) < 2.0)
                || pieces.iter().chain(extra.iter()).any(|piece| {
                    piece.role == "cover"
                        && piece.space == room.id
                        && dist_xz(piece.brush.position, p) < 2.0
                });
            if crowded {
                continue;
            }
            let h = HEIGHTS[extra.len() % 3];
            if let Some(brush) = brush_box(
                &format!("gb_{}_cover_{:02}", room.id, extra.len()),
                [p[0] - 0.5, p[1], p[2] - 0.22],
                [p[0] + 0.5, p[1] + h, p[2] + 0.22],
                "cover",
                0.0,
            ) {
                extra.push(Piece {
                    brush,
                    space: room.id.clone(),
                    role: "cover".into(),
                });
            }
        }
        pieces.extend(extra);
    }
}

fn dist_xz(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
}

fn entity_for(piece: &Piece, brief: &LevelBrief) -> SceneEntity {
    let prefab = match piece.role.as_str() {
        "spawn" => "drone",
        "threat" => "crystal",
        "objective" => "orb",
        "landmark" => "spire",
        _ => "monolith",
    };
    let physics = if piece.role == "spawn" {
        Some(crate::scene::PhysicsHint {
            radius: brief.metrics.capsule_radius,
        })
    } else {
        None
    };
    SceneEntity {
        name: piece.brush.id.clone(),
        prefab: prefab.into(),
        material: Some(piece.brush.material.clone()),
        position: piece.brush.position,
        yaw: None,
        scale: Some(1.0),
        physics,
        tags: vec![
            "greybox".into(),
            piece.role.clone(),
            format!("space:{}", piece.space),
        ],
    }
}

fn apply_hand(pieces: &mut [Piece], hand: &BTreeMap<String, HandEdit>) {
    for piece in pieces {
        let Some(edit) = hand.get(&piece.brush.id) else {
            continue;
        };
        if let Some(material) = &edit.material {
            piece.brush.material = material.clone();
        }
        if let Some(position) = edit.position {
            piece.brush.position = position;
        }
        if let Some(yaw) = edit.yaw {
            piece.brush.rotation_deg[1] = yaw;
        }
    }
}

fn camera_for(layout: &[LayoutEntry]) -> Camera {
    if layout.is_empty() {
        return Camera {
            x: 0.0,
            y: 8.0,
            z: 12.0,
            yaw: 0.0,
            pitch: -0.5,
        };
    }
    let mut minx = f32::MAX;
    let mut maxx = f32::MIN;
    let mut minz = f32::MAX;
    let mut maxz = f32::MIN;
    let mut maxy = 0.0f32;
    for room in layout {
        minx = minx.min(room.position[0] - room.size[0] * 0.5);
        maxx = maxx.max(room.position[0] + room.size[0] * 0.5);
        minz = minz.min(room.position[2] - room.size[2] * 0.5);
        maxz = maxz.max(room.position[2] + room.size[2] * 0.5);
        maxy = maxy.max(room.position[1] + room.size[1]);
    }
    Camera {
        x: mm((minx + maxx) * 0.5),
        y: mm(maxy + 6.0),
        z: mm(maxz + 8.0),
        yaw: 0.0,
        pitch: -0.45,
    }
}

fn snap3(v: [f32; 3], grid: f32) -> [f32; 3] {
    [snap(v[0], grid), snap(v[1], grid), snap(v[2], grid)]
}

fn snap(v: f32, grid: f32) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    if grid <= 1.0e-4 {
        return mm(v);
    }
    mm((v / grid).round() * grid)
}

fn mm(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn mix(seed: u64, label: &str) -> u64 {
    let mut h = seed ^ 0x9E37_79B9_7F4A_7C15;
    for b in label.bytes() {
        h = h.wrapping_mul(0x100_0000_01B3).wrapping_add(u64::from(b));
    }
    h
}
