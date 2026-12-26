() {
# Source after bindkey -v. Preserve existing ZLE widgets and key bindings.
[[ -o interactive && -o zle ]] || return 0
if [[ -v REX_BLOCK ]]; then
  [[ -n $REX_BLOCK ]] || return 0
elif [[ $OSTYPE != darwin* || -v SSH_CLIENT || -v SSH_CONNECTION || -v SSH_TTY ]]; then
  return 0
fi
(( $+commands[rex-im-select] )) || return 0
autoload -Uz add-zle-hook-widget
typeset -g _rex_im_select_scope="zsh-$$-$RANDOM"
typeset -gi _rex_im_select_pending=0

_rex_im_select_keymap() {
  emulate -L zsh
  # Keep requests ordered even on a remote terminal. Skip unrelated keymaps.
  if [[ $KEYMAP == vicmd ]]; then
    # A lost insert reply may hide a successful restore. Every new vicmd
    # entry must check the desktop, even with a restore still pending.
    _rex_im_select_pending=1
    command rex-im-select --scope "$_rex_im_select_scope" normal
  elif [[ $KEYMAP == viins || $KEYMAP == main ]]; then
    _rex_im_select_insert
  fi
  return 0
}

_rex_im_select_insert() {
  emulate -L zsh
  if (( _rex_im_select_pending )); then
    command rex-im-select --scope "$_rex_im_select_scope" insert && _rex_im_select_pending=0
  fi
  return 0
}

add-zle-hook-widget keymap-select _rex_im_select_keymap
add-zle-hook-widget line-finish _rex_im_select_insert
}
