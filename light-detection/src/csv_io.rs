//! CSV files without a header. Reading is strict: a row that does not parse is an error, never
//! skipped, because skipping would shift every later light to the wrong index.
//!
//! - View files (one per side): `x,y,confidence` in pixels, row i is light i. A confidence of
//!   `-inf`, which the old configurator wrote when OpenCV found nothing, is read as 0. Pixel
//!   coordinates are at most [`MAX_PIXEL_COORDINATE`]. The file must end with a line break, so
//!   a file cut off inside its last row is an error.
//! - Points files: `x,y,z`, unconfident positions written as `-1,-1,-1`.
//! - Coordinate lists: `x,y,z`, read and written as they are. They may be hand-edited, so the
//!   last row may lack its line break.
//!
//! Line breaks: LF and CRLF both work, and a UTF-8 byte order mark at the start is ignored.
//! A blank line followed by any other line is an error, because skipping it would shift every
//! later light to the wrong index. Blank lines after the last row are accepted.

use std::{
    io::{Read, Write},
    str::FromStr,
};

use itertools::Itertools;

use crate::{Detection, MAX_PIXEL_COORDINATE, Position, WithConfidence};

/// The UTF-8 byte order mark, which some editors put at the start of a file.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The kind named in errors for a pixel coordinate. Keep it in step with
/// [`MAX_PIXEL_COORDINATE`].
const PIXEL_KIND: &str = "pixel coordinate from 0 to 65535";

/// Errors from reading or writing CSV files.
#[derive(Debug, thiserror::Error)]
pub enum CsvError {
    #[error("line {line}: expected {expected} fields, found {found}")]
    FieldCount {
        line: u64,
        expected: usize,
        found: usize,
    },

    #[error("line {line}, field {column}: {value:?} is not a valid {kind}")]
    InvalidField {
        line: u64,
        column: usize,
        value: String,
        kind: &'static str,
    },

    /// A blank line with a row after it. Skipping it would shift the lights after it.
    #[error(
        "line {line}: blank line before the end of the file; blank lines are not allowed between rows"
    )]
    BlankLine { line: u64 },

    /// The last row has no line break, so it may have been cut off.
    #[error(
        "line {line}: the file ends without a line break, so its last row may be cut off; the file may be incomplete"
    )]
    MissingLineBreak { line: u64 },

    #[error(transparent)]
    Csv(#[from] csv::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Reads a view file. Every row must be `x,y,confidence`. A confidence of `-inf` becomes 0.
/// Pixel coordinates above [`MAX_PIXEL_COORDINATE`] are rejected, and so is a file whose last
/// row has no line break.
pub fn read_view<R: Read>(reader: R) -> Result<Vec<Detection>, CsvError> {
    let bytes = read_all(reader)?;
    check_blank_lines(&bytes)?;
    check_last_line_break(&bytes)?;
    parse_rows(&bytes, |record, line| {
        expect_fields(record, 3, line)?;
        Ok(WithConfidence {
            inner: (pixel(record, 0, line)?, pixel(record, 1, line)?),
            confidence: confidence(record, 2, line)?,
        })
    })
}

/// Writes a view file, one `x,y,confidence` row per detection.
pub fn write_view<W: Write>(writer: W, detections: &[Detection]) -> Result<(), CsvError> {
    let mut csv = writer_builder().from_writer(writer);
    for detection in detections {
        csv.serialize((detection.inner.0, detection.inner.1, detection.confidence))?;
    }
    csv.flush()?;
    Ok(())
}

/// Reads a list of `x,y,z` coordinates.
pub fn read_coordinates<R: Read>(reader: R) -> Result<Vec<(f64, f64, f64)>, CsvError> {
    let bytes = read_all(reader)?;
    check_blank_lines(&bytes)?;
    parse_rows(&bytes, |record, line| {
        expect_fields(record, 3, line)?;
        Ok((
            number(record, 0, line, "coordinate")?,
            number(record, 1, line, "coordinate")?,
            number(record, 2, line, "coordinate")?,
        ))
    })
}

/// Writes a list of `x,y,z` coordinates.
pub fn write_coordinates<W: Write>(
    writer: W,
    coordinates: &[(f64, f64, f64)],
) -> Result<(), CsvError> {
    let mut csv = writer_builder().from_writer(writer);
    for &coordinate in coordinates {
        csv.serialize(coordinate)?;
    }
    csv.flush()?;
    Ok(())
}

/// Writes positions as `x,y,z`. Unconfident positions are written as `-1,-1,-1`.
pub fn write_positions<W: Write>(writer: W, positions: &[Position]) -> Result<(), CsvError> {
    let coordinates = positions
        .iter()
        .map(|position| {
            if position.confident() {
                (position.inner[0], position.inner[1], position.inner[2])
            } else {
                (-1.0, -1.0, -1.0)
            }
        })
        .collect_vec();
    write_coordinates(writer, &coordinates)
}

fn writer_builder() -> csv::WriterBuilder {
    let mut builder = csv::WriterBuilder::new();
    builder.has_headers(false);
    builder
}

/// Reads the whole input. The files are small (one row per light), and reading them whole lets
/// the line checks see the file before any row is parsed.
fn read_all<R: Read>(mut reader: R) -> Result<Vec<u8>, CsvError> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The input without its byte order mark, if it has one.
fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
}

