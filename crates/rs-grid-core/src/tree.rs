//! Hierarchical rows ("tree data").
//!
//! A row may name a parent through
//! [`DataSource::parent`](crate::datasource::DataSource::parent). When tree
//! mode is on, [`GridModel`](crate::model::GridModel) turns those links into
//! the ordered list of rows to display: a depth-first walk that skips the
//! children of collapsed rows. Sorting applies inside each level (siblings
//! keep the active sort order), and a filter keeps every matching row, all
//! of its ancestors (expanded, so the match is reachable) and all of its
//! descendants.
//!
//! Everything here is pure and O(n) in the row count; [`TreeState`] caches
//! the structure so that expanding or collapsing a row only re-runs the
//! flattening step, not the parent resolution.

use std::collections::HashSet;

/// Marker for "no row" in the dense index vectors below.
const NO_ROW: u64 = u64::MAX;

/// How many levels are expanded by default — the state every row starts in
/// until the user toggles it, and the state `ExpandAll` / `CollapseAll`
/// reset to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ExpandDepth {
    /// Every row starts collapsed: only the roots are visible.
    #[default]
    None,
    /// Every row starts expanded: nothing is hidden.
    All,
    /// Rows at a depth below `n` start expanded (`Levels(1)` shows the
    /// roots and their direct children).
    Levels(u32),
}

impl ExpandDepth {
    /// Whether a row at `depth` (0 = root) is expanded by default.
    pub fn expands(self, depth: u32) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Levels(n) => depth < n,
        }
    }
}

/// What the renderer needs to draw the tree cell of one display row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeRowInfo {
    /// Physical (data source) row index.
    pub physical: u64,
    /// Number of ancestors (0 = root).
    pub depth: u32,
    /// Whether the row has at least one child (draws a chevron).
    pub has_children: bool,
    /// Whether the row is currently expanded.
    pub expanded: bool,
}

/// Keyboard intent on the tree column, resolved to a command by
/// [`GridState::tree_key_command`](crate::state::GridState::tree_key_command).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TreeKey {
    /// Arrow Right: expand a collapsed parent.
    Expand,
    /// Arrow Left: collapse an expanded parent, or move to the parent row.
    Collapse,
    /// Enter: toggle a parent.
    Toggle,
}

// ── TreeIndex ────────────────────────────────────────────────────────────

/// Parent links resolved into depths and ordered child lists.
///
/// Invalid links are repaired rather than rejected: a parent that is out of
/// range or the row itself makes the row a root, and a cycle is broken by
/// turning the row that closes it into a root. Every row is therefore
/// reachable from exactly one root.
#[derive(Debug, Clone, Default)]
pub struct TreeIndex {
    /// Parent of each row (`NO_ROW` for a root), after repair.
    parent: Vec<u64>,
    /// Number of ancestors of each row.
    depth: Vec<u32>,
    /// Root rows, in display order.
    roots: Vec<u64>,
    /// `children[child_offsets[r]..child_offsets[r + 1]]` are the children
    /// of `r`, in display order (CSR layout: two flat vectors instead of
    /// one `Vec` per row).
    child_offsets: Vec<usize>,
    children: Vec<u64>,
}

impl TreeIndex {
    /// Build the index for rows `0..n`.
    ///
    /// `parent_of(r)` is the raw parent link of row `r`. `order` gives the
    /// order siblings are listed in (typically the active sort order); when
    /// its length is not `n` the natural order `0..n` is used.
    pub fn build(
        n: u64,
        parent_of: impl Fn(u64) -> Option<u64>,
        order: &[u64],
    ) -> Self {
        let len = n as usize;
        let mut parent: Vec<u64> = (0..n)
            .map(|r| match parent_of(r) {
                Some(p) if p < n && p != r => p,
                _ => NO_ROW,
            })
            .collect();

        // Depths, breaking cycles on the way. 0 = unvisited, 1 = on the
        // current walk, 2 = done.
        let mut state = vec![0u8; len];
        let mut depth = vec![0u32; len];
        let mut walk: Vec<u64> = Vec::new();
        for start in 0..n {
            if state[start as usize] == 2 {
                continue;
            }
            walk.clear();
            let mut cur = start;
            loop {
                let s = state[cur as usize];
                if s == 2 {
                    break;
                }
                if s == 1 {
                    // `cur` is already on this walk: the last row pushed
                    // points back into it. Cut that link.
                    let last = *walk.last().expect("cycle implies a walk");
                    parent[last as usize] = NO_ROW;
                    break;
                }
                state[cur as usize] = 1;
                walk.push(cur);
                match parent[cur as usize] {
                    NO_ROW => break,
                    p => cur = p,
                }
            }
            // The walk runs child → ancestor, so resolve it backwards.
            for &row in walk.iter().rev() {
                let r = row as usize;
                depth[r] = match parent[r] {
                    NO_ROW => 0,
                    p => depth[p as usize] + 1,
                };
                state[r] = 2;
            }
        }

        // Child lists in CSR layout, filled in `order` so each sibling list
        // inherits the sort.
        let mut child_offsets = vec![0usize; len + 1];
        for &p in &parent {
            if p != NO_ROW {
                child_offsets[p as usize + 1] += 1;
            }
        }
        for i in 0..len {
            child_offsets[i + 1] += child_offsets[i];
        }
        let mut cursor = child_offsets.clone();
        let mut children = vec![0u64; child_offsets[len]];
        let mut roots = Vec::new();
        let mut place = |row: u64| match parent[row as usize] {
            NO_ROW => roots.push(row),
            p => {
                let slot = &mut cursor[p as usize];
                children[*slot] = row;
                *slot += 1;
            }
        };
        if order.len() == len {
            order.iter().copied().for_each(&mut place);
        } else {
            (0..n).for_each(&mut place);
        }

        Self {
            parent,
            depth,
            roots,
            child_offsets,
            children,
        }
    }

