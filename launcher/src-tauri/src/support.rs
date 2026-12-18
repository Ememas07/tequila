//! Support bundle: one anonymized text report a tester can paste when asking
//! for help (version, hardware, launcher settings, `LARP_*` values and the end
//! of the session log). The user folder and name become `<USER>`, other
//! personal paths are cut down to their file name, and anything that looks
//! like a token, webhook or password is replaced by `<REDACTED>`.

use std::{fmt::Write as _, fs, path::Path};

use anyhow::{Context, Result};

use crate::{config::Config, hardware::Hardware};

pub const LOG_TAIL_LINES: usize = 300;
const REDACTED: &str = "<REDACTED>";
const SECRET_WORDS: &[&str] = &[
    "token", "secret", "password", "passwd", "pwd", "webhook", "apikey", "api_key", "auth",
    "cookie", "session", "bearer", "private",
];

/// Replaces the user's identity and secrets in `text`.
pub struct Anonymizer {
    /// Lower-cased prefixes that are replaced by `<USER>` (user profile path).
    profiles: Vec<String>,
    /// Lower-cased user names, replaced by `<USER>` as whole words.
    names: Vec<String>,
}

impl Anonymizer {
    pub fn from_env() -> Self {
        let var = |key| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
        let profile = var("USERPROFILE").or_else(|| var("HOME"));
        let name = var("USERNAME").or_else(|| var("USER")).or_else(|| {
            profile
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .map(|n| n.to_string_lossy().into_owned())
        });
        Self::new(profile.as_deref(), name.as_deref())
    }

    pub fn new(profile: Option<&str>, name: Option<&str>) -> Self {
        let mut profiles = Vec::new();
        if let Some(profile) = profile {
            let back = profile.trim_end_matches(['\\', '/']).replace('/', "\\");
            if back.len() > 3 {
                profiles.push(back.to_lowercase());
                profiles.push(back.replace('\\', "/").to_lowercase());
                profiles.push(back.replace('\\', "\\\\").to_lowercase());
            }
        }
        let names = name
            .map(str::trim)
            .filter(|n| n.chars().count() >= 2)
            .map(|n| vec![n.to_lowercase()])
            .unwrap_or_default();
        Self { profiles, names }
    }

