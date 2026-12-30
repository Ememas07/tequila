// SPDX-License-Identifier: GPL-3.0-or-later
// PengVIn 0.3.3 (868b0c8, external/fog), adapted for Direct3D 12 by TrustNo1 in Darner (3392ea7e).
//! Reconstruct a striped fog texture through the recorder, then read it from the next dispatch.
use super::super::super::records;
use super::super::super::smooth::tests::{ONE, available, clean, direction, no_double_glass_yet, red};
use super::*;
use crate::panels::f1::base::at_once;

const SCENE: u8 = 0;
const PASS: u8 = 1;

/// Light in stripes: one column in four is four times as bright.
const FOG: &str =
    "RWTexture2D<uint> light : register(u0, space2); RWTexture2D<float4> clear : register(u1, space2); RWTexture2D<float> far : register(u2, space2);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
        bool fresh = p.x % 4 == 1; light[p] = fresh ? 0x90000100 | 256 << 9 | 256 << 18 : 0x80000100 | 256 << 9 | 256 << 18;
        clear[p] = float4(fresh ? 0.25 : 0.75, 0, 0, 1); far[p] = 5; }";
const SHOWS: &str = "Texture2D<uint> whole : register(t0, space2); Texture2D<float4> flat : register(t1, space2); RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { uint at = 32 * (p.y * 8 + p.x); o.Store(at, whole[p]); o.Store4(at + 16, asuint(flat[p])); }";

struct Step {
    d: Desk,
    programs: [usize; 3],
    pictures: [usize; 3],
}

impl Step {
    fn new() -> Option<Step> {
        let step = compiled("cs_6_0", FOG)?;
        let shows = compiled("cs_6_0", SHOWS)?;
        // Tiled reconstruction shifts light, transmittance and depth one entry forward.
        let written = Data { uavs: vec![[0, 1, 22, 2], [1, 1, 25, 2], [2, 1, 30, 2]], ..Data::of(COMPUTE) };
        let shown = Data { roots: [vec![], vec![], vec![4]], srvs: vec![[0, 0, 0, 2], [1, 0, 1, 2]], ..Data::of(COMPUTE) };
        let all = [
            (0x982f_3ccc_d5c0_4294, 3, 0, written.written(), step.clone()),
            (0xd997_8c76_c746_d809, 3, 0, written.written(), step),
            (0x60, 3, 0, shown.written(), shows),
        ];
        let objects = all.each_ref().map(|p| Object { programs: vec![(5, p.0)], parts: vec![] });
        let mut d = Desk::new("fog", &all, &objects)?;
        let mut pictures = [0; 3];
        for (i, format) in [42, 24, 41].into_iter().enumerate() {
            let object = api::plain([3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, format, 1, 0, 0, UNORDERED, 0], 0);
            for unordered in [false, true] {
                let slot = 40 + 2 * i as u32 + u32::from(unordered);
                let words = if unordered { [format, 4, 0, 0, 0, 0, 0, 0, 0, 0] } else { [format, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0] };
                put(d.record(slot), records::of_object(unordered, Name::of(object), Some(&words), 0).unwrap());
                // SAFETY: the record written above.
                unsafe { d.r.views.record(slot, d.record(slot) as u64) };
                d.bind(usize::from(unordered), 2 * i, d.record(slot));
            }
            d.rec.first_use(object, [0xffff; 3], true);
            pictures[i] = object;
        }
        let scene = d.layout(2, &[(16, 0), (18, 1)], &[], &[]);
        let pass = d.layout(40, &[(4, 15)], &[(0, 22), (2, 25), (4, 30)], &[]);
        let programs = [1usize, 2, 3].map(|object| {
            let p = d.m.take(0x130);
            put(p + 0xe8, [scene, pass]);
            put(p + 0x108, [SCENE, PASS, 0xff, 0xff]);
            put(p + 0x112, [4u8, 1]);
            put(p + 0x120, object);
            p
        });
        d.set(Pipe::Compute.values().3, RESULTS);
        Some(Step { d, programs, pictures })
    }

    fn run(&mut self, program: usize) {
        self.d.set(at::PROGRAM, self.programs[program]);
        self.d.raise(engine::table_bits(0) | engine::table_bits(1));
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { self.d.rec.dispatch([1, 1, 1], None) };
    }

    /// Read one row of the output through a separate engine program.
    fn row(&mut self, program: usize) -> Vec<(u32, f32)> {
        self.run(program);
        for (slot, i) in [(16, 0), (18, 1)] {
            self.d.bind(0, slot, self.d.record(40 + 2 * i as u32));
            self.d.rec.texture_barrier([3, 6], self.pictures[i], [u32::MAX, 0, 0, 0, 0, 0]);
        }
        self.run(2);
        let all = self.d.results(8 * 64);
        for i in [0, 1] {
            self.d.rec.texture_barrier([6, 3], self.pictures[i], [u32::MAX, 0, 0, 0, 0, 0]);
        }
        (0..8).map(|x| 8 * (4 * 8 + x)).map(|at| (all[at], f32::from_bits(all[at + 4]))).collect()
    }
}

