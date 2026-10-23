//! Bounded 2DA preview index. Keep one byte buffer and one range per row;
//! cells are borrowed from that buffer only while the visible rows are drawn.

use std::{
    borrow::Cow,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

// 400k padded, 35-column appearance rows fit in 256 MiB. Index storage is
// at most 4 MiB; no per-cell index or decoded copy of the whole file is kept.
pub const MAX_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_ROWS: usize = 500_000;
pub const MAX_COLUMNS: usize = 256; // Excludes the Row ID column.
const MAX_CELL_BYTES: usize = 4096;
const MAX_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub struct Table {
    bytes: Vec<u8>,
    headers: Vec<Range<u32>>,
    rows: Vec<Range<u32>>,
    pub column_characters: Vec<usize>,
    pub extra_cells_line: Option<usize>,
}

impl Table {
    pub fn parse(bytes: Vec<u8>, cancel: &AtomicBool) -> Result<Self, String> {
        Self::parse_with_limits(bytes, cancel, MAX_BYTES, MAX_ROWS, MAX_COLUMNS)
    }

    fn parse_with_limits(
        bytes: Vec<u8>,
        cancel: &AtomicBool,
        max_bytes: usize,
        max_rows: usize,
        max_columns: usize,
    ) -> Result<Self, String> {
        if bytes.len() > max_bytes {
            return Err(format!("2DA preview exceeds the {max_bytes}-byte limit"));
        }
        let mut table = Self {
            bytes,
            headers: Vec::new(),
            rows: Vec::new(),
            column_characters: Vec::new(),
            extra_cells_line: None,
        };
        let mut signature_seen = false;
        let mut headers_seen = false;
        let mut offset = 0;
        for (line_number, raw_line) in table.bytes.split(|byte| *byte == b'\n').enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("2DA preview cancelled".into());
            }
            let start = offset;
            offset += raw_line.len() + 1;
            if raw_line.len() > MAX_LINE_BYTES {
                return Err(format!(
                    "2DA line {} exceeds the {MAX_LINE_BYTES}-byte line limit",
                    line_number + 1
                ));
            }
            let line = raw_line.trim_ascii();
            if line.is_empty() {
                continue;
            }
            if !signature_seen {
                // A UTF-8 BOM is common in hand-edited text files.
                if line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line) != b"2DA V2.0" {
                    return Err("Expected a 2DA V2.0 signature".into());
                }
                signature_seen = true;
                continue;
            }
            if line.starts_with(b"DEFAULT:") {
                // DEFAULT specifies missing-cell semantics, not a table row.
                // Keep displaying explicit cells as the previous preview did.
                continue;
            }
            let mut count = 0;
            for cell in Cells::new(raw_line) {
                let cell =
                    cell.map_err(|error| format!("2DA line {}: {error}", line_number + 1))?;
                let limit = max_columns + usize::from(headers_seen);
                if count == limit {
                    return Err(format!(
                        "2DA line {} exceeds the {max_columns}-column limit",
                        line_number + 1
                    ));
                }
                if headers_seen {
                    if count >= table.column_characters.len() {
                        table
                            .column_characters
                            .try_reserve(1)
                            .map_err(|_| "Could not allocate 2DA column widths")?;
                        table.column_characters.push(0);
                        table.extra_cells_line.get_or_insert(line_number + 1);
                    }
                    table.column_characters[count] =
                        table.column_characters[count].max(cell.characters);
                } else {
                    table
                        .headers
                        .try_reserve(1)
                        .map_err(|_| "Could not allocate 2DA headers")?;
                    let begin = start + cell.range.start;
                    let end = start + cell.range.end;
                    table.headers.push(begin as u32..end as u32);
                }
                count += 1;
            }
            if !headers_seen {
                table
                    .column_characters
                    .try_reserve_exact(count + 1)
                    .map_err(|_| "Could not allocate 2DA column widths")?;
                table.column_characters.resize(count + 1, 0);
                headers_seen = true;
            } else {
                if table.rows.len() == max_rows {
                    return Err(format!("2DA preview exceeds the {max_rows}-row limit"));
                }
                if table.rows.len() == table.rows.capacity() {
                    // Fixed growth avoids reserving the maximum for small files
                    // and avoids a doubling allocation near the row budget.
                    table
                        .rows
                        .try_reserve_exact((max_rows - table.rows.len()).min(4096))
                        .map_err(|_| "Could not allocate the 2DA row index")?;
                }
                table
                    .rows
                    .push(start as u32..(start + raw_line.len()) as u32);
            }
        }
        if !signature_seen {
            return Err("Empty 2DA file".into());
        }
        if !headers_seen {
            return Err("2DA column header is missing".into());
        }
        Ok(table)
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn headers(&self) -> impl Iterator<Item = Cow<'_, str>> {
        std::iter::once(Cow::Borrowed("Row ID"))
            .chain(
                self.headers.iter().map(|range| {
                    display_cell(&self.bytes[range.start as usize..range.end as usize])
                }),
            )
            .chain(
                (self.headers.len() + 1..self.column_characters.len())
                    .map(|column| Cow::Owned(format!("Extra {}", column - self.headers.len()))),
            )
    }

    pub fn row(&self, index: usize) -> impl Iterator<Item = Cow<'_, str>> {
        let range = &self.rows[index];
        let line = &self.bytes[range.start as usize..range.end as usize];
        // The complete buffer was validated before publication and is immutable.
        Cells::new(line).map(|cell| display_cell(&line[cell.expect("validated 2DA cell").range]))
    }

    #[cfg(test)]
    pub fn storage_bytes(&self) -> usize {
        self.bytes.capacity()
            + self.rows.capacity() * size_of::<Range<u32>>()
            + self.headers.capacity() * size_of::<Range<u32>>()
            + self.column_characters.capacity() * size_of::<usize>()
    }
}

