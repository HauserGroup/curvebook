//! `curvebook-cli run <script>` and `curvebook-cli batch <manifest>` execution runners.

mod exec;
mod manifest;
#[cfg(test)]
mod tests;

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use curvebook_doc::ErrorCode;
use curvebook_engine::services::with_file_hook_path;
use curvebook_engine::services::{BoundedVecWriter, serialized_json_len_bounded};
use curvebook_engine::{EngineError, Session};
use curvebook_format::BATCH_SCHEMA_V1;
use curvebook_pdf::PdfVersion;
use curvebook_platform::PlatformError;
use serde_json::{Value, json};

use crate::cmd_convert::{AdvancedExportOptions, ExportFormat};
use crate::error::CliError;
use crate::sandbox::{PathResolver, WorkdirGuard};

use exec::{ensure_no_failed_result_sheets, execute_batch_exports, execute_commands_with_budget, load_manifest_inputs, open_manifest_base_session};
#[cfg(test)]
use manifest::parse_manifest_exports;
use manifest::{parse_batch_manifest, parse_script_commands};

const MAX_SCRIPT_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of commands permitted in a single `run` script or `batch` manifest.
pub(crate) const MAX_SCRIPT_COMMANDS: usize = 2_000;
/// Maximum number of CSV/TSV inputs permitted in a single `batch` manifest.
pub(crate) const MAX_BATCH_INPUTS: usize = 500;
/// Maximum number of export targets permitted in a single `batch` manifest.
pub(crate) const MAX_BATCH_EXPORTS: usize = 500;
/// Maximum cumulative serialized JSON result bytes retained across a single `run` or `batch` invocation (32 MiB).
pub(crate) const MAX_RETAINED_RESULT_BYTES: usize = 32 * 1024 * 1024;
/// Maximum distinct warning strings retained in CLI summary output before emitting a suppression notice.
pub(crate) const MAX_RETAINED_WARNINGS: usize = 256;
/// Default shared wall-clock deadline across inputs, commands, recalculation, and exports.
pub(crate) const DEFAULT_BATCH_DEADLINE: Duration = Duration::from_secs(600);

struct RunnerArgs {
    source_path: String,
    workdir: Option<String>,
    json: bool,
}

#[derive(Debug, Clone)]
pub(super) struct ParsedCommand {
    pub(super) index: usize,
    pub(super) id: Option<Value>,
    pub(super) cmd: String,
    pub(super) params: Value,
}

pub(super) struct BatchInputSpec {
    pub(super) csv_path: PathBuf,
    pub(super) is_tsv_hint: bool,
    pub(super) sheet: Option<String>,
    pub(super) kind: Option<String>,
    pub(super) subcolumn_mode: Option<String>,
    pub(super) replicates: Option<usize>,
    pub(super) delimiter: Option<String>,
    pub(super) decimal_separator: Option<String>,
}

pub(super) struct BatchExportSpec {
    pub(super) out_path: PathBuf,
    pub(super) format: ExportFormat,
    pub(super) sheet: Option<String>,
    pub(super) dpi: Option<u16>,
    pub(super) pretty: bool,
    pub(super) experimental: bool,
    pub(super) tab_index: Option<usize>,
    pub(super) pdf_version: PdfVersion,
    pub(super) ttf_font_path: Option<PathBuf>,
    pub(super) advanced: AdvancedExportOptions,
}

pub(super) struct ParsedManifest {
    pub(super) template_path: Option<PathBuf>,
    pub(super) project_path: Option<PathBuf>,
    pub(super) inputs: Vec<BatchInputSpec>,
    pub(super) commands: Vec<ParsedCommand>,
    pub(super) exports: Vec<BatchExportSpec>,
    pub(super) warnings: Vec<String>,
}

pub(super) struct ExecutedCommands {
    pub(super) commands_executed: usize,
    pub(super) results: Vec<Value>,
    pub(super) warnings: Vec<String>,
    pub(super) retained_bytes: usize,
}

pub(super) struct ExecutedExports {
    pub(super) exports_written: usize,
    pub(super) summaries: Vec<Value>,
}

pub(crate) struct RunBudget {
    deadline: Instant,
    pub(crate) cancelled: Arc<AtomicBool>,
    pub(super) max_result_bytes: usize,
}

impl RunBudget {
    pub(crate) fn default_budget() -> Self {
        Self::new(DEFAULT_BATCH_DEADLINE, MAX_RETAINED_RESULT_BYTES)
    }

