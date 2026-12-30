//! Water on surfaces and the haze before them, on the card: what the guides say with either, and that without any they stay bit for bit.
use super::super::tests::{constants, half, made, number};
use super::*;
use crate::render::testgpu::{Gpu, committed};
use crate::render::textures::Textures;

const PITCH: u32 = 256;
const SIZE: [u32; 2] = [32, 24];
/// Facing the camera, in the 24 bits of the surfaces' targets.
const AHEAD: [u8; 3] = [0, 8, 128];
/// Five metres away with the camera of [`constants`].
const DEPTH: f32 = 0.02;

struct Table {
    gpu: Gpu,
    buffer: ID3D12Resource,
}

impl Table {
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

    /// What the four guides have there.
    fn read(&self, guides: &Made5, (x, y): (u32, u32)) -> [Vec<f32>; 4] {
        [0, 1, 2, 3].map(|i| {
            let texel = if i == 3 { 2 } else { 8 };
            self.gpu.copy_rows(&guides[i], &self.buffer, FORMATS[i], SIZE, PITCH, false);
            let bytes = self.gpu.read_buffer(&self.buffer, (y * PITCH + x * texel).into(), texel.into());
            bytes.chunks_exact(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
        })
    }
}

fn four(v: [f32; 4]) -> [u8; 8] {
    let bits = v.map(|v| (if v == 0.0 { 0 } else { number(v) }).to_le_bytes());
    std::array::from_fn(|i| bits[i / 2][i % 2])
}

fn table() -> Option<Table> {
    let gpu = Gpu::get()?;
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * 64).into(), D3D12_RESOURCE_FLAG_NONE);
    Some(Table { gpu, buffer })
}

/// Rough ground that faces right: dry in the first eight columns, under water in the next, a quarter wet and a tenth wet behind those. Smoother from row 8 on, skin from row 12 on.
fn laid(table: &Table, layers: &Layers) -> Made5 {
    let device = &table.gpu.device;
    let make = |format| texture(device, SIZE, format).unwrap();
    let rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    let (facing, colour, depth) = (make(rgba), make(rgba), make(DXGI_FORMAT_R32_FLOAT));
    table.put(&facing, rgba, SIZE, |_, y| [if y < 8 { 0 } else { 191 }, 255, 15, 128]);
    table.put(&colour, rgba, SIZE, |_, y| [128, 128, 128, if y < 12 { 2 } else { 19 }]);
    table.put(&depth, DXGI_FORMAT_R32_FLOAT, SIZE, |_, _| DEPTH.to_le_bytes());
    let guides = FORMATS.map(make);
    for (i, mark) in [[1.0, 1.0, 1.0, 0.5], [0.25, 0.25, 0.25, 1.0], [1.0, 0.0, 0.0, 1.0]].into_iter().enumerate() {
        table.put(&guides[i], FORMATS[i], SIZE, |_, _| four(mark));
    }
    table.put(&guides[3], FORMATS[3], SIZE, |_, _| number(64.0).to_le_bytes());
    let far = Mirrored { texture: Arc::new(make(DXGI_FORMAT_R16_FLOAT)), format: DXGI_FORMAT_R16_FLOAT, size: SIZE, kind: Kind::Distance };
    table.put(&far.texture, far.format, SIZE, |_, _| number(8.0).to_le_bytes());
    let under = Under {
        render: SIZE,
        facing: (&facing, rgba),
        colour: (&colour, rgba),
        depth: (&depth, DXGI_FORMAT_R32_FLOAT),
        water: None,
        distance: Some(&far),
        reach: [0.36, 0.48],
    };
    let view = View::of(&constants(0.0, [0.0; 2], 0.1)).unwrap();
    table.gpu.run(|list| {
        turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
        into_guides(device, &Batch::new(list), layers, &under, &view, &guides);
        turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
    });
    guides
}

const BEFORE: [&[f32]; 4] = [&[1.0, 1.0, 1.0, 0.5], &[0.25, 0.25, 0.25, 1.0], &[1.0, 0.0, 0.0, 1.0], &[64.0]];

