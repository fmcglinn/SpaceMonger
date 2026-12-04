//! Open, reveal and trash, per platform.
//!
//! Every command runs a program with explicit arguments, never through a
//! shell, so names are never interpreted.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

/// What the file manager is called here, for menu labels.
pub fn file_manager_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Finder"
    } else if cfg!(windows) {
        "Explorer"
    } else {
        "File Manager"
    }
}

fn spawn(cmd: &mut Command) -> io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// Open with the default application (folders open in the file manager).
pub fn open(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        spawn(Command::new("open").arg(path))
    } else if cfg!(windows) {
        spawn(Command::new("explorer").arg(path))
    } else {
        spawn(Command::new("xdg-open").arg(path))
    }
}

/// Open a web link in the default browser.
pub fn open_url(url: &str) -> io::Result<()> {
    open(Path::new(url))
}

/// Show the item selected in the file manager.
pub fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        spawn(Command::new("open").arg("-R").arg(path))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants `/select,"C:\path"` as one raw argument; Windows
        // paths cannot contain quotes, so this cannot break out.
        spawn(Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // The freedesktop FileManager1 interface selects the item in
        // Nautilus, Dolphin, Nemo, Caja and others. Fall back to opening the
        // parent folder.
        let uri = file_uri(path);
        let status = Command::new("dbus-send")
            .args([
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
            ])
            .arg(format!("array:string:{uri}"))
            .arg("string:")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match status {
            Ok(s) if s.success() => Ok(()),
            _ => open(path.parent().unwrap_or(path)),
        }
    }
}

/// `file://` URI with every byte outside the unreserved set percent-encoded.
#[cfg(all(unix, not(target_os = "macos")))]
fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Move to the system trash. Never deletes permanently.
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn uri_escapes_spaces_and_commas() {
        assert_eq!(
            file_uri(Path::new("/a b/c,d.txt")),
            "file:///a%20b/c%2Cd.txt"
        );
    }
}

#[cfg(test)]
mod trash_tests {
    use super::*;

    /// Moves a scratch file to the real system Trash. Run by hand:
    /// `cargo test -p spacemonger -- --ignored trash_scratch_file`
    #[test]
    #[ignore = "touches the real system Trash"]
    fn trash_scratch_file() {
        let dir =
            std::env::temp_dir().join(format!("spacemonger-trash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("spacemonger-trash-test.txt");
        std::fs::write(&f, b"spacemonger trash test").unwrap();
        let res = move_to_trash(&f);
        let gone = !f.exists();
        let _ = std::fs::remove_dir_all(&dir);
        res.unwrap();
        assert!(gone, "file still present after trashing");
    }
}
