//! Raw serial port access: termios via `libc`, no serial crate, no system deps.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};

pub(super) struct Serial {
    file: File,
    fd: RawFd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PortRole {
    Ch340Uart,
    FpgaJtag,
    Other,
}

impl PortRole {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            PortRole::Ch340Uart => "ch340-uart",
            PortRole::FpgaJtag => "fpga-jtag",
            PortRole::Other => "serial",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PortInfo {
    tty: String,
    pub(super) dev: String,
    by_path: Option<String>,
    by_id: Option<String>,
    pub(super) usb_path: Option<String>,
    vendor_id: Option<String>,
    product_id: Option<String>,
    manufacturer: Option<String>,
    product: Option<String>,
    serial: Option<String>,
    pub(super) role: PortRole,
}

impl PortInfo {
    pub(super) fn preferred_path(&self) -> &str {
        self.by_path
            .as_deref()
            .or(self.by_id.as_deref())
            .unwrap_or(&self.dev)
    }

    pub(super) fn vid_pid(&self) -> String {
        match (&self.vendor_id, &self.product_id) {
            (Some(v), Some(p)) => format!("{v}:{p}"),
            _ => "-".to_string(),
        }
    }

    pub(super) fn description(&self) -> String {
        let mut parts = Vec::new();
        if let Some(m) = &self.manufacturer {
            parts.push(m.as_str());
        }
        if let Some(p) = &self.product {
            if parts.last().copied() != Some(p.as_str()) {
                parts.push(p.as_str());
            }
        }
        if let Some(s) = &self.serial {
            parts.push(s.as_str());
        }
        if parts.is_empty() {
            "-".to_string()
        } else {
            parts.join(" ")
        }
    }
}

pub(super) const PORT_ENV: &str = "NZEA_PROBE_PORT";

/// How long a freshly opened port settles before the first write (see `Serial::open`).
const OPEN_SETTLE_MS: u64 = 100;

fn classify_role(
    vendor_id: Option<&str>,
    product_id: Option<&str>,
    manufacturer: Option<&str>,
    product: Option<&str>,
) -> PortRole {
    let vendor = vendor_id.map(|s| s.to_ascii_lowercase());
    let prod = product_id.map(|s| s.to_ascii_lowercase());
    match vendor.as_deref() {
        Some("1a86") => PortRole::Ch340Uart,
        Some("0403") => {
            let is_digilent = [manufacturer, product]
                .into_iter()
                .flatten()
                .any(|s| s.to_ascii_lowercase().contains("digilent"));
            if is_digilent && matches!(prod.as_deref(), Some("6014" | "6010")) {
                PortRole::FpgaJtag
            } else {
                PortRole::Other
            }
        }
        _ => PortRole::Other,
    }
}

fn symlink_map(dir: &Path, skip_usbv2_if_present: bool) -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return map;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Ok(canon) = std::fs::canonicalize(&path) else {
            continue;
        };
        let s = path.to_string_lossy().into_owned();
        if skip_usbv2_if_present && s.contains("-usbv2-") && map.contains_key(&canon) {
            continue;
        }
        if skip_usbv2_if_present && !s.contains("-usbv2-") {
            map.insert(canon, s);
        } else {
            map.entry(canon).or_insert(s);
        }
    }
    map
}

fn read_trimmed(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn find_usb_device_dir(tty_device: &Path) -> Option<PathBuf> {
    let mut cur = std::fs::canonicalize(tty_device).ok()?;
    for _ in 0..6 {
        if cur.join("idVendor").is_file() && cur.join("idProduct").is_file() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

// CH340 bridges ship without unique USB serial numbers, so udev's `/dev/serial/by-id` collapses
// multiple adapters onto whichever enumerated last. Enumerating `/sys/class/tty` and pairing with
// `/dev/serial/by-path` keeps every physical USB port visible and stably addressed.
pub(super) fn list_ports() -> Vec<PortInfo> {
    let by_path = symlink_map(Path::new("/dev/serial/by-path"), true);
    let by_id = symlink_map(Path::new("/dev/serial/by-id"), false);

    let Ok(entries) = std::fs::read_dir("/sys/class/tty") else {
        return Vec::new();
    };
    let mut ttys: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("ttyUSB") || name.starts_with("ttyACM") {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    ttys.sort_by_key(|name| {
        let prefix_len = name
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(name.len());
        let num = name[prefix_len..].parse::<u32>().unwrap_or(u32::MAX);
        (name[..prefix_len].to_string(), num)
    });

    let mut out = Vec::with_capacity(ttys.len());
    for tty in ttys {
        let dev = format!("/dev/{tty}");
        let canon_dev = std::fs::canonicalize(&dev).unwrap_or_else(|_| PathBuf::from(&dev));
        let sys_dev = PathBuf::from("/sys/class/tty").join(&tty).join("device");
        let usb_dir = find_usb_device_dir(&sys_dev);
        let usb_path = usb_dir
            .as_ref()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let vendor_id = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("idVendor")));
        let product_id = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("idProduct")));
        let manufacturer = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("manufacturer")));
        let product = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("product")));
        let serial = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("serial")));
        let role = classify_role(
            vendor_id.as_deref(),
            product_id.as_deref(),
            manufacturer.as_deref(),
            product.as_deref(),
        );
        out.push(PortInfo {
            tty,
            dev,
            by_path: by_path.get(&canon_dev).cloned(),
            by_id: by_id.get(&canon_dev).cloned(),
            usb_path,
            vendor_id,
            product_id,
            manufacturer,
            product,
            serial,
            role,
        });
    }
    out
}

