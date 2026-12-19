#!/bin/sh
# Everything that must be true before a release is tagged. Usage: scripts/release_check.sh [vX.Y.Z]
# Run it with the ROMs, games and public test discs in place: the full suite runs with REQUIRE_TEST_DATA=1, so
# a skipped test is a failure here.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
echo "== bbc-rs $version"

if [ $# -ge 1 ] && [ "$1" != "v$version" ]; then
    echo "tag $1 does not match Cargo.toml version $version" >&2
    exit 1
fi
if [ -n "$(git status --porcelain)" ]; then
    echo "working tree is not clean" >&2
    git status --short >&2
    exit 1
fi

echo "== format and lint (both feature sets)"
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings

echo "== test data"
./scripts/fetch_testdata.sh
make -C third_party/6845-tests ssds

echo "== full test suite (nothing may be skipped)"
REQUIRE_TEST_DATA=1 cargo test --release

echo "== release build and binary smoke test"
cargo build --release --bin bbc
./target/release/bbc --help >/dev/null
if ./target/release/bbc --no-such-option 2>/dev/null; then
    echo "bbc accepted an unknown option" >&2
    exit 1
fi

echo "== package contents"
files=$(cargo package --list --allow-dirty 2>/dev/null)
for banned in roms/ disks/ tapes/ testdata/ third_party/ .snap .ssd .dsd .uef .rom; do
    if echo "$files" | grep -q "$banned"; then
        echo "the package would contain $banned" >&2
        echo "$files" | grep "$banned" >&2
        exit 1
    fi
done
echo "$files" | grep -q '^LICENSE-MIT$' && echo "$files" | grep -q '^LICENSE-APACHE$'
cargo publish --dry-run --allow-dirty

echo "== release check passed for $version"
