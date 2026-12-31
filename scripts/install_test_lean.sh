#!/usr/bin/env bash
# Set up an ephemeral hosted runner. Keep local toolchains untouched.
set -euo pipefail
: "${GITHUB_PATH:?Only run this on GitHub Actions}"
host=$(rustc -vV | sed -n 's/^host: //p')
case "$host" in
  aarch64-apple-darwin) sha=168e74a381e01c4d6d322f04dc72ab08fec416cbfb3aaa7805f209231f61acf6 ;;
  x86_64-apple-darwin) sha=bc2d0b6e303237480fe03080469f758748775a3f84d84c979e6ecce0517f425e ;;
  x86_64-unknown-linux-gnu) sha=797beeb1244d07a6887942f85b32b5c03339c5a69adbb24ffa6ca747eb6bd5e4 ;;
  aarch64-unknown-linux-gnu) sha=bcbd317af7c5b6a14c55cbaa601045f4bd2513ec36ae38cc0764bd894e270695 ;;
  x86_64-pc-windows-msvc) sha=299606d5465efeb44be5601366c4867e668ca0bad96cf3d4e25654f8e271853c ;;
  *) echo "Unsupported host $host" >&2; exit 1 ;;
esac
work=$(mktemp -d)
cd "$work"
ext=tar.gz
if [[ $host == *windows* ]]; then ext=zip; fi
curl -fsSL --retry 3 -o "elan.$ext" "https://github.com/leanprover/elan/releases/download/v4.5.0/elan-$host.$ext"
python - "elan.$ext" "$sha" <<'PY'
from hashlib import sha256
from pathlib import Path
import sys
if sha256(Path(sys.argv[1]).read_bytes()).hexdigest() != sys.argv[2]:
    raise SystemExit("elan checksum mismatch")
PY
if [[ $ext == zip ]]; then
  python -m zipfile -e elan.zip .
  ./elan-init.exe -y --no-modify-path --default-toolchain none
  cygpath -w "$HOME/.elan/bin" >> "$GITHUB_PATH"
else
  tar xzf elan.tar.gz
  ./elan-init -y --no-modify-path --default-toolchain none
  echo "$HOME/.elan/bin" >> "$GITHUB_PATH"
fi
"$HOME/.elan/bin/elan" toolchain install leanprover/lean4:v4.36.0
"$HOME/.elan/bin/elan" run leanprover/lean4:v4.36.0 lean --version
