//! The feed link in gnome-keyring and the raw feed in the cache directory.
//!
//! The keyring entry has the attributes `service=magenda` and `key=ics-url`, and is read and
//! written by running `secret-tool`.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::SystemTime;

const ATTRIBUTES: [&str; 4] = ["service", "magenda", "key", "ics-url"];

/// The stored feed link, or `None` when there is none or `secret-tool` cannot run.
pub fn feed_url() -> Option<String> {
    let out = Command::new("secret-tool")
        .arg("lookup")
        .args(ATTRIBUTES)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let url = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !url.is_empty()).then_some(url)
}

pub fn save_feed_url(url: &str) -> io::Result<()> {
    let mut child = Command::new("secret-tool")
        .args(["store", "--label=magenda ICS feed"])
        .args(ATTRIBUTES)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(url.as_bytes())?;
    succeeded(child.wait_with_output()?)
}

pub fn remove_feed_url() -> io::Result<()> {
    succeeded(
        Command::new("secret-tool")
            .arg("clear")
            .args(ATTRIBUTES)
            .stdin(Stdio::null())
            .output()?,
    )
}

fn succeeded(out: Output) -> io::Result<()> {
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(io::Error::other(format!(
        "secret-tool: {}",
        stderr
            .trim()
            .strip_prefix("secret-tool: ")
            .unwrap_or(&stderr)
    )))
}

/// `$XDG_CACHE_HOME/magenda/calendar.ics`, defaulting to `~/.cache/magenda/calendar.ics`.
fn cache_path() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))
        .unwrap_or_default()
        .join("magenda")
        .join("calendar.ics")
}

/// The cached feed and the time it was written.
pub fn read_cache() -> Option<(String, SystemTime)> {
    let path = cache_path();
    let text = fs::read_to_string(&path).ok()?;
    let written = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    Some((text, written))
}

/// Writes a temporary file and renames it, so a reader never sees half a feed.
pub fn write_cache(ics: &str) -> io::Result<()> {
    let path = cache_path();
    fs::create_dir_all(path.parent().expect("the cache path has a parent"))?;
    let tmp = path.with_extension("ics.tmp");
    fs::write(&tmp, ics)?;
    fs::rename(&tmp, &path)
}