    /// Number of rows indexed.
    pub fn len(&self) -> u64 {
        self.parent.len() as u64
    }

    /// Whether the index holds no rows.
    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    /// Parent of `row` after repair, `None` for a root or an unknown row.
    pub fn parent(&self, row: u64) -> Option<u64> {
        match self.parent.get(row as usize) {
            Some(&p) if p != NO_ROW => Some(p),
            _ => None,
        }
    }

    /// Number of ancestors of `row` (0 for a root or an unknown row).
    pub fn depth(&self, row: u64) -> u32 {
        self.depth.get(row as usize).copied().unwrap_or(0)
    }

    /// Root rows, in display order.
    pub fn roots(&self) -> &[u64] {
        &self.roots
    }

    /// Children of `row`, in display order.
    pub fn children(&self, row: u64) -> &[u64] {
        let r = row as usize;
        if r + 1 >= self.child_offsets.len() {
            return &[];
        }
        &self.children[self.child_offsets[r]..self.child_offsets[r + 1]]
    }

    /// Whether `row` has at least one child.
    pub fn has_children(&self, row: u64) -> bool {
        !self.children(row).is_empty()
    }
}

// ── filter marks ─────────────────────────────────────────────────────────

/// Which rows a filter matched, and which rows are ancestors of a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterMarks {
    matched: Vec<bool>,
    ancestor: Vec<bool>,
}

impl FilterMarks {
    /// Mark `matches` (physical rows) and every ancestor of each. O(n): the
    /// upward walk stops at the first ancestor already marked.
    pub fn new(index: &TreeIndex, matches: &[u64]) -> Self {
        let len = index.len() as usize;
        let mut matched = vec![false; len];
        let mut ancestor = vec![false; len];
        for &m in matches {
            let Some(slot) = matched.get_mut(m as usize) else {
                continue;
            };
            *slot = true;
            let mut cur = index.parent(m);
            while let Some(p) = cur {
                if ancestor[p as usize] {
                    break;
                }
                ancestor[p as usize] = true;
                cur = index.parent(p);
            }
        }
        Self { matched, ancestor }
    }

    /// Whether the filter matched `row`.
    pub fn is_match(&self, row: u64) -> bool {
        self.matched.get(row as usize).copied().unwrap_or(false)
    }

    /// Whether `row` has a matching descendant.
    pub fn is_ancestor(&self, row: u64) -> bool {
        self.ancestor.get(row as usize).copied().unwrap_or(false)
    }
}

// ── flattening ───────────────────────────────────────────────────────────

/// Flatten `index` into display order: a depth-first walk over the roots
/// that descends into a row only when `expanded(row)` is `true`.
///
/// With `marks`, a row is kept when it matches, has a matching descendant,
/// or has a matching ancestor (a matching parent keeps its whole subtree).
pub fn flatten(
    index: &TreeIndex,
    expanded: impl Fn(u64) -> bool,
    marks: Option<&FilterMarks>,
) -> Vec<u64> {
    let mut out = Vec::new();
    // (row, has a matching ancestor)
    let mut stack: Vec<(u64, bool)> =
        index.roots().iter().rev().map(|&r| (r, false)).collect();
    while let Some((row, under_match)) = stack.pop() {
        let (keep, child_under) = match marks {
            None => (true, false),
            Some(m) => {
                let is_match = m.is_match(row);
                (
                    under_match || is_match || m.is_ancestor(row),
                    under_match || is_match,
                )
            }
        };
        if !keep {
            continue;
        }
        out.push(row);
        if expanded(row) {
            stack.extend(
                index.children(row).iter().rev().map(|&c| (c, child_under)),
            );
        }
    }
    out
}

