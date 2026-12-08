use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
};

use opencv::core::{CV_8UC3, Point, Rect, Scalar, Vec3b, randu};

use super::{
    fake::{BUFFERED, FAILS, Script, WAITS, camera, live, quick},
    *,
};

#[test]
fn the_camera_option_is_an_index_a_file_or_a_url() {
    assert_eq!(Source::parse(None), Source::Index(0));
    assert_eq!(Source::parse(Some("2")), Source::Index(2));
    assert_eq!(
        Source::parse(Some("video.mp4")),
        Source::Path("video.mp4".into())
    );
    assert_eq!(
        Source::parse(Some("http://127.0.0.1:1/video")),
        Source::Path("http://127.0.0.1:1/video".into())
    );
}

#[test]
fn only_video_files_are_not_live() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    for file in [manifest, "file:video.mp4", "file:///tmp/video.mp4"] {
        assert_eq!(Source::parse(Some(file)).kind(), Kind::File, "{file}");
    }
    for live in [
        "0",
        "http://127.0.0.1:1/video",
        "rtsp://127.0.0.1/stream",
        "/dev/null",
        "/nonexistent/video.mp4",
        env!("CARGO_MANIFEST_DIR"),
    ] {
        assert_eq!(Source::parse(Some(live)).kind(), Kind::Live, "{live}");
    }
}

#[test]
fn a_fresh_frame_is_grabbed_after_the_moment_and_waited_for() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let waited = Duration::from_millis(30);
    let buffered = Duration::from_millis(8);
    let timing = Timing::default();
    let mut freshness = Freshness::new(at(100));
    let mut judge = |millis, took| freshness.judge(at(millis), took, Kind::Live, &timing);

    // Grabs which started too early don't count, however long they took.
    assert_eq!(judge(60, waited), Verdict::Wait);
    assert_eq!(judge(99, waited), Verdict::Wait);
    // The first one afterwards is dropped.
    assert_eq!(judge(100, waited), Verdict::Wait);
    // Frames which were waiting in a buffer are too, however many there are.
    for frame in 0..100 {
        assert_eq!(judge(130 + 8 * frame, buffered), Verdict::Wait);
    }
    assert_eq!(judge(930, waited), Verdict::Take);
}

#[test]
fn only_a_video_file_gives_frames_which_nobody_waited_for() {
    let start = Instant::now();
    let timing = Timing::default();
    for (kind, verdict) in [(Kind::File, Verdict::Take), (Kind::Live, Verdict::GiveUp)] {
        let mut freshness = Freshness::new(start);
        let mut judge = |after| freshness.judge(start + after, Duration::ZERO, kind, &timing);

        assert_eq!(judge(Duration::ZERO), Verdict::Wait);
        assert_eq!(judge(Duration::from_millis(2999)), Verdict::Wait);
        assert_eq!(judge(Duration::from_secs(3)), verdict);
    }
}

#[tokio::test]
async fn frames_which_were_waiting_in_a_buffer_are_not_taken() {
    // A burst of a hundred frames, as after a network which has stalled.
    let burst = std::iter::repeat_n(BUFFERED, 100);
    let (camera, log) = camera(Script::new(burst, WAITS), Kind::Live, quick()).await;
    let asked = Instant::now();

    let frame = camera.fresh_frame(asked).await.unwrap();

    assert!(frame.cols() > 100, "{}", frame.cols());
    assert!(log.grabbed_at(frame.cols()) >= asked);
}

#[tokio::test]
async fn a_frame_is_taken_only_after_the_moment_asked_for() {
    let (camera, log) = live().await;
    let not_before = Instant::now() + Duration::from_millis(200);

    let frame = camera.fresh_frame(not_before).await.unwrap();

    assert!(log.grabbed_at(frame.cols()) >= not_before);
}

#[tokio::test]
async fn no_picture_is_taken_while_the_camera_warms_up() {
    let timing = Timing {
        warm_up: Duration::from_millis(300),
        ..quick()
    };
    let opening = Instant::now();
    let (camera, log) = camera(Script::new([], WAITS), Kind::Live, timing).await;

    // The preview needn't wait.
    let preview = camera.next_frame().await.unwrap();
    assert!(log.grabbed_at(preview.cols()) < opening + timing.warm_up);
    let frame = camera.fresh_frame(Instant::now()).await.unwrap();

    assert!(log.grabbed_at(frame.cols()) >= opening + timing.warm_up);
    assert_eq!(Timing::default().warm_up, Duration::from_secs(1));
}

