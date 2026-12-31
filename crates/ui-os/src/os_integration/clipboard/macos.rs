use super::super::{CandidateOutcome, OsAdapterStatus, OsCommandCandidate, StageDirGuard, run_candidate};
use super::worker::{BINARY_OP_TIMEOUT, run_on_clipboard_worker};
use super::{ClipboardBundle, binary_clipboard_bounds, stage_optional_file};

pub(super) fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    let owned_bundle = bundle.clone();
    let owned_flavors: Vec<String> = flavors.iter().map(|&f| f.to_owned()).collect();
    match run_on_clipboard_worker(BINARY_OP_TIMEOUT, "write_bundle", move || write_os_clipboard_bundle_macos(&owned_bundle, &owned_flavors)) {
        Ok(result) => result,
        Err(err) => Ok(OsAdapterStatus::unavailable("os-pasteboard", err.to_string())),
    }
}

fn write_os_clipboard_bundle_macos(bundle: &ClipboardBundle, flavors: &[String]) -> Result<OsAdapterStatus, String> {
    const JXA_WRITE_PASTEBOARD: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var mapping = [
    ['com.adobe.pdf', argv[0]],
    ['public.tiff', argv[1]],
    ['public.png', argv[2]],
    ['public.svg-image', argv[3]],
    ['public.html', argv[4]]
  ];
  var types = $.NSMutableArray.alloc.init;
  var payloads = [];
  for (var i = 0; i < mapping.length; i++) {
    var uti = mapping[i][0];
    var path = mapping[i][1];
    if (!path || path.length === 0) continue;
    var data = $.NSData.dataWithContentsOfFile($(path));
    if (data && !data.isNil() && Number(data.length) > 0) {
      types.addObject($(uti));
      payloads.push([uti, data]);
    }
  }
  if (payloads.length === 0) return '0';
  var pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  pb.declareTypesOwner(types, $());
  var wrote = 0;
  for (var j = 0; j < payloads.length; j++) {
    if (pb.setDataForType(payloads[j][1], $(payloads[j][0]))) {
      wrote++;
    }
  }
  return String(wrote);
}";

    let stage_dir = StageDirGuard::create("pb-write")?;
    let pdf_arg = stage_optional_file(stage_dir.path(), "clip.pdf", &bundle.pdf_bytes).map_err(|e| e.to_string())?;
    let tiff_arg = stage_optional_file(stage_dir.path(), "clip.tiff", bundle.tiff_bytes.as_deref().unwrap_or(&[])).map_err(|e| e.to_string())?;
    let png_arg = stage_optional_file(stage_dir.path(), "clip.png", &bundle.png_bytes).map_err(|e| e.to_string())?;
    let svg_arg = stage_optional_file(stage_dir.path(), "clip.svg", bundle.svg.as_bytes()).map_err(|e| e.to_string())?;
    let html_arg = stage_optional_file(stage_dir.path(), "clip.html", bundle.html.as_bytes()).map_err(|e| e.to_string())?;

    let candidate = OsCommandCandidate::new(
        "/usr/bin/osascript",
        &["-l", "JavaScript", "-e", JXA_WRITE_PASTEBOARD, &pdf_arg, &tiff_arg, &png_arg, &svg_arg, &html_arg],
    );
    if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, binary_clipboard_bounds()) {
        let wrote_count = String::from_utf8_lossy(&output.stdout).trim().parse::<usize>().unwrap_or(0);
        if wrote_count > 0 {
            return Ok(OsAdapterStatus::submitted(
                "osascript-nspasteboard",
                format!("wrote {} pasteboard flavors ({wrote_count} UTIs: {})", flavors.len(), flavors.join(", ")),
            ));
        }
    }

    drop(stage_dir);
    Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"))
}
