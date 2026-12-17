# kurrilo's shell integration for zsh (WSL): OSC 133 marks around each prompt and command, and
# the folder (OSC 7). Add to ~/.zshrc:  . "/path/to/kurrilo.zsh"
# The pane's secret, out of the environment first, so nothing started from here inherits it.
if [[ -n ${KURRILO_PANE_SECRET-} ]]; then
    typeset -g __kurrilo_s=$KURRILO_PANE_SECRET
    typeset +x __kurrilo_s
    unset KURRILO_PANE_SECRET
fi
[[ -o interactive && -z $__kurrilo ]] || return 0
__kurrilo=1
__kurrilo_url() {
    emulate -L zsh
    setopt extendedglob nomultibyte
    local LC_ALL=C
    local s=${1[1,1000]}
    print -rn -- ${s//(#b)([^A-Za-z0-9.\/~_-])/%${(l:2::0:)$(( [##16] #match ))}}
}
# A line the history keeps out (histignorespace) goes without its text; proves 133;C atomically in local WSL panes.
__kurrilo_preexec() {
    setopt localoptions noxtrace
    local u='' p=''
    if [[ -o histignorespace && $1 == ' '* ]]; then
        u=''
    else
        u=$(__kurrilo_url "$1")
        if [[ -n $u ]] && (( $#u <= 2000 )); then u=";cmdline_url=$u"; else u=''; fi
    fi
    [[ -z ${__kurrilo_s-} ]] || p=$'\e]6973;'"${__kurrilo_s}"$';C\a'
    print -rn -- "${p}"$'\e]133;C'"${u}"$'\a'
}
# First, so it sees how the command ended, which it hands on to the rest.
__kurrilo_precmd() {
    local s=$?
    # A trace (xtrace) would print the secret.
    setopt localoptions noxtrace
    local u=file://$HOST$(__kurrilo_url "$PWD")
    print -rn -- $'\e]133;D;'"$s"$'\a\e]7;'"$u"$'\a'
    # The folder again with the secret, which proves kurrilo's own integration sent it.
    [[ -z ${__kurrilo_s-} ]] || print -rn -- $'\e]6973;'"$__kurrilo_s;$u"$'\a'
    return s
}
# Last, moved back to the end each time, so a theme that rewrites the prompt keeps the marks.
__kurrilo_ps1() {
    local s=$?
    [[ $PS1 == *133\;A* ]] || PS1=$'%{\e]133;A\a%}'"$PS1"$'%{\e]133;B\a%}'
    precmd_functions=(${precmd_functions:#__kurrilo_ps1} __kurrilo_ps1)
    return s
}
autoload -Uz add-zsh-hook
add-zsh-hook preexec __kurrilo_preexec
precmd_functions=(__kurrilo_precmd ${precmd_functions:#__kurrilo_precmd} __kurrilo_ps1)
preexec_functions=(__kurrilo_preexec ${preexec_functions:#__kurrilo_preexec})
