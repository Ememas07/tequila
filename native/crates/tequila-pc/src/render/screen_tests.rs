//! What the window shows, read back from its buffers, for a window nobody sees.
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};
use windows::core::w;

use super::super::testgpu::{Gpu, committed};
use super::*;

#[test]
fn explicit_vsync_never_allows_tearing() {
    assert_eq!(present_flags(1, true), DXGI_PRESENT(0));
    assert_eq!(present_flags(0, false), DXGI_PRESENT(0));
    assert_eq!(present_flags(0, true), DXGI_PRESENT_ALLOW_TEARING);
}

/// Keeps what the window shows of every frame.
#[derive(Clone, Default)]
struct Every(Arc<Mutex<Vec<Shot>>>);

impl Shots for Every {
    fn wants(&self, _: u64) -> bool {
        true
    }
    fn take(&self, _: u64, shot: Shot) {
        lock(&self.0).push(shot);
    }
}

struct Never;

impl Shots for Never {
    fn wants(&self, _: u64) -> bool {
        false
    }
    fn take(&self, _: u64, _: Shot) {
        unreachable!()
    }
}

fn hidden([width, height]: [u32; 2]) -> Option<usize> {
    // SAFETY: a plain creation, with a class of the system's.
    unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, width as i32, height as i32, None, None, None, None) }
        .ok()
        .map(|w| w.0 as usize)
}

/// A texture of the engine's object `object` with these texels of four bytes.
fn texture(gpu: &Gpu, all: &Textures, object: usize, [width, height]: [u32; 2], format: u32, texel: impl Fn(u32, u32) -> u32) -> Arc<Tex> {
    let tex = all.of(object, &[3, 0, 0, 0, width, 0, height, 1 | 1 << 16, format, 1, 0, 0, 5, 0]).unwrap();
    fill(gpu, &tex.resource, [width, height], format, texel);
    tex
}

fn fill(gpu: &Gpu, into: &ID3D12Resource, [width, height]: [u32; 2], format: u32, texel: impl Fn(u32, u32) -> u32) {
    const PITCH: u32 = 256;
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, u64::from(PITCH * height), D3D12_RESOURCE_FLAG_NONE);
    let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: kind,
        Anonymous: what,
    };
    // SAFETY: rows inside the buffer, a copy of all of them, run before the buffer goes.
    unsafe {
        let mut p = std::ptr::null_mut();
        from.Map(0, None, Some(&mut p)).unwrap();
        for y in 0..height {
            for x in 0..width {
                p.cast::<u8>().add((PITCH * y + 4 * x) as usize).cast::<u32>().write(texel(x, y));
            }
        }
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT(format as i32), Width: width, Height: height, Depth: 1, RowPitch: PITCH },
        };
        let to = place(into, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let of = place(&from, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&to, 0, 0, 0, &of, None));
    }
}

/// How many pictures of [`panels`]' size there were, and the panels now.
static ASKED: Mutex<(u32, Vec<Arc<Pane>>)> = Mutex::new((0, Vec::new()));

/// Panels over pictures of 16 x 8, new ones with every fourth picture; none over others. (Pixels are drawn four at a time: the first one's edges go
/// through such fours.)
fn panels(size: [u32; 2]) -> Vec<Arc<Pane>> {
    if size != [16, 8] {
        return Vec::new();
    }
    let (n, now) = &mut *lock(&ASKED);
    if n.is_multiple_of(4) {
        *now = vec![Arc::new(panel([3, 1], [5, 3], *n)), Arc::new(panel([12, 6], [8, 8], *n))];
    }
    *n += 1;
    // (The first two pictures have none.)
    if *n > 2 { now.clone() } else { Vec::new() }
}

/// A panel whose texels cover nothing, half, all.
fn panel(at: [u32; 2], size: [u32; 2], n: u32) -> Pane {
    let texels = (0..size[0] * size[1]).map(|i| [0, 0x8020_4060, 0xff00_0000 | (n & 63) << 18 | i][i as usize % 3]).collect();
    Pane { at, size, texels }
}

fn plane(object: &usize, colours: u32) -> Plane {
    Plane { token: 0, count: 1, resources: object, part: [0; 2], colours, rest: [0; 7] }
}

fn at(s: &Shot, x: u32, y: u32) -> u32 {
    let i = s.pitch * y as usize + 4 * x as usize;
    u32::from_le_bytes(s.rows[i..i + 4].try_into().unwrap())
}

/// Colours eight bits each, red first.
fn eight(c: u32) -> [i32; 3] {
    [c & 255, c >> 8 & 255, c >> 16 & 255].map(|c| c as i32)
}

fn ten(c: u32) -> [i32; 3] {
    [c & 1023, c >> 10 & 1023, c >> 20 & 1023].map(|c| c as i32)
}

