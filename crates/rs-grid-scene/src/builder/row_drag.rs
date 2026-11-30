//! Row drag: the six-dot handle drawn in `ColumnDef::row_drag` columns and
//! the drag preview (dimmed source row, drop indicator, ghost).

use rs_grid_core::{
    model::GridModel, row_move::RowDropTarget, state::GridState,
};

use crate::{
    frame::{RowDragZone, SceneFrame},
    primitives::{
        LinePrimitive, RectPrimitive, ScenePrimitive, TextAlign, TextPrimitive,
    },
    theme::Theme,
};

/// Transient render-time hint for an in-progress row drag, set by the host
/// on [`SceneBuilder::row_drag`](super::SceneBuilder::row_drag) while the
/// pointer is down on a handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowDragHint {
    /// Physical index of the row being dragged.
    pub row: u64,
    /// Where it would land if dropped now (`None` = nowhere valid).
    pub target: Option<RowDropTarget>,
    /// Viewport-relative pointer position (positions the ghost).
    pub cursor_vx: f64,
    /// Viewport-relative pointer position (positions the ghost).
    pub cursor_vy: f64,
    /// The pointer is over a spot the row cannot be dropped on (its own
    /// descendant): the ghost is outlined with `row_drop_forbidden`.
    pub forbidden: bool,
}

/// Draw the row-drag handle (2 × 3 dots) at the start of the cell and
/// register its [`RowDragZone`] when rows can be moved. Returns the
/// `(x, width)` box left for the content after the handle.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_row_drag_handle(
    frame: &mut SceneFrame,
    model: &GridModel,
    ri: u64,
    cx: f64,
    ry: f64,
    width: f64,
    row_height: f64,
    clip: [f64; 4],
    t: &Theme,
) -> (f64, f64) {
    let slot_x = cx + t.cell_padding;
    let slot_w = t.row_drag_handle_width;
    let enabled = model.can_move_rows();
    let color = if enabled {
        t.row_drag_handle_color
    } else {
        t.row_drag_handle_disabled_color
    };
    let d = t.row_drag_dot_size;
    let pitch = d * 2.4;
    let mx = slot_x + slot_w / 2.0;
    let my = ry + row_height / 2.0;
    // 3 columns × 2 rows, like AG Grid's grip.
    for col in 0..3 {
        for row in 0..2 {
            let x = mx - pitch + col as f64 * pitch - d / 2.0;
            let y = my - pitch / 2.0 + row as f64 * pitch - d / 2.0;
            frame.push(ScenePrimitive::Rect(RectPrimitive {
                x,
                y,
                width: d,
                height: d,
                fill: color,
                stroke: None,
                stroke_width: 0.0,
                corner_radius: d / 2.0,
                clip: Some(clip),
            }));
        }
    }
    if enabled {
        let zx = slot_x.max(clip[0]);
        let zr = (slot_x + slot_w).min(clip[0] + clip[2]);
        let zy = ry.max(clip[1]);
        let zb = (ry + row_height).min(clip[1] + clip[3]);
        if zr > zx && zb > zy {
            frame.push_row_drag_zone(RowDragZone {
                row: ri,
                physical: model.logical_to_physical(ri),
                x: zx,
                y: zy,
                width: zr - zx,
                height: zb - zy,
            });
        }
    }
    // The content starts right after the handle; it keeps its own
    // `cell_padding`, so the handle sits between the cell edge's padding
    // and the content's.
    (cx + slot_w, (width - slot_w).max(0.0))
}

/// Screen top of display row `r` (inverse of `hit_test`'s mapping).
fn row_vy(state: &GridState, r: u64) -> f64 {
    state.model.row_top(r) - state.viewport.scroll_y
}

