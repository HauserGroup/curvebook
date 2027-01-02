//! Generated AI-discoverability plain-Markdown maps (`R12.10`): `llms.txt`, `llms-full.txt`,
//! `agents.md`, `skill.md`, and `.well-known/mcp/server-card.json`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use curvebook_format::registry::{DESC_PLATE_MAP, FormatDescriptor, FormatKind, FormatRegistry};
use curvebook_platform::write_atomic;

use super::markdown::{for_each_fenced_line, parse_code_span_len};
use super::seo::{SITE_BASE_URL, manual_canonical_url, published_url};
use super::sitemap::{AZ_INDEX_PAGE, MANUAL_GUIDES, MANUAL_HUB_PAGES, MANUAL_REGISTRY_PAGES};
use crate::pages_site::{LANDING_PAGE_SPECS, LandingPageSpec};
use crate::scan_util::{is_regular_file, normalize_newlines};

pub const SITE_SUMMARY: &str = "CurveBook is a free, open-source biostatistics, nonlinear regression, and scientific graphing application for macOS, Windows, and Linux. It runs offline with zero telemetry and opens .pzfx and .prism data files.";
const GITHUB_REPO_URL: &str = "https://github.com/HauserGroup/curvebook";
pub const MCP_SERVER_CARD_REL_PATH: &str = ".well-known/mcp/server-card.json";
const SKILL_MD_SOURCE: &str = include_str!("../../../skills/curvebook/SKILL.md");
const MICROSOFT_STORE_URL: &str = "https://apps.microsoft.com/detail/9PJ2H7W5LDWJ";
const GITHUB_RELEASES_URL: &str = "https://github.com/HauserGroup/curvebook/releases";
const INTERNAL_TARGETS: &[&str] = &["roadmap.md", "status.md", "audit/", "planning/", "evidence/", "history/"];

const DISCOVERABILITY_KEY_PAGES: &[LandingPageSpec] = &[
    LandingPageSpec {
        rel_path: "agents.md",
        label: "Agent setup guide (agents.md)",
        description: "Step-by-step installation, CLI path, MCP client registration, and verification checklist for AI agents.",
    },
    LandingPageSpec {
        rel_path: "skill.md",
        label: "Agent usage skill (skill.md)",
        description: "Operational Agent Skill (SKILL.md) for using CurveBook's MCP server and CLI: table archetypes, batching, curve fitting, .pzfx/.prism hygiene, and figure export.",
    },
    LandingPageSpec {
        rel_path: MCP_SERVER_CARD_REL_PATH,
        label: "MCP server card (.well-known/mcp/server-card.json)",
        description: "Machine-readable JSON metadata for CurveBook's local stdio MCP server (protocol versions, capabilities, tools, prompts, resources, and install paths).",
    },
    LandingPageSpec {
        rel_path: "llms-full.txt",
        label: "Full reference compilation (llms-full.txt)",
        description: "Single-file plain-Markdown compilation of the CurveBook summary, quick facts, and all hand-written reference guides.",
    },
    LandingPageSpec {
        rel_path: "releases.xml",
        label: "Releases Atom feed (releases.xml)",
        description: "RFC 4287 Atom syndication feed of CurveBook releases and highlights.",
    },
];

fn format_descriptor_token(d: &FormatDescriptor, is_export: bool) -> String {
    let ext = d.extensions.first().copied().unwrap_or(d.id);
    match d.kind {
        FormatKind::ProjectDir => format!("`.{ext}/`"),
        FormatKind::ForeignProject if is_export => format!("`.{ext}` (data-only)"),
        FormatKind::FigureVector | FormatKind::FigureRaster if matches!(ext, "svg" | "pdf" | "png" | "jpg" | "tiff" | "emf") => {
            format!("`{}`", ext.to_ascii_uppercase())
        }
        _ => format!("`.{ext}`"),
    }
}

fn format_registry_summary(is_export: bool) -> String {
    let reg = FormatRegistry::default_registry();
    let list = if is_export { reg.supported_export_formats() } else { reg.supported_import_formats() };
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();
    for d in list.into_iter().chain(std::iter::once(DESC_PLATE_MAP)) {
        if seen.insert(d.id) {
            tokens.push(format_descriptor_token(&d, is_export));
        }
    }
    tokens.join(", ")
}

