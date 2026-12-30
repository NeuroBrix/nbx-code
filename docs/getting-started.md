# Getting started

NBX Code is a coding agent for your terminal. The command is `nibux`. It talks to a model through any server that
speaks the OpenAI chat API: [NeuroBrix](https://github.com/NeuroBrix/neurobrix)'s `neurobrix serve`, llama.cpp's
`llama-server`, Ollama, vLLM and others.

Every example on this page was run for real, and its output is pasted as it came. A long output is cut only where
you see `…`.

## 1. Install NBX Code

From PyPI, in a virtual environment:

    python3 -m venv ~/nbx && ~/nbx/bin/pip install nbx-code
    ~/nbx/bin/nibux --version

```
nibux 0.1.2
```

Or build the packages from a checkout and install the wheel you built:

    packaging/build_local.sh path/to/maturin      # builds dist/: the binary, the two wheels, SHA256SUMS
    python3 -m venv ~/nbx && ~/nbx/bin/pip install dist/nbx_code-0.1.2-*.whl

The wheel only carries the `nibux` binary: there is no Python code in it. It depends on the engine,
`neurobrix>=0.8.2`, which pip installs with it (add `--no-deps` to install nibux alone, for a model served
elsewhere). The other wheel, `nibux-0.1.2-py3-none-any.whl`, is the same command under its own name: it holds
nothing and depends on `nbx-code` at exactly its version. `packaging/install_test.sh` checks a build the same way, in
a fresh environment, offline.

### On macOS

From 0.1.1 the macOS binary, in the release's `.tar.gz` and in the wheels, is signed with the project's Developer ID
and notarized by Apple: Gatekeeper accepts a copy downloaded with a web browser. Check it after unpacking:

    shasum -a 256 -c nibux-<version>-aarch64-apple-darwin.tar.gz.sha256
    tar xzf nibux-<version>-aarch64-apple-darwin.tar.gz
    spctl -a -vv nibux                 # accepted, source=Notarized Developer ID

A `.sha256` tells you the file arrived whole (integrity), not who made it (authenticity): it comes from the same
release page as the file, so whoever could change one could change the other. Take both from the project's release
page on GitHub, over HTTPS. On macOS the signature answers who made the binary (`spctl` above); the other systems'
files are not signed with a key of the project yet.

0.1.0's `.tar.gz` was signed ad hoc only: a downloaded copy needs `xattr -d com.apple.quarantine nibux` (pip installs
need nothing).

### On Windows

The same wheel exists for Windows (x86_64 and arm64), and so does the binary alone, without Python: the wheel on PyPI,
the zip on the project's GitHub release.

- **The wheel**, with Python 3.8 or later (`py` is Windows' Python launcher), in PowerShell:

      py -m venv $HOME\nbx
      & $HOME\nbx\Scripts\pip install nbx-code
      & $HOME\nbx\Scripts\nibux --version
      & $HOME\nbx\Scripts\nibux engine setup

- **The binary alone**: `packaging/install.ps1` takes the release's zip for your machine, checks it against the
  SHA-256 published beside it (a missing or different hash is refused before anything is written; that shows the zip
  arrived whole, not who made it, as said above for macOS), copies `nibux.exe`
  and its notices to `%LOCALAPPDATA%\Programs\NBX Code` and puts that folder on your PATH. It runs in Windows
  PowerShell 5.1, as Windows ships it, and in PowerShell 7:

      powershell -ExecutionPolicy Bypass -File install.ps1 -Version 0.1.2
      powershell -ExecutionPolicy Bypass -File install.ps1 -Archive .\nibux-0.1.2-x86_64-pc-windows-msvc.zip
      powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall

  `-Archive` takes a zip already here, its `.sha256` beside it; `-Destination` another folder; `-NoPath` leaves your
  PATH as it is. `-Uninstall` removes only the files it installed. The binary alone has no NeuroBrix beside it, so
  `nibux engine setup` is the wheel's: this route suits a model served elsewhere (llama.cpp, Ollama, another
  machine). `packaging/install_test.ps1` checks a build's zip the same way.

Then let NeuroBrix set itself up for your GPU and its driver:

    ~/nbx/bin/nibux engine setup

