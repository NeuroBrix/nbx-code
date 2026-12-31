# NBX Code

**Part of the NeuroBrix AI ecosystem**: NBX Code 0.1, the coding agent behind the `nibux` command.

[![PyPI: nbx-code](https://img.shields.io/pypi/v/nbx-code?label=nbx-code&color=blue)](https://pypi.org/project/nbx-code/)
[![PyPI: nibux](https://img.shields.io/pypi/v/nibux?label=nibux&color=blue)](https://pypi.org/project/nibux/)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-green)](LICENSE)
[![Sponsor](https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/NeuroBrix)

[Website](https://neurobrix.org) | [Model Hub (65 models)](https://neurobrix.org/models) | [Documentation](https://docs.neurobrix.org) | [NeuroBrix Engine](https://github.com/NeuroBrix/neurobrix) | [NeuroBrix Studio](https://github.com/NeuroBrix/neurobrix-studio)

![nibux chat with Devstral-Small-2-24B served by neurobrix: the request "Add a median function to stats.py", the agent's work ending in "Task completed", then the git diff of the new median function](https://raw.githubusercontent.com/NeuroBrix/nbx-code/main/docs/nbx-code-demo.gif)

**A coding agent for your terminal, for open models served on your own hardware.**
The command is `nibux`. It is one Rust binary: no Node, no Python, no cloud account.
It talks to any OpenAI-compatible chat server, first of all [NeuroBrix](https://github.com/NeuroBrix/neurobrix)'s
`neurobrix serve`, and it runs every command inside a sandbox the operating system enforces.

> On PyPI ([nbx-code](https://pypi.org/project/nbx-code/) and
> [nibux](https://pypi.org/project/nibux/)) and on the project's
> [GitHub release](https://github.com/NeuroBrix/nbx-code/releases/latest) (wheels and binaries, each with its
> SHA-256). Linux, macOS and native Windows (x86_64 and arm64) are supported; on Windows the release also has a zip
> that `packaging/install.ps1` installs without Python.

## Install

With Python 3.8 or later, in a virtual environment:

    python3 -m venv ~/nbx && ~/nbx/bin/pip install nbx-code      # or: pip install nibux, the same command
    ~/nbx/bin/nibux --version
    ~/nbx/bin/nibux engine setup                  # the latest engine, then its setup for your GPU and driver

The wheel carries the `nibux` binary and depends on the engine, `neurobrix>=0.8.2` (add `--no-deps` to install nibux
alone, for a model served elsewhere). `nibux engine setup` brings the engine up to the latest
NeuroBrix and its libraries (`pip install --upgrade --upgrade-strategy eager neurobrix` in its environment), then runs
its own setup, `neurobrix setup`. [docs/getting-started.md](docs/getting-started.md) has Windows and macOS.

## Install from source

You need a [Rust toolchain](https://rustup.rs) and `git`.

    git clone https://github.com/NeuroBrix/nbx-code
    cd nbx-code
    cargo build --release
    ./target/release/nibux --version

Copy `target/release/nibux` somewhere on your `PATH`.

Or build the pip wheel locally and install it in a virtual environment (this needs
[maturin](https://www.maturin.rs) 1.16 in a build environment):

    packaging/build_local.sh path/to/maturin      # writes dist/: the binary, the two wheels, SHA256SUMS
    python3 -m venv ~/nbx && ~/nbx/bin/pip install dist/nbx_code-*.whl
    ~/nbx/bin/nibux --version
    ~/nbx/bin/nibux engine setup                  # the latest engine, then its setup for your GPU and driver

The wheel only carries the `nibux` binary; there is no Python code in it. It depends on the engine,
`neurobrix>=0.8.2`. `nibux engine setup` installs the latest NeuroBrix, then runs its `neurobrix setup`, outside
the sandbox, and reports both
([the engine's setup and updates](docs/engine-and-updates.md)).

Once a day at most nibux checks PyPI for a newer `nbx-code` in the background (one request with nothing of you in
it; `"update_check": false` in `~/.nibux/settings.json` turns it off), and `nibux update` checks now.

## First run

Start a model server, then run `nibux` in your project folder. With NeuroBrix (0.8.2 or later):

    pip install "neurobrix>=0.8.2"
    neurobrix import Qwen/Qwen2.5-Coder-7B-Instruct --accept-license
    neurobrix serve --model Qwen/Qwen2.5-Coder-7B-Instruct --http --http-port 8765

    cd your-project
    nibux chat --base-url http://127.0.0.1:8765/v1 --model Qwen/Qwen2.5-Coder-7B-Instruct

Type a task. NBX Code asks before it writes a file or runs a command. `/quit` ends the chat.

A 7B coding model in 16-bit (`Qwen2.5-Coder-7B-Instruct`, 15 GB of weights) needs a GPU of 24 to 32 GB to answer
at interactive speed. On a 16 GB GPU it runs in 16-bit by streaming its layers, at about 1 to 2 tokens a second; to
make it smaller, `neurobrix serve` takes `--quantize-weights int8` (or `int4`, on a device that has the kernels for
it) for the weights and `--kv-quant int8` for the context's cache.

Every serving and execution flag of the engine is in its generated reference,
[`docs/reference/flags.md`](https://github.com/NeuroBrix/neurobrix/blob/main/docs/reference/flags.md); its HTTP server
is described in [`docs/guide/embedding.md`](https://github.com/NeuroBrix/neurobrix/blob/main/docs/guide/embedding.md).

One task, without a person, for scripts and CI (one JSON object per line on standard output):

    nibux exec "Run the tests and fix what fails." \
        --base-url http://127.0.0.1:8765/v1 --model Qwen/Qwen2.5-Coder-7B-Instruct --approve free --calls required

With llama.cpp or Ollama instead:

    llama-server -m model.gguf --alias qwen2.5-7b-instruct --jinja --host 127.0.0.1 --port 18080 -c 16384
    nibux chat --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct

    ollama serve
    ollama pull qwen2.5:7b
    nibux chat --base-url http://127.0.0.1:11434/v1 --model qwen2.5:7b

NBX Code also works directly from the **Code** tab of
[NeuroBrix Studio](https://github.com/NeuroBrix/neurobrix-studio), the ecosystem's desktop application, with the same
project memory, `nibux.md`.

The full walk-through, with real output, is in [docs/getting-started.md](docs/getting-started.md).

---

## Contents

- [What NBX Code does](#what-nbx-code-does)
- [Features](#features)
  - [Memory: `nibux.md`](#memory-nibuxmd)
  - [Rules](#rules)
  - [Skills](#skills)
  - [Commands](#commands)
  - [Subagents](#subagents)
  - [MCP servers (stdio and HTTP/HTTPS)](#mcp-servers-stdio-and-httphttps)
  - [Plugins](#plugins)
  - [Hooks](#hooks)
  - [Trust on first use](#trust-on-first-use)
  - [The sandbox](#the-sandbox)
  - [The network for commands](#the-network-for-commands)
  - [Approval modes and permission rules](#approval-modes-and-permission-rules)
  - [The tools](#the-tools)
  - [The journal and `nibux verify`](#the-journal-and-nibux-verify)
  - [Long sessions and stuck tasks](#long-sessions-and-stuck-tasks)
  - [HTTPS servers](#https-servers)
  - [Compatible servers](#compatible-servers)
  - [The terminal view](#the-terminal-view)
  - [Logging in to the NeuroBrix hub](#logging-in-to-the-neurobrix-hub)
- [Commands and options](#commands-and-options)
- [Exit codes](#exit-codes)
- [Settings files](#settings-files)
- [Security model](#security-model)
- [Platforms](#platforms)
- [Documentation](#documentation)
- [Contributing](#contributing)
- [License](#license)

## What NBX Code does

NBX Code works in the folder you start it from: that folder is "the project". It sends your task to a model,
the model answers with tool calls (read a file, edit a file, run a command), and NBX Code carries them out:

- inside a sandbox the operating system enforces, at the level you chose;
- after a permission decision: allowed, asked, or refused;
- with every step written to an append-only journal, which `nibux verify` can replay.

There are two ways to run it:
- `nibux chat`: a conversation. Each line you type is a task on the same session. Calls that need approval are
  asked on the terminal.
- `nibux exec "<task>"`: one task, then exit. Nobody is asked; a call that would need approval is refused, and
  the task then ends `refused` (exit code 7), with the option that would allow it.

## Features

Instruction files live in two places with the same layout: yours in `~/.nibux/`, the project's in
`<project>/.nibux/`. When both have an entry with the same name, the project's wins, and the session's journal says
which one was set aside. The agent can never write inside `.nibux/`, at any sandbox level, so it cannot plant a rule,
a skill or a command for a later session.

### Memory: `nibux.md`

Plain Markdown the model reads at the start of a session: how to run the tests, the conventions, what not to touch.

| file | whose |
|---|---|
| `~/.nibux/nibux.md` | yours, for every project |
| `<project>/nibux.md` | the team's, tracked in git |
| `<project>/<folder>/nibux.md` | the team's, read the first time the agent works in that folder |
| `<project>/.nibux/nibux.local.md` | yours, for this project, not tracked |

A line `@path` imports another file (up to 5 levels deep, at most 64 imports, never outside the project or
`~/.nibux/`, never a secret file). The text is bounded at 32 000 bytes; a cut says where. `nibux.md` needs no trust
approval: it is text you can read in the repository. See [docs/instructions.md](docs/instructions.md).

### Rules

Markdown files under `.nibux/rules/`. Without front matter, a rule is read at the start. With `paths:` globs, it is
read only when the agent first touches a matching file:

```markdown
---
paths: ["src/api/**", "*.proto"]
---
Never change the wire format of a message: add a field instead.
```

These rules are text for the model. The rules that decide what may run are JSON
([permission rules](#approval-modes-and-permission-rules)).

### Skills

Know-how the model fetches when it needs it: `.nibux/skills/<name>/SKILL.md`, with `name` and `description` in its
front matter, and any other files beside it. Only the name and description sit in the context; the model reads the
body through its `skill` tool. You can also ask for a skill with `/<name> what it is for`.
See [docs/skills-commands-subagents.md](docs/skills-commands-subagents.md).

### Commands

A task you write once and run by name: `.nibux/commands/<name>.md`, run with `/<name> arguments` in `chat` or
`exec`. A sub-folder is a namespace (`git/commit.md` is `/git:commit`). The body can use `$ARGUMENTS` and `$1` … `$9`.
Optional front matter: `description`, `argument-hint`, `allowed-tools` (allow rules for that task only; they never
widen the sandbox), `model`. The body is never executed: NBX Code does not expand `!command` or `@file` in it.
A `/name` that is neither a command nor a skill is refused before the model is asked anything.

### Subagents

A second agent the model can hand a task to, through its `agent` tool: `.nibux/agents/<name>.md`, with `name`,
`description`, and optionally `tools` (to limit its tools), `model`, and `isolation: worktree` (it works in a fresh
git worktree in a temporary folder, never in your project). A subagent runs under the session's sandbox, approval
mode and rules, writes its own journal, and cannot start another subagent. Subagents run one at a time.

### MCP servers (stdio and HTTP/HTTPS)

An MCP server gives the model more tools. List servers in `~/.nibux/mcp.json` or `<project>/.nibux/mcp.json`:

```json
{"mcpServers": {
  "words":   {"command": "python3", "args": ["words_mcp.py"], "env": {"LANG": "C"}},
  "tracker": {"url": "https://tracker.example/mcp", "headers": {"Authorization": "Bearer …"}}
}}
```

- **stdio** (`command`, `args`, `env`): started inside the sandbox, at the session's level, like any command.
  Variables whose names say they hold a secret are removed from its environment.
- **HTTP** (`url`, `headers`): `http://` or `https://`, with the certificate always checked. NBX Code connects to it
  itself, not through the sandbox, but under the session's network setting: a server on this machine is always
  reached; any other host is refused under `--network none` and reached under `--network proxy` only when it is in
  your `network.json` allow-list. Only header names are recorded, never their values.

Tools are named `mcp__<server>__<tool>`. Every MCP call goes through the approval mode and the rules; in the default
mode it is asked. A server that fails to start is left out, with one line saying why. Not supported yet: OAuth, MCP
resources and prompts. See [docs/mcp.md](docs/mcp.md).

### Plugins

A folder `.nibux/plugins/<name>/` with a manifest `.nibux-plugin/plugin.json` (`name` required), bundling any of:
`commands/`, `skills/`, `agents/`, `rules/`, `hooks/hooks.json` and `mcp.json`. A plugin's commands, skills and
subagents are named `<plugin>:<name>`, so they never shadow yours; its MCP servers are named `<plugin>-<server>`.
Every plugin found is active; `.nibux/plugins.json` turns one off: `{"disabled": ["guard"]}`.
See [docs/plugins-and-hooks.md](docs/plugins-and-hooks.md).

### Hooks

Shell commands attached to moments of the session, in `~/.nibux/hooks.json`, `<project>/.nibux/hooks.json` or a
plugin's `hooks/hooks.json`:

| moment | when | exit code 2 means |
|---|---|---|
| `PreToolUse` | before a call runs (`matcher` on the tool name) | the call does not run |
| `PostToolUse` | after a call ran | nothing is blocked; the output is added to the result |
| `UserPromptSubmit` | when a task arrives | the task is refused |
| `SessionStart` | once, when the session opens | the session does not start |
| `Stop` | when a task ends done | the model is sent back: the task is not finished (at most 3 times) |

A hook reads one JSON object on standard input and has `NIBUX_PROJECT_DIR` in its environment. Hooks run inside the
sandbox, under the session's level and network setting. Their output is recorded, so a session with hooks still
replays; replaying runs no hook. The default time limit is 60 seconds (`timeout` changes it).

Important: a hook that starts and then fails (another exit code, or its time limit) lets the call through, at
`PreToolUse` too. A guard hook must exit 2 on its own errors and end with an explicit `exit`. (On Linux `/bin/sh` is
often `dash`, which exits 2 when a redirection fails.) A hook that cannot start at all blocks at `PreToolUse`,
`UserPromptSubmit` and `Stop`.

### Trust on first use

A cloned project can bring its own `.nibux/`: plugins, hooks, MCP servers, skills, commands, subagents, rules,
`rules.json`, `network.json`. None of it is used until you accept it:

- `nibux chat` lists what would be used and asks `Trust this project's .nibux/? [y/N]`. Yes is kept in
  `~/.nibux/trusted.json`, tied to the project's path and a SHA-256 fingerprint of that content. Any change (one
  byte, a file added or removed, the target of a link) is asked again.
- `nibux exec` asks nobody: it refuses by name, with exit code 64, and nothing of the project's `.nibux/` is used.
- `--trust-project` (on `exec` or `chat`) accepts it for that run only. It is never kept.

Not counted: `nibux.md`, `.nibux/nibux.local.md`, `.nibux/sessions/` and `.nibux/.gitignore`. A link under
`.nibux/` that leads outside the project refuses the session, even with `--trust-project`.
See [docs/trust.md](docs/trust.md).

### The sandbox

Every command, every file write, every hook and every stdio MCP server runs under a profile the operating system
enforces. Where no sandbox is available, NBX Code says so and runs nothing. There is no mode that runs commands
outside the sandbox.

| level | the command may write |
|---|---|
| `--level project` (default) | in the project, never in `.git` or `.nibux` |
| `--level read-only` | only in a private temporary directory |

At both levels, your secrets are unreadable, your personal folders are hidden unless you open one with `--read`,
secret-named environment variables are removed, and the network is closed. Details in
[Security model](#security-model) and [docs/sandbox.md](docs/sandbox.md).

### The network for commands

Closed by default. `--network proxy` opens it only through a proxy NBX Code runs, to the hosts you list in
`~/.nibux/network.json` or `<project>/.nibux/network.json`:

```json
{"allow": ["pypi.org", "*.pythonhosted.org"]}
```

Every connection is shown with its result (`[network] pypi.org:443 allowed (970 bytes out, 0 bytes in)`) and kept in
the journal. Any other host is refused, with the file that would allow it. The proxy sees the host of an HTTPS
connection, never its content. A tool that ignores the proxy variables gets no network at all.

### Approval modes and permission rules

| `--approve` | effect |
|---|---|
| `all` | every call is asked |
| `default` (default) | reading is allowed; writing, running commands and MCP calls are asked |
| `edits` | reading and the file tools' writes are allowed; running commands and MCP calls are asked |
| `free` | every call is allowed, still inside the sandbox |

In `exec`, "asked" means refused. Rules refine the mode per tool and pattern, in `~/.nibux/rules.json` or
`<project>/.nibux/rules.json`:

```json
{"rules": [{"tool": "shell", "pattern": "python3 -m unittest*", "verdict": "allow"},
           {"tool": "shell", "pattern": "git push*",            "verdict": "deny"}]}
```

- `verdict` is `allow`, `ask` or `deny`. `pattern` is a glob over the command line (`shell`), the path (file tools)
  or the subagent's name (`agent`); an MCP tool matches only `*`.
- The most restrictive matching rule wins.
- An allow rule never matches a command that chains another (`;`, `&&`, `|`, `$(…)`, redirections).
- Rules decide what may run; the sandbox still decides what a command can do.

See [docs/exec-and-chat.md](docs/exec-and-chat.md).

### The tools

- `shell`: runs a command; its working directory persists between calls.
- `read`, `create`, `replace`, `insert`: read and edit files (a text that carries the line numbers `read` shows is
  refused for a file whose own lines do not carry them, so they never end up in a file).
- `find` (paths by pattern) and `search` (a fixed string in every file of the project).
- `plan`: the model's plan, kept as session data (`--plan off` removes it).
- `skill` and `agent`: when the session has skills or subagents.
- MCP tools, named `mcp__<server>__<tool>`.

Every argument of every built-in tool is required, so a server that shapes calls with a grammar cannot let the
model leave one out. `--tools minimal` gives a smaller two-tool set instead (`shell` and one `edit` tool).

### The journal and `nibux verify`

Every session is an append-only file under `<project>/.nibux/sessions/`, named on the last line of every run. Its
header records how the session ran: model and server, approval mode and rules, sandbox level, the instruction files
read, the MCP servers and their tools, the hooks, the trust decision. Then come every request, answer, call,
decision and result.

`nibux verify <journal>` replays the session: it rebuilds each request, feeds the recorded answers back, runs nothing
(no command, no server, no hook), and says whether the agent took the same steps. Give it the options the session
ran with (`--approve`, `--calls`). A subagent's journal verifies on its own. `.nibux/.gitignore` keeps journals out of
git. See [docs/verify.md](docs/verify.md).

The journal is what happened. The model's closing words are not proof: read the calls and their results.

### Long sessions and stuck tasks

- When the conversation outgrows `--context-tokens`, the model summarises its own work into one journal event, and
  the session goes on from it.
- The repeat rule: the same call with the same result twice in a row is pointed out to the model; three times, or
  the same cycle of 2 or 3 calls three times, ends the task as stuck (exit code 6). Arguments are compared by their
  JSON value, so spacing and key order do not hide a repeat.
- Three turns in a row of refused calls (writes at the read-only level, for one) end the task as stuck too, and so does
  a model that stops twice with its plan unfinished: the first time, it is told.

### HTTPS servers

`--base-url` and an MCP server's `url` may be `https://`. The certificate is always checked: its chain, its dates,
and that it names the host. There is no option to skip the check.
- `--tls-roots system` (default): the system's certificate store. `--tls-roots bundled`: the Mozilla set built into
  the binary, for a container without a store.
- `--ca-file F` (repeatable) and `SSL_CERT_FILE` add anchors, for a company CA or your own server. They never remove
  a check.
- A refused certificate is said by name (expired, wrong host, unknown issuer), and nothing is sent to that server.

TLS is `rustls` with the `ring` provider; no OpenSSL is linked. See [docs/third-party.md](docs/third-party.md).

### Compatible servers

Any server that speaks the OpenAI chat API: `neurobrix serve`, llama.cpp's `llama-server` (with `--jinja`), Ollama,
vLLM and others. Some notes from real runs:
- `--calls required` makes every turn a tool call (`tool_choice` "required"). Without `--calls`, NBX Code reads the
  server's `/v1/models`: a server that lists `tool_choice` "required" for the model gets it (`neurobrix serve` does,
  and enforces it with a grammar), any other `--calls auto`. llama.cpp and Ollama did not hold it on every turn in
  our runs: keep `--calls auto` with them. When a required call does not come, NBX Code stops and says so.
- A call whose arguments are not valid JSON is refused by name, and nothing runs.
- Small models do best with a precise task: name the file and the change.

### The terminal view

`chat` and `exec --view text` show your request on its own band, the model's text rendered from Markdown, each tool
call on one line with its output folded, code with line numbers, edits as diffs, and a rule between turns with their
time. `--theme light` is for light terminals. `NO_COLOR` is honoured. Ctrl-C stops the current task and keeps the
session; a second Ctrl-C quits.

### Logging in to the NeuroBrix hub

`nibux login` logs you in to your account on the [NeuroBrix hub](https://neurobrix.org): nibux shows a one-time
code, you confirm it on the hub's page, and the hub gives nibux a token for 30 days. `nibux whoami` says who is logged
in, `nibux models` lists the models the hub offers for the coding agent, `nibux logout` revokes the token and removes
it. The token is kept in `~/.nibux/hub.json`, readable by you alone, hidden from every command the sandbox runs, never
shown nor journaled, and sent only to the hub that gave it. Logging in is optional. See [docs/hub.md](docs/hub.md).

## Commands and options

    nibux exec "<task>" --base-url http(s)://host:port/v1 --model <id> [options]
    nibux chat --base-url http(s)://host:port/v1 --model <id> [options]
    nibux verify <journal> [--approve …] [--calls …] [--plan …] [--model <id>] [--max-tokens N] [--max-turns N] [--context-tokens N]
    nibux login | logout | whoami | models [--hub-url https://host] [--tls-roots …] [--ca-file F]... [--proxy URL|none]
    nibux --version

A task that starts with `/name` runs a command or asks for a skill. In `chat`, `/quit` ends the session.

| option | values (default first) | meaning |
|---|---|---|
| `--base-url` | `http://…/v1` or `https://…/v1` | the server's OpenAI-compatible API (required for `exec` and `chat`) |
| `--model` | the server's model id | required for `exec` and `chat` |
| `--level` (or `--sandbox`) | `project`, `read-only` | the sandbox level |
| `--approve` | `default`, `all`, `edits`, `free` | the approval mode |
| `--calls` | `auto`, `required` | `required`: every turn must be a tool call |
| `--plan` | `on`, `off` | whether the model keeps a plan (the `plan` tool) |
| `--tools` | `full`, `minimal` | the full tool set, or the two-tool set |
| `--view` | `json` (`exec`), `text` (`chat`) | JSON lines for scripts, or the readable view |
| `--theme` | `dark`, `light` | colours of the text view |
| `--network` | `none`, `proxy` | commands' network: closed, or through the proxy and its allow-list |
| `--read FOLDER` | a folder (repeatable) | opens a personal folder for reading |
| `--max-tokens N` | 1024 | the longest single answer |
| `--max-turns N` | 30 | turns per task |
| `--context-tokens N` | 8192 | the context the server serves; set it to your server's |
| `--api-key-file F` | a file | the API key for the server, read from a file |
| `--wait-first S` | 900 | seconds the server may take before the first part of an answer |
| `--wait-between S` | 300 | seconds the server may take between two parts |
| `--tls-roots` | `system`, `bundled` | trust anchors for `https://` servers |
| `--ca-file F` | a PEM file (repeatable) | adds trust anchors |
| `--trust-project` | (no value) | accepts an untrusted project's `.nibux/` for this run only |
| `--accept-slow` | (no value) | consents before the session runs to a very slow plan of a NeuroBrix server (CPU offload or CPU only on a machine with an accelerator, or an estimate of an hour or more); without it `chat` asks and `exec` stops with 75; yours only, never a project's ([docs](docs/exec-and-chat.md#a-very-slow-plan)) |
| `--hub-url` | `https://neurobrix.org` | the hub `login`, `logout`, `whoami` and `models` speak to; yours only, never a project's |

`nibux --help` prints the usage, `nibux <command> --help` that of one command.

## Exit codes

| code | meaning |
|---|---|
| 0 | done (`verify`: verified) |
| 1 | `verify`: the session does not verify (the first difference is named) |
| 2 | the answer was cut by the token bound |
| 3 | the turn limit |
| 4 | failed (a server refusal, a refused task, an unknown `/command`) |
| 5 | cancelled |
| 6 | stuck (a repeated call or cycle, refused calls turn after turn, a plan left unfinished) |
| 7 | the model answered, but a call that needed approval was refused on the way (`exec`) |
| 64 | refused before anything started (the command line, the sandbox level, an untrusted project) |
| 75 | a NeuroBrix server would run only a very slow plan and `--accept-slow` was not given |

`login`, `logout`, `whoami` and `models` use 0, 1 (not logged in), 4 (the hub could not be reached), 5 (a login
stopped with Ctrl-C) and 64: see [docs/hub.md](docs/hub.md#exit-codes).

## Settings files

All are optional. Yours are in `~/.nibux/`; a project's are in `<project>/.nibux/` and need
[trust](#trust-on-first-use) before they are used.

| file | what it holds |
|---|---|
| `rules.json` | permission rules: `{"rules": [{"tool", "pattern", "verdict"}]}` |
| `network.json` | the hosts commands (and remote HTTP MCP servers) may reach under `--network proxy`: `{"allow": [...]}` |
| `mcp.json` | MCP servers: `{"mcpServers": {...}}` |
| `hooks.json` | hooks: `{"hooks": {"PreToolUse": [...], ...}}` |
| `plugins/<name>/` | plugins |
| `plugins.json` | plugins turned off: `{"disabled": [...]}` |
| `nibux.md`, `rules/`, `skills/`, `commands/`, `agents/` | instruction files (see [Features](#features)) |
| `~/.nibux/trusted.json` | the trust store: the projects you accepted, with their fingerprints (written by `nibux chat`) |
| `~/.nibux/hub.json` | your NeuroBrix hub login (written by `nibux login`, mode 0600, never readable by a command) |

A malformed `rules.json`, `network.json`, `mcp.json` or `hooks.json` stops the session by name, with the file.

## Security model

NBX Code runs commands a language model chooses. The model is not trusted; neither is a cloned project.

**The sandbox decides what a command can do.**
- Two levels: `project` (writes in the project, never in `.git` or `.nibux`; a `.git` or `.nibux` that is a link,
  or a file of theirs that is a link or has a second name, is refused by name: [docs/sandbox.md](docs/sandbox.md)) and `read-only`
  (writes only in a private temporary directory).
- Your secrets are unreadable at both levels: `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`, `~/.config/gh`,
  `~/.config/gcloud`, `~/.docker`, `~/.kube`, `~/.npmrc`, `~/.pypirc`, `~/.git-credentials`, `~/.config/git/credentials`, `~/.azure`, `~/.vault-token`, `~/.terraform.d`, the keychains, on Windows also the same tools' folders under `AppData\Roaming` (GitHub CLI, gcloud, gnupg, NuGet) and the system's credential stores and keys (`Microsoft\Credentials`, `Microsoft\Protect`), and the project's secret files
  (`.env*`, `*.pem`, `id_*`).
- Your personal folders (Documents, Downloads, Desktop, Pictures and the like) are hidden unless you open one with
  `--read FOLDER`. A project inside one stays readable.
- Environment variables whose names say they hold a secret are removed from every command, hook and stdio MCP
  server.
- The same sandbox applies to hooks and stdio MCP servers.

**The network is closed by default.** `--network proxy` opens it only to the hosts in your allow-list, through a proxy
NBX Code runs; every connection is shown and journaled.

**Permissions decide what may run.** The approval mode and the permission rules; the most restrictive rule wins;
an allow rule never matches a chained command. In `exec`, nothing is asked: what would be asked is refused.

**Trust on first use.** A project's `.nibux/` runs and allows nothing until you accept that exact content.

**The agent cannot change its own instructions.** `.nibux/` is never writable from the sandbox, and `.git` is
read-only.

**NBX Code's own connections.** NBX Code itself connects to the model server and to HTTP MCP servers and, only when
you run `nibux login`, `logout`, `whoami` or `models`, to the NeuroBrix hub ([docs/hub.md](docs/hub.md)); nothing
else. TLS certificate verification is always on, with no option to turn it off. HTTP MCP servers obey `--network`:
loopback always, another host only under `--network proxy` and in the allow-list.

**What is not protected.** Said plainly:
- On Linux, a long-running stdio MCP server sees the project as it was when it started: a secret file created later
  in the session is readable by that server.
- An HTTP MCP server is NBX Code's own connection, not a sandboxed command. It is bounded by the network rule above,
  but what you send it (headers, arguments) reaches it.
- The proxy does not inspect HTTPS content; an allowed host receives whatever a command sends it.
- A hook that starts and then fails lets the call through: a guard hook must exit 2 on its own errors.
- In `free` mode, every call runs without asking, within the sandbox: the project itself can be changed or deleted
  (except `.git` and `.nibux`).
- The model's closing words can be wrong. The journal is the record.
- A command already running when you press Ctrl-C finishes, or meets its time limit, before the task stops.

Report vulnerabilities privately: see [SECURITY.md](SECURITY.md).

## Platforms

| system | sandbox |
|---|---|
| Linux | bubblewrap (no root needed): both levels and the proxied network. Without bubblewrap, Landlock and seccomp run the `read-only` level; the `project` level and `--network proxy` are refused by name, with the way (install bubblewrap, or use `--level read-only`). |
| macOS | Seatbelt: both levels and the proxied network. |
| Windows | native, x86_64 and arm64: each command runs in an AppContainer inside a Job Object, both levels. Commands run in Windows PowerShell; [docs/sandbox.md](docs/sandbox.md) has the details. Inside WSL2 the Linux sandbox applies. |

NBX Code never runs a command without a sandbox.

## Documentation

[docs/](docs/README.md), with real output in every example:

1. [Getting started](docs/getting-started.md): install, then a first task with NeuroBrix, llama.cpp or Ollama.
2. [`exec` and `chat`](docs/exec-and-chat.md): exit codes, approval modes, permission rules, HTTPS servers.
3. [Instruction files](docs/instructions.md): `nibux.md`, imports, rules.
4. [Skills, commands and subagents](docs/skills-commands-subagents.md).
5. [MCP servers](docs/mcp.md).
6. [Plugins and hooks](docs/plugins-and-hooks.md).
7. [Trust on first use](docs/trust.md).
8. [The sandbox](docs/sandbox.md): the two levels, the network, each system.
9. [The journal and `nibux verify`](docs/verify.md).
10. [Logging in to the NeuroBrix hub](docs/hub.md): `nibux login`, where the token lives, logging out.
11. [Third-party crates](docs/third-party.md) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

The design, part by part, is in [docs/design.md](docs/design.md).

## Contributing

Contributions are welcome. Before your first pull request is merged you sign the
[NeuroBrix Contributor Assignment Agreement](https://github.com/NeuroBrix/neurobrix/blob/main/docs/legal/contributor-assignment-agreement.md),
once for every NeuroBrix project; see [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: [SECURITY.md](SECURITY.md).

## Support NeuroBrix

NeuroBrix is open source and built in the open. If it saves you time or runs your models on the GPU you already own, you can help it grow through [GitHub Sponsors](https://github.com/sponsors/NeuroBrix).
Questions about supporting the project: contact@neurobrix.org

## License

[Apache License 2.0](LICENSE). See [NOTICE](NOTICE).

---

© 2025–2026 Hocine Benkelaya. NeuroBrix open-source components released under the Apache License 2.0; NeuroBrix Studio under the NeuroBrix Studio Source-Available License 1.0.
