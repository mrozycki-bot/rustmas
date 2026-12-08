//! Parity with the old configurator. Every fixture case is reproduced by the new code within
//! 1e-9, and the positions, written with `write_positions`, are the old output byte for byte.
//!
//! - `merge_NN_*`: four view files and the output of the old `merge` subcommand, checked against
//!   `compute_3d`.
//! - `flat_NN_*`: one view file and the output of the old `capture2d` subcommand (run with
//!   `--override`, so no camera), checked against `compute_2d`.
//!
//! The fixtures come from `tests/fixtures/generate.py` and `tests/fixtures/generate_2d.py`.

use std::{fs, fs::File, path::PathBuf};

use rustmas_light_detection::{
    Detection, Position, compute_2d, compute_3d, read_coordinates, read_view, write_coordinates,
    write_positions,
};

const TOLERANCE: f64 = 1e-9;
const EXPECTED_3D_CASES: usize = 18;
const EXPECTED_2D_CASES: usize = 10;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The case names of the fixtures whose expected output ends with `suffix`, sorted.
fn case_names(suffix: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixtures_dir())
        .expect("fixtures directory")
        .map(|entry| entry.expect("directory entry").file_name())
        .filter_map(|name| name.into_string().ok())
        .filter_map(|name| name.strip_suffix(suffix).map(str::to_owned))
        .collect();
    names.sort();
    names
}

fn view(file: &str) -> Vec<Detection> {
    let path = fixtures_dir().join(file);
    read_view(File::open(&path).expect("view fixture")).expect("valid view fixture")
}

/// Checks `actual` against the old output in `expected_bytes`. Returns the number of confident
/// lights compared.
fn assert_matches_old(case: &str, actual: &[Position], expected_bytes: &[u8]) -> usize {
    let expected = read_coordinates(expected_bytes).expect("valid expected file");
    assert_eq!(actual.len(), expected.len(), "{case}: light count");

    let mut compared_lights = 0;
    for (index, (position, (x, y, z))) in actual.iter().zip(&expected).enumerate() {
        let is_placeholder = (*x, *y, *z) == (-1.0, -1.0, -1.0);
        if is_placeholder {
            assert!(
                !position.confident(),
                "{case} light {index}: old output is unconfident"
            );
            continue;
        }
        assert!(
            position.confident(),
            "{case} light {index}: old output is confident"
        );
        for (axis, (got, want)) in position.inner.iter().zip([*x, *y, *z]).enumerate() {
            assert!(
                (got - want).abs() <= TOLERANCE,
                "{case} light {index} axis {axis}: got {got}, expected {want}"
            );
        }
        compared_lights += 1;
    }

    // Byte for byte: the computed positions, written as the tool writes them, are the old file.
    let mut written = Vec::new();
    write_positions(&mut written, actual).expect("write");
    assert_eq!(
        String::from_utf8(written).expect("utf-8"),
        String::from_utf8(expected_bytes.to_vec()).expect("utf-8"),
        "{case}: write_positions output differs from the old file"
    );
    compared_lights
}

#[test]
fn compute_3d_matches_the_old_merge_output() {
    let cases = case_names("_expected.txt");
    assert_eq!(cases.len(), EXPECTED_3D_CASES, "unexpected fixture count");

    let mut compared_lights = 0;
    for case in &cases {
        let front = view(&format!("{case}_front.txt"));
        let right = view(&format!("{case}_right.txt"));
        let back = view(&format!("{case}_back.txt"));
        let left = view(&format!("{case}_left.txt"));

        let expected_bytes = fs::read(fixtures_dir().join(format!("{case}_expected.txt")))
            .expect("expected fixture");

        let actual = compute_3d(&front, &right, &back, &left)
            .unwrap_or_else(|error| panic!("{case}: compute_3d failed: {error}"));
        compared_lights += assert_matches_old(case, &actual, &expected_bytes);

        // The old file is reproduced byte for byte from its own numbers, so the writer's
        // formatting matches the old save_3d_coordinates.
        let expected = read_coordinates(expected_bytes.as_slice()).expect("valid expected file");
        let mut rewritten = Vec::new();
        write_coordinates(&mut rewritten, &expected).expect("write");
        assert_eq!(
            rewritten, expected_bytes,
            "{case}: formatting differs from the old output"
        );
    }
    assert!(compared_lights > 1000, "too few lights compared");
}

#[test]
fn compute_2d_matches_the_old_capture2d_output() {
    let cases = case_names("_expected_2d.txt");
    assert_eq!(cases.len(), EXPECTED_2D_CASES, "unexpected fixture count");

    let mut compared_lights = 0;
    for case in &cases {
        let front = view(&format!("{case}_front.txt"));
        let expected_bytes = fs::read(fixtures_dir().join(format!("{case}_expected_2d.txt")))
            .expect("expected fixture");

        let actual =
            compute_2d(&front).unwrap_or_else(|error| panic!("{case}: compute_2d failed: {error}"));
        compared_lights += assert_matches_old(case, &actual, &expected_bytes);
    }
    assert!(compared_lights > 100, "too few lights compared");
}
