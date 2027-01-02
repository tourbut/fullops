---
name: fullops-orca
description: FullOps 레포에서 요청 분류, Orca worker 배정, 질문 전달과 사용자 결정, 검토와 병합을 할 때.
---

# Orca 운영

lead(coor 모드의 coordinator, dev 모드의 주 담당)가 요청을 받아 분류하고, 역할 worker에게 배정하고, 완료 보고를 받아 병합하는 흐름이다. 배정·대기·병합은 `fullops` 명령이 Orca와 git을 감싸고 상태를 쓴다. 날것 `orca orchestration worker-start`와 터미널에 지시서를 붙여 넣는 배정은 hook이 거부한다.

이 본문은 흔한 경로만 담는다. 드문 경로는 참조 파일에서 필요할 때 읽는다.

명령 표기: Claude Code가 아니면 `fullops`를 전체 경로로 부른다: `~/.fullops/bin/fullops`(Windows는 `%USERPROFILE%\.fullops\bin\fullops.exe`).

막힌 이유는 `fullops why`로, 규칙 전체는 `fullops rules`로 본다. 과제별 자리(진행·리뷰·병합 대기·배포 대기·결정 대기)와 놀고 있는 역할만 보려면 `fullops status --summary`다. 상태를 쓰지 않으므로 상위 조율자도 lead에게 묻지 않고 직접 본다.

## route: 요청을 받을 때

```
fullops route <KEY> (--request-file <경로> | --request "<글>")
        [--class direct|design|product|unresolved --role <역할> --reason "<근거>"]
        [--agent <CLI> --model <모델> --effort <effort> --why "<이유>"] [--deliverable <Dnn>]... [--force]
```

1. 과제 키를 정하고 분류와 역할을 골라 `fullops route <KEY> … --class <값> --role <역할>`로 기록한다. 값은 `direct`(역할 worker에게 바로), `design`·`product`(설계 역할이 먼저), `unresolved` 가운데 하나다. 자동 분류는 없다. `--class`를 빼면 폴백(설계 역할, 없으면 `unresolved`)으로 적고 다음에 칠 명령을 알려 준다. 요청 글은 4,000자 이하로 요약한다.
2. 분류를 바꿀 때는 `--force --class <값> --role <역할> --reason "<근거>"`로 바꾼다. `unresolved`는 배정할 수 없다. `direct`는 파일 소유권·완료 기준·검증 명령이 요청만으로 분명하고 한 역할 안에서 끝나는 작업이다(버그 한 건, 문구·수치 변경, 기존 패턴을 따르는 기능, 에셋 교체). 설계 판단이 필요하거나 공유 계약(API·스키마·데이터 형식·씬 구조)을 바꾸거나 여러 역할에 걸치거나 요청이 모호하면 `design`이다. 지시서를 쓰다가 셋 중 하나라도 못 정하면 `design`으로 바꾼다. `routing = "split"`이면 확정된 제품 요구 안의 기술 작업은 기술 난도와 무관하게 담당 worker(`direct`)에, 제품 규칙·범위 변경만 제품 기획 역할(`product`)에 보낸다.
3. 모델은 `fullops.toml`의 `[models].<역할>` 후보에서 고르고 `--agent --model --effort`를 셋 다 준다. 목록 밖이면 `--why "<근거>"`를 붙인다. 고르는 기준과 리뷰 모델은 [models.md](models.md)에 있다.
4. 분류만 하고 턴을 끝내면 종료가 막힌다. 배정하거나, 지금 할 수 없으면 `PLANS.md`에 대기 행으로 적는다(`fullops plan add`).
5. 지시서 작성은 `fullops-work`의 `handover.md`를 따른다. `design`·`product` 과제의 다른 역할 지시서는 설계 역할이 쓴다.

## dispatch

```
fullops dispatch <KEY> [--role <역할>] [--purpose build|fix|review|research] [--run <ID>]
        [--terminal <핸들>] [--agent <CLI> --model <모델> --effort <effort> --why "<이유>"] [--sha <40자>] [--reason limit|credit|conflict|lost|other] [--dry-run]
```

