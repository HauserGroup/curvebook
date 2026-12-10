<#
.SYNOPSIS
  Clean-VM smoke test for a built Windows MSI: silently install, launch the
  installed desktop executable with --headless-once, verify curvebook-cli, and
  silently uninstall.
#>
param(
  [Parameter(Mandatory = $true)] [string] $ReleaseDir,
  [Parameter(Mandatory = $true)] [ValidateSet('x64', 'arm64')] [string] $Arch,
  [switch] $RequireSigned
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

function Invoke-GuiExe {
  param(
    [Parameter(Mandatory = $true)] [string] $FilePath,
    [Parameter(Mandatory = $true)] [string[]] $ArgumentList,
    [Parameter(Mandatory = $true)] [string] $Label,
    [string] $ExpectedStdoutPattern = ''
  )
  $id = [Guid]::NewGuid().ToString('N')
  $outFile = Join-Path ([IO.Path]::GetTempPath()) "curvebook-gui-$id.stdout.log"
  $errFile = Join-Path ([IO.Path]::GetTempPath()) "curvebook-gui-$id.stderr.log"
  $proc = $null
  try {
    Write-Host "==> $Label"
    $proc = Start-Process -FilePath $FilePath -ArgumentList $ArgumentList -Wait -PassThru -NoNewWindow `
      -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    $stdout = if (Test-Path -LiteralPath $outFile) { [string](Get-Content -LiteralPath $outFile -Raw) } else { '' }
    $stderr = if (Test-Path -LiteralPath $errFile) { [string](Get-Content -LiteralPath $errFile -Raw) } else { '' }
    if (-not [string]::IsNullOrWhiteSpace($stdout)) {
      Write-Host $stdout.TrimEnd()
    }
    if ($null -eq $proc -or $null -eq $proc.ExitCode -or $proc.ExitCode -ne 0) {
      if (-not [string]::IsNullOrWhiteSpace($stderr)) {
        Write-Host "==> $Label stderr"
        Write-Host $stderr.TrimEnd()
      }
      $code = if ($null -eq $proc -or $null -eq $proc.ExitCode) { 'unknown' } else { $proc.ExitCode }
      throw "$Label failed with exit code $code."
    }
    if (-not [string]::IsNullOrWhiteSpace($stderr)) {
      Write-Host "==> $Label stderr"
      Write-Host $stderr.TrimEnd()
    }
    if (-not [string]::IsNullOrEmpty($ExpectedStdoutPattern) -and $stdout -notmatch $ExpectedStdoutPattern) {
      throw "$Label produced unexpected stdout: '$($stdout.Trim())'."
    }
  } finally {
    if ($null -ne $proc) {
      $proc.Dispose()
    }
    foreach ($f in @($outFile, $errFile)) {
      if (Test-Path -LiteralPath $f) {
        Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue
      }
    }
  }
}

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
