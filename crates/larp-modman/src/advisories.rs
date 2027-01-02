//! Warnings about particular mod files, from `ModLibrary/advisories.json`. They warn and nothing more: no file is blocked,
//! moved or loaded because of one.
//!
//! ```json
//! {
//!   "schema": 1,
//!   "serial": 3,
//!   "advisories": [{
//!     "id": "example-crash",
//!     "files": ["example.asi"],
//!     "sha256": ["<64 hex digits>"],
//!     "tequila_below": "2.0.1",
//!     "message": "Crashes when the map opens.",
//!     "url": "https://example.com/notes"
//!   }]
//! }
//! ```
//!
//! `id`, `files` and `message` are required. An advisory is about a file whose name is in `files` (in any case) and, where they
//! are given, whose SHA-256 is in `sha256`, under a Tequila older than `tequila_below`. Unknown fields are ignored. A known field
//! that cannot be read refuses the whole file, so that a typo does not widen what an advisory is about.

use std::{collections::BTreeMap, fs, io::Read as _, path::Path};

use crate::manifest::Json;

/// Where the advisories are kept, below the Tequila folder.
pub const FILE: &str = "ModLibrary/advisories.json";
pub const SCHEMA_VERSION: u64 = 1;
/// A larger file is refused.
const MAX_SIZE: u64 = 2 * 1024 * 1024;
/// Longer texts are cut.
const MAX_TEXT: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Advisories {
    pub serial: u64,
    pub list: Vec<Advisory>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advisory {
    pub id: String,
    pub files: Vec<String>,
    /// Empty for every build of the files.
    pub sha256: Vec<String>,
    /// A version, which [`parse`] has checked.
    pub tequila_below: Option<String>,
    pub message: String,
    pub url: String,
}

impl Advisory {
    /// Whether this is about the file called `name` with this SHA-256, under this version of Tequila.
    pub fn matches(&self, name: &str, sha256: &str, tequila: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(name))
            && (self.sha256.is_empty()
                || self.sha256.iter().any(|h| h.eq_ignore_ascii_case(sha256)))
            && self.tequila_below.as_deref().is_none_or(|below| {
                // A version of Tequila that cannot be read is warned about too.
                precedence(tequila)
                    .is_none_or(|own| precedence(below).is_some_and(|below| own < below))
            })
    }

    pub fn warning(&self) -> String {
        let link = if self.url.starts_with("https://") {
            format!(" ({})", self.url)
        } else {
            String::new()
        };
        format!("advisory {}: {}{link}", self.id, self.message)
    }
}

impl Advisories {
    /// The warnings for the file called `name` with this SHA-256, under this version of Tequila.
    pub fn warnings<'a>(
        &'a self,
        name: &'a str,
        sha256: &'a str,
        tequila: &'a str,
    ) -> impl Iterator<Item = String> + 'a {
        self.list
            .iter()
            .filter(move |a| a.matches(name, sha256, tequila))
            .map(Advisory::warning)
    }
}

/// The advisories stored in the Tequila folder `root`. With no file, or one that cannot be used, there are none; for the
/// latter the second value says why.
pub fn load(root: &Path) -> (Advisories, Option<String>) {
    let mut text = String::new();
    let read = fs::File::open(root.join(FILE))
        .and_then(|f| f.take(MAX_SIZE + 1).read_to_string(&mut text));
    let found = match read {
        Ok(n) if n as u64 > MAX_SIZE => Err("the file is too large".into()),
        Ok(_) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Default::default(),
        Err(e) => Err(e.to_string()),
    };
    match found {
        Ok(found) => (found, None),
        Err(why) => (
            Advisories::default(),
            Some(format!("{FILE} not used: {why}")),
        ),
    }
}

/// Reads the text of an `advisories.json`.
pub fn parse(text: &str) -> Result<Advisories, String> {
    let Json::Object(mut top) = Json::parse(text.trim_start_matches('\u{feff}'))? else {
        return Err("not an object".into());
    };
    if whole(top.remove("schema")) != Some(SCHEMA_VERSION) {
        return Err(format!("only schema {SCHEMA_VERSION} is supported"));
    }
    let serial = whole(top.remove("serial")).ok_or("serial is not a whole number")?;
    let Some(Json::Array(items)) = top.remove("advisories") else {
        return Err("advisories is not a list".into());
    };
    let list = items
        .into_iter()
        .enumerate()
        .map(|(at, item)| advisory(item).map_err(|why| format!("advisory {}: {why}", at + 1)))
        .collect::<Result<_, _>>()?;
    Ok(Advisories { serial, list })
}

