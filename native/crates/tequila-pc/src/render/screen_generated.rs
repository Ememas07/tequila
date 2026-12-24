//! The window with generated pictures between the engine's ([`generate`]). A part of [`super`]: it shares the window's lock.
//!
//! The pictures are made of the engine's without the interface, which is copied beside it (the engine draws into its own again before the last of
//! a frame's pictures is shown) and laid over each. The first is shown at once or a little later, the others and the engine's own, in that order, by a
//! thread of ours ([`generate::Pace`]).
//! A frame that has nothing to be made of (a menu, a film, a load), or nothing before it, is shown as if there were none of this.
use std::sync::{Condvar, Weak};
use std::time::Duration;

use super::super::dlssg::{self, Feature, Work};
use super::super::fsrfg::{self, Context};
use super::super::generate::{self, Generator, Lie, One, View};
use super::super::warp;
use super::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// Failures one after the other until it is left alone.
const ENOUGH: u32 = 8;
/// Windows wakes a thread somewhat late: the end of a wait is not slept.
const AWAKE: Duration = Duration::from_micros(1200);

/// Ours for a frame, at home between lists.
struct Pictures {
    real: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Option<ID3D12Resource>,
    of: ([u32; 2], DXGI_FORMAT, u32, Option<([u32; 2], DXGI_FORMAT)>),
}

/// The frame whose pictures are shown now.
struct Frame {
    pictures: Arc<Pictures>,
    canvas: Canvas,
    bright: bool,
    over_bright: bool,
    /// One of its pictures was shown.
    begun: bool,
    panes: Vec<Arc<Pane>>,
    /// What made them, for [`tickhold`].
    number: u64,
    /// Its number for Reflex, if its first picture waits: by then the engine may be at its next frame.
    marked: Option<u64>,
}

/// What a maker of pictures is made for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum For {
    Dlss(dlssg::For),
    Fsr(fsrfg::For),
}

/// Who makes them, as made for the pictures of now.
#[derive(Clone)]
enum Maker {
    Dlss(Arc<Feature>),
    Fsr(Arc<Mutex<Context>>),
}

impl Maker {
    fn new(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: For) -> Result<Maker, String> {
        match of {
            For::Dlss(of) => Feature::new(list, of).map(|f| Maker::Dlss(Arc::new(f))),
            For::Fsr(of) => Context::new(device, of).map(|c| Maker::Fsr(Arc::new(Mutex::new(c)))),
        }
    }

    fn of(&self) -> For {
        match self {
            Maker::Dlss(feature) => For::Dlss(feature.of),
            Maker::Fsr(context) => For::Fsr(lock(context).of),
        }
    }

