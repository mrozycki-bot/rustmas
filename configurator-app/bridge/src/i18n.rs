//! Fluent-based localization shared between the native core and the web view.
//!
//! Supported locales are discovered at build time from `configurator-app/locales/*.ftl`. Adding a
//! new language requires only adding a `<bcp47>.ftl` file there; no Rust code needs to change.

use std::{fmt, sync::Arc};

pub use fluent_bundle::FluentValue;
use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The default and fallback locale.
pub const DEFAULT_LOCALE: &str = "en";

/// A negotiated BCP 47 locale identifier matching one of the bundled `.ftl` files.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Locale(String);

impl Default for Locale {
    fn default() -> Self {
        Self(DEFAULT_LOCALE.to_owned())
    }
}

impl Locale {
    /// Negotiates the best bundled locale for the OS preferred language list (BCP 47 or POSIX
    /// tags, e.g. `"pl-PL"`, `"en_US.UTF-8"`). Falls back to [`DEFAULT_LOCALE`].
    pub fn negotiate<S: AsRef<str>>(requested: impl IntoIterator<Item = S>) -> Self {
        let requested_ids: Vec<LanguageIdentifier> = requested
            .into_iter()
            .filter_map(|tag| parse_tag(tag.as_ref()))
            .collect();
        let available_ids: Vec<LanguageIdentifier> = LOCALES
            .iter()
            .filter_map(|(id, _)| id.parse().ok())
            .collect();
        let default_id: LanguageIdentifier = DEFAULT_LOCALE
            .parse()
            .expect("default locale is a valid language identifier");
        let chosen = negotiate_languages(
            &requested_ids,
            &available_ids,
            Some(&default_id),
            NegotiationStrategy::Lookup,
        );
        let code = chosen
            .first()
            .and_then(|matched| {
                LOCALES
                    .iter()
                    .find(|(id, _)| {
                        id.parse::<LanguageIdentifier>().ok().as_ref() == Some(*matched)
                    })
                    .map(|(id, _)| (*id).to_owned())
            })
            .unwrap_or_else(|| DEFAULT_LOCALE.to_owned());
        Self(code)
    }

    /// Creates a locale from a known bundled code, falling back via [`Self::negotiate`] if needed.
    pub fn from_code(code: &str) -> Self {
        Self::negotiate([code])
    }

    /// BCP 47 tag for `<html lang="...">`.
    pub fn code(&self) -> &str {
        &self.0
    }
}

/// Normalizes BCP 47 or POSIX locale strings (`"pl_PL.UTF-8"`, `"de_DE@euro"`) into a
/// [`LanguageIdentifier`], ignoring `"C"` / `"POSIX"`.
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
    let bcp47 = without_encoding.replace('_', "-");
    bcp47.parse().ok()
}

fn build_bundle(code: &str) -> FluentBundle<FluentResource> {
    let langid: LanguageIdentifier = code
        .parse()
        .unwrap_or_else(|_| DEFAULT_LOCALE.parse().expect("valid default langid"));
    let mut bundle = FluentBundle::new_concurrent(vec![langid]);
    // Avoid invisible Unicode BiDi isolate characters around interpolated values.
    bundle.set_use_isolating(false);
    if let Some((_, source)) = LOCALES.iter().find(|(id, _)| *id == code) {
        let resource =
            FluentResource::try_new((*source).to_owned()).unwrap_or_else(|(partial, _)| partial);
        let _ = bundle.add_resource(resource);
    }
    bundle
}

struct Inner {
    locale: Locale,
    primary: FluentBundle<FluentResource>,
    fallback: Option<FluentBundle<FluentResource>>,
}

/// Thread-safe, cheaply cloneable Fluent message formatter with automatic fallback to English.
#[derive(Clone)]
pub struct Translator(Arc<Inner>);

