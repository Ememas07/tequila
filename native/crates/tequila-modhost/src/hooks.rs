//! Who patches which part of the program. The registry records claims; it writes no memory.

use crate::abi::Status;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prologue {
    Plain = 0,
    CallRel32 = 1,
    JmpRel32 = 2,
    JmpIndirect = 3,
}

/// What already stands at the start of a function, to decide whether a hook can chain onto it.
pub fn classify_prologue(code: &[u8]) -> Prologue {
    match code {
        [0xE8, _, _, _, _, ..] => Prologue::CallRel32,
        [0xE9, _, _, _, _, ..] => Prologue::JmpRel32,
        [0xFF, 0x25, _, _, _, _, ..] | [0x48, 0xFF, 0x25, _, _, _, _, ..] => Prologue::JmpIndirect,
        // Absolute jumps, reported as indirect to keep the ABI v1 values:
        // `mov rax, imm64; jmp rax` and `push imm32; ret`.
        [0x48, 0xB8, _, _, _, _, _, _, _, _, 0xFF, 0xE0, ..] | [0x68, _, _, _, _, 0xC3, ..] => {
            Prologue::JmpIndirect
        }
        _ => Prologue::Plain,
    }
}

/// A jump left by another hook, followed to where it leads, and the code that takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpPlan {
    /// Where the jump at `at` goes.
    pub target: u64,
    /// The original bytes, then an absolute jump to the stub.
    pub patch: Vec<u8>,
}

/// Plans the repair of a function at `at` whose first five bytes were replaced by a `jmp rel32`.
/// `original` is what stood there; `now` is what stands there, with room for the patch. Writes no memory.
///
/// `None` unless `original` is a plain prologue and only the jump differs from it.
pub fn plan_relocated_jump(now: &[u8], original: &[u8], at: u64, stub: u64) -> Option<JumpPlan> {
    /// `jmp qword ptr [rip+0]`: the address follows.
    const JMP_ABSOLUTE: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
    if original.len() < 5
        || classify_prologue(original) != Prologue::Plain
        || now.len() < original.len() + JMP_ABSOLUTE.len() + size_of::<u64>()
        || now[0] != 0xE9
        || now[5..original.len()] != original[5..]
    {
        return None;
    }
    let rel = i32::from_le_bytes(now[1..5].try_into().ok()?);
    let target = at.checked_add(5)?.checked_add_signed(i64::from(rel))?;
    let patch = [original, &JMP_ABSOLUTE, &stub.to_le_bytes()].concat();
    Some(JumpPlan { target, patch })
}

struct Claim {
    id: u64,
    /// `None`: reserved by the engine.
    owner: Option<String>,
    start: u64,
    end: u64,
    chainable: bool,
}

#[derive(Default)]
pub struct Registry {
    last_id: u64,
    claims: Vec<Claim>,
}

fn range(rva: u32, len: u32) -> Result<(u64, u64), Status> {
    let (start, end) = (u64::from(rva), u64::from(rva) + u64::from(len));
    if len == 0 || end > 1 << 32 {
        return Err(Status::InvalidArg);
    }
    Ok((start, end))
}

impl Registry {
    fn add(
        &mut self,
        owner: Option<String>,
        rva: u32,
        len: u32,
        chainable: bool,
    ) -> Result<u64, Status> {
        let (start, end) = range(rva, len)?;
        let taken = self
            .claims
            .iter()
            .any(|c| start < c.end && c.start < end && !(chainable && c.chainable));
        if taken {
            return Err(Status::Overlap);
        }
        self.last_id += 1;
        self.claims.push(Claim {
            id: self.last_id,
            owner,
            start,
            end,
            chainable,
        });
        Ok(self.last_id)
    }

    pub fn claim(
        &mut self,
        owner: &str,
        rva: u32,
        len: u32,
        chainable: bool,
    ) -> Result<u64, Status> {
        if owner.is_empty() {
            return Err(Status::InvalidArg);
        }
        self.add(Some(owner.to_owned()), rva, len, chainable)
    }

    pub fn claim_engine(&mut self, rva: u32, len: u32, chainable: bool) -> Result<u64, Status> {
        self.add(None, rva, len, chainable)
    }

