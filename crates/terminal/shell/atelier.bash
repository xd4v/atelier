# Atelier shell integration for bash: marks each prompt and command (OSC 133) and the folder
# (OSC 7) for the terminal to read. Nothing is printed but those escapes, and $? is never changed.
#
# Bash 4+ starts as a login shell in POSIX mode with ENV pointing here, so it reads nothing else;
# bash 3.2 starts with --rcfile pointing here. Either way this reads your startup files first,
# as a login bash would, and edits none of them. Turn it off with ATELIER_SHELL_INTEGRATION=0.

if [ -n "${ATELIER_BASH_POSIX-}" ]; then
    builtin set +o posix
    if [ -n "${ATELIER_BASH_ENV+set}" ]; then
        builtin export ENV="$ATELIER_BASH_ENV"
    else
        builtin unset ENV
    fi
fi
builtin unset ATELIER_BASH_POSIX ATELIER_BASH_ENV

if [ -r /etc/profile ]; then
    builtin . /etc/profile
fi
for _atelier_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [ -r "$_atelier_file" ]; then
        builtin . "$_atelier_file"
        break
    fi
done
builtin unset _atelier_file

if [[ ${ATELIER_SHELL_INTEGRATION-1} != 0 && -z ${_atelier_hooked-} ]]; then
    _atelier_hooked=1

    # Sets _atelier_url to $1 percent-encoded, byte by byte.
    _atelier_urlencode() {
        # Quoted: after `builtin`, `local` is a plain command and its words are split.
        builtin local LC_ALL=C text="$1" out='' char hex
        builtin local -i i byte
        for (( i = 0; i < ${#text}; i++ )); do
            char=${text:i:1}
            case $char in
                [a-zA-Z0-9/._~-]) out+=$char ;;
                *)
                    builtin printf -v byte '%d' "'$char"
                    # Bash 3.2 reads bytes past 127 as negative.
                    (( byte < 0 )) && byte+=256
                    builtin printf -v hex '%%%02X' "$byte"
                    out+=$hex
                    ;;
            esac
        done
        _atelier_url=$out
    }

    # The number of the newest history entry, so a line history skipped is not taken for it.
    _atelier_history_number() {
        builtin local entry
        entry=$(HISTTIMEFORMAT= builtin history 1)
        entry=${entry#"${entry%%[![:space:]]*}"}
        _atelier_number=${entry%%[!0-9]*}
        _atelier_entry=${entry#"$_atelier_number"}
        _atelier_entry=${_atelier_entry#\*}
        _atelier_entry=${_atelier_entry#  }
    }

    # The command mark, with the line when history has it as the newest entry.
    _atelier_command_mark() {
        _atelier_history_number
        if [[ -n $_atelier_number && $_atelier_number == "${_atelier_expected-}" ]]; then
            _atelier_urlencode "$_atelier_entry"
            builtin printf '\e]133;C;cmdline_url=%s\a' "$_atelier_url"
        else
            builtin printf '\e]133;C\a'
        fi
    }

    # First in PROMPT_COMMAND: the status of what ran, given back for the rest. On bash 3.2 it
    # disarms the DEBUG trap, so the rest of PROMPT_COMMAND is never taken for a command.
    _atelier_prompt_start() {
        builtin local ret=$?
        _atelier_at_prompt=
        builtin printf '\e]133;D;%d\a' "$ret"
        return $ret
    }

    # Last in PROMPT_COMMAND: the folder, then the prompt.
    _atelier_prompt_end() {
        builtin local ret=$?
        _atelier_urlencode "$PWD"
        builtin printf '\e]7;file://%s%s\a\e]133;A;atelier\a' "${HOSTNAME-}" "$_atelier_url"
        if [[ -n ${_atelier_ps0-} ]]; then
            _atelier_expected=$HISTCMD
        else
            # Bash 3.2: the next line is new if history's newest entry is past this one.
            _atelier_history_number
            _atelier_expected=$(( ${_atelier_number:-0} + 1 ))
            _atelier_at_prompt=1
        fi
        return $ret
    }

    # The key Atelier sends for ⌘K (no keyboard sends it): clear the screen, redraw the prompt.
    # Bound in every keymap: in vi-insert, Ctrl-L is not. The prompt mark says `atelier` so
    # Atelier knows this shell has it.
    for _atelier_keymap in emacs vi-insert vi-command; do
        builtin bind -m "$_atelier_keymap" '"\e[9999~": clear-screen'
    done
    builtin unset _atelier_keymap

    if [[ "$(builtin declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
        PROMPT_COMMAND=(_atelier_prompt_start "${PROMPT_COMMAND[@]}" _atelier_prompt_end)
    else
        PROMPT_COMMAND=$'_atelier_prompt_start\n'"${PROMPT_COMMAND-}"$'\n_atelier_prompt_end'
    fi

    if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )) && builtin shopt -q promptvars; then
        # PS0 is shown before every line runs, a subshell or a loop included.
        _atelier_ps0=1
        PS0="${PS0-}"'$(_atelier_command_mark)'
    else
        # Older bash: the DEBUG trap before the first command of a line, chained to any trap
        # already set. A line that is only a ( subshell ) is not seen.
        _atelier_debug() {
            [[ -n ${_atelier_at_prompt-} && -z ${COMP_LINE-} ]] || return 0
            [[ $BASH_COMMAND == _atelier_prompt_start* ]] && return 0
            _atelier_at_prompt=
            _atelier_command_mark
            return 0
        }
        _atelier_trap=$(builtin trap -p DEBUG)
        _atelier_trap=${_atelier_trap#"trap -- '"}
        _atelier_trap=${_atelier_trap%"' DEBUG"}
        _atelier_trap=${_atelier_trap//"'\\''"/"'"}
        builtin trap "_atelier_debug${_atelier_trap:+; $_atelier_trap}" DEBUG
        builtin unset _atelier_trap
    fi
fi

# A line Atelier hands over in ATELIER_FIRST_PROMPT (a new task's setup) runs once, now, after your
# startup files: as if typed at the first prompt, with your PATH and functions. Gone from the
# environment first, so a shell started from it never runs it again.
if [ -n "${ATELIER_FIRST_PROMPT-}" ]; then
    _atelier_first=$ATELIER_FIRST_PROMPT
    builtin unset ATELIER_FIRST_PROMPT
    # On the terminal itself: a prompt may still hold this shell's output, as zsh's can.
    if { : >/dev/tty; } 2>/dev/null; then
        builtin eval "$_atelier_first" </dev/tty >/dev/tty 2>&1
    else
        builtin eval "$_atelier_first"
    fi
    builtin unset _atelier_first
fi
