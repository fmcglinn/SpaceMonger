//! Parallel filesystem scan that fills a shared [`Tree`] while it runs.
//!
//! A coordinator thread owns the write side of the tree. Worker threads in a
//! rayon pool each list one directory and send its entries back. The
//! coordinator inserts them in batches under one short write lock and queues
//! the subdirectories it found. A UI can take a read lock at any time and draw
//! the partial tree.
//!
//! Rules:
//! - Symlinks are recorded but never followed.
//! - With `one_filesystem`, directories on another device are recorded but not
//!   entered (unix only; Windows has no cheap equivalent in std).
//! - A file with several hard links is counted once (unix only).
//! - File contents are never read, so cloud placeholder files stay offline.
//! - An unreadable directory is marked with `error` and the scan carries on.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::SystemTime;

use crate::tree::{Kind, NodeId, ROOT, Sizes, Tree};

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub one_filesystem: bool,
    /// Worker threads; 0 means one per CPU.
    pub threads: usize,
    /// Directories below the root that are recorded but never entered.
    pub exclude: Vec<PathBuf>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            one_filesystem: true,
            threads: 0,
            exclude: default_excludes(),
        }
    }
}

/// Paths that would make a scan count the same data twice.
///
/// On macOS, `/System/Volumes/Data` holds the data volume that `/Users`,
/// `/Applications` and others are firmlinked into. It reports the same
/// device as `/`, so the one-filesystem rule doesn't stop a scan of `/` from
/// entering it and counting every user file twice.
pub fn default_excludes() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![PathBuf::from("/System/Volumes/Data")]
    } else {
        Vec::new()
    }
}

/// Live counters, readable without locking the tree.
#[derive(Debug, Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub errors: AtomicU64,
    /// Directories not entered because they are on another filesystem.
    pub other_fs: AtomicU64,
    /// Directories not entered because they are on the exclude list.
    pub excluded: AtomicU64,
    pub done: AtomicBool,
    pub cancelled: AtomicBool,
}

