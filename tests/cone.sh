#!/usr/bin/env bash
# Exercise public/private dependency roles, conservative slicing and refusal.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${KOAKUMA_BIN:-"$PWD/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
observer="$PWD/lean/Cone.lean"
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
work=$(mktemp -d)
echo "Test artifacts in $work"
cd "$work"
mkdir -p src/lib/Mini
cd src
echo 'leanprover/lean4:v4.36.0' > lean-toolchain
echo 'Synthetic fixture' > LICENSE
echo '.lake/' > .gitignore
cat > lakefile.toml <<'TOML'
name = "Mini"
srcDir = "lib"
defaultTargets = ["Mini"]
[[lean_lib]]
name = "Mini"
TOML
cat > lib/Mini/Base.lean <<'LEAN'
module
public section
namespace Mini
abbrev seed : Nat := 2
private theorem helper : seed = 2 := rfl
theorem base : seed = 2 := helper
theorem unrelated : True := True.intro
private theorem unused : True := True.intro
end Mini
LEAN
cat > lib/Mini.lean <<'LEAN'
module
public import Mini.Base
public section
namespace Mini
theorem answer : seed = 2 := base
theorem second : seed = 2 := base
end Mini
LEAN
git init -q
candidate() {
  lake build --wfail
  git add .
  git -c user.name=Test -c user.email=example@example.org -c commit.gpgsign=false \
    -c core.hooksPath=/dev/null commit -qm fixture
  "$bin" select --repo . --name Mini --paper Fixture --url https://example.org/Mini \
    --theorem Mini.answer --output "../$1.toml" --export-to "../$1"
  (cd "../$1" && lake build --wfail)
}
candidate original
cd ..
reject() {
  if "$bin" cone "$@" > rejected.json 2> rejected.log; then
    echo "Unexpected cone success: $*" >&2
    exit 1
  fi
  test ! -s rejected.json
}
"$bin" cone original > report.json
"$bin" cone original --theorem Mini.answer --theorem Mini.second > both.json
"$bin" cone original --prune-to filtered > pruned.json
cmp filtered/cone.json pruned.json
cmp src/lib/Mini.lean original/lib/Mini.lean
cmp src/lib/Mini/Base.lean original/lib/Mini/Base.lean
cmp original/LICENSE filtered/LICENSE
test ! -e filtered/.lake
test ! -e filtered/provenance
test ! -e original/.lake/paper/verification.json
python3 - <<'PY'
import hashlib, json
from pathlib import Path
read = lambda name: json.loads(Path(name).read_bytes())
report, both, pruned = map(read, ("report.json", "both.json", "pruned.json"))
nodes = report["nodes"]
assert report["pruning"] is None
assert report["targets"] == ["Mini.answer"]
assert both["targets"] == ["Mini.answer", "Mini.second"]
assert report["reachable_local"] == 4
assert report["local_records"] == 7
assert "Mini.second" in both["nodes"] and "Mini.second" not in nodes
assert "Mini.seed" in report["type_closure"] and "Mini.seed" in report["proof_closure"]
assert "Mini.base" not in report["type_closure"] and "Mini.base" in report["proof_closure"]
assert nodes["Mini.answer"]["proof_refs"] == ["Mini.base"]
assert "Mini.seed" in nodes["Mini.answer"]["type_refs"]
assert nodes["Mini.answer"]["public_axioms"] == []
assert report["nonstandard_target_axioms"] == []
assert dict(report["external"])["Nat"] == "Init.Prelude"
helper, = nodes["Mini.base"]["proof_refs"]
assert helper.startswith("_private.") and helper.endswith(".Mini.helper")
assert nodes[helper]["module"] == "Mini.Base" and nodes[helper]["public_axioms"] is None
assert "Mini.seed" in nodes[helper]["proof_refs"] and "Mini.seed" in nodes[helper]["type_refs"]
assert "OfNat.ofNat" in nodes["Mini.seed"]["value_refs"]
assert pruned["nodes"] == nodes
assert pruned["pruning"]["retained_records"] == 4
assert len(pruned["pruning"]["removed"]) == 3
for file, digest in pruned["pruning"]["files_sha256"].items():
    assert hashlib.sha256((Path("filtered") / file).read_bytes()).hexdigest() == digest
assert "unrelated" not in Path("filtered/lib/Mini/Base.lean").read_text()
assert "theorem second" not in Path("filtered/lib/Mini.lean").read_text()
PY
# A changed private proof still typechecks. Compare it against the original
# after the exact same removals and require an explicit mismatch.
cp -R filtered changed
python3 - <<'PY'
import json
from pathlib import Path
path = Path("changed/lib/Mini/Base.lean")
path.write_text(path.read_text().replace(":= rfl", ":= Eq.symm (Eq.refl _)"))
rows = json.loads(Path("pruned.json").read_bytes())["pruning"]["removed"]
Path("removed.json").write_text(json.dumps([r["name"] for r in rows]))
PY
(cd changed && lake --no-cache build --wfail)
if (cd changed && lake --no-build env lean -j1 -DwarningAsError=true --run "$observer" compare \
    ../original/provenance/public-modules.txt ../removed.json ../original/.lake/build/lib/lean) > mismatch.log 2>&1; then
  echo "Unexpectedly accepted a changed private proof" >&2
  exit 1
fi
grep -q 'changed declaration _private.*Mini.helper' mismatch.log
(cd filtered && lake --no-cache build --wfail)
reject original --prune-to filtered
reject original --prune-to original/nested
reject original --theorem Mini.seed
reject original --theorem Mini.missing
reject original --theorem Mini.second --prune-to changed-scope
test ! -e changed-scope
"$bin" verify original
# This command has an elaboration dependency absent from the selected proof.
cd src
cat >> lib/Mini.lean <<'LEAN'
#check Mini.unrelated
axiom Mini.localAssumption : False
theorem Mini.assumed : False := Mini.localAssumption
LEAN
candidate implicit
cd ..
"$bin" cone implicit --theorem Mini.assumed > assumptions.json
python3 - <<'PY'
import json
from pathlib import Path
report = json.loads(Path("assumptions.json").read_bytes())
assert report["nonstandard_target_axioms"] == ["Mini.localAssumption"]
assert report["nodes"]["Mini.localAssumption"]["kind"] == "axiom"
PY
reject implicit --prune-to unsafe
grep -q 'filtered rebuild failed' rejected.log
test ! -e unsafe
"$bin" verify implicit
# Stale builds must not trigger a silent rebuild of the input project.
mv original/.lake/build/lib/lean/Mini.olean Mini.backup
reject original
test ! -e original/.lake/build/lib/lean/Mini.olean
