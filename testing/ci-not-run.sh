#!/bin/sh
# Lists, by name, every test a CI job did not run: each test that skipped itself (written by testing/skip.rs into
# $NIBUX_TEST_SKIPS), and each test file not built on this system at all (its `#![cfg(...)]` excludes it).
set -eu
dir=${NIBUX_TEST_SKIPS:?NIBUX_TEST_SKIPS names the folder of skipped tests}
if [ -d "$dir" ] && [ -n "$(ls -A "$dir")" ]; then
  echo "NOT RUN in this job ($(ls "$dir" | wc -l) tests), by name:"
  cat "$dir"/*.txt | sort
else
  echo "Every built test ran in this job: none skipped."
fi

# What holds on this system, as a file's cfg names it.
case "$(uname -s)" in
  Linux) holds="unix linux" ;;
  Darwin) holds="unix macos" ;;
  MINGW*|MSYS*|CYGWIN*) holds="windows" ;;
  *) holds="" ;;
esac
cd "$(dirname "$0")/.."
unbuilt=""
for file in crates/*/tests/*.rs; do
  cfg=$(sed -n 's/^#!\[cfg(\(.*\))\]$/\1/p' "$file" | head -1)
  [ -n "$cfg" ] || continue
  case "$cfg" in
    *"not("*|*"all("*) unbuilt="$unbuilt
  $file (cannot judge its cfg here: $cfg)"; continue ;;
  esac
  built=no
  for word in $(printf '%s' "$cfg" | sed -e 's/target_os = "\([a-z]*\)"/\1/g' -e 's/any(//; s/)//g; s/,/ /g'); do
    for h in $holds; do
      [ "$word" = "$h" ] && built=yes
    done
  done
  [ "$built" = yes ] || unbuilt="$unbuilt
  $file (built only for: $cfg)"
done
if [ -n "$unbuilt" ]; then
  echo "NOT BUILT on this system ($(printf '%s\n' "$unbuilt" | grep -c .) test files), by name:$unbuilt"
else
  echo "Every test file is built on this system."
fi
