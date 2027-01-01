//! What of a program is one for the whole wave, or the whole group, and which
//! loops and lines two halves of a wave may run by themselves.

use super::crosses;
use super::lines::is_meeting;
use crate::clean::{Body, Clean, Lanes, Level, Loop, Op, Stmt, Value, What, each_line};

pub(in super::super) struct Plan {
    /// It is the whole group that has the same: what a wave is told is its own.
    of_group: bool,
    /// Values both halves have the same of: computed once.
    pub one: Vec<bool>,
    pub one_join: Vec<bool>,
    /// By the loop's name: lanes leave it, or a turn of it, one without the
    /// other. It then runs as long as one half has a lane in it.
    pub wide: Vec<bool>,
    /// Lanes end the program one without the other.
    pub leaves: bool,
}

/// A loop round a line, and whether every lane that runs the loop comes by.
type Round = Vec<(Loop, bool)>;

impl Plan {
    pub fn new(p: &Clean) -> Self {
        Self::of(p, false)
    }

    /// The same of all lanes of a group, which may be several waves.
    pub fn of_group(p: &Clean) -> Self {
        Self::of(p, true)
    }

    fn of(p: &Clean, of_group: bool) -> Self {
        let mut names = 0;
        each_line(p, p.main, &mut |s| {
            if let Stmt::Loop { name, .. } = s {
                names = names.max(name.0 as usize + 1);
            }
        });
        // One until something shows it is not.
        let mut plan = Plan {
            of_group,
            one: vec![true; p.values.len()],
            one_join: vec![true; p.joins.len()],
            wide: vec![false; names],
            leaves: false,
        };
        while plan.values(p) | plan.walk(p, p.main, true, &mut Vec::new()) {}
        plan
    }

    /// Takes back what is not one after all; whether something was.
    fn values(&mut self, p: &Clean) -> bool {
        let mut changed = false;
        let mut more = true;
        while more {
            more = false;
            for n in 0..p.values.len() {
                if self.one[n] && !self.is_one(p, Value(n as u32)) {
                    self.one[n] = false;
                    (more, changed) = (true, true);
                }
            }
        }
        changed
    }

    fn is_one(&self, p: &Clean, v: Value) -> bool {
        let one = |v: Value| self.one[v.0 as usize];
        let all = || {
            let mut all = true;
            p.each_arg(v, |a| all &= one(a));
            all
        };
        let d = p.def(v);
        match d.op {
            Op::Constant(_) | Op::Undefined => true,
            // Every wave has a lane to ask.
            Op::AnyLane | Op::FirstLane | Op::LaneAt if self.of_group => one(d.args[0]),
            op if self.of_group && op.lanes().is_some() => false,
            Op::Input(i) => !super::of_thread(i),
            Op::Join(j) => self.one_join[j.0 as usize],
            Op::Access(a) => {
                let a = p.access(a);
                !a.acts() && !from_quad(a.sampling().map(|how| how.level)) && !matches!(a.what, What::Lod { .. }) && all()
            }
            Op::CountLanes | Op::Ballot(_) | Op::AnyLane | Op::FirstLane | Op::Reduce(_) => true,
            Op::LaneRuns => one(d.args[0]),
            Op::LaneAt => one(d.args[1]),
            op => op.pure() && all(),
        }
    }

    /// `whole`: every lane that has not ended comes by this body.
    fn walk(&mut self, p: &Clean, b: Body, whole: bool, round: &mut Round) -> bool {
        let mut changed = false;
        for &s in p.body(b) {
            match s {
                Stmt::Set(j, v) => {
                    let one = whole && self.one[v.0 as usize];
                    changed |= !one && std::mem::replace(&mut self.one_join[j.0 as usize], false);
                }
                Stmt::If { when, then, other } => {
                    let one = self.one[when.0 as usize];
                    let mut inside: Round = round.iter().map(|&(l, all)| (l, all && one)).collect();
                    changed |= self.walk(p, then, whole && one, &mut inside);
                    changed |= self.walk(p, other, whole && one, &mut inside);
                }
                Stmt::Loop { name, body } => {
                    let step = !self.wide[name.0 as usize];
                    let mut inside: Round = round.iter().map(|&(l, all)| (l, all && step)).collect();
                    inside.push((name, step));
                    changed |= self.walk(p, body, whole && step, &mut inside);
                }
                Stmt::Break(to) | Stmt::Continue(to) => {
                    let from = round.iter().position(|&(l, _)| l == to).unwrap_or(0);
                    if round[from..].iter().any(|&(_, all)| !all) {
                        for &(l, _) in &round[from..] {
                            changed |= !std::mem::replace(&mut self.wide[l.0 as usize], true);
                        }
                    }
                }
                Stmt::Return if !whole => {
                    changed |= !std::mem::replace(&mut self.leaves, true);
                    for &(l, _) in &*round {
                        changed |= !std::mem::replace(&mut self.wide[l.0 as usize], true);
                    }
                }
                _ => {}
            }
        }
        changed
    }

    /// Whether each half may run `s` by itself, its lanes apart from those of
    /// the other: nothing in it asks the other half, meets it, or leaves for a
    /// place outside. What they store is another question (`Order`).
    pub fn apart(&self, p: &Clean, s: Stmt) -> bool {
        let mut inside: Vec<Loop> = vec![];
        each_line_of(p, s, &mut |s| {
            if let Stmt::Loop { name, .. } = s {
                inside.push(name);
            }
        });
        let mut fits = true;
        each_line_of(p, s, &mut |s| {
            fits &= match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    let op = p.def(v).op;
                    (!crosses(op) || op == Op::LaneIndex) && !is_meeting(op)
                }
                // One place for both halves would be used twice.
                Stmt::Set(j, _) => !self.one_join[j.0 as usize],
                Stmt::Break(l) | Stmt::Continue(l) => inside.contains(&l),
                Stmt::Return | Stmt::Kill => false,
                _ => true,
            }
        });
        fits
    }
}

/// `s` and every line inside it.
pub(super) fn each_line_of(p: &Clean, s: Stmt, f: &mut impl FnMut(Stmt)) {
    f(s);
    match s {
        Stmt::If { then, other, .. } => {
            each_line(p, then, f);
            each_line(p, other, f);
        }
        Stmt::Loop { body, .. } => each_line(p, body, f),
        _ => {}
    }
}

/// Whether the line takes a level from the lanes of its quad.
pub(super) fn asks_quad(p: &Clean, op: Op) -> bool {
    match op {
        Op::Access(a) => from_quad(p.access(a).sampling().map(|how| how.level)),
        op => op.lanes() == Some(Lanes::Quad),
    }
}

fn from_quad(level: Option<Level>) -> bool {
    matches!(level, Some(Level::Implicit | Level::Bias(_)))
}
