# Vehicles

The headless vehicle simulation uses SI units and a local frame with +X right, +Y up, and +Z forward. The example definitions cover a rear-drive light buggy, an all-wheel-drive six-wheel truck, and a two-wheel runner. The runner has no lean or balance model yet.

## Stepping and replay

`Vehicle::step` advances one fixed tick at `VEHICLE_HZ` (60 Hz), with four internal substeps. Use `VehicleClock` to accumulate elapsed time and supply controls on each simulation tick. For replay across render rates, input changes must reach the same simulation ticks. If controls are sampled per rendered frame, align changes to boundaries common to both render cadences.

Substep tuning depends on `VEHICLE_HZ`. Retune and rerun the handling, braking and shift tests if you change the tick rate or substep count. Shift time and minimum time in gear are rounded up to whole substeps. During a shift the clutch and engine throttle are cut until engagement.

State hashes and replay are deterministic on the same binary and platform when the definition, static world, initial state and tick inputs match. Floating-point math, including platform libm, can differ across builds or platforms. Save the caller's accumulator separately if resuming between tick boundaries.

## Definitions and static geometry

[The vehicle schema](../../examples/vehicles/vehicle.schema.json) describes the numeric ranges and list sizes. The Rust validator also enforces relationships between values, such as axle references, suspension travel relative to rest length, ordered torque knots and gear ratios, and unique surface IDs.

The headless query world takes explicitly registered geometry. It indexes bounded colliders in a static BVH and checks half-spaces against the query bounds directly. The first query builds the index. Registering more geometry invalidates it. Chassis queries skip narrow phase when the swept bounds or overlap bounds are clear. Wheels keep their sphere footprint on the heightfield and on kerbs.

## Evidence and integration

The [2026-12-04 evidence](../../evidence/vehicles/2026-12-04) contains release and dev acceleration, braking, step steering, skidpad, kerb, replay and serial timing results. Both timing scenes step 50 buggies for 120 measured ticks after settling. One has a heightfield. The other has the same heightfield and 499 scattered static kerbs. Timing covers the vehicle updates and excludes static geometry setup and settling. The calculated 0?100 km/h estimates include rotating inertia and driven-axle traction with quasi-static load transfer. The Unreal measurements are retained as a partly mapped comparison.

The light buggy has the largest 0?100 gap at 0.52 s. The calculation converts road speed directly to shaft speed and assumes a coupled engine above idle. In the measured run, tyre slip and clutch slip change that relationship and the engine sees a different RPM and torque during acceleration. For example, the run engages second at 60.0 km/h and third at 92.6 km/h. Using the road-speed conversion alone, their shift thresholds are about 61.7 and 95.6 km/h before the shift delay. The model also estimates load transfer from steady longitudinal force, while the simulation calculates contact loads from suspension and chassis motion.

The runtime Parry adapter, player integration, rendering, audio, networking and Studio integration remain open. The headless Parry query world uses its own registered static shapes.
