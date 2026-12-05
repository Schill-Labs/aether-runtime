# Parity: anim (WP4, authored animation in the shipped player)

Branch `wp/anim`. An animation graph authored in the editor (state machine, blend spaces, layers,
montages, sync groups, control rig, motion matching) now cooks into the pak next to the glTF model
and plays in the shipped player: `SmartAnimComponent.anim_model` / `anim_graph` /
`root_motion` (`world_doc.rs`) -> `collect_anim_assets` and the cook (`anim_runtime.rs`,
`aether-host/src/editor.rs`) -> pak `anim/` entries (`aether-player/src/pak_loader.rs`) ->
`SceneAnimatedCharacterSystem::from_scene_with_assets` (`character_system.rs:1101`) -> `AnimRuntime`
registered as the `anim.authored` sim system (`PostPhysics`, order 50, `anim_runtime.rs:223`, listed in
`docs/scripting/SYSTEMS.md`). End-to-end test:
`crates/aether-core/tests/anim_authored_runtime.rs` (`authored_character_plays_in_the_sim_with_params_root_motion_and_notifies`,
`bad_graph_or_model_is_a_load_error_not_a_panic`). Test assets are generated procedurally
(`ProceduralGlb`, `anim_gltf.rs`); no Mixamo or other third-party files are committed.

Evaluator: data oriented. Compiled graphs are immutable `Arc<CompiledGraph>` (`anim_graph.rs`);
poses are SoA local TRS; instances tick on rayon workers (`tick_batch`, `anim_graph_rt.rs`).

## Audit fixes

| finding | fix |
| --- | --- |
| authored graphs/clips never reached the player | pak `anim/` entries + `SceneAnimatedCharacterSystem::from_scene_with_assets` + `anim.authored` system |
| root motion always zero (`smart_anim.rs`) | `SmartAnimController::step` now returns the clip's extracted horizontal delta and yaw; test `smart_anim::tests::legacy_controller_reports_real_root_motion_while_running` (0.308 m over 3 s of running on the procedural clips) |
| control rig had hard-coded bones | `ControlRigDef` data (`control_rig.rs:132`), bones by name, serialisable; `rig_def_is_serialisable_data_and_unknown_bones_error` |
| "MetaHuman" spawn made a scaled cube | studio `physics_chars_panel.rs` and host `unreal_suite_tools.rs` spawn a skinned procedural humanoid (`anim_digital_human.rs`) |

## Status per id

Real means implemented, reachable from the player, and covered by behaviour tests.

