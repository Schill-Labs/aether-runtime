//! First-run experience: a welcome screen with template cards and recent projects, then a
//! five-step hint overlay that can be dismissed for good.

use crate::chrome_ui::fit_text;
use crate::templates::GameTemplate;
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{PanelId, Rect, UiBuilder};
use crate::ui_renderer::{UiDrawList, UiIcon};

/// What the user picked on the welcome screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeChoice {
    /// A blank scene.
    Empty,
    Template(GameTemplate),
    OpenProject,
    OpenRecent(String),
    /// Go straight to the editor.
    Skip,
}

struct Card {
    id: &'static str,
    title: &'static str,
    blurb: &'static str,
    icon: Icon,
    choice: WelcomeChoice,
}

fn cards() -> [Card; 4] {
    [
        Card {
            id: "welcome.template.empty",
            title: "Empty",
            blurb: "A blank scene to build from.",
            icon: Icon::File,
            choice: WelcomeChoice::Empty,
        },
        Card {
            id: "welcome.template.third_person",
            title: "Third person",
            blurb: "Chase camera, a character and obstacles.",
            icon: Icon::Move,
            choice: WelcomeChoice::Template(GameTemplate::ThirdPersonAction),
        },
        Card {
            id: "welcome.template.first_person",
            title: "First person",
            blurb: "An arena to run and shoot in.",
            icon: Icon::Camera,
            choice: WelcomeChoice::Template(GameTemplate::FpsArena),
        },
        Card {
            id: "welcome.template.open_world",
            title: "Open world",
            blurb: "Terrain, survival and wide spaces.",
            icon: Icon::Sdf(UiIcon::Mountain),
            choice: WelcomeChoice::Template(GameTemplate::OpenWorldSurvival),
        },
    ]
}

fn centred(ui: &mut UiBuilder, area: Rect, y: f32, scale: f32, c: [f32; 4], text: &str) {
    let w = UiDrawList::measure_text_width(text, scale);
    ui.draw.push_text(area.x + (area.w - w) * 0.5, y, scale, c, text);
}

/// The last folder name of a path, for the recent list.
fn folder_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

