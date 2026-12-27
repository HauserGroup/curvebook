<#
.SYNOPSIS
  Zero-secret contract tests for packaging/windows/package.ps1 and packaging/windows/sign.ps1.
.DESCRIPTION
  1. Uses PowerShell's built-in AST parser to verify packaging/windows/package.ps1 parses cleanly,
     ships a single dual-scope MSI, and runs check-install-policy.ps1 against $Msi strictly before
     sign.ps1 signs $Msi. Also verifies sign.ps1 and check-install-policy.ps1 parse cleanly.
  2. Exercises packaging/windows/sign.ps1 fail-closed contracts without real signing credentials:
     - Refuses missing credentials when -RequireSigning or CURVEBOOK_REQUIRE_WINDOWS_SIGNING=1 is set.
     - Refuses partial Azure configuration when signing is required.
     - Refuses partial Certum configuration (either CERTUM_EMAIL or CERTUM_TOTP_SECRET alone).
     - Preserves owned sentinel bytes untouched in optional unsigned mode.
#>
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Assert-ParsesCleanly([string] $Path) {
  $tokens = $null
  $errors = $null
  $ast = [Management.Automation.Language.Parser]::ParseFile($Path, [ref]$tokens, [ref]$errors)
  if (@($errors).Count -gt 0) {
    $detail = ($errors | ForEach-Object { "$($_.Extent.StartLineNumber): $($_.Message)" }) -join '; '
    throw "PowerShell parse failed for ${Path}: $detail"
  }
  return $ast
}

$packageScript = Join-Path $PSScriptRoot 'package.ps1'
$signScript = Join-Path $PSScriptRoot 'sign.ps1'
$policyScript = Join-Path $PSScriptRoot 'check-install-policy.ps1'

$ast = Assert-ParsesCleanly $packageScript
[void](Assert-ParsesCleanly $signScript)
[void](Assert-ParsesCleanly $policyScript)

if ($ast.Extent.Text -match 'windows-user|UserMsi') {
  throw 'CurveBook ships one dual-scope MSI; there must not be a separate per-user installer target.'
}

$commands = @($ast.FindAll({ param($node) $node -is [Management.Automation.Language.CommandAst] }, $true))

$checks = @($commands | Where-Object {
  $_.InvocationOperator.ToString() -eq 'Ampersand' -and
    @($_.CommandElements | Where-Object { $_.Extent.Text -match 'check-install-policy\.ps1' }).Count -gt 0
})
if ($checks.Count -ne 1) {
  throw "Expected exactly one check-install-policy.ps1 invocation in package.ps1, found $($checks.Count)."
}
$checkElements = $checks[0].CommandElements
$msiParamIndex = 0
while ($msiParamIndex -lt $checkElements.Count -and $checkElements[$msiParamIndex].Extent.Text -ne '-MsiPath') {
  $msiParamIndex++
}
if ($msiParamIndex + 1 -ge $checkElements.Count -or $checkElements[$msiParamIndex + 1].Extent.Text -ne '$Msi') {
  throw 'check-install-policy.ps1 must inspect the MSI being packaged (-MsiPath $Msi).'
}

$msiSigns = @($commands | Where-Object {
  $_.InvocationOperator.ToString() -eq 'Ampersand' -and
    @($_.CommandElements | Where-Object { $_.Extent.Text -match 'sign\.ps1' }).Count -gt 0 -and
    $_.CommandElements[-1].Extent.Text -eq '$Msi'
})
if ($msiSigns.Count -ne 1) {
  throw "Expected sign.ps1 to sign `$Msi exactly once in package.ps1, found $($msiSigns.Count)."
}
if ($checks[0].Extent.StartOffset -ge $msiSigns[0].Extent.StartOffset) {
  throw 'package.ps1 must run check-install-policy.ps1 strictly before sign.ps1 signs $Msi.'
}
Write-Output 'PASS: AST contract (package.ps1 runs check-install-policy.ps1 on $Msi strictly before sign.ps1)'

# ---- sign.ps1 zero-secret fail-closed contract tests ----

$signingEnvVars = @(
  'WINDOWS_CERTIFICATE',
  'WINDOWS_CERTIFICATE_PASSWORD',
  'AZURE_TENANT_ID',
  'AZURE_CLIENT_ID',
  'AZURE_CLIENT_SECRET',
  'AZURE_SIGNING_ENDPOINT',
  'AZURE_SIGNING_ACCOUNT',
  'AZURE_CERT_PROFILE',
  'CERTUM_EMAIL',
  'CERTUM_TOTP_SECRET',
  'CERTUM_CARD',
  'CERTUM_ALIAS',
  'CURVEBOOK_JSIGN_STOREPASS',
  'CURVEBOOK_REQUIRE_WINDOWS_SIGNING',
  'GITHUB_ACTIONS'
)

