//! RSI 범위 검사와 병합 게이트, 자동승인 모드의 대행.

use super::*;

// ---- 범위·누출·복잡도 검사 ----

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Check {
    pub(super) sha: String,
    pub(super) base: String,
    pub(super) violations: Vec<String>,
    /// 규칙·지침 문서의 줄 순증(더한 줄 - 지운 줄).
    pub(super) guide_net: i64,
    /// 이 SHA의 위반을 사람이 결정 카드로 승인했다.
    pub(super) waived: bool,
    /// 앞 SHA의 면제를 이어 받았으면 원래 결정 ID와 원래(면제한) SHA.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) carried: Option<Carried>,
}

impl Check {
    /// 병합·채택을 막는 위반 수.
    pub(super) fn blocking(&self) -> usize {
        match self.waived {
            true => 0,
            false => self.violations.len(),
        }
    }

    /// 레저에 이 (SHA, 기준)의 `check` 줄이 이미 있다.
    pub(super) fn recorded(&self, item: &Item) -> bool {
        item.checked.as_ref() == Some(&(self.sha.clone(), self.base.clone()))
    }
}

/// 결정에 답한 쪽: `--by`의 사람, 없으면 답이 들어온 길(`via`). 리뷰 면제 기록과 같은 규칙이다.
pub(super) fn approver(d: &fullops_core::model::Decision) -> Option<String> {
    d.decided_by
        .clone()
        .filter(|by| !by.trim().is_empty())
        .or_else(|| d.via.map(|via| via.to_string()))
}

/// 기존 시험 파일에 새 최상위 항목(시험 함수·모듈)만 더했는가: 지운 줄이 없고, 더한 덩어리마다
/// 첫 줄이 들여쓰기 없이 닫는 괄호가 아닌 것으로 시작하며 괄호 짝이 맞는다. 기존 함수 본문에 넣은 줄은
/// 들여쓰기로 시작하므로 여기서 걸러져 계속 위반이다(단정을 약하게 만들 수 있다).
/// shortcut: `-U0` diff라 앞뒤 문맥 없이 더한 줄만 본다, 오판이 나오면 문맥 있는 diff로 함수 경계를 본다
pub(super) fn adds_top_level_only(diff: &str, path: &str) -> bool {
    let (mut mine, mut hunks, mut cur) = (false, Vec::<Vec<&str>>::new(), None::<Vec<&str>>);
    for line in diff.lines() {
        if let Some(p) = line.strip_prefix("+++ ") {
            hunks.extend(cur.take());
            mine = p.strip_prefix("b/") == Some(path);
            continue;
        }
        if !mine || line.starts_with("--- ") {
            continue;
        }
        if line.starts_with("@@") {
            hunks.extend(cur.replace(Vec::new()));
        } else if line.starts_with('-') {
            return false;
        } else if let Some(added) = line.strip_prefix('+') {
            cur.get_or_insert_with(Vec::new).push(added);
        }
    }
    hunks.extend(cur);
    let whole = |lines: &Vec<&str>| {
        let first = lines.iter().find(|l| !l.trim().is_empty());
        let depth = |open: char, close: char| {
            lines.iter().flat_map(|l| l.chars()).fold(0i64, |d, c| {
                d + i64::from(c == open) - i64::from(c == close)
            })
        };
        first
            .is_some_and(|f| !f.starts_with(char::is_whitespace) && !f.starts_with(['}', ')', ']']))
            && depth('{', '}') == 0
            && depth('(', ')') == 0
            && depth('[', ']') == 0
    };
    !hunks.is_empty() && hunks.iter().all(whole)
}

