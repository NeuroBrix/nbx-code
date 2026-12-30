# The engine's setup and updates

Two commands look after what is installed around `nibux`: `nibux engine setup` sets up NeuroBrix, the engine that
serves the models, and `nibux update` tells you when a newer NBX Code is out. Neither installs NBX Code itself:
nibux never replaces its own binary.

## The packages

NBX Code is installed with pip, as one of two packages that give the same command:

- `nbx-code`: the wheel that carries the `nibux` binary (no Python code). It depends on `neurobrix>=0.8.2`, so pip
  installs the engine with it.
- `nibux`: another name for it. It holds nothing and depends on `nbx-code` at exactly its own version.

Both are built for Linux (x86_64 and aarch64, manylinux), macOS (arm64 and x86_64) and Windows (x86_64 and arm64).
Both are on PyPI (`pip install nbx-code`, or `pip install nibux`); [getting started](getting-started.md#1-install-nbx-code)
also builds them from a checkout.

The version is spelled as pip spells it: `nibux --version` says `nibux 0.1.2`, the version of the wheel
`nbx_code-0.1.2-…whl`.

## Setting up the engine: `nibux engine setup`

`nibux engine setup` does two things, in this order:

1. It installs the latest NeuroBrix, with the newest of each library its own requirements allow (nbxtensor and
   nbxgrammar among them): `python -m pip install --upgrade --upgrade-strategy eager neurobrix`, with the Python of
   the environment `neurobrix` belongs to. An engine installed before is brought up to date; one already the latest
   stays as it is. When there is no `neurobrix` yet, the Python next to `nibux` installs it there.
2. It runs NeuroBrix's own `neurobrix setup`, which chooses the build of torch that matches your GPU's driver and
   installs it. nibux runs that command and reports what it did; it never does the setup in its place.

    nibux engine setup

```
nibux engine setup: running /tmp/nbx/bin/python3 -m pip install --upgrade --upgrade-strategy eager neurobrix, outside the sandbox, with your rights: it installs the latest NeuroBrix into the Python environment neurobrix belongs to
Successfully installed neurobrix-0.8.2 (a stand-in for pip)
nibux engine setup: pip install exited with code 0
nibux engine setup: running /tmp/nbx/bin/neurobrix setup, outside the sandbox, with your rights: it installs the engine's libraries
NeuroBrix setup: this is a stand-in for the real one
nibux engine setup: neurobrix setup exited with code 0
```

(This run: nibux in `/tmp/nbx/bin`, beside stand-ins for `python3` and `neurobrix` that print one line each; the real
ones print their own reports there.)

pip's own settings in your environment apply as they always do (`PIP_INDEX_URL`, `PIP_FIND_LINKS`, `PIP_PRE`, a
`pip.conf`): to install a NeuroBrix release candidate from a folder of wheels, for instance,

    PIP_FIND_LINKS=/path/to/wheels PIP_PRE=1 nibux engine setup

Without them, pip takes the latest release from PyPI.

When pip cannot install the latest engine (no network, for one), nothing else runs: the command ends with pip's own
exit code, and an older engine is never set up in silence.

```
nibux engine setup: running /tmp/nbx/bin/python3 -m pip install --upgrade --upgrade-strategy eager neurobrix, outside the sandbox, with your rights: it installs the latest NeuroBrix into the Python environment neurobrix belongs to
ERROR: Could not find a version that satisfies the requirement neurobrix (a stand-in for pip)
nibux engine setup: pip install exited with code 1
nibux engine setup: the latest NeuroBrix could not be installed: neurobrix setup was not run
```

### Passing options to `neurobrix setup`

Everything after `--` goes to `neurobrix setup` exactly as you typed it, one argument for each one you gave: nibux
reads none of it, so an argument starting with `-` (even another `--`) is passed too, and one with a space stays one
argument.

    nibux engine setup -- --help
    nibux engine setup -- --branch pytorch

The line before `neurobrix setup`'s output shows the exact command that runs: the program and each argument, quoted only when it has to be (on
Linux and macOS as a POSIX shell quotes, in single quotes; on Windows with double quotes), so you can read
what runs, or type it again yourself:

```
nibux engine setup: running /tmp/nbx/bin/neurobrix setup --branch pytorch, outside the sandbox, with your rights: it installs the engine's libraries
```

Before `--`, `nibux engine setup` takes nothing of its own but `--help`, which prints nibux's own usage: an option given
there (`nibux engine setup --plan-only`) is refused by name, with where it goes (`nibux engine setup -- --plan-only`), and
nothing runs. No other nibux command takes
`--`. Which options `neurobrix setup` takes is NeuroBrix's to say: `nibux engine setup -- --help` asks it.

- **Which `neurobrix`.** The one installed next to `nibux` first (the same environment's `bin` folder, `Scripts` on
  Windows: pip puts both there), else the first on your `PATH` (a relative `PATH` entry is passed over). On Windows
  it looks for `neurobrix.exe`, then `neurobrix.cmd` and `neurobrix.bat`.
- **Which Python.** The one next to that `neurobrix` (`python3`, then `python`; `python.exe` on Windows), as in a
  virtual environment; else, on Linux and macOS, the Python named on the first line of the `neurobrix` script, as pip
  writes it. pip runs from that Python's own folder, never from your project's: `python -m` reads modules from the
  folder it starts in, and a project's files never choose the program. With no `neurobrix` anywhere, it is the Python
  next to `nibux`: pip installs the engine into that environment, then its `neurobrix setup` runs.