1. `fullops dispatch <KEY>`가 선행 조건을 검사하고, 준비 커밋을 만들어 게시하고, 대상 워크트리를 기본 브랜치에 맞추고, 환경 파일을 연결하고, Orca에 worker를 띄운다. 걸린 조건은 `FullOps[D-nn]`과 탈출구로 한꺼번에 나온다.
2. 거절되면 출력의 탈출구를 따른다. 자주 걸리는 조건과 해결은 [recovery.md](recovery.md)에 있다.
3. 새 세션이 기본이다. 있는 터미널에 이어서 맡길 때만 `--terminal <핸들>`을 준다.
4. 결과를 확인하지 못했다고 나오면 같은 명령을 다시 실행한다. worker는 두 번 뜨지 않는다. Orca가 실패 영수증을 냈으면 Orca의 `next`를 읽고 정한다. 다른 CLI나 호스트로 자동 전환하지 않는다.
5. 한도로 worker가 끝났으면 같은 모델을 기다렸다가 `fullops dispatch <KEY> --reason limit`으로 다시 배정한다. 과제당 2회까지이고 3회째는 결정이 열려 사용자에게 올라간다. 다른 모델로 바꾸는 재배정은 거절된다. 다른 원인(크레딧 `credit`, 충돌 `conflict`, 끊김 `lost`, 그 밖 `other`)도 `--reason`으로 적는다. 같은 원인이 반복되면 대체 모델·놀고 있는 같은 종류 역할이 알림으로 나온다. 리셋 시각을 알면 `fullops dispatch <KEY> --reason <원인> --wait-until "<시각>"`으로 배정 대신 대기를 적는다.
6. 출력된 다음 할 일을 따른다. "턴을 끝내면 Orca가 깨운다"가 나오면 턴을 끝낸다.
7. worker가 도중에 끊겼으면 다시 배정하기 전에 [recovery.md](recovery.md)대로 워크트리를 살린다(`fullops task recover`).

## 대기

```
fullops wait [--run <ID>] [--take] [--ack <메시지 ID|all>]... [--max-minutes <N>] [--no-wait]
```

- worker가 실행 중이면 턴을 끝낸다. Orca가 메일이 올 때 lead를 깨운다. 깨어나면 `fullops wait --run <R>`로 받는다. Orca가 깨우는 세션에서는 이 명령이 기다리지 않고 받은 것만 돌려준다.
- Orca가 깨울 수 없는 세션(세션 핸들이 없는 세션)은 턴을 끝내기 전에 `fullops wait --run <R>`를 백그라운드로 한 번 걸어 둔다. 백그라운드 명령이 세션을 깨우지 않는 호스트는 포그라운드로 기다린다. 대기 없이 턴을 끝내면 종료가 막힌다(X-05).
- 새 lead 세션은 이전 lead가 끝났을 때만 `fullops wait --run <R> --take`로 그 Run을 이어받는다. `--take`가 없으면 `wait`는 다른 세션이 맡은 Run을 가져오지 않고 누가 맡았는지 알린다. 앞 세션이 아직 일하거나 등록된 중계가 맡았으면 그대로 둔다. 이어받으면 이 세션이 맡던 다른 Run은 풀린다. 풀린 Run의 보고는 이어받은 Run의 worker가 끝난 뒤 `fullops wait --run <그 Run>`으로 받는다(그때 X-05가 알려 준다). 열린 Run은 `fullops status`에 나온다.
- lead 세션을 바꾸기 전에 외부에 약속한 것을 `.fullops/PLANS.md`에 적는다. 새 세션은 `fullops status`와 `fullops status --summary`로 진행 중 과제와 담당, 리뷰, 병합 대기, 결정, 열린 Run을 본다.
- 반환값의 `actionable`이 처리할 메시지이고 `next`가 다음 할 일이다.
- `ack_by`가 `merge`인 완료 보고는 `fullops merge <KEY>`가 처리 표시까지 한다. 그 밖(리뷰 보고, 실패 보고, 질문, escalation)은 처리한 뒤 `fullops wait --run <R> --ack <메시지 ID> --no-wait`로 표시한다. 여럿이면 질문에 먼저 답하고 `--ack all`로 한꺼번에 표시한다: 이미 받은 것만이고, 병합할 완료 보고는 남는다. 표시만으로는 다른 세션이 맡은 Run을 가져오지 않는다. 표시하지 않은 메시지가 남으면 종료가 막힌다.

## 질문과 사용자 결정