    /// # Safety
    /// As [`Feature::record`] and [`Context::record`]; this is kept until the list has run.
    unsafe fn record(&self, list: &ID3D12GraphicsCommandList7, work: &Work, since: Duration) -> Result<(), String> {
        // SAFETY: the caller's.
        unsafe {
            match self {
                Maker::Dlss(feature) => feature.record(list, work),
                Maker::Fsr(context) => lock(context).record(list, work, since.as_secs_f32() * 1000.0),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Generated {
    each: u32,
    told: Option<(u32, Generator, Result<u32, String>)>,
    pictures: Option<Arc<Pictures>>,
    maker: Option<Maker>,
    refused: Option<For>,
    failures: u32,
    /// The camera of the frame before, if pictures can be made between it and the next.
    earlier: Option<View>,
    pace: generate::Pace,
    frame: Option<Frame>,
    wake: Arc<Condvar>,
    paced: bool,
    made: u64,
    /// The picture as neural rendering made it, of a frame that came to nothing here afterwards: it is shown as it is, and that works on it once.
    pub(super) worked: Option<(ID3D12Resource, DXGI_FORMAT)>,
}

impl Generated {
    pub(super) fn on(&self) -> bool {
        self.each > 0
    }

    #[cfg(test)]
    pub(super) fn made(&self) -> u64 {
        self.made
    }
}

/// What the engine shows, for [`State::generates`].
pub(super) struct Engines<'a> {
    pub(super) picture: &'a Arc<Tex>,
    pub(super) bright: bool,
    pub(super) over: Option<&'a (Arc<Tex>, DXGI_FORMAT, bool)>,
    /// The interface is not in the picture.
    pub(super) apart: bool,
    pub(super) size: [u32; 2],
    /// Where it lies in the window.
    pub(super) canvas: Canvas,
    pub(super) format: DXGI_FORMAT,
    pub(super) panes: &'a [Arc<Pane>],
}

/// Shows what waits, each at its time, for as long as there is a screen.
fn paces(screen: Weak<Mutex<State>>, wake: Arc<Condvar>) {
    while let Some(screen) = screen.upgrade() {
        let mut s = lock(&screen);
        let done = s.air.done(s.presents.is_some());
        let now = Instant::now();
        let sleeps = match s.generated.pace.next() {
            None => Duration::from_millis(500),
            Some(_) if !s.generated.pace.begins(done, now) => Duration::from_micros(500),
            // (Asked again: it may have been put off.)
            Some(_) => match s.generated.pace.next().map(|at| at.saturating_duration_since(now)) {
                Some(left) if left > AWAKE => left - AWAKE,
                Some(left) if !left.is_zero() => {
                    drop(s);
                    while now.elapsed() < left {
                        std::thread::yield_now();
                    }
                    continue;
                }
                _ => {
                    if let Some(one) = s.generated.pace.due(now) {
                        match s.put(one) {
                            Ok(()) if one == One::Generated(0) => {
                                let n = s.air.n;
                                s.generated.pace.sent(now, n);
                            }
                            Ok(()) => {}
                            Err(why) => {
                                s.generated.pace.over();
                                note(&mut s.whys, format!("a generated frame: {why}"));
                            }
                        }
                    }
                    continue;
                }
            },
        };
        drop(wake.wait_timeout(s, sleeps));
    }
}

/// Records a copy of the first picture of `from`, which is at home, into `to`.
///
/// # Safety
/// An open list; both live until it has run, and `to` is to be copied into.
unsafe fn copy(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource) {
    let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: the caller's.
    unsafe { list.CopyTextureRegion(&whole(to), 0, 0, 0, &whole(from), None) };
}

impl State {
    /// How many are made to each frame from here on; what changes is said, and what is not needed any more goes.
    fn each(&mut self, (count, who): (u32, Generator)) -> u32 {
        generate::sweep();
        let wanted = generate::wanted_by((count, who));
        // (Intel's come from the window's own buffers: nothing of this is at work.)
        let each = if who == Generator::Xess { 0 } else { wanted.clone().unwrap_or(0) };
        let g = &mut self.generated;
        let now = (count, who, wanted);
        if g.told.as_ref() != Some(&now) {
            match &now.2 {
                Ok(0) if g.told.is_some() => tracing::info!("frame generation: off"),
                Ok(0) => {}
                Ok(n) => tracing::info!("frame generation: on, {}x by {} ({}x was asked for)", n + 1, who.name(), count + 1),
                Err(why) => tracing::warn!("frame generation: off, {}x was asked for: {why}", count + 1),
            }
            g.told = Some(now);
        }
        if each != g.each {
            g.each = each;
            g.earlier = None;
            if each == 0 {
                // (Lists that still use them have them.)
                (g.pictures, g.maker, g.frame, g.refused) = (None, None, None, None);
                generate::let_go();
            }
        }
        each
    }

    /// The thread that shows them, once there are any.
    pub(super) fn has_pacer(&mut self, of: &Arc<Mutex<State>>) {
        if self.generated.each == 0 || self.generated.paced {
            return;
        }
        self.generated.paced = true;
        let (screen, wake) = (Arc::downgrade(of), self.generated.wake.clone());
        if let Err(e) = std::thread::Builder::new().name("pc-generated".into()).spawn(move || {
            // SAFETY: this thread's own priority.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            paces(screen, wake);
        }) {
            generate::give_up(generate::asked().1, format!("no thread shows them: {e}"));
        }
    }

    /// The engine's next frame is here: its last one is shown now if it was not yet, and what was generated is left out.
    pub(super) fn catch_up(&mut self) -> Result<(), String> {
        if self.generated.pace.over() { self.put(One::Real) } else { Ok(()) }
    }

    /// Makes the pictures between the last frame and this one, and begins to show them. `false`: the frame is shown as it is. `plain`: it has to be.
    pub(super) fn generates(&mut self, of: &Engines, plain: bool, request: (u32, Generator)) -> Result<bool, String> {
        let each = self.each(request);
        if each == 0 {
            return Ok(false);
        }
        let now = Instant::now();
        let who = request.1;
        let (since, stalled) = self.generated.pace.frame(now);
        // (Whatever ends this early leaves the next frame without one before it.)
        let earlier = self.generated.earlier.take();
        let Some((inputs, view)) = generate::take().filter(|_| !plain).and_then(|i| i.view.map(|view| (i, view))) else { return Ok(false) };
        let bright = of.format == DXGI_FORMAT_R16G16B16A16_FLOAT || of.bright;
        let made_for = match who {
            Generator::Fsr => For::Fsr(fsrfg::For::of(of.size, of.format, &inputs.said, bright)),
            _ => For::Dlss(dlssg::For { size: of.size, format: of.format, render: inputs.said.render }),
        };
        if self.generated.refused == Some(made_for) {
            return Ok(false);
        }
        let pictures = match self.pictures(of, each) {
            Ok(pictures) => pictures,
            Err(why) => {
                generate::give_up(who, why);
                return Ok(false);
            }
        };
        let reset = inputs.said.reset || earlier.is_none() || stalled;
        let bright_white = of.bright.then(hdr::first_white);
        let n = self.air.open(&self.device)?;
        let list = self.air.all[n].list.clone();
        // SAFETY: an open list of ours; the engine's picture is at home and kept with the list.
        let worked = unsafe { super::super::neural::over(&self.device, &list, &of.picture.resource, bright_white, &mut self.air.all[n].keeps) };
        // (Neural rendering's has the format of the engine's, or a kin the card copies.)
        let copies: Vec<_> = std::iter::once((worked.as_ref().map_or(&of.picture.resource, |w| &w.0), &pictures.real)).chain(of.over.map(|o| &o.0.resource).zip(pictures.over.as_ref())).collect();
        let into: Vec<_> = copies.iter().map(|&(_, to)| to).collect();
        // SAFETY: an open list of ours; the engine's pictures are at home, as are ours, and all are kept with the list.
        unsafe {
            generate::turn(&list, &into, Lie::Home, Lie::CopiedInto);
            copies.iter().for_each(|(from, to)| copy(&list, from, to));
            generate::turn(&list, &into, Lie::CopiedInto, Lie::Home);
        }
        let mut keeps = warp::Keeps::new();
        let turned = warp::Picture { texture: &pictures.real, size: of.size, format: of.format };
        let field = self.warp.before_generated(&self.device, &list, turned, &inputs, &view, reset, of.apart, &mut keeps);
        let maker = match self.generated.maker.clone().filter(|m| m.of() == made_for) {
            Some(maker) => Ok(maker),
            None => Maker::new(&self.device, &list, made_for),
        };
        let done = maker.as_ref().map_err(String::clone).and_then(|maker| {
            let field = field.as_ref().map(|f| &f.texture);
            let reads: Vec<_> = [&pictures.real, &inputs.copies.depth, &inputs.copies.vectors].into_iter().chain(field).collect();
            let writes: Vec<_> = pictures.generated.iter().collect();
            let earlier = earlier.as_ref().unwrap_or(&view);
            let work = Work { picture: &pictures.real, into: &pictures.generated, inputs: &inputs, view: &view, earlier, reset, bright, field };
            // (AMD's library turns them itself.)
            // SAFETY: an open list of ours; all of them are kept with it.
            let ours = |textures, from, to| if matches!(maker, Maker::Dlss(_)) { unsafe { generate::turn(&list, textures, from, to) } };
            ours(&reads, Lie::Home, Lie::Read);
            ours(&writes, Lie::Home, Lie::Written);
            // SAFETY: as above; the maker is kept with the list too.
            let done = unsafe { maker.record(&list, &work, since) };
            ours(&writes, Lie::Written, Lie::Home);
            ours(&reads, Lie::Read, Lie::Home);
            done
        });
        let flight = &mut self.air.all[n];
        flight.pictures.extend(std::iter::once(of.picture).chain(of.over.map(|o| &o.0)).cloned());
        flight.keeps.push(Box::new((pictures.clone(), inputs.copies.clone(), maker.clone().ok())));
        flight.keeps.append(&mut keeps);
        // (What the window still reads of the last frame's pictures comes first.)
        if self.presents.is_some() {
            self.air.after_window(&self.queue)?;
        }
        self.air.fly(n, &self.queue, false)?;
        if let Some(presents) = &self.presents {
            self.air.after_engine(&self.queue, presents)?;
        }
        let number = tickhold::sent(&self.queue, now);
        let g = &mut self.generated;
        g.worked = worked;
        match maker {
            Ok(maker) => g.maker = Some(maker),
            Err(_) => g.refused = Some(made_for),
        }
        g.frame = Some(Frame { pictures, canvas: of.canvas, bright: of.bright, over_bright: of.over.is_some_and(|o| o.2), begun: false, panes: of.panes.to_vec(), number, marked: None });
        if let Err(why) = done {
            if field.is_some() {
                // (It may be what DLSS does not take: the next goes without.)
                self.warp.refuses(of.size);
            }
            if !generate::fewer(who, each, &why) {
                g.failures += 1;
            }
            if g.failures == ENOUGH {
                let helps = if who == Generator::Dlss { " (a newer nvngx_dlssg.dll in the folder dlss beside the program may help)" } else { "" };
                generate::give_up(who, format!("{ENOUGH} failures one after the other, the last: {why}{helps}"));
            }
            note(&mut self.whys, format!("a generated frame: {why}"));
            return self.put(One::Real).map(|()| true);
        }
        g.failures = 0;
        g.earlier = Some(view);
        if reset {
            // (Between this and what was before there is nothing to be made: the engine's own is shown.)
            return self.put(One::Real).map(|()| true);
        }
        if g.made == 0 {
            tracing::info!("frame generation: the first pictures are made: {}x, {made_for:?}, interface {}", each + 1, if of.over.is_some() { "beside it" } else { "none or in the picture" });
        }
        g.made += u64::from(each);
        let waits = self.generated.pace.waits(now, each);
        if waits.is_zero() {
            self.put(One::Generated(0))?;
            self.generated.pace.plan(now, each, self.air.n);
        } else {
            if let Some(frame) = &mut self.generated.frame {
                frame.marked = Some(reflex::submitted());
            }
            self.generated.pace.later(now + waits, each);
        }
        self.generated.wake.notify_one();
        Ok(true)
    }

    fn pictures(&mut self, of: &Engines, each: u32) -> Result<Arc<Pictures>, String> {
        let over = of.over.map(|(t, format, _)| ([t.title.width as u32, t.title.height], *format));
        let key = (of.size, of.format, each, over);
        if let Some(pictures) = self.generated.pictures.as_ref().filter(|p| p.of == key) {
            return Ok(pictures.clone());
        }
        let texture = |size, format, flags| generate::texture(&self.device, &generate::plain(size, format, flags));
        let made = Arc::new(Pictures {
            real: texture(of.size, of.format, D3D12_RESOURCE_FLAG_NONE)?,
            generated: (0..each).map(|_| texture(of.size, of.format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)).collect::<Result<_, _>>()?,
            over: over.map(|(size, format)| texture(size, format, D3D12_RESOURCE_FLAG_NONE)).transpose()?,
            of: key,
        });
        self.generated.pictures = Some(made.clone());
        Ok(made)
    }

    /// One of the frame's pictures goes into the window, with what lies over it.
    fn put(&mut self, one: One) -> Result<(), String> {
        let Some(frame) = &self.generated.frame else { return Ok(()) };
        let chain = self.chain.as_ref().ok_or("there is no window")?;
        let pictures = &frame.pictures;
        let texture = match one {
            One::Generated(i) => &pictures.generated[i],
            One::Real => &pictures.real,
        };
        let n = self.air.open(&self.device)?;
        let list = self.air.all[n].list.clone();
        // SAFETY: a plain query.
        let (buffer, view) = &chain.targets[unsafe { chain.swap.GetCurrentBackBufferIndex() } as usize];
        let over = pictures.over.as_ref().zip(pictures.of.3).map(|(t, (_, format))| Part { texture: t, format, bright: frame.over_bright });
        let laid = Laid { under: Part { texture, format: pictures.of.1, bright: frame.bright }, over, white: chain.white(), shines: hdr::laid_as_light(chain.bright, pictures.of.0) };
        // SAFETY: an open list of ours; the buffer, our pictures (kept with the list) and the panels' sheets live until it has run.
        unsafe {
            barrier(&list, buffer, Use::Shown, Use::Target);
            self.pass.draw(&self.device, &list, n as u32, *view, frame.canvas, pictures.of.0, chain.format, &laid)?;
            for pane in &frame.panes {
                let sheet = Sheet::of(&mut self.sheets, &self.device, pane, self.air.done(self.presents.is_some()));
                if let Err(why) = sheet.and_then(|at| self.pass.lay(&self.device, &list, chain.format, pane, at, chain.white())) {
                    note(&mut self.whys, format!("a panel: {why}"));
                }
            }
            barrier(&list, buffer, Use::Target, Use::Shown);
        }
        self.air.all[n].keeps.push(Box::new(pictures.clone()));
        self.air.fly(n, self.presents.as_ref().unwrap_or(&self.queue), self.presents.is_some())?;
        self.sheets.iter_mut().filter(|s| s.until == u64::MAX).for_each(|s| s.until = self.air.n);
        // (Reflex counts the engine's frames: the first picture shown of each is its present.)
        let first = !frame.begun;
        // (The second goes out at a time of its own, whatever the card is at: it says nothing of what the next frame needs.)
        let marked = match frame.marked.filter(|_| first) {
            Some(marked) => {
                reflex::present_start(marked);
                marked
            }
            None if first => reflex::present_begin(),
            None => 0,
        };
        tickhold::presented(marked, frame.number);
        tickhold::synced_to(None);
        let began = Instant::now();
        let done = chain.present(true);
        let took = began.elapsed().as_micros() as u64;
        tickhold::blocked(marked, took);
        reflex::present_end(marked, took);
        done?;
        if let Some(frame) = &mut self.generated.frame {
            frame.begun = true;
        }
        if one == One::Real {
            self.generated.pace.ends(began);
        }
        frames::given(one != One::Real);
        Ok(())
    }
}
