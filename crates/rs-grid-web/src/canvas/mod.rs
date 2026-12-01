mod animation;
mod clipboard;
mod context_menu;
pub mod context_menu_config;
mod dispatch;
mod dom_helpers;
mod edit;
mod events;
pub mod fetcher;
mod filter_popup;
mod footer;
mod hittest;
mod keyboard;
mod quick_filter;
mod row_drag;
mod scroll;
mod search;
mod tooltip;

use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
};

use dom_helpers::document;
use fetcher::FetchConfig;
use rs_grid_core::{
    commands::GridCommand, filter::FilterCondition,
    page_cache::PageCacheDataSource, sort::SortDir, state::GridState,
};
use rs_grid_render_canvas::renderer::CanvasRenderer;
use rs_grid_scene::{
    Theme, builder::SceneBuilder, class_map::ClassResolver, frame::SceneFrame,
};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{
    HtmlCanvasElement, HtmlElement, HtmlInputElement, ResizeObserver,
};

use crate::locale::Locale;

// ── public handle
// ─────────────────────────────────────────────────────────────

/// A mounted grid that owns its event listeners and render pipeline.
///
/// Cheaply cloneable (inner `Rc`).
#[derive(Clone)]
pub struct GridCanvas(Rc<Inner>);

// ── internal state
// ────────────────────────────────────────────────────────────

