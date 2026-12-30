//! What names the player, one device or an account is taken out of a text that others will read (the zip of the logs, `player/logs.rs`).
//!
//! These are the rules of the launcher's report (`launcher/src-tauri/src/support.rs`: `redact_ids`, `redact_secrets`, the names and [`NOBODY`]), line by
//! line, without the library for patterns it has. Profiles' folders are not here: `player/logs.rs` knows them. Whoever changes a rule there changes it here.
use std::borrow::Cow;
use std::sync::OnceLock;

const REDACTED: &str = "<REDACTED>";
const SECRET_WORDS: [&str; 13] =
    ["token", "secret", "password", "passwd", "pwd", "webhook", "apikey", "api_key", "auth", "cookie", "session", "bearer", "private"];
/// Names that say nothing about who the player is, and are words of our own logs.
const NOBODY: [&str; 19] = [
    "user", "users", "admin", "administrator", "owner", "guest", "default", "public", "player", "gamer", "game", "home", "pc", "test", "windows",
    "native", "classic", "tequila", "launcher",
];

/// Names in lower case, and what stands for each.
type Names = Vec<(Vec<char>, &'static str)>;

/// `text` without them. Its ends of lines stay as they are.
pub(crate) fn clean(text: &str) -> String {
    static OWN: OnceLock<Names> = OnceLock::new();
    let own = OWN.get_or_init(|| {
        let var = |key| std::env::var(key).unwrap_or_default();
        let profile = var("USERPROFILE");
        // (The folder need not be called as the account is.)
        let folder = profile.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default();
        names(&[(folder, "<user>"), (var("USERNAME").as_str(), "<user>"), (var("COMPUTERNAME").as_str(), "<PC>")])
    });
    clean_of(text, own)
}

fn names(given: &[(&str, &'static str)]) -> Names {
    let mut names = Names::new();
    for &(name, with) in given {
        let name = name.trim();
        let small: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
        let nobody = NOBODY.iter().any(|nobody| name.eq_ignore_ascii_case(nobody));
        if name.chars().count() >= 2 && !name.contains(':') && !nobody && names.iter().all(|(known, _)| *known != small) {
            names.push((small, with));
        }
    }
    names
}

fn clean_of(text: &str, names: &Names) -> String {
    let mut out = String::with_capacity(text.len());
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end_matches(['\r', '\n']);
        out.push_str(&clean_line(line, names));
        out.push_str(&whole[line.len()..]);
    }
    out
}

fn clean_line(line: &str, names: &Names) -> String {
    let mut line = Cow::Borrowed(line);
    for (name, with) in names {
        replace(&mut line, |line, at| Some((at, name_ends(line, at, name)?, *with)));
    }
    if line.contains('@') {
        replace(&mut line, mail);
    }
    for rule in [bluetooth, device, mac, card, address, xbox, player, serial] {
        replace(&mut line, rule);
    }
    redact_secrets(&line)
}

/// From where to where of the line something else stands, and what.
type Found = Option<(usize, usize, &'static str)>;

/// Has `rule` look at each place of the line, and puts in what it finds. Behind that it goes on.
fn replace(line: &mut Cow<'_, str>, rule: impl Fn(&str, usize) -> Found) {
    let text: &str = line;
    let mut out = String::new();
    let mut last = 0;
    for (at, _) in text.char_indices() {
        if at >= last
            && let Some((from, to, with)) = rule(text, at)
        {
            out.push_str(&text[last..from]);
            out.push_str(with);
            last = to;
        }
    }
    if last > 0 {
        out.push_str(&text[last..]);
        *line = Cow::Owned(out);
    }
}

/// Whether a word can begin or end at this place: not between two of its characters.
fn edge(line: &str, at: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !(line[..at].chars().next_back().is_some_and(word) && line[at..].chars().next().is_some_and(word))
}

/// How many bytes from `at` on are of this kind. (Only ones of ASCII are asked about, so the end is always between two characters.)
fn run(line: &str, at: usize, of: impl Fn(u8) -> bool) -> usize {
    line.as_bytes()[at..].iter().take_while(|&&b| b.is_ascii() && of(b)).count()
}

/// How many bytes from `at` on are none of these and no space.
fn until(line: &str, at: usize, ends: &[char]) -> usize {
    line[at..].find(|c: char| c.is_whitespace() || ends.contains(&c)).unwrap_or(line.len() - at)
}

/// Whether `word` stands at this place, in whatever case.
fn stands(line: &str, at: usize, word: &str) -> bool {
    line.as_bytes()[at..].get(..word.len()).is_some_and(|there| there.eq_ignore_ascii_case(word.as_bytes()))
}

/// Where the name ends that begins here. (It can stand in a longer one, as in `jane-PC`: only letters and digits make it another word.)
fn name_ends(line: &str, at: usize, name: &[char]) -> Option<usize> {
    if line[..at].ends_with(char::is_alphanumeric) {
        return None;
    }
    let (mut wanted, mut end) = (name, at);
    for c in line[at..].chars() {
        if wanted.is_empty() {
            break;
        }
        // (One letter can be two in lower case.)
        for lower in c.to_lowercase() {
            wanted = wanted.strip_prefix(&[lower])?;
        }
        end += c.len_utf8();
    }
    (wanted.is_empty() && !line[end..].starts_with(char::is_alphanumeric)).then_some(end)
}

fn mail(line: &str, at: usize) -> Found {
    let first = *line.as_bytes().get(at)?;
    if !(first.is_ascii_alphanumeric() || first == b'_') || !edge(line, at) {
        return None;
    }
    let host = at + run(line, at, |b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b));
    if !line[host..].starts_with('@') {
        return None;
    }
    let host = host + 1;
    let whole = &line[host..host + run(line, host, |b| b.is_ascii_alphanumeric() || b".-".contains(&b))];
    whole.rmatch_indices('.').find_map(|(dot, _)| {
        let last = host + dot + 1;
        let end = last + run(line, last, |b| b.is_ascii_alphabetic());
        (end >= last + 2 && edge(line, end) && whole[..dot].split('.').all(|part| !part.is_empty())).then_some((at, end, "<EMAIL>"))
    })
}

/// The address of a Bluetooth LE device, at the end of the part of its path that says what it is (`..._rev&0509_c8a1b2c3d4e5#`). (The launcher leaves it.)
fn bluetooth(line: &str, at: usize) -> Found {
    let from = at + 1;
    let is = line[at..].starts_with('_') && run(line, from, |b| b.is_ascii_hexdigit()) == 12 && line[from + 12..].starts_with(['#', '\\']);
    is.then_some((from, from + 12, "<ID>"))
}

/// `\\?\hid#vid_054c&pid_0ce6#<the one device>#{<its class>}`
fn device(line: &str, at: usize) -> Found {
    const PARTS: [char; 2] = ['#', '\\'];
    let way = ["hid", "usb", "bthenum", "bthledevice", "swd", "pci"].into_iter().find(|way| stands(line, at, way) && line[at + way.len()..].starts_with(PARTS))?;
    let what = at + way.len() + 1;
    let end = what + until(line, what, &PARTS);
    if end == what || !line[end..].starts_with(PARTS) {
        return None;
    }
    let one = end + 1;
    let to = one + until(line, one, &PARTS);
    (to > one).then_some((one, to, "<ID>"))
}

/// `a4:53:85:12:9f:01`
fn mac(line: &str, at: usize) -> Found {
    let there = line.as_bytes()[at..].get(..17)?;
    let is = there.iter().enumerate().all(|(i, b)| if i % 3 == 2 { matches!(b, b':' | b'-') } else { b.is_ascii_hexdigit() });
    (is && edge(line, at) && edge(line, at + 17)).then_some((at, at + 17, "<ID>"))
}

/// `GPU-3f2b9c1a-1111-2222-3333-444455556666`
fn card(line: &str, at: usize) -> Found {
    if !stands(line, at, "GPU-") || !edge(line, at) || run(line, at + 4, |b| b.is_ascii_hexdigit()) != 8 || !line[at + 12..].starts_with('-') {
        return None;
    }
    let rest = run(line, at + 13, |b| b.is_ascii_hexdigit() || b == b'-');
    (rest >= 20).then_some((at, at + 13 + rest, "<ID>"))
}

/// One at home, or any with its port: four numbers alone are versions as well.
fn address(line: &str, at: usize) -> Found {
    let digit = |b: u8| b.is_ascii_digit();
    if !line.as_bytes().get(at)?.is_ascii_digit() || !edge(line, at) {
        return None;
    }
    let (mut parts, mut end) = ([0u16; 4], at);
    for (i, part) in parts.iter_mut().enumerate() {
        if i > 0 {
            line[end..].strip_prefix('.')?;
            end += 1;
        }
        let n = run(line, end, digit);
        *part = (1..=3).contains(&n).then(|| line[end..end + n].parse().ok())??;
        end += n;
    }
    let home = matches!(parts, [192, 168, ..] | [172, 16..=31, ..]);
    let port = line[end..].starts_with(':') && {
        let n = run(line, end + 1, digit);
        (2..=5).contains(&n) && edge(line, end + 1 + n)
    };
    (port || home && edge(line, end)).then_some((at, end, "<IP>"))
}

fn xbox(line: &str, at: usize) -> Found {
    const BEFORE: &str = "`xbox.id`, value: `";
    let from = at + BEFORE.len();
    stands(line, at, BEFORE).then(|| (from, line[from..].find('`').map_or(line.len(), |n| from + n), "<ID>"))
}

/// What players call their profile, as the launcher's log says it and the game's: `Player profile: Jane (p2)`, `profile p2 of 3 plays (Jane), with its saves in`.
/// The id stays.
fn player(line: &str, at: usize) -> Found {
    const LAUNCHER: &str = "Player profile: ";
    let is_id = |id: &str| id == "main" || id.strip_prefix('p').is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    if !edge(line, at) {
        return None;
    }
    let text = &line[at..];
    // (A name can have brackets as well: the last ones count.)
    if let Some(name) = text.strip_prefix(LAUNCHER) {
        let from = at + LAUNCHER.len();
        let ends = |&i: &usize| i > 0 && name[i + 2..].split_once(')').is_some_and(|(id, _)| is_id(id));
        let length = name.rmatch_indices(" (").map(|(i, _)| i).find(ends)?;
        return Some((from, from + length, "<PLAYER>"));
    }
    let (id, rest) = text.strip_prefix("profile ")?.split_once(" of ")?;
    let (listed, name) = rest.split_once(" plays (")?;
    if !is_id(id) || listed.is_empty() || !listed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let from = line.len() - name.len();
    Some((from, from + name.rfind("), with its saves in ")?, "<PLAYER>"))
}

/// `"serial_number": "S5GX123"`
fn serial(line: &str, at: usize) -> Found {
    const KEYS: [&str; 15] = [
        "serial number", "serial_number", "serial-number", "serialnumber", "serial no", "serial_no", "serial-no", "serialno", "serial", "gamer_tag",
        "gamertag", "xuid", "machine_guid", "machineguid", "hwid",
    ];
    if !edge(line, at) {
        return None;
    }
    KEYS.into_iter().filter(|key| stands(line, at, key)).find_map(|key| {
        let after = &line[at + key.len()..];
        let after = after.strip_prefix('"').unwrap_or(after).trim_start().strip_prefix([':', '='])?.trim_start();
        let after = after.strip_prefix('"').unwrap_or(after);
        let from = line.len() - after.len();
        let to = from + until(line, from, &['"', ',', ';', '}']);
        (to > from).then_some((from, to, "<ID>"))
    })
}

/// Lines with the address of a webhook, what is behind `Bearer`, and the value of a `key=value` or `"key": "value"` whose key names a secret.
fn redact_secrets(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if ["/webhooks/", "hooks.slack.com"].iter().any(|m| lower.contains(m)) {
        return format!("{REDACTED} (line with a webhook URL removed)");
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(['=', ':']) {
        let (head, after) = (&rest[..at], &rest[at + 1..]);
        let key = head.trim_end_matches(['"', '\'']).rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).next().unwrap_or_default();
        out.push_str(&rest[..=at]);
        rest = after;
        let key = key.to_ascii_lowercase();
        // (`C:\...` and `https://` are no keys with a value.)
        if after.starts_with("//") || after.starts_with('\\') || !SECRET_WORDS.iter().any(|word| key.contains(word)) {
            continue;
        }
        let value = after.trim_start();
        let length = if let Some(inner) = value.strip_prefix('"') {
            inner.find('"').map_or(value.len(), |end| end + 2)
        } else {
            let scheme = if stands(value, 0, "bearer ") { "bearer ".len() } else { 0 };
            scheme + until(value, scheme, &[',', ';', '}'])
        };
        if length > 0 {
            out.push_str(&after[..after.len() - value.len()]);
            out.push_str(REDACTED);
            rest = &value[length..];
        }
    }
    out.push_str(rest);
    if let Some(at) = out.to_ascii_lowercase().find("bearer ") {
        let from = at + "bearer ".len();
        let to = from + until(&out, from, &[]);
        out.replace_range(from..to, REDACTED);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(text: &str) -> String {
        clean_of(text, &names(&[("Jane Doe", "<user>"), ("jane doe", "<user>"), ("User", "<user>"), ("JANES-RIG", "<PC>")]))
    }

    /// (The launcher's own cases, `what_names_a_device_an_account_or_a_network_is_taken_out`.)
    #[test]
    fn what_names_a_device_an_account_or_a_network_is_taken_out() {
        for (text, clean) in [
            (
                r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#b&d3e9ee4&8&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
                r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#<ID>#{4d1e55b2-f16f-11cf-88cb-001111000030}",
            ),
            (r"path=\\?\hid#dev_vid&02045e_rev&0509_c8a1b2c3d4e5#9&1&0&0000#{4d1e} pad=x", r"path=\\?\hid#dev_vid&02045e_rev&0509_<ID>#<ID>#{4d1e} pad=x"),
            (r"HID\VID_054C&PID_0CE6&MI_03\9&7CC23DF&0&0000", r"HID\VID_054C&PID_0CE6&MI_03\<ID>"),
            ("pad a4:53:85:12:9f:01 joined", "pad <ID> joined"),
            ("GPU-3f2b9c1a-1111-2222-3333-444455556666", "<ID>"),
            ("at 192.168.1.20 and 84.12.3.9:4711", "at <IP> and <IP>:4711"),
            ("mail jane@example.co.uk now, <j.d+x@mail.example.org>.", "mail <EMAIL> now, <<EMAIL>>."),
            (r#"{"serial_number": "S5GX123", "xuid": 2533274}"#, r#"{"serial_number": "<ID>", "xuid": <ID>}"#),
            ("Gamertag: Jane123", "Gamertag: <ID>"),
            ("`xbox.id`, value: `25 33` end", "`xbox.id`, value: `<ID>` end"),
            ("[launcher] Player profile: Jane (x) Doe (p2)", "[launcher] Player profile: <PLAYER> (p2)"),
            ("INFO x: profile main of 2 plays (Jane), with its saves in data", "INFO x: profile main of 2 plays (<PLAYER>), with its saves in data"),
        ] {
            assert_eq!(cleaned(text), clean, "{text}");
            assert_eq!(cleaned(clean), clean, "what is clean stays as it is");
        }
    }

    #[test]
    fn names_are_whole_words_and_a_common_one_stays() {
        assert_eq!(cleaned("on Janes-Rig by JANE DOE's hand, Jane Does, xjanes-rig"), "on <PC> by <user>'s hand, Jane Does, xjanes-rig");
        assert_eq!(cleaned("user mode"), "user mode");
        assert!(names(&[("", "x"), ("J", "x"), ("a:b", "x"), ("Tequila", "x"), ("PC", "x")]).is_empty());
        assert_eq!(clean_of("bei ЖЕНЯ.txt", &names(&[("Женя", "<user>")])), "bei <user>.txt");
    }

    #[test]
    fn secrets_are_taken_out() {
        for (text, clean) in [
            ("token=abc123 next=1", "token=<REDACTED> next=1"),
            (r#"{"apiKey": "zzz", "ok": "yes"}"#, r#"{"apiKey": <REDACTED>, "ok": "yes"}"#),
            ("Authorization: Bearer abc.def", "Authorization: <REDACTED>"),
            ("header Bearer xyz end", "header Bearer <REDACTED> end"),
            ("LARP_PASSWORD=hunter2", "LARP_PASSWORD=<REDACTED>"),
        ] {
            assert_eq!(cleaned(text), clean);
        }
        assert!(!cleaned("posting to https://discord.com/api/webhooks/1/abc").contains("abc"));
    }

    #[test]
    fn everything_else_stays_byte_for_byte() {
        for text in [
            "driver 32.0.16.2147; dlss 310.5.2.0, sl 2.9.0.0, sdk 10.0.22000.0",
            "2026-12-26T18:49:49.973253Z  INFO x::y: a=1 b=[2, 3] c=0x887a0006",
            "larp: unhandled exception 0xc0000005 at larp-image-b99f876b74d4a77f.dll+0x54c59a8 (read 0x34: nothing mapped there)",
            "serialized 12 lists; the serial queue",
            "[launcher] Player profile: p2",
            "the profile main of the game plays (as it was)",
            r"D:\Games\GTA\tequila.exe",
            "https://github.com/recompdev/tequila",
            "hdr = on\r\nfps_limit=60\n\r\n\nshown: \u{df}\u{4e2d}\u{6587} @ 60 Hz, a@b, _",
            "",
            "\n",
        ] {
            assert_eq!(cleaned(text), text);
        }
    }
}
