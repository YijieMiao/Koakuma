module
import Lean
import all Lean.Util.CollectAxioms

/- Inspect exported signatures and private constants in separate processes.
   Keep external references as leaves. A theorem can mention the same name
   in both its type and its proof, so these sets must not be subtracted. -/
open Lean

private def names (xs : Array Name) : Array String :=
  (xs.map Name.toString).qsort (· < ·)

private def kind : ConstantInfo → String
  | .thmInfo _ => "theorem"
  | .defnInfo v => if v.hints.isAbbrev then "abbrev" else "def"
  | .opaqueInfo _ => "opaque"
  | .inductInfo _ => "inductive"
  | .ctorInfo _ => "constructor"
  | .recInfo _ => "recursor"
  | .axiomInfo _ => "axiom"
  | .quotInfo _ => "quotient"

-- Keep structural dependencies separate from occurrences in expressions.
private def structural (ci : ConstantInfo) : Array Name := Id.run do
  let refs := match ci with
    | .inductInfo v => v.all ++ v.ctors
    | .ctorInfo v => [v.induct]
    | .recInfo v => v.all ++ v.rules.flatMap fun r => r.ctor :: r.rhs.getUsedConstants.toList
    | _ => []
  return ((NameSet.ofList refs).erase ci.name).toArray

private def readNames (file : String) : IO (Std.TreeSet String) := do
  let json ← IO.ofExcept <| Json.parse (← IO.FS.readFile file)
  let xs ← IO.ofExcept (fromJson? (α := List String) json)
  return .ofList xs

