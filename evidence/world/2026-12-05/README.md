# World benchmark evidence (2026-12-05)

`result.json` was removed. It recorded p99 = 50.0 ms over only 240 frames, which was the third-slowest frame of a short run that included cold-start hitches (max 52 ms) and had no warm-up. Fresh runs of the same scene on the same GPU gave p99 of about 6.5 ms, so the committed number could not be reproduced.

The benchmark now runs 180 warm-up frames and 3,600 timed frames on a fixed path, reports p50/p95/p99/p99.9/max and a hitch count, and refuses to record a run as passing when the GPU was already busy (`contended: true`, written to `result.contended.json`).

No clean replacement `result.json` exists yet: every run on the development machine was contended (another process held the GPU at about 97%), and two contended runs differed by a factor of two in median frame time (3.4 ms and 6.6 ms), which is why such runs are not evidence. Regenerate on an idle GPU:

```sh
aether-player --open-world target/test_world_8km --world-benchmark evidence/world/<date> --vulkan --width 1920 --height 1080 --assert-p99-ms 16.6 --assert-hitches 10
```

The PNGs here were re-captured by the new benchmark (pixels do not depend on contention). They show the 7 km survey pylon, the forest flyover, the river and road splines, and the cut and regrown tree.
