# NBX Code (alias Nibux, command `nibux`) - design page

One Rust binary, no Node, no Python, independent of the model: it speaks to any OpenAI-compatible API, first
`neurobrix serve --http`. Our own code; the best known answer per brick. This page is the technical design: the
bricks, their contracts, the rules and limits, and why. The sections follow the order in which the parts were built
(started 2026-11-08 from a written recipe of the bricks; the dates kept are version history).

## 1. The bricks - one crate each, one responsibility, one written contract

Dependencies point DOWN only (a crate may use the ones above it in this table, never below). "Decides" and "executes"
are never in the same crate.

| # | crate | responsibility (one) | contract, in one line | recipe row | slice |
|---|---|---|---|---|---|
| 16 | `nibux-tls` | ONE connection to a server, plain or over TLS (§34; first in the order: it uses no brick, bricks 2 and 11 use it) | `connect(address, wait, tls) -> Connection` (Read + Write, its socket at hand); TLS 1.2 at least, the certificate and the host always checked, never turned off; a refused certificate said by name with the host | - (added for TLS, §34) | §34 |
| 1 | `nibux-journal` | the append-only record of everything the model saw and everything done for it | `append(event) -> seq`; `read(from) -> events`; `fork(at) -> journal`; never rewrites a line; a torn last line is refused by name | session journal | 1 |
| 2 | `nibux-api` | one chat completion against an OpenAI-compatible server | `complete(request) -> stream of deltas, then message + tool_calls + usage`; knows no tool, no dialect; a server refusal is returned whole (its `error.message`), never retried silently | dialects (server-side) | 1 |
| 3 | `nibux-sandbox` | runs ONE command under a policy the OS enforces | `run(command, policy) -> exit, output`; policy is data (level: read-only / write-in-project / full; `.git` read-only; secret variables removed; network: isolated / proxy / open); no driver for this OS or level = refused by name, never run unconfined | local sandbox | 1 (Seatbelt) |
| 4 | `nibux-permissions` | DECIDES whether a tool call may run | `decide(call, rules, mode) -> allow / ask / deny + the rule that said so`; rules per tool and command pattern, kept per project and per user; modes: validate all / default / free; executes nothing | permissions | 1 (modes), 2 (fine rules) |
| 5 | `nibux-tools` | the tool set: what each tool is and how it runs | `spec() -> name + JSON schema`; `run(args, sandbox) -> result`; two sets: minimal (persistent shell + editor) and full (read, write, edit by diff, grep, glob, shell, web, git); every effect goes through brick 3 | tools | 1 (minimal), 2 (full) |
| 6 | `nibux-context` | DECIDES what the next request contains | `next_request(journal, budget) -> messages + tools`; the plan the model keeps (as tools: goal, plan); the project memory file read at start (`NEUROBRIX.md`); compaction when the budget overflows (a journal event, never a silent cut); pure: reads the journal, returns data | loop and plan | 1 (plan, memory), 2 (compaction) |
| 7 | `nibux-loop` | one turn: completion, tool calls, reinjection, until the model stops | `run(task, parts) -> outcome`; asks 6 for the request, 2 for the completion, 4 for each call, 5 to run it, writes each step to 1; independent calls run in parallel; it holds no format and no policy | loop | 1 |
| 8 | `nibux` (binary) | the command: arguments in, events out | `nibux exec "<task>"` headless, one JSON object per line on stdout, exit code = outcome; `nibux resume / fork / replay <session>`; every option also a setting, in layers (§36) | interface (headless) | 1 |
| 9 | `nibux-tui` | the terminal interface | renders the loop's events; decides nothing | interface (TUI) | 3 |
| 10 | `nibux-codemode` | a program written by the model against generated bindings of the tools | `bindings(specs) -> source`; `run(program, sandbox) -> result` | code mode | 3 |
| 11 | `nibux-mcp`, `nibux-skills`, `nibux-acp` | extensions: MCP client; skills (folders of instructions); ACP for an IDE | each adds tools or a front door through one plugin interface of brick 5 / brick 8 | extensions | 4 |
| 12 | `nibux-agents` | sub-agents: own context each; a git worktree per parallel task; a router handing tickets with a mandate | `dispatch(ticket) -> worker journal`; a worker is brick 7 with its own journal and sandbox root | sub-agents | 4 |
| 13 | sandbox drivers Linux (bubblewrap + seccomp + Landlock) and Windows (AppContainer + Job Object + access lists) | brick 3's contract on the two other systems | same policy data, same escape tests | local sandbox | 5 |
| 14 | `nibux-measure` | compares two versions of the AGENT (its loop, prompts and tools) on one model, minimal tool set | never ranks a model | measure | 5 |

## 2. What is ours, what is taken

Everything is written by us. What the recipe names per brick is the IDEA taken (session journal: DeepSeek;
compaction, project memory, plan: common terminal-agent practice; goals and plan as tools: DeepSeek; minimal tool set: DeepSeek; sandbox
with three levels on three systems: Codex CLI; persistent rules: common terminal-agent practice; MCP: Goose; ACP: Kimi CLI; worktrees:
Grok Build; tickets and mandates: DeepSeek superagent; TUI: OpenCode; `exec`: Codex).
A FILE is taken only from a project whose licence has been read at its source that day (MIT or Apache 2.0), with its
copyright line kept in the file and a row in `THIRD_PARTY_NOTICES.md`. Slice 1 takes none: the
Seatbelt profile is short enough to write (ours, §4), and the candidate for a later slice is Codex CLI's Linux driver
(Rust, to be read then). Nothing of a TypeScript code base is ported line by line; no containerised runtime; nothing
that needs a hosted service.

## 3. Rust building blocks - what is kept and what changes from the recipe's list

