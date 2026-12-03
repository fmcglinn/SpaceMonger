//! Treemap layout, ported from SpaceMonger 1.4 (`FolderView.cpp`,
//! `BuildFolderLayout` / `SizeFolders`).
//!
//! The algorithm, as in the original:
//! 1. Take a folder's children largest first and deal them greedily into two
//!    lists, each going to whichever list has the smaller total.
//! 2. Split the rectangle across its longer side in proportion to the two
//!    totals (a bias setting can favour one direction).
//! 3. A list with more than one entry recurses into its half, as long as the
//!    half is bigger than the minimum box size.
//! 4. A single entry gets its own box. A folder box keeps a frame and a
//!    header strip for its name and lays out its own children inside.
//! 5. Anything that lands in a region smaller than the minimum becomes an
//!    unlabelled filler box.
//!
//! Rectangles are integer pixels, half-open: `[x, x + w) × [y, y + h)`.

use crate::tree::{Kind, NodeId, SizeMode, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn area(&self) -> i64 {
        self.w.max(0) as i64 * self.h.max(0) as i64
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.right() && py < self.bottom()
    }

    pub fn contains_rect(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }

    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// Settings that shape the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutParams {
    /// A region must be wider than this to hold a labelled box.
    pub min_w: i32,
    /// A region must be taller than this to hold a labelled box.
    pub min_h: i32,
    /// Folder frame width on the left, right and bottom.
    pub frame: i32,
    /// Folder header strip height (holds the folder name).
    pub header: i32,
    /// -20 (prefer stacking vertically) to +20 (prefer side by side). 0 is neutral.
    pub bias: i32,
}

impl LayoutParams {
    /// Minimum box sizes for density -3 (sparse) to +3 (dense), from the original.
    const MIN_SIZES: [(i32, i32); 7] = [
        (96, 64),
        (64, 48),
        (48, 32),
        (32, 24),
        (24, 16),
        (16, 12),
        (8, 6),
    ];

    /// The original's defaults at a given density (-3..=3).
    pub fn with_density(density: i32) -> Self {
        let (min_w, min_h) = Self::MIN_SIZES[(density.clamp(-3, 3) + 3) as usize];
        LayoutParams {
            min_w,
            min_h,
            frame: 3,
            header: 12,
            bias: 0,
        }
    }
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self::with_density(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// `None` for a filler box standing in for entries too small to show.
    pub node: Option<NodeId>,
    /// The largest entry the box stands for: the node itself, or for a
    /// filler the biggest of the entries it replaces.
    pub rep: NodeId,
    /// Index of the enclosing folder block, or `None` at the top level.
    pub parent: Option<u32>,
    /// Nesting depth below the layout root (0 for its direct children).
    pub depth: u16,
    pub rect: Rect,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// Parents always come before their children, so drawing in order works.
    pub blocks: Vec<Block>,
    pub area: Rect,
}

impl Layout {
    /// Innermost labelled block under a point.
    pub fn hit(&self, px: i32, py: i32) -> Option<usize> {
        self.blocks
            .iter()
            .rposition(|b| b.node.is_some() && b.rect.contains(px, py))
    }

    /// Inner area of a folder block, where its children go.
    pub fn inner(rect: Rect, p: &LayoutParams) -> Rect {
        Rect::new(
            rect.x + p.frame,
            rect.y + p.header,
            rect.w - 2 * p.frame,
            rect.h - p.header - p.frame,
        )
    }
}

/// Lay out the children of `root` inside `area`.
pub fn layout(
    tree: &Tree,
    root: NodeId,
    area: Rect,
    params: &LayoutParams,
    mode: SizeMode,
) -> Layout {
    let mut b = Builder {
        tree,
        params,
        mode,
        blocks: Vec::new(),
    };
    b.folder(root, area, None, 0);
    Layout {
        blocks: b.blocks,
        area,
    }
}

struct Builder<'a> {
    tree: &'a Tree,
    params: &'a LayoutParams,
    mode: SizeMode,
    blocks: Vec<Block>,
}

