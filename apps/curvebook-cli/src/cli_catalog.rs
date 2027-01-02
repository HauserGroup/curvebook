//! Typed descriptor catalog for `curvebook-cli` subcommands, flags, and exit codes.
//!
//! Drives both `curvebook-cli --help` / per-subcommand `--help` output and the static
//! documentation site's CLI reference page so flag syntax, defaults, and exit codes stay in sync.

/// Canonical online documentation URL for `curvebook-cli`.
pub const CLI_DOCS_URL: &str =
    concat!("https://curvebook.org/manual/v", env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"), "/automation/cli.html",);

/// Canonical online registry URL containing per-subcommand `#cli-<id>` fragment targets.
pub const CLI_REGISTRY_DOCS_URL: &str =
    concat!("https://curvebook.org/manual/v", env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"), "/registry/cli.html",);

/// Descriptor for a CLI flag option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliFlagSpec {
    /// Long flag name including leading `--` (for example `"--workdir"`).
    pub long: &'static str,
    /// Optional short alias including leading `-` (for example `Some("-o")`).
    pub short: Option<&'static str>,
    /// Optional argument placeholder (for example `Some("<dir>")`), or `None` for boolean flags.
    pub value_placeholder: Option<&'static str>,
    /// Documented default behavior or value when omitted.
    pub default_value: &'static str,
    /// Concise behavior description.
    pub description: &'static str,
}

/// Descriptor for a CLI positional argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliPositionalSpec {
    /// Positional token shown in usage lines (for example `"<file>"`).
    pub syntax: &'static str,
    /// Whether the positional argument is mandatory.
    pub required: bool,
    /// Concise argument description.
    pub description: &'static str,
}

/// Descriptor for a `curvebook-cli` command form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliCommandSpec {
    /// Canonical command identifier (`"info"`, `"direct-command"`, `"mcp"`, etc.).
    pub id: &'static str,
    /// Usage synopsis line printed beneath `commands:` in `curvebook-cli --help`.
    pub usage_line: &'static str,
    /// Short one-line summary shown in `--help` and reference tables.
    pub summary: &'static str,
    /// Ordered positional arguments accepted by this subcommand.
    pub positionals: &'static [CliPositionalSpec],
    /// Ordered flags accepted by this subcommand.
    pub flags: &'static [CliFlagSpec],
}

/// Descriptor for a deterministic `curvebook-cli` process exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliExitCodeSpec {
    /// Numeric POSIX exit status.
    pub code: u8,
    /// Symbolic constant name in `apps/curvebook-cli/src/error.rs`.
    pub name: &'static str,
    /// Conditions under which this exit status is returned.
    pub meaning: &'static str,
}

/// Top-level global options accepted by `curvebook-cli`.
pub const CLI_GLOBAL_FLAGS: &[CliFlagSpec] = &[
    CliFlagSpec { long: "--version", short: Some("-V"), value_placeholder: None, default_value: "—", description: "print version and exit" },
    CliFlagSpec { long: "--help", short: Some("-h"), value_placeholder: None, default_value: "—", description: "print this help message and exit" },
];

/// Deterministic exit codes returned by `curvebook-cli`.
pub const CLI_EXIT_CODES: &[CliExitCodeSpec] = &[
    CliExitCodeSpec { code: 0, name: "EXIT_OK", meaning: "Command completed cleanly." },
    CliExitCodeSpec {
        code: 1,
        name: "EXIT_RUNTIME",
        meaning: "Runtime, filesystem I/O, archive/format, solver, rendering, or engine execution error.",
    },
    CliExitCodeSpec {
        code: 2,
        name: "EXIT_USAGE_OR_POLICY",
        meaning: "Invalid CLI syntax, unknown flag/command, malformed batch/script schema, or `--workdir` path containment violation.",
    },
    CliExitCodeSpec { code: 130, name: "EXIT_INTERRUPTED", meaning: "Operation cancelled or interrupted (`SIGINT` / `ErrorCode::Cancelled`)." },
];

const FLAG_JSON: CliFlagSpec = CliFlagSpec {
    long: "--json",
    short: None,
    value_placeholder: None,
    default_value: "false",
    description: "Emit structured JSON output (and structured JSON errors on failure).",
};

