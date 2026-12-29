# 질문 전달과 사용자 결정 기록

`fullops-orca`의 참조 파일이다. worker 질문을 받았을 때나 사용자에게 물을 때 읽는다.

## 질문: lead가 전달한다

worker의 질문은 `fullops wait`의 `actionable`에 `question`으로 온다(메시지 ID, 과제, 역할, 본문). 답은 터미널에 붙여 넣지 않고 그 메시지 ID로 Orca에 답한다:

```
orca orchestration reply --id <질문 메시지 ID> --body "<답>"
fullops wait --run <R> --ack <질문 메시지 ID> --no-wait
```

`orca`는 이 세션의 Orca 실행 파일이다(`ORCA_CLI_COMMAND`가 있으면 그 값). Windows에서 `orca.cmd`는 `reply`를 거절하므로 `orca.exe`로 부른다. 20자를 넘는 `terminal send`는 hook이 거부한다.

1. 경로·핸들·순서·재시도 같은 운영 문제는 lead가 지시서와 정본을 근거로 바로 `reply`한다.
2. 설계·범위·공유 계약·지시서 해석 문제는 lead가 직접 답하지 않고 설계 역할에 넘긴다(`routing = "split"`이면 제품 규칙·범위·공유 제품 기준 질문만 제품 기획 역할에 넘기고, 기술 질문은 구현 담당이 스스로 정하게 돌려준다). 설계 역할이 없는 레포에서는 lead가 답한다.
   - 질문마다 새 키로 설계 과제를 분류하고 배정한다. 요청 글에 질문 원문, 질문 메시지 ID, 과제 키, 지시서 경로를 넣는다:
     `fullops route <KEY>-Q<번호> --request "<질문 원문 | 메시지 ID | 과제 키 | 지시서 경로>" --class design --role <설계 역할> --reason "worker 질문 전달" --agent <CLI> --model <모델> --effort <effort>`(split이면 `--class product`) 뒤 `fullops dispatch <KEY>-Q<번호> --role <설계 역할>`.
   - 설계 역할은 답을 `fullops done --lint`가 출력한 본문 뒤에 이어 적어 `worker_done`으로 보낸다. 지시서를 고쳤으면 커밋하고 경로를 함께 적는다.
   - lead는 그 보고를 `fullops merge <KEY>-Q<번호>`로 처리하고, 답을 줄이거나 해석하지 않고 원래 질문의 메시지 ID로 `reply`한 뒤 질문을 `--ack`로 표시한다. 답이 지시서 변경을 담고 있으면 worker에게 병합된 SHA를 반영하라고 적는다.
3. 추천안이 있고 되돌릴 수 있는 선택과 버그 수정 여부는 멈춰 묻지 않는다. 그 일을 맡은 쪽이 추천안으로 진행하고 `fullops decision add --key <KEY> --question "<무엇을>" --chose "<고른 것>" --why "<까닭>" --undo "<되돌리는 방법>"`으로 적는다. 사람의 승인으로 세지 않는 기록이고, `fullops done`이 완료 보고에 모아 싣는다. lead는 과제가 끝날 때 한 번 알린다.
4. 사용자만 정할 수 있는 것(제품 규칙·범위, 아래의 '항상 묻는 것')은 결정을 열고 사용자에게 묻는다: `fullops decision add --question "<질문>" --key <KEY> --blocks <KEY> --blocks <질문 메시지 ID>`. 질문 메시지는 `--ack`로 표시해 두고(답할 곳은 결정의 `blocks`에 남는다), 사용자에게는 같은 질문 글의 질문 카드로 묻는다(아래 "사용자 결정 기록". 같은 글이면 hook이 이 결정을 다시 쓴다). 사용자가 답하면 `fullops decision answer <ID> --answer "<답>"`으로 닫은 뒤 그 메시지 ID로 `reply`한다. 답을 받기 전에 추정으로 `reply`하지 않는다.

