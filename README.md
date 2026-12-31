# koakuma

Extract a Lean 4 theorem or a paper from a pinned Git tree, build a standalone Lake project and check an edited proof against a verified snapshot. The Rust CLI keeps source modules intact, including their original import order. It records the selected tests, clients, dependency locks and source hashes.

[Run the demo](docs/getting-started.md) · [Check one proof](docs/incremental.md) · [Benchmarks](docs/benchmarks.md) · [Design](docs/design.md) · [Contribute](CONTRIBUTING.md)

## Quick start

Use stable Rust with Cargo, Git, Bash, Python 3.11+ and elan. The integration suite targets Lean 4.36.0 on Linux and macOS. KAWA also needs Node.js. The Cargo package is named `koakuma-lean`. Build from this source tree. The `lean-paper-export` alias uses the same implementation.

```sh
elan toolchain install leanprover/lean4:v4.36.0
cargo build --release --locked
bash tests/demo.sh --keep
```

The demo exports `Doubling.twice_add` with a definition and a client. It moves the source checkout out of the way, rebuilds the snapshot and runs nine checks. It needs no Mathlib download or paper sources. For your own project, see [select](#other-lean-projects).

## Workflows

| Task | Command | Result |
| --- | --- | --- |
| Find declarations in a trusted built project | `select` or [`select-batch`](docs/worker.md) | Measured configurations with exact roots |
| Inspect a pinned revision | `analyze`, `plan` | Import graph and file inventory |
| Package source modules | `export` | A new directory with a standalone Lake project |
| Plan Mathlib downloads | [`prefetch`](docs/prefetch.md) | Cache roots, with optional `--fetch` |
| Find callers or test one edited proof | [`impact` and `check`](docs/incremental.md) | Reverse dependencies and module-level feedback |
| Inspect statement and proof dependencies | [`cone`](docs/cone.md) | Declaration graph and optional experimental Lean-core pruning |
| Rebuild, audit and record | `check DIR MODULE --source FILE --theorem NAME` | One proposed proof against a trusted, built baseline | No |
| `verify DIR --run` | Local verification evidence in `.lake/paper` |
| Record a local candidate | `freeze` | A local manifest, subject to review |

Run project code only in a trusted or isolated environment. Only `verify --run` issues a new full verification report. The CLI never publishes a repository. See [the release notes](CHANGELOG.md) for the scope of 1.0.

## Paper presets

The [DLS preset](examples/dls.toml) uses [this source revision](https://github.com/YijieMiao/LeanGeometry/commit/2cf9e6e22ed93b67e1969d3c39698acfc59227fc). The [KAWA preset](examples/kawa.toml) is a library-scope benchmark tied to a local revision. Do not assume that its commit is available in a public clone. Use the standalone demo or DLS for a public example. A new revision requires fresh source measurements.

Set `REPO` to a local LeanGeometry checkout containing the pinned revision. The destination and reports directories must be new, with existing parents outside the source checkout.

```sh
tool=target/release/koakuma
REPO=/path/to/LeanGeometry
"$tool" export @dls --repo "$REPO" --output ../dls-candidate \
  --reports ../dls-reports --timings
"$tool" verify ../dls-candidate
```

Omit `--reports` to write only the snapshot. The graph is also in `provenance/dependency-graph.json`. Timings go to stderr. The exporter reads tracked bytes at the configured SHA. It leaves the source checkout unchanged. Create a Git repository for a reviewed preview separately.

### One-command paper export

From a local clone with the pinned Git objects, export either preset directly. These commands create separate clean source directories. The cache is optional, trusted, shared across runs and kept outside the source and candidates.

```sh
"$tool" export @dls  --repo "$REPO" --mathlib-only --cache-dir ../headers -o ../dls-only  --timings
"$tool" export @kawa --repo "$REPO" --mathlib-only --cache-dir ../headers -o ../kawa-only --timings
python3 scripts/check_mathlib.py --repo "$REPO" ../dls-only
python3 scripts/check_mathlib.py --repo "$REPO" ../kawa-only
```

The embedded presets are the two TOML examples at build time. Use a file path to change scope. In Mathlib-only mode the sole direct Lake requirement is Mathlib. Its own transitive Git packages remain pinned. The exporter reads the exact Mathlib Git object from `.lake/packages/mathlib` and checks the transitive locks against that revision. When DLS needs TauCeti it also reads the locked Git objects from `.lake/packages/TauCeti`. A prepared source clone is required. The candidates contain no links to these directories. No automatic network access or source compilation occurs during export.

* The DLS preset embeds 472 required TauCeti source modules and the license. Git blob IDs, the original paths and the source revision are recorded for every copied file. Text hints batch Git reads. Lean determines the actual closure, including further imports missed by the hints.
* The KAWA preset embeds 1,383 maintained DifferentialGeometry modules with their original options and credit files. Its adapted replay checks the objects in the single project's build directory. The project replay stays unbounded.
* Both preserve theorem and test sources byte for byte. This is module-level extraction. Non-Mathlib mathematical inputs still exist and need attribution. An install without network access requires a separate provision of the locked packages and toolchain.

The optional `--cache-dir` indexes import rows by Git blob ID, Lean version, toolchain and header helper. Entries remember whether the strict parser agreed. Changing roots recomputes reachability and promotes newly reached rows through both parsers. A damaged file is discarded and rebuilt. Only use a cache that you control. Omit the option for a fresh parse. The cache cannot certify a build, kernel replay or mathematical result.

### Select theorems or paper items

`select` uses a trusted, clean Git checkout at HEAD with a current Lake build. It runs Lake and Lean, reads the local declaration index, checks the compiled declaration kind and public visibility, rejects nonstandard transitive axioms, then measures the public interface and private dependency edges. The resulting config is pinned to HEAD. The source URL defaults to the HTTPS origin. Supply `--url` explicitly for an SSH or local clone. Use `--export-to` for a candidate in the same pass.

```sh
"$tool" select --repo "$REPO" --name KAWA-41 --paper 'Tosatti KAWA, item 4.1, partial' \
  --list "$REPO/papers/Tosatti-KAWA/docs/progress.tsv" --row 4.1 \
  --mathlib-only --cache-dir ../headers -o ../kawa-41.toml --export-to ../kawa-41

"$tool" select --repo "$REPO" --name DLS-410 --paper 'De Lellis and Spadaro, item 4.10' \
  --list "$REPO/papers/DeLellisSpadaro-QValuedFunctionsRevisited/Checklist.md" \
  --namespace LeanGeometry.QValued --row 4.10 --mathlib-only \
  --cache-dir ../headers -o ../dls-410.toml --export-to ../dls-410
```

Use repeatable `--theorem Namespace.name` or `--list names.txt` with one qualified name per line. Blank lines and lines starting with # are ignored. Structured input supports a tab-separated ID/declarations table with space-separated names, or the DLS Markdown table with linked names. Repeat `--row` to request multiple exact IDs. A row with missing declarations or non-theorems fails. Only use `--namespace` for names relative to that namespace. Repeat `--test` to retain explicit test modules. Subsequent exports from the config reuse the measurements. A change of revision requires a new selection.

Selected theorem candidates have partial status even when their checks pass. Generated import and axiom probes exercise the named results. A paper's independent clients, obligations, replay, documentation, licensing review and author sign-off still require explicit attention. The full presets retain their original audit programs.

### Other Lean projects

For a trusted built Lean 4.36 project with a versioned toolchain, tracked LICENSE and a static lakefile.toml, try

```sh
"$tool" select --repo "$REPO" --paper 'A paper' --name Sample \
  --theorem MyLibrary.some_theorem --test MyTests.Basic \
  --url https://example.org/project -o ../sample.toml --export-to ../sample
```

The portable profile supports multiple declared libraries, relative package and library srcDir, roots, standard globs, a generated KoakumaTests driver, core-only projects and locked Git packages. Handwritten configs opt in with `portable = true` and list exact entry, roots and optional test modules. The portable profile retains the original module files, including any imported umbrella. Dynamic lakefile.lean programs, custom build hooks, unknown external namespaces, arbitrary path providers, quoted identifiers and nonstandard output layouts are outside this profile. Keep extra resources explicit. Inspect generated files before distribution. See tests/portable.sh for a complete example requiring only Lean core.

### Pick the check that answers your question

| Command | What it checks | Fresh run recorded |
| --- | --- | --- |
| `verify DIR` | File inventory and hashes, excluding Git and Lake metadata | No |
| `verify DIR --against EVIDENCE` | Identity with an earlier trusted successful run, exact ordered steps, logs, observations and replay records | No |
| `verify DIR --no-build` | Existing Lake targets and dependency checkouts in a trusted prepared copy | No |
| `check DIR MODULE --source FILE --theorem NAME` | One proposed proof against a trusted, built baseline | No |
| `verify DIR --run` | Full generated verification script, including the selected clients and audits | Yes |

To check a new byte-identical export, keep a trusted copy of the complete `.lake/paper` directory from a successful run, outside the source tree. Pass that directory, or the previous verified project directory, to `--against`. This path reads evidence only. An inventory change, missing step, differing observation or damaged log fails the check. Previous receipts are unsigned. Keep them separately under your control. This establishes correspondence to the earlier local check. It cannot establish the authenticity of an unknown receipt, inspect a new machine's toolchain, or replace a release rebuild.

For a trusted project with its build directory present, `--no-build` invokes Lake with compilation and cache downloads disabled, then checks package path, Git origin, revision and cleanliness. This preflight uses Lake's ordinary freshness criteria and runs project tooling. Supply isolation yourself. A stale target stops the preflight. For an incremental run in that working copy, use `--run` and keep `.lake`. Lake may reuse fresh build targets. The audit steps still run, so preserve earlier evidence before doing this. A newly exported revision needs its own verification.

For final delivery run the complete verification in a new isolated copy with no project artifacts. The feedback commands cannot turn an unchecked copy into a locally verified one for `freeze`.

### Rebuild a trusted snapshot

Start with an empty project cache in a VM or runner without access to the parent project. The caller supplies the isolation. The exported sources contain all scripts needed for this step. Rust is optional for readers.

```sh
cd ../kawa-candidate
export LEAN_NUM_THREADS=2
bash scripts/ci.sh
```

The CI script requires a fresh checkout. It clears inherited Lean paths, verifies the inventory, fetches the locked dependencies and Mathlib cache, then runs `bash scripts/verify.sh`. With dependencies provisioned independently, run the verification script directly. For a machine-readable report use the Rust CLI from the tool directory after provisioning, in place of invoking the verification script directly.

```sh
target/release/koakuma verify ../kawa-candidate --run
cat ../kawa-candidate/.lake/paper/verification.json
```

* `verify` alone checks the exact file set and SHA-256 values, including generated files. It skips Git metadata and Lake build directories. Store a trusted external copy of the inventory digest. Checksums by themselves are unauthenticated.
* `verify --run` executes trusted project code. It captures the output in `.lake/paper/verify.log`, tracks steps in `.lake/paper/steps` and records the exit code, elapsed seconds and per-step results. Build failures stop later checks. An interrupted run can leave a running report. Use the steps and process state to check it. A rerun replaces local observations, so preserve earlier evidence outside the checkout.
* `freeze DIR` requires a matching successful local run and writes a new `provenance/freeze.json` once. This records a local candidate. It creates no Git commit, tag or remote and grants no mathematical or publication approval. Neither the log nor the receipt is a signature.

### Parallel verification on KAWA

Use `target/release/koakuma verify ../kawa-candidate --run --jobs 2` on a trusted KAWA snapshot generated by this version. The default is one lane. This is a limit on overlapping audit processes. `LEAN_NUM_THREADS` controls the build separately. Choose one lane on memory-constrained machines, for older snapshots or for DLS. Do not run two verifiers on the same directory.

Once both source measurements match, the optional second lane starts the independent adapted Qin replay on the completed build. The foreground continues with the axiom checks, independent clients, lecture audits and the full, unbounded project replay. Its progress is in `.lake/paper/verify.log`. The second lane writes `.lake/paper/adapted.log` and `adapted.err`. The verifier joins the lane and checks its exit status at the usual `adapted` step, then reconciles timeouts and rechecks inventory. The ordered log records a joined step when its output is collected. An early foreground failure waits for the second lane to finish and cannot produce a passing receipt. Each verification runs the checks anew.

### Configure a full LeanGeometry paper manually

Start with `koakuma init --paper MyPaper --output paper.toml`. Replace **all** DLS example values, including the URL and the source edition. The URL is attribution supplied by the operator. Verify it against the Git remotes. The input requires a full Git commit, a LeanGeometry entry point included in the roots, registered tests and at least one independent client. Use a trailing dot for a test namespace prefix. List exact paths for auxiliary resources. `qin` enables the pinned DifferentialGeometry adapter. `kawa_audit` opts into the Tosatti checks. `replay` names explicit roots for the supplied replay driver.

Run `analyze` and review `plan` first. Baseline measurements require the matching **clean and already strictly built** source checkout. Check dependency locks and run the relevant original clients there. Capture source hashes outside that checkout.

```sh
python3 scripts/measure.py paper.toml --repo "$REPO" --output ../source-measurements
```

Record the two printed SHA-256 values in the TOML after reviewing the module list. A previously recorded mismatch fails the command. Never replace expected hashes using an export that failed comparison. A missing measurement permits a preview but prevents a successful full verification.

### How to audit a selection

Git supplies immutable blobs in one buffered batch. A private temporary byte pack and offset index feed one pinned Lean process. It applies `Lean.parseImports'` (the scanner behind `--deps-json`) to all indexed modules, then independently runs `Parser.parseHeader` on the closure and test registry. Blocks of 64 headers are processed with up to four workers and consumed in input order. Errors, missing rows or mismatches abort extraction. No parsed graph or verification receipt is reused across invocations. Full source files and import flags are retained. Follow `parents` from a module to a null entry for a shortest retention path. For example, the DLS entry imports `LeanGeometry.GMT.QValued.Dirichlet`, which imports `LeanGeometry.GMT.QValued.DLSTheorem08`. Test and independent client roots count too. The graph records external imports separately. Lake checks their actual availability during the build.

| Artifact in provenance/ | Meaning |
| --- | --- |
| source-revision.json | Commit, source edition, roots, clients, audit switches and expected source hashes |
| dependency-graph.json | Imports, paths, providers by namespace, parent map and original test registrations selected |
| exported-modules.json | Preserved inputs, original Git modes, blob IDs and byte digests |
| adaptations.json | Root, driver, manifest and Lake file replacements |
| public-modules.txt | Exact module list for the two Lean observations |
| licenses.json | Included licenses, notices and third-party credit records |
| checksums.sha256 | All shipped inputs except the checksum file itself and any subsequent local freeze receipt |

**Verification scope.** Each example builds library and tests with fatal warnings, checks package origins, revisions and lookup paths, runs the test driver, compares exported declarations including types, available definitions and transitive axioms, and compares the outgoing constant sets of all local library records including private ones. It also runs LibraryAxioms and independent clients. The probes compare serialized observations. Metadata is ignored. A matching graph alone cannot certify a proof or the interpretation of a paper.

KAWA adds both lecture audit tables, registered text client runs, catalog and explorer checks, project kernel replay and adapted Qin replay with timeout reconciliation. The original third-party tree and the separate supplementary research build are outside the snapshot. DLS uses the same core with its own test list, three independent clients and a project replay. In default mode it uses TauCeti from the Git lock. Both default exports keep the full set of Git locks from the source. A retained package need not have a direct import.

**Limits of the LeanGeometry profile.** This adapter understands the two LeanGeometry TOML layouts and the maintained subset of the Qin path package. Unknown local imports and conflicting providers are errors. Other layouts, dynamic resource discovery and declaration-level minimization need additional work. The new root publicly reexports the configured entry only. The original source tree, its historical links, unselected projects and a self-contained offline copy of all Git dependencies are outside scope. Historical documentation is preserved as evidence and may link back to the source revision. Perform the separate license, source, independent review and release checks before distribution.

### Development tests

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --locked
export KOAKUMA_BIN=target/debug/koakuma
for script in tests/*.sh; do bash "$script" || exit 1; done
# Optional, with the two paper presets available locally
python3 scripts/benchmark_mathlib.py --repo "$REPO" --rounds 5
```

For a local comparison with the previous release, run

```sh
python3 scripts/benchmark.py --before /path/to/old/lean-paper-export \
  --repo "$REPO" --rounds 5 examples/kawa.toml examples/dls.toml
```

This alternates which version runs first, always exports to fresh temporary directories, and compares direct export and the three-output workflow. It verifies each inventory, graph, plan, and file set. Only the generated README, verification driver and their inventory digest may differ across versions. It excludes build and replay time.

The small end-to-end test builds a Lean-core-only fixture and its export separately, compares observations, exercises the freeze refusal on a repeated write, and prints its temporary evidence directory. The pilot configurations require the real repository and much longer builds.

[PaperInterface.lean](lean/PaperInterface.lean) and [Worker.lean](lean/Worker.lean) adapt the LeanGeometry interface audit. See [NOTICE](NOTICE) for attribution and [LICENSE](LICENSE) for Apache 2.0. Generated snapshots carry their source licenses and koakuma notices. External projects and dependencies retain their own terms.
