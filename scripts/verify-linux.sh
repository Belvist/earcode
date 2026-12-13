#!/bin/bash
# Test the actual packaged server with a non-root Firefox client on a loopback-only network.
set -euo pipefail
cd "$(dirname "$0")/.."
archive=${1:?Specify a local archive from scripts/package-linux.sh}
image=earai-local-gecko:rc2
docker build -t "$image" - <scripts/gecko.Dockerfile
payload=$(mktemp -d "$PWD/target/firefox-XXXXXX")
trap 'if [[ -n "${payload:-}" && "$payload" == "$PWD"/target/* ]]; then rm -rf "$payload"; fi' EXIT
tar -xzf "$archive" -C "$payload"
cp -R tests src ui native scripts Cargo.toml Cargo.lock package.json package-lock.json build.rs "$payload/"
chmod 755 "$payload"
docker run --rm -e EARAI_EXPECT_NO_DOCKER=1 --network=none --shm-size=512m -v "$payload:/app:ro" "$image" sh -c '
  failures=0
  for t in access devices ui layout; do
    echo "START $t"
    python3 "tests/$t.py"
    status=$?
    echo "$t status $status"
    if [ "$status" -ne 0 ]; then failures=$((failures+1)); fi
  done
  exit "$failures"
'
