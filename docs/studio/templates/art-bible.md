# Art bible

The contract art direction hands to every asset spec. Naughty Dog's outsource talks treat the style bible as part of the pipeline, not a mood board that expires. Keep this one short and testable against Aether's PBR gates.

## Pillars

Three style pillars. Each one says what to add and what to refuse. "Cinematic" is not a pillar. "Wet concrete, one practical light, no chrome" is a pillar.

## Shape language

Silhouette rules in one paragraph: large masses, how much thin geo is allowed, where the eye should land at 512 px/m. Hero reads at LOD0. Foliage reads as a mass, because its cap is 8_000 tris.

## Palette

List hex colors and the job of each (key, fill, accent, UI). Albedo textures must land in mean sRGB `[30, 240]` or validate warns `AE-VAL-0301` / `AE-VAL-0302`. A palette that lives at 0 or 255 will fail that check. UI may be hotter. World albedo may not.

## Materials

| Map | Rule | Code if you miss |
| --- | --- | --- |
| Albedo | Flat lighting only. No AO multiplied in, no directional bake. Pearson r vs `normal.y` stays under 0.85. | `AE-VAL-0305`, `AE-GEN-0501` |
| Metal | 0 or 1, tolerance 0.1. | `AE-VAL-0303` |
| Roughness | Variation above a flat map (variance under 1e-6 fails). | `AE-VAL-0304` |
| Normal | Preset `normal_map`: `flip_green` true, `compress` `bc5`, `srgb` false. glTF channel order. | `AE-IMP-0303` if the preset name is wrong |
| Lightmap UV | UV2 on hero and environment. Quality ≥ 0.85 or it does not ship. | `AE-GEN-0410` |

Texel density is guidance: 256 px/m background, 512 environment, 1024 hero close-up, 2048 first person. Formula: texture edge ≈ px/m × metres of that chart. A 2 m prop at 512 px/m wants about a 1024 map, which fits the prop cap of 2048. A 4 m hero surface at 1024 px/m wants a 4096 map, which is the hero cap. Denser than that means a second chart or a smaller prop, not a 8192 texture. The decoder cap is 16384 (`AE-IMP-0302` above it). Cook may still clamp to the tier (1024 on Switch).

## Naming and axes

`SM_`, `SK_`, `T_`, `M_`, `A_`, `VO_` then a name. Pattern `^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$`. Y-up. Metres. Pivot at the base center (bottom of the bounds, centered on XZ). Epic's sample-project prefixes are the same idea. The regex is what `aether-asset validate` actually runs (`AE-VAL-0101`).

## References

Images and phrases. No "make it pop". If a reference needs a material the table forbids, the reference loses.
