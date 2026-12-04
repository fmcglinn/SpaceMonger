//! Crash reports: a panic hook that writes a report file, and helpers to
//! show it on the next launch. Nothing leaves the machine unless the user
//! copies the report or opens an issue themselves.

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{APP_ID, REPO_URL};

const PREFIX: &str = "crash-";
const SEEN: &str = ".seen.txt";
/// Keep the pre-filled summary well under GitHub's URL limit (about 8 KB).
const SUMMARY_MAX: usize = 1500;

/// Folder the reports go in, beside eframe's saved settings.
pub fn dir() -> Option<PathBuf> {
    eframe::storage_dir(APP_ID).map(|d| d.join("crashes"))
}

/// Write a report for every panic, then run the default hook so the
/// message still reaches stderr.
pub fn install() {
    if let Some(dir) = dir() {
        install_into(dir);
    }
}

fn install_into(dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = render(info, &Backtrace::force_capture());
        if let Err(e) = write_report(&dir, &text) {
            eprintln!("spacemonger: could not save crash report: {e}");
        }
        previous(info);
    }));
}

fn render(info: &PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(non-text panic payload)".to_owned());
    let location = info
        .location()
        .map_or_else(|| "unknown".to_owned(), ToString::to_string);
    let thread = std::thread::current();
    let mut s = String::new();
    let _ = writeln!(s, "SpaceMonger crash report");
    let _ = writeln!(s, "version: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(s, "os: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(s, "thread: {}", thread.name().unwrap_or("unnamed"));
    let _ = writeln!(s, "location: {location}");
    let _ = writeln!(s, "message: {message}");
    let _ = writeln!(
        s,
        "\nbacktrace:\n{}",
        trim_backtrace(&backtrace.to_string())
    );
    s
}

/// Drop the frames of the panic machinery itself (the hook, std's panic
/// handler), as std's own short backtraces do: everything up to and
/// including its `__rust_end_short_backtrace` marker frame.
fn trim_backtrace(bt: &str) -> String {
    let lines: Vec<&str> = bt.lines().collect();
    let Some(marker) = lines
        .iter()
        .position(|l| l.contains("__rust_end_short_backtrace"))
    else {
        return bt.to_owned();
    };
    let is_frame = |l: &&str| l.trim_start().starts_with(|c: char| c.is_ascii_digit());
    match lines[marker + 1..].iter().position(is_frame) {
        Some(i) => lines[marker + 1 + i..].join("\n"),
        None => bt.to_owned(),
    }
}

fn write_report(dir: &Path, text: &str) -> std::io::Result<PathBuf> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!(
        "{PREFIX}{}.{:03}-{}-{n}.txt",
        now.as_secs(),
        now.subsec_millis(),
        std::process::id()
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    f.write_all(text.as_bytes())?;
    Ok(path)
}

/// A report on disk.
#[derive(Debug, Clone)]
pub struct Report {
    pub path: PathBuf,
    pub text: String,
}

impl Report {
    /// Value of a `key: value` header line.
    fn field(&self, key: &str) -> &str {
        self.text
            .lines()
            .take_while(|l| !l.is_empty())
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
            .unwrap_or("")
    }

    pub fn message(&self) -> &str {
        self.field("message")
    }

    /// Pre-filled "New issue" link: header fields only, home folder redacted.
    /// The full report is pasted in by the user.
    pub fn issue_url(&self) -> String {
        let home = std::env::home_dir();
        self.issue_url_with(home.as_deref())
    }

    fn issue_url_with(&self, home: Option<&Path>) -> String {
        let message = redact_with(self.message(), home);
        let mut summary = format!(
            "{message}\nat {}\nthread: {}",
            redact_with(self.field("location"), home),
            self.field("thread")
        );
        truncate(&mut summary, SUMMARY_MAX);
        let mut title = format!("Crash: {message}");
        truncate(&mut title, 100);
        format!(
            "{REPO_URL}/issues/new?template=crash.yml&title={}&version={}&os={}&summary={}",
            encode(&title),
            encode(self.field("version")),
            encode(self.field("os")),
            encode(&summary),
        )
    }
}

/// Reports not yet dismissed, oldest first.
pub fn pending() -> Vec<Report> {
    dir().map(|d| pending_in(&d)).unwrap_or_default()
}

fn pending_in(dir: &Path) -> Vec<Report> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Report> = entries
        .filter_map(|e| {
            let path = e.ok()?.path();
            let name = path.file_name()?.to_str()?;
            if !name.starts_with(PREFIX) || !name.ends_with(".txt") || name.ends_with(SEEN) {
                return None;
            }
            let text = fs::read_to_string(&path).ok()?;
            Some(Report { path, text })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Rename the report so it isn't offered again. It stays in the folder.
pub fn mark_seen(report: &Report) -> std::io::Result<()> {
    // crash-….txt -> crash-….seen.txt
    let mut target = report.path.with_extension("").into_os_string();
    target.push(SEEN);
    fs::rename(&report.path, PathBuf::from(target))
}

/// Replace the home folder with `~`, so the report doesn't carry the user's name.
pub fn redact(text: &str) -> String {
    let home = std::env::home_dir();
    redact_with(text, home.as_deref())
}

fn redact_with(text: &str, home: Option<&Path>) -> String {
    match home.and_then(Path::to_str) {
        Some(h) if h.len() > 1 => text.replace(h, "~"),
        _ => text.to_owned(),
    }
}

fn truncate(s: &mut String, max: usize) {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push('…');
    }
}

/// Percent-encode for a URL query value.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "SpaceMonger crash report\nversion: 0.1.0\nos: macos aarch64\n\
        thread: main\nlocation: /Users/alice/src/app.rs:10:5\n\
        message: index out of bounds in /Users/alice/Music\n\nbacktrace:\n  0: x\n";

    #[test]
    fn fields_parse_from_header_only() {
        let r = Report {
            path: PathBuf::new(),
            text: SAMPLE.to_owned(),
        };
        assert_eq!(r.field("version"), "0.1.0");
        assert_eq!(r.field("os"), "macos aarch64");
        assert_eq!(r.message(), "index out of bounds in /Users/alice/Music");
        assert_eq!(r.field("missing"), "");
    }

    #[test]
    fn trims_panic_machinery() {
        let bt = "   0: std::backtrace::trace\n             at a.rs:1\n   \
            7: std::sys::backtrace::__rust_end_short_backtrace<x>\n             at b.rs:2\n   \
            8: rust_begin_unwind\n             at c.rs:3\n";
        assert_eq!(
            trim_backtrace(bt),
            "   8: rust_begin_unwind\n             at c.rs:3"
        );
        assert_eq!(trim_backtrace("disabled backtrace"), "disabled backtrace");
    }

    #[test]
    fn redacts_home() {
        let home = Path::new("/Users/alice");
        let out = redact_with(SAMPLE, Some(home));
        assert!(!out.contains("alice"), "{out}");
        assert!(out.contains("~/Music"));
        assert_eq!(redact_with("/x", Some(Path::new("/"))), "/x");
    }

    #[test]
    fn encodes_query_values() {
        assert_eq!(encode("a b/c&d=é\n"), "a%20b%2Fc%26d%3D%C3%A9%0A");
        assert_eq!(encode("Az09-_.~"), "Az09-_.~");
    }

    #[test]
    fn issue_url_is_redacted_and_bounded() {
        let mut text = SAMPLE.replace("message: ", &format!("message: {}", "x".repeat(20_000)));
        text.push_str(&"frame\n".repeat(5000));
        let r = Report {
            path: PathBuf::new(),
            text,
        };
        let url = r.issue_url_with(Some(Path::new("/Users/alice")));
        assert!(url.starts_with(&format!("{REPO_URL}/issues/new?template=crash.yml&")));
        assert!(!url.contains("alice"));
        assert!(!url.contains("frame"), "backtrace must stay out of the URL");
        assert!(url.len() < 8000, "{}", url.len());
    }

    #[test]
    fn write_pending_seen_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("crashes");
        let a = write_report(&dir, "one").unwrap();
        let b = write_report(&dir, "two").unwrap();
        assert_ne!(a, b);
        fs::write(dir.join("other.txt"), "ignored").unwrap();
        let p = pending_in(&dir);
        assert_eq!(p.len(), 2);
        mark_seen(&p[0]).unwrap();
        let left = pending_in(&dir);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].text, p[1].text);
        let seen: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(SEEN))
            .collect();
        assert_eq!(seen.len(), 1, "{seen:?}");
    }
}