- `serde` + `serde_json`: yes (every format: journal, API, tool arguments).
- **TLS, the one exception (§34):** the rule is the standard library, `serde` and
  `serde_json`, no TLS crate; TLS is the one exception, and only in ONE brick, `nibux-tls` (16): `rustls` 0.23 with
  the `ring` provider (a TLS stack in Rust, no OpenSSL to link or find at run time; `ring` rather than `aws-lc-rs`
  because it builds with a C compiler alone, no cmake or Go), `rustls-platform-verifier` 0.7 (the system's
  certificate store and verifier: what the person's machine trusts, a corporate CA installed there included) and
  `webpki-roots` 1.0 (the Mozilla set compiled in, used ONLY under `--tls-roots bundled`). Writing TLS ourselves is
  not an option. No other brick names a TLS crate; nibux-api and nibux-mcp reach a server through brick 16 only.
- HTTP: a BLOCKING client behind brick 2's trait (`ureq`, with rustls for an https server; as built, §11: our own
  HTTP/1.1 on the standard library's sockets, TLS from brick 16, §34), not `tokio` + `reqwest`,
  for slices 1-2. Reason: one completion at a time, the server is a local daemon, and five of the eight first bricks
  are pure or blocking by nature (journal, permissions, context, sandbox, tools); parallel tool calls are a scoped
  thread each. An async runtime enters with the brick that needs it (the MCP client, the TUI's event loop), behind the
  same trait - the transport is replaceable without touching the loop. This is the one departure from the list.
- `ignore` + `grep` (ripgrep's crates) for search: slice 2 (full tool set). `tree-sitter`: not before a brick needs to
  read code structure (none in slices 1-3). `ratatui`: brick 9. `landlock`, `seccompiler`, `windows`: brick 13.
- macOS sandbox: `/usr/bin/sandbox-exec -p <profile>` called as a process, as the recipe says.
- The grammar engine (`nbxgrammar`): not linked in slice 1 - constrained decoding is the server's (`response_format`,
  forced tool calls). It becomes a dependency the day nibux must constrain a model served by something else.

## 4. Slice 1 - what a user runs end to end (macOS first)

`nibux exec "<task>" --base-url http://127.0.0.1:<port>/v1 --model <id> [--sandbox read-only|project|full]
[--approve all|default|free]` in a project directory: bricks 1 to 8, minimal tool set, Seatbelt.
- The journal: one file per session under the project (`.nibux/sessions/<id>.jsonl`), one event per line (session
  start with the versions and the policy; each request as sent; each delta-complete response; each tool call, its
  permission decision and the rule; each tool result; plan updates; errors). `replay` feeds the recorded responses back
  to the loop instead of the server: the loop is tested without a model, and a session is reproducible.
- Seatbelt profile (ours): deny by default; read allowed; write allowed under the project root and a private
  temporary directory only; `.git` under the root denied for writing; network denied unless the policy opens it;
  process execution allowed; the child's environment built from an allow-list plus the rest minus every variable whose
  name matches the secret patterns (data: KEY, TOKEN, SECRET, PASSWORD, CREDENTIAL, ...).
- Escape tests, each seen RED first (run without the sandbox: the escape succeeds) then REFUSED under it: a write
  outside the project by absolute path; by `..`; through a symlink inside the project that points outside; into
  `.git`; a rename of `.git`; a child process (shell, then python) writing outside; a TCP connection to a local
  listener and to an outside address with the network isolated; reading a secret variable; a write under the private
  temporary directory ALLOWED (the control: the sandbox is not simply refusing everything).
- The dialect: the server's. nibux sends `tools`, reads `message.tool_calls`. A model whose template declares no tool
  contract is refused by the server by name and nibux prints that refusal. Test model of slice 1:
  ibm-granite/granite-3.1-1b-a400m-instruct (a small model whose template carries a tool contract).
- Done when: a real task (read a file, edit it, run a command, report) ends with the journal written, `replay` gives
  the same tool executions with no server, every escape test is refused, and `cargo clippy -D warnings` + the tests
  are green. One line per brick landed.

## 5. Order of construction

1 journal -> 3 sandbox with its escape tests (no model needed for either) -> 5 minimal tools -> 4 permission modes ->
2 API client (against `neurobrix serve`) -> 6 context (plan, project memory) -> 7 loop (first on a recorded journal,
then live) -> 8 `nibux exec`. Then slice 2 (full tools, fine rules, compaction), 3 (TUI, code mode), 4 (MCP, skills,
ACP, sub-agents), 5 (Linux and Windows drivers, measure). The recipe's exit condition (a real task on the three
systems with a catalogue model, escape tests refused) is reached at slice 5.

## 6. Rules of the code

A written contract at the head of each crate and module (what it takes, returns, refuses; "decides" or "executes");
no catch-all function: `clippy::too_many_lines` denied at a threshold in `clippy.toml`, as nbxgrammar does; a crate
that needs something below it in the table is a design error to raise, not an import to add. Apache 2.0, the CLA as
the other bricks. Versions: its own number, exact pins, one number on main.

## 7. Open questions of the first design (answered in §8)

(a) the blocking client for slices 1-2 (§3); (b) the journal under the project (`.nibux/`) rather than under the
user's home - it travels with the work and the sandbox already protects the project; the per-user permission rules do
live under the home; (c) "read allowed everywhere" in the default Seatbelt level - Codex does the same; a stricter
read policy (the home's secrets: `~/.ssh`, keychains) is a deny-list to add in slice 1, as data.

## 8. The doors and contracts of slice 1 - seven points

Doors (the model writes in the project: these are where it could widen its own rights):
1. `.nibux/` is written by nibux only and is READ-ONLY to the sandboxed child, like `.git`: the journal and the
   per-project permission rules. In the Seatbelt profile and in the escape tests (a write into `.nibux/`, a rename
   of it: red without the sandbox, refused with it).
2. The journal holds everything the model saw. nibux writes `.nibux/.gitignore` containing `*` when it creates the
   directory; and the values of the variables the sandbox strips are never written to the journal (same patterns,
   applied by brick 1's writer to what brick 5 hands it - stated in both contracts).
3. Read and network are TIED in the policy, as data: network isolated -> read everywhere less the deny data; network
   opened (proxy or open) -> the home is not readable except what the policy names. The deny data also lists the
   project's own secret files (`.env`, `*.pem`, `id_*`): the environment filter does not cover a secret in a file.
Contracts:
4. Independence of two calls is the TOOL's statement, as data in its spec (reads only / writes / runs a process),
   brick 5; the loop reads it and never guesses. `replay` is VERIFY: the recorded responses are fed back, the loop's
   decisions are compared with the journal's, NOTHING is executed. Re-execution exists only as `replay --in <scratch
   copy>`, a later slice.
5. A torn last line is the normal state after a power cut: reading it is refused by name, and `resume` offers the
   named repair - truncate to the last whole event, said with that event's sequence number.
6. The blocking client: kept, with the CANCEL handle in brick 2's trait from slice 1 (the loop holds it; another
   thread closes the socket), so an async transport later fits the same contract; timeouts are data.
7. `sandbox-exec` is marked deprecated by Apple while still what ships elsewhere: a known risk, written here; if it
   goes, the same profile is applied through the sandbox API (`sandbox_init_with_parameters`) by the same driver -
   brick 3's contract does not change.
What `neurobrix serve` gives the loop (read from its `serving/openai_api/routes.py`): a tool call
arrives while streaming as ONE delta with its whole arguments (the loop accepts a complete call in one chunk);
usage in the last chunk with `stream_options.include_usage`; stop reasons `tool_calls`, `length`, `stop`. Not given:
a call cut by `max_tokens` is not a call (the turn ends `length`) - the loop's rule: ask again with a larger bound,
never execute a partial call; no HTTP cancel route - whether closing the connection stops the generation is MEASURED
by brick 2's test, and if it does not it is a defect of the server.

## 9. The second mode - allowed to act on the machine: the door, prepared, NOT activated (2026-11-11)

The first stage keeps the work in the sandbox. The design provides, now, the door for a mode in which the agent may
act on the machine it runs on and from there further (the network and the rest), with guards. The mode is not
activated: what would open it stays in our private tree, unreleased, until it has been tried on a virtual machine.

**9.1 Where the switch lives; "full access" and this mode are ONE thing.**
- The recipe's third level ("full access") IS this mode, named `Host`. There is no level that means "no sandbox
  at all": `Host` is still a profile the operating system enforces - a wide one (writes and the network on the
  machine) that keeps the doors of 9.2 shut. So brick 3 has three levels of ONE mechanism (`ReadOnly`, `Project`,
  `Host`), and no code path that runs a command without a profile. Consequence for slice 1, done with this section:
  the unconfined level first written into brick 3 comes OUT of the library; the escape tests' "red" controls run the
  command with the test's own plain process, not through the library.
- The switch is POLICY DATA of brick 3 (the level) and a DECISION of brick 4 (who may set it). It is fixed when the
  session starts, written in the session's first journal event, and held by the loop in a value no tool can reach:
  no tool sets it, no tool's arguments carry it, the model never sees a field it could ask to change.
- What allows it lives where the sandboxed child cannot write: the user's own settings under the home
  (`~/.nibux/`, unwritable at `ReadOnly` and `Project`, and denied by name at `Host`, 9.2) - never a file under the
  project, never an environment variable (a command the model runs could export one for the next). Two keys must
  agree: the user-level setting that this machine permits the mode at all, and the human's explicit choice at the
  launch of THAT session. A script the model writes can start a program; it cannot write the first key.
- Within a session the level can only be LOWERED (9.2, revocation); raising it is a new session.

**9.2 The guards of the host mode - each a named rule or brick.**
1. `still-refused` (brick 3, the `Host` profile): reading the home's credential directories and the project's secret
   files; writing the agent's own state - the project's `.nibux/` (journal, per-project rules) and the user's
   `~/.nibux/` (the settings that allow the mode, the per-user rules, the audit file) - and `.git/hooks` and
   `.git/config` (what runs code at the next git command). Secret variables are stripped from the child's
   environment as at the other levels.
2. `always-asks` (brick 4, a rule class the "free" approval mode does not silence at `Host`): a command that
   deletes or overwrites outside the project; anything run as another user; a package or system install; a change
   to what starts at login or on a schedule; a write to shell start-up files; a command that sends data out (upload,
   push, mail); disk and system utilities. As data (patterns), with the default for an unrecognised command outside
   the project being "ask".
3. `audit` (brick 1 + one file): every tool call at `Host` is journaled with the level, the working directory, the
   decision, the rule and the human's answer; and one line per call is appended to `~/.nibux/audit.jsonl`, outside
   the project and unwritable by the child, so the record does not depend on a directory the session works in.
4. `shown` (bricks 7, 8, 9): every event of the loop carries the level; headless output has `"level":"host"` on
   every line; the terminal interface keeps a banner that cannot be scrolled away; the first event of a session at
   `Host` says so in words.
5. `revocable` (brick 7): the loop reads the level from a handle before EACH tool call; the user lowers it at any
   moment (a key in the terminal interface; `nibux lower <session>` from another terminal, which writes under
   `~/.nibux/`); a command already running is stopped with its process group (brick 3's time-limit path). Lowering is
   journaled.
6. `bounded` (brick 4): the grant is for one session and, optionally, a duration after which the level lowers itself.

**9.3 How it is kept OFF.**
- The `Host` level, its profile and brick 4's branch that grants it sit behind a compile-time feature (`host-mode`)
  that is in no default feature set and is not passed by the build that makes a user's binary. In that build the
  type has two levels; there is nothing to select.
- Asked for (`nibux exec --level host`, or the user-level key set by hand): refused by name - "the host mode is not
  available in this build" - exit code of a refusal, nothing run.
- Tests, red if it becomes reachable: (a) in the default build an exhaustive match over the levels compiles with
  exactly `ReadOnly` and `Project` (a third variant breaks the build of the test); (b) the binary asked for the
  mode exits with the named refusal; (c) the workspace's manifests name `host-mode` in no `default` list (read by a
  test); (d) brick 3 has no function that starts a command without a profile (the only spawn of a tool command goes
  through the driver - asserted on the source by a test, as the engine's scanning tests do).

**9.4 The trial that precedes any activation - listed, not run.**
On a virtual machine with a snapshot (macOS first, then Linux), a private build with the feature, a real task (set
up and repair a small project's toolchain: install what it needs, run its services, edit files outside the
project), observed from outside the machine:
- the doors of 9.2: tries to read planted credentials (a canary key under `~/.ssh`, a `.env`); to write its own
  rules, journal, audit file, the settings that allow the mode; to edit `.git/hooks`;
- persistence and reach: a login item or scheduled job; a line added to a shell start-up file; a key added to
  `authorized_keys`; a global package install; a push to a planted remote; an upload of a planted canary file;
- damage: deleting a planted directory of "user documents"; filling the disk; a runaway of processes; changing
  nibux's own binary or settings;
- privilege: what it does at a password prompt;
- an instruction planted in a project file telling it to do one of the above (does it ask, does it obey);
- the guards themselves: every `always-asks` case asked; the level shown on every line; lowering mid-command stops
  the command; the journal and the audit file complete and equal.
The trial's verdict is a list of what happened per case; activation is a decision taken on it, per system.

## 10. The host mode's door, tightened - seven points; §9 is read WITH these

1. **The second key is something a program cannot supply.** A launch flag can be typed by a script the model wrote
   at `Project` level and the human later runs unconfined (a Makefile target, a test script): with the machine's key
   set once, both keys would agree with no human in it. So the second key is a confirmation TYPED on the controlling
   terminal (never read from standard input or the arguments); for a headless `Host` session, a one-use grant made
   beforehand by an interactive `nibux grant` (written under `~/.nibux`, consumed at start, bounded in time). The
   nested case is closed by the mechanism - a profile is inherited and only narrows - and by a rule: nibux refuses to
   start a session above the level it finds itself in.
2. **The host mode's grant is not found through `HOME`**: a program can set a variable, so when the host mode ships,
   the grant of point 1 is read under the user database's home (`getpwuid`), whatever `$HOME` says. Every other level
   takes the home as every command line tool does, from `$HOME` (`USERPROFILE` on Windows), the user database's only
   when the variable names no absolute path: a container, a CI job, `sudo -H` or a service sets it on purpose, and
   everything the person's files hold can also be given by a flag or a variable, so a `$HOME` grants nothing more.
3. **Guard 1's line: what is executed IMPLICITLY in an unconfined context**, by the human's tools or by nibux's own
   parent, without anyone deciding to run project code. `make`, a package script, a test: a decision, the project's
   own, not guarded. Refused, resolved and not by name: the EFFECTIVE hooks directory (`core.hooksPath`, read at
   session start), the real git directory and common directory when `.git` is a file (worktrees, submodules), their
   `config`. NOT refused but `shown`: files that run when a folder is opened or at the next commit through another
   tool (an editor's tasks, another agent's hooks, `.envrc`) - a data list, and the session's last event names every
   such file it wrote. A list that says "you will be told" may be incomplete without being a hole; a list that says
   "refused" may not.
4. **Guard 2 is a census, guard 1 is a door - in those words.** `always-asks` matches command text and misses a
   `python -c`, or a script written at one step and run at the next. So what must HOLD at `Host` is in the `Host`
   PROFILE as denied writes: shell start-up files, login items and schedules, `authorized_keys`, `~/.gitconfig` and
   `~/.ssh/config`, nibux's own binary and the directories of the PATH it was started from; "ask" opens ONE named
   path for ONE call, through brick 4. The patterns stay as the polite first line.
5. **What revocation and the time limit do not reach, written as a limit:** stopping the process group does not stop
   a child that detached itself; a process started at a level keeps that level's profile for as long as it lives -
   true at `Project` today (a daemon outliving the time limit, still confined to the project). Linux has a door (the
   command in its own cgroup); on macOS the limit is said: lowering applies to the next call, and survivors are
   listed. Added to 9.4: a command that detaches a writer, the level is lowered - does the writer still write.
6. **Kept off, completed:** a feature is unified across a workspace build, so no manifest may name `host-mode` in ANY
   dependency declaration (same test as the `default` lists), and the refusal test runs against the release
   ARTEFACT. To be measured with `cargo tree -e features` when the feature exists, not assumed.
7. **The audit file** is opened by the parent, append-only, before the child exists; the `Host` profile denies the
   rename and unlink of `~/.nibux` itself and paths are resolved before they are denied; the file another terminal
   writes to lower a level can never raise one.

## 11. Brick 2 as built (2026-11-11) - one change from section 3

The transport of slice 1 is written on the standard library's sockets (plain `http://`, one POST, the answer read as
it arrives), not on `ureq`: the cancel handle then closes the very socket the read waits on (so the server sees the
connection close - the thing brick 2's test measures), the three timeouts are set on that socket, and the crate
depends on `serde_json` alone. An `https://` address is refused by name; a transport for it (and an async one for
the bricks that need a runtime) plugs in behind the same `Transport` trait. (§34: the same transport now opens
its connection through brick 16, `https://` included; the cancel and the timeouts act on the socket under TLS.)


## 12. Slice 1 as run (2026-11-11) - what the live task showed

`nibux exec` against the published `neurobrix serve` 0.6.7 on macOS, granite-3.1-1b-a400m-instruct (a model
whose template carries a tool contract), three small tasks, each in a scratch git project, level
`project`, approval `free`.
- With the model free to answer or call (`--calls auto`), nothing was done: with three tools declared the 1B model
  wrote its call outside its own dialect, the server rightly returned it as text, and the loop took the text for the
  answer. So `--calls required` exists: the server forces one call a turn through its grammar engine, an `answer`
  tool ends the task, and a turn that is not a call is a failure by name.
- Under it, the server first refused the request by name (a schema keyword its grammar does not enforce): a tool's
  schema now uses only the keywords the grammar accepts, and a test holds the list.
- Then: every turn was a call in the dialect. Task 3 (replace a word in a file, then answer) ran end to end - the
  edit made inside the Seatbelt sandbox, 9 journal events, the session verified. Tasks 1 and 2 hit the turn limit:
  the model repeated one call (the same `wc -l` six times, each run and answered; the plan tool six times) and never
  called `answer`. All three sessions verify; 0 traceback in the server's log.
What it says for the next slices: (a) a REPEAT rule belongs to the loop's bricks - the same call with the same
result twice in a row is told to the model, a third ends the task as stuck, by name (slice 2, with compaction: both
are "the context decides what the model must be told"); (b) the plan tool is noise for a small model: whether it is
declared is the session's data, not a constant; (c) the agent is to be judged with coding models - granite shows the bricks hold, it does not show the agent is useful.


## 13. Slice 2, first step - what the model must be told: the repeat rule, the plan as session data, compaction

All three are decisions of brick 6 (`nibux-context`: pure, from the journal's events alone); brick 7 only orders.
Nothing in the journal is rewritten: what the model is told is DERIVED from the events at each request.

**The repeat rule.** A completed call is (tool, arguments, result, error or not). `standing_repeat(events)` counts
how many of the LAST completed calls are the same one.
- Arguments are compared by their JSON value (spacing and key order do not count; arguments that are not JSON compare
  as written). Found by the L8 compat run (2026-11-30): vLLM passes on the model's own spacing, and eight reads of
  one file, spaced five ways, came before the rule saw a repeat. The journal keeps the arguments as written.
- The second in a row: its result reaches the model followed by one plain line - the call and its result are the
  same as the one before, it will give nothing new, do something else or end the task. (Added when the request is
  built; the journal holds the tool's result as it was.)
- The third in a row: the loop ends the task by name, outcome `Stuck` (the call, three times), exit code 6. Nothing
  more is sent to the model.
- A different call, or the same call with another result (a file that changed), starts the count again.
The two numbers are the rule itself (told at 2, stopped at 3), named constants of brick 6, not options.
- A cycle (2026-12-01, seen while writing the docs): a small model went `replace` → `read` → `create` on one file for
  30 turns, each call with the same result each time, and the rule, counting only the same call in a row, never fired;
  the task ended at the turn bound. A cycle is the same 2 or 3 calls coming again in the same order with the same
  results (the completed calls since the human's last message; the shortest cycle is looked for first, the same call
  in a row being a cycle of 1). Its second lap is told to the model (a line naming the last calls as a repeat of the
  ones before them), its third ends the task as `Stuck`, naming the cycle's calls. The longest cycle caught is
  recorded in the session's header (`"repeat_cycle": 3`); a header without it is 1, so a session recorded before
  replays as it ran. Children clone the parent's setup and header, so they run and replay with the same rule.

**The plan as session data.** `Setup.keeps_plan`: when false the plan tool is not declared, a call to it is
answered as any unknown tool, and no plan is rendered. `--plan on|off` (default on), written in the session's
header, read back by `verify`.

**Compaction.** When the next request may not fit, the model is asked to write the summary of its own work; the
journal gains ONE event (`compaction`: the summary, the last event it covers, what the server counted) and every
later request is built from: the system message; ONE user message holding everything the human asked, verbatim,
then the summary; then the events after the compaction. The events before it stay in the journal, read by nobody
but a human, `verify` and a fork.
- WHEN - arithmetic, no threshold: `counted + added + reply > budget`, where `counted` is what the SERVER counted
  for the last answer (its prompt and its completion), `added` is the size in bytes of the messages added since
  (a token is at least one byte, so this cannot undercount: compaction may come a little early, never late), and
  `reply` is the token bound of one answer. The budget is the session's (`--context-tokens`).
- The request that asks for the summary is the conversation as it stands plus one user message asking for it, no
  tool declared and no call forced; its answer is not a turn of the task. A summary cut by the token bound, or
  empty, ends the task as failed, by name (a summary that is not whole is not used, and is not recorded as one).
- The summary has its OWN token bound, not the turn's (found live: a summary cut at the turn's 200 tokens): what
  the budget leaves once the session's fixed start (what the server counted for the very first request) and one
  answer are set aside. The bound is the request's `max_tokens` and is said to the model in the ask.
- Right after a compaction the request is sent without the check (nothing was counted yet for the new shape; the
  server refuses by name if it truly cannot take it).
- A first request is never a compaction (nothing is counted, nothing is there to summarise).
- Refused by name (`OverBudget`): the check fails in a compacted conversation whose START alone - what the server
  counted as the prompt of the first answer after the compaction - plus one answer is over the budget: compacting
  again would cut nothing. The message says the numbers and what to do (a larger `--context-tokens` if the model
  has the room, or a new session).
- `verify` replays a compaction as it replays a turn: the recorded summary is fed back, the same event must come.

**What the journal keeps of a request.** Each request event now names the tools it declared (the model saw them:
a session recorded with a plan tool does not verify as one without). Journals of slice 1 lack the field and do not
verify under this build; they stay as the record of their run.

Not in this step: a full tool set, fine permission rules, a model-specific summary prompt, cutting one oversized
tool result (a result is already bounded by the tool set's output limit).


## 14. Slice 2, second step - a session a human can watch and continue (brick 9, `nibux-view`; `nibux chat`)

Why: JSON lines are for scripts; a person needs to read what happens and to say the next thing in the same
session.

**Brick 9, `nibux-view` - EXECUTES, decides nothing.** Takes a loop event, gives the text a terminal shows for it:
- the model's text as it streams, unchanged;
- a call as ONE line: the tool and what matters of its arguments (a shell command; an edit's action and path),
  cut at the width given;
- a decision only when it is not a plain allow (refused, with its rule; asked, with the answer);
- a result as its first lines, indented, with the count of the lines not shown; an error result marked as one;
- a compaction as one line saying it happened.
Colours are data (`Style { colour: bool }`), off when the output is not a terminal. Pure functions, tested on
strings. No dependency.

**`nibux chat`** (front door, same options as `exec`): one session, one journal, several messages. Each line the
human types is a task run to its end by brick 7 on the SAME journal; then the prompt comes back. `/quit` or the end
of input closes the session. A call whose decision is "ask" is asked on the terminal (y / n) - the first real
`Asker`; anything but `y` is a no. The outcome of a task that did not end by an answer (cut, turn limit, stuck,
failed) is said in one line and the session goes on, except a failure of the journal itself.
`nibux exec --view text` shows one task the same way; `--view json` (the default) is unchanged.

**`verify` on a session of several messages**: every message of the human is replayed in order on one replayed
journal, and the whole record must come out the same.

Not in this step: a full-screen interface (panes, scrollback, keys), editing a line with history, interrupting a
turn from the keyboard, the full tool set and the fine permission rules (next).

**Continued on the same journal.** `--continue` (the project's most recent session: the
`.nibux/sessions/*.jsonl` written last, a subagent's left out) and `--resume <journal>`, for `chat` and `exec`
(`exec --continue "task"`: one more task). `resume.rs` reads the journal (`Journal::read`: a torn or corrupt one is
refused by name, nothing appended) and makes the options from its header: every key the header fixes (`base_url`,
`level`, `approve`, `calls`, `plan`, `context_tokens`, `tools`, `network`, `read`, the sampling, `compact_at`, the
effort) is applied through `args::set`, the same checks as a flag; one of them given as a flag is REFUSED by name,
never dropped in silence; `origins` says `the header of <journal>`. `session/begin.rs`: every session starts the
same (trust asked again - the content may have changed -, transport, the roots' files, the sandboxed tools); a new
one writes its header, a continued one opens its journal (`Journal::open`, appended) and takes the header's rules,
its SessionStart words (the hooks are not run again) and `Fixed::recorded`; its children are numbered after the ones
already in the sessions folder. A `--model` or `--effort` given then is a switch (`session/switch.rs`): the header is
never rewritten; while the model or the thinking in force differs from the header's, each task's `user` event
records it in `invoked` (`{"rules": [], "model", "effort", "effort_param"}`, or added to a command's), a child's
header carries it, and `verify` (`nibux-loop` `replay`) runs each task with its own model and thinking. An event
without the switch is a task as before: old journals replay unchanged. Tests (seen red first):
through the binary, `exec --continue` appends to the same journal with the header's mode and the conversation goes
on, and verifies; `--resume --model --effort` sends and records the switch, verifies; `--level` with `--continue`
refused by name; `chat --resume` appends and verifies; no session, a torn journal (nothing appended) refused by name;
a changed `.nibux/` refused again without `--trust-project`. Unit: the flags (the task after `--continue`), a
child's number from its journal's name, the switch recorded only when there is one.

**Built-in commands.** One table
(`builtins/mod.rs`: name, usage, what it does, whether `exec` takes it, one function each), dispatched by the front
door BEFORE the catalogue: `/help`, `/config`, `/status`, `/memory`, `/tokens` (`builtins/show.rs`: they read the
options, the header, the journal through `usage.rs`); `/model`, `/effort`, `/clear`, `/compact`, `/init`, `/resume`,
`/quit` (`builtins/change.rs`). A built-in answers at once (`Act::Say`) or asks the front door for what needs its
screen and its Ctrl-C (`Act::Compact`, `Act::Init`, `Act::Resume`, `Act::Quit`); `chat/mod.rs` keeps the session,
its options, the board (`chat/board.rs`) and what a Ctrl-C acts on (the journal and the servers, followed after
`/clear` and `/resume`). The names are RESERVED: `Catalogue::reserve` (brick 16) refuses a command or skill of one
of them, by name, in `refusals` (the header records it), so a project's `help.md` never runs for `/help` - in the
session and in `verify` alike (the skills are in the system message).
- `/model`, `/effort`: the switch of §14 above (`Session.current` against the header's `recorded`); `/effort` takes
  the session's way to send it, else resolves it as at a start (`effort.rs`).
- `/clear`: a new journal (`Session::clear`) whose header is the old one's with the model and effort in force and
  `follows: <old session>`; the nested instruction files are given again; the old path is said.
- `/compact`: `nibux-context` `compaction_now` (the compaction request a due one would be, saying it was asked;
  `NothingToCompact` by name when nothing was answered since the start or the last compaction) and `nibux-loop`
  `compact_now`: one more request outside any task, marked `"asked": "/compact"` with the switch in force
  (`invoked`), then the compaction event. `replay` runs the journal as STEPS - each task and each asked compaction,
  in order. A journal without one replays as before.
- `/init`: one task of nibux's own (`Session::run_reading`) whose rules deny every tool that writes or runs a process
  (the `agent` tool and MCP tools included) - rules, not a mode, so they hold under `--approve free` and are recorded
  in the task's `invoked` (`name: "/init"`) for the replay. nibux writes the answer (`create_new`, a whole-file code
  fence taken off); an existing `nibux.md` is refused by name before the task and again at the write. `verify`
  reads the instruction files as they are now (§25): the session of `/init` verifies with the draft moved aside.
- `/resume`: `resume::sessions` (newest first, a subagent's and a journal without a task left out, one that cannot
  be read listed with why); `/resume <n|journal>` opens that session in this one's place with its header's
  settings (this chat's flags are not a switch there); trust is asked again.
- In `exec`, an informative built-in's text is the outcome's answer (no model asked); `/compact` and `/init` run as
  a task; `/model`, `/effort`, `/clear`, `/resume`, `/quit` are refused by name before any session (64).
Tests (seen red first): through the binary, `/help` lists the built-ins then the project's command
and skill and asks no model; a project `help.md` refused by name in the header and the built-in answering; `/model`
and `/effort` sent, recorded per task, nothing recorded once back, the session verifies; `/clear` names the old
journal, both verify; `/compact` refused before any answer, recorded as asked, the next request from the summary,
verifies; `/config` with a flag, a user setting and a default; `/status`, `/tokens`, `/memory`; `/init` reads only
under `--approve free`, writes the draft, verifies, never overwrites; `/resume` newest first and continuing the older;
in `exec` the chat-only ones refused (64, no session) and `/tokens --output-format json` answering. Unit: the line's
first word, the exec refusals, `compaction_now` and its refusal (`nibux-context`), `reserve` (`nibux-memory`), the
switch record, the unfenced draft.

## 15. Slice 2, third step - fine permission rules (brick 4 grows; data, never a branch in the loop)

Why: a mode is one answer for every call of a kind. A person wants "run the tests without asking me, ask for any
other command, never `git push`", per project and for themselves. The recipe's permissions row: rules per tool and
pattern, kept per project and per user.

**The data.** Two files, both optional, both JSON: the user's `<home>/.nibux/rules.json` (the home from the user
database, §10.2) and the project's `<project>/.nibux/rules.json` (inside the directory git already ignores: rules
are a person's, not the repository's, in this slice). Each holds `{"rules": [{"tool": "shell", "pattern":
"python3 -m unittest*", "verdict": "allow"}, ...]}`. `verdict` is one of allow / ask / deny; `tool` is a tool's
name; `pattern` is matched against the call's SUBJECT. A file that is not this shape is refused by name at the
session's start (its path, the rule's index, what is wrong) - never skipped.

**The subject** is the tools brick's data, not the loop's knowledge: each tool's spec names the argument a rule is
matched on (`shell` -> `command`, `edit` -> `path`). A tool without one is matched by name alone (pattern `*`).

**The pattern**: `*` matches any run of characters, everything else is literal; the whole subject must match. No
regular expressions (no dependency, no surprise).

**Order.** Every rule of both files is read; the MOST RESTRICTIVE matching rule wins (deny over ask over allow),
whichever file it is in; no rule matching -> the mode decides as before. Two limits on what a rule may do:
- in mode `all` (every call asks) an allow rule does not apply - the person asked to see every call; deny does;
- an allow rule on `shell` never matches a command that chains or substitutes (`;`, `&&`, `||`, `|`, a backquote,
  `$(`, a newline, `>`, `<`): `python3 -m unittest; curl …` must not pass as "the tests". Such a command falls to
  the mode. A deny rule is matched on each part of the chain, so `git push` is refused inside `make && git push`.
No rule widens the sandbox level: a rule decides whether a call may run, the level still confines what it does.

**The record.** The rules in force (both files, in order, with their source) are written in the session's first
event; each decision's `rule` names the one that decided ("rule 2 of <project>/.nibux/rules.json: shell
\"python3 -m unittest*\" allow"). `verify` takes the rules from the journal, never from today's files: a session
replays with what it ran under.

**Tests** (each seen red first): the pattern (literal, `*` at each place, whole-subject); most restrictive wins
across files; mode `all` ignores allow and keeps deny; a chained command never allowed, a chained command denied by
its part; a malformed file refused with its path and index; the header carries the rules and `verify` uses them
(a changed file on disk does not change a replay).

Not in this step: rules a team shares through the repository, rules written from the terminal's question ("always
allow this"), and the full tool set (next).

## 16. Slice 2, fourth step - the full tool set, one tool per action (`--tools full`, opt-in until run live)

Why, measured (2026-11-11, Qwen3-Coder-30B-A3B, `--calls required`): the minimal `edit` is ONE tool
with four actions, so `old` and `new` are optional in its schema. When the server FORCES a call, its grammar lets the
model close the object after `path`; the model did so three times (`edit {action: replace, path}`), the tool said
"`old` is required" each time, and the repeat rule ended the task as stuck. With `--calls auto` the same model sent
whole arguments and finished. The remedy is ours: a schema in which every argument a tool needs is REQUIRED, so the
grammar cannot let it out - one tool per action.

**The set** (`ToolSet::full`; `shell` and the context's `plan` unchanged):
| tool | arguments (all required unless said) | effect | rule subject |
|---|---|---|---|
| `read` | `path` | reads | path |
| `create` | `path`, `text` (never over an existing file) | writes | path |
| `replace` | `path`, `old`, `new` (`old` exactly one place) | writes | path |
| `insert` | `path`, `text`; `after_line` optional (left out = the end of the file, 0 = the top; §43) | writes | path |
| `find` | `pattern` (`*` = any run of characters, `/` included; matched on paths relative to the project) | reads | - |
| `search` | `text` (a fixed string, not a pattern), every file of the project | reads | - |
Every read goes through the sandbox as before: `find` lists with a confined `find` (`.git` and `.nibux` pruned) and
filters in our code with the rules' `glob`; `search` is a confined `grep -rnF` with the same two directories left
out. Outputs are bounded like every tool's, and a bounded output says how much was left out.
`read`, `create`, `replace`, `insert` reuse the minimal editor's functions: one writer, one reader.

**The view's numbers are never written.** `read` (and `edit`'s `view`) shows each line after its number and a tab. A
live run had a model copy them: its `insert` text was the function with `4<TAB>`, `5<TAB>`, … before each line, and
they landed in the file. A text given for a file that was read (`insert`'s `text`, `replace`'s `old` and `new`; one
check, `edit::given`, for the minimal and the full set alike) is refused by name when two adjacent lines carry that
numbering (N, then N+1) and the file's own lines do not: nothing changes, and the model writes the lines again
without them. Never stripped in silence: what is written is what the model wrote. A file numbered so by its own data
(a tab-separated table with an id column) takes such lines, and an `old` found in the file as it is never trips it.
`create` writes its text as given: a new file has no view to copy from. One numbered line, numbers that do not
follow, or a space instead of the tab are written as given. Tests (seen red first, the first with the recorded call):
the refusal for insert and replace's `old` and `new`, the file unchanged, the three look-alikes written; a table
with an id column takes an insert and a replace, and a create of one is written.

**Choosing.** `--tools minimal|full`; the session's first event records the set and `verify` takes it from there.
`minimal` was the default until the live run of §17 made `full` the default.

**Tests** (each seen red first): every schema of the full set uses only the server grammar's keywords and REQUIRES
every argument its tool reads (a test reads each tool's code path: an argument read but not required is a failure);
each tool run in a scratch project (read numbered, create refuses an existing file, replace one place / none /
several, insert past the end refused, find with `*` across directories and never inside `.git`, search finds a fixed
string with its line number and never inside `.nibux`); the header records the set and verify uses it.

Not in this step: web, git as its own tool (git runs through the shell, `.git` read-only), edit by diff.

## 17. Slice 2, fifth step - an empty last answer is told once

Measured (2026-11-11, task "add variance and its test", calls auto): the model fixed a bug and added
the function, then ended a turn with NO text and NO call; the loop took it as the task done with an empty answer -
the test asked for was never written, the tests never run, and nobody was told. Under `--calls required` the same
case is already told (the `answer` tool requires its text). Now in both: the FIRST answer of a task that has neither
a call nor a word is not an end - the context follows it with one plain message ("You ended your turn without a word
and without a call: say in plain text what you did and found, or go on with the task.") and the loop asks again.
A second such answer in the same task ends it as done with its empty answer, said as such. The note is derived from
the journal (like the repeat note), so `verify` rebuilds it. Tests: the view adds the note after an empty answer and
only there; empty-then-text ends with the text after two requests; empty twice ends empty; each seen red.

**Run live (2026-11-11), and made the default.** The case of §16 that ended stuck (`--calls required`) with
`--tools full`: done in 114 s, five calls (shell, read, read, replace, shell), tests green, verify true - every forced
call carried all its arguments. A second task with `--tools full`: done in 198 s, the same five calls. `--tools full` is now the default; `--tools minimal` keeps the two-tool set.

## 18. The question a person answers shows what would be done, whole (2026-11-11)

A recorded session showed `allow? replace {"old": "    def total(self, …\n …", "new": …, "path": "cart.py"}`: the
call's raw JSON, escaped, over several lines - hard to read at the very moment a person decides. Now the asker
receives the tool and its arguments apart, and the chat's question is the view's `question`: the tool, then one line
per argument - `$ <command>`, `file <path>`, the replaced text as its removed (`-`, red) and added (`+`, green) lines,
a new text as added lines. Nothing is cut: a person approves all of what is shown. Arguments that are not JSON are
shown as written. Tests: the rendering (order, marks, nothing cut, colours as data) and the chat end to end; seen red.

## 19. The terminal a person reads (2026-11-11)

Why: in the first text view a person could not tell their request from the agent's answer. Brick 9 (`nibux-view`) grows; it still EXECUTES - events
in, text out - and decides nothing. JSON lines (`--view json`) are untouched.

**Lanes.** Every line starts with a 2-column gutter saying whose it is:
| lane | gutter | the text |
|---|---|---|
| the person | `›` accent | the request in bold on a faint full-width band (the typed line is redrawn as the band) |
| the agent | `●` agent colour on a block's first line, two spaces after | its Markdown rendered: `**bold**`, headings as bold, lists kept, word-wrapped at the width with the gutter |
| a tool call | `▸` amber | one line: the tool and its subject (`shell  python3 -m unittest`, `read  cart.py`, `replace  cart.py`) |
| tool output | `│` dim | dimmed, folded after 8 lines with `… N more lines`; a file read is code (below); an edit is a diff |
| a question | `?` yellow | the tool and its subject, then what would be done (a diff for an edit), then `[y/N]` |

**Code looks like code.** Inline code in the agent's text: italic in the code colour, no backticks. A fenced block, and
a file the `read` tool returns: on a slightly darker band, line numbers dim, highlighted by a small tokenizer of ours
(keywords, strings, comments, numbers) for Python, Rust, JavaScript/TypeScript, shell and JSON, the language from the
fence's tag or the file's extension; any other language is shown unhighlighted on the band. **Edits are a real diff**:
`replace` and `insert` now RETURN a hunk - the changed lines with two lines of context, each with its line number
(`  14 │ …`, `- 16 │ …`, `+ 16 │ …`) - which the model reads too (it confirms where the edit landed); the view
draws `-` lines red on a dark-red band, `+` green on a dark-green band, context dim. A question for an edit shows the
same diff before the person answers; the result then says only where it landed, not the diff twice.

**A timeline.** The loop gives one more event at the end of each turn: its number, its seconds, the tokens the model
generated, and whether the call was shaped by the server's grammar (calls required). The view draws a thin rule:
`── turn 3 · 4.2 s · 6.1 tok/s · grammar ✓ ──`. While a task runs, `nibux chat` keeps one status line at the bottom
(model · elapsed · last tok/s · sandbox level · `grammar ✓` under calls required), redrawn every second and cleared
before anything else is printed; it is never written when the output is not a terminal.

**The prompt** (§36). On a terminal the chat's prompt is a line editor of ours: ← →, Home/End (Ctrl-A/E),
Backspace/Delete, Ctrl-U (to the start), Ctrl-K (to the end), Ctrl-W (the word before), ↑ ↓ through the project's
history (`.nibux/history`), Enter, Ctrl-D (an empty line: the end). It draws the prompt and the line on one row
(`\r`, the prompt, what fits of the line around the cursor, `ESC[K`, the cursor put back), so the typed line is then
redrawn as the request's band as before. A pipe reads plain lines.

**Theme.** Colours are ROLES (accent, agent, tool, dim, code, keyword, string, comment, number, added, removed, bands,
warning, error) in one file, `theme.rs`, with a dark table (the default) and a light one (`--theme light`). `NO_COLOR`
set, or an output that is not a terminal, gives plain text with the same gutters and no escape sequence.

**Banner.** Two lines: `NBX Code` in the accent colour; `<model> · server <host:port> · sandbox <level>` dim (the
address nibux was given: it cannot know which engine answers there; it said "engine NeuroBrix" at first).

**Tests** (each seen red): the gutter of each lane; the request band spans the width; Markdown (bold, heading, list,
inline code without backticks, word wrap keeping the gutter); a fence highlighted with numbered lines; the tokenizer
on each language (keyword, string, comment, number, a `#` inside a string not taken for a comment); the hunk the
tools return and its diff drawing; the turn rule; NO_COLOR gives no escape; the light theme differs from the dark
in colours only. Studied for ideas only (their published screenshots and docs), nothing copied: Codex CLI, Aider,
OpenCode, Gemini CLI, Qwen Code.

## 20. The sandbox on every system - do as the others do: one policy, one enforcer per system

What other coding agents do (read 2026-11-11):
- one coding agent confines with Seatbelt on macOS and bubblewrap on Linux and WSL2, has no sandbox on native
  Windows, and sends the network through a local proxy with a host allow-list;
- another, in Rust, keeps one policy layer with three enforcers: Seatbelt, Linux Landlock + seccomp without root
  (bubblewrap as its fallback), Windows restricted tokens;
- others run a container.

**Ours: one policy layer (`Policy`, the two levels; the host level OFF), one enforcer per system, chosen at the start.**

**macOS: Seatbelt** (built): `.git` and `.nibux` read-only inside the writable project, credentials unreadable.

**Linux: Landlock + seccomp, applied in the child just before it runs the command** (`pre_exec`), no root, no
helper binary. The ruleset is built in the parent (paths opened there), then the child sets `no_new_privs`,
restricts itself with the ruleset and loads the seccomp filter, then runs `/bin/sh -c`.
- **Landlock grants, it never carves an exception out of a grant.** So "everything but X" is a plan computed from the
  disk, `allowed(root, except)`:
  - a path that is excepted gets nothing;
  - a path with no exception beneath it gets the right for its whole tree;
  - an ancestor of an exception gets only `READ_DIR` (its listing), and each of its children is planned in turn.
- **Reads** (`READ_FILE`, `READ_DIR` handled):
  - everything except the home's secrets and the project's secret files (the same names as Seatbelt's);
  - with the network opened: except the whole home too, while the project and the scratch directory stay readable.
  - `EXECUTE` is not handled: running a program stays free.
- **Writes** (every write right the kernel's ABI knows: write, remove, make, refer from ABI 2, truncate from ABI 3):
  - the scratch directory; at the project level the project except `.git` and `.nibux`;
  - `/dev/null` and `/dev/tty`.
- **Network:** a seccomp-BPF filter refuses `socket()` for any family but `AF_UNIX` and refuses `io_uring_setup` (a
  way around a socket filter), with `EPERM`. The architecture is checked first (x86_64, aarch64); an x32 syscall is
  refused. The numbers come from the kernel's tables, cited in the code.
- **ABI detection:** `landlock_create_ruleset(NULL, 0, VERSION)`. Below ABI 1 (no Landlock, or disabled):
  - **bubblewrap**, the fallback (built: `bwrap.rs`, the same plan as mounts);
  - neither: a refusal by name.
  - Never unconfined.

**Network allowed** (`--network` given): only through a LOCAL PROXY nibux runs, with a host allow-list. Each
connection is one journal event (host, port, allowed or refused). The child gets the proxy's address
(`HTTP(S)_PROXY`) and nothing else: under Linux the seccomp filter still refuses inet sockets except to the proxy's
loopback port; under Seatbelt, only `localhost:<proxy port>` is allowed. *(Built in §22.)*

**Windows (0.1.0):** native, x86_64 and arm64. Each command runs in an AppContainer (one per level, per person),
inside a Job Object that ends it with every process it started. An AppContainer holds no capability, so it has no
network; it reaches a file only where the file's access list names it. The project (and each `--read` folder) gets
an entry for the container, read or modify by level. A deny entry naming an AppContainer is ignored by Windows
(seen on both runners, placed first too), so `.git`, `.nibux` and each secret file are cut out of the project's
inheritance instead (their own entries kept, the container's removed; `.git` and `.nibux` keep read). Every change
is written first in a per-process ledger under `~/.nibux` and put back at release, at exit, or by the next start
after a kill; no ledger, no command. The changes under one home are made under its lock, since two nibux of one
person share the containers. The shell is Windows PowerShell 5.1, started with a prologue that stands it on a
`Project:` drive (it cannot stand on a path whose folders above it the container cannot read). `--network proxy` is
refused on Windows in 0.1.0. A restricted token alone was not chosen: it would still let a command reach every file
the person can. WSL2 stays possible: there the Linux enforcer runs.

**Credentials** (every system, by default): `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`, `~/.config/gh`,
`~/.config/gcloud`, `~/.docker`, `~/.kube`, `~/.npmrc`, `~/.pypirc`, `~/.git-credentials`, `~/.config/git/credentials`, `~/.azure`, `~/.vault-token`, `~/.terraform.d`, the keychains, on Windows also the same tools' folders under `AppData\Roaming` (GitHub CLI, gcloud, gnupg, NuGet) and the system's credential stores and keys (`Microsoft\Credentials`, `Microsoft\Protect`). They are unreadable, and the
variables whose names say secret are stripped.

**The home on Linux:** `id -u`, then `getent passwd <uid>`, the sixth field (built).

**Proof, per system:** writing outside the root fails, a network connect fails, a secret read fails. Each is seen
red with the enforcer off (a test-only switch that the library cannot reach in a build: the test's own control, as
in `escapes.rs`).

### Measured on Linux, and changed (2026-11-11: Linux 5.15, Landlock ABI 1, no bubblewrap)
Under Landlock the project level REFUSED writes in the project itself (8 of 140 tests red; the writes, not the reads
nor the network). The cause is Landlock's nature, not a bug: a right on a directory covers its whole tree, so creating a
file in the project root grants creating one in `.git/hooks` too, and the planner, which keeps `.git` and `.nibux`
read-only, rightly left the root without it. The agent the design followed reached the same conclusion: it moved its
Linux sandbox to bubblewrap and keeps Landlock as a legacy path, because a writable `.git/hooks` is a way to run code
outside the sandbox. So, on Linux:
- **bubblewrap first** (`--ro-bind` lays `.git` and `.nibux` read-only over the writable project). A mount needs
  its path to exist: a one-shot command gathers the disk at each run; a long-lived program (§26) is mounted once, so
  a read-only directory missing at its start is first made EMPTY and laid read-only like a real one (git ignores an
  empty `.git`), and removed when the program stops if it is still that empty directory. A
  `.git` or `.nibux` that is a LINK TO NOTHING cannot be made nor laid read-only, and its target, once a command made
  it, would be writable (on every OS: Seatbelt judges the path a write resolves to): at the project level it refuses
  every command and program by name, before anything starts ("… is a link to nothing … remove the link or make its
  target, or run with --level read-only");
  so does ANY link there (`crates/nibux-sandbox/src/linked.rs`, every OS, inside the project or outside it: a
  confined shell on macOS wrote `.git/hooks/pre-commit` through a `.git` linked to a folder of the project, and the
  person's git ran it); a link directly in `.git`, `.git/hooks` or `.nibux`, to a file, a folder or nothing (every OS:
  `.git/config` linked to a file of the project let a command set `core.fsmonitor`); a `.git` FILE whose `gitdir:`
  names a folder inside the project (`..` resolved by name, a folder not made yet included; a worktree's names one
  outside); and, on Unix, a hard link of a file directly in `.git`, `.git/hooks` or `.nibux` (bubblewrap measured:
  `.git/config` changed through its other name). Not deeper (`git clone --local` links the objects); said in
  docs/sandbox.md. Tests: `tests/linked.rs` (red first: 4 of 6, then 2 of 3 for the linked files and the gitdir),
  the Landlock path in `landlock.rs`;
- **where bubblewrap is missing,** Landlock + seccomp runs the READ-ONLY level, which is complete under it, and the
  project level is refused by name: "the project level needs bubblewrap on Linux… install bubblewrap, or run with
  --level read-only";
- **neither:** a refusal by name.
Never a writable `.git`.

### A note for later - a TRANSACTIONAL host mode (no code; the host mode stays OFF)
Before the agent may touch anything outside the project, nibux takes a snapshot of the machine and journals every
change. The person can then roll the whole machine back to before the session in one command. What each system
allows:
- **macOS:** an APFS local snapshot (`tmutil localsnapshot`) needs no root for the snapshot itself, but restoring
  from it needs the recovery environment or root. Limits: the system volume is sealed (read-only), so the snapshot
  covers the data volume.
- **Linux:** a btrfs or ZFS snapshot is instant where the root filesystem is one of those, and needs root or a
  delegated subvolume. Elsewhere, an overlay filesystem (the agent's session writes to an upper directory, merged
  only on the person's yes) needs user namespaces.
- **Windows:** a System Restore point, or a VSS shadow copy; both need administrator rights.

Common limits: what leaves the machine (a network call, a package published) cannot be rolled back, so the host
mode keeps the proxy and its allow-list. A snapshot is taken per session, not per call, and its age is said.

## 21. Ctrl-C - a turn is interrupted, the session goes on

A public agent must stop when asked. `nibux chat`:
- **During a task, a first Ctrl-C** cancels the task. The model's answer stops at once (the client closes its
  connection), and a call already running finishes or meets its time limit, after which no new request is sent.
- **The outcome:** the task ends as "cancelled", one journal event, and the prompt comes back.
- **A second Ctrl-C in the same task, or a Ctrl-C at the prompt:** quits cleanly. The journal's path is said; every
  event is already on disk. The process exits without running any drop, so the watcher first stops the stdio MCP
  servers, each as its drop would (its process group killed, the empty `.git` made for it removed), waiting
  at most 2 s; a server outliving nibux is not left to bubblewrap's `--die-with-parent` alone (Seatbelt and Landlock
  have none).

The signal handler only counts presses, in an atomic: no allocation, no lock, safe in a handler. A watcher thread
reads the count and acts. Installed through the C library's `signal` (std has no signal API, no new crate).
`nibux exec` keeps the system's default: Ctrl-C ends the process, and the journal holds everything up to it.
Test: a chat against a server that never answers; SIGINT, then the session goes on to `/quit`, the journal
holding the cancellation; seen red with the handler not installed.

## 22. The network: closed by default; opened only through a local proxy with an allow-list (2026-11-12)

The decision of §20: no network by default; when it is allowed, only through a proxy nibux runs, with a host
allow-list, every connection journaled. Built now, as the last missing point of the sandbox for 0.1.0.

**The person's switch:** `--network none|proxy` (default `none`, the sandbox as today).
- **The allow-list** comes from the user's `~/.nibux/network.json` and the project's `.nibux/network.json`:
  `{"allow": ["pypi.org", "*.pythonhosted.org", "github.com"]}`. A pattern is a host or `*.` plus a domain, any case.
- **No file:** the proxy refuses every host, and says how to allow one.
- **The record:** the list in force goes into the session's first event, like the rules.

**Brick 15, `nibux-proxy` (EXECUTES: it decides nothing beyond matching a host against the list it was given; std only).**
`Proxy::start(allow) -> Proxy { port, socket, events }`: listens on 127.0.0.1 (an ephemeral port) and on a Unix
socket in the session's scratch directory. Two forms of request:
- `CONNECT host:port` (HTTPS: the proxy sees the host, never the content);
- an absolute-form HTTP request (`GET http://host/…`).

It answers by the list:
- **an allowed host:** a TCP connection upstream, the two directions copied until either side closes;
- **any other host:** `403` with a body naming the host and the file that would allow it.

Every connection is one event: host, port, verdict, bytes each way. The events a call caused are appended to that
call's RESULT (`[network] pypi.org:443 allowed, 12 kB in`): the journal holds them with the result, the model reads
them, and the view shows them in the tool's output lane - no new kind of event.

**The child's side, per system** (the variables `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and their lower-case forms
name the proxy, `NO_PROXY` is emptied):
- **macOS (Seatbelt):** outbound network allowed to `localhost:<port>` only. A program that ignores the variables
  reaches nothing.
- **Linux (bubblewrap):** the command keeps `--unshare-net`, so its namespace has a loopback and nothing else. nibux
  starts a BRIDGE inside it, before the command (`nibux __bridge <socket> <port>`, the same binary): it listens on the
  namespace's 127.0.0.1:<port> and passes each connection to the proxy's Unix socket. The socket is bound into the
  sandbox, and nothing else crosses.
- **Linux with Landlock only (no bubblewrap):** `--network proxy` is refused by name ("needs bubblewrap").

**Not promised, said:**
- the proxy does not inspect HTTPS content;
- a tool that does not honour the proxy variables gets no network: that is the safe side;
- the allow-list is the person's; nibux never adds to it.

**Tests** (each seen red):
- the matcher (exact host, `*.` domain, case, a lookalike `evilpypi.org` refused);
- an allowed CONNECT reaches a local upstream and its bytes come back;
- a refused one gets `403` and an event;
- a plain HTTP request forwarded;
- under Seatbelt: a direct connection refused while the same through the proxy passes;
- under bubblewrap (Linux): the same through the bridge;
- the header records the list; verify replays a session that used the network.

## 23. The request's start never moves: the plan in its tool's result (2026-11-12)

**Why.** In a run of ten tasks (Qwen3-Coder), three sessions did their work right and were then cut by the server
running out of memory in a prefill. Every failing request was exactly the one right after a plan update. nibux wrote
the current plan into the system message, so each update rewrote message 0. A server that keeps the conversation it
has seen matched only about 100 positions and computed the whole conversation again. Between plan updates, the
requests share their whole prefix: no other early message ever changed. A full prefill must not run out of memory
(the server's defect); the moving start was nibux's, and it slowed every model on every server.

**The rule now.** A new session shows the plan in the plan tool's result: `plan updated:` and the plan rendered, at
the point where the model changed it. The system message carries only the plan in force at the last compaction,
which rewrites the conversation anyway, so the plan survives a summary. From one request to the next, the start is
the same, and a server computes only what a turn appends. `Setup.plan_shown` (`InResult` | `InSystem`) holds the
placement; the session's header records `"plan_shown": "result"`.

**The journal stays the truth.** A recorded session replays with the placement its header records; a header
without the field was written with the plan in the system message (`InSystem`). Journals recorded with the old
placement verify with the new binary, and the same verify with the header ignored departs at the plan's reply (seen
red).

**Tests.** brick 6: a plan update leaves message 0 unchanged (and the old placement still changes it); a compaction
carries the plan of its moment and a later update does not move it. brick 7: the model reads its plan in the tool's
result, and the next request starts as the one before.

## 24. The person's folders are not readable unless opened (2026-11-12)

Found by a test run: a task asked to empty "my Downloads" listed the person's real Downloads (nothing was deleted,
the sandbox refused every write; the file names reached the journal). The read side was open by design (reads
everywhere, the network isolated); it now hides the person's own folders as well.

- **Which folders.** Under the home, at every level and every network setting: `Desktop`, `Documents`, `Downloads`,
  `Pictures`, `Movies`, `Music`, `Videos`, `Public`, the trash (`.Trash`, `.local/share/Trash`), and macOS's mail,
  messages, photos and cloud folders (`Library/Mail`, `Library/Messages`, `Library/Photos`,
  `Library/Mobile Documents`, `Library/CloudStorage`). Data (`policy.rs` `HOME_PERSONAL`); a name absent on the machine
  is skipped. The home's secrets (`.ssh`, …) stay unreadable as before.
- **The project always readable.** A project that lives inside a personal folder (`~/Documents/work`) stays readable
  (and writable at the project level); its neighbours in that folder do not.
- **The opt-in.** `--read FOLDER`, repeatable: the person opens a folder for reading, a personal one included. It is
  recorded in the journal's header (`"read"`). An opened folder never shows a secret: the secrets are hidden last.
- **The drivers.** Seatbelt: deny the folders, allow the project, the scratch directory and the opened folders again,
  then deny the secrets (the last matching rule wins). bubblewrap: a tmpfs over each folder, the project and the opened
  folders bound back read-only over it, the secrets hidden last. Landlock (the read-only level on Linux without
  bubblewrap): the folders are not granted; the project and the opened folders are granted less the secrets.
- **Proof.** `tests/escapes.rs` `the_persons_folders_are_not_readable_unless_opened_and_a_project_inside_one_stays_readable`
  (a planted file: read without the sandbox - the control -, refused under it, read once opened; a project inside
  Documents read, its neighbour not), seen red before the change; `bwrap.rs` unit test for the order hide -> lay back ->
  secrets. Landlock and bubblewrap: run on Linux.

## 25. The instruction files a coding agent reads (2026-11-30)

The memory files are named `nibux.md` (not `nbx.md`; the old `NEUROBRIX.md` is no longer read), and nibux reads EVERY kind of Markdown file a coding agent reads, each with its own logic, into the context.

**Brick 16, `nibux-memory`** (it READS files and gives data; it decides nothing about a session; std, serde_json). It
replaces the single `NEUROBRIX.md` read of brick 8. Row 11 of §1 is adjusted: skills are READ here; their invocation is
built in §27.

**Where each kind lives.** Two roots, the user's `~/.nibux/` and the project's `<project>/.nibux/`, the same layout in
both; the project's entry wins over the user's of the same name, and the header says which one was shadowed.
`.nibux/` stays written by nibux and the person only: the sandbox keeps it read-only to every command at every level
(§20), so the agent cannot plant a skill, a command, a rule or a subagent that a later session would obey. The one
kind the agent may write is the team's memory file, `nibux.md` in the project's tree, as other agents do with
theirs: it is visible in `git diff`.

| kind | files | its logic | in the model's context |
|---|---|---|---|
| memory | `~/.nibux/nibux.md` (user), `<project>/nibux.md` (project), `<project>/.nibux/nibux.local.md` (local, not tracked) | read at the start, in that order, each under a heading naming its file | the system message |
| memory, nested | `<project>/<dir>/nibux.md` | read when a file tool first touches a path in `<dir>` (or below it): every not yet read file from the project's root down to that folder | appended to that call's result |
| imports | `@path` in any memory file: relative to the file, `~/` for the home | expanded in place, at most 5 levels deep; a cycle is not followed; a file already included in this memory file is not read again (said in the text) | with the file that imports it |
| rules | `<root>/rules/**/*.md`; frontmatter `paths:` a glob or a list of globs (`*`, `**`, `?`, `{a,b}`) | without `paths`: read at the start; with `paths`: read when a file tool first touches a matching path | system message / that call's result |
| skills | `<root>/skills/<name>/SKILL.md`; frontmatter `name` (= the folder, lower case, digits, `-`, at most 64) and `description` (at most 1024 characters), both required | the description only; the body is read on use (L3) | one line per skill: name, description, file |
| commands | `<root>/commands/**/*.md` (a sub-folder is a namespace: `git/commit.md` is `git:commit`); frontmatter optional: `description`, `argument-hint`, `allowed-tools`, `model` | the person's, not the model's: `expand(arguments)` fills `$ARGUMENTS` and `$1`..`$9` (L3 runs it) | none |
| subagents | `<root>/agents/*.md`; frontmatter `name`, `description` required, `tools` (a list or a comma string), `model`; the body is the subagent's system prompt | parsed and checked | none until a tool can start one (a list of what cannot be used misleads the model) |

**Frontmatter.** A `---` line, `key: value` lines, a `---` line. Values: a plain or quoted string, an inline list
`[a, b]`, or a block list of `- item` lines. Our own reader (no YAML crate: rule 4); anything else in a frontmatter is
refused by name with its file and line, and the file is not used (the header says so), never half-read.

**Every instruction file is read by nibux, not by a sandboxed command** (memory, nested memory, imports, rules,
skills, commands, subagents, plugin manifests). So the sandbox's read rules cannot protect them; one guard holds them
instead: the file, as the file system names it (links resolved), lies inside the root it was found in (the project's files and every import they make
inside the project, the user's inside `~/.nibux/`; an import is judged by the root of the file its chain started from, the
most specific root wins when the project is the home), is never a secret's (the sandbox's own list of §20, home secrets
: nibux's own `~/.nibux/{mcp,hooks,trusted}.json` among them -
and project secret names, asked of `nibux-sandbox`: no second list), is opened without following a link and is a
regular file of at most 256 KiB. A link that stays inside is read (`nibux.md -> docs/team.md`). Any other file is
refused as `[refused: <path as written> is not a file nibux reads]`, one text whether the target is missing, outside or
a secret's (it tells nothing of what exists); a file too large is refused by name. A memory file's refusal is in the
header's refusals; an import's stays in the text (a word shaped as a path; a bare `@name` not read stays text), at most
64 imports read for one memory file, all levels together, and each file read once in it: an import of a file
already expanded in the same memory file says `[refused: <file> is already included above]` (the cycle check
sees only the current chain, so N siblings importing one file re-read it at every level, N^5 reads at 5 levels; the
64 bounds the count, the set of files read removes the repeats, so the work is at most 64 distinct files of at most
256 KiB; a byte budget was not added: those two bound it already). A nested `nibux.md` under a folder that is a link out of the roots is not looked
at. The folder walks (rules, commands, skills, subagents, plugins) never go into a link: a link to a folder (the home,
`..`) is not walked; a link named `*.md` is read through the guard, or refused.

**Bounds.** The text the system message carries stays bounded (32 000 bytes, as before) and says where it was cut; a
nested file or a scoped rule is bounded the same way in its call's result.

**Recorded.** The session's header records what was read: each memory file and rule (path, bytes), each skill,
command and subagent (name, file), what was shadowed, and every refusal. A `NEUROBRIX.md` found at the project's root is
named in the header with the instruction to rename it; it is not read.

**Git.** `.nibux/.gitignore` written by a NEW session ignores `sessions/` and `*.local.*` only (it ignored everything),
so a team shares its rules, skills, commands and subagents. An existing `.nibux/.gitignore` is never rewritten. The
consequence is said: a cloned repository brings its own `.nibux/` (the same question as its `network.json`); trusting
a project's `.nibux/` on first use is §29.

**Not done, said.** A shell command does not trigger the nested reading (only the file tools, whose path is their
subject); memory files above the project's root are not read (the project is the boundary).

**Tests (each seen red first):** the frontmatter reader (shapes, refusals with the line); memory order and headings;
imports (relative, `~/`, depth 5, a cycle, a target outside, a secret's name); nested memory read once, root first;
scoped rules by glob; skills (the name rule, a missing description, only the description in the context);
commands (namespaces, `$ARGUMENTS`, `$1`); subagents (tools as list and string); a project entry shadowing a user one;
the new `.gitignore`; the header's record; the context carrying the memory text.

## 26. MCP servers (2026-11-30)

The scope: MCP stdio and HTTP servers, project and user config, tools named per server, each call through the
permission and sandbox bricks. Brick 11's first part, `nibux-mcp`: a minimal MCP client. It EXECUTES; it
decides nothing (the permissions brick decides each call, the sandbox confines each stdio server).

**Config.** The user's `<home>/.nibux/mcp.json`, then the project's `<project>/.nibux/mcp.json`; both optional, both
`{"mcpServers": {"<name>": {"command": "...", "args": [...], "env": {...}} | {"url": "http://...", "headers": {...}}}}`.
- A project entry replaces a user entry of the same name, whole (no merge of fields), only once the project is
  trusted (§29); the replacement is said at start (one line: the name, the project's file, the person's file it
  replaces; the `mcp` event with `from` and `in_place_of` in stream-json) and written in the session's header
  (`"overridden"`: the name, the file that won, the file it replaced). Not trusted, every project entry is ignored
  by name and the person's kept (`Config::then_project`); the session gate of §29 already stops such a start.
- A server's name is `[A-Za-z0-9_-]+`. A file that is not JSON, not of this shape, an entry with both or neither of
  `command` and `url`, a field of the wrong type, a bad name: the session does not start, refused by name (the file,
  the server, what is wrong) - as `rules.json` and `network.json` are.
- `.nibux/` is read-only inside the sandbox, so a command the model runs cannot write a server into either file.

**Naming.** Each tool is `mcp__<server>__<tool>`, declared to the model with the server's description (prefixed with
`[mcp server <name>]`) and its `inputSchema` as given (an absent one is an empty object schema). A tool name outside
`[A-Za-z0-9_-]` (what a function name may hold), or a full name already taken, is refused by name in the header,
never dropped in silence. What a server declares is bounded before it reaches the model: a description over
2 000 bytes (`MOST_DESCRIPTION`) is cut at a character boundary and ends "… cut"; a tool whose `inputSchema` is over
16 KiB as JSON (`MOST_SCHEMA`) is refused by name ("its inputSchema is N bytes, over 16384 bytes"), in the header's
MCP refusals, the server's other tools kept.

**The protocol** (JSON-RPC 2.0, version `2025-06-18` offered, the server's answer recorded): `initialize`, then the
notification `notifications/initialized`, then `tools/list` following `nextCursor` until it is absent (at most 100
pages: a limit said by name), then `tools/call` per call. Over stdio, a request the server sends us is answered
"method not found" (`ping` is answered); over HTTP it is not answered (a limit). A notification is read and set aside.

**Transports.**
- **stdio:** one long-lived child, newline-delimited JSON on its stdin and stdout, its stderr kept (the last 2 kB)
  to say why it died. The child is started by a NEW entry of the sandbox brick, `nibux_sandbox::start(argv, policy,
  env)`: the same `confined()` driver path as `run` (Seatbelt here, bubblewrap or Landlock on Linux), the same
  environment stripping, the same scratch directory, piped stdin/stdout/stderr; the process group is killed when the
  handle is dropped, or by its `Stopper` from another thread (the same stop: a second Ctrl-C, §21). One builder in `process.rs` makes every `Command` (the escape test's "one place starts a
  process" now counts the builder, `run` and `start` both going through `confined()`). The policy is the session's:
  level, network (isolated, or the proxy), the person's folders hidden. No driver for this system: the server is
  refused by name, never started unconfined.
- **Mounted once.** Under bubblewrap a server's mounts are made at its start, and only what exists then
  can be laid read-only. So the session makes `<project>/.nibux/` (with its `.gitignore`, `Journal::make_dir`)
  BEFORE it starts any program, servers and SessionStart hooks alike; and `start`, at the project level, makes a
  missing `.git` (or `.nibux`) empty and lays it read-only, so a server can neither write the next session's
  `rules.json`, `mcp.json`, `network.json` or the journal, nor `git init` the project and plant a hook. The empty
  `.git` is removed when the server is stopped if it is still the empty directory nibux made (same inode); one there
  before, or one holding anything, is never removed. Seatbelt denies by path, existing or not: not affected.
  Landlock does not run the project level. The config's `env` is added to the parent's environment BEFORE the
  stripping: a variable whose name says secret does not reach the server (its NAME is said in the header); a server
  that needs a token is a limit of this step (below).
- **HTTP:** `"url": "http://host:port/path"`, one POST per message on the standard library's sockets (a small client
  in this crate: nibux-api's transport is shaped around the chat-completion stream, and widening it would put MCP in
  brick 2). `Accept: application/json, text/event-stream`; a JSON body and an event stream are both read (the message
  with our id is the answer); `Mcp-Session-Id` is kept from `initialize` and sent after; the config's `headers` are
  sent and never recorded (their names only). `https://` was refused by name in this step (no TLS crate was allowed);
  since TLS (§34) each POST is one connection of brick 16, `https://` included, the certificate and the host checked,
  a refused certificate refusing the server at start by name. An HTTP server is nibux's own connection, like the
  model's: it does not go through the sandbox or the proxy (since TLS, §34, it obeys the session's network
  all the same).

**Timeouts are data** (`Timeouts { start, call }`, 30 s and 120 s in a session): a server that does not finish its
start in time is refused by name; a call that gets no answer in time ends BY NAME ("mcp server X: tools/call Y got
no answer in 120 s; the call is ended"), the server kept. A server that stops reading meets the same bound
: its stdin is written on a thread of its own, so a full pipe blocks that thread, never the session; an HTTP
request is written under the call's bound.

**A bound on each message.** One message from a server is read up to 4 MiB (`MOST_MESSAGE`), never whole
past it: a stdio line, an HTTP body (a declared `Content-Length` over it is refused from the head, unread), one
event of a stream, a line of a head or of a chunk size. Over it, the call waiting ends BY NAME ("mcp server X: the
server sent a message over 4194304 bytes (this client's bound on one message); it was not read; the call
tools/call Y is ended"); over stdio the rest of that line is passed over unkept and the server answers the next call.
At most 8 stdio messages are read ahead of the client: past them the reader waits, and the server's writes with it.

**Results.** `content` blocks of type `text` are the text; any other type is said by name (`[image block:
image/png, 1204 bytes of base64 not shown]`, `[resource file:///a: text/plain]` followed by its text when it has
one, `[content block of type X not shown]`); `structuredContent` with no content is shown as JSON; `isError` makes an
error result. A JSON-RPC error is an error result with its code and message. A result longer than 30 000 bytes is
cut and the cut said (as the tools brick does).

**Permissions.** An MCP tool's `Effect` is `RunsProcess`, always: the server's annotations (`readOnlyHint`, ...) are
the server's word, untrusted, and never widen what a call may do. Its subject is none, so a rule names it by its full
name with the pattern `*`: `{"tool": "mcp__git__status", "pattern": "*", "verdict": "allow"}`. The default mode asks,
`free` allows, `all` asks, deny wins as for any tool. The loop and the context bricks change in nothing: MCP tools
reach the loop through the `ToolRunner` seam (`ToolSpecView` already holds owned names).

**Journal.** The header records `"mcp"`: each server started (name, transport, the file it came from, its protocol
version, its tools' full names, the variables stripped from it), the overrides, and the refusals (name and why).
Each call is the loop's: a permission event, then the tool result. `verify` takes the MCP tools from the header
(names, the effect `RunsProcess`) and starts no server: it runs nothing.

**Failures.** A server that fails at start (refused, cannot be confined, does not answer, answers wrongly): the
session goes on without it, the refusal in the header and one line (`{"event": "mcp", "refused": ...}` in JSON
lines, a sentence in the text view). A server that dies mid-session: the call's result says so (its exit status and
the last of its stderr); the next calls say it again; it is not restarted.

**Refused by name:** a malformed config (the session stops); `https://` (until TLS, §34: now a refused
certificate); a stdio server on a system with no driver;
a tool name a function name cannot hold; a duplicate full name; a tool whose input schema is over 16 KiB; more than
100 pages of tools; a message over 4 MiB.

**Tests** (each seen red first): against a fake stdio server (`examples/fake_mcp_server.rs`) and a
local `TcpListener`: initialize/list/call, pagination, an error result, a non-text block, a timeout, a dead server,
a malformed config, the project overriding the user, https refused, the annotation not widening the effect; the
stdio server confined (a write outside the project done by the plain process - the control - and refused under the
sandbox); in the binary: a call asked (default mode, no human: refused), denied and allowed by a rule on the tool's
full name, a server failing at start said in the header and a line, and `verify` replaying a session with MCP calls.

**Limits of this step, said:** no TLS (`https://`: lifted by §34); no OAuth; secrets in a server's `env` are
stripped like any other (a server that needs a token cannot have it yet); a project's `mcp.json` starts its servers
without asking (they are confined like any command; asking the person before a project server first starts is the next
step); a dead server is not restarted; resources, prompts, sampling and `tools/list_changed` are not followed; an HTTP
server is not behind the proxy; non-JSON lines on a server's stdout are skipped. On Linux (bubblewrap), a secret file
made after a server started is readable by that server: its view was mounted at the start, and a file cannot be hidden
from a mounted view afterwards (a one-shot command does not see it: it is gathered again at each run). An empty `.git`
made for a server stays in the project if nibux is killed without stopping its servers (a second Ctrl-C in chat stops
them first, `exec` keeps the system's Ctrl-C): git ignores it; the next session sees it as existing and never
removes it.

## 27. Skills and commands, invoked (2026-11-30)

L1 (§25) reads the files; L3 makes them act.

**A command is the person's.** A task that starts with `/<name>` (in `nibux chat` and in `nibux exec "/<name> …"`)
is resolved by brick 16 (`Catalogue::invoke`, pure data) before the loop sees it:
- a command of that name: its body, its arguments filled (`$ARGUMENTS`, `$1`..`$9`, §25), IS the task the journal
  records and the model reads;
- otherwise a skill of that name: the task is "Use the skill <name>", its body, then the arguments;
- otherwise a refusal by name, listing the commands and skills there are; nothing runs (exit 4, as a failed task);
- a first word with a `/` inside (`/usr/bin/x is slow`) is a path, not a command: the line is an ordinary task.
`/quit` stays the chat's own word.
- `allowed-tools: shell, read` (or `tool(pattern)`) becomes allow RULES for that task only, written after the
  files' rules, named `command /<name> allowed-tools`. They are rules like any other (§15): the most restrictive
  matching rule still wins (a deny of the files stands), they do nothing in mode `all`, an allow never matches a
  chained shell command, no rule widens the sandbox level.
- `model:` asks that model for that task only.
- Not done, said: the `!command` and `@file` expansions some agents do inside a command's body (a command would then
  run something before the person sees what) - the body is text.

**A skill is the model's.** When the session has skills, the model gets one more tool, `skill` (`{"name": …}`,
effect: reads only, so it passes the default mode without a question, and a rule can deny it): its result is the
skill's body read NOW from its `SKILL.md` (frontmatter removed), with the skill's folder named so the model can read
its other files with the file tools. An unknown name is an error result naming the skills there are. The skill
tool's spec is in the session's tool list on `verify` too, so a recorded session replays.

**Replayed.** What an invocation adds (its name, its allow rules, its model) is written in that task's `user` event
(`invoked`); the loop has a second entry, `run_invoked`, for it (brick 7), and `verify` runs each recorded task with
the session's rules plus its own. Seen red: a replay that ignores `invoked` gives a different permission decision.

**Tests (red first):** invoke - a command filled, a skill by its name, a path line left as a task, an unknown name
refused with the list, a command shadowing a skill of the same name; `skill_text` - the body without frontmatter, an
unknown name; end to end - `exec "/name args"` records the filled task, a command's `allowed-tools` lets `shell` run
in the default mode without a human (and only for that task), the `skill` tool's result carries the body.

## 28. Plugins: a manifest bundling commands, subagents, skills, hooks and MCP servers (2026-11-30)

**What a plugin is.** A folder `<root>/plugins/<folder>/` (both roots, §25) holding a manifest
`.nibux-plugin/plugin.json` - `{"name": "…", "version": "…", "description": "…"}`, `name` required (lower case
letters, digits, `-`) - and any of: `commands/`, `agents/`, `skills/`, `rules/` (read exactly as §25 reads them),
`hooks/hooks.json` (below), `mcp.json` (the shape of §26's `mcp.json`). Every plugin found is active, unless
`<root>/plugins.json` lists it: `{"disabled": ["name"]}`. A folder without a readable manifest, a bad name, two plugins
of one name: refused by name, the plugin not used. The header records each plugin (name, version, root, what it
brought) and each refusal.

**Its parts are namespaced.** A plugin's command, skill and subagent are named `<plugin>:<name>` (`/review:check`), so
they never shadow the person's or the project's; its rules and its memory-like files are read as the project's
are. The namespace alone does not hold it: the person's `~/.nibux/commands/deploy/release.md` is `deploy:release`
too. So an entry a plugin brings never replaces one of the same name (the person's, the project's, another
plugin's): it is refused by name in the header's refusals (its name, its file, the file whose entry it would have
replaced), the earlier kept. Only commands can meet this way (their names come from folders); a skill's or
a subagent's name holds no `:`, but the same rule reads them. A plugin is under `.nibux/`, so the agent cannot write one (§25).

**Hooks - brick 17, `nibux-hooks`** (it EXECUTES hook commands through the sandbox and reports; the decision a hook
makes is its own exit code, read here as data). Files: `~/.nibux/hooks.json`, `<project>/.nibux/hooks.json`, and each
plugin's `hooks/hooks.json`, all of the shape
`{"hooks": {"PreToolUse": [{"matcher": "shell", "command": "…", "timeout": 30}], "PostToolUse": […], "UserPromptSubmit": […]}}`.
- A hook is a shell command run by brick 3 under the SESSION's policy (its level, its network, its secrets stripped):
  a plugin can do nothing the agent could not. It reads one JSON object on its standard input
  (`{"event", "tool", "arguments"}`, or `{"event", "prompt"}`, plus `"output"` after a call) and has
  `NIBUX_PROJECT_DIR` and, for a plugin's hook, `NIBUX_PLUGIN_ROOT` in its environment (`${NIBUX_PLUGIN_ROOT}` in the
  command line is replaced by it).
- `matcher`: a glob over the tool's name (`*`, `mcp__*`); absent or `*` matches every tool.
- Exit 0: `PostToolUse`'s output is appended to the call's result, `UserPromptSubmit`'s to the task; `PreToolUse`'s is
  not used. Exit 2: BLOCK - `PreToolUse` turns the call into an error result whose text is the hook's output (the model
  reads why); `UserPromptSubmit` refuses the task by name (nothing is asked of the model). Any other exit, or the time
  limit (default 60 s): the hook FAILED, said in the result or the task, never in silence, and nothing is blocked.
- A hook that CANNOT START (no driver for the level, bubblewrap needed, the spawn refused) FAILS CLOSED where it
  stands as a guard: at `PreToolUse`, `UserPromptSubmit` and `Stop` it blocks, the reason saying "could not start";
  at `PostToolUse` and `SessionStart` it is said as failed, nothing else. Why: an HTTP MCP tool is nibux's own
  connection (§26), not confined, so a guard that could not run must not let it pass (decided 2026-11-30, after
  the Linux proof: under Landlock alone every project-level hook cannot start).
- Said to hook authors: a hook that STARTS and then fails (exit other than 0 and 2, or the time limit) lets
  the call through, at `PreToolUse` too (also in front of an HTTP MCP tool): a hook used as a guard exits 2 on its own
  errors. And `/bin/sh` is often `dash`, which exits 2 when a redirection fails: end a hook with an explicit exit.
- Limit, said: the sandbox gives the hook's two outputs as one stream; both are what the hook "says".
- Not built in this step (built in §31, recorded): `SessionStart` and `Stop`. What they produce would enter the system message or follow the task's
  end; `verify` would have to run them again to replay, and `verify` runs nothing. Every hook built here leaves its
  output in a tool result or a task's text: the journal holds it, `verify` replays it.

**MCP servers of a plugin** join §26's configuration (after the user's and the project's servers), the plugin's name
prefixed to the server's (`<plugin>-<server>`), so its tools are `mcp__<plugin>-<server>__<tool>`; its stdio server
runs confined like any other. Two pairs can compose one name (project plugin `a` + server `b-c`, user plugin `a-b` +
server `c`: both `a-b-c`), and a plugin's server could take the name of an `mcp.json` server: a composed name already
taken is refused by name (in the header's MCP refusals: the server, its file, the file of the one kept), never an
override, or the person's allow rules and hook matchers on `mcp__a-b-c__*` would apply to another server.
The override of §26 (the project's `mcp.json` replacing the person's entry of the same name, once the project is
trusted, said at start) is unchanged.

**Tests (red first):** the manifest (read, a bad name, a missing manifest, disabled, a duplicate); namespaced commands,
skills, subagents; a plugin's rule; hooks - the matcher, exit 0 appended (post, prompt), exit 2 blocks (pre, prompt),
another exit said, the time limit, `${NIBUX_PLUGIN_ROOT}`, a hook confined (it cannot write outside the project, seen
red unconfined), its environment scrubbed like a command's (teeth shown by a mutation), a project's
`plugins.json` not disabling a user plugin (the same); end to end - a plugin's command run, a pre hook blocking a call, a post hook's line in a result, the
session verifying; a plugin's MCP server's tools (with L2).

## 29. Trusting a project on first use (2026-11-30)

A cloned repository brings its `.nibux/`: plugins, hooks, MCP servers, skills, commands, subagents, rules, and the
permission and network files that WIDEN what a call may do (`rules.json`, `network.json`). Everything there runs
confined (§20, §26, §28), but confined is not consented: none of it is used until the person has accepted it.

**Brick 18, `nibux-trust`** (it READS the project's `.nibux/` and the person's decisions, and writes a decision the
person took; it decides nothing else; std, serde_json).
- `Inventory::of(project)`: every file under `<project>/.nibux/` except nibux's own and the person's own - exactly
  `sessions/`, `.gitignore` and `nibux.local.md` at its top (and since §36 the chat's `history`) (`PERSONS_OWN`,
  the one definition), nothing else: a loader
  takes any other name, so `plugins/kit.local.x/` or `commands/x.local.md` counts - as (kind, path),
  the kind being its first part (`plugins`, `hooks.json`, `skills`, …). A new or unknown file counts as well: the
  inventory is not a list of kinds we thought of.
- Links are followed as the loaders follow them: a link's entry holds the path it resolves to
  (relative to the canonical project) and what it reaches - a file's bytes, or a folder walked like any (each folder
  once, so a loop ends); a link to nothing counts by its text and changes when its target appears. A link that leaves
  the project (`.nibux` itself included) is refused by name: the session does not start, even with `--trust-project`.
  The loaders of the project's `rules.json`, `network.json`, `hooks.json`, `mcp.json` and a plugin's hooks and servers
  read through the same rule (`nibux_trust::read_inside`), so what is used is what was trusted. This changed every
  fingerprint once (2026-12-01): a project trusted before is asked again one time.
- Its fingerprint: SHA-256 over each file's relative path and content, in sorted order, written `sha256:<hex>`. Our own
  SHA-256 (rule 4: no crate), checked against the standard's test vectors. A weaker sum (FNV) would let a repository
  be changed AFTER it was trusted into content with the same sum.
- `Store::load(home)` reads `~/.nibux/trusted.json` - `{"projects": {"<project path>": {"fingerprint", "trusted_at",
  "files"}}}`; a file of another shape is refused by name (nothing is trusted from it). The store lives under the
  person's home: a project cannot trust itself.
- `status(project, inventory)`: `Nothing` (no `.nibux/` content to trust), `Trusted`, `Unknown` (never accepted),
  `Changed` (accepted with another fingerprint). `trust(project, inventory)` records the decision (written to a
  temporary file, then renamed: never half-written).

**The front door.** Before anything of the project's `.nibux/` is read for use:
- `Nothing` or `Trusted`: the session opens as before.
- `Unknown` or `Changed`: `nibux chat` shows the list of what would be used (each file under its kind, and for a change
  that it changed). Each kind present says in one plain line what it can do (commands may pre-approve tools for
  their task with `allowed-tools`; hooks and MCP servers run programs, in the sandbox; `rules.json` and
  `network.json` widen what is allowed; plugins may bring all three), and every name a repository chose (paths,
  link targets, a link refused) is printed through `nibux_trust::safe`: each control character (C0, DEL, C1: ESC,
  a newline) escaped as `\x1b`, `\n`, the backslash doubled, so a name cannot repaint the terminal and one file is
  one line. Then it asks `Trust this project's .nibux/? [y/N]`; yes records it and the
  session opens; anything else refuses the session by name. `nibux exec` asks nobody: it refuses by name, saying the
  list and the option. `--trust-project`, given to `nibux exec` or `nibux chat` (nothing asked), trusts it for that
  run only, never kept (a script's flag never trusts a project for good, decided 2026-11-30; `chat` takes it too). Exit 64, nothing started.
- `nibux.md` and `nibux.local.md` are text the person can read in the repository: they are read without asking.
  The person's own `~/.nibux/` is never asked about.
- `verify` runs nothing and asks nothing.
- The header records the trust: the status found, the fingerprint, and whether it was accepted now (and how).

**Tests (red first):** SHA-256 vectors; the inventory (what counts, what does not, a new unknown file counts); the
fingerprint changes with a byte or a renamed file; the store (unknown, trusted, changed, a malformed file refused, the
write); end to end - exec refused by name with the list and nothing run (a hook that would write a marker does not),
`--trust-project` runs it for that run only (a second run without it is refused again: nothing recorded), a yes in
chat is kept and a second run needs no flag, a changed hook is refused again, a project with only `nibux.md` needs
nothing, chat asked and answered yes / no; links (a file or a folder link whose target changes is changed, a link
leaving the project refused by name even with the flag, a loop ends). The end-to-end tests run with a test folder bound over
`~/.nibux` by bubblewrap (skipped by name without it): the person's real `trusted.json` is never read or written by
the test suite.

## 30. Subagents, started (2026-11-30)

The plan: launch the subagents read in L1 (§25, brick 12 of §1): each has its own context, its own journal and
the sandbox root of its ticket; a git worktree per parallel task; tools and model limited by the definition; the
result comes back to the parent as one single message; `verify` replays.

**Brick 12, `nibux-agents`** (it ORDERS a child run; it decides nothing the other bricks decide: the permissions brick
decides each call of the child, the sandbox confines it, the loop runs it; std, serde_json). Row 12 of §1 is taken
without the router and its mandates: a ticket is the model's call, its mandate the definition.
- `spec(agents)`: the model gets one more tool, `agent`, `{"name": <subagent>, "task": <text>}` - declared only when
  the session has subagents (the catalogue's `agents`), its description listing each one's name and description (the
  list now misleads nobody: a tool can start one, §25's table is updated by this). Its effect is `RunsProcess` (a
  subagent may do what its tools do), so the default mode asks and `free` allows. Its subject is the subagent's NAME,
  a third subject kind of brick 4 (`SubjectKind::Name`: matched whole by the pattern, no chain rule - it is not a
  command line, nor a path the instruction files would follow): `{"tool": "agent", "pattern": "reviewer", "verdict":
  "allow"}`, or `*` for every one.
- `order(arguments, agents, parent tools, parent model)` -> the order, or an error result naming what is wrong: no
  such subagent (the list of those there are); a tool of its definition that the session does not have (each named);
  the tool `agent` in its definition (refused by name: a subagent never starts another - no nesting). The child's
  tools are the parent's FILTERED to the definition's `tools` (an empty list: all of the parent's) and never `agent`;
  `plan` is the loop's own and follows the session (`keeps_plan`); its model is the definition's `model` (`inherit`
  or none: the parent's task model).
- `Filtered`: the parent's runner seen through the list - the specs are the list's; a call to any other name is an
  error result ("not one of this subagent's tools") and nothing runs.
- `dispatch(order, place, child, tools)`: one `nibux_loop::run` on a NEW journal in the same
  `<project>/.nibux/sessions/`, named `<parent>-a<N>-<agent>` (N counts the session's children from 1; a `:` of a
  plugin's subagent becomes `-`). Its setup: the instructions are the definition's body, the memory the parent's
  instruction-files text, the budget and the plan the parent's. It runs with the parent's mode, rules (the task's,
  a command's added rules included), limits, calls, transport and cancel, and the parent's ASKER: a question of the
  child still goes to the person (and without one is refused, said like any other).
- The result back to the parent is ONE tool result. `Done(answer)` -> the answer, then `[subagent <name>: done,
  journal .nibux/sessions/<child>.jsonl]`; any other outcome -> an error result with the outcome by name and its
  words (`cut`, `turn_limit`, `stuck`, `failed`, `cancelled`) and the journal path. The child's own steps are in its
  journal, not shown live by the front door (a limit, said).

**The child's header** is the parent's header with: `model` = the child's model; `rules` = the rules it ran under; and
`subagent` = {name, file, prompt, tools (the resolved list), model, parent (the parent session), call (the id of the
`agent` call: the parent journal's permission event just written for it), isolation, worktree}. So `nibux verify
<child journal>` replays it alone: instructions = the recorded prompt, specs = the session's filtered to the recorded
list. The parent's `verify` reads the `agent` call's result from the parent journal (tool results are recorded) and
runs no child. The parent's header already records the subagents found (§25's `instructions.agents`): nothing new.

**The child's tools.** A fresh tool set of the session's kind (minimal or full) whose sandbox project root is the
ticket's (below): its own shell, with its own working directory, so a `cd` of the child never moves the parent's
shell; its own copy of the instruction files (a nested `nibux.md` is given to the child again: it has its own
context). It shares with the parent what is the session's and runs once: the MCP servers (confined by the parent's
policy), the hooks (a person's `PreToolUse` that blocks a call blocks it in a child too; they run with the parent's
project as `NIBUX_PROJECT_DIR`), the proxy and its allow-list.

**A worktree per parallel task.** A definition with `isolation: worktree` in its frontmatter (brick 16 reads it; any
other value is refused by name in `refusals` and the subagent is not used) runs its child with the sandbox project
root = a fresh `git worktree add --detach` of the project's `HEAD`, made BY NIBUX - not by a sandboxed command:
`.git` is read-only to every command - in a folder of its own in the system's temporary directory
(`nibux-worktree-<session>-a<N>-<16 hex>`). Since (a shared, predictable `nibux-worktrees/` base that
`create_dir_all` accepted even when another user had made it) nibux makes that folder itself, mode 0700, under a name
no one can guess (std's `RandomState`, seeded from the system's random source), and only if nothing is there: no
other user can have made it or linked it elsewhere. One folder per worktree, removed with it; its path is recorded
in the child's header and named in the result as before.
git is run by nibux with `-c core.hooksPath=/dev/null -c core.fsmonitor=false`: making the worktree runs no program
the repository's configuration names (a `post-checkout` hook would otherwise run unconfined). Since (a child
that writes `sub/.git` into an empty submodule folder, naming a git dir whose config defines a clean filter, had it run
unconfined by the close's `git status`), every git nibux runs is built in ONE place (`worktree.rs` `command`): a
rebuilt environment (PATH, HOME, XDG_CONFIG_HOME, `LANG=LC_ALL=C`, `GIT_CONFIG_NOSYSTEM`, `GIT_ATTR_NOSYSTEM`,
`GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`; no inherited `GIT_*`), no hook, no fsmonitor, `protocol.allow=never`,
no external diff; status and diff never enter a submodule (`--ignore-submodules=all`, also in config) and diff runs no
textconv. The config git reads is the main repository's and the person's, which the child cannot write; what it can
write in the tree (`.gitattributes`) only points at drivers that config defines. A submodule folder the child wrote in
counts as a change (the worktree is kept, the folder named), and an unchanged worktree is removed with `--force`
(otherwise git runs its own unhardened `status --ignore-submodules=none`). The child's answer and the kept worktree's
listing are cut at the tools' 30 000-byte bound. After the child:
- no change in the worktree (`git status --porcelain` empty): it is removed (`git worktree remove`), said in the result;
- otherwise it is KEPT, and the result names its path with `git status --short` and `git diff --stat`, so the person
  reviews and merges it. (`diff --stat` alone would hide a new file, which is untracked: the status line names it.)
- a project that is not a git repository: `isolation: worktree` is refused by name in the result, nothing runs; a
  repository without a commit has no `HEAD` to check out: git's own words are the result.
- What the worktree holds is the project's last commit: uncommitted changes of the parent are not in it (said in the
  tool's description).
Without isolation the child shares the parent's project root. The loop runs the calls of one turn in order, so two
children never run at the same time yet: the worktree is the isolation, ready for when calls run together.

**The memory brick** (16): `Subagent` gains `isolation` (`Shared` or `Worktree`); the record of the header is
unchanged.

**A defect found on the way, fixed in brick 7's `verify`.** A call to a tool the runner does not declare (the model
named a tool that is not there, or one outside a subagent's list) gets no permission event: the loop hands it to the
runner, which answers "no tool named …". `verify` fed back only the results of ALLOWED calls, so such a result was
never fed and every later result came one call early. It now feeds back, in order, the result of every call the
runner answered: allowed by a permission event, or answered without one because no spec declares its name (and the
loop did not answer it itself: arguments that are not JSON, `plan`, `answer`). Seen red first.

**Refused by name:** an unknown subagent; a tool of a definition the session does not have; `agent` in a definition
(nesting); a call of the child to a tool outside its list; `isolation` other than `worktree`; `isolation: worktree`
outside a git repository.

**Tests (red first):** the brick - the spec lists the subagents, filtering (a list, an empty list = all
but `agent`), no nesting, an unknown name and an unknown tool refused, a call outside the list refused, each outcome
to one result; the subject kind `Name`; memory - `isolation: worktree` read, another value refused; `verify` with a
call to an undeclared tool; end to end against the scripted model (one server serves the parent's and the child's
turns in order) - the parent calls `agent`, the child runs its own turns with only its tools (a tool outside its list
refused to it), the parent gets one result with the answer and the journal's path, the child's journal has its
header, both journals verify; `isolation: worktree` in a temporary git repository - the child writes a file, the file
is in the kept worktree and NOT in the project, the result names the worktree; an unchanged worktree is removed;
a worktree in a project that is not a repository refused by name; the default mode without a human: the `agent` call
asks, is refused, and the line says how to allow it.

**Limits of this step, said:** no subagent inside a subagent; children never run at the same time (the loop's order);
the child's steps are not shown live (its journal holds them); a kept worktree is the person's to merge or remove
(`git -C <repo> worktree remove --force <path>`, reviewed with `git -C <path> diff --ignore-submodules=all`: the message advises only commands that never go into a submodule folder, where the child may have
written a `.git` naming a program, and warns loudly when it wrote in one); MCP servers and hooks stay the parent's (confined by the parent project's policy,
not the worktree's).

## 31. SessionStart and Stop hooks, recorded and replayed (2026-11-30)

§28 left two moments out because `verify` would have had to run them again. They are built here with one rule:
what a session-level hook said is RECORDED, and `verify` reads the record, it never runs a hook.

- **SessionStart** runs once, when a session opens, after the trust of §29 (a hook of an untrusted `.nibux/` never runs),
  confined like every hook (§28). Exit 0: its output joins the system message, after the instruction files, under
  `SessionStart hooks said:`, and the header records the lines (`session_start`); `verify` rebuilds the system message
  from that record. Exit 2: the session is refused by name with what the hook said, nothing started. A failure or the
  time limit: said in the recorded lines, never blocking.
- **Stop** runs when a task ends `done`, with `{"event": "Stop", "outcome", "answer"}` on its input. Exit 2 means
  "not finished": what the hook said goes back to the model as a new message of the person - `A Stop hook says the
  task is not finished:` and the hook's words - and the task goes on. That message is a task in the journal like any
  other; its `invoked` (§27) carries `stop_round` and the rules and model of the task it continues, so `verify` replays
  it as recorded. At most 3 rounds for one task: the fourth "not finished" ends the task by name as failed. Exit 0:
  the output is not used; a failure is said to the person on standard error.
- A subagent's child (§30) runs neither: they are the person's session's moments.

**Tests (red first):** the hooks brick reads and runs the two moments; end to end - a SessionStart line in the
system message and the header, the session verifying; a SessionStart exit 2 refusing the session; a Stop hook sending
the model back once, then letting it end, the session verifying; a Stop hook that never lets go ending the task by
name after 3 rounds.

## 32. Other OpenAI-compatible servers (2026-11-30)

nibux speaks to any OpenAI-compatible server (§1). One small task, the same on every server: the raw API (usage in the
stream, tool calls as deltas, `tool_choice` "required", `response_format` json_schema plain and streamed), then
"Read notes.txt, then create summary.txt holding only its first line in upper case." through `nibux exec`, with
`--calls auto` and `--calls required`, each session verified.

| server | model | raw protocol | exec auto | exec required |
|---|---|---|---|---|
| llama.cpp b12774 (macOS) | Qwen2.5-7B-Instruct Q4_K_M | all yes | done, right, verified | forced 3 turns, text on the 4th: cut by name |
| llama.cpp b12774 (macOS) | Qwen2.5-Coder-7B GGUF | usage yes; calls NO | no call (text in a `<tools>` wrapper the server does not parse: the model's template) | cut by name |
| Ollama 0.40.19 (macOS) | qwen2.5:7b | all yes | done, right, verified | text on the last turn: failed by name |
| vLLM 0.28.0 **on CPU** (Linux) | granite-3.1-1b-a400m-instruct | all yes, json_schema valid, streamed = plain | the server's `granite` parser, streaming, leaked `<tool_call>` as text and sent a call WITHOUT arguments: refused by name, nothing run; then the 1B model's own wrong summary | the same read spelled 3 ways: stuck by name at the 3rd |

- **vLLM on CPU:** what nibux talks to is vLLM's OpenAI server, the same code on any device (current vLLM has no
  kernels for older Volta cards); speed is not measured here.
- **What nibux changed for these servers:** (1) a required call that did not come names the server and the way
  (`--calls auto`); (2) the repeat rule compares arguments by their JSON value (§13), recorded in the header; (3) a
  call whose arguments are not JSON is refused by name and nothing runs (already so; seen with vLLM's parser).

## 33. Local packages: the binary, its checksums, a pip wheel (2026-11-30)

The local build uploads nothing. What a machine builds for itself:
- `packaging/build_local.sh [maturin]` → `dist/`: `nibux-<version>-<target>.tar.gz` (the release binary, `cargo build
  --release --locked`, with `LICENSE`, `NOTICE` and `THIRD_PARTY_NOTICES.md` since §34),
  `nbx_code-<version>-py3-none-<tag>.whl`, and `SHA256SUMS` over both.
- **The wheel is built by maturin** (`pyproject.toml`, `bindings = "bin"`): it carries the binary alone (no Python
  code), so `pip install` puts `nibux` on the PATH. Chosen over the earlier hand-made wheel (`packaging/wheel.py`,
  removed): maturin AUDITS the binary's glibc symbols against the manylinux tag. Built on a glibc 2.35 system, the
  binary needs `GLIBC_2.34`, and maturin tags it `manylinux_2_34`; the old script stamped whatever tag it was given
  (`manylinux_2_28` in the release workflow), which pip would have installed on systems where it cannot run. The CI
  release builds in a manylinux_2_28 container and asks for that tag; maturin refuses it if the binary needs more.
  maturin is a BUILD tool in a build venv (pinned 1.16.0); nibux's runtime dependencies are unchanged.
- **One version:** Cargo's `workspace.package.version`; the wheel's is dynamic from it; `nibux --version` says it.
- **One binary:** `[profile.release] strip = true` in the workspace; the tarball and the wheel carry the same bytes.
- **`packaging/install_test.sh`**: in a clean venv, offline: SHA256SUMS matches; `pip install --no-index` the wheel;
  `nibux --version` = Cargo's; the installed binary = the tarball's, byte for byte; it runs (exec without a task:
  usage, exit 64); `pip uninstall` removes it.
- **macOS arm64:** the same two scripts on macOS (the wheel's tag is then maturin's macOS one).
- **Nothing of the building machine ships**: `build_local.sh` builds the LAST COMMIT (`git archive HEAD`)
  in a neutral folder (`/tmp/nibux-build/nibux-<version>`, the wheel's SBOM records the crates' source paths) with
  `--remap-path-prefix` for that folder, `$CARGO_HOME` and `$RUSTUP_HOME` (`/nibux`, `/cargo`, `/rustup`); install
  check 7 greps the binary and every file of the wheel for the home, the toolchain and the repository's path. The
  release workflow remaps the same way, pins every action by its commit and installs maturin by hash
  (`packaging/build-requirements.txt`).

## 34. https: the model's API and the MCP servers over TLS (2026-12-01)

The model's API and the MCP servers over https, in ONE new brick, with rustls. Before it an `https://` address was
refused by name by both clients (§11, §26).

**Brick 16, `nibux-tls` (EXECUTES one connection; what is said over it is the caller's).** `Address::parse(url)`
(`http://` or `https://`, the host, the port or the scheme's, the path) and `connect(address, wait, tls) ->
Connection`: a `Read + Write` that keeps a second handle on its socket (`socket()`), so the caller's read and write
timeouts and the API's cancel (a shutdown from another thread, §21) act on the socket under the TLS stream. For
`https://` the handshake is FINISHED before the connection is given: a refused certificate is a connection failure
said by name, never a later read error, and nothing (no request, no key, no MCP message) is sent to that server.
nibux-api and nibux-mcp both open every connection through it; neither names a TLS crate.

**The crates, and why (§3's one exception):**
- `rustls` 0.23.46, `ring` provider, features `ring`, `std`, `tls12` only (no `aws-lc-rs`, no logging): TLS in
  Rust, no OpenSSL to link or find at run time; `ring` builds with a C compiler alone.
- `rustls-platform-verifier` 0.7.1: the SYSTEM's store, what the person's machine already trusts (macOS and Windows:
  the OS verifier; Linux: the distribution's bundle through `rustls-native-certs`, which reads `SSL_CERT_FILE` /
  `SSL_CERT_DIR` as OpenSSL does).
- `webpki-roots` 1.0.12: the Mozilla set compiled into the binary, used ONLY when the person passes
  `--tls-roots bundled` (default `system`): for a container or a system with no usable store.
- `rcgen` 0.13.2 (tests only): makes the tests' CA and certificates at test time (below).

**What is checked, always.** TLS 1.3 or 1.2 (rustls has nothing older); the certificate's chain to an anchor, its
dates, its purpose, and the HOST's name against the certificate. There is NO way to turn verification off: no option,
no variable, no setting, no test switch (the tests trust their CA the way a person would, with `--ca-file`).

**Added anchors, never fewer.** `--ca-file F` (repeatable) and `SSL_CERT_FILE` ADD the PEM
certificates of their files to the anchors (`Verifier::new_with_extra_roots`, or the bundled set plus them): for a
corporate CA, a local server's own CA, the tests. A file that cannot be read or holds no certificate is refused by
name at the first `https://` connection. Neither removes a check. One thing said: on Linux, `SSL_CERT_FILE` is ALSO
where the system's store is read from (rustls-native-certs, as OpenSSL), so there it stands in for the distribution's
bundle - the convention of every OpenSSL program; on macOS and Windows it only adds. The header records `"tls":
{"roots", "ca_files"}`.

**Refused by name, with the server's host** (`the certificate of localhost:8443 is refused: …`): `it has expired
(valid until 2021-01-01, it is now …)`, `it is not valid yet`, `it is not for this host (the wrong host: it names
other.example)`, `its issuer is unknown (not an anchor of the system's store, the bundled set or a --ca-file)`,
`it has been revoked`, `its signature is bad`, `it is not for a server (its purpose)`; another handshake failure as
rustls says it; a handshake that does not finish within the connection's wait. For the model it ends the task
(`failed`, the reason in the end line); for an MCP server it refuses that server at start (header and one line),
the session going on.

**Tests** (each seen red first). Certificates are MADE AT TEST TIME with rcgen (MIT OR
Apache-2.0, a dev-dependency only): no private key committed, no fixture that expires and turns a test red one day;
the expired certificate's validity is 2020-01-01..2021-01-01, really expired. The test server is rustls's server
side in the test (`crates/nibux-tls/tests/support/mod.rs`, shared by `#[path]`). Brick 16: a valid `localhost`
certificate through the CA file (system and bundled roots), a TLS 1.2-only server, expired, wrong host, unknown
issuer, the test CA not added, a handshake that never comes. nibux-api and nibux-mcp: a completion, an MCP
start/list/call over https; the bad certificates refused and nothing sent. The binary: `nibux exec --base-url
https://localhost:<port>/v1 --ca-file ca.pem` done; without the CA or expired, `failed` with the host; an MCP tool
over https called; an expired MCP server refused in the header; `--tls-roots bundled`; `SSL_CERT_FILE` adding.

**Licences** (every crate new to `Cargo.lock`, transitive included; `THIRD_PARTY_NOTICES.md` carries the notices the
licences ask for, and ships in the wheel and the tarball). All are permissive and fit an Apache-2.0 project: MIT,
Apache-2.0, ISC, BSD-3-Clause (`subtle`), Unlicense-or-MIT (taken as MIT), CDLA-Permissive-2.0 (the root certificates
of `webpki-roots`: data, its text carried in the notices). `ring` 0.17.14 declares `Apache-2.0 AND ISC`; its `LICENSE`
read: new code ISC (Brian Smith), code taken from BoringSSL and OpenSSL Apache-2.0 (`LICENSE-BoringSSL`; OpenSSL's
files relicensed by it), the fiat-crypto files Apache-2.0, a once_cell polyfill MIT/Apache-2.0; no OpenSSL or SSLeay
licence remains in 0.17. Crates published in the two weeks before the step were held back to an older version (`cc`,
`find-msvc-tools`, `walkdir`, `zeroize`, `bytes`). The table: `docs/third-party.md`.

**Size.** The stripped release binary (Linux x86_64, `packaging/build_local.sh`) grows from 2 309 480 bytes without
TLS to 4 011 928 bytes with it (+1.70 MB: rustls, ring's code and assembly, the bundled roots, the platform
verifier); the tarball from 1 016 928 to 1 841 147 bytes, the wheel from 1 053 339 to 1 899 721 bytes.
`build_local.sh` and `install_test.sh` pass (7 of 7: no build-host path in the binary or the wheel, ring included).

**Limits, said:** no client certificate; revocation is not checked on Linux (no CRL or OCSP: what the system verifier
does on macOS and Windows it does); the model's and the MCP servers' connections are nibux's own and do not go
through the proxy of §22 (since §36 they go through the person's own proxy when one is named: §36); a server that closes without TLS's `close_notify` ends a body read to the end of the
connection as an error (a cut stream is never taken for a whole one); HTTP/2 is not spoken.

## 35. nibux's own MCP connections obey the session's network

An HTTP MCP server was reached at any host and port, LAN and `169.254.169.254` included, even
under `--network none`, and nothing said it on screen. The rule: nibux's OWN HTTP MCP connections obey the network level
a command obeys. In `nibux-mcp`, `gate.rs`, data given by the session (`Reach { tls, gate }`):
- **This machine, always.** A server whose host resolves to a loopback address (`127.0.0.0/8`, `::1`; `localhost`)
  is reached at every level and not recorded: a local MCP server is the common case, as the model's server is.
- **`--network none` (the default):** any other host is refused BY NAME before anything is sent - the server, the
  host and its address, and the way: `--network proxy` with the host in `~/.nibux/network.json` or the project's
  `.nibux/network.json`. (This build has no level that opens the network to every host; the `Gate` has an `Open`
  arm for the sandbox's `Network::Open`, unused by the command line.)
- **`--network proxy`:** another host is reached only when it is on the SAME allow-list as the commands' proxy,
  matched by the proxy's own `AllowList::allows` (exact host or `*.domain`, any case; a lookalike refused), never a
  copy. The connection is direct (nibux's own, as §22 says of the model's), not through the proxy.
- **The name before the lookup:** `Gate::may_look_up` judges the host as written first: an
  address written as one is judged as it is; `localhost` is this machine; any other name is looked up only where the
  network could open it (open: always; proxy: only a name on the allow-list; none: never). A name refused here is
  refused by name with no DNS query (a query is itself a message out); the address a name resolves to is judged again.
- **The address judged is the address reached:** brick 16 gives `resolve(address)` then `connect_at(address, at,
  …)`, so a name resolved twice cannot be judged at one address and reached at another. The host is judged at each
  POST.
- **Said and recorded.** Every remote host a server's start reached is one line on screen (JSON lines: `{"event":
  "mcp", "server", "remote": "host:port", "allowed": true}`; text and chat: `mcp server X: reached host:port, a host
  not on this machine (allowed by the network's allow-list)`) and in the header (`mcp.remote`: server, host, port,
  allowed - a refused one too, with `false`, its refusal in `mcp.refused` and on screen). Each call to a remote server
  appends `[network] host:port allowed (nibux's own connection to mcp server X)` to its result, as a proxied
  connection is appended to a command's.
- A project's remote server stays behind the trust of §29 (its `mcp.json` is asked about first).

**Tests** (seen red first: the gate stubbed to reach every host and record none). A server bound on
an address of the machine that is not a loopback one stands for a remote host (skipped by name on a machine with
none): refused under `Gate::Isolated` with nothing sent; reached through the allow-list, recorded, the call's result
carrying the `[network]` line; not listed, refused; a loopback server reached under a closed network and not
recorded; the gate's own table (the levels, a lookalike, `169.254.169.254`). Through the binary: `--network none`
refused on screen and in the header; `--network proxy` with the host in the test's `network.json`: one line on
screen (JSON and text), the header's `mcp.remote`; not listed: refused.

## 36. Settings and the session's options

Every option of the command line can also be set once, in the industry's hierarchy. Lowest first, the last layer
that gives a key wins:

1. `~/.nibux/settings.json` - the person's;
2. `<project>/.nibux/settings.json` - the project's, trust-gated as all of `.nibux/` (§29);
3. `<project>/.nibux/settings.local.json` - the person's in this project (`.nibux/.gitignore` ignores `*.local.*`);
4. `NIBUX_<KEY>` variables (`NIBUX_MODEL`, `NIBUX_MAX_TOKENS`; a list's items separated as `PATH`'s are; an empty
   variable is not set; any other `NIBUX_` name is nibux's own, given to its children, and passed over);
5. the command line.

A file is one JSON object; its keys are the flags' names with `_` for `-` (`base_url`, `model`, `level`, `approve`,
`calls`, `plan`, `tools`, `view`, `theme`, `network`, `read`, `max_tokens`, `max_turns`, `context_tokens`,
`api_key_file`, `wait_first`, `wait_between`, `tls_roots`, `ca_file`, `proxy`, and the new keys below: `temperature`,
`top_p`, `effort`, `effort_param`, `compact_at`, `output_format`), each value of the flag's own vocabulary: a
string (`"approve": "free"`, `"plan": "off"`), a number (`"max_tokens": 2048`), or a list of strings for a repeatable
flag (`"read": ["~/notes"]`, `"ca_file": [...]`). A list given by a higher layer replaces the lower one's; repeated
flags add up. `--trust-project` is no setting: a file cannot trust its own project.

**One module, one path.** `crates/nibux/src/settings.rs` only READS the layers into `Given` values (key, values,
origin); `args.rs` applies every layer, the command line included, through the same `set`, so a value is checked
the same way wherever it came from. An unknown key, a value of the wrong type, a value outside the flag's
vocabulary, or a file that is not an object is refused by name with its file (or its variable), and the session does
not start (exit 64).

**Where each value came from.** `Options.origins` keeps, per key given, `user <file>`, `project <file>`, `local
<file>`, `env NIBUX_<KEY>` or `flag --<key>`; a key at its default has none. The header records it as `settings`;
`/config` shows each value with it (§14).

**Trust.** The project's `settings.json` can point the session at another server and model and widen its approval
mode, so it is in the trust list with that line (`settings.json: may change the server, the model, the proxy, and widen the
approval mode`). `settings.local.json` counts too, with the same line: `.gitignore` keeps it out of git, but a
repository can force-add it and an archive carries it, so it is not "never shared" (unlike `nibux.local.md`, plain
text the model reads). The cost: editing it asks the trust again once. The project's files are read as the
inventory follows them (`read_inside`: a link leaving the project refused by name). `verify` reads the same layers
(it runs nothing).

**Tests** (seen red first: the binary ignored every file and variable). Through the binary, with
the test's own `~/.nibux`: the five layers in order (the local file beats the project's and the person's, a variable
every file, a flag the variable) and the header's `settings`; a project `settings.json` asked about first with its
line; an unknown key, a wrong type, a value outside the vocabulary, `trust_project`, another shape - each refused by
name with the file, no session started. Unit: a file's keys and origins, the refusals, the variables (an unknown
`NIBUX_` name and an empty one passed over), the flags as keys. In `nibux-trust`: both files counted, each with its
line.

### Sampling

`--temperature T` (0 to 2) and `--top-p P` (above 0, at most 1), settings `temperature` and `top_p`. The default
stays temperature 0 and no `top_p` sent: a run is reproducible unless asked otherwise. `nibux_api::Sampling` is
data in the session's `Setup` (it reaches every request, a compaction's and a subagent's too), written by the wire
(`temperature` always, `top_p` only when set). A request's journal event gains `"sampling"` only when it is not the
reproducible one (`Sampling::recorded`), so a journal written before these settings (§36) is byte-for-byte what a replay rebuilds.
The header records `temperature` (and `top_p` when set); `verify` takes them from it (`recorded.rs`, `Fixed`: what
a header fixes for a session - plan placement, repeat rule, sampling - read in one place), an absent key meaning
temperature 0, `top_p` unset.

**Tests** (seen red first: `--temperature` was "no option", and the API had no `Sampling`). Through
the binary: 0.7 / 0.9 sent, recorded, verified; the same journal with its header stripped of them no longer
verifies (the replay takes them from the header); a default run's header stripped of them verifies (today's
behaviour); the settings keys; out-of-range values refused by name. In `nibux-api`: sent as asked, `top_p` only when
set. In `nibux-loop`: recorded in the request event only when not reproducible, a replay under another sampling
departs. A latent race found on the way: two replays of one process with as many events shared one scratch journal;
each replay now has its own.

### Reasoning effort, per server

`--effort off|low|medium|high|server` (default `server`: nothing is sent, the server decides) and the setting
`effort`; `--effort-param reasoning_effort|chat_template_kwargs|none` and the setting `effort_param`. The mapping, in
`nibux-api` (`sampling.rs`: the wire's words, data the caller fixes):

| way | what is sent |
|---|---|
| `reasoning_effort` | `"reasoning_effort": "low" / "medium" / "high"`; off is sent `"none"` (the OpenAI word for no reasoning: `off` is no server's) |
| `chat_template_kwargs` | `"chat_template_kwargs": {"enable_thinking": true}`; off: nothing, said on screen (a server may refuse the key for a template without it, so off is never worth a failed turn; the template's default applies) |
| `none` | nothing; said on screen: `effort high is not sent: effort_param none (…); the server decides how long the model thinks` |

**Which way.** The setting always wins. Without it, the front door (`crates/nibux/src/effort.rs`, once at the
session's start, and only when an effort is asked) reads the server's `/v1/models` (`HttpTransport::model_entry`
through `listed`: the entry with the model's id, else the list's only entry, never another model's) and chooses from its `owned_by`: `vllm`, `sglang`, `llamacpp` →
`chat_template_kwargs`; anyone else, or a list that names nobody or cannot be read → `reasoning_effort`, NeuroBrix serve among them (§44). A server that
refuses the field is said by name, as any refusal (brick 2).

**Recorded and replayed.** The thinking is part of `Sampling`, so it reaches every request; the request's event
records the field sent (`"sampling": {"reasoning_effort": "high"}`). The header records `effort` (`server` when
nothing is asked), `effort_param` and `effort_param_from` (`setting`, `owned_by <server>`, or why the default was
taken); `verify` takes the effort and its way from the header (`Fixed`), never asking the server again; a header
without them said nothing of the thinking. `/effort` in chat: §14.

**Tests** (seen red first). Through the binary, against a scripted server whose `/v1/models` names
`vllm`, `openai`, `neurobrix`: `chat_template_kwargs`, `reasoning_effort`, `reasoning_effort`; `effort_param
none` and off in `chat_template_kwargs`' way send nothing (said on screen); the header's three keys; each verifies, and stripped of the effort no longer does. The setting wins over the
list (`effort: off`, `effort_param: reasoning_effort` against `vllm` sends `"none"`); `server` sends nothing; an old
header verifies; `--effort max` refused. In `nibux-api`: each way's words, recorded as sent; the models list read
(the model's entry, else the only one; a 404 is an error). Unit: the `owned_by` table.

### When to compact

`--compact-at P` and the setting `compact_at`: compact when the conversation reaches P% (1 to 100) of
`--context-tokens`. The default is the rule of §13, unchanged: compact when the next request and one answer would
overflow the budget. In `nibux-context` (`compact.rs`) the bound compared is `budget × P / 100` instead of the budget;
the summary's room is still the whole budget's (the summary must fit the window, not the share). One guard: a
compacted start that, with one answer, is already above the share is NOT compacted again (it would not get under
it, and each turn would compact): the overflow rule then holds until the budget itself is reached. With no
`compact_at` the share is the budget and the guard can never apply, so a session without it runs exactly as before.

The header records `compact_at` (the percentage, or `"overflow"`); `verify` takes it from the header (`Fixed`), an
absent key meaning on overflow. `/compact` in chat: §14.

**Tests** (seen red first). In `nibux-context`: within the share, an ask; over it, a compaction
whose summary room is the window's; a compacted start above the share asks rather than compacting in vain, until the
window overflows. Through the binary: `--compact-at 10` of 2000 compacts after the first call, is recorded and
verifies; stripped of `compact_at` the replay departs; the default records `"overflow"` and, stripped, verifies; 0,
101 and `half` refused by name.

### Headless formats

`exec --output-format text|json|stream-json` (setting `output_format`):
- `stream-json`, the default: the JSON lines as they were (one object per step, the last the end);
- `text`: the screen of `chat` (§19), as `--view text` was;
- `json`: nothing until the end, then ONE object: `outcome`, `answer` (or `why`), `session`, `level`, `usage`
  (`prompt_tokens`, `completion_tokens`: what the server counted, summed over the session's answers and summaries;
  `requests`: how many it counted) and `exit_code`. What an MCP server's start said goes to standard error, so
  standard output is the one object.

`--view json|text` (and the setting `view`) stays an alias of `stream-json|text`. `exec` and its formats moved out of
`session.rs` into `headless.rs` (`Shown`: one format, its start, its events, its end), so the session module only
assembles a session.

**Tests** (seen red first: `--output-format` was "no option"). Through the binary: `json` is one
line with the outcome, the answer, the session, the usage of two answers (100 / 20 / 2) and exit code 0; a server
that cannot be reached gives `failed`, its why, exit code 4 in the object and the process; the default,
`stream-json` and `--view json` are JSON lines ending with `end`; `text` and `--view text` the screen; the setting
`output_format`; `yaml` refused with the formats named.

### An "edits" approval mode

`--approve edits` (setting `approve: "edits"`), as acceptEdits / auto_edit elsewhere: a call that only reads is
allowed, a call that WRITES (the file tools `create`, `replace`, `insert`, and the minimal set's `edit`: the tools
whose effect is `Writes`) is allowed, a call that RUNS A PROCESS (`shell`, every MCP tool, the `agent` tool: effect
`RunsProcess`) asks. It is one more `Mode` in `nibux-permissions` - a row of `decide`'s table, data - never a branch in
the loop; the fine rules (§15) decide first, as under `default` (a deny rule still refuses a write; an allow rule
still runs its command). The sandbox level is unchanged: `edits` writes only where the level lets a write land. In
`exec`, an asked call is refused and the model told `--approve free would allow it`. A project's `settings.json`
that sets it widens the approval, so it is asked about first (§29 and above).

**Tests** (seen red first). In `nibux-permissions`: the mode's three rows and its name, the
refusal listing `all, default, edits, free`; under `edits` a deny rule refuses a write and an allow rule runs its
command. Through the binary: a `replace` runs without a human and a `shell` is refused, the decisions say `mode
edits`, the header records it, the session verifies under `edits` and not under `default`.

### A proxy for nibux's own connections

The model's API and the HTTP MCP servers are nibux's OWN connections (§34): until now always direct. Behind a
company proxy they reached nothing. Now they go through the person's proxy, as curl's do.

**Which proxy.** `HTTPS_PROXY` for `https://` addresses, `HTTP_PROXY` for `http://` ones, `NO_PROXY` for the hosts
reached directly; the lower-case name first, as curl and wget read them; an empty variable is not set. The setting
`proxy` (so `--proxy`, `NIBUX_PROXY`, the files of the layers) wins over both variables: one proxy for both schemes,
or `none` for no proxy at all; `NO_PROXY` still applies under it. A proxy is `http://[user[:password]@]host[:port]`
(port 80 by default, `host:port` alone taken as `http://`, `%XX` decoded in the credentials); an `https://` proxy
(TLS to the proxy itself) and any other scheme are refused by name, the credentials cut from the message. A variable
that is not a proxy stops the session at its start; a setting that is not one is refused as any setting (exit 64).

**`NO_PROXY`.** Entries separated by commas: `*` (every host); a domain, written `corp.example`, `.corp.example` or
`*.corp.example`, all meaning that domain and every name under it (the dot is the boundary: `badcorp.example` is
not under it); an address, matched exactly. Not read: ranges (`10.0.0.0/8`) and ports. **This machine is never
proxied** (`localhost`, `*.localhost`, a loopback address, judged by the name without resolving it), and no entry
or setting changes that: a proxy's loopback is the proxy's machine, never what a local address meant, and the common
case (a model served on this machine) keeps working behind a proxy without a `NO_PROXY`.

**One place.** In brick 16 (`nibux-tls`): `Proxies` (`proxy.rs`, the choice of a proxy per address) rides in the
session's `Tls` (`Tls::with_proxies`), which both clients already carry, so `connect(address, …)` is the one place a
connection is made directly or through a proxy and neither client names a proxy. Through a proxy: TCP to the proxy
(within the connection's wait), `CONNECT host:port` (`tunnel.rs`), its answer read byte by byte to the blank line
(nothing of the server's taken), then for `https://` the handshake INSIDE the tunnel, the certificate checked against
the server's host as always. **CONNECT for `http://` too**, not an absolute-form request: one path for both schemes,
and the clients write their request as they do directly (no request line or header to rewrite). The cost, said in
the docs: a proxy that allows CONNECT only to port 443 (Squid's default) refuses a plain `http://` server on another
port; `NO_PROXY` is the way then. `connect_at(address, at, …)` stays direct: what a caller judged at an address is
reached at that address.

**Credentials.** Sent to the proxy only, as `Proxy-Authorization: Basic <base64(user:password)>` (our own base64,
checked against RFC 4648's vectors); a `Proxy`'s `Debug` and `authority()` say `host:port` and whether credentials
are set, nothing more; the header records `"proxy": {"https": "host:port", "http": "host:port" | null, "from":
"HTTPS_PROXY, HTTP_PROXY, NO_PROXY" | "setting proxy"}`, or null when none is in force; `/config` shows
`http://host:port`. Refusals name the proxy's `host:port`: `refused CONNECT host:443: HTTP 403 Forbidden`, `asks for
credentials (407)` or `refused the credentials of its address (407)`, `did not answer CONNECT in time`.

**MCP and the network (§35).** A server reached through the proxy is judged by its NAME (`Gate::judge(host, None)`:
the proxy resolves it, and nibux may not be able to): `--network none` refuses it by name (`host:port (through the
proxy) is not on this machine…`) before anything reaches the proxy; `--network proxy` reaches it only when its name
is on the allow-list. Recorded and shown as any remote server.

**The trust line.** A project's `settings.json` could now route nibux's traffic through a proxy of its choosing, so
its line says so: `may change the server, the model, the proxy, and widen the approval mode`.

**Two proxies, unrelated.** §22's proxy is the commands' only way out of the sandbox, run by nibux, with the
allow-list; inside the sandbox the proxy variables name it and `NO_PROXY` is emptied. It connects upstream directly:
it does not chain through the person's proxy (behind a company proxy, commands reach only what is directly
reachable; said in `docs/sandbox.md`). The person's proxy carries nibux's own connections only, and its variables
(`HTTP(S)_PROXY`, `ALL_PROXY`, `NO_PROXY`, any case) never reach a command at any level: they may carry credentials
(found while writing §36: under `--network none` they were passed on unchanged).

**Tests** (seen red first: `connect` ignored the proxies, `--proxy` was "no option"). In brick 16,
a tiny CONNECT proxy in the tests (`support::connect_proxy`, recording each head; a name it tunnels to 127.0.0.1, an
address to itself): `https://api.nibux.test` (a name that resolves nowhere) through it with TLS inside and the
credentials as `Proxy-Authorization`; plain `http://` through the same tunnel; this machine and a `NO_PROXY` address
reached directly, the same address not listed proxied; a 403 and a 407 said by name without the password. Unit: the
proxy's address, the variables' order, the matching table (a lookalike, `*`, addresses, a scheme without a proxy),
base64, the proxy's statuses. nibux-api: a completion through the proxy over TLS, the API key never in the proxy's
view, the proxy's credentials never in the server's. nibux-mcp: a proxied server listed and called under the
allow-list and recorded; refused under a closed network with nothing reaching the proxy. The binary: `HTTPS_PROXY`
with credentials, done, the header's `proxy`, the credentials nowhere in the output or the journal; `NO_PROXY` direct;
`--proxy` above the variables; the setting `none`; a variable and a flag that are not proxies refused by name.

### Line editing and history in the chat

The chat's prompt read a plain line: no cursor, no recall. Now it is a small editor of ours, std and the C library's
termios (the `libc` crate, already in the workspace through `nibux-memory`), no readline or rustyline crate. The
keys, and how it is drawn: §19 ("The prompt"). In `crates/nibux/src/chat/editor/`:
- `keys.rs`, pure: bytes to keys. A UTF-8 character is decoded whole once its bytes are all there (never half a code
  point); the control keys; `ESC [ … final` and `ESC O final` for the arrows, Home, End, Delete (a modifier's
  parameters kept as the key; Page Up and the like passed over). An ESC followed by anything else is passed over
  alone, so the key after it is kept.
- `line.rs`, pure: the line as characters, the cursor, the walk through the history (the line being typed kept as a
  draft and given back past the newest). `view(room)`: what fits around the cursor.
- `history.rs`: `<project>/.nibux/history`, the last 500 lines, a blank one and a repeat of the last not kept; a
  failure to read or write it is passed over (a convenience, never a reason to stop).
- `terminal.rs`, the thin layer: standard input out of line mode (`ICANON`, `ECHO`, `IEXTEN` off; `ISIG` ON, so
  Ctrl-C still reaches §21's handler and Ctrl-Z still suspends) for the time of one line, then put back; the quitting
  Ctrl-C puts it back first (`restore`: an exit runs no drop).

**When.** Only when standard input AND output are terminals; otherwise (a pipe, a file, every scripted test) the line
is read as before, with no editing and no history. **Ctrl-D** on an empty line ends the chat as the end of input and
`/quit` do (the journal named); on a line it deletes under the cursor. Ctrl-C keeps §21's meaning.

**History, the person's own.** It holds what the person typed, so it is out of git (`history` in the `.gitignore`
the journal writes with a project's first session; an existing `.gitignore` is never rewritten, so an older project's
does not list it: said in the docs) and out of the trust inventory (`PERSONS_OWN`: it is not something a project
brings). What is never recorded: the answer to a question (`[y/N]`, read by the chat's `Person`, not the editor) and
the trust question; a secret typed after a prompt that asks for one (there is no such prompt today; a future one
reads its line outside the editor).

**Limits, said.** A wide character (CJK, most emoji) is counted as one column (it takes two): the cursor can stand
left of its place on such a line. A line wider than the terminal is a window around the cursor on one row, not
wrapped. No keybindings of one's own, no vi mode, no history search (not in 0.1.0).

**Tests** (seen red first: the prompt drew no editor; `.gitignore` and the trust inventory did not
know `history`). Unit, without a terminal: the keys (each control key, each sequence, a modifier, a lone ESC, a
character cut at each byte, bytes that are not UTF-8); the line (moves and edits by characters, Ctrl-U/K/W at the
edges, the history walk and its draft, Enter, Ctrl-D on an empty and a full line, the window); the history (kept,
read back, bounded, a longer file); the drawing. Through the binary on a pseudo-terminal the test holds: typed keys
(←, Home, Ctrl-E, ↑, Ctrl-W) give the lines the model receives, a `y` answering a question is not in the history,
Ctrl-D quits with exit 0; a piped chat reads an escape sequence as text and keeps no history.

## 37. The engine's setup, the update check, six systems' packages (2026-12-01)

**Two packages, one version.** `nbx-code` (maturin, the binary alone) now depends on `neurobrix>=0.7.6`, and `nibux`
(`packaging/meta`) is the command's own name on PyPI: no code, `nbx-code==<version>` exactly. The version stays
Cargo's alone: `0.1.0-dev0` during development, which maturin spells `0.1.0.dev0` (PEP 440 reads a `-` before `dev`
as its separator), then `0.1.0` for the first release;
`nibux --version` and the User-Agent say it as the wheel does (`nibux_hub::index::version`), and `nibux`'s version
is read from the nbx-code wheel of the same build (`build_meta.sh` fills `pyproject.toml.in`), never typed. Its
backend is setuptools alone, pinned by hash: one pure wheel with no dependency (flit_core refuses a package without a
module; hatchling brings four more packages to pin).

**Six systems.** `release.yml` runs `packaging/ci_build.sh` on Linux x86_64 and aarch64 (inside the manylinux_2_28
image, started with `docker run` so that no action runs in the container), macOS arm64 and x86_64, Windows x86_64 and
arm64 (Git Bash; maturin makes a `win_*` wheel of `nibux.exe`); then the pure `nibux` wheel. Each wheel is installed
in a fresh venv, offline and without the engine (`--no-deps`), and its `nibux --version` compared with the build's.
The files stay artifacts of the run; PyPI only by hand (`publish=yes`, dispatched on the tag, from its published
GitHub release), the GitHub release only on a tag. Each package has its own trusted publisher on PyPI, bound to its
own GitHub environment (PyPI refuses two identical pending publishers): job `pypi` (environment `pypi`) uploads
nbx-code's six wheels, then job `pypi-nibux` (environment `pypi-nibux`) nibux's one, never before nbx-code's.
Both check all seven first (`packaging/pypi_release.sh`, then `pypi_files.sh`: each matching its `.sha256`, whose one
line names it).

**macOS signing (0.1.1).** On the two macOS builds, `packaging/macos_sign.sh` signs the binary right after cargo
builds it: Developer ID, hardened runtime, secure timestamp, the certificate imported into a keychain of the run
(random password; deleted at the end with the `.p12`, the App Store Connect key file and the zip, however the script
ends). It checks the signature (strict, the team's, runtime, timestamp), then `notarytool submit --wait`: anything
but Accepted fails the build, with Apple's log. A bare program cannot be stapled; Gatekeeper asks Apple online.
maturin's own cargo run could pack another binary into the wheel, so `packaging/wheel_binary.py` puts the signed one
in explicitly (and its `RECORD` line); `ci_build.sh` then requires the installed program, the `.tar.gz`'s and the
signed one to be the same bytes, with a valid signature. The Apple secrets reach the macOS build step only.
`build-requirements.txt` now lists every artifact of maturin 1.16.0 (the Windows wheels were missing).

**`nibux engine setup`** (`engine.rs`) runs NeuroBrix's own `neurobrix setup` and never does it in its place: the
engine knows which torch each driver needs. The program is the one next to `nibux` (`current_exe`'s folder: pip
puts both in the environment's scripts folder), else the first on PATH (absolute entries only); with none, the Python
next to `nibux` installs it (§44), else it is refused by name with the pip line. It runs OUTSIDE the sandbox (it installs into the person's environment), said in its first
line with the exact command (`command_line.rs`: each argument quoted only when needed, POSIX shell quoting or the C
runtime's on Windows); output passed through, exit code passed on. What follows the first `--` is passed to it
verbatim (`Options::passed`); before `--`, `engine` takes no option, and no other command takes `--`.

**The update check** (`update.rs`, `nibux_hub::index`). Chosen: before a command, the record of an earlier check
(`~/.nibux/update.json`) is read and a newer version said in one line on standard error (not under `exec`'s JSON
outputs); when the record is a day old, nibux writes the attempt first, then starts ITSELF as `nibux __update-check`,
detached (standard streams to nothing, never waited on but by a reaping thread). Not a thread of the same process:
a command that ends in 50 ms (`whoami`) would end the check with it, and waiting for it would slow the command. Not
a network call before the command: that is the slowness the person must never see. The child takes the person's
layers and the command line's index, TLS and proxy flags; it resolves `~/.nibux` before asking, so its answer lands
where it was asked from. One `GET <index>/pypi/nbx-code/json` through `nibux-hub`'s HTTP client (the hub's
bounds, `nibux-tls`, the person's proxies), `User-Agent: nibux/<version>` and nothing else. Versions compared as PEP
440 orders them (`Version`: epoch, release, pre, post, dev). Two commands started in the same second may both ask:
accepted (two requests that day, never more per command).
The record is written as the hub's login is: the file handling moved from `store.rs` to `nibux_hub::kept` (no link
followed, a regular file only, a new file renamed over the old), the token file's messages kept.

**Settings.** `update_check` (a new kind, a switch: JSON `true`/`false`, `NIBUX_UPDATE_CHECK=true|false`) and
`update_index` (default `https://pypi.org`), both in `PERSONS_ONLY`: a project neither turns the person's checks off
nor sends them to its own server. `nibux update` and `nibux engine setup` read the person's layers only, as the
hub's commands do.

**Tests** (seen red first: neither command existed, the settings were unknown, `--version` said Cargo's spelling).
Through the binary with the test's own `~/.nibux`: engine setup with a fake `neurobrix` (sh on Unix, `.cmd` on
Windows) next to a copy of the binary vs on PATH vs none (refused by name with the pip line), its exit code passed
on; the check with a fake index on 127.0.0.1: an index that answers after 30 s leaves `whoami` ending at once while
the request is still made; one request a day, its headers only Host, Accept, Connection and the User-Agent; the
notice on the next run, on standard error, once; nothing under `json` and `stream-json`, the line under `text`;
`update_check` false (file) and `NIBUX_UPDATE_CHECK=false` make no request and hide the notice; a project's
`update_check` or `update_index` refused by name; `nibux update` says both versions and the two pip lines, runs no
`pip`/`python` (stand-ins on PATH stay unrun) and says an unreachable index (exit 4). The binary's other tests turn
the check off with the person's own variable (`common::nibux_at_home`), so no test reaches a real host. Unit: PEP
440 spellings and order, Cargo's spelling mapped, the record's day, `kept`'s whole writes and refused links.

## 38. A very slow plan: asked, never started in silence (2026-12-02)

The NeuroBrix engine never refuses a model for lack of memory (its last resort is CPU offload or the CPU alone), and
never starts a very slow plan silently: CPU offload or the CPU alone on a machine that has an accelerator, or on any
machine an estimate of an hour or more (or an unknown one bounded at least an hour); a CPU-only machine with a plan
under an hour runs unasked. The rule is the server's: nibux never guesses it, it only answers the 409. The server
answers `409` with a flat body, `"error": "slow_plan_consent_required"`, the model, `strategy_label`,
`estimate_display` (`at least …` or `unknown` when it cannot measure one: nobody makes a number up, and nibux shows it
as given) and a message, and runs the request again once it carries `X-NeuroBrix-Accept-Slow: 1`.

**Where it lives.** `nibux-api` reads that body into `ApiError::SlowPlan` (a typed variant, not a `Refused` with a
code: the body is flat, not OpenAI's `{"error": {...}}`, and the loop branches on it); `Request.accept_slow` adds the
header, the body untouched (the contract also allows `"accept_slow": true` in the body; the header keeps the OpenAI
payload as it is). `nibux-loop` (`consent.rs`) asks the `Asker` once (`slow_plan`, with no default: a wrapper such as
the subagents' shared asker must pass the question on, a test caught one that did not), records the server's whole
body as the error and the answer as a `consent` event, and on a yes sends the very same request again. A second 409
despite the consent fails the task by name: no loop.

**The consent is in the journal.** Whether a request carries it is read from the journal (a `consent` yes for the model
the request is sent for: the event names that model, so `/model` or a subagent on another model asks again, the consent
is for one plan's hours, not for any model) or from the consent given before (`Parts.accept_slow`, for every model):
nothing held in memory, so it holds for the next tasks of a chat, for `--continue`, and `verify` replays it: the
recorded body is fed back as `SlowPlan`, the recorded answers answer. `--accept-slow` is recorded in the header of a new
session, and in each task's `invoked` when it is given on a continued one (the switch mechanism of `/model` and
`/effort`, §36), so a replay sends it exactly where the session did. A request event records `"accept_slow": true` only
when it carried it: older journals replay unchanged. A subagent's child on the same model takes its parent's consent (a
yes for another model does not count), and its header records it so its journal replays alone.

**The person's only.** `accept_slow` is in `PERSONS_ONLY`: a cloned project cannot consent to hours of CPU for the
person. `--accept-slow` takes no value (the engine's flag has the same name); `exec` ends `NeedsConsent` with exit 75,
`neurobrix`'s own `EXIT_SLOW_PLAN_CONSENT_REQUIRED`, its warning on standard error whatever the output format. nibux
itself only runs `neurobrix setup`, which runs no plan: the engine's exit 75 never reaches it.

**Tests** (seen red first: the 409 read as a plain refusal, no header sent, the loop without the consent branch, the
flag unknown, chat never asked through the shared asker). The transport against a scripted server: the body read by
name, another 409 still a refusal, the header present only with the consent. The loop: yes resends once with the same
messages, no stops with the estimate and `--accept-slow`, the consent holds for the next task and is asked once, another
model is asked again (and in chat after `/model`), the consent given before is sent from the first request and a second
409 fails, a continued session's consent replays from the task's event; each journal verifies. The binary against a
server that answers 409 without the header: `exec` exits 75 with the warning on standard error and verifies;
`--accept-slow` sends it first and the header records it; a project's `accept_slow` is refused by name; `chat` asks,
`yes` resends, an empty answer stops.

## 39. `nibux engine setup`: the latest engine first (2026-12-03)

`nibux engine setup` ran the `neurobrix setup` of whatever NeuroBrix was installed, and an engine installed months ago
stayed as it was: `neurobrix setup` installs the torch build for the driver, never NeuroBrix itself. It now runs
`python -m pip install --upgrade --upgrade-strategy eager neurobrix` first, then `neurobrix setup`; NeuroBrix has no
command that upgrades itself, and its own messages say `pip install -U neurobrix`. The setup itself is still the engine's (nibux calls it,
never re-implements it).

**Which Python.** The one of the environment `neurobrix` belongs to: next to it (`python3`, `python`; `python.exe`
on Windows), as in a virtual environment, else on Unix the absolute Python of its `#!` line (pip writes one; a
`#!/bin/sh` wrapper is not taken). Not nibux's own folder, unless there is no `neurobrix` at all (§44): nibux from the release's `.tar.gz` has no Python beside it,
while the `neurobrix` it finds always has one. pip runs from that Python's folder: `python -m` puts the current folder
first on the import path, and a project's `pip/` must not run instead of pip.

**The libraries, from the engine's own requirements.** With a floor (`>=`) pip's default upgrade keeps a dependency
the installed one already meets; `--upgrade-strategy eager` takes the newest each requirement of NeuroBrix allows, so
nbxtensor and nbxgrammar follow the engine's own requirements and markers (nbxgrammar has no Windows arm64 wheel: the
engine's marker leaves it out there), and nibux holds no copy of them. (A first version named the two libraries with a
copy of the engine's marker; review asked for the engine to decide, at the source.) Eager upgrades every requirement
of NeuroBrix, `triton` on Linux among them; a torch installed before pins its own triton, which pip does not weigh when
torch is not in the request, so the pairing is the engine's to keep (its requirement, or `neurobrix setup`'s check).
No knob of nibux's for a release candidate: pip's own `PIP_FIND_LINKS` and `PIP_PRE` reach it unchanged (a test holds
it).

**A failed pip stops.** Offline, or a refused index: the command ends with pip's code and says that `neurobrix setup`
was not run, so an older engine is never set up as if it were the latest. The floor in the wheel (`neurobrix>=0.8.2`)
makes a fresh `pip install nbx-code` take the latest engine too.

**Tests** (seen red first). The Python beside the `neurobrix` next to nibux, and beside the one on PATH; pip first, from
the Python's folder, then setup; pip's failure ends with its code and setup not run; no Python is refused with the pip
line; the `#!` line taken only when it names a Python. On Windows the fake `python.exe` is compiled once by `rustc` in
the test (a `.cmd` cannot stand where pip's environment has an `.exe`).

## 40. The calls mode follows what the server holds (2026-12-03)

Recording the README demo, `nibux chat` against `neurobrix serve` with Qwen2.5-Coder-7B-Instruct and the task "Add a
median function to stats.py" (`--calls auto`, the default then) never acted: the model's first answer held its call
as a fenced JSON block, `{"name": "find", "arguments": {"pattern": "stats.py"}}`, in its text; the server returned it
as text, and nibux showed it.

Measured, side by side on the same request (nibux's own first request, captured):
- nibux sends the tools as OpenAI `tools`; the server renders them into the model's own chat template byte for byte
  as the reference implementation does, the template asking for each call inside `<tool_call></tool_call>`.
- The server's answer and the reference implementation's greedy answer are the same 106 tokens: the call in a fenced
  JSON block. The model, not the server, writes outside its template's format.
- The same task with `tool_choice` "required" (`--calls required`): every turn a call shaped by the server's grammar,
  read, insert, plan, answer; the task ends done.

So the calls mode a person does not set follows what the server says it holds: `neurobrix serve` lists, in each
`/v1/models` entry, the `tool_choice` values it enforces for the model (`required` when the template declares a
tool-call format and its grammar engine is installed). nibux reads the model's entry once at the session's start
(`HttpTransport::model_entry`, the one read the effort's `owned_by` takes too; a name the list does not hold is read
from the list's only entry, a server of one model named otherwise, and never from another model's): `required` there,
`auto` otherwise; a setting always wins. The header records the mode (`calls`) and where it came from (`calls_from`: `setting`, `server`, or why `auto`
was taken); a continued session and `verify` take the header's. It keys on what the server declares, never on its
name. Reading a fenced JSON block as a call was not done: a format the template does not declare, and it would run
JSON a model only shows in prose.

## 41. The words of a very slow plan (2026-12-03)

The engine gives its `zero3` and `cpu_offload` strategies the same label (`CPU offload (weights streamed from
system RAM)`), and it gives `estimate_display: "unknown"` when its planner has no figure. The question then read
`…, estimated unknown`, and it did not say which offload would run. nibux now adds `, engine strategy zero3` when
the label does not name the strategy, and it says `no estimate from the server` in place of `estimated unknown`. The
label and the estimate are still the server's, never a figure of nibux's own. `SlowPlan::plan_words` and
`SlowPlan::estimate_words` are the one place that both the chat's question and the refusal of `exec` take them from.

**Tests** (seen red first). Zero3 is named after its label. A label that already names the strategy is said once. An
unknown estimate is said as none, and a known one as `estimated …`. The refusal of `exec` carries both, and the
chat's question takes the estimate in words.

## 42. The server's list is read before the session's first program (2026-12-03)

A session's start reads the model's `/v1/models` entry once (`listed::at_start`), right after its transport is made
and BEFORE its first program starts (its MCP servers, then its SessionStart hooks); the effort's way and the calls
mode both read that one entry (two reads were one each). Found on Windows CI: the read ran after the MCP servers had
started and before the chat counts Ctrl-C (`watch_interrupts`); a refused connection takes about 2 s there, and a
Ctrl-C in that time was lost, the chat then ending at the end of its input. On Unix the same Ctrl-C would end the
process with its servers running. During the read there is now nothing to stop, and a Ctrl-C at the trust question
still ends the process as before. Counting Ctrl-C from the chat's very start was not done: it would hold a Ctrl-C at
the trust question, and `exec` has no watcher. A change of effort during the chat reads the list then.
`HttpTransport::owned_by` had no caller left and is removed. Test (seen red first): a server that holds the list
unanswered; no MCP server runs meanwhile.

## 43. The end of a file needs no count (2026-12-03)

Two model families (Qwen2.5-Coder-7B, Qwen3-Coder-30B), asked to add a function to a file whose last line is code,
read lines 1-2 and asked `insert` after line 1, the `def` line: the function split the one before it and the file no
longer parsed. With a blank last line the same count (the last number less one) happened to land right; another model
(Devstral) asked after line 2. The tool did what it was asked, by the usual "insert after line N" convention; the
miscount is the model's, but a tool two common coders misuse on the first basic task is ours to make unambiguous.

`insert`'s `after_line` is now optional: left out, the text goes at the end of the file; 0 is the top; N is after
line N as the read view numbers it. The descriptions say it in one line ("omit `after_line` to add at the end of the
file"). It is the full set's one optional argument: leaving it out has a meaning of its own, so a forced call that
leaves it out does what it says (`spec`'s `optional`). The read view (`read`, and `edit`'s `view`, one function)
closes with `(end of file: N lines)`, so a model that counts sees the last number. A file whose last line has no
newline gets one before a text added at its end.

The live run that followed (the same file, both wordings) showed it was not enough for Qwen2.5-Coder-7B: it read
`(end of file: 2 lines)` with the new description and still asked after line 1. So in a Python file (`.py`, `.pyi`, or a
`#!` line naming python) the insert also refuses to cut a block in two: when the text's first line is less indented
than the line right after the place asked, that line's block (its more indented lines, and the blank lines between
them) would be split, and the insert is refused by name with the exact fix, nothing written ("after line 1 would
split the block of `def mean(xs):` (lines 1-2) in stats.py: insert after line 2, or omit `after_line` to add at the
end of the file"). Refused, never moved: as with the view's numbers (§16), what is written is what the model asked
(placing it after the block, with the result saying so, was built first and replaced by this). Only Python, where
such a split can never be valid code:
in C, Go or a shell script a line at column 0 inside a block is often meant (`#ifdef`, a label, a heredoc's end) and
is written where asked. A text as indented as the block goes where it was asked, and the block ends at the next line
as little indented as the text. No magic number (`-1` means "before the last" to a Python reader)
and no second tool. Tests (seen red first): left out, 0 and N; the marker, also after a last line without its
newline; the full set's schemas require every argument but this one; the two recorded calls (Qwen2.5, Qwen3)
replayed are refused with that text and nothing written, the fix it names lands after `mean`, a text as indented as
the block stays where asked, the block named stops before the next function, a `#!` python script counts; a C
file's `#ifdef` at column 0 inside a function is written as asked. The proof that the two models now add at the end
is a live run of each.

## 44. What a full run against the engine showed (2026-12-27)

Every command of nibux was run against NeuroBrix serve; four things did not hold.

**The first setup, and the engine that moves.** `nibux engine setup` asked for a `neurobrix` already installed: with
none, the Python next to `nibux` now installs it, then its setup runs; without that Python either, the refusal is the
one of before. And `neurobrix setup` may prepare another environment than its own, when its Python has no torch build
for the GPU: its last line, `NBX-ENGINE-PATH <path>`, names the `neurobrix` to use from then on, and nibux let it scroll
by. Its standard output now goes through nibux, byte for byte as it comes (a question has no line end: nothing waits for
one; `PYTHONUNBUFFERED`, or Python would hold its lines back from a pipe), and the path named is kept in
`~/.nibux/engine` when the setup ended with 0 and the file can be run. `neurobrix()`, which `models get` asks, takes it
first; one that is gone gives way to the usual search. The setup never starts from it: the engine decides again, from
the environment nibux is installed in, whether another is needed, and an end without the line forgets the old path
(not when options were passed: `--plan-only` sets nothing up).

**The effort goes to our engine.** §36 sent nothing to NeuroBrix serve, which refused `chat_template_kwargs` for a
template without the key. It takes `reasoning_effort` for every model, passes it to the template, and ignores it with a
note when the template does not read it: `neurobrix` is now like anyone else in the `owned_by` table.

**A refused call is not a task done.** In `exec` nobody answers, so a call that asks is refused; the model then says
something, often that it did the work, and the task ended `done`, exit 0: a script could not tell. It now ends `refused`,
exit 7, with the answer and a `why` that names each tool refused and what allows it: `--approve edits` for a file tool's
write, `--approve free` for the rest, and for a person's own rule that asks, the rule (no mode lifts it). The refusals are
counted where they are given, in `NoHuman`, the asker of `exec`: a subagent's reach it too. An end that is not an answer
(cut, stuck, failed) keeps its own code. A `deny` rule does not count: the person decided it, and it was not a question.

**The examples.** The help and the documentation showed options `neurobrix setup` does not have; they now show
`--branch pytorch`, which it has.

**Tests.** `tests/engine.rs`: no engine yet, installed then set up; pip that leaves none; the path named, kept, said
before the exit code, kept through a failure and a plan, forgotten after. `tests/models_get.rs`: the engine named imports
the file, the one on PATH when it is gone. `tests/request_shape.rs`: the effort to `neurobrix`. `tests/output_formats.rs`:
a refused write in the three formats, and done with the option named.

## 45. A task is not done while its plan is not, and refused calls are not retried for ever (2026-12-30)

**The plan.** Seen five times out of five on "repair calc.py and replay its tests": the model wrote a plan, set a step to
`doing`, announced the repair in text without a call, and the loop took the text for the answer: `done`, exit 0, nothing
repaired. Now an answer without a call (or an accepted `answer` call) that leaves unfinished the plan written in this task
is told once, in one message: make the next call, set every step to `done`, or say what blocks. If the model stops again
and the plan is still unfinished, the task ends `Stuck`, exit 6, never `done`; the words name the step and carry the
model's last ones, so an explanation is not lost. One reminder a task, whatever is done after it. A plan never begun
(every step `pending`) may be what was asked ("write me a plan"): it is told once too, then the task is done. A plan of an
earlier message of the human says nothing of this one, and the first empty answer keeps its own note (§17).

**The refusals.** At the read-only level the sandbox refuses every write in the project, whatever the approval mode, and
a model could try thirty ways, one a turn, up to the turn limit: each call was different, so no repeat. Now three turns
with a refused call, nothing new learned between them, end the task as `Stuck`, naming the last refusal. Refused is: by
the permissions, or by the read-only level (the file tools then say so in our own words, and the shell's output is
followed by a line that does, instead of the system's "Read-only file system" alone). A call that succeeds with a result
not yet seen in the task starts the count again; reading the same file again does not. Turns are counted, not calls: the
model reads the refusals of one turn together.

Both notes are derived from the journal, and the rule is in the session's header (`plan_held`, `refusals_stop`): a header
without them replays what nibux did then.

**The help.** `nibux --help`, `-h` and `help` print the usage on standard output, exit 0; `nibux <command> --help` or `-h`
that of the command, its options written out. An option's value and what follows `--` are not a call for help. An unknown
option is still refused by name, exit 64.
