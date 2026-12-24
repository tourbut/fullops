<!-- fullops:start -->
## FullOps

이 레포는 `.fullops/fullops.toml`이 있을 때만 FullOps를 쓴다. 문서 지도: `.fullops/guide/FULLOPS.md`

- 세션을 시작하면 `fullops status`부터 실행한다. Claude Code가 아니면 `~/.fullops/bin/fullops`(Windows `%USERPROFILE%\.fullops\bin\fullops.exe`)를 부른다.
- 기본 브랜치(dev 모드는 주 담당 브랜치)는 lead, `fullops/<역할>` 브랜치나 Orca 배정(preamble)을 받은 세션은 worker다.
- 현재 과제는 인박스 `.fullops/inbox/to_<역할>.md` 하나다. `fullops task new`로만 만들고, 다음 과제는 `.fullops/PLANS.md`에 대기로 둔다.
- 코드를 바꾸면 커밋하고 `fullops lint --from <기준>`을 통과시킨다(없으면 종료가 막힌다).
- 과제가 끝나면 `fullops done`이 출력한 본문으로 preamble의 `worker_done`을 한 번 보낸다.
- 배정은 `fullops dispatch`, 완료 보고의 병합은 `fullops merge`로만 한다.
- lead는 사용자에게 질문 카드로만 묻고 추천안을 1번에 `(추천)`으로 둔다. 답은 `fullops decision answer <ID>`로 적는다. 카드 도구가 없으면 묻기 전에 `fullops decision add`로 적는다.
- 막히면 `fullops why`를 본다.
<!-- fullops:end -->
