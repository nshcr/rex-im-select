# Using rex-im-select

[Quick start](../README.md) · [简体中文](guide.zh-CN.md)

[Downloads](#downloads) · [Verify switching](#verify-switching) · [Troubleshooting](#troubleshooting) · [Hosts](#hosts) · [Integrations](#integrations) · [Commands](#commands) · [Updates](#updates)

## Downloads

If you installed with Homebrew, go straight to [setup](../README.md#setup). Otherwise download the archive for **the computer you are installing on** and `SHA256SUMS` from the [same release](https://github.com/nshcr/rex-im-select/releases). For example, a Mac connecting to Linux needs two different archives.

| System | Archive | Can control the keyboard here? |
| --- | --- | --- |
| macOS, Apple Silicon or Intel | `rex-im-select-macos-universal.tar.gz` | Yes |
| Windows x64 | `rex-im-select-windows-x86_64.zip` | Yes, in the signed-in desktop session |
| Linux, `uname -m` shows `x86_64` | `rex-im-select-linux-x86_64.tar.gz` | Editor or shell only |
| Linux, `uname -m` shows `aarch64` | `rex-im-select-linux-aarch64.tar.gz` | Editor or shell only |

The macOS binary in each official release is signed with Developer ID and notarized by Apple. Gatekeeper may need an internet connection to verify it on first launch.

**macOS and Linux.** Put the archive and checksums in a new directory. Open a terminal there and replace the filename below as needed. Compare the printed hash with the line for that archive in `SHA256SUMS`. On Linux, use `sha256sum "$archive"` if `shasum` is unavailable.

```sh
archive=rex-im-select-macos-universal.tar.gz
shasum -a 256 "$archive"
```

Continue only if the hash matches. Add `$HOME/.local/bin` to your shell's `PATH` if needed.

```sh
tar -xzf "$archive"
mkdir -p "$HOME/.local/bin"
install -m 755 rex-im-select "$HOME/.local/bin/rex-im-select"
```

**Windows.** In PowerShell, run `Get-FileHash .\rex-im-select-windows-x86_64.zip -Algorithm SHA256` and compare the result with `SHA256SUMS`. If it matches, extract the ZIP to a permanent folder such as `%USERPROFILE%\Tools\rex-im-select`. Search Windows for **Edit environment variables for your account**. Under **User variables**, edit `Path`, choose **New** and add the folder containing `rex-im-select.exe`. Restart Rex and open a new terminal.

Run `rex-im-select --version` on each machine. Follow the [setup instructions](../README.md#setup) to activate the integrations.

## Verify switching

For a remote session, run `rex-im-select status` in the focused Rex pane. Expect `rex/remote` for a direct session or `rex/hosted` for a hosted terminal. Run `rex-im-select list` to confirm you see the input sources on the Mac or Windows PC where you type.

Disable any other input-switching hooks and restart Vim or Neovim. In Insert mode, enter text with a Chinese, Japanese or Korean input method and commit it. Press Esc and move with `hjkl`. Watch the input indicator on the computer where you type. It should switch to a direct layout, then return to the previous input method on `i`. If you pick another layout in Normal mode, returning to Insert respects that choice. Quit with `:q` or `ZQ` to leave the shell on your Normal mode layout.

## Troubleshooting

Start in the **focused pane where you run the editor**. Run `rex-im-select status`, then `rex-im-select list`. The list should show the keyboards on the computer where you type. Use the first matching symptom below.

| Symptom | What to check |
| --- | --- |
| No owner or focus | Bring Rex to the foreground, click the target pane and retry. In a newly opened Windows session, press End at an empty prompt first. |
| Missing receiver | On the computer where you type, open **Input Plugin Status** from the Rex command palette. Select the host and press Enter for details. If the host is missing, [check the host list](#hosts) and reload Rex. |
| `Waiting` or conflicting device labels | The plugin needs to identify one local Rex desktop app. Give each input computer a unique Rex device label and use it consistently across servers. |
| `Retrying` | The plugin automatically reconnects a stopped or unresponsive receiver. If this persists, run `rex --autostart=false --timeout 15s -S dev server status --json` on the input computer. Replace `dev` with your host name and resolve any connection error or password prompt. |
| `Ready` but no switch | Run `rex-im-select integration status rex` on the computer where you type. After a move, a registered receiver can still use an old path. [Check the loaded configuration](#updates) first, then verify focus and device labels. |
| No ASCII layout | Enable a keyboard such as ABC or US English on the input computer. Verify that `list` marks it `ASCII`. |
| Commands work but Vim does nothing | Inside Vim, try `:echo exepath('rex-im-select')` and `:filter /rex_im_select/ scriptnames`. An empty result means Vim cannot find the command or plugin. Vim needs `+job`. |
| VSCodeVim reports `Unable to find` | Check [VSCodeVim path validation](#vscodevim), especially if your Windows user directory contains spaces. |
| Windows cannot open a hosted Mac terminal | If Rex reports `the host has not been reached`, open a session directly on the Mac with `rex -S dev new`. |

## Hosts

Remote switching requires the Rex CLI on both ends. The tested server version is 1.1.0-preview.4 (API 69). On the computer where you type, check that `rex --autostart=false --timeout 15s -S dev server status --json` succeeds without a password prompt. The plugin connects independently of any open desktop session.

For a direct connection, use the name from `rex hosts` on the computer where you type. For more complex sessions, `-S` chooses the server managing the session and `-H` chooses where the terminal runs. Check the route with `rex-im-select status` in the resulting pane.

| Command on the computer where you type | Allow these remote hosts | Expected route |
| --- | --- | --- |
| `rex new` | None | `rex/local` |
| `rex -S dev new` | `dev` | `rex/remote` |
| `rex new -H dev` | `dev` | `rex/hosted` |
| `rex -S studio new -H dev` | `studio` and `dev` | `rex/hosted` |

In the last example, `studio` looks up `dev` in its own host list. The computer where you type also needs direct, unattended access to both servers. Use their names from **its own** `rex hosts` list when configuring the plugin. A machine that only manages sessions needs Rex Server alone.

For [initial setup](../README.md#setup), use `integration install rex` on the computer where you type. Only authorize trusted accounts. Other processes running under those accounts can also request input changes.

To add `studio` while retaining `dev` on an existing installation, list both hosts. **Each update with `--host` replaces the list.** Omitting the option preserves it.

```sh
rex-im-select integration update rex --host dev --host studio
rex config check
```

Run `rex config reload` if the check passes. To revoke all remote access while keeping palette actions, run `rex-im-select integration update rex --clear-hosts`, then check and reload. **Previous permissions remain active until reload.**

## Integrations

Run `rex-im-select integration install` followed by one or more names on the machine running that app. For example, `rex-im-select integration install nvim zsh --dry-run` previews the changes. Remove `--dry-run` to install.

| Name | What happens after installation |
| --- | --- |
| `rex` | Adds a keyboard picker and **Input Plugin Status** on Mac or Windows. A first install without hosts enables only palette actions. Check and reload Rex. |
| `nvim`, `vim` | Restart the editor. If Vim already loads Neovim's plugin directory, install only `nvim`. Each editor process keeps its own saved input method and clears it on exit. |
| `zsh`, `fish` | A new interactive shell on macOS or Linux selects a direct keyboard layout at the first prompt. |
| `zsh-vi` | Add `bindkey -v` before the installed block in `.zshrc`. A new Zsh switches for Vi command mode and restores when you return to typing or finish the line. |
| `vscode` | Install VSCodeVim separately. This replaces its input-switching commands in the default local VS Code profile on Mac or Windows. Reload the window. VS Code Remote is unsupported. |

**Choose a specific Normal mode layout.** Ordinarily, the plugin keeps any active ASCII keyboard layout. For a composing input method or a non-ASCII layout, it selects an available ASCII layout. To always use ABC on a Mac, first check that `rex-im-select list` shows `com.apple.keylayout.ABC` marked `ASCII`. Set `let g:rex_im_select_source = 'com.apple.keylayout.ABC'` in your vimrc or `vim.g.rex_im_select_source = 'com.apple.keylayout.ABC'` in `init.lua` before the plugin loads. Leave it unset if you use both Windows and Mac keyboards.

**Platform limits.** Windows restores a keyboard layout and cannot distinguish input profiles sharing the same layout handle (HKL). On macOS, activating the input method in the focused app can use private APIs. To use only public Text Input Sources APIs, set `REX_IM_SELECT_TIS_ONLY=1` in the environment that launches the command. For remote requests the Rex plugin on the Mac must inherit that setting.

### VSCodeVim

The upstream VSCodeVim validator checks only the text before the first space in a command. A path containing spaces can trigger `Unable to find` even when quoted.

On Windows, the installer uses a space-free directory alias when it can verify that the path points to the same executable. If the path still needs quotes, we recommend the [nshcr/VSCodeVim fork](https://github.com/nshcr/VSCodeVim/tree/codex/fix-ime-multicursor), which supports quoted paths on Windows and macOS.

## Commands

To test switching independently of your editor, choose a composing input method, then run these commands in the same pane. After `normal`, `current` should show the direct layout and `snapshot` should contain the original source. After `insert`, expect the original source and `snapshot=null`.

```sh
rex-im-select --scope demo normal
rex-im-select --scope demo status
rex-im-select --scope demo insert
rex-im-select --scope demo status
```

| Command after `rex-im-select` | Effect |
| --- | --- |
| `get`, `list` | Print the current input source ID or list available sources. Use the first column as the ID. |
| `ascii`, `set ID`, `toggle A B` | Choose a direct layout, switch to a specific ID, or switch from A to B and otherwise to A. |
| `normal [ID]`, `insert` | Save only when switching. Repeated Normal events keep the original. Restore once unless you manually chose a different source. |
| `finish [ID]` | End an editor session on a direct layout or the specified ID. Clear only this scope’s automatic restore, preserving any explicit `save`. |
| `save`, `restore`, `forget` | Save explicitly, force a restore or discard the record. `insert` leaves explicit saves alone. |
| `status` | Show route, scope, current ID and pending restore. The default scope is separate from the editor's. |

Put options before the command. Use `--json` for structured output and a unique `--scope NAME` for each script in a pane. **Use `--local` only when you want to control the computer running the command.** In a remote shell it can switch the wrong desktop.

## Updates

For remote use, **update the input computer first**, including its Rex plugin, so it can handle `finish` when you quit an editor. Then update each editor host. On each machine, run `brew upgrade rex-im-select` or replace the executable with the new download, then refresh the installed integrations.

```sh
rex-im-select integration update
rex-im-select integration status
```

Updates preserve the host list. Restart affected editors and shells to load new plugin code. If you moved the executable, invoke the new absolute path for the update, even if an old symlink still works. This also refreshes managed VSCodeVim commands. Vim, Neovim and Zsh Vi can find a replacement on their existing `PATH`. An absolute command configured in Vim stays pinned.

**Check the running Rex plugin on the input computer.** Files marked `current` are up to date on disk. A palette-only installation needs no running manager. A `stale` runtime still uses different settings or a missing executable. For `stale`, `inactive` or `stopped`, follow the commands shown by `rex-im-select integration status rex`. Run `rex config reload` only after `rex config check` succeeds. Then retry `rex-im-select status` in the original pane.

If the runtime is `unverified`, check that `rex` is on `PATH` and that the local server is reachable. The installer never starts or reloads Rex. It skips the live check for conflicting `unmanaged` files and previews that would change the configuration. For scripts, `--json` reports `rex_runtime`, `rex_reload_required` and `rex_next_steps` alongside `files`.

To remove an integration, use `integration status` to locate its files. Remove only the plugin file or the entire marked block. For Rex, remove the loader block before deleting its modules, then check and reload. For VSCodeVim, set `vim.autoSwitchInputMethod.enable` to `false`. Once all integrations are disabled, uninstall the command with `brew uninstall rex-im-select` or remove the manually installed executable.