fn build_quick_facts() -> Vec<(&'static str, String)> {
    vec![
        ("Licence", String::from("Dual-licensed under MIT OR Apache-2.0")),
        ("Platforms", String::from("macOS, Windows, Linux (plus FreeBSD preview)")),
        ("Implementation", String::from("Pure Rust, independently implemented from peer-reviewed scientific literature")),
        ("Privacy & network", String::from("Offline-first, zero telemetry, no outbound network connections, no auto-updater")),
        ("Formats read", format_registry_summary(false)),
        ("Formats written", format_registry_summary(true)),
        ("Interfaces", String::from("Desktop GUI (`curvebook`), headless CLI (`curvebook-cli`), local stdio MCP server (`curvebook-cli mcp`)")),
        ("Source code", String::from(GITHUB_REPO_URL)),
    ]
}

pub fn build_llms_txt(_root: &Path) -> Result<String, String> {
    let mut out = String::with_capacity(6144);
    let _ = writeln!(
        out,
        "# CurveBook\n\n> {SITE_SUMMARY}\n\nCurveBook is written in pure Rust and dual-licensed under MIT OR Apache-2.0. It provides an offline desktop GUI (`curvebook`), deterministic headless CLI (`curvebook-cli`), and local stdio Model Context Protocol (MCP) server (`curvebook-cli mcp`).\n\n## Quick Setup (CLI & MCP)\n\nFor the full step-by-step agent setup playbook (OS install, client config snippets, and verification), fetch [{agents_url}]({agents_url}).\n\n- **macOS (Homebrew, puts `curvebook-cli` on `PATH`):** `brew install --cask hausergroup/tap/curvebook`\n  - Direct `.dmg` binary path: `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`\n- **Windows:** Install from the [Microsoft Store]({MICROSOFT_STORE_URL}) (recommended, signed by Microsoft) or a signed `.msi` installer from [GitHub Releases]({GITHUB_RELEASES_URL}); per-user CLI path: `%LocalAppData%\\Programs\\CurveBook\\curvebook-cli.exe`\n- **Linux (x86_64 / aarch64):** Extract `curvebook-<version>-linux-<arch>.tar.gz` from [GitHub Releases]({GITHUB_RELEASES_URL}) and run `bin/curvebook-cli` directly (or run `./install.sh` to install `curvebook` and `curvebook-cli` into `~/.local/bin` without sudo)\n- **FreeBSD (x86_64 CLI/MCP):** Extract `curvebook-<version>-freebsd-x86_64.tar.gz` from [GitHub Releases]({GITHUB_RELEASES_URL}) and run `bin/curvebook-cli`\n- **Claude Desktop one-click:** Install the platform `.mcpb` bundle from [GitHub Releases]({GITHUB_RELEASES_URL})\n- **Register headless MCP server (recommended):** Run `curvebook-cli mcp --workdir <data-dir>` (all file reads, saves, and exports stay inside `<data-dir>`)\n  - Claude Code: `claude mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>`\n  - Codex: `codex mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>`\n  - JSON (`mcpServers`): `{{\"command\": \"<curvebook-cli>\", \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]}}`\n- **Live-attach to a running desktop window:** Launch `curvebook --control <port> --window` and connect with `curvebook-cli mcp --control-port <port>` (never combine `--control-port` with `--workdir`)\n- **Verify:** `curvebook-cli --version` and MCP tool `inspect_project`; call `list_commands` / `run_command` / `run_command_batch` for workflows, or `list_toolsets` / `enable_toolset` to load domain toolsets on demand.\n- **Inspect a result in one call:** MCP `run_command` with `result.generateReport` (`include_audit: true`) or CLI `curvebook-cli report <file> --include-audit` returns a single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices.\n\n## Key Pages\n",
        agents_url = published_url("agents.md"),
    );
    for page in LANDING_PAGE_SPECS.iter().chain(DISCOVERABILITY_KEY_PAGES) {
        let _ = writeln!(out, "- [{}]({}): {}", page.label, published_url(page.rel_path), page.description);
    }
    let _ = writeln!(
        out,
        "- [Source Code & Releases]({GITHUB_REPO_URL}): GitHub repository, issue tracker, and release packages.\n\n## Documentation Manual\n"
    );
    for page in MANUAL_HUB_PAGES {
        let _ = writeln!(out, "- [{}]({}): {}", page.title, manual_canonical_url(page.rel_path), page.description);
    }
    for g in MANUAL_GUIDES {
        let _ = writeln!(out, "- [{}]({}): {}", g.title, manual_canonical_url(g.rel_path), g.description);
    }
    for page in MANUAL_REGISTRY_PAGES.iter().chain(std::iter::once(&AZ_INDEX_PAGE)) {
        let _ = writeln!(out, "- [{}]({}): {}", page.title, manual_canonical_url(page.rel_path), page.description);
    }
    Ok(out)
}

