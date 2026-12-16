//! Captures the positions of the lights: takes pictures with a camera and uploads them to the
//! Rustmas backend, which drives the lights and computes the positions.

mod api;
mod camera;
mod commands;
mod console;
mod output;
mod session;
mod studio;
mod wording;

use std::{path::PathBuf, process::ExitCode, time::Duration};

use clap::{Args, Parser, Subcommand};
use rustmas_capture_driver::{Capture, Stop};
use rustmas_webapi_client::capture::CaptureClient;
use url::Url;
use webapi_model::capture::{CaptureKind, CaptureView, CenterPointsRequest};

use crate::{
    camera::Source,
    console::{INTERRUPTED_EXIT_CODE, Interrupt, SharedUi, Ui},
    session::{DEFAULT_SERVER, Options},
    studio::Studio,
};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// Address of the Rustmas backend. Behind the nginx setup it ends in /api/
    #[arg(long, global = true, value_name = "URL", default_value = DEFAULT_SERVER, value_parser = server_url)]
    server: Url,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Capture 3D positions of the lights by taking pictures from 4 sides
    Capture(CaptureArgs),
    /// Capture 2D positions of lights which are laid out flat, from 1 side
    #[command(name = "capture2d")]
    Capture2d(CaptureArgs),
    /// Move the center of the tree to the origin of the active points
    Center {
        /// Where the center of the tree is now, along x
        #[arg(short, default_value_t = 0.0, allow_negative_numbers = true, value_parser = coordinate)]
        x: f64,
        /// Where the center of the tree is now, along y
        #[arg(short, default_value_t = 0.0, allow_negative_numbers = true, value_parser = coordinate)]
        y: f64,
        /// Where the center of the tree is now, along z
        #[arg(short, default_value_t = 0.0, allow_negative_numbers = true, value_parser = coordinate)]
        z: f64,
    },
    /// Make the result of a capture session the active points
    Apply {
        /// The session whose result to apply
        #[arg(long, value_name = "ID")]
        session: String,
    },
    /// Look after the capture sessions stored on the backend
    Sessions {
        #[command(subcommand)]
        command: SessionsCommand,
    },
}

#[derive(Subcommand, Debug)]
enum SessionsCommand {
    /// List the sessions
    List,
    /// Delete a session with all its pictures. There is no undo
    Delete { id: String },
}

#[derive(Args, Debug)]
struct CaptureArgs {
    /// Index of a camera of this computer, or a video file or stream URL [default: 0]
    #[arg(short, long)]
    camera: Option<String>,
    /// Number of lights [default: 500, or that of the resumed session]
    #[arg(short, long, value_name = "COUNT")]
    number_of_lights: Option<usize>,
    /// Resume a session: completed views are kept
    #[arg(long, value_name = "ID")]
    session: Option<String>,
    /// Capture a completed view of the resumed session again (can be repeated)
    #[arg(long, value_name = "VIEW", requires = "session", value_parser = view)]
    redo: Vec<CaptureView>,
    /// Where to save the positions. An existing file is backed up next to it first [default:
    /// lights.csv, or lights_2d.csv for capture2d]
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,
    /// Also make the result the active points of the backend
    #[arg(long)]
    apply: bool,
    /// How long to wait after setting the lights before taking a picture. Raise it if the camera
    /// lags behind
    #[arg(long, value_name = "MILLISECONDS", default_value_t = 100)]
    settle_ms: u64,
    /// Have the backend keep the intermediate pictures of every detection (needs much more space)
    #[arg(long)]
    debug_images: bool,
}

