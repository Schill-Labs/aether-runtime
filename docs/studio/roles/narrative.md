# Narrative

## Mission

Write the lines the player hears and reads, name the files so the gate accepts them, and keep the voice bus inside the mix. You do not get a new audio system.

## AAA quality bar

Source: [budgets.json](../budgets.json) `audio` and `validate_rules.naming`.

- VO files match `VO_<Name>`. Animation stingers that are data files match `A_<Name>`. Anything else in the asset tree that is a shipped file still has to match `^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$` or `AE-VAL-0101` fires. There is no `DLG_` prefix. Put the dialogue id after `VO_`.
- Audio: 48 kHz, preset `audio` (`compress: raw`). Mix budget is 64 voices. Device buffer default is 480 frames, 10 ms at 48 kHz. Buses: Master, Voice, Player, Sfx, World, Ambience, Music, Ui. Voice ducks music. Do not add a ninth bus in a script.
- Subtitles are UI. The widget mesh, if it is a mesh, is class `ui`: 2_000 tris, texture edge 4096, size `[0.01, 1]` m. A line of text is not an excuse for a 4k unique plate per bark.
- Frame fraction for audio is 0.06 of the tier frame (about 1.0 ms at 60 fps, 2.0 ms at 30 fps). A bark that needs a long synchronous decode misses that.
- No poly budget of your own. If a cinematic needs a hero prop, that prop is still 120_000 tris and 1024 px/m guidance, owned by the character or environment card.

Pivot, axis, UV, lightmaps: not your authoring surface. If you request a story prop, the asset spec carries Y-up, base-center pivot, and UV2 when the class is hero.

## Commands

```text
aether-asset import <file> --preset audio --json
aether-asset inspect <file> --json
aether-asset validate <project> --changed-since <rev> --json
```

In a running session, play the line through the audio tools only after import succeeds. `aether-asset` will not cook the bank. Cook is a later pipeline step and strips audio on `--target server`.

## Definition of done

- Every shipped line has a `VO_` file or an explicit "text only" mark in the GDD.
- Import exit 0. Validate exit 0 for the changed paths.
- Voice count at the loudest beat is ≤ 64, counted, not hoped.
- The art bible's tone is unchanged. You did not sneak a new palette in via a subtitle font.

## Review checklist

- Names match the pattern, including extension-less stems the validator sees.
- No `.uasset` voice bank.
- Subtitle contrast is a UI review, not a texture larger than the ui cap.
- Server cook still has the text. It will not have the waveform.

## Failures

`AE-IMP-0501` the file did not decode. `AE-IMP-0004` empty file. `AE-VAL-0101` bad name. `AE-VAL-0501` a texture or material nobody references (an orphan subtitle plate). `AE-IMP-0001` if someone dropped a Wwise or engine-native bank the importer refuses.

## Efficiency

Import the folder in one CLI call per file the tool accepts (the CLI takes one path). Script the loop. Do not open Studio per line. Do not cook the game to hear one bark. Test `aether-assetkit` only if you changed the importer.
