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
