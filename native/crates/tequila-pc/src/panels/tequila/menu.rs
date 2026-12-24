//! Tequila's settings menu (F10): the four pages it has in the other way to run the game, and one for what only this way has.
//!
//! The rows, their order and words, what the keys, a pad and the mouse do, and how the panel is put together are those of
//! `crates/larp-hle/src/settings/menu.rs` (adapted there from VODKA v0.8.0 and larp-more-better v0.7.0, GPL-3.0-or-later). What a choice does goes
//! through [`crate::settings`]; the picture of it is made by `tequila-overlay`.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use larp_game::settings::{SETTINGS, Setting, TEQUILAS, Target, When};
use tequila_input::mnk;
use tequila_overlay::overlay::{self, Band, MenuHit, Panel, Row, Span, Tone, advisor};

use super::controls;
use crate::panels::f1;
use crate::render;
use crate::settings::{self, Shown};

pub(super) const UP: u32 = f1::UP;
pub(super) const DOWN: u32 = f1::DOWN;
pub(super) const LEFT: u32 = f1::LEFT;
pub(super) const RIGHT: u32 = f1::RIGHT;
pub(super) const CONFIRM: u32 = f1::CONFIRM;
pub(super) const BACK: u32 = f1::BACK;
pub(super) const PREV_PAGE: u32 = f1::PREV_PAGE;
pub(super) const NEXT_PAGE: u32 = f1::NEXT_PAGE;
const TOGGLE: u32 = f1::TOGGLE;
const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// The game gets no input until what closed the menu is let go, for this long at the most.
const SWALLOW_MAX: Duration = Duration::from_secs(2);

pub(super) const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
pub(super) const VISIBLE: usize = 14;
pub(super) const LABEL_AT: u16 = 2;
pub(super) const VALUE_AT: u16 = 34;
pub(super) const WHEN_AT: u16 = 60;
pub(super) const ABOUT_ROWS: usize = 2;
pub(super) const EFFECT_ROWS: usize = 2;

pub(super) const PICTURE_PAGE: usize = 0;
pub(super) const HDR_FX_PAGE: usize = 1;
const UNTESTED_PAGE: usize = 2;
pub(super) const CONTROLS_PAGE: usize = 3;
/// What Tequila's other way to run the game does not have.
const NATIVE_PAGE: usize = 4;
pub(super) const PAGE_COUNT: usize = 5;
const PAGE_NAMES: [&str; PAGE_COUNT] = ["Picture", "HDR & FX", "Untested", "Controls", "Native"];

type Pick = Option<usize>;

/// The first-person angle's track, and what puts it back.
const START: u16 = VALUE_AT;
const END: u16 = WHEN_AT - 3;
const RESET: &str = "[Reset]";

struct Slider {
    row: usize,
    dragging: bool,
}

