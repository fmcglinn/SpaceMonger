//! The set of selected boxes.
//!
//! Items never overlap: a selected folder absorbs any selected items inside
//! it, and an item inside a selected folder can't be added. So the combined
//! size is a plain sum, and trashing the set never trashes anything twice.

use spacemonger_core::{NodeId, ROOT, SizeMode, Tree};

#[derive(Debug, Default, Clone)]
pub struct Selection {
    /// In the order picked.
    items: Vec<NodeId>,
}

/// What a Cmd/Ctrl-click did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Added,
    Removed,
    /// Not added: this selected folder already includes it.
    Covered(NodeId),
    /// Not added: the root can't join a selection of several items.
    Ignored,
}

impl Selection {
    #[cfg(test)]
    pub fn one(id: NodeId) -> Self {
        Selection { items: vec![id] }
    }

    pub fn set_one(&mut self, id: Option<NodeId>) {
        self.items.clear();
        self.items.extend(id);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.items.contains(&id)
    }

    pub fn items(&self) -> &[NodeId] {
        &self.items
    }

    /// The item, when exactly one is selected.
    pub fn single(&self) -> Option<NodeId> {
        match self.items.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// Add `id`, or remove it if it is already selected.
    pub fn toggle(&mut self, tree: &Tree, id: NodeId) -> Toggle {
        if let Some(i) = self.items.iter().position(|&s| s == id) {
            self.items.remove(i);
            return Toggle::Removed;
        }
        if id == ROOT && !self.items.is_empty() {
            return Toggle::Ignored;
        }
        let ancestry = tree.ancestry(id);
        if let Some(&covering) = self.items.iter().find(|s| ancestry.contains(s)) {
            return Toggle::Covered(covering);
        }
        self.items.retain(|&s| !tree.ancestry(s).contains(&id));
        self.items.push(id);
        Toggle::Added
    }

    /// Drop items that were removed from the tree, directly or with a folder.
    pub fn retain_alive(&mut self, tree: &Tree) {
        self.items
            .retain(|&s| tree.ancestry(s).iter().all(|&a| !tree.node(a).removed));
    }

    /// Combined size of the selected items.
    pub fn total(&self, tree: &Tree, mode: SizeMode) -> u64 {
        self.items.iter().map(|&s| tree.size(s, mode)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacemonger_core::{Kind, Sizes};
    use std::path::PathBuf;

    /// root/{a/{a1 (10), a2 (20)}, b (5)}
    fn tree() -> (Tree, NodeId, NodeId, NodeId, NodeId) {
        let mut t = Tree::new(PathBuf::from("/r"));
        let sz = |n| Sizes {
            allocated: n,
            apparent: n,
        };
        let a = t.add(ROOT, "a".into(), Kind::Dir, Sizes::default(), None);
        let a1 = t.add(a, "a1".into(), Kind::File, sz(10), None);
        let a2 = t.add(a, "a2".into(), Kind::File, sz(20), None);
        let b = t.add(ROOT, "b".into(), Kind::File, sz(5), None);
        (t, a, a1, a2, b)
    }

    #[test]
    fn toggle_adds_and_removes() {
        let (t, _, a1, _, b) = tree();
        let mut s = Selection::one(a1);
        assert_eq!(s.toggle(&t, b), Toggle::Added);
        assert_eq!(s.items(), &[a1, b]);
        assert_eq!(s.toggle(&t, a1), Toggle::Removed);
        assert_eq!(s.items(), &[b]);
    }

    #[test]
    fn folder_absorbs_children() {
        let (t, a, a1, a2, b) = tree();
        let mut s = Selection::one(a1);
        s.toggle(&t, a2);
        s.toggle(&t, b);
        assert_eq!(s.toggle(&t, a), Toggle::Added);
        assert_eq!(s.items(), &[b, a]);
    }

    #[test]
    fn child_of_selected_folder_is_refused() {
        let (t, a, a1, _, _) = tree();
        let mut s = Selection::one(a);
        assert_eq!(s.toggle(&t, a1), Toggle::Covered(a));
        assert_eq!(s.items(), &[a]);
    }

    #[test]
    fn root_does_not_join_a_selection() {
        let (t, _, a1, _, _) = tree();
        let mut s = Selection::one(a1);
        assert_eq!(s.toggle(&t, ROOT), Toggle::Ignored);
        assert_eq!(s.items(), &[a1]);
    }

    #[test]
    fn set_one_replaces() {
        let (t, _, a1, a2, b) = tree();
        let mut s = Selection::one(a1);
        s.toggle(&t, a2);
        s.set_one(Some(b));
        assert_eq!(s.items(), &[b]);
        s.set_one(None);
        assert!(s.is_empty());
    }

    #[test]
    fn total_has_no_double_count() {
        let (t, a, a1, _, b) = tree();
        let mut s = Selection::one(a1);
        s.toggle(&t, a);
        s.toggle(&t, b);
        assert_eq!(s.total(&t, SizeMode::Allocated), 35);
    }

    #[test]
    fn retain_alive_drops_removed_items_and_their_contents() {
        let (mut t, a, a1, _, b) = tree();
        let mut s = Selection::one(a1);
        s.toggle(&t, b);
        t.remove(a);
        s.retain_alive(&t);
        assert_eq!(s.items(), &[b]);
    }
}
