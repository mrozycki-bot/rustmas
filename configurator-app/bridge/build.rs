use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let locales_dir = manifest_dir
        .parent()
        .expect("bridge has parent directory")
        .join("locales");
    println!("cargo:rerun-if-changed={}", locales_dir.display());

    let mut entries: Vec<(String, PathBuf)> = fs::read_dir(&locales_dir)
        .expect("locales directory exists")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("ftl") {
                return None;
            }
            let stem = path.file_stem()?.to_str()?.to_owned();
            Some((stem, path))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("locales.rs");
    let mut file = File::create(&dest).expect("create generated locales.rs");

    writeln!(file, "pub const LOCALES: &[(&str, &str)] = &[").unwrap();
    for (id, path) in &entries {
        println!("cargo:rerun-if-changed={}", path.display());
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        writeln!(
            file,
            "    ({id:?}, include_str!({:?})),",
            normalize_path(&canonical)
        )
        .unwrap();
    }
    writeln!(file, "];").unwrap();
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