    fn new(timeout: Duration, max_result_bytes: usize) -> Self {
        let deadline = Instant::now().checked_add(timeout).unwrap_or_else(Instant::now);
        Self { deadline, cancelled: Arc::new(AtomicBool::new(false)), max_result_bytes }
    }

    #[cfg(test)]
    pub(crate) fn with_parts(deadline: Instant, cancelled: Arc<AtomicBool>, max_result_bytes: usize) -> Self {
        Self { deadline, cancelled, max_result_bytes }
    }

    /// Start a watchdog thread that sets [`Self::cancelled`] when the deadline passes, so a long command or
    /// the final recalculation stops mid-way instead of only being noticed between steps (`CB-1117`). The
    /// thread exits as soon as the returned guard is dropped.
    pub(crate) fn start_deadline_watchdog(&self) -> DeadlineWatchdog {
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let cancelled = Arc::clone(&self.cancelled);
        let wait = self.deadline.saturating_duration_since(Instant::now());
        let spawned = std::thread::Builder::new().name(String::from("cli-batch-deadline")).spawn(move || {
            if matches!(stop_rx.recv_timeout(wait), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                cancelled.store(true, Ordering::Relaxed);
            }
        });
        // If the thread cannot be spawned, the between-step `check` still enforces the deadline.
        DeadlineWatchdog { stop: Some(stop_tx), thread: spawned.ok() }
    }

    pub(crate) fn check(&self) -> Result<(), CliError> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(CliError::Engine(EngineError::with_code(ErrorCode::Cancelled, "CLI run/batch execution was cancelled").with_retryable(true)));
        }
        if Instant::now() >= self.deadline {
            self.cancelled.store(true, Ordering::Relaxed);
            return Err(CliError::Engine(
                EngineError::with_code(ErrorCode::Cancelled, "CLI run/batch execution exceeded wall-clock deadline").with_retryable(true),
            ));
        }
        Ok(())
    }
}

