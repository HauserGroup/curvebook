//! Cargo metadata dependency-layer graph and `[patch]`/`[replace]` checks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use serde_json::Value;

use crate::scan_util::{TomlEntry, parse_toml_entries};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Layer(u8),
    Standalone,
    Testkit,
    Exempt,
}

impl Class {
    const fn layer(self) -> Option<u8> {
        match self {
            Class::Layer(l) => Some(l),
            Class::Standalone => Some(0),
            Class::Testkit => Some(6),
            Class::Exempt => None,
        }
    }
}

pub const TABLE: &[(&str, Class)] = &[
    ("math", Class::Layer(0)),
    ("palette", Class::Layer(0)),
    ("platform", Class::Layer(0)),
    ("doc", Class::Layer(1)),
    ("transform-core", Class::Layer(2)),
    ("transform-curve", Class::Layer(2)),
    ("transform-formula", Class::Layer(2)),
    ("transform", Class::Layer(2)),
    ("stats-core", Class::Layer(2)),
    ("stats-anova", Class::Layer(2)),
    ("stats-categorical", Class::Layer(2)),
    ("stats-power", Class::Layer(2)),
    ("stats-regression", Class::Layer(2)),
    ("stats-multivariate", Class::Layer(2)),
    ("stats-survival", Class::Layer(2)),
    ("stats", Class::Layer(2)),
    ("fit-models", Class::Layer(2)),
    ("fit", Class::Layer(2)),
    ("text", Class::Layer(2)),
    ("chart-core", Class::Layer(2)),
    ("chart", Class::Layer(2)),
    ("render", Class::Layer(3)),
    ("format-core", Class::Layer(3)),
    ("format-pzfx", Class::Layer(3)),
    ("format-archive", Class::Layer(3)),
    ("format-xlsx", Class::Layer(3)),
    ("format", Class::Layer(3)),
    ("monte-carlo", Class::Layer(3)),
    ("svg", Class::Layer(3)),
    ("pdf", Class::Layer(3)),
    ("methods-report", Class::Layer(3)),
    ("tools", Class::Layer(4)),
    ("i18n", Class::Layer(4)),
    ("engine", Class::Layer(5)),
    ("ui-nav", Class::Layer(5)),
    ("ui-kit", Class::Layer(6)),
    ("ui-os", Class::Layer(6)),
    ("ui-state", Class::Layer(6)),
    ("ui-egui", Class::Layer(6)),
    ("mcp", Class::Layer(6)),
    ("testkit", Class::Testkit),
    ("curvebook", Class::Exempt),
    ("cli", Class::Exempt),
    ("interop-corpus", Class::Exempt),
    ("xtask", Class::Exempt),
];
pub const INTRA_LAYER_ORDER: &[&[&str]] = &[
    &["math", "palette"],
    &["transform-core", "transform-curve", "transform", "chart-core", "chart"],
    &["transform-core", "transform-formula", "transform", "chart-core", "chart"],
    &["stats-core", "stats-anova", "stats", "chart-core", "chart"],
    &["stats-core", "stats-power", "stats", "chart-core", "chart"],
    &["stats-core", "stats-categorical", "stats-regression", "stats-multivariate", "stats", "chart-core", "chart"],
    &["stats-core", "stats-survival", "stats", "chart-core", "chart"],
    &["fit-models", "fit", "chart-core", "chart"],
    &["text", "chart-core", "chart"],
    &["render", "svg"],
    &["render", "pdf"],
    &["format-core", "format-pzfx", "format-archive", "format"],
    &["format-core", "format-xlsx", "format"],
    &["ui-kit", "ui-state", "ui-egui"],
    &["ui-os", "ui-state", "ui-egui"],
];
pub const UI_CRATES: &[&str] = &["egui*", "epaint*", "emath", "ecolor", "eframe", "winit", "rfd", "wgpu*", "bevy*"];
pub const UI_MIN_LAYER: u8 = 6;
pub const ALLOWED_RAW_PROCESS_BASELINE: &[&str] = &[];
pub const ALLOWED_UI_IO_BASELINE: &[&str] = &[];
pub const ALLOWED_RAW_AMBIENT_FS_BASELINE: &[&str] = &[
    "apps/curvebook/src/desktop_host/recovery.rs",
    "apps/curvebook/src/desktop_host/runtime_events.rs",
    "apps/curvebook/src/desktop_host/session.rs",
    "crates/engine/src/dag/links.rs",
    "crates/engine/src/lib.rs",
    "crates/engine/src/path_policy/mod.rs",
    "crates/engine/src/services/formats.rs",
    "crates/format/src/recovery/backend_dir.rs",
    "crates/format/src/recovery/lease.rs",
    "crates/ui-os/src/font_discovery.rs",
];