const FLAG_WORKDIR: CliFlagSpec = CliFlagSpec {
    long: "--workdir",
    short: None,
    value_placeholder: Some("<dir>"),
    default_value: "unconstrained (current working directory)",
    description: "Confine all file reads, saves, exports, and external CSV/TSV links strictly within `<dir>`.",
};

const EXPORT_CONVERT_FLAGS: &[CliFlagSpec] = &[
    CliFlagSpec {
        long: "--out",
        short: Some("-o"),
        value_placeholder: Some("<out>"),
        default_value: "positional `<out>`",
        description: "Explicit output file or `.curvebook.d` directory path.",
    },
    CliFlagSpec {
        long: "--format",
        short: None,
        value_placeholder: Some("<fmt>"),
        default_value: "inferred from `<out>` extension",
        description: "Explicit target format (`curvebook`, `curvebook.d`, `cbtemplate`, `pzfx`, `.prism`, `svg`, `pdf`, `emf`, `png`, `tiff`, `jpg`, `jpeg`, `csv`, `tsv`, `json`, `pptx`, `docx`; `.pzfx` and `.prism` export data tables and info sheets only).",
    },
    CliFlagSpec {
        long: "--experimental",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Backwards-compatible no-op flag (data-only `.prism` export is enabled by default and no longer requires `--experimental`).",
    },
    CliFlagSpec {
        long: "--sheet",
        short: None,
        value_placeholder: Some("<id>"),
        default_value: "first matching sheet",
        description: "Target sheet ID or title to export.",
    },
    CliFlagSpec {
        long: "--xlsx-sheets",
        short: None,
        value_placeholder: Some("<names>"),
        default_value: "all visible sheets",
        description: "Comma-separated `.xlsx` worksheet names to import from an input workbook.",
    },
    CliFlagSpec {
        long: "--xlsx-range",
        short: None,
        value_placeholder: Some("<A1:Z99>"),
        default_value: "full sheet",
        description: "Optional A1 cell rectangle to slice from a single selected `.xlsx` worksheet.",
    },
    CliFlagSpec {
        long: "--xlsx-skip-rows",
        short: None,
        value_placeholder: Some("<n>"),
        default_value: "0",
        description: "Leading rows to skip before headers in an `.xlsx` worksheet.",
    },
    CliFlagSpec {
        long: "--xlsx-fill-merged",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Expand exact OOXML `<mergeCell>` top-left values across body rows before slicing.",
    },
    CliFlagSpec {
        long: "--xlsx-split-by-column",
        short: None,
        value_placeholder: Some("<col>"),
        default_value: "none",
        description: "Split `.xlsx` data rows into one sheet per distinct trimmed value in zero-based column `<col>`.",
    },
    CliFlagSpec {
        long: "--xlsx-row-match",
        short: None,
        value_placeholder: Some("<col=val>"),
        default_value: "none",
        description: "Retain only `.xlsx` rows whose trimmed zero-based column `<col>` equals `<val>` (dropping `<col>`).",
    },
    CliFlagSpec {
        long: "--xlsx-extract-preamble",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Save skipped `.xlsx` preamble `Key: Value` rows and notes into one shared linked InfoSheet.",
    },
    CliFlagSpec {
        long: "--xlsx-no-header",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Treat the first row of imported `.xlsx` sheets as data rather than column headers.",
    },
    CliFlagSpec {
        long: "--dpi",
        short: None,
        value_placeholder: Some("<u16>"),
        default_value: "300",
        description: "Rasterization resolution in dots per inch for `png`, `tiff`, `jpg`, `pptx`, and `docx` exports (18..=2400).",
    },
    CliFlagSpec {
        long: "--width-px",
        short: None,
        value_placeholder: Some("<px>"),
        default_value: "auto from canvas and DPI",
        description: "Explicit raster output width in pixels for `png`, `tiff`, and `jpg` exports.",
    },
    CliFlagSpec {
        long: "--height-px",
        short: None,
        value_placeholder: Some("<px>"),
        default_value: "auto from canvas and DPI",
        description: "Explicit raster output height in pixels for `png`, `tiff`, and `jpg` exports.",
    },
    CliFlagSpec {
        long: "--transparent-bg",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Use a transparent canvas background for `svg`, `png`, and `tiff` exports.",
    },
    CliFlagSpec {
        long: "--grayscale",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Convert raster output (`png`, `tiff`, `jpg`) to grayscale.",
    },
    CliFlagSpec {
        long: "--jpeg-quality",
        short: None,
        value_placeholder: Some("<1..=100>"),
        default_value: "92",
        description: "JPEG compression quality for `jpg` exports (`1..=100`).",
    },
    CliFlagSpec {
        long: "--tiff-compression",
        short: None,
        value_placeholder: Some("<none|deflate|lzw>"),
        default_value: "deflate",
        description: "TIFF compression codec for `tiff` exports (`none`, `deflate`, or `lzw`).",
    },
    CliFlagSpec {
        long: "--svg-precision",
        short: None,
        value_placeholder: Some("<1..=8>"),
        default_value: "3",
        description: "Coordinate decimal precision for `svg` exports (`1..=8`).",
    },
    CliFlagSpec {
        long: "--svg-outline-text",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Convert `svg` text spans into vector glyph outline paths.",
    },
    CliFlagSpec {
        long: "--pdf-color-space",
        short: None,
        value_placeholder: Some("<srgb|rgb|cmyk|grayscale|gray>"),
        default_value: "srgb",
        description: "Output color space for `pdf` exports (`srgb`, `rgb`, `cmyk`, `grayscale`, or `gray`).",
    },
    CliFlagSpec {
        long: "--pdf-version",
        short: None,
        value_placeholder: Some("<1.4|1.7>"),
        default_value: "1.7",
        description: "PDF specification level for `pdf` exports (`1.4` or `1.7`).",
    },
    CliFlagSpec {
        long: "--pdf-outline-text",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Convert `pdf` text spans into vector glyph outline paths.",
    },
    CliFlagSpec {
        long: "--ttf-font",
        short: None,
        value_placeholder: Some("<path>"),
        default_value: "none",
        description: "Optional TrueType `.ttf` font file embedded as `/FontFile2` in `pdf` exports.",
    },
    CliFlagSpec {
        long: "--tidy",
        short: None,
        value_placeholder: None,
        default_value: "true",
        description: "Export result sheets in tidy long format for `csv` and `tsv` exports.",
    },
    CliFlagSpec {
        long: "--no-tidy",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Export result sheets in wide multi-column format instead of tidy long format for `csv` and `tsv` exports.",
    },
    CliFlagSpec {
        long: "--excluded-mode",
        short: None,
        value_placeholder: Some("<marked|blank|plain_value>"),
        default_value: "marked",
        description: "How excluded cells are written in `csv` and `tsv` exports (`marked`, `blank`, or `plain_value`).",
    },
    CliFlagSpec {
        long: "--include-column-titles",
        short: None,
        value_placeholder: None,
        default_value: "true",
        description: "Include the column header titles row in `csv` and `tsv` exports.",
    },
    CliFlagSpec {
        long: "--no-column-titles",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Omit the column header titles row in `csv` and `tsv` exports.",
    },
    CliFlagSpec {
        long: "--strict",
        short: None,
        value_placeholder: None,
        default_value: "false",
        description: "Refuse the export, and write nothing, if content would be missing, stale or drawn with a substitute.",
    },
    FLAG_JSON,
];