#[tokio::test]
async fn a_live_source_which_never_makes_anyone_wait_fails() {
    let (camera, _) = camera(Script::new([], BUFFERED), Kind::Live, quick()).await;

    let reason = camera.fresh_frame(Instant::now()).await.unwrap_err();

    assert!(reason.contains("65 pictures per second"), "{reason}");
}

#[tokio::test]
async fn a_video_file_gives_frames_after_a_while() {
    let (camera, log) = camera(Script::new([], BUFFERED), Kind::File, quick()).await;
    let asked = Instant::now();

    let frame = camera.fresh_frame(asked).await.unwrap();

    assert!(log.grabbed_at(frame.cols()) >= asked + quick().waiting_for_a_live_frame);
}

#[tokio::test]
async fn a_new_request_replaces_the_one_waiting() {
    let (camera, _) = live().await;
    let later = Instant::now() + Duration::from_secs(3);
    let started = Instant::now();
    let replaced = camera.fresh_frame(later);
    let replacing = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let frame = camera.fresh_frame(Instant::now()).await;
        (frame, started.elapsed())
    };

    let (replaced, (frame, took)) = tokio::join!(replaced, replacing);

    assert!(frame.is_ok(), "{frame:?}");
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert!(replaced.is_err());
}

#[tokio::test]
async fn a_camera_which_keeps_failing_is_reported_after_a_while() {
    let (camera, _) = camera(Script::new([], FAILS), Kind::Live, quick()).await;

    // Every request gets the same patience, not only the first one.
    for _ in 0..2 {
        let asked = Instant::now();

        let reason = camera.fresh_frame(asked).await.unwrap_err();

        assert!(reason.contains("delivers no frames"), "{reason}");
        assert!(
            asked.elapsed() >= quick().failing_for,
            "{:?}",
            asked.elapsed()
        );
    }
}

#[tokio::test]
async fn failures_which_are_over_are_forgotten() {
    // Each stretch of failures takes about 100 ms, all of them together longer than is tolerated.
    let stretch = [FAILS, FAILS, FAILS, FAILS, FAILS, BUFFERED];
    let script = Script::new(stretch.repeat(6), WAITS);
    let timing = Timing {
        waiting_for_a_live_frame: Duration::from_secs(4),
        ..quick()
    };
    let (camera, _) = camera(script, Kind::Live, timing).await;

    let frame = camera.fresh_frame(Instant::now()).await;

    assert!(frame.is_ok(), "{frame:?}");
}

#[tokio::test]
async fn a_frame_which_cannot_be_read_is_reported() {
    let mut script = Script::new([], WAITS);
    script.broken = Some("garbled");
    let (camera, _) = camera(script, Kind::Live, quick()).await;

    assert_eq!(
        camera.fresh_frame(Instant::now()).await.unwrap_err(),
        "garbled"
    );
}

#[tokio::test]
async fn dropping_the_camera_stops_grabbing() {
    let (camera, log) = live().await;
    camera.next_frame().await.unwrap();

    drop(camera);
    let grabs = log.grabs();
    thread::sleep(Duration::from_millis(100));

    assert_eq!(log.grabs(), grabs);
}

#[test]
fn only_long_pictures_are_scaled_down() {
    for size in [(640, 480), (1920, 1080), (1080, 1920), (1920, 1920)] {
        assert_eq!(upload_size(size.0, size.1), size);
    }
    assert_eq!(upload_size(3840, 2160), (1920, 1080));
    assert_eq!(upload_size(2160, 3840), (1080, 1920));
    assert_eq!(upload_size(4032, 3024), (1920, 1440));
    assert_eq!(upload_size(1921, 1081), (1920, 1080));
    assert_eq!(upload_size(100_000, 1), (1920, 1));
}

#[test]
fn pictures_are_uploaded_as_scaled_down_jpeg() {
    for (size, expected) in [((4032, 3024), (1920, 1440)), ((64, 48), (64, 48))] {
        let frame = Mat::new_rows_cols_with_default(
            size.1,
            size.0,
            CV_8UC3,
            Scalar::new(10.0, 20.0, 30.0, 0.0),
        )
        .unwrap();

        let bytes = encode_for_upload(frame).unwrap();

        assert_eq!(bytes[..3], [0xff, 0xd8, 0xff]);
        assert!(is_whole_jpeg(&bytes));
        let decoded =
            imgcodecs::imdecode(&Vector::<u8>::from_slice(&bytes), imgcodecs::IMREAD_COLOR)
                .unwrap();
        assert_eq!((decoded.cols(), decoded.rows()), expected);
    }
}

