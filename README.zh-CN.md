# rex-im-select

[English](README.md) · 简体中文 · [使用指南](docs/guide.zh-CN.md) · [开发指南](docs/development.zh-CN.md)

**在远程主机上编辑，自动切换手边电脑的输入法**。

rex-im-select 为 Vim、Neovim 和交互式 Shell 提供输入法切换与恢复。通过 [Rex](https://www.superlogical.com/rex/) 在 Linux 服务器上运行 Neovim 时，按 Esc 就能让手边的 Mac 或 Windows 电脑切到直输布局。回到插入模式时，原输入法自动恢复。

在 macOS 或 Windows 本机使用时，终端不限，也无需安装 Rex。

[使用场景](#使用场景) · [优势](#优势) · [局限](#局限) · [安装与配置](#安装与配置) · [致谢](#致谢) · [许可协议](#许可协议)

## 使用场景

- **在远程 Neovim 里写中文、日语或韩语**。输入一段文字并确认上屏，按 Esc 后，Mac 切到 ABC 等直输布局。用 `ciw` 修改光标处的单词时，Neovim 进入插入模式，Mac 随即恢复刚才的输入法。
- **在本机编辑越南语或俄语文本**。越南语 Telex 会用拉丁字母组合输入字符，西里尔键盘布局下的 `hjkl` 也可能输出其他字母。两种情况都能触发切换。已经在用 Dvorak 等 ASCII 布局时则保持原样。
- **用 Zsh 的 Vi 模式编辑长命令**。按 Esc 移动光标，按 `A` 到行尾追加文字时恢复原输入法。也可以让 Zsh 或 Fish 在首次显示提示符时切到直输布局。

## 优势

- **远程切换跟随当前 Rex 窗格**。在多台开发机之间切换时，Rex 会把请求发给控制当前窗格的电脑。远端无需安装本机的输入法，也不必配置本机的键盘布局 ID。
- **按输入源能力选择布局**。默认根据输入源类型和能否直接输入 ASCII 判断，适用范围不限于中日韩输入法。现有布局能直接输入命令时就保留它。
- **每个编辑器进程独立记忆**。普通模式下手动换过布局，返回插入模式时会保留你的选择。退出编辑器会清除记录，避免把编辑时的输入法带回 Shell。
- **一个可执行文件内置所有集成**。插件只需报告 `normal` 和 `insert` 等模式变化。照常启动编辑器和 Shell，无需包装命令或单独维护输入法服务。

## 局限

- 远程切换需要 Rex 窗格获得焦点，且插件能无交互地连接受信任的主机。普通 SSH 无法把请求传回打字的电脑。
- Linux 可以运行编辑器或 Shell，暂不支持控制本机 Linux 桌面的输入法。Zsh 和 Fish 集成支持 macOS 和 Linux。
- Windows 无法区分共用同一键盘布局句柄的输入配置。macOS 在前台应用中激活输入法时可能使用私有接口，详见[平台说明](docs/guide.zh-CN.md#integrations)。

<a id="setup"></a>
## 安装与配置

在打字的电脑上安装命令行工具。远程使用时，运行编辑器或 Shell 的主机也要安装相同版本。可从 [GitHub Releases](https://github.com/nshcr/rex-im-select/releases) 下载，macOS 和 Linux 也可使用 Homebrew。试用未发布的版本请参阅[开发指南](docs/development.zh-CN.md)。

```sh
brew install nshcr/tap/rex-im-select
```

**本机使用**只需安装对应的集成。例如，以下命令会启用 Neovim 插件和 Zsh 启动钩子，重启编辑器和 Shell 后生效。

```sh
rex-im-select integration install nvim zsh
```

按需选择 `vim`、`nvim`、`zsh`、`fish` 或 `zsh-vi`。使用 `zsh-vi` 时，在自动安装的配置块之前启用 `bindkey -v`。Windows 上选择 `vim` 或 `nvim`。

**远程使用**时，在打字的 Mac 或 Windows 电脑上安装 Rex 插件。从 `rex hosts` 中选出可信的主机。以下示例同时授权 `dev` 和 `studio`，只连接 `dev` 时去掉 `--host studio` 即可。

```sh
rex-im-select integration install rex --host dev --host studio
rex config check
```

检查通过后运行 `rex config reload`。**指定 `--host` 会替换整份授权列表**，以后[更新授权](docs/guide.zh-CN.md#hosts)时也要在同一条命令中列出所有想保留的主机。

在**运行编辑器或 Shell 的每台远程主机**上安装相应集成。以 Neovim 为例，在 `dev` 上获得焦点的窗格中运行以下命令。

```sh
rex-im-select integration install nvim
rex-im-select status
```

直连远程主机时应看到 `route=rex/remote`。重启编辑器即可加载插件。下载、托管窗格、VSCodeVim、排障和更新见[使用指南](docs/guide.zh-CN.md)。

## 致谢

- [Rex](https://www.superlogical.com/rex/) 提供了识别窗格控制端和转发远程请求的能力。
- [macism](https://github.com/laishulu/macism/blob/v4.0.0/TSMUtils.swift) 为 macOS 前台应用中的输入法激活机制提供了实现参考。
- [im-select](https://github.com/daipeihust/im-select) 启发了通过命令行查询和切换输入源的设计。

## 许可协议

[MIT](LICENSE)
