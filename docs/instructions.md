# Instruction files: `nibux.md`, rules, and the rest

NBX Code reads the Markdown files a coding agent usually reads, each kind with its own purpose. They live in two
places with the same layout: yours in `~/.nibux/`, and the project's in `<project>/.nibux/`. When both have an entry
of the same name, the project's wins, and the session's record says which one was set aside.

The agent can never write inside `.nibux/`, at any sandbox level. So it cannot plant a rule, a skill or a command
that a later session would obey. The one instruction file it may change is the team's `nibux.md` in the project
tree, and that change shows in `git diff`.

| kind | where | when the model sees it |
|---|---|---|
| memory | `~/.nibux/nibux.md` (yours), `<project>/nibux.md` (the team's), `<project>/.nibux/nibux.local.md` (yours, for this project, not tracked) | at the start, in that order, in the system message |
| memory in a folder | `<project>/<folder>/nibux.md` | the first time a file tool touches something in that folder, added to that tool's result |
| rules | `.nibux/rules/**/*.md` | at the start, or, with `paths:` in their front matter, when a file tool first touches a matching path |
| skills | `.nibux/skills/<name>/SKILL.md` | one line each (name and description); the body only when used. See [skills-commands-subagents.md](skills-commands-subagents.md) |
| commands | `.nibux/commands/**/*.md` | never by themselves: you run them with `/name` |
| subagents | `.nibux/agents/*.md` | through the `agent` tool's description |

## Memory: `nibux.md`

Write what anyone working on the project should know: how to run the tests, the conventions, what not to touch.

```markdown
# Project notes

Run the tests with: python3 -m unittest -v
```

With that file at the project's root, the task "Run the tests." was carried out with `-v`, the way the file says:

    nibux exec "Run the tests." --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  Run the tests.
▸ shell  python3 -m unittest -v
│ test_newlines_and_runs_of_spaces (test_wc.CountWords) ... FAIL
│ test_spaces (test_wc.CountWords) ... ok
│
│ ======================================================================
│ FAIL: test_newlines_and_runs_of_spaces (test_wc.CountWords)
│ ----------------------------------------------------------------------
│ Traceback (most recent call last):
│   File "/tmp/demo/memory/test_wc.py", line 9, in test_newlines_and_runs_of_spaces
│ … 9 more lines
── turn 1 · 9.1 s ──────────────────────────────────────────────────────────────────────────────────
…
```

(Cut here. The small model then tried to fix the failing test on its own, which this task did not ask for, and
went on until the 30-turn limit stopped it, by name. A task that says exactly what you want avoids that.)

`nibux.md` is plain text the model reads. It needs no approval: see [trust.md](trust.md).

**Imports.** A line `@path` in a memory file brings in another file, in place: relative to the file, or `~/…` for
your home; up to 5 levels deep, and a cycle is not followed. A file imported twice is included once: the second
`@path` says `[refused: <path> is already included above]`. At most 64 imports are read for one memory file. An
import stays on its own side: a project's memory files import only from inside the project, your
`~/.nibux/nibux.md` only from inside your `~/.nibux/` (links resolved, so a link does not cross either). An import
never names a secret (`.env*`, `*.pem`, `id_*`, and nibux's own `~/.nibux/mcp.json`, `hooks.json`, `trusted.json`, `hub.json`):
such a line stays in the text as `[refused: <path> is not a file nibux reads]`, so both you and the model see it.

**Size.** The text in the system message is bounded (32 000 bytes); if it is cut, it says where.

## Rules

A rule is a Markdown file under `.nibux/rules/`. Without front matter it is read at the start. With `paths:`, only
when the agent first works on a matching file:

```markdown
---
paths: ["src/api/**", "*.proto"]
---
Never change the wire format of a message: add a field instead.
```

Globs: `*`, `**`, `?`, `{a,b}`. A front matter is a `---` line, `key: value` lines, a `---` line; values are plain or
quoted strings or lists (`[a, b]`, or `- item` lines). Anything else is refused by name with the file and line, and
the file is not used.

(These rules are text the model reads. Permission rules, which decide what may run, are JSON files: see
[exec-and-chat.md](exec-and-chat.md).)

## What a session read

Every session's journal starts with a header recording what was read. For the run above:

```json
"instructions": {"memory": [{"bytes": 60, "path": "nibux.md", "scope": "project"}],
                 "rules": [], "skills": [], "commands": [], "agents": [], "plugins": [],
                 "shadowed": [], "refusals": [], "notes": []}
```

A file refused (a bad front matter, an import outside the project) is listed under `refusals` with the reason.
An old `NEUROBRIX.md` at the root is not read; the header names it under `notes`, with the instruction to rename it
`nibux.md`.

## Shared with the team, or not

A new session writes `.nibux/.gitignore`, ignoring only `sessions/` (the journals) and `*.local.*`. Everything else
in `.nibux/` (rules, skills, commands, subagents, plugins) can be committed and shared. A teammate who clones the
project is asked before any of it is used: see [trust.md](trust.md).
