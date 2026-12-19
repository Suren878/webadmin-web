#!/usr/bin/env bash
# Makes a release of WebAdmin: an annotated tag vMAJOR.MINOR.PATCH on the current commit, whose
# message is the release's notes. Every admin that follows this repository's releases (the
# default) sees it within a day, with the notes and the button «Обновить до vX.Y.Z».
#
#   deploy/release.sh 1.3.0          # the notes: the commits since the last release, to edit
#   deploy/release.sh 1.3.0 -m "…"   # the notes given
#   git push origin v1.3.0           # then publish it (the script does not push)
set -euo pipefail

version="${1:-}"
version="${version#v}"
if ! [[ "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
	echo "usage: $0 MAJOR.MINOR.PATCH [-m notes]" >&2
	exit 2
fi
shift
tag="v$version"

if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
	echo "the folder has uncommitted changes: a release is of a commit" >&2
	exit 1
fi
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
	echo "$tag exists already" >&2
	exit 1
fi
# the releases so far, the newest first by their numbers
last="$(git tag -l 'v*' | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sed 's/^v//' | sort -t. -k1,1nr -k2,2nr -k3,3nr | head -n1 || true)"
if [ -n "$last" ]; then
	newer="$(printf '%s\n%s\n' "$last" "$version" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n1)"
	if [ "$newer" != "$version" ] || [ "$last" = "$version" ]; then
		echo "$tag is not after the last release v$last: the admins would not be offered it" >&2
		exit 1
	fi
fi

if [ "${1:-}" = -m ]; then
	git tag -a "$tag" -m "${2:?notes after -m}"
else
	notes="$(mktemp)"
	trap 'rm -f "$notes"' EXIT
	{
		echo "WebAdmin $tag"
		echo
		git log --no-merges --format='- %s' ${last:+"v$last..HEAD"}
		echo
		echo "# The admins see this text as the notes of $tag. Lines starting with # are left out."
	} >"$notes"
	git tag -a "$tag" -F "$notes" --edit --cleanup=strip
fi
echo "made $tag at $(git rev-parse --short HEAD). Publish it: git push origin $tag"
