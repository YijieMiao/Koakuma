"""Cross-check a module feedback report against a separately fully verified edit."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load(root, name):
    return json.loads((root / name).read_bytes())


def compare(tool, before, after, feedback):
    for root in (before, after):
        subprocess.run([tool, "verify", root, "--against", root],
                       stdout=subprocess.DEVNULL, check=True)
    a = load(before, "provenance/dependency-graph.json")
    b = load(after, "provenance/dependency-graph.json")
    require(a["paths"] == b["paths"] and a["imports"] == b["imports"],
            "graph inputs changed")
    check = json.loads(feedback.read_bytes())
    require(check["status"] == "module_checked" and not check["full_verification"]
            and not check["receipt_written"], "expected module feedback")
    name = check["module"]
    require(check["prior_receipt"] == digest(before / ".lake/paper/verification.json"),
            "feedback used a different baseline")
    require(check["baseline_inventory"] == digest(before / "provenance/checksums.sha256"),
            "wrong baseline inventory")
    changed = sorted(k for k, path in a["paths"].items()
                     if digest(before / path) != digest(after / path))
    require(changed == [name], "expected exactly one edited source module")
    for root, which in ((before, "old"), (after, "new")):
        require(check[f"{which}_source_sha256"] == digest(root / a["paths"][name]),
                "source differs from the file checked")
        path = root / ".lake/build/lib/lean" / name.replace(".", "/")
        for ext in ("olean", "ir", "ir.sig"):
            require(digest(path.with_suffix("." + ext)) == check["unchanged_artifacts"][ext],
                    f"different {ext} in the full build")
        require(digest(path.with_suffix(".olean.private")) == check[f"{which}_private_sha256"],
                "private proof artifact differs from the full build")
    for file in ("lean-toolchain", "lakefile.toml", "lake-manifest.json", "scripts/verify.sh",
                 ".lake/paper/interface.jsonl", ".lake/paper/edges.jsonl"):
        require(digest(before / file) == digest(after / file), f"changed {file}")
    orig, new = (load(r, ".lake/paper/verification.json") for r in (before, after))
    require(orig["checks"] == new["checks"], "different check coverage")
    return {"status": "matched", "module": name, "theorem": check["theorem"],
            "steps": len(new["checks"]), "affected": len(check["scope"]["affected"]),
            "proof_term_changed": check["replay"]["proof_term_changed"],
            "feedback_seconds": check["seconds"]["total"],
            "full_seconds": new["elapsed_seconds"], "control_inventory": new["inventory"],
            "feedback_sha256": digest(feedback), "control_receipt_sha256":
            digest(after / ".lake/paper/verification.json")}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("control", type=Path)
    parser.add_argument("feedback", type=Path)
    parser.add_argument("--exe", type=Path, default=Path("target/release/koakuma"))
    args = parser.parse_args()
    print(json.dumps(compare(args.exe.resolve(), args.baseline, args.control,
                             args.feedback), indent=2))
