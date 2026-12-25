use curvebook_chart::{ChartScene, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_palette::Rgba8;

use super::{
    ClipboardBundle, OsAdapterAvailability, OsCommandCandidate, read_os_pasteboard_with, submit_os_print_bytes_with, submit_os_print_job,
    write_os_clipboard_bundle_with, write_os_pasteboard_with,
};
use crate::PrintSpoolOutput;

#[test]
fn os_adapters_handle_missing_tools_and_invalid_inputs_safely() -> Result<(), Box<dyn std::error::Error>> {
    let missing = [OsCommandCandidate::new("curvebook-nonexistent-os-tool-1", &[])];
    let write_unavail = write_os_pasteboard_with(&missing, "hello")?;
    assert!(!write_unavail.available);
    assert_eq!(write_unavail.availability, OsAdapterAvailability::Unavailable);

    let read_unavail = read_os_pasteboard_with(&missing)?;
    assert!(!read_unavail.available);
    assert_eq!(read_unavail.availability, OsAdapterAvailability::Unavailable);
    assert!(read_unavail.text.is_none());

    let print_unavail = submit_os_print_bytes_with(&missing, b"%PDF-1.7\n%%EOF\n")?;
    assert!(!print_unavail.available);
    assert_eq!(print_unavail.availability, OsAdapterAvailability::Unavailable);

    let bad_spool = PrintSpoolOutput { pdf_bytes: b"not-a-pdf".to_vec(), page_count: 0, page_sizes_pt: Vec::new(), scale_percent: 100.0 };
    assert!(submit_os_print_job(&bad_spool, None).is_err());

    let valid_spool =
        PrintSpoolOutput { pdf_bytes: b"%PDF-1.7\n%%EOF\n".to_vec(), page_count: 1, page_sizes_pt: vec![(100.0, 100.0)], scale_percent: 100.0 };
    assert!(submit_os_print_job(&valid_spool, Some("-malicious-flag")).is_err());
    assert!(submit_os_print_job(&valid_spool, Some("   ")).is_err());

    #[cfg(unix)]
    {
        let write_fallback = [OsCommandCandidate::new("curvebook-missing-bin", &[]), OsCommandCandidate::new("sh", &["-c", "cat >/dev/null"])];
        let ok_write = write_os_pasteboard_with(&write_fallback, "x\ty\n1\t2\n")?;
        assert!(ok_write.available);
        assert_eq!(ok_write.availability, OsAdapterAvailability::Submitted);

        let read_mock = [OsCommandCandidate::new("printf", &["alpha\tbeta"])];
        let ok_read = read_os_pasteboard_with(&read_mock)?;
        assert!(ok_read.available);
        assert_eq!(ok_read.availability, OsAdapterAvailability::Read);
        assert_eq!(ok_read.text.as_deref(), Some("alpha\tbeta"));

        let print_mock = [OsCommandCandidate::new("sh", &["-c", "cat >/dev/null && printf 'request id is Mock-1'"])];
        let ok_print = submit_os_print_bytes_with(&print_mock, &valid_spool.pdf_bytes)?;
        assert!(ok_print.available);
        assert_eq!(ok_print.availability, OsAdapterAvailability::Submitted);
        assert_eq!(ok_print.job_id.as_deref(), Some("request id is Mock-1"));

        let failing = [OsCommandCandidate::new("sh", &["-c", "echo 'printer offline' >&2; exit 2"])];
        match submit_os_print_bytes_with(&failing, &valid_spool.pdf_bytes) {
            Err(err) => assert!(err.contains("printer offline")),
            Ok(other) => return Err(format!("expected failure status, got {other:?}").into()),
        }
    }
    Ok(())
}

#[test]
fn clipboard_bundle_populates_valid_emf_and_writes_bundle_status() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = ChartScene::new("s1", "Bundle Test", 200.0, 120.0, None);
    scene.primitives.push(ScenePrimitive::Path {
        path: curvebook_chart::Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(190.0, 110.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let bundle = ClipboardBundle::from_scene(&scene, 144)?;
    let emf = bundle.emf_bytes.as_deref().ok_or("missing emf_bytes")?;
    assert!(emf.len() >= 88);
    assert_eq!(&emf[0..4], &1u32.to_le_bytes());
    assert_eq!(&emf[40..44], &0x464D_4520u32.to_le_bytes());
    let tiff = bundle.tiff_bytes.as_deref().ok_or("missing tiff_bytes")?;
    assert!(tiff.starts_with(b"II*\0"), "expected little-endian TIFF header");
    assert!(bundle.available_flavors().contains(&"emf"));
    assert!(bundle.available_flavors().contains(&"tiff"));
    assert!(bundle.html.contains("<img src=\"data:image/png;base64,"), "HTML wrapper must embed PNG img fallback");
    assert!(!bundle.html.contains("<svg "), "HTML wrapper should embed PNG img rather than raw inline <svg> when raster exists");

    #[cfg(unix)]
    {
        let write_mock = [OsCommandCandidate::new("sh", &["-c", "cat >/dev/null"])];
        let status = write_os_clipboard_bundle_with(&write_mock, &bundle, &bundle.svg, &bundle.available_flavors())?;
        assert!(status.available);
        assert!(status.detail.contains("emf"));
        assert!(status.detail.contains("tiff"));

        // AUD-07-13: when no textual representation is provided (`primary_text == ""`), the
        // text-only fallback helper must refuse to overwrite the clipboard with placeholder text.
        let slide_status = write_os_clipboard_bundle_with(&write_mock, &bundle, "", &bundle.available_flavors())?;
        assert!(!slide_status.available);
        assert_eq!(slide_status.availability, OsAdapterAvailability::Unavailable);
    }
    let _ = RectPt::new(0.0, 0.0, 1.0, 1.0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn os_command_enforces_timeouts_and_output_caps() {
    use std::time::Duration;

    use super::{ProcessBounds, run_candidate};

    let sleepy = OsCommandCandidate::new("sh", &["-c", "sleep 2"]);
    let timeout_bounds = ProcessBounds { wall_timeout: Duration::from_millis(80), idle_timeout: Duration::from_secs(2), max_output_bytes: 4096 };
    let err = run_candidate(&sleepy, None, timeout_bounds).unwrap_err();
    assert!(err.contains("timed out"), "unexpected timeout err: {err}");

    let noisy = OsCommandCandidate::new("sh", &["-c", "yes curvebook_cap_test"]);
    let cap_bounds = ProcessBounds { wall_timeout: Duration::from_secs(2), idle_timeout: Duration::from_secs(2), max_output_bytes: 512 };
    let cap_err = run_candidate(&noisy, None, cap_bounds).unwrap_err();
    assert!(cap_err.contains("output cap"), "unexpected cap err: {cap_err}");

    // GAP-04-01: detached launchers run with `capture_output = false` (`discard_output()`)
    // must not fail on `idle_timeout` while still alive within `wall_timeout`, and must return
    // success immediately when a detached viewer stays alive after the launcher exits 0.
    let slow_launcher = OsCommandCandidate::new("sh", &["-c", "sleep 0.2"]);
    let launcher_bounds = ProcessBounds { wall_timeout: Duration::from_secs(2), idle_timeout: Duration::from_millis(50), max_output_bytes: 4096 };
    let outcome = super::run_candidate_with_stdio(&slow_launcher, None, launcher_bounds, false).expect("discard_output ignores idle_timeout");
    assert!(matches!(outcome, super::CandidateOutcome::Completed(ref out) if out.success));
}

#[test]
fn build_cf_html_payload_computes_exact_utf8_byte_offsets() {
    let frag = "<b>IC<sub>50</sub> αβγ 日本語</b>";
    let payload = super::build_cf_html_payload(frag);
    assert!(payload.starts_with("Version:0.9\r\n"));

    let parse_offset = |label: &str| -> usize {
        let line = payload.lines().find(|l| l.starts_with(label)).unwrap_or_else(|| panic!("missing {label}"));
        let digits = line.trim_start_matches(label).trim();
        assert_eq!(digits.len(), 10, "expected 10-digit zero-padded offset for {label}, got {digits:?}");
        digits.parse::<usize>().expect("valid usize offset")
    };

    let start_html = parse_offset("StartHTML:");
    let end_html = parse_offset("EndHTML:");
    let start_frag = parse_offset("StartFragment:");
    let end_frag = parse_offset("EndFragment:");

    assert_eq!(end_html, payload.len());
    let html_slice = payload.get(start_html..end_html).expect("valid StartHTML..EndHTML");
    assert!(html_slice.starts_with("<!DOCTYPE html>"));
    assert!(html_slice.ends_with("</html>"));
    assert_eq!(payload.get(start_frag..end_frag), Some(frag));

    let wrapped_doc = "<!DOCTYPE html><html><head></head><body><div>α</div></body></html>";
    let wrapped_cf = super::build_cf_html_payload(wrapped_doc);
    let ws = wrapped_cf
        .lines()
        .find(|l| l.starts_with("StartFragment:"))
        .and_then(|l| l.trim_start_matches("StartFragment:").trim().parse::<usize>().ok())
        .expect("StartFragment");
    let we = wrapped_cf
        .lines()
        .find(|l| l.starts_with("EndFragment:"))
        .and_then(|l| l.trim_start_matches("EndFragment:").trim().parse::<usize>().ok())
        .expect("EndFragment");
    assert_eq!(wrapped_cf.get(ws..we), Some("<div>α</div>"));
}

#[test]
fn printer_discovery_parsers_and_print_preview_staging_are_clean() {
    let lp_sample = "\
lpstat: warning
Laser_Lab_01 accepting requests since Mon Nov 14 10:00:00 2026
PDF_Printer accepting requests since Mon Nov 14 10:00:00 2026
Laser_Lab_01 accepting requests since Mon Nov 14 10:00:00 2026
-badflag accepting requests
";
    assert_eq!(super::parse_lpstat_printers(lp_sample), vec!["Laser_Lab_01", "PDF_Printer"]);
    assert_eq!(
        super::parse_windows_printers("Microsoft Print to PDF\r\nCanon Pro\r\nMicrosoft Print to PDF\r\n"),
        vec!["Microsoft Print to PDF", "Canon Pro"]
    );
    assert_eq!(super::sanitize_print_title("  ../../Figure 1 (Final).pdf  "), "Figure-1-Final-pdf");

    let _ = super::discover_os_printers();

    let bad_spool = PrintSpoolOutput { pdf_bytes: b"bad".to_vec(), page_count: 1, page_sizes_pt: vec![(612.0, 792.0)], scale_percent: 100.0 };
    assert!(super::open_os_print_preview_dialog(&bad_spool).is_err());
    assert!(super::open_os_system_print_dialog_titled(&bad_spool, "Bad", false).is_err());

    let valid_spool = PrintSpoolOutput {
        pdf_bytes: b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n".to_vec(),
        page_count: 1,
        page_sizes_pt: vec![(612.0, 792.0)],
        scale_percent: 100.0,
    };
    if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        let status = super::open_os_print_preview_dialog_titled(&valid_spool, "Dose Response Figure").expect("stage print preview");
        assert_eq!(status.availability, OsAdapterAvailability::Unavailable);
        assert!(status.detail.contains("Dose-Response-Figure.pdf"));

        let sys_status = super::open_os_system_print_dialog_titled(&valid_spool, "Dose Response Figure", false).expect("stage system print");
        assert_eq!(sys_status.availability, OsAdapterAvailability::Unavailable);
        assert_eq!(sys_status.backend, "os-print-dialog");
        assert!(sys_status.detail.contains("Dose-Response-Figure.pdf"));
    }
}

#[cfg(unix)]
#[test]
fn r1_s11_08_write_os_pasteboard_with_does_not_wait_on_backgrounded_child_stdio() -> Result<(), String> {
    let candidates = [OsCommandCandidate::new("sh", &["-c", "cat >/dev/null; (sleep 5) &"])];
    let start = std::time::Instant::now();
    let status = super::write_os_pasteboard_with(&candidates, "hello clipboard")?;
    let elapsed = start.elapsed();
    if status.availability != OsAdapterAvailability::Submitted {
        return Err(format!("expected Submitted status, got {:?}", status));
    }
    if elapsed >= std::time::Duration::from_secs(2) {
        return Err(format!("pasteboard write blocked {elapsed:?} waiting for backgrounded child"));
    }
    Ok(())
}

#[test]
fn r2_s10_11_12_stage_dir_guard_and_windows_ps1_preview_launcher() -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("curvebook-r2s10-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
    let d1_path = {
        let g1 = super::StageDirGuard::create_in(&root, "r2s10")?;
        let g2 = super::StageDirGuard::create_in(&root, "r2s10")?;
        if g1.path() == g2.path() {
            return Err(String::from("expected distinct randomized staging directories"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(g1.path()).map_err(|e| format!("stat: {e}"))?.permissions().mode() & 0o777;
            if mode != 0o700 {
                return Err(format!("expected 0o700 mode on staging dir, got {mode:o}"));
            }
        }
        let pdf = g1.path().join("figure.pdf");
        let cand = super::build_windows_preview_candidate(g1.path(), &pdf)?;
        if cand.program != "powershell" || !cand.args.windows(2).any(|w| w[0] == "-File" && w[1].ends_with("open_preview.ps1")) {
            return Err(format!("expected -File open_preview.ps1 launcher, got {:?}", cand.args));
        }
        if cand.args.iter().any(|a| a == "-Command" || a.contains("$args[0]")) {
            return Err(format!("unexpected -Command string interpolation in {:?}", cand.args));
        }
        let ps1 = std::fs::read_to_string(g1.path().join("open_preview.ps1")).map_err(|e| format!("read ps1: {e}"))?;
        if !ps1.contains("param(") || !ps1.contains("-FilePath $PdfPath") {
            return Err(format!("unexpected open_preview.ps1 content: {ps1}"));
        }
        g1.path().to_path_buf()
    };
    if d1_path.exists() {
        return Err(format!("StageDirGuard did not remove '{}' on drop", d1_path.display()));
    }
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn rv53_sanitize_print_title_preserves_unicode_and_guards_traversal_and_reserved_stems() {
    assert_eq!(super::sanitize_print_title("数据"), "数据");
    assert_eq!(super::sanitize_print_title("图表"), "图表");
    assert_ne!(super::sanitize_print_title("数据"), super::sanitize_print_title("图表"));
    assert_eq!(super::sanitize_print_title("График доза"), "График-доза");
    assert_eq!(super::sanitize_print_title("منحنى الاستجابة"), "منحنى-الاستجابة");
    assert_eq!(super::sanitize_print_title("עקומת מינון"), "עקומת-מינון");
    assert_eq!(super::sanitize_print_title("../foo"), "foo");
    assert_eq!(super::sanitize_print_title("..\\..\\foo:bar*baz?\0"), "foo-bar-baz");
    assert_eq!(super::sanitize_print_title("CON"), "_CON");
    assert_eq!(super::sanitize_print_title("con"), "_con");
    assert_eq!(super::sanitize_print_title("LPT1"), "_LPT1");
    assert_eq!(super::sanitize_print_title("COM9..."), "_COM9");
    assert_eq!(super::sanitize_print_title("   ///...   "), "curvebook-print");

    let long_cjk = "数据图表".repeat(40);
    let capped = super::sanitize_print_title(&long_cjk);
    assert!(capped.chars().count() <= 64 && capped.len() <= 120 && !capped.is_empty());
}

#[test]
fn validate_github_issue_url_accepts_only_exact_feedback_chooser_url() {
    assert!(super::validate_github_issue_url(super::GITHUB_FEEDBACK_URL).is_ok());
    for bad in [
        "",
        "http://github.com/HauserGroup/curvebook/issues/new/choose",
        "https://github.com/HauserGroup/curvebook/issues/new",
        "https://github.com/HauserGroup/curvebook/issues/new?template=bug_report.yml",
        "https://github.com/HauserGroup/curvebook/issues/new/choose?template=bug_report.yml",
        "https://github.com/HauserGroup/curvebook/issues/new/choose/",
        "https://github.com/HauserGroup/curvebook/issues/new/choose#frag",
        "https://github.com/HauserGroup/curvebook/issues/new/choose.evil.example/",
        "https://github.com/other/repo/issues/new/choose",
        "javascript:alert(1)",
        "file:///etc/passwd",
    ] {
        assert!(super::validate_github_issue_url(bad).is_err(), "expected `{bad}` to be rejected");
    }
}

#[test]
fn url_opener_enforces_github_allowlist_and_guards_headless_launch() -> Result<(), String> {
    use super::{GITHUB_FEEDBACK_URL, OsAdapterAvailability, PlatformUrlOpener, StubPlatformUrlOpener, SystemPlatformUrlOpener};

    let stub = StubPlatformUrlOpener::new();
    assert!(stub.open_external_url("https://example.com/evil").is_err());
    assert!(stub.open_external_url("https://github.com/HauserGroup/curvebook/issues/new?template=bug_report.yml&title=Test").is_err());
    assert!(stub.open_external_url("https://github.com/HauserGroup/curvebook/issues/new/choose?template=bug_report.yml").is_err());
    assert!(stub.captured_urls().is_empty());

    let status = stub.open_external_url(GITHUB_FEEDBACK_URL)?;
    assert!(status.available);
    assert_eq!(status.availability, OsAdapterAvailability::Submitted);
    assert_eq!(stub.last_url().as_deref(), Some(GITHUB_FEEDBACK_URL));

    let repo_status = stub.open_external_url(curvebook_doc::CURVEBOOK_CITATION.repository_url)?;
    assert!(repo_status.available);
    assert_eq!(stub.last_url().as_deref(), Some(curvebook_doc::CURVEBOOK_CITATION.repository_url));
    let releases_status = stub.open_external_url(super::RELEASES_WEBSITE_URL)?;
    assert!(releases_status.available);
    assert_eq!(stub.last_url().as_deref(), Some(super::RELEASES_WEBSITE_URL));
    assert!(stub.open_external_url("https://curvebook.org/releases.html?v=0.2.0").is_err());
    assert!(stub.open_external_url("https://curvebook.org/releases.html#v=0.2.0").is_err());
    assert!(stub.open_external_url("https://doi.org/10.5281/zenodo.9999999").is_err());
    assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.1234567", Some("10.5281/zenodo.1234567")).is_ok());
    assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.9999999", Some("10.5281/zenodo.1234567")).is_err());
    assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.1234567?x=1", Some("10.5281/zenodo.1234567")).is_err());

    let guarded = SystemPlatformUrlOpener::guarded();
    assert!(guarded.open_external_url("javascript:alert(1)").is_err());
    if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        let guarded_status = guarded.open_external_url(GITHUB_FEEDBACK_URL)?;
        assert!(!guarded_status.available);
        assert_eq!(guarded_status.availability, OsAdapterAvailability::Unavailable);
        assert!(!guarded_status.detail.contains("Markdown"));
    }

    {
        let root = std::env::temp_dir().join(format!("curvebook-url-ps1-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
        let dir = super::StageDirGuard::create_in(&root, "url")?;
        let cand = super::build_windows_url_opener_candidate(dir.path())?;
        assert_eq!(cand.program, "powershell");
        let ps1 = std::fs::read_to_string(dir.path().join("open_url.ps1")).map_err(|e| format!("read ps1: {e}"))?;
        assert!(ps1.contains("[Console]::In.ReadToEnd()"));
        assert!(ps1.contains("Start-Process -FilePath $url"));
        drop(dir);
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn os_print_candidates_forward_copies_and_empty_clipboard_fallback_is_unavailable() -> Result<(), String> {
    // AUD-07-12: copy count > 1 adds `-n <copies>` to lp and `-# <copies>` to lpr, clamped to 1..=999.
    let cands = super::os_print_candidates(Some("LabPrinter"), 4);
    let lp = cands.iter().find(|c| c.program == "lp").ok_or("missing lp candidate")?;
    assert_eq!(lp.args, vec!["-d", "LabPrinter", "-n", "4"]);
    let lpr = cands.iter().find(|c| c.program == "lpr").ok_or("missing lpr candidate")?;
    assert_eq!(lpr.args, vec!["-P", "LabPrinter", "-#", "4"]);

    let single = super::os_print_candidates(None, 1);
    let lp1 = single.iter().find(|c| c.program == "lp").ok_or("missing lp single")?;
    assert!(lp1.args.is_empty(), "single copy must omit -n flag");
    let lpr1 = single.iter().find(|c| c.program == "lpr").ok_or("missing lpr single")?;
    assert!(lpr1.args.is_empty(), "single copy must omit -# flag");

    let clamped = super::os_print_candidates(None, 5000);
    let lp_max = clamped.iter().find(|c| c.program == "lp").ok_or("missing lp max")?;
    assert_eq!(lp_max.args, vec!["-n", "999"]);

    // AUD-07-13: write_os_clipboard_bundle_with refuses placeholder text when primary_text is empty.
    let bundle = super::ClipboardBundle {
        pdf_bytes: Vec::new(),
        svg: String::new(),
        html: String::new(),
        png_bytes: vec![0x89, b'P', b'N', b'G'],
        tiff_bytes: None,
        emf_bytes: None,
        width_pt: 100.0,
        height_pt: 80.0,
        width_px: 100,
        height_px: 80,
        dpi: 72,
    };
    let status = super::write_os_clipboard_bundle_with(&[], &bundle, "", &["png"])?;
    assert!(!status.available);
    assert_eq!(status.availability, super::OsAdapterAvailability::Unavailable);
    assert!(!status.detail.contains("curvebook-figure"));

    // PR121-02: wide scene at 300 DPI scales uniformly via RenderTargetSpec::from_scene_capped
    // and reports the effective DPI rather than distorting the aspect ratio.
    let wide_scene = curvebook_chart::ChartScene::new("g-wide", "Wide", 2048.0, 144.0, None);
    let wide_bundle = super::ClipboardBundle::from_scene(&wide_scene, 300)?;
    assert_eq!(wide_bundle.width_px, 8192);
    assert_eq!(wide_bundle.height_px, 576);
    assert_eq!(wide_bundle.dpi, 288);
    Ok(())
}

#[test]
fn stale_stage_dir_cleanup_sweeps_both_print_preview_and_print_dialog() -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("curvebook-stale-sweep-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

    let fresh_preview = super::StageDirGuard::create_in(&root, "print-preview")?;
    let fresh_dialog = super::StageDirGuard::create_in(&root, "print-dialog")?;
    let fresh_preview_path = fresh_preview.path().to_path_buf();
    let fresh_dialog_path = fresh_dialog.path().to_path_buf();

    // Both fresh dirs must survive stale sweeps.
    super::cleanup_stale_stage_dirs(&root, "print-preview");
    super::cleanup_stale_stage_dirs(&root, "print-dialog");
    assert!(fresh_preview_path.is_dir(), "fresh print-preview dir must remain readable");
    assert!(fresh_dialog_path.is_dir(), "fresh print-dialog dir must remain readable");

    // Verify `StageDirGuard::create("print-dialog")` uses the same retention sweep policy
    // as `print-preview` without failing.
    let live_dialog = super::StageDirGuard::create("print-dialog")?;
    assert!(live_dialog.path().is_dir());
    drop(live_dialog);

    drop(fresh_preview);
    drop(fresh_dialog);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn xdg_print_portal_handles_success_cancellation_and_failure_responses() -> Result<(), String> {
    struct MockPortal {
        response_code: Option<u32>,
        subscribed_path: Option<String>,
        subscribed_before_print: bool,
        print_called: bool,
        awaited_response: bool,
    }
    impl super::XdgPrintPortalAdapter for MockPortal {
        fn sender_segment(&self) -> String {
            String::from("1_42")
        }
        fn subscribe_response(&mut self, request_path: &str) -> bool {
            self.subscribed_path = Some(request_path.to_owned());
            self.subscribed_before_print = !self.print_called;
            true
        }
        fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            self.print_called = true;
            Some(format!("/org/freedesktop/portal/desktop/request/1_42/{handle_token}"))
        }
        fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32> {
            assert_eq!(actual_handle_path, predicted_path);
            assert_eq!(self.subscribed_path.as_deref(), Some(predicted_path));
            self.awaited_response = true;
            self.response_code
        }
    }

    let root = std::env::temp_dir().join(format!("curvebook-xdg-portal-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
    let pdf_path = root.join("sample.pdf");
    std::fs::write(&pdf_path, b"%PDF-1.4\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;

    for (response_code, expected_avail) in [
        (Some(0_u32), Some(super::OsAdapterAvailability::Submitted)),
        (Some(1_u32), Some(super::OsAdapterAvailability::Cancelled)),
        (Some(2_u32), None),
        (None, None),
    ] {
        let mut portal =
            MockPortal { response_code, subscribed_path: None, subscribed_before_print: false, print_called: false, awaited_response: false };
        let status = super::try_open_xdg_print_portal_with(&mut portal, &pdf_path, "Assay Figure");
        assert!(portal.subscribed_before_print, "must subscribe to Request.Response before calling Print");
        assert!(portal.print_called, "must call Print");
        assert!(portal.awaited_response, "must keep portal session alive through Request.Response");
        assert_eq!(
            status.as_ref().map(|s| s.availability),
            expected_avail,
            "portal response_code={response_code:?} produced unexpected status: {status:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn xdg_print_portal_async_offloads_blocking_response_wait_and_cleans_stage_dir() -> Result<(), String> {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    struct BlockingMockPortal {
        rx: mpsc::Receiver<Option<u32>>,
        subscribed_before_print: bool,
        print_called: bool,
    }
    impl super::XdgPrintPortalAdapter for BlockingMockPortal {
        fn sender_segment(&self) -> String {
            String::from("1_99")
        }
        fn subscribe_response(&mut self, _request_path: &str) -> bool {
            self.subscribed_before_print = !self.print_called;
            true
        }
        fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            assert!(self.subscribed_before_print, "must subscribe before Print call");
            self.print_called = true;
            Some(format!("/org/freedesktop/portal/desktop/request/1_99/{handle_token}"))
        }
        fn await_response(&mut self, _actual_handle_path: &str, _predicted_path: &str) -> Option<u32> {
            self.rx.recv().ok().flatten()
        }
    }

    let root = std::env::temp_dir().join(format!("curvebook-xdg-portal-async-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
    let mut stage_dir = Some(super::StageDirGuard::create_in(&root, "print-dialog")?);
    let stage_path = stage_dir.as_ref().expect("stage dir").path().to_path_buf();
    let pdf_path = stage_path.join("Assay-Figure.pdf");
    std::fs::write(&pdf_path, b"%PDF-1.4\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;

    let (tx, rx) = mpsc::channel();
    let portal = BlockingMockPortal { rx, subscribed_before_print: false, print_called: false };
    let started = Instant::now();
    let launched = super::launch_xdg_print_portal_async_with(portal, &mut stage_dir, &pdf_path, "Assay Figure")?;
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(500), "portal launch must not block UI thread (took {elapsed:?})");
    let (status, handle) = launched.expect("expected async portal launch");
    assert_eq!(status.availability, super::OsAdapterAvailability::Submitted);
    assert_eq!(status.backend, "org.freedesktop.portal.Print");
    assert!(stage_dir.is_none(), "stage dir ownership must transfer to background worker");
    assert!(stage_path.exists(), "staged PDF directory must remain alive while portal dialog is open");

    tx.send(Some(0)).map_err(|e| format!("send response: {e}"))?;
    let worker_status = handle.join().map_err(|_| String::from("portal worker panicked"))?;
    assert_eq!(worker_status.as_ref().map(|s| s.availability), Some(super::OsAdapterAvailability::Submitted));
    assert!(!stage_path.exists(), "staged PDF directory must be removed once portal response completes");

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn cb_1559_xdg_print_portal_failure_invokes_viewer_fallback_while_pdf_staged() -> Result<(), String> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FailingMockPortal {
        response: Option<u32>,
    }
    impl super::XdgPrintPortalAdapter for FailingMockPortal {
        fn sender_segment(&self) -> String {
            String::from("1_999")
        }
        fn subscribe_response(&mut self, _predicted_path: &str) -> bool {
            true
        }
        fn call_print(&mut self, _file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            Some(format!("/org/freedesktop/portal/desktop/request/1_999/{handle_token}"))
        }
        fn await_response(&mut self, _actual_handle_path: &str, _predicted_path: &str) -> Option<u32> {
            self.response
        }
    }

    for (tag, response) in [("code2", Some(2)), ("lost_reply", None)] {
        let root = std::env::temp_dir().join(format!("curvebook-cb1559-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
        let mut stage_dir = Some(super::StageDirGuard::create_in(&root, "print-dialog")?);
        let stage_path = stage_dir.as_ref().expect("stage dir").path().to_path_buf();
        let pdf_path = stage_path.join("Fallback.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.4\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;

        let saw_existing_pdf = Arc::new(AtomicBool::new(false));
        let saw_flag = Arc::clone(&saw_existing_pdf);
        let launched = super::printing::launch_xdg_print_portal_async_with_fallback(
            FailingMockPortal { response },
            &mut stage_dir,
            &pdf_path,
            "Fallback",
            move |guard, path, _title| {
                saw_flag.store(path.is_file(), Ordering::Release);
                if let Some(g) = guard.as_mut() {
                    g.disarm();
                }
                Some(super::OsAdapterStatus::submitted("xdg-open", "fallback preview"))
            },
        )?;
        let (_status, handle) = launched.expect("portal launch");
        let worker_status = handle.join().map_err(|_| String::from("portal worker panicked"))?;
        assert!(saw_existing_pdf.load(Ordering::Acquire), "staged PDF must exist when fallback runs ({tag})");
        assert_eq!(worker_status.as_ref().map(|s| s.backend.as_str()), Some("xdg-open"));
        assert!(pdf_path.is_file(), "disarmed stage dir must keep PDF alive for detached viewer ({tag})");
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn cb_1560_linux_clipboard_binary_stops_on_timeout_and_shares_deadline() {
    use std::time::Duration;

    let candidates = vec![
        super::OsCommandCandidate::new("wl-paste", &["--type", "image/png"]),
        super::OsCommandCandidate::new("wl-paste", &["--type", "image/jpeg"]),
        super::OsCommandCandidate::new("xclip", &["-o"]),
    ];
    let mut attempts = 0usize;
    let res = super::clipboard::read_linux_clipboard_binary_with_runner(&candidates, 1024, Duration::from_secs(2), |_cand, bounds| {
        attempts += 1;
        assert!(bounds.wall_timeout <= Duration::from_secs(2));
        assert!(bounds.idle_timeout <= Duration::from_secs(2));
        Err(String::from("command timed out after 2000 ms"))
    });
    assert!(res.is_none());
    assert_eq!(attempts, 1, "must abort immediately after a timeout instead of stacking timeouts across candidates");
}

#[test]
fn print_preview_with_launch_false_stages_without_spawning_viewer() {
    let bad_spool = PrintSpoolOutput { pdf_bytes: b"bad".to_vec(), page_count: 1, page_sizes_pt: vec![(612.0, 792.0)], scale_percent: 100.0 };
    assert!(super::open_os_print_preview_dialog_titled_with_launch(&bad_spool, "Bad", false).is_err());

    let valid_spool = PrintSpoolOutput {
        pdf_bytes: b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n".to_vec(),
        page_count: 1,
        page_sizes_pt: vec![(612.0, 792.0)],
        scale_percent: 100.0,
    };
    if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        let status = super::open_os_print_preview_dialog_titled_with_launch(&valid_spool, "Preview Figure", false)
            .expect("stage preview with allow_live_launch=false");
        assert_eq!(status.availability, OsAdapterAvailability::Unavailable);
        assert_eq!(status.backend, "os-print-preview");
        assert!(status.detail.contains("Preview-Figure.pdf"));
    }
}

#[test]
fn clipboard_bundle_from_scene_with_flavors_encodes_only_requested_formats() -> Result<(), String> {
    let scene = ChartScene::new("flavor-test", "Flavor Selective", 120.0, 80.0, None);

    let png_only = ClipboardBundle::from_scene_with_flavors(
        &scene,
        144,
        super::ClipboardFlavors { pdf: false, svg: false, html: false, png: true, tiff: false, emf: false },
    )?;
    assert_eq!(png_only.available_flavors(), vec!["png"]);
    assert!(png_only.pdf_bytes.is_empty());
    assert!(png_only.svg.is_empty());
    assert!(png_only.html.is_empty());
    assert!(png_only.tiff_bytes.is_none());
    assert!(png_only.emf_bytes.is_none());
    assert!(png_only.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let platform = ClipboardBundle::from_scene_for_platform(&scene, 144)?;
    #[cfg(target_os = "macos")]
    {
        assert!(!platform.pdf_bytes.is_empty());
        assert!(platform.tiff_bytes.is_some());
        assert!(platform.emf_bytes.is_none());
    }
    #[cfg(target_os = "windows")]
    {
        assert!(platform.pdf_bytes.is_empty());
        assert!(platform.tiff_bytes.is_none());
        assert!(platform.emf_bytes.is_some());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        assert!(!platform.png_bytes.is_empty());
        assert!(platform.pdf_bytes.is_empty());
        assert!(platform.svg.is_empty());
        assert!(platform.html.is_empty());
        assert!(platform.tiff_bytes.is_none());
        assert!(platform.emf_bytes.is_none());
    }

    // HTML-only bundle uses the raster PNG data URI without encoding discarded SVG.
    let html_only = ClipboardBundle::from_scene_with_flavors(
        &scene,
        144,
        super::ClipboardFlavors { pdf: false, svg: false, html: true, png: false, tiff: false, emf: false },
    )?;
    assert!(html_only.svg.is_empty());
    assert!(html_only.png_bytes.is_empty());
    assert!(html_only.html.contains("data:image/png;base64,"));
    assert!(!html_only.html.contains("<svg"));
    Ok(())
}

#[test]
fn windows_and_linux_clipboard_helpers_reject_oversized_and_unsafe_inputs() {
    // Windows EMF clipboard script empties clipboard when EMF-only, checks SetClipboardData
    // return handle, and frees HENHMETAFILE via DeleteEnhMetaFile when ownership is not transferred.
    let ps_script = super::clipboard::windows::PS_WRITE_PASTEBOARD;
    assert!(ps_script.contains("DeleteEnhMetaFile"));
    assert!(ps_script.contains("EmptyClipboard"));
    assert!(ps_script.contains("$setHandle = [LcEmfClip]::SetClipboardData(14, $hemf)"));
    assert!(ps_script.contains("if (-not $transferred)"));

    // Windows text clipboard prefers UTF-8 PowerShell Set-Clipboard / Get-Clipboard -Raw.
    let win_write = super::clipboard::windows_pasteboard_write_candidates();
    assert_eq!(win_write.first().map(|c| c.program.as_str()), Some("powershell"));
    let write_cmd = win_write[0].args.last().map(String::as_str).unwrap_or("");
    assert!(write_cmd.contains("InputEncoding = [System.Text.Encoding]::UTF8"));
    assert!(write_cmd.contains("Set-Clipboard"));
    assert_eq!(win_write.get(1).map(|c| c.program.as_str()), Some("clip"));

    let win_read = super::clipboard::windows_pasteboard_read_candidates();
    assert_eq!(win_read.first().map(|c| c.program.as_str()), Some("powershell"));
    let read_cmd = win_read[0].args.last().map(String::as_str).unwrap_or("");
    assert!(read_cmd.contains("OutputEncoding = [System.Text.Encoding]::UTF8"));
    assert!(read_cmd.contains("Get-Clipboard -Raw"));

    // Linux clipboard image candidates include PNG, JPEG, and TIFF for Wayland and X11.
    let linux_img = super::clipboard::linux_clipboard_image_candidates(true, true);
    let mimes: Vec<&str> = linux_img
        .iter()
        .filter_map(|c| c.args.windows(2).find_map(|w| if w[0] == "--type" || w[0] == "-t" { Some(w[1].as_str()) } else { None }))
        .collect();
    assert_eq!(mimes, vec!["image/png", "image/png", "image/jpeg", "image/jpeg", "image/tiff", "image/tiff"]);
}

#[test]
fn macos_pasteboard_candidates_enforce_utf8_locale_for_finder_launches() {
    for candidates in [super::clipboard::macos_pasteboard_write_candidates(), super::clipboard::macos_pasteboard_read_candidates()] {
        assert_eq!(candidates.len(), 2);
        for candidate in &candidates {
            assert!(
                candidate.env.iter().any(|(k, v)| k == "LANG" && v == "en_US.UTF-8"),
                "macOS pasteboard candidate `{}` must set LANG=en_US.UTF-8: {:?}",
                candidate.program,
                candidate.env
            );
            assert!(
                candidate.env.iter().any(|(k, v)| k == "LC_CTYPE" && v == "UTF-8"),
                "macOS pasteboard candidate `{}` must set LC_CTYPE=UTF-8: {:?}",
                candidate.program,
                candidate.env
            );
            assert!(
                candidate.env_remove.iter().any(|k| k == "LC_ALL"),
                "macOS pasteboard candidate `{}` must clear LC_ALL: {:?}",
                candidate.program,
                candidate.env_remove
            );
            assert!(
                candidate.env_remove.iter().any(|k| k == "__CF_USER_TEXT_ENCODING"),
                "macOS pasteboard candidate `{}` must clear __CF_USER_TEXT_ENCODING: {:?}",
                candidate.program,
                candidate.env_remove
            );
        }
    }

    #[cfg(unix)]
    {
        let probe = OsCommandCandidate::new("sh", &["-c", "printf '%s|%s|%s' \"$LANG\" \"$LC_CTYPE\" \"$__CF_USER_TEXT_ENCODING\""])
            .without_env("__CF_USER_TEXT_ENCODING")
            .with_env("LANG", "en_US.UTF-8")
            .with_env("LC_CTYPE", "UTF-8");
        let super::CandidateOutcome::Completed(out) = super::run_candidate(&probe, None, super::ProcessBounds::default()).expect("run env probe")
        else {
            panic!("expected sh probe to complete");
        };
        assert_eq!(String::from_utf8_lossy(&out.stdout), "en_US.UTF-8|UTF-8|");
    }
}