    pub fn release_owner(&mut self, owner: &str) -> Result<(), Status> {
        let before = self.claims.len();
        self.claims.retain(|c| c.owner.as_deref() != Some(owner));
        if self.claims.len() == before {
            Err(Status::NotFound)
        } else {
            Ok(())
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.claims.retain(|c| c.id != id);
    }

    pub fn is_claimed(&self, rva: u32, len: u32) -> bool {
        range(rva, len)
            .is_ok_and(|(start, end)| self.claims.iter().any(|c| start < c.end && c.start < end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlaps_need_both_sides_chainable() {
        let mut r = Registry::default();
        r.claim("a", 0x100, 16, false).unwrap();
        assert_eq!(r.claim("b", 0x10F, 1, false), Err(Status::Overlap));
        assert_eq!(r.claim("b", 0xF0, 17, true), Err(Status::Overlap));
        // Ranges that touch do not overlap.
        r.claim("b", 0x110, 5, true).unwrap();
        r.claim("b", 0xFB, 5, false).unwrap();
        r.claim("c", 0x110, 5, true).unwrap();
        assert_eq!(r.claim("d", 0x112, 1, false), Err(Status::Overlap));
    }

    #[test]
    fn engine_ranges_survive_release() {
        let mut r = Registry::default();
        r.claim_engine(0x200, 8, false).unwrap();
        assert_eq!(r.claim("mod", 0x204, 2, true), Err(Status::Overlap));
        r.claim("mod", 0x300, 2, false).unwrap();
        r.release_owner("mod").unwrap();
        assert_eq!(r.release_owner("mod"), Err(Status::NotFound));
        assert!(!r.is_claimed(0x300, 2));
        assert!(r.is_claimed(0x207, 1));
        assert!(!r.is_claimed(0x208, 1));
    }

    #[test]
    fn bad_ranges() {
        let mut r = Registry::default();
        assert_eq!(r.claim("a", 1, 0, false), Err(Status::InvalidArg));
        assert_eq!(r.claim("a", u32::MAX, 2, false), Err(Status::InvalidArg));
        assert_eq!(r.claim("", 1, 1, false), Err(Status::InvalidArg));
        r.claim("a", u32::MAX, 1, false).unwrap();
        assert!(!r.is_claimed(0, 0));
    }

    #[test]
    fn prologues() {
        assert_eq!(classify_prologue(&[0xE8, 1, 2, 3, 4]), Prologue::CallRel32);
        assert_eq!(
            classify_prologue(&[0xE9, 1, 2, 3, 4, 0x90]),
            Prologue::JmpRel32
        );
        assert_eq!(
            classify_prologue(&[0xFF, 0x25, 0, 0, 0, 0]),
            Prologue::JmpIndirect
        );
        assert_eq!(
            classify_prologue(&[0x48, 0xFF, 0x25, 0, 0, 0, 0]),
            Prologue::JmpIndirect
        );
        assert_eq!(
            classify_prologue(&[0x48, 0x89, 0x5C, 0x24, 0x08]),
            Prologue::Plain
        );
        // Too short to hold the instruction.
        assert_eq!(classify_prologue(&[0xE9, 1, 2]), Prologue::Plain);
        assert_eq!(classify_prologue(&[]), Prologue::Plain);
    }

    const ORIGINAL: [u8; 7] = [0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x90];

    fn jumped(rel: i32) -> Vec<u8> {
        let mut now = vec![0xCC; ORIGINAL.len() + 14];
        now[..ORIGINAL.len()].copy_from_slice(&ORIGINAL);
        now[0] = 0xE9;
        now[1..5].copy_from_slice(&rel.to_le_bytes());
        now
    }

    #[test]
    fn relocated_jump_forward_and_backward() {
        let stub = 0x1122_3344_5566_7788;
        let plan = plan_relocated_jump(&jumped(0x100), &ORIGINAL, 0x1000, stub).unwrap();
        assert_eq!(plan.target, 0x1105);
        let mut patch = ORIGINAL.to_vec();
        patch.extend([0xFF, 0x25, 0, 0, 0, 0, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);
        assert_eq!(plan.patch, patch);
        let plan = plan_relocated_jump(&jumped(-0x100), &ORIGINAL, 0x1000, stub).unwrap();
        assert_eq!(plan.target, 0xF05);
    }

    #[test]
    fn relocated_jump_refusals() {
        let plan = |now: &[u8], original: &[u8], at| plan_relocated_jump(now, original, at, 1);
        let good = jumped(0);
        assert!(plan(&good, &ORIGINAL, 0x1000).is_some());
        let mut call = good.clone();
        call[0] = 0xE8;
        assert_eq!(plan(&call, &ORIGINAL, 0x1000), None);
        let mut tail = good.clone();
        tail[6] ^= 1;
        assert_eq!(plan(&tail, &ORIGINAL, 0x1000), None);
        assert_eq!(plan(&good[..good.len() - 1], &ORIGINAL, 0x1000), None);
        assert_eq!(plan(&good, &ORIGINAL[..4], 0x1000), None);
        // Past either end of the address space.
        assert_eq!(plan(&good, &ORIGINAL, u64::MAX - 4), None);
        assert_eq!(plan(&jumped(1), &ORIGINAL, u64::MAX - 5), None);
        assert_eq!(plan(&jumped(-6), &ORIGINAL, 0), None);
        // An original that was a jump or call itself.
        for first in [0xE8, 0xE9] {
            let mut original = ORIGINAL;
            original[0] = first;
            assert_eq!(plan(&good, &original, 0x1000), None);
        }
    }

    #[test]
    fn absolute_jump_prologues() {
        let mov_jmp = [0x48, 0xB8, 1, 2, 3, 4, 5, 6, 7, 8, 0xFF, 0xE0];
        let push_ret = [0x68, 1, 2, 3, 4, 0xC3];
        for code in [&mov_jmp[..], &push_ret[..]] {
            assert_eq!(
                classify_prologue(code),
                Prologue::JmpIndirect,
                "{code:02X?}"
            );
            assert_eq!(
                classify_prologue(&code[..code.len() - 1]),
                Prologue::Plain,
                "{code:02X?}"
            );
        }
        // A load or a push that is not followed by the jump.
        assert_eq!(
            classify_prologue(&[0x48, 0xB8, 1, 2, 3, 4, 5, 6, 7, 8, 0xC3, 0x90]),
            Prologue::Plain
        );
        assert_eq!(
            classify_prologue(&[0x68, 1, 2, 3, 4, 0x90]),
            Prologue::Plain
        );
    }
}
