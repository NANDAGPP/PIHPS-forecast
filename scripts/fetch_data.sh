#!/usr/bin/env bash
# Downloads the raw PIHPS snapshot described in docs/data.md into data/raw/pihps (or the
# folder given as the first argument) and verifies it. Needs git; contacts only GitHub,
# never the PIHPS site.
set -euo pipefail

readonly REPOSITORY="https://github.com/BiooDev-bot/DetektifPangan.git"
readonly COMMIT="77efc2010613f97159418d7f2f1998c59097ded1"
readonly FOLDER="data/raw/pihps/pt1"
readonly EXPECTED_SHA256="34d01fcd451836bce63a2f4d98b05a2596746a030e41d4c39fd427659838e656"

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${1:-$root/data/raw/pihps}"

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

# One hash for the whole folder: the hash of the sorted list of file hashes.
folder_sha256() {
    (
        cd "$1"
        export LC_ALL=C
        find . -type f -name '*.json.gz' | sort | while IFS= read -r file; do
            sha256 "$file"
        done | sha256 | cut -d ' ' -f 1
    )
}

if [[ -e "$target" ]]; then
    if [[ "$(folder_sha256 "$target")" == "$EXPECTED_SHA256" ]]; then
        echo "$target is already complete"
        exit 0
    fi
    echo "error: $target exists but is not the expected snapshot; move it away first" >&2
    exit 1
fi

mkdir -p "$(dirname "$target")"
# Next to the target, so the final move is a rename and never leaves a partial folder.
download="$(mktemp -d "$(dirname "$target")/.download.XXXXXX")"
trap 'rm -rf "$download"' EXIT

# Fetches only the one commit, and only the files in the one folder.
git init --quiet "$download"
git -C "$download" remote add origin "$REPOSITORY"
git -C "$download" sparse-checkout set "$FOLDER"
git -C "$download" fetch --quiet --depth 1 --filter=blob:none origin "$COMMIT"
git -C "$download" -c advice.detachedHead=false checkout --quiet FETCH_HEAD

actual="$(folder_sha256 "$download/$FOLDER")"
if [[ "$actual" != "$EXPECTED_SHA256" ]]; then
    echo "error: checksum mismatch: expected $EXPECTED_SHA256, got $actual" >&2
    exit 1
fi
mv "$download/$FOLDER" "$target"
echo "wrote $target"
