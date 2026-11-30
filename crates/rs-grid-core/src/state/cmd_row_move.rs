use super::GridState;
use crate::{
    commands::{CommandOutput, GridCommand},
    row_move::{ResolvedMove, RowDropTarget},
    undo::UndoEntry,
};

impl GridState {
    pub(super) fn cmd_row_move(&mut self, cmd: GridCommand) -> CommandOutput {
        match cmd {
            GridCommand::MoveRow { row, target } => {
                if !self.model.can_move_rows() {
                    return CommandOutput::None;
                }
                let Some(mv) = self.model.resolve_row_move(row, target) else {
                    return CommandOutput::None;
                };
                let previous = self.apply_tracked_row_move(row, mv, |s| {
                    // Dropped inside a row: open it so the moved row
                    // stays visible.
                    if let RowDropTarget::Inside(t) = target
                        && s.model.tree.set_expanded(t, true)
                    {
                        s.model.tree.reflatten();
                    }
                });
                self.history.push(UndoEntry::MoveRow {
                    row,
                    index: previous.index,
                    parent_override: previous.parent_override,
                });
                CommandOutput::None
            }
            GridCommand::PreviewRowMove { row, target } => {
                if !self.model.can_move_rows() {
                    return CommandOutput::None;
                }
                let Some(mv) = self.model.resolve_row_move(row, target) else {
                    return CommandOutput::None;
                };
                let previous = self.apply_tracked_row_move(row, mv, |s| {
                    if let RowDropTarget::Inside(t) = target
                        && s.model.tree.set_expanded(t, true)
                    {
                        s.model.tree.reflatten();
                    }
                });
                if self.row_drag_origin.is_none_or(|(r, _)| r != row) {
                    self.row_drag_origin = Some((row, previous));
                }
                CommandOutput::None
            }
            GridCommand::CommitRowMove => {
                if let Some((row, origin)) = self.row_drag_origin.take()
                    && self.model.current_row_move_state(row) != origin
                {
                    self.model.bump_row_order_version();
                    self.history.push(UndoEntry::MoveRow {
                        row,
                        index: origin.index,
                        parent_override: origin.parent_override,
                    });
                }
                CommandOutput::None
            }
            GridCommand::CancelRowMove => {
                if let Some((row, origin)) = self.row_drag_origin.take() {
                    self.apply_tracked_row_move(row, origin, |_| {});
                }
                CommandOutput::None
            }
            _ => super::unreachable_cmd("cmd_row_move"),
        }
    }

    /// Apply a resolved move with the selection / edit following their
    /// rows, as for tree expansion changes. `after_rebuild` runs once the
    /// display list reflects the move (before the selection is restored).
    /// Returns the inverse move.
    pub(super) fn apply_tracked_row_move(
        &mut self,
        row: u64,
        mv: ResolvedMove,
        after_rebuild: impl FnOnce(&mut Self),
    ) -> ResolvedMove {
        let tracked = self.track_rows();
        let previous = self.model.apply_row_move(row, mv);
        after_rebuild(self);
        self.model.clamp_page();
        self.restore_rows(tracked);
        self.hovered_row = None;
        self.checked_row_anchor = None;
        self.checked_row_last_extend = None;
        self.sync_viewport_height();
        previous
    }

    /// The display row under viewport-y `vy` and the fractional position
    /// of `vy` inside it (`0.0` top … `1.0` bottom); above the first row /
    /// below the last clamp to them. `None` for an empty page.
    fn row_under_pointer(&self, vy: f64) -> Option<(u64, f64)> {
        let (start, end) = self.model.page_window();
        if start >= end {
            return None;
        }
        let rh = self.model.row_height;
        if rh <= 0.0 {
            return None;
        }
        // Inverse of the scene layout: screen top of display row `r` is
        // `row_top(r) - scroll_y`.
        let rel = vy + self.viewport.scroll_y - self.model.data_top();
        Some(if rel < 0.0 {
            (start, 0.0)
        } else {
            let local = (rel / rh).floor();
            let r = start.saturating_add(local as u64);
            if r >= end {
                (end - 1, 1.0)
            } else {
                (r, (rel - local * rh) / rh)
            }
        })
    }

    /// Whether the pointer at viewport-y `vy` is over a row that `row`
    /// cannot be dropped on because it is one of its own descendants
    /// (a parent cannot go inside its own subtree) — the host shows a
    /// "not allowed" cue. `false` when moves are disabled or over `row`
    /// itself.
    pub fn row_drop_forbidden(&self, row: u64, vy: f64) -> bool {
        if !self.model.can_move_rows() || !self.model.tree.is_active() {
            return false;
        }
        let Some((display, _)) = self.row_under_pointer(vy) else {
            return false;
        };
        let mut cur = self.model.logical_to_physical(display);
        if cur == row {
            return false;
        }
        // Walk up the (effective) parents; the chain is finite because the
        // tree is acyclic.
        while let Some(p) = self.model.effective_parent(cur) {
            if p == row {
                return true;
            }
            cur = p;
        }
        false
    }

