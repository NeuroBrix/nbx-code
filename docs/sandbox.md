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

## On each system

| system | how |
|---|---|
| Linux | bubblewrap (no root needed): both levels, and the proxied network. Without bubblewrap, Landlock and seccomp run the read-only level; the project level and the proxy are refused by name, with the way (install bubblewrap, or `--level read-only`). Neither: a refusal by name. |
| macOS | Seatbelt: both levels. |
| Windows | inside WSL2, where the Linux sandbox runs. Native Windows is refused with that instruction. |

## Limits

- On Linux, a long-running MCP server sees the project as it was when it started: a secret file created later in
  the session is readable by that server.
- An HTTP MCP server is reached by NBX Code itself, not through the sandbox or the proxy, but under the same rule:
  one on this machine (loopback) always; another host only with `--network proxy` and the host in `network.json`
  (see [mcp.md](mcp.md)).
- There is no mode that lets the agent act outside the project.
- Of what a command (a shell call, a hook, the editor's read) prints, NBX Code keeps the first 16 MiB and the last
  8 KiB; what lies between is counted and said where it was cut. The model sees at most 30 000 bytes of it. The
  editor refuses a file larger than that bound by name and leaves it unchanged: it never writes back a cut file.
