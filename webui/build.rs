//! Bundles the messages of `locales/*.ftl`: a new language needs only its file.

use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(&dir)
        .expect("a locales directory")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "ftl").then_some(())?;
            Some((path.file_stem()?.to_str()?.to_owned(), path))
        })
        .collect();
    files.sort();
    let mut code = String::from(
        "/// The messages of the WebUI, by language.\npub const CATALOG: rustmas_i18n::Catalog = &[\n",
    );
    for (language, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        code.push_str(&format!(
            "    ({language:?}, include_str!({:?})),\n",
            path.to_string_lossy()
        ));
    }
    code.push_str("];\n");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("locales.rs");
    fs::write(out, code).unwrap();
}
