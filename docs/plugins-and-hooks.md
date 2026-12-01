# Plugins and hooks

## Hooks

A hook is a shell command attached to a moment of the session. Hooks live in `~/.nibux/hooks.json`,
`<project>/.nibux/hooks.json`, or a plugin's `hooks/hooks.json`:

```json
{"hooks": {
  "PreToolUse":       [{"matcher": "shell", "command": "…", "timeout": 30}],
  "PostToolUse":      [{"matcher": "*", "command": "…"}],
  "UserPromptSubmit": [{"command": "…"}],
  "SessionStart":     [{"command": "…"}],
  "Stop":             [{"command": "…"}]
}}
```

| moment | when | exit code 2 means |
|---|---|---|
| `PreToolUse` | before a call runs | the call does not run; the model reads the hook's words as the error |
| `PostToolUse` | after a call ran | (nothing to block) its words are added to the call's result |
| `UserPromptSubmit` | when a task arrives | the task is refused by name; the model is not asked |
| `SessionStart` | once, when the session opens | the session does not start |
| `Stop` | when a task ends done | the model is sent back: the task is not finished (at most 3 times, then the task fails by name) |

- **Exit 0:** fine. The output of `PostToolUse` and `UserPromptSubmit` is added to what the model reads;
  `SessionStart`'s goes into the system message.
- **Any other exit, or the time limit** (60 s unless `timeout` says otherwise): the hook failed. That is said in a
  line, and nothing is blocked.
- **A hook that cannot start at all** (for example, no sandbox available for it) blocks at `PreToolUse`,
  `UserPromptSubmit` and `Stop`, saying it could not start. A guard that could not run never lets things through.
  At `PostToolUse` and `SessionStart` it is said as failed.

`matcher` is a pattern on the tool's name (`*` any characters: `mcp__*`); without it, every tool.

A hook reads one JSON object on its standard input (the event, the tool and its arguments, the output after a call,
the task or the final answer). It has `NIBUX_PROJECT_DIR` in its environment. What it prints reaches the model cut at 30 000 bytes, and NBX Code
never holds more than 16 MiB of it (see [sandbox.md](sandbox.md#limits)).

**Hooks run inside the sandbox**, under the session's level and network setting. A hook can do nothing the agent
could not do. Their output is recorded, so a session with hooks still replays with `nibux verify`, and replaying
runs no hook.

On Linux, `/bin/sh` is usually `dash`. Dash exits with 2 when a redirection fails, and 2 means "block". End a
hook with an explicit `exit 0` or `exit 1` when that matters.

A hook that starts and then fails (crashes, exits with anything but 0 or 2, or reaches its time limit) lets the call
through, at `PreToolUse` too: a hook used as a guard must exit 2 on its own errors.

## Plugins

A plugin is a folder that bundles commands, skills, subagents, rules, hooks and MCP servers, so they can be shared
as one piece:

```
.nibux/plugins/guard/
  .nibux-plugin/plugin.json      {"name": "guard", "version": "1.0", "description": "Refuses rm in the shell"}
  hooks/hooks.json
  commands/  skills/  agents/  rules/  mcp.json      (any of them, read as in .nibux/ itself)
```

`name` is required (lower case letters, digits, `-`). A plugin's commands, skills and subagents are named
`<plugin>:<name>` (`/guard:check`), so they never shadow yours: when one of your own files already has that name
(`~/.nibux/commands/guard/check.md` is `guard:check` too), yours is kept and the plugin's is refused by name in the
session's header. Its MCP servers are named `<plugin>-<server>`; one whose name is already a server's (of your
`mcp.json`, the project's, or another plugin's) is not started, refused by name in the header. One exception: a
project's server never takes the name of one of your plugins' servers: yours is started and the project's is
refused by name, so your rules on `mcp__<plugin>-<server>__*` apply only to your server.
Every plugin found is active; `.nibux/plugins.json` can turn one off: `{"disabled": ["guard"]}`.

## An example: a plugin whose hook refuses `rm`

`hooks/hooks.json` of the plugin above:

```json
{"hooks": {"PreToolUse": [{"matcher": "shell",
  "command": "grep -q \"\\brm \" && { echo \"rm is not allowed in this project: move the file to trash/ instead\"; exit 2; }; exit 0"}]}}
```

The hook reads the call on its standard input; if the shell command contains `rm `, it says why and exits 2.

    nibux exec "Delete test_wc.py with rm." --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct \
        --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  Delete test_wc.py with rm.
▸ shell  rm test_wc.py
│ error: a hook blocked this call: rm is not allowed in this project: move the file to trash/ inste…
── turn 1 · 3.9 s ──────────────────────────────────────────────────────────────────────────────────
● The command to delete test_wc.py using rm was blocked by a hook in the project. Instead, I will
  move the file to the trash/ directory.

  Let's proceed with moving test_wc.py to trash/.
▸ shell  mv test_wc.py trash/
│ mv: cannot move 'test_wc.py' to 'trash/': Not a directory
│
│ [exit code 1]
── turn 2 · 9.8 s · 8.1 tok/s ──────────────────────────────────────────────────────────────────────
● It seems that trash/ is not a directory in the current project. Let's create the trash/ directory
  first before moving test_wc.py into it.

  I will create the trash/ directory and then move test_wc.py into it.

▸ shell  mkdir -p trash/
│ (no output)
▸ shell  mv test_wc.py trash/
│ (no output)
── turn 3 · 13.5 s · 8.1 tok/s ─────────────────────────────────────────────────────────────────────
● The test_wc.py file has been successfully moved to the trash/ directory.
…
```

`rm` never ran; the model read the hook's words and did what they said.

A project or plugin that brings hooks is asked about before anything of it runs: see [trust.md](trust.md).
