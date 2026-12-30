//! Controller tests with fake lights and animations. Time is tokio's and paused, so sleeping
//! only means "let everything else happen for this long".

use std::sync::{
    Mutex as StdMutex,
    atomic::{AtomicUsize, Ordering},
};

use animation_api::schema::ConfigurationSchema;
use lightfx::Color;
use rustmas_light_client::LightClient;
use rustmas_light_client::backoff_decorator::{BackoffConfig, BackoffDecorator};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};

use super::*;
use crate::{DEFAULT_CONFIRMATION_TIMEOUT, ShowError};

const RED: Color = Color { r: 255, g: 0, b: 0 };
const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
};
const BLUE: Color = Color { r: 0, g: 0, b: 255 };
const BLACK: Color = Color { r: 0, g: 0, b: 0 };
const POINTS: usize = 3;
const MS: StdDuration = StdDuration::from_millis(1);
const SECOND: StdDuration = StdDuration::from_secs(1);
/// Long compared to every interval involved.
const LONG: StdDuration = StdDuration::from_secs(600);

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Accept,
    Fail(&'static str),
    /// The send doesn't finish until the mode changes.
    Stall,
    Exit,
}

#[derive(Debug, Clone)]
struct Sent {
    pixels: Vec<Color>,
    started: Instant,
    accepted: bool,
}

impl Sent {
    fn color(&self) -> Color {
        self.pixels[0]
    }
}

struct LightInner {
    mode: watch::Sender<Mode>,
    failures_left: AtomicUsize,
    started: StdMutex<Vec<Vec<Color>>>,
    /// Sends in the order in which they finished.
    finished: StdMutex<Vec<Sent>>,
}

#[derive(Clone)]
struct Light(Arc<LightInner>);

impl Light {
    fn new() -> Self {
        Self(Arc::new(LightInner {
            mode: watch::Sender::new(Mode::Accept),
            failures_left: AtomicUsize::new(0),
            started: StdMutex::default(),
            finished: StdMutex::default(),
        }))
    }

    fn set(&self, mode: Mode) {
        self.0.mode.send_replace(mode);
    }

    fn fail_next(&self, count: usize) {
        self.0.failures_left.store(count, Ordering::SeqCst);
    }

    fn started(&self) -> Vec<Vec<Color>> {
        self.0.started.lock().unwrap().clone()
    }

    fn finished(&self) -> Vec<Sent> {
        self.0.finished.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.0.finished.lock().unwrap().len()
    }

    fn since(&self, mark: usize) -> Vec<Sent> {
        self.finished().split_off(mark)
    }
}

#[async_trait]
impl LightClient for Light {
    async fn display_frame(&self, frame: &Frame) -> Result<(), LightClientError> {
        let started = Instant::now();
        let pixels: Vec<_> = frame.pixels_iter().copied().collect();
        self.0.started.lock().unwrap().push(pixels.clone());

        let mut mode = self.0.mode.subscribe();
        let mode = mode.wait_for(|m| *m != Mode::Stall).await.unwrap().clone();
        // Tests run on a single thread, so nothing happens between the load and the decrement.
        let fail_this_one = self.0.failures_left.load(Ordering::SeqCst) > 0;
        if fail_this_one {
            self.0.failures_left.fetch_sub(1, Ordering::SeqCst);
        }
        let result = match mode {
            _ if fail_this_one => Err(LightClientError::ConnectionLost {
                reason: "temporary failure".into(),
            }),
            Mode::Accept => Ok(()),
            Mode::Fail(reason) => Err(LightClientError::ConnectionLost {
                reason: reason.into(),
            }),
            Mode::Exit => Err(LightClientError::ProcessExited),
            Mode::Stall => unreachable!(),
        };

        self.0.finished.lock().unwrap().push(Sent {
            pixels,
            started,
            accepted: result.is_ok(),
        });
        result
    }
}

#[derive(Default)]
struct AnimationLog {
    updates: StdMutex<Vec<f64>>,
    renders: AtomicUsize,
    events: StdMutex<Vec<f64>>,
    /// The function which fails.
    broken: StdMutex<Option<&'static str>>,
}

impl AnimationLog {
    fn updates(&self) -> Vec<f64> {
        self.updates.lock().unwrap().clone()
    }

    fn renders(&self) -> usize {
        self.renders.load(Ordering::SeqCst)
    }

    fn break_function(&self, function: &'static str) {
        *self.broken.lock().unwrap() = Some(function);
    }

    fn check(&self, function: &str) -> Result<(), AnimationPluginError> {
        if *self.broken.lock().unwrap() == Some(function) {
            return Err(AnimationPluginError::InvalidFrameRate(f64::NAN));
        }
        Ok(())
    }

    /// The tempos of the received beat events.
    fn events(&self) -> Vec<f64> {
        self.events.lock().unwrap().clone()
    }
}

struct FakeAnimation {
    id: &'static str,
    fps: f64,
    color: Color,
    log: Arc<AnimationLog>,
    /// `configuration` doesn't return while this is `true`.
    stall_configuration: Option<watch::Receiver<bool>>,
    /// `get_fps` doesn't return while this is `true`.
    stall_get_fps: Option<watch::Receiver<bool>>,
}

async fn wait_while_stalled(stall: &Option<watch::Receiver<bool>>) {
    if let Some(stall) = stall {
        stall.clone().wait_for(|stalled| !stalled).await.unwrap();
    }
}

impl FakeAnimation {
    fn new(id: &'static str, fps: f64) -> (Box<Self>, Arc<AnimationLog>) {
        let log = Arc::new(AnimationLog::default());
        let animation = Box::new(Self {
            id,
            fps,
            color: RED,
            log: log.clone(),
            stall_configuration: None,
            stall_get_fps: None,
        });
        (animation, log)
    }

    fn parameters(&self) -> HashMap<String, ParameterValue> {
        fps_parameter(self.fps)
    }
}

fn fps_parameter(fps: f64) -> HashMap<String, ParameterValue> {
    HashMap::from([("fps".to_owned(), ParameterValue::Number(fps))])
}

#[async_trait]
impl LoadedAnimation for FakeAnimation {
    fn id(&self) -> &str {
        self.id
    }

    async fn configuration(&self) -> Result<Configuration, AnimationPluginError> {
        wait_while_stalled(&self.stall_configuration).await;
        self.log.check("configuration")?;
        Ok(Configuration {
            id: self.id.into(),
            name: self.id.into(),
            schema: ConfigurationSchema::default(),
            values: self.parameters(),
        })
    }

    async fn update(&self, time_delta: f64) -> Result<(), AnimationPluginError> {
        self.log.updates.lock().unwrap().push(time_delta);
        self.log.check("update")?;
        Ok(())
    }

    async fn render(&self) -> Result<Frame, AnimationPluginError> {
        self.log.check("render")?;
        self.log.renders.fetch_add(1, Ordering::SeqCst);
        Ok(Frame::new(POINTS, self.color))
    }