fn advisory(value: Json) -> Result<Advisory, String> {
    let Json::Object(mut fields) = value else {
        return Err("not an object".into());
    };
    let id = required(&mut fields, "id")?;
    let files = texts(&mut fields, "files")?;
    if files.is_empty()
        || files
            .iter()
            .any(|f| f.is_empty() || f.contains(['/', '\\']))
    {
        return Err("files must list file names, without folders".into());
    }
    let sha256 = texts(&mut fields, "sha256")?;
    if sha256
        .iter()
        .any(|h| h.len() != 64 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("sha256 must list hashes of 64 hex digits".into());
    }
    let tequila_below = optional(&mut fields, "tequila_below")?;
    if tequila_below
        .as_deref()
        .is_some_and(|v| precedence(v).is_none())
    {
        return Err("tequila_below is not a version".into());
    }
    let message = required(&mut fields, "message")?;
    let url = optional(&mut fields, "url")?.unwrap_or_default();
    Ok(Advisory {
        id,
        files,
        sha256,
        tequila_below,
        message,
        url: printable(&url),
    })
}

fn whole(value: Option<Json>) -> Option<u64> {
    match value {
        Some(Json::Number(n)) => n.parse().ok(),
        _ => None,
    }
}

fn optional(fields: &mut BTreeMap<String, Json>, name: &str) -> Result<Option<String>, String> {
    match fields.remove(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(text)) => Ok(Some(text)),
        Some(_) => Err(format!("{name} is not a string")),
    }
}

fn required(fields: &mut BTreeMap<String, Json>, name: &str) -> Result<String, String> {
    optional(fields, name)?
        .map(|text| printable(&text))
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{name} is missing"))
}

/// A list of strings, empty when left out.
fn texts(fields: &mut BTreeMap<String, Json>, name: &str) -> Result<Vec<String>, String> {
    let not_texts = || format!("{name} is not a list of strings");
    match fields.remove(name) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(items)) => items
            .into_iter()
            .map(|item| match item {
                Json::String(text) => Ok(text),
                _ => Err(not_texts()),
            })
            .collect(),
        Some(_) => Err(not_texts()),
    }
}

/// One line without control characters: these texts are shown in a terminal too.
fn printable(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TEXT)
        .collect();
    line.trim().to_owned()
}

/// What versions are ordered by: the numbers, whether it is a release, and the pre-release identifiers.
type Precedence<'a> = ([u64; 3], bool, Vec<(bool, u64, &'a str)>);

