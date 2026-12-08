//! How long the backend takes for an off and for an on upload of 1920x1080 pictures: from sending
//! the request over the loopback interface to having its answer, with no light controllers. And,
//! once with and once without debug images, for the reference picture which completes a view of
//! 500 lights, as that upload syncs all files of the view. This is for running by hand, in
//! particular on the Raspberry Pi, so the test is ignored. From the root of the repository:
//!
//! ```sh
//! cargo test --release -p rustmas-webapi --no-default-features benchmarks_uploads \
//!     -- --ignored --nocapture
//! ```
//!
//! The sessions are written into `target/private-capture-run`, and take about 1 GB of disk at
//! most; a fresh release build of the tests needs another 1.5 GB (on the Mac). They should be on the
//! disk that holds the real captures, as every upload waits until the session file is on disk:
//! `LIGHT_CAPTURES_WORK_DIR` puts the directory elsewhere. It is removed at the end. An
//! interrupted run leaves it, until the next run or until it is deleted with
//! `rm -rf target/private-capture-run`: see [`manual`](super::manual).
//!
//! The pictures are synthetic. With `LIGHT_CAPTURES_DIR` set to the directory of the historical
//! captures (see [`historical`](super::historical)), a pair of real ones is timed too, but not
//! their reference upload.

use std::{env, io::Cursor, time::Instant};

use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use serde_json::{Value, json};

use super::{
    harness::*,
    historical::{Captures, light_picture},
    manual::{RunDirectory, median},
};

const TARGET_MILLISECONDS: f64 = 500.0;
/// Uploads of each kind which are timed, after one which isn't.
const REPETITIONS: usize = 20;
/// Lights of the session, as many as in a large capture. All of them are captured for the timing of
/// the reference upload, otherwise only the first ones.
const LIGHT_COUNT: usize = 500;
const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
/// Where the light is in the synthetic on picture.
const LIGHT: (u32, u32) = (900, 500);

/// The off and on picture of a light.
struct Pair {
    name: &'static str,
    synthetic: bool,
    off: Vec<u8>,
    on: Vec<u8>,
}

#[actix_web::test]
#[ignore = "a benchmark, to be run by hand in release mode"]
async fn benchmarks_uploads() {
    if cfg!(debug_assertions) {
        panic!("times of a debug build say nothing, run the benchmark with --release");
    }
    let captures = Captures::from_environment();
    let run = RunDirectory::create(captures.is_some());
    let mut pairs = vec![Pair {
        name: "synthetic",
        synthetic: true,
        off: synthetic_picture(1, None),
        on: synthetic_picture(2, Some(LIGHT)),
    }];
    match captures {
        Some(captures) => {
            let front = captures.view("front");
            pairs.push(Pair {
                name: "real (front view, light 0)",
                synthetic: false,
                off: light_picture(&front, "off", 0),
                on: light_picture(&front, "on", 0),
            });
        }
        None => println!("LIGHT_CAPTURES_DIR isn't set: only synthetic pictures are timed"),
    }

    println!(
        "{} {}, {} processors",
        env::consts::OS,
        env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, usize::from),
    );
    for pair in &pairs {
        // Debug images are off unless asked for, so that is what the target is about.
        for debug_images in [false, true] {
            time_uploads(&run, pair, debug_images).await;
        }
    }
}