fn server_url(value: &str) -> Result<Url, String> {
    let mut url = Url::parse(value).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err("expected an address like http://localhost:8081/".to_owned());
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

fn view(value: &str) -> Result<CaptureView, String> {
    CaptureView::from_name(value).ok_or_else(|| "expected front, right, back or left".to_owned())
}

fn coordinate(value: &str) -> Result<f64, String> {
    value
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
        .ok_or_else(|| "expected a number".to_owned())
}

impl CaptureArgs {
    fn options(&self, kind: CaptureKind, server: Url) -> Options {
        let default_output = match kind {
            CaptureKind::ThreeD => "lights.csv",
            CaptureKind::TwoD => "lights_2d.csv",
        };
        let mut redo = Vec::new();
        for &view in &self.redo {
            if !redo.contains(&view) {
                redo.push(view);
            }
        }
        Options {
            capture: rustmas_capture_driver::Options {
                kind,
                light_count: self.number_of_lights,
                session: self.session.clone(),
                redo,
                settle: Duration::from_millis(self.settle_ms),
                debug_images: self.debug_images,
            },
            output: self.output.clone().unwrap_or_else(|| default_output.into()),
            apply: self.apply,
            server,
        }
    }
}

async fn capture(client: CaptureClient, args: CaptureArgs, kind: CaptureKind) -> Result<(), Stop> {
    let options = args.options(kind, client.server().clone());
    output::check(&options.output).map_err(Stop::Failed)?;
    let interrupt = Interrupt::listen();
    let ui = SharedUi::default();
    let studio = Studio::new(
        Source::parse(args.camera.as_deref()),
        ui.clone(),
        interrupt.clone(),
        options.server.clone(),
    );
    let mut capture = Capture::new(client, studio, interrupt.cancel(), options.capture.clone());
    session::run(&mut capture, &options, &ui).await
}

async fn run(cli: Cli) -> Result<(), Stop> {
    let client = CaptureClient::new(cli.server).map_err(|e| Stop::Failed(e.to_string()))?;
    let mut ui = Ui::default();
    let outcome = match cli.command {
        Command::Capture(args) => return capture(client, args, CaptureKind::ThreeD).await,
        Command::Capture2d(args) => return capture(client, args, CaptureKind::TwoD).await,
        Command::Center { x, y, z } => {
            commands::center(&client, &mut ui, CenterPointsRequest { x, y, z }).await
        }
        Command::Apply { session } => commands::apply(&client, &mut ui, &session).await,
        Command::Sessions {
            command: SessionsCommand::List,
        } => commands::list_sessions(&client, &mut ui).await,
        Command::Sessions {
            command: SessionsCommand::Delete { id },
        } => commands::delete_session(&client, &mut ui, &id).await,
    };
    outcome.map_err(Stop::Failed)
}

// The future of `block_on` runs on the main thread, which the preview window needs.
#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop::Interrupted) => ExitCode::from(INTERRUPTED_EXIT_CODE),
        Err(Stop::Failed(reason)) => {
            eprintln!("Error: {reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn parse(arguments: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["rustmas-configurator"].iter().chain(arguments).copied())
    }

    fn capture_options(arguments: &[&str]) -> Options {
        let cli = parse(arguments).unwrap();
        match cli.command {
            Command::Capture(args) => args.options(CaptureKind::ThreeD, cli.server),
            Command::Capture2d(args) => args.options(CaptureKind::TwoD, cli.server),
            command => panic!("not a capture command: {command:?}"),
        }
    }

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn capture_has_the_documented_defaults() {
        let options = capture_options(&["capture"]);
        assert_eq!(options.server.as_str(), "http://localhost:8081/");
        assert_eq!(options.capture.light_count, None);
        assert_eq!(options.capture.session, None);
        assert_eq!(options.output, PathBuf::from("lights.csv"));
        assert_eq!(options.capture.settle, Duration::from_millis(100));
        assert!(!options.apply && !options.capture.debug_images);

        let options = capture_options(&["capture2d"]);
        assert_eq!(options.capture.kind, CaptureKind::TwoD);
        assert_eq!(options.output, PathBuf::from("lights_2d.csv"));
    }

    #[test]
    fn capture_takes_its_options() {
        let options = capture_options(&[
            "capture",
            "--server",
            "http://pi.local/api",
            "-c",
            "1",
            "-n",
            "50",
            "--session",
            "123",
            "--redo",
            "back",
            "--redo",
            "front",
            "--redo",
            "back",
            "-o",
            "out.csv",
            "--apply",
            "--settle-ms",
            "250",
            "--debug-images",
        ]);

        assert_eq!(options.server.as_str(), "http://pi.local/api/");
        assert_eq!(options.capture.light_count, Some(50));
        assert_eq!(options.capture.session.as_deref(), Some("123"));
        assert_eq!(
            options.capture.redo,
            [CaptureView::Back, CaptureView::Front]
        );
        assert_eq!(options.output, PathBuf::from("out.csv"));
        assert_eq!(options.capture.settle, Duration::from_millis(250));
        assert!(options.apply && options.capture.debug_images);
    }

    #[test]
    fn redoing_a_view_needs_a_session() {
        assert!(parse(&["capture", "--redo", "front"]).is_err());
        assert!(parse(&["capture", "--session", "1", "--redo", "top"]).is_err());
    }

    #[test]
    fn the_server_has_to_be_an_http_address() {
        for server in ["localhost:8081", "ftp://host/", "nonsense"] {
            assert!(parse(&["--server", server, "sessions", "list"]).is_err());
        }
    }

    #[test]
    fn center_takes_negative_numbers() {
        let cli = parse(&["center", "-x", "0.08", "-z", "-0.12"]).unwrap();

        assert!(matches!(
            cli.command,
            Command::Center { x, y, z } if x == 0.08 && y == 0.0 && z == -0.12
        ));
        assert!(parse(&["center", "-x", "nan"]).is_err());
        assert!(parse(&["center", "-y", "inf"]).is_err());
    }

    #[test]
    fn removed_commands_and_options_are_gone() {
        for arguments in [
            &["merge"][..],
            &["difference"],
            &["capture", "-l", "http://127.0.0.1/"],
            &["capture", "-s"],
            &["capture", "--front", "front.csv"],
            &["capture2d", "--override", "front.csv"],
            &["center", "--input", "lights.csv"],
        ] {
            assert!(parse(arguments).is_err(), "{arguments:?}");
        }
    }
}
