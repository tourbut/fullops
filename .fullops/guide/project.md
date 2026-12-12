---
title: 프로젝트 설정
status: draft
updated: 2026-12-09
owner: dev
summary: "fullops 레포의 프로젝트 정본 연결, 검증 명령, RSI 업스트림 분류"
---

# 프로젝트 설정

setup에서 이 레포를 직접 확인하고 채운다. 원본 템플릿의 기술 스택·remote를 상속하지 않는다.

| 항목 | 값 |
|---|---|
| 제품 목적 | Orca 안에서 개발이 사람 없이 이어지게 하는 하네스 fullops의 Rust판. 이 레포 자신이 fullops 업스트림이다 ([README](../../README.md)) |
| 기본 브랜치 | `main` (원격 `origin`) |
| 기술 스택·아키텍처 정본 | Rust 에디션 2024 cargo 워크스페이스. 설계 정본 [docs/design.md](../../docs/design.md), 빌드 [docs/build.md](../../docs/build.md) |
| 공통 개발 기준 | [rules/common/README.md](rules/common/README.md) — `fullops-common-0.3.7` |
| 보안·코딩 규칙 | [docs/design.md](../../docs/design.md)의 보안 절과 공통 기준 |
| 테스트·린트·빌드 명령 | CI(`.github/workflows/ci.yml`)는 레포 루트에서 `cargo build --all-targets`, `cargo test --no-fail-fast`, `node --test npx/fullops.test.cjs`, `panel/`에서 `node --test`. `fullops lint`(`config/lint.json`)는 600초 안에 끝나도록 빌드와 바뀐 크레이트의 단위 시험(`cargo test -p fullops --bins`, `cargo test -p fullops-core -p fullops-ext -p fullops-store`)만 돌리고, 통합 시험 전체는 CI가 맡는다 |
| 문서 언어 | 한국어 |

개발 문서 기본 경로는 `.fullops/docs/`다. 기존 정본이 있으면 이동·복제하지 말고 아래 매핑과 산출물 인덱스를 해당 경로로 갱신한다.
용어집은 `.fullops/docs/design-docs/context.md`, ADR은 `.fullops/docs/design-docs/adr/`에 둔다. 기존 도메인 문서가 있으면 그 경로를 이 표에 적고 재사용한다. 루트에 CONTEXT.md를 따로 만들지 않는다.

## 작업 검증

변경이 동작하는지 보일 때 먼저 쓰는 명령이다. 지시서의 `증명 방법`이 따로 정하지 않으면 이 명령을 쓴다. 현재 `test_level`에서 실제로 도는 명령을 고른다. lint에서 skipped되는 전체 회귀는 고르지 않는다.

| 항목 | 값 |
|---|---|
| 명령과 실행 위치 | 레포 루트에서 `cargo test -p <바꾼 크레이트> <시험 이름>`, 전체는 `cargo test --no-fail-fast` |
| 기대 출력 | 시험 묶음마다 `test result: ok.` 줄 |

## 주요 흐름

통합 후보마다 다시 돌리는 고정 세트다. 사용자가 처음부터 끝까지 거치는 핵심 흐름과 결함에서 온 재현 흐름을 적고, 실제로 돌려 본 흐름만 올린다. `실행 수단`은 명령, 시나리오 경로, 재실행 절차 문서 경로 중 하나다. 10개를 넘으면 담당이 빼거나 합칠 흐름을 개선 목록에 적는다.

| 흐름 | 실행 수단 |
|---|---|

## 자주 틀리는 것

이 절은 어느 역할이든 같은 실수를 되풀이하지 않게 하는 목록이다. `fullops task new`가 항목이 있을 때 이 절을 지시서의 `먼저 읽을 문서`에 적는다.
같은 실수가 두 번째 나오면 `- 실수 → 올바른 방법 (근거 링크)` 한 줄을 여기에 추가한다. 첫 발생은 `guide/roles/<역할>.md`의 교훈으로 남기고, 두 번째인지는 거기서 판단한다.
정규식으로 잡을 수 있는 실수는 `config/lint.json`의 `rules`에 규칙으로 넣고 여기의 줄을 지운다. 승격은 lint 규칙에서 끝난다.

## 이 레포에서 RSI의 업스트림 제안

이 레포는 fullops 자신이다. 실행본 내장 자산(지시서 양식, 기본 지침, 안내 문구)의 원본은 `crates/fullops/assets/repo/`에, 플러그인 스킬은 `plugin/skills/`에 있어 여기서 고친다. 그래서 RSI 후보는 `--kind upstream`으로 적지 않고 원본 경로를 `--component`로 주어 `improve`로 적는다. `.fullops/templates/handover.md` 같은 레포 사본은 고쳐도 듣지 않으므로 원본을 고친다. `fullops rsi add`도 원본이 있는 이 레포에서는 사본 경로를 업스트림으로 바꾸지 않는다.

## 공통 기준의 적용과 예외

공통 규칙은 기존 정본이 없는 부분의 기본값이다. 언어 관례·아키텍처·테스트 종류·커버리지는 실제 프로젝트 기준에 연결하고 기존 요구 수준을 낮추지 않는다. 보안·권한·리뷰 수락 기준은 임의 완화하지 않는다.

규칙 충돌과 승인된 예외는 항목·이유·적용 범위·승인 근거를 기록한다. 작업 지시서에는 이번 과제에서 사용하는 문서 경로와 기준 커밋 또는 스냅샷을 적는다. 규칙 개정은 사용자 수정본과 차이를 검토한 뒤 명시적으로 반영한다.