/// `major[.minor[.patch]][-pre][+build]`, ordered as semantic versions are.
fn precedence(version: &str) -> Option<Precedence<'_>> {
    let version = version.split_once('+').map_or(version, |(v, _)| v);
    let (numbers, pre) = match version.split_once('-') {
        Some((numbers, pre)) => (numbers, Some(pre)),
        None => (version, None),
    };
    let digits = |s: &str| {
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let mut core = [0; 3];
    for (at, part) in numbers.split('.').enumerate() {
        *core.get_mut(at)? = digits(part)?;
    }
    let mut identifiers = Vec::new();
    for part in pre.into_iter().flat_map(|pre| pre.split('.')) {
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return None;
        }
        // Numbers come before words and compare as numbers.
        identifiers.push(digits(part).map_or((true, 0, part), |n| (false, n, "")));
    }
    Some((core, pre.is_none(), identifiers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const HASH: &str = "abababababababababababababababababababababababababababababababab";

    fn one(extra: &str) -> Advisory {
        parse(&format!(
            r#"{{"schema":1,"serial":1,"advisories":[{{"id":"x","files":["Bad.asi"],"message":"Crashes."{extra}}}]}}"#
        ))
        .unwrap()
        .list
        .remove(0)
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let found = parse(
            r#"{"schema":1,"serial":7,"releases":[{"url":"https://example.com/x.dll"}],"later":{"a":[1]},
                "advisories":[{"id":"x","files":["bad.asi"],"message":"Crashes.","severity":3}]}"#,
        )
        .unwrap();
        assert_eq!(found.serial, 7);
        assert_eq!(
            found.warnings("bad.asi", HASH, "2.0.0").collect::<Vec<_>>(),
            ["advisory x: Crashes."]
        );
    }

    #[test]
    fn a_file_name_matches_in_any_case() {
        let advisory = one("");
        assert!(advisory.matches("bad.ASI", HASH, "2.0.0"));
        assert!(!advisory.matches("good.asi", HASH, "2.0.0"));
        assert!(!advisory.matches("bad.asi.bak", HASH, "2.0.0"));
    }

    #[test]
    fn a_listed_hash_must_match() {
        let advisory = one(&format!(r#","sha256":["{}"]"#, HASH.to_ascii_uppercase()));
        assert!(advisory.matches("bad.asi", HASH, "2.0.0"));
        assert!(!advisory.matches("bad.asi", &"c".repeat(64), "2.0.0"));
        assert!(one(r#","sha256":[]"#).matches("bad.asi", HASH, "2.0.0"));
    }

    #[test]
    fn tequila_below_orders_versions() {
        let advisory = one(r#","tequila_below":"2.0.0""#);
        for older in ["1.9.9", "2.0.0-rc1", "unknown"] {
            assert!(advisory.matches("bad.asi", HASH, older), "{older}");
        }
        for not_older in ["2.0.0", "2.0.0+build.5", "2.0.1", "2.1.0-rc1", "10.0.0"] {
            assert!(!advisory.matches("bad.asi", HASH, not_older), "{not_older}");
        }
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
        ];
        for pair in ordered.windows(2) {
            assert!(
                precedence(pair[0]).unwrap() < precedence(pair[1]).unwrap(),
                "{pair:?}"
            );
        }
        assert_eq!(precedence("2.1"), precedence("2.1.0"));
    }

    #[test]
    fn unreadable_fields_refuse_the_file() {
        for bad in [
            r#""files":["a.asi"],"message":"m""#,
            r#""id":"x","message":"m""#,
            r#""id":"x","files":["a.asi"]"#,
            r#""id":"x","files":["mods/a.asi"],"message":"m""#,
            r#""id":"x","files":"a.asi","message":"m""#,
            r#""id":"x","files":["a.asi"],"message":"m","sha256":["12"]"#,
            r#""id":"x","files":["a.asi"],"message":"m","tequila_below":"soon""#,
            r#""id":"x","files":["a.asi"],"message":"m","tequila_below":"1.2.3.4""#,
        ] {
            let text = format!(r#"{{"schema":1,"serial":1,"advisories":[{{{bad}}}]}}"#);
            assert!(parse(&text).is_err(), "{bad}");
        }
        assert!(parse(r#"{"schema":2,"serial":1,"advisories":[]}"#).is_err());
    }

    #[test]
    fn texts_are_made_one_printable_line() {
        let advisory = one(r#","url":"http://example.com/\u001b""#);
        assert_eq!(advisory.warning(), "advisory x: Crashes.");
        let found = parse(
            r#"{"schema":1,"serial":1,"advisories":[{"id":"x","files":["a.asi"],"message":"a\u001b[2J\nb","url":"https://example.com/n"}]}"#,
        )
        .unwrap();
        assert_eq!(
            found.list[0].warning(),
            "advisory x: a [2J b (https://example.com/n)"
        );
    }

    #[test]
    fn a_missing_or_damaged_file_gives_no_advisories() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "tq-advisories-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("ModLibrary")).unwrap();
        assert_eq!(load(&root), (Advisories::default(), None));
        fs::write(root.join(FILE), "{broken").unwrap();
        let (found, why) = load(&root);
        assert!(found.list.is_empty());
        assert!(why.unwrap().contains("advisories.json not used"));
        fs::write(
            root.join(FILE),
            r#"{"schema":1,"serial":2,"advisories":[]}"#,
        )
        .unwrap();
        assert_eq!(load(&root).0.serial, 2);
        fs::remove_dir_all(root).unwrap();
    }
}
