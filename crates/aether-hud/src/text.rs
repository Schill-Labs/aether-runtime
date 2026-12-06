//! Render-agnostic text measurement trait, deterministic measurers, localisation, and RTL detection.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::binding::DataStore;
use crate::types::{FontSpec, TextDirection};

/// Metric for one laid-out line of text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLineMetric {
    /// Substring for this line.
    pub text: String,
    /// Measured horizontal advance width in logical pixels.
    pub width: f32,
}

/// Measured bounds of a formatted string under a given [`FontSpec`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextMetrics {
    /// Maximum line width in logical pixels.
    pub width: f32,
    /// Total block height in logical pixels.
    pub height: f32,
    /// Number of wrapped lines (`>= 1` for non-empty text, `0` for empty).
    pub line_count: u32,
    /// Ascent/baseline offset from top of the first line in logical pixels.
    pub baseline: f32,
    /// Per-line breakdown.
    pub lines: Vec<TextLineMetric>,
}

/// Render-agnostic text measurement contract.
///
/// The game renderer or platform text shaper (HarfBuzz/DirectWrite/CoreText/SDF atlas) implements
/// this trait to feed exact glyph metrics into `aether-hud`'s layout engine without coupling
/// `aether-hud` to any GPU or OS font API.
pub trait TextMeasurer {
    /// Measure `text` with `font`, optionally wrapping lines to fit within `max_width`.
    fn measure(&self, text: &str, font: &FontSpec, max_width: Option<f32>) -> TextMetrics;
}

/// Deterministic monospace text measurer for tests, tools, and fixed-width HUD readouts.
#[derive(Clone, Copy, Debug)]
pub struct MonospaceTextMeasurer {
    /// Character advance width as a fraction of `font.size` (default `0.6`).
    pub advance_ratio: f32,
}

impl Default for MonospaceTextMeasurer {
    fn default() -> Self {
        Self { advance_ratio: 0.6 }
    }
}

impl MonospaceTextMeasurer {
    fn char_advance(&self, _ch: char, font: &FontSpec) -> f32 {
        font.size.max(1.0) * self.advance_ratio + font.letter_spacing
    }
}

impl TextMeasurer for MonospaceTextMeasurer {
    fn measure(&self, text: &str, font: &FontSpec, max_width: Option<f32>) -> TextMetrics {
        measure_with_char_fn(text, font, max_width, |ch, f| self.char_advance(ch, f))
    }
}

/// Deterministic proportional-width approximate measurer (no GPU or system font required).
///
/// Accounts for narrow Latin characters (`i`, `l`, `1`), wide glyphs (`M`, `W`), CJK fullwidth
/// ideographs, RTL scripts, and bold weight expansion so headless layout & WCAG tests behave
/// realistically across locales.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProportionalApproxMeasurer;

impl ProportionalApproxMeasurer {
    fn char_advance(ch: char, font: &FontSpec) -> f32 {
        let base_ratio = if ch == ' ' {
            0.30
        } else if ch == '\t' {
            1.20
        } else if is_cjk_wide(ch) {
            1.00
        } else if is_rtl_char(ch) {
            0.58
        } else if matches!(
            ch,
            'i' | 'l' | 'I' | '|' | '!' | '.' | ',' | ':' | ';' | '\''
        ) {
            0.32
        } else if matches!(
            ch,
            'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/'
        ) {
            0.40
        } else if matches!(ch, 'm' | 'w' | 'M' | 'W' | '@' | '%' | '#') {
            0.82
        } else if ch.is_ascii_uppercase() {
            0.66
        } else if ch.is_ascii_digit() {
            0.58
        } else {
            0.54
        };
        let weight_mul = if font.weight.is_bold() { 1.06 } else { 1.0 };
        font.size.max(1.0) * base_ratio * weight_mul + font.letter_spacing
    }
}

impl TextMeasurer for ProportionalApproxMeasurer {
    fn measure(&self, text: &str, font: &FontSpec, max_width: Option<f32>) -> TextMetrics {
        measure_with_char_fn(text, font, max_width, Self::char_advance)
    }
}