fn near(a: [i32; 3], b: [i32; 3], by: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

#[test]
fn the_window_shows_the_picture_and_the_interface_over_it() {
    shown_by(|| false);
}

/// The same with a queue for the window alone.
#[test]
fn a_window_with_its_own_queue_shows_the_same() {
    shown_by(|| true);
}

/// The window changes over from one queue to the other and back, and nothing is lost.
#[test]
fn a_window_gets_its_own_queue_and_loses_it() {
    static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden, |_| Vec::new()).unwrap();
    lock(&screen.0).apart = || APART.load(std::sync::atomic::Ordering::Relaxed);
    let scene = 0x100usize;
    let _held = texture(&gpu, &textures, scene, [64, 32], 28, |x, y| 0xff00_0000 | x << 8 | y);
    for n in 0..8 {
        APART.store(n / 2 % 2 == 1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: a picture of the test's, there for the call.
        unsafe { screen.show(1, &plane(&scene, 0)) };
        let s = lock(&screen.0);
        assert_eq!((s.presents.is_some(), s.shown), (n / 2 % 2 == 1, n + 1), "{:?}", s.whys);
    }
    assert!(lock(&every.0).iter().all(|shot| at(shot, 40, 20) == 0xff00_2814));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

fn shown_by(apart: fn() -> bool) {
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(every.clone()), hidden, panels).unwrap();
    lock(&screen.0).apart = apart;
    *lock(&ASKED) = (0, Vec::new());
    // (The present draws on the queue itself: what fills the textures has to be there first, as the engine's lists are.)
    let (scene, over, large, unknown) = (0x100usize, 0x200usize, 0x300usize, 0x400usize);
    let picture = |x: u32, y: u32| 0xff00_0000 | x * 15 | y * 30 << 8 | (x ^ y) * 9 << 16;
    // Nothing, half of a colour, all of one.
    let interface = |x: u32, _: u32| [0, 0x8000_4020, 0xff30_60c0, 0][x as usize % 4];
    let _held = [
        texture(&gpu, &textures, scene, [16, 8], 28, picture),
        texture(&gpu, &textures, over, [16, 8], 29, interface),
        texture(&gpu, &textures, large, [32, 24], 24, |x, y| 3 << 30 | x * 33 | y * 40 << 10 | 1023 << 20),
    ];
    // SAFETY: pictures of the test's, there for the calls.
    let show = |planes: &[Plane]| unsafe { screen.show(planes.len() as u32, planes.as_ptr()) };
    show(&[plane(&scene, 0), plane(&over, 0)]);
    show(&[plane(&scene, 0)]);
    show(&[plane(&large, 0)]);
    show(&[plane(&unknown, 0)]);
    show(&[]);
    let shots = lock(&every.0);
    let kinds: Vec<_> = shots.iter().map(|s| (s.size, s.format, s.white)).collect();
    let (eights, tens) = (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM);
    assert_eq!(kinds, [([16, 8], eights, 0.0), ([16, 8], eights, 0.0), ([32, 24], tens, 0.0)], "{}", screen.line());
    for (x, y) in (0..16).flat_map(|x| (0..8).map(move |y| (x, y))) {
        let (under, i) = (eight(picture(x, y)), interface(x, y));
        let left = 1.0 - f64::from(i >> 24) / 255.0;
        let mut want = under;
        want.iter_mut().zip(eight(i)).for_each(|(u, i)| *u = (f64::from(*u) * left).round() as i32 + i);
        assert!(near(eight(at(&shots[0], x, y)), want, 1), "{x} {y}: {:x?} for {want:x?}", at(&shots[0], x, y));
        assert_eq!(at(&shots[1], x, y), picture(x, y), "{x} {y}");
    }
    assert_eq!(ten(at(&shots[2], 31, 23)), [31 * 33, 23 * 40, 1023]);
    // As a picture of eight bits a colour.
    let rows = plain(&shots[2]).unwrap();
    let i = shots[2].pitch * 23 + 4 * 31;
    assert_eq!(rows[i..i + 4], [255, (23.0 * 40.0 / 1023.0 * 255.0f64).round() as u8, 255, 255]);
    drop(shots);
    // Panels of ours lie over both, texel for texel, each picture with its own; what goes beyond the picture is not seen.
    for _ in 0..12 {
        show(&[plane(&scene, 0), plane(&over, 0)]);
    }
    let shots = lock(&every.0);
    for (i, shot) in shots.iter().enumerate().skip(3) {
        // (That many pictures of this size came before: two, and those of this loop.)
        let n = (i as u32 - 1) / 4 * 4;
        for (x, y) in (0..16).flat_map(|x| (0..8).map(move |y| (x, y))) {
            let mut want = eight(at(&shots[0], x, y));
            for (from, size) in [([3, 1], [5, 3]), ([12, 6], [8, 8])] {
                let Some([px, py]) = x.checked_sub(from[0]).zip(y.checked_sub(from[1])).map(|(x, y)| [x, y]).filter(|p| p[0] < size[0] && p[1] < size[1]) else { continue };
                let t = panel(from, size, n).texels[(py * size[0] + px) as usize];
                let left = 1.0 - f64::from(t >> 24) / 255.0;
                let over = [t >> 16 & 255, t >> 8 & 255, t & 255].map(|c| c as i32);
                want.iter_mut().zip(over).for_each(|(w, o)| *w = (f64::from(*w) * left).round() as i32 + o);
            }
            assert!(near(eight(at(shot, x, y)), want, 1), "picture {i}, {x} {y}: {:x} for {want:x?}", at(shot, x, y));
        }
    }
    let sheets = lock(&screen.0).sheets.len();
    assert!(sheets <= 2 * IN_THE_AIR, "{sheets} sheets");
    let line = screen.line();
    assert!(line.contains("15 frames shown, 13 with something laid over") && line.contains("16x8 of format 28"), "{line}");
    assert!(line.contains("nothing was drawn into its picture\": 1"), "{line}");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn presents_go_round_with_few_lists_and_let_go_of_what_they_showed() {
    let Some(gpu) = Gpu::get() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), hidden, |_| Vec::new()).unwrap();
    let (first, second) = (0x100usize, 0x200usize);
    let one = texture(&gpu, &textures, first, [64, 32], 28, |x, y| x * y);
    let two = texture(&gpu, &textures, second, [64, 32], 28, |x, _| x);
    let before = (Arc::strong_count(&one), Arc::strong_count(&two));
    // SAFETY: as above.
    let show = |object: &usize| unsafe { screen.show(1, &raw const *Box::leak(Box::new(plane(object, 0)))) };
    show(&first);
    assert_eq!(Arc::strong_count(&one), before.0 + 1, "the list still reads it, as far as anybody knows");
    for _ in 0..4 * IN_THE_AIR {
        show(&second);
    }
    let s = &mut *lock(&screen.0);
    assert!(s.air.all.len() <= IN_THE_AIR && s.shown == 4 * IN_THE_AIR as u64 + 1, "{} lists, {:?}", s.air.all.len(), s.whys);
    s.settle().unwrap();
    assert!(Arc::strong_count(&two) <= before.1 + IN_THE_AIR);
    assert_eq!(Arc::strong_count(&one), before.0, "its list ran, and was used again");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The present's draw into a target of the test's own, which is read back.
fn drawn(gpu: &Gpu, pass: &mut Pass, size: [u32; 2], format: DXGI_FORMAT, white: f32, under: &Tex, bright: bool, over: Option<&Tex>) -> Shot {
    drawn_on(gpu, pass, Canvas::of(size, None), format, white, under, bright, over)
}

#[allow(clippy::too_many_arguments)]
fn drawn_on(gpu: &Gpu, pass: &mut Pass, canvas: Canvas, format: DXGI_FORMAT, white: f32, under: &Tex, bright: bool, over: Option<&Tex>) -> Shot {
    let size = canvas.size;
    // SAFETY: a target of the test's with its view; lists run before anything goes.
    unsafe {
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size[0].into(),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let device: ID3D12Device10 = gpu.device.cast().unwrap();
        let mut target: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device
            .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_RENDER_TARGET, None, None, None, &mut target)
            .unwrap();
        let target = target.unwrap();
        let views = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
        let views: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&views).unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(&target, None, view);
        let mut read = None;
        let laid = Laid {
            under: Part { texture: &under.resource, format: DXGI_FORMAT(under.format as i32), bright },
            over: over.map(|o| Part { texture: &o.resource, format: DXGI_FORMAT(o.format as i32), bright: false }),
            white,
            shines: SHINES.get(),
        };
        gpu.run(|l| {
            pass.draw(&gpu.device, l, 0, view, canvas, [under.title.width as u32, under.title.height], format, &laid).unwrap();
            barrier(l, &target, Use::Target, Use::CopiedFrom);
            read = Some(read_back(&gpu.device, l, &target).unwrap());
        });
        let (bytes, rows) = read.unwrap();
        Shot { size, format, pitch: rows.RowPitch as usize, rows: mapped(&bytes).unwrap(), white }
    }
}