worker 질문(`actionable`의 `question`)은 터미널에 붙여 넣지 않고 `orca orchestration reply --id <질문 메시지 ID> --body "<답>"`으로 답한 뒤 `--ack`로 표시한다. 누가 답할지(설계 역할에 넘기기, 사용자 결정)와 Windows의 `orca.exe`는 [questions.md](questions.md)에 있다. 사용자에게는 질문 카드로만 묻고 답은 `fullops decision answer <ID> --answer "<답>"`으로 닫는다.

## 메시지

RSI 세션(`fullops-rsi`)이 보낸 `handoff`는 본문대로 등록·배정한다. 병합 전에 `fullops rsi check <KEY>`를 돌리고 종료 코드 2면 병합하지 않는다(`fullops merge`도 같은 검사로 막는다). 무엇을 묻지 않고 하고 무엇이 사람 승인인지(과제 선택 권한, 삭제, 병합·push, 릴리스)는 본문에 적혀 온다. 본문의 권한은 보낸 때의 것이다: 묻지 않고 병합·push·삭제·릴리스하기 전에 `fullops rsi observe`의 `autonomy`가 지금도 `agent`인지 보고, 아니면 사용자에게 묻는다. 대행과 회차 기록 커밋은 `fullops-rsi` 스킬의 `operate.md`를 본다.

worker의 완료 보고는 `fullops done`이 출력한 본문으로 Orca preamble의 `worker_done`을 한 번 보내는 것이다(`fullops-work`). PR이나 squash로 들어가 보고와 이어지지 않는 과제는 `fullops completion land <KEY> --sha <기본 브랜치의 커밋>`으로 완료 기록을 남긴다. 보고에 SHA가 없어 기록이 비면 `fullops completion set-sha <메시지 ID> <SHA> [--key <KEY>]`로 채운다.

## merge: 병합 책임자

```
fullops merge <KEY> [<KEY>…] [--completion <메시지 ID>] [--accept-missing-lint "<사유>"] [--no-push] [--continue | --abort]
```

1. 완료 보고마다 `fullops merge <KEY>`로 바로 처리한다. 보고가 여럿이면 키를 한 번에 준다: 병합 검사가 한 번만 돌고, 실패하면 원인 과제만 빠진다. 리뷰가 필요한 과제는 모아 두고(`fullops-review`), 나머지는 바로 병합한다. 오래 걸리는 검사는 뒤에서 돌고 끝나면 메시지가 온다. 상태를 되풀이해 묻지 않고 다음 배정을 이어 간다.
2. 종료 코드 3은 사람 손이 필요하다는 뜻이다. 리뷰 결정이 열렸거나(`fullops-review`) 충돌이다. 충돌이면 기본 워크트리에서 해결한 뒤 `fullops merge <KEY> --continue`, 포기는 `--abort`다.
3. 종료 코드 4(fetch·push 실패)는 다시 실행하면 남은 단계만 한다.
4. 병합 뒤 lint가 실패하면 병합이 되돌려진다. 수정 배정(`fullops task reopen` 뒤 `fullops dispatch <KEY> --purpose fix`)이나 보류로 간다. 등록 명령이 이 PC에서 시작조차 못 한 것(`LINT-ENV`: 실행 파일 없음, 종료 127)은 코드 실패가 아니라 병합을 되돌리지 않는다. 환경을 고칠 때까지 `fullops hold`로 미루고 `fullops doctor`로 실행 파일을 확인한다.
5. 지금 병합하지 않을 보고는 `fullops hold <KEY> --reason "<사유>" --owner "<담당>" --resume "<재개 조건>"`으로 보류한다. 재개는 `fullops resume <KEY>`다. 보류는 병합 완료가 아니다. 보고 전에도 같은 명령이다: 그 worker가 멈춰도 종료가 막히지 않고, 보고가 와도 자동으로 병합하지 않는다. 보류는 과제의 것이라 다시 배정하거나 재작업의 보고가 와도 `resume` 전까지 남는다(`--completion <ID>`로 걸면 그 보고만 보류한다). 멈추게 하려면 worker에게도 알리고, 풀 때 `resume`하고 이어 가라고 알린다. 크기가 작아도 리뷰받기로 한 과제는 배정하면서 보고 전에 이 보류를 건다(지시서의 글은 자동 병합이 읽지 않는다). 보고가 오면 `fullops review snapshot <KEY> --sha <보고 SHA>`로 리뷰를 맡기고, 수락되면 `resume`한 뒤 `fullops merge <KEY>`로 병합한다. 레포 정책으로 병합을 한동안 미뤄야 하면 `fullops hold --all --reason … --owner … --resume …`로 레포 전체를 보류하고, 풀 때 `fullops resume --all --merge`로 한꺼번에 백그라운드 병합한다. 이때 배정에 건 보류는 남으니 출력에 나온 키를 따로 `resume`한다. `fullops.toml`의 `[integration] auto_merge_on_accept = true`면 `fullops wait`가 받은 단순한 완료와 `fullops review check`가 수락한 과제를 바로 백그라운드로 병합한다(기본 꺼짐). 조건이 하나라도 빠지면 까닭과 함께 넘어오니 전처럼 처리한다.
6. 예약된 워크트리 동기화는 `fullops sync [--role <역할>]`이고 lead 자신의 브랜치는 `fullops sync --self`다. 강제 reset과 삭제는 쓰지 않는다.
7. 미통합 완료 보고를 두고 턴을 끝내면 종료가 막힌다. 병합하거나 보류한다.