    /// Where a row being dragged would land for a pointer at viewport-y
    /// `vy`, or `None` when nothing would happen there (moves disabled,
    /// onto itself, into its own subtree, or a no-op).
    ///
    /// The pointer's row is split into zones: upper half = `Before`, lower
    /// half = `After` in a flat grid. In tree mode the upper quarter is
    /// `Before`, the lower quarter `After` (or `Inside` when the row is an
    /// expanded parent — the line then sits above its first child), and
    /// the middle `Inside` (collapsed parents and leaves included). Above
    /// the first row means `Before` it, below the last row `After` it.
    ///
    /// The web layer previews `Inside` by outlining the target row rather
    /// than moving the row live (which would hide it under a collapsed
    /// target), and commits it as a [`GridCommand::MoveRow`].
    pub fn row_drop_target(&self, row: u64, vy: f64) -> Option<RowDropTarget> {
        if !self.model.can_move_rows() {
            return None;
        }
        let (display, frac) = self.row_under_pointer(vy)?;
        let over = self.model.logical_to_physical(display);
        let target = match self.model.tree_row_info(display) {
            Some(info) => {
                if frac < 0.25 {
                    RowDropTarget::Before(over)
                } else if frac > 0.75 && !(info.has_children && info.expanded) {
                    RowDropTarget::After(over)
                } else {
                    RowDropTarget::Inside(over)
                }
            }
            None if frac < 0.5 => RowDropTarget::Before(over),
            None => RowDropTarget::After(over),
        };
        self.model.resolve_row_move(row, target).map(|_| target)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        column::ColumnDef, commands::GridCommand, datasource::VecDataSource,
        filter::FilterCondition, model::GridModelBuilder, row::RowRecord,
        row_move::RowDropTarget, selection::CellCoord, sort::SortDir,
        state::GridState, tree::ExpandDepth,
    };

