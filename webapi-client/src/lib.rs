#[cfg(feature = "capture")]
pub mod capture;

use std::collections::HashMap;

#[cfg(feature = "js")]
use gloo_net::http::Request;
use serde::{Serialize, de::DeserializeOwned};
use url::Url;

#[cfg(feature = "js")]
use web_sys::FormData;
pub use webapi_model::{
    Animation, AnimationTranslation, AnimationTranslationsResponse, Configuration,
    GetEventGeneratorSchemaResponse, GetParametersResponse, GetPointsResponse,
    ListAnimationsResponse, ParameterValue, SwitchAnimationRequest,
};
use webapi_model::{
    AnimationTranslationsQuery, ApiResponse, Event, RemoveAnimationRequest, SendEventRequest,
    SetAnimationParametersRequest, SetEventGeneratorParametersRequest, SwitchAnimationResponse,
};

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("invalid request: {reason}")]
    InvalidRequest { reason: String },

    #[error("API returned an invalid response: {reason}")]
    InvalidResponse { reason: String },

    #[error("API returned an error: {reason}")]
    ApiError { reason: String },

    /// The API answered 409: while a capture session holds the lights, the requests that would
    /// change them are refused.
    #[error("the lights are in use: {reason}")]
    Conflict { reason: String },
}

impl GatewayError {
    /// Whether the request was refused because a capture session holds the lights.
    pub fn is_conflict(&self) -> bool {
        matches!(self, GatewayError::Conflict { .. })
    }
}

type Result<T> = std::result::Result<T, GatewayError>;

#[derive(Clone)]
pub struct RustmasApiClient {
    endpoint: Url,
    client: reqwest::Client,
}

impl RustmasApiClient {
    pub fn new(endpoint: Url) -> Self {
        Self {
            endpoint,
            client: reqwest::Client::new(),
        }
    }

    fn url(&self, path: &str) -> String {
        self.endpoint.join(path).unwrap().to_string()
    }

    async fn send_request<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T> {
        let response = request
            .send()
            .await
            .map_err(|e| GatewayError::InvalidRequest {
                reason: e.to_string(),
            })?;
        let conflict = response.status() == reqwest::StatusCode::CONFLICT;
        response
            .json::<ApiResponse<T>>()
            .await
            .map_err(|e| GatewayError::InvalidResponse {
                reason: e.to_string(),
            })
            .and_then(|res| {
                let res: std::result::Result<T, String> = res.into();
                res.map_err(|reason| {
                    if conflict {
                        GatewayError::Conflict { reason }
                    } else {
                        GatewayError::ApiError { reason }
                    }
                })
            })
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, req: &impl Serialize) -> Result<T> {
        Self::send_request::<T>(self.client.post(self.url(path)).json(req)).await
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Self::send_request::<T>(self.client.get(self.url(path))).await
    }

    #[cfg(feature = "visualizer")]
    pub fn frames(&self) -> Url {
        let mut endpoint = self.endpoint.clone();
        endpoint.set_scheme("ws").unwrap();
        endpoint.join("visualizer/frames/").unwrap()
    }

    #[cfg(feature = "visualizer")]
    pub async fn get_points(&self) -> Result<Vec<(f32, f32, f32)>> {
        Ok(self
            .get::<GetPointsResponse>("visualizer/points/")
            .await?
            .points)
    }

    pub async fn restart_events(&self) -> Result<()> {
        self.post("events/restart/", &()).await
    }

    pub async fn events_schema(&self) -> Result<Vec<Configuration>> {
        Ok(self
            .get::<GetEventGeneratorSchemaResponse>("events/schema/")
            .await?
            .event_generators)
    }

    pub async fn set_events_params(
        &self,
        params: &HashMap<String, HashMap<String, ParameterValue>>,
    ) -> Result<()> {
        self.post(
            "events/values/",
            &SetEventGeneratorParametersRequest {
                event_generators: params.clone(),
            },
        )
        .await
    }

    pub async fn send_event(&self, event: Event) -> Result<()> {
        self.post("events/send/", &SendEventRequest { event }).await
    }

