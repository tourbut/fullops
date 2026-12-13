# reset/install/restore-plugins.sh가 함께 쓰는 값과 함수. 직접 실행하지 않는다(source).
# macOS 기본 bash 3.2와 Linux bash에서 돈다(연관 배열·mapfile 같은 bash 4 문법을 쓰지 않는다). 외부 도구는 jq와 POSIX 기본 도구만 쓴다.
# plugin-align-common.ps1과 같은 동작이다. 한쪽을 고치면 다른 쪽도 고친다.
# shellcheck shell=bash disable=SC2034

DRY_RUN=0
CONFIG_DIR=
ORCA_DIR=
PROJECT_DIRS=()
BACKUP_ROOT=
BACKUP_DIR=
KEEP_RE='@(synced|builtin)$'  # claude.ai 동기화·내장 플러그인은 조직 설정 몫이라 건드리지 않는다

warn() { echo "경고: $*" >&2; }
die() { echo "오류: $*" >&2; exit 1; }
usage() { awk '/^# shellcheck/ { next } NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; }
in_list() { local x=$1 e; shift; for e in "$@"; do [ "$e" = "$x" ] && return 0; done; return 1; }

# Git Bash에서는 manifest.json의 경로를 ps1과 같은 C:/… 꼴로 적고 읽는다. macOS·Linux는 그대로다.
if command -v cygpath >/dev/null 2>&1; then
    native() { cygpath -m "$1"; }
    posix() { cygpath -u "$1"; }
else
    native() { printf '%s\n' "$1"; }
    posix() { printf '%s\n' "$1"; }
fi

# parse_args "<이 스크립트가 받는 옵션 이름들>" "$@"
parse_args() {
    local allowed=" $1 " opt
    shift
    while [ $# -gt 0 ]; do
        opt=$1
        case $opt in
            -n | --dry-run) DRY_RUN=1; shift; continue ;;
            -h | --help) usage; exit 0 ;;
        esac
        case $allowed in *" ${opt#--} "*) ;; *) usage >&2; die "모르는 옵션: $opt" ;; esac
        [ $# -ge 2 ] || die "$opt에 값이 없다"
        case $opt in
            --config-dir) CONFIG_DIR="${CONFIG_DIR:+$CONFIG_DIR,}$2" ;;
            --orca-dir) ORCA_DIR=$2 ;;
            --project-dir) IFS=, read -r -a SPLIT <<< "$2"; PROJECT_DIRS+=("${SPLIT[@]}") ;;
            --backup-root) BACKUP_ROOT=$2 ;;
            --backup-dir) BACKUP_DIR=$2 ;;
        esac
        shift 2
    done
    [ -n "$BACKUP_ROOT" ] || BACKUP_ROOT="$HOME/fullops-plugin-align"
    [ ${#PROJECT_DIRS[@]} -gt 0 ] || PROJECT_DIRS=("$HOME")
    command -v jq >/dev/null 2>&1 || die "jq가 필요하다. macOS: brew install jq / Linux: sudo apt install jq (또는 배포판의 패키지 관리자)"
    ERRF=$(mktemp "${TMPDIR:-/tmp}/plugin-align.XXXXXX") || die "임시 파일을 만들지 못했다"
    trap 'rm -f "$ERRF" "$ERRF.json"' EXIT
}

# 미리 보기면 할 일만 보여 주고 1을 돌려준다: if would <대상> <동작>; then 바꾼다; fi
would() {
    [ "$DRY_RUN" = 1 ] || return 0
    echo "미리 보기: $2 :: $1"
    return 1
}

# Orca의 Electron userData: macOS ~/Library/Application Support/orca, Linux ${XDG_CONFIG_HOME:-~/.config}/orca, Windows %APPDATA%\orca
orca_dir() {
    case $(uname -s) in
        Darwin) echo "$HOME/Library/Application Support/orca" ;;
        MINGW* | MSYS* | CYGWIN*) echo "$(posix "${APPDATA:-$HOME/AppData/Roaming}")/orca" ;;
        *) echo "${XDG_CONFIG_HOME:-$HOME/.config}/orca" ;;
    esac
}

