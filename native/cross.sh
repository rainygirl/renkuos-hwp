#!/bin/sh
set -eu
export RUSTC_BOOTSTRAP=1
export RUSTC_WRAPPER="$PWD/native/rustc.py"
export CXX_aarch64_unknown_haiku="$PWD/native/cxx.py"
export CC_aarch64_unknown_haiku=clang
export AR_aarch64_unknown_haiku=ar
# Rebuild rHWP when the supplementary CJK width patch changes.
stamp=target/aarch64-unknown-haiku/release/rhwp-cjk/width-wrapper.py
if ! cmp -s native/search_pdf.rs "$stamp.search" || ! cmp -s native/rustc.py "$stamp" || ! cmp -s native/rhwp_patch.py "$stamp.patch"; then
    cargo clean --release --target aarch64-unknown-haiku.json -p rhwp
fi
cargo build --release --target aarch64-unknown-haiku.json -Zbuild-std=std,panic_abort --ignore-rust-version
cp native/rustc.py "$stamp"
cp native/rhwp_patch.py "$stamp.patch"
cp native/search_pdf.rs "$stamp.search"