pub fn build_agents_md(_root: &Path) -> Result<String, String> {
    let core_tools_list = curvebook_mcp::list_tools().into_iter().map(|t| format!("`{}`", t.name)).collect::<Vec<_>>().join(", ");
    let mut out = String::with_capacity(6144);
    let _ = writeln!(
        out,
        "# CurveBook — Agent Setup Guide\n\n> {SITE_SUMMARY}\n\nUse this checklist to install `curvebook-cli` and connect CurveBook's local stdio MCP server (`curvebook-cli mcp`) on behalf of a user. CurveBook runs entirely offline with zero telemetry.\n\n## 1. Check if `curvebook-cli` is already installed\n\n```sh\ncommand -v curvebook-cli && curvebook-cli --version\n```\n\nIf it is not on `PATH`, check the default OS locations before installing:\n\n- **macOS:** `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`\n- **Windows:** `%LocalAppData%\\Programs\\CurveBook\\curvebook-cli.exe`\n- **Linux:** `~/.local/bin/curvebook-cli` (after running `./install.sh`) or `./curvebook-<version>-linux-<arch>/bin/curvebook-cli` (extracted archive)\n\n## 2. Install CurveBook\n\nAll desktop packages include `curvebook-cli` and the local MCP server. Releases and SHA-256 checksums are published at {GITHUB_RELEASES_URL}.\n\n### macOS (macOS 11+, Apple Silicon & Intel)\n\nHomebrew cask installs the signed app and symlinks `curvebook-cli` onto `PATH`:\n\n```sh\nbrew install --cask hausergroup/tap/curvebook\n```\n\nWithout Homebrew, download `curvebook-<version>-macos-universal.dmg` from {GITHUB_RELEASES_URL}, copy `CurveBook.app` into `/Applications`, and invoke `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`.\n\n### Windows (Windows 10 & 11)\n\nInstall the signed package from the Microsoft Store (recommended): {MICROSOFT_STORE_URL}\n\nSigned standalone `.msi` installers (`x64` and `arm64`) are also available on GitHub Releases ({GITHUB_RELEASES_URL}). For per-user installs, the CLI path is:\n\n```text\nC:\\Users\\<USERNAME>\\AppData\\Local\\Programs\\CurveBook\\curvebook-cli.exe\n```\n\n### Linux (x86_64 & aarch64)\n\nDownload `curvebook-<version>-linux-x86_64.tar.gz` (or `aarch64`) from {GITHUB_RELEASES_URL} and extract:\n\n```sh\ntar -xzf curvebook-<version>-linux-x86_64.tar.gz\n./curvebook-<version>-linux-x86_64/bin/curvebook-cli --version\n```\n\nTo install both `curvebook` and `curvebook-cli` into `~/.local/bin` with desktop menu integration (no `sudo` required), run:\n\n```sh\n./curvebook-<version>-linux-x86_64/install.sh\n```\n\n### FreeBSD (x86_64, CLI & MCP only)\n\n```sh\ntar -xzf curvebook-<version>-freebsd-x86_64.tar.gz\n./bin/curvebook-cli --version\n```\n\n## 3. Choose the MCP attachment mode\n\n| Mode | Command | Notes |\n| --- | --- | --- |\n| Headless stdio (recommended) | `<curvebook-cli> mcp --workdir <data-dir>` | Confines all reads, saves, exports, and external links to `<data-dir>`. |\n| Live-attach stdio | `<curvebook-cli> mcp --control-port <port>` | Attaches to a running desktop window started with `curvebook --control <port> --window`. |\n\nRules:\n- Always pass `--workdir <data-dir>` in headless mode using an absolute path to the user's research data directory.\n- Never combine `--workdir` with `--control-port` (or `CURVEBOOK_CONTROL_PORT`); the server exits with code 2.\n- Never pass a raw bearer token on the command line; live-attach reads the per-port token file automatically or accepts `--control-token-file <path>` / `CURVEBOOK_CONTROL_TOKEN`.\n\n## 4. Register CurveBook in the MCP client\n\nReplace `<curvebook-cli>` with `curvebook-cli` (if on `PATH`) or the full OS path from Step 1, and `<data-dir>` with the user's absolute data folder path.\n\n### Claude Code\n\n```sh\nclaude mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>\n```\n\n### Claude Desktop\n\n- **One-click:** Download the platform `.mcpb` bundle from {GITHUB_RELEASES_URL} and install via **Settings > Extensions > Advanced > Install Extension**.\n- **Manual (`claude_desktop_config.json`):** Use the JSON block below, then fully quit and reopen Claude Desktop.\n\n### Generic JSON MCP clients (`mcp.json`)\n\n```json\n{{\n  \"mcpServers\": {{\n    \"curvebook\": {{\n      \"command\": \"<curvebook-cli>\",\n      \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]\n    }}\n  }}\n}}\n```\n\nOn Windows JSON, escape backslashes (`\\\\`) and expand `%LocalAppData%` to the real user path.\n\n### Codex CLI / ChatGPT desktop (`~/.codex/config.toml`)\n\n```sh\ncodex mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>\n```\n\nOr add to `~/.codex/config.toml` (Windows: `%USERPROFILE%\\.codex\\config.toml`):\n\n```toml\n[mcp_servers.curvebook]\ncommand = \"<curvebook-cli>\"\nargs = [\"mcp\", \"--workdir\", \"<data-dir>\"]\n```\n\n### VS Code (`.vscode/mcp.json`)\n\n```json\n{{\n  \"servers\": {{\n    \"curvebook\": {{\n      \"type\": \"stdio\",\n      \"command\": \"<curvebook-cli>\",\n      \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]\n    }}\n  }}\n}}\n```\n\n## 5. Verify the installation\n\n1. Check the CLI binary and command catalog:\n   ```sh\n   <curvebook-cli> --version\n   <curvebook-cli> commands --json\n   ```\n2. After registering the MCP server and restarting the client, call `inspect_project` (read-only) to confirm the connection.\n3. Core tools ({core_tools_list}) are available immediately. Use `list_commands` + `run_command`/`run_command_batch` by default, or call `list_toolsets` and `enable_toolset` to load domain command-group toolsets or the `gui` toolset on demand.\n4. To inspect a computed result in one call (what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices), run `result.generateReport` with `include_audit: true` via MCP or `curvebook-cli report <file> --include-audit` via CLI.\n\n## Further Documentation\n\n- [Documentation index (llms.txt)]({llms_url})\n- [Full plain-Markdown manual (llms-full.txt)]({llms_full_url})\n- [Agent usage skill (skill.md)]({skill_url})\n- [Machine-readable MCP server card]({server_card_url})\n- [MCP server reference]({mcp_ref_url})\n- [MCP tools, resources, and prompts registry]({mcp_reg_url})\n- [CLI reference]({cli_ref_url})\n- [Beginner MCP guide]({mcp_guide_url})\n- [Install guide]({install_url})\n- [Troubleshooting]({troubleshoot_url})",
        llms_url = published_url("llms.txt"),
        llms_full_url = published_url("llms-full.txt"),
        skill_url = published_url("skill.md"),
        server_card_url = published_url(MCP_SERVER_CARD_REL_PATH),
        mcp_ref_url = manual_canonical_url("automation/mcp.html"),
        mcp_reg_url = manual_canonical_url("registry/mcp-tools.html"),
        cli_ref_url = manual_canonical_url("automation/cli.html"),
        mcp_guide_url = manual_canonical_url("mcp-for-beginners.html"),
        install_url = manual_canonical_url("get-started.html"),
        troubleshoot_url = manual_canonical_url("troubleshooting.html"),
    );
    Ok(out)
}

