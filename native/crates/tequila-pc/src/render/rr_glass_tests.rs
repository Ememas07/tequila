//! The guides of glass, on the card: what a pane says, what leaves the guides as they were, and the copies they are made of.
use super::super::tests::{constants, half, made, number};
use super::*;
use crate::render::testgpu::{Gpu, committed};
use crate::render::textures::Textures;

const PITCH: u32 = 256;
/// (No other test has guides of this size: they are kept from picture to picture.)
const SIZE: [u32; 2] = [32, 24];
const HALF: [u32; 2] = [16, 12];
/// These tests share the textures the module keeps.
static ALONE: Mutex<()> = Mutex::new(());
/// Where it is looked at, near the middle.
const AT: (u32, u32) = (16, 8);

// Facing the camera, and to the right.
const AHEAD: u32 = 0x800 << 12 | 0x800;
const ASIDE: u32 = 0x800 << 12 | 0xfff;
/// Where a pane is two metres away, and what is behind it five.
const PANE: f32 = 0.05;
const SCENE: f32 = 0.02;

fn sixteen(v: f32) -> [u8; 2] {
    (if v == 0.0 { 0 } else { number(v) }).to_le_bytes()
}

fn four(v: [f32; 4]) -> [u8; 8] {
    std::array::from_fn(|i| sixteen(v[i / 2])[i % 2])
}

fn layer_of(facing: u32, rough: u32, depth: f32) -> [u32; 2] {
    [rough << 24 | facing, depth.to_bits()]
}

/// How long the line of sight is where the view is one deep, with the camera of [`constants`].
fn sight((x, y): (u32, u32)) -> f32 {
    let ndc = [(x as f32 + 0.5) / SIZE[0] as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / SIZE[1] as f32 * 2.0];
    ((ndc[0] / 1.5).powi(2) + (ndc[1] / 2.5).powi(2) + 1.0).sqrt()
}

struct Table {
    gpu: Gpu,
    buffer: ID3D12Resource,
}

impl Table {
    fn new(gpu: Gpu) -> Table {
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * SIZE[1]).into(), D3D12_RESOURCE_FLAG_NONE);
        Table { gpu, buffer }
    }

    fn put<const N: usize>(&self, to: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], texel: impl Fn(u32, u32) -> [u8; N]) {
        let mut rows = vec![0u8; (PITCH * size[1]) as usize];
        for y in 0..size[1] {
            for x in 0..size[0] {
                let at = (y * PITCH) as usize + x as usize * N;
                rows[at..at + N].copy_from_slice(&texel(x, y));
            }
        }
        self.gpu.write_buffer(&self.buffer, 0, &rows);
        self.gpu.copy_rows(to, &self.buffer, format, size, PITCH, true);
    }

    fn bytes(&self, from: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], (x, y): (u32, u32), texel: u32) -> Vec<u8> {
        self.gpu.copy_rows(from, &self.buffer, format, size, PITCH, false);
        self.gpu.read_buffer(&self.buffer, (y * PITCH + x * texel).into(), texel.into())
    }

    /// What the four guides have there: colours, what is mirrored head on, the way it faces with how rough it is, and the distance.
    fn read(&self, guides: &Made5, at: (u32, u32)) -> [Vec<f32>; 4] {
        [0, 1, 2, 3].map(|i| {
            let bytes = self.bytes(&guides[i], FORMATS[i], SIZE, at, if i == 3 { 2 } else { 8 });
            bytes.chunks_exact(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
        })
    }
}

/// What the guides have before.
fn before() -> [Vec<f32>; 4] {
    [vec![1.0, 1.0, 1.0, 0.5], vec![0.25, 0.25, 0.25, 1.0], vec![1.0, 0.0, 0.0, 1.0], vec![3.0]]
}

struct Case<'a> {
    layer: &'a dyn Fn(u32, u32) -> [u32; 2],
    /// Of each cell of the grid.
    far: &'a dyn Fn(u32, u32) -> f32,
    whose: &'a dyn Fn(u32, u32) -> u32,
    scene: f32,
    grid: [u32; 2],
    manner: u32,
    owners: bool,
    /// The snapshot's last byte, and its depth.
    water: Option<(u8, f32)>,
    /// The frames before count in full at a pane.
    keeps: bool,
}

