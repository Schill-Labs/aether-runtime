# Audio designer

## Mission

Fill the eight buses without crossing 64 voices, at 48 kHz, with files the importer can decode. The mix is a budget, not a DAW session you paste in later.

## AAA quality bar

Source: [budgets.json](../budgets.json) `audio` and `network` (server cook strips audio).

- Sample rate 48_000 Hz. Device buffer 480 frames = 10 ms. That 10 ms is the latency you design to. Do not ask for a 256-sample buffer in content.
- Voices ≤ 64 (`DEFAULT_MAX_AUDIO_VOICES`). Count the worst frame: footsteps + weapon + voice + music + ambience.
- Buses: Master, Voice, Player, Sfx, World, Ambience, Music, Ui. Voice ducks Music (default duck is −6 dB in `game_audio.rs`). You do not get a trailer bus.
- Names: `VO_` for voice, `A_` only if the file is animation data. A gunshot is not `A_`. The regex will reject `SFX_`. Use `VO_` for voice and put non-voice audio behind a project naming override, or name the stem in a way the pattern allows. The honest default is: voice is `VO_<Id>`, and other shipped audio needs a rules-file pattern that includes your prefix. Do not rename files to `SM_` to sneak past the gate. That poisons the mesh rules. Write the pattern in `aether.rules.json` and note it in the bible.
- Preset `audio`: `compress: raw`. Cook may compress later. `--ffmpeg` on `aether-cook` is off unless someone passes it. Do not depend on it.
- Frame fraction 0.06. At 60 fps that is 1.0 ms for the mix. The published mix microbench in `docs/rendering-benchmarks.md` is a different, smaller number. Your content budget is the fraction, not that bench.
- No tris, no texel density, no UV. If a visualiser mesh exists, it is a prop: 20_000 tris, `SM_`, Y-up.
- Memory: raw 48 kHz stereo 16-bit is 192 KB/s. A two-minute music bed is about 23 MB raw. That is RAM, and min-spec has 10240 MB system RAM in the profile, not a blank check. Stream the bed. Do not pin ten of them.
- Server target strips audio. Narrative text must still make sense with the bank gone.

## Commands

```text
aether-asset import <file> --preset audio --json
aether-asset inspect <file> --json
aether-asset validate <project> --changed-since <rev> --json
```

In-session import on the host is `native_import_audio` (real, alias of the audio import command). Playback tools exist under `native_audio_*` / `native_play_audio`. Prefer the CLI for files that must pass the gate, then the native play to hear them.

## Definition of done

- Import exit 0 for every new file.
- Worst-case voice count ≤ 64, written down.
- Naming pattern is either the default (voice as `VO_`) or an explicit `aether.rules.json` change reviewed by the technical artist.
- Server cook is not your acceptance test for loudness. A client cook is.

## Review checklist

- 48 kHz, not 44.1 left to luck.
- No DRM or engine-native bank (`AE-IMP-0001`).
- Music does not sit on the Voice bus.
- Ui bus is for menu clicks, not gameplay stingers.

## Failures

`AE-IMP-0501` decode failed. `AE-IMP-0004` empty. `AE-VAL-0101` name. `AE-IMP-0003` extension the importer does not know. Cook will not emit a friendly audio diag for most failures yet: `AE-COOK-0001` is reserved and not wired through the cook path.

## Efficiency

Batch import. Hear the result with a native play call, not a packaged player. Do not `aether-cook package` to audition a footstep. No Rust test unless you changed `game_audio.rs`, then `cargo test -p aether-core` with an audio filter.
