module
-- Adapted from LeanGeometry/scripts/PublicInterface.lean at 2cf9e6e22ed93b67e1969d3c39698acfc59227fc.
-- Apache-2.0, LeanGeometry contributors. Restrict to the requested modules
-- and compare the available exported definition bodies as well as types.
import Lean

-- Read the same per-module transitive axiom arrays that Lean 4.36 uses
-- for imported declarations in #print axioms. Check every lookup below.
import all Lean.Util.CollectAxioms

open Lean

private def kind : ConstantInfo → String
  | .thmInfo _ => "theorem"
  | .defnInfo v => if v.hints.isAbbrev then "abbrev" else "def"
  | .opaqueInfo _ => "opaque"
  | .inductInfo _ => "inductive"
  | .ctorInfo _ => "constructor"
  | .recInfo _ => "recursor"
  | .axiomInfo _ => "axiom"
  | .quotInfo _ => "quotient"

private def node (tag : String) (args : Array Json) : Json := .arr (#[toJson tag] ++ args)

private partial def level : Level → Json
  | .zero => toJson 0
  | .succ u => node "succ" #[level u]
  | .max u v => node "max" #[level u, level v]
  | .imax u v => node "imax" #[level u, level v]
  | .param n => toJson n.toString
  | .mvar _ => panic! "unexpected level metavariable"

/- Like scripts/ilmanen_migration/Export.lean, encode the actual type expression
with de Bruijn indices. Preserve binder annotations and names. Ignore metadata.
Each module has its own DAG so a changed earlier module cannot shift its indices. -/
private structure Table where
  cache : ExprStructMap Nat := {}
  rows : Array Json := #[]

private partial def encode (e : Expr) : StateT Table IO Nat := do
  if let some id := (← get).cache[ExprStructEq.mk e]? then return id
  let arg (t : Expr) := toJson <$> encode t
  let row ← match e with
    | .bvar i => pure <| node "bvar" #[toJson i]
    | .sort u => pure <| node "sort" #[level u]
    | .const n us => pure <| node "const" #[toJson n.toString, toJson (us.map level)]
    | .app f a => pure <| node "app" #[← arg f, ← arg a]
    | .lam n t b i => pure <| node "lam" #[← arg t, ← arg b, toJson n.toString, toJson i.ctorIdx]
    | .forallE n t b i => pure <| node "forall" #[← arg t, ← arg b, toJson n.toString, toJson i.ctorIdx]
    | .letE n t v b nd => pure <| node "let" #[← arg t, ← arg v, ← arg b, toJson n.toString, toJson nd]
    | .lit (.natVal n) => pure <| node "nat" #[toJson n]
    | .lit (.strVal v) => pure <| node "str" #[toJson v]
    | .proj n i b => pure <| node "proj" #[← arg b, toJson n.toString, toJson i]
    | .mdata _ t => return ← encode t
    | .fvar _ | .mvar _ => throw <| IO.userError "Expected a closed declaration"
  let id := (← get).rows.size
  modify fun s => { cache := s.cache.insert e id, rows := s.rows.push row }
  return id

-- Keep the encoding above byte-for-byte in step with PaperInterface.lean.
-- A worker serves only this ordered module list, never a union across closures.
private structure PublicDecl where
  order : Nat
  type : Expr
  params : List Name
  axioms : Array String

private abbrev Key := String × String
private abbrev Index := Std.HashMap Key PublicDecl

private def capturePublic (out : IO.FS.Handle) (ms : Array String) : IO Index := do
  let imports := ms.map fun n => ({module := n.toName} : Import)
  let env ← importModules imports {} (level := .exported)
  let requested := Std.HashSet.ofArray ms
  let mut index : Index := {}
  let mut total := 0
  let mut modules := 0
  for mod in env.header.modules, data in env.header.moduleData, i in [:env.header.modules.size] do
    if !mod.isExported || !requested.contains mod.module.toString then continue
    modules := modules + 1
    let axs := exportedAxiomsExt.getModuleEntries env i
    unless axs.size == data.constants.size && data.constants.size == data.constNames.size do
      throw (IO.userError s!"Incomplete data for {mod.module}")
    let mut decls := #[]
    let mut table := ({ } : Table)
    for ci in data.constants do
      if isPrivateName ci.name then continue
      unless (env.setExporting true).contains ci.name do
        throw (IO.userError s!"Unexpected hidden export {ci.name} from {mod.module}")
      let some (_, used) := axs.binSearch (ci.name, #[]) (fun a b => Name.quickLt a.1 b.1)
        | throw (IO.userError s!"Missing axioms for {ci.name} in {mod.module}")
      let (ty, next) ← (encode ci.type).run table
      table := next
      let mut body := Json.null
      if let .defnInfo info := ci then
        let (idx, tab) ← (encode info.value).run table
        table := tab
        body := toJson idx
      let key := (mod.module.toString, ci.name.toString)
      if index.contains key then throw (IO.userError s!"duplicate public declaration {key}")
      let axioms := used.map Name.toString
      index := index.insert key ⟨total + decls.size, ci.type, ci.levelParams, axioms⟩
      decls := decls.push <| .arr #[toJson ci.name.toString, toJson (kind ci),
        toJson (ci.levelParams.map Name.toString), toJson ty, toJson axioms, body]
    total := total + decls.size
    let exported := data.imports.filter (·.isExported) |>.map (·.module.toString)
    let recd := Json.arr #[toJson mod.module.toString, toJson exported, .arr table.rows, .arr decls]
    out.putStrLn recd.compress
  unless modules == ms.size do
    throw (IO.userError s!"Only measured {modules} of {ms.size} modules")
  out.putStrLn (Json.mkObj [("modules", toJson modules), ("declarations", toJson total)]).compress
  out.flush
  return index

-- Public imports may make a theorem look like an axiom. Match against the
-- private records of its own module, keeping every record in the edge stream.
private def capturePrivate (out : IO.FS.Handle) (ms : Array Name) (index : Index) :
    IO (Std.HashMap Key (Nat × Array String)) := do
  let env ← importModules (ms.map fun m => { module := m }) {} (level := .private)
  let mut theorems := {}
  let mut total := 0
  let mut edges := 0
  for m in ms do
    let some idx := env.getModuleIdx? m | throw (IO.userError s!"Missing {m}")
    let data := env.header.moduleData[idx.toNat]!
    for ci in data.constants do
      let key := (m.toString, ci.name.toString)
      if ci.isTheorem && !isPrivateName ci.name then
        if let some decl := index[key]? then
          unless ci.levelParams == decl.params && ExprStructEq.mk ci.type == ExprStructEq.mk decl.type do
            throw (IO.userError s!"public/private type mismatch for {key}")
          theorems := theorems.insert key (decl.order, decl.axioms)
      let refs := ci.getUsedConstantsAsSet.toList.toArray.map (·.toString) |>.qsort (· < ·)
      out.putStrLn (toJson (m.toString, ci.name.toString, refs)).compress
      total := total + 1
      edges := edges + refs.size
  unless total > 0 do throw (IO.userError "Empty inventory")
  out.putStrLn (Json.mkObj [("modules", toJson ms.size), ("records", toJson total),
    ("references", toJson edges)]).compress
  out.flush
  return theorems

public def main (args : List String) : IO Unit := do
  let [dir, count] := args | throw (IO.userError "expected work directory and query count")
  let some count := count.toNat? | throw (IO.userError "invalid count")
  unless count > 0 && count ≤ 256 do throw (IO.userError "invalid query count")
  initSearchPath (← findSysroot)
  let dir := System.FilePath.mk dir
  let ms ← IO.FS.lines (dir / "modules.txt")
  unless ms.size > 0 do throw (IO.userError "No modules")
  let index ← IO.FS.withFile (dir / "interface.jsonl") .write fun out => capturePublic out ms
  let theorems ← IO.FS.withFile (dir / "edges.jsonl") .write fun out =>
    capturePrivate out (ms.map (·.toName)) index
  let input ← IO.getStdin
  let output ← IO.getStdout
  for i in [:count] do
    let json ← IO.ofExcept (Json.parse (← input.getLine))
    let (id, targets) ← IO.ofExcept (fromJson? (α := Nat × Array Key) json)
    unless id == i && !targets.isEmpty do throw (IO.userError s!"invalid query {i}")
    let mut rows : Array (Nat × Json) := #[]
    let mut seen : Std.HashSet String := {}
    for (owner, name) in targets do
      if seen.contains name then throw (IO.userError s!"duplicate target {name}")
      seen := seen.insert name
      let some (order, axs) := theorems[(owner, name)]?
        | throw (IO.userError s!"expected a public theorem {name} in {owner}")
      for ax in axs do
        unless #["propext", "Classical.choice", "Quot.sound"].contains ax do
          throw (IO.userError s!"unexpected axiom {ax} in {name}")
      rows := rows.push (order, toJson (owner, name, axs))
    let result := (rows.qsort (·.1 < ·.1)).map (·.2)
    output.putStrLn (toJson (i, result)).compress
    output.flush
  unless (← input.getLine).isEmpty do throw (IO.userError "unexpected extra query")
