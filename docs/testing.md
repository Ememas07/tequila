# Reading test results

What to do when a test fails that your change has nothing to do with. Measured on v1.1.0 (`156812b6`) on 31 December 2026: Windows 11 in Portuguese, RTX 4070 Ti, `dxc` 1.9.2602.17 in the folder of Windows SDK 10.0.26100.0, debug builds. Another card, driver or language can give other results: compare with an unchanged `main` on the same PC before you blame a change, and correct this page when it no longer fits.

## In short

1. Run the suites one after another, with nothing else on the graphics card.
2. Run each test that failed again, alone. One that passes alone depends on what ran beside it; look for it below.
3. A test that fails alone too: run it on an unchanged `main`. If it fails there, it is not yours.
4. Report both: what failed in the whole run, and what failed alone.

```powershell
# One test alone (in native\ for Native's crates). The name is the whole path that the failure shows.
cargo test --locked -p tequila-pc --lib -- --exact render::space::tests::a_name --test-threads=1
```

For `tequila-pc`, [PC_SYSTEM.md](../native/docs/PC_SYSTEM.md) gives the way to run everything: `--release` and `--test-threads=1`. In a debug build with one thread for each processor, 10 to 20 tests failed in every whole run here.

## Counting

- **Take the last `test result` line of a test program.** Some tests start the program again for themselves, and its line `1 passed` is in the log too. The launcher's backend has two of those: adding up all lines gives two tests too many.
- **A program that ends early has no result line.** With `exit code: 0xc0000005, STATUS_ACCESS_VIOLATION` the tests that had not run yet are missing, and are not passed. Compare with the list: `<test program> --list`.
- A test that has to panic ends in `- should panic ... ok`. A search for `<name> ... ok` misses it.
- `--no-fail-fast` lets the other programs run after one has failed.
- Root, `native/` and `launcher/src-tauri/` are three workspaces. `cargo test` in one tests nothing of the others.

## Fail alone too

| Test | Where | Cause | What to do |
| --- | --- | --- | --- |
| `pipeline_keys`, `translation_inputs`, `replacement_inputs` | `crates/larp-gpu/tests/v072_cache_compat.rs` | They compare sources with digests of an earlier version, and the sources have changed since | Known. Whoever makes a release decides on new digests. Do not change them to make the test pass |
| `shipped_replacements` | The same file | `target/shader-replace` is missing. Building `larp` makes it | Build `larp` first, or leave it out: `-- --skip shipped_replacements`. Not tried here after a build |

These failed on v1.1.0 as well, and are corrected together with this page:

| Test | Cause |
| --- | --- |
| `autosave_line_shows_local_time_and_elapsed_minutes` (`tequila-pc`) | It expected English, and the text is in the language of Windows. With `LARP_LANGUAGE=en` it passed |
| `a_card_of_6_gb_does_not_go_over_what_windows_gives_it_however_calm` (`tequila-pc`) | Since `b00bc90b` the margin depends on the card found. The test did not say that it is about one with 6 GB |
| `the_quad_masks_program_is_its_sources_signed_and_takes_the_position_alone` (`tequila-pc`) | It compared bytes. The tracked file is from `dxc` 1.8.2502.11, and the SDK's folder keeps its number when a newer one comes. The instructions are the same |
| `no_thread_stays_open_or_stopped` (`tequila-pc`; failed only beside others) | It counts the handles of the whole process, and other tests open hundreds meanwhile |
| Two in `launcher/tests/locales-v090.test.mjs` | With `core.autocrlf=true` Git wrote CRLF, and the test wants LF |

Files that Git wrote with CRLF before stay as they are after an update. Commit your changes, delete the files in `launcher/src/locales/tequila` and get them back with `git checkout -- launcher/src/locales/tequila`.

## Fail only beside others

### `tequila-pc`: the device is gone

Many tests of `render::` fail at once with `0x887A0005` (device removed), at a buffer, a fence or an allocator. It is one failure, not many: Direct3D 12 gives a process one device for each card, so when it goes, all tests that use it at that moment fail. `D3D12 device for UI brightness test` (`reno4_game_ui_white_is_independent_of_the_scene`) came in the same runs.

- `render::renewed::light::*` is hit most: ten or eleven of its tests failed in five of six whole runs, one run for each of six branches.
- All of them passed alone, within three tries.
- It also happens with no other suite beside it. With `--test-threads=4`, `render::` had 6 and 7 failures in two runs, where a whole run has 10 to 20. With `--test-threads=1` it did not happen in 280 seconds; the debug build was not through by then.
- **Which test makes the device go is not known.** In one run the reason was `0x887A0001` (invalid call). `TEQUILA_D3D_DEBUG=1` switches on the debug layer for these tests, and is the next thing to try.

### `tequila-pc`: the whole program stands still

In 3 of 6 runs in a row, 16 to 32 tests of `render::` stood still (`has been running for over 60 seconds`). They were stopped after 80 to 130 seconds; a usual run takes about 50. In 7 runs earlier that day it did not happen. End the program and run it again.

The cause is not known. Tests that stop the threads of the process for a moment (`engine::update_profile`, `render::looks`, `render::hitch_chain`) were suspected, but it also happened without them.

### `larp-gpu`: `rt::prebuilt_tests`

16 or 23 tests fail together. **Only the first one counts**: the others show `PoisonError`, since they wait for a lock that it held when it failed. The first was one of these three:

- `a_recording_holds_the_old_slab_through_stale_table_retirement`
- `an_old_reader_keeps_the_old_lease_until_it_is_dropped`
- `a_replayed_copy_list_lands_once`

Each of them saw memory still held that should have been let go. The group passed in 10 of 10 runs alone, and all of `rt::` in 8 of 8, so something outside `rt.rs` that runs meanwhile has a part in it. What it is, is not known. It happens on an unchanged `main` too.

### Access violations

The test programs of `larp-gpu` and `tequila-pc` sometimes end with `0xc0000005`, on an unchanged `main` too (`larp-gpu`, before v1.1.0: 3 of 10 runs). The cause is not known. Run the program again; see "Counting" for what was left out.

### Others

| Test | Seen |
| --- | --- |
| `cold_keep_hands_off_only_temporary_states_after_copying_their_blobs` | Fixed: it compared the bytes of two blobs of one state, of which NVIDIA's driver leaves four as the memory was, with a checksum over them. It now asks Direct3D whose a blob is. Before, on v1.1.0: 7 of 10 alone |
| `many_rows_at_once_lie_where_they_should_and_go_again` | A worker thread had not come far enough yet. 3 of 6 |
| `fast_startup_auto_claim_binds_free_pad_once_without_a_press` (`tequila-input`) | 2 of 6 |
| `the_longest_wait_for_the_card_counts` | Reads a value that is one for the whole process. 1 of 6 |

## The launcher

- `npm run locales:template` writes hundreds of keys that the tracked `en.template.json` does not have. For a small change, add your own keys by hand, in sorted order.
- `launcher/src/locales/tequila/` has LF; most files in `launcher/src/locales/` have CRLF. Keep each as it is.
- A text that all languages have at the same place conflicts between two branches that both add one. Keep the lines of both.
