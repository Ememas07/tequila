//! What vkd3d-proton is told under Wine and Proton before it begins.
//!
//! It lets a program have no more than a sixteenth of the card's memory where the processor can write (640 MiB of 10 GiB), and gives ordinary memory
//! beyond that. Buffers of this renderer lie in such memory, so what is beyond the limit leaves the card: Darner measured 8 frames a second in the
//! place of 29 on an RTX 3080. vkd3d-proton's word `no_upload_hvv` takes the limit away. The other thing that word does, no such memory for plain
//! upload heaps, it does by itself as soon as a program asks for `GPU_UPLOAD` heaps, as this one does where they are to be had.
//!
//! After `wine.rs` of Darner (GPL-3.0-or-later), https://git.gtahub.st/TrustNo1/Darner.

const CONFIG: &str = "VKD3D_CONFIG";
const NO_LIMIT: &str = "no_upload_hvv";
const SWITCH: &str = "LARP_WINE_NO_UPLOAD_HVV";

/// The words with ours among them; `None` if it is there already.
fn with_ours(words: &str) -> Option<String> {
    if words.split([',', ';']).any(|word| word.trim() == NO_LIMIT) {
        return None;
    }
    Some(if words.trim().is_empty() { NO_LIMIT.to_owned() } else { format!("{},{NO_LIMIT}", words.trim().trim_end_matches([',', ';'])) })
}

/// Tells it, before the first device is made. Words the player or a launch script set stay. `LARP_WINE_NO_UPLOAD_HVV=0`: its limit stays.
pub(super) fn tells_vkd3d() {
    if !crate::panels::f1::base::rig::on_wine() || !super::dlss_inputs::says(SWITCH) {
        return;
    }
    if let Some(words) = with_ours(&std::env::var(CONFIG).unwrap_or_default()) {
        tracing::info!("PC renderer: under Wine, no limit for the card's memory the processor writes to: {CONFIG}={words}");
        // SAFETY: this is a program of Windows', under Wine as well, and there `set_var` is safe beside other threads.
        unsafe { std::env::set_var(CONFIG, words) };
    }
}

#[cfg(test)]
mod tests {
    use super::with_ours;

    #[test]
    fn our_word_joins_the_players() {
        assert_eq!(with_ours("").as_deref(), Some("no_upload_hvv"));
        assert_eq!(with_ours("log_memory_budget, ").as_deref(), Some("log_memory_budget,no_upload_hvv"));
        assert_eq!(with_ours("pipeline_library_app_cache,no_descriptor_heap").as_deref(), Some("pipeline_library_app_cache,no_descriptor_heap,no_upload_hvv"));
        assert_eq!(with_ours("fault,no_upload_hvv"), None);
        assert_eq!(with_ours("no_upload_hvv2").as_deref(), Some("no_upload_hvv2,no_upload_hvv"));
    }
}
