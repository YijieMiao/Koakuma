import Lean.Elab.Import
import Lean.Elab.ParseImportsFast

open Lean

-- Use the same scanner as lean --deps-json. Batch the contents so the
-- checkout never needs thousands of temporary source files.
private def parseStrict (path text : String) : IO (Array Import) := do
  let (header, state, log) ← Parser.parseHeader (Parser.mkInputContext text path)
  if log.hasErrors then
    for msg in log.toList do IO.eprintln (← msg.toString)
    throw (IO.userError s!"bad header {path}")
  let tail := (state.pos.extract text text.rawEndPos).trimAsciiStart
  if ["import ", "public import ", "meta import ", "public meta import "].any (fun s => tail.startsWith s) then
    throw (IO.userError s!"bad header {path}: incomplete import")
  return Elab.HeaderSyntax.imports header

-- Share a bounded pool across blocks. Emit rows in source order, independent
-- of scheduling or how much work a particular header requires.
private def batch (sources : Array (String × String)) (indices : Array Nat)
    (parse : String → String → IO (Array Import)) : IO Unit := do
  let mut tasks := #[]
  for start in [0:indices.size:64] do
    tasks := tasks.push (← IO.asTask do
      let mut rows := #[]
      for j in [start:min (start + 64) indices.size] do
        let i := indices[j]!
        let some (path, text) := sources[i]? | throw (IO.userError "missing source")
        rows := rows.push (toJson (i, ← parse path text)).compress
      return rows)
  for task in tasks do
    for row in (← IO.ofExcept task.get) do IO.println row
  (← IO.getStdout).flush

def main : IO Unit := do
  let data ← IO.FS.readBinFile "sources.bin"
  let mut inputs : Array (String × String) := #[]
  let mut pos := 0
  for line in (← IO.FS.lines "index.tsv") do
    let [length, path] := line.splitOn "\t" | throw (IO.userError "bad source index")
    let some len := length.toNat? | throw (IO.userError "bad byte count")
    if pos + len > data.size then throw (IO.userError "short source pack")
    let some text := String.fromUTF8? (data.extract pos (pos + len))
      | throw (IO.userError s!"invalid UTF-8 in {path}")
    pos := pos + len
    inputs := inputs.push (path, text)
  if pos != data.size then throw (IO.userError "trailing source bytes")
  batch inputs (Array.range inputs.size) fun path text => do
    return (← Lean.parseImports' text path).imports
  -- Rust computes the closure, then asks us to independently parse its
  -- headers and the registration driver with the elaborator's parser.
  let request ← (← IO.getStdin).getLine
  if request.trimAscii.isEmpty then return
  let indices ← (request.trimAscii.toString.splitOn " ").toArray.mapM fun part => do
    let some i := part.toNat? | throw (IO.userError "invalid source number")
    return i
  batch inputs indices parseStrict