const PLAIN: Wanted = Wanted { exposure: 0.0, lift: 0.0, scale: 1.0, at_edge: false, radar: true };

/// The radar's corner gets smaller, larger or goes to the edge; the rest of the interface stays where it is.
#[test]
fn the_radar_has_a_size_and_a_place_of_its_own() {
    let Some(gpu) = Gpu::get() else { return };
    const PLANE: [u32; 2] = [64, 36];
    const RADAR: u32 = 0xff20_c040;
    const REST: u32 = 0xff80_1010;
    let textures = Textures::new(&gpu.device).unwrap();
    // The radar fills x 2..10, y 29..34; something else is in the upper right corner.
    let interface = |x: u32, y: u32| match (x, y) {
        (2..10, 29..34) => RADAR,
        (56.., ..8) => REST,
        _ => 0,
    };
    let under = texture(&gpu, &textures, 0x100, PLANE, 28, |_, _| 0xff00_0000);
    let wide = texture(&gpu, &textures, 0x300, [64, 24], 28, |_, _| 0xff00_0000);
    let over = texture(&gpu, &textures, 0x200, PLANE, 28, interface);
    let mut pass = Pass::new(&gpu.device).unwrap();
    let mut look = |under: &Tex, size: [u32; 2], wanted: fn() -> Wanted| {
        pass.wanted = wanted;
        drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, under, false, Some(&over))
    };
    let count = |s: &Shot, c: u32| (0..s.size[0]).flat_map(|x| (0..s.size[1]).map(move |y| (x, y))).filter(|&(x, y)| at(s, x, y) == c).count();
    let shot = look(&under, PLANE, || PLAIN);
    assert_eq!((count(&shot, RADAR), count(&shot, REST)), (40, 64));
    // Half as large, from the lower left corner: x 1..5, y 32.5..35.
    let shot = look(&under, PLANE, || Wanted { scale: 0.5, ..PLAIN });
    assert_eq!((at(&shot, 2, 34), at(&shot, 6, 33), at(&shot, 3, 30)), (RADAR, 0xff00_0000, 0xff00_0000));
    assert_eq!(count(&shot, REST), 64);
    // Half as large again: x 3..15, y 25.5..33.
    let shot = look(&under, PLANE, || Wanted { scale: 1.5, ..PLAIN });
    assert_eq!((at(&shot, 13, 27), at(&shot, 13, 31), at(&shot, 1, 30), count(&shot, REST)), (RADAR, RADAR, 0xff00_0000, 64));
    // No radar: a menu may have something there.
    let shot = look(&under, PLANE, || Wanted { scale: 1.5, radar: false, ..PLAIN });
    assert_eq!(count(&shot, RADAR), 40);
    // On a wider picture the interface keeps its shape in the middle, and the radar goes to the edge if it is to.
    let shot = look(&wide, [64, 24], || PLAIN);
    assert_eq!((at(&shot, 14, 21), at(&shot, 4, 21), at(&shot, 50, 2), at(&shot, 60, 2)), (RADAR, 0xff00_0000, REST, 0xff00_0000));
    let shot = look(&wide, [64, 24], || Wanted { at_edge: true, ..PLAIN });
    assert_eq!((at(&shot, 14, 21), at(&shot, 4, 21), at(&shot, 50, 2)), (0xff00_0000, RADAR, REST));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// A window of another shape has black beside the picture, which stays as it is, and the interface lies on it as before.
