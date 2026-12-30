//! Runs animation plugins.
//!
//! A plugin may be broken or malicious. Whatever it does, a call of one of its functions ends in
//! bounded time, lets other tasks of the same thread run meanwhile, and returns bounded data. After
//! an error a plugin is unusable and has to be dropped.

use std::{
    collections::HashMap,
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    pin::pin,
    sync::LazyLock,
    task::Poll,
    time::Duration,
};

use animation_api::{event::Event, plugin_config::PluginManifest, schema};
use animation_wrapper::unwrap::{self, PluginUnwrapError};
use exports::guest::animation::plugin::{Color, Position};
use itertools::Itertools;
use tokio::sync::{Mutex, oneshot};
use wasmtime::{
    AsContextMut, Config, Engine, ResourceLimiter, Store, UpdateDeadline,
    component::{Component, Instance, Linker, ResourceAny, TypedFunc, WasmList, bindgen},
};
use wasmtime_wasi::{
    ResourceTable,
    p2::{IoView, WasiCtx, WasiCtxBuilder, WasiView, bindings::LinkOptions},
};

/// How long compiling a plugin may take.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long instantiating a plugin may take, and as long again its constructor.
const START_TIMEOUT: Duration = Duration::from_secs(3);

/// How long any other call of a plugin may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a plugin computes before other tasks get their turn.
const TIME_SLICE: Duration = Duration::from_millis(10);

/// Memory of a plugin, in bytes.
const MAX_MEMORY: usize = 64 << 20;

/// Entries of all tables of a plugin, which are mostly the functions it calls through pointers.
const MAX_TABLE_ELEMENTS: usize = 100_000;

/// Things a plugin can have open in the host at once, such as timers.
const MAX_HOST_RESOURCES: u32 = 10_000;

/// Random bytes a plugin can get at once.
const MAX_RANDOM_BYTES: u64 = 1 << 20;

/// Size of the schema or the parameters of a plugin, in bytes of JSON.
const MAX_JSON_SIZE: usize = 1 << 20;

/// Plugins which ask for more frames per second get this many.
const MAX_FPS: f64 = 60.0;

bindgen!({
    world: "animation",
    async: true,
});

struct State {
    ctx: WasiCtx,
    table: ResourceTable,
    usage: Usage,
}

impl WasiView for State {
    fn ctx(&mut self) -> &mut WasiCtx {
        &mut self.ctx
    }
}
impl IoView for State {
    fn table(&mut self) -> &mut ResourceTable {
        &mut self.table
    }
}

impl State {
    /// A plugin gets no directories, environment variables, arguments or network.
    fn new() -> Self {
        Self {
            ctx: WasiCtxBuilder::new().build(),
            table: ResourceTable::new(),
            usage: Usage::default(),
        }
    }

    /// Fails if the plugin holds too many things in the host, which its memory limit doesn't cover.
    fn check_host_resources(&mut self) -> wasmtime::Result<()> {
        // The table doesn't tell its size, but gives a new entry the first index which isn't used
        // if none has been freed, and a freed one otherwise.
        let probe = self.table.push(())?;
        let index = probe.rep();
        self.table.delete(probe)?;
        if index >= MAX_HOST_RESOURCES {
            self.usage.exceeded = true;
            return Err(wasmtime::Error::msg(
                "too many resources of the host in use",
            ));
        }
        Ok(())
    }
}

/// What a plugin uses, over all its memories and tables.
#[derive(Default)]
struct Usage {
    memory: usize,
    table_elements: usize,
    /// The plugin wanted more than it can get during the current call.
    exceeded: bool,
}

impl Usage {
    fn grow(used: &mut usize, exceeded: &mut bool, by: usize, limit: usize) -> bool {
        let allowed = used.checked_add(by).filter(|&total| total <= limit);
        match allowed {
            Some(total) => *used = total,
            None => *exceeded = true,
        }
        allowed.is_some()
    }
}

