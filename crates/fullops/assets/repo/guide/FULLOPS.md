# FullOps Squad — 하네스 지도

현재 레포 루트의 `.fullops/fullops.toml`이 있을 때만 이 규약을 적용한다.
규약은 한국어로 관리하고 식별자·코드베이스의 기존 언어 규칙은 유지한다.
세션을 시작하면 `fullops status`만 실행한다. 아래 표의 문서는 미리 읽지 않고 그 작업을 할 때 연다. 지켜야 할 조건은 hook·lint·리뷰 판정이 코드로 검사한다.

| 작업 | 그 작업을 할 때 읽을 문서 (`.fullops/` 기준) |
|---|---|
| 코드를 바꾸거나 검토할 때의 공통 코딩·테스트·보안 기준과 우선순위 | [guide/rules/common/README.md](rules/common/README.md) 및 연결된 세 규칙 |
| 문서를 쓰거나 고치거나 검토할 때 | [guide/agents/document-writing.md](agents/document-writing.md) |
| 기술 기준·검증 명령·주요 흐름·자주 틀리는 것·문서 정본 | `guide/project.md` |
| 역할·책임·모델 후보 | `fullops.toml`의 `[roles]`·`[models]` · `fullops-orca` 스킬 |
| 병렬 진행(하위 에이전트·하위 배정)과 결과 취합 | [guide/rules/delegation.md](rules/delegation.md) |
| FullOps update 요청과 릴리스별 레포 적용 | `update-fullops` 스킬 |
| 역할·현재 인박스·병렬 방침·할 일과 우선순위 | `fullops status` · `fullops plan ready`. 행을 고칠 때만 `PLANS.md` |
| 역할별 작업 명세와 완료 처리 | `inbox/to_<역할>.md`(틀은 `templates/handover.md`) · `fullops-work` 스킬 |
| 끝난 과제의 기록(분류·지시서와 완료 보고·리뷰·QA) | `tasks/<KEY>/` |
| Orca 착수 확인·회신·검토 | `fullops-orca` 스킬 |
| 코드 변경의 lint 게이트 | `guide/lint.md` · `config/lint.json` |
| 병합 전 독립 코드·문서 검토 | `config/review.json` · `fullops-review` 스킬 |
| 과거 결정·교훈 | `guide/roles/<role>.md` |
| 산출물과 원천 매핑 | `docs/deliverables/README.md` |
| 1.24.0의 옛 기록(읽기 전용) | `archive/` |

작업의 흐름은 요구사항 → 설계 → 역할별 지시서 → worker 구현·검증 → 완료 보고 → 검토·기본 브랜치 병합 → 원격 push → 하위 워크트리 동기화다. lead는 완료 보고를 모아 두지 않고 바로 병합하거나 사유·담당·재개 조건을 적어 보류한다.
코드 탐색은 지시서의 `먼저 읽을 문서`에서 시작하고 필요한 범위만 찾아 읽는다. 문서에 적힌 코드·API·브랜치·도구가 실제로 있는지 작업 전에 확인한다.
라이브러리·SDK·프레임워크의 API나 설정은 프로젝트 버전을 기준으로 Context7(`resolve-library-id` → `query-docs`)에서 확인하고, 안 되면 공식 문서로 확인한다. library ID·버전·출처와 필요한 API 근거를 지시서에 남기고 재사용한다. 버전이 바뀌거나 근거가 모자라면 다시 조회한다. 비공개 코드·비밀값을 조회문에 넣지 않는다.
이미 허가된 작업은 다시 승인받지 않는다. 미승인 외부 발송·배포 등은 실행 직전에 따로 확인한다.
프로젝트 보안·아키텍처·테스트 기준이 외부 스킬보다 우선하고 충돌은 지시서에 적는다. 보안·권한·미해결 critical/high 차단을 임의로 완화하지 않는다.
ponytail full을 적용하되 검증·산출물·지시서 기록은 생략하지 않는다.
하네스 플러그인 캐시는 읽기만 한다. 개발 산출물은 이 레포에 Git으로 관리한다.
