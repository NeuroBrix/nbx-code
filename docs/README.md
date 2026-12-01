# NBX Code documentation

Every example in these pages was run for real, and its output is pasted as it came (cut only where `…` says so).

1. [Getting started](getting-started.md): install, then a first task with NeuroBrix, llama.cpp or Ollama.
2. [`exec` and `chat`](exec-and-chat.md): one task for scripts or a conversation; exit codes; approval modes;
   permission rules.
3. [Instruction files](instructions.md): `nibux.md`, imports, rules, and what a session read.
4. [Skills, commands and subagents](skills-commands-subagents.md).
5. [MCP servers](mcp.md).
6. [Plugins and hooks](plugins-and-hooks.md).
7. [Trusting a project on first use](trust.md).
8. [The sandbox](sandbox.md): the two levels, the network, each system.
9. [The journal and `nibux verify`](verify.md).
10. [Logging in to the NeuroBrix hub](hub.md): `nibux login`, where the token lives, logging out, the `hub_url`
    setting.
11. [The engine's setup and updates](engine-and-updates.md): the two packages, `nibux engine setup`, the daily
    update check and `nibux update`.
12. [Third-party crates](third-party.md): the TLS brick's crates and their licences.

**No telemetry.** NBX Code sends nothing about you. Its connections are the requests to the model server, to the
HTTP MCP servers you name, to the NeuroBrix hub when you run `nibux login`, `logout`, `whoami` or `models`
([what is sent](hub.md#what-is-sent-to-the-hub)), and one update check a day at most: a
`GET https://pypi.org/pypi/nbx-code/json` that carries nothing but `User-Agent: nibux/<version>` (no account, no
machine identifier, nothing of your projects), in the background, through your proxy and TLS settings
([the update check](engine-and-updates.md#the-update-check)). Turn it off with `"update_check": false` in
`~/.nibux/settings.json` or `NIBUX_UPDATE_CHECK=false`. Everything else that touches the network (a command, a hook,
a stdio MCP server) runs in the sandbox, closed unless you open it ([the sandbox](sandbox.md#the-network)).

The design of NBX Code, brick by brick, is in [design.md](design.md).
