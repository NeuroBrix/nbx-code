# MCP servers

An MCP server gives the model more tools: a database client, an issue tracker, anything that speaks the Model Context
Protocol. NBX Code starts the servers you list, asks each for its tools, and offers them to the model next to its own.

## Configuration

`~/.nibux/mcp.json` (yours) and `<project>/.nibux/mcp.json` (the project's); both are optional. Once you trust the
project (see [trust](trust.md)), a project entry with the same name as yours replaces it: the start says so in one
line (the project's file and yours), and the session's record keeps it. A project you have not trusted never starts a
session, so it never takes a name of yours; the configuration's own rule, should it be read, keeps yours and names
each server of the project as ignored.

```json
{"mcpServers": {
  "words":   {"command": "python3", "args": ["words_mcp.py"], "env": {"LANG": "C"}},
  "tracker": {"url": "http://127.0.0.1:9000/mcp", "headers": {"Authorization": "Bearer …"}}
}}
```

- **stdio** (`command`, `args`, `env`): NBX Code starts the program **inside the sandbox**, at the session's level,
  like any command it runs. A variable whose name says it is a secret is removed from the server's environment
  (its name, never its value, is recorded).
- **HTTP** (`url`, `headers`): NBX Code connects to it, at `http://` or `https://`. An `https://` server's certificate
  is checked against the system's certificate store (or `--tls-roots bundled`, plus any `--ca-file`): a certificate
  that is expired, for another host or from an unknown issuer refuses the server by name, and nothing is sent to it.
  Headers are sent, and only their names are recorded. An HTTP server is reached directly by NBX Code, not through the
  sandbox, but it obeys the session's network: a server on this machine (`localhost`, `127.0.0.1`, `::1`) is always
  reached; any other host is refused by name under `--network none` (the default), and reached under `--network
  proxy` only when it is in `~/.nibux/network.json` or the project's `.nibux/network.json` — the same list, matched
  the same way, as the commands' proxy. A host name the network does not open is refused from its name alone: NBX
  Code does not even look it up (a DNS query is itself a message out). Each remote host a server reaches at start is shown on screen, one line each,
  and recorded in the session's header (`mcp.remote`); each call to it adds `[network] host:port allowed` to its
  result.

A malformed `mcp.json` stops the session by name, with the file. A server that fails to start, or does not answer in
time, is left out: the session goes on, and one line says why.

A project that brings an `mcp.json` is asked about first: see [trust.md](trust.md).

## An example

A minimal stdio server with one tool, `count`, written with Python's standard library only:

```python
#!/usr/bin/env python3
"""A tiny MCP server over stdio (standard library only): one tool, `count`, the words of a text."""
import json, sys

def reply(id_, result):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": id_, "result": result}) + "\n"); sys.stdout.flush()

for line in sys.stdin:
    msg = json.loads(line)
    method, id_ = msg.get("method"), msg.get("id")
    if method == "initialize":
        reply(id_, {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "words", "version": "1.0"}})
    elif method == "tools/list":
        reply(id_, {"tools": [{"name": "count", "description": "Count the words of a text.",
                               "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}]})
    elif method == "tools/call":
        text = msg["params"]["arguments"]["text"]
        reply(id_, {"content": [{"type": "text", "text": f"{len(text.split())} words"}]})
```

With `.nibux/mcp.json` holding `{"mcpServers": {"words": {"command": "python3", "args": ["words_mcp.py"]}}}`:

    nibux exec "Use the words count tool to count the words of: the quick brown fox." \
        --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  Use the words count tool to count the words of: the quick brown fox.
▸ mcp__words__count  "the quick brown fox"
│ 4 words
── turn 1 · 4.9 s ──────────────────────────────────────────────────────────────────────────────────
● The text "the quick brown fox" contains 4 words.
── turn 2 · 1.9 s · 9.2 tok/s ──────────────────────────────────────────────────────────────────────
session: /tmp/demo/mcp/.nibux/sessions/s1796078335-2442110.jsonl
```

A server's tools are named `mcp__<server>__<tool>`. The session's header records each server:

```json
{"servers": [{"name": "words", "transport": "stdio", "command": "python3", "source": "/tmp/demo/mcp/.nibux/mcp.json",
              "protocol": "2025-06-18", "tools": ["mcp__words__count"], "stripped": []}],
 "overridden": [], "refused": []}
```

## Permissions

Every MCP call goes through the approval mode and the rules, like the built-in tools. NBX Code treats an MCP tool as
something that may act ("runs a process"), whatever the server says about it: in the default mode it is asked.
A rule can allow or deny it by its full name (an MCP call has no command line or path to match, so its pattern is
`*`):

```json
{"rules": [{"tool": "mcp__words__count", "pattern": "*", "verdict": "allow"}]}
```

## Limits

What a server may declare is bounded, and anything past a bound is refused by name: a server or tool name holds only
`A-Z a-z 0-9 _ -`, at most 64 of them (a tool with another name is refused, the others kept); a server declares at
most 256 tools and 1 MiB of tools in all, over at most 100 pages of `tools/list` (past that, the server is refused);
one tool's input schema is at most 16 KiB (the tool is refused) and its description is cut at 2 000 bytes; one
message from a server is at most 4 MiB.

## Replaying

`nibux verify` starts no server: it takes the MCP tools from the session's header and the results from the journal.

## Not supported yet

OAuth, MCP resources and prompts.
