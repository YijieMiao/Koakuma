#!/usr/bin/env bash
# Exercise theorem selection and a standalone rebuild with only Lean core.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${KOAKUMA_BIN:-"$PWD/target/debug/koakuma"}
if [[ $bin != /* ]]; then bin="$PWD/$bin"; fi
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT ELAN_TOOLCHAIN LAKE_PACKAGES_DIR
work=$(mktemp -d)
echo "Test artifacts in $work"
cd "$work"
mkdir -p src/lib/{Alpha,Beta}
cd src
echo 'leanprover/lean4:v4.36.0' > lean-toolchain
echo 'Synthetic fixture' > LICENSE
echo '.lake/' > .gitignore
cat > lakefile.toml <<'TOML'
name = "Example"
srcDir = "lib"
defaultTargets = ["Alpha", "Beta"]
[leanOptions]
autoImplicit = false
[[lean_lib]]
name = "Alpha"
[[lean_lib]]
name = "Beta"
TOML
printf 'module\npublic import Alpha.Base\n' > lib/Alpha.lean
printf 'module\npublic import Beta.Left\npublic import Beta.Right\npublic import Beta.Unused\n' > lib/Beta.lean
cat > lib/Alpha/Base.lean <<'LEAN'
module
public section
namespace Alpha
abbrev value : Nat := 2
theorem base : value = 2 := rfl
end Alpha
LEAN
cat > lib/Beta/Left.lean <<'LEAN'
module
public import Alpha.Base
public section
namespace Beta
theorem left : Alpha.value + 1 = 3 := by rw [Alpha.base]
end Beta
LEAN
cat > lib/Beta/Right.lean <<'LEAN'
module
public import Alpha.Base
public section
namespace Beta
theorem right : 1 + Alpha.value = 3 := by rw [Alpha.base]
end Beta
LEAN
cat > lib/Beta/Unused.lean <<'LEAN'
module
public section
namespace Beta
axiom assumption : False
theorem unsafeProof : False := assumption
theorem unrelated : True := True.intro
end Beta
LEAN
lake build --wfail
git init -q
git add .
git -c user.name=Test -c user.email=example@example.org -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm fixture
cd ..
printf '# Second theorem from the paper checklist\n\nBeta.right\n' > targets.txt
choose() {
  "$bin" select --repo src --name Example --paper Example --url https://example.org/Example \
    --cache-dir headers "$@"
}
choose --theorem Beta.left --list targets.txt --output spec.toml
for name in Alpha.value Beta.unsafeProof Beta.missing; do
  if choose --theorem "$name" --output rejected.toml; then
    echo "Unexpectedly accepted $name" >&2
    exit 1
  fi
  test ! -e rejected.toml
done
"$bin" export spec.toml --repo src --output candidate --cache-dir headers
"$bin" export spec.toml --repo src --output uncached
diff -ru uncached candidate
python3 - <<'PY'
import json
from pathlib import Path

root = Path("candidate")
graph = json.loads((root / "provenance/dependency-graph.json").read_bytes())
assert set(graph["paths"]) == {"Alpha.Base", "Beta.Left", "Beta.Right"}
for path in graph["paths"].values():
    assert (root / path).read_bytes() == (Path("src") / path).read_bytes()
assert not (root / "lib/Beta/Unused.lean").exists()
PY
mv src unused-input
"$bin" verify candidate --run || { cat candidate/.lake/paper/verify.log; exit 1; }
cat candidate/.lake/paper/verification.json
