# kurrilo's shell integration for bash (WSL, or a host you ssh to): OSC 133 marks around each
# prompt and command, the folder (OSC 7), and the ssh keys loaded, for kurrilo's line. Nothing
# visible is added to the prompt. Add to ~/.bashrc, after any prompt theme:  . "/path/to/kurrilo.bash"
# The pane's secret, out of the environment first, so nothing started from here inherits it.
if [[ -n ${KURRILO_PANE_SECRET-} ]]; then
    __kurrilo_s=$KURRILO_PANE_SECRET
    declare +x __kurrilo_s
    unset KURRILO_PANE_SECRET
fi
[[ $- == *i* && -z ${__kurrilo-} ]] || return 0
__kurrilo=1
__kurrilo_url() {
    local LC_ALL=C
    local s=${1:0:1000} i c out=
    for ((i = 0; i < ${#s}; i++)); do
        c=${s:i:1}
        case $c in
            [a-zA-Z0-9./~_-]) out+=$c ;;
            *) printf -v c '%%%02X' "'$c"; out+=$c ;;
        esac
    done
    printf %s "$out"
}
# Emits OSC 6973;secret;C (in local WSL panes only) and OSC 133;C atomically in one printf, capped at 2,000 encoded bytes.
__kurrilo_cmd() {
    local -
    set +x
    local LC_ALL=C u='' p=''
    if [[ -n ${1-} ]]; then
        u=$(__kurrilo_url "$1")
        if [[ -n $u ]] && (( ${#u} <= 2000 )); then u=";cmdline_url=$u"; else u=''; fi
    fi
    [[ -z ${__kurrilo_s-} ]] || p=$'\e]6973;'"$__kurrilo_s"$';C\a'
    printf '%s\e]133;C%s\a' "$p" "$u"
}
# The command's line, from the history; one the history kept out (a leading space, HISTIGNORE) goes without it.
# Repeated commands under HISTCONTROL=ignoredups/ignoreboth keep the same history number, so when no user DEBUG trap is
# set, __kurrilo_dbg checks BASH_COMMAND against that last history line before falling back to bare 133;C.
__kurrilo_x=()
__kurrilo_p=
__kurrilo_n=
__kurrilo_c=
__kurrilo_t=
__kurrilo_ran() {
    local -
    set +x
    local n='' c=''
    IFS=$' \t\n' read -r n c <<<"$(HISTTIMEFORMAT='' builtin history 1)" || true
    if [[ $n == "$__kurrilo_n" && $c == "$__kurrilo_c" ]]; then
        [[ -n ${__kurrilo_t-} ]] || __kurrilo_cmd ""
    else
        __kurrilo_cmd "$c"
    fi
}
__kurrilo_dbg() {
    local u=$1
    if [[ -n ${__kurrilo_p-} && $BASH_SUBSHELL -eq 0 ]]; then
        __kurrilo_p=
        local -
        set +x
        local n='' c=''
        IFS=$' \t\n' read -r n c <<<"$(HISTTIMEFORMAT='' builtin history 1)" || true
        if [[ $n == "$__kurrilo_n" && $c == "$__kurrilo_c" ]]; then
            if [[ -n ${__kurrilo_c-} && $BASH_COMMAND == "$__kurrilo_c" ]]; then
                __kurrilo_cmd "$__kurrilo_c"
            else
                __kurrilo_cmd ""
            fi
        fi
    fi
    : "$u"
}
# First, so it sees how the command ended, which it hands on to the rest.
__kurrilo_precmd() {
    local s=$? u
    # A trace (set -x) would print the secret.
    local -
    set +x
    __kurrilo_p=
    IFS=$' \t\n' read -r __kurrilo_n __kurrilo_c <<<"$(HISTTIMEFORMAT='' builtin history 1)" || true
    u=file://$HOSTNAME$(__kurrilo_url "$PWD")
    printf '\e]133;D;%s\a\e]7;%s\a' "$s" "$u"
    # The folder again with the secret, which proves kurrilo's own integration sent it.
    [[ -z ${__kurrilo_s-} ]] || printf '\e]6973;%s;%s\a' "$__kurrilo_s" "$u"
    __kurrilo_keys
    return "$s"
}
# The keys in this shell's ssh agent, for kurrilo's line: `OSC 6974 ; count ; names`, at most 8 names, each cut to 64
# bytes and %-encoded. Nothing with no agent, or one that fails or doesn't answer in a second (a stuck forwarded agent
# would hold every prompt). ssh-add -l only lists them. Only lines shaped as its own count, as a forwarded agent's comments come from elsewhere.
__kurrilo_keys() {
    local LC_ALL=C l s n=0 names=
    # Under the user's set -e, a failing assignment would end the shell.
    l=$(timeout 1 ssh-add -l 2>&1) && s=0 || s=$?
    case $s in
        0)
            while IFS= read -r l; do
                [[ $l =~ ^[0-9]+\ [^\ ]+:[^\ ]+\ (.*)\ \([A-Z0-9-]+\)$ ]] || continue
                # A key loaded from a file without a comment is named by its path.
                l=${BASH_REMATCH[1]}
                [[ $l != [/~]* ]] || l=${l##*/}
                ((n++ >= 8)) || names+=${names:+,}$(__kurrilo_url "${l:0:64}")
            done <<<"$l"
            ((n == 0)) || __kurrilo_report "$n;$names" ;;
        # Exit 1 is also an agent that failed: only its own answer means none.
        1)
            [[ $l == *'has no identities'* ]] || return 0
            __kurrilo_report '0;' ;;
    esac
}
# herdr and tmux pass no OSC on by default; in herdr panes the report also goes to this user's herdr clients, and in
# tmux panes it uses DCS passthrough (honoured when `allow-passthrough on` is set, ignored otherwise).
__kurrilo_report() {
    local p a t
    printf '\e]6974;%s\a' "$1"
    [[ -z ${TMUX-} ]] || printf '\ePtmux;\e\e]6974;%s\a\e\134' "$1"
    [[ -n ${HERDR_ENV-} ]] || return 0
    for p in $(pgrep -u "$UID" -x herdr 2>/dev/null); do
        mapfile -d '' a <"/proc/$p/cmdline" 2>/dev/null || continue
        [[ ${a[1]-} != server ]] || continue
        t=$(readlink "/proc/$p/fd/0") || continue
        [[ $t == /dev/pts/* ]] && printf '\e]6974;%s\a' "$1" 2>/dev/null >"$t"
    done
    return 0
}
# Last, so a theme that rewrites the prompt each time keeps the marks.
__kurrilo_ps1() {
    local s=$?
    [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
    return "$s"
}
# Installed once at top level via PROMPT_COMMAND so an existing user DEBUG trap (hidden inside sourced files) stays intact.
# shellcheck disable=SC2016 # expanded at prompt time, not here
__kurrilo_d='if [[ -z ${__kurrilo_ti-} ]]; then __kurrilo_ti=1; if [[ -z $(trap -p DEBUG) ]]; then __kurrilo_t=1; trap '\''__kurrilo_dbg "$_"'\'' DEBUG; fi; fi'
# bash 5.1 on may hold the commands in an array.
if ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 501)); then
    PROMPT_COMMAND=(__kurrilo_precmd "${PROMPT_COMMAND[@]}" __kurrilo_ps1 "$__kurrilo_d")
else
    # shellcheck disable=SC2178 # a string before 5.1
    PROMPT_COMMAND=$'__kurrilo_precmd\n'"${PROMPT_COMMAND-}"$'\n__kurrilo_ps1\n'"$__kurrilo_d"
fi
# shellcheck disable=SC2016 # expanded by bash at each command, not here
PS0='${__kurrilo_x[__kurrilo_p=1]-}$(__kurrilo_ran)'"${PS0-}"