/// Draw the drag preview: the source row dimmed, the drop indicator (a
/// line between rows, or an outline around the row it would go inside)
/// and a ghost with the row's label following the pointer.
pub(super) fn emit_row_drag_preview(
    frame: &mut SceneFrame,
    state: &GridState,
    hint: &RowDragHint,
    t: &Theme,
    row_y_offsets: &std::collections::HashMap<u64, f64>,
    cells: &[(f64, f64)],
) {
    let model = &state.model;
    let vp = &state.viewport;
    let data_top = model.data_top();
    let rh = model.row_height;
    let rnw = model.effective_row_number_width();
    let in_body = |y: f64| y >= data_top - 0.5 && y <= vp.height + 0.5;

    // 1. Fade the source row (gutter number included) where it currently
    // is: a wash of the background color over it, like AG Grid's
    // semi-transparent dragged row.
    if let Some(src) = model.display_index_of(hint.row) {
        // Follows the row while it slides into place.
        let y = row_vy(state, src)
            + row_y_offsets.get(&hint.row).copied().unwrap_or(0.0);
        let top = y.max(data_top);
        let bottom = (y + rh).min(vp.height);
        if bottom > top {
            frame.push(ScenePrimitive::Rect(RectPrimitive {
                x: 0.0,
                y: top,
                width: vp.width,
                height: bottom - top,
                fill: t.drag_source_wash(),
                stroke: None,
                stroke_width: 0.0,
                corner_radius: 0.0,
                clip: None,
            }));
        }
    }

    // 2. Drop indicator.
    if let Some(target) = hint.target
        && let Some(tr) = model.display_index_of(target.target())
    {
        let tree_depth =
            |r: u64| model.tree_row_info(r).map_or(0, |info| info.depth);
        match target {
            RowDropTarget::Inside(_) => {
                // The target row looks selected: the selection fill over
                // the row and one selection border around the whole row
                // (`cells` = on-screen `(x, width)` per column).
                let y = row_vy(state, tr);
                let top = y.max(data_top);
                let bottom = (y + rh).min(vp.height);
                if bottom > top {
                    frame.push(ScenePrimitive::Rect(RectPrimitive {
                        x: rnw,
                        y: top,
                        width: (vp.width - rnw).max(0.0),
                        height: bottom - top,
                        fill: t.selection_fill,
                        stroke: None,
                        stroke_width: 0.0,
                        corner_radius: 0.0,
                        clip: None,
                    }));
                    // One box around the whole row (no inner column
                    // borders), to the end of the last column.
                    let x2 = cells
                        .iter()
                        .map(|&(cx, cw)| cx + cw)
                        .fold(rnw, f64::max)
                        .min(vp.width);
                    if x2 > rnw {
                        super::push_boundary_lines(
                            frame,
                            rnw,
                            top,
                            x2,
                            bottom,
                            t.selection_border,
                            1.0,
                        );
                    }
                }
            }
            _ => {
                let depth = tree_depth(tr);
                let line_row = match target {
                    RowDropTarget::Before(_) => tr,
                    // After a row = after its whole visible subtree.
                    _ => {
                        let mut last = tr;
                        let count = model.display_row_count();
                        while last + 1 < count && tree_depth(last + 1) > depth {
                            last += 1;
                        }
                        last + 1
                    }
                };
                let y = row_vy(state, line_row);
                if in_body(y) {
                    // Full width of the body, gutter to right edge.
                    let (x1, x2) = (rnw, vp.width);
                    frame.push(ScenePrimitive::Line(LinePrimitive {
                        x1,
                        y1: y,
                        x2,
                        y2: y,
                        color: t.row_drop_indicator,
                        width: t.row_drop_line_width,
                    }));
                }
            }
        }
    }

    // 3. Ghost with the row's label (from the tree column, else the handle
    // column, else the first column).
    let label_col = model
        .tree_column_index()
        .or_else(|| model.row_drag_column_index())
        .unwrap_or(0);
    let Some(col) = model.columns.get(label_col) else {
        return;
    };
    let label = model
        .display_index_of(hint.row)
        .and_then(|r| model.get_cell(r, &col.key))
        .or_else(|| model.data.get_cell(hint.row, &col.key))
        .unwrap_or_default();
    let ghost_w = col.width.min(vp.width);
    let ghost_h = rh;
    let ghost_x = (hint.cursor_vx + t.cell_padding)
        .min(vp.width - ghost_w)
        .max(0.0);
    let ghost_y = (hint.cursor_vy - ghost_h / 2.0)
        .min(vp.height - ghost_h)
        .max(0.0);
    frame.push(ScenePrimitive::Rect(RectPrimitive {
        x: ghost_x,
        y: ghost_y,
        width: ghost_w,
        height: ghost_h,
        fill: t.drag_ghost_bg,
        stroke: Some(if hint.forbidden {
            t.row_drop_forbidden
        } else {
            t.header_border
        }),
        stroke_width: if hint.forbidden {
            t.row_drop_line_width
        } else {
            t.drag_ghost_border_width
        },
        corner_radius: t.drag_ghost_radius,
        clip: None,
    }));
    frame.push(ScenePrimitive::Text(TextPrimitive {
        x: ghost_x + t.cell_padding,
        y: ghost_y + ghost_h * 0.5 + t.font_size * 0.35,
        text: label,
        color: t.drag_ghost_text,
        font_size: t.font_size,
        bold: false,
        italic: false,
        clip: Some([ghost_x, ghost_y, ghost_w, ghost_h]),
        align: TextAlign::Left,
        max_width: Some((ghost_w - 2.0 * t.cell_padding).max(0.0)),
    }));
}