#[must_use]
pub fn short_name(pkg: &str) -> &str {
    pkg.strip_prefix("curvebook-").unwrap_or(pkg)
}

#[must_use]
pub fn classify(pkg: &str) -> Option<Class> {
    let s = short_name(pkg);
    TABLE.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
}

fn intra_layer_allowed(from: &str, to: &str) -> bool {
    let (from, to) = (short_name(from), short_name(to));
    INTRA_LAYER_ORDER.iter().any(|c| matches!((c.iter().position(|n| *n == from), c.iter().position(|n| *n == to)), (Some(f), Some(t)) if t < f))
}

fn is_ui_crate(name: &str) -> bool {
    UI_CRATES.iter().any(|p| p.strip_suffix('*').map_or(name == *p, |pfx| name.starts_with(pfx)))
}

fn is_suite_crate(name: &str) -> bool {
    name.starts_with("craft-") || name.starts_with("craft_")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DepKind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, Clone)]
pub struct Dep {
    pub name: String,
    pub kind: DepKind,
    pub workspace: bool,
}

#[derive(Debug, Clone)]
pub struct Crate {
    pub name: String,
    pub deps: Vec<Dep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    Unregistered { krate: String },
    Upward { krate: String, dep: String, from: u8, to: u8, kind: DepKind },
    StandaloneHasWorkspaceDep { krate: String, dep: String },
    TestkitAsNormalDep { krate: String },
    UiBelowL6 { krate: String, dep: String, layer: u8 },
    SuiteCrate { krate: String, dep: String },
    IoError { path: String, detail: String },
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Violation::Unregistered { krate } => write!(f, "{krate}: unknown workspace crate; register it in xtask/src/layers/deps.rs TABLE"),
            Violation::Upward { krate, dep, from, to, kind } => {
                write!(f, "{krate} (L{from}) -> {dep} (L{to}) [{kind:?}]: may only depend on strictly lower layers")
            }
            Violation::StandaloneHasWorkspaceDep { krate, dep } => write!(f, "{krate}: standalone crate must not depend on workspace crate {dep}"),
            Violation::TestkitAsNormalDep { krate } => write!(f, "{krate}: curvebook-testkit may only be a dev-dependency"),
            Violation::UiBelowL6 { krate, dep, layer } => {
                write!(f, "{krate} (L{layer}) depends on UI crate `{dep}`; UI toolkits are only allowed in L6+")
            }
            Violation::SuiteCrate { krate, dep } => write!(f, "{krate} depends on external suite crate `{dep}`"),
            Violation::IoError { path, detail } => write!(f, "{path}: cannot audit manifest/file: {detail}"),
        }
    }
}