/// What the mask has before, of 255.
const BIAS: u8 = 217;

fn plain_pane(_: u32, _: u32) -> [u32; 2] {
    layer_of(AHEAD, 8, PANE)
}

fn ray(_: u32, _: u32) -> u32 {
    0
}

fn ten(_: u32, _: u32) -> f32 {
    10.0
}

const ONE: Case<'static> = Case { layer: &plain_pane, far: &ten, whose: &ray, scene: SCENE, grid: SIZE, manner: 0, owners: true, water: None, keeps: false };

fn view() -> View {
    View::of(&constants(0.0, [0.0; 2], 0.1)).unwrap()
}

/// The guides behind it, and the panes' depth.
fn laid(table: &Table, case: &Case) -> (Made5, Arc<ID3D12Resource>) {
    let device = &table.gpu.device;
    ahead(device);
    let make = |size, format| texture(device, size, format).unwrap();
    let copies = [make(SIZE, KINDS[0]), make(case.grid, KINDS[1]), make(case.grid, KINDS[2])];
    table.put(&copies[0], KINDS[0], SIZE, |x, y| {
        let [a, b] = (case.layer)(x, y).map(u32::to_le_bytes);
        std::array::from_fn::<u8, 8, _>(|i| if i < 4 { a[i] } else { b[i - 4] })
    });
    table.put(&copies[1], KINDS[1], case.grid, |x, y| {
        let [a, b] = sixteen((case.far)(x, y));
        [a, b, 0, 0]
    });
    table.put(&copies[2], KINDS[2], case.grid, |x, y| (case.whose)(x, y).to_le_bytes());
    let depth = make(SIZE, DXGI_FORMAT_R32_FLOAT);
    table.put(&depth, DXGI_FORMAT_R32_FLOAT, SIZE, |_, _| case.scene.to_le_bytes());
    let wet = [make(SIZE, DXGI_FORMAT_R8G8B8A8_UNORM), make(SIZE, DXGI_FORMAT_R32_FLOAT)];
    if let Some((bits, depth)) = case.water {
        table.put(&wet[0], DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, |_, _| [0, 8, 128, bits]);
        table.put(&wet[1], DXGI_FORMAT_R32_FLOAT, SIZE, |_, _| depth.to_le_bytes());
    }
    let guides = FORMATS.map(|format| make(SIZE, format));
    let marks = before();
    for i in 0..3 {
        table.put(&guides[i], FORMATS[i], SIZE, |_, _| four([marks[i][0], marks[i][1], marks[i][2], marks[i][3]]));
    }
    table.put(&guides[3], FORMATS[3], SIZE, |_, _| sixteen(marks[3][0]));
    table.put(&guides[4], FORMATS[4], SIZE, |_, _| [BIAS]);
    let pane = Pane { copies: Arc::new(copies), render: SIZE, grid: case.grid, owners: case.owners };
    let water = case.water.map(|_| ((&wet[0], DXGI_FORMAT_R8G8B8A8_UNORM), (&wet[1], DXGI_FORMAT_R32_FLOAT), 2));
    let mut reflector = None;
    table.gpu.run(|list| {
        turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
        reflector = record(device, &Batch::new(list), &pane, &view(), (&depth, DXGI_FORMAT_R32_FLOAT), water, &guides, case.manner, true, case.keeps);
        turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
    });
    (guides, reflector.expect("the program and its texture"))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 2e-3 * b.abs().max(1.0)
}