impl Default for Translator {
    fn default() -> Self {
        Self::new(&Locale::default())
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

impl Translator {
    /// Creates a translator for `locale` (with automatic per-key fallback to English).
    pub fn new(locale: &Locale) -> Self {
        let negotiated = Locale::from_code(locale.code());
        let primary = build_bundle(negotiated.code());
        let fallback = if negotiated.code() == DEFAULT_LOCALE {
            None
        } else {
            Some(build_bundle(DEFAULT_LOCALE))
        };
        Self(Arc::new(Inner {
            locale: negotiated,
            primary,
            fallback,
        }))
    }

    pub fn locale(&self) -> &Locale {
        &self.0.locale
    }

    /// Formats a message with no arguments.
    pub fn t(&self, id: &str) -> String {
        self.format(id, None)
    }

    /// Formats a message with named arguments.
    pub fn t_args(&self, id: &str, args: &[(&str, FluentValue<'_>)]) -> String {
        let mut fluent_args = FluentArgs::with_capacity(args.len());
        for (name, value) in args {
            fluent_args.set(*name, value.clone());
        }
        self.format(id, Some(&fluent_args))
    }

    fn format(&self, id: &str, args: Option<&FluentArgs<'_>>) -> String {
        if let Some(text) = format_in(&self.0.primary, id, args) {
            return text;
        }
        if let Some(fallback) = &self.0.fallback
            && let Some(text) = format_in(fallback, id, args)
        {
            return text;
        }
        id.to_owned()
    }
}

fn format_in(
    bundle: &FluentBundle<FluentResource>,
    id: &str,
    args: Option<&FluentArgs<'_>>,
) -> Option<String> {
    let message = bundle.get_message(id)?;
    let pattern = message.value()?;
    let mut errors = Vec::new();
    let value = bundle.format_pattern(pattern, args, &mut errors);
    Some(value.into_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use fluent_syntax::ast;

    use super::*;

    fn collect_variables(pattern: &ast::Pattern<&str>, vars: &mut BTreeSet<String>) {
        for element in &pattern.elements {
            if let ast::PatternElement::Placeable { expression } = element {
                collect_expr_variables(expression, vars);
            }
        }
    }

    fn collect_expr_variables(expr: &ast::Expression<&str>, vars: &mut BTreeSet<String>) {
        match expr {
            ast::Expression::Inline(inline) => collect_inline_variables(inline, vars),
            ast::Expression::Select { selector, variants } => {
                collect_inline_variables(selector, vars);
                for variant in variants {
                    collect_variables(&variant.value, vars);
                }
            }
        }
    }

    fn collect_inline_variables(inline: &ast::InlineExpression<&str>, vars: &mut BTreeSet<String>) {
        match inline {
            ast::InlineExpression::VariableReference { id } => {
                vars.insert(id.name.to_owned());
            }
            ast::InlineExpression::FunctionReference { arguments, .. }
            | ast::InlineExpression::TermReference {
                arguments: Some(arguments),
                ..
            } => {
                for arg in &arguments.positional {
                    collect_inline_variables(arg, vars);
                }
                for named in &arguments.named {
                    collect_inline_variables(&named.value, vars);
                }
            }
            ast::InlineExpression::Placeable { expression } => {
                collect_expr_variables(expression, vars);
            }
            _ => {}
        }
    }

    fn message_signatures(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let resource = FluentResource::try_new(source.to_owned())
            .unwrap_or_else(|(_, errors)| panic!("FTL parse errors: {errors:?}"));
        let mut map = BTreeMap::new();
        for entry in resource.entries() {
            if let ast::Entry::Message(msg) = entry {
                let mut vars = BTreeSet::new();
                if let Some(pattern) = &msg.value {
                    collect_variables(pattern, &mut vars);
                }
                assert!(
                    map.insert(msg.id.name.to_owned(), vars).is_none(),
                    "duplicate message ID: {}",
                    msg.id.name
                );
            }
        }
        map
    }

    #[test]
    fn negotiates_first_supported_locale() {
        assert_eq!(Locale::negotiate(["pl-PL", "en-US"]).code(), "pl");
        assert_eq!(Locale::negotiate(["pl"]).code(), "pl");
        assert_eq!(Locale::negotiate(["PL_pl.UTF-8"]).code(), "pl");
        assert_eq!(Locale::negotiate(["de-DE", "pl-PL", "en-US"]).code(), "pl");
        assert_eq!(Locale::negotiate(["en-US", "pl-PL"]).code(), "en");
        assert_eq!(Locale::negotiate(["de-DE", "fr-FR"]).code(), "en");
        assert_eq!(Locale::negotiate(Vec::<&str>::new()).code(), "en");
        assert_eq!(Locale::negotiate(["C", "POSIX"]).code(), "en");
    }

    #[test]
    fn all_locale_files_parse_and_match_default_keys() {
        assert!(
            LOCALES.iter().any(|(id, _)| *id == DEFAULT_LOCALE),
            "default locale {DEFAULT_LOCALE} must exist"
        );
        let en_source = LOCALES
            .iter()
            .find(|(id, _)| *id == DEFAULT_LOCALE)
            .unwrap()
            .1;
        let en_messages = message_signatures(en_source);

        for (code, source) in LOCALES {
            code.parse::<LanguageIdentifier>()
                .unwrap_or_else(|e| panic!("invalid locale filename {code:?}: {e}"));
            let messages = message_signatures(source);

            let missing: Vec<_> = en_messages
                .keys()
                .filter(|k| !messages.contains_key(*k))
                .collect();
            assert!(
                missing.is_empty(),
                "locale {code} is missing keys: {missing:?}"
            );

            let extra: Vec<_> = messages
                .keys()
                .filter(|k| !en_messages.contains_key(*k))
                .collect();
            assert!(
                extra.is_empty(),
                "locale {code} has unknown keys not in {DEFAULT_LOCALE}: {extra:?}"
            );

            // Every variable used in a translation must be a valid variable provided by the caller
            // (English defines the base set, plus optional `$count` for plural-sensitive messages).
            for (id, vars) in &messages {
                let en_vars = &en_messages[id];
                let unexpected: Vec<_> = vars
                    .iter()
                    .filter(|v| !en_vars.contains(*v) && v.as_str() != "count")
                    .collect();
                assert!(
                    unexpected.is_empty(),
                    "locale {code} message {id:?} references unknown variables {unexpected:?} \
                     (expected subset of {en_vars:?})"
                );
            }
        }
    }

    #[test]
    fn cldr_plurals_work_in_polish_without_rust_plural_logic() {
        let pl = Translator::new(&Locale::from_code("pl"));
        assert_eq!(
            pl.t_args(
                "result-positions-summary",
                &[("found", 1usize.into()), ("missing", 0usize.into())]
            ),
            "1 lampka ma pozycję, 0 nie ma żadnej."
        );
        assert_eq!(
            pl.t_args(
                "result-positions-summary",
                &[("found", 3usize.into()), ("missing", 2usize.into())]
            ),
            "3 lampki mają pozycję, 2 nie mają żadnej."
        );
        assert_eq!(
            pl.t_args(
                "result-positions-summary",
                &[("found", 12usize.into()), ("missing", 14usize.into())]
            ),
            "12 lampek ma pozycję, 14 nie ma żadnej."
        );
        assert_eq!(
            pl.t_args(
                "result-positions-summary",
                &[("found", 22usize.into()), ("missing", 1usize.into())]
            ),
            "22 lampki mają pozycję, 1 nie ma żadnej."
        );
    }
}
