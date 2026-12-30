//! What may make mirrored things flicker, switched while the game runs: `reflections.ini` beside this library, read again every 30 frames.
//!
//! | key | values | nothing said |
//! |---|---|---|
//! | `long_noise` | `on`, `off`, `auto`: the engine's noise counts 64 pictures ([`super::super::long_noise`]) | `auto`: only with Max Ray Tracing |
//! | `hit_distance` | `old`: the averaged copy that ends at 64 m, as in v0.8.1; `new`: each ray's own, taken on the card; `off` | `new` |
//! | `specular_motion` | `on`, `off`: how mirrored things moved goes to Ray Reconstruction (with `hit_distance = new` alone) | `on` |
//! | `distant_sun` | `on`, `off`, `auto`: the four passes that trace the sun's far shadows | `auto`: as the player's setting has it |
//! | `distant_full` | `on`, `off`, `auto`: those of them that trace one pixel of four trace each ([`crate::engine::rt_distant`]) | `auto`: off |
//! | `reflected_sun` | `on`, `off`: the two programs that trace the sun's shadows on mirrored things | `on` |
//! | `water` | `on`, `off`: water has guides of its own | `on` |
//! | `rough_reach` | `on`, `off`, `auto`: averaged distances count up to a roughness of 0.75, not 0.48 | `auto`: with `new` and Max Ray Tracing |
//! | `glass` | `on`, `off`: glass has guides of its own ([`super::glass`]); never with Max Ray Tracing | `on` |
//! | `mirror_levels` | `on`, `off`, `auto`: things in far mirrors are painted at the texture level of the whole way from the eye ([`super::super::hit_levels`]) | `auto`: on, unless `LARP_HIT_LEVELS=0` |
//! | `shadow_blend` | `on`, `off`, `auto`: the sun's shadow on mirrored things goes over from the shadow map to rays little by little ([`super::super::light`]) | `auto`: on |
//! | `far_shadow_clear` | `on`, `off`, `auto`: far sun shadows that are left out leave full light in their picture, not the last frame's shadows ([`super::super::light`]) | `auto`: on |
//! | `steady_static` | `on`, `off`, `auto`: poles, houses and other still things do not drop in and out of the scene for rays at its size limit | `auto`: on, unless `LARP_RT_STEADY_STATIC=0` |
//! | `far_light` | `on`, `off`: light on far trees and water keeps its full history when a probe is renewed | `on` |
//! | `full_distance` | `on`, `off`: solid things have distances at one ray for each pixel (`full_reflections`) too, not at one for four alone ([`super::super::rr_hit`]) | `on` |
//! | `steady_rough` | `on`, `off`: fine relief is told as rougher than each of its pixels is, so that it does not shimmer (`guides.hlsl`) | `off` |
//! | `film_guides` | `on`, `off`: water on a surface is told of, by how much there is ([`super::layers`]) | `off` |
//! | `haze_guides` | `off`, `on`, or 0.1 to 0.9: so much of the haze before a surface is told of ([`super::layers`]); `on` is 0.5 | `off` |
//! | `view_captures` | `on`, `off`: mirrors, the phone and the map have copies of their own and do not take those of the picture ([`super::Views`]) | `on` |
//! | `glass_panes` | `on`, `off`: the two panes of double glass get one direction before the engine chooses their rays ([`super::super::smooth`]) | `on` |
//! | `glass_bias` | `on`, `off`: the frames before count in full at glass; off: the brighter it is, the less they do, as elsewhere ([`super::glass`]) | `off` |
//!
//! The variables of before (`LARP_LONG_NOISE`, `LARP_RR_HIT_DISTANCE`, `LARP_RR_GPU_DISTANCE`, `LARP_RR_SPECULAR_MOTION`, `LARP_RR_WATER`, `LARP_RR_GLASS_GUIDES`,
//! `LARP_PC_GUIDE_OPT`, `LARP_RT_DISTANT_FULL`, `LARP_RT_STEADY_STATIC`), `LARP_FAR_LIGHT`, `LARP_RR_FULL_DISTANCE`, `LARP_RR_STEADY_ROUGH`,
//! `LARP_RR_VIEW_CAPTURES`, `LARP_RR_FILM`, `LARP_RR_HAZE`, `LARP_GLASS_PANES` and `LARP_RR_GLASS_BIAS` go before what stands on the right, and the file goes before them. A line that is wrong is told in the log and passed over.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::SystemTime;

