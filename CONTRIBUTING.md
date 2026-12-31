# Contributing to koakuma

Start with the [standalone demo](docs/getting-started.md). It exercises the
CLI using only Lean core and a temporary Git repository. You can develop and
test the exporter without access to either paper preset.

## Report an issue

Include the output of `koakuma --version`, your operating system, and the Rust,
Lean, Lake and Python versions relevant to the issue. Provide the command,
what you expected and what happened. A small synthetic Lean project with a
failing import or test makes a useful reproduction.

Remove credentials, private repository names, local paths and unpublished
research from examples and logs before sharing them. For a suspected security
issue, use a private reporting channel and keep sensitive details out of
public issues.

## Check a change

Run these checks at the repository root with stable Rust, rustfmt and Clippy.
The first group builds both CLI names and runs the Rust unit tests.

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --bins
cargo test --locked --lib
```

For the full suite use Bash, Git, Python 3.11+ and elan with Lean 4.36.0.
The integration tests create local fixtures. Some tests deliberately reject
bad input and print the expected errors. Check the final exit status.

```bash
(
  set -e
  elan toolchain install leanprover/lean4:v4.36.0
  cargo test --locked --test '*' -- --test-threads=1
  export KOAKUMA_BIN=target/debug/koakuma
  for script in tests/*.sh; do
    bash "$script"
  done
)
```

To work on just one example, run
`KOAKUMA_BIN=target/debug/koakuma bash tests/demo.sh --keep`.
Inspect the printed directory, especially
`reports/graph.json` and `snapshot/.lake/paper/verify.log`. Keep build output,
generated snapshots and local evidence outside the files you submit.

The [CI workflow](.github/workflows/ci.yml) builds both commands and runs unit
tests on Linux, macOS and Windows. Linux also runs formatting, linting and
the full Lean integration suite. Windows also runs the standalone export
and verification demo using Git Bash and the native Windows toolchain.

## Prepare a pull request

- Explain the observable change and include a small test. When changing
  validation, cover both a valid input and an input that must be rejected.
- For dependency extraction, check the retained modules, omitted modules and
  at least one import path. For changes to verification, show how failures
  reach the exit status and report. Test exported projects in a fresh directory.
- Describe any change to the CLI, generated files, dependency locks or evidence
  format. Document its effect on existing configurations and snapshots.
- Keep fixtures self-contained. Use public example URLs and synthetic Git
  identities. If adapting code or data, preserve its origin, license, notices
  and an explanation of your changes.
- List the checks you ran and what still needs testing. Distinguish results
  from synthetic fixtures, runs on a particular paper and mathematical review.

The project uses the [Apache License 2.0](LICENSE). Please contribute only
material you have permission to share.

## Test a binary distribution

On a supported host, build both commands with `cargo build --release --locked --bins`,
then run `python3 scripts/package_binary.py target/dist` (use `python` on Windows).
Use a clean checkout so that the build record describes the source you compiled.
The packager includes the tracked standalone example, produces license notices
from locked Cargo dependencies and runs the demo from a fresh extraction.

Maintainers can run **Prebuilt binaries** on `main` with the exact tag name and
publication unchecked for a five-platform rehearsal. For a new version, update
the Cargo version and lockfile, changelog and `docs/releases/vX.Y.Z.md` together.
The optional publish step requires passing builds and tests on every host,
a new tag name and an unchanged main commit. It creates a GitHub Release with
the same tested archives and a SHA-256 manifest.
