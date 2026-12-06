use std::collections::VecDeque;

use aether_world::grid::{Cell, Grid};
use aether_world::stream::{
    ChunkFiles, ChunkKey, ChunkSpec, ChunkState, Completion, LayerState, Representation, Request,
    SourceTarget, StreamIo, StreamingBudget, StreamingSource, ThreadedIo, WorldPartition,
};
use aether_world::WorldPos;
use uuid::Uuid;

#[derive(Default)]
struct ManualIo {
    requests: VecDeque<Request>,
    results: VecDeque<Completion>,
    blocked: bool,
}

impl StreamIo for ManualIo {
    fn submit(&mut self, request: Request) -> Result<(), Request> {
        if self.blocked {
            return Err(request);
        }
        self.requests.push_back(request);
        Ok(())
    }

    fn poll(&mut self) -> Option<Completion> {
        self.results.pop_front()
    }
}

impl ManualIo {
    fn finish(&mut self, reverse: bool) {
        while let Some(job) = if reverse {
            self.requests.pop_back()
        } else {
            self.requests.pop_front()
        } {
            self.results
                .push_back(job.complete(|spec| Ok(vec![42; spec.bytes].into_boxed_slice())));
        }
    }
}

fn grid() -> Grid {
    Grid::new(10.0).unwrap()
}

fn detail(x: i64) -> ChunkKey {
    ChunkKey {
        cell: Cell { x, z: 0 },
        layer: None,
        representation: Representation::Detail,
    }
}

fn proxy(x: i64) -> ChunkKey {
    ChunkKey {
        representation: Representation::Proxy,
        ..detail(x)
    }
}

fn spec(key: ChunkKey, bytes: usize) -> ChunkSpec {
    ChunkSpec { key, bytes }
}

fn source(x: f64, priority: i32) -> StreamingSource {
    StreamingSource {
        position: WorldPos::new(x, 100_000.0, 5.0),
        priority,
        target: SourceTarget::Activate,
        load_radius: 0.0,
        retain_radius: 2.0,
        proxy_radius: None,
    }
}

fn budget(bytes: usize) -> StreamingBudget {
    StreamingBudget {
        resident_bytes: bytes,
        max_in_flight: 4,
        starts_per_tick: 4,
        completions_per_tick: 4,
    }
}

#[test]
fn load_and_unload_hold_reservations_with_priority_and_backpressure() {
    let a = detail(0);
    let b = detail(2);
    let mut io = ManualIo::default();
    let mut world = WorldPartition::new(grid(), budget(8), [], [spec(a, 8), spec(b, 8)]).unwrap();
    let a_source = source(5.0, 0);
    let b_source = source(25.0, 1);
    let step = world.tick(&[a_source], &mut io).unwrap();
    assert_eq!(
        (step.starts, step.in_flight, step.reserved_bytes),
        (1, 1, 8)
    );
    assert_eq!(world.state(a), ChunkState::Loading);
    assert!(world.payload(a).is_none());
    io.finish(false);
    assert_eq!(world.tick(&[a_source], &mut io).unwrap().added, [a]);
    assert_eq!(world.payload(a), Some([42; 8].as_slice()));

    io.blocked = true;
    let step = world.tick(&[b_source, a_source], &mut io).unwrap();
    assert!(step.io_backpressure);
    assert_eq!(step.removed, [a]);
    assert_eq!(step.skipped_for_budget, 1);
    assert_eq!(world.state(a), ChunkState::Loaded);
    io.blocked = false;
    let step = world.tick(&[a_source, b_source], &mut io).unwrap();
    assert_eq!((step.starts, step.reserved_bytes), (1, 8));
    assert_eq!(world.state(a), ChunkState::Unloading);
    assert_eq!(world.state(b), ChunkState::Unloaded);
    assert_eq!(world.tick(&[b_source], &mut io).unwrap().starts, 0);
    io.finish(false);
    assert_eq!(world.tick(&[b_source], &mut io).unwrap().starts, 1);
    assert_eq!(world.state(a), ChunkState::Unloaded);
    assert_eq!(world.state(b), ChunkState::Loading);
    io.finish(false);
    assert_eq!(world.tick(&[b_source], &mut io).unwrap().added, [b]);
}