use super::super::dlss::held;

const FILE_NAME: &str = "reflections.ini";
const POLL_FRAMES: u64 = 30;

/// How Ray Reconstruction hears how far mirrored light went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum Distance {
    Off,
    /// The copy of v0.8.1 ([`super::super::rr_hit`]).
    Old,
    /// The snapshot with its stamp ([`super::reflections`]).
    New,
}

/// `None`: nobody said, so it goes by something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) struct Switches {
    pub(in crate::render) long_noise: Option<bool>,
    pub(in crate::render) hit_distance: Distance,
    /// As it was said; [`Switches::motion`] is what comes of it.
    pub(in crate::render) specular_motion: bool,
    pub(in crate::render) distant_sun: Option<bool>,
    pub(in crate::render) distant_full: Option<bool>,
    pub(in crate::render) reflected_sun: bool,
    pub(in crate::render) water: bool,
    pub(in crate::render) glass: bool,
    pub(in crate::render) rough_reach: Option<bool>,
    pub(in crate::render) steady_static: Option<bool>,
    pub(in crate::render) mirror_levels: Option<bool>,
    pub(in crate::render) shadow_blend: Option<bool>,
    pub(in crate::render) far_shadow_clear: Option<bool>,
    /// Read by the recorder, for the resolve of the light from other surfaces.
    pub(in crate::render) far_light: bool,
    pub(in crate::render) full_distance: bool,
    pub(in crate::render) steady_rough: bool,
    pub(in crate::render) view_captures: bool,
    pub(in crate::render) film_guides: bool,
    /// Tenths; 0: nothing is told of it.
    pub(in crate::render) haze_guides: u8,
    /// Read by the recorder, before the engine chooses the rays of glass.
    pub(in crate::render) glass_panes: bool,
    pub(in crate::render) glass_bias: bool,
}

impl Default for Switches {
    fn default() -> Self {
        Self {
            long_noise: None,
            hit_distance: Distance::New,
            specular_motion: true,
            distant_sun: None,
            distant_full: None,
            reflected_sun: true,
            water: true,
            glass: true,
            rough_reach: None,
            steady_static: None,
            mirror_levels: None,
            shadow_blend: None,
            far_shadow_clear: None,
            far_light: true,
            full_distance: true,
            steady_rough: false,
            view_captures: true,
            film_guides: false,
            haze_guides: 0,
            glass_panes: true,
            glass_bias: false,
        }
    }
}

