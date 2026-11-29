#!/usr/bin/env bash
# Build the GitHub Release description from RELEASE_NOTES.md and the artifacts
# that were actually produced by the build matrix. Printed to stdout so the
# workflow can redirect it into a file used by `body_path`.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
notes_file="$root/RELEASE_NOTES.md"

version="$(grep '^version' "$root/Cargo.toml" | head -1 | sed 's/.*"\(.*\)".*/\1/')"
tag="${RELEASE_TAG:-v$version}"
version_number="${tag#v}"

printf '# Arang %s\n\n' "$tag"

if [[ -f "$notes_file" ]]; then
    section="$(awk -v wanted="$version_number" '
        /^## / { active = (substr($0, 4) == wanted); next }
        active { print }
    ' "$notes_file" | sed -e '/./,$!d' -e :a -e '/^\n*$/{$d;N;ba' -e '}')"
    if [[ -n "$section" ]]; then
        printf '%s\n\n' "$section"
    else
        printf 'Rilis %s.\n\n' "$tag"
    fi
else
    printf 'Rilis %s.\n\n' "$tag"
fi

printf '## Aset hasil build\n\n'
if compgen -G 'dist/*' >/dev/null; then
    for asset in dist/*; do
        name="$(basename "$asset")"
        [[ "$name" == "SHA256SUMS.txt" ]] && continue
        printf -- '- `%s`\n' "$name"
    done
else
    printf -- '- Tidak ada aset yang ditemukan di `dist/`.\n'
fi

printf '\nChecksum SHA-256 tersedia di `SHA256SUMS.txt`.\n'
printf 'Pengguna dapat memasang pembaruan dengan `ar --update`.\n'
