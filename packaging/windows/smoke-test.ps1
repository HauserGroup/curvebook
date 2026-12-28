<#
.SYNOPSIS
  Clean-VM smoke test for a built Windows MSI: silently install, launch the
  installed desktop executable with --headless-once, verify bundled-font
  curvebook-cli SVG/PDF/PNG export + .curvebook round-trip, optionally run a
  bounded real-window idle-CPU check (-CheckWindowIdle), and silently uninstall.
#>
param(
  [Parameter(Mandatory = $true)] [string] $ReleaseDir,
  [Parameter(Mandatory = $true)] [ValidateSet('x64', 'arm64')] [string] $Arch,
  [switch] $RequireSigned,
  [switch] $CheckWindowIdle
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$pattern = "curvebook-*-windows-$Arch.msi"
$matches = @(Get-ChildItem -LiteralPath $ReleaseDir -Filter $pattern -File)
if ($matches.Count -ne 1) {
  throw "Expected 1 $pattern in '$ReleaseDir', found $($matches.Count)."
}
$msiPath = $matches[0].FullName

$work = Join-Path ([IO.Path]::GetTempPath()) ("curvebook-smoke-" + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Force -Path $work)
$installLog = Join-Path $work 'msi-install.log'
$uninstallLog = Join-Path $work 'msi-uninstall.log'

function Invoke-MsiExec {
  param(
    [string[]] $Arguments,
    [string] $LogPath,
    [string] $Label
  )
  $proc = Start-Process -FilePath 'msiexec.exe' -ArgumentList $Arguments -Wait -PassThru -NoNewWindow
  if ($proc.ExitCode -ne 0) {
    if (Test-Path -LiteralPath $LogPath) {
      Write-Host "==> tail of $LogPath"
      Get-Content -LiteralPath $LogPath -Tail 40 | ForEach-Object { Write-Host $_ }
    }
    throw "$Label failed with exit code $($proc.ExitCode)."
  }
}

. (Join-Path $PSScriptRoot 'invoke-gui-exe.ps1')

function Assert-SignedFile {
  param(
    [Parameter(Mandatory = $true)] [string] $FilePath
  )
  $sig = Get-AuthenticodeSignature -LiteralPath $FilePath
  if ($sig.Status -ne 'Valid') {
    throw "Authenticode signature check failed for '$FilePath': Status=$($sig.Status) ($($sig.StatusMessage))."
  }
  if ($null -eq $sig.TimeStamperCertificate) {
    throw "Authenticode signature on '$FilePath' is missing an RFC 3161 timestamp."
  }
  Write-Host "==> verified Authenticode signature on $FilePath (Subject=$($sig.SignerCertificate.Subject); Timestamp=$($sig.TimeStamperCertificate.Subject))"
}

function Invoke-CliProjectSmoke {
  param(
    [Parameter(Mandatory = $true)] [string] $CliExe,
    [Parameter(Mandatory = $true)] [string] $OutDir
  )
  [void](New-Item -ItemType Directory -Force -Path $OutDir)
  $batchPath = Join-Path $OutDir 'smoke-batch.json'
  $batchJson = @'
{
  "schema": "curvebook.batch.v1",
  "commands": [
    {"cmd": "sheet.createData", "params": {"sheet_id": "smoke-xy", "title": "Smoke Assay", "kind": "xy", "cols": 1, "rows": 6}},
    {"cmd": "table.setXCells", "params": {"sheet_id": "smoke-xy", "values": [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0]}},
    {"cmd": "table.setCells", "params": {"sheet_id": "smoke-xy", "rows": [[10.0], [18.0], [45.0], [78.0], [95.0], [99.0]]}},
    {"cmd": "fit.run", "params": {"sheet_id": "smoke-fit", "source_sheet_id": "smoke-xy", "kind": "four_parameter_logistic"}},
    {"cmd": "graph.create", "params": {"sheet_id": "smoke-graph", "data_sheet_id": "smoke-xy", "kind": "xy", "title": "Dose Response"}},
    {"cmd": "graph.setRegressionOverlay", "params": {"sheet_id": "smoke-graph", "result_sheet_id": "smoke-fit", "show_confidence_band": true}},
    {"cmd": "export.svg", "params": {"sheet_id": "smoke-graph", "path": "smoke.svg"}},
    {"cmd": "export.pdf", "params": {"sheet_id": "smoke-graph", "path": "smoke.pdf"}},
    {"cmd": "export.png", "params": {"sheet_id": "smoke-graph", "path": "smoke.png", "dpi": 144}},
    {"cmd": "project.save", "params": {"path": "smoke.curvebook"}}
  ]
}
'@
  [IO.File]::WriteAllText($batchPath, $batchJson, [Text.UTF8Encoding]::new($false))

  Write-Host '==> smoke-testing bundled-font curvebook-cli.exe batch fit + SVG/PDF/PNG export'
  & $CliExe batch $batchPath --workdir $OutDir | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "curvebook-cli.exe batch failed with exit code $LASTEXITCODE." }

  $svgPath = Join-Path $OutDir 'smoke.svg'
  $pdfPath = Join-Path $OutDir 'smoke.pdf'
  $pngPath = Join-Path $OutDir 'smoke.png'
  $projPath = Join-Path $OutDir 'smoke.curvebook'

  if (-not (Test-Path -LiteralPath $svgPath) -or (Get-Item -LiteralPath $svgPath).Length -le 0) {
    throw "smoke.svg missing or empty at '$svgPath'."
  }
  $svgText = [IO.File]::ReadAllText($svgPath)
  if ($svgText -notmatch '<svg') {
    throw "smoke.svg missing <svg element at '$svgPath'."
  }

  if (-not (Test-Path -LiteralPath $pdfPath) -or (Get-Item -LiteralPath $pdfPath).Length -lt 8) {
    throw "smoke.pdf missing or truncated at '$pdfPath'."
  }
  $pdfBytes = [IO.File]::ReadAllBytes($pdfPath)
  $pdfHdr = [Text.Encoding]::ASCII.GetString($pdfBytes, 0, 8)
  if ($pdfHdr -ne '%PDF-1.7') {
    throw "smoke.pdf expected '%PDF-1.7' header, got '$pdfHdr'."
  }

  if (-not (Test-Path -LiteralPath $pngPath) -or (Get-Item -LiteralPath $pngPath).Length -lt 8) {
    throw "smoke.png missing or truncated at '$pngPath'."
  }
  $pngBytes = [IO.File]::ReadAllBytes($pngPath)
  $pngMagic = [byte[]]@(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
  for ($i = 0; $i -lt 8; $i++) {
    if ($pngBytes[$i] -ne $pngMagic[$i]) {
      throw "smoke.png invalid PNG signature at byte $i."
    }
  }

  if (-not (Test-Path -LiteralPath $projPath) -or (Get-Item -LiteralPath $projPath).Length -le 0) {
    throw "smoke.curvebook missing or empty at '$projPath'."
  }
  & $CliExe info $projPath | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "curvebook-cli.exe info failed with exit code $LASTEXITCODE." }

  return $projPath
}

