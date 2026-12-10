# 명세 초안: 로컬 MCP 서버 `fullops mcp`(혼합형) (2026-12-10)

- 상태: 설계만(구현·릴리스 미정). 레포 주인이 이 문서를 보고 구현 여부를 정한다.
- 원천: 이슈 #94(첫 단계: 설계 문서), RSI 레저 RSI-16.
- 범위: 같은 실행본에 로컬 stdio MCP 서버를 더한다. 플러그인은 hook 중심으로 얇게 남긴다. 원격 MCP 서버(상태 저장을 서버로 옮기는 재설계)는 하지 않는다.

## 1. 도구·리소스로 낼 명령과 입출력

원칙: MCP 도구 하나는 CLI 명령 하나다. 서버는 같은 프로세스 안에서 그 명령의 함수를 `--json`으로 부른 것과 같은 결과를 돌려준다. 입력 형식은 CLI 인자를 그대로 옮긴 JSON 객체이고, 출력은 그 명령의 `--json` 출력이다. 종료 코드는 `isError`(0이 아니면 참)와 출력의 `exit`에 함께 싣는다. 거절은 CLI의 `FullOps[<규칙>]`·탈출구 문구를 그대로 `content`에 넣는다. 새 출력 형식을 만들지 않으므로 CLI와 MCP가 어긋나지 않는다.

### 1.1 읽기 도구(부작용 없음)

| 도구 | CLI | 입력 |
|---|---|---|
| `status` | `fullops status [--summary]` | `summary?: bool` |
| `why` | `fullops why` | 없음 |
| `rules` | `fullops rules` | 없음 |
| `plan_list` | `fullops plan list`·`plan ready` | `ready?: bool` |
| `decision_list` | `fullops decision list [--open]` | `open?: bool` |
| `merge_status` | `fullops merge --status` | 없음 |
| `review_need` | `fullops review need <KEY>` | `key` |
| `rsi_observe` | `fullops rsi observe` | 없음 |
| `rsi_check` | `fullops rsi check <KEY>`(기록을 쓰지 않는 판) | `key` |
| `doctor` | `fullops doctor` | 없음 |

### 1.2 쓰기 도구(상태를 바꾼다)

| 도구 | CLI | 입력 |
|---|---|---|
| `route` | `fullops route` | `key, request, class?, role?, reason?` |
| `plan_add`·`plan_set` | `fullops plan add`·`plan set` | 행 필드 |
| `task_new` | `fullops task new` | `key, role, goal` |
| `dispatch` | `fullops dispatch` | `key, role?, purpose?, agent?, model?, effort?, reason?` |
| `wait` | `fullops wait --no-wait` | `run, ack?: [id]` |
| `decision_add`·`decision_answer` | `fullops decision add`·`answer` | 질문·답 |
| `merge` | `fullops merge <KEY>` | `key, completion?` |
| `hold`·`resume` | `fullops hold`·`resume` | `key, reason, owner, resume` |
| `rsi_tick`·`rsi_record`·`rsi_set`·`rsi_handoff` | 같은 이름의 `rsi` 명령 | 각 인자 |

`wait`는 늘 `--no-wait`로 돈다. MCP 호출 하나가 오래 붙잡히면 클라이언트 제한 시간에 걸린다. 기다리기는 클라이언트(또는 Orca)가 한다.

`install`·`upgrade`·`migrate`·`lint`는 내지 않는다. 실행본·설정을 바꾸거나 오래 도는 명령이라 터미널에서 부른다.

### 1.3 리소스(읽기 전용)

| URI | 내용 |
|---|---|
| `fullops://status/summary` | `fullops status --summary --json` |
| `fullops://lead/handover` | 최신 lead 인수인계 파일 |
| `fullops://rsi/ledger` | RSI 레저(`.git/fullops/rsi/ledger.jsonl`)를 과제별로 접은 것 |
| `fullops://plans` | `.fullops/PLANS.md` |
| `fullops://inbox/{role}` | `.fullops/inbox/to_<역할>.md` |

