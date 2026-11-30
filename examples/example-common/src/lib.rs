//! Shared utilities for rs-grid examples.
//!
//! Provides fake data generation and a reusable
//! `build_model` function so that each example only
//! needs to wire up its own UI / framework integration.

/// DaisyUI class resolver for `CellFormat::Styled`.
pub mod class_map;
/// DaisyUI / Tailwind class → canvas style resolver.
/// Auto-generated colour/geometry constants — regenerate with `just
/// gen-class-map`.
pub mod class_map_data;
/// Deterministic fake data generation for examples and tests.
pub mod fake_data;
/// Persistable column-layout snapshot (widths, order, pinned count).
pub mod layout;

use std::rc::Rc;

use rs_grid_core::{
    column::{
        ButtonDef, ButtonStyle, CellEditor, CellValidator, ColumnDef,
        EditablePredicate, SelectOption,
    },
    datasource::{FnDataSource, VecDataSource},
    format::{CellAlign, CellElement, CellFormat},
    model::{GridModel, GridModelBuilder},
    row::RowRecord,
    tree::ExpandDepth,
    validation::ValidationRule,
};

/// Build the deterministic fake-data column set shared by every
/// `build_*_model` variant below — the only difference between them is
/// which [`rs_grid_core::datasource::DataSource`] backs the resulting
/// [`GridModel`].
pub fn build_columns(col_count: usize) -> Vec<ColumnDef> {
    let base: Vec<ColumnDef> = vec![
        {
            let mut c = ColumnDef::new("name", "Name", 200.0);
            c.editor = Some(CellEditor::Text);
            c.rules = vec![ValidationRule::required()];
            c
        },
        ColumnDef::new("email", "Email", 260.0),
        ColumnDef::new("role", "Role", 140.0),
        {
            let mut c = ColumnDef::new("dept", "Department", 170.0);
            c.format = Some(CellFormat::Styled(Rc::new(|raw| {
                let class = match raw {
                    "Engineering" | "Infrastructure" | "Data Science" => {
                        "badge badge-primary badge-soft"
                    }
                    "Product" | "Design" => "badge badge-secondary badge-soft",
                    "Marketing" => "badge badge-accent badge-soft",
                    "Sales" | "Customer Success" => {
                        "badge badge-success badge-soft"
                    }
                    "Finance" => "badge badge-info badge-soft",
                    "Operations" => "badge badge-warning badge-soft",
                    "Legal" | "Human Resources" => {
                        "badge badge-neutral badge-soft"
                    }
                    _ => "badge badge-ghost",
                };
                vec![CellElement {
                    text: raw.to_string(),
                    class: class.to_string(),
                    align: CellAlign::Left,
                }]
            })));
            c
        },
        {
            let mut c = ColumnDef::new("salary", "Salary", 120.0);
            c.format = Some(CellFormat::Currency {
                symbol: "$".into(),
                decimal_places: 2,
                thousands_sep: Some(','),
                symbol_after: false,
            });
            c.validator = Some(CellValidator::new(|v| {
                v.parse::<f64>()
                    .ok()
                    .filter(|&n| n >= 0.0)
                    .map(|_| ())
                    .ok_or_else(|| {
                        "Salary must be a positive number".to_string()
                    })
            }));
            c
        },
        {
            let mut c = ColumnDef::new("active", "Active", 80.0);
            c.format = Some(CellFormat::Boolean {
                true_label: "\u{2713}".into(),
                false_label: "\u{2717}".into(),
            });
            c
        },
        {
            let mut c = ColumnDef::new("status", "Status", 120.0);
            c.format = Some(CellFormat::Styled(Rc::new(|raw| {
                let (text, class) = match raw {
                    "true" => ("active", "badge badge-success"),
                    _ => ("inactive", "badge badge-error badge-outline"),
                };
                vec![CellElement {
                    text: text.to_string(),
                    class: class.to_string(),
                    align: CellAlign::Left,
                }]
            })));
            c
        },
        {
            // Solid DaisyUI badge showcase — mirrors the `actions`
            // button showcase below, using the same class-map colours
            // (no `badge-soft`/`badge-outline` modifier = solid fill).
            let mut c = ColumnDef::new("badges", "Badges", 700.0);
            c.format = Some(CellFormat::Styled(Rc::new(|_raw| {
                [
                    ("Primary", "badge-primary"),
                    ("Secondary", "badge-secondary"),
                    ("Accent", "badge-accent"),
                    ("Neutral", "badge-neutral"),
                    ("Info", "badge-info"),
                    ("Success", "badge-success"),
                    ("Warning", "badge-warning"),
                    ("Error", "badge-error"),
                ]
                .into_iter()
                .map(|(text, variant)| CellElement {
                    text: text.to_string(),
                    class: format!("badge {variant}"),
                    align: CellAlign::Left,
                })
                .collect()
            })));
            c
        },
        {
            let mut c = ColumnDef::new("avatar", "Avatar", 60.0);
            c.format = Some(CellFormat::Image {
                // Self-contained SVG data URI generated per row — no
                // external avatar service, no network request.
                base_url: None,
                border_radius: 16.0,
                padding: 4.0,
            });
            c
        },
        {
            let mut c = ColumnDef::new("actions", "Actions", 700.0);
            c.format = Some(CellFormat::Boolean {
                true_label: String::new(),
                false_label: String::new(),
            });
            c.cell_buttons = vec![
                ButtonDef::new("neutral", "Neutral", ButtonStyle::Neutral),
                ButtonDef::new("primary", "Primary", ButtonStyle::Primary),
                ButtonDef::new(
                    "secondary",
                    "Secondary",
                    ButtonStyle::Secondary,
                ),
                ButtonDef::new("accent", "Accent", ButtonStyle::Accent),
                ButtonDef::new("info", "Info", ButtonStyle::Info),
                ButtonDef::new("success", "Success", ButtonStyle::Success),
                ButtonDef::new("warning", "Warning", ButtonStyle::Warning),
                ButtonDef::new("error", "Error", ButtonStyle::Danger),
            ];
            c
        },
        {
            let mut c = ColumnDef::new("completion", "Completion", 160.0);
            // Value-driven DaisyUI progress bar: the raw value is an
            // integer percentage (0–100). The fill colour shifts with
            // the value via the registered class resolver.
            c.format = Some(CellFormat::ProgressBar {
                min: 0.0,
                max: 100.0,
                show_label: true,
                class_of: Some(Rc::new(|raw| {
                    let v = raw.parse::<f64>().unwrap_or(0.0);
                    if v < 40.0 {
                        "progress progress-error".into()
                    } else if v < 70.0 {
                        "progress progress-warning".into()
                    } else {
                        "progress progress-success".into()
                    }
                })),
            });
            c
        },
        {
            let mut c = ColumnDef::new("notes", "Notes", 160.0);
            c.editor = Some(CellEditor::Text);
            // Demo: locked for even row indices, to exercise the
            // per-cell editable predicate (locked-cell style) in the
            // e2e fixture.
            c.editable_predicate =
                Some(EditablePredicate::new(|row, _model| row % 2 == 1));
            c
        },
    ];

    let base_len = base.len();
    let mut columns: Vec<ColumnDef> =
        base.into_iter().take(col_count.min(base_len)).collect();

    let extras_needed = col_count.saturating_sub(base_len);
    for col in fake_data::EXTRA_COLUMNS.iter().take(extras_needed) {
        let mut c = ColumnDef::new(col.key, col.label, col.width);
        c.format = match col.format_hint {
            fake_data::FormatHint::Text => None,
            fake_data::FormatHint::Integer => Some(CellFormat::Number {
                decimal_places: 0,
                thousands_sep: Some(' '),
                decimal_sep: '.',
            }),
            fake_data::FormatHint::Currency => Some(CellFormat::Currency {
                symbol: "$".into(),
                decimal_places: 0,
                thousands_sep: Some(','),
                symbol_after: false,
            }),
            fake_data::FormatHint::Percent => {
                Some(CellFormat::Percent { decimal_places: 0 })
            }
            fake_data::FormatHint::Boolean => Some(CellFormat::Boolean {
                true_label: "\u{2713}".into(),
                false_label: "\u{2717}".into(),
            }),
            fake_data::FormatHint::ImageText => Some(CellFormat::ImageText {
                base_url: String::new(),
                suffix: String::new(),
                image_size: 20.0,
                border_radius: 2.0,
                gap: 6.0,
            }),
        };
        columns.push(c);
    }

    // Dynamic columns beyond the hand-crafted base + extras.
    let dynamic_needed =
        col_count.saturating_sub(base_len - 1 + fake_data::EXTRA_COUNT);
    for i in 0..dynamic_needed {
        let (key, label, width, hint) = fake_data::dynamic_col_def(i);
        let mut c = ColumnDef::new(&key, &label, width);
        c.format = match hint {
            fake_data::FormatHint::Integer => Some(CellFormat::Number {
                decimal_places: 0,
                thousands_sep: Some(' '),
                decimal_sep: '.',
            }),
            fake_data::FormatHint::Currency => Some(CellFormat::Currency {
                symbol: "$".into(),
                decimal_places: 0,
                thousands_sep: Some(','),
                symbol_after: false,
            }),
            fake_data::FormatHint::Percent => {
                Some(CellFormat::Percent { decimal_places: 0 })
            }
            fake_data::FormatHint::Boolean => Some(CellFormat::Boolean {
                true_label: "\u{2713}".into(),
                false_label: "\u{2717}".into(),
            }),
            _ => None,
        };
        columns.push(c);
    }

    // Styled badge formatter for the seniority column.
    if let Some(col) = columns.iter_mut().find(|c| c.key == "seniority") {
        col.format = Some(CellFormat::Styled(Rc::new(|raw| {
            let class = match raw {
                "Junior" => "badge badge-ghost badge-sm",
                "Mid" => "badge badge-info badge-soft badge-sm",
                "Senior" => "badge badge-primary badge-soft badge-sm",
                "Staff" => "badge badge-secondary badge-soft badge-sm",
                "Principal" => "badge badge-accent badge-sm",
                _ => "badge badge-ghost badge-sm",
            };
            vec![CellElement {
                text: raw.to_string(),
                class: class.to_string(),
                align: CellAlign::Left,
            }]
        })));
    }

    // Styled badge formatter for the employment type column.
    if let Some(col) = columns.iter_mut().find(|c| c.key == "emp_type") {
        col.format = Some(CellFormat::Styled(Rc::new(|raw| {
            let class = match raw {
                "Full-time" => "badge badge-success badge-outline badge-sm",
                "Part-time" => "badge badge-warning badge-outline badge-sm",
                "Contract" => "badge badge-error badge-soft badge-sm",
                "Intern" => "badge badge-ghost badge-sm",
                _ => "badge badge-ghost badge-sm",
            };
            vec![CellElement {
                text: raw.to_string(),
                class: class.to_string(),
                align: CellAlign::Left,
            }]
        })));
    }

    // Wire up a Select editor for the country column.
    if let Some(col) = columns.iter_mut().find(|c| c.key == "country") {
        let options: Vec<SelectOption> = rs_grid_icons::all_countries()
            .map(|(code, name)| {
                let uri = rs_grid_icons::flag_data_uri(code).unwrap_or("");
                SelectOption {
                    value: format!("{uri} {name}"),
                    label: name.to_string(),
                    icon: rs_grid_icons::flag_data_uri(code)
                        .map(|s| s.to_string()),
                }
            })
            .collect();
        col.editor = Some(CellEditor::Select { options });
    }

    // Wire up a Select editor for the gender column.
    if let Some(col) = columns.iter_mut().find(|c| c.key == "gender") {
        let options: Vec<SelectOption> = fake_data::GENDERS
            .iter()
            .map(|&label| {
                let key = label.to_uppercase().replace(' ', "-");
                let uri = rs_grid_icons::gender_icon_uri(&key).unwrap_or("");
                SelectOption {
                    value: format!("{uri} {label}"),
                    label: label.to_string(),
                    icon: rs_grid_icons::gender_icon_uri(&key)
                        .map(|s| s.to_string()),
                }
            })
            .collect();
        col.editor = Some(CellEditor::Select { options });
    }

    columns
}

