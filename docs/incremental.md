# Check an edited theorem

This command is for a single proof edit in a module-mode library built with Lean 4.36.0. It requires a trusted, unchanged snapshot, its Lake build, pinned packages and a successful local `koakuma verify DIR --run`. Keep the proposed module in a separate file.

## Try it on the demo

Follow [the walkthrough](getting-started.md) and set `work` to the directory printed by `bash tests/demo.sh --keep`. Run these commands from the Koakuma checkout.

```bash
tool=target/release/koakuma
base="$work/snapshot"
"$tool" impact "$base" Doubling.Base
sed 's/  Nat.mul_add 2 m n/  by have result : twice (m + n) = twice m + twice n := Nat.mul_add 2 m n; exact result/' \
  "$base/Doubling/Add.lean" > "$work/edit.lean"
"$tool" check "$base" Doubling.Add --source "$work/edit.lean" \
  --theorem Doubling.twice_add > "$work/feedback.json"
cat "$work/feedback.json"
```

An exit status of zero and `status = module_checked` mean the proposed module passed the checks below. Expect one changed proof term and no axioms in the demo. The source snapshot and verification receipt stay unchanged. `proof_term_changed = false` is possible for a source edit that elaborates to the same term.

## What is checked

1. Verify the full source inventory, prior receipt, step list, logs, interface, reference tables and any recorded replays. Check Lake freshness and dependency locations without building missing targets. Work in a quiet directory. Never reuse artifacts from an unknown producer.
2. Find the module's reverse import closure in the baseline graph. Include tests, independent clients and callers of the generated umbrella. A direct local `import all` consumer requires full verification. The scope is a plan. It does not imply that the callers have run.
3. Match the original module's public, server, private and two IR artifacts against the receipt. For older receipts with no artifact index, first recompile the original source and compare all five files byte for byte. The pinned toolchain, Lake setup, dependency objects and receipt must still be trusted.
4. Compile the proposal in a temporary directory, with the original module identity and options, normal import resolution and fatal warnings. Reject unsupported plugins or dynamic libraries. Require byte-identical public `.olean`, `.ir` and `.ir.sig` files. Server metadata such as source ranges may change.
5. Require identical imports and declaration order. Check that the theorem is exported. Compare the entire private declaration table, including types and all other available bodies. Only the named theorem value may differ. Compare the exact sorted sets of direct constant references per declaration. A valid proof with a different reference set needs a fresh baseline.
6. Import prerequisites without the target module, replay the whole edited module in Lean's kernel and compare every replayed record. Reject unsafe, partial, duplicate and axiom declarations in that module. Compute transitive axioms for the target and all module declarations. The only allowed axioms are `propext`, `Classical.choice` and `Quot.sound`. Check the source, receipt and old artifacts again before returning.

## When to run the full suite

A nonzero exit means no incrementally checked result. A change to a type, a dependency edge, imports, compiler settings, generated inputs or a second proof needs a broader check. Regenerate the snapshot from a clean pinned revision with new measurements. Avoid editing the recorded hashes to make a comparison pass.

Even a passed check runs no downstream test suite, paper-specific audits, full project replay or independent mathematical review. Import graphs cannot describe arbitrary compile-time file reads, metaprograms, private dependencies of legacy clients or external resources. Rerun the complete verification on the new snapshot for release. Use a clean isolated build as required by the project.

For a controlled proof-only experiment, compare the feedback to the fully verified edited build with [compare_edit.py](../scripts/compare_edit.py).

```bash
python3 scripts/compare_edit.py "$base" /path/to/verified-edit "$work/feedback.json"
```

The comparison requires exactly one changed graph source, identical imports, build inputs, audit script, interface, reference observations and steps. It also checks the original and new private object hashes against both full builds. Timing uses the CLI's monotonic elapsed seconds. The script expects both builds and their local evidence to be available and trusted.
