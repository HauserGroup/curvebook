//! Generated AI-discoverability plain-Markdown maps (`R12.10`): `llms.txt`, `llms-full.txt`,
//! `agents.md`, `skill.md`, and `.well-known/mcp/server-card.json`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use curvebook_platform::write_atomic;

use super::markdown::{parse_code_span_len, parse_fence_open};
use super::seo::{SITE_BASE_URL, manual_canonical_url, published_url};
use super::sitemap::MANUAL_GUIDES;
use crate::scan_util::{is_regular_file, normalize_newlines};

pub const SITE_SUMMARY: &str = "CurveBook is a free, open-source biostatistics, nonlinear regression, and scientific graphing application for macOS, Windows, and Linux. It runs offline with zero telemetry and opens .pzfx and .prism data files.";
const GITHUB_REPO_URL: &str = "https://github.com/HauserGroup/curvebook";
pub const MCP_SERVER_CARD_REL_PATH: &str = ".well-known/mcp/server-card.json";
const SKILL_MD_SOURCE: &str = include_str!("../../../skills/curvebook/SKILL.md");
const MICROSOFT_STORE_URL: &str = "https://apps.microsoft.com/detail/9PJ2H7W5LDWJ";
const GITHUB_RELEASES_URL: &str = "https://github.com/HauserGroup/curvebook/releases";
const INTERNAL_TARGETS: &[&str] = &["roadmap.md", "status.md", "audit/", "planning/", "evidence/", "history/"];

const KEY_PAGES: &[(&str, &str, &str)] = &[
    ("CurveBook home", "index.html", "Overview, feature summary with links into the manual, and Beta release downloads."),
    (
        "Open .pzfx and .prism files",
        "open-pzfx-files.html",
        "Open .pzfx and .prism data files offline on macOS, Windows, and Linux, recompute verified .prism analyses live with snapshot fallback for other designs, and export tables to CSV, data-only .pzfx, or CurveBook projects.",
    ),
    (
        "Empirical .prism and .pzfx specification",
        "pzfx-format-specification.html",
        "Clean-room empirical specification of .prism (ZIP/JSON/CSV, .dt digests, and proprietary vendor blobs) and .pzfx (XML and legacy PCFF) files observed across 3,719 public Zenodo files.",
    ),
    (
        "Comparison and migration guide",
        "compare.html",
        "Dated, factual comparison covering licensing, operating systems (including native Linux), offline privacy, .pzfx and .prism file interoperability, and common lab workflows.",
    ),
    (
        "Tutorials and example datasets",
        "tutorials.html",
        "Ten step-by-step scientific workflows paired with built-in Welcome screen example projects and starter datasets.",
    ),
    (
        "Statistical methods and feature matrix",
        "statistical-methods.html",
        "Complete matrix of statistical analyses, nonlinear regression models (4PL, 5PL, EC50, kinetics), publication graphs, file formats, platforms, and offline privacy guarantees.",
    ),
    (
        "Statistical verification and NIST StRD validation",
        "verification.html",
        "How CurveBook validates biostatistics and nonlinear regression against NIST StRD certified datasets, independent R reference oracles, and peer-reviewed literature.",
    ),
    (
        "Releases",
        "releases.html",
        "User-facing release notes, highlights, known issues, and download verification links for each CurveBook Beta release.",
    ),
    (
        "CurveBook on Linux",
        "linux.html",
        "Native pure-Rust biostatistics and nonlinear curve fitting AppImage for Linux (x86_64 and aarch64), Wayland/X11, headless CLI, and local MCP.",
    ),
    (
        "Frequently asked questions",
        "faq.html",
        "Quick facts and direct answers on licensing, file formats, offline privacy, platforms, statistical methods, and MCP automation.",
    ),
    ("Privacy Policy", "privacy.html", "Local-first architecture, zero telemetry, no outbound network connections, and no auto-updater."),
    (
        "Agent setup guide (agents.md)",
        "agents.md",
        "Step-by-step installation, CLI path, MCP client registration, and verification checklist for AI agents.",
    ),
    (
        "Agent usage skill (skill.md)",
        "skill.md",
        "Operational Agent Skill (SKILL.md) for using CurveBook's MCP server and CLI: table archetypes, batching, curve fitting, .pzfx/.prism hygiene, and figure export.",
    ),
    (
        "MCP server card (.well-known/mcp/server-card.json)",
        MCP_SERVER_CARD_REL_PATH,
        "Machine-readable JSON metadata for CurveBook's local stdio MCP server (protocol versions, capabilities, tools, prompts, resources, and install paths).",
    ),
    (
        "Full reference compilation (llms-full.txt)",
        "llms-full.txt",
        "Single-file plain-Markdown compilation of the CurveBook summary, quick facts, and all hand-written reference guides.",
    ),
];

