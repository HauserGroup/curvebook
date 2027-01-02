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
fn manual_topic_urls_are_allowlisted_and_unlisted_variants_rejected() {
    use std::collections::BTreeSet;

    use super::{MANUAL_BASE_URL, MANUAL_TOPIC_URLS, ManualTopic, validate_external_url};

    assert!(!MANUAL_TOPIC_URLS.is_empty(), "MANUAL_TOPIC_URLS must not be empty");
    let mut seen_urls = BTreeSet::new();
    for entry in MANUAL_TOPIC_URLS {
        assert_eq!(entry.url, format!("{MANUAL_BASE_URL}{}#{}", entry.page_rel_html, entry.anchor));
        assert_eq!(entry.topic.url(), entry.url);
        assert_eq!(entry.topic.spec(), *entry);
        assert!(entry.source_doc.starts_with("docs/reference/") && entry.source_doc.ends_with(".md"));
        assert!(seen_urls.insert(entry.url), "duplicate manual topic URL `{}`", entry.url);
        assert!(validate_external_url(entry.url).is_ok(), "allowlisted manual URL `{}` must be accepted", entry.url);
    }

    let sample = ManualTopic::OneWayAnova.url();
    for bad in [
        format!("{sample}?utm_source=test"),
        format!("{sample}&x=1"),
        format!("{MANUAL_BASE_URL}analyses/column.html#nonexistent-anchor"),
        format!("{MANUAL_BASE_URL}analyses/column.html"),
        format!("{MANUAL_BASE_URL}../releases.html#analysis-one-way-anova"),
        String::from("https://evil.example/manual/latest/analyses/column.html#analysis-one-way-anova"),
        String::from("http://curvebook.org/manual/latest/analyses/column.html#analysis-one-way-anova"),
        String::from("javascript:alert(1)"),
        format!(" {sample} "),
    ] {
        assert!(validate_external_url(&bad).is_err(), "malformed/unlisted manual URL `{bad}` must be rejected");
    }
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
        warnings: Vec::new(),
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

#[test]
fn cleanup_all_stale_stage_dirs_sweeps_all_prefixes_respecting_print_age_and_live_pids() -> Result<(), String> {
    use std::time::{Duration, SystemTime};

    let root = std::env::temp_dir().join(format!("curvebook-all-stage-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

    let current_pid = std::process::id();
    let dead_pid = current_pid.saturating_add(100_000);
    let other_live_pid = current_pid.saturating_add(100_001);

    let make_dir = |name: &str| -> Result<std::path::PathBuf, String> {
        let p = root.join(name);
        std::fs::create_dir_all(&p).map_err(|e| format!("mkdir {name}: {e}"))?;
        std::fs::write(p.join("payload.bin"), b"data").map_err(|e| format!("write {name}: {e}"))?;
        Ok(p)
    };

    // Short-lived non-print prefixes from dead PID: must be removed immediately even when fresh.
    let mut dead_short_dirs = Vec::new();
    for prefix in ["pb-write", "pb-read-pdf", "pb-read-img", "pb-win", "open-url"] {
        dead_short_dirs.push(make_dir(&format!("curvebook-{prefix}-{dead_pid}-0000000000000001"))?);
    }

    // Current-PID short-lived dir: must NEVER be removed even if `now` is far in the future.
    let current_short = make_dir(&format!("curvebook-pb-write-{current_pid}-0000000000000002"))?;
    // Other live-PID short-lived dir: survives while fresh (< 600s), removed once >= 600s old.
    let other_live_short = make_dir(&format!("curvebook-open-url-{other_live_pid}-0000000000000003"))?;
    // Print staging dirs: survive while < 3600s even if PID is dead, removed once >= 3600s old.
    let print_preview = make_dir(&format!("curvebook-print-preview-{dead_pid}-0000000000000004"))?;
    let print_dialog = make_dir(&format!("curvebook-print-dialog-{dead_pid}-0000000000000005"))?;
    // Unrelated directory: must never be touched.
    let unrelated = make_dir("other-app-staging-dir")?;

    let pid_probe = |pid: u32| -> Option<bool> {
        if pid == dead_pid {
            Some(false)
        } else if pid == current_pid || pid == other_live_pid {
            Some(true)
        } else {
            None
        }
    };

    // Sweep 1 (fresh: now + 10s): removes all 5 dead-PID short-lived dirs, keeps print dirs + live short dirs + unrelated.
    let now_fresh = SystemTime::now() + Duration::from_secs(10);
    let removed_fresh = super::cleanup_all_stale_stage_dirs_in_with(&root, now_fresh, current_pid, &pid_probe);
    assert_eq!(removed_fresh, 5, "expected all 5 dead-PID short-lived dirs removed");
    for d in &dead_short_dirs {
        assert!(!d.exists(), "dead-PID stage dir {} must be removed", d.display());
    }
    assert!(current_short.is_dir(), "live current-PID dir must survive");
    assert!(other_live_short.is_dir(), "fresh other-live-PID dir must survive");
    assert!(print_preview.is_dir(), "fresh print-preview dir must survive");
    assert!(print_dialog.is_dir(), "fresh print-dialog dir must survive");
    assert!(unrelated.is_dir(), "unrelated dir must survive");

    // Sweep 2 (15 min later: >= 600s, < 3600s): removes other_live_short, keeps current_short and print dirs.
    let now_15m = SystemTime::now() + Duration::from_secs(900);
    let removed_15m = super::cleanup_all_stale_stage_dirs_in_with(&root, now_15m, current_pid, &pid_probe);
    assert_eq!(removed_15m, 1, "expected only aged non-current short-lived dir removed");
    assert!(!other_live_short.exists(), "aged non-current short-lived dir must be removed");
    assert!(current_short.is_dir(), "current-PID short-lived dir must NEVER be removed");
    assert!(print_preview.is_dir(), "15m-old print-preview dir must survive (< 3600s)");
    assert!(print_dialog.is_dir(), "15m-old print-dialog dir must survive (< 3600s)");

    // Sweep 3 (2 hours later: >= 3600s): removes print-preview and print-dialog, keeps current_short and unrelated.
    let now_2h = SystemTime::now() + Duration::from_secs(7200);
    let removed_2h = super::cleanup_all_stale_stage_dirs_in_with(&root, now_2h, current_pid, &pid_probe);
    assert_eq!(removed_2h, 2, "expected print-preview and print-dialog removed past 3600s");
    assert!(!print_preview.exists());
    assert!(!print_dialog.exists());
    assert!(current_short.is_dir(), "current-PID short-lived dir must still never be removed");
    assert!(unrelated.is_dir());

    // Real helper `cleanup_all_stale_stage_dirs_in` preserves current-PID dir and sweeps aged print dir.
    let old_print = make_dir(&format!("curvebook-print-preview-{current_pid}-0000000000000009"))?;
    let removed_real = super::cleanup_all_stale_stage_dirs_in(&root, SystemTime::now() + Duration::from_secs(7200));
    assert_eq!(removed_real, 1);
    assert!(!old_print.exists());
    assert!(current_short.is_dir());

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn windows_preview_launcher_removes_ps1_immediately_before_disarming_pdf_stage_dir() -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("curvebook-win-preview-ps1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

    // 1. Success path: `open_preview.ps1` exists while runner executes, is deleted immediately after
    //    runner returns, and the disarmed stage dir keeps only the staged PDF.
    let mut stage_dir = Some(super::StageDirGuard::create_in(&root, "print-preview")?);
    let stage_path = stage_dir.as_ref().expect("stage dir").path().to_path_buf();
    let pdf_path = stage_path.join("figure.pdf");
    std::fs::write(&pdf_path, b"%PDF-1.7\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;
    let ps1_path = stage_path.join("open_preview.ps1");

    let mut saw_ps1_during_run = false;
    let outcome = super::printing::run_windows_preview_with(&mut stage_dir, &pdf_path, |cand| {
        assert_eq!(cand.program, "powershell");
        saw_ps1_during_run = ps1_path.is_file();
        Ok(super::CandidateOutcome::Completed(curvebook_platform::process::ProcessOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            status_code: Some(0),
            success: true,
        }))
    })?;
    assert!(matches!(outcome, super::CandidateOutcome::Completed(_)));
    assert!(saw_ps1_during_run, "open_preview.ps1 must exist while powershell executes");
    assert!(!ps1_path.exists(), "open_preview.ps1 must be deleted immediately after powershell exits");
    drop(stage_dir);
    assert!(pdf_path.is_file(), "disarmed stage dir must keep PDF alive for detached viewer");
    assert!(!ps1_path.exists(), "open_preview.ps1 must not remain in disarmed stage dir");

    // 2. Error path: both `open_preview.ps1` and stage dir are cleaned up.
    let mut fail_stage = Some(super::StageDirGuard::create_in(&root, "print-preview")?);
    let fail_path = fail_stage.as_ref().expect("fail stage").path().to_path_buf();
    let fail_pdf = fail_path.join("figure.pdf");
    std::fs::write(&fail_pdf, b"%PDF-1.7\n%%EOF\n").map_err(|e| format!("write fail pdf: {e}"))?;
    let err = super::printing::run_windows_preview_with(&mut fail_stage, &fail_pdf, |_| Err(String::from("simulated powershell failure")));
    assert!(err.is_err());
    assert!(!fail_path.join("open_preview.ps1").exists(), "open_preview.ps1 must be deleted on error");
    drop(fail_stage);
    assert!(!fail_path.exists(), "armed stage dir must be deleted on error");

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn xdg_print_portal_caps_concurrency_enforces_timeout_and_cancels_on_shutdown() -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    struct CancellableMockPortal {
        rx: mpsc::Receiver<Option<u32>>,
        cancel_tx: Option<mpsc::Sender<Option<u32>>>,
        print_calls: Arc<AtomicUsize>,
    }

    impl super::XdgPrintPortalAdapter for CancellableMockPortal {
        fn sender_segment(&self) -> String {
            String::from("1_77")
        }
        fn subscribe_response(&mut self, _request_path: &str) -> bool {
            true
        }
        fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            self.print_calls.fetch_add(1, Ordering::SeqCst);
            Some(format!("/org/freedesktop/portal/desktop/request/1_77/{handle_token}"))
        }
        fn await_response(&mut self, _actual_handle_path: &str, _predicted_path: &str) -> Option<u32> {
            self.rx.recv().ok().flatten()
        }
        fn cancel_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
            let tx = self.cancel_tx.clone()?;
            Some(Box::new(move || {
                let _ = tx.send(None);
            }))
        }
    }

    let root = std::env::temp_dir().join(format!("curvebook-xdg-portal-bounds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

    let make_stage = |name: &str| -> Result<(Option<super::StageDirGuard>, std::path::PathBuf, std::path::PathBuf), String> {
        let guard = super::StageDirGuard::create_in(&root, "print-dialog")?;
        let dir = guard.path().to_path_buf();
        let pdf = dir.join(name);
        std::fs::write(&pdf, b"%PDF-1.7\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;
        Ok((Some(guard), dir, pdf))
    };

    // 1. Bounded response timeout unblocks waiting watcher, skips fallback, and deletes stage dir.
    let timeout_watchers = super::printing::XdgPortalWatchers::new(2, Duration::from_millis(60));
    let (mut stage_to, dir_to, pdf_to) = make_stage("timeout.pdf")?;
    let (tx_to, rx_to) = mpsc::channel();
    let print_calls = Arc::new(AtomicUsize::new(0));
    let fallback_ran = Arc::new(AtomicBool::new(false));
    let fb_flag = Arc::clone(&fallback_ran);
    let (_st, handle_to) = super::printing::launch_xdg_print_portal_async_in(
        &timeout_watchers,
        CancellableMockPortal { rx: rx_to, cancel_tx: Some(tx_to), print_calls: Arc::clone(&print_calls) },
        &mut stage_to,
        &pdf_to,
        "Timeout Test",
        move |_, _, _| {
            fb_flag.store(true, Ordering::Release);
            None
        },
    )?
    .expect("timeout portal launch");
    let res_to = handle_to.join().map_err(|_| String::from("timeout watcher panicked"))?;
    assert!(res_to.is_none(), "timed-out portal must return None");
    assert!(!fallback_ran.load(Ordering::Acquire), "timed-out portal must not launch surprise fallback viewer");
    assert!(!dir_to.exists(), "timed-out portal must drop StageDirGuard and delete temp PDF dir");
    assert_eq!(timeout_watchers.active_count(), 0);

    // 2. Concurrency cap rejects launches past max_concurrent WITHOUT sending D-Bus Print, and
    //    `shutdown()` immediately unblocks all active watchers and cleans up their StageDirGuards.
    let cap_watchers = super::printing::XdgPortalWatchers::new(2, Duration::from_secs(60));
    let cap_prints = Arc::new(AtomicUsize::new(0));
    let cap_fallbacks = Arc::new(AtomicUsize::new(0));
    let mut dirs = Vec::new();
    let mut handles = Vec::new();
    for idx in 0..2 {
        let (mut stg, dir, pdf) = make_stage(&format!("cap-{idx}.pdf"))?;
        let (tx, rx) = mpsc::channel();
        let fb_count = Arc::clone(&cap_fallbacks);
        let (_st, h) = super::printing::launch_xdg_print_portal_async_in(
            &cap_watchers,
            CancellableMockPortal { rx, cancel_tx: Some(tx), print_calls: Arc::clone(&cap_prints) },
            &mut stg,
            &pdf,
            "Cap Test",
            move |_, _, _| {
                fb_count.fetch_add(1, Ordering::SeqCst);
                None
            },
        )?
        .expect("within-cap portal launch");
        dirs.push(dir);
        handles.push(h);
    }
    assert_eq!(cap_watchers.active_count(), 2);
    assert_eq!(cap_prints.load(Ordering::SeqCst), 2);

    // 3rd launch exceeds cap: must return Ok(None) WITHOUT calling D-Bus `Print`.
    let (mut stg_over, _dir_over, pdf_over) = make_stage("over-cap.pdf")?;
    let (tx_over, rx_over) = mpsc::channel();
    let over = super::printing::launch_xdg_print_portal_async_in(
        &cap_watchers,
        CancellableMockPortal { rx: rx_over, cancel_tx: Some(tx_over), print_calls: Arc::clone(&cap_prints) },
        &mut stg_over,
        &pdf_over,
        "Over Cap",
        |_, _, _| None,
    )?;
    assert!(over.is_none(), "launch past concurrency cap must return Ok(None)");
    assert_eq!(cap_prints.load(Ordering::SeqCst), 2, "must not send D-Bus Print when concurrency cap is full");
    assert!(stg_over.is_some(), "stage dir must remain owned by caller when portal capacity is full");
    drop(stg_over);

    // Shutdown unblocks both active watchers, skips fallback, and cleans up their StageDirGuards.
    assert!(cap_watchers.shutdown(Duration::from_secs(2)), "shutdown must drain all active portal watchers");
    for h in handles {
        let out = h.join().map_err(|_| String::from("watcher panicked on shutdown"))?;
        assert!(out.is_none());
    }
    assert_eq!(cap_fallbacks.load(Ordering::SeqCst), 0, "shutdown must not launch fallback viewers");
    for d in &dirs {
        assert!(!d.exists(), "shutdown must drop StageDirGuard and delete {}", d.display());
    }

    // Launches after shutdown return Err (never Ok(None), so `open_os_print_dialog_impl` aborts
    // cleanly instead of falling through to `xdg-open` during exit) without sending D-Bus Print.
    let (mut stg_after, dir_after, pdf_after) = make_stage("after-shutdown.pdf")?;
    let (tx_after, rx_after) = mpsc::channel();
    let after = super::printing::launch_xdg_print_portal_async_in(
        &cap_watchers,
        CancellableMockPortal { rx: rx_after, cancel_tx: Some(tx_after), print_calls: Arc::clone(&cap_prints) },
        &mut stg_after,
        &pdf_after,
        "After Shutdown",
        |_, _, _| None,
    );
    assert!(
        matches!(after, Err(ref msg) if msg.contains("shutting down")),
        "launch after shutdown must return Err to prevent xdg-open fallback during exit"
    );
    assert_eq!(cap_prints.load(Ordering::SeqCst), 2);
    drop(stg_after);
    assert!(!dir_after.exists(), "armed stage dir must be cleaned up on shutdown rejection");

    // Racing shutdown between D-Bus `Print` and `arm_slot` also returns Err, invokes cancel_handle,
    // and keeps stage_dir armed so `open_os_print_dialog_impl` does not fall through to `xdg-open`.
    struct ShutdownDuringPrintPortal {
        watchers: super::printing::XdgPortalWatchers,
        cancelled_called: Arc<AtomicBool>,
    }
    impl super::XdgPrintPortalAdapter for ShutdownDuringPrintPortal {
        fn sender_segment(&self) -> String {
            String::from("1_88")
        }
        fn subscribe_response(&mut self, _request_path: &str) -> bool {
            true
        }
        fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            let _ = self.watchers.shutdown(Duration::from_millis(50));
            Some(format!("/org/freedesktop/portal/desktop/request/1_88/{handle_token}"))
        }
        fn await_response(&mut self, _actual_handle_path: &str, _predicted_path: &str) -> Option<u32> {
            None
        }
        fn cancel_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
            let flag = Arc::clone(&self.cancelled_called);
            Some(Box::new(move || flag.store(true, Ordering::Release)))
        }
    }
    let race_watchers = super::printing::XdgPortalWatchers::new(2, Duration::from_secs(60));
    let race_cancel_called = Arc::new(AtomicBool::new(false));
    let (mut stg_race, dir_race, pdf_race) = make_stage("race-shutdown.pdf")?;
    let race_res = super::printing::launch_xdg_print_portal_async_in(
        &race_watchers,
        ShutdownDuringPrintPortal { watchers: race_watchers.clone(), cancelled_called: Arc::clone(&race_cancel_called) },
        &mut stg_race,
        &pdf_race,
        "Race Shutdown",
        |_, _, _| None,
    );
    assert!(
        matches!(race_res, Err(ref msg) if msg.contains("shutting down")),
        "shutdown racing between Print and arm_slot must return Err to prevent xdg-open fallback"
    );
    assert!(race_cancel_called.load(Ordering::Acquire), "cancel_handle must be invoked when arm_slot observes shutdown");
    assert!(stg_race.is_some(), "stage_dir must remain armed on shutdown race");
    drop(stg_race);
    assert!(!dir_race.exists(), "stage_dir must delete temp PDF dir when dropped after shutdown race");

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn linux_clipboard_bundle_shares_deadline_and_aborts_immediately_on_error() {
    use std::time::Duration;

    let payloads = vec![
        ("image/png", "png", vec![0x89, b'P', b'N', b'G']),
        ("application/pdf", "pdf", b"%PDF-1.7".to_vec()),
        ("image/svg+xml", "svg", b"<svg/>".to_vec()),
    ];

    // 1. Timeout or I/O error aborts immediately on attempt 1 instead of stacking across 6 candidates.
    let mut attempts = 0usize;
    let err =
        super::clipboard::linux::write_linux_clipboard_bundle_with_runner(&payloads, true, true, Duration::from_secs(10), |_cand, _bytes, bounds| {
            attempts += 1;
            assert!(bounds.wall_timeout <= Duration::from_secs(10));
            assert!(bounds.idle_timeout <= Duration::from_secs(10));
            Err(String::from("`wl-copy` timed out after 10000ms (wall deadline exceeded)"))
        })
        .expect_err("timeout must return Err instead of swallowing across remaining candidates");
    assert_eq!(attempts, 1, "must stop immediately on timeout/I/O error");
    assert!(err.contains("timed out"));

    // 2. ProgramNotFound on wl-copy falls through cleanly to xclip within the shared deadline.
    let mut seen_programs = Vec::new();
    let status =
        super::clipboard::linux::write_linux_clipboard_bundle_with_runner(&payloads, true, true, Duration::from_secs(10), |cand, _bytes, bounds| {
            seen_programs.push(cand.program.clone());
            assert!(bounds.wall_timeout <= Duration::from_secs(10));
            if cand.program == "wl-copy" {
                Ok(super::CandidateOutcome::NotFound)
            } else {
                Ok(super::CandidateOutcome::Completed(curvebook_platform::process::ProcessOutput {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    status_code: Some(0),
                    success: true,
                }))
            }
        })
        .expect("xclip fallback after wl-copy NotFound");
    assert_eq!(seen_programs, vec!["wl-copy", "xclip"]);
    assert_eq!(status.availability, OsAdapterAvailability::Submitted);
    assert_eq!(status.backend, "xclip");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn xdg_print_portal_retains_reaps_and_joins_worker_and_timer_handles_on_shutdown() -> Result<(), String> {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    struct TrackedMockPortal {
        rx: mpsc::Receiver<Option<u32>>,
        cancel_tx: Option<mpsc::Sender<Option<u32>>>,
    }
    impl super::XdgPrintPortalAdapter for TrackedMockPortal {
        fn sender_segment(&self) -> String {
            String::from("1_55")
        }
        fn subscribe_response(&mut self, _request_path: &str) -> bool {
            true
        }
        fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
            Some(format!("/org/freedesktop/portal/desktop/request/1_55/{handle_token}"))
        }
        fn await_response(&mut self, _actual_handle_path: &str, _predicted_path: &str) -> Option<u32> {
            self.rx.recv().ok().flatten()
        }
        fn cancel_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
            let tx = self.cancel_tx.clone()?;
            Some(Box::new(move || {
                let _ = tx.send(None);
            }))
        }
    }

    let root = std::env::temp_dir().join(format!("curvebook-xdg-portal-handles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

    let make_stage = |name: &str| -> Result<(Option<super::StageDirGuard>, std::path::PathBuf, std::path::PathBuf), String> {
        let guard = super::StageDirGuard::create_in(&root, "print-dialog")?;
        let dir = guard.path().to_path_buf();
        let pdf = dir.join(name);
        std::fs::write(&pdf, b"%PDF-1.7\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;
        Ok((Some(guard), dir, pdf))
    };

    // 1. Tracked launches retain worker + timer handles, reap finished handles on subsequent
    //    launches (never accumulating), and cleanly join both worker and timer handles on shutdown.
    let watchers = super::printing::XdgPortalWatchers::new(2, Duration::from_secs(60));
    let (mut stg1, dir1, pdf1) = make_stage("first.pdf")?;
    let (tx1, rx1) = mpsc::channel();
    let status1 = super::printing::launch_xdg_print_portal_async_tracked_in(
        &watchers,
        TrackedMockPortal { rx: rx1, cancel_tx: Some(tx1.clone()) },
        &mut stg1,
        &pdf1,
        "First",
        |_, _, _| None,
    )?;
    assert!(status1.is_some());
    assert_eq!(watchers.active_count(), 1);
    assert_eq!(watchers.retained_worker_count(), 1);
    assert!(watchers.has_timer_handle());

    // Finish first worker normally and wait until its slot releases and thread exits.
    tx1.send(Some(0)).map_err(|e| format!("send response 1: {e}"))?;
    let wait_deadline = Instant::now() + Duration::from_secs(2);
    while watchers.active_count() != 0 && Instant::now() < wait_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(watchers.active_count(), 0);
    assert!(!dir1.exists(), "completed portal worker must clean up staged directory");
    // Give the exited worker thread a brief window to complete thread teardown so `is_finished()` is true.
    std::thread::sleep(Duration::from_millis(20));

    // Launch second worker: must reap the finished first worker handle instead of accumulating.
    let (mut stg2, dir2, pdf2) = make_stage("second.pdf")?;
    let (tx2, rx2) = mpsc::channel();
    let status2 = super::printing::launch_xdg_print_portal_async_tracked_in(
        &watchers,
        TrackedMockPortal { rx: rx2, cancel_tx: Some(tx2) },
        &mut stg2,
        &pdf2,
        "Second",
        |_, _, _| None,
    )?;
    assert!(status2.is_some());
    assert_eq!(watchers.active_count(), 1);
    assert_eq!(watchers.retained_worker_count(), 1, "finished worker handle must be reaped before accumulating");

    // Shutdown cancels and joins both the active worker and the timer thread.
    assert!(watchers.shutdown(Duration::from_secs(2)), "shutdown must drain and join active tracked worker");
    assert_eq!(watchers.active_count(), 0);
    assert_eq!(watchers.retained_worker_count(), 0, "shutdown must join all drained worker handles");
    assert!(!watchers.has_timer_handle(), "shutdown must join timer handle");
    assert!(!dir2.exists(), "shutdown must remove staged directory of cancelled worker");

    // 2. Hung worker (ignores cancel) must remain bounded by `max_wait` without blocking shutdown forever.
    let hung_watchers = super::printing::XdgPortalWatchers::new(2, Duration::from_secs(60));
    let (mut stg_hung, _dir_hung, pdf_hung) = make_stage("hung.pdf")?;
    let (tx_hung, rx_hung) = mpsc::channel();
    let status_hung = super::printing::launch_xdg_print_portal_async_tracked_in(
        &hung_watchers,
        TrackedMockPortal { rx: rx_hung, cancel_tx: None },
        &mut stg_hung,
        &pdf_hung,
        "Hung",
        |_, _, _| None,
    )?;
    assert!(status_hung.is_some());
    let start = Instant::now();
    assert!(!hung_watchers.shutdown(Duration::from_millis(60)), "hung worker must report incomplete drain");
    assert!(start.elapsed() < Duration::from_secs(1), "shutdown must stay bounded on hung D-Bus thread: {:?}", start.elapsed());
    assert!(!hung_watchers.has_timer_handle(), "timer thread must still exit and join cleanly on shutdown");
    assert_eq!(hung_watchers.retained_worker_count(), 1, "hung worker handle must not be joined indefinitely");

    // Unblock the mock hung thread so the test leaves no lingering threads behind.
    let _ = tx_hung.send(None);
    let unblock_deadline = Instant::now() + Duration::from_secs(2);
    while hung_watchers.active_count() != 0 && Instant::now() < unblock_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(hung_watchers.shutdown(Duration::from_secs(1)), "re-running shutdown after unblock must join remaining worker");
    assert_eq!(hung_watchers.retained_worker_count(), 0);

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
