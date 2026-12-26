//! Tequila's own panels: F9 (off, small, full), F10 (the settings), the alerts F11 dismisses and the pipelines' progress. They are painted by
//! `tequila-overlay`, out of the sources of the other way to run the game, so that both look and behave the same.
//!
//! `LARP_F1_MENU=1` brings the imported menu instead, with its pages for the trainer and more (`docs/F1_MENU.md`).
mod controls;
mod menu;
#[cfg(test)]
pub(super) mod tests;

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tequila_overlay::overlay::{self, Band, Laid, Panel, Row, Span, Tone, advisor, perf};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos};

use crate::render;

/// The imported menu and its keys (F1, F2, F3, F4) are wanted instead of Tequila's.
pub(super) fn others() -> bool {
    #[cfg(test)]
    if tests::OTHERS.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    static OTHERS: OnceLock<bool> = OnceLock::new();
    *OTHERS.get_or_init(|| std::env::var("LARP_F1_MENU").is_ok_and(|v| v.trim() == "1"))
}

/// The settings that are the panels' own, whenever one of them changes.
pub(crate) fn settings_are(which: larp_game::settings::Target, value: Option<f64>) {
    use larp_game::settings::Target;
    match which {
        Target::PanelScale => overlay::ask_panel_scale((value.unwrap_or(1.0) * 100.0).round() as u32),
        Target::PanelOpacity => overlay::ask_panel_opacity((value.unwrap_or(0.8) * 100.0).round() as u32),
        Target::PerfAlerts => advisor::set_mode(advisor::Mode::from_setting(value)),
        _ => {}
    }
}

/// F9.
pub(super) fn more_figures() {
    perf::toggle();
}

/// F11: dismisses an alert, or hides and shows the bar that is always there. Whether it did anything: else the key is the game's.
pub(super) fn dismiss() -> bool {
    !others() && advisor::hotkey()
}

/// The mouse button that went down over the window, and the place as parts of the window's width and height.
#[derive(Clone, Copy, Debug)]
pub(super) struct Click {
    pub(super) at: [f32; 2],
    pub(super) right: bool,
}

fn inside(window: HWND) -> Option<[f32; 2]> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain question.
    (unsafe { GetClientRect(window, &mut r) } != 0 && r.right > 0 && r.bottom > 0).then_some([r.right as f32, r.bottom as f32])
}

pub(super) fn click(window: HWND, lparam: isize, right: bool) -> Option<Click> {
    let [w, h] = inside(window)?;
    let at = [f32::from(lparam as u16 as i16) / w, f32::from((lparam >> 16) as u16 as i16) / h];
    Some(Click { at, right })
}

/// Where the mouse is over the game's window.
fn mouse() -> Option<[f32; 2]> {
    let window = crate::system::window::handle()? as HWND;
    let [w, h] = inside(window)?;
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: plain questions, with a place for the answer.
    let known = unsafe { GetCursorPos(&mut at) != 0 && ScreenToClient(window, &mut at) != 0 };
    known.then_some([at.x as f32 / w, at.y as f32 / h])
}

/// The window's dots an inch, and how high it is inside.
fn dots() -> Option<(u32, u32)> {
    let window = crate::system::window::handle()? as HWND;
    // SAFETY: a plain question.
    let dpi = unsafe { GetDpiForWindow(window) };
    Some((dpi, inside(window)?[1] as u32)).filter(|_| dpi > 0)
}

#[derive(Default)]
pub(super) struct Tequila {
    menu: menu::Menu,
    /// When the panels hear next how things stand, and when of the card's work.
    next: Option<Instant>,
    second: Option<Instant>,
    /// Whether the card's work is known, for whoever sees it.
    known: bool,
    starts: Starts,
    size: [u32; 2],
    laid: Vec<Laid>,
}

impl Tequila {
    /// How often it is looked how things stand. (The figures change twice a second.)
    const EVERY: Duration = Duration::from_millis(250);

    /// What is held, by keys and pads. Whether the menu has the input.
    pub(super) fn input(&mut self, held: u32, keys: &[u8]) -> bool {
        self.menu.poll(held, keys)
    }

    pub(super) fn clicked(&mut self, click: Click) {
        self.menu.click(self.size, click.at, click.right);
    }

    /// How things stand goes to the panels, now and then; what follows the mouse follows it. `size`: of the picture.
    pub(super) fn turn(&mut self, size: [u32; 2], now: Instant) {
        self.size = size;
        if self.menu.drags() {
            // SAFETY: a plain question.
            let down = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } < 0;
            self.menu.dragged(size, mouse(), down);
        }
        if size[0] == 0 || self.next.is_some_and(|next| now < next) {
            return;
        }
        self.next = Some(now + Self::EVERY);
        let mut stands = render::facts::now(size, dots());
        stands.starting = self.starts.look(stands.pipelines[0], stands.pipelines[2], render::frames::world_drawn(), super::building::at_start());
        advisor::note_frame_cap(render::frames::most());
        tequila_overlay::tell(stands);
        // (Lists have no clock while nobody sees what it says. Asked for, the first answer takes a second.)
        let seen = overlay::shows_busy();
        if self.second.is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(1)) || seen && !self.known {
            self.second = Some(now);
            let busy = if seen || render::card_busy_always() { render::card_busy() } else { None };
            self.known = busy.is_some();
            tequila_overlay::second(busy);
        }
    }

    /// The panels as they are now, if anything about them is another.
    pub(super) fn painted(&mut self) -> Option<&[Laid]> {
        let laid = overlay::lay(self.size);
        let same = laid.len() == self.laid.len() && laid.iter().zip(&self.laid).all(|(a, b)| a.at == b.at && std::sync::Arc::ptr_eq(&a.image, &b.image));
        if same {
            return None;
        }
        self.laid = laid;
        Some(&self.laid)
    }
}

/// The bar while the pipelines of the start are being made, until the world is there.
#[derive(Default)]
struct Starts {
    /// How many there were when it began.
    from: Option<u64>,
    shown: Option<(u64, u64)>,
}

impl Starts {
    /// So few come and go all the time.
    const MANY: u64 = 40;

    /// Whether the start is making them. `seen`: whether the player wants the bar.
    fn look(&mut self, made: u64, waiting: u64, world: bool, seen: bool) -> bool {
        if world || waiting == 0 || (self.from.is_none() && waiting < Self::MANY) {
            self.from = None;
            if self.shown.take().is_some() {
                overlay::hide_top();
            }
            return false;
        }
        let from = *self.from.get_or_insert(made);
        let done = made.saturating_sub(from);
        let now = (done, done + waiting);
        if seen && self.shown != Some(now) {
            self.shown = Some(now);
            overlay::show_at_top(progress(now.0, now.1));
        }
        true
    }
}

/// How far it is (`crates/larp-gpu/src/pipeline/make.rs`, `progress_panel`).
fn progress(made: u64, of: u64) -> Panel {
    const COLUMNS: u16 = 40;
    let count = format!("{made} / {of}");
    let filled = (made * u64::from(u16::MAX)).checked_div(of).unwrap_or(u64::from(u16::MAX)) as u16;
    let spans = vec![
        Span { column: 0, text: "Compiling pipelines".into(), tone: Tone::Text },
        Span { column: COLUMNS - count.len() as u16, text: count, tone: Tone::Value },
    ];
    let bar = Band::Meter { parts: vec![(filled, overlay::accent_rgb())], mark: None, thick: 4 };
    Panel { columns: COLUMNS, rows: vec![Row { band: Band::Plain, spans }, Row { band: bar, spans: Vec::new() }] }
}
