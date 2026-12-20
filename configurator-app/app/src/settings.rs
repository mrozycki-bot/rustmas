//! The server address and the settle time, in a JSON file in the app data directory.

use std::path::{Path, PathBuf};

use rustmas_configurator_app_bridge::{Lang, Settings};
use url::Url;

/// Parses the address of the backend as the configurator does: HTTP(S), with a slash at the end.
pub fn parse_server(value: &str, lang: Lang) -> Result<Url, String> {
    let value = value.trim();
    // People type the address without the scheme.
    let with_scheme;
    let value = if value.contains("://") {
        value
    } else {
        with_scheme = format!("http://{value}");
        &with_scheme
    };
    let mut url = Url::parse(value).map_err(|e| match lang {
        Lang::En => format!("not an address: {e}"),
        Lang::Pl => format!("nieprawidłowy adres: {e}"),
    })?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err(match lang {
            Lang::En => "expected an address like http://192.168.1.10:8081/",
            Lang::Pl => "oczekiwano adresu takiego jak http://192.168.1.10:8081/",
        }
        .to_owned());
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

pub fn validate(settings: &Settings, lang: Lang) -> Result<Settings, String> {
    let server = if settings.server.trim().is_empty() {
        String::new()
    } else {
        parse_server(&settings.server, lang)?.to_string()
    };
    if settings.settle_ms > 10_000 {
        return Err(match lang {
            Lang::En => "the settle time is at most 10000 milliseconds",
            Lang::Pl => "czas oczekiwania może wynosić maksymalnie 10000 milisekund",
        }
        .to_owned());
    }
    Ok(Settings {
        server,
        settle_ms: settings.settle_ms,
        camera: settings.camera,
    })
}

pub fn load(path: &Path) -> Settings {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, settings: &Settings, lang: Lang) -> Result<(), String> {
    let cannot_save = |e: std::io::Error| match lang {
        Lang::En => format!("cannot save the settings: {e}"),
        Lang::Pl => format!("nie można zapisać ustawień: {e}"),
    };
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory).map_err(cannot_save)?;
    }
    let json = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    // Never left half written.
    let temporary: PathBuf = path.with_extension("json.tmp");
    std::fs::write(&temporary, json)
        .and_then(|()| std::fs::rename(&temporary, path))
        .map_err(cannot_save)
}

#[cfg(test)]
mod tests {
    use rustmas_configurator_app_bridge::CameraSource;

    use super::*;

    #[test]
    fn addresses_are_completed() {
        assert_eq!(
            parse_server("192.168.1.10:8081", Lang::En)
                .unwrap()
                .as_str(),
            "http://192.168.1.10:8081/"
        );
        assert_eq!(
            parse_server(" https://pi.local/api ", Lang::En)
                .unwrap()
                .as_str(),
            "https://pi.local/api/"
        );
        assert!(parse_server("ftp://pi.local/", Lang::En).is_err());
        assert!(parse_server("http://", Lang::En).is_err());
        assert!(
            parse_server("ftp://pi.local/", Lang::Pl)
                .unwrap_err()
                .contains("oczekiwano adresu")
        );
    }

    #[test]
    fn settings_are_validated_and_survive_saving() {
        let directory = std::env::temp_dir().join(format!("rustmas-app-{}", std::process::id()));
        let path = directory.join("settings.json");
        let settings = validate(
            &Settings {
                server: "10.0.2.2:8081".to_owned(),
                settle_ms: 250,
                camera: CameraSource::Native,
            },
            Lang::En,
        )
        .unwrap();
        assert_eq!(settings.server, "http://10.0.2.2:8081/");
        assert!(
            validate(
                &Settings {
                    server: String::new(),
                    settle_ms: 99_999,
                    camera: CameraSource::WebView,
                },
                Lang::En,
            )
            .is_err()
        );
        assert!(
            validate(
                &Settings {
                    server: String::new(),
                    settle_ms: 99_999,
                    camera: CameraSource::WebView,
                },
                Lang::Pl,
            )
            .unwrap_err()
            .contains("10000")
        );

        save(&path, &settings, Lang::En).unwrap();

        assert_eq!(load(&path), settings);
        assert_eq!(load(&directory.join("none.json")), Settings::default());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