5. 과제 선택 권한(`fullops rsi observe`의 `autonomy`가 `agent`)이 켜진 RSI 과제에서는 2·4번의 범위·제품 질문을 사용자에게 올리지 않는다. lead가 추천안으로 바로 `reply`하고 `fullops rsi set <ID> --note "질문: <요지> / 답: <추천안>"`로 남긴다. '항상 묻는 것'과 기본 동작·시험·CI 변경은 그때도 4번대로 사용자에게 묻고 멈춘다.

worker는 지시서가 정한 예외와 설계·범위·공유 계약·되돌릴 수 없는 일에서만 preamble의 `ask`로 묻는다. 질문에는 과제 키, 막힌 지점, 선택지와 각각의 영향을 적는다. 형제 worker에게 직접 보내지 않는다.

## 사용자 결정 기록

```
fullops decision add --question "<질문>" [--key <KEY>] [--option <선택지>]... [--blocks <과제 키|메시지 ID>]... [--sha <SHA>]
fullops decision answer <ID> --answer "<답>" [--by <사람>] [--sha <SHA>]
fullops decision drop <ID> --reason "<사유>"
fullops decision list [--open]
```

- 사용자에게 묻는 일은 질문 카드로만 한다(Claude Code는 `AskUserQuestion`). 글로 묻고 턴을 끝내지 않는다.
- 1번 선택지가 추천안이다. 그 label에 `(추천)`을 붙이고 이유는 설명에 적는다. Claude Code에서는 1번 선택지에 `(추천)`이 없는 카드를 hook이 거부한다.
- Claude Code에서는 카드를 내면 hook이 질문마다 열린 결정으로 적는다(질문 글, 선택지 순서, 질문 글에 적힌 과제 키). 따로 `decision add`를 하지 않는다. `--blocks`나 `--sha`가 필요한 결정만 먼저 `decision add`로 열고 같은 질문 글의 카드로 묻는다(같은 글이면 그 결정을 다시 쓴다).
- 답을 받으면 `fullops decision list --open`에서 ID를 보고 `fullops decision answer <ID> --answer "<고른 선택지>"`로 닫는다. 답하지 않은 카드는 열린 채 Orca 패널에 선택지와 함께 남는다.
- 새 세션에서 `fullops status`에 열린 결정이 나오면 같은 질문 글과 선택지의 카드로 다시 묻는다. 물을 일이 없어졌으면 `fullops decision drop <ID> --reason "<사유>"`로 닫는다.
- 그 밖의 호스트(Codex, grok, agy)는 묻기 전에 `fullops decision add --question "<질문>" --option "<1안 (추천)>" --option "<2안>"`으로 적고, 호스트에 질문 UI가 있으면 그것으로 묻는다.
- worker는 질문 카드를 쓰지 않는다(Claude Code에서는 hook이 거부한다). preamble의 `ask`로 lead에게 묻는다.
- 열린 결정은 `blocks`에 적힌 과제만 멈추고 나머지 과제는 계속한다.
- 항상 묻는 것: 운영 배포·부하 테스트, backfill, 공개, 삭제(운영 데이터 정리 포함), 돈, 회원이나 고객에게 보내기, 개인정보와 약관, 보안과 권한, 되돌리기 어려운 데이터 모양 변경, 기존 시험의 기대 값, 보호 경로와 막는 규칙, 사람이 이미 정한 것을 뒤집기. 어느 쪽인지 모르면 묻는다. `PLANS.md`에는 `대기(사람: <무엇>)` 행으로 둔다.
- SHA를 고정한 결정은 24시간 뒤 만료되고 다시 묻는다. 카드의 답만으로는 닫히지 않는다: 사용자가 채팅에 답을 입력한 뒤 `decision answer`에 그 SHA를 주어 닫는다.
- `merge`나 `review batch`가 연 결정(리뷰 진행·생략)을 카드로 물을 때는 새 결정을 열지 않는다: 질문 글에 그 결정 ID(`D060`)를 적으면 hook이 그 결정을 다시 쓴다.

### 중계로 답을 받는 lead

사용자가 lead 터미널 대신 다른 에이전트(조율자)를 거쳐 답하는 레포는 `fullops.toml`에 그 발신자의 Orca 주소를 적는다.

