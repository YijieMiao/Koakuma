import Lean

open Lean

-- Public imports can conceal a theorem body behind an axiom-shaped interface.
-- Check the original kind in the private environment and check visibility and
-- transitive axioms in the independent public-interface measurement.
def main (args : List String) : IO Unit := do
  let [targetsFile, publicFile] := args | throw (IO.userError "expected targets and interface")
  initSearchPath (← findSysroot)
  let mut targets : Std.TreeMap String String := {}
  let mut owners : Std.TreeSet String := {}
  for row in (← IO.FS.lines targetsFile) do
    let [owner, decl] := row.splitOn "\t" | throw (IO.userError "invalid target row")
    if targets.contains decl then throw (IO.userError s!"duplicate target {decl}")
    targets := targets.insert decl owner
    owners := owners.insert owner
  if targets.isEmpty then throw (IO.userError "empty selection")
  let imports := owners.toArray.map fun m => ({module := m.toName} : Import)
  let env ← importModules imports {} (level := .private) (leakEnv := true)
  for (decl, owner) in targets do
    let some idx := env.getModuleIdx? owner.toName | throw (IO.userError s!"unknown owner {owner}")
    let data := env.header.moduleData[idx.toNat]!
    unless data.constants.any fun ci => ci.name.toString == decl && ci.isTheorem && !isPrivateName ci.name do
      throw (IO.userError s!"expected a public theorem {decl} in {owner}")
  for line in (← IO.FS.lines publicFile) do
    let json ← IO.ofExcept (Json.parse line)
    let .arr row := json | continue
    let owner ← IO.ofExcept row[0]!.getStr?
    if !owners.contains owner then continue
    for d in (← IO.ofExcept row[3]!.getArr?) do
      let fields ← IO.ofExcept d.getArr?
      let name ← IO.ofExcept fields[0]!.getStr?
      if targets.get? name != some owner then continue
      let axs ← IO.ofExcept (fromJson? (α := Array String) fields[4]!)
      for ax in axs do
        unless #["propext", "Classical.choice", "Quot.sound"].contains ax do
          throw (IO.userError s!"unexpected axiom {ax} in {name}")
      IO.println (toJson (owner, name, axs)).compress
      targets := targets.erase name
  unless targets.isEmpty do
    throw (IO.userError s!"missing public exports {targets.toList}")
