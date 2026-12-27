<#
.SYNOPSIS
  Stage the pinned Liberation Sans 2.1.5 (SIL OFL 1.1) export font faces into
  <StageDir>\fonts\LiberationSans\ and record them with the `export` role in
  <StageDir>\fonts\manifest.txt.

.DESCRIPTION
  Reads the pinned upstream URL and SHA-256 checksum from
  packaging/fonts/export-fonts.env, verifies the archive SHA-256, checks that
  the embedded LICENSE is SIL OFL 1.1 (rejecting GPL / Liberation 1.x), and
  verifies that each of the four TTF faces reports version 2.x in its SFNT
  `name` table (nameID = 5).
#>
param(
  [Parameter(Mandatory = $true)]
  [string] $StageDir,
  [string] $Archive = '',
  [string] $CacheDir = ''
)
$ErrorActionPreference = 'Stop'

$ScriptDir = $PSScriptRoot
$Root = (Resolve-Path (Join-Path $ScriptDir '..\..')).Path
$EnvFile = Join-Path $ScriptDir 'export-fonts.env'
if (-not (Test-Path -LiteralPath $EnvFile)) {
  throw "missing single source of truth: $EnvFile"
}

$cfg = @{}
foreach ($rawLine in Get-Content -LiteralPath $EnvFile) {
  $line = $rawLine.Trim()
  if (-not $line -or $line.StartsWith('#')) { continue }
  $eq = $line.IndexOf('=')
  if ($eq -lt 1) { throw "invalid line in ${EnvFile}: $rawLine" }
  $key = $line.Substring(0, $eq).Trim()
  $val = $line.Substring($eq + 1).Trim()
  $cfg[$key] = $val
}

foreach ($reqKey in 'LIBERATION_VERSION', 'LIBERATION_ARCHIVE', 'LIBERATION_URL', 'LIBERATION_SHA256') {
  if (-not $cfg.ContainsKey($reqKey) -or [string]::IsNullOrWhiteSpace($cfg[$reqKey])) {
    throw "missing $reqKey in $EnvFile"
  }
}

$LiberationVersion = $cfg['LIBERATION_VERSION']
$LiberationArchive = $cfg['LIBERATION_ARCHIVE']
$LiberationUrl = $cfg['LIBERATION_URL']
$LiberationSha256 = $cfg['LIBERATION_SHA256'].ToLowerInvariant()

function Assert-FileSha256([string] $Path, [string] $Expected) {
  $actual = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -ne $Expected) {
    throw "SHA-256 mismatch for ${Path}: expected $Expected, got $actual"
  }
}