    async fn get_fps(&self) -> Result<f64, AnimationPluginError> {
        wait_while_stalled(&self.stall_get_fps).await;
        self.log.check("get_fps")?;
        Ok(self.fps)
    }

    async fn get_parameters(
        &self,
    ) -> Result<HashMap<String, ParameterValue>, AnimationPluginError> {
        self.log.check("get_parameters")?;
        Ok(self.parameters())
    }

    async fn set_parameters(
        &mut self,
        values: &HashMap<String, ParameterValue>,
    ) -> Result<(), AnimationPluginError> {
        self.fps = values["fps"].number().unwrap();
        self.log.check("set_parameters")
    }

    async fn send_event(&self, event: Event) -> Result<(), AnimationPluginError> {
        if let Event::BeatEvent { bpm } = event {
            self.log.events.lock().unwrap().push(bpm);
        }
        self.log.check("send_event")
    }
}

fn beat(bpm: f64) -> Event {
    Event::BeatEvent { bpm }
}

fn test_clock() -> Clock {
    Clock::Tokio {
        epoch: Utc::now(),
        start: Instant::now(),
    }
}

fn controller_with(lights: CombinedLightClient) -> Controller {
    Controller::start(lights, POINTS, |_| HashMap::new(), test_clock())
}

/// A controller with the given physical lights and one observer, like the visualizer.
async fn controller(endpoints: &[&Light]) -> (Controller, Light) {
    let observer = Light::new();
    let mut builder = CombinedLightClient::builder().with_observer(observer.clone());
    for light in endpoints {
        builder = builder.with((*light).clone());
    }
    let controller = controller_with(builder.build_combined());
    // Lets the initial black frame go out.
    sleep(SECOND).await;
    (controller, observer)
}

async fn play(controller: &Controller, fps: f64) -> Arc<AnimationLog> {
    let (animation, log) = FakeAnimation::new("first", fps);
    controller.switch_to(animation).await.unwrap();
    sleep(SECOND).await;
    log
}

fn white() -> Frame {
    Frame::new(POINTS, WHITE)
}

fn not_confirmed(result: Result<(), ShowError>) -> String {
    match result {
        Err(ShowError::NotConfirmed { reason }) => reason,
        other => panic!("expected NotConfirmed, got {other:?}"),
    }
}

#[test]
fn rescheduling_applies_frame_rate_immediately() {
    let last_frame = Utc::now() - Duration::seconds(10);
    let mut state = state(30.0, last_frame);

    state.reschedule(15.0);

    assert_eq!(state.fps, 15.0);
    assert!(state.next_frame <= Utc::now());
    assert_eq!(state.last_frame, last_frame);
}

#[test]
fn time_spent_paused_is_skipped() {
    let last_frame = Utc::now() - Duration::seconds(10);
    let mut state = state(0.0, last_frame);

    state.reschedule(30.0);

    assert!(state.last_frame > last_frame);
}

fn state(fps: f64, last_frame: DateTime<Utc>) -> ControllerState {
    ControllerState {
        animation: None,
        clock: Clock::System,
        paused: false,
        last_frame,
        next_frame: last_frame + Duration::days(1),
        fps,
        event_generators: HashMap::new(),
        stopped: watch::Sender::new(None),
    }
}

#[tokio::test(start_paused = true)]
async fn animation_plays_without_a_reservation() {
    let light = Light::new();
    let (controller, observer) = controller(&[&light]).await;
    let mark = light.count();

    let log = play(&controller, 10.0).await;

    let sent = light.since(mark);
    assert!((9..=11).contains(&sent.len()), "{}", sent.len());
    assert!(sent.iter().all(|s| s.color() == RED));
    assert_eq!(log.renders(), sent.len());
    // The render loop may notice the switch a little late.
    assert!(log.updates()[0] <= 0.033);
    assert!(log.updates()[1..].iter().all(|d| (d - 0.1).abs() < 0.01));
    assert_eq!(observer.count(), light.count());
}

#[tokio::test(start_paused = true)]
async fn a_failing_light_does_not_stop_playback() {
    let light = Light::new();
    light.set(Mode::Fail("unplugged"));
    let (controller, observer) = controller(&[&light]).await;
    let mark = observer.count();

    play(&controller, 10.0).await;

    assert!(observer.count() - mark >= 9);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_rendered_or_sent_while_reserved() {
    let light = Light::new();
    let (controller, observer) = controller(&[&light]).await;
    let log = play(&controller, 30.0).await;

    let reservation = controller.reserve_lights().await.unwrap();
    assert!(controller.lights_reserved());
    let before = (log.updates().len(), log.renders());
    let sent_before = (light.started().len(), observer.started().len());

    sleep(LONG).await;

    assert_eq!((log.updates().len(), log.renders()), before);
    assert_eq!(
        (light.started().len(), observer.started().len()),
        sent_before
    );

    // Only the shown frame goes out, and it stays.
    reservation.show(white()).await.unwrap();
    sleep(LONG).await;
    assert_eq!((log.updates().len(), log.renders()), before);
    assert_eq!(light.started().len(), sent_before.0 + 1);
    assert_eq!(light.finished().last().unwrap().color(), WHITE);
}

#[tokio::test(start_paused = true)]
async fn animation_resumes_without_seeing_the_paused_time() {
    for drop_it in [false, true] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        let log = play(&controller, 10.0).await;
        let reservation = controller.reserve_lights().await.unwrap();
        reservation.show(white()).await.unwrap();
        sleep(LONG).await;
        let (mark, updates) = (light.count(), log.updates().len());

        let released = Instant::now();
        if drop_it {
            drop(reservation);
        } else {
            reservation.release().await;
        }
        assert!(!controller.lights_reserved());
        sleep(SECOND).await;

        let sent = light.since(mark);
        assert_eq!(sent[0].color(), RED);
        assert!(sent[0].started - released <= 2 * MS);
        let deltas = log.updates().split_off(updates);
        assert_eq!(deltas[0], 0.0, "{deltas:?}");
        assert!(deltas[1..].iter().all(|d| (d - 0.1).abs() < 0.01));
        assert!((9..=11).contains(&deltas.len()), "{deltas:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn animation_which_renders_only_on_changes_resends_its_frame() {
    // Releasing before the render task has noticed the reservation must work too.
    for wait in [LONG, StdDuration::ZERO] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        let log = play(&controller, 0.0).await;
        assert_eq!(log.renders(), 1);
        let reservation = controller.reserve_lights().await.unwrap();
        if !wait.is_zero() {
            reservation.show(white()).await.unwrap();
            sleep(wait).await;
        }
        let mark = light.count();

        let released = Instant::now();
        drop(reservation);
        sleep(LONG).await;

        let sent = light.since(mark);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].color(), RED);
        assert!(sent[0].started - released <= 40 * MS);
        let deltas = log.updates();
        assert_eq!(deltas.len(), 2);
        assert_eq!(deltas[1], 0.0, "{deltas:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn black_frame_is_sent_after_release_without_an_animation() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(white()).await.unwrap();
    sleep(LONG).await;
    let mark = light.count();

    let released = Instant::now();
    reservation.release().await;
    sleep(LONG).await;

    let sent = light.since(mark);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].pixels, [BLACK; POINTS]);
    assert!(sent[0].started - released <= 2 * MS);
}

