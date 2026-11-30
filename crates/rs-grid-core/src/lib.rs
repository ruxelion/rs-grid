//! Headless grid logic: data model, viewport, selection,
//! hit-testing, and command processing.
//!
//! **No WASM dependency.** This crate is at the bottom of the
//! dependency chain (`leptos → web → render-canvas → scene →
//! core`) and must remain testable with native `cargo test`.
//!
//! Key types: [`GridState`](state::GridState),
//! [`GridCommand`](commands::GridCommand),
//! [`GridModel`](model::GridModel),
//! [`ColumnDef`](column::ColumnDef),
//! [`DataSource`](datasource::DataSource).

/// Column definitions, offsets, and cell formatting.
pub mod column;
/// Command enum and output type for all grid mutations.
pub mod commands;
/// Trait abstraction for row data backends.
pub mod datasource;
/// Inline cell edit state snapshot.
pub mod edit;
/// Per-column filter conditions: `FilterOp`, `FilterCondition`.
pub mod filter;
/// Cell formatting: `CellFormat`, `CellAlign`, `FormattedCell`,
/// and `format_cell`.
pub mod format;
/// O(log n) hit-testing on cells, headers, and gutters.
pub mod hit_test;
/// O(1) least-recently-used order tracking (fixed node pool, free-list
/// recycled), used by [`page_cache`] for cache eviction.
pub mod lru_ring;
/// Grid data model: columns, datasource, and sizing.
pub mod model;
/// Page-based cache for lazy/virtual data sources.
pub mod page_cache;
/// Footer bar and UI pagination helpers (page strip, label templates).
pub mod pagination;
/// Row record storage and metadata.
pub mod row;
/// Tri-state (checked/unchecked/indeterminate) for the row-selection
/// checkbox column.
pub mod row_check;
/// Moving rows by drag and drop: drop targets and the managed row order.
pub mod row_move;
/// Scrollbar geometry and drag state.
pub mod scrollbar;
/// Active search state and local text search logic.
pub mod search;
/// Selection state: anchor, focus, and clipboard helpers.
pub mod selection;
/// Sort direction and per-column sort state.
pub mod sort;
/// Central mutable grid state combining model, viewport,
/// and selection.
pub mod state;
/// Hierarchical rows: parent links flattened into the display order.
pub mod tree;
/// Undo/redo history stack for reversible grid mutations.
pub(crate) mod undo;
/// Declarative per-column validation rules and the
/// invalid-edit-value handling policy.
pub mod validation;
/// Viewport scroll position and visible-range computation.
pub mod viewport;
