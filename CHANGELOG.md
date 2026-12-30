# Changes

Each release has a section here; its text is the release's notes on GitHub (`.github/workflows/release.yml` reads the
section of the tag's version and refuses one still marked unreleased). A release candidate takes the section of the
release it comes before, which names it with its date.

## 0.1.2 (2026-12-30)

- **The first `nibux engine setup` needs no engine.** With no `neurobrix` yet, the Python next to `nibux` installs it,
  then its setup runs. When the engine's setup prepares another Python environment (its last line, `NBX-ENGINE-PATH
  <path>`), nibux says so and keeps that path in `~/.nibux/engine`: `nibux models get` runs that `neurobrix` first, and
  the usual search takes over when it is gone. A later setup, without options, that names none forgets it.
- **`--effort` reaches NeuroBrix serve**, as `reasoning_effort`; the engine ignores it with a note when the model's
  template does not read it.
- **`nibux exec` says when a call was refused.** A task in which a call needed an approval nobody was there to give no
  longer ends `done` with exit code 0: its outcome is `refused`, its exit code 7, with the answer and a `why` that
  names the tool and the option that allows it, in the three output formats. A script that reads the exit code sees
  the difference.
- **A Microsoft Store program is named on Windows.** Python from the Store (`python`, `python3`, `py`) and other Store
  programs are app aliases in `%LOCALAPPDATA%\Microsoft\WindowsApps` that lead to `C:\Program Files\WindowsApps`,
  a folder Windows gives only to the program's own package, so no sandboxed command starts them. A command calling
  one is refused with that reason and the way out (Python installed for all users, or `--read
  %LOCALAPPDATA%\Programs\Python`) instead of PowerShell's "not recognized", and a program started directly (an MCP
  server) is refused by name before it runs. NBX Code lists the alias folders on the `PATH` before the command
  starts; a program found earlier on the `PATH` runs as usual.
- **The engine's paths are read from `~/.neurobrix/config/paths.json`**, where the engine keeps them from this release
  on. `nibux models get` no longer reads `~/.neurobrix/paths.json`: while only that file is there (an engine not
  started since its upgrade), the download is refused by name with the way out (run any `neurobrix` command once, for
  example `neurobrix info`, and the engine moves it), never written to the default store instead of the folder the
  file names. When both files are there, `config/paths.json` is used.
- **`exec` takes its task after `--`.** `nibux exec [options] -- <task>`: every word after the first `--` is the task,
  even one starting with `-`, as NeuroBrix Studio's Code panel gives it; `--sandbox` is another name of `--level`. A
  task given both before and after `--` is refused by name.
- **Ctrl-C stops a task at once on Windows.** While the server was still working on its answer, the first Ctrl-C of
  a chat on Windows waited for the server to write or close (up to the wait for its first byte); the read is now
  cancelled at once, as on Linux and macOS.
- **Commands start from a Windows shell.** The hidden variables Windows keeps for a shell (`=C:`, each drive's current
  folder, and cmd's `=::`, `=ExitCode`) are no longer given to a command, a hook or an MCP server: before, every tool
  call of a session started from such a shell failed to start.
- **The home is the one `HOME` names**, as for every command line tool (`USERPROFILE` on Windows): a container, a CI
  job, `sudo -H` or a service that sets it now runs NBX Code with its settings, trust list and login under that home.
  NBX Code used to refuse to start when `HOME` differed from the user database's home; the user database is now read
  only when the variable names no absolute path.
- **Adding at the end of a file needs no line count.** `insert`'s `after_line` is optional: left out, the text goes
  at the end of the file (0 is the top, N after line N); `read` closes with `(end of file: N lines)`. Two coding
  models counted the last line one short and split the function before it; in a Python file, an insert that would cut an
  indented block in two is refused by name with the line to give instead, and nothing is written.
- **The calls mode follows what the server holds.** Without `--calls`, NBX Code reads the server's `/v1/models`
  once at the start: a server that lists `tool_choice` "required" for the model (`neurobrix serve` does, shaping each
  call with its grammar) runs every turn as a call; any other server runs `--calls auto`. A setting always wins. With
  `--calls auto`, Qwen2.5-Coder-7B-Instruct wrote its first call as a JSON block in its text, and nothing ran. The
  session's header records the mode and where it came from; `--continue` and `verify` take it from there. A model
  the list does not name is read from the list's only entry, never from another model's (the effort choice too).
- **A very slow plan says which engine strategy runs and when there is no estimate:** `…, engine strategy zero3` when
  the server's label does not name it (two of the engine's strategies share one label), and `no estimate from the
  server` in place of `estimated unknown`, in the chat's question and in the refusal of `exec`.
- **A very slow plan is asked about, never started in silence.** A NeuroBrix server that would run a model with its
  weights streamed from system RAM or on the CPU alone although the machine has an accelerator, or with an estimate of
  an hour or more (or an unknown one that is at least an hour), answers `409
  slow_plan_consent_required` with the plan and an estimate. `nibux chat` shows the model, the plan, the estimate and
  asks `Continue? [y/N]` (no by default); a yes sends the same request again with `X-NeuroBrix-Accept-Slow: 1`, and
  the rest of the session keeps the consent for that model (another model, after `/model` or in a subagent, is asked
  again). `nibux exec` starts nothing, says why on standard error and exits 75;
  `--accept-slow` (setting `accept_slow`, yours only) consents before the session runs. The question and the answer
  are in the journal and `verify` replays them; a subagent on the same model takes its parent's consent.
- **`nibux engine setup` installs the latest NeuroBrix first:** `python -m pip install --upgrade --upgrade-strategy
  eager neurobrix` (the engine's own requirements bring the newest nbxtensor and nbxgrammar they allow) with the Python
  of the environment `neurobrix` belongs to, then the engine's own `neurobrix setup`; pip's own settings (`PIP_FIND_LINKS`, `PIP_PRE`) apply. An engine installed before
  is brought up to date; when pip cannot install it, nothing else runs and the command ends with pip's code. The wheel
  `nbx-code` now depends on `neurobrix>=0.8.2`.
- **The line numbers of `read` never end up in a file.** `read` shows each line after its number and a tab; a text
  given to `replace` or `insert` (or `edit`) whose adjacent lines carry those numbers is refused by name when the
  file's own lines do not (a table with an id column takes them), nothing changes, and the model writes the lines
  again without them. The tool descriptions say it too.

## 0.1.1 (2026-12-02)

- **macOS: the binary is signed with the project's Developer ID and notarized by Apple,** in the `.tar.gz` and in
  the wheels alike (the wheel carries the very binary that was notarized). Gatekeeper accepts a downloaded copy
  (`spctl -a -vv nibux`: `source=Notarized Developer ID`); the `xattr` step is no longer needed.
- **`nibux engine setup`** refuses before anything runs on a machine the local engine does not run on, and installs
  nothing (exit 64).
- The documentation says that the engine's own setup, `neurobrix setup`, runs once after the engine is installed,
  and that `nibux engine setup` runs it.
- Releases: each package reaches PyPI from its own job (trusted publishing), checked against the release's
  `.sha256`, whose one line must name its own wheel.

## 0.1.0 (2026-12-02)

The first release of NBX Code: a coding agent for your terminal, for open models served on your own hardware. The
command is `nibux`, one Rust binary.

### Install

    pip install nbx-code        # or: pip install nibux, the same command under its own name

Wheels for Linux (x86_64 and aarch64, manylinux 2.28), macOS (arm64 and x86_64) and Windows (x86_64 and arm64), each
with a SHA-256 file. The wheel carries the binary alone and depends on the engine, `neurobrix>=0.7.6`;
`nibux engine setup` then runs NeuroBrix's own setup for your GPU. On Windows, `packaging/install.ps1` installs the
binary from the release's zip without Python.

### What it does

- **Chat and one-shot tasks** (`nibux chat`, `nibux exec`) against any OpenAI-compatible server, first of all
  `neurobrix serve`; llama.cpp and Ollama work too.
- **Every command in a sandbox the system enforces:** bubblewrap, seccomp and Landlock on Linux, Seatbelt on macOS,
  an AppContainer inside a Job Object on Windows. Two levels (`read-only`, `project`); your secrets and personal
  folders are unreadable at both; at the project level `.git` and `.nibux` stay read-only, and one reached by another
  name (a link, a hard link, a `gitdir:` in the project) is refused by name. Commands' network is off, or goes through a proxy that allows only the hosts you
  name (Linux and macOS).
- **Approval modes and permission rules** for what runs without asking; trust on first use for a project's own
  rules, hooks and servers.
- **Project memory** (`nibux.md`), rules, skills, commands and subagents (one worktree each).
- **MCP servers** over stdio and HTTP/HTTPS, plugins and hooks.
- **A journal of every session**, checked by `nibux verify`; sessions resume and continue.
- **The NeuroBrix hub:** `nibux login` (device login), `nibux models` and `nibux models get`, which asks you to
  accept a model's licence in the terminal before it downloads and checks the file's SHA-256.
- **Updates:** at most once a day, in the background, nibux says when a newer release is out; `nibux update` checks
  now. `"update_check": false` turns it off.

### Known limits

- No web tool and no git tool: git runs through `shell`, and `.git` stays read-only.
- Permission rules come from files only.
- Subagents run one at a time; their steps are in their journal, not shown live.
- MCP: no OAuth, resources or prompts.
- Windows: the proxied network for commands is refused by name in this version; commands run in Windows PowerShell.
- `--effort` on NeuroBrix serve is not sent unless `effort_param: chat_template_kwargs` asks it (the engine refuses
  the switch for a model whose template lacks it); `--effort off` is never sent as `chat_template_kwargs`.
- macOS: the `.tar.gz` is signed ad hoc, not notarized: a downloaded copy needs `xattr -d com.apple.quarantine
  nibux` (pip installs need nothing).
- The documentation lists each system's limits: [docs/sandbox.md](docs/sandbox.md).

Release candidates (to try before the release; not on PyPI): 0.1.0rc1 (2026-12-02); 0.1.0rc2 (2026-12-02), where a
`.git` or `.nibux` reached by another name (a link, a hard link of its files) is refused by name; 0.1.0rc3
(2026-12-02), where `--effort off` no longer fails a first turn on NeuroBrix serve, and an answer is
whole at its end marker (a connection reset after it no longer fails the turn). Since rc3: a file or folder in
`.git`, `.git/hooks` or `.nibux` that is a link, and a `.git` file naming a folder of the project, are refused by
name too.