#[test]
fn a_picture_which_has_been_cut_off_is_not_decoded() {
    let frame = noise(640, 480);
    let whole = encode_for_upload(frame).unwrap();
    // Some cameras pad their pictures.
    let mut padded = whole.clone();
    padded.extend_from_slice(b"\r\n\0\0\0");
    for bytes in [&whole, &padded] {
        let packet = Mat::from_slice(bytes).unwrap().try_clone().unwrap();
        assert_eq!(decode_jpeg(&packet).unwrap().cols(), 640);
    }
    for bytes in [
        &whole[..whole.len() / 2],
        &whole[..whole.len() - 2],
        &whole[2..],
    ] {
        // Checked apart from decoding, as not every version of OpenCV refuses all of these.
        assert!(!is_whole_jpeg(bytes), "{} bytes", bytes.len());
        let packet = Mat::from_slice(bytes).unwrap().try_clone().unwrap();
        assert!(decode_jpeg(&packet).is_err(), "{} bytes", bytes.len());
    }
}

fn fourcc(name: &[u8; 4]) -> f64 {
    f64::from(u32::from_le_bytes(*name))
}

#[test]
fn codecs_are_named() {
    assert_eq!(codec_name(fourcc(b"MJPG")), "MJPG");
    assert_eq!(codec_name(fourcc(b"h264")), "h264");
    assert_eq!(codec_name(0.0), "unknown");
    assert_eq!(codec_name(-1.0), "unknown");
}

#[test]
fn only_mjpeg_is_taken_for_mjpeg() {
    // The last one is what OpenCV 4.6 gives for MJPEG over HTTP.
    for name in [b"MJPG", b"mjpg", b"mjpe"] {
        assert!(names_mjpeg(&codec_name(fourcc(name))), "{name:?}");
    }
    // `jpeg` is also how OpenCV 4.6 names JPEG-LS (`jpegls`), whose pictures start and end like
    // JPEG ones.
    for name in [
        b"h264", b"avc1", b"hevc", b"mp4v", b"FMP4", b"mpeg", b"I420", b"jpeg", b"mjpa", b"mjpb",
        b"MJPE", b"mjp ",
    ] {
        assert!(!names_mjpeg(&codec_name(fourcc(name))), "{name:?}");
    }
    // Such as the type of H.264 in an MPEG transport stream, or none at all.
    for value in [27.0, 0.0, -1.0] {
        assert!(!names_mjpeg(&codec_name(value)), "{value}");
    }
    // How a packet of `mjpegb`, which `mjpe` could also stand for, begins. It is not taken for a
    // picture.
    assert!(!is_whole_jpeg(b"\0\0\0\0mjpg\0\0\0\x10\xff\xd9"));
}

#[tokio::test]
async fn opening_a_missing_file_fails() {
    let source = Source::Path("/nonexistent/video.mp4".to_owned());

    assert!(Camera::open(&source).await.is_err());
}

/// A picture which takes long to decode.
fn noise(width: i32, height: i32) -> Mat {
    let mut picture =
        Mat::new_rows_cols_with_default(height, width, CV_8UC3, Scalar::all(0.0)).unwrap();
    randu(&mut picture, &Scalar::all(0.0), &Scalar::all(200.0)).unwrap();
    picture
}

/// Accepts one connection on a local port, reads the request and hands it to `answer`.
fn serve(answer: impl FnOnce(TcpStream) + Send + 'static) -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/video", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            match socket.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => request.extend_from_slice(&chunk[..n]),
            }
        }
        answer(socket);
    });
    Source::Path(url)
}

const IDS: usize = 32;
const BLOCK: i32 = 96;