// ── TreeState ────────────────────────────────────────────────────────────

/// Tree-mode configuration plus the cached display list, held by
/// [`GridModel::tree`](crate::model::GridModel::tree).
///
/// Expansion is stored as a default ([`ExpandDepth`]) plus the set of rows
/// whose state differs from it, so `ExpandAll` / `CollapseAll` are O(1)
/// and no per-row flag has to be kept for untouched rows.
///
/// While a filter is active the ancestors of matching rows are shown
/// expanded through a temporary overlay: the user's own expansion state is
/// left untouched and comes back when the filter is cleared. Toggles made
/// while filtering apply to that overlay.
#[derive(Debug, Clone, Default)]
pub struct TreeState {
    /// Whether tree mode is requested. It only takes effect for
    /// client-side models within the client-side sort limit — see
    /// [`Self::is_active`].
    pub enabled: bool,
    /// Key of the column that carries the indentation and the chevron.
    /// `None` (or an unknown key) means the first column.
    pub column: Option<String>,
    /// Expansion state of rows the user has not toggled.
    pub default_depth: ExpandDepth,
    /// Rows whose expansion differs from `default_depth`.
    toggled: HashSet<u64>,
    /// Rows toggled while the current filter was active (relative to the
    /// filter overlay). Cleared when the set of matches changes.
    filter_toggled: HashSet<u64>,
    index: TreeIndex,
    marks: Option<FilterMarks>,
    /// Display index → physical row.
    rows: Vec<u64>,
    /// Physical row → display index (`NO_ROW` when hidden).
    pos: Vec<u64>,
    active: bool,
}

impl TreeState {
    /// Whether the display list currently comes from the tree (tree mode
    /// enabled, client-side data, row count within the client-side limit).
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Visible rows in display order (physical indices). Empty when the
    /// tree is not active.
    pub fn rows(&self) -> &[u64] {
        &self.rows
    }

    /// Display index of a physical row, `None` when it is hidden under a
    /// collapsed ancestor or filtered out.
    pub fn display_index(&self, physical: u64) -> Option<u64> {
        match self.pos.get(physical as usize) {
            Some(&p) if p != NO_ROW => Some(p),
            _ => None,
        }
    }

    /// Parent of a physical row.
    pub fn parent(&self, physical: u64) -> Option<u64> {
        self.index.parent(physical)
    }

    /// Number of ancestors of a physical row.
    pub fn depth(&self, physical: u64) -> u32 {
        self.index.depth(physical)
    }

    /// Children of a physical row, in display order.
    pub fn children(&self, physical: u64) -> &[u64] {
        self.index.children(physical)
    }

    /// Whether a physical row has children.
    pub fn has_children(&self, physical: u64) -> bool {
        self.index.has_children(physical)
    }

    /// Expansion state outside of any filter overlay.
    fn base_expanded(&self, physical: u64) -> bool {
        self.default_depth.expands(self.index.depth(physical))
            ^ self.toggled.contains(&physical)
    }

    /// Whether a physical row is expanded, as currently displayed (filter
    /// overlay included).
    pub fn is_expanded(&self, physical: u64) -> bool {
        match &self.marks {
            None => self.base_expanded(physical),
            Some(m) => {
                (self.base_expanded(physical) || m.is_ancestor(physical))
                    ^ self.filter_toggled.contains(&physical)
            }
        }
    }

    /// Render info for a physical row.
    pub fn row_info(&self, physical: u64) -> TreeRowInfo {
        TreeRowInfo {
            physical,
            depth: self.depth(physical),
            has_children: self.has_children(physical),
            expanded: self.is_expanded(physical),
        }
    }

