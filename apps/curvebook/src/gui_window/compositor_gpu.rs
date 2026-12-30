#![forbid(unsafe_code)]

//! Wayland compositor primary-GPU discovery via `zwp_linux_dmabuf_v1` feedback (`v4`).
//!
//! On multi-GPU Linux Wayland systems (for example hybrid laptops or desktop workstations with
//! both an integrated and discrete GPU), ranking the adapter matching the Wayland compositor's
//! `main_device` first avoids expensive cross-GPU DMA-BUF copies on every presented frame.
//!
//! Probing is skipped whenever `WAYLAND_SOCKET` is set so CurveBook never consumes a pre-opened
//! compositor file descriptor intended for `winit`.

use std::ffi::OsStr;
use std::path::Path;

/// PCI `(vendor_id, device_id)` pair identifying the compositor's primary render device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PciIds {
    pub(super) vendor: u32,
    pub(super) device: u32,
}

/// Upper bound on sysfs PCI ID files (`vendor` / `device`). Sysfs reports `PAGE_SIZE` (`4 KiB` on
/// x86_64, up to `64 KiB` on 64K-page ARM64 kernels) even though payloads are ~7 bytes (`0x10de\n`).
const MAX_SYSFS_ID_BYTES: usize = 64 * 1024;

/// Pure environment predicate determining whether it is safe to open a short-lived Wayland
/// probe connection.
///
/// Returns `false` if `WAYLAND_SOCKET` is set (to avoid consuming a pre-opened fd meant for
/// `winit`) or if `WAYLAND_DISPLAY` is missing/empty.
#[must_use]
pub(super) fn may_probe_from_env(wayland_display: Option<&OsStr>, wayland_socket: Option<&OsStr>) -> bool {
    if wayland_socket.is_some_and(|v| !v.is_empty()) {
        return false;
    }
    wayland_display.is_some_and(|v| !v.is_empty())
}

/// Whether the current process environment permits a short-lived Wayland dmabuf probe.
#[cfg(target_os = "linux")]
#[must_use]
pub(super) fn may_probe() -> bool {
    may_probe_from_env(std::env::var_os("WAYLAND_DISPLAY").as_deref(), std::env::var_os("WAYLAND_SOCKET").as_deref())
}

/// Decode a Linux `dev_t` into `(major, minor)` device numbers (matching `sys/sysmacros.h`).
#[must_use]
pub(super) const fn major_minor(dev: u64) -> (u32, u32) {
    let major = (((dev >> 8) & 0x0000_0fff) | ((dev >> 32) & !0x0000_0fff)) as u32;
    let minor = ((dev & 0x0000_00ff) | ((dev >> 12) & !0x0000_00ff)) as u32;
    (major, minor)
}

/// Decode native-endian `dev_t` bytes delivered by `zwp_linux_dmabuf_feedback_v1::main_device`.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub(super) fn decode_dev_t(bytes: &[u8]) -> Option<u64> {
    if let Ok(arr) = <[u8; 8]>::try_from(bytes) {
        Some(u64::from_ne_bytes(arr))
    } else if let Ok(arr) = <[u8; 4]>::try_from(bytes) {
        Some(u64::from(u32::from_ne_bytes(arr)))
    } else {
        None
    }
}

