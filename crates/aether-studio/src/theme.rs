//! The Studio design system in one place: a 4/8 px spacing scale, a type scale, one accent
//! colour with hover, pressed and disabled states, and vector icons drawn from primitives
//! (no image assets). Panels take their sizes and colours from here so they read as one product.

use crate::ui_renderer::{UiDrawList, UiIcon};

/// Spacing scale, in pixels. Everything sits on a 4 px grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
}

/// Corner radii.
pub mod radius {
    pub const SM: f32 = 4.0;
    pub const MD: f32 = 6.0;
    pub const PILL: f32 = 99.0;
}

/// Type scale: multipliers for the bitmap font (body is 0.9 of the atlas size).
pub mod type_scale {
    /// Panel and dialog titles.
    pub const TITLE: f32 = 1.05;
    /// Everything else.
    pub const BODY: f32 = 0.9;
    /// Hints, units, secondary lines.
    pub const CAPTION: f32 = 0.8;
}

/// Colour tokens.
pub mod color {
    pub const ACCENT: [f32; 4] = [0.30, 0.56, 1.0, 1.0];
    pub const ACCENT_HOVER: [f32; 4] = [0.40, 0.64, 1.0, 1.0];
    pub const ACCENT_PRESSED: [f32; 4] = [0.22, 0.44, 0.86, 1.0];
    pub const ACCENT_SOFT: [f32; 4] = [0.30, 0.56, 1.0, 0.20];
    /// The primary action (Play) is the one place that is not the accent blue.
    pub const GO: [f32; 4] = [0.20, 0.66, 0.40, 1.0];
    pub const GO_HOVER: [f32; 4] = [0.26, 0.76, 0.48, 1.0];
    pub const STOP: [f32; 4] = [0.86, 0.30, 0.30, 1.0];
    pub const SURFACE_0: [f32; 4] = [0.085, 0.085, 0.092, 1.0];
    pub const SURFACE_1: [f32; 4] = [0.118, 0.118, 0.128, 0.98];
    pub const SURFACE_2: [f32; 4] = [0.155, 0.155, 0.168, 1.0];
    pub const SURFACE_HOVER: [f32; 4] = [0.215, 0.218, 0.236, 1.0];
    pub const SURFACE_PRESSED: [f32; 4] = [0.105, 0.108, 0.118, 1.0];
    pub const SEPARATOR: [f32; 4] = [0.24, 0.24, 0.26, 1.0];
    pub const TEXT: [f32; 4] = [0.93, 0.94, 0.96, 1.0];
    pub const TEXT_MUTED: [f32; 4] = [0.60, 0.62, 0.67, 1.0];
    pub const TEXT_DISABLED: [f32; 4] = [0.40, 0.41, 0.45, 1.0];
    pub const WARN: [f32; 4] = [0.96, 0.68, 0.20, 1.0];
    pub const ERROR: [f32; 4] = [0.95, 0.38, 0.36, 1.0];
    pub const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
}

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonKind {
    /// A raised button.
    #[default]
    Normal,
    /// Flat until hovered; used in dense toolbars.
    Ghost,
    /// The one primary action in a view.
    Primary,
    /// Primary, but stopping something.
    Danger,
}

/// A vector icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Sdf(UiIcon),
    Eye,
    EyeOff,
    Search,
    ChevronRight,
    ChevronDown,
    Folder,
    File,
    Image,
    Camera,
    Light,
    Close,
    Check,
    Reset,
    Undo,
    Redo,
    Open,
    Save,
    Import,
    Move,
    Rotate,
    Scale,
    Snap,
    Terminal,
    Focus,
    Mesh,
    Group,
    Anim,
    Physics,
    Audio,
    Layers,
}

fn square(d: &mut UiDrawList, x: f32, y: f32, w: f32, h: f32, c: [f32; 4], r: f32) {
    d.push_rect([x, y, w, h], c, color::CLEAR, 0.0, r);
}

fn ring(d: &mut UiDrawList, rect: [f32; 4], c: [f32; 4], bw: f32, r: f32) {
    d.push_rect(rect, color::CLEAR, c, bw, r);
}

