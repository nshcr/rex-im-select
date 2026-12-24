# Wait for the first prompt so PATH is ready and Rex can attach the pane.
if [[ -o interactive ]]; then
  autoload -Uz add-zsh-hook
  _rex_im_select_startup() {
    emulate -L zsh
    add-zsh-hook -d precmd _rex_im_select_startup
    [[ -t 0 && -t 1 && -n $TTY ]] || return 0
    if [[ -v REX_BLOCK ]]; then
      [[ -n $REX_BLOCK ]] || return 0
    elif [[ $OSTYPE != darwin* || -v SSH_CLIENT || -v SSH_CONNECTION || -v SSH_TTY ]]; then
      return 0
    fi
    local key="${REX_BLOCK-}:$TTY"
    [[ ${REX_IM_SELECT_SESSION-} != "$key" ]] || return 0
    [[ -z ${_rex_im_select_retry-} || $_rex_im_select_retry == "$key" ]] || return 0
    (( $+commands[rex-im-select] )) || return 0
    if command rex-im-select ascii </dev/null >/dev/null 2>&1; then
      export REX_IM_SELECT_SESSION="$key"
    elif [[ -n ${REX_BLOCK-} && -z ${_rex_im_select_retry-} ]]; then
      # An owner may not exist yet. Retry on just one more prompt.
      typeset -g _rex_im_select_retry="$key"
      add-zsh-hook precmd _rex_im_select_startup
    fi
    return 0
  }
  add-zsh-hook precmd _rex_im_select_startup
fi
