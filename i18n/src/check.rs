//! Checks of `.ftl` files, for tests: every language of a catalog has the messages of English
//! with the same attributes and no other variables, and translations of animations use only the
//! names of [`crate::plugin`]. Each function returns the problems found, empty if none.

use std::collections::{BTreeMap, BTreeSet};

use fluent_syntax::{ast, parser};

use crate::{DEFAULT_LOCALE, plugin};

/// What a message is made of: the variables it uses and the names of its attributes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Signature {
    pub variables: BTreeSet<String>,
    pub attributes: BTreeSet<String>,
}

fn pattern_variables(pattern: &ast::Pattern<&str>, vars: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_variables(expression, vars);
        }
    }
}

fn expression_variables(expression: &ast::Expression<&str>, vars: &mut BTreeSet<String>) {
    match expression {
        ast::Expression::Inline(inline) => inline_variables(inline, vars),
        ast::Expression::Select { selector, variants } => {
            inline_variables(selector, vars);
            for variant in variants {
                pattern_variables(&variant.value, vars);
            }
        }
    }
}

fn inline_variables(inline: &ast::InlineExpression<&str>, vars: &mut BTreeSet<String>) {
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            vars.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. }
        | ast::InlineExpression::TermReference {
            arguments: Some(arguments),
            ..
        } => {
            for argument in &arguments.positional {
                inline_variables(argument, vars);
            }
            for named in &arguments.named {
                inline_variables(&named.value, vars);
            }
        }
        ast::InlineExpression::Placeable { expression } => expression_variables(expression, vars),
        _ => {}
    }
}

/// The messages of `source` (terms left out), or the problems: syntax errors, duplicates.
pub fn messages(source: &str) -> Result<BTreeMap<String, Signature>, Vec<String>> {
    let resource = parser::parse(source).map_err(|(_, errors)| {
        errors
            .iter()
            .map(|e| {
                let line = source[..e.pos.start.min(source.len())]
                    .lines()
                    .count()
                    .max(1);
                format!("line {line}: {:?}", e.kind)
            })
            .collect::<Vec<_>>()
    })?;
    let mut map = BTreeMap::new();
    let mut problems = Vec::new();
    for entry in &resource.body {
        if let ast::Entry::Message(message) = entry {
            let mut signature = Signature::default();
            if let Some(value) = &message.value {
                pattern_variables(value, &mut signature.variables);
            }
            for attribute in &message.attributes {
                pattern_variables(&attribute.value, &mut signature.variables);
                signature.attributes.insert(attribute.id.name.to_owned());
            }
            let name = message.id.name.to_owned();
            if message.value.is_none() {
                problems.push(format!("{name} has no value"));
            }
            if map.insert(name.clone(), signature).is_some() {
                problems.push(format!("{name} is there twice"));
            }
        }
    }
    if problems.is_empty() {
        Ok(map)
    } else {
        Err(problems)
    }
}

/// Checks the languages of a catalog against English.
pub fn catalog(catalog: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    let parsed: Vec<_> = catalog
        .iter()
        .filter_map(|(code, source)| {
            if code.parse::<unic_langid::LanguageIdentifier>().is_err() {
                problems.push(format!("{code}: not a language tag"));
            }
            match messages(source) {
                Ok(messages) => Some((*code, messages)),
                Err(errors) => {
                    problems.extend(errors.into_iter().map(|e| format!("{code}: {e}")));
                    None
                }
            }
        })
        .collect();
    let Some((_, english)) = parsed.iter().find(|(code, _)| *code == DEFAULT_LOCALE) else {
        problems.push(format!("there is no {DEFAULT_LOCALE}"));
        return problems;
    };
    for (code, messages) in &parsed {
        for name in english.keys().filter(|name| !messages.contains_key(*name)) {
            problems.push(format!("{code}: {name} is missing"));
        }
        for (name, signature) in messages {
            let Some(expected) = english.get(name) else {
                problems.push(format!("{code}: {name} is not in {DEFAULT_LOCALE}"));
                continue;
            };
            let unknown: Vec<_> = signature
                .variables
                .difference(&expected.variables)
                .collect();
            if !unknown.is_empty() {
                problems.push(format!("{code}: {name} uses unknown variables {unknown:?}"));
            }
            if signature.attributes != expected.attributes {
                problems.push(format!(
                    "{code}: {name} has the attributes {:?}, not {:?}",
                    signature.attributes, expected.attributes
                ));
            }
        }
    }
    problems
}

/// Checks the translations of an animation: names of [`crate::plugin`], no variables, no
/// attribute but the description.
pub fn plugin(source: &str) -> Vec<String> {
    let messages = match messages(source) {
        Ok(messages) => messages,
        Err(problems) => return problems,
    };
    let mut problems = Vec::new();
    for (name, signature) in messages {
        let known = name == plugin::NAME
            || name
                .strip_prefix("param-")
                .or_else(|| name.strip_prefix("trigger-"))
                .is_some_and(|rest| !rest.is_empty());
        if !known {
            problems.push(format!(
                "{name}: not {}, param-… or trigger-…",
                plugin::NAME
            ));
        }
        if !signature.variables.is_empty() {
            problems.push(format!("{name}: uses variables {:?}", signature.variables));
        }
        if signature
            .attributes
            .iter()
            .any(|a| a != plugin::DESCRIPTION || name == plugin::NAME)
        {
            problems.push(format!("{name}: has attributes {:?}", signature.attributes));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_differs_from_english() {
        let problems = catalog(&[
            ("en", "a = A { $x }\n    .hint = H\nb = B\n"),
            ("pl", "a = A { $y }\nc = C\nc = C\n"),
        ]);
        assert_eq!(problems, ["pl: c is there twice"]);
        let problems = catalog(&[
            ("en", "a = A { $x }\n    .hint = H\nb = B\n"),
            ("pl", "a = A { $y }\nc = C\n"),
        ]);
        assert_eq!(
            problems,
            [
                "pl: b is missing",
                "pl: a uses unknown variables [\"y\"]",
                "pl: a has the attributes {}, not {\"hint\"}",
                "pl: c is not in en",
            ]
        );
    }

    #[test]
    fn checks_names_in_animations() {
        assert!(
            plugin("animation-name = A\nparam-x = X\n    .description = D\ntrigger-T = T\n")
                .is_empty()
        );
        assert_eq!(plugin("name = A\n").len(), 1);
        assert_eq!(plugin("param-x = { $v }\n").len(), 1);
        assert_eq!(
            plugin("animation-name = A\n    .description = D\n").len(),
            1
        );
        assert_eq!(plugin("param-x = \n").len(), 1);
    }
}
