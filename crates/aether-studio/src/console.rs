//! The Console drawer: an in-memory log (a ring buffer that anything in the process can write
//! to), level filters, a search box, and a command line that runs what the palette runs.

use crate::theme::{color, space, type_scale, ButtonKind, Icon};
use crate::ui::{edit_text, PanelId, Rect, UiBuilder};
use crate::ui_renderer::UiDrawList;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const CAPACITY: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    /// A line the user typed.
    Command,
}

impl LogLevel {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Command => ">",
        }
    }

    fn color(self) -> [f32; 4] {
        match self {
            Self::Info => color::TEXT,
            Self::Warn => color::WARN,
            Self::Error => color::ERROR,
            Self::Command => color::ACCENT_HOVER,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub level: LogLevel,
    pub text: String,
    /// Seconds since the process first logged.
    pub at: f32,
}

fn sink() -> &'static Mutex<VecDeque<LogLine>> {
    static SINK: OnceLock<Mutex<VecDeque<LogLine>>> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Append a line to the log. Safe to call from any thread.
pub fn log(level: LogLevel, text: impl Into<String>) {
    let line = LogLine {
        level,
        text: text.into(),
        at: start().elapsed().as_secs_f32(),
    };
    if let Ok(mut q) = sink().lock() {
        if q.len() >= CAPACITY {
            q.pop_front();
        }
        q.push_back(line);
    }
}

/// All lines now in the buffer, oldest first.
pub fn lines() -> Vec<LogLine> {
    sink()
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear() {
    if let Ok(mut q) = sink().lock() {
        q.clear();
    }
}

/// Guess a level from the words in a line of process output.
pub fn classify(line: &str) -> LogLevel {
    let lower = line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("panicked") || lower.contains("failed") {
        LogLevel::Error
    } else if lower.contains("warn") {
        LogLevel::Warn
    } else {
        LogLevel::Info
    }
}

/// Add a line once: the same `key` never logs twice (import notes, say).
pub fn log_once(key: &str, level: LogLevel, text: impl Into<String>) {
    static SEEN: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    let fresh = seen.lock().map(|mut s| s.insert(key.to_string())).unwrap_or(false);
    if fresh {
        log(level, text);
    }
}

struct RingLogger;

impl log::Log for RingLogger {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = match record.level() {
            log::Level::Error => LogLevel::Error,
            log::Level::Warn => LogLevel::Warn,
            _ => LogLevel::Info,
        };
        log(level, format!("{}: {}", record.target(), record.args()));
    }

    fn flush(&self) {}
}

/// Send what the `log` crate reports (wgpu validation warnings, say) and everything the
/// process writes to standard error into the ring buffer. Safe to call twice.
pub fn capture_process_logs() {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_err() {
        return;
    }
    static LOGGER: RingLogger = RingLogger;
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    capture_stderr();
}

#[cfg(windows)]
fn capture_stderr() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::io::FromRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE};
    use windows::Win32::System::Pipes::CreatePipe;

    let original = unsafe { GetStdHandle(STD_ERROR_HANDLE) }.ok().filter(|h| !h.is_invalid());
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    if unsafe { CreatePipe(&mut read, &mut write, None, 0) }.is_err() {
        return;
    }
    if unsafe { SetStdHandle(STD_ERROR_HANDLE, write) }.is_err() {
        return;
    }
    // A handle of ours, wrapped so that std can read it.
    let reader = unsafe { std::fs::File::from_raw_handle(read.0) };
    let mut tee = original.map(|h| unsafe { std::fs::File::from_raw_handle(h.0) });
    let _ = std::thread::Builder::new()
        .name("aether-studio-stderr".to_string())
        .spawn(move || {
            let mut lines = BufReader::new(reader);
            let mut text = String::new();
            loop {
                text.clear();
                match lines.read_line(&mut text) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(out) = tee.as_mut() {
                            let _ = out.write_all(text.as_bytes());
                        }
                        let line = text.trim_end();
                        if !line.is_empty() {
                            log(classify(line), line.to_string());
                        }
                    }
                }
            }
        });
}

#[cfg(not(windows))]
fn capture_stderr() {}

/// Which text box has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ConsoleFocus {
    #[default]
    None,
    Input,
    Search,
}

#[derive(Clone, Debug)]
pub struct ConsoleState {
    pub input: String,
    pub search: String,
    pub focus: ConsoleFocus,
    /// Info, warn, error, command lines shown.
    pub show: [bool; 4],
    /// Only warnings and errors: the problems list.
    pub problems_only: bool,
    /// Lines scrolled up from the newest.
    pub scroll: usize,
    /// Earlier command lines, newest last.
    pub history: Vec<String>,
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self {
            input: String::new(),
            search: String::new(),
            focus: ConsoleFocus::None,
            show: [true; 4],
            problems_only: false,
            scroll: 0,
            history: Vec::new(),
        }
    }
}

impl ConsoleState {
    fn level_index(level: LogLevel) -> usize {
        match level {
            LogLevel::Info => 0,
            LogLevel::Warn => 1,
            LogLevel::Error => 2,
            LogLevel::Command => 3,
        }
    }

    /// Lines that pass the level filters and the search text.
    pub fn visible(&self, all: &[LogLine]) -> Vec<LogLine> {
        let needle = self.search.to_ascii_lowercase();
        all.iter()
            .filter(|l| self.show[Self::level_index(l.level)])
            .filter(|l| !self.problems_only || matches!(l.level, LogLevel::Warn | LogLevel::Error))
            .filter(|l| needle.is_empty() || l.text.to_ascii_lowercase().contains(&needle))
            .cloned()
            .collect()
    }

