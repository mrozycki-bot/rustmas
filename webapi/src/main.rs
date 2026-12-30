mod animations;
mod capture;
mod clock;
mod config;
mod db;
mod events;
mod files;
#[cfg(test)]
mod hostile_tests;
mod parameters;
mod playlists;
mod points;
mod program;
mod random;
mod requests;
#[cfg(test)]
mod reservation_tests;
mod resume;
mod schedule;
mod state;
mod visualizer;

use ::config::Config;
use actix_cors::Cors;
use config::RustmasConfig;
use db::SharedDbConnection;
use log::{error, info};
use std::error::Error;
use tokio::sync::{Mutex, mpsc};

use actix_web::{App, HttpServer, web};

type AnimationController = Mutex<rustmas_animator::Controller>;

#[actix_web::main]
async fn main() -> Result<(), Box<dyn Error>> {
    env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .init();

    let config = Config::builder()
        .add_source(::config::File::with_name("Rustmas"))
        .add_source(::config::Environment::with_prefix("RUSTMAS"))
        .build()?
        .try_deserialize::<RustmasConfig>()?;

    info!("Setting up database");
    let shared_db = SharedDbConnection::from_config(&config).await?;
    let state = state::SharedState::default();
    let parameters = web::Data::new(parameters::Logic::from(shared_db.clone(), state.clone()));
    let points = points::PointsStore::load(shared_db.clone()).await?;
    capture::import_points(&config, &points).await?;
    let points = web::Data::new(points);
    let animations = web::Data::new(animations::Logic::from(
        shared_db.clone(),
        &config,
        state.clone(),
        points.current().to_vec(),
    ));
    let playlists = web::Data::new(playlists::Logic::new(shared_db.clone()));
    let clock = clock::SystemClock::shared();
    let schedule = web::Data::new(
        schedule::Logic::load(shared_db.clone(), config.schedule.zone()?, clock.clone()).await?,
    );
    let resume_storage = resume::Storage::new(shared_db);

    let (sender, receiver) = mpsc::channel::<lightfx::Frame>(1);

    info!("Starting controller");
    let controller = rustmas_animator::Controller::from_config(
        &config.controller,
        Some(sender),
        points.current().len(),
    )
    .inspect_err(|e| error!("Could not start animations controller: {e}"))?;
    let endpoint_count = controller.endpoint_count();
    animations.list_changed(&controller).await?;
    let controller = web::Data::new(Mutex::new(controller));
    let program = web::Data::new(program::Program::new(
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
    animations::publish_failures(controller.clone(), state.clone());
    program::Program::run(program.clone(), program::TICK);

    let capture = web::Data::new(capture::Logic::new(
        &config.capture,
        endpoint_count,
        controller.clone(),
        points.clone(),
        animations.clone(),
        state.clone(),
    ));

    let state = web::Data::new(state);
    let visualizer_service = visualizer::service_factory(receiver);
    let listen_on = (config.server.address.clone(), config.server.port);
    info!("Listening on {}:{}", listen_on.0, listen_on.1);

    let result = HttpServer::new(move || {
        App::new()
            .wrap(Cors::permissive())
            .service(events::service())
            .service(animations::service())
            .service(parameters::service())
            .service(playlists::service())
            .service(program::service())
            .service(schedule::service())
            .service(capture::service())
            .service(state::service())
            .service(visualizer_service())
            .app_data(controller.clone())
            .app_data(parameters.clone())
            .app_data(animations.clone())
            .app_data(playlists.clone())
            .app_data(schedule.clone())
            .app_data(program.clone())
            .app_data(points.clone())
            .app_data(capture.clone())
            .app_data(state.clone())
    })
    .bind(listen_on)?
    .run()
    .await;
    saver.stop().await;
    result?;

    Ok(())
}
