//! What the translator and the native version have to agree on for textures the engine wants without its upscaler's sharpness
//! (`emit::with_samplers_by_texture`).
//!
//! Here, not in `src/`: the files there are among `larp_shader::sources`, and a test added to one would change the key of every kept translation.

use larp_shader::emit::{SAMPLERS_BARE_FROM, SHIFT_PACK_SHIFT, TABLE_SLOT_MASK, overridden_pixels};

fn renderers(file: &str) -> String {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native/crates/tequila-pc/src/render").join(file);
    std::fs::read_to_string(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()))
}

/// The hashes behind `before` in `text`.
fn hashes(text: &str, before: &str) -> Vec<u64> {
    text.split(before)
        .skip(1)
        .filter_map(|t| {
            let digits: String = t.chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
            u64::from_str_radix(&digits, 16).ok()
        })
        .collect()
}

/// A hand-written program of the native version is taken only for a translation with the bindings it was written for, and is refused without a word
/// otherwise. So the translation of each binds what it did.
#[test]
fn every_pixel_program_with_one_of_ours_keeps_its_bindings() {
    let pack = renderers("pack.rs");
    let rows: Vec<&str> = pack.lines().filter(|l| l.contains("BuiltinNative { hash:") && (l.contains("Stage::Pixel,") || l.contains("Stage::Quad,"))).collect();
    let mut ours = hashes(&rows.join("\n"), "BuiltinNative { hash: 0x");
    ours.extend(hashes(&renderers("pack/night.rs"), "PASS: u64 = 0x"));
    ours.sort_unstable();
    ours.dedup();
    assert!(ours.len() > 30);
    let without: Vec<String> = ours.into_iter().filter(|&hash| !overridden_pixels(hash)).map(|hash| format!("{hash:016x}")).collect();
    assert!(without.is_empty(), "to be put into OVERRIDDEN_PIXELS (`emit/by_hash.rs`): {without:?}");
}

/// The set of samplers lies where the translations look for it, and the mark is the bit they take.
#[test]
fn the_samplers_and_the_mark_are_where_the_translations_look() {
    let views = renderers("views.rs");
    assert!(views.contains(&format!("\nconst BARE: u32 = {SAMPLERS_BARE_FROM};")));
    // Four bytes, as the list of shifts has them, are one dword in the word of a table.
    assert!(views.contains("\nconst BARE_MARK: u32 = 4;") && views.contains("self.shift(slot) << 28"));
    assert_eq!((SHIFT_PACK_SHIFT, 1 << SHIFT_PACK_SHIFT & TABLE_SLOT_MASK), (28, 0));
}