    pub fn wheel(&mut self, delta: f32) {
        let step = (delta.abs() * 3.0).ceil() as usize;
        if delta > 0.0 {
            self.scroll += step;
        } else {
            self.scroll = self.scroll.saturating_sub(step);
        }
    }

    /// Draw the console in `bounds` (the bottom drawer). Returns a command line the user
    /// submitted this frame.
    pub fn render(&mut self, ui: &mut UiBuilder, bounds: Rect) -> Option<String> {
        let content = ui.panel_frame(PanelId::AssetBrowser, bounds, Some("Console"));
        if !content.is_non_empty() || content.h < 60.0 {
            return None;
        }
        let all = lines();
        let mut submitted = None;

        // Typing goes to the focused box.
        match self.focus {
            ConsoleFocus::Input => {
                edit_text(&mut self.input, &ui.input);
                if ui.input.enter && !self.input.trim().is_empty() {
                    let line = std::mem::take(&mut self.input);
                    self.history.push(line.clone());
                    self.scroll = 0;
                    submitted = Some(line);
                }
            }
            ConsoleFocus::Search => {
                edit_text(&mut self.search, &ui.input);
                self.scroll = 0;
            }
            ConsoleFocus::None => {}
        }

        // Tool row: level filters, clear, search.
        let row_h = 24.0;
        let mut x = content.x;
        let y = content.y;
        let counts: [usize; 4] = std::array::from_fn(|i| {
            all.iter().filter(|l| Self::level_index(l.level) == i).count()
        });
        for (i, name) in ["Info", "Warn", "Error"].into_iter().enumerate() {
            let label = format!("{name} {}", counts[i]);
            let w = UiDrawList::measure_text_width(&label, ui.ui_scale * type_scale::BODY) + 20.0;
            if ui.button_styled(
                PanelId::AssetBrowser,
                &format!("console.filter.{}", name.to_ascii_lowercase()),
                Rect::new(x, y, w, row_h),
                &label,
                self.show[i],
                ButtonKind::Normal,
                None,
            ) {
                self.show[i] = !self.show[i];
            }
            x += w + space::XS;
        }
        let problems_label = "Problems";
        let pw = UiDrawList::measure_text_width(problems_label, ui.ui_scale * type_scale::BODY) + 20.0;
        if ui.button_styled(
            PanelId::AssetBrowser,
            "console.problems",
            Rect::new(x, y, pw, row_h),
            problems_label,
            self.problems_only,
            ButtonKind::Normal,
            Some(Icon::Check),
        ) {
            self.problems_only = !self.problems_only;
        }
        x += pw + space::XS;
        let clear_w = 64.0;
        if ui.button_styled(
            PanelId::AssetBrowser,
            "console.clear",
            Rect::new(x, y, clear_w, row_h),
            "Clear",
            false,
            ButtonKind::Ghost,
            Some(Icon::Close),
        ) {
            clear();
            self.scroll = 0;
        }
        x += clear_w + space::SM;
        let search_w = (content.right() - x).clamp(80.0, 260.0);
        let right = content.right() - search_w;
        let search = Rect::new(right.max(x), y, search_w.min(content.right() - x), row_h);
        if ui.text_field(
            PanelId::AssetBrowser,
            "console.search",
            search,
            &self.search,
            "Filter log",
            self.focus == ConsoleFocus::Search,
        ) {
            self.focus = ConsoleFocus::Search;
        }

        // Input row at the bottom.
        let input = Rect::new(content.x, content.bottom() - row_h, content.w, row_h);
        if ui.text_field(
            PanelId::AssetBrowser,
            "console.input",
            input,
            &self.input,
            "Type a command (same as the palette), e.g. spawn kind=cube",
            self.focus == ConsoleFocus::Input,
        ) {
            self.focus = ConsoleFocus::Input;
        }

        // Log lines between them, newest at the bottom.
        let list = Rect::new(
            content.x,
            y + row_h + space::SM,
            content.w,
            (input.y - space::SM) - (y + row_h + space::SM),
        );
        let line_h = 16.0;
        let rows = (list.h / line_h).floor().max(0.0) as usize;
        let shown = self.visible(&all);
        let max_scroll = shown.len().saturating_sub(rows);
        self.scroll = self.scroll.min(max_scroll);
        let end = shown.len() - self.scroll;
        let start = end.saturating_sub(rows);
        let scale = ui.ui_scale * type_scale::CAPTION;
        ui.draw.set_clip(Some(list.clip_u32()));
        let mut ly = list.y;
        for (i, line) in shown[start..end].iter().enumerate() {
            if i % 2 == 1 {
                ui.draw.push_rect(
                    [list.x, ly, list.w, line_h],
                    [1.0, 1.0, 1.0, 0.025],
                    color::CLEAR,
                    0.0,
                    0.0,
                );
            }
            let stamp = format!("{:7.2}", line.at);
            ui.draw
                .push_text(list.x + 4.0, ly + 2.0, scale, color::TEXT_DISABLED, &stamp);
            ui.draw
                .push_text(list.x + 60.0, ly + 2.0, scale, line.level.color(), line.level.tag());
            let room = list.w - 110.0;
            let text = crate::chrome_ui::fit_text(&line.text, scale, room);
            ui.draw
                .push_text(list.x + 100.0, ly + 2.0, scale, line.level.color(), &text);
            ly += line_h;
        }
        if shown.is_empty() {
            ui.draw.push_text(
                list.x + 4.0,
                list.y + 4.0,
                scale,
                color::TEXT_MUTED,
                "No log lines match.",
            );
        }
        ui.draw.set_clip(Some(bounds.clip_u32()));
        submitted
    }
}
