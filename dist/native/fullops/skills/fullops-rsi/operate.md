# RSI를 켜고 받는 쪽

회차만 돌리는 세션은 이 파일을 읽지 않는다. 회차의 절차와 지킬 것은 [SKILL.md](SKILL.md)에 있다. 근거는 RRSI(정규화된 재귀적 자기개선)와 루프 엔지니어링의 멈추는 규칙이고, 설계는 `docs/design.md` 8.16절이다.

## 돌리는 자리: 레포별 rsi 워크트리 + Orca 자동화

lead 컨텍스트를 RSI가 먹지 않고 `state.json`을 쓰는 쪽이 lead 하나로 남게, RSI는 레포마다 따로 둔 rsi 워크트리 세션에서 돈다. 이 워크트리는 분리된 HEAD라 hook이 lead로 보지 않는다.

1. rsi 워크트리 만들기(한 번): `orca worktree create --name rsi --repo path:<레포 경로> --base-branch <기본 브랜치>`를 실행하고 그 워크트리에서 `git checkout --detach <기본 브랜치>`. Orca를 쓰지 않으면 `git worktree add --detach ../<레포>-rsi <기본 브랜치>`.
2. 켜기: `.fullops/fullops.toml`에 `[rsi]`를 넣고 커밋한다(lead 흐름으로).

   ```toml
   [rsi]
   enabled = true
   max_cycles_per_day = 6        # 하루(UTC) 회차 상한
   max_tasks_per_day = 2         # 하루 넘기는 과제 상한
   max_in_flight = 1             # 병합 전 RSI 과제 상한
   max_consecutive_failures = 2  # 연속 실패 시 정지
   dream_every_cycles = 12       # 드리밍 주기(회차 수). 0이면 끈다
   lead = "term_…"               # lead 세션의 Orca 주소(터미널 핸들이나 orca_session_id:…). 열린 lead Run이 없을 때 여기로 넘긴다
   # autonomy = "agent"          # 과제 선택 권한. 기본은 꺼짐("off")
   # release = "…"               # 릴리스 절차(명령이나 절차 문서의 자리). 권한이 켜져 있을 때 lead가 병합 뒤 릴리스까지 한다. 없으면 병합까지
   ```

   과제 선택 권한은 사람만 켠다. `autonomy = "agent"`를 기본 브랜치에 커밋한 뒤 사람이 터미널에서 직접 `fullops rsi resume --autonomy agent`를 실행한다(커밋만으로는 켜지지 않고, 세션의 호출은 hook과 터미널 확인이 막는다). 끄려면 키를 지우거나 `"off"`로 둔다(커밋 전에도 바로 듣는다). 승인 뒤에 그 줄을 건드린 커밋이 생기면 다시 승인해야 한다. 에이전트의 판단과 근거는 `fullops rsi observe --all`에 나온다.

3. 자동화 등록: Orca가 rsi 워크트리에서 새 Claude 세션을 주기적으로 띄우고, 그 세션이 `/loop`로 회차를 상한까지 돈 뒤 멈춘다. 사전 검사가 브레이크에 걸리거나 넘길 lead 주소도 판정할 과제도 없으면(종료 코드 2) 세션을 띄우지 않으므로 토큰을 쓰지 않는다.

   ```
   orca automations create --name rsi-<레포> --provider claude --workspace path:<rsi 워크트리 경로> \
     --trigger "0 */3 * * *" --fresh-session \
     --precheck "~/.fullops/bin/fullops rsi gate" \
     --prompt "/loop /fullops:fullops-rsi"
   ```

   Windows의 사전 검사는 `%USERPROFILE%\.fullops\bin\fullops.exe rsi gate`다. 간격은 `--trigger hourly`, `daily --time 09:00` 같은 프리셋도 된다. 끄려면 `orca automations` 쪽에서 비활성화하거나 `[rsi] enabled = false`로 둔다.

## lead 쪽: RSI handoff를 받았을 때

RSI handoff 메시지는 `fullops wait`의 `actionable`로 들어온다. 본문대로 `fullops route` → `fullops task new` → `fullops dispatch`로 진행하고, 병합 전에 `fullops rsi check <ID>`를 돌린다(`fullops merge`도 같은 검사로 막는다). 사람이 위반을 승인했으면 `fullops rsi check <ID> --decision <결정 ID>`로 면제를 적는다. 처리하면 `--ack`로 표시한다. 회차 기록은 lead가 기본 브랜치에 넣는다: handoff를 받으면 등록하기 전에 `fullops rsi land`를 한 번 실행한다(쌓인 기록을 `.fullops/rsi/cycles/<날짜>-<순번>.md`로 옮겨 기록만 담은 커밋 하나를 만든다. push하지 않는다). rsi 워크트리는 분리된 HEAD라 커밋하지 않고, `--self`로 lead 세션에서 돈 회차는 `record`가 바로 커밋한다. `fullops rsi observe`의 `autonomy`가 `agent`이고 본문에 과제 선택 권한 문단이 있으면 등록·배정 여부를 사용자에게 묻지 않고 판단한다(받지 않으면 `fullops rsi set <ID> --status dropped --note "<왜>"`). 이때 병합·push도 묻지 않고 하고, 본문에 릴리스 절차가 있으면 릴리스까지 한 뒤 `fullops rsi release <ID> --version <판> --tag <태그>`로 적는다(절차가 없으면 병합까지. 운영 배포와 외부 공개 채널 게시는 하지 않는다). 꺼져 있으면 사람 확인이 필요한 과제(새 기능, 범위 변경)는 전처럼 질문 카드로 묻는다. 자동승인 모드의 대행: `autonomy`가 `agent`면 lead 터미널이 닫혀 있어도 lead가 아닌 worker 세션이 `fullops rsi land`(브랜치 위에서), 레저의 RSI 과제 키에 대한 `fullops route`와 `fullops merge`를 실행할 수 있다. 실행할 때마다 레저에 누가(호출자·세션) 근거 `autonomy=agent`로 했는지 `stand_in` 줄로 남는다. 리뷰·lint·범위 검사 게이트는 그대로이고, 꺼져 있으면 lead 전용(M-01·RT-01·`not_lead`)이다.

## lead 세션에서 직접 돌리기(선택)

넘길 때 `--self`를 준다(`fullops rsi add … --handoff --self`, `fullops rsi handoff <ID> --self`). 레저만 적고, 출력된 본문대로 이 세션이 등록·배정한다. lead 컨텍스트를 쓰므로 기본형이 아니다.
