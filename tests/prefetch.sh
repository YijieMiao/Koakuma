#!/usr/bin/env bash
# Use a synthetic locked project and a local stand-in for the cache command.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${KOAKUMA_BIN:-"$PWD/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_COMMON_DIR
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
work=$(mktemp -d)
work=$(cd "$work" && pwd -P)
trap 'rm -rf -- "${work:?}"' EXIT
cd "$work"
mkdir -p provider source/Example fake
commit_fixture() {
  git add .
  git -c user.name=Demo -c user.email=demo@example.org -c commit.gpgSign=false \
    -c core.hooksPath=/dev/null commit -qm fixture
}
url=https://github.com/leanprover-community/mathlib4.git
(
  cd provider
  git init -q --template= --object-format=sha1
  echo fixture > README
  commit_fixture
  git config remote.origin.url "$url"
)
pin=$(git -C provider rev-parse HEAD)
(
  cd source
  git init -q --template= --object-format=sha1
  echo 'leanprover/lean4:v4.36.0' > lean-toolchain
  echo fixture > LICENSE
  printf 'module\npublic import Mathlib.Data.Nat.Basic\n' > Example/Topic.lean
  printf 'module\nimport Init\n' > Example/Core.lean
  cat > lakefile.toml <<'TOML'
name = "Example"
[[lean_lib]]
name = "Example"
TOML
  commit_fixture
  cat >> lakefile.toml <<TOML
[[require]]
name = "mathlib"
git = "$url"
rev = "$pin"
TOML
  cat > lake-manifest.json <<JSON
{"packages":[{"type":"git","name":"mathlib","url":"$url","rev":"$pin"}]}
JSON
  commit_fixture
)

for entry in Topic Core; do
  rev=HEAD
  if [[ $entry == Core ]]; then rev=HEAD^; fi
  cat > spec.toml <<TOML
name = "Example"
paper = "Cache fixture"
status = "partial"
url = "https://example.org/Example"
revision = "$(git -C source rev-parse "$rev")"
portable = true
entry = "Example.$entry"
roots = ["Example.$entry"]
TOML
  "$bin" export spec.toml --repo source -o "$entry"
done

# Planning and the empty plan work with no executable search path.
PATH="$work/fake" "$bin" prefetch Topic > plan.json
PATH="$work/fake" "$bin" prefetch Core --fetch > skipped.json
test ! -e Topic/.lake
test ! -e Core/.lake
cat > fake/lake <<'SH'
#!/bin/sh
set -eu
test "$#" -eq 4
test "$*" = "exe cache get Mathlib.Data.Nat.Basic"
test "$MATHLIB_NO_CACHE_ON_UPDATE" = 1
echo "simulated cache request"
echo called >> ../calls
if [ -n "${FAIL_REQUEST:-}" ]; then exit 42; fi
if [ -n "${NO_CHECKOUT:-}" ]; then exit 0; fi
mkdir -p .lake/packages
cp -R ../provider .lake/packages/mathlib
SH
chmod +x fake/lake
export PATH="$work/fake:$PATH"
if FAIL_REQUEST=1 "$bin" prefetch Topic --fetch; then exit 1; fi
if NO_CHECKOUT=1 "$bin" prefetch Topic --fetch; then exit 1; fi
"$bin" prefetch Topic --fetch > result.json
python3 - "$pin" <<'PY'
import json
from pathlib import Path
import sys

plan, skipped, result = [json.loads(Path(p + ".json").read_bytes()) for p in ("plan", "skipped", "result")]
assert plan["status"] == "planned" and plan["modules"] == ["Mathlib.Data.Nat.Basic"]
assert plan["mathlib_revision"] == sys.argv[1] and plan["module_count"] == 1
assert skipped["status"] == "skipped" and skipped["modules"] == [] and skipped["mathlib_revision"] is None
assert result == dict(plan, status="command_succeeded")
PY
test ! -e Topic/.lake/paper/verification.json
echo changed >> Topic/.lake/packages/mathlib/README
if "$bin" prefetch Topic --fetch; then exit 1; fi
test "$(wc -l < calls)" -eq 3
echo changed >> Topic/Example/Topic.lean
if "$bin" prefetch Topic; then exit 1; fi