#[test]
fn proxy_swaps_prefetch_activation_and_data_layer_retraction() {
    let layer = Uuid::from_u128(1);
    let detail = ChunkKey {
        layer: Some(layer),
        ..detail(0)
    };
    let proxy = ChunkKey {
        layer: Some(layer),
        ..proxy(0)
    };
    let mut world = WorldPartition::new(
        grid(),
        budget(10),
        [(layer, LayerState::Activated)],
        [spec(proxy, 2), spec(detail, 8)],
    )
    .unwrap();
    let mut io = ManualIo::default();
    let mut view = source(25.0, 0);
    view.proxy_radius = Some(30.0);
    let prefetch = StreamingSource {
        target: SourceTarget::Prefetch,
        ..source(5.0, 1)
    };
    world.tick(&[view, prefetch], &mut io).unwrap();
    io.finish(true);
    assert_eq!(
        world.tick(&[prefetch, view], &mut io).unwrap().added,
        [proxy]
    );
    assert_eq!(world.state(detail), ChunkState::Loaded);
    view.position = prefetch.position;
    let step = world.tick(&[view], &mut io).unwrap();
    assert_eq!(step.added, [detail]);
    assert_eq!(step.removed, [proxy]);
    view.position.0[0] = 11.0;
    assert_eq!(world.tick(&[view], &mut io).unwrap().starts, 0);
    assert_eq!(world.state(detail), ChunkState::Activated);
    view.position.0[0] = 13.0;
    let step = world.tick(&[view], &mut io).unwrap();
    assert_eq!(step.removed, [detail]);
    assert_eq!(step.added, [proxy]);
    world.set_layer(layer, LayerState::Unloaded).unwrap();
    assert_eq!(world.tick(&[view], &mut io).unwrap().removed, [proxy]);
    io.finish(true);
    assert_eq!(world.tick(&[view], &mut io).unwrap().reserved_bytes, 0);

    world.set_layer(layer, LayerState::Loaded).unwrap();
    view.position = prefetch.position;
    assert_eq!(world.tick(&[view], &mut io).unwrap().starts, 1);
    io.finish(false);
    assert!(world.tick(&[view], &mut io).unwrap().added.is_empty());
    assert_eq!(world.state(detail), ChunkState::Loaded);
    world.set_layer(layer, LayerState::Activated).unwrap();
    assert_eq!(world.tick(&[view], &mut io).unwrap().added, [detail]);
}

#[test]
fn late_completions_do_not_activate_and_failures_require_explicit_retry() {
    let key = detail(0);
    let mut io = ManualIo::default();
    let mut current = WorldPartition::new(grid(), budget(8), [], [spec(key, 8)]).unwrap();
    let focus = [source(5.0, 0)];
    current.tick(&focus, &mut io).unwrap();
    let mut new_world = WorldPartition::new(grid(), budget(8), [], [spec(key, 8)]).unwrap();
    new_world.tick(&focus, &mut io).unwrap();
    let old_request = io.requests.pop_front().unwrap();
    io.results
        .push_back(old_request.complete(|_| Ok(vec![0; 8].into_boxed_slice())));
    let step = new_world.tick(&focus, &mut io).unwrap();
    assert_eq!(step.stale_completions, 1);
    assert_eq!(new_world.state(key), ChunkState::Loading);

    let job = io.requests.pop_front().unwrap();
    io.results
        .push_back(job.complete(|_| Ok(vec![0; 9].into_boxed_slice())));
    let failure = new_world.tick(&focus, &mut io).unwrap();
    assert_eq!(failure.failures[0].1.code(), "AE-WP-0003");
    assert_eq!(failure.reserved_bytes, 0);
    assert_eq!(new_world.state(key), ChunkState::Failed);
    assert_eq!(new_world.tick(&focus, &mut io).unwrap().starts, 0);
    assert!(new_world.retry(key));
    new_world.tick(&focus, &mut io).unwrap();
    io.finish(false);
    let step = new_world.tick(&[], &mut io).unwrap();
    assert!(step.added.is_empty());
    assert_eq!(new_world.state(key), ChunkState::Unloading);
    io.finish(false);
    assert_eq!(new_world.tick(&[], &mut io).unwrap().reserved_bytes, 0);
}

