//! `cargo xtask stats [--exact]`: count Rust files, lines of code (with a production/test split
//! under `--exact`), `#[test]` attributes, and `proptest!` invocations across every workspace
//! package.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::layers;
use crate::rust_lex::{blank_comments_and_literals_both, find_matching_delim, for_each_cfg_test_item, is_ident_byte, prev_is_ident};
use crate::scan_util::{has_ext_ci, rel_slash_lossy, walk_file_paths};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PkgStats {
    pub name: String,
    pub layer: String,
    pub files: usize,
    pub lines: usize,
    pub prod_lines: usize,
    pub test_lines: usize,
    pub tests: usize,
    pub proptests: usize,
}

pub fn run(root: &Path, exact: bool) -> Result<(), String> {
    let meta = crate::cargo_metadata(root)?;
    let rows = collect_workspace_stats(&meta, exact)?;
    print_table(&rows, exact);
    Ok(())
}

fn collect_workspace_stats(meta: &Value, exact: bool) -> Result<Vec<PkgStats>, String> {
    let pkgs = meta.get("packages").and_then(Value::as_array).ok_or_else(|| String::from("metadata: missing packages"))?;
    let mut rows = Vec::with_capacity(pkgs.len());
    for pkg in pkgs {
        let name = pkg.get("name").and_then(Value::as_str).ok_or_else(|| String::from("metadata: package without name"))?.to_owned();
        let manifest = pkg.get("manifest_path").and_then(Value::as_str).ok_or_else(|| format!("{name}: missing manifest_path"))?;
        let pkg_dir = Path::new(manifest).parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let mut st = PkgStats { layer: layers::describe(layers::classify(&name)), name, ..PkgStats::default() };
        let mut files = Vec::new();
        walk_file_paths(
            &pkg_dir,
            &|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|s| s == "target" || s.starts_with('.')),
            &|p| has_ext_ci(p, &["rs"]),
            &mut files,
        )?;
        for path in files {
            let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if exact {
                let rel = rel_slash_lossy(&pkg_dir, &path);
                accumulate_file_exact(&rel, &src, &mut st);
            } else {
                accumulate_source(&src, &mut st);
            }
        }
        rows.push(st);
    }
    rows.sort_by(|a, b| a.layer.cmp(&b.layer).then_with(|| a.name.cmp(&b.name)));
    Ok(rows)
}

pub fn accumulate_source(src: &str, st: &mut PkgStats) {
    st.files += 1;
    for line in src.lines() {
        st.lines += 1;
        let t = line.trim();
        st.tests += usize::from(t.starts_with("#[test]"));
        st.proptests += usize::from(t.starts_with("proptest!"));
    }
}

fn is_test_file_rel(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    norm.starts_with("tests/")
        || norm.starts_with("benches/")
        || (norm.starts_with("src/") && norm.rsplit('/').next().is_some_and(|name| name == "tests.rs" || name.ends_with("_tests.rs")))
}

fn count_non_empty_lines(s: &str) -> usize {
    s.lines().filter(|l| !l.trim().is_empty()).count()
}

/// If `bytes[item_start..item_end]` is a `mod` item (with optional `pub`/`pub(...)`), returns
/// `Some(Some((body_start, body_end)))` for an inline `mod name { ... }` or `Some(None)` for an
/// external `mod name;` declaration. Returns `None` for non-`mod` items.
fn cfg_test_mod_body(bytes: &[u8], item_start: usize, item_end: usize) -> Option<Option<(usize, usize)>> {
    let skip_ws = |mut p: usize| {
        while p < item_end && bytes.get(p).is_some_and(u8::is_ascii_whitespace) {
            p += 1;
        }
        p
    };
    let mut p = skip_ws(item_start);
    if bytes.get(p..p + 3) == Some(b"pub") && bytes.get(p + 3).is_none_or(|b| !is_ident_byte(*b)) {
        p = skip_ws(p + 3);
        if bytes.get(p) == Some(&b'(')
            && let Some(c) = find_matching_delim(bytes, p, b'(', b')')
        {
            p = skip_ws(c + 1);
        }
    }
    if bytes.get(p..p + 3) != Some(b"mod") || !bytes.get(p + 3).is_some_and(u8::is_ascii_whitespace) {
        return None;
    }
    p = skip_ws(p + 3);
    if bytes.get(p..p + 2) == Some(b"r#") {
        p += 2;
    }
    while p < item_end && bytes.get(p).is_some_and(|b| is_ident_byte(*b)) {
        p += 1;
    }
    p = skip_ws(p);
    if bytes.get(p) == Some(&b'{') && item_end > p + 1 && bytes.get(item_end - 1) == Some(&b'}') {
        Some(Some((p + 1, item_end - 1)))
    } else {
        Some(None)
    }
}

