"""Time fresh one-command exports and check every graph, plan and inventory."""
import argparse
import hashlib
import json
from pathlib import Path
from statistics import median
import subprocess
import tempfile
import time


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(exe, repo, paper, rounds):
    timings = []
    reference = None
    with tempfile.TemporaryDirectory(prefix="koakuma-bench-") as work:
        cache = Path(work) / "headers"
        for i in range(rounds + 2):
            with tempfile.TemporaryDirectory(dir=work) as folder:
                candidate = Path(folder) / "candidate"
                reports = Path(folder) / "reports"
                args = [exe, "export", "@" + paper, "--mathlib-only", "--repo", repo,
                        "--output", candidate, "--reports", reports, "--timings"]
                if i:
                    args.extend(["--cache-dir", cache])
                start = time.monotonic()
                log = subprocess.run(args, text=True, capture_output=True)
                seconds = time.monotonic() - start
                if log.returncode:
                    raise SystemExit(log.stderr)
                subprocess.run([exe, "verify", candidate], stdout=subprocess.DEVNULL, check=True)
                current = {p.name: digest(p) for p in [
                    reports / "graph.json", reports / "plan.json",
                    candidate / "provenance/checksums.sha256"]}
                if reference is not None and reference != current:
                    raise SystemExit(f"Result changed while timing {paper}")
                reference = current
                timings.append({"mode": ["disabled", "empty", "warm"][min(i, 2)],
                                "seconds": round(seconds, 4), "phases": log.stderr.splitlines()})
    return {"sha256": reference, "samples": timings,
            "warm_median_seconds": median(t["seconds"] for t in timings[2:])}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True, type=Path)
    parser.add_argument("--exe", type=Path, default=Path("target/release/koakuma"))
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("need at least one warm-cache round")
    print(json.dumps({n: run(args.exe.resolve(), args.repo.resolve(), n, args.rounds)
                      for n in ("dls", "kawa")}, indent=2))