impl ResourceLimiter for Usage {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let by = desired.saturating_sub(current);
        Ok(Self::grow(
            &mut self.memory,
            &mut self.exceeded,
            by,
            MAX_MEMORY,
        ))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let by = desired.saturating_sub(current);
        Ok(Self::grow(
            &mut self.table_elements,
            &mut self.exceeded,
            by,
            MAX_TABLE_ELEMENTS,
        ))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AnimationPluginError {
    #[error("plugin failed: {}", .0.root_cause())]
    WasmtimeError(#[from] wasmtime::Error),

    #[error("cannot open plugin: {0}")]
    PluginOpenError(#[from] std::io::Error),

    #[error("bundle error: {0}")]
    BundleError(#[from] PluginUnwrapError),

    #[error("plugin returned invalid data: {0}")]
    InvalidData(#[from] serde_json::Error),

    #[error("plugin returned {size} bytes of {what}, more than the {MAX_JSON_SIZE} allowed")]
    TooMuchData { what: &'static str, size: usize },

    #[error("plugin returned an invalid frame rate: {0}")]
    InvalidFrameRate(f64),

    #[error("plugin did not finish {what} within {limit:?}")]
    TimedOut { what: &'static str, limit: Duration },

    #[error("plugin needs more memory than it can get: {}", .0.root_cause())]
    OutOfMemory(wasmtime::Error),
}
type Result<T> = std::result::Result<T, AnimationPluginError>;

/// What a plugin did wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginFailure {
    /// It panicked, exited or isn't a working plugin.
    Crashed,
    TimedOut,
    OutOfMemory,
    /// It returned something which makes no sense or is far too large.
    InvalidData,
}

impl AnimationPluginError {
    /// `None` if the plugin isn't to blame, as its file couldn't be read.
    pub fn failure(&self) -> Option<PluginFailure> {
        match self {
            Self::PluginOpenError(_) | Self::BundleError(_) => None,
            Self::WasmtimeError(_) => Some(PluginFailure::Crashed),
            Self::TimedOut { .. } => Some(PluginFailure::TimedOut),
            Self::OutOfMemory(_) => Some(PluginFailure::OutOfMemory),
            Self::InvalidData(_) | Self::TooMuchData { .. } | Self::InvalidFrameRate(_) => {
                Some(PluginFailure::InvalidData)
            }
        }
    }
}

/// The engine of all plugins, whose epoch advances every [`TIME_SLICE`].
fn engine() -> Result<&'static Engine> {
    static ENGINE: LazyLock<std::result::Result<Engine, String>> = LazyLock::new(|| {
        let mut config = Config::new();
        config.async_support(true).epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|e| format!("{e:#}"))?;
        let ticking = engine.clone();
        std::thread::Builder::new()
            .name("plugin-epoch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TIME_SLICE);
                    ticking.increment_epoch();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(engine)
    });
    ENGINE
        .as_ref()
        .map_err(|e| wasmtime::Error::msg(e.as_str()).into())
}

/// Creates a linker providing the host functions that plugins can import.
fn linker(engine: &Engine) -> Result<Linker<State>> {
    let mut options = LinkOptions::default();
    // Imported by the standard library of recent Rust versions.
    options.cli_exit_with_code(true);

    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_with_options_async(&mut linker, &options)?;
    limit_random_bytes(&mut linker)?;
    Ok(linker)
}

/// Replaces the functions of WASI which allocate as much memory in the host as the plugin asks for.
fn limit_random_bytes(linker: &mut Linker<State>) -> Result<()> {
    use wasmtime_wasi::p2::{
        IoImpl, WasiImpl,
        bindings::random::{insecure::Host as _, random::Host as _},
    };

    fn check(count: u64) -> wasmtime::Result<()> {
        if count > MAX_RANDOM_BYTES {
            return Err(wasmtime::Error::msg(format!(
                "{count} random bytes requested, more than the {MAX_RANDOM_BYTES} allowed"
            )));
        }
        Ok(())
    }

    // The version has to be the one of `wasmtime-wasi`, as otherwise both functions exist. All
    // functions of an interface have to be defined again, as this replaces the whole interface.
    linker.allow_shadowing(true);
    let mut random = linker.instance("wasi:random/random@0.2.3")?;
    random.func_wrap("get-random-bytes", |mut store, (count,): (u64,)| {
        check(count)?;
        Ok((WasiImpl(IoImpl(store.data_mut())).get_random_bytes(count)?,))
    })?;
    random.func_wrap("get-random-u64", |mut store, (): ()| {
        Ok((WasiImpl(IoImpl(store.data_mut())).get_random_u64()?,))
    })?;
    let mut insecure = linker.instance("wasi:random/insecure@0.2.3")?;
    insecure.func_wrap(
        "get-insecure-random-bytes",
        |mut store, (count,): (u64,)| {
            check(count)?;
            Ok((WasiImpl(IoImpl(store.data_mut())).get_insecure_random_bytes(count)?,))
        },
    )?;
    insecure.func_wrap("get-insecure-random-u64", |mut store, (): ()| {
        Ok((WasiImpl(IoImpl(store.data_mut())).get_insecure_random_u64()?,))
    })?;
    linker.allow_shadowing(false);
    Ok(())
}

fn new_store(engine: &Engine) -> Store<State> {
    let mut store = Store::new(engine, State::new());
    store.limiter(|state| &mut state.usage);
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(|mut store| {
        store.data_mut().check_host_resources()?;
        // The yield of wasmtime itself doesn't let tokio look at its timers.
        Ok(UpdateDeadline::YieldCustom(
            1,
            Box::pin(tokio::task::yield_now()),
        ))
    });
    store
}

/// Waits for a call of a plugin, as long as it may take.
async fn limited<T>(
    what: &'static str,
    limit: Duration,
    call: impl Future<Output = wasmtime::Result<T>>,
) -> Result<T> {
    let mut call = pin!(call);
    // A bug in a host function must not end the task which plays animations.
    let call = std::future::poll_fn(|cx| {
        catch_unwind(AssertUnwindSafe(|| call.as_mut().poll(cx))).unwrap_or_else(|_| {
            Poll::Ready(Err(wasmtime::Error::msg("a function of the host panicked")))
        })
    });
    match tokio::time::timeout(limit, call).await {
        Ok(result) => Ok(result?),
        Err(_) => Err(AnimationPluginError::TimedOut { what, limit }),
    }
}

/// Looks at what the plugin used during a call.
fn finish<T>(store: &mut Store<State>, result: Result<T>) -> Result<T> {
    let state = store.data_mut();
    let result = result.and_then(|value| {
        state.check_host_resources()?;
        Ok(value)
    });
    match result {
        Err(AnimationPluginError::WasmtimeError(e)) if state.usage.exceeded => {
            Err(AnimationPluginError::OutOfMemory(e))
        }
        result => {
            // It managed without.
            state.usage.exceeded = false;
            result
        }
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(what: &'static str, json: &str) -> Result<T> {
    if json.len() > MAX_JSON_SIZE {
        return Err(AnimationPluginError::TooMuchData {
            what,
            size: json.len(),
        });
    }
    Ok(serde_json::from_str(json)?)
}

fn read_and_compile(path: &Path) -> Result<(PluginManifest, Component)> {
    let manifest = unwrap::unwrap_plugin(path)?;
    let mut data = Vec::new();
    unwrap::reader_from_crab(path)?.read_to_end(&mut data)?;
    Ok((manifest, Component::from_binary(engine()?, &data)?))
}

/// Reads and compiles a plugin in a thread of its own. A task of tokio's blocking pool would keep
/// the backend from exiting until it is done, as compiling can't be interrupted.
async fn load(path: &Path) -> Result<(PluginManifest, Component)> {
    let (sender, receiver) = oneshot::channel();
    let path = path.to_owned();
    std::thread::Builder::new()
        .name("plugin-compiler".into())
        .spawn(move || {
            // Nobody listens after the timeout.
            let _ = sender.send(read_and_compile(&path));
        })?;
    match tokio::time::timeout(COMPILE_TIMEOUT, receiver).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(wasmtime::Error::msg("compiling the plugin panicked").into()),
        Err(_) => Err(AnimationPluginError::TimedOut {
            what: "compiling",
            limit: COMPILE_TIMEOUT,
        }),
    }
}

/// Encodes parameter values the way plugins expect them. Plugins can have
/// integer parameters, which can't be deserialized from numbers like `3.0`, so
/// whole numbers are encoded without a fractional part.
fn encode_parameters(
    values: &HashMap<String, schema::ParameterValue>,
) -> serde_json::Result<String> {
    /// The largest range in which every integer has an exact `f64` value.
    const EXACT: f64 = (1u64 << f64::MANTISSA_DIGITS) as f64;

    values
        .iter()
        .map(|(id, value)| {
            let value = match value {
                schema::ParameterValue::Number(n) if n.fract() == 0.0 && n.abs() <= EXACT => {
                    serde_json::Value::from(*n as i64)
                }
                value => serde_json::to_value(value)?,
            };
            Ok((id.as_str(), value))
        })
        .collect::<serde_json::Result<HashMap<_, _>>>()
        .and_then(|values| serde_json::to_string(&values))
}

/// The function `render`, whose result is copied from the plugin only as far as it is needed. The
/// generated one copies all of it, which can't be interrupted.
#[derive(Clone, Copy)]
struct Render(TypedFunc<(ResourceAny,), (WasmList<Color>,)>);

impl Render {
    fn find(store: &mut Store<State>, instance: &Instance) -> Result<Self> {
        let find = |store: &mut Store<State>, parent, name| {
            instance
                .get_export_index(store, parent, name)
                .ok_or_else(|| wasmtime::Error::msg(format!("the plugin has no {name}")))
        };
        let interface = find(store, None, "guest:animation/plugin")?;
        let function = find(store, Some(&interface), "[method]animation.render")?;
        Ok(Self(instance.get_typed_func(store, function)?))
    }

    async fn call(
        self,
        store: &mut Store<State>,
        handle: ResourceAny,
        max_pixels: usize,
    ) -> wasmtime::Result<Vec<Color>> {
        let (pixels,) = self.0.call_async(&mut *store, (handle,)).await?;
        let pixels = pixels.iter(&mut *store).take(max_pixels).try_collect()?;
        self.0.post_return_async(store).await?;
        Ok(pixels)
    }
}

pub struct AnimationPlugin {
    store: Mutex<Store<State>>,
    bindings: Animation,
    handle: ResourceAny,
    manifest: PluginManifest,
    render: Render,
    point_count: usize,
}

/// Calls a function of the plugin within its limits.
macro_rules! call {
    ($plugin:ident.$function:ident($($argument:expr),*)) => {{
        let mut store = $plugin.store.lock().await;
        let result = limited(
            stringify!($function).trim_start_matches("call_"),
            CALL_TIMEOUT,
            $plugin
                .bindings
                .guest_animation_plugin()
                .animation()
                .$function(store.as_context_mut(), $plugin.handle $(, $argument)*),
        )
        .await;
        finish(&mut store, result)
    }};
}

impl AnimationPlugin {
    pub async fn new(executable_path: &Path, points: Vec<(f64, f64, f64)>) -> Result<Self> {
        let (manifest, component) = load(executable_path).await?;
        Self::start(manifest, &component, points).await
    }

    async fn start(
        manifest: PluginManifest,
        component: &Component,
        points: Vec<(f64, f64, f64)>,
    ) -> Result<Self> {
        let engine = engine()?;
        let linker = linker(engine)?;
        let mut store = new_store(engine);

        let instantiated = limited(
            "starting",
            START_TIMEOUT,
            linker.instantiate_async(&mut store, component),
        )
        .await;
        let instance = finish(&mut store, instantiated)?;
        let bindings = Animation::new(&mut store, &instance)?;
        let render = Render::find(&mut store, &instance)?;

        let point_count = points.len();
        let points = points
            .into_iter()
            .map(|(x, y, z)| Position { x, y, z })
            .collect_vec();
        let constructed = limited(
            "starting",
            START_TIMEOUT,
            bindings
                .guest_animation_plugin()
                .animation()
                .call_constructor(&mut store, &points),
        )
        .await;
        let handle = finish(&mut store, constructed)?;

        Ok(Self {
            store: Mutex::new(store),
            bindings,
            handle,
            manifest,
            render,
            point_count,
        })
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub async fn configuration(&self) -> Result<schema::Configuration> {
        Ok(schema::Configuration {
            id: self.manifest.id.to_owned(),
            name: self.manifest.display_name.to_owned(),
            schema: self.get_schema().await?,
            values: self.get_parameters().await?,
        })
    }

    pub async fn update(&self, time_delta: f64) -> Result<()> {
        call!(self.call_update(time_delta))
    }

    /// Has at most as many pixels as the plugin got points.
    pub async fn render(&self) -> Result<lightfx::Frame> {
        let mut store = self.store.lock().await;
        let rendered = limited(
            "render",
            CALL_TIMEOUT,
            self.render.call(&mut store, self.handle, self.point_count),
        )
        .await;
        Ok(finish(&mut store, rendered)?
            .into_iter()
            .map(|c| lightfx::Color::rgb(c.r, c.g, c.b))
            .collect())
    }

    pub async fn get_schema(&self) -> Result<schema::ConfigurationSchema> {
        parse_json("schema", &call!(self.call_get_schema())?)
    }

    pub async fn set_parameters(
        &mut self,
        values: &HashMap<String, schema::ParameterValue>,
    ) -> Result<()> {
        let values = encode_parameters(values)?;
        call!(self.call_set_parameters(&values))
    }

    pub async fn get_parameters(&self) -> Result<HashMap<String, schema::ParameterValue>> {
        match parse_json("parameters", &call!(self.call_get_parameters())?) {
            // It can play anyway.
            Err(AnimationPluginError::InvalidData(_)) => Ok(HashMap::new()),
            result => result,
        }
    }

    /// Between 0, which means that only changes need a new frame, and [`MAX_FPS`].
    pub async fn get_fps(&self) -> Result<f64> {
        let fps = call!(self.call_get_fps())?;
        if !fps.is_finite() || fps < 0.0 {
            return Err(AnimationPluginError::InvalidFrameRate(fps));
        }
        Ok(fps.min(MAX_FPS))
    }

    pub async fn send_event(&self, event: Event) -> Result<()> {
        let event = serde_json::to_string(&event)?;
        call!(self.call_on_event(&event))
    }
}

#[cfg(test)]
mod tests {
    use animation_wrapper::wrap;

    use super::*;

    #[test]
    fn encoded_parameters_fit_integer_and_float_fields() {
        #[derive(serde::Deserialize)]
        struct Inner {
            count: usize,
            offset: i32,
        }

        // Flattening is how decorators add their parameters.
        #[derive(serde::Deserialize)]
        struct Parameters {
            speed: f64,
            ratio: f64,
            #[serde(flatten)]
            inner: Inner,
        }

        let values = HashMap::from(
            [
                ("speed", 2.0),
                ("ratio", 0.5),
                ("count", 3.0),
                ("offset", -4.0),
            ]
            .map(|(id, n)| (id.to_owned(), schema::ParameterValue::Number(n))),
        );

        let parameters: Parameters =
            serde_json::from_str(&encode_parameters(&values).unwrap()).unwrap();

        assert_eq!(parameters.speed, 2.0);
        assert_eq!(parameters.ratio, 0.5);
        assert_eq!(parameters.inner.count, 3);
        assert_eq!(parameters.inner.offset, -4);
    }

    #[test]
    fn plugins_can_import_exit_with_code() {
        let engine = engine().unwrap();
        let component = Component::new(
            engine,
            r#"(component
                (import "wasi:cli/exit@0.2.4" (instance
                    (export "exit-with-code" (func (param "status-code" u8))))))"#,
        )
        .unwrap();

        linker(engine).unwrap().instantiate_pre(&component).unwrap();
    }

    #[test]
    fn plugins_can_import_random_functions() {
        let engine = engine().unwrap();
        let component = Component::new(
            engine,
            r#"(component
                (import "wasi:random/random@0.2.0" (instance
                    (export "get-random-bytes" (func (param "len" u64) (result (list u8))))
                    (export "get-random-u64" (func (result u64)))))
                (import "wasi:random/insecure@0.2.0" (instance
                    (export "get-insecure-random-bytes"
                        (func (param "len" u64) (result (list u8))))
                    (export "get-insecure-random-u64" (func (result u64)))))
                (import "wasi:random/insecure-seed@0.2.0" (instance
                    (export "insecure-seed" (func (result (tuple u64 u64)))))))"#,
        )
        .unwrap();

        linker(engine).unwrap().instantiate_pre(&component).unwrap();
    }

    #[tokio::test]
    async fn component_without_animation_interface_is_an_error() {
        /// The smallest valid component: just the header, with no exports.
        const EMPTY_COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";

        let dir = std::env::temp_dir().join(format!("rustmas-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("manifest.json");
        let wasm = dir.join("plugin.wasm");
        let crab = dir.join("plugin.crab");
        std::fs::write(
            &manifest,
            r#"{"id":"io.test.empty","display_name":"Empty","author":"test",
                "api_version":"0.9","version":"1.0","tags":[]}"#,
        )
        .unwrap();
        std::fs::write(&wasm, EMPTY_COMPONENT).unwrap();
        wrap::wrap_plugin(&crab, &wasm, &manifest, None).unwrap();

        let result = AnimationPlugin::new(&crab, Vec::new()).await;
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(matches!(
            result,
            Err(AnimationPluginError::WasmtimeError(_))
        ));
    }
}