fn select_ch340_port(ports: &[PortInfo]) -> io::Result<String> {
    let ch340s: Vec<&PortInfo> = ports
        .iter()
        .filter(|p| p.role == PortRole::Ch340Uart)
        .collect();
    match ch340s.len() {
        1 => Ok(ch340s[0].preferred_path().to_string()),
        0 => {
            let mut msg = "no CH340 (1a86:*) serial port found".to_string();
            if !ports.is_empty() {
                msg.push_str("\nDetected ports:");
                for p in ports {
                    msg.push_str(&format!(
                        "\n  {} [{}] {} ({})",
                        p.dev,
                        p.role.as_str(),
                        p.vid_pid(),
                        p.preferred_path()
                    ));
                }
            }
            msg.push_str("\nPass a port explicitly or run `just probe ports`.");
            Err(io::Error::new(io::ErrorKind::NotFound, msg))
        }
        _ => {
            let mut msg = format!(
                "multiple CH340 serial ports found ({} devices; /dev/serial/by-id collides on serialless CH340):",
                ch340s.len()
            );
            for p in ch340s {
                let usb = p.usb_path.as_deref().unwrap_or("-");
                msg.push_str(&format!(
                    "\n  {} (usb {}) -> {}",
                    p.dev,
                    usb,
                    p.preferred_path()
                ));
            }
            msg.push_str(&format!(
                "\nPass one explicitly, set {PORT_ENV}=<by-path>, or run `just probe identify` after programming the FPGA."
            ));
            Err(io::Error::new(io::ErrorKind::InvalidInput, msg))
        }
    }
}

fn resolve_port_from(spec: &str, env_port: Option<&str>, ports: &[PortInfo]) -> io::Result<String> {
    let explicit = if !spec.is_empty() {
        Some(spec)
    } else {
        env_port.filter(|s| !s.is_empty())
    };
    if let Some(target) = explicit {
        if Path::new(target).exists() {
            return Ok(target.to_string());
        }
        let matches: Vec<&PortInfo> = ports
            .iter()
            .filter(|p| p.tty == target || p.usb_path.as_deref() == Some(target))
            .collect();
        if matches.len() == 1 {
            return Ok(matches[0].preferred_path().to_string());
        }
        return Ok(target.to_string());
    }
    select_ch340_port(ports)
}

pub(super) fn resolve_port(spec: &str) -> io::Result<String> {
    let env_port = std::env::var(PORT_ENV).ok();
    let ports = list_ports();
    resolve_port_from(spec, env_port.as_deref(), &ports)
}

impl Serial {
    pub(super) fn open(path: &str, baud: u32) -> io::Result<Serial> {
        let file = File::options().read(true).write(true).open(path)?;
        let fd = file.as_raw_fd();
        set_raw_mode(fd, baud)?;
        unsafe { libc::tcflush(fd, libc::TCIOFLUSH) };
        // What is written in the first moments after a port opens is occasionally lost on this adapter (measured:
        // a reset frame sent right after a load, roughly one time in three; a retry always worked). The loader resyncs
        // on the magic, so a lost start is a lost frame — a short settle makes a freshly opened port usable.
        std::thread::sleep(std::time::Duration::from_millis(OPEN_SETTLE_MS));
        Ok(Serial { file, fd })
    }

    pub(super) fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.file.write_all(data)
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    /// Blocking read; returns as soon as at least one byte is available (VMIN=1).
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }

    /// Whether the fd is readable within `timeout_ms` (`-1` blocks indefinitely).
    pub(super) fn wait_readable(&self, timeout_ms: i32) -> io::Result<bool> {
        let mut pfd = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let r = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(r > 0)
        }
    }
}

