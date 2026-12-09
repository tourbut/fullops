# 릴리스 노트 초안: RSI 회차 기록

다음 판(2.8.0 다음)의 릴리스 노트에 넣을 초안이다. 판 번호와 `assets/releases/<판>.md` 등록은 릴리스할 때 정한다.

RSI 회차마다 사람이 읽는 기록 파일을 남기는 판이다. RSI를 켜지 않은 레포에서 달라지는 것은 없다.

## 더한 것

- 회차 기록. RSI 회차를 끝낼 때 `fullops rsi record --summary "…" --next "…" --end "…"`가 회차 기록 파일 하나를 쓴다.
  - 양식은 실행본에 내장한다. 회차 순번과 시각, 실행본 판, gate 결과, 관찰(신호 후보와 사건 수), 이번 회차의 레저 사건(레저 ID와 근거), 과제 선택 권한의 상태는 명령이 채운다. 세션은 서술 셋만 한 줄씩 준다.
  - front matter는 `fullops doc stamp`와 같은 순서와 표기다. lint(DOC-003)를 통과한다.
  - 기록은 회차마다 한 번이다. 이미 기록한 회차에서 다시 부르면 종료 코드 2(`recorded`)다.
  - 자리는 `.fullops/rsi/cycles/<UTC 날짜>-<그날 순번>.md`다. 레저(`<git-common-dir>/fullops/rsi/`)와 다른 자리이고 hook 규칙 T-18에 걸리지 않는다.
- 기본 브랜치에 들어가는 길. rsi 워크트리는 분리된 HEAD라 커밋하지 않는다. 기록은 Git 공용 디렉터리(`fullops/rsi/records/`)에서 기다리고, lead가 `fullops rsi land`로 기록만 담은 커밋 하나를 만든다. push하지 않는다. 넘기는 본문이 등록 전에 `fullops rsi land`를 부르라고 적는다. lead 세션에서 돈 회차(`handoff --self`)는 `record`가 바로 커밋한다.
- 빠진 기록 알림. 가장 최근에 끝난 회차의 기록이 없으면 `fullops rsi tick`·`observe`의 알림과 JSON `records.missing`에 나온다. `records.cycle`은 이번 `tick`이 연 회차의 이름이고(회차를 적지 않았으면 `null`) `records.waiting`은 커밋을 기다리는 기록의 수다.
- `fullops-rsi` 스킬의 회차 절차에 기록(7번)이 필수 단계로 들어갔다.

## 고친 것

- dev 직접 작업의 범위 검사. `fullops rsi check`가 완료 SHA와 기본 브랜치의 merge-base를 기준으로 삼아, 기본 브랜치 위에서 직접 일한 과제는 범위가 비고 위반 0건으로 나왔다. 이제 그 과제 지시서의 `base`부터 완료 SHA까지, 그 브랜치에 직접 올린 커밋(병합 커밋 제외)의 변경을 본다. 전에 통과로 보이던 과제에서 보호 경로 위반이 새로 나올 수 있다.
- 뒤처진 로컬 기본 브랜치. `[rsi]`의 커밋된 값을 로컬 기본 브랜치에서만 읽어, 원격에 병합한 설정(`enabled` 등)을 로컬 브랜치를 당기기 전에는 듣지 못했다. 로컬이 원격 추적 ref보다 뒤처져 있으면 원격 추적 ref에서 읽는다. 커밋된 값은 켜짐인데 작업 트리만 꺼짐이어서 `disabled`로 멈추면 멈춤 글이 작업 트리를 맞추는 명령을 알린다.

## 한계

- 회차 기록은 레저에서 만든 사본이다. 판정과 브레이크는 레저만 읽는다.
- `record`의 gate와 관찰은 기록할 때의 값이다. 관찰에 이슈 후보는 넣지 않는다.
- 빠진 기록은 가장 최근 회차 하나만 알린다.
- dev 직접 작업의 범위 검사는 그 사이 직접 올린 다른 과제의 커밋을 함께 세고, 병합 커밋 안에서만 바뀐 줄은 보지 못한다.
- 로컬과 원격 추적 ref가 갈라진 체크아웃은 전처럼 로컬 값을 읽는다.

## 호환

RSI 레저에 사건 `record`가 더해졌다. 옛 줄은 바꾸지 않는다. 옛 실행본은 새 줄을 무시한다. hook 규칙 수는 그대로다. `fullops.toml`에 새 키는 없다.

## 적용 (RSI를 켠 레포: KnowsLink, fullops)

1. `npx --yes github:tourbut/fullops install`을 실행하고 플러그인을 다시 읽는다. 자동화의 사전 검사가 쓰는 고정 위치 실행본(`~/.fullops/bin`)도 같은 판이어야 한다. 옛 실행본에는 `rsi record`가 없다.
2. `fullops upgrade --verify`로 `applied_version`을 올리고 커밋한다. 필수 적용 검사는 더하지 않았다.
3. rsi 워크트리와 자동화는 그대로 둔다. 새 스킬을 읽은 회차부터 기록을 쓴다. 폴더(`.fullops/rsi/cycles/`)는 첫 `fullops rsi land`가 만든다.
4. 올린 뒤 첫 `tick`은 직전 회차의 기록이 없다고 한 번 알린다. 옛 회차의 기록은 만들지 않는다. 그 회차가 기록을 쓰면 알림은 사라진다.
5. lead는 RSI handoff를 받을 때 `fullops rsi land`를 실행한다. 원격 반영은 전과 같은 흐름(병합 또는 PR)으로 한다.
6. dev 직접 작업으로 끝낸 RSI 과제가 있으면 `fullops rsi check <ID>`를 다시 본다. 위반이 나오면 결정 카드로 사람 승인을 받아 `fullops rsi check <ID> --decision <결정 ID>`로 면제를 적거나 `rejected`로 닫는다.
