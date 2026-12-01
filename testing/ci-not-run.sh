#!/bin/sh
# Lists, by name, every test a CI job did not run (each written by testing/skip.rs into $NIBUX_TEST_SKIPS).
set -eu
dir=${NIBUX_TEST_SKIPS:?NIBUX_TEST_SKIPS names the folder of skipped tests}
if [ -d "$dir" ] && [ -n "$(ls -A "$dir")" ]; then
  echo "NOT RUN in this job ($(ls "$dir" | wc -l) tests), by name:"
  cat "$dir"/*.txt | sort
else
  echo "Every test ran in this job: none skipped."
fi