function Get-SfntNameVersions([string] $Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  if ($bytes.Length -lt 12) {
    throw "$(Split-Path -Leaf $Path) is too small to be a valid SFNT font"
  }
  $readU16 = {
    param([int] $off)
    return ([uint16]$bytes[$off] -shl 8) -bor [uint16]$bytes[$off + 1]
  }
  $readU32 = {
    param([int] $off)
    return ([uint32]$bytes[$off] -shl 24) -bor ([uint32]$bytes[$off + 1] -shl 16) -bor ([uint32]$bytes[$off + 2] -shl 8) -bor [uint32]$bytes[$off + 3]
  }

  $sfntVer = & $readU32 0
  if ($sfntVer -ne 0x00010000 -and $sfntVer -ne 0x4F54544F) {
    throw "$(Split-Path -Leaf $Path) has unexpected SFNT header 0x$('{0:x8}' -f $sfntVer)"
  }
  $numTables = & $readU16 4
  [int64] $nameOff = -1
  [int64] $nameLen = 0
  for ($i = 0; $i -lt $numTables; $i++) {
    $recOff = 12 + ($i * 16)
    if (($recOff + 16) -gt $bytes.Length) {
      throw "truncated table directory in $(Split-Path -Leaf $Path)"
    }
    $tag = [System.Text.Encoding]::ASCII.GetString($bytes, $recOff, 4)
    if ($tag -eq 'name') {
      $nameOff = [int64](& $readU32 ($recOff + 8))
      $nameLen = [int64](& $readU32 ($recOff + 12))
      break
    }
  }
  if ($nameOff -lt 0 -or $nameLen -lt 6 -or ($nameOff + 6) -gt $bytes.Length -or ($nameOff + $nameLen) -gt $bytes.Length) {
    throw "missing or truncated SFNT name table in $(Split-Path -Leaf $Path)"
  }
  $count = & $readU16 ($nameOff + 2)
  $strOff = & $readU16 ($nameOff + 4)
  $versions = @()
  for ($i = 0; $i -lt $count; $i++) {
    $recOff = $nameOff + 6 + ($i * 12)
    if (($recOff + 12) -gt ($nameOff + $nameLen)) {
      throw "truncated name record in $(Split-Path -Leaf $Path)"
    }
    $platformId = & $readU16 $recOff
    $nid = & $readU16 ($recOff + 6)
    if ($nid -ne 5) { continue }
    $length = & $readU16 ($recOff + 8)
    $offset = & $readU16 ($recOff + 10)
    $start = $nameOff + $strOff + $offset
    if (($start + $length) -gt ($nameOff + $nameLen)) {
      throw "truncated name string in $(Split-Path -Leaf $Path)"
    }
    $enc = if ($platformId -eq 0 -or $platformId -eq 3) {
      [System.Text.Encoding]::BigEndianUnicode
    } else {
      [System.Text.Encoding]::GetEncoding('ISO-8859-1')
    }
    $versions += $enc.GetString($bytes, $start, $length).Trim()
  }
  return $versions
}

$archivePath = ''
if (-not [string]::IsNullOrWhiteSpace($Archive)) {
  if (-not (Test-Path -LiteralPath $Archive)) {
    throw "archive not found: $Archive"
  }
  $archivePath = (Resolve-Path -LiteralPath $Archive).Path
  Assert-FileSha256 $archivePath $LiberationSha256
} else {
  if ([string]::IsNullOrWhiteSpace($CacheDir)) {
    if ($env:CURVEBOOK_FONT_CACHE_DIR) {
      $CacheDir = $env:CURVEBOOK_FONT_CACHE_DIR
    } else {
      $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
      $CacheDir = Join-Path $targetDir 'export-fonts-cache'
    }
  }
  New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
  $archivePath = Join-Path $CacheDir $LiberationArchive
  $needDownload = $true
  if (Test-Path -LiteralPath $archivePath) {
    $existing = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($existing -eq $LiberationSha256) {
      $needDownload = $false
    } else {
      Remove-Item -Force -LiteralPath $archivePath
    }
  }
  if ($needDownload) {
    if ($LiberationUrl -notmatch '^https://') {
      throw "refusing non-HTTPS download URL: $LiberationUrl"
    }
    [System.Net.ServicePointManager]::SecurityProtocol = [System.Net.ServicePointManager]::SecurityProtocol -bor [System.Net.SecurityProtocolType]::Tls12
    $tmpDl = Join-Path $CacheDir ".$LiberationArchive.$PID.tmp"
    try {
      Write-Output "==> downloading $LiberationArchive (Liberation Sans $LiberationVersion)"
      $downloaded = $false
      for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
          Invoke-WebRequest -Uri $LiberationUrl -OutFile $tmpDl -UseBasicParsing
          $downloaded = $true
          break
        } catch {
          if ($attempt -eq 5) { throw }
          Start-Sleep -Seconds ($attempt * 2)
        }
      }
      if (-not $downloaded) { throw "failed to download $LiberationUrl" }
      Assert-FileSha256 $tmpDl $LiberationSha256
      Move-Item -Force -LiteralPath $tmpDl -Destination $archivePath
    } finally {
      if (Test-Path -LiteralPath $tmpDl) {
        Remove-Item -Force -LiteralPath $tmpDl -ErrorAction SilentlyContinue
      }
    }
  }
}

