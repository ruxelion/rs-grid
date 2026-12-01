use super::GridState;
use crate::{
    commands::{CommandOutput, GridCommand},
    model::DataSourceMode,
    sort::{SortDir, SortState},
};

impl GridState {
    /// Whether sorting is the host's job (`DataSourceMode::ServerSide`):
    /// the grid only records the sort state for the header indicator, so
    /// `apply_sort` returning `false` is expected and not the "dataset too
    /// large" case `CommandOutput::SortWarning` reports.
    fn sort_is_delegated(&self) -> bool {
        self.model.mode == DataSourceMode::ServerSide
    }

    /// Shared tail of every filter-changing command. Filtering reshuffles
    /// which physical row a logical index maps to, so the selection, the
    /// checkbox shift+click anchors and the scroll position are reset: a
    /// gesture anchored to a pre-filter logical row would otherwise resume
    /// against rows it never visually spanned.
    fn reset_after_filter_change(&mut self) {
        self.selection.clear();
        self.checked_row_anchor = None;
        self.checked_row_last_extend = None;
        self.viewport.scroll_y = 0.0;
    }

    pub(super) fn cmd_sort_filter(
        &mut self,
        cmd: GridCommand,
    ) -> CommandOutput {
        match cmd {
            GridCommand::ToggleSort { col_key } => {
                let new_sort = match &self.sort {
                    None => Some(SortState {
                        col_key: col_key.clone(),
                        dir: SortDir::Asc,
                    }),
                    Some(s)
                        if s.col_key == col_key && s.dir == SortDir::Asc =>
                    {
                        Some(SortState {
                            col_key: col_key.clone(),
                            dir: SortDir::Desc,
                        })
                    }
                    Some(s) if s.col_key == col_key => None,
                    _ => Some(SortState {
                        col_key: col_key.clone(),
                        dir: SortDir::Asc,
                    }),
                };
                let sorted = match &new_sort {
                    Some(s) => self.model.apply_sort(&s.col_key, &s.dir),
                    None => {
                        self.model.sort_order.clear();
                        self.model.invalidate_sort_cache();
                        true
                    }
                };
                self.sort = new_sort;
                // Reapply filter (and rebuild the tree's per-level order)
                // with the updated sort order. Cheap when no filter is
                // active and tree mode is off.
                self.model.apply_filter();
                self.viewport.scroll_y = 0.0;
                if sorted || self.sort_is_delegated() {
                    CommandOutput::None
                } else {
                    CommandOutput::SortWarning {
                        row_count: self.model.data.row_count(),
                        limit: crate::model::GridModel::MAX_CLIENT_SORT_ROWS,
                    }
                }
            }
            GridCommand::SetSort { col_key, dir } => {
                self.sort = Some(SortState {
                    col_key: col_key.clone(),
                    dir: dir.clone(),
                });
                let sorted = self.model.apply_sort(&col_key, &dir);
                // Same as ToggleSort: refresh filter + tree order.
                self.model.apply_filter();
                self.viewport.scroll_y = 0.0;
                if sorted || self.sort_is_delegated() {
                    CommandOutput::None
                } else {
                    CommandOutput::SortWarning {
                        row_count: self.model.data.row_count(),
                        limit: crate::model::GridModel::MAX_CLIENT_SORT_ROWS,
                    }
                }
            }
            GridCommand::ClearSort => {
                self.sort = None;
                self.model.sort_order.clear();
                self.model.invalidate_sort_cache();
                // Same as ToggleSort: refresh filter + tree order.
                self.model.apply_filter();
                self.viewport.scroll_y = 0.0;
                CommandOutput::None
            }
            GridCommand::SetColumnFilter { col_key, condition } => {
                if condition.is_empty() {
                    self.model.filters.remove(&col_key);
                } else {
                    self.model.filters.insert(col_key, condition);
                }
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            GridCommand::SetColumnValueFilter { col_key, values } => {
                self.model.value_filters.insert(col_key, values);
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            GridCommand::ClearColumnValueFilter { col_key } => {
                self.model.value_filters.remove(&col_key);
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            GridCommand::SetColumnFilterModel {
                col_key,
                condition,
                values,
            } => {
                if condition.is_empty() {
                    self.model.filters.remove(&col_key);
                } else {
                    self.model.filters.insert(col_key.clone(), condition);
                }
                match values {
                    Some(values) => {
                        self.model
                            .value_filters
                            .insert(col_key, values.into_iter().collect());
                    }
                    None => {
                        self.model.value_filters.remove(&col_key);
                    }
                }
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            GridCommand::SetFilterModel(model) => {
                self.model.filters = model
                    .conditions
                    .into_iter()
                    .filter(|(_, c)| !c.is_empty())
                    .collect();
                self.model.value_filters = model
                    .value_filters
                    .into_iter()
                    .map(|(k, v)| (k, v.into_iter().collect()))
                    .collect();
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            GridCommand::ClearAllFilters => {
                self.model.filters.clear();
                self.model.value_filters.clear();
                // Goes through apply_filter() rather than a direct
                // `filtered_indices.clear()` so its private
                // `filter_computed` bookkeeping resets too — otherwise
                // `is_filter_applied()` would keep reporting `true` from
                // before this clear, misreading the now-meaningless
                // empty `filtered_indices` as "0 rows match" instead of
                // "no filter active."
                self.model.apply_filter();
                self.reset_after_filter_change();
                CommandOutput::None
            }
            _ => super::unreachable_cmd("cmd_sort_filter"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        column::ColumnDef,
        commands::{CommandOutput, GridCommand},
        datasource::VecDataSource,
        filter::FilterCondition,
        model::{DataSourceMode, GridModel, GridModelBuilder},
        row::RowRecord,
        sort::SortDir,
        state::GridState,
    };

    fn make_state() -> GridState {
        let cols = vec![
            ColumnDef::new("name", "Name", 150.0),
            ColumnDef::new("val", "Val", 100.0),
        ];
        let rows = vec!["Bob", "Alice", "Charlie"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let mut r = RowRecord::new(i as u64);
                r.set("name", name);
                r.set("val", i.to_string());
                r
            })
            .collect();
        let model = GridModel::new(cols, rows, 30.0, 40.0);
        GridState::new(model, 800.0, 600.0)
    }

    #[test]
    fn server_side_sort_records_state_without_a_sort_warning() {
        let cols = vec![ColumnDef::new("name", "Name", 150.0)];
        let rows = vec![RowRecord::new(0), RowRecord::new(1)];
        let model =
            GridModelBuilder::new(cols, Box::new(VecDataSource::new(rows)))
                .mode(DataSourceMode::ServerSide)
                .build();
        let mut s = GridState::new(model, 800.0, 600.0);

        let toggled = s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        assert!(matches!(toggled, CommandOutput::None));
        assert_eq!(s.sort.as_ref().map(|x| &x.dir), Some(&SortDir::Asc));
        assert!(s.model.sort_order.is_empty(), "rows are not reordered");

        let set = s.apply(GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Desc,
        });
        assert!(matches!(set, CommandOutput::None));
        assert_eq!(s.sort.as_ref().map(|x| &x.dir), Some(&SortDir::Desc));
    }

    #[test]
    fn toggle_sort_first_call_sets_asc() {
        let mut s = make_state();
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        let sort = s.sort.as_ref().expect("sort must be set");
        assert_eq!(sort.dir, SortDir::Asc);
        assert_eq!(sort.col_key, "name");
    }

    #[test]
    fn toggle_sort_second_call_sets_desc() {
        let mut s = make_state();
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        let sort = s.sort.as_ref().expect("sort must be set");
        assert_eq!(sort.dir, SortDir::Desc);
    }

    #[test]
    fn toggle_sort_third_call_clears_sort() {
        let mut s = make_state();
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        assert!(s.sort.is_none());
    }

    #[test]
    fn toggle_sort_different_column_resets_to_asc() {
        let mut s = make_state();
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        // Sort on a different column → reset to Asc.
        s.apply(GridCommand::ToggleSort {
            col_key: "val".into(),
        });
        let sort = s.sort.as_ref().expect("sort must be set");
        assert_eq!(sort.col_key, "val");
        assert_eq!(sort.dir, SortDir::Asc);
    }

    #[test]
    fn set_sort_applies_direction() {
        let mut s = make_state();
        s.apply(GridCommand::SetSort {
            col_key: "name".into(),
            dir: SortDir::Desc,
        });
        let sort = s.sort.as_ref().expect("sort must be set");
        assert_eq!(sort.dir, SortDir::Desc);
    }

    #[test]
    fn clear_sort_removes_sort() {
        let mut s = make_state();
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        s.apply(GridCommand::ClearSort);
        assert!(s.sort.is_none());
    }

    #[test]
    fn set_column_filter_filters_rows() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("Alice"),
        });
        assert_eq!(s.model.display_row_count(), 1);
    }

    #[test]
    fn set_column_filter_empty_value_removes_filter() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("Alice"),
        });
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains(""),
        });
        assert_eq!(s.model.display_row_count(), 3);
    }

    #[test]
    fn clear_all_filters_restores_all_rows() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("Alice"),
        });
        s.apply(GridCommand::ClearAllFilters);
        assert_eq!(s.model.display_row_count(), 3);
    }

    #[test]
    fn set_column_value_filter_restricts_rows() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnValueFilter {
            col_key: "name".into(),
            values: std::collections::HashSet::from(["Alice".to_string()]),
        });
        assert_eq!(s.model.display_row_count(), 1);
    }

    #[test]
    fn clear_column_value_filter_restores_rows() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnValueFilter {
            col_key: "name".into(),
            values: std::collections::HashSet::from(["Alice".to_string()]),
        });
        s.apply(GridCommand::ClearColumnValueFilter {
            col_key: "name".into(),
        });
        assert_eq!(s.model.display_row_count(), 3);
    }

    #[test]
    fn set_column_value_filter_and_condition_filter_and_combine() {
        let mut s = make_state();
        // "Bob"/"Alice"/"Charlie" — case-insensitive "a" matches all
        // three; narrow with a value filter to just "Alice".
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
        });
        s.apply(GridCommand::SetColumnValueFilter {
            col_key: "name".into(),
            values: std::collections::HashSet::from(["Alice".to_string()]),
        });
        assert_eq!(s.model.display_row_count(), 1);
    }

    #[test]
    fn clear_all_filters_also_clears_value_filters() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnValueFilter {
            col_key: "name".into(),
            values: std::collections::HashSet::from(["Alice".to_string()]),
        });
        s.apply(GridCommand::ClearAllFilters);
        assert_eq!(s.model.display_row_count(), 3);
        assert!(s.model.value_filters.is_empty());
    }

    #[test]
    fn set_column_filter_numeric_greater_than() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "val".into(),
            condition: FilterCondition {
                op: crate::filter::FilterOp::GreaterThan,
                value: "0".into(),
            },
        });
        // rows have val = 0, 1, 2 — only 1 and 2 pass > 0.
        assert_eq!(s.model.display_row_count(), 2);
    }

    #[test]
    fn set_column_filter_reapplies_after_sort_change() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
        });
        // "Bob" doesn't contain "a"; "Alice" and "Charlie" do.
        assert_eq!(s.model.display_row_count(), 2);
        s.apply(GridCommand::ToggleSort {
            col_key: "name".into(),
        });
        assert_eq!(s.model.display_row_count(), 2);
    }

    fn alice_only() -> std::collections::BTreeSet<String> {
        std::collections::BTreeSet::from(["Alice".to_string()])
    }

    #[test]
    fn set_column_filter_model_applies_condition_and_values_together() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilterModel {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
            values: Some(alice_only()),
        });
        assert_eq!(s.model.display_row_count(), 1);
        assert!(s.model.filters.contains_key("name"));
        assert!(s.model.value_filters.contains_key("name"));
    }

    #[test]
    fn set_column_filter_model_none_values_clears_value_filter() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnValueFilter {
            col_key: "name".into(),
            values: std::collections::HashSet::from(["Alice".to_string()]),
        });
        s.apply(GridCommand::SetColumnFilterModel {
            col_key: "name".into(),
            condition: FilterCondition::default(),
            values: None,
        });
        assert_eq!(s.model.display_row_count(), 3);
        assert!(s.model.value_filters.is_empty());
    }

    #[test]
    fn set_column_filter_model_empty_condition_removes_condition() {
        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
        });
        s.apply(GridCommand::SetColumnFilterModel {
            col_key: "name".into(),
            condition: FilterCondition::default(),
            values: Some(alice_only()),
        });
        assert!(!s.model.filters.contains_key("name"));
        assert_eq!(s.model.display_row_count(), 1);
    }

    #[test]
    fn set_filter_model_replaces_every_filter_and_drops_absent_columns() {
        use crate::filter::FilterModel;

        let mut s = make_state();
        s.apply(GridCommand::SetColumnFilter {
            col_key: "val".into(),
            condition: FilterCondition::contains("9"),
        });
        s.apply(GridCommand::SetFilterModel(FilterModel {
            conditions: std::collections::BTreeMap::from([(
                "name".to_string(),
                FilterCondition::contains("a"),
            )]),
            value_filters: std::collections::BTreeMap::new(),
        }));
        // "val" is absent from the model, so its filter is gone.
        assert!(!s.model.filters.contains_key("val"));
        assert_eq!(s.model.display_row_count(), 2);
    }

    #[test]
    fn set_filter_model_skips_empty_conditions() {
        use crate::filter::FilterModel;

        let mut s = make_state();
        s.apply(GridCommand::SetFilterModel(FilterModel {
            conditions: std::collections::BTreeMap::from([(
                "name".to_string(),
                FilterCondition::default(),
            )]),
            value_filters: std::collections::BTreeMap::new(),
        }));
        assert!(s.model.filters.is_empty());
        assert_eq!(s.model.display_row_count(), 3);
    }

    #[test]
    fn filter_model_round_trips_through_set_filter_model() {
        let mut a = make_state();
        a.apply(GridCommand::SetColumnFilter {
            col_key: "name".into(),
            condition: FilterCondition::contains("a"),
        });
        a.apply(GridCommand::SetColumnValueFilter {
            col_key: "val".into(),
            values: std::collections::HashSet::from(["1".to_string()]),
        });
        let snapshot = a.model.filter_model();

        let mut b = make_state();
        b.apply(GridCommand::SetFilterModel(snapshot.clone()));
        assert_eq!(b.model.filter_model(), snapshot);
        assert_eq!(b.model.display_row_count(), a.model.display_row_count());
    }
}
