//! Mounted volumes and their free space.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub path: PathBuf,
    /// Display name: the mount point's last component, or the drive letter.
    pub name: String,
    pub space: Option<Space>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    /// Free space available to this user.
    pub available: u64,
}

impl Space {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

/// Total and available space on the volume holding `path`.
pub fn space(path: &Path) -> Option<Space> {
    imp::space(path)
}

/// Allocation unit of the volume holding `path`, if the platform reports one.
pub fn cluster_size(path: &Path) -> Option<u64> {
    imp::cluster_size(path)
}

/// Volumes worth offering as scan roots, system volume first.
pub fn list() -> Vec<Volume> {
    imp::list()
        .into_iter()
        .map(|(path, name)| Volume {
            space: space(&path),
            path,
            name,
        })
        .collect()
}

#[cfg(unix)]
mod imp {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use super::Space;

    fn statvfs(path: &Path) -> Option<libc::statvfs> {
        let c = CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: `c` is a valid NUL-terminated string and `st` is plain data
        // that statvfs fills in on success.
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
        (rc == 0).then_some(st)
    }

    // statvfs field widths differ by platform (u32 on macOS, u64 on Linux).
    #[allow(clippy::unnecessary_cast)]
    pub fn space(path: &Path) -> Option<Space> {
        let st = statvfs(path)?;
        let frsize = st.f_frsize as u64;
        Some(Space {
            total: st.f_blocks as u64 * frsize,
            available: st.f_bavail as u64 * frsize,
        })
    }

    // statvfs field widths differ by platform (u32 on macOS, u64 on Linux).
    #[allow(clippy::unnecessary_cast)]
    pub fn cluster_size(path: &Path) -> Option<u64> {
        statvfs(path).map(|st| st.f_frsize as u64)
    }

    #[cfg(target_os = "macos")]
    pub fn list() -> Vec<(PathBuf, String)> {
        let mut out = vec![(PathBuf::from("/"), "Macintosh HD".to_owned())];
        if let Ok(rd) = std::fs::read_dir("/Volumes") {
            let mut v: Vec<(PathBuf, String)> = rd
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
                // Hidden mount points (.timemachine) and Apple internals aren't worth offering.
                .filter(|(_, n)| !n.starts_with("com.apple.") && !n.starts_with('.'))
                .collect();
            v.sort_by(|a, b| a.1.cmp(&b.1));
            out.extend(v);
        }
        out
    }

    #[cfg(not(target_os = "macos"))]
    pub fn list() -> Vec<(PathBuf, String)> {
        let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        let mut out = vec![(PathBuf::from("/"), "/".to_owned())];
        for (mount, name) in parse_mounts(&mounts) {
            if !out.iter().any(|(p, _)| *p == mount) {
                out.push((mount, name));
            }
        }
        out
    }

    /// Real filesystems from a `/proc/mounts` listing: block devices and
    /// network shares, not pseudo filesystems or snap/loop images.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn parse_mounts(text: &str) -> Vec<(PathBuf, String)> {
        const NETWORK: [&str; 6] = ["nfs", "nfs4", "cifs", "smb3", "zfs", "fuseblk"];
        let mut out = Vec::new();
        for line in text.lines() {
            let mut f = line.split_whitespace();
            let (Some(src), Some(mnt), Some(fstype)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let real = (src.starts_with("/dev/") && !src.starts_with("/dev/loop"))
                || NETWORK.contains(&fstype);
            if !real || mnt.starts_with("/snap/") || mnt.starts_with("/boot") {
                continue;
            }
            // /proc/mounts escapes spaces and tabs as octal.
            let mnt = mnt.replace("\\040", " ").replace("\\011", "\t");
            let name = Path::new(&mnt)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| mnt.clone());
            out.push((PathBuf::from(mnt), name));
        }
        out
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn parses_real_mounts_only() {
            let text = "\
/dev/nvme0n1p2 / ext4 rw 0 0
proc /proc proc rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/loop3 /snap/core/1 squashfs ro 0 0
/dev/sdb1 /mnt/My\\040Disk exfat rw 0 0
nas:/export /mnt/nas nfs4 rw 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0";
            let got = super::parse_mounts(text);
            let paths: Vec<_> = got.iter().map(|(p, _)| p.to_str().unwrap()).collect();
            assert_eq!(paths, vec!["/", "/mnt/My Disk", "/mnt/nas"]);
            assert_eq!(got[1].1, "My Disk");
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetLogicalDrives,
    };

    use super::Space;

    pub(crate) fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// `C:\` for any path on drive C.
    fn root_of(path: &Path) -> PathBuf {
        path.ancestors()
            .last()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    }

    pub fn space(path: &Path) -> Option<Space> {
        let w = wide(path);
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: `w` is NUL-terminated and the out pointers are valid.
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) };
        (ok != 0).then_some(Space {
            total,
            available: avail,
        })
    }

    pub fn cluster_size(path: &Path) -> Option<u64> {
        let w = wide(&root_of(path));
        let (mut spc, mut bps, mut nfree, mut ntotal) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: `w` is NUL-terminated and the out pointers are valid.
        let ok =
            unsafe { GetDiskFreeSpaceW(w.as_ptr(), &mut spc, &mut bps, &mut nfree, &mut ntotal) };
        (ok != 0 && spc > 0 && bps > 0).then_some(spc as u64 * bps as u64)
    }

    pub fn list() -> Vec<(PathBuf, String)> {
        // SAFETY: no arguments; returns a bitmask of drive letters.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| {
                let letter = (b'A' + i) as char;
                (PathBuf::from(format!("{letter}:\\")), format!("{letter}:"))
            })
            .collect()
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::path::{Path, PathBuf};

    use super::Space;

    pub fn space(_: &Path) -> Option<Space> {
        None
    }
    pub fn cluster_size(_: &Path) -> Option<u64> {
        None
    }
    pub fn list() -> Vec<(PathBuf, String)> {
        Vec::new()
    }
}

#[cfg(windows)]
pub(crate) use imp::wide;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_has_space_and_appears_in_list() {
        let root = list().into_iter().next().expect("at least one volume");
        let s = root.space.expect("space for the first volume");
        assert!(s.total > 0 && s.available <= s.total);
        assert!(cluster_size(&root.path).is_some_and(|c| c > 0));
    }
}
