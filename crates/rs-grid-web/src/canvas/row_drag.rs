//! Row drag (move rows): handle hit-test, drag preview, drop.
//!
//! The core owns the semantics (`GridState::row_drop_target`,
//! `GridCommand::MoveRow`); this module only tracks the gesture and feeds
//! the scene builder's `row_drag` hint.

use rs_grid_core::commands::GridCommand;
use rs_grid_scene::builder::RowDragHint;

use super::{ActiveDrag, GridCanvas};

impl GridCanvas {
    /// The row-drag handle under `(vx, vy)`, from the last frame, as the
    /// physical row index.
    pub(super) fn hit_row_drag(&self, vx: f64, vy: f64) -> Option<u64> {
        self.0
            .last_frame
            .borrow()
            .as_ref()
            .and_then(|f| f.hit_row_drag(vx, vy))
            .map(|z| z.physical)
    }

    /// Start dragging `row` (physical) from a handle mousedown.
    pub(super) fn start_row_drag(&self, row: u64, vx: f64, vy: f64) {
        *self.0.drag.borrow_mut() = Some(ActiveDrag::RowMove { row });
        self.0.builder.borrow_mut().row_drag = Some(RowDragHint {
            row,
            target: None,
            cursor_vx: vx,
            cursor_vy: vy,
            forbidden: false,
        });
        self.set_cursor("grabbing");
        self.render();
    }

    /// Pointer moved during a row drag: the rows stay where they are; the
    /// preview only shows where the row would land (the drop line on that
    /// boundary, or the target row highlighted for a drop inside it). The
    /// move itself happens on release (`finish_row_drag`).
    pub(super) fn update_row_drag(&self, row: u64, vx: f64, vy: f64) {
        let (target, forbidden) = {
            let s = self.0.state.borrow();
            (s.row_drop_target(row, vy), s.row_drop_forbidden(row, vy))
        };
        self.0.builder.borrow_mut().row_drag = Some(RowDragHint {
            row,
            target,
            cursor_vx: vx,
            cursor_vy: vy,
            forbidden,
        });
        self.set_cursor(if forbidden { "not-allowed" } else { "grabbing" });
        self.render();
    }

    /// `(physical, display)` of the rows around the viewport.
    pub(super) fn visible_row_snapshot(&self) -> Vec<(u64, u64)> {
        let s = self.0.state.borrow();
        let m = &s.model;
        let (start, end) = m.page_window();
        let rh = m.row_height.max(1.0);
        let first = start
            + ((s.viewport.scroll_y.max(0.0) / rh) as u64).saturating_sub(2);
        let count = ((s.viewport.height / rh) as u64) + 8;
        (first..first.saturating_add(count).min(end))
            .map(|d| (m.logical_to_physical(d), d))
            .collect()
    }

    /// Make the rows slide into their new slots after a command changed
    /// the display order (row move, tree expand / collapse): each row that
    /// jumped gets an offset equal to the distance it jumped, which
    /// `step_row_animation` decays to zero — the row counterpart of the
    /// column-drag animation. Rows that just appeared (children of a row
    /// that was expanded) slide down as one block out from under their
    /// nearest visible ancestor (same offset as the rows below them, so
    /// they never overlap), clipped to below it by the scene
    /// (`row_reveal_under`).
    /// `before` is [`Self::visible_row_snapshot`] taken before the command.
    pub(super) fn start_row_slide(&self, before: Vec<(u64, u64)>) {
        let after = self.visible_row_snapshot();
        let state = self.0.state.borrow();
        let rh = state.model.row_height;
        let old_pos: std::collections::HashMap<u64, u64> =
            before.into_iter().collect();
        let mut anim = self.0.row_anim.borrow_mut();
        let mut reveal = std::collections::HashMap::new();
        // Newly visible rows, grouped by the visible ancestor they come
        // out of.
        let mut revealed: std::collections::HashMap<u64, u64> =
            std::collections::HashMap::new();
        for &(physical, new_d) in &after {
            match old_pos.get(&physical) {
                Some(&old_d) => {
                    if old_d != new_d {
                        *anim.entry(physical).or_insert(0.0) +=
                            (old_d as f64 - new_d as f64) * rh;
                    }
                }
                None => {
                    let mut cur = state.model.tree.parent(physical);
                    while let Some(a) = cur {
                        if old_pos.contains_key(&a) {
                            reveal.insert(physical, a);
                            *revealed.entry(a).or_insert(0) += 1;
                            break;
                        }
                        cur = state.model.tree.parent(a);
                    }
                }
            }
        }
        // Each revealed block starts its own height higher, i.e. tucked
        // under its ancestor, and moves with the rows below it.
        for (&physical, &a) in &reveal {
            let k = revealed.get(&a).copied().unwrap_or(0) as f64;
            *anim.entry(physical).or_insert(0.0) -= k * rh;
        }
        let mut under = self.0.builder.borrow_mut();
        under.row_reveal_under.extend(reveal);
    }