pub fn accumulate_file_exact(rel: &str, src: &str, st: &mut PkgStats) {
    st.files += 1;
    let stripped = blank_comments_and_literals_both(src, false).0;
    let sloc = count_non_empty_lines(&stripped);
    st.lines += sloc;
    let bytes = stripped.as_bytes();
    if is_test_file_rel(rel) {
        st.test_lines += sloc;
    } else {
        let mut prod_bytes = bytes.to_vec();
        for_each_cfg_test_item(bytes, |attr_start, item_start, item_end| {
            prod_bytes.iter_mut().take(item_end).skip(attr_start).filter(|b| **b != b'\n').for_each(|b| *b = b' ');
            match cfg_test_mod_body(bytes, item_start, item_end) {
                Some(Some((body_start, body_end))) => {
                    st.test_lines += count_non_empty_lines(stripped.get(body_start..body_end).unwrap_or(""));
                }
                Some(None) => {}
                None => {
                    st.test_lines += count_non_empty_lines(stripped.get(attr_start..item_end).unwrap_or(""));
                }
            }
        });
        st.prod_lines += count_non_empty_lines(&String::from_utf8_lossy(&prod_bytes));
    }
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'#' && bytes[i + 1] == b'[' {
            let end = find_matching_delim(bytes, i + 1, b'[', b']').map_or(bytes.len(), |c| c + 1);
            let attr: String = stripped.get(i..end).unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
            st.tests += usize::from(attr == "#[test]" || attr.contains("::test]") || attr.contains("::test("));
            i = end;
        } else {
            i += 1;
        }
    }
    st.proptests += stripped.match_indices("proptest!").filter(|&(pos, _)| !prev_is_ident(bytes, pos)).count();
}

fn print_table(rows: &[PkgStats], exact: bool) {
    let mut tot = PkgStats::default();
    if exact {
        println!("{:<24} {:<10} {:>6} {:>8} {:>8} {:>8} {:>7} {:>9}", "package", "layer", "files", "sloc", "prod", "test", "tests", "proptests");
        println!("{}", "-".repeat(87));
        for r in rows {
            println!(
                "{:<24} {:<10} {:>6} {:>8} {:>8} {:>8} {:>7} {:>9}",
                r.name, r.layer, r.files, r.lines, r.prod_lines, r.test_lines, r.tests, r.proptests
            );
            tot.files += r.files;
            tot.lines += r.lines;
            tot.prod_lines += r.prod_lines;
            tot.test_lines += r.test_lines;
            tot.tests += r.tests;
            tot.proptests += r.proptests;
        }
        println!("{}", "-".repeat(87));
        println!(
            "{:<24} {:<10} {:>6} {:>8} {:>8} {:>8} {:>7} {:>9}",
            "TOTAL", "", tot.files, tot.lines, tot.prod_lines, tot.test_lines, tot.tests, tot.proptests
        );
    } else {
        println!("{:<24} {:<10} {:>6} {:>8} {:>7} {:>9}", "package", "layer", "files", "lines", "tests", "proptests");
        println!("{}", "-".repeat(69));
        for r in rows {
            println!("{:<24} {:<10} {:>6} {:>8} {:>7} {:>9}", r.name, r.layer, r.files, r.lines, r.tests, r.proptests);
            tot.files += r.files;
            tot.lines += r.lines;
            tot.tests += r.tests;
            tot.proptests += r.proptests;
        }
        println!("{}", "-".repeat(69));
        println!("{:<24} {:<10} {:>6} {:>8} {:>7} {:>9}", "TOTAL", "", tot.files, tot.lines, tot.tests, tot.proptests);
    }
}

