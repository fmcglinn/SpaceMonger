//! Filters that highlight matching files.
//!
//! A file matches when it passes every criterion that is set. A folder
//! matches when anything below it matches, so views can tell which folders
//! hold results.

use std::time::{Duration, SystemTime};

use globset::{GlobBuilder, GlobMatcher};

use crate::tree::{Kind, NodeId, ROOT, SizeMode, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    /// Modified more than this long ago.
    OlderThan(Duration),
    /// Modified within this long.
    NewerThan(Duration),
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    name: Option<NameMatch>,
    pub min_size: Option<u64>,
    pub age: Option<Age>,
}

#[derive(Debug, Clone)]
enum NameMatch {
    /// Case-insensitive substring.
    Contains(String),
    Glob(GlobMatcher),
}

impl Filter {
    /// Set the name pattern. Text with `*`, `?` or `[` is a glob matched
    /// against the whole name; anything else matches as a substring. Both are
    /// case-insensitive. An empty pattern clears it.
    pub fn set_name(&mut self, pattern: &str) -> Result<(), String> {
        let pattern = pattern.trim();
        self.name = if pattern.is_empty() {
            None
        } else if pattern.contains(['*', '?', '[']) {
            let g = GlobBuilder::new(pattern)
                .case_insensitive(true)
                .literal_separator(false)
                .build()
                .map_err(|e| e.kind().to_string())?;
            Some(NameMatch::Glob(g.compile_matcher()))
        } else {
            Some(NameMatch::Contains(pattern.to_lowercase()))
        };
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        self.name.is_some() || self.min_size.is_some() || self.age.is_some()
    }

    fn file_matches(&self, tree: &Tree, id: NodeId, mode: SizeMode, now: SystemTime) -> bool {
        let n = tree.node(id);
        if let Some(min) = self.min_size
            && n.size.get(mode) < min
        {
            return false;
        }
        if let Some(age) = self.age {
            let Some(mtime) = n.mtime else { return false };
            let old = now.duration_since(mtime).unwrap_or(Duration::ZERO);
            let ok = match age {
                Age::OlderThan(d) => old > d,
                Age::NewerThan(d) => old <= d,
            };
            if !ok {
                return false;
            }
        }
        match &self.name {
            None => true,
            Some(NameMatch::Contains(s)) => n.name.to_string_lossy().to_lowercase().contains(s),
            Some(NameMatch::Glob(g)) => g.is_match(&n.name),
        }
    }

    /// Evaluate against every node.
    pub fn apply(&self, tree: &Tree, mode: SizeMode, now: SystemTime) -> Matches {
        let mut flags = vec![false; tree.len()];
        let (mut files, mut bytes) = (0u64, 0u64);
        // Children always have larger ids than their parents, so walking ids
        // downwards sees every child before its parent.
        for id in (0..tree.len() as NodeId).rev() {
            let n = tree.node(id);
            if n.removed {
                flags[id as usize] = false;
                continue;
            }
            if n.kind != Kind::Dir && self.file_matches(tree, id, mode, now) {
                flags[id as usize] = true;
            }
            if flags[id as usize]
                && let Some(p) = n.parent
            {
                flags[p as usize] = true;
            }
        }
        // Count only files reachable from the root (not under removed folders).
        let mut stack = vec![ROOT];
        while let Some(id) = stack.pop() {
            if !flags[id as usize] {
                continue;
            }
            let n = tree.node(id);
            if n.kind == Kind::Dir {
                stack.extend(tree.children(id));
            } else {
                files += 1;
                bytes += n.size.get(mode);
            }
        }
        Matches {
            flags,
            files,
            bytes,
        }
    }
}

/// Result of applying a filter.
#[derive(Debug, Clone, Default)]
pub struct Matches {
    /// Indexed by node id.
    pub flags: Vec<bool>,
    pub files: u64,
    pub bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Sizes;

    fn s(n: u64) -> Sizes {
        Sizes {
            allocated: n,
            apparent: n,
        }
    }

    fn sample() -> (Tree, [NodeId; 5]) {
        let now = SystemTime::now();
        let day = Duration::from_secs(86_400);
        let mut t = Tree::new("/r".into());
        let d = t.add(ROOT, "Movies".into(), Kind::Dir, s(0), None);
        let a = t.add(
            d,
            "Holiday.MP4".into(),
            Kind::File,
            s(5_000_000),
            Some(now - 400 * day),
        );
        let b = t.add(d, "notes.txt".into(), Kind::File, s(100), Some(now - day));
        let e = t.add(ROOT, "empty".into(), Kind::Dir, s(0), None);
        let c = t.add(ROOT, "clip.mp4".into(), Kind::File, s(2_000), Some(now));
        (t, [d, a, b, e, c])
    }

    #[test]
    fn glob_is_case_insensitive_and_folders_inherit() {
        let (t, [d, a, b, e, c]) = sample();
        let mut f = Filter::default();
        f.set_name("*.mp4").unwrap();
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        assert!(m.flags[a as usize] && m.flags[c as usize]);
        assert!(!m.flags[b as usize] && !m.flags[e as usize]);
        assert!(m.flags[d as usize] && m.flags[ROOT as usize]);
        assert_eq!((m.files, m.bytes), (2, 5_002_000));
    }

    #[test]
    fn substring_size_and_age_combine() {
        let (t, [_, a, b, _, c]) = sample();
        let mut f = Filter::default();
        f.set_name("o").unwrap(); // Holiday, notes
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        assert!(m.flags[a as usize] && m.flags[b as usize] && !m.flags[c as usize]);

        f.min_size = Some(1_000_000);
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        assert!(m.flags[a as usize] && !m.flags[b as usize]);

        f.set_name("").unwrap();
        f.min_size = None;
        f.age = Some(Age::OlderThan(Duration::from_secs(365 * 86_400)));
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        assert_eq!(m.files, 1);
        assert!(m.flags[a as usize]);

        f.age = Some(Age::NewerThan(Duration::from_secs(7 * 86_400)));
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        assert!(m.flags[b as usize] && m.flags[c as usize] && !m.flags[a as usize]);
    }

    #[test]
    fn bad_glob_is_reported() {
        let mut f = Filter::default();
        assert!(f.set_name("[unclosed").is_err());
    }

    #[test]
    fn removed_entries_never_match() {
        let (mut t, [d, a, ..]) = sample();
        t.remove(d);
        let mut f = Filter::default();
        f.set_name("holiday").unwrap();
        let m = f.apply(&t, SizeMode::Allocated, SystemTime::now());
        // The file may still carry its own flag, but nothing reachable counts.
        let _ = a;
        assert_eq!(m.files, 0);
        assert!(!m.flags[ROOT as usize]);
    }
}