fn parse_sysfs_hex_u32(bytes: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    if hex.is_empty() || hex.len() > 8 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Resolve PCI `(vendor, device)` IDs for character device `(major, minor)` beneath `sysfs_root`
/// (normally `/sys`), reading `<sysfs_root>/dev/char/<major>:<minor>/device/{vendor,device}`.
#[cfg(unix)]
#[must_use]
pub(super) fn pci_ids_in(sysfs_root: &Path, major: u32, minor: u32) -> Option<PciIds> {
    let device_dir = sysfs_root.join("dev").join("char").join(format!("{major}:{minor}")).join("device");
    let vendor_bytes = curvebook_platform::fs::read_regular_file_bytes(&device_dir.join("vendor"), MAX_SYSFS_ID_BYTES).ok()?;
    let device_bytes = curvebook_platform::fs::read_regular_file_bytes(&device_dir.join("device"), MAX_SYSFS_ID_BYTES).ok()?;
    let vendor = parse_sysfs_hex_u32(&vendor_bytes)?;
    let device = parse_sysfs_hex_u32(&device_bytes)?;
    Some(PciIds { vendor, device })
}

/// Query the active Wayland compositor's primary render GPU via `zwp_linux_dmabuf_v1` v4
/// `get_default_feedback`.
///
/// Returns `None` outside Linux, when `WAYLAND_SOCKET` is set, when no Wayland display is active,
/// or when the compositor does not advertise `zwp_linux_dmabuf_v1` v4.
#[cfg(target_os = "linux")]
#[must_use]
pub(super) fn compositor_gpu() -> Option<PciIds> {
    use wayland_client::protocol::wl_registry;
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1};
    use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1};

    const MAX_ROUNDTRIPS: usize = 4;

    #[derive(Default)]
    struct ProbeState {
        dmabuf: Option<ZwpLinuxDmabufV1>,
        feedback: Option<ZwpLinuxDmabufFeedbackV1>,
        main_device: Option<u64>,
        done: bool,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for ProbeState {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _data: &(),
            _conn: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { name, interface, version } = event
                && interface == ZwpLinuxDmabufV1::interface().name
                && version >= 4
                && state.dmabuf.is_none()
            {
                let dmabuf: ZwpLinuxDmabufV1 = registry.bind(name, 4, qh, ());
                let feedback = dmabuf.get_default_feedback(qh, ());
                state.dmabuf = Some(dmabuf);
                state.feedback = Some(feedback);
            }
        }
    }

    impl Dispatch<ZwpLinuxDmabufV1, ()> for ProbeState {
        fn event(
            _state: &mut Self,
            _proxy: &ZwpLinuxDmabufV1,
            _event: zwp_linux_dmabuf_v1::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for ProbeState {
        fn event(
            state: &mut Self,
            _proxy: &ZwpLinuxDmabufFeedbackV1,
            event: zwp_linux_dmabuf_feedback_v1::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
            match event {
                zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } => {
                    state.main_device = decode_dev_t(&device);
                }
                zwp_linux_dmabuf_feedback_v1::Event::Done => {
                    state.done = true;
                }
                _ => {}
            }
        }
    }

    if !may_probe() {
        return None;
    }

    let conn = Connection::connect_to_env().ok()?;
    let display = conn.display();
    let mut event_queue = conn.new_event_queue();
    let qh = event_queue.handle();
    let _registry = display.get_registry(&qh, ());

    let mut state = ProbeState::default();
    for round in 0..MAX_ROUNDTRIPS {
        if event_queue.roundtrip(&mut state).is_err() {
            break;
        }
        if state.done || (round == 0 && state.dmabuf.is_none()) {
            break;
        }
    }

    if let Some(feedback) = state.feedback.take() {
        feedback.destroy();
    }
    if let Some(dmabuf) = state.dmabuf.take() {
        dmabuf.destroy();
    }
    let _ = conn.flush();

    if !state.done {
        return None;
    }
    let dev = state.main_device?;
    let (major, minor) = major_minor(dev);
    pci_ids_in(Path::new("/sys"), major, minor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_probe_requires_wayland_display_and_skips_when_wayland_socket_is_set() {
        assert!(may_probe_from_env(Some(OsStr::new("wayland-0")), None));
        assert!(may_probe_from_env(Some(OsStr::new("wayland-0")), Some(OsStr::new(""))));
        assert!(!may_probe_from_env(Some(OsStr::new("wayland-0")), Some(OsStr::new("3"))));
        assert!(!may_probe_from_env(None, None));
        assert!(!may_probe_from_env(Some(OsStr::new("")), None));
        assert!(!may_probe_from_env(None, Some(OsStr::new("5"))));
    }

    #[test]
    fn major_minor_decodes_standard_and_extended_linux_dev_t() {
        // Standard DRM render node /dev/dri/renderD128 -> major 226, minor 128.
        let dev_render128 = (226_u64 << 8) | 128_u64;
        assert_eq!(major_minor(dev_render128), (226, 128));

        // Extended major (> 4095) and extended minor (> 255).
        let major_in: u64 = 0x1_2345;
        let minor_in: u64 = 0x12_3456;
        let encoded = ((major_in & 0xfff) << 8) | ((major_in & !0xfff) << 32) | (minor_in & 0xff) | ((minor_in & !0xff) << 12);
        assert_eq!(major_minor(encoded), (0x1_2345, 0x12_3456));
    }

    #[test]
    fn decode_dev_t_handles_64bit_32bit_and_invalid_lengths() {
        let dev64: u64 = (226_u64 << 8) | 128;
        assert_eq!(decode_dev_t(&dev64.to_ne_bytes()), Some(dev64));
        let dev32: u32 = (226_u32 << 8) | 128;
        assert_eq!(decode_dev_t(&dev32.to_ne_bytes()), Some(u64::from(dev32)));
        assert_eq!(decode_dev_t(&[]), None);
        assert_eq!(decode_dev_t(&[1, 2, 3]), None);
        assert_eq!(decode_dev_t(&[0; 16]), None);
    }

    #[cfg(unix)]
    #[test]
    fn pci_ids_in_reads_mock_sysfs_and_rejects_missing_or_malformed() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cb-compositor-gpu-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        let dev_dir = root.join("dev").join("char").join("226:128").join("device");
        std::fs::create_dir_all(&dev_dir)?;
        std::fs::write(dev_dir.join("vendor"), b"0x10de\n")?;
        std::fs::write(dev_dir.join("device"), b"0x2684\n")?;

        assert_eq!(pci_ids_in(&root, 226, 128), Some(PciIds { vendor: 0x10DE, device: 0x2684 }));
        assert_eq!(pci_ids_in(&root, 226, 129), None);

        // Malformed hex must return None.
        let bad_dir = root.join("dev").join("char").join("226:130").join("device");
        std::fs::create_dir_all(&bad_dir)?;
        std::fs::write(bad_dir.join("vendor"), b"not-hex\n")?;
        std::fs::write(bad_dir.join("device"), b"0x2684\n")?;
        assert_eq!(pci_ids_in(&root, 226, 130), None);

        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }
}
