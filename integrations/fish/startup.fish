# Wait for the first prompt so PATH is ready and Rex can attach the pane.
if status is-interactive
    function __rex_im_select_startup --on-event fish_prompt
        functions -e __rex_im_select_startup
        isatty stdin; and isatty stdout; or return 0
        if set -q REX_BLOCK
            test -n "$REX_BLOCK"; or return 0
        else if set -q SSH_CLIENT; or set -q SSH_CONNECTION; or set -q SSH_TTY
            return 0
        end
        command -q rex-im-select; or return 0
        set -l terminal (tty 2>/dev/null); or return 0
        set -l key "$REX_BLOCK:$terminal"
        test "$REX_IM_SELECT_SESSION" != "$key"; or return 0
        if command rex-im-select ascii </dev/null >/dev/null 2>&1
            set -gx REX_IM_SELECT_SESSION "$key"
        else if set -q REX_BLOCK
            # An owner may not exist yet. Retry on just one more prompt.
            function __rex_im_select_retry --on-event fish_prompt --inherit-variable key
                functions -e __rex_im_select_retry
                set -l terminal (tty 2>/dev/null); or return 0
                test "$REX_BLOCK:$terminal" = "$key"; or return 0
                command -q rex-im-select; or return 0
                if command rex-im-select ascii </dev/null >/dev/null 2>&1
                    set -gx REX_IM_SELECT_SESSION "$key"
                end
            end
        end
    end
end