/// A triangle from thin strips. `dir`: 0 right, 1 down, 2 up, 3 left.
fn triangle(d: &mut UiDrawList, x: f32, y: f32, size: f32, dir: u8, c: [f32; 4]) {
    let n = (size.round() as i32).clamp(3, 24);
    let w = size / n as f32;
    for i in 0..n {
        let f = i as f32 / n as f32;
        let len = size * (1.0 - f);
        let off = (size - len) * 0.5;
        let p = f * size;
        match dir {
            0 => square(d, x + p, y + off, w + 0.3, len, c, 0.0),
            3 => square(d, x + size - p - w, y + off, w + 0.3, len, c, 0.0),
            1 => square(d, x + off, y + p, len, w + 0.3, c, 0.0),
            _ => square(d, x + off, y + size - p - w, len, w + 0.3, c, 0.0),
        }
    }
}

/// Draw `icon` in the square `rect` (any size; designed on a 16 px grid).
pub fn draw_icon(d: &mut UiDrawList, rect: [f32; 4], c: [f32; 4], icon: Icon) {
    let [rx, ry, rw, rh] = rect;
    let s = rw.min(rh) / 16.0;
    let ox = rx + (rw - 16.0 * s) * 0.5;
    let oy = ry + (rh - 16.0 * s) * 0.5;
    let sq = |d: &mut UiDrawList, x: f32, y: f32, w: f32, h: f32, col: [f32; 4], r: f32| {
        square(d, ox + x * s, oy + y * s, w * s, h * s, col, r * s);
    };
    let rg = |d: &mut UiDrawList, x: f32, y: f32, w: f32, h: f32, col: [f32; 4], bw: f32, r: f32| {
        ring(d, [ox + x * s, oy + y * s, w * s, h * s], col, (bw * s).max(1.0), r * s);
    };
    match icon {
        Icon::Sdf(i) => match i {
            UiIcon::Play => triangle(d, ox + 3.5 * s, oy + 2.5 * s, 11.0 * s, 0, c),
            UiIcon::Stop => sq(d, 3.0, 3.0, 10.0, 10.0, c, 1.5),
            UiIcon::Cube => {
                rg(d, 2.0, 5.0, 9.0, 9.0, c, 1.4, 1.0);
                rg(d, 5.0, 2.0, 9.0, 9.0, c, 1.4, 1.0);
            }
            UiIcon::Sphere => {
                rg(d, 2.0, 2.0, 12.0, 12.0, c, 1.5, 6.0);
                sq(d, 3.0, 7.2, 10.0, 1.2, c, 0.0);
                rg(d, 5.5, 2.0, 5.0, 12.0, c, 1.2, 2.5);
            }
            UiIcon::Sun => {
                sq(d, 5.0, 5.0, 6.0, 6.0, c, 3.0);
                for (x, y, w, h) in [
                    (7.4, 0.8, 1.2, 2.6),
                    (7.4, 12.6, 1.2, 2.6),
                    (0.8, 7.4, 2.6, 1.2),
                    (12.6, 7.4, 2.6, 1.2),
                ] {
                    sq(d, x, y, w, h, c, 0.5);
                }
            }
            UiIcon::Graph => {
                sq(d, 1.5, 2.5, 5.0, 4.0, c, 1.0);
                sq(d, 1.5, 9.5, 5.0, 4.0, c, 1.0);
                sq(d, 10.0, 6.0, 4.5, 4.0, c, 1.0);
                sq(d, 6.5, 4.2, 3.5, 1.2, c, 0.0);
                sq(d, 6.5, 10.6, 3.5, 1.2, c, 0.0);
            }
            UiIcon::Film => {
                rg(d, 2.0, 2.0, 12.0, 12.0, c, 1.4, 1.5);
                for y in [4.0, 7.5, 11.0] {
                    sq(d, 3.0, y, 1.6, 1.6, c, 0.0);
                    sq(d, 11.4, y, 1.6, 1.6, c, 0.0);
                }
            }
            UiIcon::Mountain => {
                triangle(d, ox + 0.5 * s, oy + 4.0 * s, 9.0 * s, 2, c);
                triangle(d, ox + 6.0 * s, oy + 7.0 * s, 9.0 * s, 2, c);
                sq(d, 1.0, 13.0, 14.0, 1.4, c, 0.0);
            }
            UiIcon::Rocket => {
                sq(d, 6.0, 4.5, 4.0, 8.0, c, 2.0);
                triangle(d, ox + 6.0 * s, oy + 0.5 * s, 4.0 * s, 2, c);
                triangle(d, ox + 2.5 * s, oy + 9.0 * s, 4.0 * s, 1, c);
                triangle(d, ox + 9.5 * s, oy + 9.0 * s, 4.0 * s, 1, c);
            }
            UiIcon::Sliders => {
                for (y, k) in [(3.0, 4.0), (7.4, 9.0), (11.8, 6.0)] {
                    sq(d, 2.0, y, 12.0, 1.2, c, 0.0);
                    sq(d, k, y - 1.4, 3.0, 4.0, c, 1.0);
                }
            }
        },
        Icon::Eye => {
            rg(d, 1.0, 4.0, 14.0, 8.0, c, 1.5, 4.0);
            sq(d, 6.0, 6.0, 4.0, 4.0, c, 2.0);
        }
        Icon::EyeOff => {
            let dim = [c[0], c[1], c[2], c[3] * 0.5];
            rg(d, 1.0, 4.0, 14.0, 8.0, dim, 1.5, 4.0);
            for i in 0..5 {
                sq(d, 3.0 + i as f32 * 2.2, 11.0 - i as f32 * 1.8, 2.0, 2.0, dim, 0.0);
            }
        }
        Icon::Search => {
            rg(d, 2.0, 2.0, 9.0, 9.0, c, 1.6, 4.5);
            for i in 0..3 {
                sq(d, 10.0 + i as f32 * 1.6, 10.0 + i as f32 * 1.6, 2.0, 2.0, c, 0.5);
            }
        }
        Icon::ChevronRight => triangle(d, ox + 5.0 * s, oy + 4.0 * s, 8.0 * s, 0, c),
        Icon::ChevronDown => triangle(d, ox + 4.0 * s, oy + 5.0 * s, 8.0 * s, 1, c),
        Icon::Folder => {
            sq(d, 1.0, 3.0, 6.0, 3.0, c, 1.0);
            sq(d, 1.0, 5.0, 14.0, 9.0, c, 2.0);
        }
        Icon::File => {
            rg(d, 3.0, 1.5, 10.0, 13.0, c, 1.4, 1.5);
            sq(d, 5.5, 6.0, 5.0, 1.2, c, 0.0);
            sq(d, 5.5, 9.0, 5.0, 1.2, c, 0.0);
        }
        Icon::Image => {
            rg(d, 1.5, 2.5, 13.0, 11.0, c, 1.4, 2.0);
            sq(d, 10.0, 5.0, 2.5, 2.5, c, 1.25);
            triangle(d, ox + 3.5 * s, oy + 7.0 * s, 5.0 * s, 2, c);
        }
        Icon::Camera => {
            rg(d, 1.0, 4.0, 10.0, 8.0, c, 1.5, 2.0);
            triangle(d, ox + 11.0 * s, oy + 5.0 * s, 4.0 * s, 3, c);
        }
        Icon::Light => draw_icon(d, rect, c, Icon::Sdf(UiIcon::Sun)),
        Icon::Close => {
            for i in 0..6 {
                let t = 3.0 + i as f32 * 2.0;
                sq(d, t, t, 2.0, 2.0, c, 0.0);
                sq(d, t, 13.0 - (t - 3.0) - 2.0 + 0.0, 2.0, 2.0, c, 0.0);
            }
        }
        Icon::Check => {
            sq(d, 2.5, 8.0, 2.0, 2.0, c, 0.0);
            sq(d, 4.5, 10.0, 2.0, 2.0, c, 0.0);
            for i in 0..5 {
                sq(d, 6.5 + i as f32 * 1.5, 8.5 - i as f32 * 1.6, 2.0, 2.0, c, 0.0);
            }
        }
        Icon::Reset => {
            rg(d, 3.0, 3.0, 10.0, 10.0, c, 1.5, 5.0);
            sq(d, 1.5, 2.0, 5.0, 3.0, color::SURFACE_2, 0.0);
            triangle(d, ox + 1.0 * s, oy + 1.5 * s, 5.0 * s, 0, c);
        }
        Icon::Undo => {
            triangle(d, ox + 1.5 * s, oy + 3.0 * s, 6.0 * s, 3, c);
            rg(d, 4.0, 4.0, 10.0, 8.0, c, 1.6, 4.0);
            sq(d, 3.0, 3.5, 6.0, 3.0, color::SURFACE_2, 0.0);
            triangle(d, ox + 1.5 * s, oy + 3.0 * s, 6.0 * s, 3, c);
        }
        Icon::Redo => {
            rg(d, 2.0, 4.0, 10.0, 8.0, c, 1.6, 4.0);
            sq(d, 7.0, 3.5, 6.0, 3.0, color::SURFACE_2, 0.0);
            triangle(d, ox + 8.5 * s, oy + 3.0 * s, 6.0 * s, 0, c);
        }
        Icon::Open => {
            sq(d, 1.0, 3.0, 6.0, 3.0, c, 1.0);
            rg(d, 1.0, 5.0, 14.0, 9.0, c, 1.5, 2.0);
        }
        Icon::Save => {
            rg(d, 2.0, 2.0, 12.0, 12.0, c, 1.5, 2.0);
            sq(d, 5.0, 2.0, 6.0, 4.0, c, 0.0);
            sq(d, 5.0, 9.0, 6.0, 5.0, c, 0.0);
        }
        Icon::Import => {
            sq(d, 7.2, 1.5, 1.6, 7.0, c, 0.0);
            triangle(d, ox + 4.0 * s, oy + 7.0 * s, 8.0 * s, 1, c);
            sq(d, 2.0, 13.0, 12.0, 1.6, c, 0.0);
        }
        Icon::Move => {
            sq(d, 7.2, 2.0, 1.6, 12.0, c, 0.0);
            sq(d, 2.0, 7.2, 12.0, 1.6, c, 0.0);
            triangle(d, ox + 5.5 * s, oy + 0.5 * s, 5.0 * s, 2, c);
            triangle(d, ox + 5.5 * s, oy + 10.5 * s, 5.0 * s, 1, c);
            triangle(d, ox + 0.5 * s, oy + 5.5 * s, 5.0 * s, 3, c);
            triangle(d, ox + 10.5 * s, oy + 5.5 * s, 5.0 * s, 0, c);
        }
        Icon::Rotate => {
            rg(d, 2.0, 2.0, 12.0, 12.0, c, 1.6, 6.0);
            sq(d, 8.0, 0.5, 7.0, 4.0, color::SURFACE_2, 0.0);
            triangle(d, ox + 9.0 * s, oy + 0.0 * s, 6.0 * s, 0, c);
        }
        Icon::Scale => {
            rg(d, 1.5, 6.5, 8.0, 8.0, c, 1.5, 1.5);
            sq(d, 7.5, 1.5, 7.0, 7.0, c, 1.5);
        }
        Icon::Snap => {
            for r in 0..3 {
                for col in 0..3 {
                    sq(d, 2.5 + col as f32 * 4.5, 2.5 + r as f32 * 4.5, 2.2, 2.2, c, 1.1);
                }
            }
        }
        Icon::Terminal => {
            rg(d, 1.0, 2.5, 14.0, 11.0, c, 1.4, 2.0);
            triangle(d, ox + 3.5 * s, oy + 5.5 * s, 4.0 * s, 0, c);
            sq(d, 8.5, 10.0, 4.0, 1.4, c, 0.0);
        }
        Icon::Focus => {
            for (x, y) in [(2.0, 2.0), (11.0, 2.0), (2.0, 11.0), (11.0, 11.0)] {
                sq(d, x, y, 3.0, 3.0, c, 0.5);
            }
            rg(d, 5.5, 5.5, 5.0, 5.0, c, 1.3, 1.0);
        }
        Icon::Mesh => draw_icon(d, rect, c, Icon::Sdf(UiIcon::Cube)),
        Icon::Group => {
            rg(d, 1.5, 3.0, 8.0, 8.0, c, 1.4, 1.5);
            rg(d, 6.5, 6.0, 8.0, 8.0, c, 1.4, 1.5);
        }
        Icon::Anim => {
            rg(d, 1.5, 3.5, 13.0, 9.0, c, 1.4, 2.0);
            triangle(d, ox + 6.0 * s, oy + 5.5 * s, 5.0 * s, 0, c);
        }
        Icon::Physics => {
            rg(d, 2.0, 2.0, 12.0, 12.0, c, 1.4, 6.0);
            sq(d, 6.0, 6.0, 4.0, 4.0, c, 2.0);
        }
        Icon::Audio => {
            sq(d, 2.0, 6.0, 3.0, 4.0, c, 0.5);
            triangle(d, ox + 4.0 * s, oy + 3.0 * s, 8.0 * s, 3, c);
            rg(d, 9.0, 5.0, 4.0, 6.0, c, 1.3, 2.0);
        }
        Icon::Layers => {
            rg(d, 2.0, 2.0, 12.0, 4.0, c, 1.3, 1.0);
            rg(d, 2.0, 7.0, 12.0, 4.0, c, 1.3, 1.0);
            sq(d, 2.0, 12.0, 12.0, 2.0, c, 1.0);
        }
    }
}