pub struct Scan {
    pub tree: Arc<RwLock<Tree>>,
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Scan {
    /// Start scanning `root` in the background.
    pub fn start(root: impl Into<PathBuf>, opts: ScanOptions) -> io::Result<Scan> {
        let root = root.into();
        let meta = fs::metadata(&root)?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("{} is not a directory", root.display()),
            ));
        }
        let mut tree = Tree::new(root.clone());
        tree.set_mtime(ROOT, meta.modified().ok());
        let tree = Arc::new(RwLock::new(tree));
        let progress = Arc::new(Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(opts.threads)
            .thread_name(|i| format!("spacemonger-scan-{i}"))
            .build()
            .map_err(io::Error::other)?;

        let handle = {
            let tree = Arc::clone(&tree);
            let progress = Arc::clone(&progress);
            let cancel = Arc::clone(&cancel);
            std::thread::Builder::new()
                .name("spacemonger-scan-coord".into())
                .spawn(move || {
                    coordinate(pool, root, dev_of(&meta), &opts, &tree, &progress, &cancel)
                })?
        };

        Ok(Scan {
            tree,
            progress,
            cancel,
            handle: Some(handle),
        })
    }

    /// Ask the scan to stop. Directories already listed stay in the tree.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_done(&self) -> bool {
        self.progress.done.load(Ordering::Acquire)
    }

    /// Block until the scan finishes.
    pub fn wait(mut self) -> Arc<RwLock<Tree>> {
        if let Some(h) = self.handle.take() {
            h.join().expect("scan coordinator panicked");
        }
        Arc::clone(&self.tree)
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Scan to completion on the calling thread and return the tree.
pub fn scan_blocking(root: impl Into<PathBuf>, opts: ScanOptions) -> io::Result<Tree> {
    let tree = Scan::start(root, opts)?.wait();
    let tree = tree.read().expect("tree lock poisoned").clone();
    Ok(tree)
}

struct Entry {
    name: OsString,
    kind: Kind,
    size: Sizes,
    mtime: Option<SystemTime>,
    /// (device, inode) for files with more than one hard link.
    link_key: Option<(u64, u64)>,
    /// Directory on a different filesystem from the scan root.
    other_fs: bool,
}

struct DirResult {
    dir: NodeId,
    path: PathBuf,
    entries: Vec<Entry>,
    error: bool,
}

fn coordinate(
    pool: rayon::ThreadPool,
    root: PathBuf,
    root_dev: Option<u64>,
    opts: &ScanOptions,
    tree: &RwLock<Tree>,
    progress: &Progress,
    cancel: &Arc<AtomicBool>,
) {
    let ctx = Ctx {
        root_dev,
        one_fs: opts.one_filesystem,
        cluster: crate::volumes::cluster_size(&root).unwrap_or(0),
    };
    let (tx, rx) = mpsc::channel::<DirResult>();
    let spawn = |dir: NodeId, path: PathBuf| {
        let tx = tx.clone();
        let cancel = Arc::clone(cancel);
        pool.spawn(move || {
            let res = if cancel.load(Ordering::Relaxed) {
                DirResult {
                    dir,
                    path,
                    entries: Vec::new(),
                    error: false,
                }
            } else {
                list_dir(dir, path, ctx)
            };
            // The receiver only goes away once nothing is outstanding.
            let _ = tx.send(res);
        });
    };

    let mut outstanding: usize = 1;
    spawn(ROOT, root);

    let mut seen_links: HashSet<(u64, u64)> = HashSet::new();
    while outstanding > 0 {
        let Ok(first) = rx.recv() else { break };
        // Drain whatever else is ready so one write lock covers a batch.
        let batch: Vec<DirResult> = std::iter::once(first)
            .chain(rx.try_iter().take(255))
            .collect();
        let stop = cancel.load(Ordering::Relaxed);
        let mut t = tree.write().expect("tree lock poisoned");
        for res in batch {
            outstanding -= 1;
            if res.error {
                t.set_error(res.dir);
                progress.errors.fetch_add(1, Ordering::Relaxed);
            }
            for e in res.entries {
                let mut size = e.size;
                if let Some(key) = e.link_key
                    && !seen_links.insert(key)
                {
                    size = Sizes::default();
                }
                let is_dir = e.kind == Kind::Dir;
                let name = e.name.clone();
                let id = t.add(res.dir, e.name, e.kind, size, e.mtime);
                if is_dir {
                    progress.dirs.fetch_add(1, Ordering::Relaxed);
                    let child = res.path.join(name);
                    if e.other_fs {
                        progress.other_fs.fetch_add(1, Ordering::Relaxed);
                    } else if opts.exclude.contains(&child) {
                        progress.excluded.fetch_add(1, Ordering::Relaxed);
                    } else if !stop {
                        outstanding += 1;
                        spawn(id, child);
                    }
                } else {
                    progress.files.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        progress.cancelled.store(true, Ordering::Relaxed);
    }
    progress.done.store(true, Ordering::Release);
}

/// Per-scan facts every worker needs.
#[derive(Debug, Clone, Copy)]
struct Ctx {
    root_dev: Option<u64>,
    one_fs: bool,
    /// Volume allocation unit; 0 if unknown. Only used on Windows.
    #[cfg_attr(unix, allow(dead_code))]
    cluster: u64,
}

fn list_dir(dir: NodeId, path: PathBuf, ctx: Ctx) -> DirResult {
    let mut entries = Vec::new();
    let mut error = false;
    match fs::read_dir(&path) {
        Err(_) => error = true,
        Ok(rd) => {
            for de in rd {
                let Ok(de) = de else {
                    error = true;
                    continue;
                };
                // DirEntry::metadata does not follow symlinks.
                let meta = match de.metadata() {
                    Ok(m) => m,
                    Err(_) => {
                        error = true;
                        continue;
                    }
                };
                entries.push(make_entry(de.file_name(), &meta, ctx, || de.path()));
            }
        }
    }
    DirResult {
        dir,
        path,
        entries,
        error,
    }
}

fn make_entry(name: OsString, meta: &Metadata, ctx: Ctx, path: impl FnOnce() -> PathBuf) -> Entry {
    let ft = meta.file_type();
    let kind = if ft.is_dir() {
        Kind::Dir
    } else if ft.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    let size = if kind == Kind::Dir {
        // A directory's own blocks are small; leave them out so totals are
        // the sum of what's inside, as in the original.
        Sizes::default()
    } else {
        sizes_of(meta, ctx, path)
    };
    let other_fs = kind == Kind::Dir
        && ctx.one_fs
        && matches!((ctx.root_dev, dev_of(meta)), (Some(r), Some(d)) if r != d);
    Entry {
        name,
        kind,
        size,
        mtime: meta.modified().ok(),
        link_key: if kind == Kind::File {
            link_key(meta)
        } else {
            None
        },
        other_fs,
    }
}

#[cfg(unix)]
fn sizes_of(meta: &Metadata, _ctx: Ctx, _path: impl FnOnce() -> PathBuf) -> Sizes {
    use std::os::unix::fs::MetadataExt;
    Sizes {
        allocated: meta.blocks() * 512,
        apparent: meta.len(),
    }
}

/// Windows has no block count in its metadata. Round the length up to the
/// cluster size; for compressed or sparse files ask for the real on-disk size.
/// (Very small NTFS files can live inside the MFT and take no cluster; they
/// are still counted as one, as the original did.)
#[cfg(windows)]
fn sizes_of(meta: &Metadata, ctx: Ctx, path: impl FnOnce() -> PathBuf) -> Sizes {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_SPARSE_FILE, GetCompressedFileSizeW,
        INVALID_FILE_SIZE,
    };
    let len = meta.len();
    let round = |n: u64| match ctx.cluster {
        0 => n,
        c => n.div_ceil(c) * c,
    };
    let mut allocated = round(len);
    if meta.file_attributes() & (FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
        let w = crate::volumes::wide(&path());
        let mut high = 0u32;
        // SAFETY: `w` is NUL-terminated and `high` is a valid out pointer.
        let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
        // INVALID_FILE_SIZE is also a valid low word; with a zero high word
        // it is ambiguous, so keep the rounded length then.
        if !(low == INVALID_FILE_SIZE && high == 0) {
            allocated = round(((high as u64) << 32) | low as u64);
        }
    }
    Sizes {
        allocated,
        apparent: len,
    }
}

#[cfg(not(any(unix, windows)))]
fn sizes_of(meta: &Metadata, _ctx: Ctx, _path: impl FnOnce() -> PathBuf) -> Sizes {
    Sizes {
        allocated: meta.len(),
        apparent: meta.len(),
    }
}

#[cfg(unix)]
fn dev_of(meta: &Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(meta.dev())
}

#[cfg(not(unix))]
fn dev_of(_meta: &Metadata) -> Option<u64> {
    None
}

#[cfg(unix)]
fn link_key(meta: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    (meta.nlink() > 1).then(|| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn link_key(_meta: &Metadata) -> Option<(u64, u64)> {
    None
}

/// Find a node by path relative to the scan root, for tests and the CLI.
pub fn find(tree: &Tree, rel: &Path) -> Option<NodeId> {
    let mut cur = ROOT;
    for comp in rel.components() {
        cur = tree
            .children(cur)
            .find(|&c| tree.name(c) == comp.as_os_str())?;
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::SizeMode;
    use std::io::Write;

    fn write(path: &Path, bytes: usize) {
        let mut f = fs::File::create(path).unwrap();
        f.write_all(&vec![7u8; bytes]).unwrap();
        f.sync_all().unwrap();
    }

    #[test]
    fn scans_nested_tree_with_correct_totals() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::create_dir(d.path().join("empty")).unwrap();
        write(&d.path().join("a/b/big"), 200_000);
        write(&d.path().join("a/small"), 1000);
        write(&d.path().join("top"), 5000);

        let t = scan_blocking(d.path(), ScanOptions::default()).unwrap();
        let a = find(&t, Path::new("a")).unwrap();
        let big = find(&t, Path::new("a/b/big")).unwrap();
        let empty = find(&t, Path::new("empty")).unwrap();

        assert_eq!(t.size(ROOT, SizeMode::Apparent), 206_000);
        assert_eq!(t.size(a, SizeMode::Apparent), 201_000);
        assert_eq!(t.size(empty, SizeMode::Apparent), 0);
        assert_eq!(t.node(big).kind, Kind::File);
        assert_eq!(t.path(big), d.path().join("a/b/big"));
        // 3 dirs (a, a/b, empty) + 3 files
        assert_eq!(t.node(ROOT).descendants, 6);
        #[cfg(unix)]
        assert!(t.size(big, SizeMode::Allocated) >= 200_000);
    }

    #[test]
    fn excluded_dirs_are_recorded_but_not_entered() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("keep")).unwrap();
        fs::create_dir_all(d.path().join("skip/deep")).unwrap();
        write(&d.path().join("keep/f"), 100);
        write(&d.path().join("skip/deep/f"), 100);
        let opts = ScanOptions {
            exclude: vec![d.path().join("skip")],
            ..Default::default()
        };
        let scan = Scan::start(d.path(), opts).unwrap();
        let progress = Arc::clone(&scan.progress);
        let t = scan.wait();
        let t = t.read().unwrap();
        let skip = find(&t, Path::new("skip")).unwrap();
        assert_eq!(t.children(skip).count(), 0);
        assert_eq!(t.size(ROOT, SizeMode::Apparent), 100);
        assert_eq!(progress.excluded.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn missing_root_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(scan_blocking(d.path().join("nope"), ScanOptions::default()).is_err());
    }

    #[test]
    fn file_root_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("f"), 1);
        assert!(scan_blocking(d.path().join("f"), ScanOptions::default()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_are_not_followed() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("a")).unwrap();
        write(&d.path().join("a/f"), 100);
        std::os::unix::fs::symlink(d.path(), d.path().join("a/loop")).unwrap();

        let t = scan_blocking(d.path(), ScanOptions::default()).unwrap();
        let l = find(&t, Path::new("a/loop")).unwrap();
        assert_eq!(t.node(l).kind, Kind::Other);
        assert_eq!(t.children(l).count(), 0);
        assert_eq!(t.node(ROOT).descendants, 3);
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_count_once() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("orig"), 100_000);
        fs::hard_link(d.path().join("orig"), d.path().join("link")).unwrap();

        let t = scan_blocking(d.path(), ScanOptions::default()).unwrap();
        assert_eq!(t.size(ROOT, SizeMode::Apparent), 100_000);
        assert_eq!(t.node(ROOT).descendants, 2);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_dir_is_marked_and_scan_continues() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let locked = d.path().join("locked");
        fs::create_dir(&locked).unwrap();
        write(&locked.join("hidden"), 10);
        write(&d.path().join("visible"), 10);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        // Root can read anything, so the check only means something as a normal user.
        let readable_anyway = fs::read_dir(&locked).is_ok();
        let t = scan_blocking(d.path(), ScanOptions::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let t = t.unwrap();

        let l = find(&t, Path::new("locked")).unwrap();
        assert!(find(&t, Path::new("visible")).is_some());
        if !readable_anyway {
            assert!(t.node(l).error);
            assert_eq!(t.children(l).count(), 0);
        }
    }

    #[test]
    fn cancel_stops_early_and_flags_it() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..50 {
            let p = d.path().join(format!("d{i}"));
            fs::create_dir(&p).unwrap();
            write(&p.join("f"), 10);
        }
        let scan = Scan::start(d.path(), ScanOptions::default()).unwrap();
        scan.cancel();
        let progress = Arc::clone(&scan.progress);
        let _ = scan.wait();
        assert!(progress.done.load(Ordering::Acquire));
        assert!(progress.cancelled.load(Ordering::Relaxed));
    }
}
