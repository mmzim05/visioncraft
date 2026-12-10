#!/usr/bin/env bash
set -euo pipefail
# Write SHA256SUMS.txt for every file in a release folder and sign it with
# minisign.
#
# Usage: UPDATE_SIGNING_KEY="<contents of update.key>" \
#          scripts/sign-release.sh <dir>
#
# Used by .github/workflows/release.yaml (issue #32). The key comes from the
# CI secret and only ever exists in a temporary file that is removed on exit.

main() {
  local dir="${1:?usage: sign-release.sh <dir>}"
  : "${UPDATE_SIGNING_KEY:?is not set: refusing an unsigned release}"

  umask 077
  local key_file
  key_file="$(mktemp)"
  # The path is put into the trap now: a local variable is gone by exit.
  trap "rm -f '$key_file'" EXIT
  printf '%s\n' "$UPDATE_SIGNING_KEY" > "$key_file"

  cd "$dir"
  rm -f SHA256SUMS.txt SHA256SUMS.txt.minisig
  sha256sum -- * > SHA256SUMS.txt
  # -H signs a hash of the file; the updater accepts only that format.
  minisign -S -H -s "$key_file" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig
}

main "$@"