    /// Drop the display list (tree mode off or unusable for this model).
    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.index = TreeIndex::default();
        self.marks = None;
        self.filter_toggled.clear();
        self.rows.clear();
        self.pos.clear();
    }

    /// Rebuild the structure (parents, sibling order, filter marks) and
    /// the display list. `matches` is the set of physical rows passing the
    /// active filter, `None` when no filter is applied.
    pub(crate) fn rebuild(
        &mut self,
        n: u64,
        parent_of: impl Fn(u64) -> Option<u64>,
        order: &[u64],
        matches: Option<&[u64]>,
    ) {
        self.active = true;
        self.index = TreeIndex::build(n, parent_of, order);
        let marks = matches.map(|m| FilterMarks::new(&self.index, m));
        if marks != self.marks {
            self.filter_toggled.clear();
        }
        self.marks = marks;
        self.reflatten();
    }

    /// Re-run the flattening step only (after an expansion change).
    pub(crate) fn reflatten(&mut self) {
        let rows =
            flatten(&self.index, |r| self.is_expanded(r), self.marks.as_ref());
        let mut pos = vec![NO_ROW; self.index.len() as usize];
        for (i, &r) in rows.iter().enumerate() {
            pos[r as usize] = i as u64;
        }
        self.rows = rows;
        self.pos = pos;
    }

    /// Set a row's expansion. Returns `true` when it changed (the caller
    /// then reflattens). No-op for leaves and unknown rows.
    pub(crate) fn set_expanded(
        &mut self,
        physical: u64,
        expanded: bool,
    ) -> bool {
        // Leaves have nothing to expand: keep them out of the override set.
        if !self.index.has_children(physical)
            || self.is_expanded(physical) == expanded
        {
            return false;
        }
        let set = if self.marks.is_some() {
            &mut self.filter_toggled
        } else {
            &mut self.toggled
        };
        if !set.remove(&physical) {
            set.insert(physical);
        }
        true
    }

    /// Expand every row.
    pub(crate) fn expand_all(&mut self) {
        self.default_depth = ExpandDepth::All;
        self.toggled.clear();
        self.filter_toggled.clear();
    }

    /// Collapse every row, including the ancestors the filter overlay
    /// keeps open.
    pub(crate) fn collapse_all(&mut self) {
        self.default_depth = ExpandDepth::None;
        self.toggled.clear();
        self.filter_toggled.clear();
        if let Some(m) = &self.marks {
            self.filter_toggled = (0..self.index.len())
                .filter(|&r| m.is_ancestor(r))
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parents for a 3-level fixture (physical index → parent):
    ///
    /// ```text
    /// 0 A            5 B
    /// ├─ 1 A1        └─ 6 B1
    /// │  ├─ 2 A1a       └─ 7 B1a
    /// │  └─ 3 A1b
    /// └─ 4 A2
    /// ```
    fn parents() -> Vec<Option<u64>> {
        vec![
            None,
            Some(0),
            Some(1),
            Some(1),
            Some(0),
            None,
            Some(5),
            Some(6),
        ]
    }

    fn index(order: &[u64]) -> TreeIndex {
        let p = parents();
        TreeIndex::build(p.len() as u64, |r| p[r as usize], order)
    }

    fn state(depth: ExpandDepth, matches: Option<&[u64]>) -> TreeState {
        let p = parents();
        let mut t = TreeState {
            enabled: true,
            default_depth: depth,
            ..TreeState::default()
        };
        t.rebuild(p.len() as u64, |r| p[r as usize], &[], matches);
        t
    }

    #[test]
    fn expand_depth_levels() {
        assert!(!ExpandDepth::None.expands(0));
        assert!(ExpandDepth::All.expands(9));
        assert!(ExpandDepth::Levels(1).expands(0));
        assert!(!ExpandDepth::Levels(1).expands(1));
    }

    #[test]
    fn index_depths_children_roots() {
        let ix = index(&[]);
        assert_eq!(ix.roots(), &[0, 5]);
        assert_eq!(ix.children(0), &[1, 4]);
        assert_eq!(ix.children(1), &[2, 3]);
        assert_eq!(ix.depth(3), 2);
        assert_eq!(ix.depth(7), 2);
        assert_eq!(ix.parent(4), Some(0));
        assert!(ix.has_children(6));
        assert!(!ix.has_children(7));
        assert_eq!(ix.children(99), &[] as &[u64]);
    }

    #[test]
    fn invalid_parents_become_roots() {
        // 0 → self, 1 → out of range, 2 → 0.
        let p = [Some(0), Some(42), Some(0)];
        let ix = TreeIndex::build(3, |r| p[r as usize], &[]);
        assert_eq!(ix.roots(), &[0, 1]);
        assert_eq!(ix.children(0), &[2]);
    }

    #[test]
    fn cycles_are_broken() {
        // 0 → 1 → 2 → 0, plus 3 → 2.
        let p = [Some(1), Some(2), Some(0), Some(2)];
        let ix = TreeIndex::build(4, |r| p[r as usize], &[]);
        // Every row reachable from a root exactly once.
        let all = flatten(&ix, |_| true, None);
        let mut sorted = all.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3]);
        assert_eq!(ix.roots().len(), 1);
    }

    #[test]
    fn flatten_depth_first_all_expanded() {
        let ix = index(&[]);
        assert_eq!(flatten(&ix, |_| true, None), vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn flatten_skips_collapsed_subtrees() {
        let ix = index(&[]);
        // Only A and A1 expanded.
        let rows = flatten(&ix, |r| r == 0 || r == 1, None);
        assert_eq!(rows, vec![0, 1, 2, 3, 4, 5]);
        // A collapsed hides A1's children even if A1 is expanded.
        let rows = flatten(&ix, |r| r == 1, None);
        assert_eq!(rows, vec![0, 5]);
    }

    #[test]
    fn sort_applies_within_each_level() {
        // Reverse natural order: siblings are listed reversed, but children
        // still follow their parent.
        let order: Vec<u64> = (0..8).rev().collect();
        let ix = index(&order);
        assert_eq!(ix.roots(), &[5, 0]);
        assert_eq!(flatten(&ix, |_| true, None), vec![5, 6, 7, 0, 4, 1, 3, 2]);
    }

    #[test]
    fn default_collapsed_shows_roots_only() {
        let t = state(ExpandDepth::None, None);
        assert_eq!(t.rows(), &[0, 5]);
        assert_eq!(t.display_index(5), Some(1));
        assert_eq!(t.display_index(1), None);
    }

    #[test]
    fn default_levels_one() {
        let t = state(ExpandDepth::Levels(1), None);
        assert_eq!(t.rows(), &[0, 1, 4, 5, 6]);
    }

    #[test]
    fn set_expanded_and_reflatten() {
        let mut t = state(ExpandDepth::None, None);
        assert!(t.set_expanded(0, true));
        assert!(!t.set_expanded(0, true), "already expanded");
        t.reflatten();
        assert_eq!(t.rows(), &[0, 1, 4, 5]);
        assert!(t.set_expanded(0, false));
        t.reflatten();
        assert_eq!(t.rows(), &[0, 5]);
        assert!(!t.set_expanded(99, true), "unknown row");
    }

    #[test]
    fn expand_all_and_collapse_all() {
        let mut t = state(ExpandDepth::None, None);
        t.expand_all();
        t.reflatten();
        assert_eq!(t.rows().len(), 8);
        t.collapse_all();
        t.reflatten();
        assert_eq!(t.rows(), &[0, 5]);
    }

    #[test]
    fn filter_keeps_ancestors_expanded() {
        // Match A1b only: A and A1 are kept and opened, siblings dropped.
        let t = state(ExpandDepth::None, Some(&[3]));
        assert_eq!(t.rows(), &[0, 1, 3]);
        assert!(t.is_expanded(0));
        assert!(t.is_expanded(1));
    }

    #[test]
    fn filter_keeps_subtree_of_a_matching_parent() {
        // Match A1: its children are kept (shown once A1 is expanded).
        let mut t = state(ExpandDepth::None, Some(&[1]));
        assert_eq!(t.rows(), &[0, 1]);
        assert!(t.set_expanded(1, true));
        t.reflatten();
        assert_eq!(t.rows(), &[0, 1, 2, 3]);
    }

    #[test]
    fn filter_overlay_does_not_touch_user_state() {
        let p = parents();
        let mut t = state(ExpandDepth::None, Some(&[3]));
        // Collapse A while filtering…
        assert!(t.set_expanded(0, false));
        t.reflatten();
        assert_eq!(t.rows(), &[0]);
        // …then clear the filter: A is collapsed as before the filter.
        t.rebuild(p.len() as u64, |r| p[r as usize], &[], None);
        assert_eq!(t.rows(), &[0, 5]);
        assert!(!t.is_expanded(1));
    }

    #[test]
    fn collapse_all_closes_filter_overlay() {
        let mut t = state(ExpandDepth::None, Some(&[3]));
        t.collapse_all();
        t.reflatten();
        assert_eq!(t.rows(), &[0]);
    }

    #[test]
    fn filter_without_matches_shows_nothing() {
        let t = state(ExpandDepth::All, Some(&[]));
        assert!(t.rows().is_empty());
    }

    #[test]
    fn row_info_reports_depth_and_state() {
        let t = state(ExpandDepth::Levels(1), None);
        let info = t.row_info(1);
        assert_eq!(info.depth, 1);
        assert!(info.has_children);
        assert!(!info.expanded);
        assert!(t.row_info(0).expanded);
    }

    #[test]
    fn deactivate_clears_display_list() {
        let mut t = state(ExpandDepth::All, None);
        t.deactivate();
        assert!(!t.is_active());
        assert!(t.rows().is_empty());
        assert_eq!(t.display_index(0), None);
    }
}
