# The journal and `nibux verify`

Every session is one append-only file under `<project>/.nibux/sessions/`, named on the last line of every run. It
holds everything the model saw and everything done for it: the requests, the answers, each call, its permission
decision and its result. Its first line, the header, records how the session ran: the model and server, the
approval mode and rules, the sandbox level, the instruction files read, the MCP servers and their tools, the hooks
and what the SessionStart hooks said, the trust decision, the sampling, and where each setting came from.

`.nibux/.gitignore` keeps the journals out of git.

## Replaying a session

`nibux verify <journal>` replays the session: it rebuilds each request from the journal, feeds the recorded answers
back, runs nothing (no command, no server, no hook), and says whether the agent took the same steps.

    nibux verify .nibux/sessions/s1796076785-2421145.jsonl --approve free --calls required

```
{"event":"verify","events":17,"first_difference":null,"verified":true}
```

(That is the session of the first example in [getting-started.md](getting-started.md).)

Give `verify` the options the session ran with (the approval mode, `--calls`): they change what the agent may do,
so they are part of what is checked. Replayed with another option, the same journal does not verify, and the first
difference is named:

    nibux verify .nibux/sessions/s1796079526-2455279.jsonl --approve free --calls required

```
{"event":"verify","events":59,"first_difference":"event 2: recorded Request {\"max_tokens\":1024,\"messages\":[{\"content\":\"You are NBX Code, a coding agent working in the user's project directory. Use the tools to read, change and run things; keep a plan wi…
```

(Cut at `…`: the real line shows the recorded request and the rebuilt one. That session ran with `--calls auto`.)
Exit code 1. With the options it ran with, the same journal verifies:

```
{"event":"verify","events":59,"first_difference":null,"verified":true}
```

What `verify` takes from the header rather than from your options: the tool set, where the plan was shown, how the
repeat rule compared calls and the longest cycle of calls it caught (`repeat_cycle`: 3 today; absent in an older
journal, which caught only the same call in a row), whether refused calls and an unfinished plan end the task as stuck
(`refusals_stop`, `plan_held`; absent in an older journal, where they did not), the sampling (`temperature`, `top_p`), the reasoning effort and its
way, `compact_at`, the MCP tools, what the SessionStart hooks said, and each `/command`'s added rules and model. A key
an older header lacks means what NBX Code did then (temperature 0, no `top_p`, nothing said of the thinking,
compaction on overflow). So a session recorded by an older version of NBX Code still verifies. A header value no
version writes (a `repeat_cycle` of 0, larger than 3, or not a number) is refused by name, exit 64, and nothing is
replayed.

A subagent's journal (named after its parent, `…-a1-reviewer.jsonl`) verifies on its own.

## Why it matters

The journal is the truth of a session, more than the model's closing words (see the example in
[exec-and-chat.md](exec-and-chat.md), where a model says it made a change that was refused). `verify` proves the
journal is a session that happened as written, with these tools and these rules.
