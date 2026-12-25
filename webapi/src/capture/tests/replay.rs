//! Replays a historical capture of all four views through the API, on a backend without lights,
//! and compares the positions with those computed from the reference measurements, which the old
//! code made. Then it rejects the wrong detections which the owner had rejected by hand, if they are
//! still found in the same place. That should hardly matter, as the computation finds wrong
//! detections itself. It also prints how the measurements compare and what the session needs
//! on disk. Of the detections only aggregates and counts are printed, also in failures.
//!
//! The captures aren't part of the repository (see [`historical`](super::historical)), so the test
//! is ignored. To run it, from the root of the repository:
//!
//! ```sh
//! LIGHT_CAPTURES_DIR="$PWD/captures" cargo test --release -p rustmas-webapi \
//!     --no-default-features replays_a_historical_capture -- --ignored --nocapture
//! ```
//!
//! With `LIGHT_CAPTURES_DEBUG_IMAGES=1` the session keeps debug images, to measure their size.
//!
//! The session holds copies of the pictures and needs about 1.2 GB of disk, 3 GB with debug
//! images; a fresh release build of the tests needs another 1.5 GB (on the Mac). It is made in the
//! private directory `target/private-capture-run` and removed at the end, also if the test fails. An
//! interrupted run leaves the copies there until the next run, or until they are deleted with
//! `rm -rf target/private-capture-run`: see [`manual`](super::manual).

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    os::unix::fs::MetadataExt,
    path::Path,
    time::Instant,
};

use rustmas_light_detection::{Detection, compute_3d, read_coordinates, write_positions};
use serde_json::json;

use super::{
    harness::*,
    historical::{Captures, DIRECTORY_VARIABLE, light_picture, parse_view, read, view_file},
    manual::{RunDirectory, median},
};

const DEBUG_IMAGES_VARIABLE: &str = "LIGHT_CAPTURES_DEBUG_IMAGES";
/// How far a light may be from where the reference measurements, with the hand edits, put it. Not all
/// detections are the same, so some lights are measured in one of them and only interpolated in the
/// other: 9 lights were more than `NEAR` away, one of them by 0.21, when this was written.
const MAX_DISTANCE: f64 = 0.25;
const NEAR: f64 = 0.05;
const MAX_NOT_NEAR: usize = 15;
/// Rejecting by hand may move this many lights by more than 0.05.
const MAX_MOVED: usize = 5;
/// Pixel positions this close count as the same.
const MAX_PIXELS: f64 = 3.0;

