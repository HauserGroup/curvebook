//! FD4 canonical single-column (`252 × 180 pt`) figure reference gallery & HTML diff reviewer.
//!
//! Usage:
//!   cargo run -p curvebook-chart --example figure_gallery -- [OPTIONS]
//!
//! Options:
//!   --out <DIR>             Output directory (default: target/figure_gallery)
//!   --baseline <DIR>        Baseline SVG directory for side-by-side HTML diff review
//!   --update-baseline       Write/update the baseline directory with current SVGs
//!   --no-monochrome         Skip Monochrome Print comparison SVGs
//!   -h, --help              Print usage information

#[path = "figure_gallery_parts/fixtures.rs"]
mod fixtures;
#[path = "figure_gallery_parts/svg_emit.rs"]
mod svg_emit;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use curvebook_chart::scene::fnv1a_64;
use curvebook_chart::{ChartScene, PreflightIssue, ScenePrimitive, compile_graph, preflight_check_scene};
use curvebook_palette::PaletteId;

use self::fixtures::{GalleryCase, SINGLE_COLUMN_SIZE_PT, build_all_canonical_cases};
use self::svg_emit::{escape_xml, scene_to_svg};

struct CliArgs {
    out_dir: PathBuf,
    baseline_dir: Option<PathBuf>,
    update_baseline: bool,
    include_monochrome: bool,
    show_help: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffStatus {
    NoBaseline,
    New,
    Unchanged,
    Changed,
}

struct RenderedEntry {
    id: &'static str,
    title: &'static str,
    family: &'static str,
    svg: String,
    mono_svg: Option<String>,
    baseline_svg: Option<String>,
    diff_status: DiffStatus,
    current_hash: u64,
    baseline_hash: Option<u64>,
    primitive_count: usize,
    path_count: usize,
    text_count: usize,
    warning_count: usize,
    preflight_issues: Vec<PreflightIssue>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut out_dir = PathBuf::from("target/figure_gallery");
    let mut baseline_dir: Option<PathBuf> = None;
    let mut update_baseline = false;
    let mut include_monochrome = true;
    let mut show_help = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                let val = args.next().ok_or_else(|| String::from("--out requires a directory path"))?;
                out_dir = PathBuf::from(val);
            }
            "--baseline" => {
                let val = args.next().ok_or_else(|| String::from("--baseline requires a directory path"))?;
                baseline_dir = Some(PathBuf::from(val));
            }
            "--update-baseline" => update_baseline = true,
            "--no-monochrome" => include_monochrome = false,
            "-h" | "--help" => show_help = true,
            other => return Err(format!("unknown argument `{other}` (pass --help for usage)")),
        }
    }
    Ok(CliArgs { out_dir, baseline_dir, update_baseline, include_monochrome, show_help })
}

fn count_primitives(scene: &ChartScene) -> (usize, usize) {
    let mut paths = 0_usize;
    let mut texts = 0_usize;
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { .. } => paths += 1,
            ScenePrimitive::Text(_) => texts += 1,
            ScenePrimitive::RasterImage(_)
            | ScenePrimitive::PushClip { .. }
            | ScenePrimitive::PopClip
            | ScenePrimitive::PushGroup { .. }
            | ScenePrimitive::PopGroup => {}
        }
    }
    (paths, texts)
}

