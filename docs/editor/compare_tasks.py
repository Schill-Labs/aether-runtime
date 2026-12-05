"""Write comparison.json and comparison.md from the two editors' task timings.

    python docs/editor/compare_tasks.py <evidence>/tasks

reads <evidence>/tasks/tasks.json (written by the `editor_tasks` test) and every
<evidence>/tasks/unreal/run*.json (written by `unreal_tasks.py`). Nothing is edited by hand.
"""

import json
import statistics
import sys
from pathlib import Path

# Where the two sides do not do the same work. Keep in step with the two task scripts.
SCOPE = {
    3: "Unreal selection reads back empty headless; actors transformed directly.",
    7: "Unreal: import only. Aether: import, place and draw a frame.",
    8: "Unreal rejected the minimal ASCII test FBX; Aether read it.",
    9: "Unreal: import PNG and HDR only. Aether: import, assign texture and sky, draw two frames.",
    10: "Both import a file then place it (Aether a grid, Unreal the lantern).",
    16: "Aether also opens a second Studio to reopen in.",
    19: "Unreal: registry search only. Aether: imports two files, then searches.",
}

CONDITIONS = (
    "Same machine for both. Both warm and in-process: each side is timed inside an already "
    "running program with the files in the OS cache. Process start is not included."
)


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def cell(value, missing):
    return missing if value is None else "%s" % value


def main(folder):
    aether = load(folder / "tasks.json")
    runs = [load(p) for p in sorted((folder / "unreal").glob("run*.json"))]
    if not runs:
        raise SystemExit("no Unreal runs in %s" % (folder / "unreal"))
    rows = []
    for index, ours in enumerate(aether["tasks"]):
        theirs = [run["tasks"][index] for run in runs]
        assert all(t["task"] == ours["task"] for t in theirs), "task order differs"
        values = [t["scripted_ms"] for t in theirs]
        unreal = None if None in values else statistics.median(values)
        notes = sorted({t["note"] for t in theirs if t["note"]})
        rows.append({
            "task": ours["task"], "title": ours["title"],
            "aether_ms": ours["scripted_ms"], "unreal_ms": unreal,
            "unreal_note": "; ".join(notes), "scope": SCOPE.get(ours["task"], ""),
        })
    result = {
        "unreal_engine": runs[0]["engine"],
        "unreal_mode": "UnrealEditor-Cmd python commandlet with -nullrhi, median of %d runs" % len(runs),
        "aether_mode": "%s test binary, offscreen with frames drawn, %s" % (aether["build"], aether["statistic"]),
        "conditions": CONDITIONS,
        "tasks": rows,
    }
    with open(folder / "comparison.json", "w", encoding="utf-8", newline="\n") as handle:
        json.dump(result, handle, indent=2)
    lines = [
        "# Aether Studio and Unreal Editor %s, scripted task times" % runs[0]["engine"].split("-")[0],
        "",
        "Machine milliseconds, not human time; nobody was timed in either editor, so how long a person takes is **unknown** for both.",
        CONDITIONS,
        "Aether: %s. Unreal: %s." % (result["aether_mode"], result["unreal_mode"]),
        "The two columns are not like for like: Unreal ran headless with no frame drawn (`-nullrhi`), Aether draws frames and checks the result, and some tasks differ in scope (last column).",
        "This table does **not** show that Aether is faster on each task.",
        "",
        "| # | task | Aether ms | Unreal ms | why unknown / scope |",
        "|---|---|---|---|---|",
    ]
    for r in rows:
        why = " ".join(t for t in (r["unreal_note"], r["scope"]) if t)
        lines.append("| %d | %s | %s | %s | %s |" % (
            r["task"], r["title"], cell(r["aether_ms"], "not possible"),
            cell(r["unreal_ms"], "unknown"), why))
    with open(folder / "comparison.md", "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