    /// One animation frame of the icon-button hover fade: ease each
    /// currently hovered button's opacity toward 1 and every other one
    /// toward 0 (same smoothing factor as the other transitions), then hand
    /// the map to the scene builder. Returns `true` while any is still
    /// moving.
    pub(super) fn step_hover_animation(&self) -> bool {
        use rs_grid_scene::builder::HoverKey;

        let mut current: Vec<HoverKey> = Vec::new();
        if let Some(c) = *self.0.hovered_menu_col.borrow() {
            current.push(HoverKey::Menu(c));
        }
        if let Some(c) = *self.0.hovered_filter_row_icon_col.borrow() {
            current.push(HoverKey::FilterIcon(c));
        }
        if let Some(p) = self.0.builder.borrow().hovered_tree_toggle {
            current.push(HoverKey::Tree(p));
        }
        let alpha = self.0.builder.borrow().theme.drag_anim_alpha;
        let mut anim = self.0.hover_anim.borrow_mut();
        for k in &current {
            anim.entry(*k).or_insert(0.0);
        }
        let mut moving = false;
        anim.retain(|k, v| {
            let target = if current.contains(k) { 1.0 } else { 0.0 };
            *v += (target - *v) * alpha;
            if (target - *v).abs() < 0.02 {
                *v = target;
            } else {
                moving = true;
            }
            *v > 0.0 || target > 0.0
        });
        self.0.builder.borrow_mut().hover_fade = anim.clone();
        moving
    }

    /// One animation frame: decay the row offsets (same smoothing factor
    /// as the column drag, `Theme::drag_anim_alpha`) and hand them to the
    /// scene builder. Returns `true` while rows are still sliding.
    pub(super) fn step_row_animation(&self) -> bool {
        let alpha = self.0.builder.borrow().theme.drag_anim_alpha;
        let mut anim = self.0.row_anim.borrow_mut();
        let active = !anim.is_empty();
        anim.retain(|_, off| {
            *off -= *off * alpha;
            off.abs() >= 0.5
        });
        let mut b = self.0.builder.borrow_mut();
        b.row_reveal_under.retain(|r, _| anim.contains_key(r));
        b.row_y_offsets = anim.clone();
        active
    }

    /// Drop: keep the previewed position as one undoable move.
    pub(super) fn finish_row_drag(&self, row: u64) {
        let hint = self.0.builder.borrow_mut().row_drag.take();
        match hint.and_then(|h| h.target) {
            // One undoable move; the rows then slide into place (a
            // collapsed target of a drop inside expands).
            Some(target) => self.dispatch(GridCommand::MoveRow { row, target }),
            None => self.render(),
        }
    }

    /// Abort a row drag (Escape): nothing moves.
    pub(super) fn cancel_row_drag(&self) -> bool {
        let is_row_drag =
            matches!(*self.0.drag.borrow(), Some(ActiveDrag::RowMove { .. }));
        if !is_row_drag {
            return false;
        }
        self.stop_cell_drag_scroll();
        *self.0.drag.borrow_mut() = None;
        self.0.builder.borrow_mut().row_drag = None;
        self.render();
        self.set_cursor("default");
        true
    }
}