fn cfspeed(baud: u32) -> io::Result<libc::speed_t> {
    let s = match baud {
        9600 => libc::B9600,
        19200 => libc::B19200,
        38400 => libc::B38400,
        57600 => libc::B57600,
        115200 => libc::B115200,
        230400 => libc::B230400,
        460800 => libc::B460800,
        921600 => libc::B921600,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported baud rate {baud}"),
            ))
        }
    };
    Ok(s as libc::speed_t)
}

fn set_raw_mode(fd: RawFd, baud: u32) -> io::Result<()> {
    let speed = cfspeed(baud)?;
    let mut tio: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut tio) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // cfmakeraw equivalent: no echo, no line buffering, no signal chars, 8N1.
    tio.c_iflag &= !(libc::IGNBRK
        | libc::BRKINT
        | libc::PARMRK
        | libc::ISTRIP
        | libc::INLCR
        | libc::IGNCR
        | libc::ICRNL
        | libc::IXON);
    tio.c_oflag &= !libc::OPOST;
    tio.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
    tio.c_cflag &= !(libc::CSIZE | libc::PARENB);
    tio.c_cflag |= libc::CS8 | libc::CLOCAL | libc::CREAD;
    tio.c_cc[libc::VMIN] = 1;
    tio.c_cc[libc::VTIME] = 0;
    if unsafe { libc::cfsetispeed(&mut tio, speed) } != 0
        || unsafe { libc::cfsetospeed(&mut tio, speed) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &tio) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_port(
        tty: &str,
        usb_path: &str,
        by_path: &str,
        vendor: &str,
        product: &str,
        mfg: Option<&str>,
    ) -> PortInfo {
        let role = classify_role(Some(vendor), Some(product), mfg, None);
        PortInfo {
            tty: tty.to_string(),
            dev: format!("/dev/{tty}"),
            by_path: Some(by_path.to_string()),
            by_id: None,
            usb_path: Some(usb_path.to_string()),
            vendor_id: Some(vendor.to_string()),
            product_id: Some(product.to_string()),
            manufacturer: mfg.map(str::to_string),
            product: None,
            serial: None,
            role,
        }
    }

    #[test]
    fn classifies_ch340_jtag_and_other_ports() {
        assert_eq!(
            classify_role(Some("1a86"), Some("7523"), None, Some("USB Serial")),
            PortRole::Ch340Uart
        );
        assert_eq!(
            classify_role(
                Some("0403"),
                Some("6014"),
                Some("Digilent"),
                Some("Digilent USB Device")
            ),
            PortRole::FpgaJtag
        );
        assert_eq!(
            classify_role(Some("0483"), Some("374b"), Some("STMicroelectronics"), None),
            PortRole::Other
        );
    }

    #[test]
    fn single_ch340_ignores_digilent_jtag_and_picks_by_path() {
        let ports = vec![
            fake_port(
                "ttyUSB0",
                "3-5",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0",
                "1a86",
                "7523",
                None,
            ),
            fake_port(
                "ttyUSB1",
                "3-6",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:6:1.0-port0",
                "0403",
                "6014",
                Some("Digilent"),
            ),
        ];
        assert_eq!(
            select_ch340_port(&ports).unwrap(),
            "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0"
        );
    }

    #[test]
    fn multiple_ch340s_refuse_blind_pick_and_list_all_candidates() {
        let ports = vec![
            fake_port(
                "ttyUSB0",
                "3-2.2",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:2.2:1.0-port0",
                "1a86",
                "7523",
                None,
            ),
            fake_port(
                "ttyUSB1",
                "3-5",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0",
                "1a86",
                "7523",
                None,
            ),
        ];
        let err = select_ch340_port(&ports).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let msg = err.to_string();
        assert!(msg.contains("ttyUSB0") && msg.contains("3-2.2"), "{msg}");
        assert!(msg.contains("ttyUSB1") && msg.contains("3-5"), "{msg}");
        assert!(msg.contains(PORT_ENV), "{msg}");
    }

    #[test]
    fn resolve_port_accepts_env_and_short_usb_or_tty_selectors() {
        let ports = vec![
            fake_port(
                "ttyUSB0",
                "3-2.2",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:2.2:1.0-port0",
                "1a86",
                "7523",
                None,
            ),
            fake_port(
                "ttyUSB1",
                "3-5",
                "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0",
                "1a86",
                "7523",
                None,
            ),
        ];
        assert_eq!(
            resolve_port_from("3-5", None, &ports).unwrap(),
            "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0"
        );
        assert_eq!(
            resolve_port_from("ttyUSB1", None, &ports).unwrap(),
            "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0"
        );
        assert_eq!(
            resolve_port_from("", Some("3-5"), &ports).unwrap(),
            "/dev/serial/by-path/pci-0000:00:14.0-usb-0:5:1.0-port0"
        );
    }
}