impl Builder<'_> {
    fn folder(&mut self, dir: NodeId, area: Rect, parent: Option<u32>, depth: u16) {
        if area.w <= 0 || area.h <= 0 {
            return;
        }
        let kids = self.tree.sorted_children(dir, self.mode);
        self.split(&kids, area, parent, depth);
    }

    fn size(&self, id: NodeId) -> u64 {
        self.tree.size(id, self.mode)
    }

    fn split(&mut self, items: &[NodeId], area: Rect, parent: Option<u32>, depth: u16) {
        // Greedy partition into two lists of near-equal total. `items` is
        // sorted largest first; zero-size entries are dropped.
        let mut l1 = Vec::new();
        let mut l2 = Vec::new();
        let (mut s1, mut s2) = (0u64, 0u64);
        for &id in items {
            let s = self.size(id);
            if s == 0 {
                continue;
            }
            if s1 <= s2 {
                l1.push(id);
                s1 += s;
            } else {
                l2.push(id);
                s2 += s;
            }
        }
        let total = s1 + s2;
        if total == 0 {
            return;
        }

        let (wbias, hbias) = match self.params.bias {
            b if b > 0 => (b + 8, 8),
            b if b < 0 => (8, -b + 8),
            _ => (8, 8),
        };
        let (r1, r2) = if area.w as i64 * wbias as i64 > area.h as i64 * hbias as i64 {
            let split = ((area.w as u128 * s1 as u128) / total as u128) as i32;
            (
                Rect::new(area.x, area.y, split, area.h),
                Rect::new(area.x + split, area.y, area.w - split, area.h),
            )
        } else {
            let split = ((area.h as u128 * s1 as u128) / total as u128) as i32;
            (
                Rect::new(area.x, area.y, area.w, split),
                Rect::new(area.x, area.y + split, area.w, area.h - split),
            )
        };

        self.place(&l1, r1, parent, depth);
        self.place(&l2, r2, parent, depth);
    }

    fn place(&mut self, list: &[NodeId], r: Rect, parent: Option<u32>, depth: u16) {
        if list.is_empty() || r.w <= 0 || r.h <= 0 {
            return;
        }
        let big_enough = r.w > self.params.min_w && r.h > self.params.min_h;
        if list.len() > 1 && big_enough {
            self.split(list, r, parent, depth);
        } else if big_enough {
            let id = list[0];
            let is_dir = self.tree.node(id).kind == Kind::Dir;
            let idx = self.push(Some(id), id, parent, depth, r, is_dir);
            if is_dir {
                let inner = Layout::inner(r, self.params);
                self.folder(id, inner, Some(idx), depth + 1);
            }
        } else {
            self.push(None, list[0], parent, depth, r, false);
        }
    }

    fn push(
        &mut self,
        node: Option<NodeId>,
        rep: NodeId,
        parent: Option<u32>,
        depth: u16,
        rect: Rect,
        is_dir: bool,
    ) -> u32 {
        let idx = self.blocks.len() as u32;
        self.blocks.push(Block {
            node,
            rep,
            parent,
            depth,
            rect,
            is_dir,
        });
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, Sizes};

    fn s(n: u64) -> Sizes {
        Sizes {
            allocated: n,
            apparent: n,
        }
    }

    /// Small deterministic PRNG so tests need no extra crates.
    struct XorShift(u64);
    impl XorShift {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn random_tree(seed: u64) -> Tree {
        let mut rng = XorShift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut t = Tree::new("/r".into());
        let mut dirs = vec![ROOT];
        for i in 0..400 {
            let parent = dirs[rng.below(dirs.len() as u64) as usize];
            if rng.below(5) == 0 {
                let d = t.add(parent, format!("d{i}").into(), Kind::Dir, s(0), None);
                dirs.push(d);
            } else {
                // Sizes over several orders of magnitude, some zero.
                let size = match rng.below(10) {
                    0 => 0,
                    1..=6 => rng.below(10_000),
                    7 | 8 => rng.below(10_000_000),
                    _ => rng.below(5_000_000_000),
                };
                t.add(parent, format!("f{i}").into(), Kind::File, s(size), None);
            }
        }
        t
    }

    fn check_invariants(t: &Tree, l: &Layout, p: &LayoutParams) {
        for (i, b) in l.blocks.iter().enumerate() {
            assert!(b.rect.w > 0 && b.rect.h > 0, "block {i} is empty: {b:?}");
            let container = match b.parent {
                None => l.area,
                Some(pi) => {
                    assert!((pi as usize) < i, "parent must come first");
                    let pb = &l.blocks[pi as usize];
                    assert!(pb.is_dir);
                    assert_eq!(b.depth, pb.depth + 1);
                    Layout::inner(pb.rect, p)
                }
            };
            assert!(
                container.contains_rect(&b.rect),
                "block {i} {:?} escapes its container {container:?}",
                b.rect
            );
            if let Some(n) = b.node {
                assert!(
                    t.size(n, SizeMode::Allocated) > 0,
                    "zero-size entries are not drawn"
                );
                assert!(
                    b.rect.w > p.min_w && b.rect.h > p.min_h,
                    "labelled box below minimum"
                );
            }
        }
        // Siblings never overlap.
        for (i, a) in l.blocks.iter().enumerate() {
            for b in &l.blocks[i + 1..] {
                if a.parent == b.parent {
                    assert!(!a.rect.overlaps(&b.rect), "siblings overlap: {a:?} {b:?}");
                }
            }
        }
    }

    /// Children of a container (folder inner area or the root area) tile it
    /// exactly whenever it has any non-zero content.
    fn check_tiling(t: &Tree, l: &Layout, p: &LayoutParams, root: NodeId) {
        let mut containers: Vec<(Option<u32>, Rect, NodeId)> = vec![(None, l.area, root)];
        for (i, b) in l.blocks.iter().enumerate() {
            if b.is_dir {
                containers.push((Some(i as u32), Layout::inner(b.rect, p), b.node.unwrap()));
            }
        }
        for (pi, rect, node) in containers {
            if rect.w <= 0 || rect.h <= 0 || t.size(node, SizeMode::Allocated) == 0 {
                continue;
            }
            let covered: i64 = l
                .blocks
                .iter()
                .filter(|b| b.parent == pi)
                .map(|b| b.rect.area())
                .sum();
            assert_eq!(
                covered,
                rect.area(),
                "children of {pi:?} don't tile {rect:?}"
            );
        }
    }

    #[test]
    fn invariants_hold_on_random_trees() {
        for seed in 1..=60 {
            let t = random_tree(seed);
            for (w, h) in [(1200, 800), (640, 480), (300, 900), (97, 61), (33, 25)] {
                for density in [-3, 0, 3] {
                    let mut p = LayoutParams::with_density(density);
                    p.bias = [0, 12, -12][(seed % 3) as usize];
                    let l = layout(&t, ROOT, Rect::new(0, 0, w, h), &p, SizeMode::Allocated);
                    check_invariants(&t, &l, &p);
                    check_tiling(&t, &l, &p, ROOT);
                }
            }
        }
    }

    #[test]
    fn area_is_proportional_to_size() {
        // Top-level entries only, with sizes big enough that none get culled.
        let mut t = Tree::new("/r".into());
        let sizes = [400u64, 300, 150, 100, 50];
        let ids: Vec<_> = sizes
            .iter()
            .enumerate()
            .map(|(i, &n)| t.add(ROOT, format!("f{i}").into(), Kind::File, s(n * 1000), None))
            .collect();
        let area = Rect::new(0, 0, 1000, 800);
        let l = layout(
            &t,
            ROOT,
            area,
            &LayoutParams::default(),
            SizeMode::Allocated,
        );
        let total: u64 = sizes.iter().sum();
        for (id, &n) in ids.iter().zip(&sizes) {
            let b = l
                .blocks
                .iter()
                .find(|b| b.node == Some(*id))
                .expect("block drawn");
            let got = b.rect.area() as f64 / area.area() as f64;
            let want = n as f64 / total as f64;
            assert!(
                (got - want).abs() < 0.005,
                "{id}: got {got:.4}, want {want:.4}"
            );
        }
    }

    #[test]
    fn folder_children_sit_below_the_header() {
        let mut t = Tree::new("/r".into());
        let d = t.add(ROOT, "d".into(), Kind::Dir, s(0), None);
        let f = t.add(d, "f".into(), Kind::File, s(10), None);
        let p = LayoutParams::default();
        let l = layout(&t, ROOT, Rect::new(0, 0, 400, 300), &p, SizeMode::Allocated);
        let db = l.blocks.iter().find(|b| b.node == Some(d)).unwrap();
        let fb = l.blocks.iter().find(|b| b.node == Some(f)).unwrap();
        assert_eq!(db.rect, Rect::new(0, 0, 400, 300));
        assert_eq!(fb.rect, Rect::new(3, 12, 394, 285));
        // Clicking the header hits the folder; clicking inside hits the file.
        assert_eq!(l.hit(10, 5).map(|i| l.blocks[i].node), Some(Some(d)));
        assert_eq!(l.hit(100, 100).map(|i| l.blocks[i].node), Some(Some(f)));
    }

    #[test]
    fn tiny_entries_become_fillers() {
        let mut t = Tree::new("/r".into());
        t.add(ROOT, "big".into(), Kind::File, s(1_000_000), None);
        for i in 0..50 {
            t.add(ROOT, format!("t{i}").into(), Kind::File, s(1), None);
        }
        let l = layout(
            &t,
            ROOT,
            Rect::new(0, 0, 400, 300),
            &LayoutParams::default(),
            SizeMode::Allocated,
        );
        assert!(l.blocks.iter().any(|b| b.node.is_none()));
        assert_eq!(l.blocks.iter().filter(|b| b.node.is_some()).count(), 1);
    }

    #[test]
    fn empty_tree_lays_out_nothing() {
        let t = Tree::new("/r".into());
        let l = layout(
            &t,
            ROOT,
            Rect::new(0, 0, 400, 300),
            &LayoutParams::default(),
            SizeMode::Allocated,
        );
        assert!(l.blocks.is_empty());
    }
}
