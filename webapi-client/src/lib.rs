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
    ListAnimationsResponse, ParameterValue, SwitchAnimationRequest, playlists, schedule, state,
};
use webapi_model::{
    AnimationTranslationsQuery, ApiResponse, Event, PlayingAnimationRequest,
    RemoveAnimationRequest, SendEventRequest, SetAnimationParametersRequest,
    SetEventGeneratorParametersRequest, SwitchAnimationResponse,
    playlists::{
        AppendEntryRequest, CreatePlaylistRequest, EntryValuesRequest, ListPlaylistsResponse,
        PlayRequest, Playlist, ReplacePlaylistRequest,
    },
    schedule::{
        FollowScheduleRequest, PreviewScheduleRequest, ReplaceScheduleRequest, Schedule,
        SchedulePreview,
    },
    state::ChangeResponse,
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
    /// change them are refused. Also when deleting a playlist which the schedule uses.
    #[error("the lights are in use: {reason}")]
    Conflict { reason: String },

    /// The API answered 412: the request was for an animation which isn't playing anymore.
    #[error("the animation isn't playing anymore: {reason}")]
    NotPlaying { reason: String },

    /// The API answered 412: someone else has changed what the request wanted to replace.
    #[error("it has been changed by someone else: {reason}")]
    Stale { reason: String },
}

impl GatewayError {
    /// Whether the request was refused because a capture session holds the lights.
    pub fn is_conflict(&self) -> bool {
        matches!(self, GatewayError::Conflict { .. })
    }

    /// Whether the request was refused because its animation isn't playing anymore.
    pub fn is_not_playing(&self) -> bool {
        matches!(self, GatewayError::NotPlaying { .. })
    }

    /// Whether someone else has changed what the request wanted to replace.
    pub fn is_stale(&self) -> bool {
        matches!(self, GatewayError::Stale { .. })
    }

    /// For requests which replace something with a revision.
    fn or_stale(self) -> Self {
        match self {
            GatewayError::NotPlaying { reason } => GatewayError::Stale { reason },
            error => error,
        }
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
        let status = response.status();
        response
            .json::<ApiResponse<T>>()
            .await
            .map_err(|e| GatewayError::InvalidResponse {
                reason: e.to_string(),
            })
            .and_then(|res| {
                let res: std::result::Result<T, String> = res.into();
                res.map_err(|reason| match status {
                    reqwest::StatusCode::CONFLICT => GatewayError::Conflict { reason },
                    reqwest::StatusCode::PRECONDITION_FAILED => GatewayError::NotPlaying { reason },
                    _ => GatewayError::ApiError { reason },
                })
            })
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, req: &impl Serialize) -> Result<T> {
        Self::send_request::<T>(self.client.post(self.url(path)).json(req)).await
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Self::send_request::<T>(self.client.get(self.url(path))).await
    }

    async fn put<T: DeserializeOwned>(&self, path: &str, req: &impl Serialize) -> Result<T> {
        Self::send_request::<T>(self.client.put(self.url(path)).json(req)).await
    }

