#!/usr/bin/env bash
# shellcheck disable=SC2016  # jq 식 안의 $keep은 셸이 아니라 jq 변수다
# 초기화 뒤 fullops 하나를 설치해 모든 계정을 같은 플러그인 환경으로 맞춘다. macOS·Linux의 bash(3.2 이상)와 jq.
# reset-plugins.sh 다음에, 모든 Claude 세션을 닫은 채 실행한다. install-plugins.ps1과 같은 동작이다.
#   bash install-plugins.sh --dry-run
#   bash install-plugins.sh [--config-dir <폴더>[,<폴더>]] [--orca-dir <폴더>]
# 마지막에 계정마다 claude plugin list를 기대값과 비교해 표로 낸다(--dry-run에서도 지금 상태로 낸다).

. "$(dirname "$0")/plugin-align-common.sh"
parse_args "config-dir orca-dir" "$@"

# fullops 종속성. plugin/deps.toml이 바뀌면 함께 고친다
EXPECTED='["fullops@fullops", "ponytail@ponytail", "eli5@claude-community", "skill-creator@anthropic-plugin-directory"]'
FIXED_BIN="$HOME/.fullops/bin/fullops"

stop_if_claude_running "$DRY_RUN"
get_accounts
print_accounts

# 1. 기본 계정: fullops 마켓 추가, 최신 실행본으로 설치(실행본·플러그인·의존 플러그인·스킬)
echo '== 1. 기본 계정: 마켓 추가와 fullops 설치'
claude_call 0 "$HOME" 0 plugin marketplace add tourbut/fullops
if would '[default] npx --yes github:tourbut/fullops install --hosts claude' run; then
    (unset CLAUDE_CONFIG_DIR; npx --yes github:tourbut/fullops install --hosts claude) ||
        die "기본 계정 설치 실패(종료 코드 $?). 출력을 보고 다시 실행한다."
fi

# 2. 계정마다 fullops install(계정마다 마켓 등록과 켜짐 기록이 따로다)
echo '== 2. 계정마다 fullops install --hosts claude'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    shown="[${ACC_NAMES[$i]}] CLAUDE_CONFIG_DIR=${ACC_DIRS[$i]} $FIXED_BIN install --hosts claude"
    would "$shown" run || continue
    (acc_env "$i"; "$FIXED_BIN" install --hosts claude) || warn "$shown 실패(종료 코드 $?). 계속한다."
done

# 3. 확인: 계정마다 켜진 플러그인을 기대값과 비교한다(@synced·@builtin은 claude.ai·내장이라 뺀다). 읽기만 한다
echo '== 3. claude plugin list 비교'
echo '계정 | 결과 | 빠짐 | 더있음'
for ((i = 0; i < ${#ACC_NAMES[@]}; i++)); do
    on=$(claude_json "$i" "$HOME" 'select(.enabled and (.id | test($keep) | not)) | .id' plugin list --json | jq -R . | jq -sc 'unique')
    [ -n "$on" ] || on='[]'
    jq -nr --arg n "${ACC_NAMES[$i]}" --argjson on "$on" --argjson exp "$EXPECTED" \
        '($exp - $on) as $m | ($on - $exp) as $x | "\($n) | \(if ($m + $x | length) == 0 then "OK" else "다름" end) | \($m | join(", ")) | \($x | join(", "))"' | tr -d '\r'
done
if [ "$DRY_RUN" = 1 ]; then echo '(--dry-run: 위 표는 설치 전 지금 상태다)'; fi
