//! Arena tree of scanned entries.
//!
//! Nodes live in one `Vec` and refer to each other by index. Directory totals
//! are kept up to date incrementally as the scanner adds entries, so a
//! partially scanned tree is always consistent and can be drawn.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub type NodeId = u32;

/// The root is always node 0.
pub const ROOT: NodeId = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// Symlink, socket, device or anything else that isn't a plain file or dir.
    Other,
}

/// Which size to measure: space on disk, or the file's logical length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SizeMode {
    #[default]
    Allocated,
    Apparent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sizes {
    pub allocated: u64,
    pub apparent: u64,
}

impl Sizes {
    pub fn get(self, mode: SizeMode) -> u64 {
        match mode {
            SizeMode::Allocated => self.allocated,
            SizeMode::Apparent => self.apparent,
        }
    }

    fn add(&mut self, other: Sizes) {
        self.allocated += other.allocated;
        self.apparent += other.apparent;
    }

    fn sub(&mut self, other: Sizes) {
        self.allocated -= other.allocated;
        self.apparent -= other.apparent;
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: OsString,
    pub kind: Kind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// For files: the file's own size. For dirs: the sum of everything below.
    pub size: Sizes,
    pub mtime: Option<SystemTime>,
    /// Files and dirs below this node (dirs only; not counting itself).
    pub descendants: u64,
    /// The directory could not be fully read.
    pub error: bool,
    /// Removed from the tree (e.g. moved to the trash). Kept so ids stay stable.
    pub removed: bool,
}

#[derive(Debug, Clone)]
pub struct Tree {
    root_path: PathBuf,
    nodes: Vec<Node>,
    /// Bumped on every change, so views know when to re-lay out.
    generation: u64,
}

impl Tree {
    pub fn new(root_path: PathBuf) -> Self {
        let root = Node {
            name: root_path.as_os_str().to_owned(),
            kind: Kind::Dir,
            parent: None,
            children: Vec::new(),
            size: Sizes::default(),
            mtime: None,
            descendants: 0,
            error: false,
            removed: false,
        };
        Tree {
            root_path,
            nodes: vec![root],
            generation: 0,
        }
    }

    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() == 1
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn name(&self, id: NodeId) -> &OsStr {
        &self.nodes[id as usize].name
    }

    pub fn size(&self, id: NodeId, mode: SizeMode) -> u64 {
        self.nodes[id as usize].size.get(mode)
    }

    /// Children that haven't been removed.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id as usize]
            .children
            .iter()
            .copied()
            .filter(|&c| !self.nodes[c as usize].removed)
    }

    pub fn depth(&self, mut id: NodeId) -> usize {
        let mut d = 0;
        while let Some(p) = self.nodes[id as usize].parent {
            d += 1;
            id = p;
        }
        d
    }

    /// Ancestors from the root down to `id`, inclusive.
    pub fn ancestry(&self, mut id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        while let Some(p) = self.nodes[id as usize].parent {
            out.push(p);
            id = p;
        }
        out.reverse();
        out
    }

    /// Full filesystem path of a node.
    pub fn path(&self, id: NodeId) -> PathBuf {
        let chain = self.ancestry(id);
        let mut p = self.root_path.clone();
        for &n in &chain[1..] {
            p.push(&self.nodes[n as usize].name);
        }
        p
    }

    /// Add a child entry. Its size is added to every ancestor.
    pub fn add(
        &mut self,
        parent: NodeId,
        name: OsString,
        kind: Kind,
        size: Sizes,
        mtime: Option<SystemTime>,
    ) -> NodeId {
        let id = NodeId::try_from(self.nodes.len()).expect("more than u32::MAX entries");
        self.nodes.push(Node {
            name,
            kind,
            parent: Some(parent),
            children: Vec::new(),
            size,
            mtime,
            descendants: 0,
            error: false,
            removed: false,
        });
        self.nodes[parent as usize].children.push(id);
        let mut cur = Some(parent);
        while let Some(c) = cur {
            let n = &mut self.nodes[c as usize];
            n.size.add(size);
            n.descendants += 1;
            cur = n.parent;
        }
        self.generation += 1;
        id
    }

