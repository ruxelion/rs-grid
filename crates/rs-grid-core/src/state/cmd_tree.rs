use super::GridState;
use crate::{
    commands::{CommandOutput, GridCommand},
    tree::{TreeKey, TreeState},
};

/// Selection and edit rows captured as physical indices before the display
/// list changes (tree expansion, row move), so they can follow their rows
/// afterwards.
pub(super) struct TrackedRows {
    anchor: Option<u64>,
    focus: Option<u64>,
    /// The selection spans every display row (a column selection): keep
    /// it spanning every row instead of pinning it to two physical rows.
    full_column: bool,
    edit: Option<u64>,
}

impl GridState {
    pub(super) fn cmd_tree(&mut self, cmd: GridCommand) -> CommandOutput {
        match cmd {
            GridCommand::SetTreeData(enabled) => {
                if self.model.tree.enabled == enabled {
                    return CommandOutput::None;
                }
                self.model.tree.enabled = enabled;
                // Recomputes the filter, rebuilds (or drops) the tree and
                // re-clamps the page.
                self.model.apply_filter();
                // Every display index changes meaning — same precedent as
                // a filter change.
                self.selection.clear();
                self.hovered_row = None;
                self.checked_row_anchor = None;
                self.checked_row_last_extend = None;
                self.viewport.scroll_y = 0.0;
                self.sync_viewport_height();
                CommandOutput::None
            }
            GridCommand::ToggleRowExpanded(row) => self
                .change_expansion(|t| t.set_expanded(row, !t.is_expanded(row))),
            GridCommand::SetRowExpanded { row, expanded } => {
                self.change_expansion(|t| t.set_expanded(row, expanded))
            }
            GridCommand::ExpandAll => self.change_expansion(|t| {
                t.expand_all();
                true
            }),
            GridCommand::CollapseAll => self.change_expansion(|t| {
                t.collapse_all();
                true
            }),
            _ => super::unreachable_cmd("cmd_tree"),
        }
    }

    /// Resolve a tree keyboard intent on the focused cell to the command
    /// to dispatch, or `None` when the key should keep its usual meaning
    /// (e.g. Arrow Right on a leaf still moves to the next column).
    ///
    /// Only acts on a single-cell selection in the tree column:
    /// - [`TreeKey::Expand`] expands a collapsed parent;
    /// - [`TreeKey::Collapse`] collapses an expanded parent, otherwise moves
    ///   the selection to the parent row;
    /// - [`TreeKey::Toggle`] toggles a parent.
    pub fn tree_key_command(&self, key: TreeKey) -> Option<GridCommand> {
        let tree_col = self.model.tree_column_index()?;
        let anchor = self.selection.anchor.as_ref()?;
        let focus = self.selection.focus.as_ref()?;
        if anchor != focus || focus.col != tree_col {
            return None;
        }
        let info = self.model.tree_row_info(focus.row)?;
        match key {
            TreeKey::Expand => (info.has_children && !info.expanded).then_some(
                GridCommand::SetRowExpanded {
                    row: info.physical,
                    expanded: true,
                },
            ),
            TreeKey::Toggle => info
                .has_children
                .then_some(GridCommand::ToggleRowExpanded(info.physical)),
            TreeKey::Collapse => {
                if info.has_children && info.expanded {
                    return Some(GridCommand::SetRowExpanded {
                        row: info.physical,
                        expanded: false,
                    });
                }
                let parent = self.model.tree.parent(info.physical)?;
                let target = self.model.tree.display_index(parent)?;
                Some(GridCommand::MoveSelection {
                    delta_row: target as i64 - focus.row as i64,
                    delta_col: 0,
                    extend: false,
                })
            }
        }
    }