#[test]
fn water_on_the_ground_is_told_of_by_how_much_there_is() {
    let Some(table) = table() else { return };
    let all = Textures::new(&table.gpu.device).unwrap();
    let wet = made(&all, 0x100, SIZE, 28, 5);
    table.put(&wet.resource, DXGI_FORMAT_R8G8B8A8_UNORM, SIZE, |x, _| [AHEAD[0], AHEAD[1], AHEAD[2], [255, 0, 223, 242][x as usize / 8]]);
    let layers = Layers { film: Some((wet, 2.0)), haze: None };
    let guides = laid(&table, &layers);
    assert_eq!(table.read(&guides, (3, 5)), BEFORE, "dry");
    for x in [3, 12, 20, 28] {
        assert_eq!(table.read(&guides, (x, 18)), BEFORE, "skin has a rule of its own");
    }
    let [colours, mirrors, way, far] = table.read(&guides, (12, 5));
    assert_eq!(colours, BEFORE[0]);
    assert!(mirrors[0] > 0.25 && mirrors[0] < 0.4, "{mirrors:?}");
    assert!(way[2] > 0.999 && way[3] < 0.01, "the water's own way, and smooth: {way:?}");
    assert!((far[0] - 8.0).abs() < 0.1, "{far:?}");
    // A quarter wet: every ray goes by the water, so its way it is. Over rough ground it is nearly as rough, and has no distance; over smoother ground it has.
    let [_, thin, way, far] = table.read(&guides, (20, 5));
    assert!(thin[0] > 0.25 && thin[0] < mirrors[0], "{thin:?}");
    assert!(way[2] > 0.999 && way[3] > 0.9 && way[3] < 0.96 && far[0] == 64.0, "{way:?} {far:?}");
    let [_, thin, way, far] = table.read(&guides, (20, 9));
    assert!(way[2] > 0.999 && way[3] > 0.25 && way[3] < 0.32, "{way:?}");
    assert!((far[0] - 8.0).abs() < 0.1, "{far:?}");
    // A tenth wet: half the rays do. The ground's way and distance, and half of the smoothness.
    let [_, less, way, far] = table.read(&guides, (28, 9));
    assert!(less[0] > 0.25 && less[0] < thin[0], "{less:?}");
    assert!(way[0] == 1.0 && way[3] > 0.6 && way[3] < 0.72 && far[0] == 64.0, "{way:?} {far:?}");
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn the_haze_takes_its_share_from_the_guides_and_never_all() {
    let Some(table) = table() else { return };
    let device = &table.gpu.device;
    let (format, cells) = (DXGI_FORMAT_R16G16B16A16_FLOAT, [3, 2, 9]);
    // The slices from the engine's volume, whose place a sheet of the same form takes on its way there: clear up to the fourth, nothing from the fifth on.
    let from = texture(device, sheet(cells), format).unwrap();
    table.put(&from, format, sheet(cells), |x, y| {
        let slice = x / cells[0] + y / cells[1] * ACROSS;
        four([if slice < 4 { 1.0 } else { 0.0 }; 4])
    });
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        Width: cells[0].into(),
        Height: cells[1],
        DepthOrArraySize: cells[2] as u16,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let mut volume: Option<ID3D12Resource> = None;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut volume) }.unwrap();
    let volume = volume.unwrap();
    let place = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody counts.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    table.gpu.run(|list| {
        turn_batch(list, &[(&volume, Is::Home, Is::CopiedInto)]);
        for z in 0..cells[2] {
            let [left, top] = [z % ACROSS * cells[0], z / ACROSS * cells[1]];
            let part = D3D12_BOX { left, top, front: 0, right: left + cells[0], bottom: top + cells[1], back: 1 };
            // SAFETY: inside both.
            unsafe { list.CopyTextureRegion(&place(&volume), 0, 0, z, &place(&from), Some(&part)) };
        }
        turn_batch(list, &[(&volume, Is::CopiedInto, Is::Home)]);
    });
    let ours = Arc::new(texture(device, sheet(cells), format).unwrap());
    // SAFETY: both stay until it has run.
    table.gpu.run(|list| unsafe { spread(list, &volume, &ours, cells) });
    let told = |reach: f32, share: f32| {
        let rule = Rule { slices: [0.1, 1023.0], reach };
        table.read(&laid(&table, &Layers { film: None, haze: Some(Sheet { texture: ours.clone(), cells, format, rule, share }) }), (12, 5))
    };
    // Five metres are in the first slices of a haze that reaches ten kilometres, and at the end of one that reaches five metres.
    // (What is written may be cut off to 16 bits.)
    let clear = told(1e4, 0.5);
    assert!(clear.iter().flatten().zip(BEFORE.into_iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-3), "{clear:?}");
    let [colours, mirrors, way, far] = told(5.0, 0.5);
    assert!((colours[0] - 0.75).abs() < 2e-3 && colours[3] == 0.5, "{colours:?}");
    assert!((mirrors[0] - 0.125).abs() < 1e-3 && mirrors[3] == 1.0, "{mirrors:?}");
    assert_eq!((&way[..], &far[..]), (BEFORE[2], BEFORE[3]), "neither the way it faces nor the distance");
    let complaints = table.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn without_either_the_guides_are_what_they_were() {
    let Some(table) = table() else { return };
    assert_eq!(table.read(&laid(&table, &Layers::default()), (12, 5)), BEFORE);
}