#[must_use]
pub fn check(crates: &[Crate]) -> Vec<Violation> {
    let mut out = Vec::new();
    for c in crates {
        let Some(class) = classify(&c.name) else {
            out.push(Violation::Unregistered { krate: c.name.clone() });
            continue;
        };
        for d in c.deps.iter().filter(|d| d.name != c.name) {
            if is_suite_crate(&d.name) {
                out.push(Violation::SuiteCrate { krate: c.name.clone(), dep: d.name.clone() });
                continue;
            }
            if class == Class::Exempt {
                if classify(&d.name) == Some(Class::Testkit) && d.kind != DepKind::Dev && short_name(&c.name) != "xtask" {
                    out.push(Violation::TestkitAsNormalDep { krate: c.name.clone() });
                }
                continue;
            }
            let layer = class.layer().unwrap_or(0);
            if layer < UI_MIN_LAYER && is_ui_crate(&d.name) {
                out.push(Violation::UiBelowL6 { krate: c.name.clone(), dep: d.name.clone(), layer });
            }
            if d.workspace {
                if class == Class::Standalone {
                    out.push(Violation::StandaloneHasWorkspaceDep { krate: c.name.clone(), dep: d.name.clone() });
                    continue;
                }
                match classify(&d.name) {
                    Some(Class::Testkit) if d.kind != DepKind::Dev => out.push(Violation::TestkitAsNormalDep { krate: c.name.clone() }),
                    Some(Class::Testkit) | None => {}
                    Some(dc) => {
                        let to = dc.layer().unwrap_or(u8::MAX);
                        if to >= layer && !(to == layer && intra_layer_allowed(&c.name, &d.name)) {
                            out.push(Violation::Upward {
                                krate: c.name.clone(),
                                dep: d.name.clone(),
                                from: layer,
                                to: if to == u8::MAX { 7 } else { to },
                                kind: d.kind,
                            });
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(ToString::to_string);
    out.dedup();
    out
}

pub fn from_metadata(meta: &Value) -> Result<Vec<Crate>, String> {
    let pkgs = meta.get("packages").and_then(Value::as_array).ok_or_else(|| String::from("metadata: no packages array"))?;
    if let Some(nodes) = meta.get("resolve").and_then(|r| r.get("nodes")).and_then(Value::as_array) {
        return from_resolved_metadata(meta, pkgs, nodes);
    }
    let member_ids: Option<BTreeSet<&str>> =
        meta.get("workspace_members").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect());
    let mut member_names = BTreeSet::new();
    for p in pkgs {
        let name = p.get("name").and_then(Value::as_str).ok_or_else(|| String::from("package without name"))?;
        if member_ids.as_ref().zip(p.get("id").and_then(Value::as_str)).is_none_or(|(ids, id)| ids.contains(id)) {
            member_names.insert(name);
        }
    }
    let mut out = Vec::new();
    for p in pkgs {
        let name = p.get("name").and_then(Value::as_str).ok_or_else(|| String::from("package without name"))?;
        if member_names.contains(name) {
            out.push(Crate { name: name.to_owned(), deps: collect_declared_deps(p, &member_names) });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn parse_dep_kind_str(kind: Option<&str>) -> DepKind {
    match kind {
        Some("dev") => DepKind::Dev,
        Some("build") => DepKind::Build,
        _ => DepKind::Normal,
    }
}

fn collect_declared_deps(pkg: &Value, member_names: &BTreeSet<&str>) -> Vec<Dep> {
    pkg.get("dependencies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|d| {
            let name = d.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
            let kind = parse_dep_kind_str(d.get("kind").and_then(Value::as_str));
            let workspace = member_names.contains(name.as_str())
                || classify(&name).is_some()
                || (d.get("path").is_some_and(Value::is_string) && name.starts_with("curvebook-"));
            Dep { name, kind, workspace }
        })
        .collect()
}

fn from_resolved_metadata(meta: &Value, pkgs: &[Value], resolve_nodes: &[Value]) -> Result<Vec<Crate>, String> {
    let (mut pkg_by_id, mut name_by_id) = (BTreeMap::new(), BTreeMap::new());
    for p in pkgs {
        let id = p.get("id").and_then(Value::as_str).ok_or_else(|| String::from("package without id"))?;
        let name = p.get("name").and_then(Value::as_str).ok_or_else(|| String::from("package without name"))?;
        pkg_by_id.insert(id, p);
        name_by_id.insert(id, name);
    }
    let member_ids: Vec<&str> = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .map_or_else(|| pkg_by_id.keys().copied().collect(), |a| a.iter().filter_map(Value::as_str).collect());
    let (member_id_set, member_names): (BTreeSet<&str>, BTreeSet<&str>) =
        (member_ids.iter().copied().collect(), member_ids.iter().filter_map(|id| name_by_id.get(id).copied()).collect());
    let node_by_id: BTreeMap<&str, &Value> = resolve_nodes.iter().filter_map(|n| n.get("id").and_then(Value::as_str).map(|id| (id, n))).collect();

    let mut out = Vec::with_capacity(member_ids.len());
    for mid in member_ids {
        let Some(&mname) = name_by_id.get(mid) else { continue };
        let mut seen: BTreeSet<(String, DepKind, bool)> = pkg_by_id
            .get(mid)
            .map(|pkg| collect_declared_deps(pkg, &member_names))
            .unwrap_or_default()
            .into_iter()
            .map(|d| (d.name, d.kind, d.workspace))
            .collect();
        if let Some(&root_node) = node_by_id.get(mid) {
            let (mut queue, mut visited) = (VecDeque::new(), BTreeSet::new());
            for (dep_id, kinds) in node_edges(root_node) {
                kinds.into_iter().for_each(|kind| queue.push_back((dep_id, kind)));
            }
            while let Some((pid, root_kind)) = queue.pop_front() {
                if pid == mid || !visited.insert((pid, root_kind)) {
                    continue;
                }
                let Some(&pname) = name_by_id.get(pid) else { continue };
                let is_ws = member_id_set.contains(pid);
                seen.insert((pname.to_owned(), root_kind, is_ws));
                if is_ws && matches!(classify(pname), Some(Class::Testkit | Class::Exempt)) {
                    continue;
                }
                if let Some(&sub) = node_by_id.get(pid) {
                    for (sub_id, skinds) in node_edges(sub) {
                        if skinds.into_iter().any(|k| k != DepKind::Dev) {
                            queue.push_back((sub_id, root_kind));
                        }
                    }
                }
            }
        }
        out.push(Crate { name: mname.to_owned(), deps: seen.into_iter().map(|(name, kind, workspace)| Dep { name, kind, workspace }).collect() });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn node_edges(node: &Value) -> Vec<(&str, Vec<DepKind>)> {
    if let Some(deps) = node.get("deps").and_then(Value::as_array) {
        return deps
            .iter()
            .filter_map(|d| {
                let pkg = d.get("pkg").and_then(Value::as_str)?;
                let mut kinds: Vec<DepKind> = d
                    .get("dep_kinds")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|dk| parse_dep_kind_str(dk.get("kind").and_then(Value::as_str)))
                    .collect();
                if kinds.is_empty() {
                    kinds.push(DepKind::Normal);
                }
                Some((pkg, kinds))
            })
            .collect();
    }
    node.get("dependencies").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|id| (id, vec![DepKind::Normal])).collect()
}

#[must_use]
pub fn check_manifest_patches(root: &Path) -> Vec<Violation> {
    let manifest = root.join("Cargo.toml");
    match std::fs::symlink_metadata(&manifest) {
        Ok(m) if m.file_type().is_symlink() => {
            vec![Violation::IoError { path: String::from("Cargo.toml"), detail: String::from("manifest is a symlink") }]
        }
        Err(e) => vec![Violation::IoError { path: String::from("Cargo.toml"), detail: e.to_string() }],
        Ok(_) => std::fs::read_to_string(&manifest)
            .map_or_else(|e| vec![Violation::IoError { path: String::from("Cargo.toml"), detail: e.to_string() }], |t| scan_patch_sections(&t)),
    }
}

#[must_use]
pub fn scan_patch_sections(cargo_toml: &str) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut push_suite = |dep: &str| {
        if is_suite_crate(dep) {
            let v = Violation::SuiteCrate { krate: String::from("Cargo.toml[patch/replace]"), dep: dep.to_owned() };
            if !violations.contains(&v) {
                violations.push(v);
            }
        }
    };
    for entry in parse_toml_entries(cargo_toml) {
        match entry {
            TomlEntry::Section { path, .. } if path.first().map(String::as_str) == Some("patch") => {
                if let Some(name) = path.get(2) {
                    push_suite(name);
                }
            }
            TomlEntry::Leaf { path, value, .. } if path.first().map(String::as_str) == Some("replace") => {
                if let Some(spec) = path.get(1) {
                    push_suite(spec.split(':').next().unwrap_or(spec).trim());
                }
                if path.last().map(String::as_str) == Some("package")
                    && let Some(pkg) = value.as_str()
                {
                    push_suite(pkg);
                }
            }
            TomlEntry::Leaf { path, value, .. } if path.first().map(String::as_str) == Some("patch") => {
                if let Some(name) = path.get(2) {
                    push_suite(name);
                }
                if path.get(3).map(String::as_str) == Some("package")
                    && let Some(pkg) = value.as_str()
                {
                    push_suite(pkg);
                }
            }
            _ => {}
        }
    }
    violations
}

#[must_use]
pub fn describe(class: Option<Class>) -> String {
    match class {
        Some(Class::Layer(l)) => format!("L{l}"),
        Some(Class::Standalone) => String::from("L0 standalone"),
        Some(Class::Testkit) => String::from("testkit"),
        Some(Class::Exempt) => String::from("exempt"),
        None => String::from("UNREGISTERED"),
    }
}
