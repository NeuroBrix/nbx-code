#!/bin/bash
# build_meta.sh <dist> [python]: the package `nibux` (packaging/meta: no code, depends on nbx-code at exactly its
# version), built into <dist> beside the nbx-code wheel of the same run, NOTHING uploaded.
#   - its version is read from that wheel's name (maturin's spelling of Cargo's version): never typed twice;
#   - the build backend is setuptools, pinned by hash (packaging/meta-build-requirements.txt), in a venv of its own
#     made in a temporary folder and removed after; <python> is 3.10 or later (default python3).
# Then checked: the wheel says `Requires-Dist: nbx-code==<version>` and nothing else.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
dist=$(cd "${1:?usage: build_meta.sh <dist> [python]}" && pwd)
python=${2:-python3}
fail() { echo "build_meta.sh: $1" >&2; exit 1; }

wheels=("$dist"/nbx_code-*.whl)
[ -e "${wheels[0]}" ] || fail "no nbx_code wheel in $dist: build it first"
version=$(basename "${wheels[0]}" | cut -d- -f2)
for w in "${wheels[@]}"; do
  [ "$(basename "$w" | cut -d- -f2)" = "$version" ] || fail "wheels of two versions in $dist: $(basename "${wheels[0]}"), $(basename "$w")"
done

work=$(mktemp -d); trap 'rm -rf "${work:?}"' EXIT
mkdir "$work/src"
sed "s/@VERSION@/$version/g" "$root/packaging/meta/pyproject.toml.in" > "$work/src/pyproject.toml"
cp "$root/LICENSE" "$root/NOTICE" "$work/src/"
# its page on PyPI: what this package is, then nbx-code's own page (packaging/PYPI.md, its title left out)
{ cat "$root/packaging/meta/README.md"; echo; sed 1d "$root/packaging/PYPI.md"; } > "$work/src/README.md"

"$python" -m venv "$work/venv"
bin=$work/venv/bin; [ -d "$bin" ] || bin=$work/venv/Scripts                # Windows
"$bin/python" -m pip install -q --require-hashes -r "$root/packaging/meta-build-requirements.txt"
"$bin/python" -m pip wheel -q --no-deps --no-build-isolation -w "$dist" "$work/src"

meta="$dist/nibux-$version-py3-none-any.whl"
[ -f "$meta" ] || fail "no $(basename "$meta") was built"
requires=$("$bin/python" -c 'import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
name = next(n for n in z.namelist() if n.endswith(".dist-info/METADATA"))
print(";".join(l.split(":", 1)[1].strip() for l in z.read(name).decode().splitlines() if l.startswith("Requires-Dist:")))' "$meta")
[ "$requires" = "nbx-code==$version" ] || fail "$(basename "$meta") requires '$requires', not nbx-code==$version"
echo "built $(basename "$meta"): requires nbx-code==$version"