상위 조율자가 lead에게 묻지 않고 직접 읽는 용도다(#89 취지). 리소스는 레포 폴더 밖을 열지 않는다.

### 1.4 레포와 행위자

- 레포: 서버를 띄운 작업 폴더(`cwd`)의 git 체크아웃이다. 도구 입력의 `repo`로 바꿀 수 있고, 같은 PC의 git 체크아웃이 아니면 거절한다.
- 행위자: CLI와 같은 규칙(체크아웃한 브랜치로 역할을 정한다)이다. MCP 세션에는 hook 세션 기록이 없으므로 `Caller.sid`는 비고, 세션을 요구하는 규칙(턴 수, 열린 Run의 주인)은 2절의 방식으로 대신한다.

## 2. hook 없이 지켜야 할 규칙을 MCP 쪽에서 막는 방법

MCP 서버는 불릴 때만 돈다. 에이전트가 MCP를 거치지 않고 셸로 `git push`나 파일 편집을 하면 서버는 모른다. 그래서 MCP가 지킬 수 있는 것은 **MCP로 들어온 요청**뿐이고, 강제 장치는 hook이 남아야 한다(3절).

### 2.1 서버가 막는 것

1. **CLI와 같은 거절.** 쓰기 도구는 CLI 명령 함수를 그대로 부르므로 D-nn(배정), M-nn(병합), R-nn(완료), 범위 검사(`rsi check`)의 거절이 같다. MCP용 규칙을 따로 두지 않는다.
2. **hook 유무에 따른 등급.** 서버는 시작할 때 이 클라이언트의 hook 등록 여부를 안다(`initialize`의 `clientInfo.name` → 호스트, `fullops install --check`의 호스트별 hook 등록). hook이 없는 클라이언트면:
   - 읽기 도구와 제안 도구(`route`, `plan_add`, `decision_add`, `rsi_observe`)만 낸다(`tools/list`에서 빼고, 불려도 거절한다).
   - 되돌릴 수 없거나 바깥에 나가는 도구(`merge`의 push, `dispatch`, `rsi_handoff`, `decision_answer`)는 거절하고 "hook이 있는 세션(터미널)에서 실행한다"를 탈출구로 준다.
3. **사람 결정은 MCP로 답하지 않는다.** `decision_answer`는 hook이 있는 클라이언트에서도 DC-04(결정을 연 뒤 사람이 직접 쓴 턴)를 요구한다. MCP 호출에는 사람 턴이 없으므로 이 도구는 늘 거절하고 질문 카드·터미널로 답하게 한다.
4. **동시성.** 상태 파일 잠금(`fullops_store::acquire`)은 CLI와 같다. 서버는 요청마다 상태를 새로 읽고, 프로세스 안에 상태를 들고 있지 않는다.

### 2.2 서버가 막지 못하는 것(hook에 남는다)

- 셸에서 직접 하는 `git push`·`git reset --hard`·보호 경로 편집(T-nn).
- 턴 끝의 미정산 검사(X-nn: lint 기록 없이 턴 끝내기, 미통합 완료 보고 두고 끝내기).
- 세션 시작 안내와 자동 설치(S-nn), 첫 프롬프트의 배정 묶기(P-01).

## 3. 클라이언트별 지원 범위

| 클라이언트 | 로컬 stdio MCP | hook | 이 설계의 등급 |
|---|---|---|---|
| Claude Code | 됨(플러그인 `.mcp.json` 또는 `claude mcp add`) | 됨 | 전체(읽기·쓰기). hook이 강제를 맡는다 |
| Codex CLI | 됨(`config.toml`의 `mcp_servers`) | 됨(fullops가 쓰는 hook) | 전체 |
| Grok CLI | 확인 필요 | 됨 | MCP를 지원하면 전체, 아니면 지금처럼 CLI |
| agy(Antigravity) | 확인 필요 | 부분(첫 프롬프트 이벤트 없음) | 읽기·제안. 배정 묶기가 없어 쓰기 도구는 거절 |
| ChatGPT 등 데스크톱 앱 | 로컬 stdio를 받는지 확인 필요(원격 MCP만 받으면 범위 밖) | 없음 | 읽기·제안만 |

"확인 필요"는 구현 전에 각 클라이언트의 현재 문서로 확인한다. 이 문서는 지원 여부를 추측해 적지 않는다.

## 4. 플러그인에서 줄일 부분

| 지금 | MCP가 있으면 |
|---|---|
| 스킬 본문이 CLI 명령줄을 가르친다(`fullops-orca`·`fullops-work`·`fullops-rsi`의 명령 표기와 인자 설명) | 도구 스키마가 입력을 설명하므로 스킬은 흐름(언제 무엇을)만 남긴다 |
| 호스트마다 "고정 위치 실행본을 전체 경로로 부른다" 안내(Codex·grok·agy) | MCP 서버가 고정 위치 실행본으로 등록되므로 경로 안내가 필요 없다 |
| 열린 세션이 옛 플러그인 실행본을 쓰는 버전 어긋남(이슈 #84, 2.5.0) | 서버는 고정 위치 실행본 하나라 세션 PATH와 무관하다. 단 hook은 여전히 플러그인 실행본이 받으므로 어긋남이 hook 쪽에는 남는다 |
| 상위 조율자가 lead에게 상태를 묻는 메시지 | 리소스로 직접 읽는다 |

남기는 것: hook 등록과 hook 실행본, 세션 시작 안내, 사람 결정 카드 흐름, `setup-fullops`·`update-fullops` 같은 설치형 스킬.

## 5. 정할 것(구현 전에)

1. 쓰기 도구를 첫 판에 낼지, 읽기·제안만 먼저 낼지(추천: 읽기·제안 먼저. hook 없는 클라이언트의 위험이 없다).
2. 서버 등록을 `fullops install`이 호스트마다 할지, 사용자가 직접 할지.
3. 3절의 "확인 필요" 세 칸.
