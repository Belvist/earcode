#!/bin/bash
# Bundle a portable GNU/Linux server. Only the matching Playwright client is included.
set -euo pipefail
cd "$(dirname "$0")/.."
binary="${EARAI_LINUX_OUT:-target/linux}/earai"
version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
case "$(file "$binary")" in
  *ELF*aarch64*) arch=arm64 ;;
  *ELF*x86-64*) arch=x86_64 ;;
  *) echo "Run scripts/linux.sh first" >&2; exit 1 ;;
esac
mkdir -p dist
stage=$(mktemp -d "$PWD/target/linux-export-XXXXXX")
trap 'if [[ -n "${stage:-}" && "$stage" == "$PWD"/target/* ]]; then rm -rf "$stage"; fi' EXIT
pw="$stage/node_modules/playwright-core"
mkdir -p "$pw"
cp -R node_modules/playwright-core/{lib,LICENSE,NOTICE,ThirdPartyNotices.txt,index.js,package.json,browsers.json} "$pw/"
cp "$binary" README.md README.en.md LAB.md RELEASE.md THIRD_PARTY.txt RUST_NOTICES.txt "$stage/"
mkdir -p "$stage/docs"
cp docs/RC7.md docs/RC12.md docs/RC15.md docs/RC19.md docs/WORKSPACE.md docs/agent-soak.md docs/RC23.md docs/CONTEXT.md "$stage/docs/"
archive="dist/EARAI-$version-linux-$arch.tar.gz"
# Omit builder account names and macOS provenance attributes. GNU tar
# otherwise logs a warning for each extracted entry during a Linux update.
owner=(--owner=0 --group=0 --numeric-owner)
if tar --version | grep -q bsdtar; then
  owner=(--uid 0 --gid 0 --uname root --gname root)
fi
COPYFILE_DISABLE=1 tar --no-xattrs "${owner[@]}" -czf "$archive" -C "$stage" earai node_modules docs README.md README.en.md LAB.md RELEASE.md THIRD_PARTY.txt RUST_NOTICES.txt
tar -tzf "$archive" >/dev/null
echo "$archive"