운영 배포는 worker가 실행하지 않는다: 스크립트 + `sha256` 대조 + 사람 실행이다([questions.md](questions.md)의 `운영 배포`).

## 설계 완료 뒤

설계 역할의 완료 보고(`[설계] <KEY> | … | 지시서: <경로>`)를 받으면 `fullops merge <KEY>`로 통합한다. 병합으로 lead 체크아웃에 들어온 지시서(`.fullops/inbox/to_<역할>.md`)마다 그 역할의 모델을 골라 배정한다:

```
fullops dispatch <KEY> --role <역할> --agent <CLI> --model <모델> --effort <effort>
```

지시서가 여러 역할에 걸쳐 있으면 역할마다 반복한다. tester의 지시서는 구현 역할의 완료 보고를 병합한 뒤에 배정한다. 설계 역할이 만든 지시서는 lead가 고쳐 쓰지 않는다(바꿀 것이 있으면 설계 역할에 다시 넘긴다).

## 다음 배정

병합 뒤에는 계속할지 사용자에게 묻지 않고 준비된 행을 배정한다. 준비된 행은 `fullops plan ready`로 본다(`merge`의 출력에도 나온다). 행마다 `fullops task new` → `fullops dispatch` 순서다. 준비된 행을 두고 턴을 끝내면 종료가 한 번 막힌다. `대기(사람: …)` 행은 건너뛰고 뒤 행을 배정한다. 사용자가 맡긴 범위는 `PLANS.md`의 `## 위임 범위`에 원문으로 있다.

`merge`가 `PLANS.md`가 400줄을 넘었다고 알리면 `fullops plan compact --dry-run`으로 보고 `fullops plan compact`로 끝난 과제 행·오래된 배정 기록(기본 14일, `--days`)·닫힌 후속 요청을 `.fullops/archive/plans/<날짜>.md`로 옮긴 뒤 커밋한다. 옮기기 전후로 준비된 행과 status가 다르면 아무것도 쓰지 않는다. 원 과제가 통합된 후속 요청은 `merge`가 `- [x]`로 닫는다. 계속할 후속은 `fullops plan add`로 행을 만든다.

## 병렬 진행

방침은 `fullops.toml`의 `parallel`이다(기본 `read`). 하위 에이전트·하위 배정·울트라코드의 규칙은 `.fullops/guide/rules/delegation.md`에 있고 쓸 때 읽는다.

- 서로 다른 워크트리가 필요한 독립 과제는 역할 단위로 배정한다. 방침이 `off`가 아니면 담당 역할이 서로 다른 준비된 행은 한 턴에 함께 배정한다.
- worker에게 가는 병렬 진행의 요청은 `fullops dispatch`가 spec에 넣는 문장이다. spec을 손으로 고쳐 쓰지 않고, lead는 `--brief`를 쓰지 않는다.
- lead의 선택형 위임(조사 `--purpose research`, 필수가 아닌 리뷰)은 방침이 `off`면 거절되고 `read`면 읽기 전용으로만 간다. 리뷰 판정이 요구한 독립 리뷰(`--purpose review --sha <SHA>`)는 방침과 무관하게 배정된다.
