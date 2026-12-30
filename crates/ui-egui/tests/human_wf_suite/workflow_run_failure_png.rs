//! Verification of [`WorkflowRun`] failure PNG dumps on uncompleted drop.

use std::ffi::OsStr;
use std::path::PathBuf;

use curvebook_testkit::harness::TempDirGuard;

use crate::human_wf_common::workflow_run::{WorkflowRun, resolve_failure_dump_dir, sanitize_wf_id};

#[test]
fn workflow_run_failure_dir_and_sanitization_rules() {
    assert_eq!(resolve_failure_dump_dir(Some(OsStr::new("custom/dir")), None), Some(PathBuf::from("custom/dir")));
    assert_eq!(resolve_failure_dump_dir(Some(OsStr::new("custom/dir")), Some(OsStr::new("true"))), Some(PathBuf::from("custom/dir")));
    assert_eq!(resolve_failure_dump_dir(Some(OsStr::new("")), Some(OsStr::new("true"))), None);
    assert_eq!(resolve_failure_dump_dir(None, Some(OsStr::new("true"))), Some(PathBuf::from("target/workflow-failures")));
    assert_eq!(resolve_failure_dump_dir(None, Some(OsStr::new("1"))), Some(PathBuf::from("target/workflow-failures")));
    assert_eq!(resolve_failure_dump_dir(None, Some(OsStr::new("0"))), None);
    assert_eq!(resolve_failure_dump_dir(None, Some(OsStr::new("false"))), None);
    assert_eq!(resolve_failure_dump_dir(None, None), None);

    assert_eq!(sanitize_wf_id("WF-01"), "WF-01");
    assert_eq!(sanitize_wf_id("WF/01: bad name.."), "WF_01__bad_name__");
    assert_eq!(sanitize_wf_id(""), "workflow");
}

#[test]
fn workflow_run_drop_writes_valid_png_only_when_uncompleted() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-wf-failure-png")?;

    // Uncompleted drop writes a valid PNG header (`\x89PNG\r\n\x1a\n`).
    {
        let _run = WorkflowRun::start("WF/Drop-Fail").with_failure_dir_for_self_test(dir.path().to_path_buf());
    }
    let fail_png = dir.child("WF_Drop-Fail.failure.png");
    assert!(fail_png.exists(), "uncompleted WorkflowRun drop must write {}", fail_png.display());
    let bytes = std::fs::read(&fail_png)?;
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "failure dump must be a valid PNG");
    assert!(bytes.len() > 256, "failure PNG should contain rendered image data");

    // Completed drop must NOT write a failure PNG.
    {
        let mut run = WorkflowRun::start("WF/Drop-Ok").with_failure_dir_for_self_test(dir.path().to_path_buf());
        run.mark_completed_for_self_test();
    }
    let ok_png = dir.child("WF_Drop-Ok.failure.png");
    assert!(!ok_png.exists(), "completed WorkflowRun drop must not write {}", ok_png.display());

    // Failed `finish()` leaves `completed == false`, so Drop still writes a failure PNG.
    {
        let run = WorkflowRun::start("WF-Finish-Err").with_failure_dir_for_self_test(dir.path().to_path_buf());
        assert!(run.finish().is_err(), "empty WorkflowRun::finish() must fail");
    }
    let finish_err_png = dir.child("WF-Finish-Err.failure.png");
    assert!(finish_err_png.exists(), "failed finish() must still write {}", finish_err_png.display());
    let finish_err_bytes = std::fs::read(&finish_err_png)?;
    assert!(finish_err_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    Ok(())
}
