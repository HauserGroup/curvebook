//! Optional bundled font embedding hook (`CURVEBOOK_FONTS_DIR`).
//!
//! CurveBook builds, tests and runs without `CURVEBOOK_FONTS_DIR`; when `bundled-fonts` is
//! enabled and `CURVEBOOK_FONTS_DIR` points to an external font directory containing
//! `fonts/manifest.txt`, listed faces are registered in `curvebook_text::UI_FONTS`,
//! `curvebook_text::EXPORT_FONTS`, and the combined `curvebook_text::BUNDLED_FONTS`.
//!
//! Each non-comment line in `fonts/manifest.txt` has the form `<role> <relative-path>`
//! where `<role>` is `ui` or `export`. Single-column `<relative-path>` lines default to `ui`
//! for transition compatibility.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontRole {
    Ui,
    Export,
}

fn parse_manifest_line(raw: &str) -> Option<(FontRole, &str)> {
    let trimmed = raw.split('#').next().unwrap_or_default().trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((first, rest)) = trimmed.split_once(char::is_whitespace) {
        let rel = rest.trim();
        if first.eq_ignore_ascii_case("ui") {
            return (!rel.is_empty()).then_some((FontRole::Ui, rel));
        }
        if first.eq_ignore_ascii_case("export") {
            return (!rel.is_empty()).then_some((FontRole::Export, rel));
        }
    }
    Some((FontRole::Ui, trimmed))
}

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CURVEBOOK_FONTS_DIR");
    println!("cargo:rerun-if-env-changed=CURVEBOOK_FONTS_REQUIRED");
    println!("cargo:rerun-if-env-changed=CURVEBOOK_UI_FONTS_REQUIRED");

    let out_dir = std::env::var_os("OUT_DIR").map(PathBuf::from).ok_or_else(|| String::from("OUT_DIR not set"))?;
    let dest = out_dir.join("bundled_fonts.rs");

    let bundled = std::env::var_os("CARGO_FEATURE_BUNDLED_FONTS").is_some();
    let required = std::env::var_os("CURVEBOOK_FONTS_REQUIRED").is_some_and(|v| v != "0" && !v.is_empty());
    let ui_required = std::env::var_os("CURVEBOOK_UI_FONTS_REQUIRED").is_some_and(|v| v != "0" && !v.is_empty());
    let any_required = required || ui_required;
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    let Some(raw_dir) = std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()) else {
        if any_required && bundled {
            return Err(String::from("CURVEBOOK_FONTS_REQUIRED=1 or CURVEBOOK_UI_FONTS_REQUIRED=1 is set, but CURVEBOOK_FONTS_DIR is unset"));
        }
        return write_empty(&dest);
    };

    if !bundled {
        return write_empty(&dest);
    }

    let dir = resolve_dir(Path::new(&raw_dir))?;
    let manifest = dir.join("fonts").join("manifest.txt");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let text = match std::fs::read_to_string(&manifest) {
        Ok(s) => s,
        Err(e) if any_required => return Err(format!("read {}: {e}", manifest.display())),
        Err(e) => {
            println!("cargo:warning=CURVEBOOK_FONTS_DIR manifest unreadable ({}): {e}", manifest.display());
            return write_empty(&dest);
        }
    };

    let mut ui_rows = String::from("pub const UI_FONTS: &[(&str, &[u8])] = &[\n");
    let mut export_rows = String::from("pub const EXPORT_FONTS: &[(&str, &[u8])] = &[\n");
    let mut all_rows = String::from("pub const BUNDLED_FONTS: &[(&str, &[u8])] = &[\n");
    let mut ui_count = 0usize;
    let mut export_count = 0usize;

    for line in text.lines() {
        let Some((role, rel)) = parse_manifest_line(line) else {
            continue;
        };
        let font_path = dir.join("fonts").join(rel);
        if !font_path.is_file() {
            if any_required {
                return Err(format!("missing bundled font file {}", font_path.display()));
            }
            println!("cargo:warning=skipping missing bundled font face {}", font_path.display());
            continue;
        }
        println!("cargo:rerun-if-changed={}", font_path.display());
        let escaped = font_path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let name_escaped = rel.replace('\\', "/").replace('"', "\\\"");
        let row = format!("    (\"{name_escaped}\", include_bytes!(\"{escaped}\")),\n");
        match role {
            FontRole::Ui => {
                ui_rows.push_str(&row);
                ui_count += 1;
            }
            FontRole::Export => {
                export_rows.push_str(&row);
                export_count += 1;
            }
        }
        all_rows.push_str(&row);
    }

    if required {
        if export_count == 0 {
            return Err(format!("CURVEBOOK_FONTS_REQUIRED=1 is set (target_os={target_os}), but EXPORT_FONTS is empty in {}", manifest.display()));
        }
    } else if export_count == 0 {
        println!("cargo:warning=CURVEBOOK_FONTS_DIR is set with bundled-fonts enabled, but EXPORT_FONTS is empty ({})", manifest.display());
    }
    if ui_required && ui_count == 0 {
        return Err(format!("CURVEBOOK_UI_FONTS_REQUIRED=1 is set (target_os={target_os}), but UI_FONTS is empty in {}", manifest.display()));
    }

    ui_rows.push_str("];\n");
    export_rows.push_str("];\n");
    all_rows.push_str("];\n");
    let combined = format!("{ui_rows}{export_rows}{all_rows}");
    std::fs::write(&dest, combined).map_err(|e| format!("write {}: {e}", dest.display()))
}

fn resolve_dir(raw: &Path) -> Result<PathBuf, String> {
    if raw.is_absolute() {
        return Ok(raw.to_path_buf());
    }
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().and_then(Path::parent).ok_or_else(|| String::from("workspace root not found"))?;
    Ok(root.join(raw))
}

fn write_empty(dest: &Path) -> Result<(), String> {
    std::fs::write(
        dest,
        "pub const UI_FONTS: &[(&str, &[u8])] = &[];\n\
         pub const EXPORT_FONTS: &[(&str, &[u8])] = &[];\n\
         pub const BUNDLED_FONTS: &[(&str, &[u8])] = &[];\n",
    )
    .map_err(|e| format!("write {}: {e}", dest.display()))
}
