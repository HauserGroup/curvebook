//! `RUSTC_WRAPPER` file lock for CI builds: serialize the largest `--test` harnesses so two
//! peak-memory compiles do not OOM a 16 GB runner, while every other compile runs in parallel.
//!
//! When [`LOCK_ENV`] is set, [`crate::run_cli`] delegates directly to [`wrap`] before subcommand
//! parsing. Invocations that compile a `--test` harness for a crate in [`ALONE`] acquire an
//! exclusive lock on the file named by [`LOCK_ENV`]; every other crate compile acquires a shared
//! lock. Any outer `RUSTC_WRAPPER` forwarded via [`INNER_ENV`] still runs inside the lock. Cargo
//! excludes `RUSTC_WRAPPER` from build fingerprints, so subsequent commands keep full cache hits.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::Path;
use std::process::{Command, ExitCode};

/// Environment variable naming the lock file when `xtask` acts as `RUSTC_WRAPPER`.
pub const LOCK_ENV: &str = "XTASK_RUSTC_LOCK";

/// Optional pre-existing `RUSTC_WRAPPER` (e.g. `sccache`) to invoke inside the lock.
const INNER_ENV: &str = "XTASK_RUSTC_INNER_WRAPPER";

/// Crate names (rustc `--crate-name`) whose `--test` harness compiles exclusively.
pub const ALONE: [&str; 2] = ["curvebook_engine", "curvebook_ui_egui"];

/// Whether `args` (without the `rustc` executable path) compiles a `--test` harness for an
/// [`ALONE`] crate.
fn alone(args: &[OsString]) -> bool {
    crate_name(args).is_some_and(|name| ALONE.iter().any(|target| name == OsStr::new(target))) && args.iter().any(|arg| arg == "--test")
}

/// Extract rustc's `--crate-name` argument, or `None` for probe invocations (`-vV`, `--print`).
fn crate_name(args: &[OsString]) -> Option<&OsString> {
    args.windows(2).find_map(|pair| match pair {
        [flag, val] if flag == "--crate-name" => Some(val),
        _ => None,
    })
}

/// Execute `rustc` (or an outer wrapper in [`INNER_ENV`]) under a shared or exclusive file lock.
pub fn wrap(lock: &Path, argv: &[OsString]) -> ExitCode {
    let Some((rustc, args)) = argv.split_first() else {
        eprintln!("xtask: {LOCK_ENV} is set, and cargo passed no rustc to wrap");
        return ExitCode::from(2);
    };
    let _held = match crate_name(args).map(|_| take(lock, alone(args))) {
        Some(Err(err)) => {
            eprintln!("xtask: rustc lock {}: {err}", lock.display());
            return ExitCode::from(2);
        }
        Some(Ok(file)) => Some(file),
        None => None,
    };
    let mut cmd = match std::env::var_os(INNER_ENV).filter(|w| !w.is_empty()) {
        Some(inner) => {
            let mut cmd = Command::new(inner);
            cmd.arg(rustc);
            cmd
        }
        None => Command::new(rustc),
    };
    cmd.args(args).env_remove(LOCK_ENV).env_remove(INNER_ENV);
    match cmd.status() {
        Ok(status) => status.code().and_then(|code| u8::try_from(code).ok()).map_or(ExitCode::FAILURE, ExitCode::from),
        Err(err) => {
            eprintln!("xtask: failed to run {}: {err}", rustc.to_string_lossy());
            ExitCode::FAILURE
        }
    }
}

/// Open `lock` and acquire an exclusive lock when `exclusive` is true, else a shared lock.
fn take(lock: &Path, exclusive: bool) -> std::io::Result<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false).open(lock)?;
    if exclusive {
        file.lock()?;
    } else {
        file.lock_shared()?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_large_crate_test_harnesses_compile_alone() {
        assert!(alone(&args(&["--crate-name", "curvebook_engine", "--edition=2024", "--test", "src/lib.rs"])));
        assert!(alone(&args(&["--crate-name", "curvebook_ui_egui", "--test", "src/lib.rs"])));
        assert!(!alone(&args(&["--crate-name", "curvebook_engine", "--crate-type", "lib", "src/lib.rs"])));
        assert!(!alone(&args(&["--crate-name", "curvebook_math", "--test", "src/lib.rs"])));
        assert!(!alone(&args(&["--crate-name", "curvebook_engine_extra", "--test", "src/lib.rs"])));
        assert!(!alone(&args(&["--crate-name", "curvebook_math", "--cfg", "curvebook_engine", "--test"])));
        assert_eq!(crate_name(&args(&["-vV"])), None);
    }

    #[test]
    fn exclusive_lock_blocks_shared_holders_and_shared_holders_share() {
        let lock = std::env::temp_dir().join(format!("curvebook-xtask-rustc-lock-test-{}.lock", std::process::id()));
        let _ = std::fs::remove_file(&lock);

        let first = take(&lock, false).unwrap();
        let second = take(&lock, false).unwrap();
        let other = File::options().read(true).write(true).open(&lock).unwrap();
        assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "shared holders must block the exclusive lock");
        drop((first, second, other));

        let exclusive = take(&lock, true).unwrap();
        let shared = File::options().read(true).open(&lock).unwrap();
        assert!(matches!(shared.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)), "an exclusive holder must block shared compiles");
        drop(exclusive);
        shared.try_lock_shared().unwrap();
        drop(shared);
        let _ = std::fs::remove_file(&lock);
    }
}
