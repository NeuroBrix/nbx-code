# The sandbox

Every command NBX Code runs, every file it writes for the model, every hook and every MCP server it starts runs under a
profile the operating system enforces. NBX Code never runs a command without one: where none is available, it says
so by name and runs nothing.

## Two levels

- `--level project` (the default): the command may write in the project, never in `.git` or `.nibux`. If `.git` or
  `.nibux` is a link to something that does not exist, no command runs at this level (refused by name): a command
  could create what the link points to, which nothing would keep read-only.
- `--level read-only`: the command writes only in a private temporary directory.

At both levels:
- **Your secrets are unreadable:** `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`, `~/.config/gh`, `~/.config/gcloud`,
  `~/.docker`, `~/.kube`, `~/.npmrc`, `~/.pypirc`, the keychains, and the project's secret files (`.env*`, `*.pem`,
  `id_*`).
- **Your personal folders** (Documents, Downloads, Desktop, Pictures and the like) are not readable unless you open
  one with `--read FOLDER`. A project that lives inside one stays readable.
- **Environment variables** whose names say they hold a secret are removed from every command's environment.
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
  nvm) does not start until its folder is opened: `--read %USERPROFILE%\.cargo`.
- **What it writes:** at the project level the project, never `.git` nor `.nibux` (a missing one is made empty
  while NBX Code runs, so that no command makes it; if either is a link, no command runs at this level, refused by
  name); at both levels its private temporary directory (`TEMP`, `TMP`).
- **The network:** closed. `--network proxy` is refused by name on Windows in this version, with the way out
  (`--network none`): an AppContainer reaches a proxy on the same machine only with an exemption an administrator
  gives.
- **Stopping:** the command and everything it started are in one Job Object: the time limit, Ctrl-C and the end
  of NBX Code stop them all.
- **Its environment:** what NBX Code gives every command, plus the few variables no Windows program starts
  without (`SystemRoot`, `windir`, `SystemDrive`, `ComSpec`, `PATHEXT`), and `TEMP` and `TMP` naming the private
  temporary directory.

To give the container the project, NBX Code adds entries to the project's access lists (and to those of the
folders opened with `--read`), for two identities of its own, `nibux.sandbox.project` and
`nibux.sandbox.read-only` (one per level: Windows registers them as AppContainer profiles of your account). The
entries are added once, at the first command — Windows carries them to every file of the project, which takes
time on a large one — and removed when NBX Code ends. If NBX Code is killed, the next one you start removes what
the killed one left. `icacls <project>` shows them while NBX Code runs: a line naming an identifier that starts with
`S-1-15-2-`.

## Limits

- On Linux, a long-running MCP server sees the project as it was when it started: a secret file created later in
  the session is readable by that server.
- An HTTP MCP server is reached by NBX Code itself, not through the sandbox or the proxy, but under the same rule:
  one on this machine (loopback) always; another host only with `--network proxy` and the host in `network.json`
  (see [mcp.md](mcp.md)).
- There is no mode that lets the agent act outside the project.
- On Windows: the proxied network is not available in this version; a tool installed under your profile needs
  its folder opened with `--read`; a long-running MCP server is started directly (found on the `PATH` given to
  it), and one that is a batch file (`npx.cmd`) is refused by name — start the program it calls
  (`node …\npx-cli.js`), or `cmd.exe /d /c npx …`; a command longer than about 12 000 characters is refused by
  name (its text is one command line for Windows); a project on a volume that keeps no permissions (FAT, exFAT)
  is refused by name; two NBX Code running in the same project at once share the container's access to it, and the
  first to end takes it back (the other gives it again at its next command).
- Of what a command (a shell call, a hook, the editor's read) prints, NBX Code keeps the first 16 MiB and the last
  8 KiB; what lies between is counted and said where it was cut. The model sees at most 30 000 bytes of it. The
  editor refuses a file larger than that bound by name and leaves it unchanged: it never writes back a cut file.