fn measure_with_char_fn<F>(
    text: &str,
    font: &FontSpec,
    max_width: Option<f32>,
    char_advance: F,
) -> TextMetrics
where
    F: Fn(char, &FontSpec) -> f32,
{
    let size = font.size.max(1.0);
    let line_h = size * font.line_height.max(1.0);
    let baseline = size * 0.8;

    if text.is_empty() {
        return TextMetrics {
            width: 0.0,
            height: 0.0,
            line_count: 0,
            baseline,
            lines: Vec::new(),
        };
    }

    let max_w = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let mut lines = Vec::new();

    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(TextLineMetric {
                text: String::new(),
                width: 0.0,
            });
            continue;
        }
        let Some(limit) = max_w else {
            let w: f32 = paragraph.chars().map(|c| char_advance(c, font)).sum();
            lines.push(TextLineMetric {
                text: paragraph.to_string(),
                width: w,
            });
            continue;
        };

        let mut cur_line = String::new();
        let mut cur_w = 0.0_f32;
        let space_w = char_advance(' ', font);

        for word in paragraph.split(' ') {
            let word_w: f32 = word.chars().map(|c| char_advance(c, font)).sum();
            if cur_line.is_empty() {
                if word_w <= limit {
                    cur_line.push_str(word);
                    cur_w = word_w;
                } else {
                    // Hard-break a single word wider than max_width.
                    for ch in word.chars() {
                        let cw = char_advance(ch, font);
                        if !cur_line.is_empty() && cur_w + cw > limit {
                            lines.push(TextLineMetric {
                                text: std::mem::take(&mut cur_line),
                                width: cur_w,
                            });
                            cur_w = 0.0;
                        }
                        cur_line.push(ch);
                        cur_w += cw;
                    }
                }
            } else if cur_w + space_w + word_w <= limit {
                cur_line.push(' ');
                cur_line.push_str(word);
                cur_w += space_w + word_w;
            } else {
                lines.push(TextLineMetric {
                    text: std::mem::take(&mut cur_line),
                    width: cur_w,
                });
                cur_w = 0.0;
                if word_w <= limit {
                    cur_line.push_str(word);
                    cur_w = word_w;
                } else {
                    for ch in word.chars() {
                        let cw = char_advance(ch, font);
                        if !cur_line.is_empty() && cur_w + cw > limit {
                            lines.push(TextLineMetric {
                                text: std::mem::take(&mut cur_line),
                                width: cur_w,
                            });
                            cur_w = 0.0;
                        }
                        cur_line.push(ch);
                        cur_w += cw;
                    }
                }
            }
        }
        lines.push(TextLineMetric {
            text: cur_line,
            width: cur_w,
        });
    }

    let width = lines.iter().map(|l| l.width).fold(0.0_f32, f32::max);
    let line_count = lines.len() as u32;
    let height = line_count as f32 * line_h;

    TextMetrics {
        width,
        height,
        line_count,
        baseline,
        lines,
    }
}

/// True if `ch` belongs to a strong Right-to-Left Unicode script block (Arabic, Hebrew, Syriac, Thaana).
#[inline]
pub fn is_rtl_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0700..=0x074F
            | 0x0750..=0x077F
            | 0x0780..=0x07BF
            | 0x08A0..=0x08FF
            | 0xFB1D..=0xFB4F
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
    )
}

#[inline]
fn is_cjk_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xFF00..=0xFFEF
    )
}

/// Detect strong base direction of `text` per Unicode Bidirectional first-strong heuristic.
pub fn detect_text_direction(text: &str) -> TextDirection {
    for ch in text.chars() {
        if is_rtl_char(ch) {
            return TextDirection::Rtl;
        }
        if ch.is_alphabetic() {
            return TextDirection::Ltr;
        }
    }
    TextDirection::Ltr
}

