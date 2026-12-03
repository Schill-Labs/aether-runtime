//! Offline composer — TS `Composer.compose` parity (intent parse → spawn ring).

use crate::catalog::MOODS;
use crate::world::World;
use serde_json::{json, Value};

/// Tiny deterministic LCG so compose is test-stable (TS uses Math.random).
struct Rng(u32);

impl Rng {
    fn from_seed(s: &str) -> Self {
        let mut h = 2166136261u32;
        for b in s.as_bytes() {
            h ^= u32::from(*b);
            h = h.wrapping_mul(16777619);
        }
        Self(h | 1)
    }

    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn count_from_prompt(p: &str, fallback: u32) -> u32 {
    // `\b(\d{1,2})\b`
    let bytes = p.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            if (1..=2).contains(&len) {
                let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
                let after_ok = i == bytes.len() || !bytes[i].is_ascii_alphanumeric();
                if before_ok && after_ok {
                    if let Some(n) = std::str::from_utf8(&bytes[start..i])
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        return n.clamp(1, 24);
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    if contains_any(p, &["few", "some"]) {
        return 3;
    }
    if contains_any(p, &["many", "field", "garden", "city", "crowd"]) {
        return 12;
    }
    if p.contains("one")
        || p.contains("single")
        || p.contains("a ")
        || p.contains("an ")
    {
        return 1;
    }
    fallback
}

fn detect_mood(p: &str) -> Option<&'static str> {
    if contains_any(p, &["neon", "cyber", "rain city", "night city"]) {
        return Some("neon");
    }
    if contains_any(p, &["storm", "thunder", "rain", "bleak"]) {
        return Some("storm");
    }
    if contains_any(p, &["ember", "lava", "fire", "volcan", "molten"]) {
        return Some("ember");
    }
    if contains_any(p, &["crystal", "ice", "aurora", "frost"]) {
        return Some("crystal");
    }
    if contains_any(p, &["dusk", "sunset", "golden", "twilight"]) {
        return Some("dusk");
    }
    None
}

fn accent_from_prompt(p: &str, fallback: &str) -> String {
    if contains_any(p, &["gold", "amber", "sunset"]) {
        return "#f4c95f".into();
    }
    if contains_any(p, &["teal", "cyan", "neon", "aqua"]) {
        return "#3de0c5".into();
    }
    if contains_any(p, &["crimson", "red", "ember", "fire"]) {
        return "#ff6b4a".into();
    }
    if contains_any(p, &["blue", "ice", "storm"]) {
        return "#9ec9ff".into();
    }
    if contains_any(p, &["violet", "purple", "magenta"]) {
        return "#d08cff".into();
    }
    fallback.to_string()
}

fn pick_prefab(p: &str, rng: &mut Rng) -> &'static str {
    if contains_any(p, &["crystal", "gem", "ice", "glass"]) {
        return "crystal";
    }
    if contains_any(p, &["orb", "sphere", "ball", "lantern"]) {
        return "orb";
    }
    if contains_any(p, &["tower", "beacon", "minaret"]) {
        return "tower";
    }
    if contains_any(p, &["knot", "twist", "helix", "sculpt"]) {
        return "knot";
    }
    if contains_any(p, &["spire", "needle", "obelisk"]) {
        return "spire";
    }
    if contains_any(p, &["arch", "gate", "portal", "door"]) {
        return "arch";
    }
    if contains_any(p, &["drone", "bot", "ship", "fly"]) {
        return "drone";
    }
    if contains_any(p, &["monolith", "pillar", "slab", "stone", "city", "ruin"]) {
        return "monolith";
    }
    const KINDS: &[&str] = &[
        "monolith", "crystal", "orb", "tower", "knot", "spire", "arch", "drone",
    ];
    KINDS[(rng.next_f32() * KINDS.len() as f32) as usize % KINDS.len()]
}

fn contains_any(hay: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| hay.contains(n))
}