fn render_case(case: &GalleryCase, baseline_dir: Option<&Path>, include_monochrome: bool) -> Result<RenderedEntry, String> {
    let scene = compile_graph(&case.graph, &case.doc).map_err(|e| format!("{}: compile failed: {e}", case.id))?;
    let svg = scene_to_svg(&scene)?;
    let current_hash = fnv1a_64(svg.as_bytes());
    let preflight_issues = preflight_check_scene(&scene);
    let (path_count, text_count) = count_primitives(&scene);

    let mono_svg = if include_monochrome {
        let mut mono_graph = case.graph.clone();
        mono_graph.spec.set_palette(PaletteId::MonochromePrint);
        let mono_scene = compile_graph(&mono_graph, &case.doc).map_err(|e| format!("{} mono: compile failed: {e}", case.id))?;
        Some(scene_to_svg(&mono_scene)?)
    } else {
        None
    };

    let (baseline_svg, baseline_hash, diff_status) = match baseline_dir {
        Some(dir) => {
            let p = dir.join(format!("{}.svg", case.id));
            match std::fs::read_to_string(&p) {
                Ok(prev) => {
                    let h = fnv1a_64(prev.as_bytes());
                    let status = if prev == svg { DiffStatus::Unchanged } else { DiffStatus::Changed };
                    (Some(prev), Some(h), status)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, None, DiffStatus::New),
                Err(e) => return Err(format!("read baseline `{}`: {e}", p.display())),
            }
        }
        None => (None, None, DiffStatus::NoBaseline),
    };

    Ok(RenderedEntry {
        id: case.id,
        title: case.title,
        family: case.family,
        svg,
        mono_svg,
        baseline_svg,
        diff_status,
        current_hash,
        baseline_hash,
        primitive_count: scene.primitives.len(),
        path_count,
        text_count,
        warning_count: scene.warnings.len(),
        preflight_issues,
    })
}