/// Build one [`RowRecord`] of deterministic fake data for `row`, with a
/// cell for every column in `columns` that [`fake_data::fake_cell`]
/// produces a value for (columns it returns `None` for — none today, but
/// the check mirrors `FnDataSource`'s own optionality — are simply
/// omitted, same as a real backend that doesn't always populate every
/// field).
pub fn build_row(row: u64, columns: &[ColumnDef]) -> RowRecord {
    let mut record = RowRecord::new(row);
    for col in columns {
        if let Some(value) = fake_data::fake_cell(row, &col.key) {
            record.set(col.key.clone(), value);
        }
    }
    record
}

/// Build a [`GridModel`] backed by deterministic fake
/// data with the given number of rows and columns.
///
/// Virtual/computed source (`FnDataSource`) — cells are generated on
/// demand, no upper bound on `row_count` (up to the `u64` row-count
/// limits documented in `docs/row-count-limits.md`).
pub fn build_model(row_count: u64, col_count: usize) -> GridModel {
    let columns = build_columns(col_count);
    let source =
        FnDataSource::new(row_count, move |row: u64, col_key: &str| {
            fake_data::fake_cell(row, col_key)
        });
    GridModel::with_data_source(columns, Box::new(source), 40.0, 60.0)
}

/// Build a [`GridModel`] backed by an in-memory [`VecDataSource`] — every
/// row materialized eagerly into a `Vec<RowRecord>` up front, unlike
/// `build_model`'s on-demand `FnDataSource`. `row_count` is clamped to
/// [`VEC_DEMO_MAX_ROWS`]: eagerly allocating a `RowRecord` (a `HashMap`
/// per row) for the multi-billion-row counts the other two data sources
/// handle fine would exhaust the browser tab's memory — that ceiling is
/// exactly the tradeoff this data source exists to demonstrate.
pub fn build_vec_model(row_count: u64, col_count: usize) -> GridModel {
    let columns = build_columns(col_count);
    let capped = row_count.min(VEC_DEMO_MAX_ROWS);
    let rows: Vec<RowRecord> =
        (0..capped).map(|row| build_row(row, &columns)).collect();
    GridModel::with_data_source(
        columns,
        Box::new(VecDataSource::new(rows)),
        40.0,
        60.0,
    )
}

