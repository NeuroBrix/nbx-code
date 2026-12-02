#!/bin/sh
# pypi_release.sh <nbx-code|nibux>: in release.yml's PyPI jobs, dispatched on a tag: the wheels of that package from
# the tag's published GitHub release, into dist/ for the upload. All seven of the release are checked first
# (packaging/pypi_files.sh: each matching its .sha256); only the named package's are put in dist/.
set -eu
package=${1:?usage: pypi_release.sh <nbx-code|nibux>}
case "${GITHUB_REF:-}" in refs/tags/v*) ;; *) echo "publish from a tag: dispatch this on the tag, not ${GITHUB_REF:-}" >&2; exit 1 ;; esac
gh release download "$GITHUB_REF_NAME" --repo "$GITHUB_REPOSITORY" --dir release --pattern '*.whl' --pattern '*.whl.sha256'
mkdir dist
sh packaging/pypi_files.sh release "$GITHUB_REF_NAME" "$package" > wheels
[ -s wheels ] || { echo "pypi_release.sh: no $package wheel in the release" >&2; exit 1; }
xargs -I{} cp {} dist/ < wheels
ls -l dist
