set -eu
rustfmt --version
cargo fetch --locked
cd reference/holds
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-2}"
cargo fetch --locked
export CARGO_NET_OFFLINE=true
cargo run --locked --quiet --manifest-path ../../Cargo.toml -p csf -- gate holds kit trace shortcuts pure test
cargo test --locked -p csf-kit
git diff --exit-code -- Cargo.lock