$workDir = Join-Path ([System.IO.Path]::GetTempPath()) "curvebook-export-fonts-$([System.IO.Path]::GetRandomFileName())"
New-Item -ItemType Directory -Force -Path $workDir | Out-Null
try {
  & tar -xzf $archivePath -C $workDir
  if ($LASTEXITCODE -ne 0) {
    throw "tar failed extracting $archivePath (exit code $LASTEXITCODE)"
  }

  $srcDir = Join-Path $workDir "liberation-fonts-ttf-$LiberationVersion"
  if (-not (Test-Path -LiteralPath $srcDir)) {
    throw "expected extracted directory $srcDir not found in $archivePath"
  }

  $licenseFile = Join-Path $srcDir 'LICENSE'
  if (-not (Test-Path -LiteralPath $licenseFile)) {
    throw "missing LICENSE file in $archivePath"
  }
  $licenseText = Get-Content -Raw -LiteralPath $licenseFile
  if ($licenseText -match 'GNU GENERAL PUBLIC LICENSE') {
    throw 'rejecting GPL-licensed Liberation archive (Liberation 1.x is forbidden; require SIL OFL 1.1)'
  }
  if ($licenseText -notmatch 'SIL OPEN FONT LICENSE Version 1\.1') {
    throw "LICENSE in $archivePath does not declare SIL Open Font License Version 1.1"
  }

  $faces = @(
    'LiberationSans-Regular.ttf',
    'LiberationSans-Bold.ttf',
    'LiberationSans-Italic.ttf',
    'LiberationSans-BoldItalic.ttf'
  )
  foreach ($face in $faces) {
    $ttf = Join-Path $srcDir $face
    if (-not (Test-Path -LiteralPath $ttf)) {
      throw "missing required export face $face in $srcDir"
    }
    $versions = @(Get-SfntNameVersions $ttf)
    if ($versions.Count -eq 0) {
      throw "$face has no SFNT nameID=5 version string"
    }
    foreach ($v in $versions) {
      if ($v -match '^(?:Version\s+)?1\.') {
        throw "rejecting $face with Liberation 1.x version string: $v"
      }
    }
    if (-not ($versions | Where-Object { $_ -match '^(?:Version\s+)?2\.' })) {
      throw "$face does not report SFNT version 2.x (got: $($versions -join ', '))"
    }
  }

  $destFontDir = Join-Path $StageDir 'fonts\LiberationSans'
  New-Item -ItemType Directory -Force -Path $destFontDir | Out-Null
  foreach ($face in $faces) {
    Copy-Item -Force -LiteralPath (Join-Path $srcDir $face) -Destination (Join-Path $destFontDir $face)
  }
  Copy-Item -Force -LiteralPath $licenseFile -Destination (Join-Path $destFontDir 'OFL.txt')

  $manifestPath = Join-Path $StageDir 'fonts\manifest.txt'
  $existingLines = @()
  if (Test-Path -LiteralPath $manifestPath) {
    $existingLines = @(Get-Content -LiteralPath $manifestPath | Where-Object { $_ -notmatch '^export LiberationSans/' -and $_.Trim() -ne '' })
  }
  $exportLines = $faces | ForEach-Object { "export LiberationSans/$_" }
  $allLines = @($existingLines) + @($exportLines)
  $manifestContent = ($allLines -join "`n") + "`n"
  $tmpManifest = Join-Path (Split-Path -Parent $manifestPath) ".manifest.txt.$PID.tmp"
  try {
    [System.IO.File]::WriteAllText($tmpManifest, $manifestContent, [System.Text.UTF8Encoding]::new($false))
    Move-Item -Force -LiteralPath $tmpManifest -Destination $manifestPath
  } finally {
    if (Test-Path -LiteralPath $tmpManifest) {
      Remove-Item -Force -LiteralPath $tmpManifest -ErrorAction SilentlyContinue
    }
  }

  Write-Output "==> staged export fonts (Liberation Sans $LiberationVersion, SIL OFL 1.1) at $StageDir"
} finally {
  Remove-Item -Recurse -Force -LiteralPath $workDir -ErrorAction SilentlyContinue
}
