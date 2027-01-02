//! Headless command-line runner and stdio MCP server entry point for CurveBook.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

mod cli_catalog;
mod cmd_audit;
mod cmd_bench_perf;
mod cmd_commands;
mod cmd_convert;
mod cmd_info;
mod cmd_report;
mod cmd_run_batch;
mod cmd_thumbnail;
mod error;
mod sandbox;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use error::{CliError, EXIT_OK};

fn collect_utf8_args(args_os: &[std::ffi::OsString]) -> Result<Vec<String>, CliError> {
    let mut args = Vec::with_capacity(args_os.len());
    for (idx, raw) in args_os.iter().enumerate() {
        match raw.clone().into_string() {
            Ok(s) => args.push(s),
            Err(bad) => {
                return Err(CliError::Usage(format!(
                    "argument {} contains invalid UTF-8 (`{}`); CurveBook CLI requires valid UTF-8 arguments",
                    idx + 1,
                    bad.to_string_lossy()
                )));
            }
        }
    }
    Ok(args)
}

fn wants_json_output_os(args: &[std::ffi::OsString]) -> bool {
    let mut iter = args.iter().take_while(|arg| arg.as_os_str() != "--");
    while let Some(arg) = iter.next() {
        if arg.as_os_str() == "--json" || arg.as_os_str() == "--format=json" {
            return true;
        }
        if arg.as_os_str() == "--format"
            && let Some(val) = iter.next()
            && val.to_str().is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return true;
        }
    }
    false
}

fn main() -> ExitCode {
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let json_output = wants_json_output_os(&raw_args);
    let args = match collect_utf8_args(&raw_args) {
        Ok(args) => args,
        Err(err) => {
            if json_output {
                println!("{}", err.to_json_string());
            } else {
                eprintln!("curvebook-cli: {err}");
                if let Some(remediation) = err.remediation() {
                    eprintln!("hint: {remediation}");
                }
            }
            return ExitCode::from(err.exit_code());
        }
    };
    match dispatch(&args) {
        Ok(()) => ExitCode::from(EXIT_OK),
        Err(err) => {
            if wants_json_output(&args) {
                if !err.json_already_emitted() {
                    println!("{}", err.to_json_string());
                }
            } else {
                eprintln!("curvebook-cli: {err}");
                if let Some(remediation) = err.remediation() {
                    eprintln!("hint: {remediation}");
                }
            }
            ExitCode::from(err.exit_code())
        }
    }
}

fn wants_json_output(args: &[String]) -> bool {
    let mut iter = args.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = iter.next() {
        if arg == "--json" || arg.eq_ignore_ascii_case("--format=json") {
            return true;
        }
        if arg == "--format"
            && let Some(val) = iter.next()
            && val.eq_ignore_ascii_case("json")
        {
            return true;
        }
    }
    false
}

fn wants_subcommand_help(args: &[String]) -> bool {
    args.len() == 1 && matches!(args.first().map(String::as_str), Some("-h" | "--help"))
}

