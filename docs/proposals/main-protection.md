# main 보호 규칙: 설계와 적용 명령 (2026-12-24)

- 상태: 설계만. 깃허브 설정과 워크플로는 바꾸지 않았다. 적용은 lead가 확인하고 한다.
- 원천: 2026-12-24 레포 주인 결정 "main 보호와 꾸민 입력 막기". 설계 7.5절 T-22는 이 PC의 도구 호출만 본다. 이 문서는 원격 쪽이다.
- 범위: `tourbut/fullops`의 `main` 하나. dev, 역할 브랜치, 태그, 다른 레포에는 영향이 없다.

## 1. 거는 규칙

레포 ruleset 하나를 `refs/heads/main`에만 건다.

| 규칙 | 뜻 |
|---|---|
| `deletion` | main을 지우지 못한다 |
| `non_fast_forward` | 강제 push를 하지 못한다 |
| `pull_request`(승인 0명) | PR을 거쳐야 한다. 혼자 쓰는 레포라 다른 사람의 승인은 요구하지 않는다 |
| `required_status_checks`(`gate`) | CI가 통과해야 한다. `gate`는 GitHub Actions(앱 15368)가 낸 것만 센다 |

예외(`bypass_actors`)는 `DeployKey`뿐이다. 관리자 계정은 넣지 않는다: 에이전트가 그 계정으로 일한다.

지금 레포에는 ruleset도 deploy key도 environment도 없다(2026-12-24 조회).

## 2. 릴리스가 멈추지 않게 하는 법

`release.yml`의 `dist` 잡은 `GITHUB_TOKEN`으로 배포본을 main에 바로 push한다. 1절의 규칙을 그대로 걸면 이 push가 거절되고 릴리스가 멈춘다.

**`GITHUB_TOKEN`만 예외로 둘 수 있는가.** 확인하지 못했고, 안 되는 것으로 본다.

