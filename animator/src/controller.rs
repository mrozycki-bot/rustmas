use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use std::time::Duration as StdDuration;

use animation_api::event::Event;
use animation_api::schema::{Configuration, ConfigurationSchema, ParameterValue};
use animation_wasm_bindings::host::{AnimationPlugin, AnimationPluginError, PluginFailure};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use client::combined::CombinedLightClient;
#[cfg(feature = "audio")]
use events::beat_generator::BeatEventGenerator;
use events::event_generator::EventGenerator;
#[cfg(feature = "audio")]
use events::fft_generator::FftEventGenerator;
#[cfg(feature = "midi")]
use events::midi_generator::MidiEventGenerator;
use lightfx::Frame;
use log::{debug, info, warn};
use rustmas_light_client as client;
use rustmas_light_client::{LightClientError, LightsConfig};
use tokio::sync::{Mutex, MutexGuard, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::ControllerConfig;
use crate::factory::AnimationFactoryError;
use crate::reservation::{
    self, DEFAULT_CONFIRMATION_TIMEOUT, Lights, LightsCommand, LightsReservation, Shared,
};

/// Longest sleep of the render loop, so that it notices changes of the schedule.
const MAX_RENDER_SLEEP_MS: i64 = 33;

/// Longest time between frames. An animation which has to be drawn only after changes is drawn this
/// often too.
const MAX_FRAME_INTERVAL_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// How long after a frame which didn't reach every endpoint it is sent again, unless a newer one
/// has replaced it by then.
const RESEND_INTERVAL: StdDuration = StdDuration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum ControllerError {
    #[error("animation controller error: {reason}")]
    InternalError { reason: String },

    #[error(transparent)]
    AnimationPluginError(#[from] AnimationPluginError),

    #[error("animation factory error: {0}")]
    AnimationFactoryError(#[from] AnimationFactoryError),

    #[error("no animation selected")]
    NoAnimationSelected,

    #[error("the lights are reserved")]
    LightsReserved,

    #[error("the render task has stopped")]
    RenderTaskStopped,
}

/// What the controller needs from an animation. Only plugins implement it outside of tests.
#[async_trait]
trait LoadedAnimation: Send + Sync {
    fn id(&self) -> &str;
    async fn configuration(&self) -> Result<Configuration, AnimationPluginError>;
    async fn update(&self, time_delta: f64) -> Result<(), AnimationPluginError>;
    async fn render(&self) -> Result<Frame, AnimationPluginError>;
    async fn get_fps(&self) -> Result<f64, AnimationPluginError>;
    async fn get_parameters(&self)
    -> Result<HashMap<String, ParameterValue>, AnimationPluginError>;
    async fn set_parameters(
        &mut self,
        values: &HashMap<String, ParameterValue>,
    ) -> Result<(), AnimationPluginError>;
    async fn send_event(&self, event: Event) -> Result<(), AnimationPluginError>;
}

#[async_trait]
impl LoadedAnimation for AnimationPlugin {
    fn id(&self) -> &str {
        &self.manifest().id
    }

    async fn configuration(&self) -> Result<Configuration, AnimationPluginError> {
        AnimationPlugin::configuration(self).await
    }

    async fn update(&self, time_delta: f64) -> Result<(), AnimationPluginError> {
        AnimationPlugin::update(self, time_delta).await
    }

    async fn render(&self) -> Result<Frame, AnimationPluginError> {
        AnimationPlugin::render(self).await
    }

    async fn get_fps(&self) -> Result<f64, AnimationPluginError> {
        AnimationPlugin::get_fps(self).await
    }

    async fn get_parameters(
        &self,
    ) -> Result<HashMap<String, ParameterValue>, AnimationPluginError> {
        AnimationPlugin::get_parameters(self).await
    }

    async fn set_parameters(
        &mut self,
        values: &HashMap<String, ParameterValue>,
    ) -> Result<(), AnimationPluginError> {
        AnimationPlugin::set_parameters(self, values).await
    }

    async fn send_event(&self, event: Event) -> Result<(), AnimationPluginError> {
        AnimationPlugin::send_event(self, event).await
    }
}

/// The time which animations are scheduled by.
#[derive(Clone, Copy)]
enum Clock {
    System,
    /// Follows tokio's clock, so that tests can pause and advance it.
    #[cfg(test)]
    Tokio {
        epoch: DateTime<Utc>,
        start: tokio::time::Instant,
    },
}

impl Clock {
    fn now(&self) -> DateTime<Utc> {
        match self {
            Clock::System => Utc::now(),
            #[cfg(test)]
            Clock::Tokio { epoch, start } => *epoch + Duration::from_std(start.elapsed()).unwrap(),
        }
    }
}

/// An animation which did something wrong while it played, so that the lights are off now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedAnimation {
    pub id: String,
    pub failure: PluginFailure,
}

/// The time from one frame to the next, whatever the frame rate is.
fn frame_interval(fps: f64) -> Duration {
    let interval = if fps > 0.0 {
        (1000.0 / fps).min(MAX_FRAME_INTERVAL_MS)
    } else {
        MAX_FRAME_INTERVAL_MS
    };
    Duration::milliseconds(interval as i64)
}

/// The event generators by ID.
pub type EventGenerators = HashMap<String, Box<dyn EventGenerator>>;

struct ControllerState {
    animation: Option<Box<dyn LoadedAnimation>>,
    clock: Clock,
    /// Set when the lights get reserved, until the render task resumes the animation.
    paused: bool,
    last_frame: DateTime<Utc>,
    next_frame: DateTime<Utc>,
    fps: f64,
    event_generators: EventGenerators,
    /// Set while the lights are off because the animation has been stopped.
    stopped: watch::Sender<Option<StoppedAnimation>>,
}

impl ControllerState {
    async fn set_animation(
        &mut self,
        animation: Option<Box<dyn LoadedAnimation>>,
    ) -> Result<(), ControllerError> {
        let now = self.clock.now();
        self.fps = if let Some(animation) = &animation {
            animation.get_fps().await?
        } else {
            0.0
        };
        self.last_frame = now;
        self.next_frame = now;
        self.animation = animation;
        self.stopped.send_replace(None);
        Ok(())
    }

    /// Passes on the result of a call of the animation. After an error the animation is dropped,
    /// as it can't be used anymore, and the lights turn off.
    fn checked<T>(
        &mut self,
        result: Result<T, AnimationPluginError>,
    ) -> Result<T, AnimationPluginError> {
        if let Err(error) = &result
            && let Some(animation) = self.animation.take()
        {
            let id = animation.id().to_owned();
            warn!("Stopping animation {id}: {error}");
            debug!("{error:?}");
            self.fps = 0.0;
            self.next_frame = self.clock.now();
            self.stopped.send_replace(Some(StoppedAnimation {
                id,
                failure: error.failure().unwrap_or(PluginFailure::Crashed),
            }));
        }
        result
    }

    async fn next_animation_frame(
        &mut self,
        time_delta: f64,
    ) -> Option<Result<Frame, AnimationPluginError>> {
        let animation = self.animation.as_ref()?;
        let frame = match animation.update(time_delta).await {
            Ok(()) => animation.render().await,
            Err(e) => Err(e),
        };
        Some(self.checked(frame))
    }

    /// Applies a new frame rate and schedules the next frame right away.
    fn reschedule(&mut self, fps: f64) {
        let now = self.clock.now();
        // The animation was paused, so it shouldn't see that time passing.
        if self.fps == 0.0 {
            self.last_frame = now;
        }
        self.fps = fps;
        self.next_frame = now;
    }

    /// Continues after the lights have been released: a frame is due immediately, and the
    /// animation doesn't see the time for which it was paused.
    fn resume(&mut self) -> DateTime<Utc> {
        let now = self.clock.now();
        self.paused = false;
        self.last_frame = now;
        self.next_frame = now;
        now
    }
}

pub struct Controller {
    animation_join_handle: JoinHandle<()>,
    event_generator_join_handle: JoinHandle<()>,
    state: Arc<Mutex<ControllerState>>,
    shared: Arc<Shared>,
    commands: mpsc::UnboundedSender<LightsCommand>,
    endpoint_count: usize,
    confirmation_timeout: StdDuration,
    event_sender: mpsc::Sender<Event>,
    stopped: watch::Receiver<Option<StoppedAnimation>>,
}

enum PollFrameResult {
    Ready(Frame),
    TryLater(DateTime<Utc>),
}

/// A frame of the render task which not every endpoint has accepted.
struct Unconfirmed {
    frame: Frame,
    resend_at: Instant,
}

/// The task which sends frames to the lights. Nothing else writes to them.
struct Renderer {
    state: Arc<Mutex<ControllerState>>,
    shared: Arc<Shared>,
    commands: mpsc::UnboundedReceiver<LightsCommand>,
    lights: Lights,
    /// The last frame of the render task, as long as it has to be sent again.
    unconfirmed: Option<Unconfirmed>,
    clock: Clock,
}

impl Renderer {
    async fn run(mut self) {
        let mut next_check = self.clock.now();

        loop {
            let now = self.clock.now();
            let sleep = tokio::time::sleep(
                (next_check - now)
                    .clamp(
                        Duration::milliseconds(0),
                        Duration::milliseconds(MAX_RENDER_SLEEP_MS),
                    )
                    .to_std()
                    .unwrap(),
            );
            tokio::select! {
                // Commands only come from lights reservations.
                Some(command) = self.commands.recv() => {
                    reservation::execute(command, &mut self.lights, &self.shared, &mut self.commands)
                        .await;
                    next_check = self.clock.now();
                    continue;
                }
                () = sleep => {}
            }

            let frame = match self.poll_next_frame(now).await {
                PollFrameResult::Ready(frame) => frame,
                PollFrameResult::TryLater(when) => {
                    next_check = when;
                    continue;
                }
            };

            if self.send(frame).await == Err(LightClientError::ProcessExited) {
                warn!("Light client exited, exiting");
                return;
            }
        }
    }

    /// Sends a frame and remembers it if it has to be sent again.
    async fn send(&mut self, mut frame: Frame) -> Result<(), LightClientError> {
        self.lights.cover(&mut frame);
        let report = self.lights.client.display_frame_for_playback(&frame).await;
        self.unconfirmed = (!report.all_endpoints_accepted).then(|| Unconfirmed {
            frame,
            resend_at: Instant::now() + RESEND_INTERVAL,
        });
        report.result
    }

    /// The frame to send now, which is either a new one or one to send again.
    async fn poll_next_frame(&mut self, mut now: DateTime<Utc>) -> PollFrameResult {
        let mut state = self.state.lock().await;
        if self.shared.is_reserved() {
            return PollFrameResult::TryLater(now + Duration::milliseconds(MAX_RENDER_SLEEP_MS));
        }
        if state.paused {
            // There has been a reservation, whose frames replace the one to send again.
            self.unconfirmed = None;
            now = state.resume();
        }
        let in_one_second = state.next_frame.min(now + Duration::seconds(1));
        if now < state.next_frame {
            // Not if a new frame is due by now: `now` may be old after waiting for the state.
            if state.clock.now() < state.next_frame
                && let Some(due) = self
                    .unconfirmed
                    .take_if(|unconfirmed| unconfirmed.resend_at <= Instant::now())
            {
                return PollFrameResult::Ready(due.frame);
            }
            return PollFrameResult::TryLater(in_one_second);
        }
        state.next_frame = now + frame_interval(state.fps);

        let delta = now - state.last_frame;
        state.last_frame = now;
        let delta = delta.num_milliseconds() as f64 / 1000.0;
        match state.next_animation_frame(delta).await {
            Some(Ok(frame)) => PollFrameResult::Ready(frame),
            // The lights turn off right away.
            Some(Err(_)) => PollFrameResult::TryLater(state.next_frame),
            None => PollFrameResult::Ready(Frame::new_black(self.shared.point_count())),
        }
    }
}

impl Controller {
    fn start(
        lights: CombinedLightClient,
        points_count: usize,
        generators: impl FnOnce(mpsc::Sender<Event>) -> EventGenerators,
        clock: Clock,
    ) -> Self {
        let now = clock.now();
        let (event_sender, event_receiver) = mpsc::channel(16);
        let (commands, command_receiver) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(event_receiver, points_count));
        let endpoint_count = lights.endpoint_count();
        let (stopped, stopped_receiver) = watch::channel(None);

        let state = Arc::new(Mutex::new(ControllerState {
            clock,
            paused: false,
            last_frame: now,
            next_frame: now,
            fps: 0.0,
            animation: None,
            event_generators: generators(event_sender.clone()),
            stopped,
        }));

        let renderer = Renderer {
            state: state.clone(),
            shared: shared.clone(),
            commands: command_receiver,
            lights: Lights::new(lights),
            unconfirmed: None,
            clock,
        };
        let animation_join_handle = tokio::spawn(renderer.run());
        let event_generator_join_handle =
            tokio::spawn(Self::event_loop(state.clone(), shared.clone()));

        Self {
            state,
            shared,
            commands,
            endpoint_count,
            confirmation_timeout: DEFAULT_CONFIRMATION_TIMEOUT,
            animation_join_handle,
            event_generator_join_handle,
            event_sender,
            stopped: stopped_receiver,
        }
    }

    /// Creates a controller which sends frames to the given lights and runs no event generators,
    /// so it needs no audio or MIDI devices. Meant for tests.
    ///
    /// As with [`Self::from_config`], `lights` should contain at least an endpoint or an observer:
    /// otherwise the render task stops when it sends its first frame.
    ///
    /// Must be called from within a tokio runtime.
    pub fn without_event_generators(lights: CombinedLightClient, points_count: usize) -> Self {
        Self::with_event_generators(lights, points_count, HashMap::new())
    }

    /// As [`Self::without_event_generators`], with the given event generators.
    pub fn with_event_generators(
        lights: CombinedLightClient,
        points_count: usize,
        generators: EventGenerators,
    ) -> Self {
        Self::start(lights, points_count, |_| generators, Clock::System)
    }

    pub async fn current_animation_id(&self) -> Option<String> {
        self.state
            .lock()
            .await
            .animation
            .as_ref()
            .map(|animation| animation.id().to_owned())
    }

    /// Follows whether the lights are off because the animation has been stopped, as it did
    /// something wrong. Changes made before this call count as unseen.
    ///
    /// Only the methods of the controller reset it to `None`, by starting an animation or turning
    /// it off.
    pub fn stopped_animation(&self) -> watch::Receiver<Option<StoppedAnimation>> {
        self.stopped.clone()
    }

    #[allow(unused_variables, unused_mut)]
    fn start_generators(event_sender: mpsc::Sender<Event>) -> EventGenerators {
        let mut generators: EventGenerators = HashMap::from_iter([
            #[cfg(feature = "audio")]
            (
                "beat".into(),
                Box::new(BeatEventGenerator::new(60.0, event_sender.clone()))
                    as Box<dyn EventGenerator>,
            ),
            #[cfg(feature = "audio")]
            (
                "fft".into(),
                Box::new(FftEventGenerator::new(30.0, event_sender.clone()))
                    as Box<dyn EventGenerator>,
            ),
        ]);
        #[cfg(feature = "midi")]
        match MidiEventGenerator::new(event_sender) {
            Ok(generator) => {
                generators.insert("midi".into(), Box::new(generator));
            }
            Err(e) => warn!("MIDI events are not available: {e}"),
        }
        generators
    }

    async fn event_loop(state: Arc<Mutex<ControllerState>>, shared: Arc<Shared>) {
        while let Some((event, token)) = shared.next_event().await {
            let mut state = state.lock().await;
            if !shared.is_still_wanted(token) {
                continue;
            }
            if let Some(animation) = &state.animation {
                let result = animation.send_event(event).await;
                let _ = state.checked(result);
            }
        }
    }

    pub fn from_config(
        config: &ControllerConfig,
        feedback: Option<mpsc::Sender<lightfx::Frame>>,
        point_count: usize,
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self::start(
            Self::build_lights(&config.lights, feedback)?,
            point_count,
            Self::start_generators,
            Clock::System,
        ))
    }

    /// The configured light controllers as endpoints, and the visualizer as an observer.
    fn build_lights(
        configs: &[LightsConfig],
        feedback: Option<mpsc::Sender<Frame>>,
    ) -> Result<CombinedLightClient, Box<dyn Error>> {
        let mut builder = CombinedLightClient::builder().with_config(configs)?;
        if let Some(sender) = feedback {
            builder = builder.with_observer(client::feedback::FeedbackLightClient::new(sender));
        }
        Ok(builder.build_combined())
    }

    /// Takes the lights away from the animation until the returned reservation is released or
    /// dropped. Only one reservation can exist.
    ///
    /// The reservation doesn't borrow the controller. Meanwhile the animation is paused, events
    /// are dropped, and changing the animation or its parameters fails with
    /// [`ControllerError::LightsReserved`].
    pub async fn reserve_lights(&self) -> Result<LightsReservation, ControllerError> {
        let mut state = self.state.lock().await;
        if self.commands.is_closed() {
            return Err(ControllerError::RenderTaskStopped);
        }
        let reservation = LightsReservation::acquire(
            &self.shared,
            &self.commands,
            self.endpoint_count,
            self.confirmation_timeout,
        )
        .ok_or(ControllerError::LightsReserved)?;
        state.paused = true;
        info!("Lights reserved");
        Ok(reservation)
    }

    /// Whether a lights reservation exists.
    pub fn lights_reserved(&self) -> bool {
        self.shared.is_reserved()
    }

    /// Number of physical light endpoints. The visualizer is not one.
    pub fn endpoint_count(&self) -> usize {
        self.endpoint_count
    }

    /// Changes how long reservations created from now on try to show a frame.
    pub fn set_confirmation_timeout(&mut self, timeout: StdDuration) {
        self.confirmation_timeout = timeout;
    }

    pub fn point_count(&self) -> usize {
        self.shared.point_count()
    }

    /// Changes the number of lights in frames which the controller creates itself. The running
    /// animation keeps the points it was created with.
    ///
    /// Frames never get shorter than the longest one sent before, so that no light beyond the
    /// new count keeps its color.
    pub async fn set_point_count(&self, point_count: usize) {
        let mut state = self.state.lock().await;
        self.shared.set_point_count(point_count);
        if state.animation.is_none() {
            state.next_frame = state.clock.now();
        }
    }

    /// Locks the state in order to change the animation, which isn't possible while the lights
    /// are reserved. They can't get reserved until the returned guard is dropped.
    async fn lock_for_change(&self) -> Result<MutexGuard<'_, ControllerState>, ControllerError> {
        let state = self.state.lock().await;
        if self.shared.is_reserved() {
            return Err(ControllerError::LightsReserved);
        }
        Ok(state)
    }

    pub async fn restart_event_generators(&self) {
        info!("Restarting event generators");
        self.state
            .lock()
            .await
            .event_generators
            .iter_mut()
            .for_each(|(_, evg)| evg.restart());
    }

    pub async fn get_event_generator_parameters(&self) -> Vec<Configuration> {
        self.state
            .lock()
            .await
            .event_generators
            .iter()
            .map(|(id, evg)| Configuration {
                id: id.clone(),
                name: evg.get_name().to_owned(),
                schema: ConfigurationSchema {
                    parameters: evg.get_schema(),
                    custom_triggers: vec![],
                },
                values: evg.get_parameters(),
            })
            .collect()
    }

    pub async fn set_event_generator_parameters(
        &self,
        values: &HashMap<String, HashMap<String, ParameterValue>>,
    ) -> Result<(), ControllerError> {
        let mut state = self.state.lock().await;

        for (id, parameters) in values {
            let Some(evg) = state.event_generators.get_mut(id) else {
                warn!("No such event generator: {}", id);
                continue;
            };

            evg.set_parameters(parameters)
                .map_err(|e| ControllerError::InternalError {
                    reason: e.to_string(),
                })?;
        }

        Ok(())
    }

    pub async fn send_event(&self, event: Event) -> Result<(), ControllerError> {
        self.event_sender
            .send(event)
            .await
            .map_err(|e| ControllerError::InternalError {
                reason: e.to_string(),
            })
    }

    pub async fn switch_animation(
        &self,
        animation: AnimationPlugin,
    ) -> Result<Configuration, ControllerError> {
        self.switch_to(Box::new(animation)).await
    }

    async fn switch_to(
        &self,
        animation: Box<dyn LoadedAnimation>,
    ) -> Result<Configuration, ControllerError> {
        let configuration = animation.configuration().await?;
        let mut state = self.lock_for_change().await?;
        state.set_animation(Some(animation)).await?;
        Ok(configuration)
    }

    pub async fn turn_off(&self) -> Result<(), ControllerError> {
        let mut state = self.lock_for_change().await?;
        info!("Turning off the animation");
        state.set_animation(None).await
    }

    pub async fn get_parameters(&self) -> Result<Configuration, ControllerError> {
        let mut state = self.state.lock().await;
        let Some(animation) = &state.animation else {
            return Err(ControllerError::NoAnimationSelected);
        };
        let configuration = animation.configuration().await;
        Ok(state.checked(configuration)?)
    }

    pub async fn get_parameter_values(
        &self,
    ) -> Result<HashMap<String, ParameterValue>, ControllerError> {
        let mut state = self.state.lock().await;
        let Some(animation) = &state.animation else {
            return Err(ControllerError::NoAnimationSelected);
        };
        let values = animation.get_parameters().await;
        Ok(state.checked(values)?)
    }

    pub async fn set_parameters(
        &mut self,
        parameters: &HashMap<String, ParameterValue>,
    ) -> Result<Configuration, ControllerError> {
        async fn change(
            animation: &mut dyn LoadedAnimation,
            parameters: &HashMap<String, ParameterValue>,
        ) -> Result<(Configuration, f64), AnimationPluginError> {
            animation.set_parameters(parameters).await?;
            Ok((animation.configuration().await?, animation.get_fps().await?))
        }

        let mut state = self.lock_for_change().await?;
        let Some(animation) = &mut state.animation else {
            return Err(ControllerError::NoAnimationSelected);
        };
        let changed = change(animation.as_mut(), parameters).await;
        let (configuration, fps) = state.checked(changed)?;
        state.reschedule(fps);
        Ok(configuration)
    }

    pub async fn join(self) -> Result<(), ControllerError> {
        self.animation_join_handle
            .await
            .map_err(|e| ControllerError::InternalError {
                reason: e.to_string(),
            })?;

        self.event_generator_join_handle
            .await
            .map_err(|e| ControllerError::InternalError {
                reason: e.to_string(),
            })?;

        Ok(())
    }
}

#[cfg(test)]
mod tests;