fn build_html_report(entries: &[RenderedEntry], baseline_label: Option<&str>) -> String {
    let total = entries.len();
    let changed = entries.iter().filter(|e| e.diff_status == DiffStatus::Changed).count();
    let added = entries.iter().filter(|e| e.diff_status == DiffStatus::New).count();
    let clean = entries.iter().filter(|e| e.preflight_issues.is_empty()).count();

    let mut html = String::with_capacity(entries.len().saturating_mul(16 * 1024));
    html.push_str(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\"/>\n\
         <title>CurveBook FD4 Figure Reference Gallery</title>\n<style>\n\
         body{font-family:system-ui,-apple-system,sans-serif;margin:20px;background:#f6f7f9;color:#1b1f24}\n\
         header{display:flex;flex-wrap:wrap;gap:12px;align-items:center;justify-content:space-between;background:#fff;border:1px solid #d0d7de;border-radius:8px;padding:12px 16px;margin-bottom:16px}\n\
         .stats{display:flex;gap:10px;font-size:13px}\n\
         .pill{padding:3px 9px;border-radius:999px;font-weight:600;background:#eaeef2}\n\
         .pill.ok{background:#dafbe1;color:#116329}.pill.warn{background:#fff8c5;color:#7d4e00}.pill.chg{background:#ffebe9;color:#82071e}\n\
         .controls button{margin-right:6px;padding:5px 10px;border:1px solid #d0d7de;border-radius:6px;background:#fff;cursor:pointer}\n\
         .controls button.active{background:#0969da;color:#fff;border-color:#0969da}\n\
         .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(560px,1fr));gap:14px}\n\
         .card{background:#fff;border:1px solid #d0d7de;border-radius:8px;padding:12px}\n\
         .card-head{display:flex;justify-content:space-between;align-items:baseline;gap:8px;margin-bottom:8px}\n\
         .meta{font-size:12px;color:#57606a;margin-bottom:8px}\n\
         .panes{display:flex;flex-wrap:wrap;gap:10px;align-items:flex-start}\n\
         .pane{border:1px solid #d8dee4;border-radius:4px;padding:6px;background:#fff}\n\
         .pane h4{margin:0 0 4px 0;font-size:11px;color:#57606a;text-transform:uppercase}\n\
         .svg-box svg{display:block;width:252pt;height:180pt}\n\
         body.zoom2 .svg-box svg{width:378pt;height:270pt}\n\
         .diff-stack{position:relative;width:252pt;height:180pt;background:#fff}\n\
         body.zoom2 .diff-stack{width:378pt;height:270pt}\n\
         .diff-stack .layer{position:absolute;inset:0}\n\
         .diff-stack .layer.top{mix-blend-mode:difference}\n\
         .issues{margin:6px 0 0 0;padding-left:16px;font-size:12px;color:#7d4e00}\n\
         .hidden{display:none}\n\
         </style>\n</head>\n<body>\n<header>\n<div><strong>FD4 Canonical Figure Reference Gallery</strong> \
         <span class=\"meta\">Single-column 252 × 180 pt (89 × 63.5 mm)</span></div>\n<div class=\"stats\">\n",
    );
    let _ = writeln!(html, "<span class=\"pill\">{total} figures</span>");
    let _ = writeln!(html, "<span class=\"pill ok\">{clean}/{total} preflight clean</span>");
    if let Some(base) = baseline_label {
        let _ = writeln!(html, "<span class=\"pill\">baseline: {}</span>", escape_xml(base));
        let _ = writeln!(html, "<span class=\"pill chg\">{changed} changed</span>");
        let _ = writeln!(html, "<span class=\"pill warn\">{added} new</span>");
    }
    html.push_str(
        "</div>\n<div class=\"controls\">\n\
         <button class=\"active\" onclick=\"filterCards('all', this)\">All</button>\n\
         <button onclick=\"filterCards('changed', this)\">Changed</button>\n\
         <button onclick=\"filterCards('preflight', this)\">Preflight Issues</button>\n\
         <button onclick=\"document.body.classList.toggle('zoom2')\">Toggle 1.5x Zoom</button>\n\
         </div>\n</header>\n<div class=\"grid\">\n",
    );

    for e in entries {
        let status_pill = match e.diff_status {
            DiffStatus::NoBaseline => "<span class=\"pill\">no baseline</span>",
            DiffStatus::New => "<span class=\"pill warn\">NEW</span>",
            DiffStatus::Unchanged => "<span class=\"pill ok\">UNCHANGED</span>",
            DiffStatus::Changed => "<span class=\"pill chg\">CHANGED</span>",
        };
        let is_changed = matches!(e.diff_status, DiffStatus::Changed | DiffStatus::New);
        let has_issues = !e.preflight_issues.is_empty();
        let _ = writeln!(
            html,
            "<section class=\"card\" data-changed=\"{is_changed}\" data-issues=\"{has_issues}\">\n\
             <div class=\"card-head\"><div><strong>{}</strong> <span class=\"meta\">({})</span></div><div>{status_pill}</div></div>",
            escape_xml(e.title),
            escape_xml(e.family),
        );
        let base_hash_txt = e.baseline_hash.map_or_else(|| String::from("-"), |h| format!("{h:016x}"));
        let _ = writeln!(
            html,
            "<div class=\"meta\">id: <code>{}</code> · prims: {} (paths: {}, text: {}) · warnings: {} · hash: <code>{:016x}</code> (base: <code>{base_hash_txt}</code>)</div>",
            escape_xml(e.id),
            e.primitive_count,
            e.path_count,
            e.text_count,
            e.warning_count,
            e.current_hash,
        );
        html.push_str("<div class=\"panes\">\n");
        if let Some(base_svg) = &e.baseline_svg {
            let _ = writeln!(html, "<div class=\"pane\"><h4>Baseline</h4><div class=\"svg-box\">{base_svg}</div></div>");
        }
        let _ = writeln!(html, "<div class=\"pane\"><h4>Current</h4><div class=\"svg-box\">{}</div></div>", e.svg);
        if let Some(base_svg) = &e.baseline_svg
            && e.diff_status == DiffStatus::Changed
        {
            let _ = writeln!(
                html,
                "<div class=\"pane\"><h4>Pixel Diff (invert=0)</h4><div class=\"diff-stack\"><div class=\"layer svg-box\">{base_svg}</div><div class=\"layer top svg-box\">{}</div></div></div>",
                e.svg
            );
        }
        if let Some(mono) = &e.mono_svg {
            let _ = writeln!(html, "<div class=\"pane\"><h4>Monochrome Print</h4><div class=\"svg-box\">{mono}</div></div>");
        }
        html.push_str("</div>\n");
        if !e.preflight_issues.is_empty() {
            html.push_str("<ul class=\"issues\">\n");
            for iss in &e.preflight_issues {
                let _ = writeln!(html, "<li><code>{}</code>: {}</li>", escape_xml(&iss.code), escape_xml(&iss.message));
            }
            html.push_str("</ul>\n");
        }
        html.push_str("</section>\n");
    }

    html.push_str(
        "</div>\n<script>\n\
         function filterCards(mode, btn){\n\
           document.querySelectorAll('.controls button').forEach(b=>b.classList.remove('active'));\n\
           btn.classList.add('active');\n\
           document.querySelectorAll('.card').forEach(c=>{\n\
             const show = mode==='all' || (mode==='changed' && c.dataset.changed==='true') || (mode==='preflight' && c.dataset.issues==='true');\n\
             c.classList.toggle('hidden', !show);\n\
           });\n\
         }\n</script>\n</body>\n</html>\n",
    );
    html
}