fn switch(word: &str) -> Option<bool> {
    match word {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// [`Switches::haze_guides`] by a word or a number.
fn tenths(word: &str) -> Option<u8> {
    if let Some(on) = switch(word) {
        return Some(if on { HAZE_ON } else { 0 });
    }
    word.parse::<f32>().ok().filter(|n| (0.05..0.95).contains(n)).map(|n| (n * 10.0).round() as u8)
}

/// So many tenths of the haze are told of when it is only said to be on.
const HAZE_ON: u8 = 5;

impl Switches {
    /// The motion is made of the new distances alone.
    pub(in crate::render) fn motion(&self) -> bool {
        self.specular_motion && self.hit_distance == Distance::New
    }

    fn with_env(mut self, read: impl Fn(&str) -> Option<String>) -> Self {
        // (As these variables always were: whatever is no word for off is on.)
        let said = |name: &str| read(name).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()).map(|v| switch(&v) != Some(false));
        self.long_noise = said("LARP_LONG_NOISE").or(self.long_noise);
        self.rough_reach = said("LARP_PC_GUIDE_OPT").or(self.rough_reach);
        self.water = said("LARP_RR_WATER").unwrap_or(self.water);
        self.far_light = said("LARP_FAR_LIGHT").unwrap_or(self.far_light);
        self.glass = said("LARP_RR_GLASS_GUIDES").unwrap_or(self.glass);
        self.full_distance = said("LARP_RR_FULL_DISTANCE").unwrap_or(self.full_distance);
        self.steady_rough = said("LARP_RR_STEADY_ROUGH").unwrap_or(self.steady_rough);
        self.view_captures = said("LARP_RR_VIEW_CAPTURES").unwrap_or(self.view_captures);
        self.film_guides = said("LARP_RR_FILM").unwrap_or(self.film_guides);
        self.haze_guides = read("LARP_RR_HAZE").and_then(|v| tenths(&v.trim().to_ascii_lowercase())).unwrap_or(self.haze_guides);
        self.glass_panes = said("LARP_GLASS_PANES").unwrap_or(self.glass_panes);
        self.glass_bias = said("LARP_RR_GLASS_BIAS").unwrap_or(self.glass_bias);
        if let Some(on) = said("LARP_RR_SPECULAR_MOTION") {
            self.specular_motion = on;
            // Whoever asks for the motion asks for what it is made of.
            if on {
                self.hit_distance = Distance::New;
            }
        }
        if let Some(on) = said("LARP_RR_GPU_DISTANCE") {
            self.hit_distance = if on { Distance::New } else { Distance::Old };
        }
        if said("LARP_RR_HIT_DISTANCE") == Some(false) {
            self.hit_distance = Distance::Off;
        }
        self
    }

    fn set(&mut self, key: &str, value: &str) -> Option<()> {
        let either = || if value == "auto" { Some(None) } else { switch(value).map(Some) };
        match key {
            "long_noise" => self.long_noise = either()?,
            "hit_distance" => {
                self.hit_distance = match value {
                    "old" => Distance::Old,
                    "new" => Distance::New,
                    _ if switch(value) == Some(false) => Distance::Off,
                    _ => return None,
                }
            }
            "specular_motion" => self.specular_motion = switch(value)?,
            "distant_sun" => self.distant_sun = either()?,
            "distant_full" => self.distant_full = either()?,
            "reflected_sun" => self.reflected_sun = switch(value)?,
            "water" => self.water = switch(value)?,
            "glass" => self.glass = switch(value)?,
            "rough_reach" => self.rough_reach = either()?,
            "steady_static" => self.steady_static = either()?,
            "mirror_levels" => self.mirror_levels = either()?,
            "shadow_blend" => self.shadow_blend = either()?,
            "far_shadow_clear" => self.far_shadow_clear = either()?,
            "far_light" => self.far_light = switch(value)?,
            "full_distance" => self.full_distance = switch(value)?,
            "steady_rough" => self.steady_rough = switch(value)?,
            "view_captures" => self.view_captures = switch(value)?,
            "film_guides" => self.film_guides = switch(value)?,
            "haze_guides" => self.haze_guides = tenths(value)?,
            "glass_panes" => self.glass_panes = switch(value)?,
            "glass_bias" => self.glass_bias = switch(value)?,
            _ => return None,
        }
        Some(())
    }

    /// With what a file says, and the lines of it that say nothing.
    fn with_file(mut self, text: &str) -> (Self, Vec<String>) {
        let mut wrong = Vec::new();
        for whole in text.trim_start_matches('\u{feff}').lines() {
            let line = whole.split(['#', ';']).next().unwrap_or_default().trim();
            if line.is_empty() || (line.starts_with('[') && line.ends_with(']')) {
                continue;
            }
            let said = line.split_once('=').and_then(|(key, value)| {
                let value = value.trim().trim_matches(['"', '\'']).trim().to_ascii_lowercase();
                self.set(&key.trim().to_ascii_lowercase(), &value)
            });
            if said.is_none() {
                wrong.push(line.to_owned());
            }
        }
        (self, wrong)
    }

    fn told(&self) -> String {
        let word = |on: bool| if on { "on" } else { "off" };
        let either = |on: Option<bool>| on.map_or("auto", word);
        let distance = match self.hit_distance {
            Distance::Off => "off",
            Distance::Old => "old",
            Distance::New => "new",
        };
        let motion = if self.specular_motion && !self.motion() { "on (nothing without hit_distance = new)" } else { word(self.specular_motion) };
        let haze = if self.haze_guides == 0 { "off".to_owned() } else { format!("0.{}", self.haze_guides) };
        format!(
            "long_noise {}, hit_distance {distance}, specular_motion {motion}, distant_sun {}, distant_full {}, reflected_sun {}, water {}, glass {}, rough_reach {}, steady_static {}, \
             mirror_levels {}, shadow_blend {}, far_shadow_clear {}, far_light {}, full_distance {}, steady_rough {}, view_captures {}, film_guides {}, haze_guides {haze}, glass_panes {}, glass_bias {}",
            either(self.long_noise), either(self.distant_sun), either(self.distant_full), word(self.reflected_sun), word(self.water), word(self.glass), either(self.rough_reach), either(self.steady_static),
            either(self.mirror_levels), either(self.shadow_blend), either(self.far_shadow_clear), word(self.far_light),
            word(self.full_distance), word(self.steady_rough), word(self.view_captures), word(self.film_guides),
            word(self.glass_panes), word(self.glass_bias)
        )
    }

    /// All of it in one word, so that whoever records reads it at once and never half changed.
    fn packed(&self) -> u64 {
        let either = |on: Option<bool>| on.map_or(0, |on| 1 + u64::from(on));
        THERE
            | either(self.long_noise)
            | (self.hit_distance as u64) << 2
            | u64::from(self.specular_motion) << 4
            | either(self.distant_sun) << 5
            | u64::from(self.reflected_sun) << 7
            | u64::from(self.water) << 8
            | either(self.rough_reach) << 9
            | either(self.distant_full) << 11
            | either(self.steady_static) << 13
            | u64::from(self.glass) << 15
            | either(self.mirror_levels) << 16
            | either(self.shadow_blend) << 18
            | either(self.far_shadow_clear) << 20
            | u64::from(self.far_light) << 22
            | u64::from(self.full_distance) << 23
            | u64::from(self.steady_rough) << 24
            | u64::from(self.view_captures) << 25
            | u64::from(self.film_guides) << 26
            | u64::from(self.haze_guides.min(15)) << 27
            | u64::from(self.glass_panes) << 32
            | u64::from(self.glass_bias) << 33
    }

    fn unpacked(word: u64) -> Self {
        let bit = |at: u32| word >> at & 1 != 0;
        let either = |at: u32| match word >> at & 3 {
            0 => None,
            n => Some(n == 2),
        };
        Self {
            long_noise: either(0),
            hit_distance: match word >> 2 & 3 {
                0 => Distance::Off,
                1 => Distance::Old,
                _ => Distance::New,
            },
            specular_motion: bit(4),
            distant_sun: either(5),
            reflected_sun: bit(7),
            water: bit(8),
            rough_reach: either(9),
            distant_full: either(11),
            steady_static: either(13),
            glass: bit(15),
            mirror_levels: either(16),
            shadow_blend: either(18),
            far_shadow_clear: either(20),
            far_light: bit(22),
            full_distance: bit(23),
            steady_rough: bit(24),
            view_captures: bit(25),
            film_guides: bit(26),
            haze_guides: (word >> 27 & 15) as u8,
            glass_panes: bit(32),
            glass_bias: bit(33),
        }
    }
}

struct Watched {
    path: Option<PathBuf>,
    /// Without the file.
    base: Switches,
    now: Switches,
    stamp: Option<SystemTime>,
    next_poll: u64,
    /// What [`crate::engine::rt_distant`] was told last. (It starts with what its variable says.)
    full: Option<bool>,
    /// The same for LARP_RT_STEADY_STATIC.
    steady: Option<bool>,
}

impl Watched {
    fn new(path: Option<PathBuf>, base: Switches) -> Self {
        let mut watched = Self { path, base, now: base, stamp: None, next_poll: 0, full: None, steady: None };
        watched.reload();
        tracing::info!("reflections: {} ({FILE_NAME} {})", watched.now.told(), if watched.stamp.is_some() { "is read" } else { "is not there" });
        watched
    }

    fn poll(&mut self, frame: u64) {
        // (Or the count of frames began anew.)
        if frame >= self.next_poll || self.next_poll - frame > POLL_FRAMES {
            self.next_poll = frame + POLL_FRAMES;
            let before = self.now;
            self.reload();
            if self.now != before {
                tracing::info!("reflections: from now on {}", self.now.told());
            }
        }
    }

    fn reload(&mut self) {
        let Some(path) = self.path.as_deref() else { return };
        let stamp = modified(path);
        if stamp == self.stamp {
            return;
        }
        let (now, wrong) = if stamp.is_none() {
            (self.base, Vec::new())
        } else {
            // (Somebody is writing it: the next time.)
            let Ok(bytes) = std::fs::read(path) else { return };
            self.base.with_file(&String::from_utf8_lossy(&bytes))
        };
        self.stamp = stamp;
        self.now = now;
        for line in wrong {
            tracing::warn!("{FILE_NAME}: not understood and passed over: {line}");
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn beside_this_library() -> Option<PathBuf> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let inside = beside_this_library as fn() -> Option<PathBuf>;
    // SAFETY: an address inside this very module, and a place for the answer.
    let found = unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, inside as usize as *const u16, &mut module)
    };
    if found == 0 {
        return None;
    }
    let mut path = vec![0u16; 32768];
    // SAFETY: as many letters as there is room for.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = PathBuf::from(String::from_utf16(path.get(..len).filter(|p| !p.is_empty())?).ok()?);
    Some(path.parent()?.join(FILE_NAME))
}

/// [`NOW`] has been told.
const THERE: u64 = 1 << 31;
static NOW: AtomicU64 = AtomicU64::new(0);
static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);