/// Multi-locale string table with fallback resolution, RTL locale awareness, and binding templates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocTable {
    /// Active BCP-47 locale tag (e.g. `"en-US"`, `"ar-SA"`, `"ja-JP"`).
    pub active_locale: String,
    /// Fallback locale tag used when a key is missing in `active_locale`.
    pub fallback_locale: String,
    /// Additional explicitly RTL locale tags beyond built-in `ar`/`he`/`fa`/`ur` detection.
    #[serde(default)]
    pub rtl_locales: BTreeSet<String>,
    /// `locale -> (key -> localized template string)`.
    #[serde(default)]
    pub entries: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for LocTable {
    fn default() -> Self {
        Self::new("en-US")
    }
}

impl LocTable {
    /// Create a new table with `active_locale` (also used as initial fallback).
    pub fn new(active_locale: impl Into<String>) -> Self {
        let loc = active_locale.into();
        Self {
            active_locale: loc.clone(),
            fallback_locale: loc,
            rtl_locales: BTreeSet::new(),
            entries: BTreeMap::new(),
        }
    }

    /// Insert a localized entry.
    pub fn insert(
        &mut self,
        locale: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.entries
            .entry(locale.into())
            .or_default()
            .insert(key.into(), value.into());
    }

    /// Switch the active locale.
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.active_locale = locale.into();
    }

    /// Resolve a key in the active locale, falling back to `fallback_locale`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .get(&self.active_locale)
            .and_then(|m| m.get(key))
            .or_else(|| {
                self.entries
                    .get(&self.fallback_locale)
                    .and_then(|m| m.get(key))
            })
            .map(String::as_str)
    }

    /// True if `key` is defined directly in the active locale.
    pub fn has_in_active(&self, key: &str) -> bool {
        self.entries
            .get(&self.active_locale)
            .is_some_and(|m| m.contains_key(key))
    }

    /// Resolve key or return the raw key if missing.
    pub fn translate<'a>(&'a self, key: &'a str) -> &'a str {
        self.get(key).unwrap_or(key)
    }

    /// Determine layout direction for the active locale (`ar`, `he`, `fa`, `ur` -> `Rtl`).
    pub fn active_direction(&self) -> TextDirection {
        self.direction_for_locale(&self.active_locale)
    }

    /// Determine layout direction for a BCP-47 locale tag.
    pub fn direction_for_locale(&self, locale: &str) -> TextDirection {
        if self.rtl_locales.contains(locale) {
            return TextDirection::Rtl;
        }
        let primary = locale.split(['-', '_']).next().unwrap_or(locale);
        if primary.eq_ignore_ascii_case("ar")
            || primary.eq_ignore_ascii_case("he")
            || primary.eq_ignore_ascii_case("iw")
            || primary.eq_ignore_ascii_case("fa")
            || primary.eq_ignore_ascii_case("ur")
        {
            TextDirection::Rtl
        } else {
            TextDirection::Ltr
        }
    }

    /// Resolve a localized key (or literal fallback) and interpolate `{path}` / `{path:.N}` tokens
    /// against `store`.
    pub fn format_key(&self, key: &str, store: &DataStore) -> String {
        let template = self.translate(key);
        format_template(template, store)
    }
}

/// Interpolate `{binding.path}`, `{binding.path:.0}`, `{binding.path:.1}`, `{binding.path:.2}`,
/// or `{binding.path:%}` placeholders using values from `store`.
pub fn format_template(template: &str, store: &DataStore) -> String {
    if !template.contains('{') {
        return template.to_string();
    }
    let mut out = String::with_capacity(template.len() + 16);
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                out.push('{');
                i += 2;
                continue;
            }
            if let Some(rel_end) = template[i + 1..].find('}') {
                let token = &template[i + 1..i + 1 + rel_end];
                let (path, fmt_spec) = match token.split_once(':') {
                    Some((p, f)) => (p.trim(), Some(f.trim())),
                    None => (token.trim(), None),
                };
                if let Some(val) = store.get(path) {
                    out.push_str(&val.format_with(fmt_spec));
                } else {
                    out.push('{');
                    out.push_str(token);
                    out.push('}');
                }
                i += rel_end + 2;
                continue;
            }
        } else if bytes[i] == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
            out.push('}');
            i += 2;
            continue;
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
