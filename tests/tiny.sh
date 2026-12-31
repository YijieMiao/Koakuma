#!/usr/bin/env bash
# Compile both a pinned project and an export from scratch. Only Lean core is needed.
set -euo pipefail
cd "$(dirname "$0")/.."
tool="$PWD"
bin=${KOAKUMA_BIN:-"$tool/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
work=$(mktemp -d)
echo "Test artifacts in $work"
cd "$work"
mkdir -p src/LeanGeometry src/test/{LeanGeometryTests,independent}
cd src
echo 'leanprover/lean4:v4.36.0' > lean-toolchain
echo 'Test' > LICENSE
echo '.lake/' > .gitignore
cat > lakefile.toml <<'TOML'
name = "LeanGeometry"
testDriver = "LeanGeometryTests"
require = []
[leanOptions]
autoImplicit = false
[[lean_lib]]
name = "LeanGeometry"
globs = ["LeanGeometry.*"]
[[lean_lib]]
name = "LeanGeometryTests"
srcDir = "test"
TOML
printf 'module\npublic import LeanGeometry.Topic\n' > LeanGeometry.lean
printf 'module\npublic theorem tiny : 1 + 1 = 2 := rfl\n' > LeanGeometry/Topic.lean
printf 'module\npublic theorem unrelated : True := True.intro\n' > LeanGeometry/Unused.lean
printf 'module\nimport LeanGeometryTests.Topic\n' > test/LeanGeometryTests.lean
printf 'module\nimport LeanGeometry.Topic\nexample : 1 + 1 = 2 := tiny\n' > test/LeanGeometryTests/Topic.lean
printf 'import LeanGeometry\nexample : 1 + 1 = 2 := tiny\n' > test/independent/T.lean
lake build --wfail LeanGeometry LeanGeometryTests
git init -q
git add .
git -c user.name=Test -c user.email=example@example.org -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm fixture
cat > ../spec.toml <<TOML
name="Tiny"
paper="Synthetic test"
status="partial"
url="https://example.org/Tiny"
revision="$(git rev-parse HEAD)"
entry="LeanGeometry.Topic"
roots=["LeanGeometry.Topic"]
tests=["LeanGeometryTests.Topic"]
clients=["test/independent/T.lean"]
TOML
cd ..
python3 "$tool/scripts/measure.py" spec.toml --repo src --exe "$bin" --output baseline > measured
cat measured >> spec.toml
"$bin" export spec.toml --repo src --output candidate
test ! -e candidate/LeanGeometry/Unused.lean
mv src unused-input
"$bin" verify candidate --run || { cat candidate/.lake/paper/verify.log; exit 1; }
# Check that neither shortcut can mint a successful verification.
"$bin" verify candidate --no-build
"$bin" verify candidate --against candidate
cp -R candidate/.lake/paper evidence
"$bin" verify candidate --against evidence
for file in steps interface.jsonl edges.jsonl verify.log verification.json; do
  printf 'tamper\n' >> "evidence/$file"
  if "$bin" verify candidate --against evidence; then exit 1; fi
  cp "candidate/.lake/paper/$file" "evidence/$file"
done
python3 - <<'PYTHON'
import json
from pathlib import Path
p = Path("evidence/verification.json")
v = json.loads(p.read_text())
v["checks"].pop()
p.write_text(json.dumps(v))
PYTHON
if "$bin" verify candidate --against evidence; then exit 1; fi
mv candidate/.lake/build/lib/lean/LeanGeometry/Topic.olean topic.backup
if "$bin" verify candidate --no-build; then exit 1; fi
test ! -e candidate/.lake/build/lib/lean/LeanGeometry/Topic.olean
mv topic.backup candidate/.lake/build/lib/lean/LeanGeometry/Topic.olean
"$bin" freeze candidate
if "$bin" freeze candidate; then exit 1; fi
cat candidate/.lake/paper/verification.json