fn run() -> Result<(), String> {
    let cli = parse_args()?;
    if cli.show_help {
        println!(
            "FD4 Canonical Figure Reference Gallery ({}x{} pt)\n\
             Usage: cargo run -p curvebook-chart --example figure_gallery -- [--out DIR] [--baseline DIR] [--update-baseline] [--no-monochrome]",
            SINGLE_COLUMN_SIZE_PT.width, SINGLE_COLUMN_SIZE_PT.height
        );
        return Ok(());
    }

    let default_base = cli.out_dir.join("baseline");
    let effective_baseline = cli.baseline_dir.clone().or_else(|| default_base.exists().then_some(default_base.clone()));
    let current_dir = cli.out_dir.join("current");
    std::fs::create_dir_all(&current_dir).map_err(|e| format!("create `{}`: {e}", current_dir.display()))?;

    let cases = build_all_canonical_cases()?;
    let mut entries = Vec::with_capacity(cases.len());
    for case in &cases {
        let entry = render_case(case, effective_baseline.as_deref(), cli.include_monochrome)?;
        let cur_path = current_dir.join(format!("{}.svg", entry.id));
        std::fs::write(&cur_path, &entry.svg).map_err(|e| format!("write `{}`: {e}", cur_path.display()))?;
        if let Some(mono) = &entry.mono_svg {
            let mono_path = current_dir.join(format!("{}_mono.svg", entry.id));
            std::fs::write(&mono_path, mono).map_err(|e| format!("write `{}`: {e}", mono_path.display()))?;
        }
        entries.push(entry);
    }

    if cli.update_baseline {
        let target_base = cli.baseline_dir.as_ref().unwrap_or(&default_base);
        std::fs::create_dir_all(target_base).map_err(|e| format!("create `{}`: {e}", target_base.display()))?;
        for entry in &entries {
            let b_path = target_base.join(format!("{}.svg", entry.id));
            std::fs::write(&b_path, &entry.svg).map_err(|e| format!("write `{}`: {e}", b_path.display()))?;
        }
    }

    let base_label = effective_baseline.as_ref().map(|p| p.display().to_string());
    let html = build_html_report(&entries, base_label.as_deref());
    let html_path = cli.out_dir.join("index.html");
    std::fs::write(&html_path, html).map_err(|e| format!("write `{}`: {e}", html_path.display()))?;

    let changed = entries.iter().filter(|e| e.diff_status == DiffStatus::Changed).count();
    let preflight_clean = entries.iter().filter(|e| e.preflight_issues.is_empty()).count();
    println!(
        "figure_gallery: rendered {} canonical 252x180pt figures ({preflight_clean}/{} preflight-clean, {changed} changed vs baseline) -> {}",
        entries.len(),
        entries.len(),
        html_path.display()
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("figure_gallery error: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}
