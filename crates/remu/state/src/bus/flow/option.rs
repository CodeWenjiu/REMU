use std::path::PathBuf;

use remu_platform::{CLINT_BASE, FINISHER_BASE, RAM_BASE, RAM_END, UART_BASE};

use crate::bus::{
    MemRegionSpec, SystemResources,
    device::{DeviceConfig, DeviceKind},
};

#[derive(Debug, Clone, Default)]
pub struct BusOption {
    /// Base memory config file (one `NAME@START:END` per line). If omitted, a
    /// built-in default (`ram@0x8000_0000:0x8800_0000`) is used.
    pub mem_base: Option<PathBuf>,

    /// Addon memory config files (one `NAME@START:END` per line each), appended
    /// to the base set.
    pub mem_addon: Vec<PathBuf>,

    /// Base device config file (one `KIND@START` per line). If omitted, a
    /// built-in default (uart16550, sifive_test_finisher, clint) is used.
    pub dev_base: Option<PathBuf>,

    /// Addon device config files (one `KIND@START` per line each), appended to
    /// the base set.
    pub dev_addon: Vec<PathBuf>,

    /// Extra memory regions appended to the base set.
    pub mem: Vec<MemRegionSpec>,

    /// Extra devices appended to the base set.
    pub devices: Vec<DeviceConfig>,

    /// Program image for this bus.
    pub elf: Option<PathBuf>,

    /// Resources shared with the other nodes of the system. The system layer
    /// injects the same lazy cells into every node's bus; empty = standalone.
    pub system_resources: SystemResources,

    /// Firmware image (e.g. an SBI implementation) loaded **in addition to**
    /// `elf`. Its ELF entry becomes the reset PC, so the firmware runs first
    /// and hands over to the program without any address being configured here.
    /// Optional: without it, `init-pc` is the reset PC.
    pub firmware: Option<PathBuf>,

    /// Extra user-program image (ch2: the rcore app) loaded **in addition to**
    /// `firmware` and `elf`. Its ELF entry is published in the boot info
    /// (`app_entry`) for the kernel to run. Optional.
    pub app: Option<PathBuf>,

    /// Application arguments written to 0x87FF_F000 before boot.
    pub app_args: Option<String>,
}

impl BusOption {
    /// Images to load into RAM, in load order: the firmware (if any) first, so
    /// it can claim the reset region, then the program image, then the extra
    /// app image. All are plain ELFs loaded at their own link addresses.
    pub fn images(&self) -> Vec<&PathBuf> {
        self.firmware
            .iter()
            .chain(self.elf.iter())
            .chain(self.app.iter())
            .collect()
    }

    /// Resolve the full memory region list: base (file or built-in default),
    /// then addon files, then the extra regions.
    pub fn resolve_mem_regions(&self) -> Vec<MemRegionSpec> {
        let mut regions = match &self.mem_base {
            Some(path) => read_specs::<MemRegionSpec>(path),
            None => default_mem_regions(),
        };
        for path in &self.mem_addon {
            regions.extend(read_specs::<MemRegionSpec>(path));
        }
        regions.extend(self.mem.iter().cloned());
        regions
    }

    /// Resolve the full device list: base (file or built-in default), then
    /// addon files, then the extra devices.
    pub fn resolve_devices(&self) -> Vec<DeviceConfig> {
        let mut devices = match &self.dev_base {
            Some(path) => read_specs::<DeviceConfig>(path),
            None => default_devices(),
        };
        for path in &self.dev_addon {
            devices.extend(read_specs::<DeviceConfig>(path));
        }
        devices.extend(self.devices.iter().cloned());
        devices
    }
}

/// Read a config file with one spec per line (blank/`#` lines ignored).
fn read_specs<T: std::str::FromStr<Err = String>>(path: &PathBuf) -> Vec<T> {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read config file {}: {e}", path.display()));
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| T::from_str(l).unwrap_or_else(|e| panic!("bad spec in {}: {e}", path.display())))
        .collect()
}

/// Built-in default memory regions (used when `mem_base` is omitted).
fn default_mem_regions() -> Vec<MemRegionSpec> {
    vec![MemRegionSpec {
        name: "ram".into(),
        region: RAM_BASE as usize..RAM_END as usize,
    }]
}

/// Built-in default devices (used when `dev_base` is omitted).
fn default_devices() -> Vec<DeviceConfig> {
    [
        (DeviceKind::Uart16550, UART_BASE),
        (DeviceKind::SifiveTestFinisher, FINISHER_BASE),
        (DeviceKind::Clint, CLINT_BASE),
    ]
    .into_iter()
    .map(|(kind, start)| DeviceConfig {
        kind,
        start: start as usize,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use remu_platform::{
        ARM_BASE, DISPLAY_BASE, I2C_BASE, KEYBOARD_BASE, MAILBOX_BASE, MOTION_BASE, MOUSE_BASE,
        SCAN_BASE,
    };

    #[test]
    fn device_addons_match_the_platform_map() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../configs/devices");
        for file in ["display", "mailbox", "i2c", "arm", "scan", "world"] {
            let devices = read_specs::<DeviceConfig>(&dir.join(format!("{file}.conf")));
            assert!(!devices.is_empty(), "{file}");
            for device in devices {
                let base = match device.kind {
                    DeviceKind::Display => DISPLAY_BASE,
                    DeviceKind::Mouse => MOUSE_BASE,
                    DeviceKind::Keyboard => KEYBOARD_BASE,
                    DeviceKind::Mailbox => MAILBOX_BASE,
                    DeviceKind::I2c => I2C_BASE,
                    DeviceKind::Arm => ARM_BASE,
                    DeviceKind::Scan => SCAN_BASE,
                    DeviceKind::Motion => MOTION_BASE,
                    other => panic!("unexpected device {other:?} in {file}"),
                };
                assert_eq!(device.start as u64, base, "{file}: {:?}", device.kind);
            }
        }
    }
}