const MANUAL_HUBS_AND_REGISTRIES: &[(&str, &str, &str)] = &[
    (
        "index.html",
        "CurveBook reference manual",
        "Section map and typed reference manual for CurveBook statistical analyses, curve fitting, graphics, MCP, and CLI automation.",
    ),
    (
        "reference.html",
        "Reference",
        "Grouped reference directory for CurveBook concepts, data tables, statistical analyses, curve fitting, graphs, files, settings, and glossary.",
    ),
    (
        "support.html",
        "Support",
        "Troubleshooting, known issues, offline privacy guarantees, dual licensing, security reporting, and contributor guides.",
    ),
    (
        "registry/tables.html",
        "Tables, analyses and error codes registry",
        "Live typed registry of table archetypes, subcolumn modes, analysis kinds, and engine error codes.",
    ),
    (
        "registry/equations.html",
        "Parametric equations and fitting registry",
        "Live typed registry of built-in nonlinear regression equations, parameters, and constraints.",
    ),
    (
        "registry/graphs.html",
        "Graphs, scales and palettes registry",
        "Live typed registry of graph kinds, axis scales, error bar options, palettes, and layout features.",
    ),
    (
        "registry/formats.html",
        "Formats and schemas registry",
        "Live typed registry of supported import/export formats, archive schemas, and user preference keys.",
    ),
    ("registry/commands.html", "Engine and UI command registry", "Live typed registry of CurveBook engine commands and desktop UI actions."),
    (
        "registry/shortcuts.html",
        "Keyboard shortcuts and UI commands",
        "Auto-generated CurveBook keyboard shortcuts and desktop UI commands compiled from UI_COMMANDS and the command registry.",
    ),
    (
        "registry/mcp-tools.html",
        "MCP tools, toolsets, resources and prompts",
        "Live typed registry of CurveBook Model Context Protocol tools, resource URI schemes, and prompts.",
    ),
    ("registry/cli.html", "CLI subcommands and flags registry", "Live typed registry of headless curvebook-cli subcommands and flags."),
    (
        "az-index.html",
        "A–Z reference index",
        "Alphabetical index of CurveBook analyses, equations, graph kinds, tables, commands, MCP tools, CLI flags, formats, and preferences.",
    ),
];

const QUICK_FACTS: &[(&str, &str)] = &[
    ("Licence", "Dual-licensed under MIT OR Apache-2.0"),
    ("Platforms", "macOS, Windows, Linux (plus FreeBSD preview)"),
    ("Implementation", "Pure Rust, independently implemented from peer-reviewed scientific literature"),
    ("Privacy & network", "Offline-first, zero telemetry, no outbound network connections, no auto-updater"),
    ("Formats read", "`.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.cbplate`, `.pzfx`, `.prism`, `.csv`/`.tsv`, `.xlsx`"),
    (
        "Formats written",
        "`.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.cbplate`, `.pzfx` (data-only), `.csv`/`.tsv`, `.json`, `SVG`, `PDF`, `PNG`, `TIFF`, `EMF`, `.docx`, `.pptx`",
    ),
    ("Interfaces", "Desktop GUI (`curvebook`), headless CLI (`curvebook-cli`), local stdio MCP server (`curvebook-cli mcp`)"),
    ("Source code", GITHUB_REPO_URL),
];