    /// Apply an expansion change and re-derive everything that depends on
    /// the display list. `change` returns `false` when nothing changed.
    fn change_expansion(
        &mut self,
        change: impl FnOnce(&mut TreeState) -> bool,
    ) -> CommandOutput {
        if !self.model.tree.is_active() {
            return CommandOutput::None;
        }
        let tracked = self.track_rows();
        if !change(&mut self.model.tree) {
            return CommandOutput::None;
        }
        self.model.tree.reflatten();
        self.model.clamp_page();
        self.restore_rows(tracked);
        self.hovered_row = None;
        // A shift+click checkbox gesture is anchored to display indices
        // that no longer mean the same rows.
        self.checked_row_anchor = None;
        self.checked_row_last_extend = None;
        // The content height changed: re-clamp the scroll offsets.
        self.sync_viewport_height();
        CommandOutput::None
    }

    pub(super) fn track_rows(&self) -> TrackedRows {
        let count = self.model.display_row_count();
        let physical = |row: u64| {
            (row < count).then(|| self.model.logical_to_physical(row))
        };
        let anchor = self.selection.anchor.as_ref();
        let focus = self.selection.focus.as_ref();
        let full_column = count > 1
            && matches!(
                (anchor, focus),
                (Some(a), Some(f)) if a.row == 0 && f.row == count - 1
            );
        TrackedRows {
            anchor: anchor.and_then(|c| physical(c.row)),
            focus: focus.and_then(|c| physical(c.row)),
            full_column,
            edit: self.edit.as_ref().and_then(|e| physical(e.row)),
        }
    }

    /// Display index of `physical`, or of its nearest visible ancestor
    /// when it is hidden under a collapsed row.
    fn visible_row_for(&self, physical: u64) -> u64 {
        let mut cur = Some(physical);
        while let Some(row) = cur {
            if let Some(i) = self.model.display_index_of(row) {
                return i;
            }
            cur = self.model.tree.parent(row);
        }
        0
    }

    pub(super) fn restore_rows(&mut self, tracked: TrackedRows) {
        if tracked.full_column {
            let last = self.model.display_row_count().saturating_sub(1);
            if let Some(a) = self.selection.anchor.as_mut() {
                a.row = 0;
            }
            if let Some(f) = self.selection.focus.as_mut() {
                f.row = last;
            }
        } else {
            if let Some(p) = tracked.anchor {
                let row = self.visible_row_for(p);
                if let Some(a) = self.selection.anchor.as_mut() {
                    a.row = row;
                }
            }
            if let Some(p) = tracked.focus {
                let row = self.visible_row_for(p);
                if let Some(f) = self.selection.focus.as_mut() {
                    f.row = row;
                }
            }
        }
        if let Some(p) = tracked.edit {
            match self.model.display_index_of(p) {
                Some(row) => {
                    if let Some(e) = self.edit.as_mut() {
                        e.row = row;
                    }
                }
                // The edited row is now hidden: drop the edit session.
                None => self.edit = None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        column::ColumnDef,
        commands::GridCommand,
        datasource::VecDataSource,
        filter::{FilterCondition, FilterOp},
        model::{GridModel, GridModelBuilder},
        row::RowRecord,
        selection::CellCoord,
        sort::SortDir,
        state::GridState,
        tree::{ExpandDepth, TreeKey},
    };

    /// Same 3-level shape as the `tree` module tests:
    ///
    /// ```text
    /// 0 A            5 B
    /// ├─ 1 A1        └─ 6 B1
    /// │  ├─ 2 A1a       └─ 7 B1a
    /// │  └─ 3 A1b
    /// └─ 4 A2
    /// ```
    fn rows() -> Vec<RowRecord> {
        let spec: [(&str, Option<u64>, &str); 8] = [
            ("A", None, "3"),
            ("A1", Some(0), "2"),
            ("A1a", Some(1), "9"),
            ("A1b", Some(1), "1"),
            ("A2", Some(0), "1"),
            ("B", None, "1"),
            ("B1", Some(5), "5"),
            ("B1a", Some(6), "4"),
        ];
        spec.iter()
            .enumerate()
            .map(|(i, (name, parent, v))| {
                let mut r = RowRecord::new(i as u64);
                r.set("name", *name).set("v", *v).set_parent(*parent);
                r
            })
            .collect()
    }

    fn model(depth: ExpandDepth) -> GridModel {
        GridModelBuilder::new(
            vec![
                ColumnDef::new("name", "Name", 120.0),
                ColumnDef::new("v", "V", 80.0),
            ],
            Box::new(VecDataSource::new(rows())),
        )
        .tree_data(true)
        .default_expanded_depth(depth)
        .build()
    }

    fn state(depth: ExpandDepth) -> GridState {
        GridState::new(model(depth), 800.0, 600.0)
    }

    fn names(s: &GridState) -> Vec<String> {
        (0..s.model.display_row_count())
            .map(|r| s.model.get_cell(r, "name").unwrap_or_default())
            .collect()
    }

    #[test]
    fn collapsed_by_default_shows_roots() {
        let s = state(ExpandDepth::None);
        assert_eq!(names(&s), ["A", "B"]);
        assert_eq!(s.model.tree_column_index(), Some(0));
    }

    #[test]
    fn toggle_expands_then_collapses() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::ToggleRowExpanded(0));
        assert_eq!(names(&s), ["A", "A1", "A2", "B"]);
        s.apply(GridCommand::ToggleRowExpanded(0));
        assert_eq!(names(&s), ["A", "B"]);
    }