#[test]
fn a_canvas_has_black_around_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 8];
    let textures = Textures::new(&gpu.device).unwrap();
    let picture = |x: u32, y: u32| 0xff00_0040 | x * 15 << 8 | y * 30 << 16;
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, picture);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| if x == 3 { 0xff30_60c0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let canvas = Canvas { size: [24, 12], at: [4, 2], picture: SIZE };
    let shot = drawn_on(&gpu, &mut pass, canvas, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for (x, y) in (0..24).flat_map(|x| (0..12).map(move |y| (x, y))) {
        let want = match (x, y) {
            (7, 2..10) => 0xff30_60c0,
            (4..20, 2..10) => picture(x - 4, y - 2),
            _ => 0xff00_0000,
        };
        assert_eq!(at(&shot, x, y), want, "{x} {y}");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn a_window_has_two_to_four_buffers() {
    assert_eq!([None, Some("2"), Some(" 4 "), Some("9"), Some("0"), Some("many")].map(buffers_asked), [3, 2, 4, 4, 2, 3]);
    assert_eq!((buffers_for(None, false), buffers_for(None, true)), (3, 4));
    assert_eq!((buffers_for(Some("3"), true), buffers_for(Some("2"), true)), (3, 2));
}

/// A larger picture than the window is for: a pixel is the mean of what is under it, as light.
#[test]
fn a_larger_picture_is_brought_to_the_window_as_light() {
    let Some(gpu) = Gpu::get() else { return };
    let textures = Textures::new(&gpu.device).unwrap();
    // Black and white in turn; the last columns are one colour.
    let under = texture(&gpu, &textures, 0x100, [24, 12], 28, |x, y| if x >= 18 { 0xff40_8020 } else { [0xff00_0000, 0xffff_ffff][(x + y) as usize % 2] });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let mut look = |size| drawn(&gpu, &mut pass, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, None);
    // Half of the light is 186 of 255, not 128.
    let half = look([12, 6]);
    assert!(near(eight(at(&half, 3, 3)), [186; 3], 1) && at(&half, 11, 5) == 0xff40_8020, "{:x}", at(&half, 3, 3));
    // One and a half: the corner has all of one texel, half of two and a quarter of one.
    let part = look([16, 8]);
    let light = |of: f64| (of.powf(1.0 / 2.2) * 255.0).round() as i32;
    assert!(near(eight(at(&part, 0, 0)), [light(1.0 / 2.25); 3], 1) && at(&part, 15, 7) == 0xff40_8020, "{:x}", at(&part, 0, 0));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The picture gets brighter as light does, on either kind of screen, and what lies over it stays as it is.
#[test]
fn the_picture_is_brighter_under_the_interface() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let grey = |x: u32, _: u32| 0xff00_0000 | (x * 16) * 0x01_0101;
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, grey);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff30_60c0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || Wanted { exposure: 1.0, ..PLAIN };
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for x in 0..16 {
        let want = ((f64::from(x * 16) / 255.0).powf(2.2) * 2.0).min(1.0).powf(1.0 / 2.2) * 255.0;
        assert!(near(eight(at(&shot, x, 2)), [want.round() as i32; 3], 1), "{x}: {:x} for {want}", at(&shot, x, 2));
        assert_eq!(at(&shot, x, 0), 0xff30_60c0, "the interface");
    }
    // White of 100 nits is one of 200.
    let ten_bits = DXGI_FORMAT_R10G10B10A2_UNORM;
    let shot = drawn(&gpu, &mut pass, SIZE, ten_bits, 100.0, &over, false, None);
    let mut twice = Pass::new(&gpu.device).unwrap();
    twice.wanted = || PLAIN;
    let want = drawn(&gpu, &mut twice, SIZE, ten_bits, 200.0, &over, false, None);
    assert!(near(ten(at(&shot, 3, 0)), ten(at(&want, 3, 0)), 1), "{:?} for {:?}", ten(at(&shot, 3, 0)), ten(at(&want, 3, 0)));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// Dark parts get lighter and bright ones do not, nor does the interface, nor anything on a screen in HDR.
#[test]
fn dark_parts_of_the_picture_are_lifted() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 28, |x: u32, _: u32| 0xff00_0000 | (x * 16) * 0x01_0101);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |_, y| if y == 0 { 0xff00_0000 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || Wanted { lift: 0.3, ..PLAIN };
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R8G8B8A8_UNORM, 0.0, &under, false, Some(&over));
    for x in 0..16 {
        let had = f64::from(x * 16) / 255.0;
        let want = (had + 0.3 * (1.0 - 2.0 * had).max(0.0).powi(2)) * 255.0;
        assert!(near(eight(at(&shot, x, 2)), [want.round() as i32; 3], 1), "{x}: {:x} for {want}", at(&shot, x, 2));
        assert_eq!(at(&shot, x, 0), 0xff00_0000, "the interface");
    }
    let mut plain = Pass::new(&gpu.device).unwrap();
    plain.wanted = || PLAIN;
    let ten_bits = DXGI_FORMAT_R10G10B10A2_UNORM;
    let [bright, want] = [&mut pass, &mut plain].map(|p| drawn(&gpu, p, SIZE, ten_bits, 100.0, &under, false, None));
    assert_eq!(bright.rows, want.rows);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

thread_local!(static SHINES: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) });

