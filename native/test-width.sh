#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export RUSTC_WRAPPER="$PWD/native/rustc.py"
export RENKU_TEST_CJK_WIDTH=1
rm -f target/debug/.fingerprint/rhwp-*/lib-rhwp
cargo test --locked --ignore-rust-version supplementary_hanja -- --include-ignored
