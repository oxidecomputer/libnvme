#!/bin/bash
#:
#: name = "build-and-test"
#: variety = "basic"
#: target = "helios-latest"
#: rust_toolchain = "stable"
#: output_rules = []
#:

set -o errexit
set -o pipefail
set -o xtrace

cargo --version
rustc --version

banner fmt
cargo fmt --check

banner build
ptime -m cargo build --locked --all-targets

banner clippy
ptime -m cargo clippy --locked --all-targets -- -D warnings
ptime -m cargo clippy --locked --all-targets --all-features -- -D warnings

banner test
ptime -m cargo test --locked
ptime -m cargo test --locked --all-features