/// Ten bits to nits.
fn light(c: i32) -> f64 {
    let p = (f64::from(c) / 1023.0).powf(1.0 / 78.84375);
    10000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
}

/// The interface over a picture in HDR as the engine itself lays it: light over light, of which the power 0.65 of its cover is kept back.
#[test]
fn an_interface_is_laid_over_a_bright_picture_as_light() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let scene = |x: u32, y: u32| 3 << 30 | (300 + x * 20) | (300 + y * 100) << 10 | 500 << 20;
    // White, half a grey, black that covers half, nothing.
    let colours = [0xffff_ffffu32, 0x8040_4040, 0x8000_0000, 0];
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, scene);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| *colours.get(x as usize).unwrap_or(&0));
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    SHINES.set(Some(300.0));
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 150.0, &under, true, Some(&over));
    SHINES.set(None);
    for y in 0..4 {
        for (x, c) in colours.iter().enumerate() {
            let own = 300.0 * (f64::from(c & 255) / 255.0).powf(2.2);
            let through = 1.0 - (f64::from(c >> 24) / 255.0).powf(0.65);
            for (got, had) in ten(at(&shot, x as u32, y)).into_iter().zip(ten(scene(x as u32, y))) {
                let want = own + through * light(had);
                assert!((light(got - 2)..=light(got + 2)).contains(&want), "{x} {y}: {} for {want}", light(got));
            }
        }
        assert_eq!(at(&shot, 9, y) & 0x3fff_ffff, scene(9, y) & 0x3fff_ffff, "nothing over it: to the bit");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The screen refused HDR after the engine was told of it: its picture is brought to an ordinary one, dark, middle and bright in their order.
#[test]
fn a_bright_picture_is_shown_on_an_ordinary_screen() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    let textures = Textures::new(&gpu.device).unwrap();
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, |x, _| 3 << 30 | (x * 64) * 0x10_0401);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| if x == 15 { 0xff10_90e0 } else { 0 });
    let mut pass = Pass::new(&gpu.device).unwrap();
    pass.wanted = || PLAIN;
    let shot = drawn(&gpu, &mut pass, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM, 0.0, &under, true, Some(&over));
    let mut before = -1;
    for x in 0..15 {
        let l = light(x * 64) / f64::from(hdr::ORDINARY);
        let l = if l > 0.75 { 1.0 - 0.25 * ((0.75 - l) * 4.0).exp() } else { l };
        let want = (l.powf(1.0 / 2.2) * 1023.0).round() as i32;
        let got = ten(at(&shot, x as u32, 1));
        assert!(near(got, [want; 3], 3), "{x}: {got:?} for {want}");
        assert!(got[0] >= before);
        before = got[0];
    }
    assert!(near(ten(at(&shot, 15, 1)), [0xe0, 0x90, 0x10].map(|c| c * 1023 / 255), 1), "the interface is an ordinary one already");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// On a screen in HDR: the engine's picture is made for it, the interface is not.