#[actix_web::test]
#[ignore = "needs the private historical captures, see LIGHT_CAPTURES_DIR"]
async fn replays_a_historical_capture() {
    let captures = Captures::from_environment().unwrap_or_else(|| {
        panic!(
            "set {DIRECTORY_VARIABLE} to the absolute path of the directory with the historical \
             captures, which has a reference-opencv4 directory; they aren't in the repository"
        )
    });
    let run = RunDirectory::create(true);
    let debug_images = env::var(DEBUG_IMAGES_VARIABLE).is_ok_and(|value| value == "1");
    let expected = computed(&captures, "views-with-hand-edits");
    let light_count = expected.len();
    let edited = VIEWS.map(|view| hand_edited(&captures, view, light_count));
    assert!(
        edited.iter().any(|lights| !lights.is_empty()),
        "the reference folder shows no detections edited by hand"
    );

    let dir = run.test_dir();
    let backend = Backend::start(&dir).await;
    let request = json!({ "kind": "3d", "light_count": light_count, "debug_images": debug_images });
    let session = ok(
        "create",
        backend.post_json("/capture/sessions/", request).await,
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let base = format!("/capture/sessions/{session}");

    let started = Instant::now();
    let mut attempts = Vec::new();
    for view in VIEWS {
        attempts
            .push(replay_view(&backend, &captures.view(view), &session, view, light_count).await);
        println!(
            "{view}: uploaded, {:.0} s so far",
            started.elapsed().as_secs_f64()
        );
    }
    backend.act(&format!("{base}/release/")).await;

    println!("\nMeasurements, {light_count} lights per view");
    let mut original = Agreement::default();
    let mut regenerated = Agreement::default();
    // Wrong detections which the owner had rejected and which are still found in the same place.
    let mut still_wrong = Vec::new();
    // How far from the old detections lights are found now, as a part of the picture: those edited by
    // hand, and the others. A recalculation keeps a rejection up to 1 %.
    let (mut moved_edited, mut moved_others) = (Vec::new(), Vec::new());
    for (view, edited) in VIEWS.into_iter().zip(&edited) {
        let csv = backend.view_csv(&session, view).await;
        let new = parse_view(&csv, "the view CSV of the session");
        let old = view_file(&captures.view(view), view);
        println!(
            "  {view}: {} rows in the original view CSV, {} now, {} edited by hand",
            old.len(),
            new.len(),
            edited.len()
        );
        original.add(&old, &new, edited);
        let reference = captures.reference_view("views", view);
        regenerated.add(&reference, &new, edited);
        let (width, height) = attempt_size(&backend, &session, view).await;
        for (light, (old, new)) in reference.iter().zip(&new).enumerate() {
            // An edited one was found then, as only the confidence was changed.
            if old.confident() && new.confident() {
                let moved = pixels_apart(old, new) / width.max(height) as f64;
                match edited.contains(&light) {
                    true => moved_edited.push(moved),
                    false => moved_others.push(moved),
                }
            }
        }
        let same_place = |light: &usize| {
            new[*light].confident() && pixels_apart(&reference[*light], &new[*light]) <= MAX_PIXELS
        };
        let lights: BTreeSet<usize> = edited.iter().copied().filter(same_place).collect();
        println!(
            "    of those edited by hand, {} are found in the same place",
            lights.len()
        );
        still_wrong.push(lights);
    }
    original.print("original view CSVs (computed before saving as JPEG, with the hand edits)");
    regenerated.print("old code on the saved pictures (reference-opencv4/views)");

    print_moved("edited by hand", &moved_edited);
    print_moved("not edited", &moved_others);

    let unedited = positions(&backend, &session).await;
    println!("\nPositions, distances in units of the points file");
    Distances::between(&unedited, &computed(&captures, "views"))
        .print("nothing rejected, against the reference measurements");

    for ((view, lights), attempt) in VIEWS.into_iter().zip(&still_wrong).zip(attempts) {
        let request = json!({ "lights": lights, "attempt": attempt });
        let path = format!("{base}/views/{view}/reject/");
        let answer = ok("reject", backend.post_json(&path, request).await);
        let rejected = answer["detections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|detection| detection["rejected"] == true)
            .count();
        assert_eq!(rejected, lights.len(), "{view}");
    }
    let result = positions(&backend, &session).await;
    let distances = Distances::between(&result, &expected);
    distances.print("hand edits rejected, against the reference measurements");
    let moved = Distances::between(&unedited, &result);
    moved.print("nothing rejected, against hand edits rejected");
    // What the old computation made of the same measurements.
    Distances::between(
        &result,
        &captures.reference_positions("lights-with-hand-edits.csv"),
    )
    .print("hand edits rejected, against the old code (information)");

    recalculate_from_pictures(&backend, &base, &still_wrong).await;
    assert_eq!(positions(&backend, &session).await, result);
    print_disk_usage(&backend, &dir.session(&session), light_count, debug_images).await;
    backend.stop().await;

    assert!(
        distances.max() <= MAX_DISTANCE,
        "a light is {} units from its expected position, more than {MAX_DISTANCE}",
        distances.max()
    );
    let not_near = distances.above(NEAR);
    assert!(
        not_near <= MAX_NOT_NEAR,
        "{not_near} lights are more than {NEAR} units from their expected position, more than \
         {MAX_NOT_NEAR}"
    );
    let moved = moved.above(0.05);
    assert!(
        moved <= MAX_MOVED,
        "rejecting by hand moved {moved} lights, more than {MAX_MOVED}"
    );
}

/// The positions computed from the views in a folder of the reference folder.
fn computed(captures: &Captures, folder: &str) -> Vec<(f64, f64, f64)> {
    let [front, right, back, left] =
        ["front", "right", "back", "left"].map(|view| captures.reference_view(folder, view));
    let positions = compute_3d(&front, &right, &back, &left).unwrap();
    let mut csv = Vec::new();
    write_positions(&mut csv, &positions).unwrap();
    read_coordinates(csv.as_slice()).unwrap()
}

/// The detections of a view which the owner had set to a confidence of 0: the rows in which the
/// two kinds of reference views differ.
fn hand_edited(captures: &Captures, view: &str, light_count: usize) -> BTreeSet<usize> {
    let measured = captures.reference_view("views", view);
    let edited = captures.reference_view("views-with-hand-edits", view);
    assert_eq!(measured.len(), light_count, "{view}");
    assert_eq!(edited.len(), light_count, "{view}");
    let differing: Vec<_> = measured
        .iter()
        .zip(&edited)
        .enumerate()
        .filter(|(_, (measured, edited))| measured != edited)
        .collect();
    let others = differing
        .iter()
        .filter(|(_, (measured, edited))| {
            !(edited.inner == measured.inner && edited.confidence == 0.0)
        })
        .count();
    assert_eq!(
        others,
        0,
        "{view}: {others} of the {} edited rows aren't rejections",
        differing.len()
    );
    differing.into_iter().map(|(light, _)| light).collect()
}

/// Uploads the saved pictures of a view, and returns the number of the attempt.
async fn replay_view(
    backend: &Backend,
    pictures: &Path,
    session: &str,
    view: &str,
    light_count: usize,
) -> u64 {
    let attempt = backend.start_view(session, view).await["attempt"]
        .as_u64()
        .unwrap();
    for index in 0..light_count {
        for picture in ["off", "on"] {
            let bytes = light_picture(pictures, picture, index);
            let answer = ok(
                &format!("{view} light {index} {picture}"),
                backend
                    .upload_light(session, view, index, picture, bytes)
                    .await,
            );
            // The answer isn't printed, as it has the detection.
            assert!(
                answer["lights_ready"] == true,
                "{view}: the lights weren't ready after an upload: {}",
                answer["light_error"]
            );
        }
    }
    // The saved reference picture has the old marks, which makes no difference to the positions.
    let bytes = read(&pictures.join("reference.jpg"));
    let answer = ok(
        "reference",
        backend.upload_reference(session, view, bytes).await,
    );
    assert_eq!(answer["step"], complete_step());
    attempt
}

async fn attempt_size(backend: &Backend, session: &str, view: &str) -> (u64, u64) {
    let path = format!("/capture/sessions/{session}/views/{view}/detections/");
    let detections = backend.read(&path).await;
    ["width", "height"]
        .map(|side| detections[side].as_u64().unwrap())
        .into()
}

fn print_moved(what: &str, moved: &[f64]) {
    let limits = [0.0025, 0.005, 0.01, 0.02, 0.05, f64::INFINITY];
    let within = limits.map(|limit| moved.iter().filter(|&&d| d <= limit).count());
    println!(
        "  {what}, found then and now: within 0.25 / 0.5 / 1 / 2 / 5 % of the picture, all: {within:?}"
    );
}

/// Finds the lights in the same pictures again, which must not change anything.
async fn recalculate_from_pictures(backend: &Backend, base: &str, rejected: &[BTreeSet<usize>]) {
    let started = Instant::now();
    let path = format!("{base}/recalculate/");
    let answer = backend
        .post_json(&path, json!({ "from": "pictures" }))
        .await;
    let status = ok("recalculate", answer);
    let total = status["recalculation"]["total"].as_u64().unwrap();
    let status = loop {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let status = backend.read(&format!("{base}/")).await;
        if status["recalculation"]["state"] != "running" {
            break status;
        }
    };
    assert!(
        status["recalculation"].is_null(),
        "the recalculation failed"
    );
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "\nFound the lights again in {total} pairs of pictures in {seconds:.0} s, {:.0} ms each",
        seconds * 1000.0 / total as f64
    );
    for (view, rejected) in VIEWS.into_iter().zip(rejected) {
        let attempt = &view_status(&status, view)["completed"];
        assert_eq!(attempt["rejected"], rejected.len(), "{view}");
        assert_eq!(attempt["to_check"], 0, "{view}");
    }
}

async fn positions(backend: &Backend, session: &str) -> Vec<(f64, f64, f64)> {
    read_coordinates(backend.result_csv(session).await.as_slice()).unwrap()
}

/// How far apart the positions of two points files are, light by light.
struct Distances(Vec<f64>);

impl Distances {
    fn between(a: &[(f64, f64, f64)], b: &[(f64, f64, f64)]) -> Self {
        assert_eq!(a.len(), b.len(), "light counts");
        // A light without a position is written as this.
        let unknown = (-1.0, -1.0, -1.0);
        Self(
            a.iter()
                .zip(b)
                .map(|(&a, &b)| match (a == unknown, b == unknown) {
                    (false, false) => {
                        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
                    }
                    (true, true) => 0.0,
                    _ => f64::INFINITY,
                })
                .collect(),
        )
    }

    fn max(&self) -> f64 {
        self.0.iter().copied().fold(0.0, f64::max)
    }

    fn above(&self, limit: f64) -> usize {
        self.0.iter().filter(|&&d| d > limit).count()
    }

    fn print(&self, what: &str) {
        println!(
            "  {what}:\n    maximum {:.6}, median {:.6}, mean {:.6}; of {} lights, {} are more than \
             0.01 apart and {} more than 0.05",
            self.max(),
            median(&self.0),
            self.0.iter().sum::<f64>() / self.0.len() as f64,
            self.0.len(),
            self.above(0.01),
            self.above(0.05),
        );
    }
}

fn pixels_apart(a: &Detection, b: &Detection) -> f64 {
    let dx = a.inner.0 as f64 - b.inner.0 as f64;
    let dy = a.inner.1 as f64 - b.inner.1 as f64;
    dx.hypot(dy)
}

/// How old measurements compare with new ones. The confidence isn't compared, as it means something
/// else now.
#[derive(Default)]
struct Agreement {
    rows: usize,
    both: usize,
    neither: usize,
    only_old: usize,
    only_new: usize,
    only_new_edited: usize,
    /// Distances in pixels of the detections found by both.
    pixels: Vec<f64>,
}

impl Agreement {
    /// Compares the rows which both have, which is all of them if the lengths agree.
    fn add(&mut self, old: &[Detection], new: &[Detection], edited: &BTreeSet<usize>) {
        for (light, (old, new)) in old.iter().zip(new).enumerate() {
            self.rows += 1;
            match (old.confident(), new.confident()) {
                (true, true) => {
                    self.both += 1;
                    self.pixels.push(pixels_apart(old, new));
                }
                (false, false) => self.neither += 1,
                (true, false) => self.only_old += 1,
                (false, true) => {
                    self.only_new += 1;
                    self.only_new_edited += usize::from(edited.contains(&light));
                }
            }
        }
    }

    fn print(&self, what: &str) {
        let near = self.pixels.iter().filter(|&&d| d <= MAX_PIXELS).count();
        println!(
            "  against the {what}, {} rows:\n    detections found by both {}, by neither {}, only \
             then {}, only now {} (of which edited by hand {})\n    of those found by both, {near} are within \
             {MAX_PIXELS} px; median {:.1} px, maximum {:.1} px",
            self.rows,
            self.both,
            self.neither,
            self.only_old,
            self.only_new,
            self.only_new_edited,
            median(&self.pixels),
            self.pixels.iter().copied().fold(0.0, f64::max),
        );
    }
}

/// The sizes of the files of a kind.
#[derive(Default)]
struct Files {
    sizes: Vec<u64>,
    /// What they take on disk.
    allocated: u64,
}

fn add_files(directory: &Path, session: &Path, kinds: &mut BTreeMap<String, Files>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            add_files(&path, session, kinds);
            continue;
        }
        let parts: Vec<_> = path
            .strip_prefix(session)
            .unwrap()
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let kind = match parts.as_slice() {
            [_, _, "img", picture, _] => (*picture).to_owned(),
            [_, _, debug, _, _] if debug.starts_with("debug") => format!("debug {stem}"),
            [_, _, file] if file.ends_with(".csv") => "view CSV".to_owned(),
            _ => stem,
        };
        let metadata = fs::metadata(&path).unwrap();
        let files = kinds.entry(kind).or_default();
        files.sizes.push(metadata.len());
        files.allocated += metadata.blocks() * 512;
    }
}

