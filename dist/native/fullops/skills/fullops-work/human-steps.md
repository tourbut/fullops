# 사람 단계 양식

`fullops-work`의 참조 파일이다. 에이전트가 할 수 없고 사람만 할 수 있는 절차(운영 배포 실행, 외부 대시보드 설정, 자격 증명·CI 비밀값 등록, 한 번뿐인 이전·전환)를 넘길 때 읽는다. 에이전트가 직접 할 수 있는 단계에는 쓰지 않는다.

사람에게 "이것저것 하세요"라고 글로 넘기지 않고, 단계별로 안내하는 bash 마법사 스크립트 하나로 넘긴다. 바탕은 [human-steps/template.sh](human-steps/template.sh)다(mattpocock-skills의 wizard 양식, MIT. 고지는 같은 폴더의 `LICENSE`). 단계 진행 표시, 확인 게이트, URL 열기(WSL 포함), 숨김 입력, `.env` 갱신, `gh secret`·`gh variable` 쓰기, 마지막 요약이 들어 있다.

## 만드는 순서

1. 범위를 정한다. 레포에서 먼저 찾는다: `.env*`, `README`, `docker-compose*`, `.github/workflows/*`(`secrets.*`·`vars.*`마다 마법사가 만들어야 할 값이다), 운영 배포 절의 스크립트. 단계마다 값을 어디서 얻고(화면 경로), 어디에 쓰고(`.env`, GitHub 비밀값, 둘 다, 없음), 비밀인지 정한다.
2. 단계마다 낯선 사람이 따라 할 수 있는 경로를 적는다(예: "대시보드 → Developers → API keys → Reveal → 복사"). 지금 화면이나 명령을 모르면 지어내지 않는다: 문서를 확인하거나 preamble의 Orca `ask`로 lead에게 묻는다.
3. `template.sh`를 복사해 `STAGES` 표시 아래의 예시를 단계마다 `stage` 하나로 바꾸고 `TOTAL_STAGES`를 맞춘다. 표시 위의 라이브러리는 고치지 않는다. 값을 묻기 전에 URL을 열고, 비밀값은 `ask_secret`, 남길 값은 `write_env`, CI가 쓰는 값만 `set_secret`, 되돌릴 수 없는 일 앞에는 `confirm`을 둔다. 한 단계는 한 가지 일만 한다.
4. 검증한다: `bash -n <스크립트>`, 있으면 `shellcheck`. 직접 끝까지 돌리지 않는다(브라우저를 열고 사람 입력을 기다린다). 대신 1번의 값이 모두 잡히고 적힌 자리에 쓰이는지, `set_secret` 이름이 CI의 `secrets.*`와 같은지 눈으로 따라간다.

## 넘기는 자리

- 저장 위치: 한 번 쓰고 버릴 것은 `.fullops/tasks/<KEY>/qa/raw/`, 다시 쓸 설치 경로면 레포의 커밋되는 위치(예: `scripts/`)다. 비밀값을 스크립트에 적지 않는다.
- worker는 스크립트 경로와 `sha256`, 실행 방법(`bash <경로>`)을 완료 보고에 적는다. 운영 배포 스크립트도 같다(`task new --deploy`가 붙이는 절).
- lead는 `PLANS.md` 행을 `대기(사람: <무엇> — bash <경로>)`로 두고, 항상 사람 승인인 일은 결정 기록으로 실행을 맡긴다. 사람이 끝냈다고 알리면 행을 다음 상태로 옮긴다.
