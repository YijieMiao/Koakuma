import Lean.Environment
import Lean.Util.FoldConsts

/- Compare the named local module records in private mode. Preserve every occurrence of a
   duplicate name, including records with no outgoing edges. -/
open Lean

def main (args : List String) : IO Unit := do
  initSearchPath (← findSysroot)
  let ms := args.toArray.map (·.toName)
  unless ms.size > 0 do throw (IO.userError "No modules")
  let env ← importModules (ms.map fun m => { module := m }) {} (level := .private)
  let mut total := 0
  let mut edges := 0
  for m in ms do
    let some idx := env.getModuleIdx? m | throw (IO.userError s!"Missing {m}")
    let data := env.header.moduleData[idx.toNat]!
    for ci in data.constants do
      let refs := ci.getUsedConstantsAsSet.toList.toArray.map (·.toString) |>.qsort (· < ·)
      IO.println (toJson (m.toString, ci.name.toString, refs)).compress
      total := total + 1
      edges := edges + refs.size
  unless total > 0 do throw (IO.userError "Empty inventory")
  IO.println (Json.mkObj [("modules", toJson ms.size), ("records", toJson total), ("references", toJson edges)]).compress