#[cfg(test)]
mod tests {
    use rs_grid_core::{
        column::ColumnDef, commands::GridCommand, datasource::VecDataSource,
        model::GridModelBuilder, row::RowRecord, row_move::RowDropTarget,
        sort::SortDir, state::GridState,
    };

    use super::RowDragHint;
    use crate::{Theme, builder::SceneBuilder, primitives::ScenePrimitive};

    fn state() -> GridState {
        let rows = (0..4)
            .map(|i| {
                let mut r = RowRecord::new(i);
                r.set("name", format!("r{i}"));
                r
            })
            .collect();
        let model = GridModelBuilder::new(
            vec![ColumnDef::new("name", "Name", 150.0).with_row_drag()],
            Box::new(VecDataSource::new(rows)),
        )
        .row_height(30.0)
        .header_height(40.0)
        .build();
        GridState::new(model, 600.0, 400.0)
    }

    fn dots(
        frame: &crate::frame::SceneFrame,
        t: &Theme,
        enabled: bool,
    ) -> usize {
        let color = if enabled {
            t.row_drag_handle_color
        } else {
            t.row_drag_handle_disabled_color
        };
        frame
            .primitives
            .iter()
            .filter(|p| matches!(p, ScenePrimitive::Rect(r) if r.fill == color && r.width == t.row_drag_dot_size))
            .count()
    }

