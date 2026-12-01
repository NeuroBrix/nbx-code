#!/bin/sh
# Refuses a commit message that names a coding assistant or its maker: the project's history names people only.
# Usage: sh testing/ci-commit-words.sh [revision range]   (default HEAD: every commit reachable from it)
# The words are written with brackets so that this file never contains them.
# Exit 0: no such message; 1: messages found (listed); 2: the check cannot run (shallow clone, git error).
set -u
words='[c]laude|[a]nthropic'
range="${1:-HEAD}"

if [ "$(git rev-parse --is-shallow-repository 2>/dev/null)" != "false" ]; then
  echo "commit words: not a full clone, so the whole history cannot be read (fetch with depth 0)" >&2
  exit 2
fi
if ! found=$(git log --format='%h %s' --regexp-ignore-case --extended-regexp --grep="$words" "$range"); then
  echo "commit words: git log failed on $range" >&2
  exit 2
fi
if [ -n "$found" ]; then
  echo "commit words: these commit messages name a coding assistant or its maker; reword them:" >&2
  echo "$found" >&2
  exit 1
fi
echo "commit words: $(git rev-list --count "$range") commit messages read, none names a coding assistant or its maker"
