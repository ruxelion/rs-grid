//! Moving rows by drag and drop ("managed row dragging").
//!
//! The grid keeps its own arrangement of the rows: a permutation of the
//! physical rows ([`GridModel::manual_order`](crate::model::GridModel::manual_order))
//! and, in tree mode, parent links that override
//! [`DataSource::parent`](crate::datasource::DataSource::parent). Neither the
//! data source nor its indices change, so any source works (`Vec`, `Fn`, …);
//! the host persists the result through the web layer's
//! `on_rows_reordered` callback.
//!
//! Moves are disabled while a sort or a filter is active (the displayed order
//! is then not the rows' own order), for server-side models, and above the
//! client-side row limit — see
//! [`GridModel::can_move_rows`](crate::model::GridModel::can_move_rows).

/// Where a dragged row lands, relative to a target row. Rows are physical
/// (data source) indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RowDropTarget {
    /// Just above the target row. In tree mode the row becomes the
    /// target's previous sibling (same parent).
    Before(u64),
    /// Just below the target row. In tree mode the row becomes the
    /// target's next sibling (same parent).
    After(u64),
    /// Tree mode only: the row becomes the target's first child, and the
    /// target is expanded.
    Inside(u64),
}

impl RowDropTarget {
    /// The physical row the drop is relative to.
    pub fn target(self) -> u64 {
        match self {
            Self::Before(t) | Self::After(t) | Self::Inside(t) => t,
        }
    }
}

/// A resolved move: insert position in the manual order (counted with the
/// moved row removed) and the parent override to store (`None` = follow
/// the data source).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedMove {
    pub(crate) index: usize,
    pub(crate) parent_override: Option<Option<u64>>,
}
