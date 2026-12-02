#!/bin/sh
# release_notes.sh <tag>: the notes of a release, printed: the body of CHANGELOG.md's section `## <version> (<date>)`.
# Refused (exit 1, said why) when the tag is not `v` + Cargo's version (workspace.package), when the section is missing
# or empty, or when it is still marked `(unreleased)`: a release is tagged from a dated section only.
# .github/workflows/release.yml runs it before it attaches the files to the tag's draft release.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tag=${1:?usage: release_notes.sh <tag>}
fail() { echo "release_notes.sh: $1" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$version" ] || fail "no version in $root/Cargo.toml"
[ "$tag" = "v$version" ] || fail "the tag $tag is not v$version, Cargo's version"

# the header line whose second word is exactly the version (0.1.0-rc.1 never stands for 0.1.0)
header=$(awk -v v="$version" '$1 == "##" && $2 == v { print; exit }' "$root/CHANGELOG.md")
[ -n "$header" ] || fail "CHANGELOG.md has no section '## $version (<date>)'"
case $header in *"(unreleased)"*) fail "CHANGELOG.md's section for $version is still marked (unreleased): date it first" ;; esac

# its body: up to the next section, without the blank lines around it
body=$(awk -v v="$version" '$1 == "##" { inside = ($2 == v); next } inside' "$root/CHANGELOG.md" \
       | sed -e '/./,$!d' | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')
[ -n "$body" ] || fail "CHANGELOG.md's section for $version is empty"
printf '%s\n' "$body"
