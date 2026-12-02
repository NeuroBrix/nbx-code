# install.ps1: NBX Code's binary on Windows, without Python. Runs in Windows PowerShell 5.1 and PowerShell 7.
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Version 0.1.0     the release's zip for this machine
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Archive <zip>      a zip already here (or its URL)
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall          takes it away again
# The zip (nibux-<version>-<x86_64|aarch64>-pc-windows-msvc.zip) is checked against the .sha256 published beside it
# BEFORE anything is written; a missing or different hash is refused. nibux.exe and its notices go to -Destination
# (default %LOCALAPPDATA%\Programs\NBX Code), which is added to the user's PATH (-NoPath: not). -Uninstall removes
# only the files it installs, then the folder if it is empty, and the PATH entry. The wheel route is
# `pip install nbx-code` (docs/getting-started.md). Exit 0: done; 1: refused or failed, said why.
param(
  [string]$Version = '',
  [string]$Archive = '',
  [string]$Destination = '',
  [switch]$NoPath,
  [switch]$Uninstall
)
$ErrorActionPreference = 'Stop'
$Release = 'https://github.com/NeuroBrix/nbx-code/releases/download'
$Files = @('nibux.exe', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md')

function Refuse([string]$why) { [Console]::Error.WriteLine("install.ps1: $why"); exit 1 }

function Default-Destination {
  if (-not $env:LOCALAPPDATA) { Refuse 'no LOCALAPPDATA: give -Destination' }
  Join-Path $env:LOCALAPPDATA 'Programs\NBX Code'
}

# The machine's architecture as the release names it (a 32-bit PowerShell on 64-bit Windows says so in ...W6432).
function Target {
  $arch = $env:PROCESSOR_ARCHITEW6432; if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
  switch ($arch) {
    'AMD64' { 'x86_64-pc-windows-msvc' }
    'ARM64' { 'aarch64-pc-windows-msvc' }
    default { Refuse "no release for this processor ($arch): x86_64 and arm64 only" }
  }
}

# A local path stays; a URL is downloaded into $into. Returns the local path.
function Fetch([string]$from, [string]$into) {
  if ($from -notmatch '^https?://') { return $from }
  if ($from -notmatch '^https://') { Refuse "not over HTTPS: $from" }
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $to = Join-Path $into ([IO.Path]::GetFileName(([Uri]$from).AbsolutePath))
  try { Invoke-WebRequest -Uri $from -OutFile $to -UseBasicParsing } catch { Refuse "could not download $from ($($_.Exception.Message))" }
  $to
}

function Same-Folder([string]$a, [string]$b) {
  if (-not $a -or -not $b) { return $false }
  [Environment]::ExpandEnvironmentVariables($a).TrimEnd('\', '/') -ieq [Environment]::ExpandEnvironmentVariables($b).TrimEnd('\', '/')
}

# The user's PATH as the registry holds it: not expanded (an entry %USERPROFILE%\... stays so) and of its own kind
# (an expandable string as a rule). Changed as text: adding appends ";<folder>", removing takes out that entry
# alone, so an install then an uninstall gives the same text back. Windows is told, so new terminals see it.
$EnvKey = 'HKCU:\Environment'
function Read-UserPath {
  $k = Get-Item -LiteralPath $EnvKey
  if ($k.GetValueNames() -notcontains 'Path') { return @{ Text = ''; Kind = 'ExpandString'; Exists = $false } }
  @{ Text = [string]$k.GetValue('Path', '', 'DoNotExpandEnvironmentNames'); Kind = $k.GetValueKind('Path'); Exists = $true }
}
function Tell-Windows {
  Add-Type -Namespace NbxCode -Name Win32 -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint msg, System.UIntPtr wParam, string lParam,
  uint flags, uint timeout, out System.UIntPtr result);
'@
  $r = [UIntPtr]::Zero
  [void][NbxCode.Win32]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$r)
}
function Set-UserPath([string]$dir, [bool]$add) {
  $now = Read-UserPath
  $parts = @($now.Text -split ';')
  $mine = @($parts | Where-Object { Same-Folder $_ $dir })
  if ($add) {
    if ($mine.Count) { return }
    if ($now.Text -eq '') { $new = $dir } else { $new = $now.Text + ';' + $dir }
  } else {
    if (-not $mine.Count) { return }
    $new = (@($parts | Where-Object { -not (Same-Folder $_ $dir) })) -join ';'
  }
  if ($new -eq '' -and $now.Exists) { Remove-ItemProperty -LiteralPath $EnvKey -Name 'Path' }
  else { New-ItemProperty -LiteralPath $EnvKey -Name 'Path' -Value $new -PropertyType $now.Kind -Force | Out-Null }
  Tell-Windows
}

if (-not $Destination) { $Destination = Default-Destination }
$Destination = [IO.Path]::GetFullPath($Destination)

if ($Uninstall) {
  foreach ($f in $Files) { $p = Join-Path $Destination $f; if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force } }
  if ((Test-Path -LiteralPath $Destination) -and -not (Get-ChildItem -LiteralPath $Destination -Force)) {
    Remove-Item -LiteralPath $Destination -Force }
  if (-not $NoPath) { Set-UserPath $Destination $false }
  Write-Output "NBX Code removed from $Destination$(if (-not $NoPath) { ' and from your PATH' })."
  exit 0
}

if (-not $Archive) {
  if (-not $Version) { Refuse 'give -Version <version> (a release) or -Archive <zip>' }
  $v = $Version.TrimStart('v')
  $Archive = "$Release/v$v/nibux-$v-$(Target).zip"
}
$work = Join-Path ([IO.Path]::GetTempPath()) ('nbx-install-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
  $zip = Fetch $Archive $work
  if (-not (Test-Path -LiteralPath $zip)) { Refuse "no archive at $zip" }
  $sumFile = Fetch "$Archive.sha256" $work
  if (-not (Test-Path -LiteralPath $sumFile)) { Refuse "no $Archive.sha256 beside the archive: its SHA-256 cannot be checked" }
  $want = ((Get-Content -LiteralPath $sumFile -TotalCount 1) -split '\s+')[0].ToLower()
  $got = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()
  if ($want -notmatch '^[0-9a-f]{64}$') { Refuse "$sumFile does not hold a SHA-256" }
  if ($got -ne $want) { Refuse "the archive's SHA-256 is $got, not $want as published: refused, nothing installed" }

  $open = Join-Path $work 'open'
  Expand-Archive -LiteralPath $zip -DestinationPath $open
  foreach ($f in $Files) { if (-not (Test-Path -LiteralPath (Join-Path $open $f))) { Refuse "the archive has no $f" } }
  New-Item -ItemType Directory -Path $Destination -Force | Out-Null
  foreach ($f in $Files) { Copy-Item -LiteralPath (Join-Path $open $f) -Destination (Join-Path $Destination $f) -Force }
} finally {
  Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

$exe = Join-Path $Destination 'nibux.exe'
if (-not $NoPath) {
  Set-UserPath $Destination $true
  if (-not (($env:Path -split ';') | Where-Object { Same-Folder $_ $Destination })) { $env:Path = "$env:Path;$Destination" }
}
if ([System.Environment]::OSVersion.Platform -eq 'Win32NT') {
  $said = (& $exe --version | Out-String).Trim()
  if ($LASTEXITCODE -ne 0) { Refuse "the installed $exe does not run (exit $LASTEXITCODE)" }
  Write-Output "Installed $said in $Destination."
} else {
  Write-Output "Installed in $Destination (not run: this is not Windows)."
}
if (-not $NoPath) { Write-Output 'Its folder is on your PATH: open a new terminal and run nibux.' }