    pub async fn list_animations(&self) -> Result<ListAnimationsResponse> {
        self.get::<ListAnimationsResponse>("animations/list/").await
    }

    pub async fn discover_animations(&self) -> Result<Vec<Animation>> {
        Ok(self
            .post::<ListAnimationsResponse>("animations/discover/", &())
            .await?
            .animations)
    }

    /// The translations of the animations into the language closest to `language` (BCP 47).
    pub async fn animation_translations(
        &self,
        language: &str,
    ) -> Result<AnimationTranslationsResponse> {
        Self::send_request(self.client.get(self.url("animations/translations/")).query(
            &AnimationTranslationsQuery {
                language: language.to_owned(),
            },
        ))
        .await
    }

    pub async fn switch_animation(&self, animation_id: String) -> Result<Configuration> {
        Ok(self
            .post::<SwitchAnimationResponse>(
                "animations/switch/",
                &SwitchAnimationRequest {
                    animation_id,
                    params: None,
                },
            )
            .await?
            .animation)
    }

    pub async fn remove_animation(&self, animation_id: String) -> Result<Vec<Animation>> {
        Ok(self
            .post::<ListAnimationsResponse>(
                "animations/remove/",
                &RemoveAnimationRequest { animation_id },
            )
            .await?
            .animations)
    }

    #[cfg(feature = "js")]
    pub async fn install_animation(&self, form_data: FormData) -> Result<Vec<Animation>> {
        Ok(Request::post(&self.url("animations/install/"))
            .body(form_data)
            .map_err(|e| GatewayError::InvalidRequest {
                reason: e.to_string(),
            })?
            .send()
            .await
            .map_err(|e| GatewayError::ApiError {
                reason: e.to_string(),
            })?
            .json::<ListAnimationsResponse>()
            .await
            .map_err(|e| GatewayError::InvalidResponse {
                reason: e.to_string(),
            })?
            .animations)
    }

    pub async fn turn_off(&self) -> Result<()> {
        self.post("animations/turn_off/", &()).await
    }

    pub async fn get_params(&self) -> Result<Option<Configuration>> {
        Ok(self
            .get::<GetParametersResponse>("params/")
            .await?
            .animation)
    }

    pub async fn set_params(&self, params: &HashMap<String, ParameterValue>) -> Result<()> {
        self.post(
            "params/",
            &SetAnimationParametersRequest {
                values: params.clone(),
            },
        )
        .await
    }

    pub async fn save_params(&self) -> Result<()> {
        let _ = self.post::<()>("params/save/", &()).await;
        Ok(())
    }

    pub async fn reset_params(&self) -> Result<Configuration> {
        Ok(self
            .post::<SwitchAnimationResponse>("params/reset/", &())
            .await?
            .animation)
    }

    pub async fn reload_animation(&self) -> Result<Configuration> {
        Ok(self
            .post::<SwitchAnimationResponse>("animations/reload/", &())
            .await?
            .animation)
    }
}

impl Default for RustmasApiClient {
    fn default() -> Self {
        Self::new(Url::parse("http://localhost/").unwrap())
    }
}

impl PartialEq for RustmasApiClient {
    fn eq(&self, other: &Self) -> bool {
        self.endpoint == other.endpoint
    }
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    /// Answers one request with `status` and the JSON `body`.
    async fn answer_once(status: &'static str, body: &'static str) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 1024];
            while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                data.extend_from_slice(&chunk[..n]);
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        url
    }

    #[tokio::test]
    async fn a_conflict_is_told_apart() {
        let url = answer_once("409 Conflict", r#"{"error": "lights are reserved"}"#).await;
        let error = RustmasApiClient::new(url).turn_off().await.unwrap_err();
        assert!(error.is_conflict(), "{error:?}");
    }

    #[tokio::test]
    async fn other_errors_are_not_conflicts() {
        let url = answer_once("500 Internal Server Error", r#"{"error": "broken"}"#).await;
        let error = RustmasApiClient::new(url).turn_off().await.unwrap_err();
        assert!(!error.is_conflict(), "{error:?}");
    }
}
