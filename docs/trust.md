# Trusting a project on first use

A project you clone can bring its own `.nibux/`: plugins, hooks, MCP servers, skills, commands, subagents, rules,
settings, and permission or network files that allow more than your defaults. Everything there runs inside the sandbox, but
running inside the sandbox is not the same as your consent. So none of it is used until you have accepted it.

## What happens

The first time, and whenever that content changes:

- `nibux chat` shows the list of what would be used (each kind with one line of what it can do: commands may
  pre-approve tools for their task, hooks and MCP servers run programs in the sandbox, `rules.json` and
  `network.json` widen what is allowed, `settings.json` and `settings.local.json` may change the server, the model,
  the proxy, and widen the approval mode (never the key file, the trusted authorities and roots, nor the opened
  folders: those are refused from a project's files); a control character in a name is shown escaped, as `\x1b` or `\n`) and asks `Trust this project's .nibux/? [y/N]`. Yes is kept in
  `~/.nibux/trusted.json` for that exact content. Any other answer: the session does not start.
- `nibux exec` asks nobody. It refuses by name and says how to proceed:

      nibux exec "/test" --base-url http://127.0.0.1:18080/v1 --model qwen2.5-7b-instruct --approve free --view text

  ```
  nibux: this project's .nibux/ brings what nibux would use (run, obey or allow):
    commands: may pre-approve tools for their task (allowed-tools)
      .nibux/commands/test.md
  not trusted: the session does not start and nothing of this .nibux/ is used; read it, then answer y in `nibux chat`, or give --trust-project to `nibux exec` or `nibux chat` for that run only
  ```

  Exit code 64; nothing of the project's `.nibux/` was read for use, and the model was not asked anything.
- `--trust-project`, given to `nibux exec` or `nibux chat`, trusts the project for that run only, without asking. It
  is never kept: a flag in a script never trusts a project for good. (The examples in these docs use it, because their projects are our own.)

## What counts

Every file under `.nibux/`, except four that are yours or nibux's own: `nibux.local.md`, `sessions/` (the
journals), `history` (the chat's lines) and `.gitignore`, at the top of `.nibux/`. Any other file counts, whatever its name, `settings.local.json`
included: git ignores it, but a repository can still force-add it and an archive carries it.

The decision is tied to the project's path and to a fingerprint (SHA-256) of that content. Change one byte, add or
remove a file, and you are asked again, with what changed.

**Links.** A link under `.nibux/` counts by where it leads and by what it reaches: if the file or folder it points
to changes, you are asked again. A link that leads outside the project refuses the session by name, even with
`--trust-project`.

**Bounds.** What is fingerprinted is bounded: only regular files are read (a FIFO, a device or a socket under
`.nibux/` refuses the session by name, and is never waited on), each at most 16 MiB, and at most 64 MiB and 4096
entries in all (a link to a large folder, such as `.nibux/x -> ..`, refuses the session by name).

## What needs no trust

- `nibux.md` and `nibux.local.md`: plain text the model reads, which you can read in the repository. (They are still
  read only from inside the project (never from your `~/.nibux/`), and never through a link to a secret: see
  [instructions.md](instructions.md).)
- Your own `~/.nibux/`.
- `nibux verify`: it runs nothing and asks nothing.
