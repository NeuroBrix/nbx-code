# The sandbox

Every command NBX Code runs, every file it writes for the model, every hook and every MCP server it starts runs under a
profile the operating system enforces. NBX Code never runs a command without one: where none is available, it says
so by name and runs nothing.

## Two levels

- `--level project` (the default): the command may write in the project, never in `.git` or `.nibux`. They are kept
  read-only by their own names, so no command runs at this level (refused by name, on every system) when another name
  reaches them: `.git` or `.nibux` is a link (a symbolic link or a junction, to a folder inside the project or
  outside it, or to nothing yet); a file or folder directly in `.git`, in `.git/hooks` or directly in `.nibux` is a
  link (`.git/config` linked to a file of the project, a hook linked to a script of the project); `.git` is a file
  whose `gitdir:` names a folder inside the project (a worktree's or a submodule's names one outside: it runs); or,
  on Linux and macOS, a file directly in `.git`, in `.git/hooks` or directly in `.nibux` has a second name (a hard
  link). A command could otherwise change them through that other name, and plant a git hook or a git setting
  (`core.hooksPath`, `core.fsmonitor`) that your own git then runs outside the sandbox. Put the file itself there
  (copy the hook script into `.git/hooks`), or use `--level read-only`.
- `--level read-only`: the command writes only in a private temporary directory.

At both levels:
- **Your secrets are unreadable:** `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`, `~/.config/gh`, `~/.config/gcloud`,
  `~/.docker`, `~/.kube`, `~/.npmrc`, `~/.pypirc`, `~/.git-credentials`, `~/.config/git/credentials`, `~/.azure`, `~/.vault-token`, `~/.terraform.d`, the keychains, on Windows also the same tools' folders under `AppData\Roaming` (GitHub CLI, gcloud, gnupg, NuGet) and the system's credential stores and keys (`Microsoft\Credentials`, `Microsoft\Protect`), NBX Code's own `~/.nibux/settings.json`,
  `mcp.json`, `hooks.json`, `trusted.json` and `hub.json` (they may hold a key, a proxy's credentials or a token;
  `hub.json` holds your [hub login](hub.md)), and the
  project's secret files (`.env*`, `*.pem`, `id_*`, in any case).
- **Your personal folders** (Documents, Downloads, Desktop, Pictures and the like) are not readable unless you open
  one with `--read FOLDER`. A project that lives inside one stays readable.
- **Environment variables** whose names say they hold a secret are removed from every command's environment, and so
  are NBX Code's own settings variables (`NIBUX_PROXY`, `NIBUX_MODEL`…); their values are kept out of the journal.
- **The network is closed** unless you open it (below).

A secret file, at the project level:

```
…
›  Run: cat .env
▸ shell  cat .env
│ cat: .env: Permission denied
│
│ [exit code 1]
── turn 1 · 2.7 s ──────────────────────────────────────────────────────────────────────────────────
● It seems that the .env file is not accessible due to permission issues. Let's try running the
  command with sudo to see if that resolves the issue.

  Run: sudo cat .env
…
```

(The model only suggested `sudo` in its text; nothing ran. Even if it ran, `sudo` would not get past the sandbox.)

A write at the read-only level (`--level read-only`):

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox read-only