#[inline]
pub(in crate::render) fn now() -> Switches {
    let word = NOW.load(Relaxed);
    if word & THERE != 0 { Switches::unpacked(word) } else { look(None) }
}

/// Once a frame.
pub(super) fn poll(frame: u64) {
    look(Some(frame));
}

#[cold]
fn look(frame: Option<u64>) -> Switches {
    let mut slot = held(&WATCHED);
    let watched = slot.get_or_insert_with(|| Watched::new(beside_this_library(), Switches::default().with_env(|name| std::env::var(name).ok())));
    if let Some(frame) = frame {
        watched.poll(frame);
    }
    if watched.full != watched.now.distant_full {
        watched.full = watched.now.distant_full;
        crate::engine::rt_distant::set_full(watched.full);
    }
    if watched.steady != watched.now.steady_static {
        watched.steady = watched.now.steady_static;
        // (`auto` is what the variable said at the start, which is asked for before the first change of it.)
        static ASKED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        let asked = ASKED.get_or_init(|| std::env::var("LARP_RT_STEADY_STATIC").ok());
        let said = watched.steady.map(|on| if on { "1" } else { "0" });
        crate::panels::f1::base::core::live::set("LARP_RT_STEADY_STATIC", said.or(asked.as_deref()));
    }
    NOW.store(watched.now.packed(), Relaxed);
    watched.now
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(said: &'static [(&'static str, &'static str)]) -> Switches {
        Switches::default().with_env(|name| said.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
    }

    #[test]
    fn unasked_ray_reconstruction_hears_each_rays_own_distance_and_motion() {
        let s = env(&[]);
        assert_eq!(s, Switches::default());
        assert_eq!((s.long_noise, s.hit_distance, s.motion(), s.rough_reach), (None, Distance::New, true, None));
        assert!(!env(&[("LARP_RR_GPU_DISTANCE", "0")]).motion(), "it is made of the new distances");
        assert!(!s.steady_rough);
        assert!(s.distant_sun.is_none() && s.reflected_sun && s.water);
        assert!(s.glass && [s.mirror_levels, s.shadow_blend, s.far_shadow_clear] == [None; 3]);
    }

    #[test]
    fn the_variables_keep_their_meaning_and_the_file_goes_before_them() {
        assert_eq!(env(&[("LARP_LONG_NOISE", "0")]).long_noise, Some(false));
        assert_eq!(env(&[("LARP_LONG_NOISE", "1")]).long_noise, Some(true));
        assert_eq!(env(&[("LARP_RR_GPU_DISTANCE", "1")]).hit_distance, Distance::New);
        assert!(env(&[("LARP_RR_SPECULAR_MOTION", "1")]).motion());
        assert!(!env(&[("LARP_RR_SPECULAR_MOTION", "1"), ("LARP_RR_GPU_DISTANCE", "0")]).motion());
        assert_eq!(env(&[("LARP_RR_GPU_DISTANCE", "1"), ("LARP_RR_HIT_DISTANCE", "off")]).hit_distance, Distance::Off);
        assert!(!env(&[("LARP_RR_WATER", " Off ")]).water);
        assert!(!env(&[("LARP_RR_GLASS_GUIDES", "0")]).glass && env(&[("LARP_RR_GLASS_GUIDES", "0")]).with_file("glass = on").0.glass);
        assert_eq!(env(&[("LARP_PC_GUIDE_OPT", "0")]).rough_reach, Some(false));
        let (s, wrong) = env(&[("LARP_LONG_NOISE", "1"), ("LARP_RR_GPU_DISTANCE", "1")]).with_file("long_noise = off\nhit_distance = old");
        assert_eq!((s.long_noise, s.hit_distance, wrong.len()), (Some(false), Distance::Old, 0));
        assert_eq!(env(&[("LARP_LONG_NOISE", "1")]).with_file("long_noise = auto").0.long_noise, None);
    }

    #[test]
    fn far_light_is_on_until_a_variable_or_the_file_says_no() {
        assert!(env(&[]).far_light);
        assert!(!env(&[("LARP_FAR_LIGHT", "0")]).far_light);
        assert!(env(&[("LARP_FAR_LIGHT", "0")]).with_file("far_light = on").0.far_light);
        let (off, wrong) = Switches::default().with_file("far_light = off");
        assert!(!off.far_light && wrong.is_empty());
        for s in [Switches::default(), off] {
            assert_eq!(Switches::unpacked(s.packed()), s);
        }
    }

    #[test]
    fn what_is_told_of_surfaces_is_on_until_a_variable_or_the_file_says_no() {
        type Of = fn(&Switches) -> bool;
        let all: [(&str, &'static [(&'static str, &'static str)], Of); 2] = [
            ("full_distance", &[("LARP_RR_FULL_DISTANCE", "0")], |s| s.full_distance),
            ("view_captures", &[("LARP_RR_VIEW_CAPTURES", "0")], |s| s.view_captures),
        ];
        for (key, variable, of) in all {
            assert!(of(&env(&[])) && !of(&env(variable)), "{key}");
            assert!(of(&env(variable).with_file(&format!("{key} = on")).0), "the file goes before the variable: {key}");
            let (off, wrong) = Switches::default().with_file(&format!("{key} = off"));
            assert!(!of(&off) && wrong.is_empty() && off.told().contains(&format!("{key} off")));
            // It alone, and in its own place of the word.
            assert_eq!(all.iter().filter(|(.., of)| !of(&Switches::unpacked(off.packed()))).count(), 1);
            assert_eq!(Switches::unpacked(off.packed()), off);
        }
    }

    #[test]
    fn fine_relief_is_told_as_it_is_until_somebody_says_so() {
        let on = env(&[("LARP_RR_STEADY_ROUGH", "1")]);
        assert_eq!(on, Switches { steady_rough: true, ..Switches::default() });
        assert!(!on.with_file("steady_rough = off").0.steady_rough);
        let (file, wrong) = Switches::default().with_file("steady_rough = on");
        assert!(file == on && wrong.is_empty() && on.told().contains("steady_rough on"));
        assert_eq!(Switches::unpacked(on.packed()), on);
    }

    #[test]
    fn of_water_on_surfaces_and_of_haze_nothing_is_told_until_somebody_says_so() {
        let s = env(&[]);
        assert_eq!((s.film_guides, s.haze_guides), (false, 0));
        let film = env(&[("LARP_RR_FILM", "1")]);
        assert_eq!(film, Switches { film_guides: true, ..s });
        assert!(!film.with_file("film_guides = off").0.film_guides);
        for (said, tenths) in [("1", HAZE_ON), ("on", HAZE_ON), ("0", 0), ("off", 0), ("0.3", 3), ("0.9", 9), ("1.5", 0), ("much", 0), ("NaN", 0)] {
            let s = Switches::default().with_env(|name| (name == "LARP_RR_HAZE").then(|| said.to_owned()));
            assert_eq!(s, Switches { haze_guides: tenths, ..Switches::default() }, "{said}");
            assert_eq!(Switches::unpacked(s.packed()), s);
        }
        let (s, wrong) = Switches::default().with_file("film_guides = on\nhaze_guides = 0.4\nhaze_guides = 2");
        assert_eq!((s.film_guides, s.haze_guides), (true, 4));
        assert_eq!(wrong, ["haze_guides = 2"]);
        assert!(s.told().contains("film_guides on, haze_guides 0.4"));
    }

    #[test]
    fn double_glass_is_made_one_and_the_mask_on_glass_stays_until_it_is_asked_for() {
        let s = env(&[]);
        assert!(s.glass_panes && !s.glass_bias);
        assert!(!env(&[("LARP_GLASS_PANES", "0")]).glass_panes && env(&[("LARP_RR_GLASS_BIAS", "1")]).glass_bias);
        assert!(!env(&[("LARP_RR_GLASS_BIAS", "0")]).glass_bias);
        let (file, wrong) = env(&[("LARP_GLASS_PANES", "0"), ("LARP_RR_GLASS_BIAS", "1")]).with_file("glass_panes = on\nglass_bias = off");
        assert!(file == Switches::default() && wrong.is_empty(), "the file goes before the variables");
        // Each alone, and in its own place of the word.
        for text in ["glass_panes = off", "glass_bias = on"] {
            let (s, wrong) = Switches::default().with_file(text);
            assert!(wrong.is_empty() && s != Switches::default() && Switches::unpacked(s.packed()) == s);
            assert_eq!((s.packed() ^ Switches::default().packed()).count_ones(), 1);
            assert!(s.told().contains(&text.replace(" =", "")));
        }
    }

    #[test]
    fn a_wrong_line_is_passed_over_and_the_others_count() {
        let text = "\u{feff}[reflections]\r\n; all of it\r\nHit_Distance = \"NEW\" # each ray's own\r\nspecular_motion = maybe\r\nreflected_sun\r\n\
            colour = on\r\ndistant_sun = off\r\ndistant_full = on\r\nreflected_sun = 0\r\n";
        let (s, wrong) = Switches::default().with_file(text);
        assert_eq!((s.hit_distance, s.motion(), s.distant_sun, s.reflected_sun), (Distance::New, true, Some(false), false));
        assert_eq!(s.distant_full, Some(true));
        assert_eq!(wrong, ["specular_motion = maybe", "reflected_sun", "colour = on"]);
        let (s, wrong) = Switches::default().with_file("glass = off\nmirror_levels = on\nshadow_blend = off\nfar_shadow_clear = on\nglass = auto");
        assert_eq!((s.glass, s.mirror_levels, s.shadow_blend, s.far_shadow_clear), (false, Some(true), Some(false), Some(true)));
        assert_eq!(wrong, ["glass = auto"]);
        assert_eq!(s.with_file("mirror_levels = auto").0.mirror_levels, None);
        assert!(s.told().contains("glass off") && s.told().contains("mirror_levels on, shadow_blend off, far_shadow_clear on"));
        assert!(Switches::default().with_file("hit_distance = old").0.told().contains("nothing without"));
    }

    #[test]
    fn one_word_holds_all_of_it() {
        let mut words = std::collections::HashSet::new();
        let three = [None, Some(false), Some(true)];
        for n in 0..3 * 3 * 3 * 3 * 8 * 3 {
            let s = Switches {
                long_noise: three[n % 3],
                distant_sun: three[n / 3 % 3],
                rough_reach: three[n / 9 % 3],
                steady_static: three[n / 3 % 3],
                hit_distance: [Distance::Off, Distance::Old, Distance::New][n / 27 % 3],
                specular_motion: n / 81 & 1 != 0,
                reflected_sun: n / 81 & 2 != 0,
                water: n / 81 & 4 != 0,
                distant_full: three[n / 648],
                // (Never what the others of their kind have, so that no two can change places.)
                glass: n / 81 & 1 == 0,
                mirror_levels: three[(n + 1) % 3],
                shadow_blend: three[(n / 3 + 2) % 3],
                far_shadow_clear: three[(n / 9 + 1) % 3],
                far_light: n % 2 == 0,
                full_distance: n / 2 % 2 == 0,
                steady_rough: n / 4 % 2 == 0,
                view_captures: n / 8 % 2 == 0,
                film_guides: n / 16 % 2 == 0,
                haze_guides: (n % 10) as u8,
                glass_panes: n / 32 % 2 == 0,
                glass_bias: n / 64 % 2 == 0,
            };
            assert_eq!(Switches::unpacked(s.packed()), s);
            assert!(s.packed() & THERE != 0 && words.insert(s.packed()));
        }
    }

    #[test]
    fn the_file_is_read_again_every_thirty_frames_and_without_it_all_is_as_before() {
        let path = std::env::temp_dir().join(format!("tequila-reflections-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut w = Watched::new(Some(path.clone()), Switches::default());
        w.poll(100);
        std::fs::write(&path, "hit_distance = old\n").unwrap();
        w.poll(129);
        assert_eq!(w.now, Switches::default(), "not yet");
        w.poll(130);
        assert_eq!(w.now.hit_distance, Distance::Old);
        // The count of frames begins anew.
        std::fs::remove_file(&path).unwrap();
        w.poll(3);
        assert_eq!(w.now, Switches::default());
    }
}
