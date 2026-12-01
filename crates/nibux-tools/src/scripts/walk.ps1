# The project's files from $env:NIBUX_ROOT, as `./a/b`: `.git` and `.nibux` at the root not entered, links not
# followed (as `find -P`), a folder that cannot be read said on its own `find: ` line.
trap { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
Set-Location -LiteralPath $env:NIBUX_ROOT -ErrorAction Stop
$root = (Get-Location).ProviderPath.TrimEnd('\') + '\'
function Walk($dir, $top) {
  try { $items = Get-ChildItem -LiteralPath $dir -Force -ErrorAction Stop }
  catch { [Console]::Error.WriteLine('find: ' + $dir + ': ' + $_.Exception.Message); return }
  foreach ($i in $items) {
    if ($top -and ($i.Name -ceq '.git' -or $i.Name -ceq '.nibux')) { continue }
    if ($i.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
    if ($i.PSIsContainer) { Walk $i.FullName $false }
    else { './' + $i.FullName.Substring($root.Length).Replace('\', '/') }
  }
}
