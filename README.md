# Fullops

Orca 안에서 개발이 사람 없이 이어지게 하는 하네스의 **Rust 재구축판**입니다.

이 저장소는 Python 플러그인 [tourbut/Fullops-Squad-plugin](https://github.com/tourbut/Fullops-Squad-plugin)(현재 v1.24.0)을 다시 구현합니다. 이전 저장소 [tourbut/FullOps-Squad](https://github.com/tourbut/FullOps-Squad)나 기존 Python 플러그인과는 다른 레포입니다. 원격 작업 효율은 [orca-helm](https://github.com/tourbut/orca-helm)과의 결합 효과이지, Fullops 자체의 목적은 아닙니다.

## 재구축 방식

기존 Python 코드를 줄 단위로 옮기지 않습니다. 제품의 컨셉과 현재 버전(v1.24.0)의 기능을 기준으로 설계를 먼저 정하고, 그 설계대로 Rust로 다시 만듭니다. 설계는 [docs/design.md](docs/design.md)가 정본입니다.

- 완전히 Rust 기반입니다. hook과 CLI는 실행 중에 Python·Node에 기대지 않습니다. 다시 만드는 이유는 성능입니다(hook은 도구 호출마다 실행됩니다).
- 합격 기준은 결과 비교입니다. 다 만든 Rust 플러그인을 기존 플러그인과 같은 상황에 놓고, 같은 목적을 이루는지(또는 더 잘 이루는지)와 속도를 비교합니다. 출력 글자나 상태 파일 바이트가 같은지는 기준이 아닙니다.
- Python판과 상태 파일을 번갈아 쓰지 않습니다. Rust판은 자기 형식을 씁니다.
- 처음 컨셉에서 나중에 바뀐 것은 바뀐 뒤가 기준입니다(예: Jev의 모델 선택은 1.10.0에서 없앴습니다).
- 구현은 빠르게 하고 검증은 통합 시험에서 합니다. 단위 시험은 최소로 둡니다.

실사용 레포는 합격 기준을 통과한 뒤에만 전환하며, 전환은 사람 승인을 받습니다. 옮기는 순서는 [docs/migrate-from-python.md](docs/migrate-from-python.md)에 있습니다.

## 기존 Python판의 실제 구조 (v1.24.0)

원본은 `plugins/fullops-squad/`입니다. 배포본은 `scripts/build.py`가 `dist/native/fullops-squad`와 `dist/directory/fullops-squad`로 만듭니다. 마켓플레이스 등록 경로는 `./dist/native/fullops-squad`입니다. coordinator는 모듈이 아니라 역할 이름입니다.

### hook 진입점

`plugins/fullops-squad/hooks/hooks.json`이 호스트 이벤트를 `hook_runtime.py`로 보냅니다. 런타임이 아래 스크립트를 실행합니다.

| 호스트 이벤트 | 호출 | 인자(mode) |
|---|---|---|
| SessionStart (`startup\|clear`) | `caveman_start.py` | (없음) |
| SessionStart | `done_gate.py` | `start` |
| SessionStart (`startup\|clear`) | `flow_gate.py` | `start` |
| UserPromptSubmit | `flow_gate.py` | `prompt` |
| PreToolUse | `flow_gate.py` | `tool` |
| PostToolUse / PostToolUseFailure | `flow_gate.py` | `post` |
| Stop | `done_gate.py` 이어서 `flow_gate.py` | `stop` |
| StopFailure | `flow_gate.py` | `failure` |
| SessionEnd | `issue_mode.py` | `session-end` |

공통 입출력: 표준입력은 hook 이벤트 JSON, 표준출력은 판정 JSON입니다. 계약은 `done_gate.py`의 `run_hook()`이 정리합니다. hook 오류는 작업을 막지 않습니다(fail-open). `.fullops-squad/fullops.json`이 없으면 빈 객체를 돌려줍니다.

`hook_runtime.py`는 네이티브(마켓플레이스)판에서 `~/.fullops-squad/runtime/fullops-squad`에 패키지 스냅샷을 두고 디스패치합니다. 디렉터리판은 `hooks/run.sh`로 플러그인 폴더에서 그대로 실행하며 런타임 복사가 필요 없습니다(`in_place`). Claude Code가 남기는 `.in_use` 표지는 패키지 내용이 아닙니다. Codex 패키지(`hooks/codex.json`)에는 `PostToolUseFailure`와 `StopFailure`를 넣지 않습니다.

### hook이 부르는 게이트·지원 모듈

- `flow_gate.py`: 역할 안내, 도구 차단, worker_done 정산, 백그라운드 대기(`waiting_in_background`), PLANS.md 준비된 대기 행(`board.py:ready`), 사람 턴 기록(`fullops-flow/human-turns.jsonl`), StopFailure escalation
- `done_gate.py`: 세션이 만든 코드 변경에 현재 HEAD의 `lint.py` 통과 기록이 있는지 Stop에서 확인
- `harness_gate.py`: 보고서 분량·미디어 링크·반복 예산 알림
- `integration.py`: 통합 기록, 원격 기본 브랜치 기준 판정, `settle`(병합된 hold 해제)
- 그밖에 hook 경로에서 쓰는 모듈: `policy.py`, `board.py`, `flow_state.py`, `review.py`, `decision.py`, `env_link.py`, `deps.py`, `output_trim.py`, `orca_wait.py`

### 그다음 이식할 스크립트

`work.py`, `review.py`, `jev_route.py`, `jev_packet.py`, `issue_mode.py` 본체, `lint.py`, `setup.py`, `update.py`, `board.py` 현황판, 기타 `plugins/fullops-squad/scripts/`의 나머지 스크립트. 시험은 `tests/`에 스크립트별로 있습니다. 과제 흐름 노드·게이트 표는 `docs/flow-graph.md`와 `tests/flow-graph.py`입니다.

## 구현 순서

[docs/design.md](docs/design.md) 18절의 구현 계획을 따릅니다. 공용 뼈대(타입·인터페이스·저장·시험 도구)를 먼저 깔고, 여덟 묶음(hook, 흐름 명령, lint·문서, 리뷰·통합, 설치·이행·배포·스킬, 비교·성능, Orca 패널, 탐색)을 서로 다른 워크트리에서 동시에 만들었습니다.

### 현재 상태 (2026-12-11)

구현, 통합, 검증과 수정, 1.24.0 대비 비교, 실환경 점검, 전환까지 끝났습니다. 실사용 레포 둘과 이 레포가 이 판으로 돌고 있습니다. 지금 판은 2.9.23입니다.

| 단계 | 상태 |
|---|---|
| 구현·통합·검증과 수정 | 끝났습니다. 고친 방식은 [docs/design-changes.md](docs/design-changes.md) 8절과 [docs/design.md](docs/design.md) 16.1절에 있습니다 |
| 1.24.0 대비 비교 | [docs/design.md](docs/design.md) 12.4절의 합격 점검 다섯이 모두 합격입니다(방법은 [docs/bench.md](docs/bench.md) 2절) |
| 실환경 점검 | 끝났습니다. 실제 Claude Code 세션과 Orca에서 돌렸습니다 |
| 전환 | 끝났습니다. 실사용 레포 둘과 이 레포가 Python 플러그인에서 옮겨 왔습니다 |
| RSI 모드 | 쓰고 있습니다. 아래에 있습니다 |
| 릴리스 | 판을 올린 PR이 병합되면 몇 분 안에 태그와 배포본이 나옵니다. 아래에 있습니다 |
| 성능 측정 | 도구(`cargo xtask bench`)와 참고용 첫 측정만 있습니다([docs/bench.md](docs/bench.md)) |

RSI 모드(`fullops-rsi`)는 lead와 따로 도는 RSI 세션이 개선점을 찾아 과제로 넘기는 자기개선 루프입니다.

- 과제 선택 권한: `[rsi] autonomy = "agent"`면 lead가 RSI 과제를 사용자에게 묻지 않고 등록·배정·버리기를 정합니다. 운영 배포, 외부 공개, 데이터 삭제와 보호 경로·시험 변경의 면제는 여전히 사람이 정합니다.
- 병합·릴리스 자동: 과제가 범위 검사(`fullops rsi check`)를 통과하면 lead가 병합하고 `[rsi] release`에 적은 절차로 패치 판을 냅니다.
- 레벨 1~3(`[rsi] level`, 기본 2): 1은 유지(버그·시험·문서·내부 흐름), 2는 개선(사용자 흐름·UX·성능·작은 기능까지), 3은 성장(디자인 개편·큰 기능을 단계 과제로, 웹 검색 벤치마킹과 출처 기록까지)입니다. 범위 검사, 보호 경로, 사람 승인은 레벨과 무관합니다.

`PLANS.md` 정리: `fullops plan compact [--days N] [--dry-run]`이 끝난 과제 행·오래된 배정 기록·닫힌 후속 요청을 `.fullops/archive/plans/<날짜>.md`로 옮깁니다. 전후로 `plan ready`·`status` 결과가 같을 때만 씁니다. `merge`는 원 과제가 통합된 후속 요청을 닫고, 파일이 400줄을 넘으면 한 줄로 알립니다.

`fullops find`: 지시서에 적힌 경로와 그 시험 짝을 먼저 후보로 내고, 산출물·생성물·흐름 기록을 뺀 나머지를 로컬 순위로 붙입니다. 순위는 그 파일과 함께 바뀌어 온 이력, 지시서의 드문 식별자가 든 파일, 낱말 일치를 섞습니다. 네트워크와 모델을 부르지 않습니다. worker는 코드 위치를 찾을 때 이 명령을 먼저 씁니다.

빠른 릴리스 경로: 판을 올린 PR이 main에 병합되면 ci가 release를 부릅니다. PR에서 같은 트리가 필수 시험(Windows 두 몫과 Linux)을 통과했으면 main에서 다시 시험하지 않고 바로 릴리스해, 병합에서 태그까지 5~6분입니다(전에는 17~28분). Windows 시험은 nextest로 두 러너에 나눠 돕니다. 배포본은 `cargo xtask verify-release v<판>`으로 VERSION과 SHA256SUMS를 확인합니다. 방법은 [docs/build.md](docs/build.md)에 있습니다.

구현 묶음이 설계의 빈 곳을 어떻게 정했는지는 [docs/design-changes.md](docs/design-changes.md) 7절에, 통합과 검증 뒤 수정에서 바뀐 것은 8절에, 남은 확인과 사람이 정해야 하는 것은 [docs/design.md](docs/design.md) 16·17절에 있습니다.

## 유지할 결정 (1.24.0 / HARNESS-AUTONOMY)

- 리뷰는 위험 기반. 테스트·리뷰는 최소·표적. LLM 호출을 늘리지 않음
- 되돌릴 수 있는 디자인·연출·문구·배치 선택과 버그 수정 여부는 자율 판단. 사용자에게 올리지 않음
- 운영 배포, 운영 부하 테스트, 기존 데이터 보충(backfill), 운영 데이터 정리는 항상 사람 승인
- 제품이 정한 사용자 선검토(예: 병합 전 ART 시안 검토)는 유지
- 이슈 모드가 꺼져 있으면 보류 잡이 무관한 worker를 Orca 조회에 묶지 않음
- 탐색 패킷은 선택. 패킷이 있는 과제만 검사 → 2.1.0에서 패킷 기능을 뗐다(`docs/design-changes.md` 9절). `find`는 남는다(`context`와 Jev 호출은 2.10.0에서 뗐다)
- 모델 사용 한도로 worker가 끝나면 같은 모델을 기다리고, 과제당 재배정은 최대 2회. 다른 모델·호스트로 자동 전환하지 않음
- 지표는 과제당 사람 턴 수, 사람 없이 이어진 과제 수. 본문은 저장하지 않음(`fullops-flow/human-turns.jsonl`)

근거: [v1.24.0 릴리스 노트](https://github.com/tourbut/Fullops-Squad-plugin/blob/v1.24.0/docs/releases/1.24.0.md), [HARNESS-AUTONOMY 검증 보고](https://github.com/tourbut/Fullops-Squad-plugin/blob/v1.24.0/.fullops-squad/docs/evaluations/qa-reports/HARNESS-AUTONOMY-test/report.md).

## 설치와 배포

설치는 1.24.0과 같은 꼴의 npx 명령입니다(Node 20.18.1 이상).

```
npx --yes github:tourbut/fullops install [--hosts claude,codex,grok,agy|all] [--dry-run] [--repo <경로>]
npx --yes github:tourbut/fullops update     # 다시 설치와 같습니다
npx --yes github:tourbut/fullops check      # 빠진 것만 봅니다
```

npx가 받는 것은 작은 실행기([npx/fullops.cjs](npx/fullops.cjs))와 main에 커밋된 통합 패키지(`dist/native/fullops`)입니다. 실행기는 이 PC의 바이너리를 골라 `SHA256SUMS`로 검증한 뒤 `fullops install`에 넘기기만 하고, 설치 로직은 Rust에 있습니다. Node 없이 설치하는 길(마켓플레이스, 패키지 폴더의 `bin/fullops install`)은 [plugin/INSTALL.md](plugin/INSTALL.md)에 있습니다.

Orca 패널은 따로 설치합니다: `orca plugin catalog add tourbut/fullops` 뒤 `orca plugin install tourbut.fullops-panel`(Orca가 보여 주는 `--approve` 명령으로 사람이 승인합니다). 패널은 이 저장소의 `panel/`이고 루트의 `orca-catalog.json`이 가리킵니다. 카탈로그는 첫 패널 릴리스 때 생기므로 이 명령은 그 뒤부터 통합니다.

배포본(`dist/native/fullops`, 바이너리 다섯 포함)과 카탈로그는 **릴리스 커밋에서만** main에 올립니다. 릴리스 커밋은 버전 올림 PR이 머지되면 릴리스 워크플로(`.github/workflows/release.yml`)가 검사한 뒤 main에 바로 올리고 태그를 겁니다. 개발 커밋은 `dist/`를 건드리지 않습니다. 지금 main에는 아직 릴리스 커밋이 없어 npx 설치가 "배포본이 없다"고 알리고 멈춥니다. 빌드와 릴리스 절차는 [docs/build.md](docs/build.md), 옛 판(fullops-squad 1.24.0)을 쓰던 레포를 옮기는 순서는 [docs/migrate-from-python.md](docs/migrate-from-python.md), PC 쪽 정리의 세부는 [docs/install-and-retire.md](docs/install-and-retire.md)에 있습니다.

## Claude 계정 플러그인 정리·재설정

Claude 계정(설정 폴더)이 여러 개이고 계정마다 플러그인이 어긋났을 때, 모두 비우고 fullops 종속성(fullops, ponytail, eli5, skill-creator)만 같게 다시 설치합니다. 스크립트는 [scripts/plugin-align/](scripts/plugin-align/)에 두 벌 있습니다. PowerShell 7(`pwsh`)용 `.ps1`은 Windows·Linux·macOS에서, 같은 동작의 쉘용 `.sh`는 macOS·Linux의 bash(macOS 기본 bash 3.2 포함)와 `jq`로 돕니다. 맥은 `pwsh` 없이 `.sh`를 씁니다.

- 대상 계정은 자동으로 찾습니다: `~/.claude`, 지금의 `CLAUDE_CONFIG_DIR`, Orca 프로필 `<Orca 폴더>/claude-profiles/*/home`. Orca 폴더는 Windows `%APPDATA%\orca`, macOS `~/Library/Application Support/orca`, Linux `${XDG_CONFIG_HOME:-~/.config}/orca`입니다. 다르면 `-OrcaDir`(쉘 `--orca-dir`), 직접 고르려면 `-ConfigDir <폴더>,<폴더>`(쉘 `--config-dir <폴더>,<폴더>`)를 줍니다.
- project·local 범위 플러그인은 `-ProjectDir <레포>,...`(기본 홈)에서 지웁니다.
- claude.ai가 내려주는 `@synced`·내장 플러그인은 조직 설정 몫이라 건드리지 않습니다.

순서(먼저 모든 Claude 세션·Orca 터미널·Claude 앱을 닫습니다. 떠 있으면 스크립트가 멈춥니다):

| 단계 | Windows (`cd scripts\plugin-align`) | Linux (`cd scripts/plugin-align`) |
|---|---|---|
| 1. 미리 보기 | `pwsh -File reset-plugins.ps1 -WhatIf` | `pwsh -File reset-plugins.ps1 -WhatIf` |
| 2. 백업·초기화 | `pwsh -File reset-plugins.ps1` | `pwsh -File reset-plugins.ps1` |
| 3. 설치 미리 보기 | `pwsh -File install-plugins.ps1 -WhatIf` | `pwsh -File install-plugins.ps1 -WhatIf` |
| 4. fullops 종속성 설치 | `pwsh -File install-plugins.ps1` | `pwsh -File install-plugins.ps1` |
| 5. 확인 | 4의 표가 모두 `OK`, 새 세션에서 `claude plugin list` | 같음 |
| 되돌리기 | `pwsh -File restore-plugins.ps1 -WhatIf` 뒤 `-WhatIf` 없이 | 같음 |

2는 `~/fullops-plugin-align/backup-reset-<시각>`에 settings 파일과 계정별 `plugin list`를 백업하고(`-BackupRoot`로 바꿈), 설정의 `enabledPlugins`·`extraKnownMarketplaces`만 비우고, 실제 `plugins` 폴더는 지우지 않고 `plugins.bak-<시각>`으로 이름만 바꿉니다(링크는 그대로). 되돌리기는 가장 최근 백업을 쓰고, 다른 것은 `-BackupDir`로 줍니다. 확인이 끝나면 `plugins.bak-*`은 손으로 지워도 됩니다.

### 쉘 버전(macOS·Linux)

`jq`가 필요합니다(맥 `brew install jq`, Linux `sudo apt install jq` 등). 없으면 스크립트가 설치 안내를 내고 멈춥니다. zsh에서도 `bash <스크립트>`로 부릅니다.

| 단계 | macOS·Linux (`cd scripts/plugin-align`) |
|---|---|
| 1. 미리 보기 | `bash reset-plugins.sh --dry-run` |
| 2. 백업·초기화 | `bash reset-plugins.sh` |
| 3. 설치 미리 보기 | `bash install-plugins.sh --dry-run` |
| 4. fullops 종속성 설치 | `bash install-plugins.sh` |
| 5. 확인 | 4의 표가 모두 `OK`, 새 세션에서 `claude plugin list` |
| 되돌리기 | `bash restore-plugins.sh --dry-run` 뒤 `--dry-run` 없이 |

옵션은 ps1과 짝입니다: `-n`/`--dry-run`(`-WhatIf`), `--config-dir <폴더>[,<폴더>]`(`-ConfigDir`), `--orca-dir <폴더>`(`-OrcaDir`), `--project-dir <폴더>[,<폴더>]`(`-ProjectDir`, reset만), `--backup-root <폴더>`(`-BackupRoot`), `--backup-dir <폴더>`(`-BackupDir`, restore만). `-h`로 도움말을 봅니다.

백업 형식(`backup-reset-<시각>/`의 `<계정>.settings.json`·`project<n>.<파일>`·`manifest.json`·`plugin-list.<계정>.json`)은 ps1과 같아서, 같은 PC에서는 한쪽이 만든 백업을 다른 쪽이 되돌릴 수 있습니다. `manifest.json`은 그 PC의 절대 경로를 적으므로 다른 PC의 백업은 되돌리지 못합니다. Windows Git Bash에서도 돌지만 Claude 프로세스 검사가 Windows 프로세스를 보지 못하므로 Windows에서는 ps1을 씁니다.

## 관련 저장소

| 저장소 | 역할 |
|---|---|
| [tourbut/fullops](https://github.com/tourbut/fullops) | 이 레포. Rust 본체 |
| [tourbut/fullops-spec](https://github.com/tourbut/fullops-spec) | 언어 무관 동작 명세와 실행기 |
| [tourbut/Fullops-Squad-plugin](https://github.com/tourbut/Fullops-Squad-plugin) | 기존 Python 플러그인(v1.24.0이 기준선). 전환 전까지 실사용 |
| [tourbut/FullOps-Squad](https://github.com/tourbut/FullOps-Squad) | 이전 저장소. 이 Rust판이 아님 |
