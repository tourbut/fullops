# 릴리스 노트 초안: 바뀐 산출물 찾기와 정리

판을 정할 때 `crates/fullops/assets/releases/<판>.md`로 옮기고 이 파일을 지운다.

## 바뀌는 쓰는 법

- **`fullops doc check --changed`가 이번 변경에 영향받는 산출물을 까닭과 함께 보인다.** 바뀐 코드를 설명하는 문서와, 바뀐 설계의 뒤 문서를 찾는다.
- **`fullops done`이 처리하지 않은 산출물을 알린다(R-14).** 본문을 고치거나 완료 보고에 `산출물: <ID나 파일 이름> 고칠 필요 없음 — <까닭>`을 적는다. 날짜와 머리글만 바꾼 것은 고친 것으로 치지 않는다. 산출물이 없는 레포에서는 아무것도 나오지 않는다.
- **기본은 알리기만 하고 막지 않는다.** 막으려면 `.fullops/fullops.toml`에 `[deliverables]` `require = true`를 적어 병합한다. 그 뒤에 시작한 과제부터 듣는다.
- **`fullops doc check --stale`이 정리할 문서의 후보를 보인다.** 지우지는 않는다. 고른 것만 `git rm`으로 커밋 하나에 지운다.
- 문서가 무엇을 설명하는지 `fullops doc stamp --path <문서> --describes <코드 경로나 ID>`로 적을 수 있다.

## 적용

`fullops upgrade --templates --apply`가 `.fullops/templates/handover.md`와 `.fullops/guide/lint.md`의 안내 글을 바꾼다. 산출물 인덱스(`.fullops/docs/deliverables/README.md`)는 레포마다 고쳐 쓰므로 차이를 보고 필요한 줄만 옮긴다. 새 규칙은 실행본만 바꿔도 듣는다.

## 확인하지 못한 것

- 이름이나 경로 없이 글로만 동작을 적은 문서는 찾지 못한다. `describes`를 적어야 나온다.
- 확인은 Windows에서만 했다.
