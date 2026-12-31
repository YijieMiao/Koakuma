#!/usr/bin/env bash
# CI entry point for a trusted fresh checkout on a caller-provided runner.
set -euo pipefail
cd "$(dirname "$0")/.."
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT LAKE_PACKAGES_DIR ELAN_TOOLCHAIN
test ! -e .lake && test ! -e external/differential-geometry/.lake || { echo "Need a fresh checkout"; exit 2; }
python=python3
if [[ ${OS:-} == Windows_NT ]]; then python=python; fi
"$python" -B scripts/check_snapshot.py inventory
lake exe cache get
exec bash scripts/verify.sh