It installs the latest NeuroBrix and its libraries (`pip install --upgrade --upgrade-strategy eager neurobrix`, with
this environment's Python), then runs NeuroBrix's own `neurobrix setup`, the one installed next to `nibux`, outside the
sandbox (both install into this environment), and says what it ran and how each ended: this is the step that makes the engine ready, and running it
again later brings the engine up to date. When the engine needs another Python than this environment's, it prepares
one itself, and nibux remembers where. Once a day at most, nibux also checks in the background
whether a newer NBX Code is out, and says so on a later run; `nibux update` checks now. Both are described in
[engine-and-updates.md](engine-and-updates.md), with what the check sends and how to turn it off.

## 2. A project to try it on

The examples use a tiny Python project with one bug: `count_words` splits on single spaces, so a newline or a run
of spaces gives a wrong count, and one test fails.

```python
# wc.py
def count_words(text):
    """Number of words in text, words separated by any whitespace."""
    return len(text.split(" "))
```

NBX Code works in the folder you start it from: that folder is "the project". Commands run there, and files are
read and written there, inside a sandbox (see [sandbox.md](sandbox.md)).

## 3. With NeuroBrix

Install NeuroBrix (0.8.2 or later), import a model from the NeuroBrix hub, serve it with its OpenAI-compatible HTTP
API:

    pip install "neurobrix>=0.8.2"
    neurobrix import Qwen/Qwen2.5-Coder-7B-Instruct --accept-license
    neurobrix serve --model Qwen/Qwen2.5-Coder-7B-Instruct --http --http-port 8765

```
Qwen/Qwen2.5-Coder-7B-Instruct · CODE · 14.8 GB · license: Apache 2.0
…
Installed Qwen/Qwen2.5-Coder-7B-Instruct · run: neurobrix run --model Qwen/Qwen2.5-Coder-7B-Instruct --prompt "..."
```

(This run: NeuroBrix from PyPI, on a machine with two 16 GB GPUs.)

A 7B coding model in 16-bit (`Qwen2.5-Coder-7B-Instruct`, 15 GB of weights) needs a GPU of 24 to 32 GB to answer
at interactive speed. On a 16 GB GPU it runs in 16-bit by streaming its layers, at about 1 to 2 tokens a second; to
make it smaller, `neurobrix serve` takes `--quantize-weights int8` (or `int4`, on a device that has the kernels for
it) for the weights and `--kv-quant int8` for the context's cache.

Then, in the project:

    nibux exec "In wc.py, count_words splits on single spaces only. Make it split on any whitespace with text.split(), then run python3 -m unittest." \
        --base-url http://127.0.0.1:8765/v1 --model Qwen/Qwen2.5-Coder-7B-Instruct \
        --approve free --calls required --view text

```
NBX Code
Qwen/Qwen2.5-Coder-7B-Instruct · server 127.0.0.1:8765 · sandbox project

›  In wc.py, count_words splits on single spaces only. Make it split on any whitespace with
   text.split(), then run python3 -m unittest.
▸ read  wc.py
│   1 def count_words(text):
│   2     """Number of words in text, words separated by any whitespace."""
│   3     return len(text.split(" "))
── turn 1 · 6.3 s · grammar ✓ ──────────────────────────────────────────────────────────────────────
▸ replace  wc.py
│ replaced in wc.py at line 3:
│   1 │ def count_words(text):
│   2 │     """Number of words in text, words separated by any whitespace."""
│ - 3 │     return len(text.split(" "))
│ + 3 │     return len(text.split())
── turn 2 · 35.4 s · grammar ✓ ─────────────────────────────────────────────────────────────────────
▸ shell  python3 -m unittest
│ ..
│ ----------------------------------------------------------------------
│ Ran 2 tests in 0.000s
│
│ OK
── turn 3 · 5.1 s · grammar ✓ ──────────────────────────────────────────────────────────────────────
── turn 4 · 10.2 s · grammar ✓ ─────────────────────────────────────────────────────────────────────
● I updated the count_words function in wc.py to split on any whitespace using text.split() instead
  of text.split(' '). I then ran the unit tests using python3 -m unittest, and all tests passed.
session: /tmp/demo/wordcount/.nibux/sessions/s1796076785-2421145.jsonl
```

What the options mean:
- `--approve free`: every tool call runs without asking you, still inside the sandbox. Without it, NBX Code asks
  before it writes or runs anything (see [exec-and-chat.md](exec-and-chat.md)).
- `--calls required`: every turn must be a tool call. `neurobrix serve` enforces this with a grammar, so each call
  is well formed: that is the `grammar ✓` at the end of each turn. The model ends the task with a call too (turn 4
  here), and its last words are printed after it.
- `--view text` (or `--output-format text`): the readable view. Without it, `exec` writes one JSON object per line,
  for scripts; `--output-format json` writes one object at the end.

Without `--calls`, NBX Code reads the server's `/v1/models` and runs `required` when the server lists
`tool_choice` "required" for the model, as `neurobrix serve` does; the header of the session records it
(`calls_from`). With `--calls auto` this model often writes its tool call as a JSON block in its text instead of
making it: NBX Code then shows the text, and nothing runs.

The last line names the session's journal: everything the model saw and did. See [verify.md](verify.md).

## 4. With llama.cpp

    llama-server -m qwen2.5-7b-instruct-q4_k_m-00001-of-00002.gguf --alias qwen2.5-7b-instruct --jinja \
        --host 127.0.0.1 --port 18080 -c 16384

`--jinja` makes llama.cpp use the model's own chat template, which is what turns the model's tool calls into real
calls. Then:

    nibux exec 'In wc.py, replace text.split(" ") with text.split(). Then run python3 -m unittest.' \
        --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  In wc.py, replace text.split(" ") with text.split(). Then run python3 -m unittest.
▸ replace  wc.py
│ replaced in wc.py at line 3:
│   1 │ def count_words(text):
│   2 │     """Number of words in text, words separated by any whitespace."""
│ - 3 │     return len(text.split(" "))
│ + 3 │     return len(text.split())
▸ shell  python3 -m unittest
│ ..
│ ----------------------------------------------------------------------
│ Ran 2 tests in 0.000s
│
│ OK
── turn 1 · 8.4 s ──────────────────────────────────────────────────────────────────────────────────
● I have replaced text.split(" ") with text.split() in wc.py at line 3. Then I ran the Python3
  unittest and all tests passed successfully.
── turn 2 · 5.9 s · 7.9 tok/s ──────────────────────────────────────────────────────────────────────
session: /tmp/demo/wordcount/.nibux/sessions/s1796077418-2430011.jsonl
```

(llama.cpp b12426 on CPU, Qwen2.5-7B-Instruct Q4_K_M.)

A small model on a CPU does best with a precise task. Given the vaguer task of section 3, this same model
opened `nano`, made a wrong edit and tried to `git push`. The sandbox refused the commit (`.git` is read-only)
and the run ended by name at the token bound. Name the file and the change when you can.

llama.cpp accepts `--calls required` too, but it did not hold it on every turn in our runs: when a turn comes back
as text, NBX Code stops and says so, and tells you to run with `--calls auto` (what it runs with llama.cpp when no
`--calls` is given).

## 5. With Ollama

    ollama serve
    ollama pull qwen2.5:7b
    nibux exec 'In wc.py, replace text.split(" ") with text.split(). Then run python3 -m unittest.' \
        --base-url http://127.0.0.1:11434/v1 --model qwen2.5:7b --approve free --view text

```
NBX Code
qwen2.5:7b · server 127.0.0.1:11434 · sandbox project

›  In wc.py, replace text.split(" ") with text.split(). Then run python3 -m unittest.
▸ replace  wc.py
│ replaced in wc.py at line 3:
│   1 │ def count_words(text):
│   2 │     """Number of words in text, words separated by any whitespace."""
│ - 3 │     return len(text.split(" "))
│ + 3 │     return len(text.split())
▸ shell  {"command":{"command":"python3 -m unittest wc.py"}}
│ shell: the argument `command` (a string) is required
── turn 1 · 19.2 s ─────────────────────────────────────────────────────────────────────────────────
● I will correct the command and rerun the Python unittest.

▸ shell  {"command":{"command":"python3 -m unittest wc.py"}}
│ shell: the argument `command` (a string) is required
── turn 2 · 5.6 s · 8.9 tok/s ──────────────────────────────────────────────────────────────────────
● I will now run the Python unittest with the corrected wc.py file.

▸ shell  {"command":{"command":"python3 -m unittest wc.py"}}
│ shell: the argument `command` (a string) is required
── turn 3 · 5.9 s · 8.3 tok/s ──────────────────────────────────────────────────────────────────────
✗ stopped: the model made the same call 3 times in a row with the same result (shell {"command":{"command":"python3 -m unittest wc.py"}}): the task is stuck
session: /tmp/demo/wordcount/.nibux/sessions/s1796077432-2430073.jsonl
```

(Ollama 0.40.17 on CPU.) This run is shown as it happened. The edit landed, then the model wrapped the shell
command in a second `command` object three times. NBX Code refused each malformed call by name, ran nothing, and
stopped the task as stuck instead of letting it loop. Exit code 6 says "stuck" to a script.

The same model through llama.cpp made the call correctly (section 4). Results with small models vary by server and
by wording. A larger model, a precise task, or a server that enforces calls (section 3) all help. Ollama did not
hold `tool_choice` "required" on every turn in our runs, so keep the default `--calls auto` with it.

## 6. What next

- [exec-and-chat.md](exec-and-chat.md): one task for scripts, or a conversation; approval modes and rules.
- [instructions.md](instructions.md): `nibux.md` and the other instruction files.
- [skills-commands-subagents.md](skills-commands-subagents.md), [mcp.md](mcp.md),
  [plugins-and-hooks.md](plugins-and-hooks.md), [trust.md](trust.md).
- [sandbox.md](sandbox.md): what a command may and may not do, on each system.
- [verify.md](verify.md): the journal, and replaying a session.
- [engine-and-updates.md](engine-and-updates.md): `nibux engine setup`, the update check, `nibux update`.
