# Atelier shell integration for zsh: marks each prompt and command (OSC 133) and the folder (OSC 7)
# for the terminal to read. Nothing is printed but those escapes, and $? is never changed.
#
# The hooks go in on the first prompt, after your .zshrc: precmd first, to read the status of
# what ran before anything changes it, preexec last. The prompt mark says `atelier`: this shell
# has the clear key bound. A line Atelier hands over in ATELIER_FIRST_PROMPT (a new task's setup)
# runs then, once, as if typed after your .zshrc: your PATH, your functions.

# Sets _atelier_url to $1 percent-encoded, byte by byte.
_atelier_urlencode() {
    builtin emulate -L zsh -o no_multibyte
    builtin local text=$1 out= char hex
    builtin local -i i
    for (( i = 1; i <= $#text; i++ )); do
        char=$text[i]
        if [[ $char == [a-zA-Z0-9/._~-] ]]; then
            out+=$char
        else
            builtin printf -v hex '%%%02X' "'$char"
            out+=$hex
        fi
    done
    builtin typeset -g _atelier_url=$out
}

_atelier_precmd() {
    builtin local -i ret=$?
    builtin emulate -L zsh
    _atelier_urlencode $PWD
    builtin printf '\e]133;D;%d\a\e]7;file://%s%s\a\e]133;A;atelier\a' $ret $HOST $_atelier_url
    return ret
}

_atelier_preexec() {
    builtin emulate -L zsh
    if [[ -n $1 ]]; then
        _atelier_urlencode $1
        builtin printf '\e]133;C;cmdline_url=%s\a' $_atelier_url
    else
        builtin printf '\e]133;C\a'
    fi
}

_atelier_first_prompt() {
    builtin local -i ret=$?
    # The key Atelier sends for ⌘K (no keyboard sends it): clear the screen, redraw the prompt.
    builtin local keymap
    for keymap in emacs viins vicmd; do
        builtin bindkey -M $keymap '\e[9999~' clear-screen
    done
    precmd_functions=(_atelier_precmd ${precmd_functions:#(_atelier_first_prompt|_atelier_precmd)})
    preexec_functions=(${preexec_functions:#_atelier_preexec} _atelier_preexec)
    if [[ -n ${ATELIER_FIRST_PROMPT-} ]]; then
        # Gone from the environment first: a shell started from it never runs it again.
        builtin local first=$ATELIER_FIRST_PROMPT
        builtin unset ATELIER_FIRST_PROMPT
        # On the terminal itself, from a clean line: a prompt's instant prompt (Powerlevel10k)
        # may still hold this shell's output in a file and its input from nowhere.
        if { : >/dev/tty } 2>/dev/null; then
            builtin print -n '\r\e[K' >/dev/tty
            builtin eval "$first" </dev/tty >/dev/tty 2>&1
        else
            builtin eval "$first"
        fi
    fi
    _atelier_precmd
    return ret
}

builtin typeset -ga precmd_functions preexec_functions
precmd_functions+=(_atelier_first_prompt)
