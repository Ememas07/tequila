//! The pixel programs of the game's own files, translated with their samplers taken as each texture asks (`emit::with_samplers_by_texture`) and without.
//!
//! Here, not in `src/`: `lib.rs` is part of what the maker is known by, and a test in `larp-shader` cannot read the game's files.
use larp_pack::{Card, Tight, hash, of_game, program, set_card};
use larp_shader::emit::validator::Validator;
use larp_shader::emit::{SAMPLERS_BARE_FROM, overridden_pixels, translate, with_samplers_by_texture};

/// Every fortieth container of the game. What samples with a sampler of the heap goes by the texture, is valid, and is what a pack gets; those with
/// a hand-written one of ours come out as before.
/// `TEQUILA_TEST_GAME`: the folder with the game's files. Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "reads the game's files (TEQUILA_TEST_GAME)"]
fn pixel_programs_ask_the_texture_which_sampler_they_take() {
    let game = std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME says where the game is");
    let card = Card { nvidia: true, lanes: 32, half: true, ..Card::default() };
    set_card(card);
    let all = of_game(game.as_ref(), 4).expect("the game's files");
    let tight = Tight::of(all.iter().map(|c| &c.1[..]), card);
    let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
    let (mut asked, mut same, mut kept) = (0, 0, 0);
    for (n, (h, container)) in all.iter().enumerate() {
        let ours = overridden_pixels(*h);
        if n % 40 != 0 && !ours {
            continue;
        }
        let of = |on| with_samplers_by_texture(on, || translate(container));
        let (Ok(before), Ok(mut now)) = (of(false), of(true)) else { continue };
        if ours {
            assert_eq!(before.dxil, now.dxil, "{h:016x} has one of ours, written for the old bindings");
            kept += 1;
        } else if before.dxil == now.dxil {
            same += 1;
        } else {
            asked += 1;
            if let Some(v) = &mut validator {
                v.validate(&mut now.dxil).unwrap_or_else(|e| panic!("{h:016x}: {e}"));
            }
        }
    }
    println!("{asked} ask the texture, {same} do not sample so, {kept} have one of ours; the set lies {SAMPLERS_BARE_FROM} on");
    assert!(asked > 100 && kept > 30, "{asked} {kept}");
    // And the pack's maker asks for it.
    let (h, container) = all.iter().find(|(h, c)| !overridden_pixels(*h) && with_samplers_by_texture(false, || translate(c)).is_ok_and(|b| with_samplers_by_texture(true, || translate(c)).is_ok_and(|n| n.dxil != b.dxil))).unwrap();
    assert_eq!(hash(container), *h);
    let before = with_samplers_by_texture(false, || translate(container)).unwrap().dxil;
    let made = program(*h, container, &tight);
    assert!(made.iter().flatten().any(|m| m.form == larp_pack::USUAL) && made.iter().flatten().all(|m| m.code != before), "{h:016x} goes into the pack as it was");
}