#[tokio::test(start_paused = true)]
async fn changing_parameters_right_after_release_does_not_reveal_the_pause() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    let log = play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    sleep(LONG).await;
    let updates = log.updates().len();

    drop(reservation);
    controller
        .set_parameters(&fps_parameter(20.0))
        .await
        .unwrap();
    sleep(SECOND).await;

    let deltas = log.updates().split_off(updates);
    assert!(deltas.iter().all(|d| *d < 0.06), "{deltas:?}");
}

#[tokio::test(start_paused = true)]
async fn events_are_dropped_while_reserved() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let log = play(&controller, 0.0).await;
    controller.send_event(beat(1.0)).await.unwrap();
    sleep(SECOND).await;

    let reservation = controller.reserve_lights().await.unwrap();
    // From the API, and directly into the channel like an event generator.
    controller.send_event(beat(2.0)).await.unwrap();
    controller.event_sender.send(beat(3.0)).await.unwrap();
    sleep(SECOND).await;
    // More than the channel holds, so none may stay in it.
    for _ in 0..40 {
        controller.send_event(beat(4.0)).await.unwrap();
    }
    // Released before the event loop could look at this one.
    controller.event_sender.send(beat(5.0)).await.unwrap();
    drop(reservation);
    controller.send_event(beat(6.0)).await.unwrap();
    sleep(SECOND).await;

    assert_eq!(log.events(), [1.0, 6.0]);
}

#[tokio::test(start_paused = true)]
async fn events_not_yet_delivered_when_reserving_are_dropped() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let log = play(&controller, 0.0).await;

    controller.send_event(beat(1.0)).await.unwrap();
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.release().await;
    sleep(SECOND).await;

    assert_eq!(log.events(), [] as [f64; 0]);
}

#[tokio::test(start_paused = true)]
async fn changes_are_rejected_while_reserved() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    let log = play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    let schedule = {
        let state = controller.state.lock().await;
        (state.fps, state.last_frame, state.next_frame)
    };
    let (other, other_log) = FakeAnimation::new("other", 30.0);

    assert!(matches!(
        controller.switch_to(other).await,
        Err(ControllerError::LightsReserved)
    ));
    assert!(matches!(
        controller.turn_off().await,
        Err(ControllerError::LightsReserved)
    ));
    assert!(matches!(
        controller.set_parameters(&fps_parameter(50.0)).await,
        Err(ControllerError::LightsReserved)
    ));

    assert_eq!(
        controller.current_animation_id().await.as_deref(),
        Some("first")
    );
    assert_eq!(
        controller.get_parameter_values().await.unwrap(),
        fps_parameter(10.0)
    );
    assert_eq!(controller.get_parameters().await.unwrap().id, "first");
    {
        let state = controller.state.lock().await;
        assert_eq!((state.fps, state.last_frame, state.next_frame), schedule);
    }
    controller.restart_event_generators().await;
    controller
        .set_event_generator_parameters(&HashMap::new())
        .await
        .unwrap();

    drop(reservation);
    sleep(SECOND).await;
    assert!(log.renders() > 10);
    assert_eq!(other_log.renders(), 0);
}

#[tokio::test(start_paused = true)]
async fn parameters_are_rejected_as_reserved_without_an_animation_too() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    let _reservation = controller.reserve_lights().await.unwrap();

    assert!(matches!(
        controller.set_parameters(&fps_parameter(1.0)).await,
        Err(ControllerError::LightsReserved)
    ));
}

#[tokio::test(start_paused = true)]
async fn a_change_which_was_under_way_when_reserving_is_rejected() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    play(&controller, 10.0).await;
    let controller = Arc::new(controller);
    let (stall, stalled) = watch::channel(true);
    let (mut other, other_log) = FakeAnimation::new("other", 30.0);
    other.stall_configuration = Some(stalled);

    let switch = tokio::spawn({
        let controller = controller.clone();
        async move { controller.switch_to(other).await }
    });
    sleep(SECOND).await;
    let _reservation = controller.reserve_lights().await.unwrap();
    stall.send(false).unwrap();

    assert!(matches!(
        switch.await.unwrap(),
        Err(ControllerError::LightsReserved)
    ));
    assert_eq!(
        controller.current_animation_id().await.as_deref(),
        Some("first")
    );
    assert_eq!(other_log.renders(), 0);
}

