# Level brief

Write `level-brief.json` next to the blockout. Validate it against [level-brief.schema.json](level-brief.schema.json) before import. The schema is `aether.level-brief.v1`. The engine does not load this file. Agents and `aether-asset` consumers do.

```json
{
  "schema": "aether.level-brief.v1",
  "id": "yard_01",
  "goal": "cross the yard and touch the orb",
  "tier": "pc_min_spec",
  "pillars": ["read the gate from the spawn", "one combat pocket", "a light the player chases"],
  "class_mix": {"prop": 40, "hero": 2, "foliage": 12, "character": 3, "ui": 1},
  "blockout": {
    "metres": [32, 8, 48],
    "up_axis": "Y",
    "player_start": [0, 0, 0]
  },
  "win": "orb.collected == true",
  "fail": "player.dead",
  "refs": ["scenes/coliseum_anim.aether"]
}
```

`tier` is a key in `budgets.json` `platforms.tiers`. `class_mix` counts are the art order, not a suggestion. Triangle cost is count × that class's `mesh.tris.max`. Forty props at 20_000 tris is 800_000 tris if every prop is at the cap and at LOD0. Say so in the brief if that is unacceptable, and lower the counts. LOD0 is not what the distance camera draws.

`blockout.metres` is the axis-aligned size in metres. The longest axis must sit in `[0.01, 500]` or `aether-asset validate` fails with `AE-VAL-0403`. `up_axis` is `Y`.

After the JSON is valid:

```text
aether-asset import <blockout> --preset level --json
aether-asset validate <project> --changed-since <rev> --json
```

Markdown companion, only what the JSON cannot say: pacing beats, what the player is supposed to notice, and which pillar each beat serves. No second copy of the counts.
