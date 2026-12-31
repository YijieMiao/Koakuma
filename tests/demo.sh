#!/usr/bin/env bash
# Exercise a complete export in a disposable Git repository with no remote.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $# -gt 1 || ( $# -eq 1 && ${1:-} != --keep ) ]]; then
  echo "Usage: bash tests/demo.sh [--keep]" >&2
  exit 2
fi
bin=${KOAKUMA_BIN:-"$PWD/target/release/koakuma"}
if [[ -z ${KOAKUMA_BIN:-} ]]; then
  if [[ -f "$PWD/koakuma.exe" ]]; then bin="$PWD/koakuma.exe"
  elif [[ -f "$PWD/koakuma" ]]; then bin="$PWD/koakuma"
  fi
fi
python=python3
if [[ ${OS:-} == Windows_NT ]]; then python=python; fi
if [[ $bin != /* ]]; then
  bin="$PWD/$bin"
fi
if [[ ! -x $bin ]]; then
  echo "Build Koakuma with cargo build --locked --release or set KOAKUMA_BIN to its path." >&2
  exit 1
fi

unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_COMMON_DIR
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
work=$(mktemp -d "${TMPDIR:-/tmp}/koakuma-demo.XXXXXXXX")
work=$(cd "$work" && pwd -P)
if [[ ${1:-} == --keep ]]; then
  echo "Keeping demo files in $work"
else
  trap 'rm -rf -- "${work:?}"' EXIT
fi

# Copy only the example inputs, even if someone has built it in place.
mkdir -p "$work/source/Doubling"
cp examples/standalone/{.gitignore,LICENSE,lean-toolchain,lakefile.toml,lake-manifest.json} "$work/source/"
cp examples/standalone/Doubling/*.lean "$work/source/Doubling/"
cd "$work"
(
  cd source
  git init -q --template= --object-format=sha1
  git add .
  export GIT_AUTHOR_NAME=Demo GIT_COMMITTER_NAME=Demo
  export GIT_AUTHOR_EMAIL=demo@example.org GIT_COMMITTER_EMAIL=demo@example.org
  export GIT_AUTHOR_DATE=2000-01-01T00:00:00Z GIT_COMMITTER_DATE=2000-01-01T00:00:00Z
  git -c commit.gpgSign=false -c core.hooksPath=/dev/null commit -qm "Build the standalone example"
  lake build --wfail
)

"$bin" select --repo source --name Doubling --paper "Doubling natural numbers" \
  --url https://example.org/doubling --theorem Doubling.twice_add \
  --test Doubling.Check -o selection.toml
"$bin" export selection.toml --repo source --reports reports -o snapshot
"$bin" verify snapshot
cmp reports/graph.json snapshot/provenance/dependency-graph.json
for module in Base Add Check; do
  cmp "source/Doubling/$module.lean" "snapshot/Doubling/$module.lean"
done
test ! -e snapshot/Doubling/Zero.lean
test ! -e snapshot/.lake

# The rebuild must work after the source checkout has moved.
mv source original
if ! "$bin" verify snapshot --run; then
  cat snapshot/.lake/paper/verify.log >&2
  exit 1
fi
"$bin" verify snapshot --no-build
"$bin" verify snapshot --against snapshot
# Reject modified input before accepting a previously successful run.
printf '\n-- unexpected change\n' >> snapshot/Doubling/Add.lean
if "$bin" verify snapshot --against snapshot > rejected.log 2>&1; then
  echo "Unexpectedly accepted a changed proof" >&2
  exit 1
fi
grep -Fq "changed file Doubling/Add.lean" rejected.log
cp original/Doubling/Add.lean snapshot/Doubling/Add.lean
"$bin" verify snapshot
"$python" - <<'PY'
import json
from pathlib import Path

graph = json.loads(Path("reports/graph.json").read_bytes())
if set(graph["paths"]) != {"Doubling.Add", "Doubling.Base", "Doubling.Check"}:
    raise SystemExit("Unexpected module selection")
if graph["parents"]["Doubling.Base"] != "Doubling.Add":
    raise SystemExit("Missing import from Doubling.Add to Doubling.Base")
report = json.loads(Path("snapshot/.lake/paper/verification.json").read_bytes())
passed = {row["step"] for row in report["checks"] if row["status"] == "passed"}
if report["status"] != "passed" or not {"tests", "compare", "targets"} <= passed:
    raise SystemExit("Missing successful tests, comparison or theorem check")
print(f"Demo passed with {len(graph['paths'])} modules and {len(passed)} verification steps.")
PY