```toml
[decision]
relay = ["orca_session_id:<조율자 세션 ID>"]
```

- 그 발신자의 Orca 메시지는 `human-relay` 턴으로 남는다(채팅 세션은 메시지 머리, 터미널 세션은 `orca orchestration check`·`fullops wait`가 메시지를 읽을 때). `decision answer`는 SHA 없는 결정에 이 턴을 사람 답으로 받는다. 글에 그 결정 ID(`D001`)를 적은 답만 센다.
- SHA를 고정한 결정(리뷰 생략)은 중계 답으로 닫히지 않는다. Orca 발신자 주소는 부르는 쪽이 정하는 값이라 다른 에이전트가 꾸밀 수 있다. 사용자가 lead 터미널에 직접 입력해야 한다.
- 마지막 입력이 사람 입력이 아닌 lead(중계로 도는 lead)의 질문 카드는 hook이 거부한다(카드가 lead와 Orca 메시지를 멈춘다). `fullops decision add --question "<질문>" --option "<1안 (추천)>" --option …`로 적고 결정 ID와 함께 `orca orchestration send`로 중계에 보낸다.

조율자는 기본 브랜치 체크아웃에 일을 배정하지 않는다. 배정을 받은 세션은 그 일이 끝난 뒤에도 lead가 아니라서 분류·리뷰 배정·병합이 거절되고, 그 세션에 온 답은 세지 않는다. 순서는 이렇다:

1. 기본 브랜치 체크아웃에 배정 없는 창(lead) 하나를 열고 요청을 메시지로 보낸다.
2. lead가 `route`, `task new`, `dispatch`로 역할 worker에게 맡기고, 리뷰를 받아 `merge`한다.
3. lead는 결정 ID를 붙여 묻고, 조율자는 그 ID를 적어 lead에게 답한다. SHA를 고정한 결정은 사용자가 lead 창에 직접 입력한다.

### 운영 배포

운영 서버에 닿는 일(배포, 운영 진단 포함)은 worker에게 실행시키지 않는다. Claude Code의 auto mode 분류기가 운영 ssh·scp를 막고, 그 규칙은 사용자 설정(`~/.claude/settings.json`의 `autoMode`)에서만 읽힌다(프로젝트 `.claude/settings.local.json`의 허용 규칙은 분류기를 넘지 못한다. `fullops doctor`가 알린다).

1. ops worker는 배포 스크립트를 쓰고 운영 밖 검증(문법 검사·dry-run)까지 한 뒤 경로와 `sha256`을 `tasks/<KEY>/qa/report.md`에 적는다(`task new --deploy`가 붙이는 `운영 배포 작업`).
2. lead는 병합 뒤 그 파일의 `sha256`을 다시 계산해 보고와 대조한다(`sha256sum <경로>`, Windows는 `Get-FileHash -Algorithm SHA256 <경로>`).
3. `fullops.toml`에 `[approval]`이 있는 레포는 hook(T-21)이 배포·공개·삭제 명령을 승인 전까지 막는다. 막힌 워크트리에서 `fullops decision add --approve '<거절문의 명령>'`으로 결정을 열고 그 ID로 묻는다. 사람이 채팅에 직접 답하거나 등록된 중계가 그 ID를 적어 답하면 `fullops decision answer <ID> --answer 승인`으로 적고 같은 명령을 다시 실행한다. 카드의 답만으로는 닫히지 않는다. 이어지는 배포·공개는 `--approve`를 다섯 개까지 되풀이하고 `--undo`를 적어 한 번에 묻는다(삭제는 묶지 못한다). 절이 없는 레포는 아래처럼 맡긴다.
   `fullops decision add --question "<KEY> 배포: <경로> sha256 <값>을 실행할까요?" --option "직접 실행 (추천)" --option "보류"`로 사람에게 실행을 맡긴다. 사람이 실행하고 결과를 알린다.
4. 배포 뒤에는 지시서의 `배포 뒤 확인` 표(배포본·설치본 버전 대조)를 채운다. `fullops doc check`가 표의 유무를 본다.
