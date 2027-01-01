//! Whether lanes that do not run a line together may see it: a line that reads
//! what another one stores. The console runs each line for 64 lanes at once.

use crate::clean::{Access, Address, Atomic, Body, Class, Clean, Input, Op, ResourceId, Shape, Stage, Stmt, Value, What};
use super::plan::each_line_of;
use crate::uniform::plainly;

/// What a line does to memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Read,
    Store,
    /// Of one kind they give the same in any order, but for who gets which.
    Atomic(Atomic),
}

/// One kind of memory touched since the group last met; `None`: group memory.
type Touched = (Option<ResourceId>, Does);

/// Which pairs of lines count.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    /// A read behind a store, as `wave::size` asks for more than one wave: the
    /// author had no promise of any order the other way round.
    StoreThenRead,
    /// Both ways: the group was one wave, and its meetings may be gone from
    /// the program; or the two halves would run a body one after the other.
    Both,
}

pub(super) struct Order<'a> {
    p: &'a Clean,
    ask: Ask,
    /// Resources each thread touches at its own place alone.
    own: Vec<bool>,
}

impl<'a> Order<'a> {
    pub fn new(p: &'a Clean, ask: Ask) -> Self {
        Order { p, ask, own: own(p) }
    }

    /// Whether some line of the program needs the lanes in step.
    pub fn counts(&self) -> bool {
        self.walk(self.p.main, &mut Vec::new(), true)
    }

    /// Whether it shows when one half of the wave runs all these lines before
    /// the other half does.
    pub fn counts_apart(&self, lines: &[Stmt]) -> bool {
        let mut touched: Vec<Touched> = Vec::new();
        for &s in lines {
            each_line_of(self.p, s, &mut |s| {
                if let Stmt::Let(v) | Stmt::Do(v) = s
                    && let Op::Access(a) = self.p.def(v).op
                    && let Some(now) = self.touches(self.p.access(a))
                    && !touched.contains(&now)
                {
                    touched.push(now);
                }
            });
        }
        touched.iter().any(|&a| touched.iter().any(|&b| self.collide(a, b)))
    }

    /// `all`: every lane of the group comes by this body.
    fn walk(&self, b: Body, touched: &mut Vec<Touched>, all: bool) -> bool {
        for &line in self.p.body(b) {
            match line {
                Stmt::Let(v) | Stmt::Do(v) => match self.p.def(v).op {
                    Op::GroupBarrier { meets: true } if all => touched.clear(),
                    Op::Access(a) => {
                        let Some(now) = self.touches(self.p.access(a)) else { continue };
                        if touched.iter().any(|&before| self.collide(before, now)) {
                            return true;
                        }
                        if !touched.contains(&now) {
                            touched.push(now);
                        }
                    }
                    _ => {}
                },
                Stmt::If { then, other, .. } => {
                    if self.ask == Ask::Both {
                        if self.walk(then, touched, false) || self.walk(other, touched, false) {
                            return true;
                        }
                        continue;
                    }
                    let mut o = touched.clone();
                    if self.walk(then, touched, false) || self.walk(other, &mut o, false) {
                        return true;
                    }
                    o.retain(|t| !touched.contains(t));
                    touched.append(&mut o);
                }
                // Twice: a turn reads what the one before it wrote.
                Stmt::Loop { body, .. } => {
                    if (0..2).any(|_| self.walk(body, touched, false)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn touches(&self, a: &Access) -> Option<Touched> {
        let on = a.on.map(|b| b.resource);
        if on.is_some_and(|r| self.p.resources[r.0 as usize].class != Class::Write) {
            return None;
        }
        let does = match a.what {
            What::Size { .. } => return None,
            What::Store { .. } => Does::Store,
            What::Atomic { op, .. } => Does::Atomic(op),
            _ => Does::Read,
        };
        Some((on, does))
    }

    fn collide(&self, before: Touched, now: Touched) -> bool {
        use Does::*;
        let order = match (before.1, now.1) {
            (Atomic(a), Atomic(b)) => a != b && self.ask == Ask::Both,
            (Read, Read) | (Store, Store) => false,
            (Store | Atomic(_), Read) | (Store, Atomic(_)) => true,
            // Of one resource: a meeting that is gone from the program stood
            // between lines the author knew to share something.
            (Read, _) | (Atomic(_), Store) => self.ask == Ask::Both && before.0 == now.0,
        };
        order && self.meet(before.0, now.0)
    }

    /// Whether the two may name the same bytes from different lanes. Two views
    /// may show the same memory, but not as another kind of thing.
    fn meet(&self, a: Option<ResourceId>, b: Option<ResourceId>) -> bool {
        let kind = |r: ResourceId| match self.p.resources[r.0 as usize].shape {
            Shape::Texture1D { .. } => 1,
            Shape::Texture2D { .. } | Shape::Cube { .. } => 2,
            Shape::Texture3D => 3,
            _ => 0,
        };
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) if a == b => !self.own[a.0 as usize],
            (Some(a), Some(b)) => kind(a) == kind(b),
            _ => false,
        }
    }
}

/// For each resource, whether all its accesses are at one place that is
/// another one in each thread.
fn own(p: &Clean) -> Vec<bool> {
    let mut place: Vec<Option<Address>> = vec![None; p.resources.len()];
    let mut own = vec![true; p.resources.len()];
    for a in &p.accesses {
        let Some(on) = a.on else { continue };
        let n = on.resource.0 as usize;
        // Of an element, whatever of it: another thread has another one.
        let at = match a.at {
            Address::Element { index, .. } => Address::Element { index, byte: Default::default() },
            at => at,
        };
        own[n] &= on.index.is_none() && *place[n].get_or_insert(at) == at;
    }
    for (own, at) in own.iter_mut().zip(&place) {
        *own &= at.is_some_and(|at| of_one_thread(p, at));
    }
    own
}

fn of_one_thread(p: &Clean, at: Address) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    let mut left: Vec<u8> = (0..3).filter(|&c| threads[c as usize] > 1).collect();
    let mut numbers = |v: Value| match p.def(v).op {
        Op::Input(Input::GroupIndex) => left.clear(),
        Op::Input(Input::DispatchThread(c) | Input::ThreadInGroup(c)) => left.retain(|&k| k != c),
        _ => {}
    };
    // A number that is the same for all may be added.
    let mut ask = |v: Value| match *p.def(v) {
        crate::clean::Def { op: Op::IntAdd, args: [a, b, ..], .. } if plainly(p, b) => numbers(a),
        crate::clean::Def { op: Op::IntAdd, args: [a, b, ..], .. } if plainly(p, a) => numbers(b),
        _ => numbers(v),
    };
    match at {
        Address::Element { index, .. } => ask(index),
        Address::Texel(at) => at.iter().flatten().for_each(|&v| ask(v)),
        _ => return false,
    }
    left.is_empty()
}