pub fn build_llms_full_txt(root: &Path) -> Result<String, String> {
    let mut out = String::with_capacity(256 * 1024);
    let _ = writeln!(
        out,
        "# CurveBook — Full Reference Documentation\n\n> {SITE_SUMMARY}\n\n- Website: {SITE_BASE_URL}\n- Online Manual: {}\n- Concise Index: {}\n- Source Code: {GITHUB_REPO_URL}\n\n## Quick Facts\n\n| Property | Details |\n| --- | --- |",
        manual_canonical_url("index.html"),
        published_url("llms.txt")
    );
    for (k, v) in build_quick_facts() {
        let _ = writeln!(out, "| {k} | {v} |");
    }
    for g in MANUAL_GUIDES {
        let full = root.join(g.repo_path);
        if is_regular_file(&full) {
            let raw = std::fs::read_to_string(&full).map_err(|e| format!("read {}: {e}", g.repo_path))?;
            let cleaned = strip_internal_doc_links(&normalize_newlines(&raw));
            if !cleaned.trim().is_empty() {
                let _ = writeln!(out, "\n---\n\nCanonical URL: {}\n\n{}", manual_canonical_url(g.rel_path), cleaned.trim());
            }
        }
    }
    Ok(out)
}

fn is_internal_target(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    INTERNAL_TARGETS.iter().any(|p| lower.contains(p))
}
fn norm_ref(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

fn parse_balanced_brackets(slice: &str) -> Option<(&str, usize)> {
    let (after, mut depth, mut i) = (slice.strip_prefix('[')?, 1usize, 0usize);
    while let Some(rest) = after.get(i..).filter(|r| i < 2048 && !r.starts_with("\n\n")) {
        let ch = rest.chars().next()?;
        if ch == '\\' {
            i += 1 + after.get(i + 1..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8);
            continue;
        }
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((after.get(..i)?, i + 2));
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }
    None
}

fn parse_inline_link_dest(slice: &str) -> Option<(&str, usize)> {
    let after = slice.strip_prefix('(')?;
    let ws = after.bytes().take_while(u8::is_ascii_whitespace).count();
    let rest = after.get(ws..)?;
    let (dest, after_dest) = if let Some(lt) = rest.strip_prefix('<') {
        let close = lt.find('>')?;
        if close >= 2048 || lt.get(..close)?.contains('\n') {
            return None;
        }
        (lt.get(..close)?, ws + close + 2)
    } else {
        let (mut depth, mut i) = (0usize, 0usize);
        while let Some(cur) = rest.get(i..) {
            let ch = (i < 2048).then(|| cur.chars().next()).flatten()?;
            if ch == '\\' {
                i += 1 + rest.get(i + 1..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8);
                continue;
            }
            if ch.is_ascii_whitespace() || (ch == ')' && depth == 0) {
                break;
            }
            depth = if ch == '(' {
                depth + 1
            } else if ch == ')' {
                depth - 1
            } else {
                depth
            };
            i += ch.len_utf8();
        }
        (depth == 0).then(|| (rest.get(..i), ws + i)).and_then(|(d, p)| Some((d?, p)))?
    };
    let tail = after.get(after_dest..)?;
    let mut j = tail.bytes().take_while(u8::is_ascii_whitespace).count();
    if let Some(&q) = tail.as_bytes().get(j).filter(|&&b| b == b'"' || b == b'\'') {
        let (mut k, mut esc) = (j + 1, false);
        while let Some(&b) = tail.as_bytes().get(k) {
            k += 1;
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == q {
                break;
            }
        }
        j = k + tail.get(k..).map_or(0, |s| s.bytes().take_while(u8::is_ascii_whitespace).count());
    }
    (tail.as_bytes().get(j) == Some(&b')')).then_some((dest, 1 + after_dest + j + 1))
}

fn strip_links_segment(seg: &str, internal_refs: &BTreeSet<String>) -> String {
    let (mut out, mut i) = (String::with_capacity(seg.len()), 0usize);
    while let Some(rest) = seg.get(i..) {
        let Some(ch) = rest.chars().next() else { break };
        if ch == '`' {
            let n = parse_code_span_len(rest).unwrap_or_else(|| rest.bytes().take_while(|&b| b == b'`').count());
            out.push_str(rest.get(..n).unwrap_or(""));
            i += n;
            continue;
        }
        if ch == '<'
            && let Some((inner, _)) = rest.get(1..).and_then(|s| s.split_once('>'))
            && !inner.is_empty()
            && !inner.chars().any(char::is_whitespace)
            && !inner.contains('<')
            && is_internal_target(inner)
        {
            i += inner.len() + 2;
            continue;
        }
        if ch == '['
            && let Some((label, l_len)) = parse_balanced_brackets(rest)
        {
            let after = rest.get(l_len..).unwrap_or("");
            let drop_len = if let Some((dest, d_len)) = parse_inline_link_dest(after) {
                is_internal_target(dest).then_some(l_len + d_len)
            } else if let Some((r_lbl, r_len)) = parse_balanced_brackets(after) {
                let key = if r_lbl.trim().is_empty() { norm_ref(label) } else { norm_ref(r_lbl) };
                internal_refs.contains(&key).then_some(l_len + r_len)
            } else {
                internal_refs.contains(&norm_ref(label)).then_some(l_len)
            };
            if let Some(skip) = drop_len {
                out.push_str(&strip_links_segment(label, internal_refs));
                i += skip;
                continue;
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_internal_doc_links(md: &str) -> String {
    let (mut kept, mut internal_refs) = (String::with_capacity(md.len()), BTreeSet::new());
    for_each_fenced_line(md, |line, in_fence| {
        let def = (!in_fence)
            .then(|| {
                let (l, r) = line.trim_end_matches('\n').trim_start().strip_prefix('[')?.split_once("]:")?;
                let r = (!l.trim().is_empty() && !l.contains(['[', ']'])).then_some(r.trim_start())?;
                let dest = if let Some(lt) = r.strip_prefix('<') { lt.split_once('>')?.0 } else { r.split_whitespace().next()? };
                is_internal_target(dest).then(|| norm_ref(l))
            })
            .flatten();
        if let Some(key) = def {
            internal_refs.insert(key);
        } else {
            kept.push_str(line);
        }
    });
    let (mut out, mut pending) = (String::with_capacity(kept.len()), String::new());
    for_each_fenced_line(&kept, |line, in_fence| {
        if in_fence {
            if !pending.is_empty() {
                out.push_str(&strip_links_segment(&pending, &internal_refs));
                pending.clear();
            }
            out.push_str(line);
        } else {
            pending.push_str(line);
        }
    });
    if !pending.is_empty() {
        out.push_str(&strip_links_segment(&pending, &internal_refs));
    }
    out
}

pub fn build_skill_md(_root: &Path) -> Result<String, String> {
    Ok(strip_internal_doc_links(&normalize_newlines(SKILL_MD_SOURCE)))
}

pub(crate) struct WrittenLlmsFiles {
    pub(crate) llms_txt: String,
    pub(crate) llms_full: String,
    pub(crate) agents_md: String,
    pub(crate) skill_md: String,
    pub(crate) mcp_server_card: String,
}

fn resolve_card_version(root: &Path, version: Option<&str>) -> String {
    if let Some(v) = version.map(|s| s.trim().trim_start_matches('v')).filter(|s| !s.is_empty()) {
        return v.to_owned();
    }
    crate::scan_util::workspace_version_or_pkg(root)
}

pub fn build_mcp_server_card_json(root: &Path, version: Option<&str>) -> Result<String, String> {
    let resolved_version = resolve_card_version(root, version);
    let core_tools: Vec<serde_json::Value> = curvebook_mcp::list_tools()
        .into_iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
            })
        })
        .collect();
    let prompts: Vec<serde_json::Value> = curvebook_mcp::list_prompts()
        .into_iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name,
                "title": p.title,
                "description": p.description,
            })
        })
        .collect();
    let resource_templates: Vec<serde_json::Value> = curvebook_mcp::list_resource_templates()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "uriTemplate": r.uri_template,
                "name": r.name,
                "title": r.title,
                "mimeType": r.mime_type,
            })
        })
        .collect();
    let card = serde_json::json!({
        "schemaVersion": "1.0",
        "serverInfo": {
            "name": curvebook_mcp::SERVER_NAME,
            "title": "CurveBook",
            "version": resolved_version,
            "description": SITE_SUMMARY,
            "websiteUrl": SITE_BASE_URL.trim_end_matches('/'),
            "license": "MIT OR Apache-2.0",
        },
        "protocolVersion": curvebook_mcp::MCP_PROTOCOL_VERSION,
        "supportedProtocolVersions": curvebook_mcp::SUPPORTED_PROTOCOL_VERSIONS,
        "capabilities": curvebook_mcp::server_capabilities(),
        "instructions": curvebook_mcp::SERVER_INSTRUCTIONS,
        "transport": {
            "type": "stdio",
            "framing": ["ndjson", "content-length"],
            "command": "curvebook-cli",
            "args": ["mcp", "--workdir", "<data-dir>"],
            "liveAttachArgs": ["mcp", "--control-port", "<port>"],
            "offline": true,
            "telemetry": false,
        },
        "install": {
            "releasesUrl": GITHUB_RELEASES_URL,
            "macos": {
                "homebrew": "brew install --cask hausergroup/tap/curvebook",
                "binaryPath": "/Applications/CurveBook.app/Contents/MacOS/curvebook-cli",
            },
            "windows": {
                "microsoftStoreUrl": MICROSOFT_STORE_URL,
                "binaryPath": "%LocalAppData%\\Programs\\CurveBook\\curvebook-cli.exe",
            },
            "linux": {
                "archiveExtract": "tar -xzf curvebook-<version>-linux-x86_64.tar.gz",
                "installScript": "./curvebook-<version>-linux-x86_64/install.sh",
                "installedBinaryPath": "~/.local/bin/curvebook-cli",
                "binaryPath": "./curvebook-<version>-linux-x86_64/bin/curvebook-cli",
            },
            "freebsd": {
                "archiveExtract": "tar -xzf curvebook-<version>-freebsd-x86_64.tar.gz",
                "binaryPath": "./bin/curvebook-cli",
            },
            "claudeDesktopMcpbReleasesUrl": GITHUB_RELEASES_URL,
        },
        "coreTools": core_tools,
        "prompts": prompts,
        "resourceTemplates": resource_templates,
        "documentation": {
            "agents": published_url("agents.md"),
            "skill": published_url("skill.md"),
            "llms": published_url("llms.txt"),
            "llmsFull": published_url("llms-full.txt"),
            "mcpReference": manual_canonical_url("automation/mcp.html"),
            "mcpRegistry": manual_canonical_url("registry/mcp-tools.html"),
            "cliReference": manual_canonical_url("automation/cli.html"),
            "repository": GITHUB_REPO_URL,
        },
    });
    let mut json = serde_json::to_string_pretty(&card).map_err(|e| format!("serialize {MCP_SERVER_CARD_REL_PATH}: {e}"))?;
    json.push('\n');
    Ok(json)
}

