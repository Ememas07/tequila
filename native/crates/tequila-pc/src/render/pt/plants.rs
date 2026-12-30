// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
use super::{frontdoor::worth_a_line, switches};
use std::{
    sync::{
        Mutex,
        atomic::{
            AtomicBool, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    time::{Duration, Instant},
};

static SHADOWS: AtomicBool = AtomicBool::new(true);
static WIND_ACTIVE: AtomicBool = AtomicBool::new(false);
static SCENES: AtomicU64 = AtomicU64::new(0);
static WIND_SCENES: AtomicU64 = AtomicU64::new(0);
static DYNAMIC: Usage = Usage::new();
static INSTANCES: Usage = Usage::new();

struct Usage {
    last: AtomicU64,
    peak: AtomicU64,
    limit: AtomicU64,
    scenes_at_limit: AtomicU64,
}

impl Usage {
    const fn new() -> Self {
        Self {
            last: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            limit: AtomicU64::new(0),
            scenes_at_limit: AtomicU64::new(0),
        }
    }

    /// How many scenes had no room left by now, if this one has none.
    fn note(&self, [used, limit]: [u32; 2]) -> Option<u64> {
        self.last.store(used.into(), Relaxed);
        self.peak.fetch_max(used.into(), Relaxed);
        self.limit.store(limit.into(), Relaxed);
        (limit != 0 && used >= limit).then(|| self.scenes_at_limit.fetch_add(1, Relaxed) + 1)
    }
}

/// When the size of the scene is told: as the sun's plants come and go, and now and then while they are there.
struct Told(Option<(bool, Instant)>);

impl Told {
    const PAUSE: Duration = Duration::from_secs(60);

    fn due(&mut self, now: Instant, wind: bool) -> bool {
        let due = self.0.is_none_or(|(was, at)| was != wind || (wind && now.duration_since(at) >= Self::PAUSE));
        if due {
            self.0 = Some((wind, now));
        }
        due
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilledScene {
    pub wind: bool,
    pub dynamic_structures: [u32; 2],
    pub instances: [u32; 2],
}

pub fn plant_shadows_enabled() -> bool {
    SHADOWS.load(Acquire)
}

pub fn set_plant_shadows_enabled(on: bool) {
    SHADOWS.store(on, Release);
}

pub fn sun_needs_every_plant() -> bool {
    plant_shadows_enabled() && switches::pt_sun_plant_shadows_enabled()
}

pub fn note_filled_scene(scene: FilledScene) {
    WIND_ACTIVE.store(scene.wind, Relaxed);
    SCENES.fetch_add(1, Relaxed);
    WIND_SCENES.fetch_add(u64::from(scene.wind), Relaxed);
    for (what, usage, now) in [
        ("moving structures", &DYNAMIC, scene.dynamic_structures),
        ("objects", &INSTANCES, scene.instances),
    ] {
        if let Some(times) = usage.note(now)
            && worth_a_line(times)
        {
            let [used, limit] = now;
            tracing::warn!(what, used, limit, times, "RT plants: the scene for rays is full, so shadows and reflections may lack things");
        }
    }
    static TOLD: Mutex<Told> = Mutex::new(Told(None));
    if TOLD.lock().unwrap_or_else(|e| e.into_inner()).due(Instant::now(), scene.wind) {
        let ([moving, moving_limit], [objects, objects_limit]) = (scene.dynamic_structures, scene.instances);
        tracing::info!(every_plant = scene.wind, moving, moving_limit, objects, objects_limit, "RT plants: size of the scene for rays");
    }
}

pub fn clear_wind_override() {
    WIND_ACTIVE.store(false, Relaxed);
}

pub(super) fn report() {
    if SCENES.load(Relaxed) == 0 {
        return;
    }
    let [dynamic, instances] = [&DYNAMIC, &INSTANCES]
        .map(|usage| [&usage.peak, &usage.limit, &usage.scenes_at_limit].map(|value| value.load(Relaxed)));
    tracing::info!(
        pt_plant_shadows = plant_shadows_enabled(),
        rt_plant_wind_active = WIND_ACTIVE.load(Relaxed),
        scenes = SCENES.load(Relaxed),
        wind_scenes = WIND_SCENES.load(Relaxed),
        dynamic_structures_peak = dynamic[0],
        dynamic_structures_limit = dynamic[1],
        scenes_at_dynamic_limit = dynamic[2],
        instances_peak = instances[0],
        instance_cap = instances[1],
        scenes_at_instance_cap = instances[2],
        "RT plants for path traced sun shadows"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_scene_is_counted_and_one_without_a_limit_is_not() {
        let usage = Usage::new();
        let noted = [[3, 4], [4, 4], [2, 4], [9, 4], [9, 0]].map(|now| usage.note(now));
        assert_eq!(noted, [None, Some(1), None, Some(2), None]);
        assert_eq!(usage.peak.load(Relaxed), 9);
    }

    #[test]
    fn the_size_is_told_on_a_change_and_each_minute_with_the_plants() {
        let start = Instant::now();
        let mut told = Told(None);
        let mut due = |seconds, wind| told.due(start + Duration::from_secs(seconds), wind);
        assert!(due(0, false) && !due(100, false));
        assert!(due(101, true) && !due(160, true) && due(161, true));
        assert!(due(162, false) && !due(300, false));
    }
}
