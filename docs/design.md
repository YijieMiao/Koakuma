# Why these checks are separate

A proof editor, a theorem search engine and a source exporter can share data structures while answering different questions. Here are the open-source designs that informed Koakuma and the tests used to check the resulting behavior.

| Reference | Design choice in Koakuma | Regression |
| --- | --- | --- |
| [lean-pkg extraction](https://github.com/lean-pkg/lean-pkg/blob/main/docs/extract.md) | Plan a file allowlist, record Git provenance and keep evidence outside the source inventory. | [Pinned export and tamper checks](../tests/pilot.rs) |
| [import-graph](https://github.com/leanprover-community/import-graph) | Traverse the reverse import relation through tests and clients. Retain the original metadata, including meta imports. | [Generated umbrella regression](../src/delta.rs) |
| [Mathlib cache](https://github.com/leanprover-community/mathlib4/blob/fc4f59e577feb1a4956671bc04ac18aaaf8cd842/Cache/README.md) | Plan requests from actual imports and preserve the manifest pin. Delegate transitive resolution to Mathlib. | [Cache command and pin checks](../tests/prefetch.sh) |
| [Megaloogle](https://github.com/FilSid/Megaloogle) and [Megalurbo](https://github.com/FilSid/Megalurbo) | Use an index to locate declarations and share a bounded Lean process for equal selections. Recompile proof edits in a separate process and compare the saved module. | [Batch observations against fresh processes](../tests/worker.sh) and [edited proof checks](../tests/incremental.sh) |
| [leagent single-declaration extraction](https://github.com/leanprover/leagent/blob/main/docs/single-decl-extraction.md) | Track type, proof and value dependencies separately. Guard experimental source removal with fresh compilation and retained-record comparisons. | [Pruning regressions](../tests/cone.sh) |

These references describe design ideas. The CLI has no runtime dependency on a search service or a proof editor. The [benchmarks](benchmarks.md) measure Koakuma operations on fixed local inputs. No cross-project speed ranking is implied.
