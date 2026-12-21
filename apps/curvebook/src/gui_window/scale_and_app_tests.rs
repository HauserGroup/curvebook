use super::*;
use crate::gui_window::compositor_gpu::PciIds;
use crate::gui_window::gpu_startup::{GpuFallbackRung, LinuxDrmDisplayDevice};
use crate::gui_window::windows_display_gpu::DisplayGpuRank;
use eframe::egui_wgpu::WgpuSetup;
use eframe::egui_wgpu::wgpu::{Backend, DeviceType, Dx12Compiler, Limits, PowerPreference};

#[test]
fn linux_adapter_ranking_prefers_compositor_gpu_then_builtin_panel_then_connected_monitor() {
    let drm = vec![
        LinuxDrmDisplayDevice { vendor_id: 0x1002, device_id: 0x73df, is_builtin_panel: false },
        LinuxDrmDisplayDevice { vendor_id: 0x8086, device_id: 0x9a49, is_builtin_panel: true },
    ];
    let mut candidates = vec![
        LinuxAdapterCandidate {
            backend: Backend::Vulkan,
            device_type: DeviceType::DiscreteGpu,
            vendor: 0x10de,
            device: 0x2484,
            surface_supported: false,
            name: "Unconnected NVIDIA",
        },
        LinuxAdapterCandidate {
            backend: Backend::Vulkan,
            device_type: DeviceType::DiscreteGpu,
            vendor: 0x1002,
            device: 0x73df,
            surface_supported: false,
            name: "Connected External AMD",
        },
        LinuxAdapterCandidate {
            backend: Backend::Vulkan,
            device_type: DeviceType::IntegratedGpu,
            vendor: 0x8086,
            device: 0x9a49,
            surface_supported: false,
            name: "Built-in Panel Intel",
        },
        LinuxAdapterCandidate {
            backend: Backend::Gl,
            device_type: DeviceType::Cpu,
            vendor: 0x10005,
            device: 0,
            surface_supported: false,
            name: "llvmpipe",
        },
    ];

    // Without Wayland compositor_gpu: built-in panel (2) > connected monitor (1) > unconnected (0) > CPU (3).
    let order = rank_linux_adapter_indices(&candidates, None, &drm, PowerPreference::HighPerformance, false);
    assert_eq!(order, vec![2, 1, 0, 3], "built-in panel (2) > connected monitor (1) > unconnected (0) > CPU (3)");

    // With Wayland compositor_gpu pointing to external AMD (1), compositor_gpu ranks above built-in DRM panel (2).
    let compositor_order =
        rank_linux_adapter_indices(&candidates, Some(PciIds { vendor: 0x1002, device: 0x73df }), &drm, PowerPreference::LowPower, false);
    assert_eq!(compositor_order, vec![1, 2, 0, 3], "Wayland compositor GPU (1) must rank above built-in DRM panel (2)");

    let selected = select_linux_adapter_index_with(&mut candidates, None, &drm, PowerPreference::LowPower, false, |idx| idx != 2);
    assert_eq!(selected, Some(1), "when built-in panel fails surface check, connected monitor wins");

    let sw_order = rank_linux_adapter_indices(&candidates, Some(PciIds { vendor: 0x1002, device: 0x73df }), &drm, PowerPreference::LowPower, true);
    assert_eq!(sw_order.first().copied(), Some(3), "SoftwareGl prefer_cpu must rank CPU rasterizer first");
}

