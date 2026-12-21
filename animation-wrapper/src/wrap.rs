use std::{
    fs::{File, read_dir},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use crate::LOCALES_DIR;

fn invalid(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

/// The translations in `dir` (`<language>.ftl`), checked: language and path, sorted.
pub fn find_translations(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut translations = Vec::new();
    for entry in read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("ftl") {
            continue;
        }
        let language = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| s.parse::<unic_langid::LanguageIdentifier>().is_ok())
            .ok_or_else(|| invalid(format!("{path:?} is not named after a language")))?
            .to_owned();
        let source = std::fs::read_to_string(&path)
            .map_err(|e| invalid(format!("{path:?} cannot be read as UTF-8: {e}")))?;
        let problems = rustmas_i18n::check::plugin(&source);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "{path:?} has problems:\n  {}",
                problems.join("\n  ")
            )));
        }
        translations.push((language, path));
    }
    translations.sort();
    Ok(translations)
}

/// Writes a CRAB file with the manifest, the plugin and the translations in `locales_dir`, if
/// given (see [`find_translations`]).
pub fn wrap_plugin<P, Q, R>(
    output_path: P,
    executable_path: Q,
    manifest_path: R,
    locales_dir: Option<&Path>,
) -> std::io::Result<()>
where
    P: AsRef<Path>,
    Q: AsRef<Path>,
    R: AsRef<Path>,
{
    fn inner(
        output_path: &Path,
        executable_path: &Path,
        manifest_path: &Path,
        locales_dir: Option<&Path>,
    ) -> std::io::Result<()> {
        let translations = locales_dir.map(find_translations).transpose()?;
        let mut archive = tar::Builder::new(Vec::new());
        archive.append_path_with_name(manifest_path, "manifest.json")?;
        archive.append_path_with_name(executable_path, "plugin.wasm")?;
        for (language, path) in translations.unwrap_or_default() {
            archive.append_path_with_name(path, format!("{LOCALES_DIR}/{language}.ftl"))?;
        }
        let archive_data = archive.into_inner()?;

        BufWriter::new(File::create(output_path)?).write_all(&archive_data)
    }
    inner(
        output_path.as_ref(),
        executable_path.as_ref(),
        manifest_path.as_ref(),
        locales_dir,
    )
}

#[cfg(all(test, feature = "unwrap"))]
mod tests {
    use super::*;

    #[test]
    fn translations_go_into_the_crab_and_come_back() {
        let dir = std::env::temp_dir().join(format!("crabwrap-test-{}", std::process::id()));
        let locales = dir.join("locales");
        std::fs::create_dir_all(&locales).unwrap();
        std::fs::write(dir.join("manifest.json"), "{}").unwrap();
        std::fs::write(dir.join("plugin.wasm"), "wasm").unwrap();
        std::fs::write(locales.join("pl.ftl"), "animation-name = Tęcza\n").unwrap();
        std::fs::write(locales.join("README.md"), "not a translation").unwrap();
        let crab = dir.join("test.crab");

        wrap_plugin(
            &crab,
            dir.join("plugin.wasm"),
            dir.join("manifest.json"),
            Some(&locales),
        )
        .unwrap();
        let translations = crate::unwrap::translations_from_crab(&crab).unwrap();
        assert_eq!(translations.len(), 1);
        assert_eq!(translations["pl"], "animation-name = Tęcza\n");

        std::fs::write(locales.join("de.ftl"), "name = Regenbogen\n").unwrap();
        let error = wrap_plugin(
            &crab,
            dir.join("plugin.wasm"),
            dir.join("manifest.json"),
            Some(&locales),
        )
        .unwrap_err();
        assert!(error.to_string().contains("de.ftl"), "{error}");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
