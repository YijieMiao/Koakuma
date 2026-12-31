"""Compare release builds on the same pinned tree. Does not run project code."""
import argparse
import hashlib
import json
from pathlib import Path
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter


def check(ok, message):
    if not ok:
        raise SystemExit(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inventory(root):
    return {str(p.relative_to(root)): digest(p) for p in root.rglob("*") if p.is_file()}


def run(args, output=None):
    start = perf_counter()
    if output is None:
        subprocess.run(args, check=True, stdout=subprocess.DEVNULL)
    else:
        with output.open("xb") as stream:
            subprocess.run(args, check=True, stdout=stream)
    return perf_counter() - start


def measure(opts, config, folder, reverse):
    args = [config, "--repo", opts.repo]
    a, b, c = folder / "v1", folder / "direct", folder / "combined"
    report = folder / "reports"
    timings = {}

    def old():
        for stage in ("analyze", "plan"):
            timings[stage] = run([opts.before, stage, *args], folder / stage)
        timings["old_export"] = run([opts.before, "export", *args, "-o", a])
        timings["old_total"] = sum(timings[k] for k in ("analyze", "plan", "old_export"))

    def new():
        timings["new_export"] = run([opts.after, "export", *args, "-o", b])
        timings["new_total"] = run([opts.after, "export", *args, "-o", c, "--reports", report])

    for fn in ([new, old] if reverse else [old, new]):
        fn()
    for tree in (a, b, c):
        run([opts.after, "verify", tree])
    sums = "provenance/checksums.sha256"
    left, right = inventory(a), inventory(b)
    check(right == inventory(c), "combined and standalone export differ")
    check(left.keys() == right.keys(), "file set changed")
    changed = sorted(k for k in left if left[k] != right[k])
    check(set(changed) <= {"README.md", "scripts/verify.sh", sums}, f"unexpected file changes {changed}")
    graph = digest(report / "graph.json")
    check(graph == digest(folder / "analyze") == right["provenance/dependency-graph.json"], "graph mismatch")
    old_plan = json.loads((folder / "plan").read_bytes())
    new_plan = json.loads((report / "plan.json").read_bytes())
    for plan, files in [(old_plan, left), (new_plan, right)]:
        check(plan.pop("inventory_digest") == files[sums], "stale inventory in plan")
    check(old_plan == new_plan, "plan mismatch beyond generated inventory digest")
    return timings, dict(graph=graph, files=len(right), changed=changed, inventory=right[sums])


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--before", type=Path, required=True, help="lean-paper-export 0.1 release executable")
    ap.add_argument("--after", type=Path, default=Path("target/release/koakuma"))
    ap.add_argument("--repo", type=Path, required=True)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("configs", nargs="+", type=Path)
    opts = ap.parse_args()
    check(opts.rounds >= 1, "rounds must be positive")
    data = {}
    for config in opts.configs:
        samples = []
        for n in range(opts.rounds):
            with TemporaryDirectory(prefix="koakuma-bench-") as tmp:
                sample, evidence = measure(opts, config, Path(tmp), n % 2)
            if samples:
                check(previous == evidence, "non-deterministic export")
            previous = evidence
            samples.append(sample)
        med = {k: median(s[k] for s in samples) for k in samples[0]}
        data[config.name] = dict(samples=samples, median_seconds=med, evidence=previous,
            direct_speedup=med["old_export"]/med["new_export"],
            workflow_speedup=med["old_total"]/med["new_total"])
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
