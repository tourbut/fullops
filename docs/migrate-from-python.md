# Python판(fullops-squad 1.24.0)에서 Rust판으로 옮기기

Python판 플러그인([Fullops-Squad-plugin](https://github.com/tourbut/Fullops-Squad-plugin), 레포 폴더 `.fullops-squad/`)을 쓰던 레포를 Rust판(`fullops`, 레포 폴더 `.fullops/`)으로 옮기는 순서다. 옮기는 명령은 코드에 있다: `fullops migrate --from-python`. 아래는 그 명령을 쓰는 사용자 순서이고, 명령이 하는 일의 정본은 [design.md](design.md) 13절, PC 정리의 정본은 [install-and-retire.md](install-and-retire.md) 3절이다.

## 0. 먼저 알아 둘 것

- 두 판은 한 PC에 함께 있어도 된다. 플러그인 이름(`fullops` / `fullops-squad`)과 활성 표식(`.fullops/fullops.toml` / `.fullops-squad/fullops.json`)이 달라, 각 hook은 자기 표식이 있는 레포에서만 동작한다. 그래서 **전환 단위는 레포**다. 한 레포씩 옮기고, 옛 플러그인은 모든 레포를 옮긴 뒤에 지운다.
- 전환은 Python판의 상태를 지우지 않는다. 옛 상태 폴더는 복사해 두고 원본도 남긴다. 되돌릴 수 있다(5절).
- 전환은 커밋 둘을 만들지만 push하지 않는다. push는 사람이 보고서와 커밋을 보고 한다.

## 1. 설치(PC마다 한 번)

```
npx --yes github:tourbut/fullops install          # 호스트를 고르려면 --hosts claude,codex,grok,agy
npx --yes github:tourbut/fullops check            # 빠진 것만 본다
```

- 새 플러그인 `fullops`와 의존 플러그인·스킬이 호스트에 설치되고, 실행본이 `~/.fullops/bin/`에 놓인다. 옛 플러그인 `fullops-squad`는 건드리지 않는다.
- Codex는 `/hooks`에서 새 hook을 한 번 신뢰한다. grok은 레포 폴더를 신뢰한다(`/hooks-trust`).
- `--repo <레포>`를 붙여도 Python판 레포는 고치지 않는다. 전환 미리 보기 명령만 안내한다.
- 설치 확인: `fullops doctor`. '실행본'·'호스트'·'의존' 행에 알림이 없어야 한다. Python판 레포에서는 '레포' 행이 활성 레포가 아니라고 나오고, 'Python판 잔재' 행이 옛 판이 남아 있다고 알린다. 둘 다 이 단계에서는 정상이다.

## 2. 전환 준비(레포마다)

과제 경계에서 한다. 아래 전제가 하나라도 어긋나면 `migrate`가 `FullOps[migrate]`(종료 코드 2)로 거절하고 남은 것을 모두 알린다.

1. 모든 역할 인박스(`.fullops-squad/handovers/to_<역할>.md`)를 비운다.
2. Python판 통합 대기를 정리한다(옛 판의 `integration.py settle`). hold는 남아 있어도 된다. 새 판으로 가져온다.
3. 이슈 자동 모드를 끄고, 점유·답변 대기 잡이 없게 한다.
4. **기준 브랜치를 체크아웃한 lead 체크아웃**에서, 작업 트리가 깨끗한 상태로 한다. `migrate`는 자기가 도는 작업 트리만 본다. 역할 워크트리(`git worktree list`)에 커밋하지 않은 변경이 없는지는 사람이 본다.
5. `.fullops-squad/fullops.json`의 `plugin_version`이 `1.24.0`이어야 한다. 더 낮으면 먼저 Python판을 1.24.0으로 올린다.

## 3. 미리 보기와 전환

```
fullops migrate --from-python --dry-run     # 아무것도 쓰지 않는다
fullops migrate --from-python               # 전환과 자리 옮김
```

미리 보기 보고서에서 다음을 정리한 뒤 실행한다: 읽지 못한 설정 줄, 컴파일되지 않는 `lint.json` 정규식 규칙, `PLANS.md` 문법 오류, 사람이 고친 템플릿에 남은 `python3`·`<이름>.py` 줄(파일과 줄 번호가 나온다. 손으로 고친다).

실행하면 이렇게 된다.

| 무엇 | 어떻게 되나 |
|---|---|
| 설정 `fullops.json`, `orca-agents.md`의 라우팅 줄과 모델 후보 | 새 설정 `fullops.toml`로 옮긴다. 옮긴 값과 채운 기본값이 보고서에 나온다. 옛 `fullops.json`은 `fullops.json.py-1.24.0`으로 이름이 바뀐다 |
| `PLANS.md`, `handovers/logs/`, 규칙·산출물 문서, `lint/lint.json`, `review/rule.json` | 내용은 그대로 쓴다. 자리는 아래 자리 옮김에서 바뀐다 |
| 템플릿(1.24.0 기본 글) | 기본 글 그대로면 새 템플릿으로 바꾸고 front matter는 남긴다. 사람이 고친 글은 두고 보고서에 낸다 |
| `AGENTS.md`·`CLAUDE.md`·`GEMINI.md`의 관리 블록 | `<!-- fullops-squad:start/end -->`를 `<!-- fullops:start/end -->`로 바꾼다. 블록 밖은 그대로다 |
| 빈 인박스 파일(0바이트) | 지운다(되돌리기가 다시 만든다) |
| Python판 상태 폴더 5개(`<git-common-dir>/fullops-flow` 등) | `<git-common-dir>/fullops/py-backup/`에 복사한다. 원본은 남는다. 열린 결정과 hold는 새 상태 `state.json`으로, 끝난 선행 과제는 `archive.jsonl`로 가져온다 |
| 가져오지 않는 것 | 닫힌 결정, 흐름 노드, 사람 턴 기록(지표는 전환 시점부터 다시 센다), 옛 탐색 기록·색인(새 판이 처음 실행 때 새로 만든다) |
| 옛 리뷰·QA 폴더, `board/` 등 이력 | 읽기 전용 이력으로 `.fullops/archive/` 아래로 옮긴다. 옛 탐색 기록(`docs/evaluations/jev/`)은 추적에서 빼고 파일은 `.fullops/local/legacy/`에 둔다 |

끝에 커밋 둘이 생긴다.

1. `fullops: Python판에서 전환`: 위 변경을 옛 자리 `.fullops-squad/`에서 한 커밋
2. `fullops: .fullops 자리로 옮김`: 레포 폴더를 `.fullops/`로 옮긴 커밋(옮기는 표는 [design.md](design.md) 13.6절). 추적되지 않던 `.env*`·`local/`은 같은 이름으로, 그 밖의 무시되던 파일은 `.fullops/local/legacy/`로 간다

중간에 실패하면 쓴 것을 기록대로 되돌리고 원래 오류로 끝난다. 2번만 실패하면 전환은 끝난 채 옛 자리에 남는다. 원인을 고친 뒤 `fullops migrate --layout`이 잇는다.

## 4. push와 확인

1. `git status`, 보고서, 두 커밋을 보고 push한다.
2. 역할 워크트리를 맞춘다: `fullops sync`(또는 다음 `merge`의 동기화). 표식은 브랜치마다 있으므로 각 워크트리의 브랜치가 두 커밋을 받아야 그 워크트리도 새 판으로 넘어온다.
3. 호스트 세션을 새로 연다.
4. 확인한다.
   - `fullops doctor`: '레포' 행이 이 레포를 활성 레포로 보고 알림이 없다. 'Python판 잔재' 행은 PC에 옛 플러그인이 남아 있다는 알림이다(6절 전까지 정상).
   - `fullops upgrade`: 필수 적용 검사가 모두 통과한다(레포를 고치지 않는다).
   - 과제 하나를 끝까지 돌린 뒤 `fullops why`로 hook 판정을 본다.
   - `.fullops/fullops.toml`과 `.fullops/fullops.json.py-1.24.0`이 있고 `.fullops-squad/`가 없다.

플러그인·hook 교체는 따로 하지 않는다. 1절의 설치가 새 hook을 등록했고, 옛 hook은 표식(`fullops.json`)이 사라진 이 레포에서 빈 판정만 낸다.

## 5. 되돌리기

옛 플러그인을 지우지 않았으므로 되돌리면 Python판이 바로 돈다. 전환을 실행한 그 클론에서 한다.

```
git revert <`fullops: .fullops 자리로 옮김` 커밋>
# .fullops/에 남은 추적되지 않는 .env*·local/을 .fullops-squad/로 손으로 옮긴다
fullops migrate --rollback
git commit ...                               # 되돌린 결과를 사람이 커밋한다
```

- 전제: 인박스가 비어 있고 통합 대기가 없다(아니면 거절한다. `fullops merge`나 `fullops hold`로 먼저 정리한다).
- `fullops.toml`은 `fullops.toml.rolled-back`으로 남고, `fullops.json`이 돌아온다. 전환 뒤 새 판에서 생긴 열린 결정과 hold가 화면에 나오며, 사람이 옛 판의 `decision.py add`·`integration.py hold`로 옮긴다.
- 되돌리기 기록 `migrate.json`은 git 공통 폴더(`<git-common-dir>/fullops/py-backup/`)에만 있다. 다른 클론·PC에서는 표식만 되돌리므로, 그때는 전환 커밋도 `git revert`한다.

## 6. 정리(전환 2주 뒤, 승인받아)

레포 쪽:

```
fullops migrate --finalize            # 계획만 낸다
fullops migrate --finalize --apply    # 옮긴다(지우지 않는다)
```

Git 공통 폴더의 Python판 흔적(옛 상태 폴더 5개, `fullops-snapshots/`, 작업 트리별 `fullops-gate/`·`fullops-search/` 등, 맨 마지막에 `py-backup/`)을 `<git-common-dir>/fullops/py-retired/<시각>/`로 옮긴다. 14일 전에는 거절한다. 어느 워크트리에 `fullops.json`이 남아 있어도 거절한다. 정리 뒤에는 되돌리기 기록이 없어 `--rollback`이 표식만 되돌린다. `.fullops/fullops.json.py-1.24.0`은 `git rm`을 안내만 하며, 커밋은 사람이 한다.

PC 쪽(이 PC의 모든 레포와 워크트리를 옮긴 뒤):

```
fullops install --retire-python --repos <레포,…>            # 계획만 낸다
fullops install --retire-python --repos <레포,…> --apply    # 옛 플러그인·런타임을 ~/.fullops/py-retired/<시각>/로 옮긴다
fullops install --retire-python --restore <시각> --apply    # 되돌린다
```

공용 스킬과 ponytail·mattpocock-skills·pstack 같은 의존 플러그인은 새 판도 쓰므로 지우지 않는다. 호스트별 전제와 확인 명령은 [install-and-retire.md](install-and-retire.md) 3절 2단계에 있다.

## 2.0.x에서 쓰던 레포

이미 Rust판으로 전환했지만 레포 폴더가 아직 `.fullops-squad/`(`fullops.toml`이 그 안에 있다)인 레포는 hook과 명령이 돌지 않고 옮기라는 안내만 낸다. lead 체크아웃에서 `fullops migrate --layout --dry-run`을 본 뒤 `fullops migrate --layout`을 실행한다(커밋 하나). 2.1.x까지의 레포는 모델 후보를 `fullops migrate --models`로 `fullops.toml`의 `[models]`에 옮긴다.
