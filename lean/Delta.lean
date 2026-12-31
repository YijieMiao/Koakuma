import Lean.Replay
import Lean.Util.FoldConsts
import Lean.Data.Json

/- One trusted module, rebuilt in a scratch directory. Read its complete private
   table and replay into prerequisites only. Never preload the module under test. -/
open Lean

private def readPrivate (path : System.FilePath) : IO ModuleData := do
  let parts ← readModuleDataParts #[path, OLeanLevel.server.adjustFileName path,
    OLeanLevel.private.adjustFileName path]
  let some (data, _) := parts.back? | throw (IO.userError "No private table")
  unless data.isModule && data.constants.size == data.constNames.size do
    throw (IO.userError "Expected a complete module")
  return data

private def refs (ci : ConstantInfo) : Array String :=
  ci.getUsedConstantsAsSet.toList.toArray.map (·.toString) |>.qsort (· < ·)

private def sortedNames (names : NameSet) : Array String :=
  names.toList.toArray.map (·.toString) |>.qsort (· < ·)

-- Traverse the target first, then finish the module using the same visited set.
private def audit (env : Kernel.Environment) (target : Name) (roots : Array Name) :
    IO (Array String × Array String × Nat) := do
  let mut seen : Std.HashSet Name := {}
  let mut axioms : NameSet := {}
  let mut targetAxioms := #[]
  for start in [#[target], roots] do
    let mut todo := start
    while !todo.isEmpty do
      let n := todo.back!
      todo := todo.pop
      if seen.contains n then continue
      seen := seen.insert n
      let some ci := env.find? n | throw (IO.userError s!"Missing dependency {n}")
      if ci.isAxiom then
        unless [`propext, `Classical.choice, `Quot.sound].contains n do
          throw (IO.userError s!"Unexpected axiom {n}")
        axioms := axioms.insert n
      for d in ci.getUsedConstantsAsSet do todo := todo.push d
    if start.size == 1 && start[0]? == some target then targetAxioms := sortedNames axioms
  return (sortedNames axioms, targetAxioms, seen.size)

def main (args : List String) : IO Unit := do
  let [name, decl, original, fresh] := args | throw (IO.userError "Expected module, theorem, old, new")
  initSearchPath (← findSysroot)
  let some (exported, _) := (← readModuleDataParts #[original]).back?
    | throw (IO.userError "Missing public table")
  unless exported.constNames.any (fun n => n.toString == decl) do
    throw (IO.userError s!"Theorem is not exported {decl}")
  let before ← readPrivate original
  let after ← readPrivate fresh
  unless before.imports == after.imports && before.constNames == after.constNames do
    throw (IO.userError "Imports or declaration sequence changed")
  let mut found := false
  let mut changed := false
  let mut table : Std.HashMap Name ConstantInfo := {}
  let mut edges := 0
  for a in before.constants, b in after.constants, n in after.constNames do
    unless a.name == n && b.name == n && !table.contains n &&
        !b.isUnsafe && !b.isPartial && !b.isAxiom do
      throw (IO.userError s!"Unsupported or inconsistent declaration {n}")
    if n.toString == decl then
      let (.thmInfo x, .thmInfo y) := (a,b) | throw (IO.userError s!"Not a theorem {n}")
      unless !isPrivateName n && !found && x == { y with value := x.value } &&
          ExprStructEq.mk x.type == ExprStructEq.mk y.type do
        throw (IO.userError s!"Theorem type or metadata changed {n}")
      found := true
      changed := !(ExprStructEq.mk x.value == ExprStructEq.mk y.value)
    else unless a == b && ExprStructEq.mk a.type == ExprStructEq.mk b.type &&
        (a.value? true).map ExprStructEq.mk == (b.value? true).map ExprStructEq.mk do
      throw (IO.userError s!"Additional declaration changed {n}")
    let oldRefs := refs a
    let newRefs := refs b
    unless oldRefs == newRefs do
      let added := newRefs.filter fun r => !oldRefs.contains r
      let removed := oldRefs.filter fun r => !newRefs.contains r
      throw (IO.userError s!"References changed in {n}. Added {added}. Removed {removed}.")
    edges := edges + newRefs.size
    table := table.insert n b
  unless found do throw (IO.userError s!"Missing target theorem {decl}")
  let imports := after.imports.map fun i => ({ module := i.module } : Import)
  let base ← importModules imports {} 0 (level := .private)
  if (base.getModuleIdx? name.toName).isSome then
    throw (IO.userError s!"Circular prerequisite {name}")
  for n in after.constNames do
    if (base.toKernelEnv.find? n).isSome then throw (IO.userError s!"Duplicate {n}")
  let replayed ← base.toKernelEnv.replay table
  for ci in after.constants do
    unless replayed.find? ci.name == some ci do throw (IO.userError s!"Replay mismatch {ci.name}")
  let (axs, targetAxs, count) ← audit replayed decl.toName after.constNames
  IO.println (Json.mkObj [("declarations", toJson table.size), ("proof_term_changed", toJson changed),
    ("references", toJson edges), ("transitive_constants", toJson count),
    ("module_axioms", toJson axs), ("theorem_axioms", toJson targetAxs)]).compress
