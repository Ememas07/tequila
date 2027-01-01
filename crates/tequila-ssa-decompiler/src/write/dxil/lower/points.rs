//! The points of the triangle a ray hit.
//!
//! The console reads them out of its structure. D3D12 gives them back from
//! shader model 6.10 on only, so they come from the buffers the structure was
//! built from: the title's own record of the hit geometry, which the program
//! already binds, names these, and the host knows the two that no record names.
//!
//! All nine numbers of a triangle are read once, where the first is asked for.
//! Nothing is read where there is no hit: a record of no hit names any slot.

use crate::clean::{
    Access, AccessId, Address, Binding, Body, Bound, Class, Clean, Compare, Def, Element, Hit, Join, Offset, Op, Query,
    Resource, ResourceId, Scalar, Shape, Stmt, Ty, Value, What, Which, each_line,
};
use crate::write::dxil::{HitPoints, Host, Place, Refused, no_rule};

/// The bytes of the record of a geometry, and its places.
const RECORD: u32 = 116;
/// Every program masks the number of the record with this.
const LAST_RECORD: u32 = 0x3FFF;
const FLAGS: u32 = 4;
/// Four words: the slots of the indices, of the points and of the deformed
/// normals, 0 of a geometry at rest, and the first index.
const SLOTS: u32 = 12;
/// Two words: where the points start, and how far apart they are.
const PLACE: u32 = 28;

const STRANDS: u32 = 8;
/// A record without buffers: all its points are 0.
const NO_BUFFERS: u32 = 0x130;
/// The second record of a geometry with two sides: the structure was built
/// with the first and the third index of a packed triangle in each other's
/// place.
const TURNED: u32 = 0x40;

/// Points of three floats.
const PLAIN: u32 = 12;
/// Points of four 16-bit numbers. In front of the first one stand 32 bytes:
/// three floats to add and the order of the axes, then three to multiply by.
const SMALL: u32 = 8;

/// The nine numbers, corner by corner.
type Points = [Value; 9];

/// Lowers every [`Hit::Corner`]. The answer is the resource that has the
/// host's words, and where it is.
pub(in crate::write::dxil) fn run(p: &mut Clean, host: &dyn Host) -> Result<Option<(ResourceId, Place)>, Refused> {
    let asks = |d: &&Def| matches!(d.op, Op::Hit { hit: Hit::Corner { .. }, .. });
    let Some(place) = p.values.iter().find(asks).map(|d| d.place) else { return Ok(None) };
    let Some(HitPoints { words, deformed, strands }) = host.hit_points() else {
        return no_rule("a point of the triangle a ray hit, which the host says nothing of", place);
    };
    let is_record = |r: &Resource| r.class == Class::Read && r.shape == (Shape::Structured { stride: RECORD }) && matches!(r.bound, Bound::Table { .. });
    let mut found = (0..).zip(&p.resources).filter(|(_, r)| is_record(r)).map(|(n, _)| ResourceId(n));
    let (Some(records), None) = (found.next(), found.next()) else {
        return no_rule("a point of the triangle a ray hit without the one table of geometries", place);
    };
    let mut add = |shape, element, channels| {
        let (bound, layout) = (Bound::Heap, vec![]);
        let r = Resource { class: Class::Read, shape, element, channels, bound, layout, register: None, ordered: false };
        p.resources.push(r);
        ResourceId(p.resources.len() as u32 - 1)
    };
    let own = Own {
        records,
        raw: add(Shape::Bytes, Element::None, 0),
        indices: add(Shape::Texels, Element::Unsigned, 1),
        words: add(Shape::Bytes, Element::None, 0),
        deformed,
        strands,
    };
    let main = p.main;
    Walk { p, own }.body(main, &mut Vec::new());
    Ok(Some((own.words, Place::Register(words))))
}

/// The buffers the points come from.
#[derive(Clone, Copy)]
struct Own {
    records: ResourceId,
    /// Any buffer of the heap, as bytes.
    raw: ResourceId,
    /// The same as single numbers.
    indices: ResourceId,
    /// The host's words, and which of them name the shared buffers.
    words: ResourceId,
    deformed: u32,
    strands: u32,
}

struct Walk<'a> {
    p: &'a mut Clean,
    own: Own,
}

type Known = Vec<(Query, Which, Points)>;

