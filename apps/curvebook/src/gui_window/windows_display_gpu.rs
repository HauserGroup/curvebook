#![forbid(unsafe_code)]

//! Windows display-driving GPU discovery via `EnumDisplayDevices` (`winsafe`).
//!
//! On hybrid-GPU Windows laptops and multi-GPU desktops, `wgpu` adapters are not guaranteed to
//! report which physical GPU drives the active desktop display(s). Querying `EnumDisplayDevices`
//! lets CurveBook rank the GPU driving the primary desktop monitor ahead of secondary displays
//! and monitor-less GPUs, avoiding cross-adapter presentation copies and headless-GPU selection.

/// Priority of a `wgpu` adapter relative to Windows desktop-attached display devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum DisplayGpuRank {
    /// Adapter drives the Windows primary desktop display (`PRIMARY_DEVICE`).
    Primary,
    /// Adapter drives a non-primary desktop-attached display (`ATTACHED_TO_DESKTOP`).
    Secondary,
    /// Adapter does not match any active desktop display (or display discovery was unavailable).
    #[default]
    None,
}

/// Set of PCI `(vendor_id, device_id)` pairs discovered from active Windows display devices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct DisplayGpuSet {
    pub(super) primary: Vec<(u32, u32)>,
    pub(super) secondary: Vec<(u32, u32)>,
}

impl DisplayGpuSet {
    /// Classify a `wgpu` adapter's `(vendor, device)` PCI IDs against active desktop displays.
    #[must_use]
    pub(super) fn rank_for(&self, vendor: u32, device: u32) -> DisplayGpuRank {
        if vendor == 0 && device == 0 {
            return DisplayGpuRank::None;
        }
        if self.primary.contains(&(vendor, device)) {
            DisplayGpuRank::Primary
        } else if self.secondary.contains(&(vendor, device)) {
            DisplayGpuRank::Secondary
        } else {
            DisplayGpuRank::None
        }
    }

    /// Format discovered PCI IDs for `startup.log`.
    #[cfg(any(target_os = "windows", test))]
    #[must_use]
    pub(super) fn format_summary(&self) -> String {
        let fmt_list = |ids: &[(u32, u32)]| -> String { ids.iter().map(|(v, d)| format!("{v:04x}:{d:04x}")).collect::<Vec<_>>().join(",") };
        format!("primary=[{}] secondary=[{}]", fmt_list(&self.primary), fmt_list(&self.secondary))
    }

    #[cfg(any(target_os = "windows", test))]
    fn record(&mut self, ids: (u32, u32), is_primary: bool) {
        if is_primary {
            self.secondary.retain(|&existing| existing != ids);
            if !self.primary.contains(&ids) {
                self.primary.push(ids);
            }
        } else if !self.primary.contains(&ids) && !self.secondary.contains(&ids) {
            self.secondary.push(ids);
        }
    }
}

/// Extract PCI `(vendor_id, device_id)` from a Windows `DISPLAY_DEVICEW.DeviceID` string
/// such as `PCI\VEN_10DE&DEV_2684&SUBSYS_...&REV_A1`.
#[must_use]
pub(super) fn parse_pci_ids_from_device_id(device_id: &str) -> Option<(u32, u32)> {
    let upper = device_id.trim().to_ascii_uppercase();
    let rest = upper.strip_prefix("PCI\\")?;
    let mut vendor: Option<u32> = None;
    let mut device: Option<u32> = None;
    for segment in rest.split('&') {
        if let Some(hex) = segment.strip_prefix("VEN_")
            && hex.len() == 4
        {
            vendor = u32::from_str_radix(hex, 16).ok();
        } else if let Some(hex) = segment.strip_prefix("DEV_")
            && hex.len() == 4
        {
            device = u32::from_str_radix(hex, 16).ok();
        }
    }
    match (vendor, device) {
        (Some(v), Some(d)) => Some((v, d)),
        _ => None,
    }
}

/// Query Windows for PCI `(vendor_id, device_id)` pairs driving desktop-attached displays.
///
/// Uses bounded iteration (at most 64 display devices) and returns an empty [`DisplayGpuSet`]
/// on non-Windows platforms or when no PCI display devices are attached.
#[cfg(any(target_os = "windows", test))]
#[must_use]
pub(super) fn connected_display_gpus() -> DisplayGpuSet {
    #[cfg(target_os = "windows")]
    {
        const MAX_DISPLAY_DEVICES: usize = 64;
        let mut set = DisplayGpuSet::default();
        for entry in winsafe::EnumDisplayDevices(None, None).take(MAX_DISPLAY_DEVICES) {
            let Ok(dev) = entry else {
                break;
            };
            let flags = dev.StateFlags;
            if !flags.has(winsafe::co::DISPLAY_DEVICE::ATTACHED_TO_DESKTOP) || flags.has(winsafe::co::DISPLAY_DEVICE::MIRRORING_DRIVER) {
                continue;
            }
            if let Some(ids) = parse_pci_ids_from_device_id(&dev.DeviceID()) {
                let is_primary = flags.has(winsafe::co::DISPLAY_DEVICE::PRIMARY_DEVICE);
                set.record(ids, is_primary);
            }
        }
        set
    }
    #[cfg(not(target_os = "windows"))]
    {
        DisplayGpuSet::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_lowercase_pci_device_ids() {
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\VEN_10DE&DEV_2684&SUBSYS_12345678&REV_A1"), Some((0x10DE, 0x2684)));
        assert_eq!(parse_pci_ids_from_device_id(r"  pci\ven_8086&dev_a780  "), Some((0x8086, 0xA780)));
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\DEV_744C&VEN_1002&SUBSYS_0000"), Some((0x1002, 0x744C)));
    }

    #[test]
    fn rejects_non_pci_or_malformed_device_ids() {
        assert_eq!(parse_pci_ids_from_device_id(""), None);
        assert_eq!(parse_pci_ids_from_device_id(r"ROOT\BASICDISPLAY\0000"), None);
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\VEN_10DE"), None);
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\DEV_2684"), None);
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\VEN_10D&DEV_2684"), None);
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\VEN_ZZZZ&DEV_2684"), None);
        assert_eq!(parse_pci_ids_from_device_id(r"PCI\VEN_10DE0&DEV_2684"), None);
    }

    #[test]
    fn display_gpu_set_promotes_primary_and_ranks_correctly() {
        let mut set = DisplayGpuSet::default();
        set.record((0x8086, 0xA780), false);
        assert_eq!(set.rank_for(0x8086, 0xA780), DisplayGpuRank::Secondary);

        // Promoting the same GPU to primary removes it from secondary.
        set.record((0x8086, 0xA780), true);
        set.record((0x10DE, 0x2684), false);
        assert_eq!(set.rank_for(0x8086, 0xA780), DisplayGpuRank::Primary);
        assert_eq!(set.rank_for(0x10DE, 0x2684), DisplayGpuRank::Secondary);
        assert_eq!(set.rank_for(0x1002, 0x744C), DisplayGpuRank::None);
        assert_eq!(set.rank_for(0, 0), DisplayGpuRank::None);
        assert_eq!(set.format_summary(), "primary=[8086:a780] secondary=[10de:2684]");

        #[cfg(not(target_os = "windows"))]
        assert_eq!(connected_display_gpus(), DisplayGpuSet::default());
    }
}
