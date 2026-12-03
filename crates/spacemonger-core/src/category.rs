//! File categories by extension, for colouring and the legend.
//!
//! Matching is on the extension only, case-insensitive. A name with no
//! recognised extension is `Other`.

use std::ffi::OsStr;
use std::path::Path;

use crate::tree::{Kind, NodeId, SizeMode, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Video,
    Audio,
    Image,
    Archive,
    DiskImage,
    Document,
    Code,
    Executable,
    Data,
    Other,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Category::Video,
        Category::Audio,
        Category::Image,
        Category::Archive,
        Category::DiskImage,
        Category::Document,
        Category::Code,
        Category::Executable,
        Category::Data,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Image => "Images",
            Category::Archive => "Archives",
            Category::DiskImage => "Disk images & VMs",
            Category::Document => "Documents",
            Category::Code => "Code & text",
            Category::Executable => "Programs & libraries",
            Category::Data => "Data & databases",
            Category::Other => "Other",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn of_name(name: &OsStr) -> Category {
        let Some(ext) = Path::new(name).extension().and_then(OsStr::to_str) else {
            return Category::Other;
        };
        let ext = ext.to_ascii_lowercase();
        // Compound extensions like .tar.gz land on the last part, which is enough.
        match ext.as_str() {
            "mp4" | "m4v" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "mpg" | "mpeg" | "flv"
            | "ts" | "m2ts" | "mts" | "vob" | "3gp" => Category::Video,

            "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" | "aif"
            | "aiff" | "alac" | "mid" | "midi" => Category::Audio,

            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "webp"
            | "avif" | "svg" | "psd" | "ico" | "icns" | "raw" | "cr2" | "cr3" | "nef" | "arw"
            | "dng" | "orf" | "raf" => Category::Image,

            "zip" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" | "lz4" | "7z"
            | "rar" | "cab" | "jar" | "war" | "whl" | "deb" | "rpm" | "apk" | "pkg" | "msi"
            | "crate" | "nupkg" => Category::Archive,

            "iso" | "dmg" | "img" | "qcow2" | "qcow" | "vmdk" | "vdi" | "vhd" | "vhdx" | "ova"
            | "ovf" | "sparseimage" | "sparsebundle" | "hdd" => Category::DiskImage,

            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
            | "rtf" | "epub" | "pages" | "numbers" | "key" | "vsd" | "vsdx" => Category::Document,

            "rs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" | "py" | "pyi"
            | "js" | "mjs" | "cjs" | "jsx" | "tsx" | "go" | "java" | "kt" | "kts" | "swift"
            | "rb" | "php" | "cs" | "fs" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "pl"
            | "lua" | "r" | "scala" | "hs" | "ex" | "exs" | "erl" | "clj" | "dart" | "vue"
            | "svelte" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "json" | "jsonl"
            | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "xml" | "md" | "rst" | "txt"
            | "tex" | "j2" | "jinja" | "tpl" | "proto" | "graphql" | "tf" | "nix" | "cmake"
            | "mk" | "gradle" | "csv" | "tsv" | "patch" | "diff" => Category::Code,

            "exe" | "dll" | "so" | "dylib" | "a" | "lib" | "o" | "obj" | "rlib" | "rmeta"
            | "bin" | "wasm" | "sys" | "ko" | "elf" | "app" | "appimage" | "class" | "pyc"
            | "node" => Category::Executable,

            "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "parquet" | "avro" | "orc"
            | "arrow" | "feather" | "h5" | "hdf5" | "npy" | "npz" | "pkl" | "pickle" | "rrd"
            | "pcap" | "pcapng" | "log" | "dat" | "pack" | "idx" | "pst" | "ost" | "mbox"
            | "bak" => Category::Data,

            _ => Category::Other,
        }
    }
}

/// Bytes per category under `root`, indexed by [`Category::index`].
pub fn totals(tree: &Tree, root: NodeId, mode: SizeMode) -> [u64; Category::ALL.len()] {
    let mut out = [0u64; Category::ALL.len()];
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let n = tree.node(id);
        if n.kind == Kind::Dir {
            stack.extend(tree.children(id));
        } else {
            out[Category::of_name(&n.name).index()] += n.size.get(mode);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, Sizes};

    #[test]
    fn categorises_by_extension_case_insensitively() {
        assert_eq!(Category::of_name("a.MKV".as_ref()), Category::Video);
        assert_eq!(Category::of_name("b.tar.gz".as_ref()), Category::Archive);
        assert_eq!(Category::of_name("vm.qcow2".as_ref()), Category::DiskImage);
        assert_eq!(Category::of_name("Makefile".as_ref()), Category::Other);
        assert_eq!(Category::of_name(".bashrc".as_ref()), Category::Other);
        assert_eq!(Category::of_name("lib.rs".as_ref()), Category::Code);
    }

    #[test]
    fn totals_sum_files_below_root() {
        let s = |n| Sizes {
            allocated: n,
            apparent: n,
        };
        let mut t = Tree::new("/r".into());
        let d = t.add(ROOT, "d".into(), Kind::Dir, s(0), None);
        t.add(d, "a.mp4".into(), Kind::File, s(100), None);
        t.add(ROOT, "b.mp4".into(), Kind::File, s(50), None);
        t.add(ROOT, "c.zip".into(), Kind::File, s(7), None);
        let tot = totals(&t, ROOT, SizeMode::Allocated);
        assert_eq!(tot[Category::Video.index()], 150);
        assert_eq!(tot[Category::Archive.index()], 7);
        assert_eq!(
            totals(&t, d, SizeMode::Allocated)[Category::Video.index()],
            100
        );
    }
}