private def observePublic (env : Environment) (modules : NameSet)
    (wanted : Std.TreeSet String) : IO Json := do
  let mut rows := #[]
  for m in modules do
    let some i := env.getModuleIdx? m | throw (IO.userError s!"missing module {m}")
    let axs := exportedAxiomsExt.getModuleEntries env i
    for ci in env.header.moduleData[i.toNat]!.constants do
      if isPrivateName ci.name || !wanted.contains ci.name.toString then continue
      unless (env.setExporting true).contains ci.name do
        throw (IO.userError s!"unexpected hidden export {ci.name}")
      let some (_, used) := axs.binSearch (ci.name, #[]) (fun a b => Name.quickLt a.1 b.1)
        | throw (IO.userError s!"missing axioms for {ci.name}")
      rows := rows.push <| Json.mkObj [("name", toJson ci.name.toString),
        ("module", toJson m.toString), ("axioms", toJson (names used))]
  return .arr rows

private def observePrivate (env : Environment) (modules : NameSet)
    (targets : Std.TreeSet String) (slicing : Bool) : IO Json := do
  let mut queue := targets.toArray.map String.toName
  let mut seen : NameSet := {}
  let mut nodes := #[]
  let mut external := #[]
  let mut k := 0
  while k < queue.size do
    let n := queue[k]!
    k := k + 1
    if seen.contains n then continue
    seen := seen.insert n
    let some i := env.getModuleIdxFor? n | throw (IO.userError s!"unknown constant {n}")
    let m := env.header.modules[i.toNat]!.module
    if !modules.contains m then
      external := external.push (n.toString, m.toString)
      continue
    let some ci := env.find? n | throw (IO.userError s!"missing constant {n}")
    let ty := ci.type.getUsedConstants
    let body := (ci.value? true).map (·.getUsedConstants) |>.getD #[]
    let deps := structural ci
    queue := queue ++ ty ++ body ++ deps
    nodes := nodes.push <| Json.mkObj [("name", toJson n.toString), ("module", toJson m.toString),
      ("kind", toJson (kind ci)), ("type_refs", toJson (names ty)),
      ("proof_refs", toJson (if ci.isTheorem then names body else #[])),
      ("value_refs", toJson (if ci.isTheorem then #[] else names body)),
      ("structural_refs", toJson (names deps))]
  let mut spans := #[]
  let mut total := 0
  let mut checked : NameSet := {}
  for m in modules do
    let some i := env.getModuleIdx? m | throw (IO.userError s!"missing module {m}")
    for ci in env.header.moduleData[i.toNat]!.constants do
      total := total + 1
      if seen.contains ci.name then
        if checked.contains ci.name || env.getModuleIdxFor? ci.name != some i then
          throw (IO.userError s!"ambiguous declaration {ci.name}")
        checked := checked.insert ci.name
      else if slicing && ci.isTheorem then
        if let some r := declRangeExt.find? env ci.name then
          let a := r.range.pos
          let b := r.range.endPos
          if a.column == 0 && a.line == b.line then
            spans := spans.push <| Json.mkObj [("name", toJson ci.name.toString),
              ("module", toJson m.toString), ("line", toJson a.line), ("width", toJson b.column)]
  unless checked.toArray.size == nodes.size do throw (IO.userError "incomplete private inventory")
  return Json.mkObj [("nodes", .arr nodes), ("external", toJson external),
    ("total", toJson total), ("spans", .arr spans)]

-- Independent builds use the same module names. Check actual resolution before
-- each import and compare every surviving public and private record by name.
private def loadAt (root : System.FilePath) (imports : Array Import)
    (level : OLeanLevel) : IO Environment := do
  searchPathRef.set (root :: (← getBuiltinSearchPath (← findSysroot)))
  for i in imports do
    unless (← findOLean i.module) == modToFilePath root i.module "olean" do
      throw (IO.userError s!"unexpected provider of {i.module}")
  importModules imports {} (level := level) (leakEnv := true)

private def compareBuilds (imports : Array Import) (original : String)
    (removed : Std.TreeSet String) : IO Unit := do
  for level in [OLeanLevel.exported, .private] do
    let baseline ← loadAt original imports level
    let filtered ← loadAt ".lake/build/lib/lean" imports level
    let mut dropped := 0
    for imp in imports do
      let some i := baseline.getModuleIdx? imp.module | throw (IO.userError "missing original")
      let some j := filtered.getModuleIdx? imp.module | throw (IO.userError "missing rebuild")
      let mut retained := 0
      for ci in baseline.header.moduleData[i.toNat]!.constants do
        if removed.contains ci.name.toString then
          if filtered.contains ci.name || (level == .private && !ci.isTheorem) then
            throw (IO.userError s!"invalid removal {ci.name}")
          dropped := dropped + 1
          continue
        let some other := filtered.find? ci.name | throw (IO.userError s!"lost {ci.name}")
        unless filtered.getModuleIdxFor? ci.name == some j && ci == other &&
            ExprStructEq.mk ci.type == ExprStructEq.mk other.type &&
            (ci.value? true).map ExprStructEq.mk == (other.value? true).map ExprStructEq.mk do
          throw (IO.userError s!"changed declaration {ci.name}")
        retained := retained + 1
      unless retained == filtered.header.moduleData[j.toNat]!.constants.size do
        throw (IO.userError s!"unexpected declaration count in {imp.module}")
    if level == .private && dropped != removed.size then
      throw (IO.userError "incomplete removal")

public def main (args : List String) : IO Unit := do
  let mode :: modulesFile :: namesFile :: rest := args | throw (IO.userError "bad cone arguments")
  initSearchPath (← findSysroot)
  let imports := (← IO.FS.lines modulesFile).map fun m => ({ module := m.toName } : Import)
  let modules := NameSet.ofList (imports.toList.map (·.module))
  let wanted ← readNames namesFile
  if mode == "compare" then
    let [original] := rest | throw (IO.userError "expected original build")
    compareBuilds imports original wanted
    return
  let level := if mode == "public" then OLeanLevel.exported else .private
  let env ← importModules imports {} (level := level) (leakEnv := true)
  let result ← match mode with
    | "public" => observePublic env modules wanted
    | "private" | "slice" => observePrivate env modules wanted (mode == "slice")
    | _ => throw (IO.userError "unknown cone mode")
  IO.println result.compress