    #[test]
    fn handle_draws_six_dots_and_a_zone_per_row() {
        let s = state();
        let t = Theme::light();
        let frame = SceneBuilder::with_theme(1.0, t.clone())
            .build(&s, None, None, None, None);
        assert_eq!(dots(&frame, &t, true), 6 * 4);
        assert_eq!(frame.row_drag_zones.len(), 4);
        assert_eq!(frame.row_drag_zones[2].physical, 2);
        // Text starts after the handle slot.
        let text_x = frame
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(txt) if txt.text == "r0" => Some(txt.x),
                _ => None,
            })
            .expect("cell text");
        let rnw = s.model.effective_row_number_width();
        assert_eq!(text_x, rnw + t.row_drag_handle_width + t.cell_padding);
    }

    #[test]
    fn sorted_grid_greys_the_handle_and_has_no_zones() {
        let mut s = state();
        s.apply(GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Desc,
        });
        let t = Theme::light();
        let frame = SceneBuilder::with_theme(1.0, t.clone())
            .build(&s, None, None, None, None);
        assert_eq!(dots(&frame, &t, false), 6 * 4);
        assert!(frame.row_drag_zones.is_empty());
    }

    #[test]
    fn preview_draws_drop_line_and_ghost() {
        let s = state();
        let t = Theme::light();
        let mut b = SceneBuilder::with_theme(1.0, t.clone());
        b.row_drag = Some(RowDragHint {
            row: 0,
            target: Some(RowDropTarget::After(2)),
            cursor_vx: 100.0,
            cursor_vy: 125.0,
            forbidden: false,
        });
        let frame = b.build(&s, None, None, None, None);
        // Drop line under row 2: y = 40 + 3 × 30.
        assert!(frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Line(l)
                if l.color == t.row_drop_indicator && l.y1 == 130.0
        )));
        // Ghost carries the dragged row's label.
        assert!(frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Text(txt)
                if txt.text == "r0" && txt.color == t.drag_ghost_text
        )));
    }

    fn hint(target: Option<RowDropTarget>, forbidden: bool) -> RowDragHint {
        RowDragHint {
            row: 0,
            target,
            cursor_vx: 100.0,
            cursor_vy: 85.0,
            forbidden,
        }
    }

    #[test]
    fn preview_inside_highlights_the_whole_row_like_a_selection() {
        let s = state();
        let t = Theme::light();
        let mut b = SceneBuilder::with_theme(1.0, t.clone());
        b.row_drag = Some(hint(Some(RowDropTarget::Inside(1)), false));
        let frame = b.build(&s, None, None, None, None);
        let rnw = s.model.effective_row_number_width();
        // Selection fill over row 1 (y 70..100), gutter to right edge.
        assert!(frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Rect(r)
                if r.fill == t.selection_fill
                    && r.y == 70.0
                    && r.height == 30.0
                    && r.x == rnw
        )));
        // One selection-colored box around the whole row: 4 lines, none
        // between the columns.
        let border_lines = frame
            .primitives
            .iter()
            .filter(|p| {
                matches!(p, ScenePrimitive::Line(l) if l.color == t.selection_border)
            })
            .count();
        assert_eq!(border_lines, 4);
        // No drop line for an Inside target.
        assert!(!frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Line(l) if l.color == t.row_drop_indicator
                && l.width == t.row_drop_line_width
        )));
    }

    #[test]
    fn source_row_is_faded_with_the_drag_wash() {
        let s = state();
        let t = Theme::light();
        let mut b = SceneBuilder::with_theme(1.0, t.clone());
        b.row_drag = Some(hint(None, false));
        let frame = b.build(&s, None, None, None, None);
        // Row 0 spans y 40..70, across the whole width (gutter included).
        assert!(frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Rect(r)
                if r.fill == t.drag_source_wash() && r.y == 40.0 && r.x == 0.0
        )));
    }

    #[test]
    fn forbidden_drop_outlines_the_ghost_in_the_forbidden_color() {
        let s = state();
        let t = Theme::light();
        let mut b = SceneBuilder::with_theme(1.0, t.clone());
        b.row_drag = Some(hint(None, true));
        let frame = b.build(&s, None, None, None, None);
        assert!(frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Rect(r)
                if r.fill == t.drag_ghost_bg
                    && r.stroke == Some(t.row_drop_forbidden)
        )));
        b.row_drag = Some(hint(None, false));
        let frame = b.build(&s, None, None, None, None);
        assert!(!frame.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Rect(r) if r.stroke == Some(t.row_drop_forbidden)
        )));
    }

    /// Parent "p" (display 0, y 40..70) with one child "c" (display 1),
    /// expanded.
    fn tree_state() -> GridState {
        let mut p = RowRecord::new(0);
        p.set("name", "p");
        let mut c = RowRecord::new(1);
        c.set("name", "c").set_parent(Some(0));
        let model = GridModelBuilder::new(
            vec![ColumnDef::new("name", "Name", 150.0)],
            Box::new(VecDataSource::new(vec![p, c])),
        )
        .row_height(30.0)
        .header_height(40.0)
        .tree_data(true)
        .default_expanded_depth(rs_grid_core::tree::ExpandDepth::All)
        .build();
        GridState::new(model, 600.0, 400.0)
    }

    fn text_clip(
        frame: &crate::frame::SceneFrame,
        text: &str,
    ) -> Option<[f64; 4]> {
        frame.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(txt) if txt.text == text => txt.clip,
            _ => None,
        })
    }

    #[test]
    fn revealed_child_is_clipped_below_its_parent() {
        let s = tree_state();
        let t = Theme::light();
        let mut b = SceneBuilder::with_theme(1.0, t);
        b.row_reveal_under.insert(1, 0);

        // Half out from under the parent: drawn, clipped to y >= 70.
        b.row_y_offsets.insert(1, -15.0);
        let frame = b.build(&s, None, None, None, None);
        let clip = text_clip(&frame, "c").expect("child text drawn");
        assert_eq!(clip[1], 70.0);
        assert_eq!(clip[3], 15.0);

        // Still fully under the parent: not drawn at all.
        b.row_y_offsets.insert(1, -30.0);
        let frame = b.build(&s, None, None, None, None);
        assert!(text_clip(&frame, "c").is_none());
        // The parent itself is untouched.
        assert!(text_clip(&frame, "p").is_some());

        // Without the reveal entry the same offset paints over the parent.
        b.row_reveal_under.clear();
        let frame = b.build(&s, None, None, None, None);
        assert_eq!(text_clip(&frame, "c").expect("drawn")[1], 40.0);
    }
}
