# Export your first Lean theorem

Start with [a four-module Lean project](../examples/standalone). It proves that
doubling distributes over addition. You will export the theorem, the definition it
uses and a separate test that applies it twice. The example uses only Lean core.

## Run the demo

Use a Bash shell on Linux or macOS. Put Git, stable Rust with Cargo, Python 3.11+
as `python3`, and elan with its `lean` and `lake` commands on your path. Run
these commands from the koakuma repository root. The initial toolchain and Cargo
downloads may need network access.

```bash
elan toolchain install leanprover/lean4:v4.36.0
cargo build --locked --release
bash tests/demo.sh --keep
```

The [script](../tests/demo.sh) creates a temporary repository with a synthetic
commit and no remote. It builds the project, selects `Doubling.twice_add`, exports
the snapshot and moves the original checkout before rebuilding. The URL
`https://example.org/doubling` is a placeholder for attribution. The demo
does not contact it. Omit `--keep` to clean up the temporary directory on exit.

Look for `Demo passed` and three retained modules. The script prints the directory
after `Keeping demo files in`. Set `work` to that directory to inspect the result.

```bash
work="/path/printed/by/the/demo"
cat "$work/selection.toml"
cat "$work/reports/graph.json"
cat "$work/snapshot/KoakumaTests.lean"
cat "$work/snapshot/.lake/paper/verification.json"
```

| Module | Why it appears or is left out |
| --- | --- |
| [Doubling.Add](../examples/standalone/Doubling/Add.lean) | Defines the selected theorem |
| [Doubling.Base](../examples/standalone/Doubling/Base.lean) | Imported by `Doubling.Add` for `twice` |
| [Doubling.Check](../examples/standalone/Doubling/Check.lean) | Included explicitly with `--test` |
| [Doubling.Zero](../examples/standalone/Doubling/Zero.lean) | Shares the definition but neither selected module imports it |

In the graph, follow `parents` from a dependency to a root. A root has a null
parent. The exporter copies complete files, so selecting one theorem retains
other declarations in its module. The generated `KoakumaTests.lean` imports
the selected modules and checks the theorem and its axioms.

## Repeat the export by hand

The kept demo contains the original clean, built checkout in `original`. Run the
following commands in the same shell. Each run needs fresh output paths outside
the source tree. The temporary parent directory keeps your other runs intact.

```bash
tool="$PWD/target/release/koakuma"
repo="$work/original"
out=$(mktemp -d)

"$tool" select --repo "$repo" --name Doubling --paper "Doubling natural numbers" \
  --url https://example.org/doubling --theorem Doubling.twice_add \
  --test Doubling.Check -o "$out/selection.toml"
"$tool" export "$out/selection.toml" --repo "$repo" \
  --reports "$out/reports" -o "$out/snapshot"
"$tool" verify "$out/snapshot"
"$tool" verify "$out/snapshot" --run
cat "$out/snapshot/.lake/paper/verify.log"
```

The first verification checks files against the included inventory. The second
executes the generated build, tests and audits. Look for matching source and
candidate measurements, and the axiom report for `Doubling.twice_add`.
The JSON report records each step. Keep the complete `.lake/paper` directory
separately if you need evidence of this run.

## Use a project you trust

1. Start with a clean Git checkout at the intended commit. The example layout
   uses a tracked `LICENSE`, `lean-toolchain`, a static `lakefile.toml` and
   `lake-manifest.json`. Build the library and any requested test modules
   with `lake build --wfail`. Check `git status --short` afterward.
2. Replace the repository, project name, paper description, source URL and
   fully qualified theorem name in the commands above. Supply a public HTTPS
   URL without credentials. Repeat `--theorem` for additional names. Omit
   `--test` if you have no separate test module.
3. Review `selection.toml` for the source revision and requested roots.
   Inspect the proposed files with
   `"$tool" plan "$out/selection.toml" --repo "$repo"` before exporting.
   Select again when your source revision changes.
4. Review the resulting files, licenses and provenance before sharing. A
   selection is marked `partial`. Its checks cover the chosen scope. A claim
   about an entire paper requires a separate comparison with the paper.

Selection and rebuilds execute project code. Use an isolated environment with
no sensitive files or credentials for unfamiliar projects. A matching local
inventory alone cannot authenticate the sources. The demo runs in a temporary
directory on your machine and provides no execution isolation.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Missing theorem or stale target | Run `lake build --wfail` for its library and verify the exact public name. Selection reads the built `.ilean` index. |
| Output path rejected | Use new names under an existing directory outside the source checkout. Keep reports separate from the snapshot. |
| Wrong Lean version | Run `lean --version` from the project directory and check its `lean-toolchain` against the installed elan toolchains. |
| Verification failed | Inspect `.lake/paper/verify.log` and the first failed step in `.lake/paper/verification.json`. Early inventory failures appear directly in the terminal. |

See the [README](../README.md) for the supported layouts and verification modes,
or [CONTRIBUTING](../CONTRIBUTING.md) to run the test suite.
