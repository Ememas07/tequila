//! The signed rules feed. It fills `ModLibrary/rules-official.txt` and `ModLibrary/advisories.json`, fetched in the
//! background once per run. A failed fetch leaves what is there.
//!
//! The feed is `{"payload": "<JSON text>", "signature": "<hex Ed25519 signature of the payload>"}`, and the payload is
//! `{"schema": 1, "serial": N, "rules": "<rows as in rules.txt>", "advisories": [...]}` (see `larp_modman::advisories`).
//! Nothing else in it is read, a `releases` list included, so the publisher's key cannot deliver programs.
//!
//! With no key pinned, or with `LARP_MOD_RULES_AUTO=0`, nothing is fetched. `LARP_MOD_RULES_URL` names another https address.

use std::{io::Write as _, path::Path, sync::Once, time::Duration};

use anyhow::{Context as _, Result, ensure};
use larp_modman::{advisories, catalog};
use serde::Deserialize;

use super::{install, library};

/// The Ed25519 public keys, in hex, that may sign the feed. While there is none, nothing is fetched; a key is never taken
/// from the feed or on first use.
const PINNED_KEYS: &[&str] = &[
    "b58754707c33e69da4e2b308de6d8c64e16cea99761bbc662c0472ee332659e3",
];
const DEFAULT_FEED_URL: &str =
    "https://raw.githubusercontent.com/albiiced/tequila-mod-rules/main/feed.v1.json";
const MAX_FEED: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(8);
/// The serial last accepted, so that an older feed is refused even where the stored files are gone.
const SERIAL_FILE: &str = "ModLibrary/rules-feed-serial.txt";

/// What is read of a signed payload. Serde skips every field that is not named here.
#[derive(Deserialize)]
struct Payload {
    schema: u64,
    serial: u64,
    #[serde(default)]
    rules: String,
    #[serde(default)]
    advisories: Vec<serde_json::Value>,
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// No key is pinned, or the player opted out: the network was not asked.
    Off,
    UpToDate,
    Updated,
}

/// Starts this run's one fetch, beside whatever the player is doing. `mods` is the mods folder.
pub(super) fn refresh_in_background(mods: &Path) {
    static STARTED: Once = Once::new();
    let Some(root) = mods.parent().map(Path::to_owned) else {
        return;
    };
    STARTED.call_once(|| {
        std::thread::spawn(move || {
            let auto = std::env::var("LARP_MOD_RULES_AUTO").ok();
            let url = std::env::var("LARP_MOD_RULES_URL").ok();
            let fetch = |url: &str| library::fetch_within(url, MAX_FEED, TIMEOUT);
            let done = refresh(&root, PINNED_KEYS, auto.as_deref(), url.as_deref(), fetch);
            if let Err(error) = done {
                eprintln!("launcher: the mod rules feed was not taken over: {error:#}");
            }
        });
    });
}

/// Fetches, checks and stores the feed.
fn refresh(
    root: &Path,
    keys: &[&str],
    auto: Option<&str>,
    url: Option<&str>,
    fetch: impl FnOnce(&str) -> Result<Vec<u8>>,
) -> Result<Outcome> {
    if keys.is_empty() || auto.is_some_and(|v| v.trim() == "0") {
        return Ok(Outcome::Off);
    }
    let url = url
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .unwrap_or(DEFAULT_FEED_URL);
    ensure!(
        url::Url::parse(url).is_ok_and(|u| u.scheme() == "https"),
        "LARP_MOD_RULES_URL must be an https address"
    );
    store(root, verify(&fetch(url)?, keys)?)
}

/// The payload of a feed that one of `keys` signed.
fn verify(bytes: &[u8], keys: &[&str]) -> Result<Payload> {
    let envelope: library::Envelope = serde_json::from_slice(bytes).context("Not a signed feed")?;
    ensure!(
        keys.iter()
            .any(|key| library::authentic(&envelope, key).is_ok()),
        "The feed is not signed by a pinned key"
    );
    let feed: Payload = serde_json::from_str(&envelope.payload)?;
    ensure!(feed.schema == 1 && feed.serial > 0, "Unsupported feed");
    Ok(feed)
}

