"""Capture source hashes from a trusted, clean, built checkout, prior to export."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("config", type=Path)
parser.add_argument("--repo", required=True, type=Path)
parser.add_argument("--exe", type=Path, default=Path("target/release/koakuma"))
parser.add_argument("--output", required=True, type=Path)
args = parser.parse_args()
repo = args.repo.resolve()
root = Path(__file__).resolve().parents[1]
config = tomllib.loads(args.config.read_text())
env = {k: v for k, v in os.environ.items()
       if k not in {"LEAN_PATH", "LEAN_SRC_PATH", "LEAN_SYSROOT", "ELAN_TOOLCHAIN", "LAKE_PACKAGES_DIR"}}


def git(*argv):
    return subprocess.check_output(["git", *argv], cwd=repo, text=True, env=env).strip()


def check():
    if git("rev-parse", "HEAD") != config["revision"] or git("status", "--porcelain"):
        raise SystemExit("Need a clean source checkout at exactly the selected commit")


check()
if args.output.resolve().is_relative_to(repo):
    raise SystemExit("Save evidence outside the source checkout")
graph = json.loads(subprocess.check_output([args.exe.resolve(), "analyze", args.config,
                                            "--repo", repo], env=env))
modules = sorted(m for m in graph["paths"] if config.get("portable") or m.startswith("LeanGeometry."))
args.output.mkdir()
(args.output / "modules.txt").write_text("".join(m + "\n" for m in modules))
measurements = {}
for name in ["Interface", "Edges"]:
    path = args.output / (name.lower() + ".jsonl")
    with path.open("xb") as f:
        subprocess.run(["lake", "--no-build", "env", "lean", "-j1", "-DwarningAsError=true",
                        "--run", root / "lean" / f"Paper{name}.lean", *modules],
                       cwd=repo, env=env, stdout=f, check=True)
    data = path.read_bytes()
    if json.loads(data.splitlines()[-1])["modules"] != len(modules):
        raise SystemExit("Incomplete source capture")
    measurements[name.lower()+"_sha256"] = hashlib.sha256(data).hexdigest()
check()
for key, value in measurements.items():
    print(f'{key} = "{value}"')
if any(key in config and config[key] != val for key, val in measurements.items()):
    raise SystemExit("Mismatch with recorded measurement. Investigate before changing the config.")
