//! `curvebook-cli thumbnail [--size <N>] <INPUT> <OUTPUT>` implementation.
//!
//! Fast-path extracts and downscales an embedded `preview.png` (or `.prism`
//! preview entry) via [`curvebook_format::thumbnail`] without loading the full
//! document. When no embedded preview exists, falls back to loading the project
//! and rendering its primary graph or layout via `curvebook-render`.

use std::path::Path;

use curvebook_doc::ProjectDocument;
use curvebook_engine::services::{
    LoadedProject, compile_visual_scene_for_sheet, load_project_from_bytes_with_xlsx_options, resolve_visual_sheet_by_name_or_id, with_file_hook_path,
};
use curvebook_engine::{ExternalPathPolicy, WriteGuardContext, WriteTargetKind};
use curvebook_format::registry::FormatRegistry;
use curvebook_format::thumbnail::{DEFAULT_THUMBNAIL_SIZE, MAX_THUMBNAIL_ARCHIVE_BYTES, clamp_thumbnail_size, extract_embedded_preview_png_file};
use curvebook_render::{RenderTargetSpec, encode_png, render_scene};

use crate::FlagCursor;
use crate::cmd_convert::run_guarded_cli;
use crate::error::CliError;

/// Default maximum edge length (in pixels) for embedded `preview.png` thumbnails
/// written alongside `.curvebook` archives on save.
pub const EMBEDDED_SAVE_PREVIEW_SIZE: u32 = 512;

const THUMBNAIL_USAGE: &str = "usage: curvebook-cli thumbnail [--size <16..=1024>] <input> <output>";

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThumbnailArgs {
    size: u32,
    input: String,
    output: String,
}

