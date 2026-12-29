//! Puts a player's `.ini` values into the `.ini` of a mod update.
//!
//! The new file gives the sections, order, comments, line endings and new keys.
//! Only values change in it. Section and key names match without regard to case;
//! the nth `key=` of a section matches the nth.
//!
//! With the previous version's shipped file (`base`), only values the player
//! changed from it are carried over, and a key the author dropped goes unless
//! the player had changed it. Without it, every value of the player's wins and
//! every key of theirs stays. Keys the new file lacks are added at the end of
//! their section, without the player's comments. A key the player deleted comes
//! back with the new default.
//!
//! It works on bytes, so any ASCII-compatible code page passes through.

use std::collections::{BTreeMap as Map, BTreeSet as Set};

const LIMIT: usize = 4 * 1024 * 1024;
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Section and key in lower case, and which of them in the section it is.
type Id = (Vec<u8>, Vec<u8>, usize);

struct Line<'a> {
    /// Without its line ending.
    text: &'a [u8],
    end: &'a [u8],
    /// Lower case; empty before the first header.
    section: Vec<u8>,
    key: Option<Key>,
}

struct Key {
    id: Id,
    value: std::ops::Range<usize>,
}

/// None when a file is not plain `.ini`: binary, UTF-16, very large, or with a
/// line that is no section, comment or `key=value`.
fn parse(bytes: &[u8]) -> Option<Vec<Line<'_>>> {
    if bytes.len() > LIMIT || bytes.contains(&0) {
        return None;
    }
    let mut section = Vec::new();
    let mut seen: Map<(Vec<u8>, Vec<u8>), usize> = Map::new();
    let mut lines = Vec::new();
    for whole in bytes.split_inclusive(|&b| b == b'\n') {
        let cut = if whole.ends_with(b"\r\n") {
            2
        } else {
            usize::from(whole.ends_with(b"\n"))
        };
        let (text, end) = whole.split_at(whole.len() - cut);
        let trimmed = text.trim_ascii();
        let mut key = None;
        if trimmed.is_empty() || matches!(trimmed[0], b';' | b'#') {
        } else if trimmed[0] == b'[' {
            let close = trimmed.iter().rposition(|&b| b == b']')?;
            section = trimmed[1..close].trim_ascii().to_ascii_lowercase();
        } else {
            let equals = text.iter().position(|&b| b == b'=')?;
            let name = text[..equals].trim_ascii().to_ascii_lowercase();
            if name.is_empty() {
                return None;
            }
            let count = seen.entry((section.clone(), name.clone())).or_default();
            key = Some(Key {
                id: (section.clone(), name, *count),
                value: value(text, equals + 1),
            });
            *count += 1;
        }
        lines.push(Line {
            text,
            end,
            section: section.clone(),
            key,
        });
    }
    Some(lines)
}

/// Where the value is: without the blanks around it, and without a comment,
/// which is a `;` after a value and a blank.
fn value(text: &[u8], from: usize) -> std::ops::Range<usize> {
    let start = from + (text[from..].len() - text[from..].trim_ascii_start().len());
    let rest = &text[start..];
    let comment = (1..rest.len())
        .find(|&i| rest[i] == b';' && rest[i - 1].is_ascii_whitespace())
        .unwrap_or(rest.len());
    start..start + rest[..comment].trim_ascii_end().len()
}

fn values<'a>(lines: &[Line<'a>]) -> Map<Id, &'a [u8]> {
    lines
        .iter()
        .filter_map(|line| {
            let key = line.key.as_ref()?;
            Some((key.id.clone(), &line.text[key.value.clone()]))
        })
        .collect()
}