- 공식 REST 문서의 `actor_type`은 `Integration`, `OrganizationAdmin`, `RepositoryRole`, `Team`, `DeployKey`, `User`다. `github-actions[bot]`을 예외로 두는 법은 적혀 있지 않다.
- 깃허브 커뮤니티의 요청([#13836](https://github.com/orgs/community/discussions/13836))이 열려 있고, 같은 질문([#25305](https://github.com/orgs/community/discussions/25305))의 답도 안 된다는 쪽이다.
- `Integration`에 15368을 넣는 것은 시험하지 않았다. 된다 해도 쓰지 않는다: 어느 브랜치의 워크플로든 `contents: write`만 받으면 main에 push하게 된다.

**`DeployKey`는 된다.** REST 문서가 `actor_type: "DeployKey"`, `actor_id: null`, `bypass_mode: "always"`를 적는다. 개인 레포에서 안 된다는 제한은 `OrganizationAdmin`에만 있다.

| 안 | 바꿀 것 | 드는 품 | 판단 |
|---|---|---|---|
| A. 쓰기 deploy key | `release.yml` 마흔 줄 안팎(push를 다른 잡으로 뗀다), `ci.yml` 스무 줄 안팎, 키와 environment 하나 | PR 하나, `dry_run` 한 번, 2단계 앞의 예행 한 번 | **추천**. 배포본을 main에 두는 지금 방식이 그대로다 |
| B. 전용 GitHub App | 앱을 만들어 설치하고 토큰을 받는 단계 | A에 앱 관리와 개인 키 보관이 더 든다 | 앱이 이미 있을 때만 |
| C. 배포본도 PR로 | 릴리스를 PR 만들기와 병합 뒤 태그로 나눈다 | 워크플로를 둘로 쪼갠다. `GITHUB_TOKEN`이 만든 PR에서는 CI가 저절로 돌지 않아 결국 다른 토큰이 든다 | 접음 |
| D. 배포본을 다른 브랜치나 태그에 | 마켓플레이스 카탈로그와 `npx github:` 설치 경로가 main을 읽지 않게 바꾼다 | 이미 설치한 사용자의 갱신 경로까지 바뀐다 | 접음 |

## 3. 먼저 병합할 워크플로 변경(2단계의 앞 조건)

`test (…)` 이름을 필수로 걸 수 없다. 배포본만 바뀐 PR에서는 시험이 통째로 건너뛰어 그 이름의 체크가 생기지 않고, 문서만 바뀐 PR에서는 Windows 이름이 없다. 그런 PR은 영영 병합되지 않는다. 늘 도는 `gate` 하나를 둔다.

`.github/workflows/ci.yml`:

```yaml
  gate:
    # main 보호 규칙이 보는 하나의 체크. 범위 때문에 건너뛴 잡은 통과로 본다
    needs: [changes, test, dist]
    if: always()
    runs-on: ubuntu-latest
    steps:
      - env:
          CHANGES: ${{ needs.changes.result }}
          RESULTS: "${{ needs.test.result }} ${{ needs.dist.result }}"
          TESTED: ${{ needs.changes.outputs.tested }}
        run: |
          echo "$CHANGES / $RESULTS / $TESTED"
          [ "$CHANGES" = success ] || exit 1
          case "$RESULTS" in
            "success success"|"success skipped"|"skipped success") ;;
            "skipped skipped") [ "$TESTED" = true ] ;;
            *) exit 1 ;;
          esac
```

같은 파일의 `release` 잡(`uses: ./.github/workflows/release.yml`)에 더한다. 넘기지 않으면 키가 오류 없이 빈 글이 된다.

```yaml
    secrets:
      RELEASE_DEPLOY_KEY: ${{ secrets.RELEASE_DEPLOY_KEY }}
```

`.github/workflows/release.yml`. 키를 쓰는 push를 잡 하나로 뗀다. `dist` 잡은 npm 패키지와 받은 프로그램을 돌리므로 같은 러너에 키를 두지 않는다.

```yaml
on:
  workflow_call:
    inputs: # 지금 그대로
    secrets:
      RELEASE_DEPLOY_KEY:
        required: false # 비었으면 push 단계가 멈춘다

  # dist 잡: `permissions`의 `contents`를 `read`로 줄이고, 마지막 단계(`main 커밋과 태그와 GitHub Release`)를 떼고 만든 것을 넘긴다. tar가 실행 비트를 지킨다
      - name: 배포본 묶기
        if: ${{ !inputs.dry_run }}
        run: tar cf "$RUNNER_TEMP/dist.tar" dist/native/fullops .claude-plugin/marketplace.json .agents/plugins/marketplace.json orca-catalog.json
      - uses: actions/upload-artifact@v4
        if: ${{ !inputs.dry_run }}
        with:
          name: release-dist
          path: ${{ runner.temp }}/dist.tar
          if-no-files-found: error

  push:
    needs: dist
    if: ${{ !inputs.dry_run }}
    environment: release # main에서 도는 이 잡만 키를 받는다
    runs-on: ubuntu-latest
    permissions:
      contents: write
    env:
      VERSION: ${{ inputs.version }}
    steps:
      - uses: actions/checkout@v4
      - uses: actions/download-artifact@v4
        with:
          name: release-dist
          path: ${{ runner.temp }}
      - run: rm -rf dist/native/fullops && tar xf "$RUNNER_TEMP/dist.tar"
      - name: main 커밋과 태그와 GitHub Release
        env:
          GH_TOKEN: ${{ github.token }}
          DEPLOY_KEY: ${{ secrets.RELEASE_DEPLOY_KEY }}
        run: | # 지금의 글에서 아래만 바꾼다
```

```bash
# 맨 앞에 더한다
[ -n "$DEPLOY_KEY" ] || { echo "RELEASE_DEPLOY_KEY가 비어 있다"; exit 1; }
key="$RUNNER_TEMP/release_key"
trap 'rm -f "$key"' EXIT
(umask 077; printf '%s\n' "$DEPLOY_KEY" > "$key")
gh api meta --jq '.ssh_keys[]|"github.com \(.)"' > "$RUNNER_TEMP/known_hosts"
export GIT_SSH_COMMAND="ssh -i $key -o IdentitiesOnly=yes -o UserKnownHostsFile=$RUNNER_TEMP/known_hosts"
# 커밋과 push 줄을 바꾼다. [skip ci]는 제목이 아니라 본문에 둔다
git diff --cached --quiet || git commit -q -m "릴리스: fullops $VERSION 배포본과 카탈로그" -m "[skip ci]"
git push "git@github.com:$GITHUB_REPOSITORY.git" HEAD:main && break
```

`[skip ci]`가 필요한 까닭: `GITHUB_TOKEN`의 push는 워크플로를 깨우지 않지만 deploy key의 push는 깨운다. 그 실행은 태그가 생기기 전에 "태그 없는 판"으로 읽어 릴리스를 한 번 더 부를 수 있다.

## 4. 적용

순서: 4.1 → 4.2 → 4.3 → 3절의 PR 병합 → 4.4. 3절을 4.2보다 먼저 병합하면 깃허브가 브랜치 정책이 없는 `release` environment를 스스로 만들고, 키가 없어 다음 릴리스가 멈춘다. 4.2와 4.3은 같은 터미널에서 잇달아 하고 키 파일은 거기서 지운다. 4.4는 `$dir/rules.json`만 쓴다.

### 4.1 1단계: 지금 걸어도 되는 것

강제 push와 삭제만 막는다. 릴리스의 push는 빨리 감기라 그대로 통과한다. 3절을 병합하지 않아도 된다.

```bash
gh api -X POST repos/tourbut/fullops/rulesets --input - <<'JSON'
{ "name": "main-protection", "target": "branch", "enforcement": "active",
  "bypass_actors": [],
  "conditions": { "ref_name": { "include": ["refs/heads/main"], "exclude": [] } },
  "rules": [ { "type": "deletion" }, { "type": "non_fast_forward" } ] }
JSON
```

### 4.2 키와 environment (주인이 자기 터미널에서)

키 값은 에이전트의 대화나 파일에 남기지 않는다. environment의 브랜치 정책이 main 밖의 워크플로가 키를 읽지 못하게 한다. 레포 비밀(`--env` 없음)로 두면 아무 브랜치의 워크플로나 읽는다.

```bash
dir=$(mktemp -d) && ssh-keygen -q -t ed25519 -N '' -C fullops-release -f "$dir/key"
gh repo deploy-key add "$dir/key.pub" -R tourbut/fullops --title release --allow-write
gh api -X PUT repos/tourbut/fullops/environments/release --input - <<'JSON'
{ "deployment_branch_policy": { "protected_branches": false, "custom_branch_policies": true } }
JSON
gh api -X POST repos/tourbut/fullops/environments/release/deployment-branch-policies -f name=main
gh secret set RELEASE_DEPLOY_KEY -R tourbut/fullops --env release < "$dir/key"
```

키 파일은 4.3의 예행에 쓰고 곧바로 지운다.

### 4.3 예행: 같은 규칙을 버리는 브랜치에

main에서 처음 확인하지 않는다. 막지 못하면 확인하려던 커밋이 main에 들어간다.

```bash
cat > "$dir/rules.json" <<'JSON'
{ "name": "main-protection", "target": "branch", "enforcement": "active",
  "bypass_actors": [ { "actor_id": null, "actor_type": "DeployKey", "bypass_mode": "always" } ],
  "conditions": { "ref_name": { "include": ["refs/heads/main"], "exclude": [] } },
  "rules": [
    { "type": "deletion" },
    { "type": "non_fast_forward" },
    { "type": "pull_request", "parameters": {
        "required_approving_review_count": 0, "dismiss_stale_reviews_on_push": false,
        "require_code_owner_review": false, "require_last_push_approval": false,
        "required_review_thread_resolution": false } },
    { "type": "required_status_checks", "parameters": {
        "strict_required_status_checks_policy": false,
        "required_status_checks": [ { "context": "gate", "integration_id": 15368 } ] } } ] }
JSON
git fetch -q origin main
git push origin origin/main:refs/heads/ruleset-rehearsal
sed 's#refs/heads/main#refs/heads/ruleset-rehearsal#; s#"main-protection"#"rehearsal"#' "$dir/rules.json" |
  gh api -X POST repos/tourbut/fullops/rulesets --input - --jq .id    # 예행 ruleset의 ID
c=$(git commit-tree 'origin/main^{tree}' -p origin/main -m rehearsal)

git push origin "$c:refs/heads/ruleset-rehearsal"                     # 거절(GH013)이어야 한다
GIT_SSH_COMMAND="ssh -i $dir/key -o IdentitiesOnly=yes" \
  git push git@github.com:tourbut/fullops.git "$c:refs/heads/ruleset-rehearsal"   # 통과여야 한다

gh api -X DELETE repos/tourbut/fullops/rulesets/<예행 ID>
git push origin --delete ruleset-rehearsal
rm -f "$dir/key" "$dir/key.pub"
```

둘 가운데 하나라도 다르면 4.4로 가지 않는다.

### 4.4 2단계: 전체 규칙

앞 조건: 3절의 PR이 main에 병합됐고 그 PR에 `gate`가 통과로 보였다. 릴리스가 돌고 있지 않다.

```bash
# 터미널을 닫아 `$dir`이 없으면 4.3의 `rules.json` 만들기를 다시 한다
id=$(gh api repos/tourbut/fullops/rulesets --jq '.[]|select(.name=="main-protection").id')
gh api -X PUT "repos/tourbut/fullops/rulesets/$id" --input "$dir/rules.json"
rm -rf "$dir"
```

이때 열려 있던 PR은 main을 한 번 합쳐야 `gate`가 생긴다.

## 5. 적용 뒤 확인

| 볼 것 | 명령 | 기대 |
|---|---|---|
| 규칙이 걸렸다 | `gh api repos/tourbut/fullops/rules/branches/main --jq '.[].type'` | 네 가지 |
| 관리자도 예외가 아니다 | `gh api repos/tourbut/fullops/rulesets/<ID> --jq .current_user_can_bypass` | `never` |
| 다른 브랜치는 그대로다 | `gh api repos/tourbut/fullops/rules/branches/dev --jq length` | `0` |
| 직접 push 거절 | 4.3의 예행 | `GH013` |
| PR 병합 통과 | 다음 보통 PR을 `gh pr merge` | `gate`가 통과하면 병합된다 |
| 릴리스 push 통과 | 4.3의 deploy key push, 그리고 다음 릴리스의 `push` 잡 | main 끝에 `릴리스: …` 커밋과 태그가 있다. 그 커밋으로 CI가 다시 돌지 않는다 |

릴리스 push는 다음 릴리스에서야 끝까지 확인된다. 그때 push가 거절되면 태그도 Release도 생기지 않는다(만드는 순서가 push 뒤다). 6절로 되돌리고 `gh workflow run release.yml -f version=<판>`으로 다시 돌린다.

## 6. 되돌리기

```bash
id=$(gh api repos/tourbut/fullops/rulesets --jq '.[]|select(.name=="main-protection").id')
# 잠깐 끄기. 다시 켤 때는 disabled를 active로 바꿔 부른다. 규칙을 빠뜨리지 않게 전체를 보낸다
gh api "repos/tourbut/fullops/rulesets/$id" --jq '{name,target,enforcement:"disabled",bypass_actors,conditions,rules}' |
  gh api -X PUT "repos/tourbut/fullops/rulesets/$id" --input - --jq .enforcement
# 없애기
gh api -X DELETE "repos/tourbut/fullops/rulesets/$id"
```

키까지 거둘 때는 `gh repo deploy-key list -R tourbut/fullops`에서 ID를 보고 `gh repo deploy-key delete <ID> -R tourbut/fullops`, `gh secret delete RELEASE_DEPLOY_KEY -R tourbut/fullops --env release`를 한다. 3절의 워크플로는 남겨 두면 키가 없어 릴리스가 실패하므로 함께 되돌린다.

급히 고칠 때도 PR과 `gate`를 거친다. 규칙을 끄는 것은 주인이 정한다.

## 7. 남는 길과 영향

- 관리자 계정은 ruleset을 끄거나 deploy key를 더할 수 있다. 에이전트가 그 계정으로 일하는 한 원격만으로는 막지 못한다. 이 레포에 `[approval]`을 켤 때 `deploy = ["gh api -X rulesets", "gh api -X rulesets/*", "gh api --method rulesets", "gh api --method rulesets/*", "gh repo deploy-key add", "gh secret set"]`을 함께 적으면 T-21이 사람 승인을 요구한다(조회는 막지 않는다). 이 목록이 놓치는 것: 옵션을 뒤에 적은 꼴, `-XDELETE`와 `--method=DELETE`, `gh api …/keys`로 더한 키, environment의 브랜치 정책 바꾸기.
- PR은 자기 워크플로를 고칠 수 있어 `gate`를 늘 통과로 바꿀 수 있다. 리뷰와 병합 전 diff로 본다.
- `fullops merge`는 기준 브랜치에 바로 push한다. 이 레포는 기준이 main인 병합을 PR로 하므로 지금은 걸리지 않는다. 기준이 main인 checkout에서 `fullops merge`를 쓰면 push가 거절되고 완료 보고는 통합 대기로 남는다.

## 근거 문서

- ruleset REST: <https://docs.github.com/en/rest/repos/rules>
- ruleset 만들기와 예외: <https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository>
- `GITHUB_TOKEN`의 push가 워크플로를 깨우지 않음: <https://docs.github.com/en/actions/concepts/security/github_token>
- `[skip ci]`: <https://docs.github.com/en/actions/how-tos/manage-workflow-runs/skip-workflow-runs>
- 재사용 워크플로의 environment 비밀: <https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows>
- deploy key: <https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys>