#[cfg(test)]
mod tests {
    use super::{PkgStats, accumulate_file_exact, accumulate_source};

    #[test]
    fn counts_lines_tests_proptests_and_exact_stripping() {
        let mut st = PkgStats::default();
        accumulate_source("fn a() {}\n#[test]\nfn t() {}\nproptest! {\n}\n", &mut st);
        assert_eq!((st.files, st.lines, st.tests, st.proptests), (1, 5, 1, 1));
        assert_eq!(crate::layers::describe(crate::layers::classify("curvebook-platform")), "L0");

        let src = r##"
// #[test] comment fake
/* #[test] proptest! {} */
const ESC_UTF8: &str = "\α#[test]proptest! {}";
const RAW: &str = r#"
#[test]
proptest! {}
"#;
#[test]
fn real_one() {}
"##;
        let (mut approx, mut exact) = (PkgStats::default(), PkgStats::default());
        accumulate_source(src, &mut approx);
        accumulate_file_exact("src/lib.rs", src, &mut exact);
        assert!(approx.tests > exact.tests && exact.tests == 1 && exact.proptests == 0 && exact.lines < approx.lines);

        let mut trailing = PkgStats::default();
        accumulate_file_exact("src/lib.rs", "const S: &str = \"\\α", &mut trailing);
        assert_eq!(trailing.tests, 0);
    }

    #[test]
    fn moving_inline_cfg_test_mod_to_sibling_tests_file_is_neutral() {
        let inline_src = r#"
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::add;

    #[test]
    fn adds_numbers() {
        assert_eq!(add(2, 3), 5);
    }
}
"#;
        let split_src = r#"
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests;
"#;
        let sibling_tests = r#"
use super::add;

#[test]
fn adds_numbers() {
    assert_eq!(add(2, 3), 5);
}
"#;
        let (mut inline_st, mut split_st, mut suffix_st) = (PkgStats::default(), PkgStats::default(), PkgStats::default());
        accumulate_file_exact("src/math.rs", inline_src, &mut inline_st);

        accumulate_file_exact("src/math.rs", split_src, &mut split_st);
        accumulate_file_exact("src/math/tests.rs", sibling_tests, &mut split_st);

        accumulate_file_exact(
            "src/math.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n#[cfg(test)]\n#[path = \"math_tests.rs\"]\nmod tests;\n",
            &mut suffix_st,
        );
        accumulate_file_exact("src/math_tests.rs", sibling_tests, &mut suffix_st);

        assert_eq!((inline_st.prod_lines, inline_st.test_lines, inline_st.tests), (3, 5, 1));
        assert_eq!((split_st.prod_lines, split_st.test_lines, split_st.tests), (inline_st.prod_lines, inline_st.test_lines, inline_st.tests));
        assert_eq!((suffix_st.prod_lines, suffix_st.test_lines, suffix_st.tests), (inline_st.prod_lines, inline_st.test_lines, inline_st.tests));
    }

    #[test]
    fn classifies_tests_benches_and_non_mod_cfg_test_items_as_test_lines() {
        let mut st = PkgStats::default();
        accumulate_file_exact("tests/integration.rs", "#[test]\nfn it() {\n    assert!(true);\n}\n", &mut st);
        accumulate_file_exact("benches/perf.rs", "fn main() {\n    let _ = 1;\n}\n", &mut st);
        accumulate_file_exact("src/lib.rs", "pub fn prod() -> usize {\n    1\n}\n#[cfg(test)]\nfn helper() -> usize {\n    2\n}\n", &mut st);
        assert_eq!((st.prod_lines, st.test_lines, st.tests), (3, 4 + 3 + 4, 1));
    }
}