/// Stores a verified feed, unless it is older than the one accepted before.
fn store(root: &Path, feed: Payload) -> Result<Outcome> {
    install::check_writable(&root.join("ModLibrary"))?;
    let serial_file = library::check(root, SERIAL_FILE)?;
    let rules_file = library::check(root, catalog::OFFICIAL_RULES_FILE)?;
    let advisory_file = library::check(root, advisories::FILE)?;
    let last = std::fs::read_to_string(&serial_file)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0_u64);
    ensure!(
        feed.serial >= last,
        "The feed has serial {}, older than the accepted {last}",
        feed.serial
    );
    // A stored file that has gone missing is written again.
    if feed.serial == last && rules_file.is_file() && advisory_file.is_file() {
        return Ok(Outcome::UpToDate);
    }
    // Both are checked before either is written.
    let rules = format!(
        "# serial {}\n{}",
        feed.serial,
        feed.rules.trim_start_matches('\u{feff}')
    );
    catalog::check_overlay(&rules)
        .map_err(anyhow::Error::msg)
        .context("The feed's rules are not valid")?;
    let list = serde_json::json!({
        "schema": advisories::SCHEMA_VERSION,
        "serial": feed.serial,
        "advisories": feed.advisories,
    })
    .to_string();
    advisories::parse(&list)
        .map_err(anyhow::Error::msg)
        .context("The feed's advisories are not valid")?;
    let put = |path: &Path, text: &str| {
        library::atomic(path, |file| Ok(file.write_all(text.as_bytes())?))
    };
    put(&rules_file, &rules)?;
    put(&advisory_file, &list)?;
    // Last, so that an interrupted update is made again.
    put(&serial_file, &feed.serial.to_string())?;
    Ok(Outcome::Updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{Value, json};
    use std::fs;

    /// A throwaway key pair for the tests, with its public key in hex.
    fn key(seed: u8) -> (Ed25519KeyPair, String) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let public = hex::encode(pair.public_key().as_ref());
        (pair, public)
    }

    fn envelope(payload: &str, signature: &[u8]) -> Vec<u8> {
        serde_json::to_vec(&json!({"payload": payload, "signature": hex::encode(signature)}))
            .unwrap()
    }

    fn signed(pair: &Ed25519KeyPair, payload: &Value) -> Vec<u8> {
        let payload = payload.to_string();
        envelope(&payload, pair.sign(payload.as_bytes()).as_ref())
    }

    fn payload(serial: u64) -> Value {
        json!({
            "schema": 1,
            "serial": serial,
            "rules": "demo|Demo|demo.asi||6|||release",
            "advisories": [{"id": "x", "files": ["demo.asi"], "message": format!("From {serial}.")}],
            "releases": [{"id": "demo", "url": "https://example.com/demo.zip", "sha256": "00"}],
        })
    }

    fn take(root: &Path, public: &str, body: Vec<u8>) -> Result<Outcome> {
        refresh(root, &[public], None, None, |url| {
            assert_eq!(url, DEFAULT_FEED_URL);
            Ok(body)
        })
    }

    /// The three files the feed writes, where they exist.
    fn stored(root: &Path) -> [Option<String>; 3] {
        [catalog::OFFICIAL_RULES_FILE, advisories::FILE, SERIAL_FILE]
            .map(|file| fs::read_to_string(root.join(file)).ok())
    }

    #[test]
    fn without_a_key_or_against_the_player_nothing_is_fetched() -> Result<()> {
        let root = tempfile::tempdir()?;
        let never = |_: &str| -> Result<Vec<u8>> { panic!("the network was asked") };
        let (_, public) = key(7);
        assert_eq!(refresh(root.path(), &[], None, None, never)?, Outcome::Off);
        assert_eq!(
            refresh(root.path(), &[&public], Some("0"), None, never)?,
            Outcome::Off
        );
        for url in ["http://example.com/feed.json", "file:///feed.json", "feed"] {
            assert!(refresh(root.path(), &[&public], None, Some(url), never).is_err());
        }
        assert_eq!(stored(root.path()), [None, None, None]);
        Ok(())
    }

    #[test]
    fn a_signed_feed_is_stored_and_releases_are_not_read() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (pair, public) = key(7);
        let other = key(8).1;
        let url = "https://example.com/feed.json";
        let outcome = refresh(
            root.path(),
            &[&other, &public],
            Some("1"),
            Some(url),
            |asked| {
                assert_eq!(asked, url);
                Ok(signed(&pair, &payload(3)))
            },
        )?;
        assert_eq!(outcome, Outcome::Updated);
        let [rules, list, serial] = stored(root.path()).map(Option::unwrap);
        assert_eq!(rules, "# serial 3\ndemo|Demo|demo.asi||6|||release");
        assert_eq!(serial, "3");
        assert!(!rules.contains("example.com") && !list.contains("releases"));
        assert!(!list.contains("example.com"));
        assert_eq!(fs::read_dir(root.path().join("ModLibrary"))?.count(), 3);
        assert!(catalog::rules(root.path()).contains("demo|Demo|demo.asi"));
        assert_eq!(advisories::load(root.path()).0.list[0].message, "From 3.");
        Ok(())
    }

    #[test]
    fn a_bad_signature_is_rejected() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (pair, public) = key(7);
        let good = payload(3).to_string();
        let tampered = envelope(&payload(4).to_string(), pair.sign(good.as_bytes()).as_ref());
        for body in [
            signed(&key(8).0, &payload(3)),
            tampered,
            envelope(&good, &[0; 64]),
            good.clone().into_bytes(),
        ] {
            assert!(take(root.path(), &public, body).is_err());
        }
        assert_eq!(stored(root.path()), [None, None, None]);
        Ok(())
    }

    #[test]
    fn older_serials_are_refused_and_equal_ones_are_up_to_date() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (pair, public) = key(7);
        let feed = |serial| signed(&pair, &payload(serial));
        assert_eq!(take(root.path(), &public, feed(5))?, Outcome::Updated);
        let first = stored(root.path());
        assert!(take(root.path(), &public, feed(4)).is_err());
        assert_eq!(take(root.path(), &public, feed(5))?, Outcome::UpToDate);
        assert_eq!(stored(root.path()), first);
        fs::remove_file(root.path().join(advisories::FILE))?;
        assert!(take(root.path(), &public, feed(4)).is_err());
        assert_eq!(take(root.path(), &public, feed(5))?, Outcome::Updated);
        assert_eq!(stored(root.path()), first);
        assert_eq!(take(root.path(), &public, feed(6))?, Outcome::Updated);
        assert_eq!(advisories::load(root.path()).0.serial, 6);
        Ok(())
    }

    #[test]
    fn failures_keep_what_is_stored() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (pair, public) = key(7);
        take(root.path(), &public, signed(&pair, &payload(3)))?;
        let first = stored(root.path());
        let offline = refresh(root.path(), &[&public], None, None, |_| {
            anyhow::bail!("offline")
        });
        assert!(offline.is_err());
        for (field, bad) in [
            ("rules", json!("broken")),
            ("advisories", json!([{"id": "x"}])),
            ("schema", json!(2)),
            ("serial", json!(0)),
        ] {
            let mut feed = payload(9);
            feed[field] = bad;
            assert!(
                take(root.path(), &public, signed(&pair, &feed)).is_err(),
                "{field}"
            );
        }
        assert_eq!(stored(root.path()), first);
        Ok(())
    }
}
