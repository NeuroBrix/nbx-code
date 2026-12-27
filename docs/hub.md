# Logging in to the NeuroBrix hub

`nibux login` connects NBX Code to your account on the [NeuroBrix hub](https://neurobrix.org). With it, nibux can
say who you are (`nibux whoami`), list the models the hub offers for the coding agent (`nibux models`), and fetch one
for the engine (`nibux models get`). Logging in is optional: every other command works without it, and nothing is
sent to the hub unless you run one of the commands on this page.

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

## Fetching a model: `nibux models get`

```text
$ nibux models get acme/coder-7b
The model acme/coder-7b comes under the licence Apache 2.0 (apache-2.0): https://neurobrix.org/licenses/apache-2.0
Read it, then type yes to accept it (anything else refuses): yes
the licence Apache 2.0 (apache-2.0) of acme/coder-7b is accepted: recorded on https://neurobrix.org for your account
fetching coder-7b.nbx for acme/coder-7b into /home/ana/.neurobrix/store
fetched 36 bytes of 36 bytes
acme/coder-7b: /home/ana/.neurobrix/store/coder-7b.nbx (36 bytes), sha256 e6e01bfc6ddb941d73f0b32474103c52b1b08839e99f54fff4a0da61d81f1659 (verified against the hub's)
nibux models get: running /home/ana/nbx/bin/neurobrix import --container /home/ana/.neurobrix/store/coder-7b.nbx --accept-license -- acme/coder-7b, outside the sandbox, with your rights: it installs the model into the engine's cache
…what neurobrix import says…
nibux models get: neurobrix import exited with code 0
```

(This run's addresses are rewritten to the real hub's; it ran against a test hub and a test file of 36 bytes. A real
model is many gigabytes: the `fetched` line counts up as it comes.)

What happens, step by step:

1. nibux reads the size of the model's file in the hub's list of the agent's models (what `nibux models` shows), then
   asks the hub for the file, with your token. A model not in that list, or listed without a size, is refused by name
   before its file is asked: nibux fetches a model only within the size the hub publishes for it. The model is named
   `org/name`, as `nibux models` lists it (letters, digits, `.`, `_`, `-`; neither part starting with `-`, which
   `neurobrix import` would read as an option); anything else is refused before anything is sent.
2. **A licence to accept.** When the model comes under a licence your account has not accepted yet, the hub says so
   (`403` with the error `license_not_accepted`, its one spelling: any other is a refusal nibux says as it is). nibux
   then asks the hub which licence it is, and shows you the model, the licence's name and the page to read it
   on (or says the hub has no licence page for it). Everything the hub names is shown escaped: it cannot redraw your
   terminal. You accept by typing `yes`, exactly; anything else refuses, nothing is sent to the hub, and nibux ends
   with exit code 1. Without a terminal (a script, a pipe) nobody can be asked, and nibux refuses by name: it never
   accepts a licence for you. Once you type `yes`, nibux records your acceptance on the hub for your account (once
   recorded, the hub does not ask again, on any machine), then asks for the file again, **once**. If the hub still
   refuses, nibux says so and stops; it never loops.
3. **The file.** The hub answers with a short-lived link to the file, on another host than the hub's (the storage
   that serves it). nibux fetches it:
   - **over https only**, the link and each redirection it leads to; an `http://` link is refused by name;
   - with your proxy and TLS settings, as every connection of nibux (`--proxy`, `HTTPS_PROXY`, `NO_PROXY`,
     `--tls-roots`, `--ca-file`, `SSL_CERT_FILE`);
   - **without your token**: it goes to the hub only, never to the host that serves the file;
   - under the file name the hub gives, checked first: a plain name ending in `.nbx` (letters, digits, `.`, `_`, `+`,
     `-`), never a folder, a `..` or a drive, nor a name Windows reads as a device (`CON`, `PRN`, `AUX`, `NUL`,
     `COM0`-`COM9`, `LPT0`-`LPT9`, in any case, as the whole name before its first dot: `nul.nbx`, `COM1.model.nbx`),
     on every system. Any other name is refused by name and nothing is fetched. The folder is always yours (below),
     never the hub's;
   - never over a file already at that name in the folder: nibux refuses by name before fetching anything, and says
     the `neurobrix import` command that installs the file already there (exit code 4); move it away to fetch the
     hub's again;
   - written as a new file beside its name, then renamed to it when complete, so an interrupted fetch never leaves a
     half file under the model's name. Ctrl-C stops the fetch: the partial file is removed (exit code 5);
   - never more bytes than the size the hub publishes: a host that declares more is refused before it sends the
     file, and one that sends more is stopped at the first byte over; the partial file is removed (exit code 4);
   - within a deadline for the whole transfer: 10 minutes, plus one second for each 256 KiB of the published size
     (an average of about 2 Mbit/s: a file of 61 GB has about 65 hours). It ends a host that keeps the connection
     open with a byte now and then, which the 30-second wait for each read alone would not; the partial file is
     removed (exit code 4);
   - its sha256 computed as it comes and compared with the one the hub states. The hub must state one: an answer
     without it is refused by name and nothing is fetched. A file that differs is removed, and nibux says both sums
     (exit code 4).
   A model the hub marks deprecated is said so, with why and since when; it is fetched all the same.
