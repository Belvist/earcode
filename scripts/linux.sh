#!/bin/bash
# Build only the server for the architecture of the active local Linux builder.
set -euo pipefail
cd "$(dirname "$0")/.."
npm run build
export EARAI_LINUX_OUT="${EARAI_LINUX_OUT:-target/linux}"
mkdir -p "$EARAI_LINUX_OUT"
python3 - <<'PY'
from pathlib import Path
import os, shutil, tempfile, subprocess
with tempfile.TemporaryDirectory() as tmp:
    for item in ["Cargo.toml","Cargo.lock","build.rs"]:
        shutil.copy(item,tmp)
    for item in ['src','ui']:
        shutil.copytree(item,Path(tmp)/item,symlinks=True,ignore=shutil.ignore_patterns('.DS_Store','.env*'))
    shutil.copy('scripts/linux.Dockerfile',Path(tmp)/'Dockerfile')
    subprocess.run(['docker','build','--progress=plain','--output','type=local,dest='+os.environ['EARAI_LINUX_OUT'],tmp],check=True)
PY
file "$EARAI_LINUX_OUT/earai"
