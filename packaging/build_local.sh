#!/bin/bash
# build_local.sh [maturin]: the packages of this machine, built locally, NOTHING uploaded (design page §33).
#   dist/nibux-<version>-<target>.tar.gz   the release binary (cargo build --release --locked), stripped by the profile,
#                                          with LICENSE, NOTICE and THIRD_PARTY_NOTICES.md (the crates' notices, §34)
#   dist/nbx_code-<version>-py3-none-<tag>.whl   the pip wheel carrying the same binary (maturin, bindings "bin")
#   dist/nibux-<version>-py3-none-any.whl  the package `nibux`: no code, depends on nbx-code==<version> (build_meta.sh)
#   dist/SHA256SUMS   one line per file above
# <version> is Cargo's, as the wheel spells it (PEP 440: Cargo's 0.1.0-dev0 is 0.1.0.dev0); `nibux --version` says
# the same, and the build stops when they differ. The wheel's tag is maturin's audit of the binary (the glibc symbols
# it needs), never a tag written by hand. The Python of maturin's venv (or $PYTHON, 3.10 or later) builds the package
# nibux. `packaging/install_test.sh` then installs them in a clean venv. A macOS build runs the same script on a macOS
# machine.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd); cd "$root"
maturin=${1:-${MATURIN:-maturin}}
command -v "$maturin" > /dev/null || { echo "build_local.sh: maturin not found (pip install maturin==1.16.0 in a build venv, then pass its path)" >&2; exit 64; }
maturin=$(command -v "$maturin")
python=${PYTHON:-$(dirname "$maturin")/python}
[ -x "$python" ] || python=python3
target=$(rustc -vV | sed -n 's/^host: //p')
cargo_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist=$root/dist
rm -rf "${dist:?}"; mkdir -p "$dist"

# What ships says nothing of this machine: the committed tree is built from a neutral folder (the
# wheel's SBOM records the crates' source paths), and the paths compiled into the binary are remapped.
build=${NIBUX_BUILD_DIR:-/tmp/nibux-build}/nibux-$cargo_version
rm -rf "${build:?}"; mkdir -p "$build"
git archive HEAD | tar -x -C "$build"
echo "building $(git rev-parse --short HEAD) (the last commit: uncommitted changes are not in the packages) in $build"
cargo_home=${CARGO_HOME:-$HOME/.cargo}; rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
export RUSTFLAGS="--remap-path-prefix=$build=/nibux --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup"
export CARGO_TARGET_DIR=$build/target
cd "$build"

cargo build --release --locked -p nibux
said=$("$CARGO_TARGET_DIR/release/nibux" --version)
version=${said#nibux }
"$maturin" build --release --out "$dist"
wheel=$(ls "$dist"/nbx_code-*.whl)
[ "$(basename "$wheel" | cut -d- -f2)" = "$version" ] || {
  echo "build_local.sh: the binary says '$said' (Cargo.toml: $cargo_version), the wheel is $(basename "$wheel")" >&2; exit 1; }
tar czf "$dist/nibux-$version-$target.tar.gz" -C "$CARGO_TARGET_DIR/release" nibux -C "$build" LICENSE NOTICE THIRD_PARTY_NOTICES.md
packaging/build_meta.sh "$dist" "$python"

(cd "$dist" && sha256sum -- *.tar.gz *.whl > SHA256SUMS)
echo "built in $dist:"; cat "$dist/SHA256SUMS"
