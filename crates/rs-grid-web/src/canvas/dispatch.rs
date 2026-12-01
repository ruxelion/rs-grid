use std::rc::Rc;

use rs_grid_core::{
    commands::{CommandOutput, GridCommand},
    filter::FilterModel,
    selection::CellCoord,
};
use wasm_bindgen::{JsCast, JsValue};

use super::{FlashState, GridCanvas, dom_helpers::document};

/// Commands that may expose new rows — trigger a page fetch in
/// server-side pagination mode (`PageCacheDataSource`).
///
/// Every sort/filter variant must be listed here: skipping one leaves
/// that command's in-memory state updated (and, for sort, silently
/// reflected in `GridState`) without ever re-fetching the server-backed
/// page, which is indistinguishable from the command doing nothing.
fn triggers_fetch(cmd: &GridCommand) -> bool {
    matches!(
        cmd,
        GridCommand::ScrollTo { .. }
            | GridCommand::ScrollBy { .. }
            | GridCommand::Resize { .. }
            | GridCommand::NotifyPageLoaded
            | GridCommand::ToggleSort { .. }
            | GridCommand::SetSort { .. }
            | GridCommand::ClearSort
            | GridCommand::SetColumnFilter { .. }
            | GridCommand::SetColumnValueFilter { .. }
            | GridCommand::ClearColumnValueFilter { .. }
            | GridCommand::SetColumnFilterModel { .. }
            | GridCommand::SetFilterModel(_)
            | GridCommand::ClearAllFilters
    )
}

/// In server-side mode, sort/filter changes invalidate the entire page
/// cache. Must stay in sync with [`triggers_fetch`] for every sort/filter
/// variant — a command that invalidates the cache but doesn't also
/// trigger a fetch would leave the cache empty until the next unrelated
/// fetch.
fn invalidates_cache(cmd: &GridCommand) -> bool {
    matches!(
        cmd,
        GridCommand::ToggleSort { .. }
            | GridCommand::SetSort { .. }
            | GridCommand::ClearSort
            | GridCommand::SetColumnFilter { .. }
            | GridCommand::SetColumnValueFilter { .. }
            | GridCommand::ClearColumnValueFilter { .. }
            | GridCommand::SetColumnFilterModel { .. }
            | GridCommand::SetFilterModel(_)
            | GridCommand::ClearAllFilters
    )
}

/// Commands that change the column filters (`GridModel::filters` and
/// `GridModel::value_filters`), whether they come from the filter row,
/// the header filter popup, the context menu or the public setters.
///
/// Drives [`GridCanvas::set_on_filter_changed`]. The callback only fires
/// when the [`FilterModel`] actually changed (see `dispatch_with_output`).
/// In server-side mode the grid never filters rows itself: the host reads
/// [`GridCanvas::filter_model`] and re-queries its backend. Must list every
/// filter-mutating variant.
fn changes_filters(cmd: &GridCommand) -> bool {
    matches!(
        cmd,
        GridCommand::SetColumnFilter { .. }
            | GridCommand::SetColumnValueFilter { .. }
            | GridCommand::ClearColumnValueFilter { .. }
            | GridCommand::SetColumnFilterModel { .. }
            | GridCommand::SetFilterModel(_)
            | GridCommand::ClearAllFilters
    )
}

/// Commands that change the active sort (`GridState::sort`).
///
/// Drives [`GridCanvas::set_on_sort_changed`]. Must list every sort
/// variant: a missing one would change the sort without telling the
/// host, which matters most in server-side mode where the host owns
/// the ordering.
fn changes_sort(cmd: &GridCommand) -> bool {
    matches!(
        cmd,
        GridCommand::ToggleSort { .. }
            | GridCommand::SetSort { .. }
            | GridCommand::ClearSort
    )
}

