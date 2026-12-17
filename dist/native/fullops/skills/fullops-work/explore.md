# 찾기(find)와 문서 분류(context)

`fullops-work`의 참조 파일이다. worker가 코드 위치를 찾을 때, lead가 지시서의 `먼저 읽을 문서`를 채울 때 읽는다.

결과 파일은 커밋되지 않는 Git 공용 디렉터리(`<git-common-dir>/fullops/explore/`)에 생기고 모든 워크트리가 함께 본다. 둘 다 추천이고 게이트가 아니다.

1. worker는 탐색 첫 단계로 `fullops find <KEY> --role <역할>`을 실행한다. 후보는 지시서에 적힌 경로와 그 시험 짝(`seed`)이 먼저이고, 그 뒤가 Jev가 확률 내림차순으로 고른 것이다. 상위 후보부터 읽고, 모자라면 그때 `rg`로 보탠다.
2. `존재 판정: not_confirmed`면 Jev 후보는 신뢰가 낮아 숨겨진다. `seed`와 일반 검색으로 찾는다.
3. 문서 후보는 `--scope documents`로 찾는다. 인박스, 과제 기록(`.fullops/tasks/`), RSI 회차, 템플릿, 산출물 폴더는 후보에서 빠진다. 더 뺄 생성물은 `.gitattributes`에 `linguist-generated`를 붙이거나 `config/lint.json`의 `exclude`에 적는다.
4. `fullops context <KEY> --role <역할> --paths <경로>... [--required <경로>]...`로 후보 문서를 분류한다. 후보는 20개 이하로 좁혀 준다. 큰 문서는 목차와 앞부분으로 판정한다.
5. 같은 입력이면 호출 없이 이전 결과를 다시 쓴다. 입력이 달라졌으면 `--force`로 갱신한다(이전 결과는 `history/`에 남는다). Jev 키가 없거나 `FULLOPS_OFFLINE=1`이면 seed와 로컬 검색 후보를 돌려준다. 이때 의미 탐색을 했다고 보고하지 않는다.