/// Draw the welcome screen over the window; `area` is where the card goes (the viewport).
pub fn render_welcome(
    ui: &mut UiBuilder,
    window: Rect,
    area: Rect,
    recent: &[String],
) -> Option<WelcomeChoice> {
    let mut choice = None;
    ui.draw.set_clip(None);
    // Modal: nothing beneath can be clicked.
    ui.hit_regions.clear();
    ui.draw.push_rect(
        [window.x, window.y, window.w, window.h],
        [0.04, 0.04, 0.05, 0.90],
        color::CLEAR,
        0.0,
        0.0,
    );
    let body = ui.ui_scale * type_scale::BODY;
    let title = ui.ui_scale * type_scale::TITLE * 1.5;
    let cap = ui.ui_scale * type_scale::CAPTION;
    let card_w = (area.w - 32.0).clamp(420.0, 800.0);
    let card_h = (area.h - 32.0).clamp(300.0, 500.0).min(area.h);
    let card = Rect::new(
        area.x + (area.w - card_w) * 0.5,
        area.y + (area.h - card_h) * 0.5,
        card_w,
        card_h,
    );
    ui.draw.push_rect(
        [card.x, card.y, card.w, card.h],
        color::SURFACE_1,
        color::SEPARATOR,
        1.0,
        radius::MD * 2.0,
    );
    let pad = 24.0;
    let inner = Rect::new(card.x + pad, card.y + pad, card.w - 2.0 * pad, card.h - 2.0 * pad);
    ui.draw
        .push_text(inner.x, inner.y, title, color::TEXT, "Welcome to Aether Studio");
    ui.draw.push_text(
        inner.x,
        inner.y + 30.0,
        body,
        color::TEXT_MUTED,
        "Start from a template, or pick up where you left off.",
    );

    // Template cards.
    let gap = space::MD;
    let items = cards();
    let n = items.len() as f32;
    let tile_w = (inner.w - gap * (n - 1.0)) / n;
    let tile_h = (card.h * 0.40).clamp(110.0, 170.0);
    let ty = inner.y + 64.0;
    for (i, item) in items.iter().enumerate() {
        let r = Rect::new(inner.x + i as f32 * (tile_w + gap), ty, tile_w, tile_h);
        let (hover, clicked) = ui.hit(PanelId::Viewport, item.id, r);
        ui.draw.push_rect(
            [r.x, r.y, r.w, r.h],
            if hover { color::SURFACE_HOVER } else { color::SURFACE_2 },
            if hover { color::ACCENT } else { color::SEPARATOR },
            1.0,
            radius::MD,
        );
        let ic = 34.0;
        ui.draw.push_rect(
            [r.x + 14.0, r.y + 14.0, ic + 14.0, ic + 14.0],
            color::ACCENT_SOFT,
            color::CLEAR,
            0.0,
            radius::MD,
        );
        draw_icon(
            &mut ui.draw,
            [r.x + 21.0, r.y + 21.0, ic, ic],
            color::ACCENT_HOVER,
            item.icon,
        );
        ui.draw.push_text(
            r.x + 14.0,
            r.y + 14.0 + ic + 22.0,
            ui.ui_scale * type_scale::TITLE,
            color::TEXT,
            item.title,
        );
        // The blurb wraps on spaces into at most three lines.
        let mut line = String::new();
        let mut ly = r.y + 14.0 + ic + 44.0;
        for word in item.blurb.split(' ') {
            let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if UiDrawList::measure_text_width(&trial, cap) > r.w - 28.0 && !line.is_empty() {
                ui.draw.push_text(r.x + 14.0, ly, cap, color::TEXT_MUTED, &line);
                ly += 14.0;
                line = word.to_string();
            } else {
                line = trial;
            }
        }
        ui.draw.push_text(r.x + 14.0, ly, cap, color::TEXT_MUTED, &line);
        if clicked {
            choice = Some(item.choice.clone());
        }
    }

    // Recent projects.
    let ry = ty + tile_h + 22.0;
    ui.draw
        .push_text(inner.x, ry, body, color::ACCENT_HOVER, "Recent projects");
    if recent.is_empty() {
        ui.draw.push_text(
            inner.x,
            ry + 24.0,
            cap,
            color::TEXT_MUTED,
            "Nothing yet. Projects you open will be listed here.",
        );
    }
    let rows = recent.len().min(3);
    for (i, path) in recent.iter().take(rows).enumerate() {
        let r = Rect::new(inner.x, ry + 20.0 + i as f32 * 28.0, inner.w, 26.0);
        let (hover, clicked) = ui.hit(PanelId::Viewport, &format!("welcome.recent.{i}"), r);
        if hover {
            ui.draw.push_rect(
                [r.x, r.y, r.w, r.h],
                color::SURFACE_HOVER,
                color::CLEAR,
                0.0,
                radius::SM,
            );
        }
        draw_icon(
            &mut ui.draw,
            [r.x + 6.0, r.y + 5.0, 16.0, 16.0],
            color::TEXT_MUTED,
            Icon::Folder,
        );
        ui.draw
            .push_text(r.x + 30.0, r.y + 6.0, body, color::TEXT, folder_name(path));
        let name_w = UiDrawList::measure_text_width(folder_name(path), body);
        let rest = fit_text(path, cap, (r.w - 44.0 - name_w).max(40.0));
        ui.draw
            .push_text(r.x + 40.0 + name_w, r.y + 7.0, cap, color::TEXT_DISABLED, &rest);
        if clicked {
            choice = Some(WelcomeChoice::OpenRecent(path.clone()));
        }
    }

    // Bottom row.
    let by = inner.bottom() - 30.0;
    if ui.button_styled(
        PanelId::Viewport,
        "welcome.open",
        Rect::new(inner.x, by, 150.0, 30.0),
        "Open project",
        false,
        ButtonKind::Normal,
        Some(Icon::Open),
    ) {
        choice = Some(WelcomeChoice::OpenProject);
    }
    let skip_w = UiDrawList::measure_text_width("Continue without a project", body) + 28.0;
    if ui.button_styled(
        PanelId::Viewport,
        "welcome.skip",
        Rect::new(inner.right() - skip_w, by, skip_w, 30.0),
        "Continue without a project",
        false,
        ButtonKind::Ghost,
        None,
    ) {
        choice = Some(WelcomeChoice::Skip);
    }
    centred(
        ui,
        Rect::new(inner.x, by, inner.w, 30.0),
        by + 9.0,
        cap,
        color::TEXT_DISABLED,
        "Ctrl+K searches every command",
    );
    choice
}