#[tokio::test(start_paused = true)]
async fn only_one_reservation_exists_and_releasing_frees_the_lights_at_once() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;

    let first = controller.reserve_lights().await.unwrap();
    assert!(matches!(
        controller.reserve_lights().await,
        Err(ControllerError::LightsReserved)
    ));
    // The failed attempt must not have released anything.
    assert!(controller.lights_reserved());
    first.show(white()).await.unwrap();

    first.release().await;
    controller
        .switch_to(FakeAnimation::new("after release", 1.0).0)
        .await
        .unwrap();

    let second = controller.reserve_lights().await.unwrap();
    drop(second);
    controller
        .switch_to(FakeAnimation::new("after drop", 1.0).0)
        .await
        .unwrap();
    controller.turn_off().await.unwrap();

    let third = controller.reserve_lights().await.unwrap();
    third.show(white()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn confirmation_without_physical_lights_is_immediate() {
    let (controller, observer) = controller(&[]).await;
    assert_eq!(controller.endpoint_count(), 0);
    let reservation = controller.reserve_lights().await.unwrap();
    assert_eq!(reservation.endpoint_count(), 0);
    let start = Instant::now();

    reservation.show(white()).await.unwrap();

    assert_eq!(start.elapsed(), StdDuration::ZERO);
    assert_eq!(observer.finished().last().unwrap().color(), WHITE);

    // A visualizer which fails doesn't matter.
    observer.set(Mode::Fail("closed"));
    reservation.show(white()).await.unwrap();
    assert_eq!(start.elapsed(), StdDuration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn confirmation_needs_every_endpoint() {
    let (first, second) = (Light::new(), Light::new());
    let (controller, observer) = controller(&[&first, &second]).await;
    assert_eq!(controller.endpoint_count(), 2);
    let reservation = controller.reserve_lights().await.unwrap();
    assert_eq!(reservation.endpoint_count(), 2);
    reservation.show(white()).await.unwrap();
    for light in [&first, &second, &observer] {
        assert_eq!(light.finished().last().unwrap().color(), WHITE);
    }

    second.set(Mode::Fail("cable"));
    let start = Instant::now();
    let reason = not_confirmed(reservation.show(white()).await);

    assert!(reason.contains("endpoint 2"), "{reason}");
    assert!(reason.contains("cable"), "{reason}");
    assert!(!reason.contains("endpoint 1"), "{reason}");
    assert!(start.elapsed() >= DEFAULT_CONFIRMATION_TIMEOUT);
    assert!(start.elapsed() < DEFAULT_CONFIRMATION_TIMEOUT + 10 * MS);
    // No more attempts after giving up.
    let attempts = second.count();
    sleep(LONG).await;
    assert_eq!(second.count(), attempts);
}

#[tokio::test(start_paused = true)]
async fn showing_is_retried_until_the_endpoint_recovers() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    assert_eq!(controller.endpoint_count(), 1);
    let reservation = controller.reserve_lights().await.unwrap();
    light.fail_next(17);
    let mark = light.count();
    let start = Instant::now();

    reservation.show(white()).await.unwrap();

    assert_eq!(light.count() - mark, 18);
    let sent = light.since(mark);
    assert!(
        sent.windows(2).all(|pair| {
            let pause = pair[1].started - pair[0].started;
            pause >= 500 * MS && pause <= 502 * MS
        }),
        "{sent:?}"
    );
    assert!(light.finished().last().unwrap().accepted);
    // Longer than the slowest reconnection backoff of the HTTP client.
    assert!(start.elapsed() > 8 * SECOND);
    assert!(start.elapsed() < DEFAULT_CONFIRMATION_TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn confirmation_timeout_can_be_changed_and_reports_the_reasons() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    controller.set_confirmation_timeout(SECOND);
    let reservation = controller.reserve_lights().await.unwrap();
    light.fail_next(1);
    light.set(Mode::Fail("still broken"));
    let start = Instant::now();

    let reason = not_confirmed(reservation.show(white()).await);

    assert!(reason.contains("temporary failure"), "{reason}");
    assert!(reason.contains("still broken"), "{reason}");
    assert!(start.elapsed() >= SECOND && start.elapsed() < SECOND + 10 * MS);

    // The reservation stays usable.
    light.set(Mode::Accept);
    reservation.show(white()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_send_which_hangs_does_not_delay_the_answer() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Stall);
    let mark = light.count();
    let start = Instant::now();

    let reason = not_confirmed(reservation.show(white()).await);

    assert!(reason.contains("did not answer"), "{reason}");
    assert!(start.elapsed() < DEFAULT_CONFIRMATION_TIMEOUT + 10 * MS);
    // The send isn't cancelled: it finishes once the lights answer.
    sleep(LONG).await;
    assert_eq!(light.count(), mark);
    light.set(Mode::Accept);
    sleep(SECOND).await;
    let sent = light.since(mark);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].color(), WHITE);
    assert!(sent[0].started - start < MS);
    reservation.show(white()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn show_gives_up_if_an_animation_frame_hangs() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Stall);
    play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    let start = Instant::now();

    let reason = not_confirmed(reservation.show(white()).await);

    assert!(reason.contains("busy"), "{reason}");
    assert!(start.elapsed() <= DEFAULT_CONFIRMATION_TIMEOUT + SECOND + 10 * MS);
    light.set(Mode::Accept);
    sleep(SECOND).await;
    // The abandoned frame isn't sent late.
    assert!(light.started().iter().all(|pixels| pixels[0] != WHITE));
}

#[tokio::test(start_paused = true)]
async fn capture_frame_follows_an_animation_frame_which_was_being_sent() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Stall);
    play(&controller, 10.0).await;
    assert_eq!(light.started().last().unwrap()[0], RED);

    let reservation = controller.reserve_lights().await.unwrap();
    let show = tokio::spawn(reservation.show(white()));
    sleep(SECOND).await;
    assert!(!show.is_finished());
    let mark = light.count();
    light.set(Mode::Accept);
    show.await.unwrap().unwrap();
    sleep(LONG).await;

    let colors: Vec<_> = light.since(mark).iter().map(Sent::color).collect();
    assert_eq!(colors, [RED, WHITE]);
}

#[tokio::test(start_paused = true)]
async fn releasing_waits_for_a_capture_frame_which_is_being_sent() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Stall);
    let show = tokio::spawn(reservation.show(white()));
    sleep(SECOND).await;
    let mark = light.count();

    let release = tokio::spawn(reservation.release());
    sleep(SECOND).await;
    assert!(!release.is_finished());
    // The animation can already be changed, but nothing overtakes the frame being sent.
    controller
        .switch_to(FakeAnimation::new("next", 10.0).0)
        .await
        .unwrap();
    sleep(SECOND).await;
    assert_eq!(light.count(), mark);

    light.set(Mode::Accept);
    release.await.unwrap();
    show.await.unwrap().unwrap();
    sleep(SECOND).await;

    let colors: Vec<_> = light.since(mark).iter().map(Sent::color).collect();
    assert_eq!(colors[0], WHITE);
    assert!(colors.len() > 5);
    assert!(colors[1..].iter().all(|c| *c == RED), "{colors:?}");
}

#[tokio::test(start_paused = true)]
async fn releasing_ends_retries_at_once() {
    for drop_it in [false, true] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        play(&controller, 10.0).await;
        let reservation = controller.reserve_lights().await.unwrap();
        light.set(Mode::Fail("unplugged"));
        let show = tokio::spawn(reservation.show(white()));
        sleep(250 * MS).await;
        assert!(!show.is_finished());
        let mark = light.started().len();
        let released = Instant::now();

        if drop_it {
            drop(reservation);
        } else {
            reservation.release().await;
        }
        controller
            .switch_to(FakeAnimation::new("next", 10.0).0)
            .await
            .unwrap();
        assert_eq!(show.await.unwrap(), Err(ShowError::Released));
        assert_eq!(released.elapsed(), StdDuration::ZERO);

        light.set(Mode::Accept);
        sleep(LONG / 10).await;
        let later = light.started().split_off(mark);
        assert!(!later.is_empty());
        assert!(later.iter().all(|pixels| pixels[0] == RED));
    }
}

#[tokio::test(start_paused = true)]
async fn frames_of_a_released_reservation_never_reach_the_lights() {
    let light = Light::new();
    let (controller, observer) = controller(&[&light]).await;
    play(&controller, 10.0).await;

    // Not polled before the release.
    let first = controller.reserve_lights().await.unwrap();
    let unsent = first.show(white());
    drop(first);
    assert_eq!(unsent.await, Err(ShowError::Released));

    // Queued, but not seen by the render task before the release.
    let second = controller.reserve_lights().await.unwrap();
    let queued = second.show(white());
    tokio::pin!(queued);
    assert!(futures_poll_once(queued.as_mut()).await.is_none());
    drop(second);

    // A new reservation is unaffected.
    let third = controller.reserve_lights().await.unwrap();
    third.show(Frame::new(POINTS, BLUE)).await.unwrap();
    assert_eq!(queued.await, Err(ShowError::Released));

    for target in [&light, &observer] {
        assert!(target.started().iter().all(|pixels| pixels[0] != WHITE));
    }
    assert_eq!(light.finished().last().unwrap().color(), BLUE);
}

