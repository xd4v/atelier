# oyez shell integration for zsh. ZDOTDIR points here for this one file: it puts your ZDOTDIR
# back, reads your own .zshenv, and zsh then reads your .zprofile, .zshrc and .zlogin as always.
# Nothing of yours is edited. Turn it off with OYEZ_SHELL_INTEGRATION=0.

builtin typeset -g _oyez_dir=${ZDOTDIR:h}
if [[ -n ${OYEZ_ZSH_ZDOTDIR+set} ]]; then
    builtin export ZDOTDIR=$OYEZ_ZSH_ZDOTDIR
    builtin unset OYEZ_ZSH_ZDOTDIR
else
    builtin unset ZDOTDIR
fi

{
    if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
        builtin source -- ${ZDOTDIR-$HOME}/.zshenv
    fi
} always {
    if [[ -o interactive && ${OYEZ_SHELL_INTEGRATION-1} != 0 && -r $_oyez_dir/oyez.zsh ]]; then
        builtin source -- $_oyez_dir/oyez.zsh
    fi
    builtin unset _oyez_dir
}