async fn print_disk_usage(
    backend: &Backend,
    session: &Path,
    light_count: usize,
    debug_images: bool,
) {
    let mut kinds = BTreeMap::new();
    add_files(session, session, &mut kinds);
    println!(
        "\nDisk usage of the session, debug images {}; sizes in bytes",
        if debug_images { "on" } else { "off" }
    );
    println!(
        "  {:<22} {:>6} {:>13} {:>9} {:>9} {:>9}",
        "files", "count", "total", "mean", "smallest", "largest"
    );
    let (mut count, mut total, mut allocated) = (0, 0, 0);
    for (kind, files) in &kinds {
        let sum: u64 = files.sizes.iter().sum();
        println!(
            "  {kind:<22} {:>6} {sum:>13} {:>9} {:>9} {:>9}",
            files.sizes.len(),
            sum / files.sizes.len() as u64,
            files.sizes.iter().min().unwrap(),
            files.sizes.iter().max().unwrap(),
        );
        count += files.sizes.len();
        total += sum;
        allocated += files.allocated;
    }
    let per_light = total as f64 / light_count as f64;
    println!(
        "  all {count} files: {total} bytes ({:.2} GB), {allocated} bytes allocated\n  for each \
         light, all views together: {:.2} MB; so {:.2} GB for 500 lights",
        total as f64 / 1e9,
        per_light / 1e6,
        per_light * 500.0 / 1e9,
    );

    let list = backend.read("/capture/sessions/").await;
    assert_eq!(list["sessions"][0]["size_bytes"], total);
}