    pub fn clean(&self, text: &str) -> String {
        text.lines()
            .map(|line| self.clean_line(line))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn clean_line(&self, line: &str) -> String {
        let mut out = line.to_owned();
        for prefix in &self.profiles {
            out = replace_ci(&out, prefix, "<USER>");
        }
        for name in &self.names {
            out = replace_word_ci(&out, name, "<USER>");
        }
        redact_secrets(&out)
    }
}

/// ASCII case-insensitive replacement (paths and user names on Windows).
fn replace_ci(text: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        // Non-ASCII case folding changed byte offsets: fall back to exact case.
        return text.replace(needle, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(needle) {
        if at < last {
            continue;
        }
        out.push_str(&text[last..at]);
        out.push_str(with);
        last = at + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn replace_word_ci(text: &str, needle: &str, with: &str) -> String {
    let lower = text.to_lowercase();
    if needle.is_empty() || lower.len() != text.len() {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(needle) {
        let end = at + needle.len();
        let before = at == 0 || !is_word_byte(bytes[at - 1]);
        let after = end == bytes.len() || !is_word_byte(bytes[end]);
        if at < last || !before || !after {
            continue;
        }
        out.push_str(&text[last..at]);
        out.push_str(with);
        last = end;
    }
    out.push_str(&text[last..]);
    out
}

fn looks_secret(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|word| key.contains(word))
}

/// Redacts webhook URLs, `Bearer` values and `key=value` / `"key": "value"`
/// pairs whose key names a secret.
fn redact_secrets(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if ["/api/webhooks/", "/webhooks/", "hooks.slack.com"]
        .iter()
        .any(|m| lower.contains(m))
    {
        return format!("{REDACTED} (line with a webhook URL removed)");
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = rest.find(['=', ':']) {
        let (head, tail) = rest.split_at(pos);
        let sep = &tail[..1];
        let after = &tail[1..];
        let key = head
            .trim_end_matches(['"', '\''])
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .next()
            .unwrap_or("");
        out.push_str(head);
        out.push_str(sep);
        // `C:\...` drive letters and `https://` are not key/value pairs.
        let is_pair = !key.is_empty() && !after.starts_with("//") && !after.starts_with('\\');
        if is_pair && looks_secret(key.trim_matches('"')) {
            let trimmed = after.trim_start();
            let skipped = after.len() - trimmed.len();
            let value_len = if let Some(inner) = trimmed.strip_prefix('"') {
                inner.find('"').map_or(trimmed.len(), |end| end + 2)
            } else {
                // `Authorization: Bearer <token>` hides the scheme and the token.
                let scheme = if trimmed.to_ascii_lowercase().starts_with("bearer ") {
                    "bearer ".len()
                } else {
                    0
                };
                scheme
                    + trimmed[scheme..]
                            .find(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '}')
                        .unwrap_or(trimmed.len() - scheme)
            };
            if value_len > 0 {
                out.push_str(&after[..skipped]);
                out.push_str(REDACTED);
                rest = &trimmed[value_len..];
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    redact_bearer(&out)
}

fn redact_bearer(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    match lower.find("bearer ") {
        Some(at) => {
            let start = at + "bearer ".len();
            let end = line[start..]
                .find(char::is_whitespace)
                .map_or(line.len(), |e| start + e);
            format!("{}{REDACTED}{}", &line[..start], &line[end..])
        }
        None => line.to_owned(),
    }
}

/// Keeps the last `count` lines of `text`.
pub fn tail(text: &str, count: usize) -> &str {
    let mut seen = 0;
    for (at, _) in text.rmatch_indices('\n') {
        if at + 1 == text.len() {
            continue;
        }
        seen += 1;
        if seen == count {
            return &text[at + 1..];
        }
    }
    text
}

fn read_tail(path: &Path, count: usize) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    // Only the end matters; logs can grow large over many sessions.
    let start = bytes.len().saturating_sub(count * 400);
    let text = String::from_utf8_lossy(&bytes[start..]);
    Some(tail(&text, count).trim_end().to_owned())
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

pub struct Inputs<'a> {
    pub version: &'a str,
    pub build_id: &'a str,
    pub hardware: &'a Hardware,
    pub config: Option<&'a Config>,
    pub config_error: Option<String>,
    pub last_launch_env: &'a [(String, String)],
    pub inherited_env: &'a [(String, String)],
    pub log_name: &'a str,
    pub log_tail: Option<String>,
}

pub fn build(inputs: &Inputs, anonymizer: &Anonymizer) -> String {
    let mut s = String::new();
    let hw = inputs.hardware;
    let _ = writeln!(s, "TEQUILA support bundle");
    let _ = writeln!(s, "Version: {}", inputs.version);
    let _ = writeln!(s, "Build id: {}", inputs.build_id);
    let _ = writeln!(s);

    let _ = writeln!(s, "== System ==");
    let _ = writeln!(s, "OS: {}", hw.os);
    let hybrid = match hw.cpu.hybrid {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    let _ = writeln!(
        s,
        "CPU: {} ({} threads, hybrid: {hybrid}, X3D: {})",
        hw.cpu.name.as_deref().unwrap_or("unknown"),
        hw.cpu.logical_cores,
        if hw.cpu.x3d { "yes" } else { "no" },
    );
    let _ = writeln!(s, "GPU: {}", hw.gpu.as_deref().unwrap_or("unknown"));
    let vram = hw.vram_bytes.map(|b| gib(b as u64));
    let budget = hw.vram_budget_bytes.map(gib);
    let _ = writeln!(
        s,
        "VRAM: {} (budget {})",
        vram.as_deref().unwrap_or("unknown"),
        budget.as_deref().unwrap_or("unknown"),
    );
    let _ = writeln!(
        s,
        "RAM: {}",
        hw.ram_bytes.map(gib).as_deref().unwrap_or("unknown")
    );
    let _ = writeln!(s, "CPU Profile (Auto): {}", hw.cpu_auto.reason);
    let _ = writeln!(s);

    let _ = writeln!(s, "== Launcher settings ==");
    match (inputs.config, &inputs.config_error) {
        (Some(config), _) => {
            let json = serde_json::to_string_pretty(&serde_json::json!({
                "launch": &config.launch,
                "theme": &config.theme,
                "paths": {
                    "gameDir": file_name_only(&config.paths.game_dir),
                    "tequilaExe": file_name_only(&config.paths.larp_exe),
                    "dataDirSet": !config.paths.data_dir.as_os_str().is_empty(),
                    "cacheDirSet": !config.paths.cache_dir.as_os_str().is_empty(),
                    "customBindings": !config.paths.bindings.as_os_str().is_empty(),
                    "customShaderReplace": !config.paths.shader_replace.as_os_str().is_empty(),
                },
            }))
            .unwrap_or_default();
            let _ = writeln!(s, "{json}");
        }
        (None, Some(error)) => {
            let _ = writeln!(s, "Could not read launcher-config.json: {error}");
        }
        (None, None) => {
            let _ = writeln!(s, "No launcher-config.json yet.");
        }
    }
    let _ = writeln!(s);

    let _ = writeln!(s, "== LARP_* set by the launcher (last Play this session) ==");
    write_env(&mut s, inputs.last_launch_env, "No game launched since the launcher opened.");
    let _ = writeln!(s, "== LARP_* inherited from the environment ==");
    write_env(&mut s, inputs.inherited_env, "None.");

    let _ = writeln!(
        s,
        "== {} (last {LOG_TAIL_LINES} lines) ==",
        inputs.log_name
    );
    match &inputs.log_tail {
        Some(text) if !text.is_empty() => {
            let _ = writeln!(s, "{text}");
        }
        _ => {
            let _ = writeln!(s, "No session log found.");
        }
    }
    anonymizer.clean(&s) + "\n"
}

fn write_env(s: &mut String, env: &[(String, String)], empty: &str) {
    if env.is_empty() {
        let _ = writeln!(s, "{empty}");
    }
    for (key, value) in env {
        let value = if looks_secret(key) {
            REDACTED.to_owned()
        } else if Path::new(value).is_absolute() {
            file_name_only(Path::new(value))
        } else {
            value.clone()
        };
        let _ = writeln!(s, "{key}={value}");
    }
    let _ = writeln!(s);
}

/// Personal folders are not needed to help: keep only the last component.
fn file_name_only(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    match path.file_name() {
        Some(name) => format!("<path>\\{}", name.to_string_lossy()),
        None => "<path>".to_owned(),
    }
}

/// Inherited `LARP_*` variables, sorted.
pub fn inherited_larp_env() -> Vec<(String, String)> {
    let mut env: Vec<_> = std::env::vars()
        .filter(|(key, _)| key.to_ascii_uppercase().starts_with("LARP_"))
        .collect();
    env.sort();
    env
}

/// Writes the bundle to `<base>/logs/support-bundle.txt` and returns it with
/// the saved path (anonymized for display).
pub fn collect(
    base: &Path,
    hardware: &Hardware,
    last_launch_env: &[(String, String)],
    build_id: &str,
) -> Result<(String, String)> {
    let (config, config_error) = if base.join("launcher-config.json").is_file() {
        match Config::load(base) {
            Ok(config) => (Some(config), None),
            Err(error) => (None, Some(format!("{error:#}"))),
        }
    } else {
        (None, None)
    };
    let logs = base.join("logs");
    let inherited = inherited_larp_env();
    let inputs = Inputs {
        version: env!("CARGO_PKG_VERSION"),
        build_id,
        hardware,
        config: config.as_ref(),
        config_error,
        last_launch_env,
        inherited_env: &inherited,
        log_name: "launcher.log",
        log_tail: read_tail(&logs.join("launcher.log"), LOG_TAIL_LINES),
    };
    let anonymizer = Anonymizer::from_env();
    let text = build(&inputs, &anonymizer);
    fs::create_dir_all(&logs).context("Creating the logs folder")?;
    let path = logs.join("support-bundle.txt");
    fs::write(&path, &text).context("Saving support-bundle.txt")?;
    let shown = anonymizer.clean(&path.display().to_string());
    Ok((text, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anon() -> Anonymizer {
        Anonymizer::new(Some(r"C:\Users\Jane.Doe"), Some("Jane.Doe"))
    }

    #[test]
    fn user_folder_and_name_become_user_in_both_slash_styles() {
        let a = anon();
        assert_eq!(
            a.clean(r"C:\Users\jane.doe\AppData\Roaming\x.log"),
            r"<USER>\AppData\Roaming\x.log"
        );
        assert_eq!(a.clean("c:/users/JANE.DOE/Desktop"), "<USER>/Desktop");
        assert_eq!(
            a.clean(r#"{"p":"C:\\Users\\Jane.Doe\\x"}"#),
            r#"{"p":"<USER>\\x"}"#
        );
        assert_eq!(a.clean("logged in as Jane.Doe today"), "logged in as <USER> today");
        assert_eq!(a.clean(r"D:\Games\jane.doe\x"), r"D:\Games\<USER>\x");
    }

    #[test]
    fn user_name_is_replaced_only_as_a_whole_word() {
        let a = Anonymizer::new(None, Some("al"));
        assert_eq!(a.clean("normal value al"), "normal value <USER>");
    }

    #[test]
    fn secrets_are_redacted() {
        let a = anon();
        assert_eq!(a.clean("token=abc123 next=1"), "token=<REDACTED> next=1");
        assert_eq!(
            a.clean(r#"{"apiKey": "zzz", "ok": "yes"}"#),
            r#"{"apiKey": <REDACTED>, "ok": "yes"}"#
        );
        assert_eq!(a.clean("Authorization: Bearer abc.def"), "Authorization: <REDACTED>");
        assert_eq!(a.clean("header Bearer xyz end"), "header Bearer <REDACTED> end");
        assert!(
            !a.clean("posting to https://discord.com/api/webhooks/1/abc")
                .contains("abc")
        );
        assert_eq!(a.clean("LARP_PASSWORD=hunter2"), "LARP_PASSWORD=<REDACTED>");
    }

    #[test]
    fn ordinary_lines_are_untouched() {
        let a = anon();
        for line in [
            r"D:\Games\GTA\tequila.exe",
            "fps: 60 frame time: 16.6 ms",
            "https://github.com/recompdev/tequila",
            "LARP_SUBRENDER_WORKERS=5",
        ] {
            assert_eq!(a.clean(line), line);
        }
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc\nd\n", 2), "c\nd\n");
        assert_eq!(tail("a\nb", 5), "a\nb");
        assert_eq!(tail("a\nb\nc", 1), "c");
    }

    #[test]
    fn env_values_drop_personal_paths_and_secrets() {
        let mut s = String::new();
        write_env(
            &mut s,
            &[
                ("LARP_CACHE_DIR".into(), r"D:\Somewhere\cache".into()),
                ("LARP_TOKEN".into(), "x".into()),
                ("LARP_ASYNC_COMPUTE".into(), "0".into()),
            ],
            "",
        );
        assert!(s.contains(r"LARP_CACHE_DIR=<path>\cache"));
        assert!(s.contains("LARP_TOKEN=<REDACTED>"));
        assert!(s.contains("LARP_ASYNC_COMPUTE=0"));
        assert!(!s.contains("Somewhere"));
    }
}
