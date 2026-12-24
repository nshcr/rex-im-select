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
