#!/usr/bin/env bash
# Runs cargo test with the Vulkan loader limited to the software driver (lavapipe).
#
# The tests that open a GPU all ask for the software adapter, but the Vulkan loader still loads
# every Mesa driver it finds (radeon, intel, nouveau). Those share one LLVM, and loading them on
# several test threads at once crashes the test binary with SIGSEGV (studio `run` and the runtime
# tests, about three runs in four on a machine with many cores; 0 in 12 with this limit).
# Usage: scripts/test.sh [cargo test arguments]
set -euo pipefail
export VK_LOADER_DRIVERS_SELECT='*lvp*'
exec cargo test "$@"
