#!/bin/sh
# pypi_files.sh <dir> <tag> [nbx-code|nibux]: the wheels PyPI is given, checked: <dir> holds the files of the tag's GitHub release (the
# ones built, installed and tested by the tag's run of .github/workflows/release.yml), and what goes to PyPI is
# exactly its seven wheels of the tag's version: nbx-code for Linux x86_64 and aarch64 (manylinux), macOS x86_64 and
# arm64, Windows x86_64 and arm64, and nibux (no code). Each must match the SHA-256 published beside it, whose one
# line names that wheel (`<sha256>  <name>`, or `<sha256> *<name>` as written on Windows). Prints their
# paths, one a line; refused (exit 1, said why) when one is missing, changed, of another version or not one of these.
# With a package named, only its wheels are printed (PyPI's publisher of each package is its own job), after the same
# check of all seven. release.yml's two PyPI jobs run it: the same files, checked the same way, whatever uploads them.
set -eu
dir=${1:?usage: pypi_files.sh <dir> <tag> [nbx-code|nibux]}
tag=${2:?usage: pypi_files.sh <dir> <tag> [nbx-code|nibux]}
package=${3:-}
fail() { echo "pypi_files.sh: $1" >&2; exit 1; }
[ -d "$dir" ] || fail "no folder $dir"
version=${tag#v}
[ "$version" != "$tag" ] || fail "the tag $tag does not start with v"
case $package in
  "") only='*' ;;
  nbx-code) only='nbx_code-*' ;;
  nibux) only='nibux-*' ;;
  *) fail "$package is not a package of the release (nbx-code or nibux)" ;;
esac

# each wheel, one of the seven
wanted='manylinux_2_28_x86_64 manylinux_2_28_aarch64 macosx_*_x86_64 macosx_*_arm64 win_amd64 win_arm64'
found=0
for wheel in "$dir"/*.whl; do
  [ -e "$wheel" ] || break
  name=$(basename "$wheel")
  [ "$(echo "$name" | cut -d- -f2)" = "$version" ] || fail "$name is not of version $version (the tag $tag)"
  case $name in
    "nibux-$version-py3-none-any.whl") ;;
    "nbx_code-$version-py3-none-"*.whl)
      platform=${name#"nbx_code-$version-py3-none-"}; platform=${platform%.whl}; known=""
      for w in $wanted; do
        # shellcheck disable=SC2254   # $w is a pattern on purpose (macosx_*_arm64)
        case $platform in $w) known=$w ;; esac
      done
      [ -n "$known" ] || fail "$name: not a wheel of the release (platform $platform)" ;;
    *) fail "$name: not a wheel of the release" ;;
  esac
  [ -f "$wheel.sha256" ] || fail "$name has no $name.sha256 beside it: its SHA-256 cannot be checked"
  [ "$(wc -l < "$wheel.sha256" | tr -d " ")" = 1 ] && grep -qxE "[0-9a-f]{64} [ *]$(echo "$name" | sed 's/\./\\./g')" "$wheel.sha256" \
    || fail "$name.sha256 is not one line naming $name: it would check another file"
  (cd "$dir" && sha256sum -c --status "$name.sha256") || fail "$name does not match its $name.sha256: refused"
  found=$((found + 1))
done

# the seven, each once
for w in $wanted; do
  set -- "$dir"/nbx_code-"$version"-py3-none-$w.whl
  [ -e "$1" ] || fail "no nbx_code wheel for $w of version $version in $dir"
  [ $# = 1 ] || fail "two nbx_code wheels for $w in $dir"
done
[ -e "$dir/nibux-$version-py3-none-any.whl" ] || fail "no nibux-$version-py3-none-any.whl in $dir"
[ "$found" = 7 ] || fail "$found wheels in $dir, not the release's 7"
for wheel in "$dir"/$only.whl; do echo "$wheel"; done