#[test]
fn windows_display_rank_prefers_primary_then_secondary_unless_overridden() {
    let candidates = [
        AdapterCandidate {
            backend: Backend::Dx12,
            device_type: DeviceType::IntegratedGpu,
            vendor: 0x8086,
            device: 0xA780,
            display_rank: DisplayGpuRank::None,
            surface_supported: false,
            name: "Headless iGPU",
        },
        AdapterCandidate {
            backend: Backend::Dx12,
            device_type: DeviceType::DiscreteGpu,
            vendor: 0x10DE,
            device: 0x2684,
            display_rank: DisplayGpuRank::Secondary,
            surface_supported: false,
            name: "Secondary dGPU",
        },
        AdapterCandidate {
            backend: Backend::Dx12,
            device_type: DeviceType::DiscreteGpu,
            vendor: 0x1002,
            device: 0x744C,
            display_rank: DisplayGpuRank::Primary,
            surface_supported: false,
            name: "Primary dGPU",
        },
        AdapterCandidate {
            backend: Backend::Dx12,
            device_type: DeviceType::Cpu,
            vendor: 0x1414,
            device: 0x008C,
            display_rank: DisplayGpuRank::None,
            surface_supported: false,
            name: "WARP",
        },
    ];

    // Default LowPower without forced WGPU_POWER_PREF: Primary (2) -> Secondary (1) -> None iGPU (0) -> WARP (3).
    assert_eq!(rank_windows_adapter_indices(&candidates, PowerPreference::LowPower, false, false), vec![2, 1, 0, 3]);

    // Forced WGPU_POWER_PREF=low ignores display rank so iGPU (0) wins over dGPUs (1, 2).
    assert_eq!(rank_windows_adapter_indices(&candidates, PowerPreference::LowPower, false, true), vec![0, 1, 2, 3]);

    // WARP fallback (prefer_cpu = true) ignores display rank so CPU (3) wins.
    assert_eq!(rank_windows_adapter_indices(&candidates, PowerPreference::LowPower, true, false), vec![3, 0, 1, 2]);
}

#[test]
fn dx12_shader_compiler_defaults_to_fxc_and_honors_explicit_override() {
    assert!(matches!(resolve_dx12_shader_compiler(None), Dx12Compiler::Fxc));
    assert!(matches!(resolve_dx12_shader_compiler(Some(Dx12Compiler::StaticDxc)), Dx12Compiler::StaticDxc));

    let repaint_ctx = Arc::new(curvebook_platform::sync::Mutex::named("test.wgpu_cfg_dx12", None));
    let cfg = build_wgpu_configuration(repaint_ctx, GpuFallbackRung::PlatformDefault, None, crate::presentation::PresentationConfig::default());
    if let WgpuSetup::CreateNew(create_new) = cfg.wgpu_setup
        && std::env::var_os("WGPU_DX12_COMPILER").is_none()
    {
        assert!(matches!(create_new.instance_descriptor.backend_options.dx12.shader_compiler, Dx12Compiler::Fxc));
    }
}

#[test]
fn device_limits_clamps_down_to_constrained_adapter_and_raises_2d_texture_cap() {
    // 1. Constrained adapter: asked limits exceeding adapter capabilities are clamped down.
    let asked = Limits { max_bind_groups: 8, max_uniform_buffer_binding_size: 65_536, max_texture_dimension_2d: 8_192, ..Limits::default() };

    let mut constrained = Limits::downlevel_webgl2_defaults();
    constrained.max_bind_groups = 4;
    constrained.max_uniform_buffer_binding_size = 16_384;
    constrained.max_texture_dimension_2d = 4_096;

    let clamped = device_limits(asked.clone(), &constrained);
    assert_eq!(clamped.max_bind_groups, 4, "must clamp max_bind_groups down to adapter limit");
    assert_eq!(clamped.max_uniform_buffer_binding_size, 16_384, "must clamp uniform buffer limit down to adapter limit");
    assert_eq!(clamped.max_texture_dimension_2d, 4_096, "must not exceed constrained adapter 2D texture limit");

    // 2. High-capability adapter: max_texture_dimension_2d is raised above eframe's 8,192 px default.
    let wide_adapter = Limits { max_texture_dimension_2d: 16_384, ..Limits::default() };

    let raised = device_limits(asked, &wide_adapter);
    assert_eq!(raised.max_texture_dimension_2d, 16_384, "must raise max_texture_dimension_2d to adapter maximum");
}
