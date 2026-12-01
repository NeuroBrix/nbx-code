# Logging in to the NeuroBrix hub

`nibux login` connects NBX Code to your account on the [NeuroBrix hub](https://neurobrix.org). With it, nibux can
say who you are (`nibux whoami`) and list the models the hub offers for the coding agent (`nibux models`). Logging in
is optional: every other command works without it, and nothing is sent to the hub unless you run one of the four
commands on this page.

The examples below were run for real against a test hub on this machine (on `127.0.0.1`); against the real hub only
the address differs.

## Logging in

```text
$ nibux login
Logging in to https://neurobrix.org.
Your one-time code: WDJB-MJHT
Open https://neurobrix.org/device and type the code there, or open https://neurobrix.org/device?user_code=WDJB-MJHT
Waiting for the code to be confirmed on the hub (Ctrl-C stops)...
logged in as Ana on https://neurobrix.org, expires on 2026-12-31
```

What happens, step by step (this is the "device login" that the GitHub CLI also uses, the OAuth 2.0 Device
Authorization Grant, RFC 8628):

1. nibux asks the hub for a one-time code.
2. It shows you the code and the page to type it on. When nibux runs at a terminal it also tries to open the page in
   your browser (`xdg-open` on Linux, `open` on macOS, the URL handler on Windows). If no browser opens, copy the
   address yourself: the login works the same way. When nibux runs in a script, it opens nothing. nibux opens the page
   only when it is on the hub you log in to (the same scheme, host and port); a page elsewhere is shown, marked as
   such, and never opened. What the hub sends is shown escaped: it cannot redraw your terminal.
3. On that page you sign in to your hub account (or create one), check that the code matches, and confirm. The page
   names the client ("NBX Code") and what it may do.
4. Meanwhile nibux asks the hub every few seconds whether you confirmed. When the hub asks it to slow down, it waits
   5 seconds longer between two questions. Ctrl-C stops the wait (exit code 5); you are then not logged in.
5. Once you confirm, the hub gives nibux a token, and nibux keeps it in `~/.nibux/hub.json`.

If you refuse the code on the hub's page, or do not confirm it before it expires (15 minutes), nibux says so and
you are not logged in (exit code 1). Run `nibux login` again.

A login lasts 30 days. There is no silent renewal: when it expires, the first command that uses it says so by name,
removes `~/.nibux/hub.json` (it can never be used again), and you run `nibux login` again:

```text
nibux: your login on https://neurobrix.org expired: ~/.nibux/hub.json removed; log in again with `nibux login`
```

The same happens when the hub no longer knows the token (you revoked it on the account page, for instance): "the hub
… no longer knows this token". Any other refusal of the login says to log in again and leaves the file alone.

## Where the token lives

The token is kept in one file, `~/.nibux/hub.json`, with the hub's address, when the token expires, and your account's
id and display name:

```text
$ ls -l ~/.nibux/hub.json
-rw------- hub.json
```

- **Only you can read it.** On Linux and macOS the file is created with mode `0600`. On Windows it lives in your profile
  folder, which only your account can open.
- **No command nibux runs can read it.** The sandbox hides it from every command, hook and MCP server, at every level,
  as it hides `~/.ssh` ([the sandbox](sandbox.md)).
- **It is never shown.** The token is never printed, never written to a session's journal, and never put in an error
  message. Where nibux must refer to it, it writes `nbxu_…` and the last 4 characters at most.
- **It goes to one hub only.** The token is sent to the hub that gave it and to no other. If you ask for another hub
  (`--hub-url`) while logged in on one, nibux refuses by name instead of sending your token there.
- **A link is refused.** If `~/.nibux/hub.json` is a symbolic link, nibux neither reads nor writes through it and
  says so; remove the link, then log in again.
- The file is written as a new file next to it and then renamed over it, so a crash never leaves half a token.

## Who am I, and which models

```text
$ nibux whoami
logged in as Ana on https://neurobrix.org, expires on 2026-12-31

$ nibux models
Qwen/Qwen2.5-Coder-7B-Instruct  family llm, parameters 7.6B, size 15.2 GB, context 32768, tools json, vision no, licence apache-2.0
```

`nibux whoami` asks the hub who the token belongs to and until when. Not logged in, it says so and ends with exit code
1.

`nibux models` lists the models the hub lets the coding agent use: models whose container declares tool calls, text
output and a large enough context. Each line shows what the hub says about the model: its family, size in parameters
and on disk, the context the engine serves, the tool-call dialect, whether it reads images, and its licence. A field
the hub leaves empty (parameters, licence) is left out.

NBX Code reads the hub's answers exactly as the hub publishes them (field names, types, times in RFC 3339 UTC). An
answer of another shape is refused by name ("… the hub gave has no …", "… a field nibux does not know: …"), never
guessed at: update NBX Code when the hub's answers change.

## Logging out

```text
$ nibux logout
logged out of https://neurobrix.org: the token was revoked on the hub and ~/.nibux/hub.json removed
```

`nibux logout` first asks the hub to revoke the token, so it stops working everywhere, then removes
`~/.nibux/hub.json`. If the hub cannot be reached, the file is removed all the same, and nibux tells you the token was
**not** revoked: it stays valid until it expires, or until you revoke it yourself on the hub's account page
(`https://neurobrix.org/account`, the sessions list). That case ends with exit code 4.

You can also revoke any of your NBX Code logins from that page at any time, for example for a machine you no longer
have.

## The `hub_url` setting

nibux logs in to `https://neurobrix.org` unless you name another hub:

- on the command line: `nibux login --hub-url https://hub.example.com`;
- in your own settings file `~/.nibux/settings.json`: `{"hub_url": "https://hub.example.com"}`;
- in the variable `NIBUX_HUB_URL`.

`hub_url` is **yours only**: a project's `.nibux/settings.json` or `.nibux/settings.local.json` cannot set it, and
nibux refuses such a file by name. Otherwise a repository you clone could send your login to a hub of its choosing.
The hub's commands do not read a project's settings files at all.

Plain `http://` is accepted for a hub on this machine. For a hub on another machine over plain `http://`, nibux
warns you once, because anyone on the network path could read the token:

```text
nibux: WARNING: your hub login (its token) goes to hub.example.invalid:8080 over plain http, in clear: anyone on the network path can read it; use https:// if the hub offers it
```

The connection to the hub follows the same rules as nibux's other connections: `--tls-roots`, `--ca-file` and
`SSL_CERT_FILE` for its certificate, `--proxy` and `HTTPS_PROXY` / `NO_PROXY` for a proxy
([`exec` and `chat`](exec-and-chat.md)). These four options, and `--hub-url`, are the only ones the hub's commands take.

## What is sent to the hub

Only when you run one of these commands, and only these requests:

| command | request | what it carries |
|---|---|---|
| `nibux login` | `POST /api/auth/device/code` | the client's name (`nibux`) and what it asks to do (`models:read agent`) |
| `nibux login` | `POST /api/auth/device/token`, every few seconds | the code the hub gave in the step before |
| `nibux whoami` | `GET /api/auth/whoami` | your token |
| `nibux models` | `GET /api/models?agent=1` | your token |
| `nibux logout` | `POST /api/auth/device/revoke` | your token |

Each request also says it comes from `nibux/<version>`. Nothing about your projects, files, sessions or machine is
sent.

## Licences

Some models come under a licence you must accept before you use them. A later version of nibux will fetch models from
the hub for you; before it does, it will show the model, its licence and where to read it, and go on only if you type
`yes` at the terminal. Anything else refuses, and without a terminal (a script) it always refuses: nibux never accepts a
licence for you. Your acceptance is then recorded on the hub for your account.

## Exit codes

| code | meaning |
|---|---|
| 0 | done |
| 1 | not logged in: no login, the hub no longer accepts it, or the code was refused or expired |
| 4 | failed: the hub could not be reached or gave an answer nibux does not understand (for `logout`: the file was removed, the token not revoked) |
| 5 | the login was stopped with Ctrl-C |
| 64 | refused before anything started: a wrong option, a setting, a hub that is not the login's, the token file's place |
