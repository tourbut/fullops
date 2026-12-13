#!/usr/bin/env bash
# reset-plugins.sh(또는 reset-plugins.ps1) 이전으로 되돌린다. 모든 Claude 세션을 닫고 실행한다. macOS·Linux의 bash(3.2 이상)와 jq.
#   bash restore-plugins.sh --dry-run
#   bash restore-plugins.sh [--backup-dir <backup-reset-… 폴더>] [--config-dir <폴더>[,<폴더>]] [--orca-dir <폴더>]
# --backup-dir를 주지 않으면 --backup-root(기본 ~/fullops-plugin-align)의 가장 최근 backup-reset-*을 쓴다.

. "$(dirname "$0")/plugin-align-common.sh"
parse_args "backup-dir config-dir orca-dir backup-root" "$@"

stop_if_claude_running "$DRY_RUN"
if [ -z "$BACKUP_DIR" ]; then
    for d in "$BACKUP_ROOT"/backup-reset-*; do [ -d "$d" ] && BACKUP_DIR=$d; done
fi
manifest_path="$BACKUP_DIR/manifest.json"
if [ -z "$BACKUP_DIR" ] || [ ! -f "$manifest_path" ]; then die "manifest.json이 있는 백업 폴더가 없다: '$BACKUP_DIR'. --backup-dir로 준다."; fi
echo "백업: $BACKUP_DIR"
get_accounts
stamp=$(date +%Y%m%d-%H%M%S)

# 1. 계정마다 plugins 폴더: 지금 것을 plugins.new-<시각>으로 비키고, 가장 최근 plugins.bak-*을 되돌린다
echo '== 1. plugins 폴더 되돌리기'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    acc=${ACC_DIRS[$i]}
    dir="$acc/plugins"
    # reset은 실제 폴더만 이름을 바꾸므로 링크인 plugins.bak-*은 되돌리지 않는다
    bak_dir=
    for d in "$acc"/plugins.bak-*; do
        if [ -d "$d" ] && [ ! -L "$d" ]; then bak_dir=$d; fi
    done
    [ -n "$bak_dir" ] || continue
    if [ -e "$dir" ] || [ -L "$dir" ]; then
        if would "$dir" "이름을 plugins.new-${stamp}로 바꿈"; then mv "$dir" "$acc/plugins.new-$stamp" || die "이름을 바꾸지 못했다: $dir"; fi
    fi
    if would "$bak_dir" '이름을 plugins로 바꿈'; then
        mv "$bak_dir" "$dir" || die "이름을 바꾸지 못했다: $bak_dir"
        echo "  ok: $bak_dir -> plugins"
    fi
done

# 2. 백업한 settings 파일마다 두 키만 백업 값으로 되돌린다(다른 키는 지금 값을 둔다)
echo '== 2. settings의 enabledPlugins·extraKnownMarketplaces 되돌리기'
while IFS= read -r key <&3 && IFS= read -r path <&3; do
    src="$BACKUP_DIR/$key"
    if [ ! -f "$src" ]; then warn "백업에 없음: $src"; continue; fi
    set_plugin_keys "$(posix "$path")" "$src"
done 3< <(jq -r 'to_entries[] | .key, .value' "$manifest_path" | tr -d '\r')

echo '끝. 새 세션에서 claude plugin list로 백업의 plugin-list.<계정>.json과 같은지 본다.'
