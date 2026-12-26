# rex-im-select

English · [简体中文](README.zh-CN.md) · [User guide](docs/guide.md) · [Development](docs/development.md)

**Edit remotely. Switch input methods automatically on the computer where you type.**

rex-im-select switches and restores input methods for Vim, Neovim and interactive shells. When you run Neovim on a Linux server over [Rex](https://www.superlogical.com/rex/), pressing Esc selects a direct keyboard layout on your Mac or Windows PC. Returning to Insert mode restores your input method.

Local use works in any terminal on macOS or Windows. No Rex installation is required.

[Use cases](#use-cases) · [Strengths](#strengths) · [Limitations](#limitations) · [Installation](#installation) · [Acknowledgements](#acknowledgements) · [License](#license)

## Use cases

- **Writing Chinese, Japanese or Korean in remote Neovim.** Commit the text and press Esc. Your Mac switches to a layout such as ABC. Type `ciw` to change the word under the cursor and your previous input method returns as Neovim enters Insert mode.
- **Editing Vietnamese or Russian locally.** Telex can consume Latin keystrokes, and a Cyrillic layout can map `hjkl` to other letters. Both can trigger a switch. An active ASCII layout such as Dvorak stays selected.
- **Editing a command in Zsh vi mode.** Press Esc to navigate a long command, then `A` to append text with the previous input method. In Zsh or Fish, the optional startup hook selects a direct layout at the first prompt.

## Strengths

- **Remote switching follows the focused Rex pane.** As you move between development hosts, Rex routes each request to the computer controlling that pane. You can use your usual input method without installing it or configuring local layout IDs on each server.
- **Automatic layout selection.** The CLI checks the input source type and whether it can type ASCII directly. This works beyond CJK input methods and keeps your current layout when it already works for commands.
- **Independent restore state.** Each editor process keeps its own record. A manual layout change in Normal mode takes precedence. Quitting clears the record without reactivating the editor's input method in the shell.
- **One executable.** The bundled hooks can report mode changes with `normal` and `insert`. Launch your editor and shell as usual, without command wrappers or a separate input server to manage.

## Limitations

- Remote switching requires a focused Rex pane and unattended access to trusted hosts. Plain SSH cannot route requests back to your keyboard.
- Linux can run the editor or shell, but cannot control a local Linux desktop. The Zsh and Fish integrations target macOS and Linux.
- Windows cannot distinguish input profiles that share a keyboard layout handle. macOS may use private APIs for focused-app activation. See [platform details](docs/guide.md#integrations).

<a id="setup"></a>
## Installation

Install on the computer where you type and, for remote use, the host running the editor or shell. Use the same version on both. Install from [GitHub Releases](https://github.com/nshcr/rex-im-select/releases) or use Homebrew on macOS or Linux. For unreleased builds, see [Development](docs/development.md).

```sh
brew install nshcr/tap/rex-im-select
```

**Local use.** Install the hooks for your editor or shell, then restart it. This example enables Neovim and the Zsh startup hook.

```sh
rex-im-select integration install nvim zsh
```

Available components include `vim`, `nvim`, `zsh`, `fish` and `zsh-vi`. For `zsh-vi`, enable `bindkey -v` before the installed block. On Windows, select `vim` or `nvim`.

**Remote use.** Install the Rex plugin on the Mac or Windows PC where you type. Choose trusted names from `rex hosts`. This example authorizes both `dev` and `studio`. For `dev` alone, omit `--host studio`.

```sh
rex-im-select integration install rex --host dev --host studio
rex config check
```

If the check passes, run `rex config reload`. **Supplying `--host` replaces the entire list.** Include every host you want to keep when you [update permissions](docs/guide.md#hosts).

Install the relevant integration **on each remote host running the editor or shell**. For example, run these commands in the focused pane on `dev` to enable the Neovim plugin.

```sh
rex-im-select integration install nvim
rex-im-select status
```

A direct remote session should report `route=rex/remote`. Restart the editor to load the plugin. See the [user guide](docs/guide.md) for downloads, hosted panes, VSCodeVim, troubleshooting and updates.

## Acknowledgements

- [Rex](https://www.superlogical.com/rex/) provides the pane ownership and remote actions that make cross-host switching possible.
- [macism](https://github.com/laishulu/macism/blob/v4.0.0/TSMUtils.swift) informed how the macOS backend activates an input method in the focused app.
- [im-select](https://github.com/daipeihust/im-select) inspired the command-line interface for querying and selecting input sources.

## License

[MIT](LICENSE)