| id | status | evidence (file, tests) |
| --- | --- | --- |
| `req.unified_anim_graph` | real | `anim_graph.rs` asset + compiler, `anim_graph_rt.rs` runtime; `asset_json_roundtrip_and_version_gate`, `compile_errors_name_the_problem`, `parallel_batch_matches_sequential_exactly` |
| `anim.anim_blueprint` | real | graph asset with parameters, state machines, layers, linked graphs; `anim_authored_runtime.rs` |
| `anim.gltf_anim_import` | real | `anim_gltf.rs` `load_gltf_character` (skeleton, skin, clips, morph targets, cubic spline, `aether_curves`/`aether_notifies` extras); `glb_roundtrip_skeleton_clip_morph_curves_notifies`, `cubic_spline_resamples_to_hermite`, `data_uri_gltf_parses_and_bad_input_errors` |
| `anim.montages` | real | sections, branching, blend in/out, slots, interrupt, replication snapshot (`MontageSnapshot`); `montage_sections_branching_notifies_events_and_root_motion`, `montage_interrupt_jump_and_replication_snapshot` |
| `anim.notifies` | real | notifies and notify states fire once per crossing (loop safe), reach scripts as `anim.notify` events; `anim_authored_runtime.rs`, montage test above |
| `anim.root_motion` | real | `anim_clip.rs` extraction (loop exact, yaw only); graph accumulates, `AnimRuntime` applies to the entity; `root_motion_is_extracted_and_loops_exactly`, `root_motion_from_clip_node_reaches_mover_and_pose_stays_in_place` |
| `anim.sync_groups` | real | marker phases, leader/follower; `sync_group_follower_tracks_leader_phase`, `sync_markers_align_foot_contacts`, `foot_contact_markers_detected_from_motion` |
| `anim.ik_rig_retargeter` | real | `anim_retarget.rs` canonical roles (Mixamo and generic names), world rotation transfer, scaled root, foot contact preservation; `planted_feet_stay_planted_on_longer_legs_and_drift_without_contact_preservation`, `world_rotations_transfer_for_a_raised_arm`, `clips_retarget_and_scale_root_translation` |
| `anim.curves` | real | curves in poses (NaN = not driven), curve conditions, `set_curve`, morph curves `morph:<ARKit>`; `curves_drive_morph_weights_and_gameplay_outputs`, `set_curve_and_curve_condition_close_the_loop` |
| `anim.additive` | real | additive clips and layers; `additive_clip_adds_delta_on_top_of_base`, `additive_roundtrip_reconstructs_clip_pose`, `layered_blend_masks_upper_body_only` |
| `anim.aim_offsets` | real | aim offset from authored additive poses; `aim_offset_from_authored_additive_poses`, `control_rig_node_foot_placement_and_aim` |
| `anim.state_machines` | real | inertial / crossfade / cut transitions, priority, exit time, conduits, nested machines; `state_machine_transitions_and_reports_active_state`, `inertial_transition_is_smooth_where_a_cut_pops`, `transition_priority_exit_time_and_conduit`, `nested_state_machine_and_trigger_and_notify_conditions` |
| `anim.blend_spaces` | real | 1D and 2D (Delaunay barycentric, clamped); `blend_space_1d_blends_root_motion_and_pose`, `blend_space_2d_is_delaunay_barycentric_and_clamps_outside` |
| `anim.inertialization` | real | critically damped spring inertializer, used by transitions, linked-layer swaps and motion-matching jumps; `linked_layer_swap_is_inertialized` |
| `anim.control_rig` | real | data-driven `ControlRigDef` with joint limits, solved inside the graph (`control_rig_node_foot_placement_and_aim`); `control_rig.rs` tests |
| `anim.fbik` | real | two-bone (hinge aware), CCD, FABRIK, FBIK with limits; `two_bone_reaches_target_and_respects_pole`, `ccd_and_fabrik_reach_and_joint_limits_hold`, `full_body_ik_moves_pelvis_to_reach_low_target`, `foot_placement_plants_feet_on_uneven_ground` |
| `anim.motion_matching` | real | `anim_pose_search.rs` quantised features (one byte per dimension), AABB block pruning, tag filters; graph node `MotionMatch`; `pruned_search_equals_brute_force`, `picks_clip_matching_desired_velocity`, `motion_match_node_selects_clip_for_velocity_and_inertializes_jump` |
| `anim.motion_warping` | real | `anim_warp.rs` + `warp:<name>` notify states; `motion_warping_lands_root_motion_on_the_target`, `respects_actor_yaw_and_scale_limits` |
| `anim.compression` | real | `anim_compress.rs` per-axis variable bit rate + key reduction, error verified in world space; `error_is_bounded_and_ratio_is_real`, `bytes_roundtrip_exactly_and_reject_corruption` |
| `anim.morph_targets` | real | glTF morph targets plus `morph:*` curves drive weights on the skinned mesh |
| `anim.lip_sync` | real | `anim_lipsync.rs` acoustic analysis (cepstral formants) to visemes and `morph:` curves; `five_vowels_are_told_apart_across_pitches_and_sample_rates`, `short_gap_between_vowels_closes_the_lips_and_curves_drive_morphs` |
| `anim.budget_allocator` | real | `anim_budget.rs` plan from a ms budget, staggered evaluation, pose interpolation for skipped frames; `plan_fits_the_budget_and_spares_important_characters`, `budgeted_crowd_interpolates_skipped_frames_and_keeps_root_motion` |
| `anim.layers_linked_graphs` | real | `Linked` nodes with swappable layer graphs; `linked_layer_swap_is_inertialized` |
| `anim.pose_assets` | real | pose assets driven by parameters; `pose_asset_weights_driven_by_param` |
| `anim.sockets_attachment` | real (API) | `AnimGraphInstance::socket_world` / `joint_world`; `socket_follows_the_animated_joint`. The renderer attachment of props is not wired. |
| `anim.animation_sharing` | real | `anim_crowd.rs` `SharedAnimGroup`: few leaders serve many followers; `shared_group_serves_many_followers_from_few_leaders` |
| `anim.crowds_vat` | partial | CPU bake of vertex animation textures with quantisation bounds (`bake_vat`, `vat_bake_matches_skinning_and_quantises_within_bounds`). No GPU vertex shader samples it yet. |
| `anim.digital_human` | partial | `anim_digital_human.rs`: rig validator, facial coverage report, reproportioning that moves the mesh with the bones. No face or body mesh authoring. |
| `anim.facial_animation` | partial | ARKit curve channels, morph targets and lip sync. No FACS solver or facial rig authoring. |
| `anim.mover` | partial | root motion moves the entity transform inside the sim. It is not routed through the physics character controller. |
| `anim.skeletal_mesh_lod` | partial | budgeted update rate, LOD skip of IK. No mesh LOD chain generation. |
| `anim.physics_anim_nodes` | missing | no ragdoll blend or physical animation node in the graph. |
| `anim.skeleton_editor`, `anim.sequence_editor`, `anim.skeletal_mesh_editor`, `anim.physics_asset_editor`, `anim.control_rig_editor`, `anim.curve_editor` | missing | graph and rig are authored as data (JSON); no studio panels were built in this package. |
| `anim.animation_insights`, `anim.rewind_debugger` | missing | no timeline recorder panel. The runtime exposes active state, weights and events for one. |
| `anim.live_link` | missing | no live capture source. |
| `anim.ml_deformer` | missing | no learned deformer runtime or training pipeline. |

