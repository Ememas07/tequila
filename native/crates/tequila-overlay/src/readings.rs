//! The shared F9 painter expects classic's copy counter, per-pool accounting and
//! GPU timestamps. Keep only the measurements the native renderer can supply.
use crate::{Warp, WarpState, overlay::{Band, Panel}};

pub(crate) fn usage(used: u64, budget: u64) -> f32 {
    used as f32 / budget.max(used).max(1) as f32
}

pub(crate) fn detail(warp: Option<Warp>) -> Option<String> {
    warp.filter(|w| w.state == WarpState::Active).map(|w| format!("Age {:.1}ms · {:.1}°", w.age_ms, w.warp_deg))
}

/// Both the worker and the synchronous fallback can paint the legacy grid.
pub(crate) fn grid(panel: &mut Panel) {
    panel.rows.retain_mut(|row| {
        // The grid's meters are the pool chart. Used, target and budget have their own rows.
        if matches!(row.band, Band::Meter { .. }) {
            return false;
        }
        let [label, value] = row.spans.as_mut_slice() else { return true };
        match label.text.as_str() {
            // Usage can change between the sampler's two reads of the card.
            "named by no pool" | "the smaller ones" | "NoPool" => return false,
            "GPU" => value.text.truncate(value.text.find('%').map_or(value.text.len(), |at| at + 1)),
            "warp gpu" => {
                let Some((_, angle)) = value.text.split_once("  ") else { return false };
                label.text = "warp angle".into();
                value.text = angle.into();
            }
            _ => return true,
        }
        value.column = panel.columns.saturating_sub(value.text.chars().count() as u16);
        true
    });
}
