#!/usr/bin/env bash
set -euo pipefail

# Fail when a core crate depends, directly or not, on a window, UI or GPU crate.
# The rule is in CLAUDE.md: shared crates never import egui, windowing or GPU code.

readonly CORE_CRATES=(tool-api driver-api visioncore studio-core)
readonly FORBIDDEN='^(egui|eframe|egui_tiles|egui-snarl|egui_extras|winit|wgpu|vision-gpu) '

main() {
  local failed=0
  local crate found
  for crate in "${CORE_CRATES[@]}"; do
    found="$(cargo tree -p "$crate" -e normal --prefix none \
      | sort -u | grep -E "$FORBIDDEN" || true)"
    if [[ -n "$found" ]]; then
      echo "Error: core crate $crate depends on:" >&2
      echo "$found" >&2
      failed=1
    fi
  done
  exit "$failed"
}

main "$@"