/// Complete typed catalog of `curvebook-cli` subcommands and flags.
pub const CLI_COMMANDS: &[CliCommandSpec] = &[
    CliCommandSpec {
        id: "info",
        usage_line: "info <file> [--list-sheets] [--json]",
        summary: "inspect tables, info sheets, analyses, graphs, layouts, or .xlsx workbook tabs",
        positionals: &[CliPositionalSpec {
            syntax: "<file>",
            required: true,
            description: "Input `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.prism`, `.pzfx`, `.xlsx`, or project `.json` path.",
        }],
        flags: &[
            CliFlagSpec {
                long: "--list-sheets",
                short: None,
                value_placeholder: None,
                default_value: "false",
                description: "Enumerate worksheet tab names and indices in an `.xlsx` workbook.",
            },
            FLAG_JSON,
        ],
    },
    CliCommandSpec {
        id: "audit",
        usage_line: "audit <file> [--format text|json|markdown] [--workdir <dir>] [--json]",
        summary: "run read-only pre-flight statistical and data-hygiene audit checks on a project file",
        positionals: &[CliPositionalSpec {
            syntax: "<file>",
            required: true,
            description: "Input `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, or `.prism` project path.",
        }],
        flags: &[
            CliFlagSpec {
                long: "--format",
                short: None,
                value_placeholder: Some("<text|json|markdown>"),
                default_value: "text",
                description: "Output report format (`text`, `json`, or `markdown`).",
            },
            FLAG_WORKDIR,
            FLAG_JSON,
        ],
    },
    CliCommandSpec {
        id: "report",
        usage_line: "report <file> [--sheet <id>] [--format markdown|plain|latex] [--scope full|methods] [--figure <id>] [--include-audit] [--out <file>] [--workdir <dir>] [--json]",
        summary: "generate a methods or full analysis report (optionally with pre-flight audit notices) for a result sheet",
        positionals: &[CliPositionalSpec {
            syntax: "<file>",
            required: true,
            description: "Input `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, or `.prism` project path.",
        }],
        flags: &[
            CliFlagSpec {
                long: "--sheet",
                short: None,
                value_placeholder: Some("<id>"),
                default_value: "first result sheet",
                description: "Target result sheet ID or title to summarize.",
            },
            CliFlagSpec {
                long: "--format",
                short: None,
                value_placeholder: Some("<markdown|plain|latex>"),
                default_value: "markdown",
                description: "Output report format (`markdown`, `plain`, or `latex`).",
            },
            CliFlagSpec {
                long: "--scope",
                short: None,
                value_placeholder: Some("<full|methods>"),
                default_value: "full",
                description: "Report scope (`full` analysis bundle or `methods` manuscript prose).",
            },
            CliFlagSpec {
                long: "--figure",
                short: None,
                value_placeholder: Some("<id>"),
                default_value: "none",
                description: "Optional graph sheet ID to attach figure-specific display accounting.",
            },
            CliFlagSpec {
                long: "--include-audit",
                short: None,
                value_placeholder: None,
                default_value: "false",
                description: "Append sheet-scoped pre-flight audit notices (single-call summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and audit notices).",
            },
            CliFlagSpec {
                long: "--no-include-audit",
                short: None,
                value_placeholder: None,
                default_value: "false",
                description: "Explicitly omit pre-flight audit notices.",
            },
            CliFlagSpec {
                long: "--out",
                short: Some("-o"),
                value_placeholder: Some("<file>"),
                default_value: "stdout",
                description: "Write the report atomically to `<file>` instead of printing to stdout.",
            },
            FLAG_WORKDIR,
            FLAG_JSON,
        ],
    },
    CliCommandSpec {
        id: "commands",
        usage_line: "commands [--group <group>] [--json]",
        summary: "list registered engine commands with schemas, effects and shortcuts",
        positionals: &[],
        flags: &[
            CliFlagSpec {
                long: "--group",
                short: None,
                value_placeholder: Some("<group>"),
                default_value: "all groups",
                description: "Filter by `CommandGroup` (`project`, `edit`, `sheet`, `table`, `info`, `analysis`, `graph`, `layout`, `export`).",
            },
            FLAG_JSON,
        ],
    },
    CliCommandSpec {
        id: "direct-command",
        usage_line: "<command-id> [--in <file>] [--out <file>] [--workdir <dir>] [--params-json <json>] [--json] [--<param> <val> ...]",
        summary: "execute a registered engine command directly with schema-typed flags",
        positionals: &[CliPositionalSpec {
            syntax: "<command-id>",
            required: true,
            description: "Registered engine command identifier (for example `sheet.createData`, `stats.run`, `fit.run`).",
        }],
        flags: &[
            CliFlagSpec {
                long: "--in",
                short: None,
                value_placeholder: Some("<file>"),
                default_value: "fresh empty session",
                description: "Load an existing project or interchange file before executing the command.",
            },
            CliFlagSpec {
                long: "--out",
                short: None,
                value_placeholder: Some("<file>"),
                default_value: "none (in-memory only)",
                description: "Write the resulting project or sheet export to `<file>` after execution.",
            },
            FLAG_WORKDIR,
            CliFlagSpec {
                long: "--params-json",
                short: None,
                value_placeholder: Some("<json>"),
                default_value: "none",
                description: "Pass raw JSON object parameters directly (same schema as MCP/batch; conflicts with duplicate `--<param>` flags).",
            },
            FLAG_JSON,
            CliFlagSpec {
                long: "--<param>",
                short: None,
                value_placeholder: Some("<val>"),
                default_value: "per-command schema default",
                description: "Schema-typed command parameter flag (`--no-<param>` negates boolean parameters; open-map commands also accept flattened options).",
            },
        ],
    },
    CliCommandSpec {
        id: "run",
        usage_line: "run <script> [--workdir <dir>] [--json]",
        summary: "execute a JSON-lines command stream headlessly",
        positionals: &[CliPositionalSpec {
            syntax: "<script>",
            required: true,
            description: "Path to an NDJSON or JSON-array command script file, or `-` to read from `stdin`.",
        }],
        flags: &[FLAG_WORKDIR, FLAG_JSON],
    },
    CliCommandSpec {
        id: "batch",
        usage_line: "batch <manifest> [--workdir <dir>] [--json]",
        summary: "execute a `curvebook.batch.v1` JSON manifest headlessly",
        positionals: &[CliPositionalSpec {
            syntax: "<manifest>",
            required: true,
            description: "Path to a `curvebook.batch.v1` JSON manifest file, or `-` to read from `stdin`.",
        }],
        flags: &[FLAG_WORKDIR, FLAG_JSON],
    },
    CliCommandSpec {
        id: "convert",
        usage_line: "convert <in> <out> [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--strict] [--json]",
        summary: "convert archives/unpacked `.curvebook.d` dirs or export tables and figures (curvebook, curvebook.d, svg, pdf, emf, png, tiff, csv, tsv, json, pptx, docx)",
        positionals: &[
            CliPositionalSpec { syntax: "<in>", required: true, description: "Input project archive, `.curvebook.d/`, template, or data file." },
            CliPositionalSpec { syntax: "<out>", required: false, description: "Output path (may instead be passed via `--out` / `-o`)." },
        ],
        flags: EXPORT_CONVERT_FLAGS,
    },
    CliCommandSpec {
        id: "export",
        usage_line: "export <in> (<out> | --out <out>) [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--strict] [--json]",
        summary: "export a table, graph, layout, or project to svg, pdf, emf, png, tiff, csv, tsv, json, pptx, docx, or .curvebook/.curvebook.d",
        positionals: &[
            CliPositionalSpec { syntax: "<in>", required: true, description: "Input project archive, `.curvebook.d/`, template, or data file." },
            CliPositionalSpec { syntax: "<out>", required: false, description: "Output path (or supply `--out <out>` / `-o <out>`)." },
        ],
        flags: EXPORT_CONVERT_FLAGS,
    },
    CliCommandSpec {
        id: "thumbnail",
        usage_line: "thumbnail [--size <16..=1024>] <input> <output>",
        summary: "extract or render a bounded PNG thumbnail for a CurveBook or external project file",
        positionals: &[
            CliPositionalSpec { syntax: "<input>", required: true, description: "Input `.curvebook`, `.cbtemplate`, `.prism`, or `.pzfx` file." },
            CliPositionalSpec { syntax: "<output>", required: true, description: "Destination PNG thumbnail file path (written atomically)." },
        ],
        flags: &[CliFlagSpec {
            long: "--size",
            short: None,
            value_placeholder: Some("<px>"),
            default_value: "256",
            description: "Maximum thumbnail edge length in pixels (clamped to `16..=1024`).",
        }],
    },
    CliCommandSpec {
        id: "bench",
        usage_line: "bench <file> [--json]",
        summary: "measure parse, recalculation, compilation and export timings",
        positionals: &[CliPositionalSpec { syntax: "<file>", required: true, description: "Project file to benchmark." }],
        flags: &[FLAG_JSON],
    },
    CliCommandSpec {
        id: "perf",
        usage_line: "perf [--json] [--require-release]",
        summary: "run synthetic G12 performance checks",
        positionals: &[],
        flags: &[
            FLAG_JSON,
            CliFlagSpec {
                long: "--require-release",
                short: None,
                value_placeholder: None,
                default_value: "false",
                description: "Fail immediately unless `curvebook-cli` was compiled in `--release` mode.",
            },
        ],
    },
    CliCommandSpec {
        id: "mcp",
        usage_line: "mcp [--control-port <port>] [--workdir <dir>] [--control-token-file <path>]",
        summary: "run the Model Context Protocol (MCP) server over stdio (`--workdir` and `--control-port` are mutually exclusive)",
        positionals: &[],
        flags: &[
            CliFlagSpec {
                long: "--control-port",
                short: None,
                value_placeholder: Some("<port>"),
                default_value: "CURVEBOOK_CONTROL_PORT env or headless",
                description: "Attach over loopback `127.0.0.1:<port>` to a running `curvebook --control <port>` window (`1..=65535`; mutually exclusive with `--workdir`).",
            },
            CliFlagSpec {
                long: "--workdir",
                short: None,
                value_placeholder: Some("<dir>"),
                default_value: "unconfined",
                description: "Confine all MCP file/command paths strictly within directory `<dir>` (mutually exclusive with `--control-port` and `--automation-*-root`).",
            },
            CliFlagSpec {
                long: "--automation-read-root",
                short: None,
                value_placeholder: Some("<dir>"),
                default_value: "none",
                description: "Allow headless MCP file reads inside `<dir>` (repeatable; mutually exclusive with `--workdir` and `--control-port`).",
            },
            CliFlagSpec {
                long: "--automation-write-root",
                short: None,
                value_placeholder: Some("<dir>"),
                default_value: "none",
                description: "Allow headless MCP file writes and exports inside `<dir>` (repeatable; mutually exclusive with `--workdir` and `--control-port`).",
            },
            CliFlagSpec {
                long: "--control-token-file",
                short: None,
                value_placeholder: Some("<path>"),
                default_value: "CURVEBOOK_CONTROL_TOKEN env or control-<port>.token",
                description: "Read the bearer token for a `--control` desktop listener from a private file (`0600` on Unix; overrides `CURVEBOOK_CONTROL_TOKEN`).",
            },
        ],
    },
];

