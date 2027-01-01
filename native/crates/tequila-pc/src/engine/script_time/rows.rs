//! Read only the ordered TOML subset in the two embedded EngineHook tables.
//! No external configuration. Reject extra fields and unsupported syntax.

use super::Rule;
use std::ops::Range;

pub(super) struct Table<'a>(pub(super) &'a str);

impl<'a> Table<'a> {
    pub(super) fn take(&mut self, token: &str) -> Option<()> {
        self.0 = self.0.trim_start().strip_prefix(token)?;
        Some(())
    }

    pub(super) fn string(&mut self, key: &str) -> Option<&'a str> {
        self.take(key)?;
        self.take("=")?;
        self.take("\"")?;
        let (text, rest) = self.0.split_once('"')?;
        self.0 = rest;
        Some(text)
    }

    fn scalar(&mut self, key: &str) -> Option<&'a str> {
        self.take(key)?;
        self.take("=")?;
        let s = self.0.trim_start();
        let end = s
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | '}'))
            .unwrap_or(s.len());
        let (word, rest) = s.split_at(end);
        self.0 = rest;
        Some(word)
    }

    pub(super) fn number(&mut self, key: &str) -> Option<usize> {
        let word = self.scalar(key)?;
        match word.strip_prefix("0x") {
            Some(hex) => usize::from_str_radix(hex, 16).ok(),
            None => word.parse().ok(),
        }
    }

    pub(super) fn bytes(&mut self, key: &str) -> Option<Vec<u8>> {
        let hex = self.string(key)?;
        if !hex.is_ascii() || hex.is_empty() || hex.len() % 2 != 0 {
            return None;
        }
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Slot {
    pub number: u8,
    pub rule: Rule,
    pub constant: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fix {
    Timing,
    Unsure,
    TiringPrompt,
}

struct Edit {
    range: Range<usize>,
    from: Vec<u8>,
    to: Vec<u8>,
    slot: Option<u8>,
}

pub(super) struct Row {
    pub fix: Fix,
    pub script: u32,
    pub code_len: usize,
    function: Range<usize>,
    digest: blake3::Hash,
    edits: Vec<Edit>,
}

impl Row {
    pub fn slots(&self) -> impl Iterator<Item = u8> + '_ {
        self.edits.iter().filter_map(|e| e.slot)
    }

    fn fits(&self, code: &[u8]) -> bool {
        self.code_len == code.len()
            && code
                .get(self.function.clone())
                .is_some_and(|f| blake3::hash(f) == self.digest)
            && self
                .edits
                .iter()
                .all(|e| code.get(e.range.clone()) == Some(&e.from))
    }
}

fn row(input: &mut Table<'_>) -> Option<Row> {
    let fix = match input.string("fix")? {
        "fix_script_time" => Fix::Timing,
        "fix_unsure_timing" => Fix::Unsure,
        "fix_tiring_prompt" => Fix::TiringPrompt,
        _ => return None,
    };
    let script = input.number("script")?.try_into().ok()?;
    let code_len = u32::try_from(input.number("code_len")?).ok()? as usize;
    let start = input.number("function")?;
    let function = start..start.checked_add(input.number("function_len")?)?;
    let digest = blake3::Hash::from_hex(input.string("blake3")?).ok()?;
    input.take("edits")?;
    input.take("=")?;
    input.take("[")?;
    let mut edits = vec![];
    while input.take("{").is_some() {
        let at = input.number("at")?;
        input.take(",")?;
        let from = input.bytes("from")?;
        input.take(",")?;
        let to = input.bytes("to")?;
        let slot = if input.take(",").is_some() {
            Some(input.number("slot")?.try_into().ok()?)
        } else {
            None
        };
        input.take("}")?;
        let range = at..at.checked_add(to.len())?;
        let load = matches!(to.as_slice(), [0xe8, 0x5e, _] | [0xef, 0x4d, _, _, _, _]);
        if range.start < start
            || range.end > function.end
            || from.len() != to.len()
            || from == to
            || load != slot.is_some()
            || (slot.is_none() && fix == Fix::Timing)
        {
            return None;
        }
        edits.push(Edit {
            range,
            from,
            to,
            slot,
        });
        if input.take(",").is_none() {
            break;
        }
    }
    input.take("]")?;
    (!edits.is_empty() && function.end <= code_len).then_some(Row {
        fix,
        script,
        code_len,
        function,
        digest,
        edits,
    })
}

pub(super) fn parse(text: &str) -> Option<(Vec<Row>, Vec<Slot>)> {
    let mut input = Table(text);
    let _ = input.take("# Site table: script-time-rows.");
    let mut slots = Vec::new();
    while input.take("[[slot]]").is_some() {
        let number = input.number("number")?.try_into().ok()?;
        let rule = match input.string("rule")? {
            "count" => Rule::Count,
            "mark" => Rule::Mark,
            "step" => Rule::Step,
            "share" => Rule::Share,
            "power" => Rule::Power,
            _ => return None,
        };
        let constant = input.scalar("constant")?.parse().ok()?;
        if !rule.admits(constant) {
            return None;
        }
        slots.push(Slot {
            number,
            rule,
            constant,
        });
    }
    let mut rows = Vec::new();
    while input.take("[[row]]").is_some() {
        rows.push(row(&mut input)?);
    }
    if !input.0.trim().is_empty() || slots.is_empty() {
        return None;
    }
    rows.sort_by_key(|r| r.script);
    slots.sort_by_key(|s| s.number);

    // One encoded operand per slot and vice versa. No two edits may overlap.
    let mut ranges = Vec::new();
    let mut pairs = Vec::new();
    for r in &rows {
        for e in &r.edits {
            ranges.push((r.script, e.range.start, e.range.end));
            if let Some(n) = e.slot {
                pairs.push((n, *e.to.get(2)?));
            }
        }
    }
    ranges.sort_unstable();
    pairs.sort_unstable();
    pairs.dedup();
    let mut operands: Vec<_> = pairs.iter().map(|p| p.1).collect();
    operands.sort_unstable();
    operands.dedup();
    if ranges
        .windows(2)
        .any(|w| w[0].0 == w[1].0 && w[0].2 > w[1].1)
        || slots.windows(2).any(|w| w[0].number == w[1].number)
        || operands.len() != pairs.len()
        || !pairs.iter().map(|p| p.0).eq(slots.iter().map(|s| s.number))
    {
        return None;
    }
    Some((rows, slots))
}

pub(super) fn of(rows: &[Row], script: u32) -> &[Row] {
    let start = rows.partition_point(|r| r.script < script);
    let end = rows.partition_point(|r| r.script <= script);
    &rows[start..end]
}

/// Several rows can share one function digest. Check every row against the
/// original code before writing any of them. An unmatched row stays stock.
pub(super) fn apply(rows: &[Row], code: &mut [u8], mut used: impl FnMut(u8)) {
    let matched: Vec<_> = rows.iter().filter(|r| r.fits(code)).collect();
    for row in matched {
        for edit in &row.edits {
            // fits checked the full range, and parsing requires equal lengths.
            code[edit.range.clone()].copy_from_slice(&edit.to);
        }
        row.slots().for_each(&mut used);
    }
}
