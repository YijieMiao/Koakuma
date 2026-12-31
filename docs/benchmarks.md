# DLS and KAWA proof-edit experiments

Koakuma 1.0 was tested with two Mathlib-only snapshots on Apple Silicon with 16 GB of memory, Lean 4.36.0 and the same [pinned Mathlib](https://github.com/leanprover-community/mathlib4/tree/fc4f59e577feb1a4956671bc04ac18aaaf8cd842). See the [adapter reference](lean-geometry.md) for the two configurations. The KAWA experiment covers the main library and its lecture checks only. Its preset requires a local source revision. The [core-only demo](getting-started.md) is publicly reproducible without either research checkout.

## Time to feedback

Each edit changed the proof term of one theorem and left its statement intact. The control reused a copy of a previous successful build and reran the entire generated verification script. Lake rebuilt just one source module in each project. The fast command used a separate copy of the same baseline. It recompiled the baseline module because the historical receipts predate artifact binding. It then compiled the proposal and replayed the edited module. Both runs excluded network and parent checkout access.

| Project | Affected graph nodes | Full steps | Full run | Module feedback under load | Full / feedback |
| --- | ---: | ---: | ---: | ---: | ---: |
| DLS | 10 | 13 | 449 s | 37.18 s | 12.1× |
| KAWA | 39 | 18 | 1704 s | 122.45 s | 13.9× |

These ratios describe time to local feedback, with different coverage. They are single observations under overlapping workloads, including the two controls. The full verifier used the pre-1.0 runner on the historical snapshot, with one lane for DLS and two for KAWA. The full times use monotonic whole seconds reported by the verifier. Calendar time included a clock discontinuity and is excluded. Neither absolute timings nor ratios are controlled comparisons against other tools. The control already uses Lake incremental compilation. The main saving comes from postponing unrelated audits.

After the controls finished, three serial reruns per project used a release build compiled from a clean source preview. All times in the next table are seconds. Compilation covers the proposed source alone. Feedback includes the baseline checks, compilation, private comparison, kernel replay and final checks. Export is a separate command.

| Project | Feedback samples | Median feedback | Median compile | Median cached export |
| --- | --- | ---: | ---: | ---: |
| DLS | 26.96 / 28.36 / 20.40 | 26.96 | 3.45 | 0.8043 |
| KAWA | 58.71 / 56.80 / 60.38 | 58.71 | 5.29 | 0.7705 |

## Correctness controls

- DLS edited `LeanGeometry.QValued.dls_separable_banach_embedding`. The new proof bound the existing isometry before applying it. All 493 project modules replayed. An alternative valid proof introduced four extra references. Both full and module checks rejected it, despite identical public observations.
- KAWA edited `KAWA.IsKahlerRicciFlowOn.volume_growth_iff_numericalDimension` with an intermediate fact. The control ran all 202 lecture clients and replayed all 317 main modules directly. For the adapted third-party library, 1,362 modules replayed directly and 21 hit their time limit. Independent recompilation and record comparison matched for all 21. That exception applies to the adapted library alone.
- Every measurement matched the independent full build byte for byte on the public module, both IR files and the new private proof object. Interface and reference tables and full main replay logs matched the originals. The only transitive axioms in both targets were `propext`, `Quot.sound` and `Classical.choice`. Full controls each list one compiler-generated partial record separately.
- [compare_edit.py](../scripts/compare_edit.py) checks paired artifacts and measurements. [incremental.sh](../tests/incremental.sh) tests the new artifact-bound receipt path and refusal cases on a small project. Feedback never certifies the full paper.

## Export alone

Run `python3 scripts/benchmark_mathlib.py --repo "$REPO" --rounds 5` with both source revisions available. Each trial writes a fresh candidate and both reports. Graph, plan and inventory must be identical across cache modes. The benchmark excludes dependency download, compilation and audits.

| Project | Disabled cache | Empty cache | Five warm runs, median |
| --- | ---: | ---: | ---: |
| DLS | 3.95 s | 1.89 s | 0.8043 s |
| KAWA | 1.64 s | 2.03 s | 0.7705 s |

Independent Git and import checks covered 3,087 original files and 3,032 headers in the 1.0 exports. The new snapshots include extra license and attribution files. A historical run does not certify that new inventory. See [design references](design.md) for the techniques evaluated.
