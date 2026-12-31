"""Build an allowlisted archive and exercise its unpacked CLI with the demo."""

from pathlib import Path
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
HOSTS = {
    "x86_64-unknown-linux-gnu": "linux-x86_64",
    "aarch64-unknown-linux-gnu": "linux-arm64",
    "aarch64-apple-darwin": "macos-arm64",
    "x86_64-apple-darwin": "macos-x86_64",
    "x86_64-pc-windows-msvc": "windows-x86_64",
}


def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)


def output(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, encoding="utf-8").strip()


def demo_shell():
    # Windows' bare bash.exe can be the WSL launcher, even inside Git Bash.
    if os.name == "nt":
        for root in Path(output("git", "--exec-path")).parents:
            bash = root / "bin/bash.exe"
            if bash.is_file() and bash.with_name("git.exe").is_file():
                return str(bash)
        raise SystemExit("Install Git for Windows with Git Bash to test the package")
    return "bash"


def package(dest):
    rustc = output("rustc", "-vV")
    host = next(line.split()[1] for line in rustc.splitlines() if line.startswith("host: "))
    base = f"koakuma-v{VERSION}-{HOSTS[host]}"
    suffix = ".exe" if os.name == "nt" else ""
    kind = "zip" if suffix else "gztar"
    commit = output("git", "rev-parse", "HEAD")
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp) / base
        stage.mkdir()
        for tool in ("koakuma", "lean-paper-export"):
            name = tool + suffix
            shutil.copy2(ROOT / "target/release" / name, stage / name)
        for name in ["LICENSE", "NOTICE", "tests/demo.sh", "INSTALL.md",
                     *output("git", "ls-files", "examples/standalone").splitlines()]:
            path = stage / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, path)
        with (stage / "THIRD-PARTY-NOTICES.txt").open("wb") as file:
            subprocess.run([sys.executable, "scripts/binary_licenses.py"],
                           cwd=ROOT, stdout=file, check=True)
        (stage / "BUILD.txt").write_text(
            f"Koakuma {VERSION}\nhttps://github.com/YijieMiao/Koakuma/commit/{commit}\n"
            f"Cargo.lock SHA-256 {hashlib.sha256((ROOT / 'Cargo.lock').read_bytes()).hexdigest()}\n"
            f"{rustc}\n", encoding="utf-8")
        archive = Path(shutil.make_archive(str(dest / base), kind, tmp, base))
        check = Path(tmp) / "unpacked" / base
        shutil.unpack_archive(archive, check.parent)
        for tool in ("koakuma", "lean-paper-export"):
            binary = check / (tool + suffix)
            version = output(binary, "--version", cwd=check)
            print(f"{binary.name} --version -> {version}", flush=True)
            if version != f"Koakuma {VERSION}":
                raise SystemExit(f"Wrong binary version for {tool}")
            run(binary, "--help", cwd=check)
        # Never let a developer's environment select a different executable.
        env = os.environ.copy()
        env.pop("KOAKUMA_BIN", None)
        subprocess.run([demo_shell(), "tests/demo.sh"], cwd=check, env=env, check=True)
        print(archive.name, hashlib.sha256(archive.read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    package(parser.parse_args().out.resolve())
