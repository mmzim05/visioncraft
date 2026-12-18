#!/usr/bin/env bash
set -euo pipefail
# Keep the cargo target folder from filling the disk (issue #123).
#
# Every rebuild and every killed link leaves another hashed copy of a test binary in
# target/debug/deps. This deletes the big files there (over 20 MB) and any temporary link files
# that were not touched for 20 minutes, and the incremental cache when it passes 5 GB. Cargo
# rebuilds what it needs, so it is safe, only slower for the next build.
#
# Usage: scripts/prune-target.sh [target-dir]   (default: cargo's target directory)
# Run it after every full test run and before each commit. Never run it while a build is running.

main() {
  local root
  root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  local target="${1:-${CARGO_TARGET_DIR:-$root/target}}"
  local debug="$target/debug"
  [[ -d "$debug" ]] || { echo "no $debug: nothing to prune"; return 0; }
  if pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null; then
    echo "a build is running: not pruning" >&2
    return 1
  fi
  local before after
  before="$(du -sm "$debug" | cut -f1)"
  if [[ -d "$debug/deps" ]]; then
    find "$debug/deps" -type f -size +20M -mmin +20 -delete
    find "$debug/deps" -type f -name '*.tmp*' -mmin +20 -delete
  fi
  if [[ -d "$debug/incremental" ]]; then
    local incremental
    incremental="$(du -sm "$debug/incremental" | cut -f1)"
    if ((incremental > 5120)); then
      rm -rf "$debug/incremental"
    fi
  fi
  after="$(du -sm "$debug" | cut -f1)"
  echo "target/debug: ${before} MB -> ${after} MB"
}

main "$@"
