# 화면을 직접 열어 볼 브라우저

에이전트가 화면을 열어 보고, 눌러 보고, 찍는 확인에만 쓴다. 레포의 E2E 시험, `measure.mjs`, `render.mjs`는 전처럼 Playwright로 돈다.

## 고르기

1. 사용자가 이번 일에 쓸 브라우저를 말했으면 그것을 쓴다.
2. `.fullops/fullops.toml`의 `[test] browser`가 있으면 그것을 쓴다. 다른 스킬이 자기 브라우저를 먼저 쓰라고 해도 이 값이 이긴다. 쓸 수 없으면 다른 것으로 바꾸지 않는다. 그 확인을 미실행으로 적고, 무엇이 없는지 알린다.
3. 값이 없으면 `orca`다. 환경 변수 `ORCA_AGENT_SESSION_ID`와 `ORCA_TERMINAL_HANDLE`이 둘 다 없거나 `orca` 명령이 없으면 `chrome`을 쓰고, 그렇게 했다고 한 줄로 알린다.

없는 브라우저를 설치하지 않는다.

## 여는 법

명령은 판마다 바뀐다. 외워 쓰지 말고 고른 도구의 안내를 먼저 읽는다.

| 값 | 브라우저 | 안내를 읽는 법 |
|---|---|---|
| `orca` | Orca 내장 브라우저 | `orca skills get orca-cli`를 실행하고, 그 글이 알려 주는 `browser` 페이지를 연다 |
| `ego` | ego lite | `ego-browser skill` |
| `chrome` | 설치된 Chrome | Claude Code에 Chrome 확장이 연결돼 있으면 `claude-in-chrome` 스킬. 아니면 아래의 headless 실행 |

Chrome을 headless로 띄우면 화면과 DOM만 본다. 눌러 보는 확인은 하지 못하므로 미실행으로 적는다. 사용자의 프로필과 섞이지 않게 빈 임시 폴더를 준다.

```
<Chrome 실행 파일> --headless --user-data-dir=<빈 임시 폴더> --screenshot=<그림의 절대 경로> <URL>
<Chrome 실행 파일> --headless --user-data-dir=<빈 임시 폴더> --dump-dom <URL>
```

## 지킬 것

- 내가 연 탭만 쓰고, 끝나면 닫는다. 사용자가 열어 둔 탭은 건드리지 않는다.
- 로그인, 글 보내기, 결제는 사용자가 시킨 것만 한다.
- 완료 보고에 어느 브라우저로 보았는지 적는다.
