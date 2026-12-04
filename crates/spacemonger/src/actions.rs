//! Open, reveal, show info and trash, per platform.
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
        match file_manager1("ShowItems", path) {
            Ok(()) => Ok(()),
            Err(_) => open(path.parent().unwrap_or(path)),
        }
    }
}

/// What the file manager's info window is called here, for menu labels.
pub fn info_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Get Info"
    } else {
        "Properties"
    }
}

/// Open the system's own info window for the item: Finder's Get Info,
/// Explorer's Properties, or the file manager's properties dialog.
///
/// On macOS this waits for Finder, and the first call can wait on the
/// Automation permission prompt, so call it off the UI thread there. On
/// Windows the Properties sheet belongs to the calling thread's message loop,
/// so call it on the UI thread.
pub fn show_info(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        // The path is passed as an argument, never spliced into the script,
        // so no file name can change what the script does.
        let out = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set f to (POSIX file (item 1 of argv)) as alias",
                "-e",
                "tell application \"Finder\"",
                "-e",
                "activate",
                "-e",
                "open information window of f",
                "-e",
                "end tell",
                "-e",
                "end run",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .output()?;
        if out.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        // -1743: the user has not allowed SpaceMonger to control Finder.
        let msg = if err.contains("-1743") {
            "SpaceMonger is not allowed to control Finder. Allow it in System Settings \
             → Privacy & Security → Automation"
                .to_owned()
        } else {
            err.trim().to_owned()
        };
        Err(io::Error::other(msg))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::{SHOP_FILEPATH, SHObjectProperties};
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call; a null
        // owner window and a null page name are allowed.
        let ok = unsafe {
            SHObjectProperties(
                std::ptr::null_mut(),
                SHOP_FILEPATH as u32,
                wide.as_ptr(),
                std::ptr::null(),
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        file_manager1("ShowItemProperties", path)
    }
}

/// Call a freedesktop FileManager1 method on one item.
#[cfg(all(unix, not(target_os = "macos")))]
fn file_manager1(method: &str, path: &Path) -> io::Result<()> {
    let status = Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
        ])
        .arg(format!("org.freedesktop.FileManager1.{method}"))
        .arg(format!("array:string:{}", file_uri(path)))
        .arg("string:")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("the file manager did not respond"))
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