#[test]
fn glass_has_guides_of_its_own() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let show = |case: &Case| table.read(&laid(&table, case).0, AT);
    let hit = |case: &Case| show(case)[3][0];

    // No glass, glass behind the surface, and a depth that is no number: all as it was.
    let nothing = |_: u32, _: u32| [0u32, 0];
    let hidden = |_: u32, _: u32| layer_of(AHEAD, 8, 0.01);
    let broken = |_: u32, _: u32| layer_of(AHEAD, 8, f32::NAN);
    for layer in [&nothing as &dyn Fn(u32, u32) -> [u32; 2], &hidden, &broken] {
        assert_eq!(show(&Case { layer, ..ONE }), before());
    }

    // The pane's own; and the distance is told from the surface behind it, three metres along the line of sight.
    let [colours, mirrors, faces, hits] = show(&ONE);
    assert!(faces[0].abs() < 2e-3 && faces[1].abs() < 2e-3 && faces[2] > 0.99 && near(faces[3], 8.0 / 31.0), "{faces:?}");
    assert!(mirrors[0] > 0.01 && mirrors[0] < 0.2 && mirrors[3] == 1.0, "{mirrors:?}");
    assert!(colours[0] > 0.3 && colours[0] < 0.8 && colours[3] == 0.5, "{colours:?}");
    let told = 10.0 - 3.0 * sight(AT);
    assert!((hits[0] - told).abs() < 0.02, "{hits:?} {told}");
    let one = |_: u32, _: u32| 1.0;
    assert!((hit(&Case { far: &one, ..ONE }) - 0.01).abs() < 1e-4, "nearer than the wall behind the pane");
    assert!(near(hit(&Case { scene: 0.0, ..ONE }), 10.0), "nothing is drawn behind it");
    assert!((hit(&Case { manner: AVERAGED, ..ONE }) - told).abs() < 0.02);
    assert_eq!(hit(&Case { manner: NO_DISTANCE, ..ONE }), 64.0);

    // Less than nought is a miss. No number, nothing and no ray are none of the three, and never 0.
    let miss = |_: u32, _: u32| -1.0;
    assert_eq!(hit(&Case { far: &miss, ..ONE }), 65504.0);
    assert!((hit(&Case { far: &miss, manner: AVERAGED, ..ONE }) - 64.0).abs() < 0.1);
    let (none, zero) = (|_: u32, _: u32| f32::NAN, |_: u32, _: u32| 0.0);
    let (no_ray, left_out) = (|_: u32, _: u32| u32::MAX, |_: u32, _: u32| 0xa000_0000);
    for manner in [0, AVERAGED] {
        let case = Case { manner, ..ONE };
        assert_eq!(hit(&Case { far: &none, ..case }), 64.0);
        assert_eq!(hit(&Case { far: &zero, owners: false, ..case }), 64.0);
        assert_eq!(hit(&Case { whose: &no_ray, ..case }), 64.0);
        assert_eq!(hit(&Case { whose: &left_out, ..case }), 64.0);
        // (Without the words the distance alone says it.)
        assert!((hit(&Case { whose: &no_ray, owners: false, ..case }) - told).abs() < 0.02);
    }
    // The engine asks for bit 29 alone.
    let other = |_: u32, _: u32| 0xc000_0000;
    assert!((hit(&Case { whose: &other, ..ONE }) - told).abs() < 0.02);

    // As smooth and as rough as there is: what lies behind a smooth pane counts less.
    let (smooth, rough) = (|_: u32, _: u32| layer_of(AHEAD, 0, PANE), |_: u32, _: u32| layer_of(AHEAD, 31, PANE));
    let (smooth, rough) = (show(&Case { layer: &smooth, ..ONE }), show(&Case { layer: &rough, ..ONE }));
    assert_eq!((smooth[2][3], rough[2][3]), (0.0, 1.0));
    assert!(smooth[0][0] < rough[0][0] && rough[0][0] <= 1.0 && smooth[0][0] > 0.0, "{smooth:?} {rough:?}");
    assert!([&smooth, &rough].iter().all(|g| near(g[3][0], told) || (g[3][0] - told).abs() < 0.02));

    // Water before the pane keeps its guides; behind the pane, or of another frame's turn, it does not.
    assert_eq!(show(&Case { water: Some((0xbf, 0.1)), ..ONE }), before());
    for water in [(0xbf, 0.03), (0x7f, 0.1)] {
        assert!((hit(&Case { water: Some(water), ..ONE }) - told).abs() < 0.02);
    }

    // Where the panes are.
    let left = |x: u32, _: u32| if x < 16 { [0, 0] } else { layer_of(AHEAD, 8, PANE) };
    let (_, reflector) = laid(&table, &Case { layer: &left, ..ONE });
    let depth = |at| f32::from_le_bytes(table.bytes(&reflector, REFLECTOR, SIZE, at, 4).try_into().unwrap());
    assert_eq!([(3, 8), (20, 8)].map(depth), [0.0, PANE]);
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// The mask by how bright the picture is goes at a pane, and nowhere else; and only where that is asked for.
#[test]
fn the_frames_before_count_at_glass_where_that_is_asked_for() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let left = |x: u32, _: u32| if x < 16 { [0, 0] } else { layer_of(AHEAD, 8, PANE) };
    let masks = |case: &Case| {
        let guides = laid(&table, case).0;
        [(3, 8), (20, 8)].map(|at| table.bytes(&guides[4], FORMATS[4], SIZE, at, 1)[0])
    };
    let half = Case { layer: &left, ..ONE };
    assert_eq!(masks(&half), [BIAS; 2], "not asked for");
    assert_eq!(masks(&Case { keeps: true, ..half }), [BIAS, 0]);
    assert_eq!(masks(&Case { keeps: true, scene: 0.0, ..half }), [BIAS, 0], "before the open sky");
    assert_eq!(masks(&Case { keeps: true, water: Some((0xbf, 0.1)), ..half }), [BIAS; 2], "water before the pane");
    assert_eq!(masks(&Case { keeps: true, scene: 0.1, ..half }), [BIAS; 2], "the pane is behind something");
    // All else is the same with it and without.
    let show = |keeps| table.read(&laid(&table, &Case { keeps, ..ONE }).0, AT);
    assert_eq!(show(true), show(false));
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// With one ray for four pixels a neighbour's facing is read where its ray left from, and not so many pixels away as it is cells.
#[test]
fn a_ray_of_glass_counts_for_the_pane_it_left_from() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    // The cell of the pixel has no ray; left of it one went 5 from a pane that faces elsewhere, right of it one 20 from the same pane. The pixels
    // right beside this one face the other way round.
    let far = |x: u32, _: u32| if x == 7 { 5.0 } else { 20.0 };
    let at_first = |x: u32, _: u32| layer_of(if x == 14 || x == 17 { ASIDE } else { AHEAD }, 8, PANE);
    let at_last = |x: u32, y: u32| layer_of(if (x, y) == (15, 9) || (x, y) == (17, 8) { ASIDE } else { AHEAD }, 8, PANE);
    for (bits, layer) in [(0u32, &at_first as &dyn Fn(u32, u32) -> [u32; 2]), (3 << 24, &at_last as &dyn Fn(u32, u32) -> [u32; 2])] {
        let whose = move |x: u32, y: u32| if y == 4 && (x == 7 || x == 9) { bits } else { u32::MAX };
        for manner in [0, AVERAGED] {
            let case = Case { layer, far: &far, whose: &whose, scene: PANE, grid: HALF, manner, ..ONE };
            let hit = table.read(&laid(&table, &case).0, AT)[3][0];
            assert!((hit - 20.0).abs() < 0.05, "bits {bits:x}, manner {manner}: {hit}");
        }
    }
    // Where every neighbour faces elsewhere, the ray of its own cell is still nearer the truth than none.
    let ribs = |x: u32, _: u32| layer_of(if x % 2 == 1 { ASIDE } else { AHEAD }, 8, PANE);
    let whose = |_: u32, _: u32| 1u32 << 24;
    let hit = table.read(&laid(&table, &Case { layer: &ribs, whose: &whose, scene: PANE, grid: HALF, ..ONE }).0, AT)[3][0];
    assert!(near(hit, 10.0), "{hit}");
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn the_copies_are_of_this_picture_or_none() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let device = &table.gpu.device;
    let all = Textures::new(device).unwrap();
    for (n, grid) in [SIZE, HALF].into_iter().enumerate() {
        let object = |i: usize| 0x1000 * (n + 1) + 0x100 * i;
        let (layer, far, whose) = (made(&all, object(1), SIZE, 17, 5), made(&all, object(2), grid, 34, 5), made(&all, object(3), grid, 42, 5));
        assert_eq!(fits(&layer, &far, Some(&whose), SIZE), Ok((grid, true)));
        // Without the words, or with something else in their place, it goes on.
        assert_eq!(fits(&layer, &far, None, SIZE), Ok((grid, false)));
        assert_eq!(fits(&layer, &far, Some(&far), SIZE), Ok((grid, false)));
        assert!(fits(&layer, &far, None, [64, 32]).is_err() && fits(&layer, &whose, None, SIZE).is_err());
        assert!(fits(&made(&all, object(4), SIZE, 34, 5), &far, None, SIZE).is_err());
        assert!(fits(&layer, &made(&all, object(5), [8, 4], 34, 5), None, SIZE).is_err());

        table.put(&layer.resource, KINDS[0], SIZE, |x, y| [x as u8, y as u8, 3, 4, 5, 6, 7, 8]);
        table.put(&far.resource, KINDS[1], grid, |x, y| [x as u8, 0x40, y as u8, 0x41]);
        table.put(&whose.resource, KINDS[2], grid, |x, y| [y as u8, x as u8, 9, 0x80]);
        let ours = place(device, 7, 100, SIZE, grid).unwrap();
        // SAFETY: the textures stay past the run, are at home, and fit.
        table.gpu.run(|list| unsafe { keep(list, &layer.resource, &far.resource, Some(&whose.resource), &ours, SIZE, grid) });
        let last = |size: [u32; 2]| (size[0] - 1, size[1] - 1);
        let ((x, y), (u, v)) = (last(SIZE), last(grid));
        assert_eq!(table.bytes(&ours[0], KINDS[0], SIZE, (x, y), 8), [x as u8, y as u8, 3, 4, 5, 6, 7, 8]);
        assert_eq!(table.bytes(&ours[1], KINDS[1], grid, (u, v), 4), [u as u8, 0x40, v as u8, 0x41]);
        assert_eq!(table.bytes(&ours[2], KINDS[2], grid, (u, v), 4), [v as u8, u as u8, 9, 0x80]);

        // They count for the picture with that depth, of that size, in the frame beside it at the farthest.
        assert!(kept(7, SIZE, 100).is_none(), "nothing was said of them yet");
        note(7, &ours, Some(Note { frame: 100, depth: 7, owners: true }));
        assert_eq!([98, 99, 100, 101, 102].map(|frame| kept(7, SIZE, frame).is_some()), [false, true, true, true, false]);
        assert!(kept(8, SIZE, 100).is_none() && kept(7, [64, 32], 100).is_none());
        assert!(kept(7, SIZE, 100).is_some_and(|p| p.grid == grid && p.owners && Arc::ptr_eq(&p.copies, &ours)));
        forget(8);
        assert!(kept(7, SIZE, 100).is_some(), "it was another view that failed");
        forget(7);
        assert!(kept(7, SIZE, 100).is_none());
    }
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// A mirror or the phone, drawn in the same frame, has copies of its own: of another size or of the same, whether it comes to anything or not.
#[test]
fn another_view_leaves_the_glass_of_the_picture_alone() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let device = &table.gpu.device;
    held(&KEPT).poll(true, true, |_| true);
    assert!(switches::now().view_captures, "the test needs an environment without the switch");
    let view = |depth, frame, render: [u32; 2], mark: u8| {
        let ours = place(device, depth, frame, render, render).unwrap();
        table.put(&ours[0], KINDS[0], render, |_, _| [mark; 8]);
        note(depth, &ours, Some(Note { frame, depth, owners: true }));
        ours
    };
    let mark = |depth, frame, render| kept(depth, render, frame).map(|p| table.bytes(&p.copies[0], KINDS[0], render, (3, 3), 8)[0]);
    view(7, 200, SIZE, 1);
    view(8, 200, HALF, 2);
    assert_eq!((mark(7, 200, SIZE), mark(8, 200, HALF)), (Some(1), Some(2)), "of another size");
    view(9, 200, SIZE, 3);
    assert_eq!((mark(7, 200, SIZE), mark(9, 200, SIZE)), (Some(1), Some(3)), "of the same size, and other pixels");
    // The next frame takes the same textures again.
    let before = Arc::as_ptr(&kept(7, SIZE, 200).unwrap().copies);
    assert_eq!(Arc::as_ptr(&view(7, 201, SIZE, 4)), before);
    let phone = kept(8, HALF, 200).unwrap();
    // A fourth view takes the place that was not used for longest; a picture that has its textures keeps them.
    view(9, 201, SIZE, 5);
    view(10, 202, SIZE, 6);
    assert!(kept(8, HALF, 200).is_none());
    assert_eq!([mark(7, 201, SIZE), mark(9, 201, SIZE), mark(10, 202, SIZE)], [Some(4), Some(5), Some(6)]);
    assert!(held(&KEPT).poll(false, false, |_| true).is_empty(), "the picture still has them");
    assert_eq!(table.bytes(&phone.copies[0], KINDS[0], HALF, (3, 3), 8)[0], 2);
    drop(phone);
    assert_eq!(held(&KEPT).poll(false, false, |_| true).len(), 1);
    // Nothing of any view stays when it is to go.
    let gone: usize = (0..3).map(|_| held(&KEPT).poll(true, true, |_| true).len()).sum();
    assert_eq!(gone, 3);
    assert!(held(&KEPT).of(7).is_none());
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// What there is for a picture of [`SIZE`], as [`find`] would have it, with glass everywhere in its right half.
fn found(table: &Table, all: &Textures, nothing: u64) -> Found {
    let tex = |object, format, flags| made(all, object, SIZE, format, flags);
    let surfaces = [0x100, 0x200, 0x300].map(|object| tex(object, 28, 5));
    let (depth, vectors) = (tex(0x400, 20, 2), tex(0x500, 34, 5));
    table.put(&surfaces[0].resource, DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, |_, _| [255, 255, 255, 0]);
    // (Rough, facing right.)
    table.put(&surfaces[1].resource, DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, |_, _| [0, 255, 15, 128]);
    table.put(&surfaces[2].resource, DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, |_, _| [64, 64, 64, 255]);
    table.put(&depth.resource, DXGI_FORMAT_R32_TYPELESS, SIZE, |_, _| SCENE.to_le_bytes());
    table.put(&vectors.resource, DXGI_FORMAT_R16G16_FLOAT, SIZE, |_, _| [0, 0x42, 0, 0]);
    let copies = [(SIZE, KINDS[0]), (SIZE, KINDS[1]), (SIZE, KINDS[2])].map(|(size, format)| texture(&table.gpu.device, size, format).unwrap());
    table.put(&copies[0], KINDS[0], SIZE, |x, _| {
        let [a, b] = (if x < 16 { [0, 0] } else { layer_of(AHEAD, 8, PANE) }).map(u32::to_le_bytes);
        [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
    });
    table.put(&copies[1], KINDS[1], SIZE, |_, _| [0, 0x49, 0, 0]);
    table.put(&copies[2], KINDS[2], SIZE, |_, _| [0; 4]);
    Found {
        view: Some(view()),
        surfaces,
        mirrored: None,
        guides: OnceLock::new(),
        snapshots: Default::default(),
        glass: Some(Pane { copies: Arc::new(copies), render: SIZE, grid: SIZE, owners: true }),
        layers: Default::default(),
        objects: None,
        nothing,
        vectors,
        current: Some(view()),
        previous: None,
        motion: OnceLock::new(),
        depth,
    }
}

#[test]
fn a_picture_has_the_guides_of_its_glass_but_not_with_raw_rays() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let device = &table.gpu.device;
    let all = Textures::new(device).unwrap();
    let nothing = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: a query.
    let mut found = found(&table, &all, unsafe { nothing.GetGPUVirtualAddress() });
    let color = made(&all, 0x900, SIZE, 26, 5);
    let behind = found.depth.resource.clone();
    let depth = (&behind, DXGI_FORMAT(found.depth.view_format(0, false, 0).unwrap() as i32));
    let mut both = |inverted: bool, raw: bool| {
        let beside = Beside { color: &color, masks: [None, None], planes: [1000.0, 0.1], inverted };
        let run = |found: &Found| {
            let distance = raw.then(|| crate::render::raw::Distance::test_untraced(device, depth, SIZE));
            table.gpu.run(|list| {
                guides_in(device, &Batch::new(list), found, SIZE, &beside, distance, None).unwrap();
            });
            let guides = found.guides.get().unwrap();
            [(3, 8), (24, 8)].map(|at| table.read(guides, at))
        };
        let with = run(&found);
        let glass = found.glass.take();
        let without = run(&found);
        found.glass = glass;
        (with, without)
    };
    let (with, without) = both(true, false);
    assert_eq!(with[0], without[0], "no pane is there");
    assert!(with[1][2][2] > 0.99 && without[1][2][0] > 0.99, "{:?} {:?}", with[1][2], without[1][2]);
    assert!(with[1][0][0] < without[1][0][0] && with[1][3][0] > 0.0);
    // Raw rays have distances of their own, and a depth the other way round is none it knows.
    for (inverted, raw) in [(true, true), (false, false)] {
        let (with, without) = both(inverted, raw);
        assert_eq!(with, without, "inverted {inverted}, raw {raw}");
    }
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// The eye went a metre to the right. What a pane mirrors moves as if it were so far behind the pane as its ray went.
#[test]
fn what_a_pane_mirrors_moves_behind_the_pane() {
    let _alone = held(&ALONE);
    let Some(gpu) = Gpu::get() else { return };
    let table = Table::new(gpu);
    let device = &table.gpu.device;
    super::super::ahead(device).unwrap();
    let all = Textures::new(device).unwrap();
    let nothing = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: a query.
    let mut found = found(&table, &all, unsafe { nothing.GetGPUVirtualAddress() });
    let now = view();
    found.previous = Some((View { eye: [now.eye[0] - 1.0, now.eye[1], now.eye[2]], ..now }, [1.0; 2]));
    let behind = found.depth.resource.clone();
    let depth = (&behind, DXGI_FORMAT(found.depth.view_format(0, false, 0).unwrap() as i32));
    let moved = |case: &Case, told: bool| {
        let (guides, reflector) = laid(&table, case);
        let constants = super::super::words(SIZE, Some(&now), HAS_DEPTH | DEPTH_INVERTED, [0; 2], [0.1, 1000.0]);
        let mut reads = [None; super::super::READS as usize];
        reads[6] = Some(depth);
        let mut movement = None;
        table.gpu.run(|list| {
            movement = reflections::record_motion(device, &Batch::new(list), &found, constants, reads, &guides, told.then_some(&*reflector));
        });
        movement.map(|t| [(3, 8), (24, 8)].map(|at| {
            let bytes = table.bytes(&t, DXGI_FORMAT_R16G16_FLOAT, SIZE, at, 4);
            half(u16::from_le_bytes([bytes[0], bytes[1]]))
        }))
    };
    let right = |rough: u32| move |x: u32, _: u32| if x < 16 { [0, 0] } else { layer_of(AHEAD, rough, PANE) };
    let (smooth, rough) = (right(8), right(31));
    // One and a half times half the width, over how far away it seems.
    let of = |away: f32| 24.0 / away;
    let [title, pane] = moved(&Case { layer: &smooth, ..ONE }, true).unwrap();
    assert_eq!(title, 3.0, "no pane, and nothing is told of the rays there: the title's");
    let expected = of(2.0 + 10.0 / sight((24, 8)));
    assert!((pane - expected).abs() < 0.03, "{pane} {expected}");
    // The sky does not move, and what is too rough to mirror goes by the pane.
    let miss = |_: u32, _: u32| -1.0;
    assert!(moved(&Case { layer: &smooth, far: &miss, ..ONE }, true).unwrap()[1].abs() < 1e-3);
    let still = moved(&Case { layer: &rough, ..ONE }, true).unwrap()[1];
    assert!((still - of(2.0)).abs() < 0.03, "{still}");
    // Nobody says where glass is, and there are no rays of solid things: no motion at all, as before.
    assert!(moved(&Case { layer: &smooth, ..ONE }, false).is_none());
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}
