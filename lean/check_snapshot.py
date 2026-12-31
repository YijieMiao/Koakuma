"""Validate an extracted project against its inventory, package pins and Lean observations."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

def require(ok, message):
    if not ok:
        raise SystemExit(message)


def cmd(*args, cwd="."):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def read(path):
    return json.loads(Path(path).read_bytes())


def inventory():
    ignored = {".git", ".lake", "external/differential-geometry/.lake"}
    listed = set()
    for line in Path("provenance/checksums.sha256").read_text().splitlines():
        expected, name = line.split("  ", 1)
        require(name not in listed, f"Duplicate checksum: {name}")
        listed.add(name)
        p = Path(name)
        require(p.is_file() and not p.is_symlink() and p.resolve().is_relative_to(Path.cwd())
                and hashlib.sha256(p.read_bytes()).hexdigest() == expected, f"Changed or missing: {name}")
    actual = set()
    for base, dirs, names in os.walk("."):
        for name in dirs + names:
            require(not (Path(base)/name).is_symlink(), f"Symlink: {base}/{name}")
        dirs[:] = [d for d in dirs if (Path(base) / d).as_posix() not in ignored]
        actual.update((Path(base) / f).as_posix() for f in names)
    actual -= {"provenance/checksums.sha256", "provenance/freeze.json"}
    require(actual == listed, f"Inventory differs: {sorted(actual ^ listed)[:4]}")
    print("Source checksums match")


def packages():
    root = Path.cwd()
    sysroot = Path(cmd("lean", "--print-prefix")).resolve()
    for loc in os.environ["LEAN_PATH"].split(os.pathsep):
        require(loc and any(Path(loc).resolve().is_relative_to(p) for p in (root, sysroot)),
                f"Unexpected LEAN_PATH entry {loc}")
    paths = set()
    for p in read("lake-manifest.json")["packages"]:
        if p["type"] == "git":
            folder = Path(".lake/packages") / p["name"]
            require(folder.resolve().is_relative_to(root) and (folder / ".git").is_dir(),
                    f"Unexpected checkout {folder}")
            require(cmd("git", "remote", "get-url", "origin", cwd=folder).removesuffix(".git")
                    == p["url"].removesuffix(".git"), f"Wrong origin {folder}")
            require(cmd("git", "rev-parse", "HEAD", cwd=folder) == p["rev"],
                    f"Wrong Git revision {folder}")
            require(not cmd("git", "status", "--porcelain", "--untracked-files=normal", cwd=folder),
                    f"Changed dependency {folder}")
        else:
            folder = Path(p["dir"])
            require(folder.resolve().is_relative_to(root) and folder.is_dir(),
                    f"Missing local package {folder}")
        paths.add(folder.resolve())
    print(f"Checked {len(paths)} package locations and resolved Git revisions")


def compare():
    config = read("provenance/source-revision.json")
    for key in ("interface", "edges"):
        path = Path(".lake/paper") / (key + ".jsonl")
        data = path.read_bytes()
        summary = json.loads(data.splitlines()[-1])
        digest = hashlib.sha256(data).hexdigest()
        print(key, digest, summary)
        expected = config.get(key + "_sha256")
        require(expected, f"No source {key} measurement. Verification pending.")
        require(expected == digest, f"{key} differs from source measurement")
    print("Source and candidate measurements match")


if __name__ == "__main__":
    {"inventory": inventory, "packages": packages, "compare": compare}[sys.argv[1]]()