    pub fn set_error(&mut self, id: NodeId) {
        self.nodes[id as usize].error = true;
        self.generation += 1;
    }

    pub fn set_mtime(&mut self, id: NodeId, mtime: Option<SystemTime>) {
        self.nodes[id as usize].mtime = mtime;
    }

    /// Mark a node removed and subtract its size from every ancestor.
    pub fn remove(&mut self, id: NodeId) {
        assert_ne!(id, ROOT, "cannot remove the root");
        let n = &mut self.nodes[id as usize];
        if n.removed {
            return;
        }
        n.removed = true;
        let size = n.size;
        let count = n.descendants + 1;
        let mut cur = n.parent;
        while let Some(c) = cur {
            let p = &mut self.nodes[c as usize];
            p.size.sub(size);
            p.descendants -= count;
            cur = p.parent;
        }
        self.generation += 1;
    }

    /// Children of `id` sorted largest first under `mode`.
    pub fn sorted_children(&self, id: NodeId, mode: SizeMode) -> Vec<NodeId> {
        let mut v: Vec<NodeId> = self.children(id).collect();
        v.sort_by_key(|&a| std::cmp::Reverse(self.size(a, mode)));
        v
    }

    /// The `n` largest entries anywhere in the tree (files and dirs), largest first.
    pub fn largest(&self, n: usize, mode: SizeMode, files_only: bool) -> Vec<NodeId> {
        let mut v: Vec<NodeId> = (1..self.nodes.len() as NodeId)
            .filter(|&i| {
                let node = &self.nodes[i as usize];
                !node.removed && (!files_only || node.kind != Kind::Dir)
            })
            .filter(|&i| !self.has_removed_ancestor(i))
            .collect();
        v.sort_by_key(|&a| std::cmp::Reverse(self.size(a, mode)));
        v.truncate(n);
        v
    }

    fn has_removed_ancestor(&self, mut id: NodeId) -> bool {
        while let Some(p) = self.nodes[id as usize].parent {
            if self.nodes[p as usize].removed {
                return true;
            }
            id = p;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Sizes {
        Sizes {
            allocated: n,
            apparent: n,
        }
    }

    #[test]
    fn totals_roll_up_and_remove_subtracts() {
        let mut t = Tree::new("/r".into());
        let a = t.add(ROOT, "a".into(), Kind::Dir, s(0), None);
        let b = t.add(a, "b".into(), Kind::Dir, s(0), None);
        t.add(b, "f1".into(), Kind::File, s(100), None);
        let f2 = t.add(a, "f2".into(), Kind::File, s(50), None);
        assert_eq!(t.size(ROOT, SizeMode::Allocated), 150);
        assert_eq!(t.size(a, SizeMode::Allocated), 150);
        assert_eq!(t.size(b, SizeMode::Allocated), 100);
        assert_eq!(t.node(ROOT).descendants, 4);

        t.remove(b);
        assert_eq!(t.size(ROOT, SizeMode::Allocated), 50);
        assert_eq!(t.node(ROOT).descendants, 2);
        assert_eq!(t.children(a).collect::<Vec<_>>(), vec![f2]);
        assert_eq!(t.largest(10, SizeMode::Allocated, true), vec![f2]);
    }

    #[test]
    fn path_joins_names() {
        let mut t = Tree::new("/r".into());
        let a = t.add(ROOT, "a".into(), Kind::Dir, s(0), None);
        let f = t.add(a, "f".into(), Kind::File, s(1), None);
        assert_eq!(t.path(f), PathBuf::from("/r/a/f"));
        assert_eq!(t.depth(f), 2);
    }
}