#[test]
fn an_interface_for_an_ordinary_screen_is_brought_to_a_bright_one() {
    let Some(gpu) = Gpu::get() else { return };
    const SIZE: [u32; 2] = [16, 4];
    const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;
    let textures = Textures::new(&gpu.device).unwrap();
    let scene = |x: u32, y: u32| 3 << 30 | x * 60 | y * 200 << 10 | 700 << 20;
    // White, grey, colours; one that covers half of what is under it, one that is not there.
    let colours = [0xffff_ffffu32, 0xff80_8080, 0xff10_90e0, 0xffff_0000, 0x8040_2010, 0];
    let under = texture(&gpu, &textures, 0x100, SIZE, 24, scene);
    let over = texture(&gpu, &textures, 0x200, SIZE, 28, |x, _| *colours.get(x as usize).unwrap_or(&0));
    let mut pass = Pass::new(&gpu.device).unwrap();
    // SAFETY: a target of the test's with its view; lists run before anything goes.
    let mut drawn = |white: f32, under: &Tex, bright: bool, over: Option<&Tex>| unsafe {
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIZE[0].into(),
            Height: SIZE[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let device: ID3D12Device10 = gpu.device.cast().unwrap();
        let mut target: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device
            .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_RENDER_TARGET, None, None, None, &mut target)
            .unwrap();
        let target = target.unwrap();
        let views = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
        let views: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&views).unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(&target, None, view);
        let mut read = None;
        gpu.run(|l| {
            let part = |t: &'static ID3D12Resource, format: u32, bright| Part { texture: t, format: DXGI_FORMAT(format as i32), bright };
            // (They outlive the call.)
            let lent = |t: &Tex| std::mem::transmute::<&ID3D12Resource, &'static ID3D12Resource>(&t.resource);
            let laid = Laid { under: part(lent(under), under.format, bright), over: over.map(|o| part(lent(o), o.format, false)), white, shines: None };
            pass.draw(&gpu.device, l, 0, view, Canvas::of(SIZE, None), SIZE, FORMAT, &laid).unwrap();
            barrier(l, &target, Use::Target, Use::CopiedFrom);
            read = Some(read_back(&gpu.device, l, &target).unwrap());
        });
        let (bytes, rows) = read.unwrap();
        Shot { size: SIZE, format: FORMAT, pitch: rows.RowPitch as usize, rows: mapped(&bytes).unwrap(), white }
    };
    // 100 nits are 0.50808 of the scale, in every colour.
    let shot = drawn(100.0, &under, true, Some(&over));
    assert_eq!(ten(at(&shot, 0, 0)), [520; 3], "white");
    // Seen as an ordinary screen shows it, the interface has its own colours again, and the picture is as it was where nothing covers it.
    let seen = plain(&shot).unwrap();
    for (x, c) in colours.iter().enumerate().take(4) {
        let there = u32::from_le_bytes(seen[4 * x..4 * x + 4].try_into().unwrap());
        assert!(near(eight(there), eight(*c), 2), "{x}: {there:x} for {c:x}");
    }
    for y in 0..4 {
        assert_eq!(at(&shot, 5, y) & 0x3fff_ffff, scene(5, y) & 0x3fff_ffff);
        assert_eq!(at(&shot, 15, y) & 0x3fff_ffff, scene(15, y) & 0x3fff_ffff);
    }
    // Half a colour over half of what is under it: what it would be alone, as much of it as covers.
    let nits = |c: f64| {
        let p = (c / 10000.0).powf(0.1593017578125);
        ((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p)).powf(78.84375)
    };
    let covers = 128.0 / 255.0;
    let l = [0x10, 0x20, 0x40].map(|c| (f64::from(c) / 128.0).powf(2.2));
    let wide = [[0.6274039, 0.3292830, 0.0433131], [0.0690973, 0.9195404, 0.0113623], [0.0163914, 0.0880133, 0.8955953]]
        .map(|m| m.iter().zip(l).map(|(m, l)| m * l).sum::<f64>());
    let under_it = ten(scene(4, 2));
    let want: [i32; 3] =
        std::array::from_fn(|i| (nits(wide[i] * 100.0) * covers * 1023.0 + f64::from(under_it[i]) * (1.0 - covers)).round() as i32);
    assert!(near(ten(at(&shot, 4, 2)), want, 2), "{:?} for {want:?}", ten(at(&shot, 4, 2)));
    // A picture that is not made for such a screen (its menus while it starts) is brought there as well.
    let shot = drawn(100.0, &over, false, None);
    assert_eq!(ten(at(&shot, 0, 0)), [520; 3]);
    // And on an ordinary screen nothing is done to anything.
    let shot = drawn(0.0, &under, false, None);
    assert_eq!(at(&shot, 7, 3), scene(7, 3));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The driver's own library makes pictures between ours and the window shows them all, in turn. Only with `TEQUILA_DLSSG=1` (the library stays for the