/// The text, shortcut and icon shown for the control `id`, if it has them.
pub fn control_info(id: &str) -> Option<(&'static str, &'static str, Option<Icon>)> {
    Some(match id {
        "tb.open" => ("Open scene", "Ctrl+O", Some(Icon::Open)),
        "tb.save" => ("Save scene", "Ctrl+S", Some(Icon::Save)),
        "tb.import" => ("Import asset", "", Some(Icon::Import)),
        "tb.undo" => ("Undo", "Ctrl+Z", Some(Icon::Undo)),
        "tb.redo" => ("Redo", "Ctrl+Y", Some(Icon::Redo)),
        "tb.move" => ("Move tool", "W", Some(Icon::Move)),
        "tb.rot" => ("Rotate tool", "E", Some(Icon::Rotate)),
        "tb.scale" => ("Scale tool", "R", Some(Icon::Scale)),
        "tb.snap" => ("Snap to grid", "Shift+Tab", Some(Icon::Snap)),
        "tb.snap_menu" => ("Snapping and grid settings: move, rotate, scale, surface", "", Some(Icon::ChevronDown)),
        "tb.tearoff" => ("Detach viewport into a new window", "", Some(Icon::Sdf(UiIcon::Cube))),
        "tb.palette" => ("Search every command and panel", "Ctrl+K", Some(Icon::Search)),
        "tb.focus" => ("Focus mode: hide all panels", "F11", Some(Icon::Focus)),
        "tb.play" => ("Play in editor", "", Some(Icon::Sdf(UiIcon::Play))),
        "tb.preset.game" => ("Show the image the game ships", "", None),
        "tb.preset.ultra" => ("Preview the Ultra cinema preset", "", None),
        "tb.preset.pt" => ("Preview the path tracer", "", None),
        "tb.preset.sky" => ("Toggle the physical sky", "", None),
        "strip.panel.outliner" => ("Outliner: the scene hierarchy", "", Some(Icon::Layers)),
        "strip.panel.inspector" => ("Details of the selection", "", Some(Icon::Sdf(UiIcon::Sliders))),
        "strip.panel.content" => ("Content browser", "", Some(Icon::Folder)),
        "strip.panel.console" => ("Console and output log", "", Some(Icon::Terminal)),
        "tb.tool.mat" => ("Material graph", "", Some(Icon::Sdf(UiIcon::Graph))),
        "tb.tool.anim" => ("Animation sequencer", "", Some(Icon::Anim)),
        "tb.tool.terr" => ("Terrain and foliage sculpting", "", Some(Icon::Sdf(UiIcon::Mountain))),
        "tb.tool.ship" => ("Package and ship the game", "", Some(Icon::Sdf(UiIcon::Rocket))),
        "tb.tool.world" => ("World, weather and VFX", "", Some(Icon::Sdf(UiIcon::Sphere))),
        "tb.tool.phys" => ("Physics and characters", "", Some(Icon::Physics)),
        "tb.tool.cinemaaudio" => ("Cinema sequencer and audio", "", Some(Icon::Audio)),
        "tb.tool.vault" => ("Vault and export", "", Some(Icon::Save)),
        "tb.tool.cine" => ("CineCamera and ray tracing", "", Some(Icon::Camera)),
        "vp.space" => ("Gizmo space: world or local", "X", None),
        "sel.details" => ("Open the full Details panel", "", None),
        "sel.frame" => ("Frame the selection", "F", None),
        "sel.duplicate" => ("Duplicate the selection", "Ctrl+D", None),
        _ => return None,
    })
}

/// "Name  (Shortcut)" for the tooltip of control `id`.
pub fn tooltip_text(id: &str) -> Option<String> {
    let (name, keys, _) = control_info(id)?;
    Some(if keys.is_empty() {
        name.to_string()
    } else {
        format!("{name}  ({keys})")
    })
}