/// Noisy pictures which carry their number, modulo [`IDS`], as blocks of black and white.
fn numbered_pictures() -> Vec<Vec<u8>> {
    let background = noise(2560, 1440);
    (0..IDS)
        .map(|id| {
            let mut picture = background.try_clone().unwrap();
            for bit in 0..5 {
                let color = if id >> bit & 1 == 1 { 255.0 } else { 0.0 };
                imgproc::rectangle(
                    &mut picture,
                    Rect::from_points(
                        Point::new(bit * BLOCK, 0),
                        Point::new((bit + 1) * BLOCK, BLOCK),
                    ),
                    Scalar::all(color),
                    imgproc::FILLED,
                    imgproc::LINE_8,
                    0,
                )
                .unwrap();
            }
            let mut encoded = Vector::<u8>::new();
            let parameters = Vector::<i32>::from_slice(&[imgcodecs::IMWRITE_JPEG_QUALITY, 90]);
            assert!(imgcodecs::imencode(".jpg", &picture, &mut encoded, &parameters).unwrap());
            encoded.to_vec()
        })
        .collect()
}

fn number_of(picture: &Mat) -> usize {
    (0..5)
        .filter(|bit| {
            let pixel: &Vec3b = picture.at_2d(BLOCK / 2, bit * BLOCK + BLOCK / 2).unwrap();
            pixel[0] > 127
        })
        .map(|bit| 1 << bit)
        .sum()
}

/// A stream whose network keeps stalling, and then delivers what it has held back at once. Large,
/// noisy pictures take longer to decode than [`WAITING_GRAB`].
#[tokio::test]
async fn a_stalling_mjpeg_stream_never_gives_an_old_picture() {
    const BETWEEN: Duration = Duration::from_millis(40);
    let pictures = numbered_pictures();
    // When each picture has been taken.
    let taken = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let times = taken.clone();
    let source = serve(move |mut socket| {
        let header = "HTTP/1.1 200 OK\r\n\
                      Content-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n";
        if socket.write_all(header.as_bytes()).is_err() {
            return;
        }
        let start = Instant::now();
        let mut held = Vec::new();
        for number in 0u32..2000 {
            thread::sleep((start + BETWEEN * number).saturating_duration_since(Instant::now()));
            let picture = &pictures[number as usize % IDS];
            times.lock().unwrap().push(Instant::now());
            write!(
                held,
                "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                picture.len()
            )
            .unwrap();
            held.extend_from_slice(picture);
            held.extend_from_slice(b"\r\n");
            // Every second there is a stall of 400 ms.
            if !(10..20).contains(&(number % 25)) {
                if socket.write_all(&held).is_err() {
                    return;
                }
                held.clear();
            }
        }
    });
    let camera = Camera::open(&source).await.unwrap();

    for request in 0..16 {
        tokio::time::sleep(Duration::from_millis(137 * request % 500)).await;
        let not_before = Instant::now() + Duration::from_millis(100);

        let picture = camera.fresh_frame(not_before).await.unwrap();

        assert_eq!((picture.cols(), picture.rows()), (2560, 1440));
        let id = number_of(&picture);
        let taken = taken.lock().unwrap();
        let (_, &when) = taken
            .iter()
            .enumerate()
            .rev()
            .find(|(number, _)| number % IDS == id)
            .unwrap();
        assert!(
            when >= not_before,
            "request {request} was given a picture taken {:?} too early",
            not_before - when
        );
    }
}

#[tokio::test]
async fn a_stream_which_is_not_mjpeg_is_refused() {
    let source = serve(|mut socket| {
        let _ = socket.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: video/x-yuv4mpegpipe\r\nConnection: close\r\n\r\n\
              YUV4MPEG2 W64 H48 F30:1 Ip A1:1 C420jpeg\n",
        );
        for _ in 0..60 {
            let frame = [b"FRAME\n".as_slice(), &[128; 64 * 48 * 3 / 2]].concat();
            if socket.write_all(&frame).is_err() {
                return;
            }
        }
    });

    let Err(reason) = Camera::open(&source).await else {
        panic!("the stream was accepted");
    };

    assert!(reason.contains("not MJPEG"), "{reason}");
}

#[tokio::test]
async fn opening_a_stream_which_does_not_answer_can_be_given_up() {
    let source = serve(|socket| {
        thread::sleep(Duration::from_secs(8));
        drop(socket);
    });
    let asked = Instant::now();

    // On a runtime with one thread, which a blocking open would hold up.
    let opened = tokio::time::timeout(Duration::from_millis(500), Camera::open(&source)).await;

    assert!(opened.is_err(), "{:?}", opened.map(|camera| camera.err()));
    assert!(asked.elapsed() < Duration::from_secs(5));
}