#[derive(Default)]
pub(super) struct Menu {
    pub(super) open: bool,
    pub(super) page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    pub(super) cursor: [usize; PAGE_COUNT],
    pub(super) top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks (0 the default).
    pub(super) edit: Option<usize>,
    /// While that is tried out at once: what stands in the file.
    tried: Option<(&'static str, Pick)>,
    slider: Option<Slider>,
    pub(super) rebind: Option<controls::Rebind>,
    held: u32,
    repeat: Option<(u32, Instant)>,
    swallow: Option<(u32, Instant)>,
    /// A line for the next panel.
    pub(super) note: Option<String>,
    limiter_seen: u64,
    /// What every option was as the game began: those that count from the next start are still that.
    began: HashMap<&'static str, Pick>,
}

/// Where Tequila has an option in its menu; new ones stand on the first page.
fn page_of(def: &Setting) -> usize {
    use larp_game::settings::Page;
    match def.key {
        "rr_preset" => return PICTURE_PAGE,
        "exposure" | "hdr_brightness_multiplier" | "hdr_peak_nits" => return HDR_FX_PAGE,
        _ => {}
    }
    if !SETTINGS[..TEQUILAS].iter().any(|s| s.key == def.key) {
        return NATIVE_PAGE;
    }
    match (def.page, def.key) {
        (Page::Untested, _) => UNTESTED_PAGE,
        (
            _,
            "hdr" | "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "gamma" | "first_person" | "first_person_fov"
            | "depth_of_field" | "vignette" | "aim_vignette" | "dark_edges" | "heat_haze" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale"
            | "scaling_mode" | "taa" | "sync_interval" | "rain_fix" | "panel_scale" | "perf_alerts",
        ) => HDR_FX_PAGE,
        _ => PICTURE_PAGE,
    }
}

/// The options on a page. (Those that Tequila has in its menu only, for as long as the game runs, stand beside their kin here too.)
fn on_page(page: usize) -> Vec<Shown> {
    let mut all: Vec<_> = settings::shown().into_iter().filter(|o| !o.def.at_launch() && page_of(o.def) == page).collect();
    for (key, after) in [("rr_preset", "beer_rr"), ("exposure", "hdr_paper_white"), ("hdr_brightness_multiplier", "exposure"), ("hdr_peak_nits", "hdr_brightness_multiplier")] {
        let at = |key: &str| all.iter().position(|o| o.def.key == key);
        if let (Some(from), Some(_)) = (at(key), at(after)) {
            let one = all.remove(from);
            let to = all.iter().position(|o| o.def.key == after).map_or(all.len(), |n| n + 1);
            all.insert(to, one);
        }
    }
    all
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

fn label(def: &Setting) -> &'static str {
    match def.key {
        "rr_preset" => "RR Preset",
        _ => def.label,
    }
}

fn text(o: &Shown, pick: Pick) -> String {
    let target = o.def.target;
    match pick {
        None if target == Target::FirstPersonFov => "Game default".into(),
        Some(i) if target == Target::FirstPersonFov => format!("{} deg", o.def.choices[i].text),
        Some(i) if target == Target::Upscaler && o.def.choices[i].text == "off" => "Game Default (TAAU)".into(),
        Some(i) => o.def.choices[i].text.into(),
        None if o.usual.is_empty() => "title".into(),
        None if target.in_block() => format!("title ({})", o.usual),
        None => format!("default ({})", o.usual),
    }
}

/// What the player sees at once while he goes through the choices, before one is kept.
fn previews(def: &Setting) -> bool {
    matches!(def.target, Target::FirstPersonFov | Target::Exposure) || (def.key == "vignette" && def.when == When::Now)
}

/// When a change counts. (A level of light while the game runs leaves lights that move behind.)
fn when_of(def: &Setting) -> When {
    if def.key == "global_illumination_quality" { When::Start("changing GI during play can cause moving lights") } else { def.when }
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

fn when_said(when: When) -> String {
    match when {
        When::Now => "Takes effect at once.".into(),
        When::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        When::Start(why) => format!("Takes effect at the next start ({why})."),
    }
}

/// How an option stands, where somebody can say.
fn status(o: &Shown) -> String {
    let def = o.def;
    if matches!(def.key, "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "hdr_brightness_multiplier" | "hdr_peak_nits") && !render::hdr::on() {
        return "No effect while HDR10 is inactive.".into();
    }
    match def.target {
        Target::Hdr => render::hdr::status(),
        Target::Upscaler => upscaler(o),
        Target::FrameGeneration | Target::FrameGenerator => render::generate::status(),
        Target::FrameWarp | Target::FrameWarpReach => render::warp::status(),
        Target::NeuralRendering | Target::NeuralRenderingScale => render::neural::status(),
        Target::BeerRr => render::raw::status().into(),
        Target::PerfAlerts => advisor::status(),
        _ => String::new(),
    }
}

/// Which upscaler there is, if it is not the one that was chosen.
fn upscaler(o: &Shown) -> String {
    use render::upscaler::Who;
    let is = match render::upscaler::who() {
        Who::Own => "the game's own",
        Who::Dlss => "DLSS",
        Who::Fsr => "FSR",
        Who::Xess => "XeSS",
    };
    let wants = o.pick.map(|i| o.def.choices[i].text);
    let same = wants.is_none_or(|w| w.eq_ignore_ascii_case(is) || (w == "off" && is == "the game's own"));
    if same { format!("Runs now: {is}.") } else { format!("Runs now: {is}. Another one counts from the next reset, if this PC has it.") }
}

pub(super) fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

pub(super) fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

pub(super) fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

pub(super) fn title_bar(page: usize) -> Row {
    let mut title = vec![span(1, "Settings", Tone::Heading)];
    // (Two columns for brackets at each, and one after it.)
    let mut column = COLUMNS - PAGE_NAMES.iter().map(|name| name.len() as u16 + 3).sum::<u16>();
    for (i, name) in PAGE_NAMES.iter().enumerate() {
        let text = if i == page { format!("[{name}]") } else { format!(" {name} ") };
        let width = text.len() as u16 + 1;
        title.push(span(column, text, if i == page { Tone::Value } else { Tone::Dim }));
        column += width;
    }
    row(Band::Title, title)
}

/// What limits the frame rate now, under the title on every page.
pub(super) fn limiter_row() -> Row {
    let (text, tone) = advisor::limiter();
    row(Band::Plain, vec![span(1, "Limiter:", Tone::Dim), span(10, text, tone)])
}

/// So many rows of text, no more and no less.
pub(super) fn wrapped(text: &str, rows: usize, tone: Tone) -> Vec<Row> {
    let width = usize::from(COLUMNS - 2);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines.resize(rows, String::new());
    lines.into_iter().map(|line| row(Band::Plain, vec![span(1, line, tone)])).collect()
}

impl Menu {
    /// The options of the page that is open, by their keys.
    #[cfg(test)]
    pub(super) fn rows(&self) -> Vec<&'static str> {
        if self.page == CONTROLS_PAGE { vec![""; controls::all().len()] } else { on_page(self.page).iter().map(|o| o.def.key).collect() }
    }

    /// A poll of the input: `held` are the actions, `keys` the keys that are down. Whether the menu has the input, not the game.
    pub(super) fn poll(&mut self, held: u32, keys: &[u8]) -> bool {
        if self.began.is_empty() {
            self.began = settings::shown().into_iter().map(|o| (o.def.key, o.pick)).collect();
        }
        let pressed = held & !std::mem::replace(&mut self.held, held);
        // (F10 closes it also while it waits for a key.)
        if pressed & TOGGLE != 0 {
            if self.open {
                self.close(TOGGLE);
            } else {
                self.open = true;
                self.swallow = None;
                self.show();
            }
            return true;
        }
        if self.open && self.rebind.is_some() {
            if self.listens(pressed, held, keys) {
                self.show();
            }
            return true;
        }
        let now = Instant::now();
        if !self.open {
            return match self.swallow {
                Some((by, until)) if held & by != 0 && now < until => true,
                _ => {
                    self.swallow = None;
                    false
                }
            };
        }
        let mut act = pressed;
        match self.repeat {
            _ if pressed & DIRECTIONS != 0 => {
                let d = pressed & DIRECTIONS;
                self.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
            }
            Some((d, _)) if held & d == 0 => self.repeat = None,
            Some((d, at)) if now >= at => {
                act |= d;
                self.repeat = Some((d, now + REPEAT_EVERY));
            }
            _ => {}
        }
        if act != 0 {
            self.act(act);
            if self.open {
                self.show();
            }
        } else if self.limiter_seen != advisor::generation() {
            self.show();
        }
        true
    }

    pub(super) fn close(&mut self, by: u32) {
        self.put_back();
        mnk::set_capturing_rebind(false);
        self.swallow = Some((self.held & by, Instant::now() + SWALLOW_MAX));
        (self.open, self.edit, self.rebind, self.repeat, self.note, self.slider) = (false, None, None, None, None, None);
        overlay::hide();
    }

    /// What was only tried out is again as it was.
    fn put_back(&mut self) {
        if let Some((key, pick)) = self.tried.take()
            && let Err(why) = settings::try_pick(key, pick)
        {
            tracing::warn!("menu: {key}: {why}");
        }
    }

    pub(super) fn scroll(&mut self) {
        let (at, top) = (self.cursor[self.page], &mut self.top[self.page]);
        if at < *top {
            *top = at;
        } else if at >= *top + VISIBLE {
            *top = at + 1 - VISIBLE;
        }
    }

    /// Moves the cursor in a list of `all`, or to another page; whether `act` was that.
    pub(super) fn moves(&mut self, act: u32, all: usize) -> bool {
        let (page, all) = (self.page, all.max(1));
        let at = self.cursor[page].min(all - 1);
        if act & UP != 0 {
            self.cursor[page] = (at + all - 1) % all;
        } else if act & DOWN != 0 {
            self.cursor[page] = (at + 1) % all;
        } else if act & (LEFT | PREV_PAGE) != 0 {
            self.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
        } else if act & (RIGHT | NEXT_PAGE) != 0 {
            self.page = (page + 1) % PAGE_COUNT;
        } else {
            return false;
        }
        self.scroll();
        true
    }

    fn act(&mut self, act: u32) {
        if self.page == CONTROLS_PAGE {
            return self.act_on_controls(act);
        }
        let list = on_page(self.page);
        self.note = None;
        let at = self.cursor[self.page].min(list.len().saturating_sub(1));
        let Some(o) = list.get(at) else {
            if !self.moves(act, 0) && act & BACK != 0 {
                self.close(BACK);
            }
            return;
        };
        if let Some(e) = self.edit {
            return self.adjust(o, e, act);
        }
        if self.moves(act, list.len()) {
        } else if act & CONFIRM != 0 {
            match &o.fixed {
                Some((_, by)) => self.note = Some(format!("Fixed by {by} in the environment: not changed here.")),
                None => self.edit = Some(index(o.pick)),
            }
        } else if act & BACK != 0 {
            self.close(BACK);
        }
    }

    fn adjust(&mut self, o: &Shown, e: usize, act: u32) {
        let n = o.def.choices.len() + 1;
        if o.def.target == Target::FirstPersonFov {
            // (A track has ends, and Down is the game's own.)
            match act {
                _ if act & BACK != 0 => self.leave(),
                _ if act & CONFIRM != 0 => self.keep(o, pick(e)),
                _ if act & DOWN != 0 => self.look_at(o, 0),
                _ if act & LEFT != 0 => self.look_at(o, e.saturating_sub(1)),
                _ if act & (RIGHT | UP) != 0 => self.look_at(o, (e + 1).min(n - 1)),
                _ => {}
            }
        } else if act & (UP | LEFT) != 0 {
            self.look_at(o, (e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            self.look_at(o, (e + 1) % n);
        } else if act & CONFIRM != 0 {
            self.keep(o, pick(e));
        } else if act & BACK != 0 {
            self.leave();
        }
    }

    fn leave(&mut self) {
        self.put_back();
        self.edit = None;
    }

    fn look_at(&mut self, o: &Shown, e: usize) {
        self.edit = Some(e);
        if previews(o.def) {
            self.tried.get_or_insert((o.def.key, o.pick));
            if let Err(why) = settings::try_pick(o.def.key, pick(e)) {
                self.note = Some(why);
            }
        }
    }

    /// The choice counts, and is written into the file. (If that fails it stays as it was, and can be tried again.)
    fn keep(&mut self, o: &Shown, to: Pick) {
        let was = self.tried.take().map_or(o.pick, |(_, pick)| pick);
        (self.edit, self.slider) = (None, None);
        if to == was {
            _ = settings::try_pick(o.def.key, was);
            return;
        }
        if let Err(why) = settings::choose(o.def.key, to) {
            tracing::warn!("menu: {}: {why}", o.def.key);
            _ = settings::try_pick(o.def.key, was);
            self.note = Some("Could not save settings.ini. Check file access and try again.".into());
        }
    }

    // ---- The mouse ------------------------------------------------------------------------------------------------------------------------

    /// A button went down at a place of the window (parts of its width and height): a tab turns to its page, a row gets the cursor, and the row that
    /// has it its next choice (the right button: the one before).
    pub(super) fn click(&mut self, picture: [u32; 2], at: [f32; 2], right: bool) {
        if !self.open || self.rebind.is_some() {
            return;
        }
        let picture = (picture[0], picture[1]);
        let Some(hit) = overlay::menu_hit(picture, at) else { return };
        match hit {
            MenuHit::Slider => {
                if !right && let Some(column) = overlay::menu_slider_column(picture, at, false) {
                    self.drag(column, true);
                }
            }
            MenuHit::Tab(i) => {
                if i >= PAGE_COUNT || i == self.page {
                    return;
                }
                self.leave();
                (self.note, self.page) = (None, i);
            }
            MenuHit::Row(n) => {
                let to = self.top[self.page] + n;
                if to != self.cursor[self.page] {
                    self.leave();
                    (self.note, self.cursor[self.page]) = (None, to);
                } else if self.slider.as_ref().is_none_or(|s| s.row != to) {
                    if self.edit.is_none() {
                        self.act(CONFIRM);
                    }
                    if self.edit.is_some() {
                        self.act(if right { LEFT } else { RIGHT });
                        self.act(CONFIRM);
                    }
                }
            }
        }
        if self.open {
            self.show();
        }
    }

    /// The track's mark follows the mouse. `at`: where that is; none: outside.
    pub(super) fn dragged(&mut self, picture: [u32; 2], at: Option<[f32; 2]>, down: bool) {
        if !self.slider.as_ref().is_some_and(|s| s.dragging) {
            return;
        }
        match at.and_then(|at| overlay::menu_slider_column((picture[0], picture[1]), at, true)) {
            Some(column) => self.drag(column, down),
            None => {
                self.leave();
                self.slider = None;
                self.show();
            }
        }
    }

    pub(super) fn drags(&self) -> bool {
        self.slider.as_ref().is_some_and(|s| s.dragging)
    }

    fn drag(&mut self, column: f32, down: bool) {
        let list = on_page(self.page);
        let Some((n, o)) = list.iter().enumerate().find(|(_, o)| o.def.target == Target::FirstPersonFov) else { return };
        let dragging = self.drags();
        let reset = (f32::from(WHEN_AT)..f32::from(WHEN_AT) + RESET.len() as f32).contains(&column);
        let (start, end) = (f32::from(START), f32::from(END));
        if o.fixed.is_some() || (!dragging && !reset && !(start..=end).contains(&column)) {
            return;
        }
        (self.cursor[self.page], self.note) = (n, None);
        if !dragging && reset {
            self.look_at(o, 0);
            self.keep(o, None);
        } else {
            let part = ((column - start) / (end - start)).clamp(0.0, 1.0);
            let e = (part * o.def.choices.len() as f32).round() as usize;
            if self.edit != Some(e) || !dragging {
                self.look_at(o, e);
            } else if down {
                return;
            }
            self.slider = Some(Slider { row: n, dragging: down });
            if !down {
                self.keep(o, pick(e));
            }
        }
        self.show();
    }

    // ---- The panel ------------------------------------------------------------------------------------------------------------------------

    pub(super) fn show(&mut self) {
        self.limiter_seen = advisor::generation();
        overlay::show(if self.page == CONTROLS_PAGE { self.controls_panel() } else { self.panel() });
    }

    fn panel(&mut self) -> Panel {
        let list = on_page(self.page);
        let at = self.cursor[self.page].min(list.len().saturating_sub(1));
        let top = self.top[self.page].min(at);
        let about = match self.page {
            PICTURE_PAGE => "Display, performance, upscaling, and world density.",
            HDR_FX_PAGE => "HDR, camera, screen effects, and overlay options.",
            UNTESTED_PAGE => "Read by the title; their effect on this host is not known.",
            _ => "Options only the native way to run the game has.",
        };
        let count = span(WHEN_AT + 6, format!("{}/{}", (at + 1).min(list.len()), list.len()), Tone::Dim);
        let mut rows = vec![title_bar(self.page), limiter_row(), row(Band::Plain, vec![span(1, about, Tone::Dim), count]), rule()];
        for slot in 0..VISIBLE {
            let selected = top + slot == at;
            let Some(o) = list.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let edit = self.edit.filter(|_| selected);
            if o.def.target == Target::FirstPersonFov && o.fixed.is_none() {
                rows.push(track(o, selected, edit));
                if self.slider.is_none() {
                    self.slider = Some(Slider { row: top + slot, dragging: false });
                }
                continue;
            }
            let mut spans = vec![span(LABEL_AT, label(o.def), if selected { Tone::Heading } else { Tone::Text })];
            if let Some((value, _)) = &o.fixed {
                spans.push(span(VALUE_AT, value.clone(), Tone::Fixed));
                spans.push(span(WHEN_AT, "environment", Tone::Fixed));
            } else {
                spans.push(span(VALUE_AT, edit.map_or_else(|| text(o, o.pick), |e| format!("< {} >", text(o, pick(e)))), Tone::Value));
                let (when, tone) = when_text(when_of(o.def));
                spans.push(span(WHEN_AT, when, tone));
            }
            rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
        }
        rows.push(rule());
        let selected = list.get(at);
        rows.extend(wrapped(selected.map_or("", |o| o.def.about), ABOUT_ROWS, Tone::Text));
        let (effect, tone, state) = match selected {
            Some(o) => match (&o.fixed, when_of(o.def)) {
                (Some((value, by)), _) => (format!("Fixed by {by}={value} in the environment; the file's value is not used."), Tone::Fixed, String::new()),
                (None, _) if previews(o.def) => ("Preview live. Confirm to save to settings.ini.".into(), Tone::Now, status(o)),
                (None, when @ When::Start(_)) if self.began.get(o.def.key).is_some_and(|&was| was != o.pick) => {
                    let ran = self.began.get(o.def.key).copied().flatten();
                    (when_said(when), Tone::Later, format!("This run: {}.", text(o, ran)))
                }
                (None, when) => (when_said(when), when_text(when).1, status(o)),
            },
            None => (String::new(), Tone::Dim, String::new()),
        };
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        rows.push(row(Band::Plain, vec![span(1, self.note.clone().unwrap_or(state), Tone::Later)]));
        rows.push(rule());
        let hints = match selected {
            Some(o) if self.edit.is_some() && o.def.target == Target::FirstPersonFov => "Left/Right adjust   Down reset   A/Enter save   B/Esc cancel",
            Some(o) if self.edit.is_some() && previews(o.def) => "Left/Right preview   A/Enter keep   B/Esc cancel",
            _ if self.edit.is_some() => "Left/Right choose   A/Enter set   B/Esc cancel",
            _ => "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide",
        };
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows }
    }
}

/// The first-person angle: a track from the game's own at its left end to the widest.
fn track(o: &Shown, selected: bool, edit: Option<usize>) -> Row {
    let value = edit.map_or(o.pick, pick);
    let mark = (index(value) * usize::from(u16::MAX) / o.def.choices.len()) as u16;
    let spans = vec![
        span(LABEL_AT, o.def.label, if selected { Tone::Heading } else { Tone::Text }),
        span(21, text(o, value), Tone::Value),
        span(WHEN_AT, RESET, if value.is_some() { Tone::Text } else { Tone::Dim }),
        span(WHEN_AT + 10, "now", Tone::Now),
    ];
    row(Band::Slider { selected, start: START, end: END, mark }, spans)
}
