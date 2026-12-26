# 开发指南

[安装说明](../README.zh-CN.md) · [English](development.md)

## 构建和测试

需要 Rust 1.89 或更高版本、本机链接器和平台 SDK。macOS 安装 Xcode 命令行工具。Windows 使用 MSVC 工具链及 Visual Studio C++ 生成工具。在仓库根目录运行以下命令。

```sh
cargo build --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

用 `cargo run --locked -- --version` 检查本地构建。如需安装到当前用户的命令目录，运行 `cargo install --locked --path .`，新开终端用 `rex-im-select --version` 检查。留意 PATH 中是否有其他版本排在前面。

可执行文件内嵌了 `integrations/` 中的插件。修改后需重新构建，更新已安装的副本前可运行 `rex-im-select integration update --dry-run` 预览。自动化测试无需桌面或远程主机。

手动验证时，在本机和远程 Rex 窗格中分别按[验证切换](guide.zh-CN.md#verify-switching)的说明操作。如果修改了主机路由，再用[会话和终端分属两台主机](guide.zh-CN.md#hosts)的配置复测，确认输入法切换发生在控制窗格的电脑上。

## CI 和发布检查

CI 在 Linux、macOS 和 Windows（MSVC）上运行 Clippy 和测试。Linux 还检查代码格式、Windows GNU 目标和发布脚本。拉取请求执行全部检查。推送到 `main` 时，若只修改了 README 或 `docs/` 下的文件，则跳过 CI。

本地检查发布脚本需要 ShellCheck 和 Python 3.11 或更高版本。在仓库根目录运行以下命令。测试使用临时归档，无需凭据。

```sh
shellcheck scripts/*.sh
python3 -B -m unittest discover -s scripts
```

在本地打包时，先运行一次 `bash scripts/build.sh --install-targets` 安装目标，再运行 `bash scripts/build.sh`。Linux 还需安装 `file` 和 MinGW-w64 x86-64 POSIX 编译器。归档写入 `target/dist/`，若指定了 `CARGO_TARGET_DIR` 则写入其下的 `dist/` 目录。运行 `bash scripts/build.sh --notices` 可查看所有发布目标的依赖许可清单，无需编译。

手动运行 **Release**，填写与 `Cargo.toml` 版本匹配的标签（如 `v0.1.0`）。保持 `publish` 关闭，即可下载包含四个归档和 `SHA256SUMS` 的 `preview-<tag>` 工件。Linux 负责构建两种架构的 musl 版本和 Windows GNU 版本。macOS 负责构建带临时签名的通用可执行文件。

仅在公开仓库的 `main` 最新提交上启用 `publish`。流程会增加 Developer ID 签名、Apple 公证、GitHub 发布和 Homebrew tap 更新。如果公证超时或上传中断，在同一次运行中重跑失败的作业，可以复用公证提交 ID 或已组装的归档。重新签名时，新的 Developer ID 签名时间戳仍可能改变归档的校验和。
