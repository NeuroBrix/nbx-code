#!/bin/sh
# release_notes.sh <tag>: the notes of a release, printed: the body of CHANGELOG.md's section `## <release> (<date>)`.
# The tag is `v` + the version as the wheel and `nibux --version` spell it (PEP 440: Cargo's 0.1.0-rc.1 is 0.1.0rc1).
# A release (0.1.0) is tagged from a dated section only. A prerelease (0.1.0a1, 0.1.0b1, 0.1.0rc1) comes before its
# release: it takes that release's section, dated or still `(unreleased)`, which must name it (its line, with its
# date). A development version (0.1.0.dev0) is not tagged. Refused otherwise: exit 1, said why.
# .github/workflows/release.yml runs it before it attaches the files to the tag's draft release.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tag=${1:?usage: release_notes.sh <tag>}
fail() { echo "release_notes.sh: $1" >&2; exit 1; }

cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$cargo" ] || fail "no version in $root/Cargo.toml"
release=${cargo%%-*}
case $cargo in
  "$release")       spelled=$cargo; pre="" ;;
  "$release"-dev*)  fail "Cargo's version $cargo is a development version: it is not tagged" ;;
  "$release"-a.*|"$release"-b.*|"$release"-rc.*)
                    pre=$(printf '%s' "${cargo#"$release"-}" | tr -d .); spelled=$release$pre ;;
  *)                fail "Cargo's version $cargo is neither a release X.Y.Z nor a prerelease of it (-a.N, -b.N, -rc.N)" ;;
esac
[ "$tag" = "v$spelled" ] || fail "the tag $tag is not v$spelled, Cargo's version $cargo as the wheel spells it"

# the header line whose second word is exactly the release (0.1.0rc1 never stands for 0.1.0)
header=$(awk -v v="$release" '$1 == "##" && $2 == v { print; exit }' "$root/CHANGELOG.md")
[ -n "$header" ] || fail "CHANGELOG.md has no section '## $release (<date>)'"
case $header in
  *"(unreleased)"*) [ -n "$pre" ] || fail "CHANGELOG.md's section for $release is still marked (unreleased): date it first" ;;
esac

# its body: up to the next section, without the blank lines around it
body=$(awk -v v="$release" '$1 == "##" { inside = ($2 == v); next } inside' "$root/CHANGELOG.md" \
       | sed -e '/./,$!d' | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')
[ -n "$body" ] || fail "CHANGELOG.md's section for $release is empty"
if [ -n "$pre" ]; then
  # named as a word: 0.1.0rc1 is not named by 0.1.0rc10
  words=$(printf '%s' "$spelled" | sed 's/\./\\./g')
  printf '%s\n' "$body" | grep -Eq "(^|[^0-9A-Za-z.])$words([^0-9A-Za-z]|\$)" \
    || fail "CHANGELOG.md's section for $release does not name the prerelease $spelled: add its line, with its date"
fi
printf '%s\n' "$body"