async fn time_uploads(run: &RunDirectory, pair: &Pair, debug_images: bool) {
    let dir = run.test_dir();
    let backend = Backend::start(&dir).await;
    let request = json!({ "kind": "2d", "light_count": LIGHT_COUNT, "debug_images": debug_images });
    let session = ok(
        "create",
        backend.post_json("/capture/sessions/", request).await,
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    backend.start_view(&session, "front").await;

    let mut off = Vec::new();
    let mut on = Vec::new();
    let mut confidence = 0.0;
    for index in 0..=REPETITIONS {
        for (picture, bytes, times) in [("off", &pair.off, &mut off), ("on", &pair.on, &mut on)] {
            let (milliseconds, answer) =
                time_upload(&backend, &session, index, picture, bytes).await;
            // The first pair warms up.
            if index > 0 {
                times.push(milliseconds);
            }
            if let Some(found) = answer["detection"]["confidence"].as_f64() {
                confidence = found;
            }
        }
    }
    // Nothing is said about the detection in a real pair.
    if pair.synthetic {
        assert!(confidence > 0.3, "the light wasn't found: {confidence}");
    }

    println!(
        "\n{} pictures of {} and {} bytes, debug images {}, {REPETITIONS} uploads of each",
        pair.name,
        pair.off.len(),
        pair.on.len(),
        if debug_images { "on" } else { "off" },
    );
    for (picture, times) in [("off", off), ("on", on)] {
        let median = median(&times);
        let worst = times.iter().copied().fold(0.0, f64::max);
        let verdict = if worst < TARGET_MILLISECONDS {
            "within"
        } else if median < TARGET_MILLISECONDS {
            "the median within, the worst OVER"
        } else {
            "OVER"
        };
        println!(
            "  {picture:<3} median {median:7.1} ms, worst {worst:7.1} ms: {verdict} the target of \
             under {TARGET_MILLISECONDS} ms"
        );
    }

    // Only with synthetic pictures: it takes a whole view of them.
    if pair.synthetic {
        time_reference(&backend, &session, pair).await;
    }
    backend.stop().await;
}

/// Uploads a picture of a light, and returns how long that took, in milliseconds, and the answer.
async fn time_upload(
    backend: &Backend,
    session: &str,
    index: usize,
    picture: &str,
    bytes: &[u8],
) -> (f64, Value) {
    let bytes = bytes.to_vec();
    let sent = Instant::now();
    let answer = backend
        .upload_light(session, "front", index, picture, bytes)
        .await;
    let milliseconds = sent.elapsed().as_secs_f64() * 1000.0;
    let answer = ok(picture, answer);
    // The answer isn't printed, as it has the detection.
    assert!(
        answer["lights_ready"] == true,
        "the lights weren't ready after an upload: {}",
        answer["light_error"]
    );
    (milliseconds, answer)
}

/// Captures the rest of the view and times the reference picture which completes it.
async fn time_reference(backend: &Backend, session: &str, pair: &Pair) {
    println!("  capturing the rest of the {LIGHT_COUNT} lights of the view, which takes a while");
    for index in REPETITIONS + 1..LIGHT_COUNT {
        for (picture, bytes) in [("off", &pair.off), ("on", &pair.on)] {
            time_upload(backend, session, index, picture, bytes).await;
        }
    }
    let bytes = pair.off.clone();
    let sent = Instant::now();
    let answer = backend.upload_reference(session, "front", bytes).await;
    let milliseconds = sent.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(ok("reference", answer)["step"], complete_step());
    let list = backend.read("/capture/sessions/").await;
    let size = list["sessions"][0]["size_bytes"].as_u64().unwrap();
    println!(
        "  reference, once, completing the view of {LIGHT_COUNT} lights ({:.2} GB): \
         {milliseconds:.0} ms; the target isn't about this upload",
        size as f64 / 1e9,
    );
}

/// A picture like those of a capture: a dim room with a tree in it and the noise of a camera, and
/// a light with its glow, if one is on. As a JPEG of quality 95, like the configurator uploads,
/// and of about the size of a real one. (It keeps the full resolution of the colours, which the
/// configurator doesn't, so there is more to decode for the same size.)
fn synthetic_picture(seed: u64, light: Option<(u32, u32)>) -> Vec<u8> {
    // Xorshift: the same pictures every time, without another dependency.
    let mut state = 0x9e37_79b9_7f4a_7c15 ^ seed;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let picture = RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let (fx, fy) = (f64::from(x), f64::from(y));
        // A wall with uneven light on it, a window, and a floor.
        let mut color = if y > 900 {
            let planks = if (x / 160) % 2 == 0 { 6.0 } else { 0.0 };
            [52.0 + planks, 40.0 + planks, 30.0]
        } else if (1400..1750).contains(&x) && (120..560).contains(&y) {
            [105.0, 115.0, 135.0]
        } else {
            let shade = 20.0 * (fx / 310.0).sin() + 15.0 * (fy / 170.0).cos();
            [70.0 + shade, 64.0 + shade, 58.0 + shade]
        };
        // A tree, with needles in blocks of a few pixels.
        if (100..960).contains(&y) && (fx - 900.0).abs() < (fy - 100.0) * 0.4 {
            let block = (u64::from(x / 3) * 0x0100_0193) ^ (u64::from(y / 3) * 0x811c_9dc5);
            let needles = (block.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 58) as f64;
            color = [10.0 + needles * 0.4, 22.0 + needles, 12.0 + needles * 0.5];
        }
        if let Some((lx, ly)) = light {
            let distance = (fx - f64::from(lx)).hypot(fy - f64::from(ly));
            let glow = if distance < 5.0 {
                255.0
            } else {
                180.0 * (-(distance - 5.0) / 12.0).exp()
            };
            color = color.map(|value| value + glow);
        }
        let noise = random();
        Rgb(std::array::from_fn(|channel| {
            let grain = ((noise >> (8 * channel)) & 3) as f64 - 1.5;
            (color[channel] + grain).clamp(0.0, 255.0) as u8
        }))
    });
    let mut bytes = Cursor::new(Vec::new());
    picture
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 95))
        .unwrap();
    bytes.into_inner()
}
