# Project validation

`aether-validate` checks a project against `aether.rules.json` and returns an [`aether.diag.v1`](../diag/README.md) report. C3's `aether-asset validate --json` should call this library. The binary in this crate is the same entry point:

```text
aether-validate validate <project|asset> [--rules <file>] [--json] [--changed-since <git-rev>]
```

Exit `0` when the report has no errors, `1` when it has any error, `2` on usage (missing path, bad flag, bad rules file, bad git rev). Warnings do not fail the run. `--json` prints one JSON document and nothing else.

## Library

```rust
let report = aether_validate::validate_project(&aether_validate::ValidateOptions {
    project: path,
    rules: None,            // default: <project>/aether.rules.json, else built-in defaults
    changed_since: None,    // git rev; only changed and untracked assets are reported
})?;
let code = aether_validate::report_exit(&report); // 0 or 1
```

`aether_validate::run` parses argv. `aether_validate::evaluate` checks assets you already measured (glTF from the host importer). Fill `ProjectAsset` and leave `None` for anything you did not measure; that rule is skipped.

This crate does not link `aether-host` or `aether-core`. A host import measures triangles, materials, extents, and pixels; validation only applies policy.

## Rules file

Schema id: `aether.rules.v1`. Unknown keys are rejected. Omitted keys keep these defaults:

| key | default |
|---|---|
| `mesh.tris.max` | prop 20000, hero 120000, character 80000, foliage 8000, ui 2000, default 20000 |
| `texture.max_px` | default/prop/foliage 2048, hero/character/ui 4096 |
| `lod.min_levels` | 3 |
| `materials.per_mesh.max` | 4 |
| naming | `^(SM\|SK\|T\|M\|A\|VO)_[A-Za-z0-9_]+$` |
| albedo | mean sRGB byte in 30..=240 |
| metal | every texel within 0.1 of 0 or 1 |
| roughness | not a constant, when `roughness_nonflat` is true |
| manifold | on (catalog warning) |
| degenerate tris | on (catalog error) |
| scale | largest extent in 0.01..=500 metres |
| up axis | Y. Fires when one axis is at least 1.5× each of the other two and it is not up |
| missing ref | error |
| unused ref | warning |

`warn` and `error` in the file both enable a check. The catalog owns the severity. `off` skips it. An empty naming pattern turns naming off.

Class for the maps, first hit wins:

1. `assets[<path>].class`
2. sidecar `<file>.aether.meta` → `import_settings.class`, else `import_settings.tags[0]`, else `tags[0]`, when `class_from` is `meta.tags`
3. longest `folders` prefix `class`
4. `prop` for meshes, `default` otherwise

Budget numbers, first hit wins: asset scalar, folder scalar, class map, `default` map. Folder keys are directory prefixes (`props` and `props/` are the same). Asset keys are project-relative paths.

LOD count is the source file plus consecutive siblings `Name_LOD1.obj`, `Name_LOD2.obj`, …. `Name_LOD1` itself is not a source.

## What is measured

| file | rules |
|---|---|
| `.obj` | triangles, materials (`usemtl`), manifold, degenerate tris, extent, up axis, LODs, baked light, naming, refs (`mtllib`) |
| `.ppm` | size, albedo / metal / roughness / ORM from the stem suffix, naming, unused |
| `.png` | size and naming only |
| `.mtl` | refs (`map_Kd`, `map_ORM`, `map_Bump`, …), naming, unused |

Stem suffixes: `_ORM` (roughness in G, metal in B), `_N` / `_Normal`, `_M`, `_R`. Anything else is albedo.

Baked light is a Pearson correlation between albedo luminance (sampled at the vertex UV) and the up-component of the vertex normal. `|r| >= 0.85` with at least 6 samples emits `AE-VAL-0305`.

A reference that escapes the project or points at a missing file is `AE-REF-0001`.

## Codes

| code | when |
|---|---|
| `AE-VAL-0001` | the file could not be parsed |
| `AE-VAL-0101` | stem does not match the naming pattern |
| `AE-VAL-0201` | triangle budget |
| `AE-VAL-0202` | texture budget |
| `AE-VAL-0203` | materials per mesh |
| `AE-VAL-0301` / `0302` | albedo mean too dark / too bright |
| `AE-VAL-0303` | metalness not near 0 or 1 |
| `AE-VAL-0304` | roughness is flat |
| `AE-VAL-0305` | baked lighting heuristic |
| `AE-VAL-0401` | non-manifold edges |
| `AE-VAL-0402` | degenerate triangles |
| `AE-VAL-0403` | extent outside `scale_m` |
| `AE-VAL-0404` | dominant axis is not up |
| `AE-VAL-0405` | fewer LODs than the minimum |
| `AE-VAL-0501` | texture or material is not referenced |
| `AE-REF-0001` | a reference does not resolve |

Auto-apply hints (`fix.auto: true`): `decimate_to_budget`, `resize_texture`, `adjust_albedo_levels`, `snap_metalness`, `drop_degenerate_tris`, `rescale_to_meters`, `rotate_up_axis`, `generate_lods`. The others need a person.

## Limits

Symlinks are skipped. Files over 32 MiB are a parse error. Pixel rules skip images over 8 megapixels; the size rule still runs. Naming patterns support `^$`, literals, one `(a|b)` group, and `[...]` with `+` or `*`. glTF triangle counts wait until the caller fills `ProjectAsset`.
