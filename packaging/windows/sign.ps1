<#
.SYNOPSIS
  Authenticode-sign files using whichever signing material is configured
  (PFX certificate, Azure Trusted Signing, or Certum Cloud / SimplySign via Jsign).
#>
param(
  [switch] $RequireSigning,
  [Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)]
  [string[]] $Files
)
$ErrorActionPreference = 'Stop'

function Write-Warn([string] $Message) {
  if ($env:GITHUB_ACTIONS) { Write-Output "::warning::$Message" } else { Write-Warning $Message }
}

function Find-SignTool {
  param([string] $PreferredArch = '')
  if (-not $PreferredArch -and $env:SIGNTOOL) { return $env:SIGNTOOL }
  if (-not $PreferredArch) {
    $onPath = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
  }
  $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
  $hostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
  $preferredArches = if ($PreferredArch) {
    @($PreferredArch.ToLowerInvariant())
  } elseif ($hostArch -eq 'arm64') {
    @('arm64', 'x64')
  } else {
    @('x64')
  }
  foreach ($arch in $preferredArches) {
    $found = Get-ChildItem -Path $kits -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
      Where-Object { $_.FullName -match "\\$arch\\signtool\.exe$" } |
      Sort-Object FullName -Descending | Select-Object -First 1
    if ($found) { return $found.FullName }
  }
  throw "signtool.exe not found for architectures ($($preferredArches -join ', ')) (install the Windows SDK)"
}

function Invoke-SignTool([string[]] $Arguments) {
  & $script:SignTool @Arguments
  if ($LASTEXITCODE -ne 0) { throw "signtool $($Arguments[0]) failed with exit code $LASTEXITCODE" }
}

function Resolve-CertumTotpSeed([string] $Raw) {
  $trimmed = $Raw.Trim()
  if ($trimmed -match '^otpauth://') {
    $uri = [System.Uri]$trimmed
    $query = $uri.Query.TrimStart('?')
    $secret = $null
    foreach ($pair in ($query -split '&')) {
      $kv = $pair -split '=', 2
      if ($kv.Count -eq 2 -and $kv[0].Equals('secret', [System.StringComparison]::OrdinalIgnoreCase)) {
        $secret = [System.Uri]::UnescapeDataString($kv[1])
        break
      }
    }
    if ([string]::IsNullOrWhiteSpace($secret)) {
      throw 'CERTUM_TOTP_SECRET otpauth:// URI does not contain a secret= parameter'
    }
    $trimmed = $secret
  }
  $normalized = ($trimmed -replace '[\s-]', '').ToUpperInvariant()
  if ([string]::IsNullOrWhiteSpace($normalized) -or $normalized -notmatch '^[A-Z2-7]+=*$') {
    throw 'CERTUM_TOTP_SECRET must be a valid Base32 TOTP seed or otpauth:// URI'
  }
  return $normalized
}

function Assert-AuthenticodeSigned([string[]] $TargetFiles) {
  Invoke-SignTool (@('verify', '/pa', '/v') + $TargetFiles)
  foreach ($file in $TargetFiles) {
    $sig = Get-AuthenticodeSignature -LiteralPath $file
    if ($sig.Status -ne 'Valid') {
      throw "Get-AuthenticodeSignature failed for ${file}: Status=$($sig.Status) ($($sig.StatusMessage))"
    }
    if ($null -eq $sig.TimeStamperCertificate) {
      throw "Signed file lacks an RFC 3161 timestamp counter-signature: $file"
    }
    Write-Output "Verified Authenticode signature on ${file}: Subject=$($sig.SignerCertificate.Subject); Timestamp=$($sig.TimeStamperCertificate.Subject)"
  }
}

$Files = $Files | ForEach-Object { (Resolve-Path $_).Path }
$haveCert = -not [string]::IsNullOrWhiteSpace($env:WINDOWS_CERTIFICATE)
$azureVars = 'AZURE_TENANT_ID', 'AZURE_CLIENT_ID', 'AZURE_CLIENT_SECRET', 'AZURE_SIGNING_ENDPOINT', 'AZURE_SIGNING_ACCOUNT', 'AZURE_CERT_PROFILE'
$haveAzure = -not ($azureVars | Where-Object { [string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($_)) })
$hasCertumEmail = -not [string]::IsNullOrWhiteSpace($env:CERTUM_EMAIL)
$hasCertumSecret = -not [string]::IsNullOrWhiteSpace($env:CERTUM_TOTP_SECRET)
$haveCertum = $hasCertumEmail -and $hasCertumSecret
if ($hasCertumEmail -xor $hasCertumSecret) {
  throw 'Partial Certum Cloud configuration: both CERTUM_EMAIL and CERTUM_TOTP_SECRET must be set'
}