#[tokio::test(start_paused = true)]
async fn a_frame_of_a_released_reservation_does_not_replace_one_being_retried() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let old = controller.reserve_lights().await.unwrap();
    let stale = old.show(white());
    drop(old);
    let current = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("unplugged"));
    let pending = tokio::spawn(current.show(Frame::new(POINTS, BLUE)));
    sleep(250 * MS).await;

    assert_eq!(stale.await, Err(ShowError::Released));
    sleep(250 * MS).await;
    assert!(!pending.is_finished());
    light.set(Mode::Accept);
    pending.await.unwrap().unwrap();
    assert!(light.started().iter().all(|pixels| pixels[0] != WHITE));
}

/// Polls a future once.
async fn futures_poll_once<F: Future + Unpin>(mut future: F) -> Option<F::Output> {
    std::future::poll_fn(|cx| {
        std::task::Poll::Ready(match std::pin::Pin::new(&mut future).poll(cx) {
            std::task::Poll::Ready(output) => Some(output),
            std::task::Poll::Pending => None,
        })
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn dropping_a_show_future_stops_its_attempts() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("unplugged"));

    assert!(timeout(250 * MS, reservation.show(white())).await.is_err());
    sleep(MS).await;
    let attempts = light.count();
    sleep(LONG).await;
    assert_eq!(light.count(), attempts);

    // Dropped while a frame is being sent.
    light.set(Mode::Stall);
    assert!(timeout(250 * MS, reservation.show(white())).await.is_err());
    light.set(Mode::Fail("unplugged"));
    sleep(SECOND).await;
    let attempts = light.count();
    sleep(LONG).await;
    assert_eq!(light.count(), attempts);

    light.set(Mode::Accept);
    reservation.show(white()).await.unwrap();
    assert!(controller.lights_reserved());
    reservation.release().await;
}

#[tokio::test(start_paused = true)]
async fn a_newer_frame_replaces_one_being_retried() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("unplugged"));
    let older = tokio::spawn(reservation.show(white()));
    sleep(250 * MS).await;
    let newer = tokio::spawn(reservation.show(Frame::new(POINTS, BLUE)));
    sleep(250 * MS).await;

    assert_eq!(older.await.unwrap(), Err(ShowError::Superseded));
    let mark = light.count();
    light.set(Mode::Accept);
    newer.await.unwrap().unwrap();
    sleep(LONG).await;
    let colors: Vec<_> = light.since(mark).iter().map(Sent::color).collect();
    assert_eq!(colors, [BLUE]);
}

#[tokio::test(start_paused = true)]
async fn a_stopped_render_task_is_an_error() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("unplugged"));
    let pending = tokio::spawn(reservation.show(white()));
    sleep(250 * MS).await;

    controller.animation_join_handle.abort();
    let start = Instant::now();

    assert_eq!(pending.await.unwrap(), Err(ShowError::RenderTaskStopped));
    assert_eq!(
        reservation.show(white()).await,
        Err(ShowError::RenderTaskStopped)
    );
    reservation.release().await;
    assert!(matches!(
        controller.reserve_lights().await,
        Err(ControllerError::RenderTaskStopped)
    ));
    assert_eq!(start.elapsed(), StdDuration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn render_task_stops_when_the_light_client_exits() {
    let light = Light::new();
    light.set(Mode::Exit);
    let controller = controller_with(
        CombinedLightClient::builder()
            .with(light.clone())
            .build_combined(),
    );
    sleep(SECOND).await;

    assert_eq!(light.count(), 1);
    assert!(controller.animation_join_handle.is_finished());
    assert!(matches!(
        controller.reserve_lights().await,
        Err(ControllerError::RenderTaskStopped)
    ));
    assert!(!controller.lights_reserved());
}

#[tokio::test(start_paused = true)]
async fn point_count_can_be_changed_and_shown_frames_are_padded() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    assert_eq!(light.finished().last().unwrap().pixels, [BLACK; POINTS]);
    let mark = light.count();

    controller.set_point_count(5).await;
    assert_eq!(controller.point_count(), 5);
    sleep(SECOND).await;

    let sent = light.since(mark);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].pixels, [BLACK; 5]);

    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(Frame::new(2, WHITE)).await.unwrap();
    assert_eq!(
        light.finished().last().unwrap().pixels,
        [WHITE, WHITE, BLACK, BLACK, BLACK]
    );
    reservation.show(Frame::new(8, WHITE)).await.unwrap();
    assert_eq!(light.finished().last().unwrap().pixels, [WHITE; 8]);

    let mark = light.count();
    controller.set_point_count(2).await;
    assert_eq!(controller.point_count(), 2);
    sleep(SECOND).await;
    assert_eq!(light.count(), mark);
    // Lights beyond the new count are still there, so frames don't get shorter.
    reservation.show(Frame::new(1, WHITE)).await.unwrap();
    let mut one_lit = [BLACK; 8];
    one_lit[0] = WHITE;
    assert_eq!(light.finished().last().unwrap().pixels, one_lit);

    drop(reservation);
    sleep(SECOND).await;
    assert_eq!(light.finished().last().unwrap().pixels, [BLACK; 8]);
}

#[tokio::test]
async fn public_test_constructor_runs_without_event_generators() {
    let light = Light::new();
    let controller = Controller::without_event_generators(
        CombinedLightClient::builder()
            .with(light.clone())
            .build_combined(),
        POINTS,
    );

    assert!(controller.get_event_generator_parameters().await.is_empty());
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(white()).await.unwrap();
    reservation.release().await;
}

#[tokio::test(start_paused = true)]
async fn showing_tries_an_endpoint_which_is_waiting_to_reconnect() {
    let light = Light::new();
    // Real time decides when the waiting ends, so it doesn't during a test.
    let waiting = BackoffDecorator::new(
        light.clone(),
        BackoffConfig {
            start_delay: Duration::hours(1),
            max_delay: Duration::hours(1),
        },
    );
    light.set(Mode::Fail("unplugged"));
    let controller = controller_with(
        CombinedLightClient::builder()
            .with(waiting)
            .with_observer(Light::new())
            .build_combined(),
    );
    sleep(5 * SECOND).await;
    // Neither playback nor resending ignores the waiting.
    assert_eq!(light.count(), 1);

    let reservation = controller.reserve_lights().await.unwrap();
    let reason = not_confirmed(reservation.show(white()).await);
    assert!(reason.contains("unplugged"), "{reason}");
    assert!(!reason.contains("Waiting"), "{reason}");
    assert_eq!(light.count(), 21);

    let show = tokio::spawn(reservation.show(white()));
    sleep(2 * SECOND).await;
    light.set(Mode::Accept);
    show.await.unwrap().unwrap();

    // The success has ended the waiting for playback too.
    drop(reservation);
    sleep(SECOND).await;
    let last = light.finished().pop().unwrap();
    assert!(last.accepted);
    assert_eq!(last.pixels, [BLACK; POINTS]);
}

