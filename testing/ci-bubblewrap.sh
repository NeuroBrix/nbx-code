#!/bin/sh
# Proves bubblewrap can confine on this CI runner (it needs user namespaces) before the tests rely on it: a job that
# says it provides bubblewrap (NIBUX_REQUIRE=bubblewrap) stops here, by name, when the runner does not allow it.
set -eu
command -v bwrap >/dev/null || { echo "bubblewrap is not installed on this runner"; exit 1; }
bwrap --version
if bwrap --ro-bind / / --dev /dev --proc /proc --unshare-all --die-with-parent /bin/true; then
  echo "bubblewrap confines on this runner"
  # the binary's tests run nibux under a test home bound by bubblewrap: nibux's own bubblewrap is then nested
  if bwrap --dev-bind / / bwrap --ro-bind / / --dev /dev --proc /proc --unshare-all --die-with-parent /bin/true; then
    echo "bubblewrap nests on this runner (the binary's tests need it)"
  else
    echo "bubblewrap cannot nest on this runner: the binary's tests, which run nibux under a test home, cannot confine"
    exit 1
  fi
else
  echo "bubblewrap is installed but cannot create its namespaces on this runner (unprivileged user namespaces refused)"
  exit 1
fi
