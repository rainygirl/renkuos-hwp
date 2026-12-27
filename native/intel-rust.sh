#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
export RUSTC_BOOTSTRAP=1 RUSTC_WRAPPER="$PWD/native/rustc.py"
export CC_x86_64_unknown_haiku=clang CC_i686_unknown_haiku=clang
export AR_x86_64_unknown_haiku=ar AR_i686_unknown_haiku=ar
export CXX_x86_64_unknown_haiku="$PWD/native/intel-cxx.sh" CXX_i686_unknown_haiku="$PWD/native/intel-cxx.sh"
cargo build --locked --release --target x86_64-unknown-haiku --target i686-unknown-haiku -Zbuild-std=std,panic_abort --ignore-rust-version