#[tokio::test(start_paused = true)]
async fn later_frames_turn_off_lights_beyond_their_end() {
    let light = Light::new();
    let (controller, observer) = controller(&[&light]).await;
    play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(Frame::new(5, WHITE)).await.unwrap();
    reservation.show(white()).await.unwrap();
    assert_eq!(
        light.finished().last().unwrap().pixels,
        [WHITE, WHITE, WHITE, BLACK, BLACK]
    );
    let mark = light.count();

    reservation.release().await;
    sleep(SECOND).await;

    let sent = light.since(mark);
    assert!(sent.len() > 5);
    assert!(
        sent.iter()
            .all(|s| s.pixels == [RED, RED, RED, BLACK, BLACK]),
        "{sent:?}"
    );
    assert_eq!(
        observer.finished().last().unwrap().pixels,
        [RED, RED, RED, BLACK, BLACK]
    );

    // Longer frames are never cut, and from then on set the length.
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(Frame::new(7, WHITE)).await.unwrap();
    assert_eq!(light.finished().last().unwrap().pixels, [WHITE; 7]);
    reservation.release().await;
    controller.turn_off().await.unwrap();
    sleep(SECOND).await;
    assert_eq!(light.finished().last().unwrap().pixels, [BLACK; 7]);
}

#[tokio::test(start_paused = true)]
async fn a_long_frame_which_failed_is_covered_too() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    // Part of it may have reached some lights.
    light.set(Mode::Fail("unplugged"));
    not_confirmed(reservation.show(Frame::new(5, WHITE)).await);
    light.set(Mode::Accept);

    reservation.release().await;
    sleep(SECOND).await;

    assert_eq!(light.finished().last().unwrap().pixels, [BLACK; 5]);
}

fn assert_a_second_apart(sent: &[Sent]) {
    for pair in sent.windows(2) {
        let pause = pair[1].started - pair[0].started;
        assert!(pause >= SECOND && pause <= SECOND + 100 * MS, "{pause:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_frame_lost_across_a_release_is_resent_until_every_endpoint_accepts_it() {
    // A static animation, and none at all.
    for animated in [true, false] {
        let (good, flaky) = (Light::new(), Light::new());
        let (controller, _) = controller(&[&good, &flaky]).await;
        let log = if animated {
            Some(play(&controller, 0.0).await)
        } else {
            None
        };
        let expected = if animated { RED } else { BLACK };
        let calls = || log.as_ref().map(|log| (log.updates().len(), log.renders()));
        let reservation = controller.reserve_lights().await.unwrap();
        reservation.show(white()).await.unwrap();
        flaky.set(Mode::Fail("unplugged"));
        let (mark, good_mark) = (flaky.count(), good.count());
        let before = calls();

        reservation.release().await;
        sleep(5500 * MS).await;

        let sent = flaky.since(mark);
        assert_eq!(sent.len(), 6, "{sent:?}");
        assert!(sent.iter().all(|s| s.pixels == [expected; POINTS]));
        assert!(sent.iter().all(|s| !s.accepted));
        assert_a_second_apart(&sent);
        assert_eq!(good.count() - good_mark, 6);

        flaky.set(Mode::Accept);
        sleep(LONG).await;

        let sent = flaky.since(mark);
        assert_eq!(sent.len(), 7, "{sent:?}");
        assert!(sent[6].accepted);
        assert_eq!(sent[6].pixels, [expected; POINTS]);
        assert_a_second_apart(&sent);
        // Resending doesn't involve the animation.
        assert_eq!(
            calls(),
            before.map(|(updates, renders)| (updates + 1, renders + 1))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_static_frame_lost_to_one_failure_is_sent_once_more() {
    for turn_off in [false, true] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        if turn_off {
            play(&controller, 0.0).await;
        }
        let mark = light.count();
        light.fail_next(1);

        if turn_off {
            controller.turn_off().await.unwrap();
        } else {
            controller
                .switch_to(FakeAnimation::new("static", 0.0).0)
                .await
                .unwrap();
        }
        sleep(LONG).await;

        let sent = light.since(mark);
        let expected = if turn_off { BLACK } else { RED };
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent.iter().all(|s| s.pixels == [expected; POINTS]));
        assert_eq!([sent[0].accepted, sent[1].accepted], [false, true]);
        assert_a_second_apart(&sent);
    }
}

/// Plays an animation, or nothing, for a minute and returns how many frames the light got and
/// how often the animation rendered.
async fn minute_of_playback(
    controller: &Controller,
    light: &Light,
    fps: Option<f64>,
) -> (usize, Option<usize>) {
    let mark = light.count();
    let log = match fps {
        Some(fps) => {
            let (animation, log) = FakeAnimation::new("measured", fps);
            controller.switch_to(animation).await.unwrap();
            Some(log)
        }
        None => None,
    };
    sleep(60 * SECOND).await;
    (light.count() - mark, log.map(|log| log.renders()))
}

#[tokio::test(start_paused = true)]
async fn nothing_extra_is_sent_while_every_endpoint_accepts() {
    for (fps, frames) in [
        (None, 0..=0),
        (Some(0.0), 1..=1),
        (Some(0.2), 12..=13),
        (Some(0.9), 53..=55),
        (Some(1.0), 58..=61),
        (Some(10.0), 590..=601),
    ] {
        let light = Light::new();
        let (controller, observer) = controller(&[&light]).await;
        // A failing visualizer is not a reason to send anything again.
        observer.set(Mode::Fail("closed"));

        let (sent, renders) = minute_of_playback(&controller, &light, fps).await;

        assert!(frames.contains(&sent), "{fps:?}: {sent}");
        assert_eq!(sent, renders.unwrap_or(0), "{fps:?}");
        assert_eq!(observer.count(), light.count());
    }
}

#[tokio::test(start_paused = true)]
async fn frames_which_follow_within_a_second_are_not_resent() {
    for fps in [1.0, 10.0, 30.0] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        light.set(Mode::Fail("unplugged"));

        let (sent, renders) = minute_of_playback(&controller, &light, Some(fps)).await;

        assert_eq!(Some(sent), renders, "{fps}");
    }
}

#[tokio::test(start_paused = true)]
async fn infrequent_frames_are_resent_in_between_while_they_fail() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    let mark = light.count();
    let (animation, log) = FakeAnimation::new("slow", 0.2);

    controller.switch_to(animation).await.unwrap();
    sleep(12 * SECOND).await;

    assert_eq!(log.renders(), 3);
    let sent = light.count() - mark;
    assert!((11..=12).contains(&sent), "{sent}");
    let updates = log.updates();
    assert!(updates[1..].iter().all(|d| (d - 5.0).abs() < 0.05));

    // Once accepted, only new frames are sent.
    light.set(Mode::Accept);
    sleep(1500 * MS).await;
    let (mark, renders) = (light.count(), log.renders());
    sleep(60 * SECOND).await;
    assert_eq!(light.count() - mark, log.renders() - renders);
}

#[tokio::test(start_paused = true)]
async fn a_new_frame_replaces_the_one_being_resent() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    play(&controller, 0.0).await;
    sleep(3 * SECOND).await;
    let (mut blue, _) = FakeAnimation::new("blue", 0.0);
    blue.color = BLUE;
    let mark = light.count();

    controller.switch_to(blue).await.unwrap();
    sleep(3500 * MS).await;

    let sent = light.since(mark);
    assert_eq!(sent.len(), 4, "{sent:?}");
    assert!(sent.iter().all(|s| s.color() == BLUE));

    let mark = light.count();
    controller.turn_off().await.unwrap();
    sleep(3500 * MS).await;
    let sent = light.since(mark);
    assert_eq!(sent.len(), 4, "{sent:?}");
    assert!(sent.iter().all(|s| s.color() == BLACK));
}

