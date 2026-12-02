#!/bin/bash
# install_test.sh [dist]: the packages of `build_local.sh`, installed as a person would, in a clean venv, offline.
# Checks, each said PASS or FAIL, exit 1 at the first FAIL:
#   1. dist/SHA256SUMS matches every file it lists (nothing changed after the build);
#   2. the wheel installs with `pip install --no-index --no-deps` (it carries the binary alone; its one dependency,
#      neurobrix, is the engine's and is not fetched here) and declares `neurobrix>=0.7.10`;
#   3. `nibux --version` from the venv says the wheel's version (Cargo's, as PEP 440 spells it);
#   4. the installed binary is the tarball's binary, byte for byte;
#   5. the installed binary runs: a command without its argument is refused with the usage (exit 64);
#   6. the package `nibux` installs over it offline and declares exactly `nbx-code==<version>`;
#   7. `pip uninstall` takes `nibux` out of the venv;
#   8. no build-host path in the binary or in any file of the wheels (home, toolchain, temporary build folders).
# Nothing is uploaded; the venv is made in a temporary directory and removed.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
dist=${1:-$root/dist}
pass() { echo "PASS $1"; }
fail() { echo "FAIL $1"; exit 1; }

[ -f "$dist/SHA256SUMS" ] || fail "1 no $dist/SHA256SUMS (run packaging/build_local.sh)"
(cd "$dist" && sha256sum --quiet -c SHA256SUMS) || fail "1 SHA256SUMS does not match"
pass "1 SHA256SUMS matches ($(wc -l < "$dist/SHA256SUMS") files)"

wheel=$(ls "$dist"/nbx_code-*.whl 2>/dev/null | head -1)
[ -n "$wheel" ] || fail "2 no nbx_code wheel in $dist"
version=$(basename "$wheel" | cut -d- -f2)
tarball=$(ls "$dist"/nibux-"$version"-*.tar.gz 2>/dev/null | head -1)
meta="$dist/nibux-$version-py3-none-any.whl"
[ -n "$tarball" ] && [ -f "$meta" ] || fail "2 no tarball or package nibux of version $version in $dist"
work=$(mktemp -d); trap 'rm -rf "${work:?}"' EXIT
python3 -m venv "$work/venv" || fail "2 venv"
"$work/venv/bin/pip" install -q --no-index --no-deps "$wheel" || fail "2 pip install --no-index --no-deps $(basename "$wheel")"
requires() { "$work/venv/bin/python" -c 'import importlib.metadata as m, sys; print(";".join(m.requires(sys.argv[1]) or []))' "$1"; }
[ "$(requires nbx-code)" = "neurobrix>=0.7.10" ] || fail "2 nbx-code requires '$(requires nbx-code)', not neurobrix>=0.7.10"
pass "2 installed $(basename "$wheel") offline; it requires neurobrix>=0.7.10"

said=$("$work/venv/bin/nibux" --version)
[ "$said" = "nibux $version" ] || fail "3 --version said '$said', the wheel is $version"
pass "3 $said"

tar xzf "$tarball" -C "$work" nibux || fail "4 tarball has no nibux"
cmp -s "$work/nibux" "$work/venv/bin/nibux" || fail "4 the installed binary differs from the tarball's"
pass "4 installed binary = tarball binary ($(sha256sum < "$work/nibux" | cut -c1-16)…)"

"$work/venv/bin/nibux" exec > "$work/usage.txt" 2>&1; code=$?
[ $code -eq 64 ] && grep -q 'usage: nibux exec' "$work/usage.txt" || fail "5 exec without a task: exit $code, $(head -c 200 "$work/usage.txt")"
pass "5 runs: exec without a task refused with the usage (exit 64)"

"$work/venv/bin/pip" install -q --no-index --no-deps "$meta" || fail "6 pip install --no-index --no-deps $(basename "$meta")"
[ "$(requires nibux)" = "nbx-code==$version" ] || fail "6 nibux requires '$(requires nibux)', not nbx-code==$version"
pass "6 installed $(basename "$meta") offline; it requires nbx-code==$version"

"$work/venv/bin/pip" uninstall -q -y nibux nbx-code || fail "7 pip uninstall"
[ ! -e "$work/venv/bin/nibux" ] || fail "7 nibux still in the venv after uninstall"
pass "7 uninstalled cleanly"

# 8. what ships says nothing of the machine that built it
host=("$HOME" "${CARGO_HOME:-}" "${RUSTUP_HOME:-}" "$root")
leaks() { for h in "${host[@]}"; do [ -n "$h" ] && grep -a -o -F -- "$h" "$1" | head -1; done; }
mkdir -p "$work/wheel" && (cd "$work/wheel" && python3 -m zipfile -e "$wheel" . && python3 -m zipfile -e "$meta" .)
found=$( { leaks "$work/nibux"; find "$work/wheel" -type f | while read -r f; do leaks "$f"; done; } | sort -u | head -5 | tr '\n' ' ')
[ -z "$found" ] || fail "8 build-host paths in what ships: $found"
pass "8 no build-host path in the binary or the wheels"
