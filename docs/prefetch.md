# Fetch only the Mathlib imports of a snapshot

Run `prefetch` after export to inspect the Mathlib modules a snapshot imports.
The default command checks the file inventory and prints JSON. It starts no
external programs, makes no network requests and leaves the snapshot unchanged.

```bash
koakuma prefetch ./snapshot
```

For a trusted snapshot, review the plan and opt in to downloading artifacts.
Then verify the prepared copy.

```bash
koakuma prefetch ./snapshot --fetch
koakuma verify ./snapshot --run
```

## Reading the plan

The command reads every import row in `provenance/dependency-graph.json`,
including test modules, independent clients and vendored sources. It keeps
external `Mathlib` and `Mathlib.*` imports, removes duplicates, sorts the names
and cross-checks the graph's external module list. It uses the graph recorded
at export time. It does not run Lean to rediscover imports.

| JSON field | Meaning |
| --- | --- |
| `status` | `planned` for a preview, `skipped` for an empty selection, or `command_succeeded` after the cache command and local checks succeed |
| `revision` | Source Git commit recorded in both the graph and snapshot metadata |
| `inventory_sha256` | Digest of the checked inventory |
| `mathlib_revision` | Locked Mathlib Git revision, or null for a project without that dependency |
| `modules` and `module_count` | Direct Mathlib imports passed to the cache client and their count |
| `imports_mathlib_root` | A direct import of `Mathlib` can request nearly the whole library |

If no modules qualify, even `--fetch` skips Lake. For example, this happens
with the [Lean core demo](getting-started.md). An empty argument list would
otherwise request the full cache.

## What fetching does

The Mathlib lock must name the upstream HTTPS repository and a full Git commit.
A direct Lake requirement must match the lock. An indirect dependency must
be marked as inherited. The command checks an existing Mathlib checkout
before execution and requires a clean checkout at the expected revision and
origin afterward. It rechecks the snapshot inventory before reporting success.

With `--fetch`, koakuma runs `lake exe cache get` in the snapshot and passes
each module as a separate argument. It sets `MATHLIB_NO_CACHE_ON_UPDATE=1`
to suppress the automatic cache request during dependency setup. Lake output
goes to standard error, leaving standard output for JSON. The
[Mathlib cache documentation](https://github.com/leanprover-community/mathlib4/blob/master/Cache/README.md)
explains how the client follows transitive imports and which cache settings
affect downloads. The behavior depends on the pinned Mathlib version.

## Limits

- Fetching runs project and dependency code. It can install packages, build
  tools and write to local caches. Use trusted inputs and an isolated environment.
  Never run two writers against the same cache or checkout.
- The module count excludes transitive imports. Other packages can require
  additional downloads or builds. An unavailable artifact may be built from
  source later. The report does not measure cache hits.
- A successful cache command creates no verification receipt and gives no
  mathematical approval. Run the full verification separately. A failed command
  can leave a partially populated cache.
- Use `verify --run` on a prepared copy. The generated `scripts/ci.sh`
  expects a fresh checkout without a `.lake` directory and has its own setup.
