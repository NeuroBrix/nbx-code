#!/bin/bash
# install_test.sh [dist]: the packages of `build_local.sh`, installed as a person would, in a clean venv, offline.
# Checks, each said PASS or FAIL, exit 1 at the first FAIL:
#   1. dist/SHA256SUMS matches every file it lists (nothing changed after the build);
#   2. the wheel installs with `pip install --no-index` (no other package fetched: it carries the binary alone);
#   3. `nibux --version` from the venv says the version of Cargo.toml;
#   4. the installed binary is the tarball's binary, byte for byte;
#   5. the installed binary runs: a command without its argument is refused with the usage (exit 64);
#   6. `pip uninstall` takes `nibux` out of the venv;
#   7. no build-host path in the binary or in any file of the wheel (home, toolchain, temporary build folders).
# Nothing is uploaded; the venv is made in a temporary directory and removed.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
dist=${1:-$root/dist}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
pass() { echo "PASS $1"; }
fail() { echo "FAIL $1"; exit 1; }

[ -f "$dist/SHA256SUMS" ] || fail "1 no $dist/SHA256SUMS (run packaging/build_local.sh)"
(cd "$dist" && sha256sum --quiet -c SHA256SUMS) || fail "1 SHA256SUMS does not match"
pass "1 SHA256SUMS matches ($(wc -l < "$dist/SHA256SUMS") files)"

wheel=$(ls "$dist"/nbx_code-"$version"-*.whl 2>/dev/null | head -1)
tarball=$(ls "$dist"/nibux-"$version"-*.tar.gz 2>/dev/null | head -1)
[ -n "$wheel" ] && [ -n "$tarball" ] || fail "2 no wheel or tarball of version $version in $dist"
work=$(mktemp -d); trap 'rm -rf "${work:?}"' EXIT
python3 -m venv "$work/venv" || fail "2 venv"
"$work/venv/bin/pip" install -q --no-index "$wheel" || fail "2 pip install --no-index $(basename "$wheel")"
pass "2 installed $(basename "$wheel") offline"

said=$("$work/venv/bin/nibux" --version)
[ "$said" = "nibux $version" ] || fail "3 --version said '$said', Cargo.toml says $version"
pass "3 $said"

tar xzf "$tarball" -C "$work" nibux || fail "4 tarball has no nibux"
cmp -s "$work/nibux" "$work/venv/bin/nibux" || fail "4 the installed binary differs from the tarball's"
pass "4 installed binary = tarball binary ($(sha256sum < "$work/nibux" | cut -c1-16)…)"

"$work/venv/bin/nibux" exec > "$work/usage.txt" 2>&1; code=$?
[ $code -eq 64 ] && grep -q 'usage: nibux exec' "$work/usage.txt" || fail "5 exec without a task: exit $code, $(head -c 200 "$work/usage.txt")"
pass "5 runs: exec without a task refused with the usage (exit 64)"

"$work/venv/bin/pip" uninstall -q -y nbx-code || fail "6 pip uninstall"
[ ! -e "$work/venv/bin/nibux" ] || fail "6 nibux still in the venv after uninstall"
pass "6 uninstalled cleanly"

# 7. what ships says nothing of the machine that built it (review findings R20-1, R20-2)
host=("$HOME" "${CARGO_HOME:-}" "${RUSTUP_HOME:-}" "$root")
leaks() { for h in "${host[@]}"; do [ -n "$h" ] && grep -a -o -F -- "$h" "$1" | head -1; done; }
mkdir -p "$work/wheel" && (cd "$work/wheel" && python3 -m zipfile -e "$wheel" .)
found=$( { leaks "$work/nibux"; find "$work/wheel" -type f | while read -r f; do leaks "$f"; done; } | sort -u | head -5 | tr '\n' ' ')
[ -z "$found" ] || fail "7 build-host paths in what ships: $found"
pass "7 no build-host path in the binary or the wheel"