$enforceSigning = $RequireSigning -or ($env:CURVEBOOK_REQUIRE_WINDOWS_SIGNING -match '^(1|true|yes)$')
if (-not $haveCert -and -not $haveAzure -and -not $haveCertum) {
  if ($enforceSigning) {
    throw "Windows signing is required (-RequireSigning / CURVEBOOK_REQUIRE_WINDOWS_SIGNING), but none of WINDOWS_CERTIFICATE, AZURE_*, or CERTUM_EMAIL/CERTUM_TOTP_SECRET signing secrets are set"
  }
  Write-Warn "Windows signing secrets not set (WINDOWS_CERTIFICATE, AZURE_*, or CERTUM_*): leaving unsigned: $($Files -join ', ')"
  exit 0
}

$script:SignTool = Find-SignTool
$common = @('sign', '/v', '/fd', 'SHA256', '/td', 'SHA256', '/d', 'CurveBook', '/du', 'https://curvebook.org')
$tmp = Join-Path ([IO.Path]::GetTempPath()) "curvebook-sign-$([IO.Path]::GetRandomFileName())"
New-Item -ItemType Directory -Path $tmp | Out-Null

$importedStore = $null
$importedCert = $null
try {
  if ($haveCert) {
    Write-Output "Signing with WINDOWS_CERTIFICATE: $($Files -join ', ')"
    $pfxBytes = [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE)
    $securePwd = $null
    try {
      if ($env:WINDOWS_CERTIFICATE_PASSWORD) {
        $securePwd = ConvertTo-SecureString -String $env:WINDOWS_CERTIFICATE_PASSWORD -AsPlainText -Force
      }
      $flags = [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::UserKeySet -bor
               [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::PersistKeySet
      $importedCert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2
      $importedCert.Import($pfxBytes, $securePwd, $flags)
    }
    finally {
      [Array]::Clear($pfxBytes, 0, $pfxBytes.Length)
      if ($null -ne $securePwd) { $securePwd.Dispose() }
    }
    $importedStore = New-Object System.Security.Cryptography.X509Certificates.X509Store('My', 'CurrentUser')
    $importedStore.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
    $importedStore.Add($importedCert)
    $ts = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }
    Invoke-SignTool ($common + @('/tr', $ts, '/sha1', $importedCert.Thumbprint) + $Files)
  }
  elseif ($haveAzure) {
    Write-Output "Signing with Azure Trusted Signing ($env:AZURE_SIGNING_ACCOUNT / $env:AZURE_CERT_PROFILE): $($Files -join ', ')"
    $trustedSigningVersion = '1.0.95'
    $trustedSigningSha256 = '3bfcf1e0a3cb42af1692f0a8ed45c15de070c2de86f28a59b2795d904d8a920f'
    $pkg = Join-Path $tmp 'trusted-signing.zip'
    $uri = "https://api.nuget.org/v3-flatcontainer/microsoft.trusted.signing.client/$trustedSigningVersion/microsoft.trusted.signing.client.$trustedSigningVersion.nupkg"
    Invoke-WebRequest -Uri $uri -OutFile $pkg
    $actualHash = (Get-FileHash -Path $pkg -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $trustedSigningSha256) {
      throw "Microsoft.Trusted.Signing.Client $trustedSigningVersion checksum mismatch"
    }
    Expand-Archive -Path $pkg -DestinationPath (Join-Path $tmp 'client') -Force
    $allDlibs = @(Get-ChildItem -Path (Join-Path $tmp 'client') -Recurse -Filter Azure.CodeSigning.Dlib.dll)
    $signToolArch = if ($script:SignTool -match '\\arm64\\signtool\.exe$') { 'arm64' } else { 'x64' }
    $dlib = $allDlibs | Where-Object { $_.FullName -match "\\$signToolArch\\" } | Select-Object -First 1
    if (-not $dlib -and $signToolArch -eq 'arm64') {
      # HV-029: if the NuGet package only ships x64 Azure.CodeSigning.Dlib.dll, pair it with x64 signtool.exe
      # rather than loading an x64 DLL into an ARM64 signtool.exe process (ERROR_BAD_EXE_FORMAT).
      $dlib = $allDlibs | Where-Object { $_.FullName -match '\\x64\\' } | Select-Object -First 1
      if ($dlib) {
        $script:SignTool = Find-SignTool -PreferredArch 'x64'
      }
    }
    if (-not $dlib) { throw "Azure.CodeSigning.Dlib.dll ($signToolArch) not found in Microsoft.Trusted.Signing.Client" }
    $metadata = Join-Path $tmp 'metadata.json'
    @{
      Endpoint               = $env:AZURE_SIGNING_ENDPOINT
      CodeSigningAccountName = $env:AZURE_SIGNING_ACCOUNT
      CertificateProfileName = $env:AZURE_CERT_PROFILE
    } | ConvertTo-Json | Set-Content -Path $metadata -Encoding utf8
    $ts = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { 'http://timestamp.acs.microsoft.com' }
    Invoke-SignTool ($common + @('/tr', $ts, '/dlib', $dlib.FullName, '/dmdf', $metadata) + $Files)
  }
  else {
    Write-Output "Signing with Certum Code Signing in the Cloud (Jsign CERTUMCLOUD): $($Files -join ', ')"
    $java = Get-Command java -ErrorAction SilentlyContinue
    if (-not $java) { throw 'java not found on PATH (required for Certum Cloud signing via Jsign)' }
    $jsignJar = $env:JSIGN_JAR
    if ([string]::IsNullOrWhiteSpace($jsignJar) -or -not (Test-Path -LiteralPath $jsignJar)) {
      throw "JSIGN_JAR is not set or does not exist ('$jsignJar'); required for Certum Cloud signing"
    }
    $seed = Resolve-CertumTotpSeed $env:CERTUM_TOTP_SECRET
    $certumEmail = $env:CERTUM_EMAIL.Trim()
    $storePassValue = "$certumEmail|$seed"
    if ($env:GITHUB_ACTIONS) {
      # Mask derived forms too: GitHub only masks the raw secret (e.g. a full otpauth:// URI),
      # not the extracted Base32 seed or combined email|seed string (CB-623).
      Write-Output "::add-mask::$seed"
      Write-Output "::add-mask::$storePassValue"
    }
    $cacheDir = if (-not [string]::IsNullOrWhiteSpace($env:CURVEBOOK_JSIGN_CACHE_DIR)) {
      $env:CURVEBOOK_JSIGN_CACHE_DIR
    } else {
      Join-Path $tmp 'jsign-cache'
    }
    New-Item -ItemType Directory -Force -Path $cacheDir | Out-Null
    $ts = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { 'http://time.certum.pl,http://timestamp.digicert.com' }
    $jsignArgs = @(
      "-Djsign.cachedir=$cacheDir",
      '-jar', $jsignJar,
      '--storetype', 'CERTUMCLOUD',
      '--storepass', 'env:CURVEBOOK_JSIGN_STOREPASS',
      '--alg', 'SHA-256',
      '--tsaurl', $ts,
      '--tsmode', 'RFC3161',
      '--tsretries', '3',
      '--tsretrywait', '5',
      '--name', 'CurveBook',
      '--url', 'https://curvebook.org',
      '--verbose'
    )
    if (-not [string]::IsNullOrWhiteSpace($env:CERTUM_CARD)) {
      $jsignArgs += @('--keystore', $env:CERTUM_CARD.Trim())
    }
    if (-not [string]::IsNullOrWhiteSpace($env:CERTUM_ALIAS)) {
      $jsignArgs += @('--alias', $env:CERTUM_ALIAS.Trim())
    }
    $jsignArgs += $Files

    $prevStorePass = [Environment]::GetEnvironmentVariable('CURVEBOOK_JSIGN_STOREPASS')
    try {
      # Pass email|seed strictly through an environment variable so secrets never appear in argv.
      [Environment]::SetEnvironmentVariable('CURVEBOOK_JSIGN_STOREPASS', $storePassValue)
      $signed = $false
      for ($attempt = 1; $attempt -le 2; $attempt++) {
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
          $output = & $java.Source @jsignArgs 2>&1
          $exitCode = $LASTEXITCODE
        }
        finally {
          $ErrorActionPreference = $prevEap
        }
        foreach ($line in $output) { Write-Output "$line" }
        if ($exitCode -eq 0) {
          $signed = $true
          break
        }
        $joined = ($output | ForEach-Object { "$_" }) -join "`n"
        if ($attempt -eq 1 -and $joined -match 'already been used|authentication failed') {
          $epoch = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
          $waitSec = [int](30 - ($epoch % 30)) + 2
          Write-Output "Certum one-time password slot may have already been consumed; waiting ${waitSec}s for the next 30s TOTP window and retrying once..."
          Start-Sleep -Seconds $waitSec
          continue
        }
        throw "jsign CERTUMCLOUD signing failed with exit code $exitCode"
      }
      if (-not $signed) {
        throw 'jsign CERTUMCLOUD signing did not complete'
      }
    }
    finally {
      [Environment]::SetEnvironmentVariable('CURVEBOOK_JSIGN_STOREPASS', $prevStorePass)
    }
  }
  Assert-AuthenticodeSigned $Files
}
finally {
  if ($null -ne $importedStore -and $null -ne $importedCert) {
    try { $importedStore.Remove($importedCert) } catch {}
  }
  if ($null -ne $importedCert) {
    try {
      $rsaKey = [System.Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($importedCert)
      if ($rsaKey -is [System.Security.Cryptography.RSACng]) {
        $rsaKey.Key.Delete()
      } elseif ($rsaKey -is [System.Security.Cryptography.RSACryptoServiceProvider]) {
        $rsaKey.PersistKeyInCsp = $false
        $rsaKey.Clear()
      }
      if ($null -ne $rsaKey) { $rsaKey.Dispose() }
    } catch {}
    try {
      $ecdsaKey = [System.Security.Cryptography.X509Certificates.ECDsaCertificateExtensions]::GetECDsaPrivateKey($importedCert)
      if ($ecdsaKey -is [System.Security.Cryptography.ECDsaCng]) {
        $ecdsaKey.Key.Delete()
      }
      if ($null -ne $ecdsaKey) { $ecdsaKey.Dispose() }
    } catch {}
  }
  if ($null -ne $importedStore) { $importedStore.Dispose() }
  if ($null -ne $importedCert) { $importedCert.Dispose() }
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
