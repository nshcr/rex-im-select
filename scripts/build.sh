#!/usr/bin/env bash
# Run from the repository root after installing the targets in ci.yml.
set -euo pipefail
export LC_ALL=C COPYFILE_DISABLE=1
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
target=${CARGO_TARGET_DIR:-target}
out="$target/dist"
mkdir -p "$out"
stage=$(mktemp -d "$target/package.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
cp LICENSE "$stage/"
python3 scripts/notices.py > "$stage/NOTICES.txt"

archive() {
    install -m 755 "$2" "$stage/rex-im-select"
    tar -czf "$out/rex-im-select-$1.tar.gz" -C "$stage" rex-im-select LICENSE NOTICES.txt
}

case $(uname -s) in
    Linux)
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
        cargo build --release --locked --target x86_64-unknown-linux-musl \
            --target aarch64-unknown-linux-musl --target x86_64-pc-windows-gnu
        for arch in x86_64 aarch64; do
            binary="$target/$arch-unknown-linux-musl/release/rex-im-select"
            file -b "$binary" | grep -E "ELF 64-bit.*${arch//_/-}.*static"
            archive "linux-$arch" "$binary"
        done
        exe="$target/x86_64-pc-windows-gnu/release/rex-im-select.exe"
        file -b "$exe" | grep -E 'PE32\+.*console.*x86-64'
        zip -qj "$stage/windows.zip" "$exe" "$stage/LICENSE" "$stage/NOTICES.txt"
        mv "$stage/windows.zip" "$out/rex-im-select-windows-x86_64.zip"
        ;;
    Darwin)
        cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
        binary="$stage/universal"
        lipo -create "$target"/{aarch64,x86_64}-apple-darwin/release/rex-im-select -output "$binary"
        for arch in arm64 x86_64; do lipo "$binary" -verify_arch "$arch"; done
        codesign --force --sign - "$binary"
        codesign --verify --strict --all-architectures "$binary"
        "$binary" --version
        archive macos-universal "$binary"
        ;;
    *) echo "Packaging requires Linux or macOS" >&2; exit 2 ;;
esac
