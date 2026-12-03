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

/// Opens the port again. For a configured path this opens that path; for an autodetected
/// controller it searches again.
type Reopen = Box<dyn Fn() -> Result<Box<dyn SerialPort>, Box<dyn Error>> + Send + Sync>;

pub struct TtyLightClient {
    tty: Mutex<Box<dyn SerialPort>>,
    reopen: Reopen,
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
        let tty = open_port(path.as_deref())?;
        Ok(Self {
            tty: Mutex::new(tty),
            reopen: Box::new(move || open_port(path.as_deref())),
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
            // The write failed, so the frame was not sent. Reopening the port only
            // restores the connection for the next frame.
            *tty = (self.reopen)().map_err(|_| LightClientError::ProcessExited)?;
            Err(LightClientError::ConnectionLost {
                reason: "serial port was reopened after a failed write; frame not sent".into(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serialport::{ClearBuffer, DataBits, FlowControl, Parity, StopBits};
    use std::{io::Read, sync::Arc};

    type Written = Arc<std::sync::Mutex<Vec<u8>>>;

    /// In-memory port. Writes fail while `fail_writes` is set, like a controller that was
    /// unplugged, and successful writes are recorded.
    struct MockPort {
        fail_writes: bool,
        written: Written,
    }

    impl Read for MockPort {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }

    impl Write for MockPort {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.fail_writes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "unplugged",
                ));
            }
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn unused() -> serialport::Error {
        serialport::Error::new(serialport::ErrorKind::Unknown, "not used by the test")
    }

    impl SerialPort for MockPort {
        fn name(&self) -> Option<String> {
            None
        }
        fn baud_rate(&self) -> serialport::Result<u32> {
            Err(unused())
        }
        fn data_bits(&self) -> serialport::Result<DataBits> {
            Err(unused())
        }
        fn flow_control(&self) -> serialport::Result<FlowControl> {
            Err(unused())
        }
        fn parity(&self) -> serialport::Result<Parity> {
            Err(unused())
        }
        fn stop_bits(&self) -> serialport::Result<StopBits> {
            Err(unused())
        }
        fn timeout(&self) -> Duration {
            Duration::from_millis(100)
        }
        fn set_baud_rate(&mut self, _: u32) -> serialport::Result<()> {
            Err(unused())
        }
        fn set_data_bits(&mut self, _: DataBits) -> serialport::Result<()> {
            Err(unused())
        }
        fn set_flow_control(&mut self, _: FlowControl) -> serialport::Result<()> {
            Err(unused())
        }
        fn set_parity(&mut self, _: Parity) -> serialport::Result<()> {
            Err(unused())
        }
        fn set_stop_bits(&mut self, _: StopBits) -> serialport::Result<()> {
            Err(unused())
        }
        fn set_timeout(&mut self, _: Duration) -> serialport::Result<()> {
            Err(unused())
        }
        fn write_request_to_send(&mut self, _: bool) -> serialport::Result<()> {
            Err(unused())
        }
        fn write_data_terminal_ready(&mut self, _: bool) -> serialport::Result<()> {
            Err(unused())
        }
        fn read_clear_to_send(&mut self) -> serialport::Result<bool> {
            Err(unused())
        }
        fn read_data_set_ready(&mut self) -> serialport::Result<bool> {
            Err(unused())
        }
        fn read_ring_indicator(&mut self) -> serialport::Result<bool> {
            Err(unused())
        }
        fn read_carrier_detect(&mut self) -> serialport::Result<bool> {
            Err(unused())
        }
        fn bytes_to_read(&self) -> serialport::Result<u32> {
            Err(unused())
        }
        fn bytes_to_write(&self) -> serialport::Result<u32> {
            Err(unused())
        }
        fn clear(&self, _: ClearBuffer) -> serialport::Result<()> {
            Err(unused())
        }
        fn try_clone(&self) -> serialport::Result<Box<dyn SerialPort>> {
            Err(unused())
        }
        fn set_break(&self) -> serialport::Result<()> {
            Err(unused())
        }
        fn clear_break(&self) -> serialport::Result<()> {
            Err(unused())
        }
    }

    fn frame() -> Bytes {
        Bytes::from_static(&[1, 2, 3])
    }

    #[tokio::test]
    async fn failed_write_then_successful_reopen_is_connection_lost_and_next_frame_is_sent() {
        let written: Written = Arc::default();
        let reopened_port = MockPort {
            fail_writes: false,
            written: written.clone(),
        };
        let reopened = std::sync::Mutex::new(Some(reopened_port));
        let client = TtyLightClient {
            tty: Mutex::new(Box::new(MockPort {
                fail_writes: true,
                written: written.clone(),
            })),
            reopen: Box::new(move || {
                let port = reopened.lock().unwrap().take().expect("reopened once");
                Ok(Box::new(port) as Box<dyn SerialPort>)
            }),
        };

        // The length prefix fails, the port is reopened, and the frame was not sent.
        let result = client.display_frame(frame()).await;
        assert!(
            matches!(&result, Err(LightClientError::ConnectionLost { .. })),
            "{result:?}"
        );
        assert!(written.lock().unwrap().is_empty());

        // The reopened port carries the next frame: length prefix, then the pixels.
        assert_eq!(client.display_frame(frame()).await, Ok(()));
        assert_eq!(*written.lock().unwrap(), vec![3, 0, 1, 2, 3]);
    }

    #[tokio::test]
    async fn failed_write_and_failed_reopen_is_process_exited() {
        let client = TtyLightClient {
            tty: Mutex::new(Box::new(MockPort {
                fail_writes: true,
                written: Arc::default(),
            })),
            reopen: Box::new(|| Err("no such port".into())),
        };

        assert_eq!(
            client.display_frame(frame()).await,
            Err(LightClientError::ProcessExited)
        );
    }
}