fn dispatch(args: &[String]) -> Result<(), CliError> {
    cmd_convert::run_guarded_cli("cli.dispatch", || {
        let tail = args.get(1..).unwrap_or(&[]);
        match args.first().map(String::as_str) {
            None | Some("-h" | "--help") => {
                print!("{}", cli_catalog::format_usage());
                Ok(())
            }
            Some("help") => {
                if let Some(sub) = args.get(1)
                    && let Some(help) = cli_catalog::format_subcommand_help(sub)
                {
                    print!("{help}");
                    return Ok(());
                }
                print!("{}", cli_catalog::format_usage());
                Ok(())
            }
            Some("-V" | "--version" | "version") => {
                println!("curvebook-cli {}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            Some(sub @ ("info" | "audit" | "report" | "run" | "batch" | "convert" | "export" | "thumbnail" | "bench" | "perf" | "mcp"))
                if wants_subcommand_help(tail) =>
            {
                if let Some(help) = cli_catalog::format_subcommand_help(sub) {
                    print!("{help}");
                } else {
                    print!("{}", cli_catalog::format_usage());
                }
                Ok(())
            }
            Some("info") => cmd_info::run_info(tail),
            Some("audit") => cmd_audit::run_audit(tail),
            Some("report") => cmd_report::run_report(tail),
            Some("commands") => cmd_commands::run_commands(tail),
            Some("run") => cmd_run_batch::run_script(tail),
            Some("batch") => cmd_run_batch::run_batch(tail),
            Some("convert") => cmd_convert::run_convert(tail),
            Some("export") => cmd_convert::run_export(tail),
            Some("thumbnail") => cmd_thumbnail::run_thumbnail(tail),
            Some("bench") => cmd_bench_perf::run_bench(tail),
            Some("perf") => cmd_bench_perf::run_perf(tail),
            Some("mcp") => run_mcp(tail),
            Some(other) => {
                if let Some(spec) = curvebook_engine::cmd::registry().get(other) {
                    return cmd_commands::run_direct_command(spec, tail);
                }
                let usage = cli_catalog::format_usage();
                let builtins = cli_catalog::CLI_COMMANDS.iter().map(|spec| spec.id).filter(|&id| id != "direct-command").chain(["help", "version"]);
                let candidates = builtins.chain(curvebook_engine::cmd::registry().specs().map(|s| s.id));
                let msg = curvebook_engine::cmd::suggest::format_unknown("command", other, candidates);
                Err(CliError::Usage(format!("{msg}\n\n{usage}")))
            }
        }
    })
}

pub(crate) struct FlagCursor<'a> {
    args: &'a [String],
    idx: usize,
}

impl<'a> FlagCursor<'a> {
    pub(crate) const fn new(args: &'a [String]) -> Self {
        Self { args, idx: 0 }
    }

    pub(crate) fn peek(&self) -> Option<&'a str> {
        self.args.get(self.idx).map(String::as_str)
    }

    pub(crate) fn next_arg(&mut self) -> Option<&'a str> {
        let arg = self.peek()?;
        self.idx += 1;
        Some(arg)
    }

    pub(crate) fn take_bool(&mut self, flag: &str) -> bool {
        if self.peek() == Some(flag) {
            self.idx += 1;
            true
        } else {
            false
        }
    }

    pub(crate) fn take_value(&mut self, flag: &str, missing_msg: &str) -> Result<Option<&'a str>, CliError> {
        let Some(arg) = self.peek() else {
            return Ok(None);
        };
        if arg == flag {
            self.idx += 1;
            let val = self.args.get(self.idx).map(String::as_str).ok_or_else(|| CliError::Usage(String::from(missing_msg)))?;
            self.idx += 1;
            return Ok(Some(val));
        }
        if let Some(rest) = arg.strip_prefix(flag).and_then(|s| s.strip_prefix('=')) {
            self.idx += 1;
            return Ok(Some(rest));
        }
        Ok(None)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct McpCliConfig {
    control_port: Option<u16>,
    control_token: Option<String>,
    workdir: Option<PathBuf>,
    read_roots: Vec<PathBuf>,
    write_roots: Vec<PathBuf>,
}

fn run_mcp(args: &[String]) -> Result<(), CliError> {
    let cfg = parse_mcp_args_with_env(args, &|key| std::env::var_os(key))?;
    let mut state = match cfg.control_port {
        Some(port) => {
            curvebook_mcp::McpServerState::with_control_port(port).map_err(|err| CliError::Runtime(format!("MCP stdio server failed: {err}")))?
        }
        None => curvebook_mcp::McpServerState::new(),
    };
    if let Some(ref token) = cfg.control_token {
        state.set_control_token(Some(token)).map_err(|err| CliError::Usage(format!("invalid --control-token-file: {err}")))?;
    }
    if let Some(ref workdir) = cfg.workdir {
        state.set_workdir(Some(workdir)).map_err(|err| match err {
            curvebook_platform::PlatformError::InvalidPath { reason } => CliError::Usage(format!("--{reason}")),
            curvebook_platform::PlatformError::Io { context, message } => CliError::Usage(format!("{context}: {message}")),
            other => CliError::Runtime(format!("MCP workdir setup failed: {other}")),
        })?;
    } else if !cfg.read_roots.is_empty() || !cfg.write_roots.is_empty() {
        state.set_split_roots(&cfg.read_roots, &cfg.write_roots).map_err(|err| match err {
            curvebook_platform::PlatformError::InvalidPath { reason } => CliError::Usage(format!("--{reason}")),
            curvebook_platform::PlatformError::Io { context, message } => CliError::Usage(format!("{context}: {message}")),
            other => CliError::Runtime(format!("MCP automation root setup failed: {other}")),
        })?;
    }
    curvebook_mcp::run_stdio_with_state(&mut state).map_err(|err| CliError::Runtime(format!("MCP stdio server failed: {err}")))
}