    #[test]
    fn toggle_on_a_leaf_is_a_no_op() {
        let mut s = state(ExpandDepth::All);
        s.apply(GridCommand::ToggleRowExpanded(4));
        assert_eq!(names(&s).len(), 8);
    }

    #[test]
    fn expand_all_collapse_all() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::ExpandAll);
        assert_eq!(
            names(&s),
            ["A", "A1", "A1a", "A1b", "A2", "B", "B1", "B1a"]
        );
        s.apply(GridCommand::CollapseAll);
        assert_eq!(names(&s), ["A", "B"]);
    }

    #[test]
    fn sort_is_applied_within_each_level() {
        let mut s = state(ExpandDepth::All);
        s.apply(GridCommand::SetSort {
            col_key: "v".into(),
            dir: SortDir::Asc,
        });
        // Roots by v: B(1) < A(3); A's children: A2(1) < A1(2); A1's:
        // A1b(1) < A1a(9).
        assert_eq!(
            names(&s),
            ["B", "B1", "B1a", "A", "A2", "A1", "A1b", "A1a"]
        );
        s.apply(GridCommand::ClearSort);
        assert_eq!(names(&s)[0], "A");
    }

    #[test]
    fn filter_keeps_ancestors_and_expands_them() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition {
                op: FilterOp::Equals,
                value: "A1b".into(),
            },
        });
        assert_eq!(names(&s), ["A", "A1", "A1b"]);
        s.apply(GridCommand::ClearAllFilters);
        // The user's collapsed state comes back.
        assert_eq!(names(&s), ["A", "B"]);
    }

    #[test]
    fn filter_keeps_children_of_a_matching_parent() {
        let mut s = state(ExpandDepth::All);
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition {
                op: FilterOp::Equals,
                value: "B1".into(),
            },
        });
        assert_eq!(names(&s), ["B", "B1", "B1a"]);
    }

    #[test]
    fn selection_follows_its_row() {
        let mut s = state(ExpandDepth::None);
        // Select B (display 1), then expand A above it.
        s.apply(GridCommand::SelectCell(CellCoord { row: 1, col: 1 }));
        s.apply(GridCommand::ToggleRowExpanded(0));
        let focus = s.selection.focus.clone().expect("focus");
        assert_eq!(s.model.get_cell(focus.row, "name").as_deref(), Some("B"));
    }

    #[test]
    fn hidden_selection_moves_to_visible_ancestor() {
        let mut s = state(ExpandDepth::All);
        // Select A1b (display 3), then collapse A.
        s.apply(GridCommand::SelectCell(CellCoord { row: 3, col: 0 }));
        s.apply(GridCommand::SetRowExpanded {
            row: 0,
            expanded: false,
        });
        let focus = s.selection.focus.clone().expect("focus");
        assert_eq!(focus.row, 0);
        assert_eq!(s.model.get_cell(0, "name").as_deref(), Some("A"));
    }

    #[test]
    fn key_expand_collapse_toggle_on_tree_column() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::SelectCell(CellCoord { row: 0, col: 0 }));
        let cmd = s.tree_key_command(TreeKey::Expand).expect("expand");
        s.apply(cmd);
        assert_eq!(names(&s), ["A", "A1", "A2", "B"]);
        // Already expanded: Arrow Right keeps its usual meaning.
        assert!(s.tree_key_command(TreeKey::Expand).is_none());
        let cmd = s.tree_key_command(TreeKey::Collapse).expect("collapse");
        s.apply(cmd);
        assert_eq!(names(&s), ["A", "B"]);
        let cmd = s.tree_key_command(TreeKey::Toggle).expect("toggle");
        s.apply(cmd);
        assert_eq!(names(&s).len(), 4);
    }

    #[test]
    fn key_collapse_on_child_moves_to_parent() {
        let mut s = state(ExpandDepth::All);
        // A1b (display 3) is a leaf whose parent A1 is display 1.
        s.apply(GridCommand::SelectCell(CellCoord { row: 3, col: 0 }));
        let cmd = s.tree_key_command(TreeKey::Collapse).expect("to parent");
        s.apply(cmd);
        assert_eq!(s.selection.focus.clone().expect("focus").row, 1);
    }

    #[test]
    fn keys_ignored_off_the_tree_column_and_on_root_leaves() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::SelectCell(CellCoord { row: 0, col: 1 }));
        assert!(s.tree_key_command(TreeKey::Expand).is_none());
        assert!(s.tree_key_command(TreeKey::Toggle).is_none());
        // B expanded, then B1a … root leaf case: a root without children.
        let mut flat = GridState::new(
            GridModelBuilder::new(
                vec![ColumnDef::new("name", "Name", 120.0)],
                Box::new(VecDataSource::new(vec![RowRecord::new(0)])),
            )
            .tree_data(true)
            .build(),
            800.0,
            600.0,
        );
        flat.apply(GridCommand::SelectCell(CellCoord { row: 0, col: 0 }));
        assert!(flat.tree_key_command(TreeKey::Collapse).is_none());
        assert!(flat.tree_key_command(TreeKey::Toggle).is_none());
    }

    #[test]
    fn set_tree_data_toggles_mode() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::SetTreeData(false));
        assert!(!s.model.tree.is_active());
        assert_eq!(s.model.display_row_count(), 8);
        assert_eq!(s.model.tree_column_index(), None);
        s.apply(GridCommand::SetTreeData(true));
        assert_eq!(names(&s), ["A", "B"]);
    }

    #[test]
    fn tree_commands_are_no_ops_outside_tree_mode() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::SetTreeData(false));
        s.apply(GridCommand::CollapseAll);
        assert_eq!(s.model.display_row_count(), 8);
    }

    #[test]
    fn check_all_covers_visible_rows_only() {
        let mut s = state(ExpandDepth::None);
        s.apply(GridCommand::ToggleAllFilteredChecked);
        let mut checked: Vec<u64> = s.checked_rows.iter().copied().collect();
        checked.sort_unstable();
        assert_eq!(checked, vec![0, 5]);
    }

    #[test]
    fn server_side_mode_stays_flat() {
        let mut m = model(ExpandDepth::None);
        m.mode = crate::model::DataSourceMode::ServerSide;
        m.rebuild_tree();
        assert!(!m.tree.is_active());
        assert_eq!(m.display_row_count(), 8);
    }
}
