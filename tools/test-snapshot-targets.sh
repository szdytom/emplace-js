#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
: "${AARCH64_RUNNER:=qemu-aarch64}"
artifacts=$(mktemp -d)
trap 'rm -rf "$artifacts"' EXIT
export CARGO_TARGET_DIR="$artifacts/target"

cargo build --example snapshot_transfer --target x86_64-unknown-linux-gnu
cargo build --example snapshot_transfer --target aarch64-unknown-linux-gnu
cargo build --example snapshot_transfer --no-default-features --target wasm32v1-none

fixture() {
	target=$1
	shift
	case "$target" in
		x86_64)
			"$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/debug/examples/snapshot_transfer" "$@"
			;;
		aarch64)
			"$AARCH64_RUNNER" "$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/debug/examples/snapshot_transfer" "$@"
			;;
		wasm32)
			node tools/snapshot-wasm.mjs "$CARGO_TARGET_DIR/wasm32v1-none/debug/examples/snapshot_transfer.wasm" "$@"
			;;
	esac
}

for source in x86_64 aarch64 wasm32; do
	fixture "$source" capabilities
	for scenario in return throw; do
		snapshot="$artifacts/$source-$scenario.snapshot"
		fixture "$source" capture "$scenario" "$snapshot"
		for destination in x86_64 aarch64 wasm32; do
			fixture "$destination" verify "$scenario" "$snapshot"
			printf '%s to %s (%s) passed\n' "$source" "$destination" "$scenario"
		done
	done
done
