//! The `.ftl` files of the repository: the WebUI's have the messages of English, and those of
//! the animations use the names of `rustmas_i18n::plugin`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use rustmas_i18n::check;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned()
}

/// `(language, source)` of the `.ftl` files in `dir`.
fn ftl_files(dir: &Path) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension()? == "ftl").then_some(())?;
            let language = path.file_stem()?.to_str()?.to_owned();
            Some((language, fs::read_to_string(&path).unwrap()))
        })
        .collect();
    files.sort();
    files
}

#[test]
fn the_webui_has_every_message_in_every_language() {
    let files = ftl_files(&repository().join("webui/locales"));
    assert!(files.len() >= 2, "English and Polish at least");
    let catalog: Vec<(&str, &str)> = files
        .iter()
        .map(|(l, s)| (l.as_str(), s.as_str()))
        .collect();
    let problems = check::catalog(&catalog);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn animations_use_the_names_of_plugin_messages() {
    let mut problems = Vec::new();
    let mut checked = 0;
    let animations = fs::read_dir(repository().join("animations"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .chain([repository().join("animation-template")]);
    for animation in animations {
        let locales = animation.join("locales");
        if !locales.is_dir() {
            continue;
        }
        for (language, source) in ftl_files(&locales) {
            if language.parse::<unic_langid::LanguageIdentifier>().is_err() {
                problems.push(format!(
                    "{}: {language} is not a language",
                    locales.display()
                ));
            }
            problems.extend(
                check::plugin(&source)
                    .into_iter()
                    .map(|p| format!("{}/{language}.ftl: {p}", locales.display())),
            );
            checked += 1;
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    eprintln!("{checked} translations of animations checked");
}