/// whole process), on a card that has it; `TEQUILA_DLSSG=neural`: of what neural rendering makes of ours; `TEQUILA_DLSSG=fsr`: AMD's library makes
/// them (`LARP_FSR_PATH`: where it is). The last ten come while somebody else's present takes long.
#[test]
fn dlss_makes_pictures_between_those_of_a_window() {
    use super::super::{dlss, generate, neural, nvidia_files};
    let how = std::env::var("TEQUILA_DLSSG").unwrap_or_default();
    let (neural_too, by_amd) = (how == "neural", how == "fsr");
    if how != "1" && !neural_too && !by_amd {
        return;
    }
    const SIZE: [u32; 2] = [1280, 720];
    let gpu = Gpu::get().unwrap();
    if by_amd {
        super::super::fsr::install(&gpu.device);
        // (Nobody chose, and DLSS is not there: it stands in.)
        assert_eq!(generate::asked().1, generate::Generator::Fsr);
    } else {
        println!("{:?}", dlss::prepare(&gpu.device, &nvidia_files::folders()));
    }
    neural::ask(neural_too);
    generate::ask(std::env::var("TEQUILA_DLSSG_EACH").ok().and_then(|n| n.parse().ok()).unwrap_or(1));
    let each = generate::wanted().unwrap();
    assert!(each > 0);
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), hidden, |_| Vec::new()).unwrap();
    let make = |object: usize, format, flags| textures.of(object, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
    let (scene, over) = (0x100usize, 0x200usize);
    let _held = [make(scene, 24, 5), make(over, 28, 5)];
    let (depth, vectors) = (make(0x300, 40, 2), make(0x400, 34, 5));
    let show = |planes: &[Plane]| unsafe { screen.show(planes.len() as u32, planes.as_ptr()) };
    let planes = [plane(&scene, 0), plane(&over, 0)];
    for n in 0..40u64 {
        // (Ten in the middle are a menu's.)
        if !(20..30).contains(&n) {
            let mut inputs = None;
            gpu.run(|l| inputs = generate::copied(l, &depth, &vectors, generate::tests::SAID_LARGE));
            let mut inputs = inputs.unwrap_or_else(|| panic!("{:?}", generate::wanted()));
            inputs.view = Some(generate::tests::view_at(n as f32 * 0.1));
            if neural_too {
                let mut same = None;
                gpu.run(|l| same = neural::copied(l, &depth, &vectors, generate::tests::SAID_LARGE, Some(&inputs.copies)));
                neural::recorded(1 << 40 | n, same.unwrap());
                neural::ran(1 << 40 | n);
            }
            generate::recorded(1 << 40 | n, inputs);
            generate::ran(1 << 40 | n);
        }
        let slow = (n >= 30).then(|| {
            // (As the thread that shows them does it: the turn is taken with the lock, and kept without it.)
            let (s, (has, had)) = (lock(&screen.0), std::sync::mpsc::channel());
            let turn = s.turn.clone();
            let slow = std::thread::spawn(move || {
                let _its = lock(&turn);
                has.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(12));
            });
            had.recv().unwrap();
            assert!(s.turn.try_lock().is_err());
            slow
        });
        show(&planes);
        std::thread::sleep(std::time::Duration::from_millis(20));
        slow.into_iter().for_each(|slow| slow.join().unwrap());
    }
    let shown = frames::with_generated();
    let s = lock(&screen.0);
    assert_eq!(s.beside.is_some(), super::generated::beside() && !by_amd);
    println!("{} of the engine's, {} made, {shown:?} shown in the last second; {:?}", s.shown, s.generated.made(), s.whys);
    // The first of all and the first after the menu have nothing before them; nor has the second, if what makes them took long to be made.
    let made = s.generated.made();
    assert!(s.shown == 40 && [27, 28].contains(&(made / u64::from(each))) && made % u64::from(each) == 0, "{} {made} {:?}", s.shown, s.whys);
    assert!(s.whys.is_empty(), "{:?}", s.whys);
    drop(s);
    if neural_too {
        assert_eq!(neural::tests::state(), ("it works on the picture as shown".to_owned(), 30));
        neural::ask(false);
    }
    // Off: all of it goes, and frames are shown as they are.
    generate::ask(0);
    show(&planes);
    assert_eq!(lock(&screen.0).generated.made(), made);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// Intel's own swap chain stands in for a window's, makes pictures between ours, and goes again. Only with `TEQUILA_XEFG=1`, and `LARP_XESS_PATH` for
