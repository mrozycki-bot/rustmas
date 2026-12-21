//! The language of the page, its messages (`locales/*.ftl`), and the translations of the
//! animations, which the backend reads from their `.crab` files.
//!
//! An animation's name, parameters, options and triggers are looked up in its own translations,
//! then in the WebUI's messages (for the parameters every animation gets from `animation-utils`),
//! and are otherwise left as the plugin gives them, in English.

use std::{collections::HashMap, rc::Rc};

use animation_api::schema::{ConfigurationSchema, EnumOption, ParameterSchema, ValueSchema};
use rustmas_i18n::{Locale, Messages, plugin};
use rustmas_webapi_client::{Animation, AnimationTranslationsResponse, Configuration};
use wasm_bindgen::{JsCast, closure::Closure};
use yew::{Callback, ContextProvider, Html, Properties, html};

pub use rustmas_i18n::Translator;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

const STORAGE_KEY: &str = "rustmas.language";

/// The languages the browser prefers, in order.
fn browser_languages() -> Vec<String> {
    let Some(navigator) = web_sys::window().map(|w| w.navigator()) else {
        return Vec::new();
    };
    let languages: Vec<String> = navigator
        .languages()
        .iter()
        .filter_map(|l| l.as_string())
        .collect();
    if languages.is_empty() {
        navigator.language().into_iter().collect()
    } else {
        languages
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

/// The language chosen in the settings, if not the browser's.
fn stored_choice() -> Option<String> {
    storage()?.get_item(STORAGE_KEY).ok().flatten()
}

fn store_choice(choice: Option<&str>) {
    if let Some(storage) = storage() {
        let _ = match choice {
            Some(code) => storage.set_item(STORAGE_KEY, code),
            None => storage.remove_item(STORAGE_KEY),
        };
    }
}

/// The language of the page: the one chosen, or the browser's.
fn resolve(choice: Option<&str>) -> Locale {
    match choice {
        Some(code) => Locale::negotiate(CATALOG, [code]),
        None => Locale::negotiate(CATALOG, browser_languages()),
    }
}

/// The languages of the WebUI: code and name (in that language).
pub fn languages() -> Vec<(&'static str, String)> {
    CATALOG
        .iter()
        .map(|(code, _)| {
            let t = Translator::new(CATALOG, &Locale::negotiate(CATALOG, [*code]));
            (*code, t.t("language-name"))
        })
        .collect()
}

/// The language that would be used without a choice of the user's.
pub fn browser_locale() -> Locale {
    resolve(None)
}

/// The choice of language in the settings: `None` follows the browser.
#[derive(Clone, PartialEq)]
pub struct LanguageChoice {
    pub choice: Option<String>,
    pub set: Callback<Option<String>>,
}

#[derive(Properties, PartialEq)]
pub struct LanguageProps {
    pub children: Html,
}

/// Provides a [`Translator`] and a [`LanguageChoice`] to its children, and keeps `<html lang>`
/// in step.
#[yew::function_component(Language)]
pub fn language(props: &LanguageProps) -> Html {
    let choice = yew::use_state(stored_choice);
    let translator = yew::use_state(|| Translator::new(CATALOG, &resolve(choice.as_deref())));

    // A new choice, or a new language of the browser while following it.
    let update = {
        let translator = translator.clone();
        move |choice: Option<&str>| {
            let locale = resolve(choice);
            if *translator.locale() != locale {
                translator.set(Translator::new(CATALOG, &locale));
            }
        }
    };

    yew::use_effect_with((*choice).clone(), {
        let update = update.clone();
        move |choice| {
            update(choice.as_deref());
            let following = choice.is_none();
            let listener = following
                .then(web_sys::window)
                .flatten()
                .and_then(|window| {
                    let closure = Closure::<dyn Fn()>::new(move || update(None));
                    window
                        .add_event_listener_with_callback(
                            "languagechange",
                            closure.as_ref().unchecked_ref(),
                        )
                        .ok()
                        .map(|()| (window, closure))
                });
            move || {
                if let Some((window, closure)) = listener {
                    let _ = window.remove_event_listener_with_callback(
                        "languagechange",
                        closure.as_ref().unchecked_ref(),
                    );
                }
            }
        }
    });

    yew::use_effect_with(translator.locale().clone(), |locale| {
        if let Some(root) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let _ = root.set_attribute("lang", locale.code());
        }
    });

    let setting = LanguageChoice {
        choice: (*choice).clone(),
        set: {
            let choice = choice.clone();
            Callback::from(move |new: Option<String>| {
                store_choice(new.as_deref());
                choice.set(new);
            })
        },
    };

    html! {
        <ContextProvider<Translator> context={(*translator).clone()}>
            <ContextProvider<LanguageChoice> context={setting}>
                { props.children.clone() }
            </ContextProvider<LanguageChoice>>
        </ContextProvider<Translator>>
    }
}

/// The messages of the page.
#[yew::hook]
pub fn use_t() -> Translator {
    yew::use_context::<Translator>().expect("a translator to be provided")
}

#[yew::hook]
pub fn use_language_choice() -> LanguageChoice {
    yew::use_context::<LanguageChoice>().expect("a language choice to be provided")
}

/// The translations of the animations into the language of the page.
#[derive(Clone, Default)]
pub struct AnimationTexts(Rc<HashMap<String, Messages>>);

impl PartialEq for AnimationTexts {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl AnimationTexts {
    pub fn new(response: AnimationTranslationsResponse) -> Self {
        Self(Rc::new(
            response
                .animations
                .into_iter()
                .map(|(id, t)| (id, Messages::new(&t.language, &t.source)))
                .collect(),
        ))
    }

    /// The name of the animation `id`, or `name` if it has no translation.
    pub fn name(&self, id: &str, name: &str) -> String {
        self.0
            .get(id)
            .and_then(|m| m.get(plugin::NAME, None))
            .unwrap_or_else(|| name.to_owned())
    }

    /// The animation with its name translated.
    pub fn animation(&self, animation: &Animation) -> Animation {
        Animation {
            name: self.name(&animation.id, &animation.name),
            ..animation.clone()
        }
    }

    /// The configuration of an animation with the names and descriptions of its parameters,
    /// options and triggers translated.
    pub fn configuration(&self, t: &Translator, config: &Configuration) -> Configuration {
        let messages = self.0.get(&config.id);
        let lookup = Lookup {
            name: &|key| {
                messages
                    .and_then(|m| m.get(key, None))
                    .or_else(|| t.get(key, None))
            },
            description: &|key| {
                messages
                    .and_then(|m| m.attribute(key, plugin::DESCRIPTION))
                    .or_else(|| t.attribute(key, plugin::DESCRIPTION))
            },
        };
        Configuration {
            name: self.name(&config.id, &config.name),
            schema: ConfigurationSchema {
                parameters: config
                    .schema
                    .parameters
                    .iter()
                    .map(|p| lookup.parameter(p, ""))
                    .collect(),
                custom_triggers: config
                    .schema
                    .custom_triggers
                    .iter()
                    .map(|o| lookup.option(o, &plugin::trigger(&o.value)))
                    .collect(),
            },
            ..config.clone()
        }
    }
}

/// An event source with its name and parameters translated by the WebUI's messages
/// (`events-<source>`, `events-<source>-param-…`).
pub fn event_source(t: &Translator, config: &Configuration) -> Configuration {
    let prefix = format!("events-{}-", config.id);
    let lookup = Lookup {
        name: &|key| t.get(key, None),
        description: &|key| t.attribute(key, plugin::DESCRIPTION),
    };
    Configuration {
        name: t
            .get(&format!("events-{}", config.id), None)
            .unwrap_or_else(|| config.name.clone()),
        schema: ConfigurationSchema {
            parameters: config
                .schema
                .parameters
                .iter()
                .map(|p| lookup.parameter(p, &prefix))
                .collect(),
            custom_triggers: config.schema.custom_triggers.clone(),
        },
        ..config.clone()
    }
}

/// Where translations are looked up: the name and the description of a message.
struct Lookup<'a> {
    name: &'a dyn Fn(&str) -> Option<String>,
    description: &'a dyn Fn(&str) -> Option<String>,
}

impl Lookup<'_> {
    /// `name` and `description` replaced where the message `key` has them.
    fn texts(
        &self,
        key: &str,
        name: &str,
        description: &Option<String>,
    ) -> (String, Option<String>) {
        match (self.name)(key) {
            Some(translated) => (
                translated,
                (self.description)(key).or_else(|| description.clone()),
            ),
            None => (name.to_owned(), description.clone()),
        }
    }

    fn option(&self, option: &EnumOption, key: &str) -> EnumOption {
        let (name, description) = self.texts(key, &option.name, &option.description);
        EnumOption {
            name,
            description,
            value: option.value.clone(),
        }
    }

    /// The parameter, with `prefix` before the names of its messages.
    fn parameter(&self, parameter: &ParameterSchema, prefix: &str) -> ParameterSchema {
        let key = format!("{prefix}{}", plugin::parameter(&parameter.id));
        let (name, description) = self.texts(&key, &parameter.name, &parameter.description);
        let value = match &parameter.value {
            ValueSchema::Enum { values } => ValueSchema::Enum {
                values: values
                    .iter()
                    .map(|o| {
                        let key = format!("{prefix}{}", plugin::option(&parameter.id, &o.value));
                        self.option(o, &key)
                    })
                    .collect(),
            },
            other => other.clone(),
        };
        ParameterSchema {
            id: parameter.id.clone(),
            name,
            description,
            value,
        }
    }
}
