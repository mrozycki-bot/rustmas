//! A backend for tests, a client for it, mock light controllers and synthetic pictures.

use std::{
    io::Cursor,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use actix_web::{App, HttpResponse, HttpServer, dev::ServerHandle, web};
use async_trait::async_trait;
use image::{ImageFormat, Rgb, RgbImage};
use lightfx::{Color, Frame};
use rustmas_animator::{
    Controller, ControllerConfig, EventGenerators,
    light_client::{LightClient, LightClientError, LightsConfig, combined::CombinedLightClient},
};
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, mpsc, watch},
    task::JoinHandle,
};

use crate::{
    AnimationController, animations, capture,
    clock::{SharedClock, SystemClock},
    config::{CaptureConfig, RustmasConfig, ScheduleConfig},
    db::SharedDbConnection,
    events, parameters, playlists,
    points::{PointsSource, PointsStore},
    program::{self, Program},
    resume, schedule, state, visualizer,
};

/// A fresh directory which is removed when dropped.
pub struct TestDir(pub PathBuf);

impl TestDir {
    pub fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        Self::at(std::env::temp_dir().join(format!(
            "rustmas-capture-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        )))
    }

    /// As [`TestDir::new`], in a given place.
    pub fn at(path: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("plugins")).unwrap();
        std::fs::write(path.join("db.sqlite"), "").unwrap();
        Self(path)
    }

    pub fn captures(&self) -> PathBuf {
        self.0.join("captures")
    }

    pub fn session(&self, id: &str) -> PathBuf {
        self.captures().join("sessions").join(id)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub const ORIGINAL_POINTS: [(f64, f64, f64); 3] =
    [(0.5, 0.0, 0.0), (0.0, 0.5, 0.0), (0.0, 0.0, 0.5)];

/// What a new backend without a database uses.
#[derive(Default)]
pub enum InitialPoints {
    /// [`ORIGINAL_POINTS`], from a session which is gone.
    #[default]
    Original,
    /// Nothing is configured, as after a fresh installation.
    Example,
    /// The points file of an earlier version is configured.
    Import(PathBuf),
}

/// Records what the controller sends, in the place of the visualizer.
#[derive(Clone, Default)]
pub struct Observer(Arc<StdMutex<Vec<Vec<Color>>>>);

impl Observer {
    pub fn last(&self) -> Vec<Color> {
        self.0.lock().unwrap().last().cloned().unwrap_or_default()
    }

    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

#[async_trait]
impl LightClient for Observer {
    async fn display_frame(&self, frame: &Frame) -> Result<(), LightClientError> {
        self.0
            .lock()
            .unwrap()
            .push(frame.pixels_iter().copied().collect());
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightMode {
    Accept,
    Fail,
    /// Requests aren't answered until the mode changes.
    Hold,
}

struct MockLightState {
    mode: watch::Sender<LightMode>,
    /// Bodies of the requests, in the order of arrival.
    received: StdMutex<Vec<Vec<u8>>>,
}

/// A light controller speaking HTTP, on a local port.
pub struct MockLight {
    state: Arc<MockLightState>,
    address: SocketAddr,
    server: ServerHandle,
}

impl MockLight {
    pub async fn start() -> Self {
        let state = Arc::new(MockLightState {
            mode: watch::Sender::new(LightMode::Accept),
            received: StdMutex::default(),
        });
        let data = web::Data::from(state.clone());
        let server = HttpServer::new(move || {
            App::new().app_data(data.clone()).default_service(web::to(
                |state: web::Data<MockLightState>, body: web::Bytes| async move {
                    state.received.lock().unwrap().push(body.to_vec());
                    let mut mode = state.mode.subscribe();
                    let mode = *mode
                        .wait_for(|&mode| mode != LightMode::Hold)
                        .await
                        .unwrap();
                    match mode {
                        LightMode::Accept => HttpResponse::Ok().finish(),
                        _ => HttpResponse::InternalServerError().finish(),
                    }
                },
            ))
        })
        .workers(1)
        .disable_signals()
        .shutdown_timeout(0)
        .bind(("127.0.0.1", 0))
        .unwrap();
        let address = server.addrs()[0];
        let server = server.run();
        let handle = server.handle();
        actix_web::rt::spawn(server);
        Self {
            state,
            address,
            server: handle,
        }
    }

    pub fn config(&self) -> LightsConfig {
        serde_json::from_value(json!({ "remote": format!("http://{}/", self.address) })).unwrap()
    }

    pub fn set(&self, mode: LightMode) {
        self.state.mode.send_replace(mode);
    }

    pub fn count(&self) -> usize {
        self.state.received.lock().unwrap().len()
    }

    /// The last frame received, as RGB triplets.
    pub fn last(&self) -> Vec<[u8; 3]> {
        self.state
            .received
            .lock()
            .unwrap()
            .last()
            .map(|body| body.as_chunks::<3>().0.to_vec())
            .unwrap_or_default()
    }

    /// Waits until more than `count` frames have been received.
    pub async fn wait_for_more_than(&self, count: usize) {
        eventually(|| async move { self.count() > count }).await;
    }

    pub async fn stop(&self) {
        self.set(LightMode::Accept);
        self.server.stop(false).await;
    }
}

/// Waits until something becomes true.
pub async fn eventually<F: Future<Output = bool>>(mut condition: impl FnMut() -> F) {
    for _ in 0..500 {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the condition did not become true");
}

/// A confirmation timeout for tests which hold the answers of a light controller: far longer than
/// they take, also on a busy machine.
const PATIENT_CONFIRMATION: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Options {
    pub lights: Vec<LightsConfig>,
    /// How long the backend tries to set the lights, if not briefly.
    pub confirmation_timeout: Option<Duration>,
    pub idle_timeout: Option<Duration>,
    pub points: InitialPoints,
    pub event_generators: EventGenerators,
    /// The time for playlists, if not the real one.
    pub clock: Option<SharedClock>,
}

impl Options {
    /// With one light controller whose answers the test holds back.
    pub fn held_light(light: &MockLight) -> Self {
        Self {
            lights: vec![light.config()],
            confirmation_timeout: Some(PATIENT_CONFIRMATION),
            ..Self::default()
        }
    }
}

/// A backend on a local port, wired up like the real one.
pub struct Backend {
    pub controller: web::Data<AnimationController>,
    pub points: web::Data<PointsStore>,
    pub capture: web::Data<capture::Logic>,
    pub db: SharedDbConnection,
    pub observer: Observer,
    pub address: SocketAddr,
    client: reqwest::Client,
    server: ServerHandle,
    saver: resume::Saver,
    tasks: [JoinHandle<()>; 2],
    pub state: state::SharedState,
    pub config: RustmasConfig,
}

impl Backend {
    pub async fn start(dir: &TestDir) -> Self {
        Self::start_with(dir, Options::default()).await
    }

    /// Starting another backend on the same directory is a restart.
    pub async fn start_with(dir: &TestDir, options: Options) -> Self {
        let config = RustmasConfig {
            database_path: dir.0.join("db.sqlite"),
            controller: ControllerConfig {
                points_path: match &options.points {
                    InitialPoints::Import(path) => Some(path.clone()),
                    _ => None,
                },
                lights: options.lights,
                plugin_path: dir.0.join("plugins"),
            },
            capture: CaptureConfig {
                path: dir.captures(),
                ..CaptureConfig::default()
            },
            server: Default::default(),
            schedule: ScheduleConfig {
                time_zone: Some("Europe/Warsaw".into()),
            },
        };
        let db = SharedDbConnection::from_config(&config).await.unwrap();
        let points = PointsStore::load(db.clone()).await.unwrap();
        capture::import_points(&config, &points).await.unwrap();
        if matches!(options.points, InitialPoints::Original) && points.source().is_none() {
            let source = PointsSource {
                session: "0".into(),
                inputs_revision: 0,
                positions_version: None,
                offset: [0.0; 3],
            };
            points
                .replace(source, ORIGINAL_POINTS.to_vec())
                .await
                .unwrap();
        }
        let points = web::Data::new(points);
        let state = state::SharedState::default();
        let parameters = web::Data::new(parameters::Logic::from(db.clone(), state.clone()));
        let animations = web::Data::new(animations::Logic::from(
            db.clone(),
            &config,
            state.clone(),
            points.current().to_vec(),
        ));

        let playlists = web::Data::new(playlists::Logic::new(db.clone()));
        let clock = options.clock.unwrap_or_else(SystemClock::shared);
        let schedule = web::Data::new(
            schedule::Logic::load(db.clone(), config.schedule.zone().unwrap(), clock.clone())
                .await
                .unwrap(),
        );

        let observer = Observer::default();
        let lights = CombinedLightClient::builder()
            .with_observer(observer.clone())
            .with_config(&config.controller.lights)
            .unwrap()
            .build_combined();
        let mut controller = Controller::with_event_generators(
            lights,
            points.current().len(),
            options.event_generators,
        );
        controller.set_confirmation_timeout(
            options
                .confirmation_timeout
                .unwrap_or(Duration::from_millis(1500)),
        );
        let endpoint_count = controller.endpoint_count();
        let resume_storage = resume::Storage::new(db.clone());
        let controller = web::Data::new(Mutex::new(controller));
        let program = web::Data::new(Program::new(
            controller.clone(),
            (animations.clone(), parameters.clone()),
            playlists.clone(),
            schedule.clone(),
            state.clone(),
            clock,
        ));
        {
            let controller = controller.lock().await;
            resume::restore(
                &resume_storage,
                &controller,
                &animations,
                &parameters,
                &program,
                &state,
            )
            .await;
            state.event_generators_changed(&controller).await;
        }
        let saver = resume::Saver::start(resume_storage, &state);
        state.points_changed(points.in_use());
        let failures = animations::publish_failures(controller.clone(), state.clone());
        let ticks = Program::run(program.clone(), Duration::from_millis(10));

        let mut capture = capture::Logic::new(
            &config.capture,
            endpoint_count,
            controller.clone(),
            points.clone(),
            animations.clone(),
            state.clone(),
        );
        if let Some(timeout) = options.idle_timeout {
            capture = capture.with_idle_timeout(timeout);
        }
        let capture = web::Data::new(capture);

        let (_unused, receiver) = mpsc::channel(1);
        let visualizer = visualizer::service_factory(receiver);
        let shared_state = state.clone();
        let app_data = (controller.clone(), points.clone(), web::Data::new(state));
        let capture_data = capture.clone();
        let server = HttpServer::new(move || {
            App::new()
                .service(events::service())
                .service(animations::service())
                .service(parameters::service())
                .service(playlists::service())
                .service(program::service())
                .service(schedule::service())
                .service(capture::service())
                .service(state::service())
                .service(visualizer())
                .app_data(app_data.0.clone())
                .app_data(app_data.1.clone())
                .app_data(app_data.2.clone())
                .app_data(parameters.clone())
                .app_data(animations.clone())
                .app_data(playlists.clone())
                .app_data(schedule.clone())
                .app_data(program.clone())
                .app_data(capture_data.clone())
        })
        .workers(2)
        .disable_signals()
        .shutdown_timeout(0)
        .bind(("127.0.0.1", 0))
        .unwrap();
        let address = server.addrs()[0];
        let server = server.run();
        let handle = server.handle();
        actix_web::rt::spawn(server);

        Self {
            controller,
            points,
            capture,
            db,
            observer,
            address,
            client: reqwest::Client::new(),
            server: handle,
            saver,
            tasks: [failures, ticks],
            state: shared_state,
            config,
        }
    }

    pub async fn stop(self) {
        self.server.stop(false).await;
        self.tasks.iter().for_each(JoinHandle::abort);
        self.saver.stop().await;
    }

    pub async fn lights_reserved(&self) -> bool {
        self.controller.lock().await.lights_reserved()
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    async fn json(request: reqwest::RequestBuilder) -> (u16, Value) {
        // As long as the configurator waits for its slowest requests.
        let response = request
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        let body = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("not JSON ({e}), status {status}: {text:?}"));
        (status, body)
    }

    pub async fn get(&self, path: &str) -> (u16, Value) {
        Self::json(self.client.get(self.url(path))).await
    }

    pub async fn post(&self, path: &str) -> (u16, Value) {
        Self::json(self.client.post(self.url(path))).await
    }

    pub async fn post_json(&self, path: &str, body: Value) -> (u16, Value) {
        Self::json(self.client.post(self.url(path)).json(&body)).await
    }

    pub async fn put_json(&self, path: &str, body: Value) -> (u16, Value) {
        Self::json(self.client.put(self.url(path)).json(&body)).await
    }

    pub async fn delete(&self, path: &str) -> (u16, Value) {
        Self::json(self.client.delete(self.url(path))).await
    }

    pub async fn upload(&self, path: &str, picture: Vec<u8>) -> (u16, Value) {
        Self::json(self.client.post(self.url(path)).body(picture)).await
    }

    /// Status, content type and body.
    pub async fn bytes(&self, path: &str) -> (u16, String, Vec<u8>) {
        let response = self.client.get(self.url(path)).send().await.unwrap();
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .map(|value| value.to_str().unwrap().to_owned())
            .unwrap_or_default();
        (
            status,
            content_type,
            response.bytes().await.unwrap().to_vec(),
        )
    }

    /// A successful GET.
    pub async fn read(&self, path: &str) -> Value {
        ok(path, self.get(path).await)
    }

    /// A successful POST without a body.
    pub async fn act(&self, path: &str) -> Value {
        ok(path, self.post(path).await)
    }

    /// Creates a session, which becomes active, and returns its ID.
    pub async fn create(&self, kind: &str, light_count: usize) -> String {
        let body = json!({ "kind": kind, "light_count": light_count });
        let status = ok("create", self.post_json("/capture/sessions/", body).await);
        status["id"].as_str().unwrap().to_owned()
    }

    pub async fn status(&self, session: &str) -> Value {
        self.read(&format!("/capture/sessions/{session}/")).await
    }

    pub async fn start_view(&self, session: &str, view: &str) -> Value {
        self.act(&format!("/capture/sessions/{session}/views/{view}/start/"))
            .await
    }

    pub async fn upload_light(
        &self,
        session: &str,
        view: &str,
        index: usize,
        picture: &str,
        bytes: Vec<u8>,
    ) -> (u16, Value) {
        let path = format!("/capture/sessions/{session}/views/{view}/lights/{index}/{picture}/");
        self.upload(&path, bytes).await
    }

    pub async fn upload_reference(
        &self,
        session: &str,
        view: &str,
        bytes: Vec<u8>,
    ) -> (u16, Value) {
        let path = format!("/capture/sessions/{session}/views/{view}/reference/");
        self.upload(&path, bytes).await
    }

    /// Uploads both pictures of a light, found at `position`, or nowhere.
    pub async fn capture_light(
        &self,
        session: &str,
        view: &str,
        index: usize,
        position: Option<(u32, u32)>,
    ) -> Value {
        ok(
            "off",
            self.upload_light(session, view, index, "off", png(None))
                .await,
        );
        ok(
            "on",
            self.upload_light(session, view, index, "on", png(position))
                .await,
        )
    }

    /// Captures a whole view, with the lights found at the given positions.
    pub async fn capture_view(&self, session: &str, view: &str, lights: &[Option<(u32, u32)>]) {
        self.start_view(session, view).await;
        for (index, &position) in lights.iter().enumerate() {
            self.capture_light(session, view, index, position).await;
        }
        ok(
            "reference",
            self.upload_reference(session, view, png(None)).await,
        );
    }

    /// A complete 3D session with the synthetic tree.
    pub async fn capture_tree(&self) -> String {
        let session = self.create("3d", TREE_LIGHTS).await;
        for view in VIEWS {
            self.capture_view(&session, view, &tree_view(view)).await;
        }
        session
    }

    pub async fn result_csv(&self, session: &str) -> Vec<u8> {
        let (status, content_type, csv) = self
            .bytes(&format!("/capture/sessions/{session}/result/csv/"))
            .await;
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&csv));
        assert!(content_type.starts_with("text/csv"), "{content_type}");
        csv
    }

    pub async fn view_csv(&self, session: &str, view: &str) -> Vec<u8> {
        let (status, _, csv) = self
            .bytes(&format!("/capture/sessions/{session}/views/{view}/csv/"))
            .await;
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&csv));
        csv
    }
}

pub fn ok(what: &str, (status, body): (u16, Value)) -> Value {
    assert_eq!(status, 200, "{what}: {body}");
    body
}

/// Checks that a request was refused with an error message.
#[track_caller]
pub fn assert_error((status, body): (u16, Value), expected: u16) -> String {
    assert_eq!(status, expected, "{body}");
    body["error"]
        .as_str()
        .unwrap_or_else(|| panic!("no error message: {body}"))
        .to_owned()
}

pub fn light(index: usize, picture: &str) -> Value {
    json!({ "type": "light", "index": index, "picture": picture })
}

pub fn reference_step() -> Value {
    json!({ "type": "reference" })
}

pub fn complete_step() -> Value {
    json!({ "type": "complete" })
}

/// The status of one view within the status of a session.
pub fn view_status<'a>(status: &'a Value, view: &str) -> &'a Value {
    status["views"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["view"] == view)
        .unwrap()
}

pub const WIDTH: u32 = 160;
pub const HEIGHT: u32 = 120;

/// A dim picture, with a bright spot if a light is visible.
pub fn picture(light: Option<(u32, u32)>) -> RgbImage {
    let mut picture = RgbImage::from_pixel(WIDTH, HEIGHT, Rgb([10, 10, 10]));
    if let Some((x, y)) = light {
        for dx in 0..5 {
            for dy in 0..5 {
                picture.put_pixel(x + dx - 2, y + dy - 2, Rgb([250, 250, 250]));
            }
        }
    }
    picture
}

pub fn encoded(picture: &RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

pub fn png(light: Option<(u32, u32)>) -> Vec<u8> {
    encoded(&picture(light), ImageFormat::Png)
}

pub fn jpeg(light: Option<(u32, u32)>) -> Vec<u8> {
    encoded(&picture(light), ImageFormat::Jpeg)
}

/// Where a light at `position` is found: only the pixels one from its edge or more have neighbours
/// as bright on all sides, and the first of its brightest pixels wins.
pub fn found_at((x, y): (u32, u32)) -> (u64, u64) {
    (u64::from(x) - 1, u64::from(y) - 1)
}

pub const VIEWS: [&str; 4] = ["front", "right", "back", "left"];
pub const TREE_LIGHTS: usize = 12;

/// Where the lights of a small spiral shaped tree appear from one side.
pub fn tree_view(view: &str) -> Vec<Option<(u32, u32)>> {
    (0..TREE_LIGHTS)
        .map(|i| {
            let t = i as f64;
            let angle = 0.55 * t;
            let (x, z) = (0.9 * angle.cos(), 0.9 * angle.sin());
            let y = -0.8 + 0.14 * t + 0.01 * (t * 1.7).sin();
            // The sides aren't exact mirror images, as with a real camera.
            let across = match view {
                "front" => x,
                "back" => -x + 0.06 * (t * 2.3).sin(),
                "right" => z,
                "left" => -z + 0.05 * (t * 3.1).cos(),
                other => panic!("no view {other}"),
            };
            let u = (80.0 + across * 50.0).round() as u32;
            let v = (60.0 - y * 50.0).round() as u32;
            Some((u, v))
        })
        .collect()
}

/// Every file under a directory, with its content.
pub fn files_under(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            let content = std::fs::read(&path).unwrap();
            files.push((path, content));
        }
    }
    files.sort();
    files
}