impl GridCanvas {
    /// Trigger a brief golden-yellow flash on exactly `cells`.
    ///
    /// No-op for an empty slice. Multiple calls restart the animation
    /// from full intensity, replacing the previous cell set. Callers
    /// should pass the cells actually written by a mutation (e.g.
    /// `CommandOutput::PasteApplied`'s or `CommandOutput::CellsCleared`'s
    /// `cells`), not a selection rectangle, which may extend past cells
    /// that were skipped.
    pub fn flash_cells(&self, cells: &[CellCoord]) {
        self.flash_cells_kind(cells, false);
    }

    /// Trigger a brief red error-flash on exactly `cells` — cells a
    /// `CutSelection` copied but could not clear (locked or failing
    /// validation), so the user sees why the cut didn't remove data
    /// instead of it silently behaving like a copy.
    pub fn flash_cells_error(&self, cells: &[CellCoord]) {
        self.flash_cells_kind(cells, true);
    }

    fn flash_cells_kind(&self, cells: &[CellCoord], is_error: bool) {
        if cells.is_empty() {
            return;
        }
        let now = web_sys::window()
            .expect("no window")
            .performance()
            .expect("no performance")
            .now();
        *self.0.flash.borrow_mut() = Some(FlashState {
            start_ms: now,
            duration_ms: 400.0,
            cells: cells.iter().map(|c| (c.row, c.col)).collect(),
            is_error,
        });
        self.render();
    }

