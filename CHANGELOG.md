# Changes

## 1.0.2

- Display `Koakuma 1.0.2` in version output on all five platforms. The command stays `koakuma`, and the `lean-paper-export` alias still works.
- Use Koakuma consistently in help, documentation, build records and notices. New exports include the updated notice, so their inventory hashes can differ from earlier exports.
- Check both unpacked executables against the exact display name and version during packaging.

## 1.0.1

- Fix nested snapshot inventory checks on Windows. Retain strict validation of paths supplied by the user.
- Keep embedded scripts on LF line endings and choose Python for the host platform. Re-export to update previously generated scripts.
- Provide [prebuilt packages](INSTALL.md) with a standalone demo, dependency notices and checksums. The release workflow tests each extracted package.

## 1.0.0

First public source release. The following development milestones are bundled together. They do not identify separate published tags.

| Milestone | Included behavior |
| --- | --- |
| 0.6 | [Reverse dependencies](docs/incremental.md) for retained modules, tests, clients and generated roots |
| 0.7 | [Targeted Mathlib cache planning](docs/prefetch.md), explicit fetch and trusted local build reuse |
| 0.8 | [Batch selection](docs/worker.md) with a shared declaration index and a Lean process per identical request group |
| 0.9 | [Type and proof dependencies](docs/cone.md), opt-in experimental pruning on restricted Lean-core projects |
| 1.0 | Fresh proof compilation, module kernel replay, receipt-bound artifacts, [public demo](docs/getting-started.md), CI and [comparison protocol](docs/benchmarks.md) |

The CLI preserves the legacy command name. A full successful run now records local module artifact hashes. A prior successful verification may still be used with `--against`. A proof check using pre-1.0 evidence recompiles the baseline module before trusting its artifacts. Snapshots now include Koakuma licensing files and the source project's root NOTICE if present. Re-exporting a historical preset therefore changes the overall inventory. Verification evidence stays attached to the exact historical tree.

The proof check is local feedback. Only `verify --run` records a new full run. Declaration pruning is experimental. Ordinary export keeps complete files. No registry upload, binary distribution, automatic push or mathematical acceptance is performed by the tool.
