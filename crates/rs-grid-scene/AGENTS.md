# rs-grid-scene

Scene graph layer. Converts a `GridState` into a list of renderer-agnostic
drawing primitives.

## Modules

| Module | Role |
|---|---|
| `builder` | `SceneBuilder`: takes a `&GridState` + `Theme` and produces a `SceneFrame` |
| `frame` | `SceneFrame`: ordered list of `ScenePrimitive` for one frame |
| `primitives` | Primitive types: `RectPrimitive`, `TextPrimitive`, `LinePrimitive`, `PolygonPrimitive` |
| `theme` | `Theme`: colours and sizes for rendering |
| `css_vars` | `Theme` ↔ `--rs-grid-*` CSS variables (writer + reader, single source of truth; round-trip test enforces parity) |

## Critical invariants

- This crate **knows nothing about Canvas2D, WebGL, or any renderer**. It
  produces data — it does not draw.
- `SceneFrame` is an immutable value produced each frame — no mutable internal
  state between frames.
- Always reason in **logical coordinates** (DPR-independent pixels).
  The renderer applies the `devicePixelRatio`.
- The order of primitives in `SceneFrame` defines the draw order (back-to-front).

## Available primitives

- `ScenePrimitive::Rect` — filled rectangle, optional stroke, optional rounded corners
- `ScenePrimitive::Text` — clipped text, left/right alignment
- `ScenePrimitive::Line` — line segment
- `ScenePrimitive::Polygon` — filled simple polygon (convex or a concave outline), optional rounded corners

## Cell content rendering (`builder/cells.rs`)

`emit_cell` dispatches on `ColumnDef.format`. Composite renderers build their
output from the primitives above — no new primitive type is added:

- `CellFormat::ProgressBar` → `emit_progress_bar`: a track `Rect`
  (`Theme::progress_track`) + a fill `Rect` scaled by the value fraction (colour
  from the resolved class `background`, else `Theme::progress_fill`) + an
  optional right-aligned `"NN%"` label. Geometry via `Theme::progress_height`
  and `Theme::progress_radius`.

### Locked-cell visual feedback

`emit_cell` takes a `model: &GridModel` parameter (in addition to `col`)
so it can call `ColumnDef::is_cell_editable(row, model)` — the single
source of truth combining `GridModel.editable` (grid-wide toggle), the
static `editable` flag, and the dynamic `editable_predicate`
(rs-grid-core). When a cell resolves to non-editable:

