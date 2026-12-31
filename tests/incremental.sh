#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${KOAKUMA_BIN:-"$PWD/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
log=$(mktemp)
KOAKUMA_BIN="$bin" bash tests/demo.sh --keep | tee "$log"
work=$(sed -n 's/^Keeping demo files in //p' "$log")
test -d "$work/snapshot"
cd "$work"
target=Doubling.twice_add
cp snapshot/.lake/paper/verification.json prior.json
cp snapshot/Doubling/Add.lean original.lean
"$bin" impact snapshot Doubling/Base.lean > impact.json
if "$bin" impact snapshot lakefile.toml; then exit 1; fi
sed 's/  Nat.mul_add 2 m n/  by have result : twice (m + n) = twice m + twice n := Nat.mul_add 2 m n; exact result/' original.lean > good.lean
attempt() { "$bin" check snapshot Doubling.Add --source "$1" --theorem "$target"; }
attempt good.lean > check.json
python3 - <<'PY'
import json
a=json.load(open("impact.json"))["scope"]
assert set(a["affected"])=={"Doubling.Base","Doubling.Add","Doubling.Check"}
assert a["test_roots"]==["Doubling.Check"] and a["generated"]==["KoakumaTests"]
c=json.load(open("check.json"))
assert c["status"]=="module_checked" and not c["receipt_written"] and not c["full_verification"]
assert c["artifact_binding"]=="receipt" and c["replay"]["theorem_axioms"]==[]
assert c["replay"]["proof_term_changed"] and c["old_private_sha256"]!=c["new_private_sha256"]
PY
reject() {
  if attempt "$1" > out 2>err; then echo "unexpected acceptance of $1"; exit 1; fi
  test ! -s out
  cat err
  grep -Eq "$2" err
}
sed 's/Nat.mul_add 2 m n/by sorry/' original.lean > sorry.lean
reject sorry.lean 'compile source'
sed 's/Nat.mul_add 2 m n/by exact rfl/' original.lean > wrong.lean
reject wrong.lean 'compile source'
sed 's/ = twice m + twice n/ = twice (m + n)/; s/Nat.mul_add 2 m n/rfl/' original.lean > type.lean
reject type.lean 'artifact changed|Theorem type'
sed 's/Nat.mul_add 2 m n/by exact id (Nat.mul_add 2 m n)/' original.lean > edges.lean
reject edges.lean 'References changed'
cp snapshot/.lake/build/lib/lean/Doubling/Add.olean.private old.private
printf 'corrupted' >> snapshot/.lake/build/lib/lean/Doubling/Add.olean.private
reject good.lean 'compiled module differs|Lake targets unavailable'
cp old.private snapshot/.lake/build/lib/lean/Doubling/Add.olean.private
cmp prior.json snapshot/.lake/paper/verification.json
cmp original.lean snapshot/Doubling/Add.lean
"$bin" verify snapshot --against snapshot
echo "Incremental checks passed"