/// Title and text of each first-run hint, in order.
pub const HINTS: [(&str, &str); 5] = [
    (
        "Look around",
        "Hold the right mouse button and use W A S D to fly. Scroll to zoom.",
    ),
    (
        "Pick things",
        "The Outliner lists every object. Open it here, then click an item to select it.",
    ),
    (
        "Change anything",
        "Details shows the selection. Drag a number, or click to type a value.",
    ),
    (
        "Tools and Play",
        "Move, rotate and scale with W, E and R. Play tests your game.",
    ),
    (
        "Find any command",
        "Press Ctrl+K to search everything. F11 gives the viewport the whole window.",
    ),
];

/// What the hint overlay asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintAction {
    Next,
    Back,
    /// Finished or dismissed: never show again.
    Dismiss,
}

/// Draw hint `step` pointing at `target` (a rectangle in window space), with the card kept
/// inside `area`.
pub fn render_hint(
    ui: &mut UiBuilder,
    area: Rect,
    target: Rect,
    step: usize,
) -> Option<HintAction> {
    let (title, text) = HINTS[step.min(HINTS.len() - 1)];
    let mut action = None;
    ui.draw.set_clip(None);
    let w = 320.0f32.min(area.w - 16.0);
    let h = 132.0f32.min(area.h - 16.0);
    // Beside the target when there is room, else over its middle.
    let mut x = target.right() + 12.0;
    if x + w > area.right() - 8.0 {
        x = target.x - w - 12.0;
    }
    if x < area.x + 8.0 {
        x = target.x + (target.w - w) * 0.5;
    }
    let mut y = target.y + 12.0;
    if y + h > area.bottom() - 8.0 || y < area.y + 8.0 {
        y = area.y + 8.0;
    }
    let x = x.clamp(area.x + 8.0, (area.right() - w - 8.0).max(area.x));
    let y = y.clamp(area.y + 8.0, (area.bottom() - h - 8.0).max(area.y));
    let card = Rect::new(x, y, w, h);
    // The hint card is modal for what it covers.
    ui.hit_regions.retain(|r| r.rect.intersect(&card).is_none());
    // A ring around the thing being described.
    ui.draw.push_rect(
        [target.x + 2.0, target.y + 2.0, (target.w - 4.0).max(0.0), (target.h - 4.0).max(0.0)],
        color::CLEAR,
        color::ACCENT,
        2.0,
        radius::MD,
    );
    ui.draw.push_rect(
        [card.x, card.y, card.w, card.h],
        color::SURFACE_1,
        color::ACCENT,
        1.0,
        radius::MD * 2.0,
    );
    let cap = ui.ui_scale * type_scale::CAPTION;
    let label = format!("{} of {}", step + 1, HINTS.len());
    ui.draw
        .push_text(card.x + 14.0, card.y + 12.0, cap, color::ACCENT_HOVER, &label);
    ui.draw.push_text(
        card.x + 14.0,
        card.y + 28.0,
        ui.ui_scale * type_scale::TITLE,
        color::TEXT,
        title,
    );
    let mut line = String::new();
    let mut ly = card.y + 52.0;
    for word in text.split(' ') {
        let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if UiDrawList::measure_text_width(&trial, cap) > card.w - 28.0 && !line.is_empty() {
            ui.draw.push_text(card.x + 14.0, ly, cap, color::TEXT_MUTED, &line);
            ly += 14.0;
            line = word.to_string();
        } else {
            line = trial;
        }
    }
    ui.draw.push_text(card.x + 14.0, ly, cap, color::TEXT_MUTED, &line);

    let by = card.bottom() - 34.0;
    let last = step + 1 >= HINTS.len();
    let next_w = 80.0;
    if ui.button_styled(
        PanelId::Viewport,
        "hint.next",
        Rect::new(card.right() - 14.0 - next_w, by, next_w, 26.0),
        if last { "Done" } else { "Next" },
        false,
        ButtonKind::Primary,
        None,
    ) {
        action = Some(if last { HintAction::Dismiss } else { HintAction::Next });
    }
    if step > 0
        && ui.button_styled(
            PanelId::Viewport,
            "hint.back",
            Rect::new(card.right() - 14.0 - next_w - 64.0, by, 60.0, 26.0),
            "Back",
            false,
            ButtonKind::Normal,
            None,
        )
    {
        action = Some(HintAction::Back);
    }
    if ui.button_styled(
        PanelId::Viewport,
        "hint.dismiss",
        Rect::new(card.x + 10.0, by, 132.0, 26.0),
        "Don't show again",
        false,
        ButtonKind::Ghost,
        None,
    ) {
        action = Some(HintAction::Dismiss);
    }
    action
}