pub fn build_llms_txt(_root: &Path) -> Result<String, String> {
    let mut out = String::with_capacity(6144);
    let _ = writeln!(
        out,
        "# CurveBook\n\n> {SITE_SUMMARY}\n\nCurveBook is written in pure Rust and dual-licensed under MIT OR Apache-2.0. It provides an offline desktop GUI (`curvebook`), deterministic headless CLI (`curvebook-cli`), and local stdio Model Context Protocol (MCP) server (`curvebook-cli mcp`).\n\n## Quick Setup (CLI & MCP)\n\nFor the full step-by-step agent setup playbook (OS install, client config snippets, and verification), fetch [{agents_url}]({agents_url}).\n\n- **macOS (Homebrew, puts `curvebook-cli` on `PATH`):** `brew install --cask hausergroup/tap/curvebook`\n  - Direct `.dmg` binary path: `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`\n- **Windows:** Install from the [Microsoft Store]({MICROSOFT_STORE_URL}) (recommended, signed by Microsoft) or a signed `.msi` installer from [GitHub Releases]({GITHUB_RELEASES_URL}); per-user CLI path: `%LocalAppData%\\Programs\\CurveBook\\curvebook-cli.exe`\n- **Linux (x86_64 / aarch64):** Extract `curvebook-<version>-linux-<arch>.tar.gz` from [GitHub Releases]({GITHUB_RELEASES_URL}) and run `bin/curvebook-cli` directly (or run `./install.sh` to install `curvebook` and `curvebook-cli` into `~/.local/bin` without sudo)\n- **FreeBSD (x86_64 CLI/MCP):** Extract `curvebook-<version>-freebsd-x86_64.tar.gz` from [GitHub Releases]({GITHUB_RELEASES_URL}) and run `bin/curvebook-cli`\n- **Claude Desktop one-click:** Install the platform `.mcpb` bundle from [GitHub Releases]({GITHUB_RELEASES_URL})\n- **Register headless MCP server (recommended):** Run `curvebook-cli mcp --workdir <data-dir>` (all file reads, saves, and exports stay inside `<data-dir>`)\n  - Claude Code: `claude mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>`\n  - Codex: `codex mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>`\n  - JSON (`mcpServers`): `{{\"command\": \"<curvebook-cli>\", \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]}}`\n- **Live-attach to a running desktop window:** Launch `curvebook --control <port> --window` and connect with `curvebook-cli mcp --control-port <port>` (never combine `--control-port` with `--workdir`)\n- **Verify:** `curvebook-cli --version` and MCP tool `doc_inspect`; call `list_toolsets` / `enable_toolset` to load domain toolsets on demand.\n\n## Key Pages\n",
        agents_url = published_url("agents.md"),
    );
    for &(label, rel, desc) in KEY_PAGES {
        let _ = writeln!(out, "- [{label}]({}): {desc}", published_url(rel));
    }
    let _ = writeln!(
        out,
        "- [Source Code & Releases]({GITHUB_REPO_URL}): GitHub repository, issue tracker, and release packages.\n\n## Documentation Manual\n"
    );
    for &(rel, title, desc) in &MANUAL_HUBS_AND_REGISTRIES[..3] {
        let _ = writeln!(out, "- [{title}]({}): {desc}", manual_canonical_url(rel));
    }
    for g in MANUAL_GUIDES {
        let _ = writeln!(out, "- [{}]({}): {}", g.title, manual_canonical_url(g.rel_path), g.description);
    }
    for &(rel, title, desc) in &MANUAL_HUBS_AND_REGISTRIES[3..] {
        let _ = writeln!(out, "- [{title}]({}): {desc}", manual_canonical_url(rel));
    }
    Ok(out)
}

