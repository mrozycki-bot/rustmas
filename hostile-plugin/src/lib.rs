//! A plugin which misbehaves on demand, for the tests in `webapi/src/hostile_tests.rs`.
//!
//! What it does is written into the built file in the place of [`BEHAVIOR`], so that all cases need
//! only one build: `function:what:calls`, where `calls` is how many calls of the function go well
//! before. Without a behavior it is a simple animation, which renders gray (9, 9, 9) pixels.
//!
//! It implements the interface directly, as the decorators of ordinary plugins would tame it.

use std::{
    cell::Cell,
    hint::black_box,
    net::{TcpListener, TcpStream},
    time::Duration,
};

use animation_wasm_bindings::guest::{
    export,
    exports::guest::animation::plugin::{Color, Guest, GuestAnimation, Position},
};

const MARKER: &[u8; 64] = b"RUSTMAS-HOSTILE-BEHAVIOR________________________________________";

static BEHAVIOR: [u8; 64] = *MARKER;

/// What the function has to do, once it has been called often enough.
fn behavior(function: &str, calls: &Cell<u32>) -> Option<String> {
    // Volatile, so that the compiler doesn't use the value known when building.
    let behavior = unsafe { std::ptr::read_volatile(&raw const BEHAVIOR) };
    let behavior = String::from_utf8_lossy(&behavior);
    let mut parts = behavior.trim_end_matches('_').split(':');
    if parts.next() != Some(function) {
        return None;
    }
    let what = parts.next()?.to_owned();
    let healthy_calls: u32 = parts.next()?.parse().ok()?;
    calls.set(calls.get() + 1);
    (calls.get() > healthy_calls).then_some(what)
}

/// Uses the stack up: the compiler must not turn it into a loop.
#[allow(unconditional_recursion)]
fn recurse(depth: u64) -> u64 {
    let local = black_box([depth; 64]);
    recurse(depth + 1) + local[black_box(3)]
}

/// Panics if the plugin can reach anything outside of it.
fn check_access() {
    assert_eq!(std::env::vars().count(), 0);
    assert_eq!(std::env::args().count(), 0);
    for path in ["/", ".", "/etc", "/tmp"] {
        assert!(std::fs::read_dir(path).is_err());
        assert!(std::fs::write(format!("{path}/rustmas-hostile"), "").is_err());
    }
    assert!(TcpListener::bind("127.0.0.1:0").is_err());
    assert!(TcpStream::connect("127.0.0.1:80").is_err());
}

fn misbehave(what: &str) {
    match what {
        "loop" => loop {
            black_box(());
        },
        "sleep" => std::thread::sleep(Duration::from_secs(3600)),
        // Far too long, but every call is within the limit.
        "slow" => std::thread::sleep(Duration::from_millis(700)),
        "panic" => panic!("as told"),
        "exit" => std::process::exit(3),
        "memory" => loop {
            std::mem::forget(black_box(vec![1u8; 1 << 20]));
        },
        "stack" => {
            black_box(recurse(0));
        }
        "random" => host::random_bytes(u64::MAX),
        // What ordinary plugins use.
        "wasi" => {
            host::random_bytes(16);
            host::random_number();
            black_box(std::time::Instant::now());
            black_box(std::time::SystemTime::now());
            black_box(std::collections::HashMap::<u8, u8>::new());
        }
        "timers" => loop {
            host::leak_timer();
        },
        "print" => {
            for _ in 0..1000 {
                println!("a line which nobody reads");
            }
        }
        "access" => check_access(),
        _ => {}
    }
}

/// Functions of WASI which the standard library doesn't use like this.
#[cfg(target_arch = "wasm32")]
mod host {
    #[link(wasm_import_module = "wasi:random/random@0.2.0")]
    unsafe extern "C" {
        #[link_name = "get-random-bytes"]
        fn get_random_bytes(count: u64, result: *mut u8);
        #[link_name = "get-random-u64"]
        fn get_random_u64() -> u64;
    }

    #[link(wasm_import_module = "wasi:clocks/monotonic-clock@0.2.0")]
    unsafe extern "C" {
        #[link_name = "subscribe-duration"]
        fn subscribe_duration(nanoseconds: u64) -> i32;
    }

    pub fn random_bytes(count: u64) {
        let mut result = [0usize; 2];
        unsafe { get_random_bytes(count, result.as_mut_ptr().cast()) };
    }

    pub fn random_number() {
        std::hint::black_box(unsafe { get_random_u64() });
    }

    pub fn leak_timer() {
        unsafe { subscribe_duration(u64::MAX) };
    }
}

/// So that the workspace can be checked for the computer it is on.
#[cfg(not(target_arch = "wasm32"))]
mod host {
    pub fn random_bytes(_count: u64) {}
    pub fn random_number() {}
    pub fn leak_timer() {}
}

struct Plugin;

impl Guest for Plugin {
    type Animation = Hostile;
}

struct Hostile {
    points: usize,
    calls: Cell<u32>,
    parameters: Cell<Option<String>>,
}

impl Hostile {
    fn json(&self, function: &str, healthy: String) -> String {
        match behavior(function, &self.calls).as_deref() {
            Some("huge") => format!("\"{}\"", "x".repeat(4 << 20)),
            Some("invalid") => "{\"parameters\": 7".into(),
            Some(what) => {
                misbehave(what);
                healthy
            }
            None => healthy,
        }
    }

    fn call(&self, function: &str) {
        if let Some(what) = behavior(function, &self.calls) {
            misbehave(&what);
        }
    }
}

impl GuestAnimation for Hostile {
    fn new(points: Vec<Position>) -> Self {
        let animation = Self {
            points: points.len(),
            calls: Cell::new(0),
            parameters: Cell::new(None),
        };
        animation.call("constructor");
        animation
    }

    fn update(&self, _time_delta: f64) {
        self.call("update");
    }

    fn render(&self) -> Vec<Color> {
        let count = match behavior("render", &self.calls).as_deref() {
            Some("huge") => 15 << 20,
            Some("empty") => 0,
            Some(what) => {
                misbehave(what);
                self.points
            }
            None => self.points,
        };
        vec![Color { r: 9, g: 9, b: 9 }; count]
    }

    fn get_schema(&self) -> String {
        self.json(
            "get-schema",
            r#"{"parameters":[{"id":"level","name":"Level","description":null,"type":"percentage"}]}"#
                .into(),
        )
    }

    fn get_parameters(&self) -> String {
        let parameters = self.parameters.take();
        self.parameters.set(parameters.clone());
        let healthy = parameters.unwrap_or_else(|| r#"{"level":50}"#.into());
        self.json("get-parameters", healthy)
    }

    fn set_parameters(&self, values: String) {
        self.call("set-parameters");
        self.parameters.set(Some(values));
    }

    fn get_fps(&self) -> f64 {
        match behavior("get-fps", &self.calls) {
            Some(what) => what.parse().unwrap_or_else(|_| {
                misbehave(&what);
                30.0
            }),
            None => 30.0,
        }
    }

    fn on_event(&self, _event: String) {
        self.call("on-event");
    }
}

export!(Plugin with_types_in animation_wasm_bindings::guest);
