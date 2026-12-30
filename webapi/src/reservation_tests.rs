//! How the existing services answer while the lights are reserved.
//!
//! No plugins are available here, so no animation is selected in these tests.

use std::path::PathBuf;

use actix_web::{
    App,
    http::StatusCode,
    test::{TestRequest, call_service, init_service, read_body_json},
    web,
};
use chrono_tz::Tz;
use rustmas_animator::{
    Controller, ControllerConfig,
    light_client::{combined::CombinedLightClient, feedback::FeedbackLightClient},
};
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc};

use crate::{
    AnimationController, animations,
    clock::SystemClock,
    config::{CaptureConfig, RustmasConfig},
    db::SharedDbConnection,
    events, parameters, playlists,
    program::Program,
    schedule,
    state::SharedState,
};

/// Services backed by an empty database and a controller without lights.
struct Backend {
    controller: web::Data<AnimationController>,
    animations: web::Data<animations::Logic>,
    parameters: web::Data<parameters::Logic>,
    program: web::Data<Program>,
    state: web::Data<SharedState>,
}

impl Backend {
    async fn new() -> Self {
        let config = RustmasConfig {
            database_path: "sqlite::memory:".into(),
            controller: ControllerConfig {
                points_path: None,
                lights: Vec::new(),
                plugin_path: PathBuf::new(),
            },
            capture: CaptureConfig::default(),
            server: Default::default(),
            schedule: Default::default(),
        };
        let db = SharedDbConnection::from_config(&config).await.unwrap();
        let state = SharedState::default();
        let animations =
            animations::Logic::from(db.clone(), &config, state.clone(), vec![(0.0, 0.0, 0.0)]);

        // The visualizer's place, so that the render task has somewhere to send frames to.
        let (sender, mut frames) = mpsc::channel(1);
        tokio::spawn(async move { while frames.recv().await.is_some() {} });
        let lights = CombinedLightClient::builder()
            .with_observer(FeedbackLightClient::new(sender))
            .build_combined();

        let controller =
            web::Data::new(Mutex::new(Controller::without_event_generators(lights, 1)));
        let animations = web::Data::new(animations);
        let parameters = web::Data::new(parameters::Logic::from(db.clone(), state.clone()));
        let clock = SystemClock::shared();
        let schedule = schedule::Logic::load(db.clone(), Tz::UTC, clock.clone())
            .await
            .unwrap();
        let program = Program::new(
            controller.clone(),
            (animations.clone(), parameters.clone()),
            web::Data::new(playlists::Logic::new(db)),
            web::Data::new(schedule),
            state.clone(),
            clock,
        );
        Self {
            controller,
            animations,
            program: web::Data::new(program),
            parameters,
            state: web::Data::new(state),
        }
    }
}

/// The services of the web API for a backend. A macro, as the type of a test service names
/// crates which aren't direct dependencies.
macro_rules! service {
    ($backend:expr) => {
        init_service(
            App::new()
                .service(events::service())
                .service(animations::service())
                .service(parameters::service())
                .app_data($backend.controller.clone())
                .app_data($backend.animations.clone())
                .app_data($backend.program.clone())
                .app_data($backend.parameters.clone())
                .app_data($backend.state.clone()),
        )
        .await
    };
}

/// Requests which change the animation, with the status they get when the lights are free.
fn changes() -> [(&'static str, Option<Value>, StatusCode); 5] {
    [
        (
            "/animations/switch/",
            Some(json!({"animation_id": "io.test.missing", "params": null})),
            StatusCode::NOT_FOUND,
        ),
        ("/animations/reload/", None, StatusCode::BAD_REQUEST),
        ("/animations/turn_off/", None, StatusCode::OK),
        (
            "/params/",
            Some(json!({"values": {}})),
            StatusCode::PRECONDITION_FAILED,
        ),
        ("/params/reset/", None, StatusCode::PRECONDITION_FAILED),
    ]
}

fn post(path: &str, body: Option<Value>) -> TestRequest {
    let request = TestRequest::post().uri(path);
    match body {
        Some(body) => request.set_json(body),
        None => request,
    }
}

#[actix_web::test]
async fn changes_are_answered_with_conflict_while_reserved() {
    let backend = Backend::new().await;
    let service = service!(backend);
    let reservation = backend
        .controller
        .lock()
        .await
        .reserve_lights()
        .await
        .unwrap();

    for (path, body, _) in changes() {
        let response = call_service(&service, post(path, body).to_request()).await;

        assert_eq!(response.status(), StatusCode::CONFLICT, "{path}");
        let body: Value = read_body_json(response).await;
        assert_eq!(body, json!({"error": "the lights are reserved"}), "{path}");
    }

    drop(reservation);
    for (path, body, expected) in changes() {
        let response = call_service(&service, post(path, body).to_request()).await;

        assert_eq!(response.status(), expected, "{path}");
    }
}

#[actix_web::test]
async fn saving_and_events_keep_working_while_reserved() {
    let backend = Backend::new().await;
    let service = service!(backend);
    let _reservation = backend
        .controller
        .lock()
        .await
        .reserve_lights()
        .await
        .unwrap();

    let event = json!({"event": {"CustomTrigger": {"trigger_id": "test"}}});
    let response = call_service(&service, post("/events/send/", Some(event)).to_request()).await;
    assert_eq!(response.status(), StatusCode::OK);

    // The same answer as without a reservation, as there is nothing to save.
    let response = call_service(&service, post("/params/save/", None).to_request()).await;
    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);

    let response = call_service(&service, post("/events/restart/", None).to_request()).await;
    assert_eq!(response.status(), StatusCode::OK);

    let list = TestRequest::get().uri("/animations/list/").to_request();
    assert_eq!(call_service(&service, list).await.status(), StatusCode::OK);
}
