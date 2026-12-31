"""Cross-check Mathlib-only exports against local Git objects and Lean's dependency scanner."""
import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def git(repo, *args):
    return subprocess.check_output(["git", "--no-replace-objects", *args], cwd=repo)


def tree(repo, rev):
    out = {}
    for row in git(repo, "ls-tree", "-rz", "--full-tree", rev).split(b"\0"):
        if row:
            meta, name = row.split(b"\t", 1)
            mode, kind, oid = meta.decode().split()
            if kind == "blob":
                out[name.decode()] = (mode, oid)
    return out


def check(repo, root):
    def read(p):
        return json.loads((root / p).read_bytes())

    cfg = read("provenance/source-revision.json")
    graph = read("provenance/dependency-graph.json")
    paths = graph["paths"]
    require(cfg.get("mathlib_only") and graph["revision"] == cfg["revision"], "wrong scope")
    lake = tomllib.loads((root / "lakefile.toml").read_text())
    require([p["name"] for p in lake["require"]] == ["mathlib"], "extra direct dependencies")
    manifest = read("lake-manifest.json")
    pins = {p["name"]: p for p in manifest["packages"]}
    require(len(pins) == len(manifest["packages"]), "duplicate lock entry")
    math = pins["mathlib"]
    require(math["rev"] == lake["require"][0]["rev"] and math["url"] == lake["require"][0]["git"],
            "wrong Mathlib pin")
    require(not list(p for p in pins.values() if p["type"] != "git"), "non-Git lock entry")
    lock = git(repo / ".lake/packages/mathlib", "show", math["rev"] + ":lake-manifest.json")
    closure = {p["name"]: p for p in json.loads(lock)["packages"]}
    require(set(pins) == set(closure) | {"mathlib"}, "extra or missing transitive dependency")
    for name, p in closure.items():
        require(all(p.get(k) == pins[name].get(k) for k in ["url", "rev", "type", "subDir"]),
                f"transitive lock mismatch for {name}")
    revision = cfg["revision"]
    source = tree(repo, revision)
    records = read("provenance/exported-modules.json")
    tau = None
    for name, record in records.items():
        path = root / name
        data = path.read_bytes()
        oid = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
        files, original = source, name
        if name.startswith("vendor/TauCeti/"):
            if tau is None:
                old = json.loads(git(repo, "show", revision + ":lake-manifest.json"))
                provider = next(p for p in old["packages"] if p["name"] == "TauCeti")
                tau = tree(repo / ".lake/packages/TauCeti", provider["rev"])
            require(record["revision"] == provider["rev"] and record["source_url"] == provider["url"],
                    f"vendor pin mismatch for {name}")
            files, original = tau, name.removeprefix("vendor/TauCeti/")
            require(record["original_path"] == original, f"vendor path mismatch for {name}")
        require(files.get(original) == (record["source_mode"], oid) and record["git_blob"] == oid
                and record["sha256"] == hashlib.sha256(data).hexdigest(), f"source mismatch for {name}")
    require(set(paths.values()) == {n for n in records if n.endswith(".lean")}, "missing module records")
    require(set(paths) == set(graph["imports"]) == set(graph["parents"]), "incomplete module graph")
    env = {k: v for k, v in os.environ.items() if k not in
           ("LEAN_PATH", "LEAN_SRC_PATH", "LEAN_SYSROOT", "ELAN_TOOLCHAIN", "LAKE_PACKAGES_DIR")}
    out = subprocess.check_output(["lean", "-j2", "--deps-json", "--stdin"], cwd=root, env=env,
                                  input="".join(p + "\n" for p in paths.values()).encode())
    external = set()
    for mod, row in zip(paths, json.loads(out)["imports"], strict=True):
        require(not row["errors"] and row["result"]["imports"] == graph["imports"][mod],
                f"header mismatch for {mod}")
        for entry in row["result"]["imports"]:
            dep = entry["module"]
            if dep not in paths and not (dep == "LeanGeometry" and not cfg.get("portable")):
                external.add(dep)
    require(external == set(graph["external"]), "external modules differ")
    require(all(m.split(".")[0] in {"Lean", "Std", "Lake", "Init", "Mathlib", "Batteries",
                                     "Qq", "Plausible", "Aesop", "ProofWidgets"} for m in external),
            "unexpected external module")
    return {"revision": revision, "mathlib": math["rev"], "transitive_locks": sorted(closure),
            "originals_checked": len(records), "headers_checked": len(paths),
            "local_modules": collections.Counter("clients" if m.startswith("@") else m.split(".")[0]
                                                 for m in paths),
            "external_imports": collections.Counter(m.split(".")[0] for m in external),
            "status": "passed"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True, type=Path)
    parser.add_argument("snapshot", type=Path)
    args = parser.parse_args()
    print(json.dumps(check(args.repo.resolve(), args.snapshot.resolve()), sort_keys=True, indent=2))
