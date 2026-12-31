# Selecting several theorem sets

Use a trusted local Git checkout with a clean working tree, its pinned Lean 4.36.0 toolchain and a current Lake build. Both `select` and `select-batch` execute local project tools. Neither performs an independent rebuild. Keep results and any header cache outside the checkout.

For several selections from the same checkout, save a TOML file such as `jobs.toml`.

```toml
[[jobs]]
name = "ResultA"
paper = "Example, Lemma A"
theorem = ["Probe.a"]
output = "a.toml"

[[jobs]]
name = "ResultsBC"
paper = "Example, Lemmas B and C"
theorem = ["Probe.b", "Probe.c"]
output = "bc.toml"
export_to = "bc-candidate"
```

```sh
koakuma select-batch jobs.toml --repo "$REPO" --url https://example.org/fixture --timings
```

Use actual theorem names and a public attribution URL. The default URL comes from the HTTPS origin. The shared options are `--repo`, `--url`, `--cache-dir` and `--mathlib-only`. File paths in the manifest are relative to the calling directory. All outputs must be distinct, new and have existing parents.

Each job requires `name`, `paper`, `output` and at least one theorem from `theorem`, `list` or both. Use `list = "progress.tsv"`, `row = ["4.1", "4.2"]` and optional `namespace` for the same checklist formats accepted by `select`. Additional test modules go in `test = ["MyLibrary.Tests"]`. The optional `export_to` writes a candidate. Every result has partial status. Run the candidate's complete verification separately.

## Scope and reuse

A batch contains 1–256 jobs. The selector scans the built `.ilean` indexes once across all requested names. On Lean 4.36 it can skip the large references section when the parsed declaration map rules out a match. Each hit needs an exact module and declaration match and unique owner. Index files only locate candidates.

Jobs with identical sorted owner modules and the same ordered test list share one graph resolution and one Lean worker. Different groups run separately, even when two closures would overlap. This prevents a wider group from changing the public exports of a narrower group. Use `--timings` to see the group count and number of queries per process.

For every group, Lake first checks the required targets with `--no-build`. One bounded Lean process imports the ordered modules in exported mode, then in private mode. It serializes the entire public interface and the full private edges, including duplicate records. The worker matches each public theorem against the original declaration in the same module, checking its type and universe parameters. Every answer uses the transitive axiom array from the public interface. The allowed axioms are `propext`, `Classical.choice` and `Quot.sound`. Exact observation bytes, including final newlines, determine the two SHA-256 values.

The worker reads a prewritten stream of numbered JSON requests, emits one reply per request and exits. It opens no socket and retains no state across invocations. A failed process, missing or extra reply, wrong owner, unexpected axiom, incomplete capture or changed source checkout interrupts selection. No job is published until all groups have passed measurement, packaging and the final checkout check. Filesystem errors during the final writes can still leave some outputs. Work in a quiet checkout and avoid concurrent rebuilds. The trusted build and Lake freshness test cannot establish the integrity of arbitrary prebuilt objects.

Both observations use temporary files. The worker can map both import levels during one process lifetime. Multiple `export_to` jobs also keep their prepared candidates in memory through the final source check. For large snapshots, select the configs in one batch and export them separately.

## Regression test

Run `cargo build --locked` and `bash tests/worker.sh`. The synthetic Lean-core project compares the two observation files byte for byte with the independent standalone scripts. It checks two target replies against `Targets.lean`, both configuration digests, candidate inventory and failure paths for an unsupported axiom, a definition, a missing object and a dirty checkout. The observation scripts shipped with a snapshot remain independent of this selection worker.