#[cfg(test)]
fn parse_mcp_args(args: &[String]) -> Result<McpCliConfig, CliError> {
    parse_mcp_args_with_env(args, &|_| None)
}

fn read_control_token_file(path: &Path) -> Result<String, CliError> {
    curvebook_platform::private_fs::read_control_token_file(path).map(|auth| auth.as_str().to_owned()).map_err(|err| CliError::Usage(err.to_string()))
}

fn parse_mcp_args_with_env(args: &[String], env_lookup: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Result<McpCliConfig, CliError> {
    const MCP_USAGE: &str = "usage: curvebook-cli mcp [--control-port <1..=65535>] [--workdir <dir>] [--automation-read-root <dir>]... [--automation-write-root <dir>]... [--control-token-file <path>]";
    const FORBIDDEN_CLI_TOKEN_MSG: &str = "--control-token is not supported because CLI arguments expose bearer secrets in process listings; use --control-token-file <path>, CURVEBOOK_CONTROL_TOKEN, or control-<port>.token";
    let mut cfg = McpCliConfig::default();
    let mut cursor = FlagCursor::new(args);
    while let Some(arg) = cursor.peek() {
        if let Some(raw) = cursor.take_value("--control-port", MCP_USAGE)? {
            cfg.control_port = Some(parse_control_port_value(raw)?);
        } else if arg == "--control-token" || arg.starts_with("--control-token=") {
            return Err(CliError::Usage(String::from(FORBIDDEN_CLI_TOKEN_MSG)));
        } else if let Some(raw) = cursor.take_value("--control-token-file", "--control-token-file requires a file path")? {
            if raw.trim().is_empty() {
                return Err(CliError::Usage(String::from("--control-token-file requires a non-empty file path")));
            }
            cfg.control_token = Some(read_control_token_file(Path::new(raw))?);
        } else if let Some(raw) = cursor.take_value("--workdir", "--workdir requires a directory path")? {
            if raw.trim().is_empty() {
                return Err(CliError::Usage(String::from("--workdir requires a directory path")));
            }
            cfg.workdir = Some(PathBuf::from(raw));
        } else if let Some(raw) = cursor.take_value("--automation-read-root", "--automation-read-root requires a directory path")? {
            if raw.trim().is_empty() {
                return Err(CliError::Usage(String::from("--automation-read-root requires a directory path")));
            }
            cfg.read_roots.push(PathBuf::from(raw));
        } else if let Some(raw) = cursor.take_value("--automation-write-root", "--automation-write-root requires a directory path")? {
            if raw.trim().is_empty() {
                return Err(CliError::Usage(String::from("--automation-write-root requires a directory path")));
            }
            cfg.write_roots.push(PathBuf::from(raw));
        } else {
            return Err(CliError::Usage(String::from(MCP_USAGE)));
        }
    }
    if cfg.control_port.is_none()
        && let Some(raw_os) = env_lookup("CURVEBOOK_CONTROL_PORT")
    {
        let raw = raw_os
            .to_str()
            .ok_or_else(|| CliError::Usage(String::from("invalid CURVEBOOK_CONTROL_PORT: expected valid UTF-8 integer in 1..=65535")))?;
        if !raw.trim().is_empty() {
            cfg.control_port = Some(parse_control_port_value(raw).map_err(|err| CliError::Usage(format!("invalid CURVEBOOK_CONTROL_PORT: {err}")))?);
        }
    }
    let has_split_roots = !cfg.read_roots.is_empty() || !cfg.write_roots.is_empty();
    if cfg.workdir.is_some() && has_split_roots {
        return Err(CliError::Usage(String::from(
            "cannot combine --workdir with --automation-read-root or --automation-write-root: use either --workdir or split automation roots",
        )));
    }
    if cfg.control_port.is_some() && (cfg.workdir.is_some() || has_split_roots) {
        return Err(CliError::Usage(String::from(
            "cannot combine --control-port (or CURVEBOOK_CONTROL_PORT) with --workdir or --automation-*-root: confinement roots cannot confine file operations on a live-attached desktop host",
        )));
    }
    Ok(cfg)
}

fn parse_control_port_value(raw: &str) -> Result<u16, CliError> {
    let trimmed = raw.trim();
    let port: u16 = trimmed.parse().map_err(|_| CliError::Usage(format!("invalid --control-port `{raw}` (expected integer in 1..=65535)")))?;
    if port == 0 {
        return Err(CliError::Usage(String::from("--control-port must be >= 1 (1..=65535)")));
    }
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::{dispatch, parse_mcp_args, wants_json_output};
    use crate::error::{CliError, EXIT_INTERRUPTED, EXIT_RUNTIME, EXIT_USAGE_OR_POLICY};
    use crate::sandbox::WorkdirGuard;

    #[test]
    fn cli_version_and_help_succeed() {
        assert!(dispatch(&[String::from("--version")]).is_ok());
        assert!(dispatch(&[String::from("--help")]).is_ok());
        assert!(dispatch(&[]).is_ok());
    }

    #[test]
    fn cli_rejects_unknown_subcommand_with_exit_2() {
        let err = dispatch(&[String::from("nonexistent")]).err();
        assert!(matches!(err, Some(CliError::Usage(_))));
        assert_eq!(err.map(|e| e.exit_code()), Some(EXIT_USAGE_OR_POLICY));
    }

    #[test]
    fn cli_runtime_error_uses_exit_1() {
        let err = dispatch(&[String::from("info"), String::from("/definitely-missing-curvebook-archive-9f8e.curvebook")]).err();
        // A missing input is a typed, retryable I/O error (`CB-1130`), still exiting with the runtime code.
        assert!(matches!(&err, Some(CliError::Engine(e)) if e.code == curvebook_doc::ErrorCode::IoError && e.retryable), "{err:?}");
        assert_eq!(err.map(|e| e.exit_code()), Some(EXIT_RUNTIME));
    }

    #[test]
    fn cli_commands_and_direct_dispatch_and_interrupted_exit_code() {
        assert!(dispatch(&[String::from("commands"), String::from("--group"), String::from("project"), String::from("--json")]).is_ok());
        assert!(dispatch(&[String::from("project.inspect"), String::from("--json")]).is_ok());
        assert!(wants_json_output(&[String::from("info"), String::from("x"), String::from("--json")]));
        assert!(!wants_json_output(&[String::from("info"), String::from("--"), String::from("--json")]));
        assert_eq!(CliError::Interrupted(String::from("SIGINT")).exit_code(), EXIT_INTERRUPTED);
    }

    #[test]
    fn mcp_control_port_validation_rejects_zero_overflow_and_unknown_flags() {
        assert_eq!(parse_mcp_args(&[]).unwrap(), super::McpCliConfig::default());
        assert_eq!(
            parse_mcp_args(&[String::from("--control-port"), String::from("49152")]).unwrap(),
            super::McpCliConfig { control_port: Some(49152), ..super::McpCliConfig::default() }
        );
        assert_eq!(
            parse_mcp_args(&[String::from("--control-port=1")]).unwrap(),
            super::McpCliConfig { control_port: Some(1), ..super::McpCliConfig::default() }
        );
        assert_eq!(
            parse_mcp_args(&[String::from("--control-port=65535")]).unwrap(),
            super::McpCliConfig { control_port: Some(65535), ..super::McpCliConfig::default() }
        );
        assert_eq!(
            parse_mcp_args(&[String::from("--workdir"), String::from("/tmp/ws")]).unwrap(),
            super::McpCliConfig { workdir: Some(std::path::PathBuf::from("/tmp/ws")), ..super::McpCliConfig::default() }
        );
        let combined_flags_err = parse_mcp_args(&[String::from("--workdir=/tmp/ws"), String::from("--control-port=49154")]).unwrap_err();
        assert!(matches!(combined_flags_err, CliError::Usage(ref msg) if msg.contains("--workdir") && msg.contains("--control-port")));
        let combined_env_err = super::parse_mcp_args_with_env(&[String::from("--workdir=/tmp/ws")], &|key| {
            if key == "CURVEBOOK_CONTROL_PORT" { Some(std::ffi::OsString::from("49154")) } else { None }
        })
        .unwrap_err();
        assert!(matches!(combined_env_err, CliError::Usage(ref msg) if msg.contains("--workdir") && msg.contains("--control-port")));
        let usage = super::cli_catalog::format_usage();
        assert!(!usage.contains("--gui-only"));
        assert!(!usage.contains("--control-token <token>"));
        assert!(usage.contains("mcp [--control-port <port>] [--workdir <dir>]"));
        assert!(usage.contains("--control-token-file <path>"));
        assert!(usage.contains(super::cli_catalog::CLI_DOCS_URL));
        for cmd in super::cli_catalog::CLI_COMMANDS {
            let sub_help = super::cli_catalog::format_subcommand_help(cmd.id).unwrap();
            assert!(sub_help.contains(&format!("#cli-{}", cmd.id)));
            assert!(dispatch(&[String::from(cmd.id), String::from("--help")]).is_ok() || cmd.id == "direct-command");
        }
        assert!(dispatch(&[String::from("help"), String::from("mcp")]).is_ok());

        for bad in [
            vec!["--control-port", "0"],
            vec!["--control-port=0"],
            vec!["--control-port", "65536"],
            vec!["--control-port", "-1"],
            vec!["--control-port", "abc"],
            vec!["--control-port"],
            vec!["--workdir"],
            vec!["--workdir="],
            vec!["--workdir", "   "],
            vec!["--automation-read-root"],
            vec!["--automation-read-root="],
            vec!["--automation-read-root", "   "],
            vec!["--automation-write-root"],
            vec!["--automation-write-root="],
            vec!["--automation-write-root", "   "],
            vec!["--control-token"],
            vec!["--control-token="],
            vec!["--control-token", "secret-tok"],
            vec!["--control-token=secret-tok"],
            vec!["--control-token", "   "],
            vec!["--control-token", "has space"],
            vec!["--control-token-file"],
            vec!["--control-token-file="],
            vec!["--control-token-file", "   "],
            vec!["--gui-only"],
            vec!["--gui-only=true"],
            vec!["--unknown"],
            vec!["extra-arg"],
        ] {
            let owned: Vec<String> = bad.into_iter().map(String::from).collect();
            let err = parse_mcp_args(&owned).unwrap_err();
            assert!(matches!(err, CliError::Usage(_)), "expected Usage for {owned:?}, got {err:?}");
            assert_eq!(err.exit_code(), EXIT_USAGE_OR_POLICY);
        }
    }

    #[test]
    fn mcp_control_token_file_loads_private_file_and_rejects_unsafe_paths() {
        let tok_dir = std::env::temp_dir().join(format!("cb_cli_mcp_tok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tok_dir);
        std::fs::create_dir_all(&tok_dir).unwrap();
        let tok_file = tok_dir.join("secret.token");
        std::fs::write(&tok_file, "secret-token-0001\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tok_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(&tok_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(
            parse_mcp_args(&[String::from("--control-token-file"), tok_file.display().to_string()]).unwrap(),
            super::McpCliConfig { control_token: Some(String::from("secret-token-0001")), ..super::McpCliConfig::default() }
        );
        assert_eq!(
            parse_mcp_args(&[String::from("--control-port=49155"), format!("--control-token-file={}", tok_file.display())]).unwrap(),
            super::McpCliConfig {
                control_port: Some(49155),
                control_token: Some(String::from("secret-token-0001")),
                ..super::McpCliConfig::default()
            }
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sym = tok_dir.join("sym.token");
            std::os::unix::fs::symlink(&tok_file, &sym).unwrap();
            assert!(matches!(
                parse_mcp_args(&[String::from("--control-token-file"), sym.display().to_string()]),
                Err(CliError::Usage(ref msg)) if msg.contains("symlink")
            ));
            for bad_mode in [0o644u32, 0o660u32] {
                let perm_file = tok_dir.join(format!("perm_{bad_mode:o}.token"));
                std::fs::write(&perm_file, "secret-token-0001\n").unwrap();
                std::fs::set_permissions(&perm_file, std::fs::Permissions::from_mode(bad_mode)).unwrap();
                assert!(matches!(
                    parse_mcp_args(&[String::from("--control-token-file"), perm_file.display().to_string()]),
                    Err(CliError::Usage(ref msg)) if msg.contains("0600")
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&tok_dir);
    }

    #[test]
    fn mcp_split_automation_roots_validation() {
        assert_eq!(
            parse_mcp_args(&[
                String::from("--automation-read-root"),
                String::from("/data/a"),
                String::from("--automation-read-root=/data/b"),
                String::from("--automation-write-root=/out"),
            ])
            .unwrap(),
            super::McpCliConfig {
                read_roots: vec![std::path::PathBuf::from("/data/a"), std::path::PathBuf::from("/data/b")],
                write_roots: vec![std::path::PathBuf::from("/out")],
                ..super::McpCliConfig::default()
            }
        );
        let workdir_split_err = parse_mcp_args(&[String::from("--workdir=/tmp/ws"), String::from("--automation-read-root=/data")]).unwrap_err();
        assert!(matches!(workdir_split_err, CliError::Usage(ref msg) if msg.contains("--workdir") && msg.contains("--automation-read-root")));
        let port_split_err = parse_mcp_args(&[String::from("--control-port=49154"), String::from("--automation-write-root=/out")]).unwrap_err();
        assert!(matches!(port_split_err, CliError::Usage(ref msg) if msg.contains("--control-port")));
    }

    #[test]
    fn r1_s12_09_mcp_args_fall_back_to_env_control_port_with_cli_precedence() {
        use std::ffi::OsString;

        let from_env = super::parse_mcp_args_with_env(&[], &|k| {
            if k == "CURVEBOOK_CONTROL_PORT" { Some(OsString::from("49201")) } else { None }
        })
        .unwrap();
        assert_eq!(from_env.control_port, Some(49201));

        let cli_wins = super::parse_mcp_args_with_env(&[String::from("--control-port=49202")], &|k| {
            if k == "CURVEBOOK_CONTROL_PORT" { Some(OsString::from("49201")) } else { None }
        })
        .unwrap();
        assert_eq!(cli_wins.control_port, Some(49202));

        let empty_env = super::parse_mcp_args_with_env(&[], &|k| {
            if k == "CURVEBOOK_CONTROL_PORT" { Some(OsString::from("   ")) } else { None }
        })
        .unwrap();
        assert_eq!(empty_env.control_port, None);

        for bad in ["0", "abc", "70000"] {
            let err = super::parse_mcp_args_with_env(&[], &|k| {
                if k == "CURVEBOOK_CONTROL_PORT" { Some(OsString::from(bad)) } else { None }
            })
            .unwrap_err();
            assert!(matches!(err, CliError::Usage(_)), "expected Usage for `{bad}`, got {err:?}");
        }
    }

    #[test]
    fn workdir_guard_blocks_parent_traversal_and_outside_paths() {
        let base = std::env::temp_dir().join(format!("cb_guard_unit_{}", std::process::id()));
        assert!(std::fs::create_dir_all(base.join("sub")).is_ok());
        let Ok(guard) = WorkdirGuard::new(&base) else {
            let _ = std::fs::remove_dir_all(&base);
            return;
        };

        assert!(guard.resolve("sub/output.svg").is_ok());
        assert!(matches!(guard.resolve("../outside.svg"), Err(CliError::PathEscape(_))));
        assert!(matches!(guard.resolve("sub/../../outside.svg"), Err(CliError::PathEscape(_))));
        assert!(matches!(guard.resolve("/etc/passwd"), Err(CliError::PathEscape(_))));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cli_utf8_args_and_reported_runtime_json_guard() {
        use std::ffi::OsString;
        // CB-736: ReportedRuntime signals that `--json` payload was already emitted.
        let reported = CliError::ReportedRuntime(String::from("budget exceeded"));
        assert!(reported.json_already_emitted());
        assert_eq!(reported.exit_code(), crate::error::EXIT_RUNTIME);
        assert!(!CliError::Runtime(String::from("other")).json_already_emitted());

        // CB-735: Valid OsString args pass; non-UTF-8 args return Usage error without panicking.
        let ok = super::collect_utf8_args(&[OsString::from("perf"), OsString::from("--json")]).expect("valid utf8");
        assert_eq!(ok, vec!["perf", "--json"]);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = OsString::from_vec(vec![0xff, 0xfe]);
            let err = super::collect_utf8_args(&[OsString::from("--json"), bad]).unwrap_err();
            assert!(matches!(err, CliError::Usage(_)));
        }
    }

    #[test]
    fn unknown_subcommand_suggests_thumbnail_and_catalog_builtins() {
        let err = super::dispatch(&[String::from("thumbnal")]).unwrap_err();
        let CliError::Usage(msg) = err else {
            panic!("expected Usage error, got {err:?}");
        };
        assert!(msg.contains("did you mean `thumbnail`?"), "unexpected message: {msg}");
    }
}