/// Look up a CLI subcommand descriptor by `id`.
#[must_use]
pub fn find_cli_command(id: &str) -> Option<&'static CliCommandSpec> {
    CLI_COMMANDS.iter().find(|cmd| cmd.id == id)
}

/// Format top-level `curvebook-cli --help` text directly from the typed descriptor table.
#[must_use]
pub fn format_usage() -> String {
    use std::fmt::Write as _;

    let mut out = String::from("usage: curvebook-cli <command> [args]\n\ncommands:\n");
    for cmd in CLI_COMMANDS {
        let _ = writeln!(out, "  {}", cmd.usage_line);
        let _ = writeln!(out, "                    {}", cmd.summary);
    }
    out.push_str("\noptions:\n");
    for opt in CLI_GLOBAL_FLAGS {
        let label = match opt.short {
            Some(short) => format!("{short}, {}", opt.long),
            None => opt.long.to_owned(),
        };
        let _ = writeln!(out, "  {label:<18}{}", opt.description);
    }
    out.push_str("\nexit codes:\n");
    for ec in CLI_EXIT_CODES {
        let tag = format!("{} ({})", ec.code, ec.name);
        let _ = writeln!(out, "  {tag:<28}{}", ec.meaning);
    }
    let _ = writeln!(out, "\ndocs: {CLI_DOCS_URL}");
    out
}

/// Format detailed help text for a specific subcommand descriptor.
#[must_use]
pub fn format_subcommand_help(id: &str) -> Option<String> {
    use std::fmt::Write as _;

    let cmd = find_cli_command(id)?;
    let mut out = format!("usage: curvebook-cli {}\n\n{}\n", cmd.usage_line, cmd.summary);
    if !cmd.positionals.is_empty() {
        out.push_str("\narguments:\n");
        for pos in cmd.positionals {
            let req = if pos.required { "required" } else { "optional" };
            let _ = writeln!(out, "  {:<18} ({req}) {}", pos.syntax, pos.description);
        }
    }
    if !cmd.flags.is_empty() {
        out.push_str("\nflags:\n");
        for flag in cmd.flags {
            let mut label = match flag.short {
                Some(short) => format!("{short}, {}", flag.long),
                None => flag.long.to_owned(),
            };
            if let Some(ph) = flag.value_placeholder {
                label.push(' ');
                label.push_str(ph);
            }
            let _ = writeln!(out, "  {label:<26} {} [default: {}]", flag.description, flag.default_value);
        }
    }
    let _ = writeln!(out, "\ndocs: {CLI_REGISTRY_DOCS_URL}#cli-{}", cmd.id);
    Some(out)
}