pub(crate) fn write_llms_files_into(root: &Path, out_dir: &Path, version: Option<&str>) -> Result<WrittenLlmsFiles, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let files = WrittenLlmsFiles {
        llms_txt: build_llms_txt(root)?,
        llms_full: build_llms_full_txt(root)?,
        agents_md: build_agents_md(root)?,
        skill_md: build_skill_md(root)?,
        mcp_server_card: build_mcp_server_card_json(root, version)?,
    };
    for (name, content) in [
        ("llms.txt", files.llms_txt.as_str()),
        ("llms-full.txt", files.llms_full.as_str()),
        ("agents.md", files.agents_md.as_str()),
        ("skill.md", files.skill_md.as_str()),
        (MCP_SERVER_CARD_REL_PATH, files.mcp_server_card.as_str()),
    ] {
        let path = out_dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        write_atomic(&path, content.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn llms_files_are_deterministic_and_strip_internal_links() {
        let root = TestDir::new("docs-llms");
        root.write("docs/reference/get-started.md", "# Get Started\r\n\r\nSee [arr[0]](../ROADMAP.md), [doc](../audit/r(1).md), [r][r], [st][], <https://github.com/HauserGroup/curvebook/blob/main/docs/ROADMAP.md>, and [Keep](get-started.md).\r\n\r\n[r]: ../ROADMAP.md\r\n[st]: ../STATUS.md\r\n");
        root.write("docs/ROADMAP.md", "SECRET_ROADMAP");
        let txt = build_llms_txt(root.path()).unwrap();
        assert!(
            txt.contains(SITE_SUMMARY)
                && txt.contains("## Quick Setup (CLI & MCP)")
                && txt.contains("https://curvebook.org/agents.md")
                && txt.contains("https://curvebook.org/releases.xml")
                && txt.contains("brew install --cask hausergroup/tap/curvebook")
                && txt.contains("https://curvebook.org/manual/latest/index.html")
                && !txt.contains("ROADMAP.md")
        );
        let agents = build_agents_md(root.path()).unwrap();
        assert_eq!(agents, build_agents_md(root.path()).unwrap());
        assert!(
            agents.contains("# CurveBook — Agent Setup Guide")
                && agents.contains("claude mcp add curvebook")
                && agents.contains("codex mcp add curvebook")
                && agents.contains("inspect_project")
                && agents.contains("`audit_project`")
                && agents.contains("https://curvebook.org/llms.txt")
                && !agents.contains("ROADMAP.md")
        );
        let skill = build_skill_md(root.path()).unwrap();
        assert_eq!(skill, build_skill_md(root.path()).unwrap());
        assert!(skill.starts_with("---\nname: curvebook\n") && skill.contains("run_command_batch") && !skill.contains("ROADMAP.md"));
        let card_raw = build_mcp_server_card_json(root.path(), None).unwrap();
        assert_eq!(card_raw, build_mcp_server_card_json(root.path(), None).unwrap());
        let custom_card: serde_json::Value = serde_json::from_str(&build_mcp_server_card_json(root.path(), Some("v9.8.7")).unwrap()).unwrap();
        assert_eq!(custom_card["serverInfo"]["version"], "9.8.7");
        let card: serde_json::Value = serde_json::from_str(&card_raw).unwrap();
        assert_eq!(card["serverInfo"]["name"], curvebook_mcp::SERVER_NAME);
        assert_eq!(card["protocolVersion"], curvebook_mcp::MCP_PROTOCOL_VERSION);
        assert_eq!(card["transport"]["type"], "stdio");
        // CB-1141: the card's capabilities are exactly what `initialize` returns.
        let mut state = curvebook_mcp::McpServerState::new();
        let init = curvebook_mcp::dispatch_json_value(
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": curvebook_mcp::MCP_PROTOCOL_VERSION } }),
            &mut state,
        )
        .unwrap();
        assert_eq!(card["capabilities"], init["result"]["capabilities"]);
        assert!(card["coreTools"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(card["prompts"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(card["resourceTemplates"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(!card_raw.contains("ROADMAP.md"));
        let full = build_llms_full_txt(root.path()).unwrap();
        assert_eq!(full, build_llms_full_txt(root.path()).unwrap());
        assert!(
            !full.contains('\r')
                && full.contains("`.prism` (data-only)")
                && full.contains("`JPG`")
                && full.contains("See arr[0], doc, r, st, , and [Keep](get-started.md).")
        );
        for bad in ["ROADMAP.md", "STATUS.md", "audit/", "SECRET_ROADMAP"] {
            assert!(!full.contains(bad), "leaked `{bad}`");
        }
    }
}