function Invoke-WindowIdleSmoke {
  param(
    [Parameter(Mandatory = $true)] [string] $GuiExe,
    [Parameter(Mandatory = $true)] [string] $ProjectPath,
    [Parameter(Mandatory = $true)] [string] $IdleDir
  )
  $rawIdleSecs = [Environment]::GetEnvironmentVariable('CURVEBOOK_IDLE_SAMPLE_SECS')
  $rawMaxCpuPct = [Environment]::GetEnvironmentVariable('CURVEBOOK_IDLE_MAX_CPU_PCT')
  $idleSecs = if (-not [string]::IsNullOrWhiteSpace($rawIdleSecs)) { [double]$rawIdleSecs } else { 5.0 }
  $maxCpuPct = if (-not [string]::IsNullOrWhiteSpace($rawMaxCpuPct)) { [double]$rawMaxCpuPct } else { 20.0 }
  if ($idleSecs -le 0 -or $maxCpuPct -le 0) {
    throw 'CURVEBOOK_IDLE_SAMPLE_SECS and CURVEBOOK_IDLE_MAX_CPU_PCT must be positive.'
  }

  $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $listener.Start()
  $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
  $listener.Stop()

  $portableDir = Join-Path $IdleDir 'portable'
  # Leave $cfgDir uncreated so curvebook.exe creates it with strict private NTFS ACLs.
  $cfgDir = Join-Path $IdleDir 'config'
  [void](New-Item -ItemType Directory -Force -Path $portableDir)
  $tokenPath = Join-Path $cfgDir "control-$port.token"
  $outFile = Join-Path $IdleDir 'window.stdout.log'
  $errFile = Join-Path $IdleDir 'window.stderr.log'

  Write-Host "==> smoke-testing real Windows window launch + ${idleSecs}s idle CPU ceiling (<= ${maxCpuPct}%)"
  $savedCi = [Environment]::GetEnvironmentVariable('CI')
  $savedCfg = [Environment]::GetEnvironmentVariable('CURVEBOOK_CONFIG_DIR')
  $proc = $null
  $client = $null
  try {
    $env:CI = 'true'
    $env:CURVEBOOK_CONFIG_DIR = $cfgDir
    $proc = Start-Process -FilePath $GuiExe -ArgumentList @('--portable-dir', "`"$portableDir`"", '--control', "$port", '--window', "`"$ProjectPath`"") `
      -PassThru -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile

    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    $token = $null
    while ([DateTime]::UtcNow -lt $deadline) {
      if ($proc.HasExited) {
        $errText = if (Test-Path -LiteralPath $errFile) { [IO.File]::ReadAllText($errFile) } else { '' }
        throw "curvebook.exe exited early ($($proc.ExitCode)) before control socket became ready. $errText"
      }
      if (Test-Path -LiteralPath $tokenPath) {
        $rawTok = ([IO.File]::ReadAllText($tokenPath)).Trim()
        if (-not [string]::IsNullOrWhiteSpace($rawTok)) {
          $token = $rawTok
          break
        }
      }
      Start-Sleep -Milliseconds 100
    }
    if ([string]::IsNullOrWhiteSpace($token)) {
      throw "Timed out waiting for control token file '$tokenPath'."
    }

    $client = [System.Net.Sockets.TcpClient]::new()
    $client.ReceiveTimeout = 5000
    $client.SendTimeout = 5000
    $client.Connect([System.Net.IPAddress]::Loopback, $port)
    $stream = $client.GetStream()
    $utf8NoBom = [Text.UTF8Encoding]::new($false)
    $reader = [IO.StreamReader]::new($stream, $utf8NoBom, $false, 4096, $true)
    $writer = [IO.StreamWriter]::new($stream, $utf8NoBom, 4096, $true)
    $writer.AutoFlush = $true

    function Send-ControlRpc([hashtable] $Payload) {
      $json = $Payload | ConvertTo-Json -Compress -Depth 6
      $writer.WriteLine($json)
      $line = $reader.ReadLine()
      if ([string]::IsNullOrEmpty($line)) {
        throw "EOF waiting for response to $($Payload.method)."
      }
      $resp = $line | ConvertFrom-Json
      if (-not $resp.ok) {
        throw "Control RPC $($Payload.method) failed: $line"
      }
      return $resp
    }

    [void](Send-ControlRpc @{ id = '1'; method = 'auth'; params = @{ token = $token } })
    [void](Send-ControlRpc @{ id = '2'; method = 'ping' })
    [void](Send-ControlRpc @{ id = '3'; method = 'ui.state' })

    Start-Sleep -Seconds 2
    $proc.Refresh()
    $cpuBefore = $proc.TotalProcessorTime.TotalSeconds
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Milliseconds ([int]([Math]::Round($idleSecs * 1000.0)))
    $proc.Refresh()
    $cpuAfter = $proc.TotalProcessorTime.TotalSeconds
    $wallElapsed = [Math]::Max($sw.Elapsed.TotalSeconds, 0.001)
    $cpuDelta = [Math]::Max(0.0, $cpuAfter - $cpuBefore)
    $cpuPct = 100.0 * $cpuDelta / $wallElapsed
    Write-Host ("==> window idle CPU sample: pid={0} cpu={1:F3}s wall={2:F2}s avg={3:F1}% (limit={4:F1}%)" -f $proc.Id, $cpuDelta, $wallElapsed, $cpuPct, $maxCpuPct)
    if ($cpuPct -gt $maxCpuPct) {
      throw ("Idle window CPU {0:F1}% exceeded ceiling {1:F1}%." -f $cpuPct, $maxCpuPct)
    }

    $quitResp = Send-ControlRpc @{ id = '4'; method = 'app.quit' }
    if (-not ($quitResp.result.quit -eq $true)) {
      throw 'app.quit did not acknowledge quit=true.'
    }
    $reader.Dispose()
    $writer.Dispose()
    $client.Dispose()
    $client = $null

    if (-not $proc.WaitForExit(10000)) {
      throw 'curvebook.exe did not exit within 10s after app.quit.'
    }
    if ($proc.ExitCode -ne 0) {
      throw "curvebook.exe exited with code $($proc.ExitCode) after app.quit."
    }
    if (Test-Path -LiteralPath $tokenPath) {
      throw "Control token file was not cleaned up on exit: '$tokenPath'."
    }
  } finally {
    if ($null -ne $client) { $client.Dispose() }
    if ($null -ne $proc) {
      if (-not $proc.HasExited) {
        try { $proc.Kill() } catch {}
        try { [void]$proc.WaitForExit(5000) } catch {}
      }
      $proc.Dispose()
    }
    [Environment]::SetEnvironmentVariable('CI', $savedCi)
    [Environment]::SetEnvironmentVariable('CURVEBOOK_CONFIG_DIR', $savedCfg)
  }
}

$installed = $false
try {
  if ($RequireSigned) {
    Assert-SignedFile -FilePath $msiPath
  }

  Write-Host "==> installing $msiPath (silent per-user)"
  Invoke-MsiExec -Arguments @('/i', "`"$msiPath`"", '/qn', '/norestart', '/l*v', "`"$installLog`"") -LogPath $installLog -Label 'msiexec install'
  $installed = $true

  $installDir = $null
  foreach ($regPath in @('HKCU:\Software\CurveBook', 'HKLM:\Software\CurveBook')) {
    if (Test-Path -LiteralPath $regPath) {
      $props = Get-ItemProperty -LiteralPath $regPath -ErrorAction SilentlyContinue
      if ($null -ne $props -and $props.PSObject.Properties['InstallDir'] -and -not [string]::IsNullOrWhiteSpace($props.InstallDir)) {
        $installDir = $props.InstallDir.TrimEnd('\')
        break
      }
    }
  }
  if ([string]::IsNullOrWhiteSpace($installDir)) {
    throw 'InstallDir registry value not found under HKCU:\Software\CurveBook or HKLM:\Software\CurveBook.'
  }

  $guiExe = Join-Path $installDir 'curvebook.exe'
  $cliExe = Join-Path $installDir 'curvebook-cli.exe'
  if (-not (Test-Path -LiteralPath $guiExe)) {
    throw "Installed curvebook.exe not found at '$guiExe'."
  }
  if (-not (Test-Path -LiteralPath $cliExe)) {
    throw "Installed curvebook-cli.exe not found at '$cliExe'."
  }

  if ($RequireSigned) {
    Assert-SignedFile -FilePath $guiExe
    Assert-SignedFile -FilePath $cliExe
  }

  Write-Host "==> smoke-testing installed desktop executable ($guiExe)"
  Invoke-GuiExe -FilePath $guiExe -ArgumentList @('--version') -Label 'curvebook.exe --version' -ExpectedStdoutPattern '^CurveBook\s+\S+'

  $savedNoPrefs = [Environment]::GetEnvironmentVariable('CURVEBOOK_NO_PREFS')
  try {
    $env:CURVEBOOK_NO_PREFS = '1'
    Invoke-GuiExe -FilePath $guiExe -ArgumentList @('--headless-once') -Label 'curvebook.exe --headless-once'
  } finally {
    [Environment]::SetEnvironmentVariable('CURVEBOOK_NO_PREFS', $savedNoPrefs)
  }

  Write-Host "==> smoke-testing installed curvebook-cli ($cliExe)"
  & $cliExe --version
  if ($LASTEXITCODE -ne 0) { throw "curvebook-cli.exe --version failed with exit code $LASTEXITCODE." }

  & $cliExe --help | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "curvebook-cli.exe --help failed with exit code $LASTEXITCODE." }

  $smokeProject = Invoke-CliProjectSmoke -CliExe $cliExe -OutDir (Join-Path $work 'smoke-project')

  $savedNoPrefs2 = [Environment]::GetEnvironmentVariable('CURVEBOOK_NO_PREFS')
  try {
    $env:CURVEBOOK_NO_PREFS = '1'
    Invoke-GuiExe -FilePath $guiExe -ArgumentList @('--headless-once', "`"$smokeProject`"") -Label 'curvebook.exe --headless-once <smoke.curvebook>'
  } finally {
    [Environment]::SetEnvironmentVariable('CURVEBOOK_NO_PREFS', $savedNoPrefs2)
  }

  if ($CheckWindowIdle) {
    Invoke-WindowIdleSmoke -GuiExe $guiExe -ProjectPath $smokeProject -IdleDir (Join-Path $work 'idle-check')
  }

  Write-Host "==> uninstalling $msiPath (silent)"
  Invoke-MsiExec -Arguments @('/x', "`"$msiPath`"", '/qn', '/norestart', '/l*v', "`"$uninstallLog`"") -LogPath $uninstallLog -Label 'msiexec uninstall'
  $installed = $false

  if (Test-Path -LiteralPath $guiExe) {
    throw "Expected '$guiExe' to be removed after uninstall."
  }

  Write-Host '==> Windows clean-VM smoke test passed'
} finally {
  if ($installed) {
    try {
      Start-Process -FilePath 'msiexec.exe' -ArgumentList @('/x', "`"$msiPath`"", '/qn', '/norestart') -Wait -NoNewWindow | Out-Null
    } catch {
      Write-Warning "Best-effort uninstall cleanup failed: $_"
    }
  }
  if (Test-Path -LiteralPath $work) {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
  }
}