/// A line without its `\r`, so that CRLF and LF look the same.
fn content(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Fails on a blank line that has any other line after it. Blank lines after the last row are
/// fine.
fn check_blank_lines(bytes: &[u8]) -> Result<(), CsvError> {
    let mut first_blank = None;
    for (index, line) in without_bom(bytes).split(|&byte| byte == b'\n').enumerate() {
        // The piece after a final line break is not a line, and it is never followed by one.
        let line_number = index as u64 + 1;
        if content(line).is_empty() {
            first_blank.get_or_insert(line_number);
        } else if let Some(line) = first_blank {
            return Err(CsvError::BlankLine { line });
        }
    }
    Ok(())
}

/// Fails when the last row has no line break. A file with no rows, or one that ends with a line
/// break (possibly followed by blank lines), is fine.
fn check_last_line_break(bytes: &[u8]) -> Result<(), CsvError> {
    let body = without_bom(bytes);
    if body.is_empty() || body.ends_with(b"\n") {
        return Ok(());
    }
    let last = body
        .rsplit(|&byte| byte == b'\n')
        .next()
        .unwrap_or_default();
    if content(last).is_empty() {
        return Ok(());
    }
    let line = body.iter().filter(|&&byte| byte == b'\n').count() as u64 + 1;
    Err(CsvError::MissingLineBreak { line })
}

/// Parses every record with `parse_row`, which gets the record and its line number. The first
/// error stops the read. Blank lines have been checked by the caller and are skipped here.
fn parse_rows<T>(
    bytes: &[u8],
    mut parse_row: impl FnMut(&csv::StringRecord, u64) -> Result<T, CsvError>,
) -> Result<Vec<T>, CsvError> {
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(bytes);
    let mut rows = Vec::new();
    for record in csv.records() {
        let record = record?;
        let line = record.position().map_or(0, |position| position.line());
        rows.push(parse_row(&record, line)?);
    }
    Ok(rows)
}

fn expect_fields(record: &csv::StringRecord, expected: usize, line: u64) -> Result<(), CsvError> {
    if record.len() != expected {
        return Err(CsvError::FieldCount {
            line,
            expected,
            found: record.len(),
        });
    }
    Ok(())
}

fn field<T: FromStr>(
    record: &csv::StringRecord,
    index: usize,
    line: u64,
    kind: &'static str,
) -> Result<T, CsvError> {
    let value = &record[index];
    value.parse::<T>().map_err(|_| CsvError::InvalidField {
        line,
        column: index + 1,
        value: value.to_owned(),
        kind,
    })
}

/// A pixel coordinate, at most [`MAX_PIXEL_COORDINATE`]. Larger numbers would overflow the
/// normalization, so they are rejected here.
fn pixel(record: &csv::StringRecord, index: usize, line: u64) -> Result<usize, CsvError> {
    let value = field::<usize>(record, index, line, PIXEL_KIND)?;
    if value > MAX_PIXEL_COORDINATE {
        return Err(CsvError::InvalidField {
            line,
            column: index + 1,
            value: record[index].to_owned(),
            kind: PIXEL_KIND,
        });
    }
    Ok(value)
}

/// A finite floating point number. `NaN` and infinities are rejected as invalid.
fn number(
    record: &csv::StringRecord,
    index: usize,
    line: u64,
    kind: &'static str,
) -> Result<f64, CsvError> {
    finite(
        field::<f64>(record, index, line, kind)?,
        record,
        index,
        line,
        kind,
    )
}

/// The confidence of a detection: a finite number, or `-inf`, which the old configurator wrote
/// for "nothing found" and which becomes 0. `NaN` and `+inf` are rejected as invalid.
fn confidence(record: &csv::StringRecord, index: usize, line: u64) -> Result<f64, CsvError> {
    let value = field::<f64>(record, index, line, "confidence")?;
    if value == f64::NEG_INFINITY {
        return Ok(0.0);
    }
    finite(value, record, index, line, "confidence")
}

fn finite(
    value: f64,
    record: &csv::StringRecord,
    index: usize,
    line: u64,
    kind: &'static str,
) -> Result<f64, CsvError> {
    if !value.is_finite() {
        return Err(CsvError::InvalidField {
            line,
            column: index + 1,
            value: record[index].to_owned(),
            kind,
        });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use nalgebra::Vector3;

    use super::*;
    use crate::NOT_DETECTED;

    fn position(x: f64, y: f64, z: f64, confidence: f64) -> Position {
        WithConfidence {
            inner: Vector3::new(x, y, z),
            confidence,
        }
    }

    #[test]
    fn read_view_parses_rows_in_order() {
        let rows = read_view("1,2,0.9\n0,0,0\n".as_bytes()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].inner, (1, 2));
        assert_eq!(rows[0].confidence, 0.9);
        assert_eq!(rows[1], NOT_DETECTED);
    }

    #[test]
    fn read_view_rejects_a_blank_line_before_a_row() {
        // Skipping the blank line would move light 1 to index 1 and the row after it to index 1.
        assert!(matches!(
            read_view("1,2,0.5\n\n3,4,0.5\n".as_bytes()),
            Err(CsvError::BlankLine { line: 2 })
        ));
    }

    #[test]
    fn read_view_accepts_blank_lines_after_the_last_row() {
        let rows = read_view("1,2,0.5\n3,4,0.5\n\n\n".as_bytes()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].inner, (3, 4));
    }

    #[test]
    fn read_view_accepts_crlf_and_a_byte_order_mark() {
        let rows = read_view("1,2,0.5\r\n3,4,0.5\r\n".as_bytes()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].inner, (3, 4));

        let rows = read_view("\u{feff}1,2,0.5\n3,4,0.5\n".as_bytes()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].inner, (1, 2));
    }

    #[test]
    fn read_view_reports_the_line_of_a_crlf_blank_line() {
        assert!(matches!(
            read_view("1,2,0.5\r\n\r\n3,4,0.5\r\n".as_bytes()),
            Err(CsvError::BlankLine { line: 2 })
        ));
        // A blank line after a byte order mark is still line 1.
        assert!(matches!(
            read_view("\u{feff}\n1,2,0.5\n".as_bytes()),
            Err(CsvError::BlankLine { line: 1 })
        ));
    }

    #[test]
    fn read_coordinates_rejects_a_blank_line_before_a_row() {
        assert!(matches!(
            read_coordinates("1,2,3\n\n4,5,6\n".as_bytes()),
            Err(CsvError::BlankLine { line: 2 })
        ));
        assert!(matches!(
            read_coordinates("\n1,2,3\n".as_bytes()),
            Err(CsvError::BlankLine { line: 1 })
        ));
    }

    #[test]
    fn read_coordinates_accepts_blank_lines_after_the_last_row() {
        let coordinates = read_coordinates("1,2,3\r\n4,5,6\r\n\r\n".as_bytes()).unwrap();
        assert_eq!(coordinates, vec![(1.0, 2.0, 3.0), (4.0, 5.0, 6.0)]);
    }

    #[test]
    fn read_view_rejects_a_last_row_without_a_line_break() {
        // A file cut off inside its last row: "104,246,0.9" was cut to "104,246,0".
        assert!(matches!(
            read_view("1,2,0.9\n104,246,0".as_bytes()),
            Err(CsvError::MissingLineBreak { line: 2 })
        ));
        assert!(matches!(
            read_view("1,2,0.9\n104,246,0.9\r".as_bytes()),
            Err(CsvError::MissingLineBreak { line: 2 })
        ));
        assert!(matches!(
            read_view("\u{feff}1,2,0.9".as_bytes()),
            Err(CsvError::MissingLineBreak { line: 1 })
        ));
    }

    #[test]
    fn read_view_accepts_empty_input_and_crlf_endings() {
        assert!(read_view("".as_bytes()).unwrap().is_empty());
        assert!(read_view("\n".as_bytes()).unwrap().is_empty());
        assert!(read_view("\u{feff}".as_bytes()).unwrap().is_empty());
        assert_eq!(read_view("1,2,0.9\r\n".as_bytes()).unwrap().len(), 1);
        // A last row with a line break but with blank lines after it is fine.
        assert_eq!(read_view("1,2,0.9\n\r\n".as_bytes()).unwrap().len(), 1);
    }

    #[test]
    fn read_coordinates_does_not_need_a_last_line_break() {
        assert_eq!(
            read_coordinates("1,2,3\n4,5,6".as_bytes()).unwrap(),
            vec![(1.0, 2.0, 3.0), (4.0, 5.0, 6.0)]
        );
    }

    #[test]
    fn read_view_rejects_pixels_above_the_maximum() {
        assert_eq!(
            read_view("65535,65535,0.5\n".as_bytes()).unwrap()[0].inner,
            (65_535, 65_535)
        );
        assert!(matches!(
            read_view("65536,0,0.5\n".as_bytes()),
            Err(CsvError::InvalidField {
                line: 1,
                column: 1,
                ..
            })
        ));
        assert!(matches!(
            read_view("1,65536,0.5\n".as_bytes()),
            Err(CsvError::InvalidField {
                line: 1,
                column: 2,
                ..
            })
        ));
        // The example that used to overflow in normalize.
        assert!(matches!(
            read_view("9223372036854775808,0,0\n5,1,1\n9,2,1\n".as_bytes()),
            Err(CsvError::InvalidField {
                line: 1,
                column: 1,
                ..
            })
        ));
    }

    #[test]
    fn read_view_rejects_a_bad_row_in_the_middle() {
        // A skipped row would shift light 2 to index 1, so the whole read must fail.
        let result = read_view("1,2,0.9\n-1,2,0.5\n3,4,0.5\n".as_bytes());
        assert!(matches!(
            result,
            Err(CsvError::InvalidField {
                line: 2,
                column: 1,
                ..
            })
        ));
    }

    #[test]
    fn read_view_rejects_wrong_field_counts() {
        assert!(matches!(
            read_view("1,2\n".as_bytes()),
            Err(CsvError::FieldCount {
                line: 1,
                expected: 3,
                found: 2
            })
        ));
        assert!(matches!(
            read_view("1,2,0.5,7\n".as_bytes()),
            Err(CsvError::FieldCount {
                line: 1,
                expected: 3,
                found: 4
            })
        ));
    }

    #[test]
    fn read_view_rejects_non_numbers_and_non_finite_confidence() {
        assert!(read_view("1,2,abc\n".as_bytes()).is_err());
        assert!(read_view("1,2.5,0.5\n".as_bytes()).is_err());
        assert!(read_view("1,2,NaN\n".as_bytes()).is_err());
        assert!(read_view("1,2,inf\n".as_bytes()).is_err());
    }

    #[test]
    fn read_view_accepts_negative_infinity_as_nothing_found() {
        // The row the old configurator wrote when OpenCV found nothing.
        let rows = read_view("1,2,0.9\n0,0,-inf\n3,4,0.5\n".as_bytes()).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], NOT_DETECTED);
        assert!(!rows[1].confident());
        assert_eq!(rows[2].inner, (3, 4));
    }

    #[test]
    fn negative_infinity_is_only_accepted_as_a_confidence() {
        assert!(read_view("-inf,2,0.5\n".as_bytes()).is_err());
        assert!(read_view("1,-inf,0.5\n".as_bytes()).is_err());
        assert!(read_coordinates("-inf,0,0\n".as_bytes()).is_err());
    }

    #[test]
    fn view_round_trip() {
        let original = vec![
            Detection {
                inner: (3, 4),
                confidence: 0.75,
            },
            NOT_DETECTED,
        ];
        let mut bytes = Vec::new();
        write_view(&mut bytes, &original).unwrap();
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            "3,4,0.75\n0,0,0.0\n"
        );
        assert_eq!(read_view(bytes.as_slice()).unwrap(), original);
    }

    #[test]
    fn write_positions_formats_and_marks_unconfident_as_minus_one() {
        let positions = vec![position(1.5, -2.0, 0.25, 1.0), position(7.0, 7.0, 7.0, 0.0)];
        let mut bytes = Vec::new();
        write_positions(&mut bytes, &positions).unwrap();
        // Same format as the old configurator's save_3d_coordinates (f64 is written with ".0").
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "1.5,-2.0,0.25\n-1.0,-1.0,-1.0\n"
        );
    }

    #[test]
    fn coordinates_round_trip() {
        let coordinates = vec![(0.125, -3.0, 2.5), (-1.0, -1.0, -1.0)];
        let mut bytes = Vec::new();
        write_coordinates(&mut bytes, &coordinates).unwrap();
        assert_eq!(read_coordinates(bytes.as_slice()).unwrap(), coordinates);
    }

    #[test]
    fn read_coordinates_is_strict() {
        assert!(read_coordinates("1,2,3\n1,2\n".as_bytes()).is_err());
        assert!(read_coordinates("1,2,3\na,b,c\n".as_bytes()).is_err());
        assert!(read_coordinates("1,2,3,4\n".as_bytes()).is_err());
    }
}
