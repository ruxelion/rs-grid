# rs-grid-core

Headless grid logic crate. **Zero WASM dependency, zero web dependency.**
It must remain testable with standard native `cargo test`.

## Modules

| Module | Role |
|---|---|
| `model` | `GridModel`: columns + data source |
| `state` | `GridState`: central structure combining model + viewport + selection |
| `viewport` | `ViewportState`: scroll_x, scroll_y, visible dimensions, row virtualisation |
| `selection` | `SelectionState`: anchor/focus, TSV copy, TSV paste |
| `hit_test` | O(log n) hit-testing on cells, row headers, and column headers |
| `commands` | `GridCommand` (enum) + `CommandOutput` — all mutations go through here |
| `datasource` | `DataSource` trait for data abstraction |
| `column` | Column definitions (`ColumnDef`) |
| `row` | Row metadata |
| `scrollbar` | Scrollbar state (geometry, dragging) |
| `validation` | `ValidationRule` (declarative per-column rules) and `InvalidEditMode` (revert vs. block policy) |
| `filter` | `FilterOp`/`FilterCondition` — per-column filter operators and conditions |
| `row_move` | Row drag: `RowDropTarget` (`Before`/`After`/`Inside`) and the managed row order |
| `tree` | Hierarchical rows: `TreeIndex` (parent links → depths + ordered children), `flatten`, `TreeState` (expansion + cached display list) |

## Critical invariants

- **No `wasm-bindgen` here.** If you need WASM, it belongs in `rs-grid-web`.
- Row indices are **`u64`** (not `usize`) to support >4B rows on WASM32.
- `GridState` mutations go **exclusively** through `GridState::apply(GridCommand)`.
- Hit-testing must remain O(log n) — column offsets are precomputed.
- `MoveSelection` (arrow keys, with or without `extend`) and the search
  commands call `GridState::reveal_cell(row, col)` (`state/cmd_scroll.rs`)
  so the focused cell is scrolled into view. Any new command that moves
  the focus should do the same.

## Behaviour flags & cell buttons

- `GridModel.editable: bool` (default `true`) — global edit toggle.
  Per-column `ColumnDef.editable` can opt individual columns out. See
  *Per-cell editability* below for how this combines with per-column and
  per-cell overrides. Set at build time via `GridModelBuilder::editable(bool)`
  (symmetric with `selectable()` and `column_reorderable()`); toggle at
  runtime via `GridCommand::SetEditable(bool)`.
- `GridModel.selectable: bool` (default `true`) — when `false`,
  selection commands are silently ignored. Toggle at runtime via
  `GridCommand::SetEditable(bool)` / `GridCommand::SetSelectable(bool)`.
- `GridModel.column_reorderable: bool` (default `true`) — when `false`,
  header drag-to-reorder is suppressed in `rs-grid-web`. Programmatic
  `GridCommand::MoveColumn` is unaffected. Toggle via
  `GridCommand::SetColumnReorderable(bool)`.
- `ColumnDef::with_cell_buttons(Vec<ButtonDef>)` — declares interactive
  buttons rendered inside each cell of that column. Clicks bubble up
  through `rs-grid-web` as a callback (`on_cell_button_click` in the
  framework wrappers) carrying `(row, col_key, button_id)`.

## Validation (`ValidationRule`, `InvalidEditMode`)

- `ColumnDef.rules: Vec<ValidationRule>` — declarative checks run in order
  (first failure wins) before every `CommitEdit`. Built-ins: `Required`,
  `MinLength`, `MaxLength`, `Range`, `OneOf` (allowed-value list),
  `Custom(CellValidator)` (arbitrary closure). Sugar builders on
  `ColumnDef`: `.required()`, `.with_min_length(n)`, `.with_max_length(n)`,
  `.with_range(min, max)`, `.with_allowed_values(values)`, `.with_rules(vec)`.
  `ColumnDef.validator: Option<CellValidator>` (legacy, pre-dates `rules`)
  is still checked afterwards for backward compatibility —
  `ColumnDef::validate_value(&str)` runs both in order.
