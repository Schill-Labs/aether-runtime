# Aether Definition Schemas (`docs/defs/`)

All game content in Aether is authored as JSON files inside a content-pack directory and loaded at runtime by `aether_core::defs::DefRegistry`.

The Draft-07 JSON Schemas in this directory are generated directly from the Rust definition structs in `crates/aether-core/src/defs.rs` and verified by unit tests (`defs::tests::docs_defs_schemas_match_rust_types`) so they never drift from engine code.

## Schema Files

- `def_file.schema.json` — Top-level envelope for any `.json` file in a content pack (`schema_version` + arrays for any subset of record kinds).
- `item.schema.json` — `ItemDefinition` (`items` array).
- `recipe.schema.json` — `RecipeDefinition` (`recipes` array).
- `building_tier.schema.json` — `BuildingTierDefinition` (`building_tiers` array).
- `building_piece.schema.json` — `BuildingPieceDefinition` (`building_pieces` array).
- `station.schema.json` — `StationDefinition` (`stations` array).
- `loot_table.schema.json` — `LootTableDefinition` (`loot_tables` array).
- `skill.schema.json` — `SkillDefinition` (`skills` array).
- `tunable.schema.json` — `TunableDefinition` (`tunables` array).

## Rules

1. **Stable string IDs**: Every record `id` must match `^[a-z0-9][a-z0-9_.-]{0,63}$` and be unique per kind across all files in the pack. Saves store string IDs, never array indices.
2. **Checked cross-references**: Recipes reference `items`, `stations`, and `skills`; building pieces reference `building_tiers`, `upgrade_to_id`, and `items`; loot tables reference `items` and other `loot_tables` (cycles rejected). Validation errors always report `file`, `record_kind`, `record_id`, and `field`.
3. **Unknown fields rejected**: All record types use strict schemas (`deny_unknown_fields`).
4. **Hot reload**: The host watches the loaded pack directory via `notify` and polls for `.json` changes on every host tool/tick call (as well as explicit `defs_reload`). Valid changes reload atomically, preserve live `defs_set_field` overrides whose targets remain valid, and re-check placed buildings and inventories. If a changed file has syntax, range, or cross-reference errors, the reload is rejected and previous live values remain active.
5. **Live tuning & provenance**: Use `defs_set_field` to edit a value live and `defs_explain` to inspect which file, record, and field a live value came from.

## Minimal Neutral Example

```json
{
  "schema_version": 1,
  "items": [
    {
      "id": "plank",
      "display_name": "Plank",
      "category": "resource",
      "tier": 1,
      "weight_kg": 1.5,
      "max_stack": 30,
      "raw_material": true,
      "balance_tag": "N",
      "tunable_fields": ["weight_kg", "max_stack"]
    }
  ],
  "tunables": [
    {
      "id": "building.cell_size_m",
      "value": 2.5,
      "min": 1.0,
      "max": 10.0,
      "unit": "m",
      "description": "Horizontal lattice cell size in metres",
      "balance_tag": "N",
      "live_editable": true
    }
  ]
}
```
