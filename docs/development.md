# Development

[Installation](../README.md) · [简体中文](development.zh-CN.md)

## Build and test

Use Rust 1.89 or later, a native linker and the platform SDK. On macOS install Xcode Command Line Tools. On Windows use the MSVC toolchain with Visual Studio C++ Build Tools. From the repository root, run

```sh
cargo build --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Run `cargo run --locked -- --version` to check the local build. To put a release build on your own PATH, run `cargo install --locked --path .`. Check `rex-im-select --version` in a fresh terminal. Avoid keeping a second copy ahead of it on PATH.

The binary embeds the files in `integrations/`. Rebuild after editing them. Preview changes with `rex-im-select integration update --dry-run` before refreshing your installed copies. The automated tests do not require a live desktop or remote host.

For a manual check, follow [Verify switching](guide.md#verify-switching) locally and in a remote Rex pane. If you change host routing, repeat the check with [separate session and terminal hosts](guide.md#hosts). Confirm the input source changes on the desktop controlling the pane.

## CI and release checks

CI runs Clippy and tests on Linux, macOS and Windows (MSVC). Linux also checks formatting, the Windows GNU target and the release scripts. Pull requests run all checks. Pushes to `main` that only change the READMEs or `docs/` skip CI.

To check the release scripts locally, use ShellCheck and Python 3.11 or later from the repository root. The tests use temporary archives and require no credentials.

```sh
shellcheck scripts/*.sh
python3 -B -m unittest discover -s scripts
```

For local packaging, run `bash scripts/build.sh --install-targets` once, then `bash scripts/build.sh`. Linux also needs `file` and the MinGW-w64 x86-64 POSIX compiler. Archives go to `target/dist/` or the `dist/` directory under `CARGO_TARGET_DIR`. Use `bash scripts/build.sh --notices` to inspect the combined dependency notices without compiling.

Run **Release** manually with the tag matching `Cargo.toml` (for example, `v0.1.0`). Leave `publish` off to download the `preview-<tag>` artifact with four archives and `SHA256SUMS`. Linux builds both musl architectures and Windows GNU. macOS builds a universal executable with an ad hoc signature.

Enable `publish` only on the current public `main` commit. This adds Developer ID signing, notarization, GitHub publication and a Homebrew tap update. If notarization times out or an upload is interrupted, rerun failed jobs in the same run to reuse the submission ID or assembled archives. A new Developer ID timestamp can still change the signed archive checksum.
