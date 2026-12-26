#!/usr/bin/env bash
# Run from the repository root. Only --install-targets changes the Rust toolchain.
set -euo pipefail
export LC_ALL=C
macos=(aarch64-apple-darwin x86_64-apple-darwin)
linux=(x86_64-unknown-linux-musl aarch64-unknown-linux-musl)
windows=x86_64-pc-windows-gnu
host=$(uname -s)
case $host in
    Linux) targets=("${linux[@]}" "$windows") ;;
    Darwin) targets=("${macos[@]}") ;;
    *) echo "Packaging requires Linux or macOS" >&2; exit 2 ;;
esac

notices() {
    python3 scripts/notices.py "${macos[@]}" "${linux[@]}" "$windows"
}

case ${1:-} in
    --install-targets) exec rustup target add "${targets[@]}" ;;
    --notices) notices; exit ;;
    '') ;;
    *) echo "usage: $0 [--install-targets|--notices]" >&2; exit 2 ;;
esac

export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
target=${CARGO_TARGET_DIR:-target}
out="$target/dist"
mkdir -p "$out"
stage=$(mktemp -d "$target/package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
notices > "$stage/NOTICES.txt"

archive() {
    python3 scripts/archive.py "$out/rex-im-select-$1" "$2" "$stage/NOTICES.txt" LICENSE
}

if [[ $host == Linux ]]; then
    # MinGW otherwise embeds the current time in the PE header on every link.
    export SOURCE_DATE_EPOCH=0
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
fi
cargo build --release --locked "${targets[@]/#/--target=}"

if [[ $host == Linux ]]; then
    for triple in "${linux[@]}"; do
        arch=${triple%%-*}
        binary="$target/$triple/release/rex-im-select"
        file -b "$binary" | grep -E "ELF 64-bit.*${arch//_/-}.*static"
        archive "linux-$arch.tar.gz" "$binary"
    done
    exe="$target/$windows/release/rex-im-select.exe"
    file -b "$exe" | grep -E 'PE32\+.*console.*x86-64'
    archive windows-x86_64.zip "$exe"
else
    slices=()
    for triple in "${macos[@]}"; do slices+=("$target/$triple/release/rex-im-select"); done
    binary="$stage/universal"
    lipo -create "${slices[@]}" -output "$binary"
    for arch in arm64 x86_64; do lipo "$binary" -verify_arch "$arch"; done
    codesign --force --sign - "$binary"
    codesign --verify --strict --all-architectures "$binary"
    "$binary" --version
    archive macos-universal.tar.gz "$binary"
fi
