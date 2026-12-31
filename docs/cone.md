# Declaration dependencies and experimental pruning

Use `cone` on a trusted, already compiled koakuma candidate. It invokes Lake, Lean and the candidate's dependency check. Use a controlled environment for projects you did not write. Keep JSON reports outside the candidate. A current build, trusted dependency checkouts and intact inventory are required. A verification receipt is optional.

```sh
# Use the original selection from a previously built candidate.
koakuma cone ../candidate > ../report.json

# Alternatively name one or more exact public theorems.
koakuma cone ../candidate --theorem Mini.answer --theorem Mini.second > ../pair.json
```

Repeated `--theorem` arguments replace the original selection. Presets with no selected declarations require explicit names. Each root must be a local theorem in the private environment and visible through ordinary public imports. Missing names, definitions, external declarations and hidden roots fail. Analysis does not edit the source, create a verification receipt or change the module closure used by `export`.

## Reading the report

The `koakuma-cone-v1` JSON object identifies the original revision, inventory digest, target names and local module boundary from `provenance/public-modules.txt`. This is the same set that the snapshot's public interface check observes. For a LeanGeometry candidate the boundary excludes vendored packages and test modules. For a portable candidate it covers the listed local modules.

| Field | Meaning |
| --- | --- |
| `local_records`, `reachable_local` | Counts of private-environment records in scope and distinct reachable local declarations |
| `nodes` | Reachable local declarations keyed by Lean name, including private and generated helpers |
| `type_refs`, `proof_refs` | Direct constant references in the type and theorem proof respectively. The same name may occur in both lists. |
| `value_refs`, `structural_refs` | Direct non-theorem body references, including opaque bodies, and structural links for inductives, constructors and recursors |
| `type_closure`, `proof_closure` | Union across roots, classified by the first edge from a target. Subsequent steps follow all four kinds of reference. A declaration may occur in both closures. |
| `external` | Pairs of constant name and provider module at the boundary. References beyond these leaves are not expanded. |
| `public_axioms` | Transitive axioms from Lean's public module record for this declaration. An empty list means no recorded axioms. A null value identifies a hidden helper. |
| `nonstandard_target_axioms` | Reported target assumptions outside `propext`, `Classical.choice` and `Quot.sound`. Analysis reports these for inspection. Pruning rejects them. |

For instance, if the type of `Mini.answer` mentions `Mini.seed` and its proof invokes `Mini.base`, then `Mini.seed` is in the type closure and `Mini.base` in the proof closure. A reference to `Mini.seed` in the type of `Mini.base` puts it in both closures.

The graph describes compiled terms. Syntax, notation, attributes, elaboration, tactics, generated code, scripts, source comments and resource dependencies may require more than the graph shows. Reachability alone cannot justify deleting source commands. The imported compiled data and its correspondence to the sources are trusted under Lake's ordinary freshness checks. This observation does not replay the kernel, audit arbitrary code or establish the original paper's assumptions.

## Narrow pruning experiment

```sh
koakuma cone ../candidate --prune-to ../filtered > ../pruned.json
(cd ../filtered && lake --no-cache build --wfail)
```

This optional mode currently accepts a portable, core-only selection with its original target set, generated driver, no additional test modules and no additional resources. The output directory must be new, with an existing parent outside the candidate. Package-backed projects, including the paper presets, support analysis only.

The experiment uses declaration ranges from the private Lean environment. It considers only unreachable single-line theorem commands beginning at column zero. Supported lines start with `theorem `, `public theorem ` or `private theorem ` and end exactly at the reported end column. The tool replaces the complete line with a blank line to preserve later source coordinates. It keeps definitions and multi-line declarations. An unsupported proposed deletion, duplicate range, empty change or ambiguous name stops the experiment.

The tool rebuilds a fresh temporary project with warnings treated as errors and no inherited Lean paths. It imports the original and rebuilt modules from separate build directories and compares each retained public and private constant, including structurally compared types and available values. It checks ownership, record counts, the removal list, the selected dependency graph and public axiom observations. A failure at any of those stages leaves the requested output absent. For example, a surviving `#check` command may still need a proposed deletion.

On success the new project includes its sources, pinned toolchain, Lake files, license, generated test driver and `cone.json`. The report records removed declarations with module and original position, hashes of copied project inputs and performed checks. It omits the original verification scripts and receipts, which belong to the unmodified snapshot. Preserve that snapshot for provenance. This partial experiment makes no claim of minimality, equality of elaborator state, full-paper acceptance or release approval.

Run `bash tests/cone.sh` after a debug build to exercise both successful and rejected cases using only Lean core.
