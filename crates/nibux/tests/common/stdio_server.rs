//! A stdio MCP server the tests start (design page §26): three tools (`echo`, `wipe`, `other`), every call answered
//! `echo from sh`. Requests are serialised with their keys in order, so the id is the first field.
//! - Unix: a `/bin/sh` script.
//! - Windows: a Windows PowerShell 5.1 script in the language alone: a long-running server is started without what the
//!   sandbox sets up for a command (docs/sandbox.md), so no module is loaded. A line written to standard output is
//!   the protocol's: nothing else is.
use serde_json::{json, Value};

/// The name the script is written under.
#[cfg(unix)]
pub const FILE: &str = "server.sh";

#[cfg(unix)]
pub const SCRIPT: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9][0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"sh"}}}' ;;
    *'"method":"tools/list"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"tools":[{"name":"echo","description":"Echo.","inputSchema":{"type":"object"}},{"name":"wipe","description":"Wipe."},{"name":"other","description":"Other."}]}}' ;;
    *'"method":"tools/call"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"content":[{"type":"text","text":"echo from sh"}]}}' ;;
  esac
done
"#;

/// The entry of an `mcp.json` that starts the script at `path` (as written: `${NIBUX_PLUGIN_ROOT}/…` is nibux's to fill).
#[cfg(unix)]
pub fn entry(path: &str) -> Value {
    json!({"command": "/bin/sh", "args": [path]})
}

#[cfg(windows)]
pub const FILE: &str = "server.ps1";

#[cfg(windows)]
pub const SCRIPT: &str = r#"while ($null -ne ($line = [Console]::In.ReadLine())) {
  if ($line -match '^\{"id":([0-9]+),') { $id = $Matches[1] } else { continue }
  if ($line.Contains('"method":"initialize"')) { $result = '{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"sh"}}' }
  elseif ($line.Contains('"method":"tools/list"')) { $result = '{"tools":[{"name":"echo","description":"Echo.","inputSchema":{"type":"object"}},{"name":"wipe","description":"Wipe."},{"name":"other","description":"Other."}]}' }
  elseif ($line.Contains('"method":"tools/call"')) { $result = '{"content":[{"type":"text","text":"echo from sh"}]}' }
  else { continue }
  [Console]::Out.Write('{"jsonrpc":"2.0","id":' + $id + ',"result":' + $result + "}`n")
  [Console]::Out.Flush()
}
"#;

#[cfg(windows)]
pub fn entry(path: &str) -> Value {
    let powershell = format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", std::env::var("SystemRoot").unwrap());
    json!({"command": powershell, "args": ["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", path]})
}
