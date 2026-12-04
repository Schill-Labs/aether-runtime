//! build_win — compose a playable, drive it to a win, receipt is `{n,w}`.
//!
//! `build_win_tokens` = schema `{"g":"yard"}` plus that receipt (JSON chars/4).
//! Godot/Unreal/Unity/Bevy figures are build-then-assert editor panels, same estimator.


pub fn prompt_for(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("arena") || g.contains("orb") {
        "8 orbs"
    } else if g.contains("vault") || g.contains("crystal") {
        "6 crystals"
    } else {
        "12 golden monoliths"
    }
}

