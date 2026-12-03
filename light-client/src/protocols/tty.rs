use std::{
    error::Error,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use async_trait::async_trait;
use bytes::Bytes;
use log::info;
use serialport::{SerialPort, SerialPortType};
use tokio::sync::Mutex;

use crate::LightClientError;

use super::ProtocolLightClient;

pub struct TtyLightClient {
    tty: Mutex<Box<dyn SerialPort>>,
    /// Configured port, or `None` if the port should be autodetected.
    path: Option<PathBuf>,
}

impl TtyLightClient {
    /// Connects to an autodetected USB light controller.
    pub fn detect() -> Result<Self, Box<dyn Error>> {
        Self::connect(None)
    }

    /// Connects to the light controller on the given serial port.
    pub fn from_path(path: &Path) -> Result<Self, Box<dyn Error>> {
        Self::connect(Some(path.to_owned()))
    }

    fn connect(path: Option<PathBuf>) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            tty: Mutex::new(open_port(path.as_deref())?),
            path,
        })
    }
}

fn open_port(path: Option<&Path>) -> Result<Box<dyn SerialPort>, Box<dyn Error>> {
    let port_name = match path {
        Some(path) => path.to_string_lossy().into_owned(),
        None => get_port()?,
    };

    serialport::new(&port_name, 921_600)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| format!("Cannot open serial port {port_name}: {e}").into())
}

fn get_port() -> Result<String, Box<dyn Error>> {
    for port in serialport::available_ports()? {
        if let SerialPortType::UsbPort(port_info) = port.port_type
            && let Some(manufacturer) = port_info.manufacturer
            && manufacturer == "krzmaz"
        {
            info!("Found endpoint: {}", port.port_name);
            return Ok(port.port_name);
        }
    }
    Err(Box::new(LightClientError::ConnectionLost {
        reason: "TTY endpoint not found".into(),
    }))
}

#[async_trait]
impl ProtocolLightClient for TtyLightClient {
    async fn display_frame(&self, pixels: Bytes) -> Result<(), LightClientError> {
        let mut tty = self.tty.lock().await;
        let bytes_written = tty.write_all(&(pixels.len() as u16).to_le_bytes());
        if bytes_written.is_ok() {
            tty.write_all(&pixels)
                .map_err(|_| LightClientError::ProcessExited)
        } else {
            *tty = open_port(self.path.as_deref()).map_err(|_| LightClientError::ProcessExited)?;
            Ok(())
        }
    }
}
