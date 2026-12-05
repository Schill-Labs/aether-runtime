# World flags, quests and the encounter Director

Code: `crates/aether-core/src/quest_world/`. Examples: `assets/quests/`, `assets/director/`.
Schemas (generated from the Rust types): `quest_pack.schema.json`, `director.schema.json`;
regenerate with `AETHER_WRITE_SCHEMAS=1 cargo test -p aether-core --test quest_runtime`.

Status: a self-contained, host-authoritative module with agent tools and headless tests. **It is
not yet called by the player, the studio's play mode or a server.**

## Integrating

| Seam | What the game does |
|---|---|
| Tick | `QuestWorld::step(dt, &events, &queries)` once per simulation step; act on the returned notices |
| Events | build `GameplayEvent` values on the host only |
| World questions | implement `WorldQueries` (players, line of sight, ground, spawn points, items, conditions) |
| Agents | implement `AgentSpawner`; the default `AgentRoster` only records them |
| Save | `QuestWorld` implements `SaveSection` (`section_id`, `section_version`, `write_section`, `read_section`) |
| Network | send `replication_since(player, last_version)`; apply `state` with `WorldState::apply_delta` |

Report a Director agent's death as `killed` with its `agent` id, or let `AgentSpawner::status`
say it is not alive. A handle with no status counts as lost, not killed.

Rewards the module cannot carry out itself (`grant_item`, `grant_xp`, `emit`) arrive as quest
notices; the game acts on them.

## State

Flags, counters and text values live per `world`, `party:<n>` or `player:<n>`. A pack may declare
them with a type, scope and default; declared types are enforced. Every change raises one version
number. A delta since version N holds only what changed, or everything when N is too old.

## Quests

A quest has a scope (one instance per world, party or player), steps, objectives and rules.
Objective goals: `reach_area`, `interact`, `collect`, `build`, `survive`, `timer`, `kill`, `event`,
`flag`.

Co-op rules:
- `credit: shared` adds everyone's progress together; `each_player` needs every connected member.
- A late joiner receives the current state. After a load everyone is disconnected; send the joins
  of players who return together in one `step`, or an `each_player` objective can complete on
  the first one back.
- A player who leaves is no longer waited for. Time stands still for an instance with nobody
  connected.

Failure rules are checked before completion and fire once until their conditions turn false again.
They can fail the quest, restart the step or jump to another step.

Hot reload: `watch_definitions` then `poll_reload`. A change is taken only when all changed files
are valid together; until then the running definitions stay and each poll reports why.

## Director

One tension value per group (players of a party within `split_distance_m` of each other), in
`build_up`, `peak` or `relax`. Every tick the input rules change tension; in `peak` an event may
roll; ambient events roll in `build_up`. All numbers are in the tuning file.

- Spawn points are at least `min_distance_m` from every player and every sampled point of the body
  must be hidden from every player's eye. The game's `line_of_sight` decides what blocks.
- Events asked for by a quest or by hand skip the roll, cooldowns and tension state, still obey
  budget and caps, and keep looking for cover until they find it. Asking again while one is still
  waiting adds nothing.
- Rolled events give up after `retry_limit` ticks.
- Numbers from the game that are not finite are ignored or replaced by neutral values. Events
  from players who are not connected reach nobody, and a kill that names no player credits nobody.
- Agents beyond `despawn_distance_m` for `despawn_after_s` are removed.
- An event with a `duration_s` ends when it expires, but its living agents stay tracked until
  killed or left behind.
- Same seed, same inputs: same decisions, however the time is cut into `step` calls.

Quests hear `encounter.started.<event>`, `.cleared.`, `.abandoned.`, `.expired.` and `.cancelled.`
as custom events.

## Saving

A save holds flags, quest progress and Director state, not definitions: load the definitions first.
Loading is all or nothing; damaged data is refused. Tracked agents are re-created through the
spawner with `restored: true` at their saved positions (health and AI memory are the AI system's
to save). Progress for quests no longer in the files is kept but dormant.

## Editor panels: reading and editing live

| Call | Use |
|---|---|
| `QuestWorld::revision()` | two counters (runtime, definitions); redraw when they change |
| `QuestWorld::inspect()` | flags with defaults and declared types, players, quest views, Director state |
| `QuestWorld::definitions()` | the running quest packs merged into one, Director tuning, watched paths |
| `QuestWorld::edit(&Edit, &queries)` | one change, applied entirely or not at all; `edit_schema()` describes them |
| `QuestWorld::save_definitions(quest_file, director_file)` | write the running definitions and watch those files |

All of these are plain serde types. Edits cover flags; quest start, step jump, objective progress,
timers, fail, reset; encounter request and cancel, agent despawn, tension, cooldowns, tier,
difficulty; one tuning value by JSON pointer or the whole tuning; adding, replacing and removing
quests, flag declarations and areas. A definition edit lives in memory and stops the file watch for
that part until saved or reloaded. Saving writes one merged quest file; it does not rewrite a
directory of packs. There is no undo and no Studio panel here.

```json
{"op":"set_tuning","pointer":"/roll/max_probability","value":0.4}
{"op":"goto_step","quest":"example.outpost","owner":{"party":1},"step":"hold"}
```

## Agent tools

`quest_load`, `quest_reload`, `quest_inspect`, `quest_advance`, `quest_control`, `world_flags`,
`director_inspect`, `director_control`, `quest_save`, `quest_restore`, `quest_snapshot`, `quest_edit`
(`crates/aether-host/src/quest_tools.rs`). They run on the agent session's own quest world and a
simulated query world, not on scene entities, and are outside scene undo and project files.

Tool paths are relative to the project folder and may not leave it. Saves end in `.questsave`;
definition files are read from `.json` files (or a directory) and written only to
`*.quests.json` and `*.director.json`.

```json
{"tool":"quest_load","args":{"quest_paths":["assets/quests"],"director_path":"assets/director/example_director.json","seed":7}}
{"tool":"quest_advance","args":{"dt":1,"players":[{"id":1,"position":[0,0,0]}],"events":[{"type":"player_joined","player":1}]}}
```

## Content outside this repository

`AETHER_GAME_CONTENT_DIR=<dir> cargo test -p aether-core --test quest_scenario external_game -- --ignored --nocapture`
loads `<dir>/quests/*.json` and `<dir>/director/director.json` and plays every quest to the end
with scripted events. The test is ignored unless asked for, and fails without the variable.

## Not modelled

Base raids, events that target structures, view direction or darkness in the sight test, water or
navigation surfaces (the game's `WorldQueries` must provide them), and any agent behaviour.
