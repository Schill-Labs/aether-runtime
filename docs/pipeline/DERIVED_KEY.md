# `derived_key` (for the cook cache)

`aether_core::import_preset::derived_key(meta, source_bytes) -> [u8; 32]` is the content key a later cook cache should use. This package does not build that cache.

The key is SHA-256 of:

1. the domain string `aether.derived_key.v1`
2. `IMPORTER_VERSION` (`u32` little-endian). Bump it when the same settings start producing different imported bytes.
3. `settings_hash` of the effective import settings stored on the sidecar
4. SHA-256 of the source bytes

No path, asset id, or hostname is in the key. Two machines with the same sidecar settings and the same bytes get the same key.

## What the hash covers

Effective fields: `preset`, `scale`, `up_axis`, `flip_green`, `channel_convention`, `lods`, `collision`, `uv2`, `tex_max_px`, `compress`, `srgb`, plus extra sidecar keys such as `color_space`. Floats are hashed as IEEE bits.

`source_values` and `asset_settings` are bookkeeping for reimport. They are not hashed on their own. The top-level fields are the effective values (overrides already applied).

## Precedence

First match wins:

1. explicit override (`overrides`, or a non-default `ImportOptions` field)
2. asset settings
3. preset (explicit name, then the sidecar, then a folder `_import.json`, then `presets/import/default.json`, then the type preset)
4. type default (`mesh`, `texture`, `audio`, `level`, `material`, …)

Project preset files live in `presets/import/*.json` (`prop`, `hero`, `character`, `foliage`, `ui`, `environment`, `ui_texture`, `normal_map`, plus one file per asset type). `reimport_asset` reads those files and writes the resolved values into the sidecar. Import after that, and `derived_key`, use the sidecar plus the built-in table for any field the sidecar still omits. An edited preset file moves the key when something reimports.

`AE-IMP-0301` is a warning: a reimport changed a source value, and an editor override hid it. The override is kept.

Schema v1 sidecars migrate to v2 on load. `color_space` and `channel_role` stay on the map so the cook's ORM check still sees them.