impl Walk<'_> {
    /// `known`: the triangles read before this body that are still the same.
    fn body(&mut self, b: Body, known: &mut Known) {
        let lines = std::mem::take(&mut self.p.bodies[b.0 as usize]);
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let mut other = Vec::new();
            self.moves(line, &mut other);
            known.retain(|k| !other.contains(&k.0));
            match line {
                Stmt::If { then, other, .. } => {
                    self.body(then, &mut known.clone());
                    self.body(other, &mut known.clone());
                }
                Stmt::Loop { body, .. } => self.body(body, &mut known.clone()),
                Stmt::Let(v) => {
                    if let Op::Hit { query, which, hit: Hit::Corner { corner, axis } } = self.p.def(v).op {
                        let points = match known.iter().find(|k| (k.0, k.1) == (query, which)) {
                            Some(k) => k.2,
                            None => {
                                let place = self.p.def(v).place;
                                let mut m = Make { p: &mut *self.p, own: self.own, lines: std::mem::take(&mut out), place };
                                let points = m.points(query, which);
                                out = m.lines;
                                known.push((query, which, points));
                                points
                            }
                        };
                        let point = points[usize::from(corner) * 3 + usize::from(axis)];
                        let d = &mut self.p.values[v.0 as usize];
                        (d.op, d.args) = (Op::Bits, [point, Value::NONE, Value::NONE, Value::NONE]);
                    }
                }
                _ => {}
            }
            out.push(line);
        }
        self.p.bodies[b.0 as usize] = out;
    }

    /// The queries a line, or one inside it, brings to another triangle.
    fn moves(&self, line: Stmt, out: &mut Vec<Query>) {
        let mut look = |s: Stmt| {
            let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
            out.extend(match self.p.def(v).op {
                Op::Proceed(q) | Op::Commit(q) => Some(q),
                Op::Access(a) => if let What::Trace(t) = self.p.access(a).what { Some(t.query) } else { None },
                _ => None,
            });
        };
        look(line);
        let bodies = match line {
            Stmt::If { then, other, .. } => vec![then, other],
            Stmt::Loop { body, .. } => vec![body],
            _ => vec![],
        };
        bodies.into_iter().for_each(|b| each_line(self.p, b, &mut look));
    }
}

/// Lines being made.
struct Make<'a> {
    p: &'a mut Clean,
    own: Own,
    lines: Vec<Stmt>,
    place: u32,
}