/// the folder with `libxess_fg.dll` and `libxell.dll`.
#[test]
fn xess_makes_pictures_between_those_of_a_window() {
    use super::super::{generate, xefg};
    if std::env::var("TEQUILA_XEFG").is_ok_and(|v| v == "1") {
        const SIZE: [u32; 2] = [1280, 720];
        let gpu = Gpu::get().unwrap();
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        // (Shown, but never in front: nothing is generated for a window nobody can see.)
        fn seen([width, height]: [u32; 2]) -> Option<usize> {
            // SAFETY: a plain creation, with a class of the system's.
            unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, width as i32, height as i32, None, None, None, None) }
                .ok()
                .map(|w| w.0 as usize)
        }
        let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(Never), seen, |_| Vec::new()).unwrap();
        let make = |object: usize, format, flags| textures.of(object, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
        // The second in ten bits a colour: the buffers are made anew.
        let (scene, ten, over) = (0x100usize, 0x180usize, 0x200usize);
        let _held = [make(scene, 28, 5), make(ten, 24, 5), make(over, 28, 5)];
        let (depth, vectors) = (make(0x300, 40, 2), make(0x400, 34, 5));
        generate::ask_generator(Some(3));
        let mut n = 0u64;
        let mut frames_of = |scene: &usize, frames: u64, menu: std::ops::Range<u64>| {
            let planes = [plane(scene, 0), plane(&over, 0)];
            for i in 0..frames {
                n += 1;
                if !menu.contains(&i) {
                    let mut inputs = None;
                    gpu.run(|l| inputs = generate::copied(l, &depth, &vectors, generate::tests::SAID_LARGE));
                    if let Some(mut inputs) = inputs {
                        inputs.view = Some(generate::tests::view_at(n as f32 * 0.1));
                        generate::recorded(1 << 41 | n, inputs);
                        generate::ran(1 << 41 | n);
                    }
                }
                unsafe { screen.show(2, planes.as_ptr()) };
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let s = lock(&screen.0);
            (s.chain.as_ref().unwrap().intel.as_ref().map(|i| i.proxy.made()), s.shown, format!("{:?}", s.whys))
        };
        for (round, scene) in [scene, ten].iter().enumerate() {
            generate::ask(1);
            let on = frames_of(scene, 60, 20..30);
            println!("round {round}: {on:?}; {:?}", xefg::why_not());
            // The first of all and the first after the menu have nothing before them.
            assert!(on.0 == Some(48) && xefg::why_not().is_none() && on.2 == "{}", "{on:?}");
            // Off: the window has ordinary buffers again.
            generate::ask(0);
            let off = frames_of(scene, 5, 0..0);
            println!("round {round}, off: {off:?}");
            assert!(off.0.is_none() && off.2 == "{}", "{off:?}");
        }
        // From one format to another while it is on.
        generate::ask(1);
        frames_of(&scene, 20, 0..0);
        let on = frames_of(&ten, 60, 0..0);
        assert!(on.0 == Some(59) && on.2 == "{}", "{on:?}");
        generate::ask(0);
        generate::ask_generator(None);
        frames_of(&scene, 1, 0..0);
        assert!(xefg::why_not().is_none(), "{:?}", xefg::why_not());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}

#[test]
fn a_photo_in_hdr_keeps_what_is_brighter_than_white() {
    // 100, 400 and 1000 nits, as the scale has them; white is 100.
    let greys = [520u32, 668, 769].map(|c| (c << 20 | c << 10 | c).to_le_bytes()).concat();
    let shot = Shot { size: [3, 1], format: DXGI_FORMAT_R10G10B10A2_UNORM, pitch: 12, rows: greys, white: 100.0 };
    let of = |bend| Asked::texels(&shot, bend).unwrap().1.chunks(3).map(|t| t[0]).collect::<Vec<_>>();
    assert!(of(false).iter().all(|&c| c >= 254), "all of it white");
    let bent = of(true);
    assert!(bent[0] > 200 && bent[0] < bent[1] && bent[1] < bent[2] && bent[2] < 255, "{bent:?}");
}
