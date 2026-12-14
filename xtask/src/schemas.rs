//! Regenerate or verify `docs/schemas/*.schema.json` via `curvebook-format`'s `gen_schemas` example.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::scan_util::sync_generated_file;

const USAGE: &str = "usage: cargo xtask schemas [--check]";

pub fn parse_args(args: &[String]) -> Result<Option<bool>, String> {
    crate::parse_single_flag_with_help(args, "--check", USAGE)
}

pub fn run_cli(root: &Path, args: &[String]) -> Result<(), String> {
    match parse_args(args)? {
        Some(check) => run(root, check),
        None => Ok(()),
    }
}

pub fn render_schema_json(schema: &serde_json::Value) -> Result<String, String> {
    let mut rendered = serde_json::to_string_pretty(schema).map_err(|e| format!("serialize schema json: {e}"))?;
    rendered.push('\n');
    Ok(rendered)
}

pub fn run(root: &Path, check: bool) -> Result<(), String> {
    #[cfg(feature = "docs-site")]
    let schemas: BTreeMap<String, serde_json::Value> =
        curvebook_format::schemas::all_persisted_schemas().into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
    #[cfg(not(feature = "docs-site"))]
    let schemas: BTreeMap<String, serde_json::Value> = {
        let raw = crate::run_workspace_example(root, "curvebook-format", "gen_schemas", &[])?;
        serde_json::from_slice(&raw).map_err(|e| format!("parse gen_schemas JSON output: {e}"))?
    };
    let dir = root.join("docs/schemas");
    if !check {
        fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all {}: {e}", dir.display()))?;
    }
    let mut expected_names = BTreeSet::new();
    for (name, schema) in &schemas {
        let file_name = schema_file_name(name);
        let path = dir.join(&file_name);
        let rendered = render_schema_json(schema)?;
        sync_generated_file(&path, &rendered, check, "schemas")?;
        expected_names.insert(file_name);
    }
    check_no_unexpected_schema_files(&dir, &expected_names)?;
    if check {
        println!("schemas: {} file(s) in {} match curvebook_format::schemas", schemas.len(), dir.display());
    } else {
        println!("schemas: regenerated {} file(s) in {}", schemas.len(), dir.display());
    }
    Ok(())
}

fn schema_file_name(name: &str) -> String {
    if name.ends_with(".schema.json") { name.to_owned() } else { format!("{name}.schema.json") }
}

fn check_no_unexpected_schema_files(dir: &Path, expected_names: &BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry in {}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".schema.json") && !expected_names.contains(&name) {
            return Err(format!("schemas: unexpected extra schema file `{}` in {}; remove it or register it", name, dir.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{check_no_unexpected_schema_files, parse_args};

    #[test]
    fn parse_args_accepts_default_or_check() {
        assert_eq!(parse_args(&[]), Ok(Some(false)));
        assert_eq!(parse_args(&[String::from("--check")]), Ok(Some(true)));
        assert_eq!(parse_args(&[String::from("--help")]), Ok(None));
        assert_eq!(parse_args(&[String::from("-h")]), Ok(None));
        assert!(parse_args(&[String::from("--bad")]).is_err());
    }

    #[test]
    fn stray_schema_files_are_rejected() {
        // CB-1146: the committed file list is checked by `cargo xtask schemas --check` against
        // `all_persisted_schemas()`, never against a test literal (pitfall #15).
        let dir = crate::scan_util::test_support::TestDir::new("schemas-stray");
        dir.write("a.schema.json", "{}");
        dir.write("notes.md", "");
        let expected: BTreeSet<String> = BTreeSet::from([String::from("a.schema.json")]);
        assert!(check_no_unexpected_schema_files(dir.path(), &expected).is_ok());
        dir.write("stray.schema.json", "{}");
        assert!(check_no_unexpected_schema_files(dir.path(), &expected).is_err_and(|e| e.contains("stray.schema.json")));
    }
}