›  Run: echo hello > hello.txt
▸ shell  echo hello > hello.txt
│ /bin/sh: 3: cannot create hello.txt: Read-only file system
│
│ [exit code 2]
── turn 1 · 3.0 s ──────────────────────────────────────────────────────────────────────────────────
…
```

## The network

Closed by default:

```
…
›  Run: curl -sS -o /dev/null -w '%{http_code}' https://pypi.org/simple/
▸ shell  curl -sS -o /dev/null -w '%{http_code}' https://pypi.org/simple/
│ curl: (6) Could not resolve host: pypi.org
│ 000
│ [exit code 6]
── turn 1 · 5.4 s ──────────────────────────────────────────────────────────────────────────────────
…
```

`--network proxy` opens it only through a proxy NBX Code runs, to the hosts listed in `~/.nibux/network.json` or
`<project>/.nibux/network.json`:

```json
{"allow": ["pypi.org", "*.pythonhosted.org"]}
```

With `pypi.org` listed, the same command:

```
…
›  Run: curl -sS -o /dev/null -w '%{http_code}' https://pypi.org/simple/
▸ shell  curl -sS -o /dev/null -w '%{http_code}' https://pypi.org/simple/
│ 200
│ [network] pypi.org:443 allowed (970 bytes out, 0 bytes in)
── turn 1 · 5.9 s ──────────────────────────────────────────────────────────────────────────────────
…
```

Every connection is shown with its result and kept in the journal. Any other host is refused, with the file that
would allow it. (A project's `network.json` widens what may be reached, so it is asked about first: see
[trust.md](trust.md).)

## Two proxies

Two different proxies can be at work in a session, and they do not meet:
- **The commands' proxy** (`--network proxy`, above): one NBX Code runs for the session, the only way out of the
  sandbox for the commands the model runs, the hooks and the stdio MCP servers, with your allow-list. Inside the
  sandbox, `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` (and lower case) name it and `NO_PROXY` is emptied, whatever your
  own variables say. It connects to the allowed hosts directly: it does not go through your own proxy. Your own
  proxy variables never reach a command, at any level (they may carry credentials).
- **The proxy of NBX Code's own connections** (your `HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY`, or the setting
  `proxy`): the way NBX Code itself reaches the model's server and the HTTP MCP servers
  ([exec-and-chat.md](exec-and-chat.md#behind-a-proxy)). No command goes through it. An HTTP MCP server's host still
  obeys the network level and its allow-list when it is reached through it.

So behind a company proxy, the model's server and HTTP MCP servers are reached through it; the commands reach only
the hosts the session's own proxy can reach directly.

## On each system

| system | how |
|---|---|
| Linux | bubblewrap (no root needed): both levels, and the proxied network. Without bubblewrap, Landlock and seccomp run the read-only level; the project level and the proxy are refused by name, with the way (install bubblewrap, or `--level read-only`). Neither: a refusal by name. |
| macOS | Seatbelt: both levels. |
| Windows | an AppContainer and a Job Object (no administrator needed): both levels, the network closed. The proxied network is refused by name (below). Inside WSL2, the Linux sandbox runs. |

## On Windows

A command is a Windows PowerShell 5.1 script, run by `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`
(its full path, whatever `PATH` says), reading and writing UTF-8. It runs in an AppContainer, a kind of process
Windows gives no network and no file to, except where a file's access list names the container:

- **What a command reads:** Windows itself and the programs installed for everyone (`C:\Windows`,
  `C:\Program Files`), the project, its private temporary directory, and each folder opened with `--read FOLDER`.
  **Nothing else under your profile**, whatever the network level: not your documents, not `~/.ssh`. So a tool
  installed under your profile (`%USERPROFILE%\.cargo`, `%LOCALAPPDATA%\Programs\Python`, `%APPDATA%\npm`, scoop,
  nvm) does not start until its folder is opened: `--read %USERPROFILE%\.cargo`. The project's secret files
  (`.env*`, `*.pem`, `id_*`) are not read, and a secret under an opened folder stays closed.
- **A Microsoft Store program** (Python from the Store, `winget`...) is on the `PATH` as an app alias in
  `%LOCALAPPDATA%\Microsoft\WindowsApps`, which leads to a program under `C:\Program Files\WindowsApps`: Windows gives
  that folder only to the program's own package, so no command in the sandbox starts it, and `--read` cannot open
  it. NBX Code reads the alias folder on the `PATH` before the command starts: a command that calls one of its names
  (`python`, `python3`, `py`) is refused with that reason instead of PowerShell's "not recognized", and a program
  started directly (an MCP server) is refused by name before it runs. The way out: Python from python.org installed
  for all users (`C:\Program Files\Python3XX`, read by every command), or installed for yourself and opened:
  `--read %LOCALAPPDATA%\Programs\Python`. A program found earlier on the `PATH` than the alias folder runs as usual.
- **What it writes:** at the project level the project, never `.git` nor `.nibux` (a missing one is made empty
  while NBX Code runs, so that no command makes it; if either is a link, no command runs at this level, refused by
  name); at both levels its private temporary directory (`TEMP`, `TMP`), removed after the command.
- **The network:** closed. `--network proxy` is refused by name on Windows in this version, with the way out
  (`--network none`): an AppContainer reaches a proxy on the same machine only with an exemption an administrator
  gives.
- **Stopping:** the command and everything it started are in one Job Object: the time limit, Ctrl-C and the end
  of NBX Code stop them all.
- **Its environment:** what NBX Code gives every command, plus the few variables no Windows program starts
  without (`SystemRoot`, `windir`, `SystemDrive`, `ComSpec`, `PATHEXT`). `TEMP`, `TMP` and `LOCALAPPDATA` name the
  private directory, never your own.

### Inside a command: the project is also `Project:\`

The container cannot look at `C:\` nor at `C:\Users`, and PowerShell wants to before it accepts a location under
them. So NBX Code makes the project a PowerShell drive, `Project:`, and starts the command there:

```
PS> Get-Location            Project:\
PS> (Get-Location).ProviderPath     C:\Users\you\work\project\
```

- Relative paths, `cd sub`, `cd ..`, and programs you run (they start in the real folder) work as usual.
- `Set-Location` also takes the project's real path (`cd C:\Users\you\work\project\src`).
- A path printed by PowerShell may read `Project:\src\main.rs`; a program that is not PowerShell does not know that
  name: give it a relative path (the real folder is `(Get-Location).ProviderPath`).
- The script's exit code is its `exit`, or 1 when its last statement failed; to pass on a program's own, end with
  `exit $LASTEXITCODE`.
- The commands of PowerShell's own modules under `System32` are there (`Get-Content`, `Get-ChildItem`,
  `Get-Acl`…); modules installed elsewhere (`C:\Program Files\WindowsPowerShell\Modules`, your
  profile) are not loaded.

### What NBX Code changes on disk, and puts back

Each project has AppContainers of its own, one per level: `nibux.project.<id>` and `nibux.read-only.<id>`, where
`<id>` is drawn from the project's path (the start of its SHA-256), so a project gets the same ones in every NBX
Code you run, and two projects never share one. A command reaches only its own project and the folders opened for
it: never another project, whether this NBX Code gave it (a subagent working in a worktree, which is a project of
its own) or another NBX Code of yours did. Windows creates a process in a container only once a profile of that name
is registered for your account, so NBX Code registers it when it gives the project, and deletes it when it puts the
project back: no profile is left in your registry.

To give its container the project, NBX Code changes access lists:

- first, `.git`, `.nibux` and each secret file are cut out of the project: their access lists stop inheriting from
  it (a copy of every inherited entry is kept, so your own rights do not change), without any container's entry -
  `.git` and `.nibux` keep one for reading, for the project's own containers only. (A "deny" entry does not do this:
  Windows ignores one that names an AppContainer.) This comes before the project is given, so there is no instant at
  which they inherit the container's access;
- then the project (and each folder opened with `--read`) gets an entry for the container, which Windows carries to
  every file in it - between one and two seconds for a project of 10 000 files on the CI's Windows machines, once, at
  the first command (and about as long to take back at the end).

Links: a secret file that is a link (a symbolic link, a junction) is followed to where it leads, and cut there only
if that place is in the project or an opened folder; elsewhere no container reaches it, and NBX Code leaves it
alone. NBX Code reads and writes an access list through the file itself, never through a link: it never changes the
access list of what a link points to, and a path reached through a link in a folder above it is refused by name.

Each change is first written in a ledger under `~/.nibux` (`sandbox-acl-<process>-<time>.txt`: the path, and the
list as it was; the profiles registered), which NBX Code marks as its own for as long as it runs (it holds
`sandbox-acl-<process>-<time>.held` open). A ledger is rewritten as a whole only through a new file that then takes
its name, so a ledger is always whole. What was changed is put back, and the profiles deleted, when the project is
released: when a subagent that worked in a worktree ends, when the session ends, and at the latest when NBX Code
ends. If NBX Code is killed, the next one you start puts back what the killed one left (and deletes its profiles),
before it does anything else. Since the next NBX Code does what a ledger says, no command may write one: when your
project holds your home folder, the home's `.nibux` (the ledgers, the lock) is out of every command's reach, read
included. Two NBX Code of yours change these lists only while holding `~/.nibux/sandbox.lock`: one putting a project
back never falls between the other's steps. A session that finds a change already made by another (a cut `.env`, a
given folder) writes it in its own ledger too, and an ending session never undoes a change another living session
still holds: the last one to end puts it back. A change that could not be put back stays in the ledger and is tried
again. If the ledger cannot be written, no command runs (refused by name). `icacls <project>`
shows the entry while NBX Code runs: a line naming an identifier that starts with `S-1-15-2-`.

## Limits

- On Linux, a long-running MCP server sees the project as it was when it started: a secret file created later in
  the session is readable by that server.
- An HTTP MCP server is reached by NBX Code itself, not through the sandbox or the proxy, but under the same rule:
  one on this machine (loopback) always; another host only with `--network proxy` and the host in `network.json`
  (see [mcp.md](mcp.md)).
- There is no mode that lets the agent act outside the project.
- `.git` and `.nibux` reached by another name: the links and hard links looked for are those directly in `.git`,
  in `.git/hooks` and directly in `.nibux`, before each command; a link or a hard link deeper (`git clone --local` links the
  objects) is not looked for, and one a command makes during its own run is seen only before the next command.
- Files of the project that your tools run later are files of the project, which a command may write at the project
  level: the folder `core.hooksPath` names when it lies in the
  project (husky's `.husky`, say), a `Makefile`, a `package.json` script. Read what a session changed before you run
  them (`git diff`), or use `--level read-only`.
- On Windows:
  - the proxied network is not available in this version;
  - a tool installed under your profile needs its folder opened with `--read`;
  - `Remove-Item`, `Rename-Item` and `Move-Item` are given their item by its real path (PowerShell otherwise looks
    at every folder from `C:\` down, and is refused); they take `-Path`, `-LiteralPath`, `-Destination`, `-Filter`,
    `-Include`, `-Exclude`, `-Recurse`, `-Force`, `-PassThru`, `-WhatIf`, `-Confirm`, not their rarer parameters;
  - `cmd /c dir` fails in the container ("Access is denied"), anywhere: use PowerShell's `dir` (`Get-ChildItem`);
  - on Windows Server 2025, Git for Windows does not start in the container (it "could not open '/dev/null'");
    on Windows 11 it does;
  - a long-running MCP server is started directly (found on the `PATH` given to it), without what is set up for a
    command (`Project:`, the modules); one that is a batch file (`npx.cmd`) is refused by name - start the program
    it calls (`node …\npx-cli.js`), or `cmd.exe /d /c npx …`;
  - a command longer than about 32 000 characters is refused by name (its text is one command line for Windows);
  - a project on a volume that keeps no permissions (FAT, exFAT) is refused by name;
  - while NBX Code runs, a change you make to the access list of the project is not carried into `.git`, `.nibux`
    or a secret file, and one you make to theirs is undone when NBX Code ends;
  - two NBX Code running in the same project at once share its containers; what both hold stays until the last of
    them ends;
  - a project inside another project (a folder of it, given as a project on its own) is reached by the commands of
    the outer one, as any folder of the outer project is.
- Of what a command (a shell call, a hook, the editor's read) prints, NBX Code keeps the first 16 MiB and the last
  8 KiB; what lies between is counted and said where it was cut. The model sees at most 30 000 bytes of it. The
  editor refuses a file larger than that bound by name and leaves it unchanged: it never writes back a cut file.
