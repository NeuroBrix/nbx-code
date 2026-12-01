# Each line holding $env:NIBUX_TEXT as it is, `./path:line:text`; a file holding a NUL byte is binary, passed over
# (as `grep -I`); one that cannot be read said on its own `grep: ` line; exit 1 when no line holds it (as grep).
$wanted = $env:NIBUX_TEXT
$found = $false
foreach ($rel in (Walk $root $true)) {
  try { $bytes = [IO.File]::ReadAllBytes($root + $rel.Substring(2).Replace('/', '\')) }
  catch { [Console]::Error.WriteLine('grep: ' + $rel + ': ' + $_.Exception.Message); continue }
  if ([Array]::IndexOf($bytes, [byte]0) -ge 0) { continue }
  $n = 0
  foreach ($line in ([Text.Encoding]::UTF8.GetString($bytes) -split "`n")) {
    $n++
    $text = $line.TrimEnd("`r")
    if ($text.Contains($wanted)) { $rel + ':' + $n + ':' + $text; $found = $true }
  }
}
if ($found) { exit 0 } else { exit 1 }