# 계정 목록을 ACC_NAMES·ACC_DIRS(같은 번호끼리 짝)에 채운다. 0번 'default'는 CLAUDE_CONFIG_DIR 없이 부르는 ~/.claude다.
# --config-dir를 주면 그 폴더들만 쓰고, 안 주면 ~/.claude, 지금의 CLAUDE_CONFIG_DIR, Orca 프로필(claude-profiles/*/home)을 찾는다.
get_accounts() {
    local dirs d h full leaf name
    ACC_NAMES=(default)
    ACC_DIRS=("$HOME/.claude")
    dirs=()
    if [ -n "$CONFIG_DIR" ]; then
        IFS=, read -r -a dirs <<< "$CONFIG_DIR"
    else
        [ -n "$CLAUDE_CONFIG_DIR" ] && dirs+=("$CLAUDE_CONFIG_DIR")
        for h in "${ORCA_DIR:-$(orca_dir)}"/claude-profiles/*/home; do
            [ -d "$h" ] && dirs+=("$h")
        done
    fi
    for d in "${dirs[@]}"; do
        if [ ! -d "$d" ]; then warn "없는 설정 폴더라 뺀다: $d"; continue; fi
        full=$(CDPATH='' cd -- "$d" && pwd)
        in_list "$full" "${ACC_DIRS[@]}" && continue
        # 이름: Orca 프로필은 프로필 폴더 이름, 그 밖은 폴더 이름
        leaf=${full##*/}
        if [ "$leaf" = home ]; then name=${full%/*}; name=${name##*/}; else name=$leaf; fi
        in_list "$name" "${ACC_NAMES[@]}" && name="$name-${#ACC_NAMES[@]}"
        ACC_NAMES+=("$name")
        ACC_DIRS+=("$full")
    done
}

print_accounts() {
    local i s=
    for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do s="$s${s:+; }${ACC_NAMES[$i]}=${ACC_DIRS[$i]}"; done
    echo "계정: $s"
}

# 이 셸에 계정 번호 $1의 CLAUDE_CONFIG_DIR를 건다. 서브셸 안에서만 부른다.
acc_env() {
    if [ "$1" = 0 ]; then unset CLAUDE_CONFIG_DIR; else export CLAUDE_CONFIG_DIR="${ACC_DIRS[$1]}"; fi
}

# $1=1이면 경고만 하고 계속한다(미리 보기). npm 설치본은 node 프로세스라 명령줄로도 찾는다.
stop_if_claude_running() {
    local procs msg
    # shortcut: Git Bash의 ps는 Windows 프로세스를 보지 못해 이 검사가 비게 된다. Windows는 ps1을 쓴다.
    procs=$({
        ps -A -o pid= -o comm= 2>/dev/null | awk '{ p = $1; sub(/^ *[0-9]+ +/, ""); n = $0; sub(/.*\//, "", n); if (tolower(n) ~ /^claude/) print n "(" p ")" }'
        ps -A -o pid= -o args= 2>/dev/null | awk '/@anthropic-ai[\/\\]claude-code/ { print "node(" $1 ")" }'
    } | sort -u | awk '{ printf "%s%s", (NR > 1 ? ", " : ""), $0 }')
    [ -n "$procs" ] || return 0
    msg="Claude 프로세스가 떠 있다: $procs. 모든 Claude 세션·Orca 터미널·Claude 앱을 닫고 다시 실행한다."
    if [ "$1" = 1 ]; then warn "$msg (미리 보기라 계속 보여 준다)"; return 0; fi
    die "$msg"
}

