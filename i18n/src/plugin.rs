//! The names of the messages in the translations of an animation: `locales/<language>.ftl` in its
//! directory, which `crabwrap` puts into the `.crab` file. English stays in the plugin's code
//! (the manifest's `display_name` and the names given in `#[schema_field]` and
//! `#[schema_variant]`): a message that is missing shows that text.
//!
//! ```ftl
//! animation-name = Tęczowy kabel
//! param-density = Gęstość
//!     .description = Ile tęcz mieści się na lampkach
//! param-mode-Fast = Szybko
//! trigger-Explode = Wybuch
//! ```

/// The name of the animation.
pub const NAME: &str = "animation-name";

/// The attribute with the description of a parameter, an option or a trigger.
pub const DESCRIPTION: &str = "description";

/// The name of the parameter `id` (the field of the parameters' struct).
pub fn parameter(id: &str) -> String {
    format!("param-{id}")
}

/// The name of the option `value` (the enum variant) of the parameter `parameter`.
pub fn option(parameter: &str, value: &str) -> String {
    format!("param-{parameter}-{value}")
}

/// The name of the custom trigger `value` (the enum variant).
pub fn trigger(value: &str) -> String {
    format!("trigger-{value}")
}
