#!/usr/bin/env bash
# Compare the bounded worker directly against all three standalone programs.
set -euo pipefail
cd "$(dirname "$0")/.."
tool="$PWD"
bin=${KOAKUMA_BIN:-"$tool/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
work=$(mktemp -d)
echo "Worker test artifacts in $work"
cd "$work"
mkdir -p src/Probe output
cd src
echo 'leanprover/lean4:v4.36.0' > lean-toolchain
echo 'Synthetic fixture' > LICENSE
echo '.lake/' > .gitignore
cat > lakefile.toml <<'TOML'
name = "Probe"
defaultTargets = ["Probe"]
[[lean_lib]]
name = "Probe"
TOML
cat > Probe/Base.lean <<'LEAN'
module
public section
namespace Probe
@[expose] def value : Nat := 0
theorem one : value + 1 = 1 := rfl
private theorem hidden : True := trivial
end Probe
LEAN
cat > Probe.lean <<'LEAN'
module
public import Probe.Base
public section
namespace Probe
theorem a : value = 0 := rfl
theorem b : 2 + value = 2 := by rw [a]
theorem c : True ∨ ¬True := Classical.em True
axiom assumption : False
theorem unsafeProof : False := assumption
end Probe
LEAN
lake build --wfail
git init -q
git add .
git -c user.name=Test -c user.email=example@example.org -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm fixture
printf 'Probe\nProbe.Base\n' > ../output/modules.txt
printf 'Probe\tProbe.a\nProbe\tProbe.b\nProbe\tProbe.c\n' > ../targets.tsv
cat > ../requests <<'JSON'
[0,[["Probe","Probe.a"]]]
[1,[["Probe","Probe.b"],["Probe","Probe.c"]]]
JSON
observe() {
  lake --no-build env lean -j1 -DwarningAsError=true --run "$tool/lean/$1.lean" "${@:2}"
}
observe PaperInterface Probe Probe.Base > ../interface.jsonl
observe PaperEdges Probe Probe.Base > ../edges.jsonl
observe Targets ../targets.tsv ../interface.jsonl > ../answers.jsonl
observe Worker ../output 2 < ../requests > ../responses
cd ..
cmp interface.jsonl output/interface.jsonl
cmp edges.jsonl output/edges.jsonl
cat > jobs.toml <<'TOML'
[[jobs]]
name = "A"
paper = "A"
theorem = ["Probe.a"]
output = "a.toml"
export_to = "snapshot"

[[jobs]]
name = "BC"
paper = "BC"
list = "names.txt"
output = "bc.toml"
TOML
printf 'Probe.b\nProbe.c\n' > names.txt
batch() {
  "$bin" select-batch "$1" --repo src --url https://example.org/fixture --timings
}
batch jobs.toml 2> worker.log || { cat worker.log; exit 1; }
test "$(grep -c '^source worker:' worker.log)" = 1
grep 'source worker: 2 queries, 2 modules' worker.log
"$bin" verify snapshot
python3 - <<'PY'
import hashlib, json
from pathlib import Path

responses = [json.loads(s) for s in Path('responses').read_text().splitlines()]
assert [i for i, _ in responses] == [0, 1]
actual = [r for i, rows in responses for r in rows]
expected = [json.loads(s) for s in Path('answers.jsonl').read_text().splitlines()]
assert sorted(actual) == sorted(expected)
assert ['Probe', ['Probe.c', ['propext', 'Classical.choice', 'Quot.sound']]] in actual
for name, ids in [('a', ['Probe.a']), ('bc', ['Probe.b', 'Probe.c'])]:
    config = Path(name+'.toml').read_text()
    section = config.split('[targets]\n')[1].split('\n[')[0]
    assert section.strip().splitlines() == [f'"{k}" = "Probe"' for k in ids]
    for obs in ['interface', 'edges']:
        digest = hashlib.sha256(Path(obs+'.jsonl').read_bytes()).hexdigest()
        assert f'{obs}_sha256 = "{digest}"' in config.splitlines()
PY

# A rejected second query cannot leave the first selection on disk.
sed 's/"a.toml"/"rejected.toml"/; s/"bc.toml"/"bad.toml"/; s/"snapshot"/"bad-snapshot"/' jobs.toml > invalid.toml
reject() {
  if batch invalid.toml > invalid.log 2>&1; then
    echo "Unexpected selection success" >&2
    exit 1
  fi
  grep -F "$1" invalid.log || { cat invalid.log; exit 1; }
  test ! -e rejected.toml
  test ! -e bad.toml
  test ! -e bad-snapshot
}
printf 'Probe.unsafeProof\n' > names.txt
reject 'unexpected axiom Probe.assumption'
printf 'Probe.value\n' > names.txt
reject 'expected a public theorem Probe.value'
printf 'Probe.b\n' > names.txt
mv src/.lake/build/lib/lean/Probe.olean backup.olean
reject 'stale or unavailable'
test ! -e src/.lake/build/lib/lean/Probe.olean
mv backup.olean src/.lake/build/lib/lean/Probe.olean
echo '-- uncommitted edit' >> src/Probe.lean
reject 'need a clean source checkout'
echo "Worker byte comparisons, public theorems, group isolation and failure paths passed"