pub fn build_agents_md(_root: &Path) -> Result<String, String> {
    let mut out = String::with_capacity(6144);
    let _ = writeln!(
        out,
        "# CurveBook — Agent Setup Guide\n\n> {SITE_SUMMARY}\n\nUse this checklist to install `curvebook-cli` and connect CurveBook's local stdio MCP server (`curvebook-cli mcp`) on behalf of a user. CurveBook runs entirely offline with zero telemetry.\n\n## 1. Check if `curvebook-cli` is already installed\n\n```sh\ncommand -v curvebook-cli && curvebook-cli --version\n```\n\nIf it is not on `PATH`, check the default OS locations before installing:\n\n- **macOS:** `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`\n- **Windows:** `%LocalAppData%\\Programs\\CurveBook\\curvebook-cli.exe`\n- **Linux:** `~/.local/bin/curvebook-cli` (after running `./install.sh`) or `./curvebook-<version>-linux-<arch>/bin/curvebook-cli` (extracted archive)\n\n## 2. Install CurveBook\n\nAll desktop packages include `curvebook-cli` and the local MCP server. Releases and SHA-256 checksums are published at {GITHUB_RELEASES_URL}.\n\n### macOS (macOS 11+, Apple Silicon & Intel)\n\nHomebrew cask installs the signed app and symlinks `curvebook-cli` onto `PATH`:\n\n```sh\nbrew install --cask hausergroup/tap/curvebook\n```\n\nWithout Homebrew, download `curvebook-<version>-macos-universal.dmg` from {GITHUB_RELEASES_URL}, copy `CurveBook.app` into `/Applications`, and invoke `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`.\n\n### Windows (Windows 10 & 11)\n\nInstall the signed package from the Microsoft Store (recommended): {MICROSOFT_STORE_URL}\n\nSigned standalone `.msi` installers (`x64` and `arm64`) are also available on GitHub Releases ({GITHUB_RELEASES_URL}). For per-user installs, the CLI path is:\n\n```text\nC:\\Users\\<USERNAME>\\AppData\\Local\\Programs\\CurveBook\\curvebook-cli.exe\n```\n\n### Linux (x86_64 & aarch64)\n\nDownload `curvebook-<version>-linux-x86_64.tar.gz` (or `aarch64`) from {GITHUB_RELEASES_URL} and extract:\n\n```sh\ntar -xzf curvebook-<version>-linux-x86_64.tar.gz\n./curvebook-<version>-linux-x86_64/bin/curvebook-cli --version\n```\n\nTo install both `curvebook` and `curvebook-cli` into `~/.local/bin` with desktop menu integration (no `sudo` required), run:\n\n```sh\n./curvebook-<version>-linux-x86_64/install.sh\n```\n\n### FreeBSD (x86_64, CLI & MCP only)\n\n```sh\ntar -xzf curvebook-<version>-freebsd-x86_64.tar.gz\n./bin/curvebook-cli --version\n```\n\n## 3. Choose the MCP attachment mode\n\n| Mode | Command | Notes |\n| --- | --- | --- |\n| Headless stdio (recommended) | `<curvebook-cli> mcp --workdir <data-dir>` | Confines all reads, saves, exports, and external links to `<data-dir>`. |\n| Live-attach stdio | `<curvebook-cli> mcp --control-port <port>` | Attaches to a running desktop window started with `curvebook --control <port> --window`. |\n\nRules:\n- Always pass `--workdir <data-dir>` in headless mode using an absolute path to the user's research data directory.\n- Never combine `--workdir` with `--control-port` (or `CURVEBOOK_CONTROL_PORT`); the server exits with code 2.\n- Never pass a raw bearer token on the command line; live-attach reads the per-port token file automatically or accepts `--control-token-file <path>` / `CURVEBOOK_CONTROL_TOKEN`.\n\n## 4. Register CurveBook in the MCP client\n\nReplace `<curvebook-cli>` with `curvebook-cli` (if on `PATH`) or the full OS path from Step 1, and `<data-dir>` with the user's absolute data folder path.\n\n### Claude Code\n\n```sh\nclaude mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>\n```\n\n### Claude Desktop\n\n- **One-click:** Download the platform `.mcpb` bundle from {GITHUB_RELEASES_URL} and install via **Settings > Extensions > Advanced > Install Extension**.\n- **Manual (`claude_desktop_config.json`):** Use the JSON block below, then fully quit and reopen Claude Desktop.\n\n### Generic JSON MCP clients (`mcp.json`)\n\n```json\n{{\n  \"mcpServers\": {{\n    \"curvebook\": {{\n      \"command\": \"<curvebook-cli>\",\n      \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]\n    }}\n  }}\n}}\n```\n\nOn Windows JSON, escape backslashes (`\\\\`) and expand `%LocalAppData%` to the real user path.\n\n### Codex CLI / ChatGPT desktop (`~/.codex/config.toml`)\n\n```sh\ncodex mcp add curvebook -- <curvebook-cli> mcp --workdir <data-dir>\n```\n\nOr add to `~/.codex/config.toml` (Windows: `%USERPROFILE%\\.codex\\config.toml`):\n\n```toml\n[mcp_servers.curvebook]\ncommand = \"<curvebook-cli>\"\nargs = [\"mcp\", \"--workdir\", \"<data-dir>\"]\n```\n\n### VS Code (`.vscode/mcp.json`)\n\n```json\n{{\n  \"servers\": {{\n    \"curvebook\": {{\n      \"type\": \"stdio\",\n      \"command\": \"<curvebook-cli>\",\n      \"args\": [\"mcp\", \"--workdir\", \"<data-dir>\"]\n    }}\n  }}\n}}\n```\n\n## 5. Verify the installation\n\n1. Check the CLI binary and command catalog:\n   ```sh\n   <curvebook-cli> --version\n   <curvebook-cli> commands --json\n   ```\n2. After registering the MCP server and restarting the client, call `doc_inspect` (read-only) to confirm the connection.\n3. Core tools (`doc_inspect`, `open_file`, `save_file`, `command_list`, `command_run`, `command_batch`, `render_preview`, `export`, `list_toolsets`, `enable_toolset`) are available immediately. Call `list_toolsets` and `enable_toolset` to load domain command-group toolsets or the `gui` toolset on demand.\n\n## Further Documentation\n\n- [Documentation index (llms.txt)]({llms_url})\n- [Full plain-Markdown manual (llms-full.txt)]({llms_full_url})\n- [Agent usage skill (skill.md)]({skill_url})\n- [Machine-readable MCP server card]({server_card_url})\n- [MCP server reference]({mcp_ref_url})\n- [MCP tools, resources, and prompts registry]({mcp_reg_url})\n- [CLI reference]({cli_ref_url})\n- [Beginner MCP guide]({mcp_guide_url})\n- [Install guide]({install_url})\n- [Troubleshooting]({troubleshoot_url})",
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
    for &(k, v) in QUICK_FACTS {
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

fn for_each_fenced_line<'a>(md: &'a str, mut on_line: impl FnMut(&'a str, bool)) {
    let mut fence = None::<(u8, usize)>;
    for line in md.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n').trim();
        if let Some((ch, min_len)) = fence {
            on_line(line, true);
            let n = trimmed.bytes().take_while(|&b| b == ch).count();
            if n >= min_len && trimmed.get(n..).is_some_and(|r| r.trim().is_empty()) {
                fence = None;
            }
        } else if let Some(open) = parse_fence_open(trimmed) {
            fence = Some(open);
            on_line(line, true);
        } else {
            on_line(line, false);
        }
    }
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

pub fn build_mcp_server_card_json(_root: &Path) -> Result<String, String> {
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
            "version": env!("CARGO_PKG_VERSION"),
            "description": SITE_SUMMARY,
            "websiteUrl": SITE_BASE_URL.trim_end_matches('/'),
            "license": "MIT OR Apache-2.0",
        },
        "protocolVersion": curvebook_mcp::MCP_PROTOCOL_VERSION,
        "supportedProtocolVersions": curvebook_mcp::SUPPORTED_PROTOCOL_VERSIONS,
        "capabilities": {
            "tools": { "listChanged": true },
            "resources": { "subscribe": false, "listChanged": true },
            "prompts": { "listChanged": false },
            "completions": {},
            "logging": {},
            "extensions": {
                curvebook_mcp::EXT_TASKS: {
                    "cancel": true,
                    "requests": {
                        "tools": { "call": {} }
                    }
                }
            },
        },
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

pub fn write_llms_files_into(root: &Path, out_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    for (name, content) in [
        ("llms.txt", build_llms_txt(root)?),
        ("llms-full.txt", build_llms_full_txt(root)?),
        ("agents.md", build_agents_md(root)?),
        ("skill.md", build_skill_md(root)?),
        (MCP_SERVER_CARD_REL_PATH, build_mcp_server_card_json(root)?),
    ] {
        let path = out_dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        write_atomic(&path, content.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    Ok(())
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
                && agents.contains("doc_inspect")
                && agents.contains("https://curvebook.org/llms.txt")
                && !agents.contains("ROADMAP.md")
        );
        let skill = build_skill_md(root.path()).unwrap();
        assert_eq!(skill, build_skill_md(root.path()).unwrap());
        assert!(skill.starts_with("---\nname: curvebook\n") && skill.contains("command_batch") && !skill.contains("ROADMAP.md"));
        let card_raw = build_mcp_server_card_json(root.path()).unwrap();
        assert_eq!(card_raw, build_mcp_server_card_json(root.path()).unwrap());
        let card: serde_json::Value = serde_json::from_str(&card_raw).unwrap();
        assert_eq!(card["serverInfo"]["name"], curvebook_mcp::SERVER_NAME);
        assert_eq!(card["protocolVersion"], curvebook_mcp::MCP_PROTOCOL_VERSION);
        assert_eq!(card["transport"]["type"], "stdio");
        assert!(card["coreTools"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(card["prompts"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(card["resourceTemplates"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(!card_raw.contains("ROADMAP.md"));
        let full = build_llms_full_txt(root.path()).unwrap();
        assert_eq!(full, build_llms_full_txt(root.path()).unwrap());
        assert!(!full.contains('\r') && full.contains("See arr[0], doc, r, st, , and [Keep](get-started.md)."));
        for bad in ["ROADMAP.md", "STATUS.md", "audit/", "SECRET_ROADMAP"] {
            assert!(!full.contains(bad), "leaked `{bad}`");
        }
    }
}