4. **The engine installs it.** nibux never unpacks a model itself: it runs
   `neurobrix import --container <file> -- <org/name>` (the model after `--`, so nothing in its name is read as an
   option): the `neurobrix` that [`nibux engine setup`](engine-and-updates.md) last set up when it named one, else the
   one next to `nibux`, then the one on your `PATH`; outside the sandbox, with the exact command shown first; nibux ends with its exit code. When your hub
   is not `https://neurobrix.org`, nibux adds `--registry <your hub>` so the engine checks the file against the same
   hub. `neurobrix import` keeps its own record of the licences accepted on this machine: when you typed `yes` to
   the licence in this same run, nibux adds `--accept-license`, so the engine records your answer instead of asking
   again; it never adds it otherwise (a licence accepted earlier on the hub leaves the engine free to ask). Without
   `neurobrix`, nibux says where the file is and the command to run once NeuroBrix is installed (exit code 0: the
   file is there).

### Where the file goes

By default, into **the engine's store**: the folder where `neurobrix import` keeps the `.nbx` files it downloads
itself. Why there:

- the engine already looks after it: `neurobrix list` shows the file, `neurobrix clean --store` frees the space;
- `neurobrix import --container` installs from it without copying it again, so a model of many gigabytes is on your
  disk once (plus the engine's cache it unpacks into);
- it is never in your project, where a file of that size does not belong.

nibux finds the store as the engine does: `NEUROBRIX_STORE`, else the `store` folder of `NEUROBRIX_HOME`, else what
`~/.neurobrix/config/paths.json` says (`store`, else its `home`'s `store`), else `~/.neurobrix/store` (created when
missing). A folder set there that does not exist is refused by name and never created: if it is a disk that is not
mounted, nibux will not fill your home instead. An engine installed before its `config` folder keeps the file at
`~/.neurobrix/paths.json` until it next starts, when it moves it into `config/`; while only that old file is there,
nibux refuses by name and asks you to run any `neurobrix` command once (for example `neurobrix info`).

To put the file elsewhere, name a folder that exists: `--download-folder /data/models` on the command line, or
`{"download_folder": "/data/models"}` in `~/.nibux/settings.json`, or `NIBUX_DOWNLOAD_FOLDER`. Like `hub_url`, it is
**yours only**: a project's settings file cannot set it. The file keeps its name there, and `neurobrix import
--container` installs it from there.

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
([`exec` and `chat`](exec-and-chat.md)). These four options, and `--hub-url`, are the only ones the hub's commands take
(`models get` also takes `--download-folder`).

## What is sent to the hub

Only when you run one of these commands, and only these requests:

| command | request | what it carries |
|---|---|---|
| `nibux login` | `POST /api/auth/device/code` | the client's name (`nibux`) and what it asks to do (`models:read agent`) |
| `nibux login` | `POST /api/auth/device/token`, every few seconds | the code the hub gave in the step before |
| `nibux whoami` | `GET /api/auth/whoami` | your token |
| `nibux models` | `GET /api/models?agent=1` | your token |
| `nibux logout` | `POST /api/auth/device/revoke` | your token |
| `nibux models get` | `GET /api/models?agent=1`, for the size of the model's file | your token |
| `nibux models get` | `GET /api/models/<org>/<name>/download` (twice at most) | your token |
| `nibux models get` | `GET /api/models/<org>/<name>/accept-license`, when the hub asks for the licence | your token |
| `nibux models get` | `POST /api/models/<org>/<name>/accept-license`, only after you typed `yes` | your token and `{"accept": true}` |

Each request also says it comes from `nibux/<version>`. Nothing about your projects, files, sessions or machine is
sent. The model's file itself is fetched from the link the hub gives, with a plain `GET` that carries no token and
nothing of yours.

## Licences

Some models come under a licence you must accept before you use them. `nibux models get` shows the model, its licence
and where to read it, and goes on only if you type `yes` at the terminal. Anything else refuses, and without a
terminal (a script) it always refuses: nibux never accepts a licence for you. Your acceptance is then recorded on the
hub for your account ([fetching a model](#fetching-a-model-nibux-models-get)).

## Exit codes

| code | meaning |
|---|---|
| 0 | done (for `models get`: the file is fetched, and there was no `neurobrix` to install it) |
| 1 | not logged in: no login, the hub no longer accepts it, or the code was refused or expired; for `models get`, also: the licence was not accepted |
| 4 | failed: the hub could not be reached, refused (an unknown model, a model withdrawn, a hub that cannot serve the file now: said with the hub's words), or gave an answer nibux does not understand (for `logout`: the file was removed, the token not revoked); for `models get`, also: the model is not in the hub's list for the agent, a file is already at the hub's file name, the file could not be fetched (larger than the hub publishes, or not done by its deadline), its name or its sha256 is not the hub's, or the hub still refused after the licence was accepted |
| 5 | the login, or the fetch of `models get`, was stopped with Ctrl-C (the partial file is removed) |
| 64 | refused before anything started: a wrong option, a setting, a hub that is not the login's, the token file's place, a model that is not `org/name`, a download folder that does not exist |

Once `models get` has the file and runs `neurobrix import`, it ends with `neurobrix import`'s own exit code.
