# install_test.ps1 [-Dist <dir>] [-Shell powershell|pwsh]: packaging/install.ps1 run as a person would, on the Windows
# zip of this build (dist/nibux-<version>-<target>.zip and its .sha256). Each check says PASS or FAIL; exit 1 at the
# first FAIL. -Shell is the PowerShell that runs install.ps1: Windows PowerShell 5.1 (`powershell`, what Windows
# ships) or PowerShell 7 (`pwsh`). The user's PATH is changed and put back (on a disposable runner).
#   1. a changed archive is refused by its SHA-256, and nothing is installed;
#   2. an archive without its .sha256 is refused, and nothing is installed;
#   3. the archive installs: the installed nibux.exe is the archive's, byte for byte, with the notices beside it;
#   4. the installed nibux.exe says `nibux <version>` (Windows only: said by name elsewhere);
#   5. its folder is on the user's PATH (Windows only);
#   6. -Uninstall takes the files and the PATH entry away, and leaves a file it did not install; the user's PATH is
#      then the same text as before, an entry written with a variable (%USERPROFILE%\...) still unexpanded.
param([string]$Dist = (Join-Path $PSScriptRoot '..\dist'), [string]$Shell = 'pwsh')
$ErrorActionPreference = 'Stop'
$onWindows = [System.Environment]::OSVersion.Platform -eq 'Win32NT'
function Pass($m) { Write-Output "PASS $m" }
function Fail($m) { Write-Output "FAIL $m"; exit 1 }
$installer = Join-Path $PSScriptRoot 'install.ps1'
function Install([string[]]$a) { & $Shell -NoProfile -ExecutionPolicy Bypass -File $installer @a 2>&1 | Out-String; $LASTEXITCODE }
# the user's PATH as the registry holds it, not expanded (what install.ps1 must give back unchanged)
function UserPath { (Get-Item -LiteralPath 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }

$zip = Get-ChildItem -Path $Dist -Filter 'nibux-*-*windows*.zip' | Select-Object -First 1
if (-not $zip) { Fail "0 no nibux-<version>-<target>.zip in $Dist" }
$version = ($zip.Name -replace '^nibux-', '') -replace '-(x86_64|aarch64)-pc-windows-msvc\.zip$', ''
$work = Join-Path ([IO.Path]::GetTempPath()) ("nbx-install-test-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
if ($onWindows) {
  $envKey = Get-Item -LiteralPath 'HKCU:\Environment'
  $hadPath = $envKey.GetValueNames() -contains 'Path'
  $orig = ''; $origKind = 'ExpandString'
  if ($hadPath) { $orig = UserPath; $origKind = $envKey.GetValueKind('Path') }
}
try {
  # 1. a changed archive
  $bad = Join-Path $work $zip.Name
  Copy-Item $zip.FullName $bad; Copy-Item "$($zip.FullName).sha256" "$bad.sha256"
  [IO.File]::AppendAllText($bad, 'x')
  $dest1 = Join-Path $work 'bin1'
  $r = Install @('-Archive', $bad, '-Destination', $dest1, '-NoPath')
  if ($r[-1] -eq 0 -or (Test-Path $dest1)) { Fail "1 a changed archive was not refused (exit $($r[-1])): $($r[0])" }
  if ($r[0] -notmatch 'SHA-256') { Fail "1 refused without naming the SHA-256: $($r[0])" }
  Pass "1 a changed archive is refused by its SHA-256, nothing installed"

  # 2. no .sha256 beside it
  $lone = Join-Path $work 'lone'; New-Item -ItemType Directory -Path $lone | Out-Null
  Copy-Item $zip.FullName $lone
  $r = Install @('-Archive', (Join-Path $lone $zip.Name), '-Destination', $dest1, '-NoPath')
  if ($r[-1] -eq 0 -or (Test-Path $dest1)) { Fail "2 an archive without .sha256 was not refused (exit $($r[-1]))" }
  Pass "2 an archive without its .sha256 is refused, nothing installed"

  # 3. installs
  $dest = Join-Path $work 'NBX Code'
  $pathArgs = @(); if (-not $onWindows) { $pathArgs = @('-NoPath') }
  $before = $null
  if ($onWindows) {
    # an entry written with a variable must stay so: an installer that expands the PATH would change it
    $seed = '%USERPROFILE%\nbx-keep'; if ($orig) { $seed = "$orig;$seed" }
    New-ItemProperty -LiteralPath 'HKCU:\Environment' -Name 'Path' -Value $seed -PropertyType ExpandString -Force | Out-Null
    $before = UserPath
  }
  $r = Install (@('-Archive', $zip.FullName, '-Destination', $dest) + $pathArgs)
  if ($r[-1] -ne 0) { Fail "3 install exit $($r[-1]): $($r[0])" }
  $ref = Join-Path $work 'ref'; Expand-Archive -Path $zip.FullName -DestinationPath $ref
  if ((Get-FileHash (Join-Path $ref 'nibux.exe')).Hash -ne (Get-FileHash (Join-Path $dest 'nibux.exe')).Hash) {
    Fail "3 the installed nibux.exe differs from the archive's" }
  foreach ($n in 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md') {
    if (-not (Test-Path (Join-Path $dest $n))) { Fail "3 $n not installed" } }
  Pass "3 installed: nibux.exe = the archive's, notices beside it"

  if ($onWindows) {
    # 4. it runs
    $said = (& (Join-Path $dest 'nibux.exe') --version | Out-String).Trim()
    if ($said -ne "nibux $version") { Fail "4 --version said '$said', the archive is $version" }
    Pass "4 $said"
    # 5. on the user's PATH
    if (-not ((UserPath) -split ';' -contains $dest)) { Fail "5 $dest is not on the user's PATH" }
    Pass "5 its folder is on the user's PATH"
  } else {
    Write-Output "NOT RUN 4, 5 (not Windows: nibux.exe and the user's PATH are Windows')"
  }

  # 6. uninstall
  $mine = Join-Path $dest 'notes.txt'; Set-Content -Path $mine -Value 'a file of the person'
  $r = Install (@('-Uninstall', '-Destination', $dest) + $pathArgs)
  if ($r[-1] -ne 0) { Fail "6 uninstall exit $($r[-1]): $($r[0])" }
  foreach ($n in 'nibux.exe', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md') {
    if (Test-Path (Join-Path $dest $n)) { Fail "6 $n still there after -Uninstall" } }
  if (-not (Test-Path $mine)) { Fail "6 -Uninstall removed a file it did not install" }
  if ($onWindows -and ((UserPath) -split ';' -contains $dest)) { Fail "6 $dest still on the user's PATH" }
  if ($onWindows -and (UserPath) -cne $before) { Fail "6 the user's PATH is not what it was before the install: '$(UserPath)', was '$before'" }
  Pass "6 uninstalled: files and PATH entry gone, the person's own file kept"
} finally {
  Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
  if ($onWindows) {   # the runner's PATH as it was
    if ($hadPath) { New-ItemProperty -LiteralPath 'HKCU:\Environment' -Name 'Path' -Value $orig -PropertyType $origKind -Force | Out-Null }
    else { Remove-ItemProperty -LiteralPath 'HKCU:\Environment' -Name 'Path' -ErrorAction SilentlyContinue }
  }
}
