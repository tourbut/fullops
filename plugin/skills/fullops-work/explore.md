# 찾기(find)

`fullops-work`의 참조 파일이다. worker가 코드 위치를 찾을 때, lead가 지시서의 `먼저 읽을 문서`를 채울 때 읽는다.

결과 파일은 커밋되지 않는 Git 공용 디렉터리(`<git-common-dir>/fullops/explore/`)에 생기고 모든 워크트리가 함께 본다. 추천이고 게이트가 아니다. 네트워크와 모델을 부르지 않는다.

1. worker는 탐색 첫 단계로 `fullops find <KEY> --role <역할>`을 실행한다. 후보는 지시서에 적힌 경로와 그 시험 짝(`seed`)이 먼저이고, 그 뒤가 로컬 순위(`local`: 함께 바뀐 이력, 드문 식별자, 낱말 일치)다. 상위 후보부터 읽고, 모자라면 그때 `rg`로 보탠다.
2. 요약이 빈 후보는 비밀값 무늬가 있어 글을 내지 않은 파일이다. `partial` 알림이 나오면 일반 검색으로 보탠다.
3. 문서 후보는 `--scope documents`로 찾는다. 인박스, 과제 기록(`.fullops/tasks/`), RSI 회차, 템플릿, 산출물 폴더는 후보에서 빠진다. 더 뺄 생성물은 `.gitattributes`에 `linguist-generated`를 붙이거나 `config/lint.json`의 `exclude`에 적는다.
4. 먼저 읽을 문서는 후보의 요약과 앞부분을 보고 지시서를 쓰는 쪽이 고른다.
5. 같은 입력이면 이전 결과를 다시 쓴다. 입력이 달라졌으면 `--force`로 갱신한다(이전 결과는 `history/`에 남는다).
