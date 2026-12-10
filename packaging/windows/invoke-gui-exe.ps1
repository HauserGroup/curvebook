<#
.SYNOPSIS
  Shared helper to invoke a Windows GUI-subsystem executable (curvebook.exe)
  synchronously with redirected stdout/stderr capture and cleanup.
#>

function Invoke-GuiExe {
  param(
    [Parameter(Mandatory = $true)] [string] $FilePath,
    [Parameter(Mandatory = $true)] [string[]] $ArgumentList,
    [Parameter(Mandatory = $true)] [string] $Label,
    [string] $ExpectedStdoutPattern = '',
    [string] $TempPrefix = 'curvebook-gui'
  )
  $id = [Guid]::NewGuid().ToString('N')
  $outFile = Join-Path ([IO.Path]::GetTempPath()) "$TempPrefix-$id.stdout.log"
  $errFile = Join-Path ([IO.Path]::GetTempPath()) "$TempPrefix-$id.stderr.log"
  $proc = $null
  try {
    Write-Output "==> $Label"
    $proc = Start-Process -FilePath $FilePath -ArgumentList $ArgumentList -Wait -PassThru -NoNewWindow `
      -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    $stdout = if (Test-Path -LiteralPath $outFile) { [string](Get-Content -LiteralPath $outFile -Raw) } else { '' }
    $stderr = if (Test-Path -LiteralPath $errFile) { [string](Get-Content -LiteralPath $errFile -Raw) } else { '' }
    if (-not [string]::IsNullOrWhiteSpace($stdout)) {
      Write-Output $stdout.TrimEnd()
    }
    if ($null -eq $proc -or $null -eq $proc.ExitCode -or $proc.ExitCode -ne 0) {
      if (-not [string]::IsNullOrWhiteSpace($stderr)) {
        Write-Output "==> $Label stderr"
        Write-Output $stderr.TrimEnd()
      }
      $code = if ($null -eq $proc -or $null -eq $proc.ExitCode) { 'unknown' } else { $proc.ExitCode }
      throw "$Label failed with exit code $code."
    }
    if (-not [string]::IsNullOrWhiteSpace($stderr)) {
      Write-Output "==> $Label stderr"
      Write-Output $stderr.TrimEnd()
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