# claude_call <계정 번호> <cwd> <read 0|1> <claude 인자...>
# 계정 하나로 claude CLI를 부른다. 미리 보기면 명령만 보여 준다. 실패해도 멈추지 않고 경고한다.
# read=1은 읽기만 하는 호출이라 미리 보기에서도 실행하고 stdout을 낸다.
claude_call() {
    local i=$1 cwd=$2 rd=$3 shown out rc
    shift 3
    shown="[${ACC_NAMES[$i]}] (cwd $cwd) claude $*"
    if [ "$rd" = 0 ] && ! would "$shown" run; then return 0; fi
    : > "$ERRF"
    out=$(acc_env "$i"; cd "$cwd" && claude "$@" 2>"$ERRF")
    rc=$?
    if [ $rc -ne 0 ]; then
        warn "$shown 실패(무시하고 계속): $({ cat "$ERRF"; printf '%s\n' "$out"; } | tail -n 2 | tr '\n' ' ')"
    elif [ "$rd" = 0 ]; then
        echo "  ok: $shown"
    fi
    if [ "$rd" = 1 ]; then printf '%s\n' "$out"; fi
    return 0
}

# claude_json <계정 번호> <cwd> <jq 식> <claude 인자...>: claude ... --json의 항목마다 jq 식을 적용한 줄을 낸다. 실패하면 아무것도 내지 않는다.
# jq 식에서 $keep(KEEP_RE)을 쓸 수 있다.
claude_json() {
    local i=$1 cwd=$2 filter=$3
    shift 3
    claude_call "$i" "$cwd" 1 "$@" | jq -r --arg keep "$KEEP_RE" "(if type == \"array\" then .[] else . end) | $filter" 2>/dev/null | tr -d '\r'
}

# 바꿀 settings 파일 목록을 T_KEYS(백업 파일 이름)·T_PATHS에 채운다: 계정마다 settings.json, --project-dir마다 .claude/settings.json·settings.local.json
get_settings_targets() {
    local i p f path n=0
    T_KEYS=()
    T_PATHS=()
    for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
        T_KEYS+=("${ACC_NAMES[$i]}.settings.json")
        T_PATHS+=("${ACC_DIRS[$i]}/settings.json")
    done
    for p in "${PROJECT_DIRS[@]}"; do
        n=$((n + 1))
        for f in settings.json settings.local.json; do
            path="$p/.claude/$f"
            if [ -f "$path" ] && ! in_list "$path" "${T_PATHS[@]}"; then
                T_KEYS+=("project$n.$f")
                T_PATHS+=("$path")
            fi
        done
    done
}

# set_plugin_keys <settings 파일> [백업 파일]: 두 플러그인 키만 바꾼다. 다른 키는 그대로 둔다.
# 백업 파일이 없으면 {}로 비우고, 있으면 백업 값으로 되돌린다(백업에 없거나 null인 키는 지운다).
set_plugin_keys() {
    local path=$1 src=$2 what k
    if [ ! -f "$path" ]; then warn "없음: $path"; return 0; fi
    if [ -z "$src" ]; then what='{}로 비움'; else what='백업 값으로 되돌림'; fi
    if [ "$DRY_RUN" = 1 ]; then
        for k in enabledPlugins extraKnownMarketplaces; do would "$path :: $k" "$what"; done
        return 0
    fi
    if [ -z "$src" ]; then
        jq '.enabledPlugins = {} | .extraKnownMarketplaces = {}' "$path" > "$ERRF.json"
    else
        jq --slurpfile b "$src" 'reduce ("enabledPlugins", "extraKnownMarketplaces") as $k (.; $b[0][$k] as $v | if $v == null then del(.[$k]) else .[$k] = $v end)' "$path" > "$ERRF.json"
    fi || die "JSON을 읽지 못했다: $path ${src:+(백업 $src)}"
    # mv가 아니라 cat으로 덮어 링크·권한을 그대로 둔다
    cat "$ERRF.json" > "$path" || die "쓰지 못했다: $path"
    echo "  ok: $path"
}
