# NBX Code

![nibux chat with Devstral-Small-2-24B served by neurobrix: the request "Add a median function to stats.py", the agent's work ending in "Task completed", then the git diff of the new median function](https://raw.githubusercontent.com/NeuroBrix/nbx-code/main/docs/nbx-code-demo.gif)

**A coding agent for your terminal, for open models served on your own hardware.** The command is `nibux`, one Rust
binary: no Node, no Python code, no cloud account. It talks to any OpenAI-compatible chat server, first of all
[NeuroBrix](https://github.com/NeuroBrix/neurobrix)'s `neurobrix serve`, and it runs every command inside a sandbox
the operating system enforces.

## Install

    pip install nbx-code        # or: pip install nibux, the same command under its own name
    nibux --version
    nibux engine setup          # NeuroBrix's own setup for your GPU and driver

Wheels for Linux (x86_64 and aarch64, glibc 2.28 or later), macOS (arm64 and x86_64) and Windows (x86_64 and arm64).
The wheel carries the `nibux` binary alone and depends on the engine, `neurobrix>=0.8.2`; add `--no-deps` to install
nibux alone, for a model served elsewhere (llama.cpp, Ollama, vLLM). `nibux engine setup` brings
the engine up to the latest NeuroBrix and its libraries, then runs its own setup, `neurobrix setup`. On Windows the binary is also published without
Python, as a zip that [`install.ps1`](https://github.com/NeuroBrix/nbx-code/blob/main/packaging/install.ps1) installs
after checking its SHA-256.

## First run

Serve a model, then run `nibux` in your project folder:

    neurobrix import Qwen/Qwen2.5-Coder-7B-Instruct --accept-license
    neurobrix serve --model Qwen/Qwen2.5-Coder-7B-Instruct --http --http-port 8765

    cd your-project
    nibux chat --base-url http://127.0.0.1:8765/v1 --model Qwen/Qwen2.5-Coder-7B-Instruct

NBX Code asks before it writes a file or runs a command. `nibux exec "<task>"` runs one task without a person, for
scripts and CI (one JSON object per line).

## The NeuroBrix hub: `nibux login`, `nibux models`

`nibux login` logs you in to your account on the [NeuroBrix hub](https://neurobrix.org): nibux shows a one-time code,
you confirm it on the hub's page, and the hub gives nibux a token for 30 days. `nibux models` lists the models the hub
offers for the coding agent; `nibux models get <model>` asks you to accept the model's licence in the terminal, then
downloads it and checks its SHA-256. `nibux whoami` says who is logged in, `nibux logout` revokes the token. The token
is readable by you alone, hidden from every command the sandbox runs, and never shown nor journaled. Logging in is
optional.

## The sandbox, on each system

Every command, file write, hook and stdio MCP server runs under a profile the operating system enforces; where no
sandbox is available, NBX Code says so and runs nothing. Two levels: `project` (the default: commands write in the
project, never in `.git`) and `read-only`. At both, your secrets and personal folders are unreadable and the network
is closed, or open only to the hosts you name through NBX Code's proxy.

| system | sandbox |
|---|---|
| Linux | bubblewrap (no root needed): both levels and the proxied network; without bubblewrap, Landlock and seccomp run the `read-only` level |
| macOS | Seatbelt: both levels and the proxied network |
| Windows | an AppContainer inside a Job Object (no administrator needed): both levels; commands run in Windows PowerShell |

## Hardware

NBX Code itself needs no GPU; the model server does. A 7B coding model in 16-bit (`Qwen2.5-Coder-7B-Instruct`,
15 GB of weights) needs a GPU of 24 to 32 GB to answer at interactive speed; on a 16 GB GPU NeuroBrix runs it in
16-bit by streaming its layers, at about 1 to 2 tokens a second. To make it smaller, `neurobrix serve` takes
`--quantize-weights int8` (or `int4`, on a device that has the kernels for it) for the weights and `--kv-quant int8`
for the context's cache. A smaller model, or one already quantized (llama.cpp, Ollama), fits smaller GPUs too.

## More

The [README](https://github.com/NeuroBrix/nbx-code#readme) (every feature, the security model, settings),
[getting started](https://github.com/NeuroBrix/nbx-code/blob/main/docs/getting-started.md) and the
[changes](https://github.com/NeuroBrix/nbx-code/blob/main/CHANGELOG.md). Apache-2.0.