#[tokio::test(start_paused = true)]
async fn resending_stops_when_the_lights_get_reserved() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    let mark = light.count();
    play(&controller, 0.0).await;
    sleep(3 * SECOND).await;
    assert!(light.count() - mark >= 4);

    let reservation = controller.reserve_lights().await.unwrap();
    let mark = light.count();
    sleep(LONG).await;
    assert_eq!(light.count(), mark);

    light.set(Mode::Accept);
    let start = Instant::now();
    reservation.show(white()).await.unwrap();
    assert_eq!(start.elapsed(), StdDuration::ZERO);
    sleep(LONG).await;
    let colors: Vec<_> = light.since(mark).iter().map(Sent::color).collect();
    assert_eq!(colors, [WHITE]);
}

#[tokio::test(start_paused = true)]
async fn a_reservation_which_ended_unnoticed_stops_resending_too() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    let log = play(&controller, 0.0).await;
    // So that no new frame of the animation takes the place of the old one afterwards.
    log.break_function("render");

    drop(controller.reserve_lights().await.unwrap());
    let mark = light.count();
    sleep(LONG).await;

    let sent = light.since(mark);
    assert!(!sent.is_empty() && sent.iter().all(|s| s.color() == BLACK));
}

#[tokio::test(start_paused = true)]
async fn a_change_waiting_behind_a_reservation_is_rejected() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    play(&controller, 10.0).await;
    let controller = Arc::new(controller);
    // Whoever asks for the state while it is locked gets it in the same order.
    let state = controller.state.clone().lock_owned().await;
    let reserve = tokio::spawn({
        let controller = controller.clone();
        async move { controller.reserve_lights().await }
    });
    sleep(SECOND).await;
    let (other, other_log) = FakeAnimation::new("other", 30.0);
    let switch = tokio::spawn({
        let controller = controller.clone();
        async move { controller.switch_to(other).await }
    });
    sleep(SECOND).await;

    drop(state);
    let _reservation = reserve.await.unwrap().unwrap();

    assert!(matches!(
        switch.await.unwrap(),
        Err(ControllerError::LightsReserved)
    ));
    assert_eq!(
        controller.current_animation_id().await.as_deref(),
        Some("first")
    );
    assert_eq!(other_log.renders(), 0);
}

#[tokio::test(start_paused = true)]
async fn reserving_waits_for_a_change_which_holds_the_state() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    play(&controller, 10.0).await;
    let controller = Arc::new(controller);
    let (stall, stalled) = watch::channel(true);
    let (mut other, other_log) = FakeAnimation::new("other", 30.0);
    // Asked for with the state locked.
    other.stall_get_fps = Some(stalled);
    let switch = tokio::spawn({
        let controller = controller.clone();
        async move { controller.switch_to(other).await }
    });
    let reserve = tokio::spawn({
        let controller = controller.clone();
        async move { controller.reserve_lights().await }
    });
    // The render task asks for the state after the reservation does.
    sleep(SECOND).await;
    assert!(!controller.lights_reserved());
    assert!(!reserve.is_finished());
    let mark = light.count();

    stall.send(false).unwrap();
    switch.await.unwrap().unwrap();
    let _reservation = reserve.await.unwrap().unwrap();
    sleep(LONG).await;

    // The render task got the state when the lights were reserved already.
    assert_eq!(other_log.renders(), 0);
    assert_eq!(light.count(), mark);
}

#[tokio::test(start_paused = true)]
async fn an_event_overtaken_by_a_whole_reservation_is_dropped() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let log = play(&controller, 0.0).await;
    let controller = Arc::new(controller);
    let state = controller.state.clone().lock_owned().await;
    let reserve_and_release = tokio::spawn({
        let controller = controller.clone();
        async move { drop(controller.reserve_lights().await.unwrap()) }
    });
    sleep(SECOND).await;
    // Received while the lights are free, but delivered only after the reservation.
    controller.send_event(beat(1.0)).await.unwrap();
    sleep(SECOND).await;

    drop(state);
    reserve_and_release.await.unwrap();
    sleep(SECOND).await;
    assert_eq!(log.events(), [] as [f64; 0]);

    controller.send_event(beat(2.0)).await.unwrap();
    sleep(SECOND).await;
    assert_eq!(log.events(), [2.0]);
}

#[tokio::test]
async fn the_visualizer_is_not_counted_as_a_light() {
    let http: LightsConfig =
        serde_json::from_value(serde_json::json!({"remote": "http://127.0.0.1:9/"})).unwrap();
    for (configs, endpoints) in [(vec![], 0), (vec![http], 1)] {
        let (sender, _frames) = mpsc::channel(1);

        let lights = Controller::build_lights(&configs, Some(sender)).unwrap();

        assert_eq!(lights.endpoint_count(), endpoints);
    }

    let (sender, mut frames) = mpsc::channel(1);
    let lights = Controller::build_lights(&[], Some(sender)).unwrap();
    lights.display_frame_on_all(&white()).await.unwrap();
    assert!(frames.try_recv().is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_newer_frame_which_was_given_up_does_not_replace_one_being_retried() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("unplugged"));
    let older = tokio::spawn(reservation.show(white()));
    sleep(250 * MS).await;

    // Reaches the render task only after it has been dropped.
    let mut newer = Box::pin(reservation.show(Frame::new(POINTS, BLUE)));
    assert!(futures_poll_once(newer.as_mut()).await.is_none());
    drop(newer);
    sleep(SECOND).await;
    assert!(!older.is_finished());

    light.set(Mode::Accept);
    older.await.unwrap().unwrap();
    assert!(light.started().iter().all(|pixels| pixels[0] != BLUE));
}

