# Security Policy

NBX Code runs commands a language model chooses, so its sandbox is its most important part. A way out of it is a
vulnerability.

## Reporting a vulnerability

**Do not open a public issue.** Write to **[security@neurobrix.org](mailto:security@neurobrix.org)** with:
- what you did and what happened;
- the system and version: `nibux --version`, the OS and kernel version, the sandbox in use;
- the smallest command or session that shows it. A journal from `.nibux/sessions/` helps; remove anything private
  from it first.

| stage | time |
|---|---|
| acknowledgement | within 48 hours |
| first assessment | within 5 business days |
| fix | depends on severity |
| public disclosure | after the fix is released |

## In scope

- **Escaping the sandbox:**
  - writing outside the allowed roots, or into `.git` or `.nibux`;
  - reading a protected credential or secret file;
  - reaching the network while it is cut;
  - starting a command without a profile.
- **Approval bypass:** a call that should have been asked or refused running without it. This includes a rule
  matched wrongly, for example a chained command allowed by a rule.
- **Secrets reaching the journal:** a stripped variable's value written to a session file.
- **A session file that makes `nibux verify` run anything.**

## Out of scope

- What a model chooses to do inside the sandbox and within what you approved.
- The server NBX Code talks to (report NeuroBrix issues to its own repository's security policy).
- Commands you run yourself outside NBX Code.

## Supported versions

The latest release receives security fixes.