/// Build a tree-mode [`GridModel`] that groups the fake employees by
/// department — the "group rows by" pattern: one parent row per department
/// (named after it, with the head count in the email column) whose children
/// are that department's employees. Backed by a [`VecDataSource`] (rows are
/// materialized eagerly), so `row_count` is clamped to
/// [`GROUPED_DEMO_MAX_ROWS`]. Departments start collapsed; the Name column
/// carries the chevron and a row-drag handle, so an employee can be dropped
/// into another department (re-parenting) from the demo.
pub fn build_grouped_model(row_count: u64, col_count: usize) -> GridModel {
    let mut columns = build_columns(col_count);
    if let Some(name) = columns.iter_mut().find(|c| c.key == "name") {
        name.row_drag = true;
    }
    let capped = row_count.min(GROUPED_DEMO_MAX_ROWS);

    // Employees bucketed by department, in a stable (alphabetical) order.
    let mut groups: std::collections::BTreeMap<String, Vec<u64>> =
        std::collections::BTreeMap::new();
    for row in 0..capped {
        let dept = fake_data::fake_cell(row, "dept").unwrap_or_default();
        groups.entry(dept).or_default().push(row);
    }

    // Depth-first layout: a department row, then its employees. Physical
    // ids are positions in `rows`, as `RowRecord::set_parent` expects.
    let mut rows: Vec<RowRecord> = Vec::with_capacity(capped as usize + 16);
    for (dept, members) in groups {
        let group_id = rows.len() as u64;
        let mut group = RowRecord::new(group_id);
        group
            .set("name", dept)
            .set("email", format!("{} employees", members.len()));
        rows.push(group);
        for emp in members {
            let mut record = build_row(emp, &columns);
            record.id = rows.len() as u64;
            record.set_parent(Some(group_id));
            rows.push(record);
        }
    }

    GridModelBuilder::new(columns, Box::new(VecDataSource::new(rows)))
        .row_height(40.0)
        .header_height(60.0)
        .tree_data(true)
        .tree_column("name")
        .default_expanded_depth(ExpandDepth::None)
        .build()
}

/// Row cap for [`build_grouped_model`] (eager `Vec`, like
/// [`VEC_DEMO_MAX_ROWS`] but smaller: the tree index is rebuilt on every
/// move).
pub const GROUPED_DEMO_MAX_ROWS: u64 = 20_000;

/// Row cap for [`build_vec_model`] — see its doc comment.
pub const VEC_DEMO_MAX_ROWS: u64 = 200_000;

/// Format a row count for display in the UI.
pub fn fmt_rows(n: u64) -> &'static str {
    match n {
        1_000 => "1 000 rows",
        100_000 => "100 000 rows",
        1_000_000 => "1 million rows",
        100_000_000 => "100 million rows",
        1_000_000_000 => "1 billion rows",
        1_000_000_000_000 => "1 trillion rows",
        1_000_000_000_000_000 => "1 quadrillion rows",
        _ => "rows",
    }
}

/// Format a column count for display in the UI.
pub fn fmt_cols(n: usize) -> &'static str {
    match n {
        20 => "20 columns",
        100 => "100 columns",
        1000 => "1 000 columns",
        _ => "columns",
    }
}