#[tokio::test(start_paused = true)]
async fn the_reasons_of_a_replaced_frame_are_forgotten() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let reservation = controller.reserve_lights().await.unwrap();
    light.set(Mode::Fail("old trouble"));
    let older = tokio::spawn(reservation.show(white()));
    sleep(250 * MS).await;
    light.set(Mode::Fail("new trouble"));

    let reason = not_confirmed(reservation.show(Frame::new(POINTS, BLUE)).await);

    assert_eq!(older.await.unwrap(), Err(ShowError::Superseded));
    assert!(reason.contains("new trouble"), "{reason}");
    assert!(!reason.contains("old trouble"), "{reason}");
}

#[tokio::test(start_paused = true)]
async fn a_frame_is_resent_if_the_animation_stops_producing_newer_ones() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    play(&controller, 30.0).await;
    controller
        .set_parameters(&fps_parameter(0.0))
        .await
        .unwrap();
    let mark = light.count();

    sleep(5500 * MS).await;

    let sent = light.since(mark);
    assert!((4..=6).contains(&sent.len()), "{}", sent.len());
    assert_a_second_apart(&sent);
}

#[tokio::test(start_paused = true)]
async fn a_frame_which_became_due_while_waiting_for_the_state_is_not_preceded_by_the_old_one() {
    let light = Light::new();
    let (mut controller, _) = controller(&[&light]).await;
    light.set(Mode::Fail("unplugged"));
    let (stall, stalled) = watch::channel(false);
    let (mut animation, log) = FakeAnimation::new("static", 0.0);
    animation.stall_get_fps = Some(stalled);
    controller.switch_to(animation).await.unwrap();
    sleep(500 * MS).await;
    let mark = light.count();

    // Changing the parameters holds the state beyond the time to resend, then makes a frame due.
    stall.send(true).unwrap();
    let parameters = fps_parameter(0.0);
    let (changed, ()) = tokio::join!(controller.set_parameters(&parameters), async {
        sleep(3 * SECOND).await;
        stall.send(false).unwrap();
    });
    changed.unwrap();
    sleep(500 * MS).await;

    assert_eq!(log.renders(), 2);
    assert_eq!(light.count() - mark, 1);
}

fn stopped(id: &str) -> Option<StoppedAnimation> {
    Some(StoppedAnimation {
        id: id.into(),
        failure: PluginFailure::InvalidData,
    })
}

#[tokio::test(start_paused = true)]
async fn an_animation_is_stopped_at_its_first_failure() {
    for function in ["update", "render", "send_event"] {
        let light = Light::new();
        let (controller, _) = controller(&[&light]).await;
        let mut follower = controller.stopped_animation();
        let log = play(&controller, 10.0).await;
        assert_eq!(*follower.borrow_and_update(), None);
        assert_eq!(light.finished().last().unwrap().color(), RED);

        log.break_function(function);
        controller.send_event(beat(60.0)).await.unwrap();
        sleep(SECOND).await;

        assert!(follower.has_changed().unwrap(), "{function}");
        assert_eq!(*follower.borrow_and_update(), stopped("first"));
        assert_eq!(controller.current_animation_id().await, None);
        assert_eq!(light.finished().last().unwrap().color(), BLACK);
        let (updates, renders) = (log.updates().len(), log.renders());
        sleep(LONG).await;
        assert_eq!((log.updates().len(), log.renders()), (updates, renders));

        // Another one plays as if nothing had happened.
        play(&controller, 10.0).await;
        assert_eq!(*follower.borrow_and_update(), None);
        assert_eq!(light.finished().last().unwrap().color(), RED);
    }
}

#[tokio::test(start_paused = true)]
async fn an_animation_is_stopped_if_its_parameters_fail() {
    for function in ["set_parameters", "configuration", "get_fps"] {
        let light = Light::new();
        let (mut controller, _) = controller(&[&light]).await;
        let log = play(&controller, 10.0).await;
        log.break_function(function);

        let result = controller.set_parameters(&fps_parameter(20.0)).await;

        assert!(matches!(
            result,
            Err(ControllerError::AnimationPluginError(_))
        ));
        assert_eq!(*controller.stopped_animation().borrow(), stopped("first"));
        sleep(SECOND).await;
        assert_eq!(light.finished().last().unwrap().color(), BLACK);
        assert!(matches!(
            controller.set_parameters(&fps_parameter(20.0)).await,
            Err(ControllerError::NoAnimationSelected)
        ));
    }

    let (controller, _) = controller(&[]).await;
    let log = play(&controller, 0.0).await;
    log.break_function("get_parameters");
    assert!(controller.get_parameter_values().await.is_err());
    assert_eq!(controller.current_animation_id().await, None);

    // Turning the lights off means that the user knows.
    controller.turn_off().await.unwrap();
    assert_eq!(*controller.stopped_animation().borrow(), None);
}

#[tokio::test(start_paused = true)]
async fn an_animation_which_cannot_start_does_not_replace_the_one_playing() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    play(&controller, 10.0).await;

    for function in ["configuration", "get_fps"] {
        let (broken, log) = FakeAnimation::new("broken", 10.0);
        log.break_function(function);
        assert!(controller.switch_to(broken).await.is_err());

        let current = controller.current_animation_id().await;
        assert_eq!(current.as_deref(), Some("first"));
        assert_eq!(*controller.stopped_animation().borrow(), None);
        let mark = light.count();
        sleep(SECOND).await;
        assert!(light.count() - mark >= 9);
    }
}

#[tokio::test(start_paused = true)]
async fn an_animation_which_fails_while_the_lights_are_reserved_does_not_touch_them() {
    let light = Light::new();
    let (controller, _) = controller(&[&light]).await;
    let log = play(&controller, 10.0).await;
    let reservation = controller.reserve_lights().await.unwrap();
    reservation.show(white()).await.unwrap();
    log.break_function("get_parameters");

    assert!(controller.get_parameter_values().await.is_err());
    sleep(LONG).await;

    assert_eq!(light.finished().last().unwrap().color(), WHITE);
    drop(reservation);
    sleep(SECOND).await;
    assert_eq!(light.finished().last().unwrap().color(), BLACK);
}

#[test]
fn any_frame_rate_gives_a_sensible_interval() {
    assert_eq!(frame_interval(10.0), Duration::milliseconds(100));
    for fps in [
        0.0,
        -0.0,
        1e-300,
        -1e-300,
        -5.0,
        f64::NAN,
        f64::MIN_POSITIVE,
    ] {
        assert_eq!(frame_interval(fps), Duration::days(1), "{fps}");
    }
}