    /// Apply a command, redraw, and return the output.
    pub(super) fn dispatch_with_output(
        &self,
        cmd: GridCommand,
    ) -> CommandOutput {
        // Commands that write cell data — fire the on_change callback
        // so JS callers can react (e.g. mark the document as dirty).
        let is_mutation = matches!(
            cmd,
            GridCommand::PasteAt { .. }
                | GridCommand::CommitEdit { .. }
                | GridCommand::ClearCells
        );
        // Commands that mutate column layout (width, order, pin count) —
        // fire the on_columns_changed callback so JS callers can persist
        // the user's per-grid layout preferences.
        let is_column_change = matches!(
            cmd,
            GridCommand::CommitColumnResize { .. }
                | GridCommand::MoveColumn { .. }
                | GridCommand::AutoFitColumn { .. }
                | GridCommand::AutoFitAllColumns { .. }
                | GridCommand::SetPinnedColumnCount { .. }
        );
        // Commands that mutate the selection rectangle — fire the
        // on_selection_changed callback so JS callers can react to
        // row/range selection (e.g. show a bulk-action toolbar).
        let is_selection_change = matches!(
            cmd,
            GridCommand::SelectCell(_)
                | GridCommand::ExtendSelection(_)
                | GridCommand::ClearSelection
                | GridCommand::MoveSelection { .. }
                | GridCommand::SelectRow(_)
                | GridCommand::ExtendRowSelection(_)
                | GridCommand::SelectCol(_)
                | GridCommand::ExtendColSelection(_)
        );
        // Commands that change the sort — fire on_sort_changed so a host
        // that owns the ordering (server-side mode) can re-query.
        let is_sort_change = changes_sort(&cmd);
        // Commands that change a column filter — fire on_filter_changed so a
        // host that owns the rows (server-side mode) can re-query with the new
        // filters.
        let is_filter_change = changes_filters(&cmd);
        // Commands that mutate `checked_rows` — fire the
        // on_checked_rows_changed callback so JS callers can react to row
        // checkbox toggles (e.g. show a bulk-action toolbar).
        let is_checked_rows_change = matches!(
            cmd,
            GridCommand::ToggleRowChecked(_)
                | GridCommand::ExtendRowChecked(_)
                | GridCommand::ToggleAllFilteredChecked
        );
        // Tree commands — fire on_row_expansion_changed so a host can
        // persist the expansion state or refresh counters.
        let is_tree_change = matches!(
            cmd,
            GridCommand::ToggleRowExpanded(_)
                | GridCommand::SetRowExpanded { .. }
                | GridCommand::ExpandAll
                | GridCommand::CollapseAll
                | GridCommand::SetTreeData(_)
        );
        // Commands that may expose new rows — trigger a page fetch in
        // server-side pagination mode (PageCacheDataSource).
        let triggers_fetch = triggers_fetch(&cmd);
        // Commands that change the active edit session's validation
        // state — fire on_validation_state_changed with the fresh
        // value so a consumer can drive a live, custom validation UI.
        let is_edit_state_change = matches!(
            cmd,
            GridCommand::StartEdit { .. }
                | GridCommand::ValidateEdit { .. }
                | GridCommand::CommitEdit { .. }
                | GridCommand::CancelEdit
        );
        // In server-side mode, sort/filter changes
        // invalidate the entire page cache.
        let invalidates_cache = invalidates_cache(&cmd);
        if invalidates_cache
            && let Some(cache) = self.0.page_cache.borrow().as_ref()
        {
            cache.clear();
        }
        // Snapshot the page before the command: it can change through
        // several routes (footer click, `SetPage`/`SetPageSize`, a filter
        // shrinking the row set, arrow-key navigation past a page edge),
        // so compare before/after instead of classifying commands.
        let is_row_drag_step = matches!(
            cmd,
            GridCommand::PreviewRowMove { .. } | GridCommand::CancelRowMove
        );
        // Commands that reorder or reveal / hide rows: the affected rows
        // slide into place instead of jumping (see `start_row_slide`).
        let rows_before = matches!(
            cmd,
            GridCommand::ToggleRowExpanded(_)
                | GridCommand::SetRowExpanded { .. }
                | GridCommand::ExpandAll
                | GridCommand::CollapseAll
                | GridCommand::MoveRow { .. }
                | GridCommand::PreviewRowMove { .. }
                | GridCommand::CancelRowMove
                | GridCommand::Undo
                | GridCommand::Redo
        )
        .then(|| self.visible_row_snapshot());
        let page_before = self.page_snapshot();
        let order_before = self.0.state.borrow().model.row_order_version();
        // Filter snapshot before the command, compared after it, so that
        // `on_filter_changed` only fires when the filters really changed
        // (a no-op re-application, e.g. a quick-filter blur with the same
        // text, stays silent).
        let filters_before = is_filter_change
            .then(|| self.0.state.borrow().model.filter_model());
        let out = self.0.state.borrow_mut().apply(cmd);
        let filters_changed = filters_before.is_some_and(|before| {
            before != self.0.state.borrow().model.filter_model()
        });
        let page_after = self.page_snapshot();
        if let Some(before) = rows_before {
            self.start_row_slide(before);
        }
        // Live drag steps and cancels do not count as a reorder: only the
        // commit (or a plain move / undo / redo) tells the host to persist.
        let rows_reordered = !is_row_drag_step
            && self.0.state.borrow().model.row_order_version() != order_before;
        if let CommandOutput::SortWarning { row_count, limit } = &out {
            web_sys::console::warn_1(&JsValue::from_str(&format!(
                "rs-grid: sort skipped — {row_count} rows exceeds \
                 the {limit}-row client-side limit. Use a \
                 server-side data source for large datasets."
            )));
        }
        let validation_error = if let CommandOutput::ValidationError {
            row,
            col_key,
            message,
        } = &out
        {
            Some((*row, col_key.clone(), message.clone()))
        } else {
            None
        };
        self.render();
        // Clone the `Rc` out of each `RefCell` before invoking — that
        // releases the borrow, so a callback that re-dispatches a command
        // of the same kind won't re-borrow the cell and panic.
        // A rejected CommitEdit (ValidationError) never wrote to the
        // model, so it must not fire on_change.
        if is_mutation && validation_error.is_none() {
            let cb = self.0.on_change.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if let Some((row, col_key, message)) = &validation_error {
            let cb = self.0.on_validation_error.borrow().clone();
            if let Some(cb) = cb {
                cb(*row, col_key, message);
            }
        }
        if is_edit_state_change {
            let cb = self.0.on_validation_state_changed.borrow().clone();
            if let Some(cb) = cb {
                cb(self.validation_error());
            }
        }
        if is_column_change {
            let cb = self.0.on_columns_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if is_selection_change {
            let cb = self.0.on_selection_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if is_sort_change {
            let cb = self.0.on_sort_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if filters_changed {
            let cb = self.0.on_filter_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if is_checked_rows_change {
            let cb = self.0.on_checked_rows_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if rows_reordered {
            let cb = self.0.on_rows_reordered.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if is_tree_change {
            let cb = self.0.on_row_expansion_changed.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }
        if page_before != page_after {
            let cb = self.0.on_page_change.borrow().clone();
            if let Some(cb) = cb {
                cb(page_after.0, page_after.1);
            }
        }
        if triggers_fetch {
            self.maybe_fetch_pages();
        }
        out
    }

    /// `(current page, page size)` — what `on_page_change` compares
    /// across a command. The page is always `0` while pagination is off.
    fn page_snapshot(&self) -> (u64, u64) {
        let s = self.0.state.borrow();
        (s.model.current_page(), s.model.page_size)
    }

    /// Apply a command then redraw.
    pub fn dispatch(&self, cmd: GridCommand) {
        self.dispatch_with_output(cmd);
    }

    /// Register a callback fired after every command that mutates cell data
    /// (edits, paste). Use it to persist patches or push to a backend.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe — the callback is held by `Rc` and cloned out of its cell
    /// before invocation, so the dispatch path has no live borrow when
    /// user code runs.
    pub fn set_on_change(&self, cb: impl Fn() + 'static) {
        *self.0.on_change.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after every command that mutates column
    /// **layout**: `CommitColumnResize`, `MoveColumn`, `AutoFitColumn`,
    /// `AutoFitAllColumns`, `SetPinnedColumnCount`. Combine with
    /// [`GridCanvas::column_widths`], [`GridCanvas::column_order`] and
    /// [`GridCanvas::pinned_count`] to persist per-user grid layouts.
    ///
    /// # Scope
    ///
    /// Layout = widths, order, pin count. **Sort and filter state are NOT
    /// covered** by this callback — use `set_on_change` (or a custom
    /// solution) if you need to persist them too.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_columns_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_columns_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after every command that mutates the
    /// selection rectangle: `SelectCell`, `ExtendSelection`,
    /// `ClearSelection`, `MoveSelection`, `SelectRow`, `ExtendRowSelection`,
    /// `SelectCol`, `ExtendColSelection`. Use it together with
    /// [`GridCanvas::selected_row_indices`] to drive row-level toolbars.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_selection_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_selection_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after every command that mutates
    /// `checked_rows`: `ToggleRowChecked`, `ExtendRowChecked`,
    /// `ToggleAllFilteredChecked`. Use it together with
    /// [`GridCanvas::checked_row_indices`] to drive row-level
    /// bulk-action toolbars.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_checked_rows_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_checked_rows_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after every tree command:
    /// `ToggleRowExpanded` (chevron click, Enter), `SetRowExpanded`
    /// (Arrow Right / Left), `ExpandAll`, `CollapseAll`, `SetTreeData`.
    /// Read [`GridCanvas::is_row_expanded`] /
    /// [`GridCanvas::visible_row_count`] to get the new state.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_row_expansion_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_row_expansion_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired whenever rows were moved: a row-drag
    /// drop (`MoveRow`), or an `Undo` / `Redo` of one. Read
    /// [`GridCanvas::row_order`] (and, in tree mode,
    /// [`GridCanvas::row_parent`]) to persist the new arrangement.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_rows_reordered(&self, cb: impl Fn() + 'static) {
        *self.0.on_rows_reordered.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after every command that changes the
    /// active sort: `ToggleSort` (header click), `SetSort` and `ClearSort`
    /// (context menu). Read the new state with
    /// [`GridCanvas::sort_state`].
    ///
    /// Meant for hosts that own the ordering — typically a grid built
    /// with [`DataSourceMode::ServerSide`], where the sort indicator
    /// follows the header click but the rows are not reordered locally
    /// — so they can re-query their backend.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    ///
    /// [`DataSourceMode::ServerSide`]: rs_grid_core::model::DataSourceMode::ServerSide
    pub fn set_on_sort_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_sort_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after a command that changes the column
    /// filters — the filter row, the header filter popup, the value-list
    /// filter, [`GridCanvas::set_filter_condition`] /
    /// [`GridCanvas::set_filter`], [`GridCanvas::clear_filters`] and
    /// [`GridCanvas::set_filter_model`].
    ///
    /// The callback fires only when the filters actually changed. Read the
    /// new state with [`GridCanvas::filter_model`]. In server-side mode the
    /// grid does not filter the rows: the host re-queries its backend.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is safe
    /// (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_filter_changed(&self, cb: impl Fn() + 'static) {
        *self.0.on_filter_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Snapshot of the active column filters: per-column conditions and
    /// per-column value sets. Empty when nothing is filtered. Pass it back to
    /// [`GridCanvas::set_filter_model`] to restore the same state.
    pub fn filter_model(&self) -> FilterModel {
        self.0.state.borrow().model.filter_model()
    }

    /// Replace every column filter with `model`, in one step (AG Grid's
    /// `setFilterModel`). Columns absent from `model` lose their filter.
    /// Fires [`GridCanvas::set_on_filter_changed`] when the filters change.
    pub fn set_filter_model(&self, model: FilterModel) {
        self.dispatch(GridCommand::SetFilterModel(model));
    }

    /// Register a callback fired when the current page or the page size
    /// changes. Arguments: `(zero_based_page, rows_per_page)`.
    ///
    /// Fires for every route that moves the page — a footer click,
    /// `SetPage`/`SetPageSize`, arrow-key navigation past a page edge, or
    /// a filter that shrank the row set below the current page.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_page_change(&self, cb: impl Fn(u64, u64) + 'static) {
        *self.0.on_page_change.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired when a per-column validator rejects an
    /// edit. Arguments: `(row, col_key, error_message)`.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_validation_error(
        &self,
        cb: impl Fn(u64, &str, &str) + 'static,
    ) {
        *self.0.on_validation_error.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback fired after `StartEdit`, `ValidateEdit`,
    /// `CommitEdit`, or `CancelEdit` with the fresh
    /// [`GridCanvas::validation_error`] value.
    ///
    /// Unlike [`GridCanvas::set_on_validation_error`] (fired only when a
    /// commit is rejected), this fires on *every* keystroke while editing —
    /// use it to drive a custom validation UI (tooltip, banner, icon) built
    /// with your own framework/CSS, rs-grid does not impose one. Combine
    /// with [`GridCanvas::set_native_validation_tooltip`] to opt out of the
    /// built-in `title`-attribute fallback if it competes with your UI.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    #[allow(clippy::type_complexity)]
    pub fn set_on_validation_state_changed(
        &self,
        cb: impl Fn(Option<(u64, String, String)>) + 'static,
    ) {
        *self.0.on_validation_state_changed.borrow_mut() = Some(Rc::new(cb));
    }

    /// Enable or disable the native `title` attribute on the inline edit
    /// `<input>` (default `true`). The attribute reflects the current
    /// validation error message, giving a zero-config browser tooltip.
    /// Disable it when building a custom validation UI via
    /// [`GridCanvas::set_on_validation_state_changed`] to avoid a competing
    /// native tooltip.
    pub fn set_native_validation_tooltip(&self, enabled: bool) {
        self.0.native_validation_tooltip.set(enabled);
    }

    /// Register a callback fired when a cell button is clicked.
    /// Arguments: `(row, col_key, button_id)`.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching another `GridCommand` from inside this callback is
    /// safe (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_cell_button_click(
        &self,
        cb: impl Fn(u64, &str, &str) + 'static,
    ) {
        *self.0.on_cell_button_click.borrow_mut() = Some(Rc::new(cb));
    }

    /// Register a callback invoked on document `"click"` events that
    /// originate **outside** this grid's canvas element.
    ///
    /// Typical use: dispatch `ClearSelection` to dismiss row highlights
    /// when the user clicks filter chips, action toolbars, or any other
    /// UI adjacent to the grid.
    ///
    /// The listener is registered on `document` and removed
    /// automatically when [`GridCanvas::detach()`] is called (e.g. on
    /// component unmount), so no manual cleanup is needed.
    ///
    /// # Re-entrancy
    ///
    /// Dispatching a `GridCommand` from inside this callback is safe
    /// (see [`GridCanvas::set_on_change`] for the mechanism).
    pub fn set_on_outside_click(&self, cb: impl Fn() + 'static) {
        use wasm_bindgen::prelude::Closure;
        let canvas_node: web_sys::Node = self.0.canvas.clone().unchecked_into();
        let cb = Rc::new(cb);
        let closure = Closure::<dyn Fn(JsValue)>::new(move |ev: JsValue| {
            let target =
                js_sys::Reflect::get(&ev, &JsValue::from_str("target"))
                    .ok()
                    .filter(|v| !v.is_null() && !v.is_undefined());
            let on_canvas = target
                .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                .map(|n| canvas_node.is_same_node(Some(&n)))
                .unwrap_or(false);
            if !on_canvas {
                cb();
            }
        });
        let f: js_sys::Function =
            closure.as_ref().unchecked_ref::<js_sys::Function>().clone();
        let _ = document().add_event_listener_with_callback("click", &f);
        self.0
            .doc_listeners
            .borrow_mut()
            .push(("click".to_string(), f));
        self.0.closures.borrow_mut().push(Box::new(closure));
    }

    /// Serialize the current patch layer as versioned TSV text.
    ///
    /// Format:
    /// ```text
    /// rs-grid-patches/v1
    /// physical_row\tcol_key\tvalue
    /// ...
    /// ```
    ///
    /// The first line is a version header. Tab, newline, and backslash
    /// characters inside keys/values are escaped as `\t`, `\n`, `\\`.
    /// Pass the result to [`import_patches`] to restore the state.
    pub fn export_patches(&self) -> String {
        let state = self.0.state.borrow();
        let mut out = String::from("rs-grid-patches/v1\n");
        for ((row, col), val) in &state.model.patches {
            let ec = col
                .replace('\\', "\\\\")
                .replace('\t', "\\t")
                .replace('\n', "\\n");
            let ev = val
                .replace('\\', "\\\\")
                .replace('\t', "\\t")
                .replace('\n', "\\n");
            out.push_str(&format!("{row}\t{ec}\t{ev}\n"));
        }
        out
    }

    /// Deserialize TSV text produced by [`export_patches`] and apply
    /// it, replacing any existing patches. Triggers a redraw.
    ///
    /// Accepts both the current versioned format (`rs-grid-patches/v1`
    /// header) and legacy data without a header, so previously saved
    /// patches remain loadable after an upgrade.
    pub fn import_patches(&self, data: &str) {
        // Unescape in two passes: first stash literal `\\` as the
        // NUL sentinel so `\\t` is not mistaken for a tab, then
        // restore it at the end.
        let unescape = |s: &str| {
            s.replace("\\\\", "\x00")
                .replace("\\t", "\t")
                .replace("\\n", "\n")
                .replace('\x00', "\\")
        };
        let mut lines = data.lines().peekable();
        // Skip version header if present; accept legacy headerless
        // format for backwards compatibility.
        if lines
            .peek()
            .map(|l| l.starts_with("rs-grid-patches/"))
            .unwrap_or(false)
        {
            lines.next();
        }
        let mut state = self.0.state.borrow_mut();
        state.model.patches.clear();
        for line in lines {
            let mut parts = line.splitn(3, '\t');
            let (Some(r), Some(c), Some(v)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(row) = r.parse::<u64>() else { continue };
            state.model.patches.insert((row, unescape(c)), unescape(v));
        }
        drop(state);
        self.render();
    }
}

#[cfg(test)]
mod tests {
    use rs_grid_core::{commands::GridCommand, sort::SortDir};

    use super::{changes_sort, invalidates_cache, triggers_fetch};

    /// Regression test for the bug where `SetSort` (menu ⋮ → "Sort
    /// Ascending"/"Descending") and `ClearSort` updated `GridState`
    /// in-memory but never re-fetched the server-backed page, unlike
    /// `ToggleSort` (direct header click) which did both.
    #[test]
    fn set_sort_and_clear_sort_trigger_fetch_and_invalidate_cache() {
        let set_sort = GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Asc,
        };
        let clear_sort = GridCommand::ClearSort;
        let toggle_sort = GridCommand::ToggleSort {
            col_key: "name".into(),
        };

        for cmd in [&set_sort, &clear_sort, &toggle_sort] {
            assert!(triggers_fetch(cmd), "{cmd:?} should trigger a fetch");
            assert!(
                invalidates_cache(cmd),
                "{cmd:?} should invalidate the page cache"
            );
        }
    }

    #[test]
    fn only_sort_commands_change_the_sort() {
        let sort_cmds = [
            GridCommand::ToggleSort {
                col_key: "name".into(),
            },
            GridCommand::SetSort {
                col_key: "name".into(),
                dir: SortDir::Desc,
            },
            GridCommand::ClearSort,
        ];
        for cmd in &sort_cmds {
            assert!(changes_sort(cmd), "{cmd:?} should change the sort");
        }
        assert!(!changes_sort(&GridCommand::ClearAllFilters));
        assert!(!changes_sort(&GridCommand::SetShowFilterRow(true)));
    }

    #[test]
    fn only_filter_commands_change_the_filters() {
        use rs_grid_core::filter::FilterCondition;

        use super::changes_filters;

        let filter_cmds = [
            GridCommand::SetColumnFilter {
                col_key: "name".into(),
                condition: FilterCondition::contains("a"),
            },
            GridCommand::SetColumnValueFilter {
                col_key: "name".into(),
                values: Default::default(),
            },
            GridCommand::ClearColumnValueFilter {
                col_key: "name".into(),
            },
            GridCommand::SetColumnFilterModel {
                col_key: "name".into(),
                condition: FilterCondition::default(),
                values: None,
            },
            GridCommand::SetFilterModel(Default::default()),
            GridCommand::ClearAllFilters,
        ];
        for cmd in &filter_cmds {
            assert!(changes_filters(cmd), "{cmd:?} should change the filters");
        }
        assert!(!changes_filters(&GridCommand::ClearSort));
        assert!(!changes_filters(&GridCommand::SetShowFilterRow(true)));
    }

    #[test]
    fn filter_commands_refetch_and_invalidate_in_server_side_mode() {
        use rs_grid_core::filter::FilterCondition;

        use super::{changes_filters, invalidates_cache, triggers_fetch};

        let cmds = [
            GridCommand::SetColumnValueFilter {
                col_key: "name".into(),
                values: Default::default(),
            },
            GridCommand::ClearColumnValueFilter {
                col_key: "name".into(),
            },
            GridCommand::SetColumnFilterModel {
                col_key: "name".into(),
                condition: FilterCondition::contains("a"),
                values: None,
            },
            GridCommand::SetFilterModel(Default::default()),
        ];
        for cmd in &cmds {
            // Every filter mutation must be listed in all three tables, or
            // the host's backend is silently out of step with the grid.
            assert!(changes_filters(cmd), "{cmd:?} must notify the host");
            assert!(triggers_fetch(cmd), "{cmd:?} must trigger a fetch");
            assert!(
                invalidates_cache(cmd),
                "{cmd:?} must invalidate the cache"
            );
        }
    }
}
