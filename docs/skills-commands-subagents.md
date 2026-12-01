# Skills, commands and subagents

Three kinds of Markdown file in `.nibux/` (yours in `~/.nibux/`, the project's in `<project>/.nibux/`):

| | a **command** | a **skill** | a **subagent** |
|---|---|---|---|
| file | `commands/<name>.md` (a sub-folder is a namespace: `git/commit.md` is `/git:commit`) | `skills/<name>/SKILL.md`, and any other files beside it | `agents/<name>.md` |
| whose | yours: you run it with `/name` | the model's: it reads the skill when it needs it | the model's: it hands a task to it |
| in the context | nothing | its name and description | its name and description |

A project that brings any of these is asked about before it is used: see [trust.md](trust.md). The examples below
used `--trust-project` (trust for one run) because the project is our own.

## Commands

A command is a task you write once and run by name.

```markdown
---
description: Run the test suite
---
Run python3 -m unittest -v and report the result in one sentence.
```

Saved as `.nibux/commands/test.md`, run it with `/test`, in `nibux chat` or in `nibux exec`:

    nibux exec "/test" --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  /test
▸ shell  python3 -m unittest -v
│ test_newlines_and_runs_of_spaces (test_wc.CountWords) ... FAIL
│ test_spaces (test_wc.CountWords) ... ok
│
│ ======================================================================
│ FAIL: test_newlines_and_runs_of_spaces (test_wc.CountWords)
│ ----------------------------------------------------------------------
│ Traceback (most recent call last):
│   File "/tmp/demo/trust/test_wc.py", line 9, in test_newlines_and_runs_of_spaces
│ … 9 more lines
── turn 1 · 3.7 s ──────────────────────────────────────────────────────────────────────────────────
● The unittest failed with one assertion error in the test_newlines_and_runs_of_spaces test.
── turn 2 · 3.4 s · 8.8 tok/s ──────────────────────────────────────────────────────────────────────
session: /tmp/demo/trust/.nibux/sessions/s1796078239-2438893.jsonl
```

The command's body is the task the model reads, and the journal records it.

**Arguments.** Words after the name fill `$ARGUMENTS` (all of them) and `$1` … `$9` in the body.

**Front matter**, all optional:
- `description`: shown in lists;
- `argument-hint`: what to type after the name;
- `allowed-tools`: `shell, read`, or `shell(python3 -m unittest*)`. These become allow rules for that task only.
  They are permission rules like any other: a deny rule of yours still wins, they change nothing in mode `all`, and
  they never widen the sandbox. See [exec-and-chat.md](exec-and-chat.md).
- `model`: ask another model for that task.

The body is text: it is not run by itself. (Some agents expand `!command` or `@file` inside a command; NBX Code does
not, so nothing runs before you see the task.)

**A name that is neither a command nor a skill** is refused before the model is asked anything:

    nibux exec "/deploy prod" --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  /deploy prod
✗ stopped: /deploy is neither a command nor a skill of this session; the commands: /test; the skills: none
session: /tmp/demo/trust/.nibux/sessions/s1796078246-2439135.jsonl
```

Exit code 4, as a failed task. A first word with a `/` inside it (`/usr/bin/python is slow`) is a path, not a
command: that line is an ordinary task. The built-in commands (`/help`, `/model`, `/compact`, `/quit`…: see
[exec-and-chat.md](exec-and-chat.md#built-in-commands)) come first: a command or skill named like one is refused by
name at the start and never runs in its place.

## Skills

A skill is know-how the model fetches when it needs it. Only its name and description sit in the context; the body
is read on use, so many skills cost little.

```markdown
---
name: release-notes
description: How to write a release note for this project
---
A release note is one line: the date (YYYY-MM-DD), a colon, what changed in plain words. Write it to NOTES.md.
```

`name` must be the folder's name (lower case, digits, `-`, at most 64 characters). `description` is required (at most
1024 characters). Other files in the skill's folder can be read by the model with the file tools; the skill's result
names the folder.

The model reads a skill through its `skill` tool. You can also ask for one with `/name`, followed by what it is for:

    nibux exec "/release-notes The word count now splits on any whitespace." --base-url http://127.0.0.1:18080/v1 \
        --model qwen2.5-7b-instruct --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  /release-notes The word count now splits on any whitespace.
▸ skill  {"name": "release-notes"}
│ [skill release-notes, from .nibux/skills/release-notes/SKILL.md; its other files are in .nibux/sk…
│ A release note is one line: the date (YYYY-MM-DD), a colon, what changed in plain words. Write it…
── turn 1 · 9.1 s ──────────────────────────────────────────────────────────────────────────────────
…
▸ insert  NOTES.md  after line 0
│ inserted after line 0 of NOTES.md:
│ + 1 │ 2023-10-01: Initial release notes created.
…
```

The skill reached the model, and it followed the form (a date, a colon, a sentence). The content is that small
model's own invention, not the change it was told about: as always, read what was written.

The `skill` tool only reads, so it runs in the default approval mode without a question; a permission rule can deny
it.

## Subagents

A subagent is a second agent the model can hand a task to. It starts with its own context and its own journal, works
with the tools its definition allows, and returns one result to the model.

```markdown
---
name: reviewer
description: Reviews one Python file and lists its problems
tools: read
---
You review Python code. Read the file you are given and answer with at most three short bullet points.
```

Saved as `.nibux/agents/reviewer.md`:

    nibux exec "Ask the reviewer subagent to review wc.py." --base-url http://127.0.0.1:18080/v1 \
        --model qwen2.5-7b-instruct --approve free --view text --trust-project

```
NBX Code
qwen2.5-7b-instruct · server 127.0.0.1:18080 · sandbox project

›  Ask the reviewer subagent to review wc.py.
▸ agent  {"name": "reviewer", "task": "Review the Python file wc.py and list any problems found."}
│ - The function `count_words` only splits on spaces, which may not correctly count words if the te…
│ - The docstring could be improved to clearly state the assumption about whitespace.
│ - Consider adding error handling or input validation.
│ [subagent reviewer: done, journal .nibux/sessions/s1796078304-2439868-a1-reviewer.jsonl]
── turn 1 · 18.6 s ─────────────────────────────────────────────────────────────────────────────────
● The reviewer subagent has provided feedback on the Python file wc.py:

  1. The function count_words only splits on spaces, which may not correctly count words if the text
     uses different types of whitespace (e.g., tabs, newlines).
  2. The docstring could be improved to clearly state the assumption about whitespace.
  3. Consider adding error handling or input validation.

  These points will help improve the robustness and clarity of the code.
── turn 2 · 12.4 s · 8.1 tok/s ─────────────────────────────────────────────────────────────────────
session: /tmp/demo/agents/.nibux/sessions/s1796078304-2439868.jsonl
```

**Front matter:** `name` and `description` are required; `tools` (a list, or a comma-separated string) limits the
subagent's tools; `model` gives it another model; `isolation: worktree` gives it its own git worktree (below).
The body is the subagent's instructions.

**What a subagent may do.** It runs under the session's sandbox, approval mode and rules. Starting one is a call of
the `agent` tool, asked in the default mode like any action; a rule can allow or deny a subagent by name:
`{"tool": "agent", "pattern": "reviewer", "verdict": "allow"}`. A subagent cannot start another one.

**Its journal.** Each subagent writes its own journal beside the parent's (`…-a1-reviewer.jsonl` above). Both
replay with `nibux verify`.

**`isolation: worktree`.** The subagent works in a fresh git worktree in a temporary folder, never in your project.
If it changed something, the worktree is kept and its path, `git status` and `git diff --stat` are in the result;
if not, it is removed. Review and remove a kept worktree with the two commands the result gives
(`git -C <worktree> diff --ignore-submodules=all`, then `git -C <repo> worktree remove --force <worktree>`): a plain
`git diff` or `git status` inside a submodule folder the subagent wrote in can run a program it planted there, and the
result says so in a WARNING line when it wrote in one. Outside a git repository this is refused by name, and the subagent does not run.

Limits: subagents run one at a time, and their steps are not shown live (they are in their journal).