/// 바뀐 경로와 지침에 더한 줄을 본다. `keys`는 레포가 아는 과제 키(한 사례에 맞춘 글을 가린다).
pub(super) fn violations(
    changes: &[(char, String)],
    diff: &str,
    keys: &BTreeSet<String>,
) -> (Vec<String>, i64) {
    let own = |set: &[&str]| globs(&set.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let (protected, tests, guides) = (own(PROTECTED), own(TESTS), own(GUIDES));
    let mut out = Vec::new();
    for (status, path) in changes {
        if protected.is_match(path) {
            out.push(format!("보호 경로 변경: {path}(사람 승인 필요)"));
        } else if tests.is_match(path)
            && *status != 'A'
            && !(*status == 'M' && adds_top_level_only(diff, path))
        {
            out.push(format!(
                "기존 시험 변경({status}): {path}(시험은 더하기만 한다)"
            ));
        }
    }
    // 이슈·PR 번호(`이슈 #N`, `issues/N`, 맨 `#N`), 12자 넘는 커밋 SHA, Orca 실행 ID
    let issue = fancy_regex::Regex::new(
        r"(?i)(이슈|\b(issues?|pr|pull))\s*[#/]\s*\d+|(?<![\w&#(/])#\d+\b(?![0-9a-f])|\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{12,40}\b|\b(task|ctx|req)_[0-9a-f]{8,}\b",
    )
    .expect("정규식");
    let test_mark =
        fancy_regex::Regex::new(r"#\[(cfg\(|\w+::)?test|\bdef test_|@Test\b").expect("정규식");
    let (mut net, mut file) = (0i64, None::<String>);
    // 파일별로 지운 시험 표지 - 더한 시험 표지(소스 안 인라인 시험)
    let mut tests_cut: BTreeMap<String, i64> = BTreeMap::new();
    // shortcut: 본문 줄이 `+++ `로 시작하면 머리로 읽는다. 지침 문서에는 거의 없어서 그대로 둔다
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_string);
            continue;
        }
        if line.starts_with("--- ") {
            continue;
        }
        let Some(path) = file.as_deref() else {
            continue;
        };
        let sign = match line.chars().next() {
            Some('-') => 1,
            Some('+') => -1,
            _ => continue,
        };
        if test_mark.is_match(line).unwrap_or(false) {
            *tests_cut.entry(path.to_string()).or_default() += sign;
        }
        if !guides.is_match(path) {
            continue;
        }
        net -= sign;
        if let Some(added) = line.strip_prefix('+') {
            // 문장 끝의 마침표는 낱말에서 뗀다(`KL-12.`)
            let words: BTreeSet<&str> = added
                .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map(|w| w.trim_matches('.'))
                .collect();
            if let Some(key) = keys.iter().find(|k| words.contains(k.as_str())) {
                out.push(format!(
                    "누출: {path}에 과제 키 {key}(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
            if issue.is_match(added).unwrap_or(false) {
                out.push(format!(
                    "누출: {path}에 이슈·PR 번호나 커밋·실행 ID(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
        }
    }
    for (path, _) in tests_cut.iter().filter(|(_, cut)| **cut > 0) {
        out.push(format!(
            "기존 시험 삭제: {path}의 시험 표지가 줄었다(시험은 더하기만 한다)"
        ));
    }
    if net > 0 {
        out.push(format!(
            "복잡도: 규칙·지침 {net}줄 순증(같은 양을 정리해야 채택한다)"
        ));
    }
    (out, net)
}

/// 성공했고 닫히지 않은 완료 보고가 있는가.
pub(super) fn reported(state: &State, id: &str) -> bool {
    state.completions.iter().any(|c| {
        c.key.as_ref().is_some_and(|k| k.as_str() == id)
            && c.outcome == WorkOutcome::Succeeded
            && !c.extra.contains_key("closed")
    })
}

/// 판정에 쓰는 `rsi land --sha`의 기록. 그 뒤에 완료 보고가 생겼으면 보고가 정본이다(`land`는 보고가 있으면 적지 않는다).
pub(super) fn ungated<'a>(item: &'a Item, state: &State) -> Option<&'a Landed> {
    item.landed.as_ref().filter(|_| !reported(state, &item.id))
}

/// 그 과제의 범위 검사: 완료 보고가 있으면 그 보고, 없으면 `rsi land --sha`로 적은 병합을 본다.
/// 적은 뒤에 보고가 생겼으면 적은 병합의 위반도 따로 이어 낸다(뒤의 보고로 덮이지 않고, 사람이 함께 보고 면제한다).
pub(super) fn check(
    repo: &Repo,
    config: &Config,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
) -> Option<Check> {
    if let Some(l) = ungated(item, state) {
        return check_range(repo, state, plan_keys, item, &l.base, &l.sha)
            .map(|c| carry_waiver(repo, item, c));
    }
    let mut c = check_report(repo, config, state, plan_keys, item)?;
    if let Some(l) = &item.landed {
        let past = check_range(repo, state, plan_keys, item, &l.base, &l.sha)?;
        let approved = |v: &String| item.waiver.as_ref().is_some_and(|(_, w)| w.contains(v));
        for v in past.violations {
            let v = format!("앞서 적은 병합 {}: {v}", &l.sha[..l.sha.len().min(12)]);
            c.waived &= approved(&v);
            c.violations.push(v);
        }
    }
    Some(c)
}

/// 그 과제의 가장 최근 완료 보고 SHA를 기준과 비교한다. 병합 뒤에는 리뷰 기록의 base, 없으면 `merge`가 레저에 적은 기준으로 본다. 못 보면 `None`.
pub(super) fn check_report(
    repo: &Repo,
    config: &Config,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
) -> Option<Check> {
    let id = item.id.as_str();
    let c = state
        .completions
        .iter()
        .filter(|c| c.key.as_ref().is_some_and(|k| k.as_str() == id) && c.sha.is_some())
        .max_by_key(|c| c.received_at)?;
    let sha = c.sha.as_ref()?.as_str().to_string();
    if c.direct {
        return direct_check(repo, state, plan_keys, item, c, &sha)
            .map(|c| carry_waiver(repo, item, c));
    }
    let base = match c.landed_at {
        Some(_) => review_result(repo, id, &sha).map(|r| r.base).or_else(|| {
            let (seen, base) = item.checked.as_ref()?;
            (*seen == sha).then(|| base.clone())
        })?,
        None => fork_point(repo, config, item, &sha)?,
    };
    check_range(repo, state, plan_keys, item, &base, &sha).map(|c| carry_waiver(repo, item, c))
}

/// 병합 전 과제의 비교 기준. 로컬 기본 브랜치가 원격보다 뒤처졌으면(`base_ref`) 원격 줄기를 따라 기준을 앞으로 옮긴다:
/// 로컬에 아직 없는 남의 병합을 이 과제의 변경으로 세지 않는다. 원격 ref가 없거나 로컬이 앞섰거나 갈라졌으면 로컬과의 갈림점이다.
/// 과제를 시작한 뒤의 커밋이나 과제 키가 있는 커밋은 이 과제의 것일 수 있어 건너뛰지 않는다(일부만 먼저 병합된 과제의 위반을 놓치지 않는다).
/// 시작하지 않은 과제와 줄기에서 자리를 찾지 못한 것도 로컬과의 갈림점으로 본다.
pub(super) fn fork_point(repo: &Repo, config: &Config, item: &Item, sha: &str) -> Option<String> {
    let git = GitCli::cli(repo.root.clone());
    let fork = |target: &str| Some(git.merge_base(sha, target).yes()?.to_string());
    let local_ref = format!("refs/heads/{}", config.base);
    let local = fork(&local_ref)?;
    let target = base_ref(repo, config);
    let ahead = || {
        let started = item.started_at.filter(|_| target != local_ref)?;
        let (remote, commits) = (fork(&target)?, trunk(repo, &target)?);
        let at = |sha: &str| commits.iter().position(|c| c.sha == sha);
        let skipped = commits.get(at(&remote)?..at(&local)?)?;
        let own = skipped
            .iter()
            .rposition(|c| c.time >= started || c.titled(&item.id));
        let base = skipped.get(own.map_or(0, |i| i + 1))?;
        (base.sha != sha).then(|| base.sha.clone())
    };
    Some(ahead().unwrap_or(local))
}

/// dev 직접 작업의 범위 검사. 완료 SHA가 기본 브랜치 위에 있어 merge-base는 SHA 자신이고 범위가 빈다.
/// 그 과제 첫 차수 지시서(`done`이 완료 SHA에 함께 커밋한 기록)의 `base`(`task new` 때의 기본 브랜치 끝)부터 완료 SHA까지,
/// 이 브랜치에 직접 올린 커밋(첫 부모 줄기의 병합 아닌 커밋)만 본다: 당겨 온 병합(다른 PR)은 이 과제의 변경이 아니다. 못 읽으면 검사하지 못한 것이다.
/// shortcut: 그 사이 직접 올린 다른 과제의 커밋은 함께 세고 병합 커밋 안에서만 바뀐 줄은 못 본다, 그런 오탐·누락이 실제로 보이면 과제의 커밋을 표시해 고른다
pub(super) fn direct_check(
    repo: &Repo,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    c: &Completion,
    sha: &str,
) -> Option<Check> {
    let git = GitCli::cli(repo.root.clone());
    let log = fullops_core::layout::handover_log(c.key.as_ref()?, c.role.as_ref()?, 0);
    let text = git.show_blobs(&[(sha.to_string(), log)]).yes()?.pop()??;
    let (fm, _) = parse_front_matter(&String::from_utf8_lossy(&text)).ok()?;
    // 레포의 글에서 온 값이다: 커밋 ID 꼴만 git에 넘긴다
    let base = fm
        .get("base")
        .filter(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_hexdigit()))?;
    let commits = first_parent(repo, &format!("{base}..{sha}"))?;
    let others = other_tasks(repo, &git, state, c.key.as_ref()?.as_str(), base, sha)?;
    let (mut changes, mut diff) = (Vec::<(char, String)>::new(), String::new());
    for commit in commits.iter().filter(|c| !others.contains(*c)) {
        let (now, text) = range_changes(&git, &format!("{commit}^"), commit)?;
        // 이 과제가 앞 커밋에서 더한 파일을 뒤 커밋이 고친 것은 더한 것이다(새 시험을 다듬은 것)
        let added: BTreeSet<String> = changes
            .iter()
            .filter(|(status, _)| *status == 'A')
            .map(|(_, path)| path.clone())
            .collect();
        changes.extend(now.into_iter().filter(|(_, path)| !added.contains(path)));
        diff.push_str(&text);
    }
    Some(inspect(state, plan_keys, item, base, sha, &changes, &diff))
}

/// `--first-parent --no-merges`로 본 범위의 커밋(오래된 것부터).
pub(super) fn first_parent(repo: &Repo, range: &str) -> Option<Vec<String>> {
    let argv = [
        "git",
        "rev-list",
        "--first-parent",
        "--no-merges",
        "--reverse",
        range,
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    out.ok()
        .then(|| out.stdout_text().lines().map(str::to_string).collect())
}

/// 범위 안에 완료 기록 커밋(`fullops: 완료 기록 <KEY> (<역할>)`)이 있는 다른 과제의 커밋: 그 과제 지시서의 `base`부터 그 완료 기록까지다.
/// 커밋 제목만 믿지 않는다: 그 과제의 완료 기록(state)에 같은 키, 같은 SHA(또는 rebase된 같은 패치)가 있어야 뺀다(D017).
/// dev 직접 작업은 여러 과제를 한 브랜치에 잇달아 올리므로, 그 사이에 끼어든 다른 과제의 변경을 이 과제의 변경으로 세지 않는다.
/// shortcut: 완료 기록 커밋 제목과 지시서로만 가른다(완료 기록 없이 끼어든 커밋은 이 과제로 센다), 그런 누락이 보이면 커밋 제목의 과제 키로 더 가른다
pub(super) fn other_tasks(
    repo: &Repo,
    git: &GitCli,
    state: &State,
    key: &str,
    base: &str,
    sha: &str,
) -> Option<BTreeSet<String>> {
    let argv = [
        "git",
        "log",
        "--first-parent",
        "--no-merges",
        "--format=%H%x09%s",
        &format!("{base}..{sha}"),
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    if !out.ok() {
        return None;
    }
    let mut others = BTreeSet::new();
    for line in out.stdout_text().lines() {
        let Some((commit, subject)) = line.split_once('\t') else {
            continue;
        };
        let Some((other, role)) = subject
            .strip_prefix("fullops: 완료 기록 ")
            .and_then(|rest| rest.split_once(" ("))
        else {
            continue;
        };
        let (Ok(other), Some(Ok(role))) = (
            TaskKey::new(other),
            role.strip_suffix(')').map(fullops_core::model::RoleId::new),
        ) else {
            continue;
        };
        // rebase로 SHA만 바뀐 기록도 받는다: 기록된 커밋과 같은 패치가 바로 이 커밋일 때다
        let same = |recorded: &str| {
            recorded == commit
                || (git.has_patch(commit, recorded).yes() == Some(true)
                    && git.has_patch(&format!("{commit}^"), recorded).yes() == Some(false))
        };
        let recorded = state.completions.iter().any(|c| {
            c.key.as_ref() == Some(&other) && c.sha.as_ref().is_some_and(|s| same(s.as_str()))
        });
        if other.as_str() == key || !recorded {
            continue;
        }
        let log = fullops_core::layout::handover_log(&other, &role, 0);
        let Some(Some(text)) = git
            .show_blobs(&[(commit.to_string(), log)])
            .yes()
            .and_then(|mut b| b.pop())
        else {
            continue;
        };
        let Ok((fm, _)) = parse_front_matter(&String::from_utf8_lossy(&text)) else {
            continue;
        };
        let Some(from) = fm
            .get("base")
            .filter(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_hexdigit()))
        else {
            continue;
        };
        others.extend(first_parent(repo, &format!("{from}..{commit}"))?);
    }
    Some(others)
}

/// 두 커밋 사이에 바뀐 경로와 `-U0` diff.
pub(super) fn range_changes(
    git: &GitCli,
    base: &str,
    sha: &str,
) -> Option<(Vec<(char, String)>, String)> {
    let mut changes = Vec::new();
    for n in git.name_status(base, sha).yes()? {
        // 이름을 바꿔 보호 경로를 빠져나가지 못하게 옛 경로도 삭제로 본다
        changes.extend(n.old_path.map(|old| ('D', old)));
        changes.push((n.status, n.path));
    }
    Some((changes, git.diff_u0(base, sha).yes()?))
}

pub(super) fn check_range(
    repo: &Repo,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    base: &str,
    sha: &str,
) -> Option<Check> {
    let (changes, diff) = range_changes(&GitCli::cli(repo.root.clone()), base, sha)?;
    Some(inspect(state, plan_keys, item, base, sha, &changes, &diff))
}

pub(super) fn inspect(
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    base: &str,
    sha: &str,
    changes: &[(char, String)],
    diff: &str,
) -> Check {
    let mut keys: BTreeSet<String> = state.tasks.keys().map(TaskKey::to_string).collect();
    keys.extend(plan_keys.iter().cloned());
    keys.insert(item.id.clone());
    let (violations, guide_net) = violations(changes, diff, &keys);
    Check {
        sha: sha.to_string(),
        base: base.to_string(),
        violations,
        guide_net,
        waived: item.waived.as_deref() == Some(sha),
        carried: None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Carried {
    pub(super) decision: String,
    pub(super) sha: String,
}

/// 같은 과제의 앞 SHA에 내린 면제를 이 SHA가 이어 받는다: 위반이 모두 그때 면제한 것이고,
/// 위반에 나오는 경로가 면제한 SHA와 이 SHA 사이에 바뀌지 않았을 때다. 그 경로가 달라졌으면 다시 막는다.
pub(super) fn carry_waiver(repo: &Repo, item: &Item, mut c: Check) -> Check {
    let (Some(from), Some((decision, waived))) = (item.waived.as_deref(), item.waiver.as_ref())
    else {
        return c;
    };
    if c.waived || c.violations.is_empty() || !c.violations.iter().all(|v| waived.contains(v)) {
        return c;
    }
    let Some(changed) = GitCli::cli(repo.root.clone())
        .name_status(from, &c.sha)
        .yes()
    else {
        return c;
    };
    let touched = changed
        .iter()
        .flat_map(|n| std::iter::once(&n.path).chain(n.old_path.as_ref()))
        .any(|path| c.violations.iter().any(|v| v.contains(path.as_str())));
    if !touched {
        c.waived = true;
        c.carried = Some(Carried {
            decision: decision.clone(),
            sha: from.to_string(),
        });
    }
    c
}

/// `merge`가 부른다. 레저의 RSI 과제는 범위 검사를 통과하거나 사람 승인(`rsi check --decision`)이 있어야 병합한다.
/// 레저에 없는 키는 그대로 지나간다. 검사하지 못하면 막는다.
/// 과제 선택 권한(`autonomy = agent`)이 켜져 있고 `key`가 레저의 RSI 과제인가. 병합 리뷰 판정의 `ask`를 사람 대신 리뷰 진행으로 돌린다.
pub(in crate::cmd) fn agent_task(ctx: &Ctx, key: &str) -> bool {
    let Ok(repo) = ctx.repo() else {
        return false;
    };
    let ledger = read_ledger(repo);
    ledger.broken.is_none()
        && ledger.item(key).is_some()
        && rsi_config(ctx)
            .is_ok_and(|cfg| autonomy_now(ctx, &cfg, &ledger).is_ok_and(|g| g.is_ok()))
}

/// 자동승인 모드(과제 선택 권한 `agent`)에서 lead가 아닌 세션이 lead 기록 명령(`what`)을 대신 해도 되는가.
/// lead 터미널이 닫혀 있어도 RSI 기록이 쌓이지 않게 한다. `key`가 있으면 레저의 RSI 과제여야 한다.
/// 되면 누가(호출자·세션) 어떤 근거로 했는지 레저에 `stand_in` 줄로 남긴다. 권한이 꺼져 있으면 지금처럼 lead 전용이다.
pub(in crate::cmd) fn stand_in(ctx: &Ctx, key: Option<&str>, what: &str) -> Result<bool, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let ledger = read_ledger(repo);
    let to = base_ref(repo, config);
    let granted = rsi_config(ctx).is_ok_and(|cfg| {
        may_stand_in(&cfg, &ledger, &config.base, key, |g| {
            key_touched(repo, &to, g)
        })
    });
    if !granted {
        return Ok(false);
    }
    let caller = ctx.caller()?;
    let who = match crate::cli::session_handle().or(caller.sid.map(|s| s.to_string())) {
        Some(session) => format!("{} {session}", caller.actor.label()),
        None => caller.actor.label(),
    };
    let _lock = lock(repo)?;
    append(
        repo,
        &Line {
            t: fullops_store::now(),
            ev: "stand_in".into(),
            id: key.map(str::to_string),
            note: Some(format!("{what}: {who} (근거: autonomy=agent)")),
            autonomy: Some("agent".into()),
            ..Line::default()
        },
    )?;
    Ok(true)
}

/// `stand_in`의 판단: 레저가 멀쩡하고, 키가 있으면 레저의 과제이고, 사람이 승인한 권한(`agent`)이 듣는다.
pub(super) fn may_stand_in(
    cfg: &RsiConfig,
    ledger: &Ledger,
    base: &str,
    key: Option<&str>,
    touched: impl FnOnce(&Grant) -> Option<bool>,
) -> bool {
    ledger.broken.is_none()
        && key.is_none_or(|k| ledger.item(k).is_some())
        && autonomy(cfg, ledger, base, touched).is_ok()
}

pub(in crate::cmd) fn merge_gate(
    ctx: &Ctx,
    state: &State,
    key: &str,
    base: &str,
    sha: &str,
) -> Result<(), CliError> {
    let repo = ctx.repo()?;
    let human = |message: String| CliError::Human {
        decision: None,
        message,
    };
    let ledger = read_ledger(repo);
    // 고친 레저로는 어느 과제가 RSI 과제인지 믿을 수 없다(과제 줄을 지우면 이 검사를 건너뛴다)
    if let Some(at) = &ledger.broken {
        return Err(human(format!(
            "RSI 레저의 해시 사슬이 {at}에서 끊겼습니다(`fullops rsi` 밖에서 고친 흔적). 병합하지 않습니다. 사람이 레저를 확인한 뒤 터미널에서 직접 `fullops rsi resume`으로 풉니다."
        )));
    }
    let Some(item) = ledger.item(key).cloned() else {
        return Ok(());
    };
    let plan = fullops_store::read_plan(repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let plan_keys = plan.rows.iter().map(|r| r.key.to_string()).collect();
    let Some(c) = check_range(repo, state, &plan_keys, &item, base, sha) else {
        return Err(human(format!(
            "RSI 과제 {key}의 범위 검사를 하지 못했습니다(git diff 실패). 병합하지 않습니다."
        )));
    };
    // 막힌 병합을 다시 시도해도 같은 (SHA, 기준)의 줄을 또 쌓지 않는다. 다른 세션이 검사해 둔 것이면
    // 병합하는 세션을 고친 쪽으로 남기려 한 번 더 적는다(점수를 확정하지 못하는 세션을 가린다)
    let unseen = crate::cli::session_handle().is_some_and(|me| !ledger.scores.fixed_by(key, &me));
    if !c.recorded(&item) || unseen {
        let _lock = lock(repo)?;
        append(
            repo,
            &Line {
                t: fullops_store::now(),
                ev: "check".into(),
                id: Some(key.into()),
                metrics: Some(
                    json!({ "sha": c.sha, "base": c.base, "violations": c.violations, "waived": c.waived, "carried": c.carried }),
                ),
                ..Line::default()
            },
        )?;
    }
    if c.blocking() > 0 {
        return Err(human(format!(
            "RSI 과제 {key}의 범위 검사 위반 {}건:\n- {}\n수정 배정하거나, 결정 카드(`fullops decision add --key {key} --sha {sha} --question \"…\"`)로 사람 승인을 받은 뒤 `fullops rsi check {key} --decision <결정 ID>`로 면제를 적습니다.",
            c.violations.len(),
            c.violations.join("\n- ")
        )));
    }
    Ok(())
}
