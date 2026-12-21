mod animations;
mod camera_bar;
mod controls;
mod edits;
mod home;
mod i18n;
mod icons;
mod live;
mod notify;
mod parameters;
mod scene;
mod settings;
mod state;
mod window;

use std::error::Error;

use home::Home;
use i18n::Language;
use notify::Notifications;
use rustmas_webapi_client::RustmasApiClient;
use url::Url;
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
    #[not_found]
    #[at("/404")]
    NotFound,
}

fn create_api() -> RustmasApiClient {
    let api_url = if cfg!(feature = "local") {
        Url::parse("http://127.0.0.1:8081").unwrap()
    } else if let Some(url) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.base_uri().ok().flatten())
    {
        // The base of the app (see index.html), not the current page, which can be any route.
        Url::parse(&url).and_then(|u| u.join("api/")).unwrap()
    } else {
        Url::parse("http://127.0.0.1:8081").unwrap()
    };
    RustmasApiClient::new(api_url)
}

#[yew::function_component(App)]
pub fn app() -> Html {
    let api = yew::use_memo((), |_| create_api());

    html! {
        <ContextProvider<RustmasApiClient> context={(*api).clone()}>
            <Language>
                <BrowserRouter>
                    <div class="app">
                        <Notifications>
                            <Switch<Route> render={switch} />
                        </Notifications>
                    </div>
                </BrowserRouter>
            </Language>
        </ContextProvider<RustmasApiClient>>
    }
}

/// Every route renders the same page, so that the scene keeps running.
fn switch(route: Route) -> Html {
    match route {
        Route::Home => html! { <Home settings={None::<String>} /> },
        Route::SettingsMain => html! { <Home settings={Some("events".to_owned())} /> },
        Route::Settings { section } if settings::SECTIONS.iter().any(|(id, _)| *id == section) => {
            html! { <Home settings={Some(section)} /> }
        }
        Route::Settings { .. } | Route::NotFound => html! { <Redirect<Route> to={Route::Home} /> },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    wasm_logger::init(wasm_logger::Config::new(log::Level::Error));
    yew::Renderer::<App>::new().render();

    Ok(())
}