impl Make<'_> {
    fn value(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty, args: all, uniform: false, precise: true, place: self.place })
    }

    fn k(&mut self, k: u32) -> Value {
        let v = self.value(Op::Constant(k), Ty::U32, &[]);
        self.p.values[v.0 as usize].uniform = true;
        v
    }

    fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let v = self.value(op, ty, args);
        self.lines.push(Stmt::Let(v));
        v
    }

    fn word(&mut self, op: Op, a: Value, b: Value) -> Value {
        self.make(op, Ty::U32, &[a, b])
    }

    fn by(&mut self, op: Op, a: Value, k: u32) -> Value {
        let k = self.k(k);
        self.word(op, a, k)
    }

    fn is(&mut self, how: Compare, a: Value, k: u32) -> Value {
        let k = self.k(k);
        self.make(Op::Compare(how), Ty::BOOL, &[a, k])
    }

    fn has(&mut self, a: Value, bits: u32) -> Value {
        let kept = self.by(Op::And, a, bits);
        self.is(Compare::IntNe, kept, 0)
    }

    fn pick(&mut self, when: Value, yes: Value, no: Value) -> Value {
        let ty = self.p.ty(yes);
        self.make(Op::Select, ty, &[when, yes, no])
    }

    fn ask(&mut self, query: Query, which: Which, hit: Hit) -> Value {
        self.make(Op::Hit { query, which, hit }, Ty::one(hit.scalar()), &[])
    }

    /// `N` words from where `at` says.
    fn read<const N: usize>(&mut self, resource: ResourceId, slot: Option<Value>, at: Address) -> [Value; N] {
        let on = Some(Binding { resource, index: slot, per_lane: slot.is_some() });
        let what = What::Load { mask: (1 << N) - 1, level: None };
        self.p.accesses.push(Access { on, at, what, field: None, coherent: false });
        let id = AccessId(self.p.accesses.len() as u32 - 1);
        let all = self.make(Op::Access(id), Ty::of(Scalar::U32, N as u8), &[]);
        if N == 1 {
            return [all; N];
        }
        std::array::from_fn(|n| self.make(Op::Part(n as u8), Ty::U32, &[all]))
    }

    /// `N` words of the buffer behind `slot`.
    fn words<const N: usize>(&mut self, slot: Value, at: Value, fixed: u32) -> [Value; N] {
        self.read(self.own.raw, Some(slot), Address::Bytes(Offset { value: Some(at), fixed }))
    }

    fn arm<const N: usize>(&mut self, joins: &[Join; N], f: impl FnOnce(&mut Self) -> [Value; N]) -> Body {
        let around = std::mem::take(&mut self.lines);
        let values = f(self);
        let sets = joins.iter().zip(values).map(|(&j, v)| Stmt::Set(j, v));
        self.lines.extend(sets);
        let lines = std::mem::replace(&mut self.lines, around);
        self.p.bodies.push(lines);
        Body(self.p.bodies.len() as u32 - 1)
    }

    fn either<const N: usize>(
        &mut self,
        when: Value,
        ty: Ty,
        yes: impl FnOnce(&mut Self) -> [Value; N],
        no: impl FnOnce(&mut Self) -> [Value; N],
    ) -> [Value; N] {
        let first = self.p.joins.len() as u32;
        self.p.joins.resize(first as usize + N, ty);
        let joins = std::array::from_fn(|n| Join(first + n as u32));
        let (then, other) = (self.arm(&joins, yes), self.arm(&joins, no));
        self.lines.push(Stmt::If { when, then, other });
        joins.map(|j| self.make(Op::Join(j), ty, &[]))
    }

    /// The points of the triangle, in the order it was built in: the first
    /// barycentric is that of the second one.
    fn points(&mut self, query: Query, which: Which) -> Points {
        let any = self.ask(query, which, Hit::Any);
        self.either(
            any,
            Ty::F32,
            |m| {
                let first = m.ask(query, which, Hit::Contribution);
                let geometry = m.ask(query, which, Hit::Geometry);
                let triangle = m.ask(query, which, Hit::Primitive);
                let record = m.word(Op::IntAdd, first, geometry);
                let record = m.by(Op::And, record, LAST_RECORD);
                m.of_record(record, triangle)
            },
            Make::none,
        )
    }

    fn none(&mut self) -> Points {
        let zero = self.k(0);
        self.p.values[zero.0 as usize].ty = Ty::F32;
        [zero; 9]
    }

    fn of_record(&mut self, index: Value, triangle: Value) -> Points {
        let records = self.own.records;
        let at = |fixed| Address::Element { index, byte: Offset { value: None, fixed } };
        let [flags] = self.read(records, None, at(FLAGS));
        let [indices, points, deformed, first] = self.read(records, None, at(SLOTS));
        let [start, apart] = self.read(records, None, at(PLACE));
        let nothing = self.has(flags, NO_BUFFERS);
        self.either(nothing, Ty::F32, Make::none, |m| {
            let corners = m.corners(flags, indices, first, triangle);
            let strands = m.has(flags, STRANDS);
            let deformed = m.is(Compare::IntNe, deformed, 0);
            // Geometries share these buffers: the record has the first point.
            let shared = m.make(Op::BoolOr, Ty::BOOL, &[strands, deformed]);
            let [slot, start, apart] = m.either(
                shared,
                Ty::U32,
                |m| {
                    let [of_strands, of_deformed] = [m.own.strands, m.own.deformed].map(|word| m.k(4 * word));
                    let word = m.pick(strands, of_strands, of_deformed);
                    let [slot] = m.read(m.own.words, None, Address::Bytes(Offset { value: Some(word), fixed: 0 }));
                    [slot, m.by(Op::IntMul, start, PLAIN), m.k(PLAIN)]
                },
                |_| [points, start, apart],
            );
            let small = m.is(Compare::IntEq, apart, SMALL);
            m.either(small, Ty::F32, |m| m.small(slot, start, corners), |m| m.plain(slot, start, apart, corners))
        })
    }

    /// The numbers of the three points of triangle `t`.
    fn corners(&mut self, flags: Value, slot: Value, first: Value, t: Value) -> [Value; 3] {
        let packed = self.has(first, 1 << 31);
        self.either(
            packed,
            Ty::U32,
            |m| {
                let [a, b, c] = m.packed(slot, t);
                let turned = m.has(flags, TURNED);
                [m.pick(turned, c, a), b, m.pick(turned, a, c)]
            },
            |m| {
                let three = m.by(Op::IntMul, t, 3);
                let at = m.word(Op::IntAdd, three, first);
                std::array::from_fn(|n| {
                    let at = m.by(Op::IntAdd, at, n as u32);
                    let [index] = m.read(m.own.indices, Some(slot), Address::Texel([Some(at), None, None, None]));
                    index
                })
            },
        )
    }

    /// Triangle `t` of a list in parts: its word has three numbers of 7 bits,
    /// and which part's list of 16-bit indices they count in.
    fn packed(&mut self, slot: Value, t: Value) -> [Value; 3] {
        let zero = self.k(0);
        let [parts, triangles] = self.words(slot, zero, 0);
        let head = self.by(Op::ShiftLeft, parts, 4);
        let head = self.by(Op::And, head, 0x1F_FFF0);
        let list = self.by(Op::ShiftLeft, triangles, 2);
        let list = self.word(Op::IntAdd, head, list);
        let at = self.by(Op::ShiftLeft, t, 2);
        let at = self.word(Op::IntAdd, head, at);
        let [word] = self.words(slot, at, 12);
        let part = self.by(Op::ShiftRight, word, 21);
        let part = self.by(Op::ShiftLeft, part, 4);
        let [high, low] = self.words(slot, part, 12);
        let low = self.by(Op::And, low, 0xFFFF);
        let high = self.by(Op::ShiftLeft, high, 2);
        let high = self.by(Op::And, high, 0x1_0000);
        let start = self.word(Op::Or, low, high);
        let start = self.by(Op::ShiftLeft, start, 1);
        let start = self.word(Op::IntAdd, list, start);
        [0, 7, 14].map(|bit| {
            let own = self.by(Op::ShiftRight, word, bit);
            let own = self.by(Op::And, own, 0x7F);
            let own = self.by(Op::ShiftLeft, own, 1);
            let at = self.word(Op::IntAdd, start, own);
            // The list starts 12 bytes behind `start`, whole words all of them.
            let whole = self.by(Op::And, at, !3);
            let [pair] = self.words(slot, whole, 12);
            let half = self.by(Op::And, at, 2);
            let half = self.by(Op::ShiftLeft, half, 3);
            let index = self.word(Op::ShiftRight, pair, half);
            self.by(Op::And, index, 0xFFFF)
        })
    }

    fn plain(&mut self, slot: Value, start: Value, apart: Value, corners: [Value; 3]) -> Points {
        let points = corners.map(|n| {
            let at = self.word(Op::IntMul, n, apart);
            let at = self.word(Op::IntAdd, start, at);
            self.words::<3>(slot, at, 0).map(|w| self.make(Op::Bits, Ty::F32, &[w]))
        });
        std::array::from_fn(|n| points[n / 3][n % 3])
    }

    fn small(&mut self, slot: Value, start: Value, corners: [Value; 3]) -> Points {
        let head = self.by(Op::IntSub, start, 32);
        let [x, y, z, order] = self.words(slot, head, 0);
        let more = [x, y, z].map(|w| self.make(Op::Bits, Ty::F32, &[w]));
        let times = self.words::<3>(slot, head, 16).map(|w| self.make(Op::Bits, Ty::F32, &[w]));
        // 0: z, y, x. 1: y, z, x. Else x, y, z.
        let [zyx, yzx] = [0, 1].map(|k| self.is(Compare::IntEq, order, k));
        let points = corners.map(|n| {
            let at = self.by(Op::IntMul, n, SMALL);
            let at = self.word(Op::IntAdd, start, at);
            let [a, b] = self.words(slot, at, 0);
            // 24 bits, 24 bits with the lowest ones first, 16 bits.
            let x = self.by(Op::ShiftRight, a, 8);
            let y = self.by(Op::And, b, 0xFFFF);
            let y = self.by(Op::ShiftLeft, y, 8);
            let low = self.by(Op::And, a, 0xFF);
            let y = self.word(Op::Or, y, low);
            let z = self.by(Op::ShiftRight, b, 16);
            let own: [Value; 3] = std::array::from_fn(|k| {
                let q = self.make(Op::UnsignedToFloat, Ty::F32, &[[x, y, z][k]]);
                let far = self.make(Op::FloatMul, Ty::F32, &[times[k], q]);
                self.make(Op::FloatAdd, Ty::F32, &[more[k], far])
            });
            [[2, 1, 0], [1, 2, 1], [0, 0, 2]].map(|[of_zyx, of_yzx, of_xyz]: [usize; 3]| {
                let other = self.pick(yzx, own[of_yzx], own[of_xyz]);
                self.pick(zyx, own[of_zyx], other)
            })
        });
        std::array::from_fn(|n| points[n / 3][n % 3])
    }
}

#[cfg(test)]
#[path = "points_tests.rs"]
mod tests;
