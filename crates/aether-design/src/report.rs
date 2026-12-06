//! Markdown and JSON reports, including a top-down SVG map.

use std::collections::BTreeMap;

use aether_diag::{Diagnostic, Report};

use crate::brief::LevelBrief;
use crate::measure::{assess, PacePoint};
use crate::scene::GreyboxScene;

pub const REPORT_SCHEMA: &str = "aether.levelreport.v1";

#[derive(Clone, Debug, serde::Serialize)]
pub struct LevelReport {
    pub schema: &'static str,
    pub ok: bool,
    pub diag: Report,
    pub markdown: String,
    pub svg: String,
    pub critical_path_s: Option<f32>,
    pub navmesh: String,
    pub pacing: Vec<PacePoint>,
    pub sightlines: BTreeMap<String, f32>,
}

impl LevelReport {
    pub fn from_diagnostics(diagnostics: Vec<Diagnostic>) -> Self {
        let diag = Report::from_diagnostics(diagnostics);
        let ok = diag.ok;
        let markdown = markdown_text("brief", ok, &diag, None, "n/a", &[], &BTreeMap::new(), "");
        Self {
            schema: REPORT_SCHEMA,
            ok,
            diag,
            markdown,
            svg: String::new(),
            critical_path_s: None,
            navmesh: "n/a".into(),
            pacing: Vec::new(),
            sightlines: BTreeMap::new(),
        }
    }
}

pub fn report_for(brief: &LevelBrief, scene: &GreyboxScene) -> LevelReport {
    let assessed = assess(brief, scene);
    let diag = Report::from_diagnostics(assessed.diagnostics);
    let svg = svg_map(scene);
    let markdown = markdown_text(
        &brief.name,
        diag.ok,
        &diag,
        assessed.critical_path_s,
        assessed.navmesh,
        &assessed.pacing,
        &assessed.sightlines,
        &svg,
    );
    LevelReport {
        schema: REPORT_SCHEMA,
        ok: diag.ok,
        diag,
        markdown,
        svg,
        critical_path_s: assessed.critical_path_s,
        navmesh: assessed.navmesh.into(),
        pacing: assessed.pacing,
        sightlines: assessed.sightlines,
    }
}

#[allow(clippy::too_many_arguments)]
fn markdown_text(
    name: &str,
    ok: bool,
    diag: &Report,
    seconds: Option<f32>,
    navmesh: &str,
    pacing: &[PacePoint],
    sightlines: &BTreeMap<String, f32>,
    svg: &str,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Greybox {name}\n\n"));
    out.push_str(&format!("ok: {ok}\n\n"));
    match seconds {
        Some(seconds) => out.push_str(&format!("critical path: {seconds:.2}s\n\n")),
        None => out.push_str("critical path: n/a\n\n"),
    }
    out.push_str(&format!("navmesh: {navmesh}\n\n"));
    out.push_str("## Diagnostics\n\n");
    if diag.diagnostics.is_empty() {
        out.push_str("none\n\n");
    } else {
        for item in &diag.diagnostics {
            out.push_str(&format!(
                "- {} {}: {}\n",
                item.severity, item.code, item.message
            ));
        }
        out.push('\n');
    }
    out.push_str("## Sightlines\n\n");
    if sightlines.is_empty() {
        out.push_str("none\n\n");
    } else {
        for (space, length) in sightlines {
            out.push_str(&format!("- {space}: {length:.2} m\n"));
        }
        out.push('\n');
    }
    out.push_str("## Pacing\n\n");
    if pacing.is_empty() {
        out.push_str("none\n\n");
    } else {
        for beat in pacing {
            out.push_str(&format!(
                "- {} {} intensity {:.2} at {:.2}s\n",
                beat.id, beat.space, beat.intensity, beat.t_s
            ));
        }
        out.push('\n');
    }
    if !svg.is_empty() {
        out.push_str("## Map\n\n");
        out.push_str(svg);
        out.push('\n');
    }
    out
}

fn svg_map(scene: &GreyboxScene) -> String {
    if scene.layout.is_empty() {
        return String::new();
    }
    let mut minx = f32::MAX;
    let mut minz = f32::MAX;
    let mut maxx = f32::MIN;
    let mut maxz = f32::MIN;
    for room in &scene.layout {
        minx = minx.min(room.position[0] - room.size[0] * 0.5);
        maxx = maxx.max(room.position[0] + room.size[0] * 0.5);
        minz = minz.min(room.position[2] - room.size[2] * 0.5);
        maxz = maxz.max(room.position[2] + room.size[2] * 0.5);
    }
    let pad = 2.0;
    minx -= pad;
    minz -= pad;
    maxx += pad;
    maxz += pad;
    // Screen y grows down. World -Z is up, so y = -(z) and the viewBox origin is the top.
    let top = -maxz;
    let height = (maxz - minz).max(1.0);
    let width = (maxx - minx).max(1.0);
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{:.2} {:.2} {:.2} {:.2}\" role=\"img\">",
        minx, top, width, height
    );
    svg.push_str(&format!(
        "<rect x=\"{minx:.2}\" y=\"{top:.2}\" width=\"{width:.2}\" height=\"{height:.2}\" fill=\"#1c1f24\"/>"
    ));
    for room in &scene.layout {
        let x = room.position[0] - room.size[0] * 0.5;
        let y = -(room.position[2] + room.size[2] * 0.5);
        let fill = match room.kind.as_str() {
            "arena" => "#6e7580",
            "corridor" => "#5c6b7a",
            "hub" => "#7d6b58",
            "vertical" => "#4d6a8a",
            "choke" => "#8a5a5a",
            _ => "#666",
        };
        svg.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\" stroke=\"#d7dbe2\" stroke-width=\"0.08\"/>",
            x, y, room.size[0], room.size[2]
        ));
        svg.push_str(&format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" fill=\"#f4f1ea\" font-size=\"0.7\">{}</text>",
            room.position[0],
            -room.position[2],
            xml(&room.id)
        ));
    }
    for opening in &scene.openings {
        let Some(a) = scene.layout.iter().find(|r| r.id == opening.from) else {
            continue;
        };
        let Some(b) = scene.layout.iter().find(|r| r.id == opening.to) else {
            continue;
        };
        svg.push_str(&format!(
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#f0d78c\" stroke-width=\"0.12\"/>",
            a.position[0], -a.position[2], b.position[0], -b.position[2]
        ));
    }
    for point in &scene.points {
        let fill = match point.role.as_str() {
            "player" => "#3dbe6e",
            "enemy" => "#d35b5b",
            "objective" => "#e0c15a",
            _ => "#b9a6e0",
        };
        svg.push_str(&format!(
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"0.35\" fill=\"{fill}\"/>",
            point.position[0], -point.position[2]
        ));
    }
    svg.push_str("</svg>");
    svg
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
