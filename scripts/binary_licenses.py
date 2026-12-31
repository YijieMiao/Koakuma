"""Emit THIRD-PARTY-NOTICES.txt after a native, locked Cargo build (Python 3.11+)."""

import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib


def license_texts(package):
    """Handle the locked crates' license choices. Reject new combinations for review."""
    declared = package["license"] or ""
    extra = declared == "(MIT OR Apache-2.0) AND Unicode-3.0"
    expression = "MIT OR Apache-2.0" if extra else declared
    # Older Cargo manifests use "/" for an alternative license.
    options = expression.replace("/", " OR ").split(" OR ")
    supported = {"MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "Unlicense"}
    if not set(options) <= supported:
        raise SystemExit(f"Review license for {package['name']} {package['version']}: {declared!r}")

    directory = Path(package["manifest_path"]).parent
    licenses = {}
    notices = []
    # Match the text as well as the filename. Some LICENSE files contain
    # only an SPDX expression, and windows-rs uses lowercase filenames.
    for path in sorted(directory.iterdir(), key=lambda p: p.name.lower()):
        name = path.name.lower()
        if not name.startswith(("licen", "copy", "notice", "mit", "apache")):
            continue
        if path.is_symlink() or not path.is_file():
            continue
        text = path.read_text(encoding="utf-8-sig").rstrip()
        flat = " ".join(text.lower().split())
        section = f"--- {path.name} ---\n{text}"
        if name.startswith(("copyright", "notice")) and text:
            notices.append(section)
        elif "unicode license v3" in flat and "permission is hereby granted" in flat:
            licenses["Unicode-3.0"] = section
        elif "permission is hereby granted" in flat and "dealings in the software" in flat:
            licenses["MIT"] = section
        elif ("apache license version 2.0" in flat and "end of terms and conditions" in flat
              and "llvm" not in flat and "llvm" not in name):
            licenses["Apache-2.0"] = section

    chosen = next((key for key in ("MIT", "Apache-2.0") if key in options and key in licenses), None)
    if not chosen or (extra and "Unicode-3.0" not in licenses):
        raise SystemExit(f"Missing license text for {package['name']} {package['version']}: {declared}")
    terms = [chosen, "Unicode-3.0"] if extra else [chosen]
    return [f"Declared license: {declared}\nSelected terms: {' AND '.join(terms)}",
            *notices, *(licenses[key] for key in terms)]


def main():
    version = subprocess.check_output(["rustc", "-vV"], encoding="utf-8")
    host = next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host,
    ]))
    with Path("Cargo.lock").open("rb") as stream:
        locked = tomllib.load(stream)["package"]
    hashes = {(p["name"], p["version"], p["source"]): p["checksum"]
              for p in locked if "checksum" in p}
    packages = [p for p in metadata["packages"] if p["id"] != metadata["resolve"]["root"]]
    if not packages:
        raise SystemExit("No Cargo dependencies found")
    sections = [f"koakuma third-party notices\nCargo dependencies for {host} "
                f"(including build dependencies): {len(packages)}"]
    for p in sorted(packages, key=lambda item: (item["name"], item["version"])):
        name, version, source = p["name"], p["version"], p["source"]
        checksum = hashes.get((name, version, source), "")
        if (source != "registry+https://github.com/rust-lang/crates.io-index"
                or not re.fullmatch("[a-f0-9]{64}", checksum)):
            raise SystemExit(f"Expected a locked crates.io dependency for {name} {version}")
        sections.append(f"{'=' * 72}\n{name} {version}\nhttps://crates.io/crates/{name}/{version}"
                        f"\nCargo.lock SHA-256 (crate archive): {checksum}")
        sections.extend(license_texts(p))
    # Keep redirected output UTF-8 on Windows. Emit only after every crate passes.
    sys.stdout.buffer.write(("\n\n".join(sections) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
