//! Fluent messages for the WebUI and the animations: choosing a language, formatting messages
//! with a fallback to English, and (feature `check`) checking `.ftl` files in tests.
//!
//! A [`Catalog`] is the `.ftl` sources of a program, one per language, with English
//! ([`DEFAULT_LOCALE`]) among them. Animations ship translations of their own, without English,
//! whose message names are given by [`plugin`].

#[cfg(feature = "check")]
pub mod check;
pub mod plugin;

use std::{fmt, sync::Arc};

pub use fluent_bundle::FluentValue;
use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use unic_langid::LanguageIdentifier;

/// The default and fallback language.
pub const DEFAULT_LOCALE: &str = "en";

/// The `.ftl` sources of a program: `(language, source)`, one of them [`DEFAULT_LOCALE`].
pub type Catalog = &'static [(&'static str, &'static str)];

/// Normalizes BCP 47 or POSIX language tags (`"pl-PL"`, `"pl_PL.UTF-8"`, `"de_DE@euro"`),
/// ignoring `"C"` and `"POSIX"`.
fn parse_tag(tag: &str) -> Option<LanguageIdentifier> {
    let trimmed = tag.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("c")
        || trimmed.eq_ignore_ascii_case("posix")
        || trimmed.starts_with("C.")
        || trimmed.starts_with("c.")
    {
        return None;
    }
    let without_encoding = trimmed.split(['.', '@']).next()?;
    without_encoding.replace('_', "-").parse().ok()
}

/// The language of `available` that best matches the preferred ones (`requested`, in order),
/// if any matches: `pl-PL` matches `pl`, `en` does not match `pl`.
pub fn best_match<R: AsRef<str>, A: AsRef<str>>(
    requested: impl IntoIterator<Item = R>,
    available: &[A],
) -> Option<&str> {
    let requested: Vec<LanguageIdentifier> = requested
        .into_iter()
        .filter_map(|tag| parse_tag(tag.as_ref()))
        .collect();
    let parsed: Vec<(LanguageIdentifier, &str)> = available
        .iter()
        .filter_map(|code| Some((code.as_ref().parse().ok()?, code.as_ref())))
        .collect();
    let ids: Vec<LanguageIdentifier> = parsed.iter().map(|(id, _)| id.clone()).collect();
    let chosen = negotiate_languages(&requested, &ids, None, NegotiationStrategy::Lookup);
    let chosen = chosen.first()?;
    parsed
        .iter()
        .find(|(id, _)| id == *chosen)
        .map(|(_, code)| *code)
}

/// A language of a [`Catalog`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Locale(String);

impl Locale {
    /// The language of `catalog` that best matches the preferred ones (BCP 47 or POSIX tags, in
    /// order), or [`DEFAULT_LOCALE`].
    pub fn negotiate<S: AsRef<str>>(
        catalog: Catalog,
        requested: impl IntoIterator<Item = S>,
    ) -> Self {
        let available: Vec<&str> = catalog.iter().map(|(code, _)| *code).collect();
        Self(
            best_match(requested, &available)
                .unwrap_or(DEFAULT_LOCALE)
                .to_owned(),
        )
    }

    /// The BCP 47 tag, for `<html lang>` and for asking for translations.
    pub fn code(&self) -> &str {
        &self.0
    }
}

impl Default for Locale {
    fn default() -> Self {
        Self(DEFAULT_LOCALE.to_owned())
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The messages of one `.ftl` source in one language.
pub struct Messages(FluentBundle<FluentResource>);

impl Messages {
    /// Parses `source`. What does not parse is left out (the checks report it).
    pub fn new(locale: &str, source: &str) -> Self {
        let langid: LanguageIdentifier = locale.parse().unwrap_or_default();
        let mut bundle = FluentBundle::new_concurrent(vec![langid]);
        // No invisible Unicode isolation marks around the arguments.
        bundle.set_use_isolating(false);
        let resource =
            FluentResource::try_new(source.to_owned()).unwrap_or_else(|(partial, _)| partial);
        // Duplicate names keep the first one; the checks report them.
        let _ = bundle.add_resource(resource);
        Self(bundle)
    }

    /// The message `id` formatted with `args`, if there is one with a value.
    pub fn get(&self, id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        let pattern = self.0.get_message(id)?.value()?;
        let mut errors = Vec::new();
        Some(
            self.0
                .format_pattern(pattern, args, &mut errors)
                .into_owned(),
        )
    }

    /// The attribute `attribute` of the message `id` (`.description`), if there is one.
    pub fn attribute(&self, id: &str, attribute: &str) -> Option<String> {
        let pattern = self.0.get_message(id)?.get_attribute(attribute)?.value();
        let mut errors = Vec::new();
        Some(
            self.0
                .format_pattern(pattern, None, &mut errors)
                .into_owned(),
        )
    }
}

impl fmt::Debug for Messages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Messages")
            .field(&self.0.locales.first())
            .finish()
    }
}

