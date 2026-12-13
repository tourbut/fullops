#!/usr/bin/env bash
# shellcheck disable=SC2016  # jq 식 안의 $keep은 셸이 아니라 jq 변수다
# Claude 계정(설정 폴더)마다 마켓 플러그인·마켓플레이스를 초기화한다. macOS·Linux의 bash(3.2 이상)와 jq.
# reset-plugins.ps1과 같은 동작이고 백업 형식도 같다. 모든 Claude 세션·Orca 터미널·Claude 앱을 닫고 실행한다.
#   bash reset-plugins.sh --dry-run                  바꾸지 않고 할 일만 보여 준다(-n)
#   bash reset-plugins.sh                            실행
#   --config-dir <폴더>[,<폴더>]   계정 설정 폴더를 직접 준다(기본: ~/.claude, CLAUDE_CONFIG_DIR, Orca 프로필 자동 탐색)
#   --orca-dir <폴더>              Orca 데이터 폴더(기본: macOS ~/Library/Application Support/orca, Linux ~/.config/orca)
#   --project-dir <폴더>[,<폴더>]  project·local 범위 플러그인을 지울 레포(기본: 홈)
#   --backup-root <폴더>           백업을 둘 곳(기본: ~/fullops-plugin-align)
# 되돌리기: restore-plugins.sh

. "$(dirname "$0")/plugin-align-common.sh"
parse_args "config-dir orca-dir project-dir backup-root" "$@"

stop_if_claude_running "$DRY_RUN"
get_accounts
get_settings_targets
print_accounts
stamp=$(date +%Y%m%d-%H%M%S)

# 0. 지금 상태를 백업한다(되돌리기의 정본). manifest.json이 백업 파일 -> 원래 경로를 적는다
bak="$BACKUP_ROOT/backup-reset-$stamp"
echo "== 0. 백업 -> $bak"
if would "$bak" "settings 파일 ${#T_KEYS[@]}개, 계정마다 plugin list 복사"; then
    mkdir -p "$bak" || die "백업 폴더를 만들지 못했다: $bak"
    manifest='{}'
    for ((t = 0; t < ${#T_KEYS[@]}; t++)); do
        [ -f "${T_PATHS[$t]}" ] || continue
        cp "${T_PATHS[$t]}" "$bak/${T_KEYS[$t]}" || die "백업하지 못했다: ${T_PATHS[$t]}"
        manifest=$(printf '%s' "$manifest" | jq --arg k "${T_KEYS[$t]}" --arg v "$(native "${T_PATHS[$t]}")" '. + {($k): $v}')
    done
    printf '%s\n' "$manifest" > "$bak/manifest.json" || die "manifest.json을 쓰지 못했다"
    for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
        claude_call "$i" "$HOME" 1 plugin list --json > "$bak/plugin-list.${ACC_NAMES[$i]}.json"
    done
fi

# 1. project·local 범위
echo '== 1. project·local 범위 uninstall'
for p in "${PROJECT_DIRS[@]}"; do
    for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
        while IFS=$'\t' read -r id scope <&3; do
            claude_call "$i" "$p" 0 plugin uninstall "$id" --scope "$scope" -y
        done 3< <(claude_json "$i" "$p" 'select((.scope == "project" or .scope == "local") and (.id | test($keep) | not)) | [.id, .scope] | @tsv' plugin list --json)
    done
done

# 2. user 범위(설치본을 링크로 함께 쓰는 계정은 첫 계정에서 지워지고 나머지는 경고만 낸다)
echo '== 2. user 범위 uninstall'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    while IFS= read -r id <&3; do
        claude_call "$i" "$HOME" 0 plugin uninstall "$id" --scope user -y
    done 3< <(claude_json "$i" "$HOME" 'select(.scope == "user" and (.id | test($keep) | not)) | .id' plugin list --json)
done

# 3. 마켓플레이스(내장 anthropic-plugin-directory는 남긴다. 로컬 마켓 폴더는 지우지 않는다)
echo '== 3. marketplace remove'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    while IFS= read -r m <&3; do
        claude_call "$i" "$HOME" 0 plugin marketplace remove "$m"
    done 3< <(claude_json "$i" "$HOME" 'select(.name != "anthropic-plugin-directory") | .name' plugin marketplace list --json)
done

# 4. settings 파일의 두 키를 비운다
echo '== 4. settings의 enabledPlugins·extraKnownMarketplaces 비우기'
for ((t = 0; t < ${#T_KEYS[@]}; t++)); do set_plugin_keys "${T_PATHS[$t]}"; done

# 5. 계정의 실제 plugins 폴더 이름만 바꾼다(링크는 대상 경로를 가리키므로 그대로 둔다)
echo '== 5. plugins 폴더 이름 바꾸기'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    dir="${ACC_DIRS[$i]}/plugins"
    if [ -L "$dir" ]; then echo "  건너뜀(링크): $dir"; continue; fi
    [ -e "$dir" ] || continue
    if would "$dir" "이름을 plugins.bak-${stamp}로 바꿈"; then
        mv "$dir" "${ACC_DIRS[$i]}/plugins.bak-$stamp" || die "이름을 바꾸지 못했다: $dir"
        echo "  ok: $dir -> plugins.bak-$stamp"
    fi
done

echo "끝. 다음: install-plugins.sh. 되돌리기: restore-plugins.sh --backup-dir \"$bak\""
