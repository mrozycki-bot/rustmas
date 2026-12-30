mod animations;
mod camera_bar;
mod capture_settings;
mod controls;
mod edits;
mod home;
mod i18n;
mod icons;
mod live;
mod notify;
mod parameters;
mod playlist_edits;
mod playlists;
mod scene;
mod schedule;
mod settings;
mod state;
mod transport;
mod window;

use std::error::Error;

use capture_settings::CaptureApi;
use home::Home;
use i18n::Language;
use notify::Notifications;
use rustmas_webapi_client::{RustmasApiClient, capture::CaptureClient};
use settings::Page;
use url::Url;
use webapi_model::capture::CaptureView;
use yew::prelude::*;
use yew_router::{BrowserRouter, Routable, Switch, prelude::Redirect};

#[derive(Debug, Clone, PartialEq, Routable)]
enum Route {
    #[at("/")]
    Home,
    #[at("/settings")]
    SettingsMain,
    #[at("/settings/:section")]
    Settings { section: String },
    #[at("/settings/captures/:id")]
    Capture { id: String },
    #[at("/settings/captures/:id/:view")]
    CaptureView { id: String, view: String },
    #[at("/settings/captures/:id/:view/trunk")]
    CaptureTrunk { id: String, view: String },
    #[not_found]
    #[at("/404")]
    NotFound,
}

impl Route {
    /// A view of a capture: its detections, or the trunk of the tree.
    fn view(id: &str, view: CaptureView, trunk: bool) -> Self {
        let (id, view) = (id.to_owned(), view.name().to_owned());
        match trunk {
            true => Route::CaptureTrunk { id, view },
            false => Route::CaptureView { id, view },
        }
    }
}

fn api_url() -> Url {
    if cfg!(feature = "local") {
        Url::parse("http://127.0.0.1:8081").unwrap()
    } else if let Some(url) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.base_uri().ok().flatten())
    {
        // The base of the app (see index.html), not the current page, which can be any route.
        Url::parse(&url).and_then(|u| u.join("api/")).unwrap()
    } else {
        Url::parse("http://127.0.0.1:8081").unwrap()
    }
}

#[yew::function_component(App)]
pub fn app() -> Html {
    let api = yew::use_memo((), |_| RustmasApiClient::new(api_url()));
    let capture_api = yew::use_memo((), |_| {
        CaptureApi::new(CaptureClient::new(api_url()).expect("a client"))
    });

    html! {
        <ContextProvider<RustmasApiClient> context={(*api).clone()}>
            <ContextProvider<CaptureApi> context={(*capture_api).clone()}>
            <Language>
                <BrowserRouter>
                    <div class="app">
                        <Notifications>
                            <Switch<Route> render={switch} />
                        </Notifications>
                    </div>
                </BrowserRouter>
            </Language>
            </ContextProvider<CaptureApi>>
        </ContextProvider<RustmasApiClient>>
    }
}

/// Every route renders the same page, so that the scene keeps running.
fn view_page(id: String, view: &str, trunk: bool) -> Html {
    let page = match CaptureView::from_name(view) {
        Some(view) => Page::View { id, view, trunk },
        None => Page::Capture(id),
    };
    html! { <Home settings={Some(page)} /> }
}

fn switch(route: Route) -> Html {
    match route {
        Route::Home => html! { <Home settings={None::<Page>} /> },
        Route::SettingsMain => html! { <Home settings={Some(Page::section("schedule"))} /> },
        Route::Settings { section } if settings::SECTIONS.iter().any(|(id, _)| *id == section) => {
            html! { <Home settings={Some(Page::Section(section))} /> }
        }
        Route::Capture { id } => html! { <Home settings={Some(Page::Capture(id))} /> },
        Route::CaptureView { id, view } => view_page(id, &view, false),
        Route::CaptureTrunk { id, view } => view_page(id, &view, true),
        Route::Settings { .. } | Route::NotFound => html! { <Redirect<Route> to={Route::Home} /> },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    wasm_logger::init(wasm_logger::Config::new(log::Level::Error));
    yew::Renderer::<App>::new().render();

    Ok(())
}
