#!/usr/bin/env python3
"""Hand-written scripted driver solving Brief 02 (Top-Down Wave Survival)
using ONLY tools in Brief 02's `allowed_tools`.

Supports both HTTP (`POST /aether/call`) and MCP stdio (`bench/b2p/mcp_proxy.py`)
selected via `AETHER_B2P_TRANSPORT`.
"""

from __future__ import annotations

import os
import sys
from typing import Any

from bench.b2p.drivers.scripted_brief1_driver import ToolClient

BRIEF2_SCRIPT = """
var score = 0;
var wave = 1;
var won = 0;
var lost = 0;

on begin_play {
    set_var("score", 0);
    set_var("wave", 1);
    set_var("won", false);
    set_var("lost", false);
    set_health("player", 100.0);
}

on tick {
    if won < 0.5 {
        if lost < 0.5 {
            let step_d = 0.75 * dt();
            let dmg = 30.0 * dt();

            let e0 = nth_tagged("enemy", 0);
            if e0 > 0 {
                move_toward(e0, "player", step_d);
                let d0 = distance_xz(e0, "player");
                if d0 >= 0.0 {
                    if d0 <= 1.6 {
                        damage("player", dmg);
                    }
                }
            }

            let e1 = nth_tagged("enemy", 1);
            if e1 > 0 {
                move_toward(e1, "player", step_d);
                let d1 = distance_xz(e1, "player");
                if d1 >= 0.0 {
                    if d1 <= 1.6 {
                        damage("player", dmg);
                    }
                }
            }

            let e2 = nth_tagged("enemy", 2);
            if e2 > 0 {
                move_toward(e2, "player", step_d);
                let d2 = distance_xz(e2, "player");
                if d2 >= 0.0 {
                    if d2 <= 1.6 {
                        damage("player", dmg);
                    }
                }
            }

            if key_down("Space") {
                let target = nearest_tagged("player", "enemy", 2.0);
                if target > 0 {
                    despawn(target);
                    score = score + 100;
                    set_var("score", score);
                    emit_event("enemy_defeated");
                }
            }

            let hp = get_health("player");
            set_var("player_health", hp);
            if hp <= 0.0 {
                lost = 1;
                set_lose(true);
            }

            if lost < 0.5 {
                let rem = count_tagged("enemy");
                if rem <= 0 {
                    if score > 0 {
                        won = 1;
                        set_win(true);
                    }
                }
            }
        }
    }
}
"""


def main() -> int:
    transport = os.environ.get("AETHER_B2P_TRANSPORT", "http")
    host_url = os.environ.get("AETHER_B2P_HOST_URL", "")
    mcp_proxy = os.environ.get("AETHER_B2P_MCP_PROXY_SCRIPT", "")
    scene_out = os.environ.get("AETHER_B2P_SCENE_OUT", "")
    if not host_url:
        sys.stderr.write("scripted_brief2_driver: AETHER_B2P_HOST_URL is required\n")
        return 2

    with ToolClient(transport, host_url, mcp_proxy) as client:
        # 1. Open-top 20x20 m arena (floor + 4 perimeter walls so overhead camera is unoccluded)
        client.call(
            "native_greybox",
            {
                "action": "spawn_brush",
                "kind": "box",
                "id": "arena_floor",
                "size": [20.0, 0.4, 20.0],
                "position": [0.0, -0.2, 0.0],
            },
        )
        for wid, size, pos in [
            ("arena_wall_north", [20.8, 2.4, 0.4], [0.0, 1.2, -10.2]),
            ("arena_wall_south", [20.8, 2.4, 0.4], [0.0, 1.2, 10.2]),
            ("arena_wall_west", [0.4, 2.4, 20.0], [-10.2, 1.2, 0.0]),
            ("arena_wall_east", [0.4, 2.4, 20.0], [10.2, 1.2, 0.0]),
        ]:
            client.call(
                "native_greybox",
                {
                    "action": "spawn_brush",
                    "kind": "box",
                    "id": wid,
                    "size": size,
                    "position": pos,
                },
            )

        # 2. Spawn player at origin and 3 perimeter enemies
        def _spawn(kind: str, tag: str, x: float, y: float, z: float, scale: float = 1.0) -> int | None:
            args: dict[str, Any] = {"kind": kind, "tag": tag, "x": x, "y": y, "z": z}
            if scale != 1.0:
                args["scale"] = scale
            r = client.call("spawn", args)
            res = r.get("result") if isinstance(r.get("result"), dict) else {}
            eid = res.get("id")
            return int(eid) if isinstance(eid, (int, float)) else None

        player_id = _spawn("monolith", "player", 0.0, 0.0, 0.0)
        enemy_ids = [
            _spawn("drone", "enemy", 0.0, 0.0, -7.5, scale=1.0),
            _spawn("drone", "enemy", 7.5, 0.0, 0.0, scale=1.0),
            _spawn("drone", "enemy", -7.5, 0.0, 0.0, scale=1.0),
        ]

        if player_id is not None:
            client.call("set_material", {"id": player_id, "material": "cobalt"})
        for eid in enemy_ids:
            if eid is not None:
                client.call("set_material", {"id": eid, "material": "crimson"})

        # 3. Lighting, HUD, and overhead camera framing
        client.call(
            "native_set_point_lights",
            {
                "lights": [
                    {"position": [0.0, 8.0, 0.0], "color": [1.0, 0.98, 0.94], "intensity": 30.0, "radius": 28.0},
                    {"position": [0.0, 4.0, -7.0], "color": [1.0, 0.35, 0.25], "intensity": 12.0, "radius": 14.0},
                ]
            },
        )
        client.call(
            "native_render_config",
            {
                "camera": {
                    "eye": [0.0, 18.0, 14.0],
                    "target": [0.0, 0.0, 0.0],
                    "up": [0.0, 1.0, 0.0],
                    "fovy_deg": 55.0,
                }
            },
        )
        # 4. Attach real wave survival script & save scene
        client.call("native_script", {"action": "compile_and_reload", "source": BRIEF2_SCRIPT})
        client.call("observe", {"limit": 64, "compact": False})
        client.call("world_hash", {})
        if scene_out:
            client.call("native_save_aether", {"path": scene_out})

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