#[test]
fn fog_is_evened_out_behind_the_step_that_makes_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut step) = available(Step::new()) else { return };
    assert_eq!(at_once::now("fog_filter"), Some("0"));
    let original = step.row(0);
    assert_eq!(step.d.count(|c| &c.lists), 1, "off keeps both dispatches in the engine list");
    assert!((0..8).all(|x| (red(original[x].0) - if x % 4 == 1 { 4.0 } else { 1.0 }).abs() < 0.01), "{original:x?}");

    assert!(at_once::set("fog_filter", "1"));
    let row = step.row(0);
    assert_eq!(step.d.count(|c| &c.lists), 4, "the filter runs in its own list between the two dispatches");
    let other = step.row(1);
    assert!(at_once::set("fog_filter", "0"));
    // (The picture ends at x = 7: the first round repeats that point, and the second carries it on to x = 5.)
    assert!((2..5).all(|x| (red(row[x].0) - 1.75).abs() < 0.01 && (row[x].1 - 0.625).abs() < 0.002), "{row:x?}");
    assert_eq!(other, original, "the earlier tile pass must stay untouched");
    assert_eq!(step.row(0), original, "switching off restores the engine's output");
    assert_eq!(step.d.count(|c| &c.lists), 6, "no extra lists for the earlier pass or after switching off");
    assert_eq!(step.d.count(|c| &c.dispatches), 8);
    assert_eq!(step.d.count(|c| &c.left_out), 0);
    clean(&step.d.gpu);
    assert!(step.d.r.whys.lock().unwrap().is_empty(), "{}", step.d.r.line());
}

/// The layer of glass is another table's than that of the dispatch before, and the engine's step reads what ours made of it.
#[test]
fn double_glass_is_made_one_before_the_engine_chooses_its_rays() {
    const DRAWS: usize = 0;
    const CHOOSES: usize = 1;
    const SHOWS: &str = "Texture2D<uint2> layer : register(t0, space2); RWByteAddressBuffer o : register(u4, space1);
        [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { o.Store2(8 * (p.y * 16 + p.x), layer[p]); }";
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    no_double_glass_yet();
    let [front, behind] = [0.4f32, 0.409].map(|by| direction([by.sin(), 0.3, -by.cos()]));
    let draws = format!(
        "RWTexture2D<uint2> layer : register(u0, space2);
        [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {{ layer[p] = uint2((p.x + p.y) % 2 ? {front}u : {behind}u, asuint(0.01f)); }}"
    );
    let made = compiled("cs_6_0", &draws).and_then(|draws| {
        let shows = compiled("cs_6_0", SHOWS)?;
        let written = Data { uavs: vec![[0, 1, 22, 2]], ..Data::of(COMPUTE) };
        let shown = Data { roots: [vec![], vec![], vec![4]], srvs: vec![[0, 0, 117, 2]], ..Data::of(COMPUTE) };
        let all = [(0x61, 3, 0, written.written(), draws), (0xd2b1_69b8_2f67_ec5b, 3, 0, shown.written(), shows)];
        let objects = all.each_ref().map(|p| Object { programs: vec![(5, p.0)], parts: vec![] });
        Desk::new("glass", &all, &objects)
    });
    let Some(mut d) = available(made) else { return };
    let object = api::plain([3, 0, 0, 0, 16, 0, 8, 1 | 1 << 16, 17, 1, 0, 0, UNORDERED, 0], 0);
    for unordered in [false, true] {
        let slot = 40 + u32::from(unordered);
        let words = if unordered { [17, 4, 0, 0, 0, 0, 0, 0, 0, 0] } else { [17, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0] };
        put(d.record(slot), records::of_object(unordered, Name::of(object), Some(&words), 0).unwrap());
        // SAFETY: the record written above.
        unsafe { d.r.views.record(slot, d.record(slot) as u64) };
        d.bind(usize::from(unordered), if unordered { 0 } else { 16 }, d.record(slot));
    }
    d.rec.first_use(object, [0xffff; 3], true);
    let pass = d.layout(40, &[], &[(0, 22)], &[]);
    let scenes = [d.layout(2, &[(18, 1)], &[], &[]), d.layout(118, &[(16, 117)], &[], &[])];
    let programs = [0usize, 1].map(|n| {
        let p = d.m.take(0x130);
        put(p + 0xe8, [scenes[n], pass]);
        put(p + 0x108, [SCENE, PASS, 0xff, 0xff]);
        put(p + 0x112, [4u8, 1]);
        put(p + 0x120, n + 1);
        p
    });
    d.set(Pipe::Compute.values().3, RESULTS);
    let both = std::collections::BTreeSet::from([front, behind]);
    for frame in 0..2u32 {
        for program in [DRAWS, CHOOSES] {
            if program == CHOOSES {
                d.rec.texture_barrier([3, 6], object, [u32::MAX, 0, 0, 0, 0, 0]);
            }
            d.set(at::PROGRAM, programs[program]);
            d.raise(engine::table_bits(0) | engine::table_bits(1));
            // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
            unsafe { d.rec.dispatch([2, 1, 1], None) };
        }
        let all = d.results(2 * 16 * 8);
        d.rec.texture_barrier([6, 3], object, [u32::MAX, 0, 0, 0, 0, 0]);
        let ways: std::collections::BTreeSet<u32> = (1..7).flat_map(|y| (1..15).map(move |x| 2 * (y * 16 + x))).map(|at| all[at]).collect();
        if frame == 0 {
            assert_eq!(ways, both, "the first look only finds it");
        } else {
            assert!(ways.len() == 1 && ways.is_subset(&both), "{ways:x?}");
        }
        assert!((0..16 * 8).all(|i| f32::from_bits(all[2 * i + 1]) == 0.01), "the depth stays");
        assert_eq!(d.count(|c| &c.lists), 3 * (u64::from(frame) + 1), "ours is in a list of its own between the two dispatches");
    }
    assert_eq!((d.count(|c| &c.dispatches), d.count(|c| &c.left_out)), (4, 0));
    no_double_glass_yet();
    clean(&d.gpu);
    assert!(d.r.whys.lock().unwrap().is_empty(), "{}", d.r.line());
}