/// Builds Fluent arguments from name–value pairs.
pub fn args<'a>(pairs: &[(&'a str, FluentValue<'a>)]) -> FluentArgs<'a> {
    let mut args = FluentArgs::with_capacity(pairs.len());
    for (name, value) in pairs {
        args.set(*name, value.clone());
    }
    args
}

struct Inner {
    locale: Locale,
    primary: Messages,
    fallback: Option<Messages>,
}

/// The messages of a [`Catalog`] in one language, falling back to English message by message.
/// Cheap to clone; equal when of the same language.
#[derive(Clone)]
pub struct Translator(Arc<Inner>);

impl Translator {
    /// The messages of `catalog` in `locale` (or in English if it has no such language).
    pub fn new(catalog: Catalog, locale: &Locale) -> Self {
        let source = |code: &str| catalog.iter().find(|(c, _)| *c == code).map(|(_, s)| *s);
        let (locale, primary) = match source(locale.code()) {
            Some(source) => (locale.clone(), source),
            None => (
                Locale::default(),
                source(DEFAULT_LOCALE).unwrap_or_default(),
            ),
        };
        let fallback = (locale.code() != DEFAULT_LOCALE)
            .then(|| Messages::new(DEFAULT_LOCALE, source(DEFAULT_LOCALE).unwrap_or_default()));
        Self(Arc::new(Inner {
            primary: Messages::new(locale.code(), primary),
            fallback,
            locale,
        }))
    }

    pub fn locale(&self) -> &Locale {
        &self.0.locale
    }

    /// The message `id`, or `id` itself if there is none.
    pub fn t(&self, id: &str) -> String {
        self.get(id, None).unwrap_or_else(|| id.to_owned())
    }

    /// The message `id` with named arguments, or `id` itself if there is none.
    pub fn t_args(&self, id: &str, pairs: &[(&str, FluentValue<'_>)]) -> String {
        self.get(id, Some(&args(pairs)))
            .unwrap_or_else(|| id.to_owned())
    }

    /// The message `id`, if this language or English has it.
    pub fn get(&self, id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        self.0
            .primary
            .get(id, args)
            .or_else(|| self.0.fallback.as_ref()?.get(id, args))
    }

    /// An attribute of the message `id`, if this language or English has it.
    pub fn attribute(&self, id: &str, attribute: &str) -> Option<String> {
        self.0
            .primary
            .attribute(id, attribute)
            .or_else(|| self.0.fallback.as_ref()?.attribute(id, attribute))
    }
}

impl PartialEq for Translator {
    fn eq(&self, other: &Self) -> bool {
        self.0.locale == other.0.locale
    }
}

impl Eq for Translator {}

impl fmt::Debug for Translator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Translator").field(&self.0.locale).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: Catalog = &[
        (
            "en",
            "hello = Hello\nlights = { $count ->\n [one] one light\n *[other] { $count } lights\n}\nonly-en = English\n    .hint = A hint\n",
        ),
        (
            "pl",
            "hello = Cześć\nlights = { $count ->\n [one] jedna lampka\n [few] { $count } lampki\n *[many] { $count } lampek\n}\n",
        ),
    ];

    #[test]
    fn negotiates_a_language_of_the_catalog() {
        let code = |requested: &[&str]| Locale::negotiate(CATALOG, requested).code().to_owned();
        assert_eq!(code(&["pl-PL", "en-US"]), "pl");
        assert_eq!(code(&["PL_pl.UTF-8"]), "pl");
        assert_eq!(code(&["de-DE", "pl"]), "pl");
        assert_eq!(code(&["en-GB", "pl"]), "en");
        assert_eq!(code(&["de", "fr"]), "en");
        assert_eq!(code(&[]), "en");
        assert_eq!(code(&["C", "POSIX"]), "en");
    }

    #[test]
    fn best_match_has_no_default() {
        assert_eq!(best_match(["pl-PL"], &["de", "pl"]), Some("pl"));
        assert_eq!(best_match(["en"], &["de", "pl"]), None);
        assert_eq!(best_match(["pl"], &[] as &[&str]), None);
    }

    #[test]
    fn formats_plurals_and_falls_back_to_english() {
        let pl = Translator::new(CATALOG, &Locale::negotiate(CATALOG, ["pl"]));
        assert_eq!(pl.t("hello"), "Cześć");
        let lights = |n: usize| pl.t_args("lights", &[("count", n.into())]);
        assert_eq!(lights(1), "jedna lampka");
        assert_eq!(lights(3), "3 lampki");
        assert_eq!(lights(12), "12 lampek");
        assert_eq!(lights(22), "22 lampki");
        assert_eq!(pl.t("only-en"), "English");
        assert_eq!(pl.attribute("only-en", "hint").as_deref(), Some("A hint"));
        assert_eq!(pl.t("missing"), "missing");
        assert_eq!(pl.get("missing", None), None);
    }

    #[test]
    fn an_unknown_language_is_english() {
        let t = Translator::new(CATALOG, &Locale("de".to_owned()));
        assert_eq!(t.locale().code(), "en");
        assert_eq!(t.t("hello"), "Hello");
    }
}
