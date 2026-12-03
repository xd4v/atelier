# Atelier shell integration for zsh. ZDOTDIR points here for this one file: it puts your ZDOTDIR
# back, reads your own .zshenv, and zsh then reads your .zprofile, .zshrc and .zlogin as always.
# Nothing of yours is edited. Turn it off with ATELIER_SHELL_INTEGRATION=0.

builtin typeset -g _atelier_dir=${ZDOTDIR:h}
if [[ -n ${ATELIER_ZSH_ZDOTDIR+set} ]]; then
    builtin export ZDOTDIR=$ATELIER_ZSH_ZDOTDIR
    builtin unset ATELIER_ZSH_ZDOTDIR
else
    builtin unset ZDOTDIR
fi

{
    if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
        builtin source -- ${ZDOTDIR-$HOME}/.zshenv
    fi
} always {
    if [[ -o interactive && ${ATELIER_SHELL_INTEGRATION-1} != 0 && -r $_atelier_dir/atelier.zsh ]]; then
        builtin source -- $_atelier_dir/atelier.zsh
    fi
    builtin unset _atelier_dir
}