    fn flat() -> GridState {
        let rows = ["a", "b", "c", "d"]
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let mut r = RowRecord::new(i as u64);
                r.set("name", *n);
                r
            })
            .collect();
        let model = GridModelBuilder::new(
            vec![ColumnDef::new("name", "Name", 100.0).with_row_drag()],
            Box::new(VecDataSource::new(rows)),
        )
        .row_height(30.0)
        .header_height(40.0)
        .build();
        GridState::new(model, 800.0, 600.0)
    }

    /// ```text
    /// 0 A            4 B
    /// ├─ 1 A1        └─ 5 B1
    /// │  └─ 2 A1a
    /// └─ 3 A2
    /// ```
    fn tree() -> GridState {
        let spec: [(&str, Option<u64>); 6] = [
            ("A", None),
            ("A1", Some(0)),
            ("A1a", Some(1)),
            ("A2", Some(0)),
            ("B", None),
            ("B1", Some(4)),
        ];
        let rows = spec
            .iter()
            .enumerate()
            .map(|(i, (n, p))| {
                let mut r = RowRecord::new(i as u64);
                r.set("name", *n).set_parent(*p);
                r
            })
            .collect();
        let model = GridModelBuilder::new(
            vec![ColumnDef::new("name", "Name", 100.0).with_row_drag()],
            Box::new(VecDataSource::new(rows)),
        )
        .row_height(30.0)
        .header_height(40.0)
        .tree_data(true)
        .default_expanded_depth(ExpandDepth::All)
        .build();
        GridState::new(model, 800.0, 600.0)
    }

    fn names(s: &GridState) -> Vec<String> {
        (0..s.model.display_row_count())
            .map(|r| s.model.get_cell(r, "name").unwrap_or_default())
            .collect()
    }

    fn mv(s: &mut GridState, row: u64, target: RowDropTarget) {
        s.apply(GridCommand::MoveRow { row, target });
    }

    #[test]
    fn move_before_and_after_in_a_flat_grid() {
        let mut s = flat();
        mv(&mut s, 3, RowDropTarget::Before(0));
        assert_eq!(names(&s), ["d", "a", "b", "c"]);
        mv(&mut s, 3, RowDropTarget::After(2));
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        assert_eq!(s.model.manual_order(), Some(&[0, 1, 2, 3][..]));
        assert_eq!(s.model.row_order_version(), 2);
    }

    #[test]
    fn invalid_and_no_op_moves_are_ignored() {
        let mut s = flat();
        mv(&mut s, 1, RowDropTarget::After(0)); // already there
        mv(&mut s, 1, RowDropTarget::Before(1)); // onto itself
        mv(&mut s, 1, RowDropTarget::Inside(0)); // no tree
        mv(&mut s, 9, RowDropTarget::Before(0)); // unknown row
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        assert_eq!(s.model.row_order_version(), 0);
    }

    #[test]
    fn undo_redo_a_move() {
        let mut s = flat();
        mv(&mut s, 0, RowDropTarget::After(3));
        assert_eq!(names(&s), ["b", "c", "d", "a"]);
        s.apply(GridCommand::Undo);
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        s.apply(GridCommand::Redo);
        assert_eq!(names(&s), ["b", "c", "d", "a"]);
    }

    #[test]
    fn selection_follows_the_moved_row() {
        let mut s = flat();
        s.apply(GridCommand::SelectCell(CellCoord { row: 0, col: 0 }));
        mv(&mut s, 0, RowDropTarget::After(3));
        assert_eq!(s.selection.focus.clone().expect("focus").row, 3);
    }

    #[test]
    fn moves_are_disabled_while_sorted_or_filtered() {
        let mut s = flat();
        s.apply(GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Desc,
        });
        mv(&mut s, 0, RowDropTarget::After(3));
        assert!(s.row_drop_target(0, 200.0).is_none());
        s.apply(GridCommand::ClearSort);
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
        });
        assert!(!s.model.can_move_rows());
    }

    #[test]
    fn manual_order_survives_sort_and_filter() {
        let mut s = flat();
        mv(&mut s, 3, RowDropTarget::Before(0));
        s.apply(GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Asc,
        });
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        s.apply(GridCommand::ClearSort);
        assert_eq!(names(&s), ["d", "a", "b", "c"]);
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("d"),
        });
        assert_eq!(names(&s), ["d"]);
        s.apply(GridCommand::ClearAllFilters);
        assert_eq!(names(&s), ["d", "a", "b", "c"]);
    }

    #[test]
    fn drop_target_zones_in_a_flat_grid() {
        let s = flat();
        // Header 40, rows 30: row 2 ("c") spans 100..130.
        assert_eq!(s.row_drop_target(0, 105.0), Some(RowDropTarget::Before(2)));
        assert_eq!(s.row_drop_target(0, 125.0), Some(RowDropTarget::After(2)));
        // Below the last row → after it.
        assert_eq!(s.row_drop_target(0, 500.0), Some(RowDropTarget::After(3)));
        // Above the first row: a no-op for row 0 itself.
        assert_eq!(s.row_drop_target(0, 10.0), None);
        assert_eq!(s.row_drop_target(1, 10.0), Some(RowDropTarget::Before(0)));
    }

    #[test]
    fn tree_move_among_siblings_keeps_the_subtree() {
        let mut s = tree();
        // A2 before A1: A1's child follows A1.
        mv(&mut s, 3, RowDropTarget::Before(1));
        assert_eq!(names(&s), ["A", "A2", "A1", "A1a", "B", "B1"]);
        // B before A.
        mv(&mut s, 4, RowDropTarget::Before(0));
        assert_eq!(names(&s), ["B", "B1", "A", "A2", "A1", "A1a"]);
    }

    #[test]
    fn tree_reparent_inside_and_beside() {
        let mut s = tree();
        // A1 (with its child) into B, as first child.
        mv(&mut s, 1, RowDropTarget::Inside(4));
        assert_eq!(names(&s), ["A", "A2", "B", "A1", "A1a", "B1"]);
        assert_eq!(s.model.effective_parent(1), Some(4));
        // B1 after A: becomes a root.
        mv(&mut s, 5, RowDropTarget::After(0));
        assert_eq!(names(&s), ["A", "A2", "B1", "B", "A1", "A1a"]);
        assert_eq!(s.model.effective_parent(5), None);
        // Undo both.
        s.apply(GridCommand::Undo);
        s.apply(GridCommand::Undo);
        assert_eq!(names(&s), ["A", "A1", "A1a", "A2", "B", "B1"]);
        assert_eq!(s.model.effective_parent(1), Some(0));
    }

    #[test]
    fn tree_cannot_drop_into_own_subtree() {
        let mut s = tree();
        mv(&mut s, 0, RowDropTarget::Inside(2));
        mv(&mut s, 0, RowDropTarget::After(1));
        assert_eq!(names(&s), ["A", "A1", "A1a", "A2", "B", "B1"]);
    }

    #[test]
    fn drop_forbidden_only_over_own_descendants() {
        let s = tree();
        // Row 0 ("A") over its children A1 (display 1: 70..100) and A1a.
        assert!(s.row_drop_forbidden(0, 80.0));
        assert!(s.row_drop_forbidden(0, 110.0));
        // Over itself, a sibling subtree, or an unrelated row: fine.
        assert!(!s.row_drop_forbidden(0, 50.0));
        assert!(!s.row_drop_forbidden(0, 170.0));
        // A1 over its child A1a, but not over its parent A.
        assert!(s.row_drop_forbidden(1, 110.0));
        assert!(!s.row_drop_forbidden(1, 50.0));
        // Flat grids have no hierarchy.
        assert!(!flat().row_drop_forbidden(0, 80.0));
    }

    #[test]
    fn collapsed_parent_middle_is_inside() {
        let mut s = tree();
        s.apply(GridCommand::CollapseAll);
        // Display: A (40..70), B (70..100), both collapsed parents.
        assert_eq!(s.row_drop_target(0, 85.0), Some(RowDropTarget::Inside(4)));
        assert_eq!(s.row_drop_target(0, 97.0), Some(RowDropTarget::After(4)));
    }

    #[test]
    fn tree_drop_inside_expands_a_collapsed_target() {
        let mut s = tree();
        s.apply(GridCommand::CollapseAll);
        assert_eq!(names(&s), ["A", "B"]);
        mv(&mut s, 0, RowDropTarget::Inside(4));
        assert!(s.model.tree.is_expanded(4));
        assert_eq!(names(&s)[..2], ["B", "A"]);
    }

    #[test]
    fn tree_drop_target_zones() {
        let s = tree();
        // Row 4 = "B" (display 4) spans 160..190; B is an expanded parent.
        assert_eq!(s.row_drop_target(3, 162.0), Some(RowDropTarget::Before(4)));
        assert_eq!(s.row_drop_target(3, 175.0), Some(RowDropTarget::Inside(4)));
        // Lower quarter of an expanded parent still means Inside.
        assert_eq!(s.row_drop_target(3, 188.0), Some(RowDropTarget::Inside(4)));
        // Lower quarter of a leaf ("B1", display 5: 190..220) → After.
        assert_eq!(s.row_drop_target(3, 218.0), Some(RowDropTarget::After(5)));
    }
}