/// The new file with the player's settings, or None when one of the two is not
/// plain `.ini` and nothing can be said.
pub(super) fn merge(base: Option<&[u8]>, user: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let strip = |b: &[u8]| b.strip_prefix(BOM).unwrap_or(b).to_vec();
    let (user, body) = (strip(user), strip(new));
    let base = base.map(strip);
    let user = parse(&user)?;
    let lines = parse(&body)?;
    // (An unreadable old default is as good as none.)
    let base = base.as_deref().and_then(parse).map(|b| values(&b));
    let theirs = values(&user);
    let ours = values(&lines);
    let changed = |id: &Id, value: &[u8]| {
        base.as_ref()
            .is_none_or(|base| base.get(id).is_none_or(|old| *old != value))
    };

    // Keys of the player's that the new file lacks, by section.
    let mut extra: Map<&[u8], Vec<&[u8]>> = Map::new();
    let mut headers: Map<&[u8], &[u8]> = Map::new();
    for line in &user {
        if line.text.trim_ascii_start().starts_with(b"[") {
            headers.entry(&line.section).or_insert(line.text);
        }
        if let Some(key) = &line.key
            && !ours.contains_key(&key.id)
            && changed(&key.id, theirs[&key.id])
        {
            extra.entry(&line.section).or_default().push(line.text);
        }
    }

    let eol: &[u8] = lines
        .iter()
        .map(|line| line.end)
        .find(|end| !end.is_empty())
        .unwrap_or(b"\r\n");
    // After the last line of a section that is not blank.
    let mut after: Map<usize, &[u8]> = Map::new();
    let mut have = Set::new();
    for section in extra.keys() {
        let last = lines
            .iter()
            .rposition(|line| line.section == *section && !line.text.trim_ascii().is_empty());
        if let Some(last) = last {
            after.insert(last, section);
            have.insert(*section);
        }
    }

    let mut out = Vec::new();
    if new.starts_with(BOM) {
        out.extend(BOM);
    }
    let push = |out: &mut Vec<u8>, text: &[u8]| {
        if !out.is_empty() && out != BOM && !out.ends_with(b"\n") {
            out.extend(eol);
        }
        out.extend(text);
        out.extend(eol);
    };
    // Keys before any header, where the new file has none of those.
    if !have.contains(&b""[..])
        && let Some(keys) = extra.get(&b""[..])
    {
        for text in keys {
            push(&mut out, text);
        }
    }
    for (index, line) in lines.iter().enumerate() {
        match &line.key {
            Some(key)
                if theirs.get(&key.id).is_some_and(|value| {
                    *value != &line.text[key.value.clone()] && changed(&key.id, value)
                }) =>
            {
                out.extend(&line.text[..key.value.start]);
                out.extend(theirs[&key.id]);
                let tail = &line.text[key.value.end..];
                if tail.starts_with(b";") {
                    out.push(b' ');
                }
                out.extend(tail);
            }
            _ => out.extend(line.text),
        }
        out.extend(line.end);
        if let Some(section) = after.get(&index) {
            let ended = out.ends_with(b"\n");
            for text in &extra[section] {
                push(&mut out, text);
            }
            // (A file without a last line ending stays without one.)
            if !ended && index + 1 == lines.len() {
                out.truncate(out.len() - eol.len());
            }
        }
    }
    for (section, keys) in &extra {
        if section.is_empty() || have.contains(section) {
            continue;
        }
        push(&mut out, b"");
        push(&mut out, headers[section]);
        for text in keys {
            push(&mut out, text);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(base: Option<&str>, user: &str, new: &str) -> String {
        let out = merge(base.map(str::as_bytes), user.as_bytes(), new.as_bytes()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn keeps_the_new_file_and_the_players_changes() {
        let base = "; old\n[Main]\nSpeed=1\nColor=red\n";
        let user = "; old\n[main]\nSPEED = 9\nColor=red\n";
        let new = "; New header\n[Main]\n; how fast\nSpeed = 2 ; units\nColor=blue\nAdded=1\n\n# more\n[Extra]\nOn=true\n";
        assert_eq!(
            run(Some(base), user, new),
            new.replace("Speed = 2 ; units", "Speed = 9 ; units")
        );
    }

    #[test]
    fn without_the_old_default_the_players_values_win() {
        assert_eq!(
            run(None, "[a]\nx=1\nmine=2\n", "[a]\nx=5\ny=6\n\n[b]\nz=0\n"),
            "[a]\nx=1\ny=6\nmine=2\n\n[b]\nz=0\n"
        );
    }

    #[test]
    fn dropped_and_added_keys() {
        let base = "[a]\nkept=1\ngone=1\ntuned=1\n";
        let user = "[a]\nkept=1\ngone=1\ntuned=7\nown=3\n\n[Mine]\nk=v\n";
        assert_eq!(
            run(Some(base), user, "[a]\nkept=1\n"),
            "[a]\nkept=1\ntuned=7\nown=3\n\n[Mine]\nk=v\n"
        );
    }

    #[test]
    fn duplicates_and_keys_without_a_section() {
        let base = "top=0\n[a]\ni=1\ni=2\n";
        let user = "top=5\nloose=1\n[a]\ni=1\ni=8\ni=9\n";
        assert_eq!(
            run(Some(base), user, "top=0\n[a]\ni=1\ni=2\n"),
            "top=0\n[a]\ni=1\ni=8\ni=9\n".replace("top=0\n", "top=5\nloose=1\n")
        );
        // A player's global key, where the new file has only sections.
        assert_eq!(run(None, "g=1\n", "[a]\nx=1\n"), "g=1\n[a]\nx=1\n");
    }

    #[test]
    fn empty_values() {
        let base = "a=1\nb=\nc= ; note\nd=\n";
        assert_eq!(
            run(Some(base), "a=\nb=2\nc= ; note\nd=\n", "a=1\nb=\nc= ; note\nd=4\n"),
            "a=\nb=2\nc= ; note\nd=4\n"
        );
        assert_eq!(run(None, "s=,\n", "s=;\n"), "s=,\n");
    }

    #[test]
    fn line_endings_bom_and_code_pages_follow_the_new_file() {
        assert_eq!(
            run(None, "x=1\nmine=2\n", "[a]\r\ny=0\r\n"),
            "x=1\r\nmine=2\r\n[a]\r\ny=0\r\n"
        );
        assert_eq!(run(None, "x=1\r\n", "x=0\ny=2"), "x=1\ny=2");
        assert_eq!(run(None, "x=0\r\nz=3\r\n", "x=0"), "x=0\r\nz=3");
        assert_eq!(run(None, "\u{feff}x=1\n", "\u{feff}x=0\n"), "\u{feff}x=1\n");
        assert_eq!(
            merge(None, b"name=Jos\xe9\n", b"name=\n").unwrap(),
            b"name=Jos\xe9\n"
        );
    }

    #[test]
    fn what_is_no_ini_is_not_merged() {
        let good = b"[a]\nx=1\n";
        for bad in [
            &b"MZ\x90\0\x03"[..],
            b"\xff\xfe[\0a\0]\0",
            b"just some text",
            b"[open\nx=1",
            b"=5",
        ] {
            assert_eq!(merge(None, bad, good), None);
            assert_eq!(merge(None, good, bad), None);
        }
    }
}