- **When the engine sets itself up elsewhere.** `neurobrix setup` may prepare another Python environment than its own
  (one whose Python has a torch build for your GPU), and names the `neurobrix` to use from then on in its last line,
  `NBX-ENGINE-PATH <path>`. nibux reads that line, says so and keeps the path in `~/.nibux/engine`:
  [`nibux models get`](hub.md) then runs that `neurobrix` first, as long as it is there. A later `nibux engine setup`
  that ends well without naming one forgets it. `nibux engine setup` itself always starts from the usual search above.
- **None found**, and no Python next to `nibux` to install it with (the release's `.tar.gz`, for one), is refused by
  name, with where it looked and the line that installs it (exit 64):

  ```
  nibux: neurobrix was found neither next to nibux (/tmp/nbx/bin) nor on PATH: install NeuroBrix in the Python environment nibux is installed in, with python -m pip install --upgrade --upgrade-strategy eager neurobrix, then run nibux engine setup again
  ```

  And when `neurobrix` is there but not its Python (exit 64):

  ```
  nibux: the Python that /tmp/nbx/bin/neurobrix belongs to was found neither next to it nor in its first line: run python -m pip install --upgrade --upgrade-strategy eager neurobrix with that Python, then neurobrix setup
  ```

- **On a machine the local engine does not run on** it is refused before anything runs (exit 64):

  ```
  nibux: This application does not run on this machine
  ```

- **Outside the sandbox.** Unlike every command the model runs, `neurobrix setup` is not confined: it installs
  packages into your Python environment, so it runs with your own rights, your environment and your terminal (it
  may ask you questions). The command's first line says so.
- **Exit code**: `neurobrix setup`'s own; 4 when it could not be started or ended without a code (killed).

`nibux engine setup` takes no option of its own (only what follows `--`, for `neurobrix setup`) and reads no
project file.

## The update check

Once a day at most, nibux asks the package index whether a newer `nbx-code` is out. When an earlier check found one,
the next command says it in one line on standard error, before its own output:

```
nibux: nbx-code 0.2.0 is out (this is 0.1.0): upgrade with python -m pip install -U nbx-code (the setting update_check false turns this notice off)
```

- **It never slows a command.** The check runs in the background, in a process of its own that nibux starts and
  never waits for: the command you typed runs at once, whether the index answers in a second, in a minute or never.
  What it finds is shown on a later run.
- **Once a day.** The time of the last check is kept in `~/.nibux/update.json` before the check starts, so the other
  runs of that day ask nothing, whether the index answered or not. The file holds the index asked, when, and the
  latest version seen; it is written as a new file renamed over the old one, and never read through a link.
- **Never inside a JSON stream.** Under `nibux exec --output-format json` or `stream-json` (the default of `exec`)
  nothing is printed; the line is shown by `chat`, `exec --output-format text`, and the other commands.
- **What is sent.** One `GET https://pypi.org/pypi/nbx-code/json`, with the headers `Host`, `Accept`,
  `Connection: close` and `User-Agent: nibux/<version>`: no account, no machine identifier, nothing of your projects
  or sessions. PyPI sees the address the request comes from, as it does for any `pip install`. The request goes
  through your proxy and TLS settings (`proxy`, `HTTPS_PROXY`, `tls_roots`, `ca_file`, `SSL_CERT_FILE`), as nibux's
  other connections do.
- **Turning it off.** The setting `update_check`:

  ```json
  {"update_check": false}
  ```

  in `~/.nibux/settings.json`, or `NIBUX_UPDATE_CHECK=false`, or `--update-check false` on the command line of `exec`
  or `chat`. Off, no request is made and no notice is shown.
- **Another index.** The setting `update_index` (default `https://pypi.org`) names the index asked, for a mirror
  that serves PyPI's JSON API.
- **Yours alone.** `update_check` and `update_index` are the person's settings: a project's
  `.nibux/settings.json` or `settings.local.json` that sets either is refused by name (a project must not turn your
  checks on or off, nor send them elsewhere).

## Checking now: `nibux update`

`nibux update` asks the index now, in the foreground, and says both versions and how to upgrade:

```
installed: nbx-code 0.1.0
latest on http://127.0.0.1:8933: nbx-code 0.2.0
to upgrade, in the Python environment nibux is installed in:
  python -m pip install -U nbx-code
or, when you installed it as the package nibux:
  python -m pip install -U nibux
(nibux installs nothing itself)
```

(This run: `--update-index http://127.0.0.1:8933`, a local server answering PyPI's JSON with a version 0.2.0,
newer than any release.)

It installs nothing: you run the pip line yourself, in the environment nibux is installed in. It asks even when
`update_check` is false (you asked), and keeps its answer in `~/.nibux/update.json` like the daily check. It takes
`--update-index`, `--tls-roots`, `--ca-file` and `--proxy`, and reads only your own settings, never a project's.

Exit codes: 0 the index answered (newer or not); 4 the index could not be reached, does not list `nbx-code`, or
answered outside its API; 64 a refusal before anything started (an option, a setting).