#[cfg(test)]
mod live_drag_tests {
    use crate::{
        column::ColumnDef, commands::GridCommand, datasource::VecDataSource,
        model::GridModelBuilder, row::RowRecord, row_move::RowDropTarget,
        state::GridState,
    };

    fn state() -> GridState {
        let rows = ["a", "b", "c", "d"]
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let mut r = RowRecord::new(i as u64);
                r.set("name", *n);
                r
            })
            .collect();
        let m = GridModelBuilder::new(
            vec![ColumnDef::new("name", "Name", 100.0)],
            Box::new(VecDataSource::new(rows)),
        )
        .build();
        GridState::new(m, 800.0, 600.0)
    }

    fn names(s: &GridState) -> Vec<String> {
        (0..s.model.display_row_count())
            .map(|r| s.model.get_cell(r, "name").unwrap_or_default())
            .collect()
    }

    #[test]
    fn preview_moves_live_and_commit_is_one_undo() {
        let mut s = state();
        s.apply(GridCommand::PreviewRowMove {
            row: 0,
            target: RowDropTarget::After(1),
        });
        s.apply(GridCommand::PreviewRowMove {
            row: 0,
            target: RowDropTarget::After(2),
        });
        assert_eq!(names(&s), ["b", "c", "a", "d"]);
        let v = s.model.row_order_version();
        s.apply(GridCommand::CommitRowMove);
        assert_eq!(s.model.row_order_version(), v + 1);
        s.apply(GridCommand::Undo);
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
    }

    #[test]
    fn cancel_restores_and_returning_home_records_nothing() {
        let mut s = state();
        s.apply(GridCommand::PreviewRowMove {
            row: 3,
            target: RowDropTarget::Before(0),
        });
        s.apply(GridCommand::CancelRowMove);
        assert_eq!(names(&s), ["a", "b", "c", "d"]);
        s.apply(GridCommand::PreviewRowMove {
            row: 3,
            target: RowDropTarget::Before(0),
        });
        s.apply(GridCommand::PreviewRowMove {
            row: 3,
            target: RowDropTarget::After(2),
        });
        let v = s.model.row_order_version();
        s.apply(GridCommand::CommitRowMove);
        assert_eq!(s.model.row_order_version(), v, "no net change");
    }
}
