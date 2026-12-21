<#
.SYNOPSIS
  Check the compiled installation policy without installing any product.
.DESCRIPTION
  Uses Windows Installer's safe session (OpenPackage option 1). Only property-setting custom
  actions are exercised. No AppSearch, install, repair, removal or file-writing action runs.
#>
param([Parameter(Mandatory = $true)] [string] $MsiPath)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$policy = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'install-policy.json') | ConvertFrom-Json
function Read-Rows($Database, [string] $Sql, [int] $Columns) {
  $view = $Database.OpenView($Sql)
  try {
    [void]$view.Execute()
    while ($null -ne ($record = $view.Fetch())) {
      try {
        $values = @(for ($i = 1; $i -le $Columns; $i++) {
          $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @($i))
        })
        ,$values
      } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($record) }
    }
  } finally {
    [void]$view.Close()
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
  }
}
function Set-SessionProperty($Session, [string] $Name, [string] $Value) {
  [void]$Session.GetType().InvokeMember('Property', 'SetProperty', $null, $Session, @($Name, $Value))
}
function Get-SessionProperty($Session, [string] $Name) {
  $Session.GetType().InvokeMember('Property', 'GetProperty', $null, $Session, @($Name))
}
function Get-PackageTemplate($Database) {
  $summary = $Database.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $Database, @(0))
  try { [string]$summary.GetType().InvokeMember('Property', 'GetProperty', $null, $summary, @(7)) }
  finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($summary) }
}
$installer = $null; $database = $null; $session = $null
try {
  $installer = New-Object -ComObject WindowsInstaller.Installer
  $file = (Resolve-Path -LiteralPath $MsiPath).Path
  $database = $installer.OpenDatabase($file, 0)
  $session = $installer.OpenPackage($file, 1)
  $properties = @{}
  foreach ($row in (Read-Rows $database 'SELECT `Property`, `Value` FROM `Property`' 2)) { $properties[$row[0]] = $row[1] }
  $secureProperties = @($properties['SecureCustomProperties'] -split ';')
  if ('INSTALLFOLDER' -notin $secureProperties) {
    throw 'The selected installation folder must survive elevation (secure INSTALLFOLDER).'
  }
  if ($properties['ALLUSERS'] -ne '2' -or $properties['MSIINSTALLPERUSER'] -ne '1') {
    throw 'Policy regression: new packages must default to the per-user dual-scope context.'
  }
  if ($properties['UpgradeCode'].Trim('{}') -ne $policy.upgradeCode) { throw 'The existing upgrade identity must not change.' }
  if ($properties['UpgradeCode'].Trim('{}') -eq 'CC9EF573-33E0-4208-BE7A-690B34A5A4C9') {
    throw 'CurveBook must use a fresh UpgradeCode separate from LumenCraft.'
  }
  $components = @{}
  foreach ($row in (Read-Rows $database 'SELECT `Component`, `ComponentId` FROM `Component`' 2)) {
    $components[$row[0]] = $row[1].Trim('{}')
  }
  foreach ($entry in $policy.componentGuids.PSObject.Properties) {
    if (-not $components.ContainsKey($entry.Name) -or $components[$entry.Name] -ne $entry.Value) {
      throw "Component '$($entry.Name)' GUID must match pinned policy value '$($entry.Value)'."
    }
    if ($components[$entry.Name] -in @('039825BB-45BE-41D1-BBAF-8D25A4125026', '512791E8-A25F-40EC-82B4-500A4EE18F8F')) {
      throw "Component '$($entry.Name)' must use a fresh GUID separate from LumenCraft."
    }
  }
  $directories = @{}
  foreach ($row in (Read-Rows $database 'SELECT `Directory`, `Directory_Parent`, `DefaultDir` FROM `Directory`' 3)) {
    $directories[$row[0]] = @($row[1], $row[2])
  }
  $installLongName = ($directories['INSTALLFOLDER'][1] -split '\|')[-1]
  if ($installLongName -ne $policy.name) {
    throw "Expected INSTALLFOLDER directory name '$($policy.name)', got '$($directories['INSTALLFOLDER'][1])'."
  }
  $programs = $directories['INSTALLFOLDER'][0]
  if ($programs -eq 'ProgramFiles6432Folder') { $programs = $directories[$programs][0] }
  if ($programs -notin 'ProgramFilesFolder', 'ProgramFiles64Folder') {
    throw 'Use Windows Installer native folder redirection directly under ProgramFiles, not a hard-coded profile path.'
  }
  $guards = @(Read-Rows $database 'SELECT `Condition`, `Description` FROM `LaunchCondition`' 2 |
    Where-Object { $_[0] -match 'CURVEBOOK_(USER|MACHINE)_DIR' })
  if ($guards.Count -ne 2) { throw 'Expected both duplicate-installation guards.' }
  $cases = 0
  foreach ($scope in @('', '2', '1')) {
    foreach ($user in @('', 'D:\Existing user app')) {
      foreach ($machine in @('', 'E:\Existing machine app')) {
        foreach ($installed in @('', '1')) {
          Set-SessionProperty $session 'ALLUSERS' $scope
          Set-SessionProperty $session 'Installed' $installed
          Set-SessionProperty $session 'CURVEBOOK_USER_DIR' $user
          Set-SessionProperty $session 'CURVEBOOK_MACHINE_DIR' $machine
          $allowed = $true
          foreach ($guard in $guards) {
            $value = $session.EvaluateCondition($guard[0])
            if ($value -notin 0, 1) { throw 'Invalid duplicate guard.' }
            if ($value -eq 0) { $allowed = $false }
          }
          $opposite = if ($scope -eq '1') { $user } else { $machine }
          $expected = [bool]$installed -or -not [bool]$opposite
          if ($allowed -ne $expected) { throw "Scope regression: ALLUSERS='$scope', user=$([bool]$user), machine=$([bool]$machine), maintenance=$([bool]$installed)." }
          $cases++
        }
      }
    }
  }
  Set-SessionProperty $session 'Installed' ''
  $restoreConditions = @{}
  foreach ($actionName in @('CurveBookRestoreMachineFolder', 'CurveBookRestoreUserFolder')) {
    $row = @(Read-Rows $database ('SELECT `Condition` FROM `InstallExecuteSequence` WHERE `Action` = ''{0}''' -f $actionName) 1)[0]
    $restoreConditions[$actionName] = $row[0]
  }
  foreach ($scope in @('', '2', '1')) {
    foreach ($explicit in @('', 'F:\Chosen exact app')) {
      Set-SessionProperty $session 'ALLUSERS' $scope
      Set-SessionProperty $session 'INSTALLFOLDER' $explicit
      Set-SessionProperty $session 'CURVEBOOK_USER_DIR' 'D:\Existing user app'
      Set-SessionProperty $session 'CURVEBOOK_MACHINE_DIR' 'E:\Existing machine app'
      $action = if ($scope -eq '1') { 'CurveBookRestoreMachineFolder' } else { 'CurveBookRestoreUserFolder' }
      $selected = $session.EvaluateCondition($restoreConditions[$action]) -eq 1
      if ($selected -eq [bool]$explicit) { throw "$action must run only when no folder was supplied." }
      if ($selected -and $session.DoAction($action) -ne 1) { throw 'Remembered-folder property action failed.' }
      $expected = if ($explicit) { $explicit } elseif ($scope -eq '1') { 'E:\Existing machine app' } else { 'D:\Existing user app' }
      if ((Get-SessionProperty $session 'INSTALLFOLDER') -ne $expected) { throw 'Custom or remembered folder was not preserved.' }
    }
  }
  $ui = @{}
  foreach ($row in (Read-Rows $database 'SELECT `Action`, `Sequence` FROM `InstallUISequence`' 2)) { $ui[$row[0]] = [int]$row[1] }
  if (-not ($ui['AppSearch'] -lt $ui['CurveBookPreferMachineScope'] -and
      $ui['CurveBookPreferMachineScope'] -lt $ui['CurveBookScopeDlg'] -and
      $ui['CurveBookScopeDlg'] -lt $ui['FindRelatedProducts'] -and
      $ui['FindRelatedProducts'] -lt $ui['LaunchConditions'] -and
      $ui['CurveBookScopeDlg'] -lt $ui['CurveBookRestoreUserFolder'] -and $ui['CurveBookRestoreUserFolder'] -lt $ui['CostInitialize'] -and
      $ui['CurveBookScopeDlg'] -lt $ui['CurveBookRestoreMachineFolder'] -and $ui['CurveBookRestoreMachineFolder'] -lt $ui['CostInitialize'])) {
    throw 'Scope must be chosen after AppSearch and before FindRelatedProducts, launch checks and costing.'
  }
  $defaults = @(Read-Rows $database 'SELECT `Action`, `Sequence`, `Condition` FROM `InstallUISequence`' 3 | Where-Object { $_[0] -like 'CurveBookDefault*' })
  if ($defaults.Count -lt 2) { throw 'The wizard must set the new-install folder after the scope page.' }
  foreach ($row in $defaults) {
    if (-not ($ui['CurveBookScopeDlg'] -lt [int]$row[1] -and [int]$row[1] -lt $ui['CostInitialize'])) { throw "$($row[0]) must run after the scope page and before costing." }
  }
  if (@(Read-Rows $database 'SELECT `Action` FROM `InstallExecuteSequence`' 1 | Where-Object { $_[0] -like 'CurveBookDefault*' }).Count) {
    throw 'Silent installs must not use the wizard-only default folder actions.'
  }
  if ((Get-PackageTemplate $database) -match '^Intel(;|$)') {
    throw '32-bit x86 MSI packages are no longer supported (R0.28).'
  }
  $machineRoot = if ($env:ProgramW6432) { $env:ProgramW6432 } else { $env:ProgramFiles }
  $machineFolder = (Join-Path $machineRoot $policy.name) + '\'
  Set-SessionProperty $session 'Installed' ''
  foreach ($scope in @('1', '')) {
    Set-SessionProperty $session 'ALLUSERS' $scope
    Set-SessionProperty $session 'INSTALLFOLDER' ''
    Set-SessionProperty $session 'CURVEBOOK_MACHINE_DIR' ''
    Set-SessionProperty $session 'CURVEBOOK_USER_DIR' ''
    foreach ($row in @($defaults | Sort-Object { [int]$_[1] })) {
      if ($session.EvaluateCondition($row[2]) -eq 1 -and $session.DoAction($row[0]) -ne 1) { throw "$($row[0]) failed." }
    }
    $folder = Get-SessionProperty $session 'INSTALLFOLDER'
    $wanted = if ($scope -eq '1') { $machineFolder } else { (Join-Path $env:LOCALAPPDATA "Programs\$($policy.name)") + '\' }
    if ($folder -ine $wanted) { throw "Wizard default folder for ALLUSERS='$scope' is '$folder', expected '$wanted'." }
  }
  if ($env:ProgramW6432 -and $env:ProgramFiles) {
    $savedProgramW6432 = $env:ProgramW6432
    try {
      $env:ProgramW6432 = $null
      Set-SessionProperty $session 'ALLUSERS' '1'
      Set-SessionProperty $session 'INSTALLFOLDER' ''
      Set-SessionProperty $session 'CURVEBOOK_MACHINE_DIR' ''
      Set-SessionProperty $session 'CURVEBOOK_USER_DIR' ''
      foreach ($row in @($defaults | Sort-Object { [int]$_[1] })) {
        if ($session.EvaluateCondition($row[2]) -eq 1 -and $session.DoAction($row[0]) -ne 1) { throw "$($row[0]) fallback failed." }
      }
      $fallbackFolder = Get-SessionProperty $session 'INSTALLFOLDER'
      $expectedFallback = (Join-Path $env:ProgramFiles $policy.name) + '\'
      if ($fallbackFolder -ine $expectedFallback) {
        throw "Wizard fallback machine folder is '$fallbackFolder', expected '$expectedFallback'."
      }
    } finally {
      $env:ProgramW6432 = $savedProgramW6432
    }
  }
  $execute = @{}
  foreach ($row in (Read-Rows $database 'SELECT `Action`, `Sequence` FROM `InstallExecuteSequence`' 2)) { $execute[$row[0]] = [int]$row[1] }
  foreach ($action in @('CurveBookRestoreUserFolder', 'CurveBookRestoreMachineFolder')) {
    if (-not ($execute.ContainsKey($action) -and $execute['AppSearch'] -lt $execute[$action] -and $execute[$action] -lt $execute['CostInitialize'])) {
      throw "Silent updates must run $action after AppSearch and before directory costing."
    }
  }
  foreach ($resolver in @('CurveBookUFromLegacyExe', 'CurveBookMFromLegacyExe')) {
    if (-not ($execute.ContainsKey($resolver) -and $execute['AppSearch'] -lt $execute[$resolver] -and $execute[$resolver] -lt $execute['LaunchConditions'])) {
      throw "Silent updates must run $resolver after AppSearch and before LaunchConditions."
    }
  }

  # Live CurveBookPreferMachineScope + CurveBookScopeDlg Next ControlEvent round-trip check
  # (machine -> user -> machine -> user) verifying ALLUSERS and MSIINSTALLPERUSER reset cleanly.
  $scopeEvents = @(Read-Rows $database 'SELECT `Event`, `Argument`, `Condition`, `Ordering` FROM `ControlEvent` WHERE `Dialog_` = ''CurveBookScopeDlg'' AND `Control_` = ''Next'' ORDER BY `Ordering`' 4)
  if ($scopeEvents.Count -lt 4) {
    throw 'Expected CurveBookScopeDlg Next ControlEvents to configure ALLUSERS and MSIINSTALLPERUSER.'
  }
  Set-SessionProperty $session 'Installed' ''
  Set-SessionProperty $session 'ALLUSERS' '2'
  Set-SessionProperty $session 'MSIINSTALLPERUSER' '1'
  Set-SessionProperty $session 'CURVEBOOK_SCOPE' 'user'
  Set-SessionProperty $session 'CURVEBOOK_USER_DIR' ''
  Set-SessionProperty $session 'CURVEBOOK_MACHINE_DIR' 'E:\Existing machine app'
  $preference = @(Read-Rows $database 'SELECT `Condition` FROM `InstallUISequence` WHERE `Action` = ''CurveBookPreferMachineScope''' 1)[0]
  if ($session.EvaluateCondition($preference[0]) -ne 1 -or $session.DoAction('CurveBookPreferMachineScope') -ne 1 -or
      (Get-SessionProperty $session 'CURVEBOOK_SCOPE') -ne 'machine') {
    throw 'Full-UI machine upgrades must initially select the existing machine context.'
  }
  foreach ($choice in @('machine', 'user', 'machine', 'user')) {
    Set-SessionProperty $session 'CURVEBOOK_SCOPE' $choice
    foreach ($event in $scopeEvents) {
      if ($event[0] -notmatch '^\[([^\]]+)\]$') { continue }
      $property = $Matches[1]
      $cond = $event[2]
      $matched = if ([string]::IsNullOrWhiteSpace($cond)) { $true } else { $session.EvaluateCondition($cond) -eq 1 }
      if ($matched) {
        Set-SessionProperty $session $property $(if ($event[1] -eq '{}') { '' } else { $event[1] })
      }
    }
    $allUsers = Get-SessionProperty $session 'ALLUSERS'
    $perUser = Get-SessionProperty $session 'MSIINSTALLPERUSER'
    if (($choice -eq 'machine' -and ($allUsers -ne '1' -or $perUser)) -or
        ($choice -eq 'user' -and ($allUsers -or $perUser -ne '1'))) {
      throw "Scope selector did not cleanly reset ALLUSERS/MSIINSTALLPERUSER for choice '$choice' (ALLUSERS='$allUsers', MSIINSTALLPERUSER='$perUser')."
    }
  }

  # WelcomeDlg <-> InstallDirDlg skip-license route checks (both navigation directions).
  Set-SessionProperty $session 'Installed' ''
  Set-SessionProperty $session 'PATCH' ''
  foreach ($route in @(@('WelcomeDlg', 'Next', 'InstallDirDlg'), @('InstallDirDlg', 'Back', 'WelcomeDlg'))) {
    $dialog = $route[0]; $control = $route[1]
    $routes = @(Read-Rows $database "SELECT ``Argument``, ``Condition`` FROM ``ControlEvent`` WHERE ``Dialog_`` = '$dialog' AND ``Control_`` = '$control' AND ``Event`` = 'NewDialog' ORDER BY ``Ordering``" 2)
    $destination = ''
    foreach ($event in $routes) {
      $cond = $event[1]
      $matched = if ([string]::IsNullOrWhiteSpace($cond)) {
        $true
      } else {
        $eval = $session.EvaluateCondition($cond)
        if ($eval -notin 0, 1, 2) { throw "Invalid NewDialog condition '$cond' on $dialog/$control." }
        $eval -in 1, 2
      }
      if ($matched) { $destination = $event[0] }
    }
    if ($destination -ne $route[2]) {
      throw "Skipping the licence page must work in both navigation directions ($dialog/$control -> '$destination', expected '$($route[2])')."
    }
  }

  $registry = @(Read-Rows $database 'SELECT `Root`, `Key`, `Name`, `Value` FROM `Registry`' 4)
  if (@($registry | Where-Object { $_[0] -in '1', '2' }).Count) { throw 'Registration must follow the selected context, not force HKCU or HKLM.' }
  if (@($registry | Where-Object { $_[0] -eq '0' -and $_[1] -match '^Software\\Classes(\\|$)' }).Count) {
    throw 'HKCR keys must be relative to Classes.'
  }
  foreach ($entry in $policy.registry) {
    $found = @($registry | Where-Object { $_[0] -eq $entry[0] -and $_[1] -eq $entry[1] -and $_[2] -eq $entry[2] -and $_[3] -eq $entry[3] })
    if ($found.Count -ne 1) { throw "Lost or changed registration: $($entry[1]) / $($entry[2])" }
  }
  $installDir = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\$($policy.name)" -and $_[2] -eq 'InstallDir' -and $_[3] -eq '[INSTALLFOLDER]' })
  if ($installDir.Count -ne 1) { throw 'A context-sensitive installation-folder record is required.' }
  $registeredApp = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq 'Software\RegisteredApplications' -and $_[2] -eq $policy.name -and $_[3] -eq "Software\$($policy.name)\Capabilities" })
  if ($registeredApp.Count -ne 1) { throw 'Windows Default Apps RegisteredApplications entry is required.' }
  foreach ($capName in @('ApplicationName', 'ApplicationDescription', 'ApplicationIcon')) {
    $cap = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\$($policy.name)\Capabilities" -and $_[2] -eq $capName -and -not [string]::IsNullOrWhiteSpace($_[3]) })
    if ($cap.Count -ne 1) { throw "Missing Capabilities/$capName registration." }
  }
  $capAssocs = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\$($policy.name)\Capabilities\FileAssociations" })
  if ($capAssocs.Count -lt 2) { throw 'Expected Capabilities\FileAssociations entries for Windows Default Apps.' }
  $appFriendly = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\Classes\Applications\$($policy.id).exe" -and $_[2] -eq 'FriendlyAppName' -and $_[3] -eq $policy.name })
  if ($appFriendly.Count -ne 1) { throw 'Expected Applications\curvebook.exe FriendlyAppName registration.' }
  $appOpen = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\Classes\Applications\$($policy.id).exe\shell\open\command" -and $_[2] -eq '' -and $_[3] -like '*-- "%1"' })
  if ($appOpen.Count -ne 1) { throw 'Expected Applications\curvebook.exe open command registration.' }
  $supportedTypes = @($registry | Where-Object { $_[0] -eq '-1' -and $_[1] -eq "Software\Classes\Applications\$($policy.id).exe\SupportedTypes" })
  if ($supportedTypes.Count -lt 2) { throw 'Expected Applications\curvebook.exe SupportedTypes entries.' }
  Write-Output "PASS $($policy.name): $cases scope cases, folder preservation, action sequencing, dialog routing, and registry contract. No installation performed."
} finally {
  foreach ($com in @($session, $database, $installer)) {
    if ($null -ne $com) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($com) }
  }
}
