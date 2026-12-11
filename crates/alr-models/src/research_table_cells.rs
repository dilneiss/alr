//! Research-only table coordinates bound to literal, digest-checked sources.
//!
//! A repeated header may alias only the same column of the table's original
//! header record. Equal values at different coordinates remain distinct.
//! These checks establish internal consistency of caller-supplied layout
//! metadata; they do not authenticate the table or authorize a semantic claim.
use crate::research_numeric_program::NumericRecord;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_RECORDS: usize = 128;
const MAX_RECORD_BYTES: usize = 16 * 1024;
const MAX_CELLS: usize = 8192;
const MAX_COORDINATE: usize = 1024;

/// An explicit table layout for one existing numeric source record.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TableRecordLayout {
    pub record: usize,
    pub table_id: String,
    pub cells: Vec<TableCell>,
}

/// A cell occurrence. Ranges use original UTF-8 byte offsets, not characters.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TableCell {
    pub row: usize,
    pub column: usize,
    pub utf8_range: [usize; 2],
    pub cell: String,
}

/// Literal source identity and context for one nonempty span inside a cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TableBinding {
    pub(crate) canonical_record: usize,
    pub(crate) canonical_start: usize,
    pub(crate) canonical_end: usize,
    pub(crate) row_label: String,
    pub(crate) column_label: String,
    pub(crate) cell_prefix: String,
    pub(crate) cell_suffix: String,
    pub(crate) table_id: String,
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) alias: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Location {
    record: usize,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct MappedCell {
    row: usize,
    column: usize,
    source: Location,
    canonical: Location,
}

#[derive(Debug, Clone)]
struct MappedRecord {
    table_id: String,
    cells: Vec<MappedCell>,
}

#[derive(Debug, Default)]
struct Table {
    header_record: Option<usize>,
    headers: BTreeMap<usize, Location>,
    data: BTreeMap<(usize, usize), Location>,
}

/// Immutable, internally consistent layouts. A private source copy prevents
/// later mutation from detaching labels or offsets from digest-checked text.
/// The digest comes from the caller and does not authenticate source authorship.
#[derive(Debug)]
pub(crate) struct ValidatedTables {
    texts: Vec<String>,
    mapped: Vec<Option<MappedRecord>>,
    tables: BTreeMap<String, Table>,
}

impl ValidatedTables {
    pub(crate) fn new(records: &[NumericRecord], layouts: &[TableRecordLayout]) -> Result<Self> {
        ensure!(
            (1..=MAX_RECORDS).contains(&records.len()),
            "table record budget"
        );
        let mut ids = BTreeSet::new();
        ensure!(
            records.iter().all(|r| !r.id.trim().is_empty()
                && !r.id.chars().any(char::is_control)
                && r.id.len() <= 128
                && ids.insert(&r.id)
                && r.text.len() <= MAX_RECORD_BYTES
                && hex::encode(Sha256::digest(r.text.as_bytes())) == r.sha256),
            "table record integrity"
        );
        ensure!(layouts.len() <= records.len(), "table layout budget");
        let cell_count = layouts.iter().try_fold(0usize, |count, layout| {
            count.checked_add(layout.cells.len())
        });
        ensure!(
            cell_count.is_some_and(|count| count <= MAX_CELLS),
            "table cell budget"
        );

        let mut mapped = vec![None; records.len()];
        let mut tables = BTreeMap::<String, Table>::new();
        for layout in layouts {
            let record = records.get(layout.record).context("unknown table record")?;
            ensure!(mapped[layout.record].is_none(), "duplicate record layout");
            ensure!(
                !layout.table_id.trim().is_empty()
                    && !layout.table_id.chars().any(char::is_control)
                    && layout.table_id.len() <= 128,
                "invalid table identity"
            );
            ensure!(!layout.cells.is_empty(), "empty table layout");
            for cell in &layout.cells {
                let [start, end] = cell.utf8_range;
                ensure!(
                    cell.row <= MAX_COORDINATE && cell.column <= MAX_COORDINATE,
                    "table coordinate budget"
                );
                // Only the top-left corner may be structurally blank. Other
                // cells must bind substantive text, not an empty or
                // whitespace-only source span.
                ensure!(
                    ((cell.row == 0 && cell.column == 0) || !cell.cell.trim().is_empty())
                        && record.text.get(start..end) == Some(cell.cell.as_str()),
                    "table cell surface or UTF-8 range mismatch"
                );
            }
            // Metadata and physical columns may be supplied in any order.
            // Sorting only ranges does not infer or change cell coordinates.
            let mut ordered: Vec<_> = layout.cells.iter().collect();
            ordered.sort_by_key(|cell| cell.utf8_range);
            ensure!(
                ordered.windows(2).all(|pair| {
                    pair[0].utf8_range[1] <= pair[1].utf8_range[0]
                        && pair[0].utf8_range != pair[1].utf8_range
                }),
                "overlapping or duplicate table cell ranges"
            );
            let data_rows: BTreeSet<_> = ordered
                .iter()
                .filter_map(|cell| (cell.row != 0).then_some(cell.row))
                .collect();
            ensure!(data_rows.len() <= 1, "multiple data rows in one record");
            let data_row = data_rows.first().copied();
            // A data record may repeat an identical header label at distinct
            // byte offsets (for example, "2025: 10 ; 2025: 10"). Both refer
            // to the canonical header cell, not distinct table values.
            // Never allow duplicate data coordinates, canonical headers,
            // top-left corners, or header aliases with different surfaces.
            let mut coordinates = BTreeMap::<(usize, usize), &str>::new();
            ensure!(
                ordered.iter().all(|cell| {
                    let coordinate = (cell.row, cell.column);
                    match coordinates.get(&coordinate) {
                        Some(previous_surface) => {
                            data_row.is_some()
                                && cell.row == 0
                                && cell.column != 0
                                && *previous_surface == cell.cell.as_str()
                        }
                        None => {
                            coordinates.insert(coordinate, cell.cell.as_str());
                            true
                        }
                    }
                }),
                "duplicate table cell coordinate within record"
            );
            let table = tables.entry(layout.table_id.clone()).or_default();
            if data_row.is_none() {
                ensure!(
                    table.header_record.replace(layout.record).is_none(),
                    "multiple canonical header records"
                );
            } else {
                ensure!(
                    ordered
                        .iter()
                        .any(|cell| Some(cell.row) == data_row && cell.column == 0),
                    "missing data row label"
                );
            }
            let mut cells = Vec::with_capacity(ordered.len());
            for cell in ordered {
                let source = Location {
                    record: layout.record,
                    start: cell.utf8_range[0],
                    end: cell.utf8_range[1],
                };
                if data_row.is_none() {
                    ensure!(
                        table.headers.insert(cell.column, source).is_none(),
                        "duplicate canonical header coordinate"
                    );
                } else if cell.row != 0 {
                    ensure!(
                        table.data.insert((cell.row, cell.column), source).is_none(),
                        "duplicate data coordinate"
                    );
                }
                // Preserve an empty corner in the structural header map, but
                // never index a zero-length span as a bindable source cell.
                if source.start < source.end {
                    cells.push(MappedCell {
                        row: cell.row,
                        column: cell.column,
                        source,
                        canonical: source,
                    });
                }
            }
            mapped[layout.record] = Some(MappedRecord {
                table_id: layout.table_id.clone(),
                cells,
            });
        }
        let surface =
            |location: Location| &records[location.record].text[location.start..location.end];
        for table in tables.values() {
            ensure!(
                table.header_record.is_some(),
                "missing canonical header record"
            );
            ensure!(
                table.data.keys().all(|(row, column)| {
                    table.headers.contains_key(column) && table.data.contains_key(&(*row, 0))
                }),
                "missing table column or row label"
            );
        }
        for record in mapped.iter_mut().flatten() {
            let table = &tables[&record.table_id];
            for cell in &mut record.cells {
                if cell.row == 0 {
                    let canonical = *table
                        .headers
                        .get(&cell.column)
                        .context("unknown aliased header column")?;
                    ensure!(
                        surface(cell.source) == surface(canonical),
                        "header alias surface mismatch"
                    );
                    cell.canonical = canonical;
                }
            }
        }
        Ok(Self {
            texts: records.iter().map(|r| r.text.clone()).collect(),
            mapped,
            tables,
        })
    }

    /// Bind a source span without interpreting its numeric value. Spans outside
    /// mapped cells return None; spans crossing a cell boundary are rejected.
    pub(crate) fn bind(
        &self,
        record: usize,
        start: usize,
        end: usize,
    ) -> Result<Option<TableBinding>> {
        let text = self.texts.get(record).context("unknown span record")?;
        ensure!(start < end, "empty or reversed table span");
        let span = text
            .get(start..end)
            .context("invalid table span UTF-8 range")?;
        let Some(mapped) = &self.mapped[record] else {
            return Ok(None);
        };
        // Cells are ordered by non-overlapping source ranges at construction.
        // Only nonempty source cells are indexed, in non-overlapping order.
        // Binary search locates the sole candidate without a secondary scan.
        let first_overlap = mapped
            .cells
            .partition_point(|cell| cell.source.end <= start);
        let Some(cell) = mapped.cells.get(first_overlap) else {
            return Ok(None);
        };
        let source = cell.source;
        if end <= source.start {
            return Ok(None);
        }
        ensure!(
            source.start <= start && end <= source.end,
            "span partially overlaps a table cell"
        );
        let canonical_start = cell
            .canonical
            .start
            .checked_add(start - source.start)
            .context("canonical table offset overflow")?;
        let canonical_end = cell
            .canonical
            .start
            .checked_add(end - source.start)
            .context("canonical table offset overflow")?;
        ensure!(
            self.texts[cell.canonical.record].get(canonical_start..canonical_end) == Some(span),
            "canonical table span mismatch"
        );
        let table = &self.tables[&mapped.table_id];
        let literal = |location: Location| {
            self.texts[location.record][location.start..location.end].to_owned()
        };
        let row_label = if cell.row == 0 {
            String::new()
        } else {
            literal(table.data[&(cell.row, 0)])
        };
        Ok(Some(TableBinding {
            canonical_record: cell.canonical.record,
            canonical_start,
            canonical_end,
            row_label,
            column_label: literal(table.headers[&cell.column]),
            cell_prefix: text[source.start..start].to_owned(),
            cell_suffix: text[end..source.end].to_owned(),
            table_id: mapped.table_id.clone(),
            row: cell.row,
            column: cell.column,
            alias: source != cell.canonical,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, text: &str) -> NumericRecord {
        serde_json::from_value(json!({
            "id":id, "text":text, "sha256":hex::encode(Sha256::digest(text.as_bytes()))
        }))
        .unwrap()
    }

    fn serialize_row(
        record_index: usize,
        row: usize,
        headers: &[&str],
        values: &[&str],
        order: &[usize],
    ) -> (NumericRecord, TableRecordLayout) {
        let mut text = String::new();
        let mut cells = Vec::new();
        for &column in order {
            if !text.is_empty() {
                text.push_str(" ; ");
            }
            if row == 0 {
                text.push_str("header: ");
            } else if column == 0 {
                text.push_str("row: ");
            } else {
                let start = text.len();
                text.push_str(headers[column]);
                cells.push(TableCell {
                    row: 0,
                    column,
                    utf8_range: [start, text.len()],
                    cell: headers[column].into(),
                });
                text.push_str(": ");
            }
            let start = text.len();
            text.push_str(values[column]);
            cells.push(TableCell {
                row,
                column,
                utf8_range: [start, text.len()],
                cell: values[column].into(),
            });
        }
        (
            record(&format!("table_{row}"), &text),
            TableRecordLayout {
                record: record_index,
                table_id: "financials".into(),
                cells,
            },
        )
    }

    fn fixture(order: &[usize]) -> (Vec<NumericRecord>, Vec<TableRecordLayout>) {
        let headers = ["", "2024", "2025"];
        let mut records = Vec::new();
        let mut layouts = Vec::new();
        for (row, values) in [headers, ["Revenue", "$10", "$10"], ["Cost", "$10", "$8"]]
            .iter()
            .enumerate()
        {
            let (record, layout) = serialize_row(row, row, &headers, values, order);
            records.push(record);
            layouts.push(layout);
        }
        records.push(record("question", "Compare 2024 and 2025."));
        (records, layouts)
    }

    fn cell(layout: &TableRecordLayout, row: usize, column: usize) -> &TableCell {
        layout
            .cells
            .iter()
            .find(|cell| cell.row == row && cell.column == column)
            .unwrap()
    }

    #[test]
    fn aliases_preserve_years_and_canonical_relative_offsets() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        let original = cell(&layouts[0], 0, 1);
        let repeated = cell(&layouts[1], 0, 1);
        let binding = tables
            .bind(1, repeated.utf8_range[0], repeated.utf8_range[1])
            .unwrap()
            .unwrap();
        assert!(binding.alias);
        assert_eq!(binding.canonical_record, 0);
        assert_eq!(
            [binding.canonical_start, binding.canonical_end],
            original.utf8_range
        );
        assert_eq!((binding.row, binding.column), (0, 1));
        assert_eq!(binding.column_label, "2024");
        assert!(binding.row_label.is_empty());
        let original_binding = tables
            .bind(0, original.utf8_range[0], original.utf8_range[1])
            .unwrap()
            .unwrap();
        assert!(!original_binding.alias);
        let partial = tables
            .bind(1, repeated.utf8_range[0] + 1, repeated.utf8_range[1] - 1)
            .unwrap()
            .unwrap();
        assert_eq!(partial.canonical_start, original.utf8_range[0] + 1);
        assert_eq!(partial.canonical_end, original.utf8_range[1] - 1);
        assert_eq!(
            (partial.cell_prefix.as_str(), partial.cell_suffix.as_str()),
            ("2", "4")
        );
        assert!(tables.bind(3, 8, 12).unwrap().is_none());
    }

    #[test]
    fn identical_headers_in_distinct_tables_keep_independent_sources() {
        let (mut records, mut layouts) = fixture(&[0, 1, 2]);
        let (other_records, other_layouts) = fixture(&[0, 1, 2]);
        let offset = records.len();
        for mut record in other_records {
            record.id = format!("independent_{}", record.id);
            records.push(record);
        }
        for mut layout in other_layouts {
            layout.record += offset;
            layout.table_id = "independent_financials".into();
            layouts.push(layout);
        }

        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        let range = cell(&layouts[1], 0, 1).utf8_range;
        let first = tables.bind(1, range[0], range[1]).unwrap().unwrap();
        let second = tables
            .bind(1 + offset, range[0], range[1])
            .unwrap()
            .unwrap();
        assert_eq!(first.column_label, second.column_label);
        assert_eq!(first.column_label, "2024");
        assert_eq!(first.canonical_record, 0);
        assert_eq!(second.canonical_record, offset);
        assert_ne!(first.table_id, second.table_id);
        assert!(first.alias && second.alias);

        // Matching numeric text in separate tables must also retain its own
        // data-record provenance instead of collapsing into a shared source.
        let value_range = cell(&layouts[1], 1, 1).utf8_range;
        let first_value = tables
            .bind(1, value_range[0] + 1, value_range[1])
            .unwrap()
            .unwrap();
        let second_value = tables
            .bind(1 + offset, value_range[0] + 1, value_range[1])
            .unwrap()
            .unwrap();
        assert_eq!(first_value.row_label, second_value.row_label);
        assert_eq!(first_value.column_label, second_value.column_label);
        assert_eq!(first_value.canonical_record, 1);
        assert_eq!(second_value.canonical_record, 1 + offset);
        assert_ne!(first_value.table_id, second_value.table_id);
        assert!(!first_value.alias && !second_value.alias);
    }

    #[test]
    fn equal_values_at_distinct_coordinates_are_never_aliases() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        let bindings: Vec<_> = [(1, 1), (1, 2), (2, 1)]
            .into_iter()
            .map(|(row, column)| {
                let source = cell(&layouts[row], row, column);
                tables
                    .bind(row, source.utf8_range[0] + 1, source.utf8_range[1])
                    .unwrap()
                    .unwrap()
            })
            .collect();
        let locations: BTreeSet<_> = bindings
            .iter()
            .map(|b| (b.canonical_record, b.canonical_start, b.canonical_end))
            .collect();
        assert_eq!(locations.len(), 3);
        assert!(bindings.iter().all(|b| !b.alias && b.cell_prefix == "$"));
        assert_eq!(bindings[0].row_label, "Revenue");
        assert_eq!(bindings[0].column_label, "2024");
        assert_eq!(bindings[1].column_label, "2025");
        assert_eq!(bindings[2].row_label, "Cost");
    }

    #[test]
    fn validated_bindings_remain_bound_to_original_source_snapshot() {
        let (mut records, mut layouts) = fixture(&[0, 1, 2]);
        let source = cell(&layouts[1], 1, 1).utf8_range;
        let alias = cell(&layouts[1], 0, 1).utf8_range;
        let validated = ValidatedTables::new(&records, &layouts).unwrap();
        let baseline = validated
            .bind(1, source[0] + 1, source[1])
            .unwrap()
            .unwrap();
        let canonical_alias = validated.bind(1, alias[0], alias[1]).unwrap().unwrap();

        // Caller-owned inputs may be reused after construction. They must
        // never replace the digest-checked bytes or canonical coordinates.
        records[0].text = "forged header".into();
        records[1].text = "forged revenue".into();
        layouts[0].cells.clear();
        layouts[1].cells.clear();

        assert_eq!(
            validated
                .bind(1, source[0] + 1, source[1])
                .unwrap()
                .unwrap(),
            baseline
        );
        assert_eq!(
            validated.bind(1, alias[0], alias[1]).unwrap().unwrap(),
            canonical_alias
        );
        assert_eq!(baseline.row_label, "Revenue");
        assert_eq!(baseline.column_label, "2024");
        assert_eq!(canonical_alias.canonical_record, 0);
        assert!(canonical_alias.alias);
    }

    #[test]
    fn physical_columns_and_metadata_order_do_not_define_coordinates() {
        let (records, mut layouts) = fixture(&[2, 0, 1]);
        let source = cell(&layouts[1], 1, 2).clone();
        for layout in &mut layouts {
            layout.cells.reverse();
        }
        layouts.reverse();
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        let binding = tables
            .bind(1, source.utf8_range[0] + 1, source.utf8_range[1])
            .unwrap()
            .unwrap();
        assert_eq!((binding.row, binding.column), (1, 2));
        assert_eq!(binding.column_label, "2025");
        assert_eq!(binding.row_label, "Revenue");
    }

    #[test]
    fn binary_cell_lookup_preserves_gap_and_boundary_semantics() {
        let (records, mut layouts) = fixture(&[2, 0, 1]);
        for layout in &mut layouts {
            layout.cells.reverse();
        }
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        for layout in &layouts {
            let mut cells: Vec<_> = layout.cells.iter().collect();
            cells.sort_by_key(|cell| cell.utf8_range);
            for cell in &cells {
                let [start, end] = cell.utf8_range;
                if start < end {
                    assert!(tables.bind(layout.record, start, end).unwrap().is_some());
                }
            }
            for pair in cells.windows(2) {
                let [left_start, left_end] = pair[0].utf8_range;
                let [right_start, right_end] = pair[1].utf8_range;
                if left_end < right_start {
                    assert!(tables
                        .bind(layout.record, left_end, right_start)
                        .unwrap()
                        .is_none());
                }
                if left_start < left_end && right_start < right_end {
                    assert!(tables
                        .bind(layout.record, left_end - 1, right_start + 1)
                        .is_err());
                }
            }
        }
    }

    #[test]
    fn binary_lookup_matches_exhaustive_linear_overlap_reference() {
        // Compare every nonempty ASCII span, including spans wholly in gaps,
        // fully inside cells, and crossing one or multiple cell boundaries.
        // The oracle deliberately uses the caller's unsorted cell metadata.
        for order in [&[0, 1, 2][..], &[2, 0, 1][..], &[1, 2, 0][..]] {
            let (records, mut layouts) = fixture(order);
            for layout in &mut layouts {
                layout.cells.reverse();
            }
            let validated = ValidatedTables::new(&records, &layouts).unwrap();
            for layout in &layouts {
                let text = &records[layout.record].text;
                assert!(text.is_ascii());
                for start in 0..text.len() {
                    for end in start + 1..=text.len() {
                        let overlaps: Vec<_> = layout
                            .cells
                            .iter()
                            .filter(|cell| {
                                let [cell_start, cell_end] = cell.utf8_range;
                                cell_start < cell_end && start < cell_end && cell_start < end
                            })
                            .collect();
                        let result = validated.bind(layout.record, start, end);
                        match overlaps.as_slice() {
                            [] => assert!(
                                matches!(&result, Ok(None)),
                                "expected gap for record {}, span {start}..{end}: {result:?}",
                                layout.record
                            ),
                            [cell]
                                if cell.utf8_range[0] <= start
                                    && end <= cell.utf8_range[1] =>
                            {
                                let bound = result
                                    .unwrap_or_else(|error| {
                                        panic!(
                                            "unexpected binding error at {start}..{end}: {error}"
                                        )
                                    })
                                    .expect("contained cell span must bind");
                                assert_eq!((bound.row, bound.column), (cell.row, cell.column));
                            }
                            _ => assert!(
                                result.is_err(),
                                "expected partial-overlap error for record {}, span {start}..{end}: {result:?}",
                                layout.record
                            ),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn empty_corner_does_not_hide_overlap_with_next_cell() {
        let records = [record("header", "a 2024"), record("data", "Revenue 10")];
        let layouts = [
            TableRecordLayout {
                record: 0,
                table_id: "edge".into(),
                cells: vec![
                    TableCell {
                        row: 0,
                        column: 0,
                        utf8_range: [2, 2],
                        cell: String::new(),
                    },
                    TableCell {
                        row: 0,
                        column: 1,
                        utf8_range: [2, 6],
                        cell: "2024".into(),
                    },
                ],
            },
            TableRecordLayout {
                record: 1,
                table_id: "edge".into(),
                cells: vec![
                    TableCell {
                        row: 1,
                        column: 0,
                        utf8_range: [0, 7],
                        cell: "Revenue".into(),
                    },
                    TableCell {
                        row: 1,
                        column: 1,
                        utf8_range: [8, 10],
                        cell: "10".into(),
                    },
                ],
            },
        ];
        let tables = ValidatedTables::new(&records, &layouts).unwrap();
        assert!(tables.bind(0, 0, 1).unwrap().is_none());
        assert_eq!(tables.bind(0, 2, 4).unwrap().unwrap().column_label, "2024");
        let error = tables.bind(0, 1, 3).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("span partially overlaps a table cell"),
            "unexpected boundary rejection: {error}"
        );
        // Exhaust every possible nonempty span in the header containing an
        // empty corner. The empty declaration must never mask a real cell.
        for start in 0..records[0].text.len() {
            for end in start + 1..=records[0].text.len() {
                let overlaps_header = start < 6 && end > 2;
                let result = tables.bind(0, start, end);
                if !overlaps_header {
                    assert!(
                        matches!(&result, Ok(None)),
                        "unexpected mapping for corner span {start}..{end}: {result:?}"
                    );
                } else if 2 <= start && end <= 6 {
                    let bound = result.unwrap().expect("header cell should bind");
                    assert_eq!((bound.row, bound.column), (0, 1));
                    assert_eq!(bound.column_label, "2024");
                } else {
                    assert!(
                        result.is_err(),
                        "partial overlap must fail for corner span {start}..{end}: {result:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn utf8_context_is_literal_and_partial_cell_overlap_is_rejected() {
        let headers = ["Métrica", "Exercício 2025"];
        let (header, h) = serialize_row(0, 0, &headers, &headers, &[0, 1]);
        let (data, d) = serialize_row(
            1,
            1,
            &headers,
            &["Receita líquida", "R$\u{a0}10\u{202f}mil"],
            &[0, 1],
        );
        let source = cell(&d, 1, 1);
        let start = source.utf8_range[0] + "R$\u{a0}".len();
        let tables = ValidatedTables::new(&[header, data], &[h, d.clone()]).unwrap();
        let binding = tables.bind(1, start, start + 2).unwrap().unwrap();
        assert_eq!(binding.row_label, "Receita líquida");
        assert_eq!(binding.column_label, "Exercício 2025");
        assert_eq!(binding.cell_prefix, "R$\u{a0}");
        assert_eq!(binding.cell_suffix, "\u{202f}mil");
        assert!(tables.bind(1, source.utf8_range[0] - 1, start + 2).is_err());
        assert!(tables.bind(1, start, source.utf8_range[1] + 1).is_err());
        assert!(tables.bind(1, source.utf8_range[0] + 3, start + 2).is_err());
        assert!(tables.bind(1, start, start).is_err());
        assert!(tables.bind(9, 0, 1).is_err());
        assert!(tables.bind(1, 0, 3).unwrap().is_none());
    }

    #[test]
    fn forged_sources_coordinates_and_surfaces_fail_closed() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        let mut forged = records.clone();
        forged[0].sha256 = "0".repeat(64);
        assert!(ValidatedTables::new(&forged, &layouts).is_err());
        let mut forged = layouts.clone();
        forged[1].cells[1].cell = "2023".into();
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells[1].column = 2;
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.last_mut().unwrap().column = 1;
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.last_mut().unwrap().row = 2;
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells[0].utf8_range = [usize::MAX, usize::MAX];
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        let duplicate = forged[1].cells[1].clone();
        forged[1].cells.push(duplicate);
        assert!(ValidatedTables::new(&records, &forged).is_err());
    }

    #[test]
    fn missing_or_duplicate_layout_structure_is_rejected() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        assert!(ValidatedTables::new(&records, &layouts[1..]).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.retain(|c| c.row == 0 || c.column != 0);
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.last_mut().unwrap().column = 99;
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged.push(layouts[1].clone());
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.retain(|c| c.row == 0);
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].record = records.len();
        assert!(ValidatedTables::new(&records, &forged).is_err());
        let mut forged = layouts.clone();
        forged[1].cells.clear();
        assert!(ValidatedTables::new(&records, &forged).is_err());
    }

    #[test]
    fn empty_cells_cannot_forge_table_axes_or_values() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        for (record_index, row, column) in [(0, 0, 1), (1, 1, 0), (1, 1, 1)] {
            let mut forged = layouts.clone();
            let target = forged[record_index]
                .cells
                .iter_mut()
                .find(|cell| cell.row == row && cell.column == column)
                .unwrap();
            target.utf8_range[1] = target.utf8_range[0];
            target.cell.clear();
            let error = ValidatedTables::new(&records, &forged).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("table cell surface or UTF-8 range mismatch"),
                "unexpected empty-cell rejection: {error}"
            );
        }
        // The intentionally blank upper-left header corner remains valid.
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
    }

    #[test]
    fn whitespace_only_cells_cannot_replace_labels_or_values() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        for (record_index, row, column) in [(0, 0, 1), (1, 0, 1), (1, 1, 0), (1, 1, 1)] {
            let mut forged = layouts.clone();
            let target = forged[record_index]
                .cells
                .iter_mut()
                .find(|cell| cell.row == row && cell.column == column)
                .unwrap();
            let start = target.utf8_range[0];
            assert_eq!(&records[record_index].text[start - 1..start], " ");
            target.utf8_range = [start - 1, start];
            target.cell = " ".into();
            let error = ValidatedTables::new(&records, &forged).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("table cell surface or UTF-8 range mismatch"),
                "unexpected whitespace-cell rejection: {error}"
            );
        }
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
    }

    #[test]
    fn distinct_spans_cannot_claim_duplicate_logical_coordinates() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        for index in [0, 1] {
            let mut forged = layouts.clone();
            let duplicate = forged[index]
                .cells
                .iter()
                .find(|cell| cell.column == 1 && cell.row == 0)
                .unwrap()
                .clone();
            let target = forged[index]
                .cells
                .iter_mut()
                .find(|cell| cell.column == 2 && cell.row == 0)
                .unwrap();
            target.column = duplicate.column;
            assert_ne!(target.utf8_range, duplicate.utf8_range);
            let error = ValidatedTables::new(&records, &forged).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("duplicate table cell coordinate within record"),
                "unexpected coordinate rejection: {error}"
            );
        }
        // Identical textual values in different columns remain independent.
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
    }

    #[test]
    fn identical_headers_keep_distinct_column_identity() {
        let headers = ["", "2025", "2025"];
        let (h, hl) = serialize_row(0, 0, &headers, &headers, &[0, 1, 2]);
        let (d, dl) = serialize_row(1, 1, &headers, &["Revenue", "10", "10"], &[0, 1, 2]);
        let tables = ValidatedTables::new(&[h, d], &[hl.clone(), dl.clone()]).unwrap();
        for column in 1..=2 {
            let alias = cell(&dl, 0, column);
            let original = cell(&hl, 0, column);
            let bound = tables
                .bind(1, alias.utf8_range[0], alias.utf8_range[1])
                .unwrap()
                .unwrap();
            assert_eq!(bound.column, column);
            assert_eq!(bound.canonical_start, original.utf8_range[0]);
            assert_eq!(bound.canonical_end, original.utf8_range[1]);
        }
    }

    #[test]
    fn record_integrity_and_exact_record_budget_are_enforced() {
        let mut records: Vec<_> = (0..MAX_RECORDS)
            .map(|i| record(&format!("r{i}"), "1"))
            .collect();
        assert!(ValidatedTables::new(&records, &[]).is_ok());
        records.push(record("overflow", "1"));
        assert!(ValidatedTables::new(&records, &[]).is_err());
        assert!(ValidatedTables::new(&[], &[]).is_err());
        assert!(ValidatedTables::new(&[record("same", "1"), record("same", "2")], &[]).is_err());
        assert!(ValidatedTables::new(&[record("", "1")], &[]).is_err());
        assert!(ValidatedTables::new(&[record("  ", "1")], &[]).is_err());
        assert!(ValidatedTables::new(&[record("\t", "1")], &[]).is_err());
        assert!(ValidatedTables::new(&[record("source\nforged", "1")], &[]).is_err());
        assert!(ValidatedTables::new(&[record("source\0forged", "1")], &[]).is_err());
        assert!(ValidatedTables::new(&[record(&"i".repeat(129), "1")], &[]).is_err());
        assert!(
            ValidatedTables::new(&[record("large", &"x".repeat(MAX_RECORD_BYTES))], &[]).is_ok()
        );
        assert!(
            ValidatedTables::new(&[record("large", &"x".repeat(MAX_RECORD_BYTES + 1))], &[])
                .is_err()
        );
    }

    #[test]
    fn table_identity_requires_non_whitespace_content() {
        let (records, layouts) = fixture(&[0, 1, 2]);
        for invalid in ["", "  ", "\t", "\n", "table\nforged", "table\0forged"] {
            let mut forged = layouts.clone();
            forged[0].table_id = invalid.into();
            let error = ValidatedTables::new(&records, &forged).unwrap_err();
            assert!(
                error.to_string().contains("invalid table identity"),
                "unexpected table identity rejection: {error}"
            );
        }
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
    }

    #[test]
    fn exact_cell_budget_is_allowed_and_one_more_is_rejected() {
        let mut records = Vec::new();
        let mut layouts = Vec::new();
        for row in 0..8 {
            records.push(record(&format!("r{row}"), &"x ".repeat(1024)));
            layouts.push(TableRecordLayout {
                record: row,
                table_id: "wide".into(),
                cells: (0..1024)
                    .map(|column| TableCell {
                        row,
                        column,
                        utf8_range: [column * 2, column * 2 + 1],
                        cell: "x".into(),
                    })
                    .collect(),
            });
        }
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
        records.push(record("extra", "x"));
        layouts.push(TableRecordLayout {
            record: 8,
            table_id: "wide".into(),
            cells: vec![TableCell {
                row: 8,
                column: 0,
                utf8_range: [0, 1],
                cell: "x".into(),
            }],
        });
        assert!(ValidatedTables::new(&records, &layouts).is_err());
    }

    #[test]
    fn coordinates_at_the_limit_are_valid_and_overflow_is_rejected() {
        let records = [record("header", "label year"), record("row", "Sales 10")];
        let mut layouts = vec![
            TableRecordLayout {
                record: 0,
                table_id: "edge".into(),
                cells: vec![
                    TableCell {
                        row: 0,
                        column: 0,
                        utf8_range: [0, 5],
                        cell: "label".into(),
                    },
                    TableCell {
                        row: 0,
                        column: MAX_COORDINATE,
                        utf8_range: [6, 10],
                        cell: "year".into(),
                    },
                ],
            },
            TableRecordLayout {
                record: 1,
                table_id: "edge".into(),
                cells: vec![
                    TableCell {
                        row: MAX_COORDINATE,
                        column: 0,
                        utf8_range: [0, 5],
                        cell: "Sales".into(),
                    },
                    TableCell {
                        row: MAX_COORDINATE,
                        column: MAX_COORDINATE,
                        utf8_range: [6, 8],
                        cell: "10".into(),
                    },
                ],
            },
        ];
        assert!(ValidatedTables::new(&records, &layouts).is_ok());
        layouts[1].cells[1].column = MAX_COORDINATE + 1;
        assert!(ValidatedTables::new(&records, &layouts).is_err());
    }

    #[test]
    fn layout_and_cell_serialization_reject_unknown_fields() {
        assert!(serde_json::from_value::<TableRecordLayout>(json!({
            "record":0,"table_id":"t","cells":[],"trusted":true
        }))
        .is_err());
        assert!(serde_json::from_value::<TableCell>(json!({
            "row":0,"column":0,"utf8_range":[0,1],"cell":"1","canonical":true
        }))
        .is_err());
    }
}