/// Guard returned by [`RunBudget::start_deadline_watchdog`]; dropping it disconnects the channel and
/// joins the watchdog thread cleanly without tripping cancellation.
pub(crate) struct DeadlineWatchdog {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for DeadlineWatchdog {
    fn drop(&mut self) {
        // Drop the stop sender first so `stop_rx.recv_timeout(...)` unblocks immediately, then
        // join the watchdog thread so it never outlives the caller scope.
        let _ = self.stop.take();
        if let Some(handle) = self.thread.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

#[derive(Default)]
pub(super) struct BoundedWarnings {
    items: Vec<String>,
    suppressed: usize,
}

impl BoundedWarnings {
    pub(super) fn push_unique(&mut self, warning: String) {
        if self.items.contains(&warning) {
            return;
        }
        if self.items.len() < MAX_RETAINED_WARNINGS {
            self.items.push(warning);
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    fn into_vec(mut self) -> Vec<String> {
        if self.suppressed > 0 {
            self.items.push(format!("... {} additional warning(s) suppressed (limit: {MAX_RETAINED_WARNINGS})", self.suppressed));
        }
        self.items
    }
}

pub(super) fn resource_limit_error(message: impl Into<String>, remediation: impl Into<String>) -> CliError {
    CliError::Engine(EngineError::with_code(ErrorCode::ResourceLimit, message).with_remediation(remediation))
}

pub(super) fn account_retained_json_bytes(retained_bytes: &mut usize, value: &Value, max_result_bytes: usize, context: &str) -> Result<(), CliError> {
    let remaining = max_result_bytes.saturating_sub(*retained_bytes);
    let Some(entry_bytes) = serialized_json_len_bounded(value, remaining) else {
        return Err(resource_limit_error(
            format!("{context} exceeds retained JSON result budget of {max_result_bytes} bytes"),
            "Omit `--json` for large runs or split the workload into smaller batches.",
        ));
    };
    *retained_bytes = retained_bytes.saturating_add(entry_bytes);
    Ok(())
}

fn serialize_bounded_json_output(payload: &Value, max_result_bytes: usize) -> Result<String, CliError> {
    let mut writer = BoundedVecWriter::new(max_result_bytes);
    if let Err(err) = serde_json::to_writer_pretty(&mut writer, payload) {
        if writer.exceeded() {
            return Err(resource_limit_error(
                format!("serialized JSON output exceeds limit of {max_result_bytes} bytes"),
                "Omit `--json` for large runs or split the workload into smaller batches.",
            ));
        }
        return Err(CliError::Runtime(format!("JSON serialization failed: {err}")));
    }
    String::from_utf8(writer.into_inner()).map_err(|err| CliError::Runtime(format!("JSON output UTF-8 error: {err}")))
}

/// Execute `curvebook-cli run <script> [--workdir <dir>] [--json]`.
pub fn run_script(args: &[String]) -> Result<(), CliError> {
    crate::cmd_convert::run_guarded_cli("cli.run", || {
        let parsed = parse_runner_args(args, "usage: curvebook-cli run <script> [--workdir <dir>] [--json]")?;
        let resolver = build_resolver(parsed.workdir.as_deref(), Path::new("."))?;
        let raw_text = read_text_source(&parsed.source_path, &resolver)?;
        let commands = parse_script_commands(&raw_text, &resolver)?;

        let budget = RunBudget::default_budget();
        let _watchdog = budget.start_deadline_watchdog();
        let mut session = Session::new_without_undo();
        session.set_path_policy(resolver.to_engine_policy());
        let executed = execute_commands_with_budget(&mut session, commands, parsed.json, &budget)?;
        budget.check()?;
        ensure_no_failed_result_sheets(session.document())?;

        if parsed.json {
            let mut payload = json!({
                "ok": true,
                "script": parsed.source_path,
                "commands_executed": executed.commands_executed,
                "total_sheets": session.document().total_sheet_count(),
                "results": executed.results,
            });
            if !executed.warnings.is_empty()
                && let Some(obj) = payload.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(executed.warnings));
            }
            let text = serialize_bounded_json_output(&payload, budget.max_result_bytes)?;
            println!("{text}");
        } else {
            println!("executed {} command(s) cleanly (sheets: {})", executed.commands_executed, session.document().total_sheet_count());
        }
        Ok(())
    })
}

/// Execute `curvebook-cli batch <manifest> [--workdir <dir>] [--json]`.
pub fn run_batch(args: &[String]) -> Result<(), CliError> {
    crate::cmd_convert::run_guarded_cli("cli.batch", || {
        let parsed = parse_runner_args(args, "usage: curvebook-cli batch <manifest> [--workdir <dir>] [--json]")?;
        let manifest_base = if parsed.source_path == "-" {
            Path::new(".").to_path_buf()
        } else {
            Path::new(&parsed.source_path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new(".")).to_path_buf()
        };
        let resolver = build_resolver(parsed.workdir.as_deref(), &manifest_base)?;
        let raw_text = read_text_source(&parsed.source_path, &resolver)?;
        let manifest = parse_batch_manifest(&raw_text, &resolver)?;
        let budget = RunBudget::default_budget();
        let _watchdog = budget.start_deadline_watchdog();
        let mut all_warnings = BoundedWarnings::default();
        for w in &manifest.warnings {
            eprintln!("warning: {w}");
            all_warnings.push_unique(w.clone());
        }

        let (mut session, base_warnings) = open_manifest_base_session(&manifest, &resolver)?;
        for w in base_warnings {
            eprintln!("warning: {w}");
            all_warnings.push_unique(w);
        }
        session.set_path_policy(resolver.to_engine_policy());
        let input_warnings = load_manifest_inputs(&mut session, &manifest.inputs, &resolver, &budget)?;
        for w in input_warnings {
            eprintln!("warning: {w}");
            all_warnings.push_unique(w);
        }
        let project_file = manifest.project_path.clone();
        let executed =
            with_file_hook_path(project_file.as_deref(), || execute_commands_with_budget(&mut session, manifest.commands, parsed.json, &budget))?;
        for w in executed.warnings {
            all_warnings.push_unique(w);
        }
        budget.check()?;
        // Recalculate only sheets still marked `Dirty` (skipping analyses already brought up to date
        // by per-command DAG propagation), with cooperative deadline cancellation (`CB-1117`, `CB-1213`).
        let path_policy = session.path_policy().clone();
        let mut doc = session.into_document();
        let dirty_ids: Vec<curvebook_doc::SheetId> =
            doc.result_sheets.iter().filter(|res| matches!(res.status, curvebook_doc::ResultStatus::Dirty)).map(|res| res.id.clone()).collect();
        if !dirty_ids.is_empty() {
            let _report = curvebook_engine::dag::recalculate_dirty_with_report_cancellable(&mut doc, &dirty_ids, Some(&budget.cancelled))?;
        }
        budget.check()?;
        ensure_no_failed_result_sheets(&doc)?;

        let exported = with_file_hook_path(project_file.as_deref(), || {
            execute_batch_exports(&doc, &path_policy, &manifest.exports, parsed.json, &budget, executed.retained_bytes, &mut all_warnings)
        })?;
        let warning_list = all_warnings.into_vec();

        if parsed.json {
            let mut payload = json!({
                "ok": true,
                "schema": BATCH_SCHEMA_V1,
                "manifest": parsed.source_path,
                "inputs_loaded": manifest.inputs.len(),
                "commands_executed": executed.commands_executed,
                "exports_written": exported.exports_written,
                "exports": exported.summaries,
                "results": executed.results,
            });
            if !warning_list.is_empty()
                && let Some(obj) = payload.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(warning_list));
            }
            let text = serialize_bounded_json_output(&payload, budget.max_result_bytes)?;
            println!("{text}");
        } else {
            println!(
                "batch completed: {} input(s), {} command(s), {} export(s)",
                manifest.inputs.len(),
                executed.commands_executed,
                exported.exports_written
            );
        }
        Ok(())
    })
}

fn build_resolver(workdir: Option<&str>, fallback_base: &Path) -> Result<PathResolver, CliError> {
    match workdir {
        Some(dir) => Ok(PathResolver::Sandboxed(WorkdirGuard::new(Path::new(dir))?)),
        None => Ok(PathResolver::Unconstrained { base_dir: fallback_base.to_path_buf() }),
    }
}

fn read_text_source(source: &str, resolver: &PathResolver) -> Result<String, CliError> {
    if source == "-" {
        let mut bytes = Vec::new();
        let cap = (MAX_SCRIPT_FILE_BYTES as u64).saturating_add(1);
        std::io::stdin().take(cap).read_to_end(&mut bytes).map_err(|err| CliError::io(format!("failed to read stdin: {err}")))?;
        if bytes.len() > MAX_SCRIPT_FILE_BYTES {
            return Err(CliError::from(PlatformError::FileTooLarge {
                path: String::from("<stdin>"),
                actual_bytes: None,
                limit_bytes: MAX_SCRIPT_FILE_BYTES,
            }));
        }
        return String::from_utf8(bytes)
            .map_err(|err| CliError::from(EngineError::with_code(ErrorCode::BadInput, format!("stdin is not valid UTF-8: {err}"))));
    }
    match resolver {
        PathResolver::Sandboxed(guard) => guard.inner().read_regular_file_utf8(source, MAX_SCRIPT_FILE_BYTES).map_err(|err| match err {
            PlatformError::PathEscape { .. } | PlatformError::InvalidPath { .. } => CliError::PathEscape(err.to_string()),
            PlatformError::FileTooLarge { .. } => CliError::from(err),
            other => CliError::with_context(other, &format!("failed to read `{source}`")),
        }),
        PathResolver::Unconstrained { .. } => {
            curvebook_platform::fs::read_regular_file_utf8(Path::new(source), MAX_SCRIPT_FILE_BYTES).map_err(|err| match err {
                PlatformError::FileTooLarge { .. } => CliError::from(err),
                other => CliError::with_context(other, &format!("failed to read `{source}`")),
            })
        }
    }
}

fn parse_runner_args(args: &[String], usage: &str) -> Result<RunnerArgs, CliError> {
    let mut source_path = None;
    let mut workdir = None;
    let mut json = false;
    let mut after_double_dash = false;
    let mut idx = 0;

    while idx < args.len() {
        let Some(arg) = args.get(idx) else {
            break;
        };
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            idx += 1;
        } else if !after_double_dash && arg == "--json" {
            json = true;
            idx += 1;
        } else if !after_double_dash && arg == "--workdir" {
            idx += 1;
            let dir = args.get(idx).ok_or_else(|| CliError::Usage(String::from("--workdir requires a directory path")))?;
            workdir = Some(dir.clone());
            idx += 1;
        } else if !after_double_dash && let Some(dir) = arg.strip_prefix("--workdir=") {
            workdir = Some(dir.to_owned());
            idx += 1;
        } else if !after_double_dash && arg == "-" {
            if source_path.is_none() {
                source_path = Some(arg.clone());
                idx += 1;
            } else {
                return Err(CliError::Usage(String::from(usage)));
            }
        } else if !after_double_dash && arg.starts_with('-') {
            return Err(CliError::Usage(format!("unknown flag `{arg}`\n\n{usage}")));
        } else if source_path.is_none() {
            source_path = Some(arg.clone());
            idx += 1;
        } else {
            return Err(CliError::Usage(String::from(usage)));
        }
    }

    let Some(source_path) = source_path else {
        return Err(CliError::Usage(String::from(usage)));
    };

    Ok(RunnerArgs { source_path, workdir, json })
}