fn parse_thumbnail_args(args: &[String]) -> Result<ThumbnailArgs, CliError> {
    let mut size = DEFAULT_THUMBNAIL_SIZE;
    let mut positionals = Vec::new();
    let mut cursor = FlagCursor::new(args);
    let mut after_double_dash = false;

    while let Some(arg) = cursor.peek() {
        if !after_double_dash && arg == "--" {
            let _ = cursor.next_arg();
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && let Some(raw) = cursor.take_value("--size", "--size requires an integer pixel size")? {
            let parsed: u32 = raw.trim().parse().map_err(|_| CliError::Usage(format!("invalid --size `{raw}` (expected positive integer)")))?;
            size = clamp_thumbnail_size(parsed);
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            return Err(CliError::Usage(format!("unknown flag `{arg}`\n\n{THUMBNAIL_USAGE}")));
        }
        if let Some(pos) = cursor.next_arg() {
            positionals.push(pos.to_owned());
        }
    }

    let mut iter = positionals.into_iter();
    let (Some(input), Some(output), None) = (iter.next(), iter.next(), iter.next()) else {
        return Err(CliError::Usage(String::from(THUMBNAIL_USAGE)));
    };
    if input.trim().is_empty() || output.trim().is_empty() {
        return Err(CliError::Usage(String::from(THUMBNAIL_USAGE)));
    }
    Ok(ThumbnailArgs { size, input, output })
}

fn is_pzfx_path(path: &Path) -> bool {
    path.extension().and_then(std::ffi::OsStr::to_str).is_some_and(|ext| ext.eq_ignore_ascii_case("pzfx"))
}

/// Compute aspect-preserving `(width_px, height_px)` for a scene with dimensions
/// `width_pt x height_pt`, fitting within `target_size x target_size` (clamped to `16..=1024`).
#[must_use]
pub fn scene_thumbnail_dimensions(width_pt: f64, height_pt: f64, target_size: u32) -> (u32, u32) {
    let cap = clamp_thumbnail_size(target_size);
    let w_pt = if width_pt.is_finite() && width_pt > 0.0 { width_pt } else { 1.0 };
    let h_pt = if height_pt.is_finite() && height_pt > 0.0 { height_pt } else { 1.0 };
    if w_pt >= h_pt {
        let scaled = (f64::from(cap) * (h_pt / w_pt)).round();
        let h = if scaled.is_finite() && scaled >= 1.0 { (scaled as u32).min(cap) } else { 1 };
        (cap, h)
    } else {
        let scaled = (f64::from(cap) * (w_pt / h_pt)).round();
        let w = if scaled.is_finite() && scaled >= 1.0 { (scaled as u32).min(cap) } else { 1 };
        (w, cap)
    }
}

/// Render the primary graph or layout of `doc` to a bounded PNG thumbnail of maximum edge
/// `target_size` (clamped to `16..=1024`).
///
/// # Errors
/// Returns [`CliError`] when `doc` has no renderable graph or layout, or when scene
/// compilation, rasterization, or PNG encoding fails.
pub fn render_project_thumbnail_png(doc: &ProjectDocument, target_size: u32) -> Result<Vec<u8>, CliError> {
    let sheet_id = resolve_visual_sheet_by_name_or_id(doc, None)?;
    let scene = compile_visual_scene_for_sheet(doc, &sheet_id)?;
    let (width_px, height_px) = scene_thumbnail_dimensions(scene.width_pt, scene.height_pt, target_size);
    let img = render_scene(&scene, RenderTargetSpec { width_px, height_px, dpi: 72 })?;
    let png = encode_png(&img)?;
    Ok(png)
}

/// Best-effort bounded PNG preview renderer for embedding `preview.png` into saved
/// `.curvebook` archives. Returns `None` if the project has no graph/layout or rendering fails.
#[must_use]
pub fn render_embedded_preview_png_best_effort(doc: &ProjectDocument) -> Option<Vec<u8>> {
    if doc.graph_sheets.is_empty() && doc.layout_sheets.is_empty() {
        return None;
    }
    let png = render_project_thumbnail_png(doc, EMBEDDED_SAVE_PREVIEW_SIZE).ok()?;
    curvebook_format::thumbnail::validate_embedded_preview_png(&png).ok()?;
    Some(png)
}

fn load_thumbnail_fallback_no_follow(in_path: &Path) -> Result<LoadedProject, CliError> {
    let limit = FormatRegistry::default_registry()
        .importer_for_path_with_dir_state(in_path, false, false)
        .map_or(MAX_THUMBNAIL_ARCHIVE_BYTES, |importer| importer.max_input_bytes().min(MAX_THUMBNAIL_ARCHIVE_BYTES));
    let Some(bytes) = curvebook_platform::fs::read_regular_file_bytes_no_symlink_if_exists(in_path, limit)? else {
        return Err(CliError::from(curvebook_platform::PlatformError::Io {
            context: format!("read `{}`", in_path.display()),
            message: String::from("file not found"),
        }));
    };
    Ok(load_project_from_bytes_with_xlsx_options(in_path, &bytes, true, None)?)
}

/// Execute `curvebook-cli thumbnail [--size <N>] <INPUT> <OUTPUT>`.
pub fn run_thumbnail(args: &[String]) -> Result<(), CliError> {
    run_guarded_cli("cli.thumbnail", || {
        let parsed = parse_thumbnail_args(args)?;
        let in_path = Path::new(&parsed.input);
        let out_path = Path::new(&parsed.output);

        // Both fast-path extraction and fallback document loading open with `O_NOFOLLOW` /
        // no-reparse checks and enforce `MAX_THUMBNAIL_ARCHIVE_BYTES`, eliminating TOCTOU
        // check-then-open symlink swaps (`CB-1269`, `CB-1362`).
        let png_bytes = if !is_pzfx_path(in_path)
            && let Some(extracted) = extract_embedded_preview_png_file(in_path, parsed.size)?
        {
            extracted
        } else {
            // Fallback: read bytes once via the no-follow reader and render primary graph/layout.
            let loaded = load_thumbnail_fallback_no_follow(in_path)?;
            with_file_hook_path(Some(in_path), || render_project_thumbnail_png(&loaded.doc, parsed.size))?
        };

        let out_str = out_path.to_string_lossy();
        let _ = ExternalPathPolicy::Unconstrained.write_guarded_bytes(
            &out_str,
            &png_bytes,
            WriteTargetKind::Export("png"),
            &WriteGuardContext::default(),
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_format::thumbnail::extract_embedded_preview_png_file;
    use curvebook_format::{save_project_file, save_project_file_with_preview};

    use super::{ThumbnailArgs, parse_thumbnail_args, render_project_thumbnail_png, run_thumbnail, scene_thumbnail_dimensions};
    use crate::cmd_convert::run_convert;
    use crate::error::CliError;

    fn sample_doc_with_graph() -> ProjectDocument {
        let mut doc = ProjectDocument::new("Thumbnail Demo").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.x_cells[2][0] = Cell::number(3.0);
        xy.data_sets[0].cells[0][0] = Cell::number(10.0);
        xy.data_sets[0].cells[1][0] = Cell::number(20.0);
        xy.data_sets[0].cells[2][0] = Cell::number(15.0);
        let ds = DataSheet::new("data-1", "Dose Response", TableArchetype::Xy(xy)).unwrap();
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds).unwrap();
        graph.title = String::from("Graph 1");
        graph.initialized = true;
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(graph).unwrap();
        doc
    }

    fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
        assert!(bytes.len() >= 24, "PNG too short for IHDR");
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        (w, h)
    }

    #[test]
    fn parse_thumbnail_args_defaults_and_clamps_size() {
        assert_eq!(
            parse_thumbnail_args(&[String::from("in.curvebook"), String::from("out.png")]).unwrap(),
            ThumbnailArgs { size: 256, input: String::from("in.curvebook"), output: String::from("out.png") }
        );
        assert_eq!(parse_thumbnail_args(&[String::from("--size"), String::from("4"), String::from("a"), String::from("b")]).unwrap().size, 16);
        assert_eq!(parse_thumbnail_args(&[String::from("--size=4096"), String::from("a"), String::from("b")]).unwrap().size, 1024);
        assert!(matches!(parse_thumbnail_args(&[String::from("--size=abc"), String::from("a"), String::from("b")]), Err(CliError::Usage(_))));
        assert!(matches!(parse_thumbnail_args(&[String::from("only-one")]), Err(CliError::Usage(_))));
    }

    #[test]
    fn scene_thumbnail_dimensions_preserve_aspect() {
        assert_eq!(scene_thumbnail_dimensions(400.0, 200.0, 256), (256, 128));
        assert_eq!(scene_thumbnail_dimensions(200.0, 400.0, 256), (128, 256));
        assert_eq!(scene_thumbnail_dimensions(100.0, 100.0, 8), (16, 16));
        assert_eq!(scene_thumbnail_dimensions(100.0, 100.0, 5000), (1024, 1024));
    }

    #[test]
    fn thumbnail_fast_path_and_fallback_render_and_atomic_write() {
        let dir = std::env::temp_dir().join(format!("cb_cli_thumb_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let doc = sample_doc_with_graph();

        // 1. Fallback path: .curvebook with graph and NO embedded preview.
        let no_preview_path = dir.join("no_preview.curvebook");
        save_project_file(&no_preview_path, &doc).unwrap();
        let fallback_out = dir.join("fallback.png");
        run_thumbnail(&[String::from("--size"), String::from("128"), no_preview_path.display().to_string(), fallback_out.display().to_string()])
            .unwrap();
        let fallback_bytes = std::fs::read(&fallback_out).unwrap();
        let (fw, fh) = png_dimensions(&fallback_bytes);
        assert!(fw <= 128 && fh <= 128 && fw.max(fh) == 128, "unexpected fallback dims {fw}x{fh}");

        // 2. Fast path: .curvebook WITH embedded preview.png.
        let embedded_preview = render_project_thumbnail_png(&doc, 320).unwrap();
        let with_preview_path = dir.join("with_preview.curvebook");
        save_project_file_with_preview(&with_preview_path, &doc, Some(&embedded_preview)).unwrap();
        let fast_out = dir.join("fast.png");
        run_thumbnail(&[String::from("--size=96"), with_preview_path.display().to_string(), fast_out.display().to_string()]).unwrap();
        let fast_bytes = std::fs::read(&fast_out).unwrap();
        let (ew, eh) = png_dimensions(&fast_bytes);
        assert!(ew <= 96 && eh <= 96 && ew.max(eh) == 96, "unexpected fast-path dims {ew}x{eh}");

        // 3. Project with NO graph or layout returns clean non-zero error.
        let empty_doc = ProjectDocument::new("No Graphs").unwrap();
        let empty_path = dir.join("empty.curvebook");
        save_project_file(&empty_path, &empty_doc).unwrap();
        let empty_out = dir.join("empty.png");
        let err = run_thumbnail(&[empty_path.display().to_string(), empty_out.display().to_string()]).unwrap_err();
        assert_ne!(err.exit_code(), 0);
        assert!(!empty_out.exists(), "output should not be created on failure");

        // 4. `curvebook-cli convert` into `.curvebook` embeds a bounded `preview.png`.
        let converted_cbk = dir.join("converted_with_preview.curvebook");
        run_convert(&[no_preview_path.display().to_string(), converted_cbk.display().to_string()]).unwrap();
        let extracted = extract_embedded_preview_png_file(&converted_cbk, 128).unwrap().expect("convert embeds preview.png");
        let (cw, ch) = png_dimensions(&extracted);
        assert!(cw <= 128 && ch <= 128 && cw.max(ch) == 128, "unexpected converted preview dims {cw}x{ch}");

        // 4b. `curvebook-cli thumbnail` refuses to overwrite a `.curvebook` project with a PNG (`CB-1974`).
        let cbk_before = std::fs::read(&converted_cbk).unwrap();
        let overwrite_err = run_thumbnail(&[converted_cbk.display().to_string(), converted_cbk.display().to_string()]).unwrap_err();
        assert_ne!(overwrite_err.exit_code(), 0);
        assert_eq!(std::fs::read(&converted_cbk).unwrap(), cbk_before, "refused thumbnail must leave .curvebook intact");

        // 5. Reject symlink input cleanly on both fast path and fallback path (`CB-1269`, `CB-1362`).
        #[cfg(unix)]
        {
            let link_path = dir.join("symlink.curvebook");
            std::os::unix::fs::symlink(&with_preview_path, &link_path).unwrap();
            let sym_out = dir.join("sym.png");
            let sym_err = run_thumbnail(&[link_path.display().to_string(), sym_out.display().to_string()]).unwrap_err();
            assert_ne!(sym_err.exit_code(), 0);
            assert!(!sym_out.exists());

            // Fallback no-follow loader itself rejects symlinks directly (no check-then-open race).
            let pzfx_bytes = curvebook_format::export_pzfx_bytes(&doc).unwrap().bytes;
            let pzfx_path = dir.join("study.pzfx");
            std::fs::write(&pzfx_path, &pzfx_bytes).unwrap();
            let pzfx_link = dir.join("symlink.pzfx");
            std::os::unix::fs::symlink(&pzfx_path, &pzfx_link).unwrap();
            let fb_err = super::load_thumbnail_fallback_no_follow(&pzfx_link).unwrap_err();
            assert!(matches!(fb_err, CliError::PathEscape(_)), "expected PathEscape on symlink fallback, got {fb_err:?}");

            let no_prev_link = dir.join("symlink_no_preview.curvebook");
            std::os::unix::fs::symlink(&no_preview_path, &no_prev_link).unwrap();
            let fb_cbk_err = super::load_thumbnail_fallback_no_follow(&no_prev_link).unwrap_err();
            assert!(matches!(fb_cbk_err, CliError::PathEscape(_)), "expected PathEscape on no-preview symlink fallback, got {fb_cbk_err:?}");

            // Valid regular `.pzfx` still loads cleanly via the no-follow fallback reader.
            let loaded_pzfx = super::load_thumbnail_fallback_no_follow(&pzfx_path).unwrap();
            assert_eq!(loaded_pzfx.format_tag, "pzfx");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