Also not done: a script-side parameter bridge (scripts cannot set graph parameters yet; they can
receive `anim.notify`), ETAS replication wiring of montage snapshots (the snapshot type and apply
function exist and are tested), and conversion of the legacy `anim_graph_data.rs` graph into the
unified asset.

## Measured numbers

All on the development PC, release profile, `-j 2`.

| item | command | result |
| --- | --- | --- |
| 1,000 characters, 17 joints, state machine + 1D blend space + layered mask + inertialization | `cargo test --release --offline --locked -j 2 -p aether-core --lib benchmark_1000 -- --ignored --nocapture` | 2.03 ms/frame on 16 worker threads, 3.13 ms/frame on one thread |
| compression | `... -p aether-core --lib compression_report -- --ignored --nocapture` | bound 0.010 m: 31.3x, measured max error 0.0061 m; 0.002 m: 25.0x, 0.00195 m; 0.001 m: 14.2x, 0.00052 m; 0.0005 m: 11.3x, 0.00019 m |
| budgeted crowd, 1,000 characters | `... budgeted_crowd_report -- --ignored --nocapture` | unbudgeted 2.54 ms/frame (1000 evaluations); 2 ms budget 2.74 ms/frame (125 evaluations per frame, the rest interpolated); 1 ms budget 8.0 ms/frame wall on a busy machine (125 evaluations). The planner floors at 125 evaluations per frame, so budgets below that are not met. |
| pose search | `... pose_search_scale_report -- --ignored --nocapture` | 100,050 frames, 23 dims, 3,560 KiB; pruned 1.28 ms, brute force 1.32 ms per query (pruning gives little on this synthetic data) |
| lip sync | `... lipsync_report -- --ignored --nocapture` | 42 of 45 synthetic vowels classified; 10 s of audio analysed in 179 ms (56x real time) |

Tests: `cargo test --offline --locked -j 2 --no-fail-fast -p aether-core --lib --test anim_authored_runtime`
(513 + 1 new lib tests pass, 2 integration pass); `-p aether-player` (30 + 1 pass).
`cargo clippy --offline --locked -j 2 --workspace --all-targets -- -D warnings` is clean.

## Files changed outside the owned set

`aether-core/src/lib.rs` (module list), `aether-core/src/world_doc.rs` (`SmartAnimComponent` fields),
`aether-core/src/anim_graph.rs` and the other new `anim_*` modules (new files),
`aether-player/src/main.rs`, `pak_loader.rs`, `weather_hook.rs`, `aether-host/src/editor.rs`,
`aether-host/src/unreal_suite_tools.rs`, `aether-studio/src/shipped_view.rs`,
`aether-studio/src/physics_chars_panel.rs`, `docs/scripting/SYSTEMS.md`.