    fn websocket_url(&self, path: &str) -> Url {
        let mut url = self.endpoint.join(path).unwrap();
        // Browsers refuse unencrypted websockets on encrypted pages.
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).unwrap();
        url
    }

    /// The websocket which sends the state shared by all clients, see [`state`].
    pub fn state(&self) -> Url {
        self.websocket_url("state/")
    }

    #[cfg(feature = "visualizer")]
    pub fn frames(&self) -> Url {
        self.websocket_url("visualizer/frames/")
    }

    /// The positions of the points in use.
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

    /// Changes the parameters given, by event generator; the others keep their values. Returns the
    /// revision of the shared state which contains the change.
    pub async fn set_events_params(
        &self,
        event_generators: HashMap<String, HashMap<String, ParameterValue>>,
    ) -> Result<u64> {
        Ok(self
            .post::<ChangeResponse>(
                "events/values/",
                &SetEventGeneratorParametersRequest { event_generators },
            )
            .await?
            .revision)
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

    /// Changes the parameters given, if the animation is still playing, as the entry of a playlist
    /// given if there is one; the others keep their
    /// values. Returns the revision of the shared state which contains the change.
    pub async fn set_params(
        &self,
        animation_id: String,
        entry_id: Option<u64>,
        values: HashMap<String, ParameterValue>,
    ) -> Result<u64> {
        Ok(self
            .post::<ChangeResponse>(
                "params/",
                &SetAnimationParametersRequest {
                    animation_id: Some(animation_id),
                    entry_id,
                    values,
                },
            )
            .await?
            .revision)
    }

    /// Saves the parameters, if the animation is still playing.
    pub async fn save_params(&self, animation_id: String) -> Result<()> {
        self.post(
            "params/save/",
            &PlayingAnimationRequest {
                animation_id,
                entry_id: None,
            },
        )
        .await
    }

    /// Restores the saved parameters, or those of the entry of a playlist, if it is still playing.
    pub async fn reset_params(
        &self,
        animation_id: String,
        entry_id: Option<u64>,
    ) -> Result<Configuration> {
        Ok(self
            .post::<SwitchAnimationResponse>(
                "params/reset/",
                &PlayingAnimationRequest {
                    animation_id,
                    entry_id,
                },
            )
            .await?
            .animation)
    }

    pub async fn list_playlists(&self) -> Result<Vec<Playlist>> {
        Ok(self
            .get::<ListPlaylistsResponse>("playlists/")
            .await?
            .playlists)
    }

    pub async fn create_playlist(&self, request: &CreatePlaylistRequest) -> Result<Playlist> {
        self.post("playlists/", request).await
    }

    /// Fails with [`GatewayError::Stale`] if the playlist has a newer revision.
    pub async fn replace_playlist(
        &self,
        id: u64,
        request: &ReplacePlaylistRequest,
    ) -> Result<Playlist> {
        self.put(&format!("playlists/{id}/"), request)
            .await
            .map_err(GatewayError::or_stale)
    }

    /// Fails with [`GatewayError::Conflict`] if the schedule uses the playlist.
    pub async fn delete_playlist(&self, id: u64) -> Result<()> {
        Self::send_request(self.client.delete(self.url(&format!("playlists/{id}/")))).await
    }

    /// Appends an entry to a playlist, whatever its revision is.
    pub async fn append_entry(&self, id: u64, request: &AppendEntryRequest) -> Result<Playlist> {
        self.post(&format!("playlists/{id}/entries/"), request)
            .await
    }

    /// Replaces the values of an entry, whatever the revision of the playlist is.
    pub async fn set_entry_values(
        &self,
        id: u64,
        entry: u64,
        values: HashMap<String, ParameterValue>,
    ) -> Result<Playlist> {
        self.put(
            &format!("playlists/{id}/entries/{entry}/values/"),
            &EntryValuesRequest { values },
        )
        .await
    }

    /// Plays a playlist, from the given entry or the first one.
    pub async fn play_playlist(&self, playlist_id: u64, entry_id: Option<u64>) -> Result<()> {
        let request = PlayRequest {
            playlist_id,
            entry_id,
        };
        self.post("program/play/", &request).await
    }

    pub async fn next_entry(&self) -> Result<()> {
        self.post("program/next/", &()).await
    }

    pub async fn previous_entry(&self) -> Result<()> {
        self.post("program/previous/", &()).await
    }

    /// Stays on the entry which plays, or goes on with the playlist.
    pub async fn pause_playlist(&self, paused: bool) -> Result<()> {
        let path = if paused {
            "program/pause/"
        } else {
            "program/continue/"
        };
        self.post(path, &()).await
    }

    pub async fn get_schedule(&self) -> Result<Schedule> {
        self.get("schedule/").await
    }

    /// Fails with [`GatewayError::Stale`] if the schedule has a newer revision.
    pub async fn replace_schedule(&self, request: &ReplaceScheduleRequest) -> Result<Schedule> {
        self.put("schedule/", request)
            .await
            .map_err(GatewayError::or_stale)
    }

    pub async fn follow_schedule(&self, followed: bool) -> Result<()> {
        self.post("schedule/follow/", &FollowScheduleRequest { followed })
            .await
    }

    /// Ends what was changed by hand.
    pub async fn return_to_schedule(&self) -> Result<()> {
        self.post("schedule/return/", &()).await
    }

    /// When the rules given, or the stored ones, play in the next days, and what is wrong with them.
    pub async fn preview_schedule(
        &self,
        request: &PreviewScheduleRequest,
    ) -> Result<SchedulePreview> {
        self.post("schedule/preview/", request).await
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
    async fn failing_to_save_is_reported() {
        let url = answer_once("412 Precondition Failed", r#"{"error": "playing: none"}"#).await;
        let error = RustmasApiClient::new(url)
            .save_params("animation".to_owned())
            .await
            .unwrap_err();
        assert!(error.is_not_playing(), "{error:?}");
    }

    #[tokio::test]
    async fn a_stale_playlist_is_told_apart() {
        let url = answer_once("412 Precondition Failed", r#"{"error": "changed"}"#).await;
        let request = ReplacePlaylistRequest {
            revision: 1,
            name: "Evening".into(),
            shuffle: false,
            entries: vec![],
        };
        let error = RustmasApiClient::new(url)
            .replace_playlist(1, &request)
            .await
            .unwrap_err();
        assert!(error.is_stale(), "{error:?}");
    }

    #[test]
    fn websockets_are_encrypted_like_the_page() {
        for (api, state) in [
            ("http://tree.local/api/", "ws://tree.local/api/state/"),
            ("https://tree.local/api/", "wss://tree.local/api/state/"),
        ] {
            let client = RustmasApiClient::new(Url::parse(api).unwrap());
            assert_eq!(client.state().as_str(), state);
        }
    }

    #[tokio::test]
    async fn other_errors_are_not_conflicts() {
        let url = answer_once("500 Internal Server Error", r#"{"error": "broken"}"#).await;
        let error = RustmasApiClient::new(url).turn_off().await.unwrap_err();
        assert!(!error.is_conflict(), "{error:?}");
    }
}
