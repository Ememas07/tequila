use super::*;

#[test]
fn without_the_join_no_program_is_known() {
    let every: std::collections::BTreeSet<u64> = all().collect();
    assert_eq!((every.len(), all().count()), (160, 160));
    let known = || every.iter().filter(|&&h| cache_tag(h).is_some() && needs_layer_constants(h) && joined(h)).count();
    // Whoever says nothing has them, as the classic version does.
    assert_eq!(known(), 160);
    with_layer_join(false, || {
        assert!(every.iter().all(|&h| cache_tag(h).is_none() && !needs_layer_constants(h) && !joined(h) && !vignette_only(h)));
        assert!(every.iter().all(|&h| has_layer_join(h)));
        with_layer_join(true, || assert_eq!(known(), 160));
        assert_eq!(known(), 0);
        // Another thread is not asked.
        std::thread::scope(|s| assert_eq!(s.spawn(known).join().unwrap(), 160));
    });
    assert_eq!(known(), 160);
    assert!(!has_layer_join(1) && cache_tag(1).is_none());
}

#[test]
fn the_switch_is_put_back_after_a_panic_and_is_no_setting() {
    let before = crate::emit::effective_settings();
    let went = std::panic::catch_unwind(|| with_layer_join(false, || panic!("a program's fault")));
    assert!(went.is_err() && needs_layer_constants(UI_BLIT));
    assert_eq!(with_layer_join(false, crate::emit::effective_settings), before);
}