fn valid_mood(name: &str) -> bool {
    MOODS.contains(&name)
}

/// Apply offline compose. Updates mood/accent on caller via return; mutates world.
pub fn compose(prompt: &str, world: &mut World, accent: &mut String) -> Result<Value, String> {
    let p = prompt.trim().to_lowercase();
    if p.is_empty() {
        return Ok(json!({
            "message": "Describe a scene — materials, mood, and forms.",
            "spawned": 0,
        }));
    }

    if p == "help" || p == "?" || p == "commands" {
        return Ok(json!({
            "message": "Try moods (neon / storm / ember / crystal / dusk), forms (monoliths, crystals, orbs, towers, arches, drones), or “clear”.",
            "spawned": 0,
        }));
    }

    if contains_any(&p, &["clear", "reset", "empty"]) {
        // TS: clear entities with ai OR prop — spawn() tags both; clear_props covers them.
        world.clear_props();
        return Ok(json!({
            "message": "Cleared AI-authored props. Environment kept.",
            "spawned": 0,
        }));
    }

    let mood = detect_mood(&p);
    if let Some(m) = mood {
        if valid_mood(m) {
            world.mood = m.into();
        }
    }

    *accent = accent_from_prompt(&p, accent);

    if let Some(m) = mood {
        if contains_any(
            &p,
            &["only mood", "just the lighting", "just lighting", "atmosphere only", "recolor"],
        ) {
            return Ok(json!({
                "message": format!("Mood set to {m}."),
                "mood": m,
                "spawned": 0,
            }));
        }
    }

    let mut rng = Rng::from_seed(&p);
    let kind = pick_prefab(&p, &mut rng);
    let fallback = if contains_any(&p, &["garden", "city", "field"]) {
        10
    } else {
        5
    };
    let n = count_from_prompt(&p, fallback);
    let radius = if contains_any(&p, &["city", "garden", "field"]) {
        18.0
    } else {
        10.0
    };
    let base_scale = if contains_any(&p, &["giant", "huge", "massive"]) {
        1.8
    } else if contains_any(&p, &["tiny", "mini", "small"]) {
        0.55
    } else {
        1.0
    };

    for i in 0..n {
        let a = (i as f32 / n as f32) * std::f32::consts::PI * 2.0 + rng.next_f32() * 0.2;
        let r = radius * (0.55 + rng.next_f32() * 0.55);
        let x = a.cos() * r;
        let z = a.sin() * r;
        let scale = (base_scale * (0.75 + rng.next_f32() * 0.6)).clamp(0.1, 8.0);
        let yaw = rng.next_f32() * std::f32::consts::PI * 2.0;
        world.spawn(kind, [kind.to_string()], x, 0.0, z, yaw, scale);
    }

    let mut extra = 0u32;
    if contains_any(&p, &["city", "alive", "busy", "patrol"]) {
        for _ in 0..4 {
            let x = (rng.next_f32() - 0.5) * 24.0;
            let y = 2.0 + rng.next_f32() * 3.0;
            let z = (rng.next_f32() - 0.5) * 24.0;
            let scale = (0.8 + rng.next_f32() * 0.4).clamp(0.1, 8.0);
            world.spawn("drone", ["drone".into()], x, y, z, 0.0, scale);
            extra += 1;
        }
    }

    let mood_bit = mood
        .map(|m| format!(" · mood {m}"))
        .unwrap_or_default();
    Ok(json!({
        "message": format!("Composed {}× {kind}{mood_bit}.", n + extra),
        "mood": mood,
        "spawned": n + extra,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_monoliths() {
        let mut w = World::new();
        let mut accent = "#3de0c5".to_string();
        let r = compose("12 golden monoliths", &mut w, &mut accent).unwrap();
        assert_eq!(r["spawned"], 12);
        assert_eq!(w.size(), 12);
        assert_eq!(accent, "#f4c95f");
    }
}
