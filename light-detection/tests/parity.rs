//! The positions of fixed cases must not change by accident.
//!
//! - `merge_NN_*`: four view files and the output of `compute_3d`, checked within 1e-9. It is no
//!   longer that of the old configurator, whose handling of wrong detections was replaced. After
//!   an intended change, write the files again with
//!   `cargo test -p rustmas-light-detection --test parity -- --ignored`, and look at
//!   `tests/accuracy.rs` to see that it is an improvement.
//! - `flat_NN_*`: one view file and the output of the old `capture2d` subcommand (run with
//!   `--override`, so no camera), which `compute_2d` reproduces within 1e-9 and, written with
//!   `write_positions`, byte for byte.
//!
//! The view files come from `tests/fixtures/generate.py` and `tests/fixtures/generate_2d.py`.

use std::{fs, fs::File, path::PathBuf};

use rustmas_light_detection::{
    Detection, Position, compute_2d, compute_3d, read_coordinates, read_view, write_positions,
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

/// Checks `actual` against the positions in `expected_bytes`. Returns the number of confident
/// lights compared.
fn assert_matches(case: &str, actual: &[Position], expected_bytes: &[u8]) -> usize {
    let expected = read_coordinates(expected_bytes).expect("valid expected file");
    assert_eq!(actual.len(), expected.len(), "{case}: light count");

    let mut compared_lights = 0;
    for (index, (position, (x, y, z))) in actual.iter().zip(&expected).enumerate() {
        let is_placeholder = (*x, *y, *z) == (-1.0, -1.0, -1.0);
        if is_placeholder {
            assert!(
                !position.confident(),
                "{case} light {index}: expected is unconfident"
            );
            continue;
        }
        assert!(
            position.confident(),
            "{case} light {index}: expected is confident"
        );
        for (axis, (got, want)) in position.inner.iter().zip([*x, *y, *z]).enumerate() {
            assert!(
                (got - want).abs() <= TOLERANCE,
                "{case} light {index} axis {axis}: got {got}, expected {want}"
            );
        }
        compared_lights += 1;
    }
    compared_lights
}

/// Checks that `actual`, written as the old tool wrote positions, is the old file byte for byte.
fn assert_same_file(case: &str, actual: &[Position], expected_bytes: &[u8]) {
    let mut written = Vec::new();
    write_positions(&mut written, actual).expect("write");
    assert_eq!(
        String::from_utf8(written).expect("utf-8"),
        String::from_utf8(expected_bytes.to_vec()).expect("utf-8"),
        "{case}: write_positions output differs from the old file"
    );
}

fn positions_3d(case: &str) -> Vec<Position> {
    let [front, right, back, left] =
        ["front", "right", "back", "left"].map(|side| view(&format!("{case}_{side}.txt")));
    compute_3d(&front, &right, &back, &left)
        .unwrap_or_else(|error| panic!("{case}: compute_3d failed: {error}"))
}

#[test]
fn compute_3d_gives_the_expected_positions() {
    let cases = case_names("_expected.txt");
    assert_eq!(cases.len(), EXPECTED_3D_CASES, "unexpected fixture count");

    let mut compared_lights = 0;
    for case in &cases {
        let expected_bytes = fs::read(fixtures_dir().join(format!("{case}_expected.txt")))
            .expect("expected fixture");
        compared_lights += assert_matches(case, &positions_3d(case), &expected_bytes);
    }
    assert!(compared_lights > 1000, "too few lights compared");
}

#[test]
#[ignore = "overwrites the expected 3D positions"]
fn write_expected_3d_positions() {
    for case in case_names("_expected.txt") {
        let path = fixtures_dir().join(format!("{case}_expected.txt"));
        let positions = positions_3d(&case);
        write_positions(File::create(path).expect("create"), &positions).expect("write");
    }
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
        compared_lights += assert_matches(case, &actual, &expected_bytes);
        assert_same_file(case, &actual, &expected_bytes);
    }
    assert!(compared_lights > 100, "too few lights compared");
}