#[test]
fn stable_source_ranking_and_per_tick_operation_limits() {
    let chunks = [spec(detail(-1), 1), spec(detail(0), 1), spec(detail(2), 1)];
    let sources = [source(25.0, 1), source(0.0, 0)];
    let limits = StreamingBudget {
        starts_per_tick: 1,
        completions_per_tick: 1,
        max_in_flight: 2,
        ..budget(3)
    };
    let run = |reverse: bool| {
        let mut chunks = chunks;
        let mut sources = sources;
        if reverse {
            chunks.reverse();
            sources.reverse();
        }
        let mut world = WorldPartition::new(grid(), limits, [], chunks).unwrap();
        let mut io = ManualIo::default();
        let first = world.tick(&sources, &mut io).unwrap();
        let second = world.tick(&sources, &mut io).unwrap();
        assert_eq!((first.starts, second.starts), (1, 1));
        assert_eq!(
            io.requests.iter().map(Request::key).collect::<Vec<_>>(),
            [detail(2), detail(-1)]
        );
        assert_eq!(world.tick(&sources, &mut io).unwrap().starts, 0);
        io.finish(false);
        let third = world.tick(&sources, &mut io).unwrap();
        assert_eq!(
            (third.starts, third.completions, third.in_flight),
            (1, 1, 2)
        );
        io.finish(false);
        let fourth = world.tick(&sources, &mut io).unwrap();
        let fifth = world.tick(&sources, &mut io).unwrap();
        assert_eq!(fifth.reserved_bytes, 3);
        [first, second, third, fourth, fifth]
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn threaded_file_backend_detects_wrong_length_and_recovers() {
    let temp = tempfile::tempdir().unwrap();
    let files = ChunkFiles::new(temp.path());
    let key = detail(-27);
    let path = files.path(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, [1, 2, 3]).unwrap();
    let mut io = ThreadedIo::new(2, 1, move |spec| files.load(spec)).unwrap();
    let mut world = WorldPartition::new(grid(), budget(10), [], [spec(key, 4)]).unwrap();
    let focus = [source(-264.0, 0)];
    assert_eq!(world.tick(&focus, &mut io).unwrap().starts, 1);
    assert!(io.wait_for_completion());
    assert_eq!(world.tick(&focus, &mut io).unwrap().failures.len(), 1);
    std::fs::write(&path, [1, 2, 3, 4]).unwrap();
    assert!(world.retry(key));
    world.tick(&focus, &mut io).unwrap();
    assert!(io.wait_for_completion());
    assert_eq!(world.tick(&focus, &mut io).unwrap().added, [key]);
    assert_eq!(world.payload(key), Some([1, 2, 3, 4].as_slice()));
    world.tick(&[], &mut io).unwrap();
    assert!(io.wait_for_completion());
    assert_eq!(world.tick(&[], &mut io).unwrap().reserved_bytes, 0);
}

#[test]
fn bad_sources_and_manifest_entries_fail_without_mutating_work() {
    let key = detail(0);
    assert!(WorldPartition::new(grid(), budget(0), [], []).is_err());
    assert!(WorldPartition::new(grid(), budget(1), [], [spec(key, 2)]).is_err());
    assert!(WorldPartition::new(grid(), budget(2), [], [spec(key, 1), spec(key, 2)]).is_err());
    assert!(WorldPartition::new(
        grid(),
        budget(2),
        [],
        [spec(
            ChunkKey {
                layer: Some(Uuid::from_u128(7)),
                ..key
            },
            1
        )]
    )
    .is_err());
    let mut world = WorldPartition::new(grid(), budget(2), [], [spec(key, 2)]).unwrap();
    let mut io = ManualIo::default();
    let focus = source(5.0, 0);
    world.tick(&[focus], &mut io).unwrap();
    io.finish(false);
    let bad = StreamingSource {
        load_radius: f64::NAN,
        ..focus
    };
    assert_eq!(
        world.tick(&[focus, bad], &mut io).unwrap_err().code(),
        "AE-WP-0002"
    );
    assert_eq!(world.state(key), ChunkState::Loading);
    assert_eq!(world.tick(&[focus], &mut io).unwrap().added, [key]);
    assert!(world.set_layer(Uuid::nil(), LayerState::Loaded).is_err());
}