- **Validation is enforced inside `GridState::apply(CommitEdit)`**
  (`state/cmd_edit.rs`), not just at the `rs-grid-web` dispatch layer —
  this guarantees the invariant "mutations go exclusively through `apply`"
  actually blocks invalid data, for every consumer (native tests, any
  future renderer, framework wrappers).
- `GridModel.invalid_edit_mode: InvalidEditMode` (default `Revert`) — set at
  build time via `GridModelBuilder::invalid_edit_mode(...)`, toggled at
  runtime via `GridCommand::SetInvalidEditMode`. On a failing `CommitEdit`:
  `Revert` drops the edit session and reverts the cell (today's behaviour);
  `Block` keeps `GridState.edit` active with `EditCell.validation_error`
  set, so the caller can keep the editor open. Both return
  `CommandOutput::ValidationError { row, col_key, message }`.
- `GridCommand::ValidateEdit { value }` re-checks the in-progress edit's
  pending value **without committing**, updating
  `EditCell.validation_error` for live (per-keystroke) feedback. No-op
  without an active edit; produces no undo entry.
- `GridCommand::PasteAt` (`state/cmd_clipboard.rs`) also calls
  `ColumnDef::validate_value` per target cell and silently skips writing
  ones that fail (`continue`, not `break` — one invalid cell in a tiled
  paste doesn't imply its neighbours are invalid too), leaving the rest
  of the paste to apply normally — same silent-skip precedent as the
  `is_cell_editable` check in the same loop. `PasteAt` returns
  `CommandOutput::PasteApplied { cells }` — the coordinates actually
  written, a subset of the target rectangle. `rs-grid-web` uses this
  (not the selection, which still covers the full target area) to scope
  the paste-flash animation to cells that were genuinely written, so a
  skipped cell doesn't get a misleading "success" flash.
- `GridCommand::CutSelection` clears cells by writing an empty string —
  still a write, so it validates `validate_value("")` per cell exactly
  like `PasteAt` validates its pasted value, and skips (`continue`) any
  cell a rule like `.required()` would reject empty. The copy side
  (`to_tsv`, placed on the clipboard) is unaffected — it always copies
  the full original values regardless of what the clear side skips.
- `GridCommand::ClearCells` (Delete/Backspace) shares `CutSelection`'s
  clearing logic via a private `clear_cell_range` helper
  (`state/cmd_clipboard.rs`) — same `is_cell_editable` +
  `validate_value("")` skip, same full-column-selection guard (a header
  click carries positional intent, not "clear this entire column of
  potentially billions of rows"). It never touches the clipboard, unlike
  `CutSelection`. Returns `CommandOutput::CellsCleared { cells }` — the
  coordinates actually cleared, a subset of the selection — when at
  least one cell was written; `rs-grid-web` passes this to
  `flash_cells` (same success-flash mechanism as `PasteApplied`) so a
  skipped cell doesn't get a misleading "success" flash.
- Validation is also evaluated **at rest**, not just during an edit
  session: `rs-grid-scene`'s `emit_cell` calls `validate_value` against
  every rendered cell's current value and draws a themed border
  (`Theme::invalid_cell_border`) when it fails — so a cell that was
  already invalid when loaded from the data source is flagged without
  requiring the user to click into it first. See
  `rs-grid-scene/AGENTS.md`.

## Row predicates (`RowPredicate<T>`)

`EditablePredicate`, `CellDecorator`, and `CellButtonsVisible` (below) are
type aliases over one generic `RowPredicate<T>` (`column.rs`) — an
`Rc<dyn Fn(u64, &GridModel) -> T>` wrapper with `new`/`evaluate`, a manual
`Clone` (no `T: Clone` bound — `Rc::clone` never touches `T`) and a manual
`Debug` (`dyn Fn` has no `Debug` impl for any `T`, so `#[derive(Debug)]`
isn't just unnecessarily bounded here, it's impossible). `EditablePredicate =
RowPredicate<bool>`, `CellDecorator = RowPredicate<Option<CellDecoration>>`,
`CellButtonsVisible = RowPredicate<bool>` — **this is why
`EditablePredicate` and `CellButtonsVisible` are the literal same
monomorphized type** and print identical `Debug` output
(`"RowPredicate(..)"`). **Do not add a 4th hand-rolled copy of this
`Rc<dyn Fn(u64, &GridModel) -> T>` wrapper for a future per-row callback** —
alias it onto `RowPredicate<T>` instead, the way the three below do. Each
alias below still owns its own resolver method on `ColumnDef`
(`is_cell_editable`/`cell_decoration`/`are_cell_buttons_visible`) — those stay
bespoke, since their gating logic differs (`is_cell_editable` alone has a
2-layer static gate before the predicate is even consulted).

## Per-cell editability (`EditablePredicate`)

- `ColumnDef.editable: bool` locks an entire column statically. For
  per-cell (row+col) locking — AG Grid's `colDef.editable` callback
  equivalent — attach a dynamic predicate via
  `ColumnDef::editable_when(f: impl Fn(u64, &GridModel) -> bool)`, stored
  as `ColumnDef.editable_predicate: Option<EditablePredicate>`. The
  closure receives the row index and the full `GridModel`, so it can
  implement cross-column logic, not just this column's own value.
- `ColumnDef::is_cell_editable(row, model) -> bool` is the single source
  of truth, combining all three layers in order (each short-circuits the
  next, mirroring the `rules` → `validator` layering above):
  `GridModel.editable` (grid-wide) → `ColumnDef.editable` (static
  per-column) → `editable_predicate` (dynamic per-cell, not even called
  if either static layer is `false`).
- Consumed by every mutation/render path that needs to know whether a
  cell can be edited: `GridState::apply(StartEdit)` and `CommitEdit`
  (`state/cmd_edit.rs` — `CommitEdit` re-checks it, since the predicate's
  result can change between `StartEdit` and `CommitEdit`),
  `PasteAt`/`CutSelection` (`state/cmd_clipboard.rs` — locked cells are
  silently skipped, `continue`, not `break`, since a locked cell says
  nothing about its neighbours), and `rs-grid-scene`'s `emit_cell`
  (themed locked-cell overlay — see `rs-grid-scene/AGENTS.md`). Locked
  cells do not change the hover cursor in `rs-grid-web`.

## Per-cell decoration (`CellDecorator`)

- Persistent, at-rest visual annotation (border color / background tint
  / reserved message) for a single cell — purely cosmetic, never affects
  whether a value can be written (contrast with `rules`/`validator`).
  Same `RowPredicate<T>` alias family as `EditablePredicate` (see above,
  different `T`): attach via
  `ColumnDef::decorated_when(f: impl Fn(u64, &GridModel) -> Option<CellDecoration>)`,
  stored as `ColumnDef.decorator: Option<CellDecorator>`. The closure
  receives the row index and the full `GridModel`, so it can implement
  cross-column logic (e.g. flag a cell when a paired column is
  inconsistent).
- `ColumnDef::cell_decoration(row, model) -> Option<CellDecoration>` is
  the resolver. Unlike `is_cell_editable`, there is no static
  short-circuit layer — a decoration is purely cosmetic and not gated by
  `editable`/`model.editable`.
- `CellDecoration` is `#[non_exhaustive]`; build one from
  `CellDecoration::default()` chained with `.with_border_color(...)`,
  `.with_background_tint(...)`, `.with_message(...)`. `border_color`/
  `background_tint` are consumer-supplied `[u8; 4]` RGBA (same convention
  as `FormattedCell::color`), not read from the theme. `message` is
  reserved for a future native hover tooltip — not rendered anywhere yet.
- Consumed only by `rs-grid-scene`'s `emit_cell` (themed border width,
  consumer-supplied colors — see `rs-grid-scene/AGENTS.md`). No other
  crate needs to call it — there is no hit-test/cursor semantics for
  decoration.

## Cell button visibility (`CellButtonsVisible`)

- `ColumnDef.cell_buttons` is column-level by default — the same buttons
  draw on every row (an empty `Vec` already means "no buttons"). For
  per-row visibility (e.g. hide an "Open" button on rows with no known
  URL), attach a dynamic predicate via
  `ColumnDef::cell_buttons_visible_when(f: impl Fn(u64, &GridModel) -> bool)`,
  stored as `ColumnDef.cell_buttons_visible: Option<CellButtonsVisible>`.
  Same `RowPredicate<T>` alias family as `EditablePredicate`/`CellDecorator`
  (see above) — in fact the exact same concrete type as `EditablePredicate`
  (`RowPredicate<bool>`, `CellDecorator` differs only by its `T`) — the
  closure receives the row index and the full `GridModel`, so it can
  implement cross-column logic.
- `ColumnDef::are_cell_buttons_visible(row, model) -> bool` is the
  resolver. Like `cell_decoration`, there is no static gate layer — an
  empty `cell_buttons` vec already serves that role, so this is `true`
  whenever no predicate is set (today's behaviour unchanged).
- Consumed only by `rs-grid-scene`'s `emit_cell_buttons`, which now takes
  `model: &GridModel` — when the resolver is `false`, nothing is drawn
  and no `ButtonZone` hit-test entry is registered for that row (see
  `rs-grid-scene/AGENTS.md`).

## Cell formats (`CellFormat`)

`ColumnDef.format` selects how a cell is drawn. The enum is
`#[non_exhaustive]`; the scene layer interprets each variant. Besides
`Number`/`Percent`/`Currency`/`Boolean`/`Custom`/`Image`/`Styled`/`ImageText`,
there is:

- `ProgressBar { min, max, show_label, class_of }` — a value-driven progress
  bar. The raw value is parsed as `f64` and mapped to `[0, 1]` via
  `(value - min) / (max - min)`. `class_of: Option<Rc<dyn Fn(&str) -> String>>`
  maps the value to a class string (e.g. `"progress progress-success"`),
  resolved by the registered `ClassResolver` to pick the fill colour per value;
  `None` uses `Theme::progress_fill`. Stays daisyUI-agnostic — class strings are
  opaque here.

## Row-number gutter width (`row_number_width` / `row_number_width_auto`)

`GridModel::compute_row_number_width(row_count)` sizes the gutter from the
digit count of `row_count` (~9px/digit + 24px padding, 40px floor) — unlike
AG Grid's row-number column, which is a fixed 60px regardless of scale (see
`docs/row-count-limits.md`: rs-grid's supported range spans ~1 to ~15
digits, not a handful, so a fixed width doesn't translate here).

- `GridModel.row_number_width_auto: bool` (default `true`) tracks whether
  `row_number_width` should keep following the data source's row count.
  Set from `data.row_count()` at construction (`with_data_source`).
- `GridCommand::SetTotalRowCount(n)` recomputes `row_number_width` from
  `n` when `row_number_width_auto` is `true` — its intended use is
  `PageCacheDataSource` learning its real total from the first server
  response, when the model was built from a placeholder count (`0` per
  the server-pagination how-to). It cannot update the data source's own
  count generically (`GridState` only holds a `Box<dyn DataSource>`) —
  that's still `PageCacheDataSource::set_total_rows`, dispatched
  alongside this command, not instead of it (`rs-grid-web`'s
  `FetchConfig` fetcher does both, see `rs-grid-web/AGENTS.md`).
- `GridCommand::SetRowNumberWidth(w)` sets `row_number_width_auto =
  false` — an explicit manual width is a deliberate override that a
  later `SetTotalRowCount` must not clobber. There is no command to
  re-enable auto mode once disabled (not needed yet — YAGNI).

## Per-column filtering (`FilterOp`, `FilterCondition`)

`model.filters: HashMap<String, FilterCondition>` maps a column key to an
active filter condition — an operator (`FilterOp`) plus a comparison
`value: String`. `FilterOp` covers text operators (`Contains`,
`NotContains`, `StartsWith`, `EndsWith`, case-insensitive),
`Blank`/`NotBlank` (ignore `value`, check `cell.trim().is_empty()`), and
four always-numeric operators (`GreaterThan`, `GreaterThanOrEqual`,
`LessThan`, `LessThanOrEqual`) that parse both sides as `f64` — a
non-numeric cell never matches, it never panics (same precedent as
`CellFormat::ProgressBar`'s value parsing). `Equals`/`NotEquals` branch on
`CellFormat::is_numeric_like()` (true for `Number`/`Percent`/`Currency`/
`ProgressBar`): numeric compare for numeric-like columns, case-insensitive
string equality otherwise.

`GridCommand::SetColumnFilter { col_key, condition }` sets/clears a
column's filter (`condition.is_empty()` — an operator that needs a value
with none — clears it); `GridCommand::ClearAllFilters` clears every
column (both this and `value_filters` below). `GridModel::apply_filter()`
rebuilds `filtered_indices` by AND-combining every active condition
across columns — it resolves each filtered column's `is_numeric_like()`
**once per call, not once per row**, hoisted out of the per-row loop (an
easy way to accidentally regress from O(n_rows·n_filters) to
O(n_rows·n_filters·n_columns)).

### Value-set filter (`value_filters`, `unique_values`)

`model.value_filters: HashMap<String, HashSet<String>>` is a second,
independent filter dimension — AG-Grid's "Set Filter" checklist. A
present entry restricts that column to exactly those cell values; an
absent entry means no restriction. An empty set is a valid, deliberately
restrictive state ("matches no rows"), distinct from an absent entry —
this is why `apply_filter()` can't use `filtered_indices.is_empty()` as
a "no filter" sentinel (see `is_filter_applied()` below).
`GridCommand::SetColumnValueFilter { col_key, values }` /
`ClearColumnValueFilter { col_key }` set/clear one column's entry;
`apply_filter()` AND-combines `value_filters` with `filters` and across
columns, in the same per-row pass (not a second O(n) scan).

### Filter snapshot and atomic filter commands (`FilterModel`)

`filter::FilterModel { conditions: BTreeMap<String, FilterCondition>,
value_filters: BTreeMap<String, BTreeSet<String>> }` is a value snapshot of
both dimensions, ordered by column key (deterministic iteration, cheap
`PartialEq`). `GridModel::filter_model()` builds it (empty conditions are
skipped).

- `GridCommand::SetColumnFilterModel { col_key, condition, values }` applies
  one column's condition and value set in one step (one `apply_filter()`).
  `values: None` removes the value-set restriction. Used by the header popup
  and the context menu so a UI action is a single state change.
- `GridCommand::SetFilterModel(FilterModel)` replaces every filter at once;
  columns absent from the model lose their filter (AG Grid's
  `setFilterModel`). Empty conditions in the model are ignored.

Both are non-undoable, like the other filter commands. Every filter handler
ends in the private `GridState::reset_after_filter_change()` (selection,
checkbox shift-click anchors, vertical scroll), so the reset is not repeated
per command.

`GridModel::unique_values(col_key, cap) -> UniqueValues` (`filter.rs`)
computes the distinct values for a column, scanning up to
`MAX_CLIENT_SORT_ROWS` rows — backs the checklist's own value list.
`UniqueValues::Values(Vec<String>)` (sorted, via `BTreeSet`) or
`UniqueValues::TooMany { cap }` once the running distinct count exceeds
`cap`, returned immediately rather than continuing the scan — bounds
memory to `cap + 1` entries regardless of row count, so a fully-unique
column (e.g. an email column) returns fast instead of scanning to
completion.

### Floating filter row (`show_filter_row`, `filter_row_height`)

`GridModel.show_filter_row: bool` (opt-in, default `false`, same
precedent as `show_checkbox_column`) and `filter_row_height: f64`
(default `36.0`) add a second sticky row directly under the column
headers — AG-Grid's floating filter row. `effective_filter_row_height()`
mirrors `effective_header_height()`: `filter_row_height` when shown, `0.0`
otherwise. `GridModel::data_top() -> f64` is
`effective_header_height() + effective_filter_row_height()` — the single
accessor for "where does the data/gutter/scrollbar band start,"
factored out because inserting this row means auditing every existing
`effective_header_height()` call site individually:

- **Extended to `data_top()`** (they measure "where does data start,"
  which the new row pushes down): `row_top()`, `total_height()`,
  `hit_test()`, `hit_test_row_header()`, `hit_test_checkbox_row()`,
  `logical_row_at_vy()` (`hit_test.rs`), and `cmd_search.rs`'s
  scroll-into-view positioning.
- **Left unchanged** (they measure the header's own band, which does
  not grow): `hit_test_col_header()`, `hit_test_checkbox_header()`.

`GridState::hit_test_filter_row_cell(vx, vy) -> Option<usize>`
(`hit_test.rs`) resolves a column index when the pointer is over the
filter row's own vertical band `[effective_header_height(),
effective_header_height() + effective_filter_row_height())` — same
column resolution (pinned/scroll/checkbox-column math) as
`hit_test_col_header`, `None` immediately when the row is hidden
(`effective_filter_row_height() <= 0.0`).

Two `Meta` (non-undoable) commands drive it, mirroring
`SetHeaderHeight`/`SetShowCheckboxColumn` exactly:
`GridCommand::SetFilterRowHeight(f64)` (ignored if `<= 0.0`) and
`GridCommand::SetShowFilterRow(bool)`.

This row is **additive to, not a replacement for**, the header funnel
icon + popup below — AND-combined, confirmed via `AskUserQuestion` when
this was designed. The row itself dispatches the same
`GridCommand::SetColumnFilter` with `FilterOp::Contains` (a fast
"contains" path); the popup remains for advanced (operator/checklist)
filtering. `rs-grid-web` renders the row (canvas-drawn when closed) and
opens a transient DOM `<input>` overlay on click — see
`rs-grid-web/AGENTS.md`'s "Floating filter row" section.

### `is_filter_applied()` — the empty-`Vec` ambiguity

`filtered_indices` being empty is ambiguous on its own: it means either
"no filter is active" (show every row) or "a filter is active and
genuinely matches zero rows" (show none) — both produce the identical
empty `Vec`. `GridModel::is_filter_applied()` disambiguates: `true` only
on the `apply_filter()` branch that actually performs a full row scan
and assigns a definitive (possibly empty) result; `false` when no filter
is active, filtering is delegated to the server, or the row count
exceeds the client-side cap and filtering was skipped as a safety
measure. **Every reader of `filtered_indices` must check this accessor
first** — `logical_to_physical()`, `display_row_count()`,
`checkbox_header_state()` (`state.rs`), and `ToggleAllFilteredChecked`'s
scope computation (`state/cmd_row_check.rs`) all do. A direct
`filtered_indices.clear()` that bypasses `apply_filter()` (as
`ClearAllFilters`'s handler used to do) leaves the private
`filter_computed` flag stale — go through `apply_filter()` instead of
duplicating its clearing logic.

`rs-grid-web` builds a header filter icon + popup (canvas-drawn icon,
DOM popup for the operator/value form plus the value checklist) on top
of this — see `rs-grid-web/AGENTS.md`'s "Header filter icon + popup"
section.

## Footer & pagination (`show_footer`, `pagination_enabled`)

`GridModel.show_footer` (opt-in, default `false`) reserves a bar at the
bottom of the canvas; `GridModel.pagination_enabled` (opt-in) splits the
rows into pages. Both are `Meta`, non-undoable commands (`SetShowFooter`,
`SetFooterHeight`, `SetFooterLabels`, `SetPaginationEnabled`, `SetPage`,
`SetPageSize`, `SetPageSizeOptions`), also settable on `GridModelBuilder`.

- **The footer lives outside the scrollable body.** `ViewportState.height`
  stays "body height" (= `canvas_height` − `effective_footer_height()`), so
  scrollbars, `visible_rows`, `clamp_scroll` and `reveal_cell` need no
  footer logic. `Resize` stores `canvas_height`; `sync_viewport_height()`
  (`state.rs`) re-derives `height` whenever the canvas size, `show_footer` or
  `footer_height` changes. Anything that writes `viewport.height` directly
  (tests only) must also set `canvas_height`.
- **The footer band is never a row hit target.** Rows keep laying out past
  the body's bottom edge (the footer just covers them), so
  `GridState::hit_test`, `hit_test_row_header` and `hit_test_checkbox_row`
  return `None` for `vy >= viewport.height` while the footer is shown —
  otherwise a double-click on the footer opens the editor of the row hidden
  beneath it. The free functions in `hit_test.rs` take no viewport and are
  unguarded: go through the `GridState` wrappers.
- **Pagination is a window over global rows.** Row indices (data,
  selection, sort, edits, the row-number gutter) stay global `u64`;
  `GridModel::page_window() -> (start, end)` is the slice that is laid out.
  `row_top`, `total_height`, `hit_test::logical_row_at_vy` and the scene's
  `visible_rows` call are relative to `page_start()`. With pagination off the
  window is `[0, display_row_count())`, so nothing changes.
  `current_page()` clamps the stored `page`; `apply_filter()` and
  `SetTotalRowCount` call `clamp_page()` so a shrinking row set never leaves
  an empty page.
- `reveal_cell` (arrow keys, search) switches to the page that holds the
  target row first, then scrolls within it.
- `GridState::selected_row_count()` backs the footer's "selected" count: the
  checked rows when the checkbox column is shown, otherwise the height of the
  selection range. `checked_row_count()` is the filter-scoped checked count
  that `checkbox_header_state()` now shares.
- `pagination.rs` holds the pure helpers: `page_count`, `page_items`
  (`1 … 4 5 6 … 50` strip), `group_thousands`, and `FooterLabels` (templates
  the host fills with localized text — the scene crate has no locale access).
- `PageCacheDataSource`'s own `page_size` is a server-fetch detail and is
  unrelated to the UI page size.

## Tree data (`tree`, `GridModel::tree`)

Hierarchical rows (AG Grid "tree data"). Rows link to a parent through
`DataSource::parent(row) -> Option<u64>` (physical index, default `None`;
`VecDataSource` reads `RowRecord::parent`). Opt-in via
`GridModelBuilder::tree_data(true)` / `GridCommand::SetTreeData`.

- **One more display layer.** `GridModel::tree: TreeState` caches the
  visible rows (display → physical) and their inverse. When
  `tree.is_active()`, `logical_to_physical()` and `display_row_count()` read
  it *before* `filtered_indices`/`sort_order`, so row indices everywhere else
  (selection, edits, hit-testing, `row_top = index × row_height`) are
  unchanged display indices. Active only for `ClientSide` models with
  `row_count <= MAX_CLIENT_SORT_ROWS`; otherwise `rebuild_tree()` deactivates
  it and the grid stays flat.
- **Rebuild path.** `GridModel::apply_filter()` = `recompute_filter()` +
  `rebuild_tree()` + `clamp_page()`. Every sort handler now calls
  `apply_filter()` **unconditionally** (it used to skip it without filters)
  so the per-level order follows the sort. `rebuild_tree()` is O(n): it
  resolves parents into a CSR child index filled in `sort_order` (siblings
  inherit the sort — no comparator of its own), then flattens. Expansion
  commands only re-run `TreeState::reflatten()` (no parent resolution).
- **Invalid links** (out of range, self, cycles) are repaired, never
  rejected: the offending row becomes a root (`TreeIndex::build`).
- **Expansion state** = `default_depth: ExpandDepth` XOR a `toggled` set, so
  `ExpandAll`/`CollapseAll` are O(1). Default is `ExpandDepth::None`
  (collapsed). Leaves are never put in the set.
- **Filter.** `FilterMarks` marks matches and their ancestors. A row is kept
  when it matches, has a matching descendant, or has a matching ancestor.
  Ancestors of matches are shown expanded through an overlay
  (`(base || ancestor) XOR filter_toggled`) — the user's own state is left
  untouched and returns when the filter is cleared; `filter_toggled` is
  dropped whenever the match set changes.
- **Scope of checkboxes.** `GridModel::display_scope()` (tree rows, else
  filtered rows, else `None` = all) backs `checkbox_header_state`,
  `checked_row_count` and `ToggleAllFilteredChecked` — collapsed children
  are not in scope.
- **Commands** (`state/cmd_tree.rs`, not undoable): `SetTreeData(bool)`,
  `ToggleRowExpanded(u64)`, `SetRowExpanded { row, expanded }`,
  `ExpandAll`, `CollapseAll`. Rows are **physical** indices. Expansion
  changes remap the selection (physical before → display after, nearest
  visible ancestor when hidden; a full-column selection keeps spanning all
  rows), the edit session (dropped if its row is hidden), and reset the
  hover / checkbox shift-click anchor, then re-clamp page and scroll.
- **Keyboard** is resolved here, not in the web layer:
  `GridState::tree_key_command(TreeKey)` returns the command for Arrow
  Right (expand), Arrow Left (collapse, else `MoveSelection` to the parent —
  which reveals it) and Enter (toggle), or `None` when the key should keep
  its usual meaning (not a single cell in the tree column, leaf, …).
- **Render info**: `GridModel::tree_column_index()` (key lookup, O(columns),
  falling back to column 0) and `tree_row_info(display_row) -> TreeRowInfo {
  physical, depth, has_children, expanded }` (O(1)). Hit-testing is not
  touched: the chevron's click target is a scene-side `TreeToggleZone`.

## Row drag (`row_move`, `GridCommand::MoveRow`)

"Managed" row dragging (AG Grid `rowDragManaged`): the grid owns the
arrangement, the data source is never mutated, so any source works.

- **Handle**: `ColumnDef::row_drag` (`with_row_drag()`); rendering and the
  `RowDragZone` hit target live in `rs-grid-scene`.
- **State** (private on `GridModel`): `manual_order: Vec<u64>` (permutation
  of physical rows, empty until the first move), `parent_overrides:
  HashMap<u64, Option<u64>>` (tree mode reparenting; `effective_parent()`
  = override else `DataSource::parent`), `row_order_version` (bumped on
  every change — the web layer's `on_rows_reordered` compares it).
- **Display layering**: `base_order()` = `sort_order` if sorted, else
  `manual_order`, else natural. `logical_to_physical`, `recompute_filter`
  and `rebuild_tree` (sibling order + overridden parents) all read it, and
  `apply_sort` starts from the manual order so the stable numeric sort
  keeps it for ties. Clearing a sort/filter shows the manual order again.
- **Disabled** (`can_move_rows()`): active sort (`sort_order` non-empty),
  any filter, `ServerSide`, or `row_count > MAX_CLIENT_SORT_ROWS`.
- **Targets** (physical rows): `Before(t)`/`After(t)` = sibling of `t`
  (same parent in tree mode), `Inside(t)` = first child of `t` (tree only;
  `t` is expanded). `resolve_row_move` rejects unknown rows, self,
  dropping into the row's own subtree, `Inside` without a tree, and no-op
  moves; it yields `ResolvedMove { index, parent_override }` (insert index
  with the row removed). `apply_row_move` applies one and returns the
  inverse — the undo entry `UndoEntry::MoveRow` is exactly that, so undo /
  redo are the same code path.
- **Pointer → target**: `GridState::row_drop_target(row, vy)` — flat: upper
  / lower half of the row under the pointer; tree: upper quarter `Before`,
  lower quarter `After` (or `Inside` for an expanded parent), middle
  `Inside`; above the first / below the last row clamp to it. `None` when
  the drop would be rejected, so the preview never shows a dead target.
- **Live drag**: `PreviewRowMove` applies each step immediately (rows and
  gutter numbers follow the pointer, no undo entry, `row_drag_origin`
  remembers the first inverse); `CommitRowMove` records ONE undo entry and
  bumps `row_order_version` (nothing if the row is back home);
  `CancelRowMove` restores. The web layer does not use them (its preview is
  indicator-only and it sends a single `MoveRow` on release); they remain for
  hosts that want rows to move live.
- `GridState::row_drop_forbidden(row, vy)` — the pointer is over one of the
  row's own descendants (a drop that `row_drop_target` rejects silently);
  the host uses it for a "not allowed" cue.
- Moves reuse the tree commands' selection tracking (`track_rows` /
  `restore_rows` in `cmd_tree.rs`, now based on
  `GridModel::display_index_of`), so the selection follows its rows.
- Known limitation: cell-edit undo entries still store *display* rows, so
  undoing an edit made before a later row move (or sort) targets whatever
  row is now at that index — pre-existing behavior, not specific to moves.

## Useful commands

```sh
cargo test -p rs-grid-core
cargo clippy -p rs-grid-core -- -D warnings
```
