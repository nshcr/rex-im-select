# rex-im-select 使用指南

[快速开始](../README.zh-CN.md) · [English](guide.md)

[下载安装](#downloads) · [验证切换](#verify-switching) · [故障排查](#troubleshooting) · [主机授权](#hosts) · [插件配置](#integrations) · [命令参考](#commands) · [更新和移除](#updates)

<a id="downloads"></a>
## 下载安装

已用 Homebrew 安装的用户可以直接[配置插件](../README.zh-CN.md#setup)。手动安装时，从[同一次发布](https://github.com/nshcr/rex-im-select/releases)下载**当前安装机器**对应的压缩包和 `SHA256SUMS`。用 Mac 连接 Linux 时，两边需要下载不同的包。

| 系统 | 压缩包 | 能否切换这台机器的输入法 |
| --- | --- | --- |
| macOS，Apple 芯片或 Intel | `rex-im-select-macos-universal.tar.gz` | 可以 |
| Windows x64 | `rex-im-select-windows-x86_64.zip` | 可以，需在已登录的桌面会话中运行 |
| Linux，`uname -m` 显示 `x86_64` | `rex-im-select-linux-x86_64.tar.gz` | 仅用于运行编辑器或 Shell |
| Linux，`uname -m` 显示 `aarch64` | `rex-im-select-linux-aarch64.tar.gz` | 仅用于运行编辑器或 Shell |

正式发行的 macOS 通用程序使用 Developer ID 签名并通过 Apple 公证。首次运行时，macOS 可能需要联网验证。

**macOS 和 Linux**　把压缩包和校验清单放进一个新目录，进入该目录，将下面的文件名换成实际下载的文件名。将输出的校验值与 `SHA256SUMS` 中对应文件的那一行核对。Linux 上如果没有 `shasum`，可以运行 `sha256sum "$archive"`。

```sh
archive=rex-im-select-macos-universal.tar.gz
shasum -a 256 "$archive"
```

校验一致后再解压安装。如果 `$HOME/.local/bin` 还不在 Shell 的 `PATH` 中，记得加上。

```sh
tar -xzf "$archive"
mkdir -p "$HOME/.local/bin"
install -m 755 rex-im-select "$HOME/.local/bin/rex-im-select"
```

**Windows**　在 PowerShell 运行 `Get-FileHash .\rex-im-select-windows-x86_64.zip -Algorithm SHA256`，与 `SHA256SUMS` 核对。一致后解压到固定目录，例如 `%USERPROFILE%\Tools\rex-im-select`。在 Windows 搜索“编辑账户的环境变量”。在“用户变量”中编辑 `Path`，点“新建”，添加包含 `rex-im-select.exe` 的目录。重启 Rex，再打开新终端。

在每台机器上运行 `rex-im-select --version` 检查版本，然后按照[配置说明](../README.zh-CN.md#setup)启用插件。

<a id="verify-switching"></a>
## 验证切换

远程使用时，先在获得焦点的 Rex 窗格中运行 `rex-im-select status`。直连会话应显示 `rex/remote`，托管终端应显示 `rex/hosted`。再运行 `rex-im-select list`，确认列出的是手边 Mac 或 Windows 电脑上的输入源。

停用其他自动切换输入法的脚本并重启 Vim 或 Neovim。在插入模式下输入一段中文、日语或韩语，确认上屏后按 Esc，用 `hjkl` 移动光标。观察手边电脑的输入法指示器，此时应已切到直输布局。按 `i` 后应恢复原输入法。如果在普通模式下手动换过布局，返回插入模式时会保留你的选择。用 `:q` 或 `ZQ` 退出后，Shell 会使用普通模式的布局。

<a id="troubleshooting"></a>
## 故障排查

先点一下**运行编辑器的窗格**，在该窗格里依次运行 `rex-im-select status` 和 `rex-im-select list`。后者应该列出手边电脑上的输入法。按下表查找对应的现象。

| 现象 | 检查方法 |
| --- | --- |
| 找不到控制窗格的客户端，或窗格没有焦点 | 把 Rex 切到前台，点击目标窗格后重试。在 Windows 新打开的会话中，可以先在空命令行按一下 End。 |
| 找不到接收端 | 在打字电脑的 Rex 命令面板里打开 **Input Plugin Status**，选中主机并按回车看详情。找不到该主机时，[核对授权列表](#hosts)并重新加载 Rex 配置。 |
| 显示 `Waiting` 或设备名称冲突 | 插件需要识别出唯一的本地 Rex 桌面客户端。给每台打字电脑设置不同的 Rex 设备名，同一台电脑连到不同服务器时保持名字一致。 |
| 显示 `Retrying` | 接收进程退出或停止响应时，插件会自动重连。若一直重试，在打字电脑上运行 `rex --autostart=false --timeout 15s -S dev server status --json`，把 `dev` 换成实际主机名，检查连接报错或密码提示。 |
| 显示 `Ready` 仍无法切换 | 在打字电脑上运行 `rex-im-select integration status rex`。迁移程序后，已注册的接收端可能还在使用旧路径。先[检查运行中的配置](#updates)，再核对窗格焦点和设备名。 |
| 找不到 ASCII 布局 | 在打字电脑上启用 ABC 或美式键盘，再用 `list` 确认它标有 `ASCII`。 |
| 命令能切换，Vim 里没反应 | 在 Vim 中运行 `:echo exepath('rex-im-select')` 和 `:filter /rex_im_select/ scriptnames`。空结果分别说明找不到命令或未加载插件。Vim 需要支持 `+job`。 |
| VSCodeVim 提示 `Unable to find` | 查看 [VSCodeVim 路径校验](#vscodevim)，尤其是 Windows 用户目录名含空格时。 |
| Windows 会话打不开远程 Mac 终端 | 如果 Rex 报告 `the host has not been reached`，尝试用 `rex -S dev new` 直接在 Mac 上创建会话。 |

<a id="hosts"></a>
## 主机授权

远程切换需要两端都能执行 Rex 命令，已验证的服务端版本为 1.1.0-preview.4（API 69）。在打字的电脑上，将 `dev` 换成实际主机名，确认 `rex --autostart=false --timeout 15s -S dev server status --json` 无需输入密码就能成功。即使已有打开的桌面会话，插件也要单独建立连接。

直连远程主机时，使用打字电脑上 `rex hosts` 列出的名称。如果会话和终端分开运行，`-S` 指定管理会话的服务器，`-H` 指定运行终端的主机。打开窗格后，运行 `rex-im-select status` 查看请求走的路径。

| 在打字电脑上运行 | 需要授权的远程主机 | 预期路径 |
| --- | --- | --- |
| `rex new` | 无 | `rex/local` |
| `rex -S dev new` | `dev` | `rex/remote` |
| `rex new -H dev` | `dev` | `rex/hosted` |
| `rex -S studio new -H dev` | `studio` 和 `dev` | `rex/hosted` |

最后一行中，`studio` 会在自己的主机列表中查找 `dev`。打字电脑也要能直接连接这两台服务器，且无需手动输入密码。配置插件时，请用**打字电脑上的** `rex hosts` 列出的名称。只负责管理会话的机器装 Rex Server 即可。

[首次配置](../README.zh-CN.md#setup)时，在打字的电脑上使用 `integration install rex`。请只授权可信账号，该账号下的其他进程也能请求切换输入法。

如果已经授权了 `dev`，现在想加上 `studio`，更新时需要同时列出两台主机。**指定 `--host` 会替换整份授权列表**。省略该选项则保留原列表。

```sh
rex-im-select integration update rex --host dev --host studio
rex config check
```

检查通过后执行 `rex config reload`。如果想撤销所有远程权限并保留命令面板功能，执行 `rex-im-select integration update rex --clear-hosts`，再检查并重新加载。**重新加载前，原来的权限仍然生效**。

<a id="integrations"></a>
## 插件配置

在运行相应应用的机器上执行 `rex-im-select integration install`，后面加一个或多个插件名。例如用 `rex-im-select integration install nvim zsh --dry-run` 预览改动，去掉 `--dry-run` 即可安装。

| 插件名 | 安装后如何使用 |
| --- | --- |
| `rex` | 在 Mac 或 Windows 的命令面板添加输入源选择器和 **Input Plugin Status**。首次安装时不指定主机，只启用面板功能。检查并重新加载 Rex 配置。 |
| `nvim`、`vim` | 重启编辑器。如果 Vim 已经加载 Neovim 的插件目录，只装 `nvim` 即可。每个编辑器进程单独记住输入法，退出时清除记录。 |
| `zsh`、`fish` | 在 macOS 或 Linux 上打开交互式 Shell，首次显示提示符时自动切到能直接输入英文的键盘布局。 |
| `zsh-vi` | 在 `.zshrc` 的插件配置块之前加上 `bindkey -v`。新开的 Zsh 进入 Vi 命令模式时切换，返回输入模式或结束当前行时恢复。 |
| `vscode` | 需单独安装 VSCodeVim。此操作会替换本机 Mac 或 Windows 上 VS Code 默认配置中的输入法切换命令。重新加载窗口后生效。不支持 VS Code Remote。 |

**固定普通模式的键盘布局**　默认保留正在使用的 ASCII 键盘布局。如果当前输入法需要组字或当前布局无法直接输入 ASCII，插件会选一个可用的 ASCII 布局。比如希望 Mac 始终使用 ABC，先用 `rex-im-select list` 确认 `com.apple.keylayout.ABC` 标有 `ASCII`。确保在插件加载前设置好这个变量。可以在 vimrc 中写入 `let g:rex_im_select_source = 'com.apple.keylayout.ABC'`，或在 `init.lua` 中设置 `vim.g.rex_im_select_source = 'com.apple.keylayout.ABC'`。如果会交替使用 Windows 和 Mac 打字，建议留空。

**平台限制**　Windows 按键盘布局恢复，无法区分共享同一布局句柄（HKL）的多个输入配置。macOS 端在前台应用中激活输入法时可能用到私有接口。如果只想使用公开的文本输入源（TIS）接口，在启动命令的环境中设置 `REX_IM_SELECT_TIS_ONLY=1`。远程使用时，Mac 上的 Rex 插件也需要继承这个变量。

### VSCodeVim

官方 VSCodeVim 扩展校验命令时只读取第一个空格前的内容。程序路径含空格时，即使加了引号，也可能提示 `Unable to find`。

在 Windows 上，安装器会尝试使用不含空格的目录别名，确认路径指向同一程序后才会采用。如果路径仍需加引号，推荐使用 [nshcr 维护的 VSCodeVim 分支](https://github.com/nshcr/VSCodeVim/tree/codex/fix-ime-multicursor)，它在 Windows 和 macOS 上都支持带引号的路径。

<a id="commands"></a>
## 命令参考

想单独验证切换机制时，先选中拼音等输入法，在同一窗格里依次运行下列命令。执行 `normal` 后，`current` 应显示直输键盘布局，`snapshot` 应包含原来的输入法。执行 `insert` 后，输入法应恢复，记录应显示为 `snapshot=null`。

```sh
rex-im-select --scope demo normal
rex-im-select --scope demo status
rex-im-select --scope demo insert
rex-im-select --scope demo status
```

| 放在 `rex-im-select` 之后的命令 | 作用 |
| --- | --- |
| `get`、`list` | 打印当前输入源 ID，或列出可用输入源。列表的第一列就是 ID。 |
| `ascii`、`set ID`、`toggle A B` | 选择直输键盘布局、指定输入源，或在当前为 A 时切到 B，其余情况切到 A。 |
| `normal [ID]`、`insert` | 发生切换时才保存原输入源，重复进入普通模式仍保留最初记录。返回输入模式时恢复一次，期间手动切换过则以手动选择为准。 |
| `finish [ID]` | 退出编辑器时使用直输布局或指定 ID。只清除当前作用域的自动恢复记录，保留用 `save` 手动保存的记录。 |
| `save`、`restore`、`forget` | 手动保存、强制恢复或丢弃记录。`insert` 不会消耗手动保存的记录。 |
| `status` | 查看请求路径、作用域、当前输入源和待恢复的记录。默认作用域与编辑器各自独立。 |

选项放在命令之前。`--json` 输出结构化数据，同一窗格里的不同脚本可用不同的 `--scope NAME` 分开保存记录。**只有想控制执行命令的那台电脑时**才用 `--local`。在远程终端里加上它可能误切远程桌面的输入法。

<a id="updates"></a>
## 更新和移除

远程使用时，**先更新打字电脑上的命令和 Rex 插件**，让它能处理编辑器退出时的 `finish`，再更新各编辑器端。每台电脑上运行 `brew upgrade rex-im-select`，或用新下载的可执行文件替换原文件，然后更新已安装的集成。

```sh
rex-im-select integration update
rex-im-select integration status
```

更新会保留授权列表。重启受影响的编辑器和 Shell 以加载新插件。迁移程序后，即使旧软链仍可用，也请用新入口的绝对路径运行更新，已托管的 VSCodeVim 命令也会随之刷新。Vim、Neovim 和 Zsh Vi 能在现有 `PATH` 中查找迁移后的程序。Vim 中显式指定的绝对路径保持固定。

**在打字电脑上检查运行中的 Rex 插件**。文件显示 `current` 表示磁盘内容已是最新。只启用命令面板功能时，无需运行管理进程。运行状态为 `stale` 则说明仍在使用其他配置，或原程序已不存在。看到 `stale`、`inactive` 或 `stopped` 时，按 `rex-im-select integration status rex` 的提示操作。只有 `rex config check` 通过后才执行 `rex config reload`，然后回到原窗格重试 `rex-im-select status`。

若显示 `unverified`，检查 `PATH` 中是否有 `rex`、本机服务是否可达。安装器不会自行启动或重载 Rex。遇到 `unmanaged` 文件冲突、预览会改变配置的操作时，会跳过运行状态检查。使用脚本时，`--json` 除了 `files` 还会返回 `rex_runtime`、`rex_reload_required` 和 `rex_next_steps`。

移除插件时，用 `integration status` 查找路径，只删除插件文件或带起止标记的完整配置块。移除 Rex 插件时先删除加载插件的配置块，再删除模块文件，然后检查并重新加载配置。VSCodeVim 可将 `vim.autoSwitchInputMethod.enable` 设为 `false`。停用所有插件后，运行 `brew uninstall rex-im-select` 或删除手动安装的可执行文件。