fn display_cell(bytes: &[u8]) -> Cow<'_, str> {
    let text = String::from_utf8_lossy(bytes);
    if text.contains('"') {
        Cow::Owned(text.replace('"', ""))
    } else {
        text
    }
}

struct Cell {
    range: Range<usize>,
    characters: usize,
}

struct Cells<'a> {
    line: &'a [u8],
    position: usize,
}

impl<'a> Cells<'a> {
    fn new(line: &'a [u8]) -> Self {
        Self { line, position: 0 }
    }
}

impl Iterator for Cells<'_> {
    type Item = Result<Cell, &'static str>;

    fn next(&mut self) -> Option<Self::Item> {
        while self.position < self.line.len() && self.line[self.position].is_ascii_whitespace() {
            self.position += 1;
        }
        let start = self.position;
        if start == self.line.len() {
            return None;
        }
        let mut quoted = false;
        let mut characters = 0;
        while self.position < self.line.len() {
            let byte = self.line[self.position];
            if byte.is_ascii_whitespace() && !quoted {
                break;
            }
            if self.position - start == MAX_CELL_BYTES {
                self.position = self.line.len();
                return Some(Err("cell exceeds the 4096-byte preview limit"));
            }
            if byte == b'"' {
                quoted = !quoted;
            } else {
                // ASCII uses the preview's monospace width. Conservatively
                // allow extra space for non-ASCII/legacy bytes and wide glyphs.
                characters += if byte.is_ascii() { 1 } else { 2 };
            }
            self.position += 1;
        }
        if quoted {
            return Some(Err("unterminated quoted cell"));
        }
        Some(Ok(Cell {
            range: start..self.position,
            characters,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &[u8]) -> Result<Table, String> {
        Table::parse(text.to_vec(), &AtomicBool::new(false))
    }

    #[test]
    fn complete_table_includes_row_255_and_rows_past_old_byte_limit() {
        let mut text = String::from("2DA V2.0\n\nLABEL TIME\n");
        for row in 0..=255 {
            text.push_str(&format!("{row} Level{row} 7625\n"));
        }
        let table = parse(text.as_bytes()).unwrap();
        assert_eq!(table.row_count(), 256);
        assert_eq!(
            table.row(255).collect::<Vec<_>>(),
            ["255", "Level255", "7625"]
        );
        text.push_str(&" \n".repeat(140_000));
        text.push_str("256 Level256 7625\n");
        assert_eq!(
            parse(text.as_bytes()).unwrap().row(256).next().unwrap(),
            "256"
        );
    }

    #[test]
    fn quotes_defaults_crlf_empty_cells_and_legacy_bytes() {
        let table = parse(b"\xef\xbb\xbf2DA V2.0\r\n\r\nDEFAULT: ****\r\nLABEL VALUE\r\n42 \"Dynamic Dwarf\" 6\r\n7 \"\" ****\r\n9 caf\xe9\r\n").unwrap();
        assert_eq!(
            table.headers().collect::<Vec<_>>(),
            ["Row ID", "LABEL", "VALUE"]
        );
        assert_eq!(
            table.row(0).collect::<Vec<_>>(),
            ["42", "Dynamic Dwarf", "6"]
        );
        assert_eq!(table.row(1).collect::<Vec<_>>(), ["7", "", "****"]);
        assert_eq!(table.row(2).collect::<Vec<_>>(), ["9", "caf\u{fffd}"]);
        assert_eq!(parse(b"2DA V2.0\nLABEL\n").unwrap().row_count(), 0);
    }

    #[test]
    fn irregular_community_rows_preserve_extra_cells_with_a_warning() {
        let table = parse(b"2DA V2.0\nLABEL\n0 a\n1 b extra another\n2 c\n").unwrap();
        assert_eq!(table.extra_cells_line, Some(4));
        assert_eq!(
            table.headers().collect::<Vec<_>>(),
            ["Row ID", "LABEL", "Extra 1", "Extra 2"]
        );
        assert_eq!(
            table.row(1).collect::<Vec<_>>(),
            ["1", "b", "extra", "another"]
        );
        assert_eq!(table.row(2).collect::<Vec<_>>(), ["2", "c"]);
    }

    #[test]
    fn malformed_and_excessive_input_fails_without_partial_table() {
        for text in [
            b"".as_slice(),
            b"invalid\nLABEL\n",
            b"2DA V2.0\n",
            b"2DA V2.0\nLABEL\n0 \"open\n",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
        let cancel = AtomicBool::new(false);
        let text = b"2DA V2.0\nA B\n0 a b\n1 c d\n";
        for (bytes, rows, columns, message) in [
            (10, 10, 10, "byte"),
            (100, 1, 10, "row"),
            (100, 10, 1, "column"),
        ] {
            assert!(
                Table::parse_with_limits(text.to_vec(), &cancel, bytes, rows, columns)
                    .unwrap_err()
                    .contains(message)
            );
        }
        assert!(
            parse(format!("2DA V2.0\nA\n0 {}\n", "x".repeat(MAX_CELL_BYTES + 1)).as_bytes())
                .unwrap_err()
                .contains("cell")
        );
        assert!(
            parse(format!("2DA V2.0\nA\n{}", " ".repeat(MAX_LINE_BYTES + 1)).as_bytes())
                .unwrap_err()
                .contains("line")
        );
        assert!(
            Table::parse(text.to_vec(), &AtomicBool::new(true))
                .unwrap_err()
                .contains("cancelled")
        );
    }
}
