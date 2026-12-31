#[cfg(target_os = "windows")]
use super::super::{CandidateOutcome, OsAdapterStatus, OsCommandCandidate, StageDirGuard, run_candidate};
#[cfg(target_os = "windows")]
use super::worker::{BINARY_OP_TIMEOUT, run_on_clipboard_worker};
#[cfg(target_os = "windows")]
use super::{ClipboardBundle, binary_clipboard_bounds, build_cf_html_payload, stage_optional_file};

pub(in crate::os_integration) const PS_WRITE_PASTEBOARD: &str = r#"param(
  [string]$EmfPath,
  [string]$PngPath,
  [string]$HtmlPath,
  [string]$SvgPath
)
Add-Type -AssemblyName System.Windows.Forms
$dataObj = New-Object System.Windows.Forms.DataObject
$wrote = 0
if ($HtmlPath -and (Test-Path -LiteralPath $HtmlPath)) {
  $htmlBytes = [System.IO.File]::ReadAllBytes($HtmlPath)
  $htmlStream = New-Object System.IO.MemoryStream(, $htmlBytes)
  $dataObj.SetData('HTML Format', $false, $htmlStream)
  $wrote++
}
if ($SvgPath -and (Test-Path -LiteralPath $SvgPath)) {
  $svgBytes = [System.IO.File]::ReadAllBytes($SvgPath)
  $svgStream = New-Object System.IO.MemoryStream(, $svgBytes)
  $dataObj.SetData('image/svg+xml', $false, $svgStream)
  $wrote++
}
if ($PngPath -and (Test-Path -LiteralPath $PngPath)) {
  $pngBytes = [System.IO.File]::ReadAllBytes($PngPath)
  $pngStream = New-Object System.IO.MemoryStream(, $pngBytes)
  $dataObj.SetData('PNG', $false, $pngStream)
  $wrote++
}
if ($wrote -gt 0) {
  [System.Windows.Forms.Clipboard]::SetDataObject($dataObj, $true)
}
if ($EmfPath -and (Test-Path -LiteralPath $EmfPath)) {
  $emfBytes = [System.IO.File]::ReadAllBytes($EmfPath)
  if ($emfBytes.Length -gt 0) {
    $src = @"
using System;
using System.Runtime.InteropServices;
public static class LcEmfClip {
  [DllImport("gdi32.dll")] public static extern IntPtr SetEnhMetaFileBits(uint cbBuffer, byte[] lpData);
  [DllImport("gdi32.dll")] public static extern bool DeleteEnhMetaFile(IntPtr hemf);
  [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr hWndNewOwner);
  [DllImport("user32.dll")] public static extern bool EmptyClipboard();
  [DllImport("user32.dll")] public static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);
  [DllImport("user32.dll")] public static extern bool CloseClipboard();
}
"@
    Add-Type -TypeDefinition $src -ErrorAction Stop
    $hemf = [LcEmfClip]::SetEnhMetaFileBits([uint32]$emfBytes.Length, $emfBytes)
    if ($hemf -ne [IntPtr]::Zero) {
      $transferred = $false
      if ([LcEmfClip]::OpenClipboard([IntPtr]::Zero)) {
        try {
          if ($wrote -gt 0 -or [LcEmfClip]::EmptyClipboard()) {
            $setHandle = [LcEmfClip]::SetClipboardData(14, $hemf)
            if ($setHandle -ne [IntPtr]::Zero) {
              $transferred = $true
              $wrote++
            }
          }
        } finally {
          [void][LcEmfClip]::CloseClipboard()
        }
      }
      if (-not $transferred) {
        [void][LcEmfClip]::DeleteEnhMetaFile($hemf)
      }
    }
  }
}
Write-Output $wrote
"#;

#[cfg(target_os = "windows")]
pub(super) fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    let owned_bundle = bundle.clone();
    let owned_flavors: Vec<String> = flavors.iter().map(|&f| f.to_owned()).collect();
    match run_on_clipboard_worker(BINARY_OP_TIMEOUT, "write_bundle", move || write_os_clipboard_bundle_windows(&owned_bundle, &owned_flavors)) {
        Ok(result) => result,
        Err(err) => Ok(OsAdapterStatus::unavailable("powershell-win32-clipboard", err.to_string())),
    }
}

#[cfg(target_os = "windows")]
fn write_os_clipboard_bundle_windows(bundle: &ClipboardBundle, flavors: &[String]) -> Result<OsAdapterStatus, String> {
    let stage_dir = StageDirGuard::create("pb-win")?;
    let emf_bytes = bundle.emf_bytes.as_deref().unwrap_or(&[]);
    let emf_arg = stage_optional_file(stage_dir.path(), "clip.emf", emf_bytes).map_err(|e| e.to_string())?;
    let png_arg = stage_optional_file(stage_dir.path(), "clip.png", &bundle.png_bytes).map_err(|e| e.to_string())?;
    let cf_html = if bundle.html.is_empty() { String::new() } else { build_cf_html_payload(&bundle.html) };
    let html_arg = stage_optional_file(stage_dir.path(), "clip.html", cf_html.as_bytes()).map_err(|e| e.to_string())?;
    let svg_arg = stage_optional_file(stage_dir.path(), "clip.svg", bundle.svg.as_bytes()).map_err(|e| e.to_string())?;
    let ps1_path = stage_dir.path().join("write_bundle.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_WRITE_PASTEBOARD.as_bytes())
        .map_err(|err| format!("failed to stage PowerShell clipboard helper: {err}"))?;

    let ps1_arg = ps1_path.to_string_lossy().into_owned();
    let candidate = OsCommandCandidate::new(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass", "-File", &ps1_arg, &emf_arg, &png_arg, &html_arg, &svg_arg],
    );
    if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, binary_clipboard_bounds()) {
        let wrote_count = String::from_utf8_lossy(&output.stdout).trim().parse::<usize>().unwrap_or(0);
        if wrote_count > 0 {
            return Ok(OsAdapterStatus::submitted(
                "powershell-win32-clipboard",
                format!("wrote {} clipboard flavors ({wrote_count} formats: {})", flavors.len(), flavors.join(", ")),
            ));
        }
    }

    drop(stage_dir);
    Ok(OsAdapterStatus::unavailable(
        "powershell-win32-clipboard",
        "multi-flavor figure clipboard unavailable; refusing to overwrite clipboard with placeholder text",
    ))
}
