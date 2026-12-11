# oyez shell integration for zsh: marks each prompt and command (OSC 133) and the folder (OSC 7)
# for the terminal to read. Nothing is printed but those escapes, and $? is never changed.
#
# The hooks go in on the first prompt, after your .zshrc: precmd first, to read the status of
# what ran before anything changes it, preexec last. The prompt mark says `oyez`: this shell
# has the clear key bound. A line oyez hands over in OYEZ_FIRST_PROMPT (a new task's setup)
# runs then, once, as if typed after your .zshrc: your PATH, your functions.

# Sets _oyez_url to $1 percent-encoded, byte by byte.
_oyez_urlencode() {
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
    builtin typeset -g _oyez_url=$out
}

_oyez_precmd() {
    builtin local -i ret=$?
    builtin emulate -L zsh
    _oyez_urlencode $PWD
    builtin printf '\e]133;D;%d\a\e]7;file://%s%s\a\e]133;A;oyez\a' $ret $HOST $_oyez_url
    return ret
}

_oyez_preexec() {
    builtin emulate -L zsh
    if [[ -n $1 ]]; then
        _oyez_urlencode $1
        builtin printf '\e]133;C;cmdline_url=%s\a' $_oyez_url
    else
        builtin printf '\e]133;C\a'
    fi
}

_oyez_first_prompt() {
    builtin local -i ret=$?
    # The key oyez sends for ⌘K (no keyboard sends it): clear the screen, redraw the prompt.
    builtin local keymap
    for keymap in emacs viins vicmd; do
        builtin bindkey -M $keymap '\e[9999~' clear-screen
    done
    precmd_functions=(_oyez_precmd ${precmd_functions:#(_oyez_first_prompt|_oyez_precmd)})
    preexec_functions=(${preexec_functions:#_oyez_preexec} _oyez_preexec)
    if [[ -n ${OYEZ_FIRST_PROMPT-} ]]; then
        # Gone from the environment first: a shell started from it never runs it again.
        builtin local first=$OYEZ_FIRST_PROMPT
        builtin unset OYEZ_FIRST_PROMPT
        # On the terminal itself, from a clean line: a prompt's instant prompt (Powerlevel10k)
        # may still hold this shell's output in a file and its input from nowhere.
        if { : >/dev/tty } 2>/dev/null; then
            builtin print -n '\r\e[K' >/dev/tty
            builtin eval "$first" </dev/tty >/dev/tty 2>&1
        else
            builtin eval "$first"
        fi
    fi
    _oyez_precmd
    return ret
}

builtin typeset -ga precmd_functions preexec_functions
precmd_functions+=(_oyez_first_prompt)