$savedEnv = @{}
foreach ($varName in $signingEnvVars) {
  $savedEnv[$varName] = [Environment]::GetEnvironmentVariable($varName)
}

function Clear-SigningEnv {
  foreach ($varName in $signingEnvVars) {
    [Environment]::SetEnvironmentVariable($varName, $null)
  }
}

$shell = (Get-Process -Id $PID).Path
function Invoke-SignScript([string[]] $Arguments) {
  $prevEap = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try {
    $output = & $shell -NoProfile -ExecutionPolicy Bypass -File $signScript @Arguments 2>&1
    $exitCode = $LASTEXITCODE
  }
  finally {
    $ErrorActionPreference = $prevEap
  }
  return @{
    ExitCode = $exitCode
    Output   = ($output | ForEach-Object { "$_" }) -join "`n"
  }
}

$tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("curvebook-sign-contract-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmpDir | Out-Null
try {
  $sentinel = Join-Path $tmpDir 'sentinel-unsigned.exe'
  [IO.File]::WriteAllText($sentinel, 'non-executable sentinel fixture for sign.ps1 contract tests')
  $sentinelHashBefore = (Get-FileHash -LiteralPath $sentinel -Algorithm SHA256).Hash

  # 1. Missing secrets + -RequireSigning must fail closed.
  Clear-SigningEnv
  $res = Invoke-SignScript @('-RequireSigning', $sentinel)
  if ($res.ExitCode -eq 0 -or $res.Output -notmatch 'Windows signing is required') {
    throw "Expected -RequireSigning without secrets to fail closed; exit=$($res.ExitCode), output=$($res.Output)"
  }

  # 2. Missing secrets + CURVEBOOK_REQUIRE_WINDOWS_SIGNING=1 must fail closed.
  Clear-SigningEnv
  [Environment]::SetEnvironmentVariable('CURVEBOOK_REQUIRE_WINDOWS_SIGNING', '1')
  $res = Invoke-SignScript @($sentinel)
  if ($res.ExitCode -eq 0 -or $res.Output -notmatch 'Windows signing is required') {
    throw "Expected CURVEBOOK_REQUIRE_WINDOWS_SIGNING=1 without secrets to fail closed; exit=$($res.ExitCode), output=$($res.Output)"
  }

  # 3. Partial Azure configuration + -RequireSigning must fail closed.
  Clear-SigningEnv
  [Environment]::SetEnvironmentVariable('AZURE_CLIENT_SECRET', 'example-placeholder-secret')
  $res = Invoke-SignScript @('-RequireSigning', $sentinel)
  if ($res.ExitCode -eq 0 -or $res.Output -notmatch 'Windows signing is required') {
    throw "Expected partial Azure configuration to fail closed; exit=$($res.ExitCode), output=$($res.Output)"
  }

  # 4. Partial Certum configuration must fail closed even without -RequireSigning.
  Clear-SigningEnv
  [Environment]::SetEnvironmentVariable('CERTUM_EMAIL', 'example@example.invalid')
  $res = Invoke-SignScript @($sentinel)
  if ($res.ExitCode -eq 0 -or $res.Output -notmatch 'Partial Certum Cloud configuration') {
    throw "Expected CERTUM_EMAIL without CERTUM_TOTP_SECRET to fail closed; exit=$($res.ExitCode), output=$($res.Output)"
  }

  Clear-SigningEnv
  [Environment]::SetEnvironmentVariable('CERTUM_TOTP_SECRET', 'example-placeholder-secret')
  $res = Invoke-SignScript @($sentinel)
  if ($res.ExitCode -eq 0 -or $res.Output -notmatch 'Partial Certum Cloud configuration') {
    throw "Expected CERTUM_TOTP_SECRET without CERTUM_EMAIL to fail closed; exit=$($res.ExitCode), output=$($res.Output)"
  }

  # 5. Optional mode without secrets exits 0 and preserves sentinel bytes.
  Clear-SigningEnv
  $res = Invoke-SignScript @($sentinel)
  if ($res.ExitCode -ne 0) {
    throw "Expected optional unsigned mode to exit 0; exit=$($res.ExitCode), output=$($res.Output)"
  }
  $sentinelHashAfter = (Get-FileHash -LiteralPath $sentinel -Algorithm SHA256).Hash
  if ($sentinelHashAfter -cne $sentinelHashBefore) {
    throw 'sign.ps1 modified sentinel bytes without signing credentials.'
  }

  Write-Output 'PASS: sign.ps1 zero-secret fail-closed and optional-unsigned contracts'
}
finally {
  foreach ($varName in $signingEnvVars) {
    [Environment]::SetEnvironmentVariable($varName, $savedEnv[$varName])
  }
  Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
