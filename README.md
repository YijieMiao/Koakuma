# Koakuma — Every proof, with everything it needs.

Koakuma is a command-line tool for sharing Lean 4 proofs. Give it a theorem name and it follows the imports to collect the local source modules in a standalone Lake project. The project records the Git revision and dependency versions so others can rebuild and check the proof outside the original repository.

[简体中文](README.zh-CN.md) · [Walkthrough](docs/getting-started.md) · [Checking proof edits](docs/incremental.md) · [Contributing](CONTRIBUTING.md)

## Download

[v1.0.2](https://github.com/YijieMiao/Koakuma/releases/tag/v1.0.2) · December 31, 2026

Get a [prebuilt archive](https://github.com/YijieMiao/Koakuma/releases/latest) for macOS (Apple Silicon or Intel), Linux (x86-64 or ARM64) or Windows (x86-64). [Verify the checksum](INSTALL.md) and extract the entire folder. Run `./koakuma --version` or `.\koakuma.exe --version` in PowerShell. You can use the CLI without installing Rust or Cargo.

## Try it on a small proof

The [example](examples/standalone/Doubling/Add.lean) proves that doubling distributes over addition. It uses only Lean core.

```lean
public theorem twice_add (m n : Nat) : twice (m + n) = twice m + twice n :=
  Nat.mul_add 2 m n
```

You'll need Git, Bash, Python 3.11+ and elan for the demo. From the extracted folder, run the following in Bash. On Windows use Git Bash with native Windows elan and Python available as `python`. On macOS and Linux use `python3`.

```bash
elan toolchain install leanprover/lean4:v4.36.0
export KOAKUMA="$PWD/koakuma"
if [[ -f "$KOAKUMA.exe" ]]; then KOAKUMA="$KOAKUMA.exe"; fi
bash tests/demo.sh --keep
```

To build from source instead, use stable Rust with Cargo. From the repository root on Linux or macOS, run

```bash
elan toolchain install leanprover/lean4:v4.36.0
cargo build --release --locked
export KOAKUMA="$PWD/target/release/koakuma"
bash tests/demo.sh --keep
```

The demo exports `Doubling.twice_add`, moves the original checkout aside and rebuilds the exported project. The last line should read

```text
Demo passed with 3 modules and 9 verification steps.
```

Open `snapshot/` under the temporary directory printed by the demo. You'll find [the definition](examples/standalone/Doubling/Base.lean), [the theorem](examples/standalone/Doubling/Add.lean) and [a test that uses it twice](examples/standalone/Doubling/Check.lean). The unrelated [zero lemma](examples/standalone/Doubling/Zero.lean) stays behind. Koakuma keeps complete files, so other declarations in a selected module travel with it.

## Export from your own project

Keep `KOAKUMA` set in the same terminal. In a trusted, clean Git checkout with a tracked `LICENSE`, `lean-toolchain` and static `lakefile.toml`, build the library and any tests you want to include. Use the project's usual build command. The example below assumes an HTTPS `origin` and creates a fresh output directory.

```bash
out=$(mktemp -d)
"$KOAKUMA" select --name MyResult --paper "My result" \
  --theorem MyLibrary.main_result --test MyLibrary.Examples \
  -o "$out/selection.toml" --export-to "$out/snapshot"
"$KOAKUMA" verify "$out/snapshot" --run
```

Replace the theorem and test module names with yours. Repeat `--theorem` for more results or omit `--test` if you have no separate test module. For an SSH remote, supply the public HTTPS source URL with `--url`. Locked Git dependencies may need a network connection on the first build.

`verify --run` builds the snapshot, runs the selected checks and compares the public interface and declaration references with the source. Inspect `.lake/paper/verification.json` inside the snapshot. Plain `verify` checks the file inventory only. Review the files, licenses and provenance before sharing. Build and verification commands execute project code.

## Working on a proof

- Use [`impact` and `check`](docs/incremental.md) to find callers and try a proof edit against a verified build. The kernel replays the edited module. Run the full checks before sharing a new snapshot.
- Use [`cone`](docs/cone.md) to see which dependencies occur in the statement and which occur in the proof.
- Use [`select-batch`](docs/worker.md) to export several results from one checkout or [`prefetch`](docs/prefetch.md) to plan Mathlib cache downloads.

## Design and implementation

[Yijie Miao](https://github.com/YijieMiao) designed Koakuma and used GPT-6.3 Astra to implement it.

[Apache 2.0](LICENSE) · [Credits](NOTICE) · [Design](docs/design.md) · [Release notes](CHANGELOG.md)