- A `locked_cell_bg` overlay `Rect` is pushed right before the cell's
  content, **regardless of `CellFormat`** — it applies to
  `Styled`/`Image`/`ImageText`/`ProgressBar` composite cells exactly the
  same as plain text, since it's pushed before the format dispatch.
  Skipped entirely when `Theme::locked_cell_bg.a == 0` (mirrors the
  `row_hover_bg` "transparent = disabled" convention — no extra draw call
  for themes that don't opt in).
- The **text color** swap (`Theme::locked_cell_text` instead of
  `Theme::cell_text`) is scoped to the default plain-text renderer only —
  the `Styled`/`Image`/`ImageText`/`ProgressBar` composite branches keep
  their own colors (badge class, image, progress-bar fill). Extending the
  text-color treatment to those is a separate, explicit follow-up if
  needed; the background wash already gives every locked cell a visible
  affordance regardless of format.

### At-rest invalid-value background/border

`emit_cell` also calls `ColumnDef::validate_value` against the cell's
current `CellStatus::Ready` value (peeked by reference before the
format-dispatch `match` consumes it) — a cell with no `rules`/`validator`
always resolves `Ok`, so this is a no-op for unvalidated columns. When it
resolves `Err`:

- A fill-only `Rect` (`fill: Theme::invalid_cell_bg`, no stroke) is
  pushed right after the locked-cell overlay, before the format
  dispatch — same format-agnostic placement as the locked overlay, so
  it applies to composite `CellFormat`s too.
- The border is **not** pushed here as a `Rect` — `emit_cell` only
  collects its bounds into the `invalid_borders: &mut Vec<(f64, f64,
  f64, f64)>` accumulator threaded through its signature (right after
  the bg overlay, same placement precedent as before). `SceneBuilder::
  build` draws it later as four boundary `Line`s via the shared
  `push_boundary_lines` helper (`builder.rs`, also used for the
  selection outer border) — placed right after the grid lines / column
  separators / pinned-column overlay but *before* the header/gutter, so
  it wins the draw-order race against this row's own trailing grid
  line (the reason it isn't a `Rect` pushed inline: a stroked `Rect`
  at the cell's exact bounds would otherwise have its bottom/right
  edge painted over by that line) while still being masked by the
  header/gutter for a row/column that's only partially scrolled into
  view, the same way ordinary cell content is.
- The bg and border overlays are independent primitives, each skipped
  entirely when its own color has `.a == 0` (same "transparent =
  disabled" convention as `locked_cell_bg`) — a consumer can theme
  either, both, or neither.
- This fires independently of an active edit session — a cell that's
  invalid because the *data source* loaded it that way is flagged
  immediately, unlike the DOM editor's invalid style
  (`rs-grid-web`'s `apply_edit_validity_style`), which only exists while
  `GridState.edit` is `Some`. A locked cell and an invalid cell aren't
  mutually exclusive (e.g. read-only column seeded with bad data) — the
  overlays layer without conflict.

### At-rest cell decoration

`emit_cell` also calls `ColumnDef::cell_decoration(row, model)` right
after the invalid-value border block, before the format dispatch — same
format-agnostic placement, so a decoration applies uniformly to
composite `CellFormat`s too. When it resolves `Some(CellDecoration)`:

- A fill-only `Rect` (`fill: Color::rgba` from `background_tint`,
  `stroke: None`) is pushed first, only if `background_tint` is set.
- A border-only `Rect` (`fill` fully transparent, `stroke: Color::rgba`
  from `border_color`, `stroke_width: Theme::decoration_border_width`)
  is pushed second, only if `border_color` is set. Two independent
  primitives, so a decoration can set either, both, or neither without
  an empty draw call for the unset one.
- Unlike `locked_cell_bg`/`invalid_cell_border`, the colors themselves
  are **not** themed — they're consumer-supplied `[u8; 4]` RGBA read
  straight from `CellDecoration`, the same "app controls the value"
  precedent as `FormattedCell::color`. Only the border's stroke width
  is themed (`Theme::decoration_border_width`), since it's uniform
  across every decorated cell regardless of which color the consumer
  picked.
- Resolved (and pushed) after the locked/invalid overlays, so a
  decoration layers on top of them rather than being suppressed — same
  "layer, don't suppress" precedent as invalid-and-locked composing
  above. `CellDecoration::message` is not consumed here — no tooltip
  rendering exists yet.

### Cell button visibility

`emit_cell_buttons` (called from `emit_cell`, right after the format
dispatch) now takes `model: &GridModel` and early-returns — pushing no
`Rect`/`Text` primitives and registering no `ButtonZone` hit-test entry —
when `col.cell_buttons.is_empty()` **or**
`!col.are_cell_buttons_visible(ri, model)` (rs-grid-core). A hidden row's
buttons don't just render invisibly: they don't exist in the frame at
all, so `SceneFrame::hit_button` (used by `rs-grid-web`'s click dispatch)
correctly finds nothing there — no separate "disabled" click state to
maintain.

### Tree column prefix (`emit_tree_prefix`)

When `model.tree.is_active()` and `ci == model.tree_column_index()`,
`emit_cell` calls `emit_tree_prefix` right after computing the clip and
before the format dispatch. It reserves `(depth + 1) × Theme::tree_indent`
in front of the content: `depth` levels of indentation plus one chevron
slot (`tree_indent` wide, after `cell_padding`). Every content branch
(text, styled, image, image-text, progress bar, loading skeleton) is laid
out in the returned `(content_x, content_w)` box instead of `(cx,
col.width)`; overlays (selection, locked, invalid, decoration) and cell
buttons still span the full cell. Leaves keep the empty slot so siblings
align.

- Rows with children get a line-icon chevron (› collapsed / ⌄ expanded,
  `push_tree_chevron`) in the header icons' style: one concave "V" `Polygon`
  (rounded corners give the round caps and tip), stroke =
  one filter-glyph bar thick (`filter_glyph_bars`), long side ≈ ¾ of `header_filter_icon_size`, round ends, `tree_chevron_color` (defaults to
  `header_filter_icon`). `PolygonPrimitive` has no clip, so the glyph is
  skipped when its slot is not fully inside the cell's clip (same rule as
  the checkbox's check mark).
- **Reveal clip**: `SceneBuilder::row_reveal_under` (physical row →
  physical ancestor, host-set while an expand slides the children in) makes
  `build` clip such a row to below its ancestor's bottom edge
  (`row_top_limit`): backgrounds are clamped, cells go through
  `emit_cell_clipped` with that top, the grid line / checkbox / chevron are
  skipped while the row is still partly under it, and the gutter number is
  clipped the same way. Empty map = no change (`emit_cell` is the test-only
  wrapper using `data_top`).
- **Hover**: `SceneBuilder::hovered_tree_toggle: Option<u64>` (physical
  row, host-set like `hovered_footer`). `build` draws, right before the
  invalid-cell borders, a `header_menu_icon_btn_h` square (the header icons' button size) with the
  header menu icon's hover tokens (`header_menu_icon_hover_bg` / `_radius`) at the matching
  `TreeToggleZone`, then the chevron again on top — an icon button, like
  the filter-row funnel. Skipped when the slot is partly clipped.
- The **whole slot** (clipped to the visible cell) is registered as a
  `TreeToggleZone { row, physical, x, y, width, height }` in
  `SceneFrame::tree_zones` (`hit_tree_toggle`), the same pattern as
  `ButtonZone`/`FooterZone`: `rs-grid-web` routes the click without
  recomputing the layout. `tree_zones` is skipped by serde when empty, and
  the Debug insta snapshots gained a `tree_zones: []` line.
- Theme: `tree_indent` (22; the content starts `cell_padding / 2` after the chevron slot),
  `tree_chevron_color` — `--rs-grid-tree-indent`,
  `--rs-grid-tree-chevron-color` (the chevron has no size variable: it
  follows `header_filter_icon_size`).

### Row-drag handle and preview (`builder/row_drag.rs`)

- **Handle**: in a `ColumnDef::row_drag` column, `emit_cell` first calls
  `emit_row_drag_handle` (before the tree prefix): six dot `Rect`s (2 × 3,
  `Theme::row_drag_dot_size`, pitch 2.5 × dot) centered in a
  `Theme::row_drag_handle_width` slot after `cell_padding`; the content box
  then starts at `cx + row_drag_handle_width` (and keeps its own padding).
  Dots use `row_drag_handle_color`, or `row_drag_handle_disabled_color`
  when `GridModel::can_move_rows()` is `false` (sort / filter active) — in
  which case no `RowDragZone` is registered either.
- **Zones**: `SceneFrame::row_drag_zones` / `hit_row_drag` — the whole
  handle slot, clipped to the cell, same pattern as `TreeToggleZone`;
  skipped by serde when empty (Debug snapshots gained a
  `row_drag_zones: []` line).
- **Preview**: `SceneBuilder::row_drag: Option<RowDragHint { row, target,
  cursor_vx, cursor_vy }>` (host-set field, like `hovered_footer`, rather
  than a new `build()` parameter). `emit_row_drag_preview` runs after the
  footer, before the column-drag preview: the source row faded (gutter number
  included) by `Theme::drag_source_wash()` (`bg` at alpha
  `1 - row_drag_source_opacity`; the column-drag preview fades the dragged
  column with the same wash) —
  semi-transparent like AG Grid; `Before`/`After` → a `Line` (`row_drop_indicator`,
  `row_drop_line_width`) at the row boundary, `After` placed below the
  target's whole visible subtree and indented to the landing depth in tree
  mode (`tree_col_x` + handle + padding + depth × `tree_indent`);
  `Inside` → the target row drawn as selected (`selection_fill` over the
  row + one 1px `selection_border` box around the whole row, up to the end of
  the last column from the `cells` spans `build` passes in); plus a ghost
  (`drag_ghost_*`) with the row's label from the tree column / handle
  column. Lines carry no clip, so they are skipped outside the body band.
- **Forbidden cue**: `RowDragHint::forbidden` (host-set from
  `GridState::row_drop_forbidden`, the pointer is over one of the dragged
  row's own descendants) outlines the ghost with `row_drop_forbidden` and
  `row_drop_line_width`; the web layer also sets the `not-allowed` cursor.
- Theme: `row_drag_handle_width` (20), `row_drag_dot_size` (2),
  `row_drag_handle_color`, `row_drag_handle_disabled_color`,
  `row_drop_indicator`, `row_drop_line_width` (2), `row_drop_forbidden` —
  `--rs-grid-row-drag-*` / `--rs-grid-row-drop-*`.

### Column separators (data rows)

A themed vertical line at each column boundary in the data-row area
(`Theme::column_separator_color` / `Theme::column_separator_width`),
drawn in `builder.rs` right after the per-row loop closes — **once per
column boundary, not once per cell**. Column x-positions don't vary by
row (only scroll/drag-preview do, both already resolved before the row
loop starts), so looping `row_count × column_count` times to draw this
line would be an unjustified O(rows × columns) cost for geometry that's
actually O(columns). This is the precedent to follow for any *future*
per-column (not per-cell) decoration: hoist it out of the row loop
rather than adding it inside `emit_cell`.

- Guarded by `t.column_separator_width > 0.0` ("width = 0 disables it"
  — there's no natural alpha channel to gate on for a line, unlike a
  fill, so width is the off-switch).
- `column_separator_color` defaults to the same RGB as `grid_line` in
  every theme, so enabling this feature causes **no visual change**
  until a consumer explicitly diverges the two — locked in by
  `theme.rs`'s `*_column_separator_color_matches_grid_line_by_default`
  tests.
- Pinned columns get separators between themselves too (`0..pinned_count
  - 1`), explicitly excluding the pinned band's own right edge — that
  edge already has a dedicated line (`pinned_separator_color`/`width`,
  pushed a few lines later). Drawing both there would double-stack or
  z-fight; the two features must not overlap.

### Success-flash cell scoping (paste, clear)

`FlashHint.cells: HashSet<(u64, usize)>` (`builder.rs`) carries the exact
coordinates to flash, supplied by `rs-grid-web` from either
`CommandOutput::PasteApplied` (paste) or `CommandOutput::CellsCleared`
(Delete/Backspace clear). `emit_cell` checks `flash.cells.contains(&(ri,
ci))` directly — it does **not** reuse `SelectionState::is_selected`, since
both `PasteAt` and `ClearCells` always expand the selection to the full
target/cleared rectangle even when some cells were skipped (locked or
failing validation). Flashing by selection would give a skipped cell the
same "success" overlay as a cell that was actually written.

### Row-selection checkbox column (`builder/checkbox.rs`)

Gated by `GridModel.show_checkbox_column`, width
`GridModel.checkbox_column_width` (default `GridModel::CHECKBOX_COLUMN_WIDTH`,
runtime-configurable — `emit_checkbox` always centers the box within it,
so widening it grows the margin symmetrically). Unlike the row-number
gutter, this
column is **not** a fixed/pinned band — it's the first slot of the
scrollable (unpinned) region, so it scrolls away with `scroll_x` exactly
like a real column, and pinned real columns (if any) render immediately
after the gutter, unaffected by it, with the checkbox appearing after
them. It's still never part of `columns: Vec<ColumnDef>` or
`ColumnOffsets` — `rs-grid-core`'s `hit_test`/`hit_test_col_header`
reserve its width (`effective_checkbox_column_width()`) as a scroll-shift
term instead, so `ColumnOffsets::hit_column`'s O(log n) search never
needs to know about it. Drawn in its own pass in `builder.rs` (row
checkboxes right before the pinned-column overlay section; the header
checkbox right before the pinned-header block) so the pinned band's
overlay — rendered after, on top — correctly masks the checkbox once it
scrolls underneath, the same z-order relationship real unpinned columns
already have with the pinned band.

- `emit_checkbox` (`builder/checkbox.rs`) draws a themed box (`Rect` with
  `Theme::checkbox_border`/`checkbox_radius`/`checkbox_border_width`) plus,
  for `Checked`/`Indeterminate`, a mark built from plain `Line` segments
  (a two-segment check mark, or a single dash) — no new primitive type,
  same "reuse an existing primitive" precedent as the sort-arrow's
  `Polygon`.
- The pinned band's z-order masking above only covers the pinned-width
  region. As the checkbox column scrolls left it also dips under the
  **row-number gutter** (`rnw`) itself, so `emit_checkbox` additionally
  takes a `clip_left` parameter (both call sites pass `rnw`) and clamps
  the box's own `Rect.clip` to `[band_x.max(clip_left), ...]` — mirroring
  `cells.rs`/header-text's own `clip_x = cx.max(rnw)` clamp. Without it,
  the box bleeds into the gutter/corner whenever `Theme::gutter_bg` has
  any transparency, the same risk already called out for cell content and
  header text. The check-mark `Line` segments have no `clip` field at all
  (`LinePrimitive` doesn't support one), so they're skipped outright
  whenever the box is left-clipped, rather than left to bleed past the
  box's own clipped edge.
- Per-row state (`Checked`/`Unchecked`) comes from `GridState.checked_rows:
  HashSet<u64>`, keyed by **physical** row id (survives sort/filter,
  mirroring `set_cell`'s logical→physical translation via
  `model.logical_to_physical`) — never `Indeterminate` for a single row.
- The header cell's tri-state comes from `GridState::checkbox_header_state()`
  (rs-grid-core), scoped to `model.filtered_indices` when a filter is
  active, otherwise all rows.
- A checked row also gets a full-width background overlay
  (`Theme::checked_row_bg`, transparent = disabled), drawn in the main
  row loop right after the hover overlay — same "layer above alt-bg,
  below selection" ordering as `row_hover_bg`, keyed by the same
  physical-id lookup as the checkbox itself.

## Floating filter row

`builder.rs` renders the floating filter row (`model.show_filter_row`,
see `rs-grid-core/AGENTS.md`'s "Floating filter row" section) in a block
right after the header block closes (`if hh > 0.0 { ... }`), guarded
`if fh > 0.0` where `fh = model.effective_filter_row_height()`. It
reuses the header block's own `col_vx` closure for horizontal
scroll/pin sync — called once for the scrollable range, once more for
`0..pinned_count` with its own masking background rect, mirroring the
header's own pinned-band pattern. Per column: a bordered "input-look"
`RectPrimitive` (`t.bg` fill, `t.filter_row_input_border` border —
matches the column filter popup's own value `<input>` border look
rather than a plain grid-line, so the two read as the same design;
vertical margin is themed (`filter_row_input_margin_v`, top and
bottom, symmetric) while the horizontal inset reuses `t.cell_padding`
— the same distance a data cell's own text sits from the column edge
(`builder/cells.rs`), so the box's left/right edges line up with the
data cells' content below rather than an unrelated hardcoded gap —
narrowed on the right to keep the icon's own zone clear of the box
rather than overlapping it), a hover-background `RectPrimitive` behind
the icon
when `hovered_filter_row_icon_col == Some(ci)` (`build`'s 5th
parameter) — reuses the header menu icon's own
`header_menu_icon_hover_bg`/`header_menu_icon_radius` tokens rather
than new filter-icon-specific ones, so it reads as the same kind of
icon button, not a differently-styled one; sized like the menu icon's
own button box (`header_menu_icon_btn_h`, or `(fh - 12.0).max(8.0)`
when that's `0.0`) but against the filter row's own band instead of
the header's — a mini AG Grid-style "filter list" icon (three
centered, fully rounded `RectPrimitive` bars of decreasing width,
clipped to the cell; geometry from `filter_glyph_bars`, derived from
`header_filter_icon_size` and pixel-snapped — whole-pixel height/pitch,
even widths around an integer center — so it stays crisp at DPR 1.
Replaced an earlier funnel `PolygonPrimitive`) — reusing the
`header_filter_icon`/`header_filter_icon_active`
theme colors; this is the **only** place that draws this icon: the
column header itself has none, by design — see `rs-grid-web/AGENTS.md`'s
"Floating filter row" section for why), a small notification-style badge
`RectPrimitive` (a circle via `corner_radius = header_filter_icon_badge_r`)
overlapping the glyph's top-right corner when the column has an active
filter — on top of, not instead of, the glyph's own active-color swap,
so both cues fire together — and a `TextPrimitive` showing
`state.model.filters.get(&col.key)`'s raw value **only when
non-empty** — no placeholder text is drawn for an empty cell; the
empty box + funnel icon are the affordance, same as
`show_quick_filter_input`'s own placeholder-less transient overlay in
`rs-grid-web`. (An earlier version drew a `"Filter..."` hint via a now-
removed `Theme::filter_row_placeholder_text` field — deleted rather
than left dead once the hint was dropped, following this crate's
"delete over leave-dead" convention.) Three `Theme` fields back what's
left: `filter_row_height: f64` (mirrors `header_height`, pushed into
the model at mount/`set_theme` the same way), `filter_row_input_border:
Color`, and `filter_row_input_margin_v: f64` — all three follow the
standard "Adding a CSS variable" checklist in `rs-grid-web/AGENTS.md`
(add to `Theme` + all 3 constructors, wire both directions in
`css_vars.rs`).

Every `hh`-based clip/background/separator site elsewhere in
`builder.rs` that means "where does the *data* band start" (not the
header's own band) was extended to `hh + fh` (`data_top` locally) when
this shipped — see `rs-grid-core/AGENTS.md`'s classification list for
which `rs-grid-core` hit-test functions extend the same way.

## Footer bar (`builder/footer.rs`)

`footer::emit_footer` runs right after `emit_scrollbars`, so it paints over
any row that straddles the body's bottom edge. The frame is
`vp.height + footer_height` tall (`vp.height` is the scrollable body). Only
existing primitives are used. Left: total rows, selected rows (muted) and,
with pagination, the rows-per-page label + a `select-sm`-style box. Right:
the range label (right-aligned against the strip) and the page strip.

- **daisyUI is the visual reference**: the strip is a `join` of `btn btn-sm`
  — one rounded group (`footer_button_bg` fill, inner divider `Line`s, one
  outline), the current page a `footer_page_active_bg` segment, disabled
  prev/next in `footer_disabled_text`; the rows-per-page box is a
  `select-sm`; the selected count is a soft primary `badge`
  (`footer_badge_bg`/`_text`, plain muted text at 0 so the layout doesn't
  jump). The bar mirrors the header band (`footer_bg`/`footer_border`
  default to the header's values) and its controls use the grid background,
  like the filter row's input boxes. Everything is `Theme::footer_*`
  (`--rs-grid-footer-*`); `footer_height` is pushed into the model at
  mount/`set_theme` like `filter_row_height`.
- **Joined segments** (`push_segment`): a hover/active fill rounds only the
  group's outer corners — a rounded rect overshooting the inner side,
  clipped back to the segment, so translucent fills never overlap.
- **Text widths**: `SceneBuilder::text_measurer` (`TextMeasurer`, set by the
  host via `set_text_measurer`) gives real widths, so labels, badge and
  selector are spaced exactly. Without one (native tests, scene dumps) a
  per-character estimate is used — never assert exact x positions of
  left-hand items in native tests.
- **Hover**: `SceneBuilder::hovered_footer: Option<FooterAction>` (set by the
  host on pointer move) selects the control drawn with
  `footer_button_hover_bg`.
- **Narrow bars** drop items in order: range label, rows-per-page label,
  page numbers (strip becomes prev / current / next), selected badge.
- **Click targets are `FooterZone`s** (`frame.rs`): `SceneFrame::footer_zones`
  + `hit_footer`, each carrying a `FooterAction`
  (`FirstPage`/`PrevPage`/`NextPage`/`LastPage`/`GoToPage(p)`/`PageSizeMenu`).
  Only *enabled* controls get a zone, so `rs-grid-web` never recomputes this
  geometry. `footer_zones` is omitted from the serde output when empty, so
  footer-less frames (and MCP fixtures) serialize unchanged; the insta
  snapshots (Debug) gained a `footer_zones: []` line.
- With pagination the visible range from `visible_rows` is *page-local*; the
  builder shifts it by `page_start` right after deriving the sub-row offset,
  so every `ri` below indexes global data/selection/row numbers.

## Adding a primitive

1. Add the struct in `primitives.rs`
2. Add the variant in `ScenePrimitive`
3. Implement rendering in `rs-grid-render-canvas/src/renderer.rs`

## Useful commands

```sh
cargo test -p rs-grid-scene
cargo clippy -p rs-grid-scene -- -D warnings
cargo bench -p rs-grid-scene --bench scene_builder
cargo bench -p rs-grid-scene --bench scroll_frame
```