struct Inner {
    state: RefCell<GridState>,
    builder: RefCell<SceneBuilder>,
    renderer: CanvasRenderer,
    canvas: HtmlCanvasElement,
    /// Active drag interaction, if any.
    drag: RefCell<Option<ActiveDrag>>,
    /// Handle returned by `setTimeout` for the initial auto-scroll delay.
    scroll_timeout: RefCell<Option<i32>>,
    /// Handle returned by `setInterval` for arrow-button auto-scroll (cleared
    /// on mouseup).
    scroll_interval: RefCell<Option<i32>>,
    /// Current mouse position during middle-click autoscroll (client coords).
    pan_mouse: RefCell<(f64, f64)>,
    #[allow(clippy::type_complexity)]
    _resize_closure: RefCell<Option<Closure<dyn FnMut(js_sys::Array)>>>,
    _resize_observer: RefCell<Option<ResizeObserver>>,
    /// Stored references to document-level listeners so they can be removed on
    /// detach.
    doc_listeners: RefCell<Vec<(String, js_sys::Function)>>,
    /// Stored references to canvas-level listeners for removal on detach.
    canvas_listeners: RefCell<Vec<(String, js_sys::Function)>>,
    /// Closures backing the event listeners — stored here to
    /// prevent `forget()`-style leaks and to break the
    /// `Rc<Inner>` cycle on `detach()`.
    closures: RefCell<Vec<Box<dyn Any>>>,
    /// Closures backing scroll timers (setTimeout /
    /// setInterval) — cleared on `stop_scroll_repeat`.
    scroll_closures: RefCell<Vec<Box<dyn Any>>>,
    /// Whether a render is already scheduled via rAF.
    raf_scheduled: Cell<bool>,
    /// Scroll momentum velocity in logical px/frame (mouse wheel only).
    /// Decays each frame via exponential smoothing until negligible.
    scroll_vx: Cell<f64>,
    scroll_vy: Cell<f64>,
    /// Last mouse position (canvas/viewport coords) during a cell-selection
    /// drag. Updated on every mousemove so the auto-scroll interval can
    /// continue extending the selection after the cursor stops moving.
    drag_last_pos: Cell<(f64, f64)>,
    /// setInterval handle for cell-drag edge auto-scroll (cleared on mouseup
    /// or when the cursor leaves the edge zone).
    drag_scroll_interval: RefCell<Option<i32>>,
    /// Closures kept alive for the drag-scroll interval callback.
    drag_scroll_closures: RefCell<Vec<Box<dyn Any>>>,
    /// Tick counter for time-based acceleration: incremented each interval
    /// tick, reset to 0 when auto-scroll starts or the cursor leaves the zone.
    drag_scroll_ticks: Cell<u32>,
    /// Column index whose header menu icon is currently hovered, if any.
    hovered_menu_col: RefCell<Option<usize>>,
    /// Column index whose floating filter row icon is currently
    /// hovered, if any — same hover-background treatment as
    /// `hovered_menu_col` above, mirrored for the row's own icon.
    hovered_filter_row_icon_col: RefCell<Option<usize>>,
    /// Current animated column offsets during a drag
    /// (`col_idx → cumulative left offset`).
    /// Initialised from real positions when drag starts and
    /// lerped toward the preview target each frame.
    drag_col_offsets: RefCell<Vec<f64>>,
    /// Active flash-cells animation, if any.
    flash: RefCell<Option<FlashState>>,
    /// The last rendered frame, retained so button zones can be
    /// hit-tested on mousedown without recomputing geometry.
    last_frame: RefCell<Option<SceneFrame>>,
    /// Optional callback fired after every command that mutates cell data.
    ///
    /// Stored as `Rc` so the dispatch path can clone it out of the
    /// `RefCell` borrow before invoking — that lets callbacks safely
    /// dispatch further commands without re-entrant borrow panics.
    on_change: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired after every command that mutates column
    /// layout (resize, move, auto-fit, pin count).
    on_columns_changed: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired after every command that mutates the
    /// selection rectangle (single click, shift-extend, row/col select,
    /// clear, arrow-key move).
    on_selection_changed: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired after every command that mutates
    /// `checked_rows` (row checkbox toggle, header select-all/deselect-all).
    on_checked_rows_changed: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired after every tree command (expand,
    /// collapse, expand/collapse all, tree mode on/off).
    on_row_expansion_changed: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired whenever rows were moved (row drag, undo,
    /// redo of a move).
    on_rows_reordered: RefCell<Option<Rc<dyn Fn()>>>,
    /// Residual vertical offsets (physical row → px) of rows sliding into
    /// place after a row-drag move; decays each frame.
    row_anim: RefCell<std::collections::HashMap<u64, f64>>,
    /// Hover-background opacity of the icon buttons (header menu, filter
    /// row funnel, tree chevron): eases to 1 while hovered and back to 0
    /// after, so the highlight fades instead of snapping.
    hover_anim: RefCell<
        std::collections::HashMap<rs_grid_scene::builder::HoverKey, f64>,
    >,
    /// Optional callback fired after every command that changes the
    /// active sort (header click, context-menu sort actions).
    on_sort_changed: RefCell<Option<Rc<dyn Fn()>>>,
    on_filter_changed: RefCell<Option<Rc<dyn Fn()>>>,
    /// Optional callback fired when the current page or the page size
    /// changes (footer click, `SetPage`/`SetPageSize`, arrow-key
    /// navigation past a page edge, or a filter that shrank the row set).
    /// Arguments: (zero-based page, rows per page).
    #[allow(clippy::type_complexity)]
    on_page_change: RefCell<Option<Rc<dyn Fn(u64, u64)>>>,
    /// Optional callback fired when a validator rejects a cell edit.
    /// Arguments: (row, col_key, error_message).
    #[allow(clippy::type_complexity)]
    on_validation_error: RefCell<Option<Rc<dyn Fn(u64, &str, &str)>>>,
    /// Optional callback fired after `StartEdit`, `ValidateEdit`,
    /// `CommitEdit`, or `CancelEdit` with the fresh
    /// `validation_error()` value (`None` when there is no active
    /// edit or the current value is valid).
    #[allow(clippy::type_complexity)]
    on_validation_state_changed:
        RefCell<Option<Rc<dyn Fn(Option<(u64, String, String)>)>>>,
    /// Whether the inline edit `<input>` gets a native `title`
    /// attribute reflecting the current validation error (default
    /// `true`). Disable when building a custom validation UI to
    /// avoid a competing browser tooltip.
    native_validation_tooltip: Cell<bool>,
    /// Optional callback fired when a cell button is clicked.
    /// Arguments: (row, col_key, button_id).
    #[allow(clippy::type_complexity)]
    on_cell_button_click: RefCell<Option<Rc<dyn Fn(u64, &str, &str)>>>,
    /// DOM element used for inline cell editing (`<input>` or `<select>`).
    edit_input: RefCell<Option<HtmlElement>>,
    /// Closures on the edit `<input>` (keydown, blur).
    edit_closures: RefCell<Vec<Box<dyn Any>>>,
    /// Event listener refs on the edit element, for explicit removal.
    edit_listener_refs: RefCell<Vec<(String, js_sys::Function)>>,
    /// DOM `<input>` element for the search bar (Ctrl+F).
    search_input: RefCell<Option<HtmlInputElement>>,
    /// Closures on the search `<input>` (input, keydown).
    search_closures: RefCell<Vec<Box<dyn Any>>>,
    /// Event listener refs on the search input, for explicit removal.
    search_listener_refs: RefCell<Vec<(String, js_sys::Function)>>,
    /// DOM element for the at-rest validation hover tooltip — a single
    /// node reused across cells (never one per invalid cell), so cost is
    /// O(1) regardless of how many cells are invalid.
    tooltip_el: RefCell<Option<HtmlElement>>,
    /// `(row, col)` of the cell the tooltip is currently showing for, if
    /// any — change-guards `refresh_validation_tooltip` so DOM writes
    /// only happen when the hovered cell actually changes.
    tooltip_cell: RefCell<Option<(u64, usize)>>,
    /// CSS class applied to the tooltip element (e.g. daisyUI's
    /// `"tooltip tooltip-open tooltip-error"`). `None` = no visual
    /// (rs-grid renders no fallback style of its own).
    tooltip_class: RefCell<Option<String>>,
    /// Text waiting to be placed on the clipboard by the next
    /// `copy` event (set by context-menu copy/cut before
    /// triggering `execCommand("copy")`).
    pending_clipboard: RefCell<Option<String>>,
    /// Context menu configuration (items + overrides).
    ctx_menu_config: RefCell<context_menu_config::ContextMenuConfig>,
    /// Locale strings for UI chrome (context menu, search bar).
    locale: RefCell<Locale>,
    /// Shared page cache for async data sources (None for client-side).
    page_cache: RefCell<Option<PageCacheDataSource>>,
    /// Async fetch configuration (None = no async fetching).
    fetch_config: RefCell<Option<FetchConfig>>,
}

enum ActiveDrag {
    Thumb(ThumbDrag),
    HThumb(HThumbDrag),
    Cell,
    Row,
    /// Moving a row by its drag handle (`ColumnDef::row_drag`). `row` is
    /// the physical index; the live drop target lives in the scene
    /// builder's `row_drag` hint.
    RowMove {
        row: u64,
    },
    /// Single click on column header — deferred sort on mouseup,
    /// upgrades to `ColumnDrag` if mouse moves > 5 px.
    ColClick {
        col_idx: usize,
        start_client_x: f64,
    },
    /// Column reorder drag (activated from `ColClick`).
    ColumnDrag {
        col_idx: usize,
        /// Current viewport-relative X of the cursor.
        current_vx: f64,
        /// Current viewport-relative Y of the cursor.
        current_vy: f64,
    },
    Pan {
        origin_x: f64,
        origin_y: f64,
    },
    ColumnResize {
        col_idx: usize,
        start_client_x: f64,
        start_width: f64,
        start_flex: Option<f64>,
    },
}

struct ThumbDrag {
    start_client_y: f64,
    start_scroll_y: f64,
}

struct HThumbDrag {
    start_client_x: f64,
    start_scroll_x: f64,
}

/// Tracks an active flash-cells animation.
struct FlashState {
    /// `performance.now()` timestamp when the flash was triggered (ms).
    start_ms: f64,
    /// Total fade duration in milliseconds.
    duration_ms: f64,
    /// Coordinates of the cells to flash — the ones actually written
    /// by the paste, not the full selection rectangle (which may
    /// extend past cells skipped for being locked or invalid).
    cells: std::collections::HashSet<(u64, usize)>,
    /// When `true`, renders as an error flash (`Theme::flash_error_fill`)
    /// instead of the success flash (`Theme::flash_fill`).
    is_error: bool,
}

// ── impl ──────────────────────────────────────────────────────────────────────

impl GridCanvas {
    /// Mount a grid onto an existing `<canvas>` element.
    ///
    /// # Parameters
    ///
    /// - `canvas`: The target `<canvas>` DOM element. Its CSS dimensions must
    ///   already be set (e.g. via `style`). `mount()` reads
    ///   `clientWidth`/`clientHeight` to compute the physical size and sets
    ///   `canvas.width` and `canvas.height` accordingly (CSS size × DPR).
    ///
    /// - `state`: The initial grid state. **This value is mutated before it is
    ///   stored**: three commands are applied synchronously —
    ///   [`GridCommand::Resize`] (viewport from CSS dimensions),
    ///   [`GridCommand::SetHeaderHeight`] and [`GridCommand::SetRowHeight`]
    ///   (both from `theme`).
    ///
    /// - `theme`: Visual configuration (colours, row height, header height,
    ///   font). Use `theme_from_css_vars()` to read values from CSS custom
    ///   properties.
    ///
    /// - `locale`: UI string translations. Use [`Locale::default()`] for
    ///   English.
    ///
    /// # Side-effects
    ///
    /// - Sets `canvas.style.background-color` from `theme.bg` to prevent
    ///   transparent flashes.
    /// - Sets `tabindex="0"` and `outline: none` so the canvas can receive
    ///   keyboard events.
    /// - Attaches canvas-level listeners: `wheel`, `mousedown`, `mouseleave`,
    ///   `dblclick`, `contextmenu`, `keydown`, `copy`, `cut`, `paste`.
    /// - Attaches document-level listeners: `mousemove`, `mouseup`.
    /// - Installs a `ResizeObserver` that keeps the physical canvas size in
    ///   sync with CSS layout.
    /// - Renders the first frame synchronously before returning.
    ///
    /// # Cleanup
    ///
    /// Call [`GridCanvas::detach()`] when unmounting to
    /// remove all event listeners and the
    /// `ResizeObserver`. Failing to call `detach()` will
    /// leak listeners for the lifetime of the page.
    ///
    /// # Panics
    ///
    /// Panics if there is no `window` object or if the
    /// `"2d"` canvas context cannot be obtained.
    pub fn mount(
        canvas: HtmlCanvasElement,
        mut state: GridState,
        theme: Theme,
        locale: Locale,
    ) -> Self {
        // Install a panic hook once so a boundary failure surfaces a
        // readable message + stack in the browser console instead of an
        // opaque `RuntimeError: unreachable executed`. Idempotent: subsequent
        // mounts are a no-op. Embedders that set their own hook can ignore it.
        console_error_panic_hook::set_once();

        let win = web_sys::window().expect("no window");
        let dpr = win.device_pixel_ratio();

        let css_w = canvas.client_width() as f64;
        let css_h = canvas.client_height() as f64;
        let phys_w = (css_w * dpr) as u32;
        let phys_h = (css_h * dpr) as u32;
        canvas.set_width(phys_w);
        canvas.set_height(phys_h);

        // Pin CSS background to the theme bg so the canvas never flashes
        // transparent while the context is being reset.
        let _ = canvas
            .style()
            .set_property("background-color", &theme.bg.to_css());

        // Make the canvas focusable so document-level keydown /
        // clipboard handlers can check whether *this* grid owns
        // focus before intercepting the event.
        canvas.set_attribute("tabindex", "0").expect("set tabindex");
        // Remove the default focus outline — the grid draws its
        // own selection indicators.
        let _ = canvas.style().set_property("outline", "none");

        state.apply(GridCommand::Resize {
            width: css_w,
            height: css_h,
        });
        state.apply(GridCommand::SetHeaderHeight(theme.header_height));
        state.apply(GridCommand::SetFilterRowHeight(theme.filter_row_height));
        state.apply(GridCommand::SetRowHeight(theme.row_height));
        state.apply(GridCommand::SetFooterHeight(theme.footer_height));
        state.apply(GridCommand::SetFooterLabels(locale.footer_labels()));

        // Opaque canvas (alpha: false) enables sub-pixel text
        // rendering (ClearType on Windows, LCD on macOS).
        let ctx_opts = js_sys::Object::new();
        js_sys::Reflect::set(&ctx_opts, &"alpha".into(), &false.into())
            .expect("set alpha");
        let ctx = canvas
            .get_context_with_context_options("2d", &ctx_opts)
            .expect("getContext")
            .expect("2d context")
            .dyn_into::<web_sys::CanvasRenderingContext2d>()
            .expect("cast");

        let mut builder = SceneBuilder::with_theme(dpr, theme);
        // Real text widths, so the footer bar is laid out exactly.
        if let Some(measurer) = footer::text_measurer() {
            builder.set_text_measurer(measurer);
        }

        let inner = Rc::new(Inner {
            state: RefCell::new(state),
            builder: RefCell::new(builder),
            renderer: CanvasRenderer::new(ctx),
            canvas,
            drag: RefCell::new(None),
            scroll_timeout: RefCell::new(None),
            scroll_interval: RefCell::new(None),
            pan_mouse: RefCell::new((0.0, 0.0)),
            _resize_closure: RefCell::new(None),
            _resize_observer: RefCell::new(None),
            doc_listeners: RefCell::new(Vec::new()),
            canvas_listeners: RefCell::new(Vec::new()),
            closures: RefCell::new(Vec::new()),
            scroll_closures: RefCell::new(Vec::new()),
            raf_scheduled: Cell::new(false),
            scroll_vx: Cell::new(0.0),
            scroll_vy: Cell::new(0.0),
            drag_last_pos: Cell::new((0.0, 0.0)),
            drag_scroll_interval: RefCell::new(None),
            drag_scroll_closures: RefCell::new(Vec::new()),
            drag_scroll_ticks: Cell::new(0),
            hovered_menu_col: RefCell::new(None),
            hovered_filter_row_icon_col: RefCell::new(None),
            drag_col_offsets: RefCell::new(Vec::new()),
            flash: RefCell::new(None),
            last_frame: RefCell::new(None),
            on_change: RefCell::new(None),
            on_columns_changed: RefCell::new(None),
            on_selection_changed: RefCell::new(None),
            on_checked_rows_changed: RefCell::new(None),
            on_row_expansion_changed: RefCell::new(None),
            on_rows_reordered: RefCell::new(None),
            row_anim: RefCell::new(Default::default()),
            hover_anim: RefCell::new(Default::default()),
            on_sort_changed: RefCell::new(None),
            on_filter_changed: RefCell::new(None),
            on_page_change: RefCell::new(None),
            on_validation_error: RefCell::new(None),
            on_validation_state_changed: RefCell::new(None),
            native_validation_tooltip: Cell::new(true),
            on_cell_button_click: RefCell::new(None),
            edit_input: RefCell::new(None),
            edit_closures: RefCell::new(Vec::new()),
            edit_listener_refs: RefCell::new(Vec::new()),
            search_input: RefCell::new(None),
            search_closures: RefCell::new(Vec::new()),
            search_listener_refs: RefCell::new(Vec::new()),
            tooltip_el: RefCell::new(None),
            tooltip_cell: RefCell::new(None),
            tooltip_class: RefCell::new(None),
            pending_clipboard: RefCell::new(None),
            ctx_menu_config: RefCell::new(
                context_menu_config::ContextMenuConfig::default(),
            ),
            locale: RefCell::new(locale),
            page_cache: RefCell::new(None),
            fetch_config: RefCell::new(None),
        });

        let gc = GridCanvas(inner);
        gc.attach_listeners();
        gc.attach_resize_observer();
        gc.render_immediate();
        gc
    }

    /// Schedule a render on the next animation frame.
    ///
    /// Multiple calls within the same frame are coalesced —
    /// only one scene build + canvas draw happens per frame.
    pub fn render(&self) {
        if self.0.raf_scheduled.get() {
            return;
        }
        self.0.raf_scheduled.set(true);
        let gc = self.clone();
        // `once_into_js` transfers ownership to JS; the
        // captured values are dropped after the callback
        // fires — no leak.
        let cb = Closure::once_into_js(move || {
            gc.0.raf_scheduled.set(false);
            gc.render_immediate();
        });
        let win = web_sys::window().expect("no window");
        let _ = win.request_animation_frame(cb.unchecked_ref());
    }

    /// Render the current state synchronously (used by
    /// `mount` and the rAF callback).
    fn render_immediate(&self) {
        // Advance column-drag animation one step; returns true
        // while columns are still moving toward their targets.
        let drag_anim = self.step_drag_animation();
        // Apply one frame of scroll momentum (dispatches ScrollBy
        // internally); returns true while still decelerating.
        let momentum = self.step_scroll_momentum();
        // Slide rows that were moved by a row drag toward their slots.
        let row_anim = self.step_row_animation() | self.step_hover_animation();
        let state = self.0.state.borrow();
        let hint = self.column_drag_hint();
        let flash = self.compute_flash_hint();
        let hovered_menu = *self.0.hovered_menu_col.borrow();
        let hovered_filter_icon = *self.0.hovered_filter_row_icon_col.borrow();
        let frame = self.0.builder.borrow().build(
            &state,
            hint.as_ref(),
            flash.as_ref(),
            hovered_menu,
            hovered_filter_icon,
        );
        drop(state);
        self.0.renderer.render(&frame);
        // Retain the frame so button zones can be hit-tested
        // on the next mousedown.
        *self.0.last_frame.borrow_mut() = Some(frame);
        if flash.is_some() || drag_anim || momentum || row_anim {
            self.render();
        }
    }

    // ── helpers
    // ───────────────────────────────────────────────────────────────

    /// Returns `true` when this grid should handle keyboard /
    /// clipboard events.  The grid "has focus" when the active
    /// element is its canvas, its inline edit `<input>`, or its
    /// search `<input>`.
    fn has_focus(&self) -> bool {
        use wasm_bindgen::JsCast;
        let Some(active) = document().active_element() else {
            return false;
        };
        // Compare via the underlying Element pointer.
        let active_el: &web_sys::Element = &active;
        if let Some(canvas_el) = self.0.canvas.dyn_ref::<web_sys::Element>()
            && active_el == canvas_el
        {
            return true;
        }
        if let Some(ref el) = *self.0.edit_input.borrow()
            && let Some(input_el) = el.dyn_ref::<web_sys::Element>()
            && active_el == input_el
        {
            return true;
        }
        if let Some(ref el) = *self.0.search_input.borrow()
            && let Some(input_el) = el.dyn_ref::<web_sys::Element>()
            && active_el == input_el
        {
            return true;
        }
        false
    }

    /// Remove all event listeners, disconnect the
    /// ResizeObserver, and drop stored closures.
    ///
    /// Call this when the grid is unmounted to prevent
    /// listener accumulation and break the `Rc` cycle.
    pub fn detach(&self) {
        // 1. Remove document-level listeners.
        let doc = document();
        for (event, f) in self.0.doc_listeners.borrow().iter() {
            let _ = doc.remove_event_listener_with_callback(event, f);
        }
        self.0.doc_listeners.borrow_mut().clear();

        // 2. Remove canvas-level listeners.
        for (event, f) in self.0.canvas_listeners.borrow().iter() {
            let _ = self.0.canvas.remove_event_listener_with_callback(event, f);
        }
        self.0.canvas_listeners.borrow_mut().clear();

        // 3. Disconnect ResizeObserver + drop its closure.
        if let Some(ro) = self.0._resize_observer.borrow_mut().take() {
            ro.disconnect();
        }
        self.0._resize_closure.borrow_mut().take();

        // 4. Stop any running scroll timers.
        self.stop_scroll_repeat();

        // 5. Remove ephemeral overlays (edit / search / tooltip).
        self.remove_edit_input();
        self.remove_search_input();
        self.remove_validation_tooltip();

        // 6. Drop all stored closures (invalidates their JS functions and
        //    breaks Rc<Inner> cycles).
        self.0.closures.borrow_mut().clear();
        self.0.scroll_closures.borrow_mut().clear();
    }

    /// Update the theme in-place without remounting the grid.
    ///
    /// Also re-syncs the two layout-affecting theme fields —
    /// `header_height` and `row_height` — into the model via
    /// `GridCommand::SetHeaderHeight`/`SetRowHeight`, mirroring what
    /// `mount()` does at construction time. Without this, row
    /// positions, the header rect's own drawn height, row
    /// virtualization, and scroll clamping would stay frozen at
    /// whatever was passed to `mount()` regardless of how the theme
    /// changes afterward.
    pub fn set_theme(&self, theme: Theme) {
        let _ = self
            .0
            .canvas
            .style()
            .set_property("background-color", &theme.bg.to_css());
        {
            let mut state = self.0.state.borrow_mut();
            state.apply(GridCommand::SetHeaderHeight(theme.header_height));
            state.apply(GridCommand::SetFilterRowHeight(
                theme.filter_row_height,
            ));
            state.apply(GridCommand::SetRowHeight(theme.row_height));
            state.apply(GridCommand::SetFooterHeight(theme.footer_height));
        }
        self.0.builder.borrow_mut().theme = theme;
        self.render();
    }

    /// Update the locale in-place without remounting the grid.
    ///
    /// The new strings take effect the next time the context
    /// menu or search bar is opened.
    pub fn set_locale(&self, locale: Locale) {
        // The footer is drawn on the canvas by the scene crate, which has
        // no locale access — hand it the localized templates.
        self.0
            .state
            .borrow_mut()
            .apply(GridCommand::SetFooterLabels(locale.footer_labels()));
        *self.0.locale.borrow_mut() = locale;
        self.render();
    }

    /// Set the CSS class resolver used for `CellFormat::Styled`.
    ///
    /// Call this once after mounting — typically from the `on_mount`
    /// callback — to wire up a framework-specific resolver such as
    /// the DaisyUI resolver from `example-common`.
    ///
    /// ```ignore
    /// on_mount: Box::new(|gc| {
    ///     gc.set_class_resolver(Rc::new(example_common::class_map::resolve_classes));
    /// })
    /// ```
    pub fn set_class_resolver(&self, resolver: Rc<ClassResolver>) {
        self.0.builder.borrow_mut().set_class_resolver(resolver);
        self.render();
    }

    // ── column layout readers ────────────────────────────────────────────────

    /// Snapshot of `(col_key, width)` for every column in their current
    /// display order. Use this from `on_columns_changed` callbacks to persist
    /// user-resized layouts.
    pub fn column_widths(&self) -> Vec<(String, f64)> {
        self.0
            .state
            .borrow()
            .model
            .columns
            .iter()
            .map(|c| (c.key.clone(), c.width))
            .collect()
    }

    /// Snapshot of every column key in current display order. Reflects
    /// `MoveColumn` re-orderings made by the user.
    pub fn column_order(&self) -> Vec<String> {
        self.0
            .state
            .borrow()
            .model
            .columns
            .iter()
            .map(|c| c.key.clone())
            .collect()
    }

    /// Current count of pinned (frozen) columns.
    pub fn pinned_count(&self) -> usize {
        self.0.state.borrow().model.pinned_count
    }

    /// Current validation error for the in-progress cell edit, if any.
    ///
    /// Returns `(row, col_key, message)` reflecting *live* state — updated
    /// on every keystroke via `GridCommand::ValidateEdit`, not just on a
    /// rejected commit. Returns `None` when there is no active edit or the
    /// current value passes all rules.
    ///
    /// Unlike [`GridCanvas::set_on_validation_error`] (fired only when a
    /// commit is rejected), this getter — paired with
    /// [`GridCanvas::set_on_validation_state_changed`] — lets a consumer
    /// build any UI (tooltip, banner, icon) reflecting the live validation
    /// state, rs-grid does not impose one.
    pub fn validation_error(&self) -> Option<(u64, String, String)> {
        self.0.state.borrow().edit.as_ref().and_then(|e| {
            e.validation_error
                .as_ref()
                .map(|msg| (e.row, e.col_key.clone(), msg.clone()))
        })
    }

    /// Logical (display) row indices currently inside the selection rectangle.
    ///
    /// These are *logical* indices — positions in the current display order,
    /// after any active sort/filter — not physical row ids. Pair with
    /// [`GridCanvas::cell_at_logical`] to read a stable value (e.g. an id
    /// column) for the selected row.
    ///
    /// Returns an empty `Vec` when nothing is selected. The selection model
    /// is anchor + focus (a single rectangle), so the result is always a
    /// contiguous range — non-contiguous multi-select is not supported yet.
    ///
    /// Use together with [`GridCanvas::set_on_selection_changed`] to drive
    /// row-level toolbars (bulk delete, bulk approve, …).
    pub fn selected_row_indices(&self) -> Vec<u64> {
        let sel = &self.0.state.borrow().selection;
        match sel.range() {
            Some((tl, br)) => (tl.row..=br.row).collect(),
            None => Vec::new(),
        }
    }

    /// Physical (datasource) row ids currently checked via the
    /// row-selection checkbox column.
    ///
    /// Unlike [`GridCanvas::selected_row_indices`] (logical/display
    /// order), these are **physical** ids — checkbox state is tracked
    /// by row identity so it survives sort/filter changes, not by
    /// display position.
    ///
    /// Use together with [`GridCanvas::set_on_checked_rows_changed`] to
    /// drive bulk-action toolbars.
    pub fn checked_row_indices(&self) -> Vec<u64> {
        self.0.state.borrow().checked_rows.iter().copied().collect()
    }

    /// Tri-state of the checkbox column's header cell: `Checked` when
    /// every row passing the active filter (or every row, if
    /// unfiltered) is checked, `Unchecked` when none are, otherwise
    /// `Indeterminate`.
    pub fn checkbox_header_state(
        &self,
    ) -> rs_grid_core::row_check::CheckboxTriState {
        self.0.state.borrow().checkbox_header_state()
    }

    /// The active sort as `(col_key, direction)`, or `None` when the grid
    /// is in natural order.
    ///
    /// Pair with [`GridCanvas::set_on_sort_changed`]. To show an initial
    /// sort indicator (e.g. the one a server applied), dispatch
    /// `GridCommand::SetSort`: in server-side mode it only records the
    /// state and does not reorder rows.
    pub fn sort_state(&self) -> Option<(String, SortDir)> {
        self.0
            .state
            .borrow()
            .sort
            .as_ref()
            .map(|s| (s.col_key.clone(), s.dir.clone()))
    }

    /// Turn hierarchical rows (tree mode) on or off. Rows are linked
    /// through `DataSource::parent` (e.g. `RowRecord::set_parent` for a
    /// `VecDataSource`); usually configured up front with
    /// `GridModelBuilder::tree_data(true)`. Client-side models only.
    pub fn set_tree_data(&self, enabled: bool) {
        self.dispatch(GridCommand::SetTreeData(enabled));
    }

    /// Expand or collapse a tree row. `physical_row` is the data source
    /// index, which does not move when rows are sorted, filtered or
    /// collapsed.
    pub fn set_row_expanded(&self, physical_row: u64, expanded: bool) {
        self.dispatch(GridCommand::SetRowExpanded {
            row: physical_row,
            expanded,
        });
    }

    /// Toggle a tree row (see [`GridCanvas::set_row_expanded`]).
    pub fn toggle_row_expanded(&self, physical_row: u64) {
        self.dispatch(GridCommand::ToggleRowExpanded(physical_row));
    }

    /// Expand every tree row.
    pub fn expand_all(&self) {
        self.dispatch(GridCommand::ExpandAll);
    }

    /// Collapse every tree row (only the roots stay visible).
    pub fn collapse_all(&self) {
        self.dispatch(GridCommand::CollapseAll);
    }

    /// Whether a tree row (physical index) is expanded. Always `false`
    /// outside tree mode.
    pub fn is_row_expanded(&self, physical_row: u64) -> bool {
        let s = self.0.state.borrow();
        s.model.tree.is_active() && s.model.tree.is_expanded(physical_row)
    }

    /// Move a row (physical index) — what dropping a row-drag handle
    /// does. No-op while moves are disabled (active sort or filter).
    pub fn move_row(
        &self,
        physical_row: u64,
        target: rs_grid_core::row_move::RowDropTarget,
    ) {
        self.dispatch(GridCommand::MoveRow {
            row: physical_row,
            target,
        });
    }

    /// Physical rows in the order the user arranged them by row drag
    /// (natural order `0..n` until the first move). Persist this from
    /// [`GridCanvas::set_on_rows_reordered`].
    pub fn row_order(&self) -> Vec<u64> {
        let s = self.0.state.borrow();
        match s.model.manual_order() {
            Some(order) => order.to_vec(),
            None => (0..s.model.data.row_count()).collect(),
        }
    }

    /// Parent of a physical row as currently arranged: the parent set by
    /// a row drag in tree mode, else `DataSource::parent`.
    pub fn row_parent(&self, physical_row: u64) -> Option<u64> {
        self.0.state.borrow().model.effective_parent(physical_row)
    }

    /// Number of rows currently displayed (after filter and, in tree mode,
    /// collapsed rows removed). Ignores pagination.
    pub fn visible_row_count(&self) -> u64 {
        self.0.state.borrow().model.display_row_count()
    }

    /// Show or hide the row-selection checkbox column.
    pub fn set_show_checkbox_column(&self, show: bool) {
        self.dispatch(GridCommand::SetShowCheckboxColumn(show));
    }

    /// Show or hide the floating filter row — a quick per-column
    /// "contains" input directly under the column headers, AG-Grid
    /// style. Opt-in, `false` by default. AND-combines with (does not
    /// replace) the header funnel icon + popup: both write to the same
    /// `GridModel.filters` map via `SetColumnFilter`.
    pub fn set_show_filter_row(&self, show: bool) {
        self.dispatch(GridCommand::SetShowFilterRow(show));
    }

    /// Show or hide the footer bar: total / selected row counts and, with
    /// [`GridCanvas::set_pagination_enabled`], the rows-per-page selector
    /// and page navigation. Opt-in, `false` by default. The bar takes its
    /// height out of the canvas, so the scrollable body shrinks by that
    /// much.
    pub fn set_show_footer(&self, show: bool) {
        self.dispatch(GridCommand::SetShowFooter(show));
    }

    /// Enable or disable pagination. When enabled, the grid shows only
    /// the rows of the current page (see [`GridCanvas::set_page_size`])
    /// and the footer offers page navigation; row indices — selection,
    /// sort, edits — stay global. Opt-in, `false` by default. Pagination
    /// controls live in the footer, so also call
    /// [`GridCanvas::set_show_footer`].
    pub fn set_pagination_enabled(&self, enabled: bool) {
        self.dispatch(GridCommand::SetPaginationEnabled(enabled));
    }

    /// Go to a zero-based page (clamped to the last page). No-op while
    /// pagination is disabled.
    pub fn set_page(&self, page: u64) {
        self.dispatch(GridCommand::SetPage(page));
    }

    /// Set the number of rows per page (at least 1).
    pub fn set_page_size(&self, size: u64) {
        self.dispatch(GridCommand::SetPageSize(size));
    }

    /// Replace the choices offered by the footer's rows-per-page
    /// selector (default `[10, 25, 50, 100]`).
    pub fn set_page_size_options(&self, options: Vec<u64>) {
        self.dispatch(GridCommand::SetPageSizeOptions(options));
    }

    /// Current zero-based page (always `0` while pagination is disabled).
    pub fn current_page(&self) -> u64 {
        self.0.state.borrow().model.current_page()
    }

    /// Current number of rows per page.
    pub fn page_size(&self) -> u64 {
        self.0.state.borrow().model.page_size
    }

    /// Number of pages (always `1` while pagination is disabled).
    pub fn page_count(&self) -> u64 {
        self.0.state.borrow().model.page_count()
    }

    /// Set the row-selection checkbox column's width in logical pixels.
    /// The checkbox itself stays centered, so this also controls the
    /// visual margin around it. Ignored if negative.
    pub fn set_checkbox_column_width(&self, width: f64) {
        self.dispatch(GridCommand::SetCheckboxColumnWidth(width));
    }

    /// Read a cell value for a *logical* (display) row. In client-side mode
    /// the active sort/filter mapping is resolved internally (delegates to
    /// `GridModel::get_cell`); in server-side mode no client mapping is
    /// applied — the logical index is passed straight to the data source.
    ///
    /// Pairs with [`GridCanvas::selected_row_indices`] (which yields logical
    /// indices): from a selection-changed callback a consumer can resolve the
    /// clicked row back to a stable value — typically an id column — to drive a
    /// detail view, even while the grid is sorted or filtered.
    ///
    /// Safe to call from inside the
    /// [`GridCanvas::set_on_selection_changed`] callback: the dispatch path
    /// releases its borrow on the grid state *before* invoking callbacks (see
    /// [`GridCanvas::set_on_change`] for the mechanism), so this read acquires
    /// a fresh shared borrow without conflicting — the safety comes from that
    /// release, not merely from the call being read-only.
    ///
    /// Returns `None` when `col_key` is unknown, and — for an *in-range*
    /// logical row — when the value is missing (including a not-yet-loaded
    /// page in server-side mode). An *out-of-range* logical row is **not**
    /// guaranteed to yield `None`: under an active sort/filter the index is
    /// clamped to a raw row and may return an unrelated (e.g. filtered-out)
    /// value, so pass only indices obtained from
    /// [`GridCanvas::selected_row_indices`].
    pub fn cell_at_logical(
        &self,
        logical_row: u64,
        col_key: &str,
    ) -> Option<String> {
        self.0.state.borrow().model.get_cell(logical_row, col_key)
    }

    // ── public API for new v1 features
    // ────────────────────────────────────────

    /// Set the number of pinned (frozen) columns.
    pub fn set_pinned_count(&self, count: usize) {
        self.dispatch(GridCommand::SetPinnedColumnCount { count });
    }

    /// Enable or disable inline cell editing grid-wide.
    pub fn set_editable(&self, editable: bool) {
        self.dispatch(GridCommand::SetEditable(editable));
    }

    /// Enable or disable cell/row/column selection grid-wide.
    pub fn set_selectable(&self, selectable: bool) {
        self.dispatch(GridCommand::SetSelectable(selectable));
    }

    /// Enable or disable header drag-to-reorder of columns.
    /// Programmatic `MoveColumn` commands are unaffected.
    pub fn set_column_reorderable(&self, reorderable: bool) {
        self.dispatch(GridCommand::SetColumnReorderable(reorderable));
    }

    /// Show or hide the column header row.
    pub fn set_show_header(&self, show: bool) {
        self.dispatch(GridCommand::SetShowHeader(show));
    }

    /// Show or hide the row-number gutter.
    pub fn set_show_row_numbers(&self, show: bool) {
        self.dispatch(GridCommand::SetShowRowNumbers(show));
    }

    /// Set the row-number gutter width in logical pixels at runtime
    /// (0 hides it, same as `set_show_row_numbers(false)`).
    pub fn set_row_number_width(&self, width: f64) {
        self.dispatch(GridCommand::SetRowNumberWidth(width));
    }

    /// Update the total row count for an async data source (e.g. a
    /// `PageCacheDataSource` after its first server response). Recomputes
    /// the row-number gutter width from the new total unless it was
    /// manually overridden via `set_row_number_width` — see
    /// `GridCommand::SetTotalRowCount`. `canvas/fetcher.rs`'s `FetchConfig`
    /// coordinator already calls this internally; use it directly only
    /// when driving a `PageCacheDataSource` by hand.
    pub fn set_total_row_count(&self, n: u64) {
        self.dispatch(GridCommand::SetTotalRowCount(n));
    }

    /// Trigger a re-render after mutating a `PageCacheDataSource`
    /// externally (`insert_page`, `set_total_rows`) — see
    /// `GridCommand::NotifyPageLoaded`. Only needed when driving the page
    /// cache by hand; `canvas/fetcher.rs`'s `FetchConfig` coordinator
    /// already calls this internally.
    pub fn notify_page_loaded(&self) {
        self.dispatch(GridCommand::NotifyPageLoaded);
    }

    /// Set a text filter on a column (case-insensitive contains).
    /// Pass an empty string to clear the filter for that column.
    /// Sugar for `set_filter_condition` with `FilterOp::Contains` —
    /// use that directly for other operators (equals, greater
    /// than, starts with, ...).
    pub fn set_filter(&self, col_key: &str, text: &str) {
        self.set_filter_condition(col_key, FilterCondition::contains(text));
    }

    /// Set a filter condition (operator + value) on a column. A
    /// condition whose operator needs a value but has none
    /// (`FilterCondition::is_empty()`) clears the filter for that
    /// column.
    pub fn set_filter_condition(
        &self,
        col_key: &str,
        condition: FilterCondition,
    ) {
        self.dispatch(GridCommand::SetColumnFilter {
            col_key: col_key.to_string(),
            condition,
        });
    }

    /// Remove all column filters.
    pub fn clear_filters(&self) {
        self.dispatch(GridCommand::ClearAllFilters);
    }

    /// Enable async page-based data fetching.
    ///
    /// Call this after `mount()` when the `GridModel` uses a
    /// `PageCacheDataSource`. The fetch coordinator will
    /// start loading pages immediately.
    pub fn enable_async_fetch(
        &self,
        cache: PageCacheDataSource,
        config: FetchConfig,
    ) {
        *self.0.page_cache.borrow_mut() = Some(cache);
        *self.0.fetch_config.borrow_mut() = Some(config);
        self.maybe_fetch_pages();
    }

    /// Replace the context menu configuration.
    pub fn set_context_menu(
        &self,
        config: context_menu_config::ContextMenuConfig,
    ) {
        *self.0.ctx_menu_config.borrow_mut() = config;
    }
}
