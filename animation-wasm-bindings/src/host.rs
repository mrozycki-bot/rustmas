use std::{collections::HashMap, io::Read, path::Path};

use animation_api::{event::Event, plugin_config::PluginManifest, schema};
use animation_wrapper::unwrap::{self, PluginUnwrapError};
use exports::guest::animation::plugin::Position;
use itertools::Itertools;
use tokio::sync::Mutex;
use wasmtime::{
    AsContextMut, Config, Engine, Store,
    component::{Component, Linker, ResourceAny, bindgen},
};
use wasmtime_wasi::{
    ResourceTable,
    p2::{IoView, WasiCtx, WasiCtxBuilder, WasiView, bindings::LinkOptions},
};

bindgen!({
    world: "animation",
    async: true,
});

struct State {
    ctx: WasiCtx,
    table: ResourceTable,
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

#[derive(Debug, thiserror::Error)]
pub enum AnimationPluginError {
    #[error("wasmtime returned error: {0}")]
    WasmtimeError(#[from] wasmtime::Error),

    #[error("cannot open plugin: {0}")]
    PluginOpenError(#[from] std::io::Error),

    #[error("bundle error: {0}")]
    BundleError(#[from] PluginUnwrapError),

    #[error("plugin returned invalid data: {0}")]
    InvalidData(#[from] serde_json::Error),
}
type Result<T> = std::result::Result<T, AnimationPluginError>;

/// Creates a linker providing the host functions that plugins can import.
fn linker(engine: &Engine) -> Result<Linker<State>> {
    let mut options = LinkOptions::default();
    // Imported by the standard library of recent Rust versions.
    options.cli_exit_with_code(true);

    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_with_options_async(&mut linker, &options)?;
    Ok(linker)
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

pub struct AnimationPlugin {
    store: Mutex<Store<State>>,
    bindings: Animation,
    handle: ResourceAny,
    manifest: PluginManifest,
}

impl AnimationPlugin {
    pub async fn new(executable_path: &Path, points: Vec<(f64, f64, f64)>) -> Result<Self> {
        let manifest = unwrap::unwrap_plugin(executable_path)?;

        let mut reader = unwrap::reader_from_crab(executable_path)?;
        let mut data = Vec::new();
        reader.read_to_end(&mut data)?;

        let mut config = Config::new();
        config.async_support(true);
        let engine = Engine::new(&config)?;
        let component = Component::from_binary(&engine, &data)?;

        let linker = linker(&engine)?;

        let mut store = Store::new(
            &engine,
            State {
                ctx: WasiCtxBuilder::new().build(),
                table: ResourceTable::new(),
            },
        );

        let bindings = Animation::instantiate_async(&mut store, &component, &linker).await?;
        let guest = bindings.guest_animation_plugin();
        let animation = guest.animation();
        let points = points
            .into_iter()
            .map(|(x, y, z)| Position { x, y, z })
            .collect_vec();
        let handle = animation.call_constructor(&mut store, &points).await?;

        Ok(Self {
            store: Mutex::new(store),
            bindings,
            handle,
            manifest,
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
        let mut store = self.store.lock().await;
        self.bindings
            .guest_animation_plugin()
            .animation()
            .call_update(store.as_context_mut(), self.handle, time_delta)
            .await
            .map_err(Into::into)
    }

    pub async fn render(&self) -> Result<lightfx::Frame> {
        let mut store = self.store.lock().await;
        self.bindings
            .guest_animation_plugin()
            .animation()
            .call_render(store.as_context_mut(), self.handle)
            .await
            .map_err(Into::into)
            .map(|pixels| {
                pixels
                    .into_iter()
                    .map(|c| lightfx::Color::rgb(c.r, c.g, c.b))
                    .collect()
            })
    }

    pub async fn get_schema(&self) -> Result<schema::ConfigurationSchema> {
        let mut store = self.store.lock().await;
        let schema = self
            .bindings
            .guest_animation_plugin()
            .animation()
            .call_get_schema(store.as_context_mut(), self.handle)
            .await?;

        Ok(serde_json::from_str(&schema)?)
    }

    pub async fn set_parameters(
        &mut self,
        values: &HashMap<String, schema::ParameterValue>,
    ) -> Result<()> {
        let mut store = self.store.lock().await;
        let values = encode_parameters(values)?;

        self.bindings
            .guest_animation_plugin()
            .animation()
            .call_set_parameters(store.as_context_mut(), self.handle, &values)
            .await
            .map_err(Into::into)
    }

    pub async fn get_parameters(&self) -> Result<HashMap<String, schema::ParameterValue>> {
        let mut store = self.store.lock().await;
        let values = self
            .bindings
            .guest_animation_plugin()
            .animation()
            .call_get_parameters(store.as_context_mut(), self.handle)
            .await?;

        Ok(serde_json::from_str(&values).unwrap_or_default())
    }

    pub async fn get_fps(&self) -> Result<f64> {
        let mut store = self.store.lock().await;
        self.bindings
            .guest_animation_plugin()
            .animation()
            .call_get_fps(store.as_context_mut(), self.handle)
            .await
            .map_err(Into::into)
    }

    pub async fn send_event(&self, event: Event) -> Result<()> {
        let mut store = self.store.lock().await;
        let event = serde_json::to_string(&event).unwrap();

        self.bindings
            .guest_animation_plugin()
            .animation()
            .call_on_event(store.as_context_mut(), self.handle, &event)
            .await
            .map_err(Into::into)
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
        let mut config = Config::new();
        config.async_support(true);
        let engine = Engine::new(&config).unwrap();
        let component = Component::new(
            &engine,
            r#"(component
                (import "wasi:cli/exit@0.2.4" (instance
                    (export "exit-with-code" (func (param "status-code" u8))))))"#,
        )
        .unwrap();

        linker(&engine)
            .unwrap()
            .instantiate_pre(&component)
            .unwrap();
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
