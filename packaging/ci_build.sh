#!/bin/bash
# ci_build.sh <target> <python> [manylinux]: one system's packages, as .github/workflows/release.yml builds them on a
# GitHub runner (Linux: inside the manylinux image; macOS and Windows: on the runner, Git Bash on Windows). NOTHING is
# uploaded here.
#   dist/nibux-<version>-<target>.tar.gz   the release binary, with LICENSE, NOTICE and THIRD_PARTY_NOTICES.md
#                                          (Windows: dist/nibux-<version>-<target>.zip, what packaging/install.ps1 takes)
#   dist/nbx_code-<version>-py3-none-<tag>.whl   the wheel carrying the same binary (maturin; on Linux its tag is
#                                          maturin's audit of the binary's glibc symbols against <manylinux>)
#   dist/<file>.sha256                     one per file above
# <version> is the binary's own (`nibux --version`, Cargo's version as the wheel spells it); the wheel's must be the
# same. Then the wheel is installed in a fresh venv (offline, without its dependency neurobrix) and the installed
# `nibux --version` must say it too.
# With NIBUX_MACOS_SIGN=1 (release.yml's macOS builds), the binary is signed with the project's Developer ID and
# notarized right after cargo builds it (packaging/macos_sign.sh: the secrets come from the environment); the
# tar.gz and the wheel carry that signed binary (packaging/wheel_binary.py puts it in the wheel), and the program
# the fresh venv installs must be it, byte for byte, with a valid signature.
set -euo pipefail
target=${1:?usage: ci_build.sh <target> <python> [manylinux]}
python=${2:?usage: ci_build.sh <target> <python> [manylinux]}
compat=${3:-}
fail() { echo "ci_build.sh: $1" >&2; exit 1; }
exe=""; scripts=bin
case $target in *windows*) exe=.exe; scripts=Scripts ;; esac
# a path as the compiler writes it (Windows: C:\…)
native() { if command -v cygpath > /dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

# The toolchain the tests use (ci.yml), installed where the image has none (manylinux, Windows arm64).
toolchain=1.99.1
if ! command -v rustup > /dev/null; then
  if [ -n "$exe" ]; then
    arch=$(uname -m | sed 's/arm64/aarch64/')
    curl -sSf -o rustup-init.exe "https://static.rust-lang.org/rustup/dist/$arch-pc-windows-msvc/rustup-init.exe"
    ./rustup-init.exe -y --profile minimal --default-toolchain none && rm rustup-init.exe
    export PATH="$HOME/.cargo/bin:$PATH"                     # Git Bash: $HOME is the profile
  else
    curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
    export PATH="$HOME/.cargo/bin:$PATH"
  fi
fi
rustup toolchain install "$toolchain" --profile minimal --target "$target"
rustup default "$toolchain"

# The paths compiled into the binary say nothing of the runner (as packaging/build_local.sh does).
cargo_home=${CARGO_HOME:-$HOME/.cargo}; rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
export RUSTFLAGS="--remap-path-prefix=$(native "$PWD")=/nibux --remap-path-prefix=$(native "$cargo_home")=/cargo --remap-path-prefix=$(native "$rustup_home")=/rustup"
cargo build --release --locked -p nibux --target "$target"
built=target/$target/release/nibux$exe
said=$("$built" --version | tr -d '\r')
version=${said#nibux }
mkdir -p dist
signed=""
if [ "${NIBUX_MACOS_SIGN:-}" = 1 ]; then
  bash packaging/macos_sign.sh "$built"
  signed=$(mktemp -d)/nibux                     # kept apart: maturin's own cargo run may write target/ again
  cp "$built" "$signed"
fi
if [ -n "$exe" ]; then
  # Windows: a zip (Python's zipfile, as every runner has it), the four files at its root
  stage=$(mktemp -d)
  cp "target/$target/release/nibux$exe" LICENSE NOTICE THIRD_PARTY_NOTICES.md "$stage/"
  (cd "$stage" && "$python" -m zipfile -c archive.zip "nibux$exe" LICENSE NOTICE THIRD_PARTY_NOTICES.md)
  mv "$stage/archive.zip" "dist/nibux-$version-$target.zip" && rm -rf "${stage:?}"
else
  tar czf "dist/nibux-$version-$target.tar.gz" -C "target/$target/release" "nibux$exe" -C "$PWD" LICENSE NOTICE THIRD_PARTY_NOTICES.md
fi

# The wheel, by maturin (pyproject.toml, bindings "bin"), in a venv of its own: the same cargo build, reused.
"$python" -m venv build-venv
build-venv/$scripts/python -m pip install -q --require-hashes -r packaging/build-requirements.txt
build-venv/$scripts/maturin build --release --target "$target" --out dist ${compat:+--compatibility "$compat"}
wheels=(dist/nbx_code-*.whl)
[ ${#wheels[@]} -eq 1 ] || fail "one wheel expected in dist, found: ${wheels[*]}"
wheel=${wheels[0]}
[ "$(basename "$wheel" | cut -d- -f2)" = "$version" ] || fail "the wheel $(basename "$wheel") is not of version $version ($said)"
[ -z "$signed" ] || "$python" -I packaging/wheel_binary.py "$wheel" "$signed"

# Installed as a person would, offline, in a fresh venv (neurobrix, its dependency, is not fetched: --no-deps).
"$python" -m venv smoke-venv
smoke-venv/$scripts/python -m pip install -q --no-index --no-deps "$wheel"
installed=$("smoke-venv/$scripts/nibux$exe" --version | tr -d '\r')
[ "$installed" = "$said" ] || fail "the installed nibux says '$installed', the build '$said'"
if [ -n "$signed" ]; then
  cmp -s "smoke-venv/$scripts/nibux" "$signed" || fail "the wheel's nibux is not the signed and notarized binary"
  tar xzf "dist/nibux-$version-$target.tar.gz" -C "$(dirname "$signed")" -O nibux | cmp -s - "$signed" \
    || fail "the tar.gz's nibux is not the signed and notarized binary"
  codesign --verify --strict "smoke-venv/$scripts/nibux" || fail "the installed nibux's signature is not valid"
  echo "the tar.gz and the wheel carry the signed and notarized binary"
fi
requires=$(smoke-venv/$scripts/python -c 'import importlib.metadata as m; print(";".join(m.requires("nbx-code") or []))' | tr -d '\r')
[ "$requires" = "neurobrix>=0.7.10" ] || fail "nbx-code requires '$requires', not neurobrix>=0.7.10"
echo "installed $(basename "$wheel") in a fresh venv: $installed; requires $requires"

(cd dist && for f in nibux-*.tar.gz nibux-*.zip *.whl; do
  [ -e "$f" ] || continue
  if command -v sha256sum > /dev/null; then sha256sum "$f"; else shasum -a 256 "$f"; fi > "$f.sha256"
done)
rm -rf build-venv smoke-venv
ls -l dist
