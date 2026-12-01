#!/bin/bash
# build_local.sh [maturin]: the packages of this machine, built locally, NOTHING uploaded (design page §33).
#   dist/nibux-<version>-<target>.tar.gz   the release binary (cargo build --release --locked), stripped by the profile,
#                                          with LICENSE, NOTICE and THIRD_PARTY_NOTICES.md (the crates' notices, §34)
#   dist/nbx_code-<version>-py3-none-<tag>.whl   the pip wheel carrying the same binary (maturin, bindings "bin")
#   dist/SHA256SUMS   one line per file above
# The wheel's tag is maturin's audit of the binary (the glibc symbols it needs), never a tag written by hand.
# `packaging/install_test.sh` then installs them in a clean venv. A macOS build runs the same script on a macOS machine.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd); cd "$root"
maturin=${1:-${MATURIN:-maturin}}
command -v "$maturin" > /dev/null || { echo "build_local.sh: maturin not found (pip install maturin==1.16.0 in a build venv, then pass its path)" >&2; exit 64; }
target=$(rustc -vV | sed -n 's/^host: //p')
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist=$root/dist
rm -rf "${dist:?}"; mkdir -p "$dist"

# What ships says nothing of this machine (review findings R20-1, R20-2): the committed tree is built from a neutral folder (the
# wheel's SBOM records the crates' source paths), and the paths compiled into the binary are remapped.
build=${NIBUX_BUILD_DIR:-/tmp/nibux-build}/nibux-$version
rm -rf "${build:?}"; mkdir -p "$build"
git archive HEAD | tar -x -C "$build"
echo "building $(git rev-parse --short HEAD) (the last commit: uncommitted changes are not in the packages) in $build"
cargo_home=${CARGO_HOME:-$HOME/.cargo}; rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
export RUSTFLAGS="--remap-path-prefix=$build=/nibux --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup"
export CARGO_TARGET_DIR=$build/target
cd "$build"

cargo build --release --locked -p nibux
said=$("$CARGO_TARGET_DIR/release/nibux" --version)
[ "$said" = "nibux $version" ] || { echo "build_local.sh: the binary says '$said', Cargo.toml says $version" >&2; exit 1; }
tar czf "$dist/nibux-$version-$target.tar.gz" -C "$CARGO_TARGET_DIR/release" nibux -C "$build" LICENSE NOTICE THIRD_PARTY_NOTICES.md

"$maturin" build --release --out "$dist"

(cd "$dist" && sha256sum -- *.tar.gz *.whl > SHA256SUMS)
echo "built in $dist:"; cat "$dist/SHA256SUMS"
