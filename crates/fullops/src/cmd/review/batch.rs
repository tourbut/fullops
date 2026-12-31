//! 묶음 리뷰(설계 8.9절): 리뷰가 필요한 과제를 모아 통합 후보 커밋 하나를 리뷰한다.
//! 모은 과제는 완료 보고의 보류(`hold.batch`)로 표시하고, 묶음의 내용은 `tasks/REVIEW-BATCH-<n>/reviews/<head>/batch.json`에,
//! 과제별 결과는 그 옆 `verdict.json`에 남는다. 세션이 바뀌어도 두 기록만으로 이어 간다.

use super::*;
use fullops_core::batch::{self as rules_of, Fate, Part, REVIEWER};
use fullops_core::model::{
    DecidedBy, Decision, DecisionId, DecisionStatus, Dispatch, Gathered, Hold, Known, Origin,
    ReviewPolicy, Route, RouteClass,
};
use fullops_core::review::ReviewFinding;
use serde::{Deserialize, Serialize};

/// 묶음의 과제 하나.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in crate::cmd) struct Member {
    pub key: TaskKey,
    pub sha: Sha,
    /// 그 과제가 바꾼 파일.
    pub files: Vec<String>,
    pub lines: u32,
    pub implementer: String,
    /// 앞서 리뷰한 커밋. 그 뒤 달라진 파일만 대상이다.
    #[serde(default)]
    pub since: Option<Sha>,
}

/// `batch.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in crate::cmd) struct Batch {
    pub v: u32,
    pub key: TaskKey,
    pub base: Sha,
    pub head: Sha,
    pub members: Vec<Member>,
    /// 이번에 넣지 못한 과제와 까닭.
    #[serde(default)]
    pub left_out: Vec<(TaskKey, String)>,
    pub at: i64,
}

/// `verdict.json`. `review check`가 기록 검사를 통과한 뒤에만 쓴다.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::cmd) struct Verdict {
    pub v: u32,
    pub result_sha256: String,
    pub lint_sha256: String,
    pub reviewer_session: String,
    pub passed: Vec<TaskKey>,
    pub blocked: Vec<TaskKey>,
    pub recheck: Vec<TaskKey>,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::cmd) enum Standing {
    Open,
    Passed,
    Waived,
    Blocked,
    Recheck,
}

pub(in crate::cmd) struct Loaded {
    pub batch: Batch,
    pub dir: PathBuf,
    verdict: Option<Verdict>,
    waived: bool,
}

impl Loaded {
    fn of(&self, key: &TaskKey) -> Standing {
        if self.waived {
            return Standing::Waived;
        }
        match &self.verdict {
            None => Standing::Open,
            Some(v) if v.passed.contains(key) => Standing::Passed,
            Some(v) if v.recheck.contains(key) => Standing::Recheck,
            Some(_) => Standing::Blocked,
        }
    }

    fn result(&self) -> Option<ReviewResult> {
        read(&self.dir.join("result.json"))
    }
}

pub(super) fn load(dir: PathBuf) -> Option<Loaded> {
    let batch: Batch = read(&dir.join("batch.json"))?;
    if dir.join("abandoned.json").exists() {
        return None;
    }
    let same =
        |name: &str, recorded: &str| file_sha256(&dir.join(name)).as_deref() == Some(recorded);
    let verdict = read::<Verdict>(&dir.join("verdict.json"))
        .filter(|v| same("result.json", &v.result_sha256) && same("lint.json", &v.lint_sha256));
    let waived = read::<Waiver>(&dir.join("waiver.json")).is_some_and(|w| w.head == batch.head);
    Some(Loaded {
        batch,
        dir,
        verdict,
        waived,
    })
}

/// 리뷰 기록이 있는 체크아웃: 여기와, 병합 기록에 담겨 여기서 치운 것이 있는 기본 브랜치 워크트리(동기화 전).
fn roots(repo: &Repo) -> Vec<PathBuf> {
    let mut roots = vec![repo.root.clone()];
    let base = fullops_store::load_config(repo).ok().map(|c| c.base);
    let on_base =
        matches!(fullops_store::head(repo), Ok(HeadRef::Branch(b)) if Some(&b) == base.as_ref());
    if !on_base {
        let worktrees = GitCli::cli(repo.root.clone()).worktrees().yes();
        let of_base = worktrees.into_iter().flatten().filter(|w| w.branch == base);
        roots.extend(of_base.map(|w| w.path));
    }
    roots
}

/// 묶음 리뷰의 폴더 전부.
fn folders(repo: &Repo) -> impl Iterator<Item = PathBuf> {
    roots(repo)
        .into_iter()
        .filter_map(|root| std::fs::read_dir(root.join(layout::tasks_dir())).ok())
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(rules_of::PREFIX)
        })
        .filter_map(|e| std::fs::read_dir(e.path().join("reviews")).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
}

/// 묶음 전부(버린 것은 뺀다). 연 순서다.
pub(in crate::cmd) fn all(repo: &Repo) -> Vec<Loaded> {
    let mut out: Vec<Loaded> = folders(repo).filter_map(load).collect();
    // 같은 묶음이 두 곳에 있으면 앞의 것(이 체크아웃)을 쓴다
    out.sort_by_key(|l| (l.batch.at, l.batch.key.to_string()));
    out.dedup_by(|b, a| a.batch.key == b.batch.key && a.batch.head == b.batch.head);
    out
}

/// 그 과제의 그 커밋이 든 가장 늦은 묶음과 그 결과.
pub(in crate::cmd) fn standing<'a>(
    all: &'a [Loaded],
    key: &TaskKey,
    sha: &Sha,
) -> Option<(&'a Loaded, Standing)> {
    let has = |l: &&Loaded| {
        let mut members = l.batch.members.iter();
        members.any(|m| &m.key == key && &m.sha == sha)
    };
    let found = all.iter().rev().find(has)?;
    Some((found, found.of(key)))
}

/// 묶음 리뷰의 미해결 critical·high 가운데 그 과제를 다시 리뷰하지 않은 것과 그 시각(RSI 신호).
pub(in crate::cmd) fn open_findings(repo: &Repo) -> Vec<(ReviewFinding, i64)> {
    let all = all(repo);
    let mut out = Vec::new();
    for (at, l) in all.iter().enumerate().filter(|(_, l)| l.verdict.is_some()) {
        let again = |task: &str| {
            let mut later = all[at + 1..].iter().flat_map(|l| l.batch.members.iter());
            later.any(|m| m.key.as_str() == task)
        };
        let open = l.result().into_iter().flat_map(|r| r.findings);
        out.extend(
            open.filter(|f| f.blocking() && !again(&f.task))
                .map(|f| (f, l.batch.at)),
        );
    }
    out
}

/// 그 과제가 묶음 리뷰를 받은 적이 있는가. 재리뷰는 사람에게 다시 묻지 않는다.
pub(in crate::cmd) fn reviewed(repo: &Repo, key: &TaskKey) -> bool {
    let has = |l: &Loaded| l.verdict.is_some() && l.batch.members.iter().any(|m| &m.key == key);
    all(repo).iter().any(has)
}

/// 그 과제의 통과한 커밋들(증분 판정의 기준).
pub(super) fn passed_heads(repo: &Repo, key: &TaskKey) -> Vec<(Sha, i64)> {
    let all = all(repo);
    let of = |l: &Loaded| {
        let member = l.batch.members.iter().find(|m| &m.key == key)?;
        (l.of(key) == Standing::Passed).then(|| (member.sha.clone(), l.batch.at))
    };
    all.iter().filter_map(of).collect()
}

/// 그 과제의 가장 늦은 리뷰: 리뷰한 커밋과 통과했는가. 리뷰를 맡긴 적이 없으면 `None`이다.
/// `review check`로 확인하지 않은 것, 끝나지 않은 것, 지금 커밋에 담기지 않은 것도 센다. 결론 없이 버린 것만 뺀다.
pub(super) fn latest(repo: &Repo, key: &TaskKey) -> Option<(Option<Sha>, bool)> {
    // 체크아웃은 파일 시각을, 다시 한 `review check`는 기록의 시각을 뒤로 옮긴다. 둘 가운데 앞의 것이 결과를 쓴 때에 가깝다
    let at = |dir: &Path, recorded: Option<i64>| {
        let wrote = std::fs::metadata(dir.join("result.json")).and_then(|m| m.modified());
        let wrote = wrote.ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        let wrote = i64::try_from(wrote.as_millis()).ok()?;
        Some(recorded.map_or(wrote, |at| wrote.min(at * 1000 + 999)))
    };
    let dropped = |dir: &Path| {
        let result = read::<ReviewResult>(&dir.join("result.json"));
        dir.join("abandoned.json").exists() && result.is_some_and(|r| r.conclusion.is_none())
    };
    let mut found = Vec::new();
    for root in roots(repo) {
        let dirs = std::fs::read_dir(root.join(layout::reviews_dir(key)));
        for dir in dirs.into_iter().flatten().flatten().map(|e| e.path()) {
            let has = |name: &str| dir.join(name).exists();
            if !(has("targets.json") || has("result.json")) || dropped(&dir) {
                continue;
            }
            let passed = accepted(&dir).map(|a| a.at);
            let head = read::<Targets>(&dir.join("targets.json")).map(|t| t.head);
            let when = at(&dir, passed.or_else(|| rejected_at(&dir)));
            found.push((when, passed.is_none(), head));
        }
    }
    for dir in folders(repo).filter(|dir| !dropped(dir)) {
        let batch: Option<Batch> = read(&dir.join("batch.json"));
        let members = batch.into_iter().flat_map(|b| b.members);
        let Some(member) = members.into_iter().find(|m| &m.key == key) else {
            continue;
        };
        let loaded = load(dir.clone());
        let passed = loaded
            .as_ref()
            .is_some_and(|l| l.of(key) == Standing::Passed);
        let when = at(&dir, loaded.and_then(|l| Some(l.verdict?.at)));
        found.push((when, !passed, Some(member.sha)));
    }
    // 시각을 모르는 기록은 가장 늦은 것으로 본다
    let last = found
        .into_iter()
        .max_by_key(|(at, open, _)| (at.unwrap_or(i64::MAX), *open));
    last.map(|(_, open, head)| (head, !open))
}

/// `review check`가 확인한 거절의 시각. 그 뒤 결과가 바뀌었으면 `None`이다.
fn rejected_at(dir: &Path) -> Option<i64> {
    let record: serde_json::Value = read(&dir.join("rejected.json"))?;
    let hash = file_sha256(&dir.join("result.json"))?;
    (record["result_sha256"] == json!(hash)).then(|| record["at"].as_i64())?
}

/// 앞서 끝난 리뷰들: 가장 늦은 것의 커밋과 이 과제에 남은 미해결 critical·high, 그리고 리뷰마다 본 파일(늦은 것부터).
pub(super) struct Previous {
    pub head: Sha,
    findings: Vec<ReviewFinding>,
    seen: Vec<Seen>,
}

/// 리뷰 하나의 커밋과 대상 파일. 둘째 값은 다시 볼 것이 없는가다: 읽었고 거절의 까닭이 아니다.
struct Seen {
    head: Sha,
    files: Vec<(String, bool)>,
}

impl Seen {
    fn of(head: Sha, result: &ReviewResult) -> Self {
        let rejects = result.conclusion.as_deref() == Some("reject");
        let blamed = |path: &str| {
            let mut findings = result.findings.iter();
            rejects && findings.any(|f| !f.resolved && f.path == path)
        };
        let done = |f: &fullops_core::review::ResultFile| {
            f.review_status.as_deref() == Some("reviewed") && !blamed(&f.path)
        };
        let files = result.files.iter();
        Seen {
            head,
            files: files.map(|f| (f.path.clone(), done(f))).collect(),
        }
    }
}

/// 그 과제의 앞선 리뷰 가운데 `sha`가 담고 있는 것들. 재리뷰는 그 뒤 달라진 파일만 본다.
pub(super) fn previous(repo: &Repo, git: &GitCli, key: &TaskKey, sha: &Sha) -> Option<Previous> {
    let before = |old: &Sha| git.is_ancestor(old.as_str(), sha.as_str()).yes() == Some(true);
    // `review check`를 통과한 기록만 기준이 된다
    let finished = |dir: &Path| {
        let at = accepted(dir).map(|a| a.at).or_else(|| rejected_at(dir))?;
        let targets: Targets = read(&dir.join("targets.json"))?;
        let result: ReviewResult = read(&dir.join("result.json"))?;
        Some((at, targets, result))
    };
    let mut found: Vec<(i64, Seen, Vec<ReviewFinding>)> = Vec::new();
    for loaded in all(repo) {
        let mine = |m: &&Member| &m.key == key && before(&m.sha);
        if loaded.verdict.is_none() || !loaded.batch.members.iter().any(|m| mine(&m)) {
            continue;
        }
        let Some(result) = loaded.result() else {
            continue;
        };
        let ours = |f: &&ReviewFinding| f.blocking() && f.task == key.as_str();
        found.push((
            loaded.batch.at,
            Seen::of(loaded.batch.head.clone(), &result),
            result.findings.iter().filter(ours).cloned().collect(),
        ));
    }
    let dirs = std::fs::read_dir(repo.root.join(layout::reviews_dir(key)));
    for dir in dirs.into_iter().flatten().flatten().map(|e| e.path()) {
        let Some((at, targets, result)) = finished(&dir).filter(|(_, t, _)| before(&t.head)) else {
            continue;
        };
        let open = |f: &&ReviewFinding| f.blocking();
        found.push((
            at,
            Seen::of(targets.head, &result),
            result.findings.iter().filter(open).cloned().collect(),
        ));
    }
    found.sort_by_key(|(at, ..)| *at);
    let findings = found.last()?.2.clone();
    let seen: Vec<Seen> = found.into_iter().rev().map(|(_, seen, _)| seen).collect();
    Some(Previous {
        head: seen[0].head.clone(),
        findings,
        seen,
    })
}

/// 리뷰할 파일과 이어받을 지적. `owners`는 (과제의 파일, 그 과제의 앞선 리뷰)다.
/// 파일은 그 파일을 고친 모든 과제에서 앞서 읽었고 글이 그때와 같을 때만 뺀다. 그 파일을 대상으로 삼은 가장 늦은 리뷰로 판정한다:
/// 바로 앞 리뷰의 목록에 없는 파일은 그 앞에서 읽어 뺀 것이다. 이어받은 지적의 파일은 늘 본다.
pub(super) fn narrow(
    git: &GitCli,
    head: &Sha,
    files: Vec<TargetFile>,
    owners: &[(&[String], Option<&Previous>)],
) -> (Vec<TargetFile>, Vec<ReviewFinding>) {
    let carried: Vec<ReviewFinding> = owners
        .iter()
        .filter_map(|(_, p)| p.as_ref())
        .flat_map(|p| p.findings.iter().cloned())
        .collect();
    let same = |path: &String, old: &Sha| {
        let items = [head, old].map(|rev| (rev.to_string(), path.clone()));
        // 읽지 못하면 다른 것으로 본다
        matches!(git.show_blobs(&items), Known::Yes(b) if b.len() == 2 && b[0] == b[1])
    };
    let seen = |path: &String| {
        let mut any = false;
        let all = owners
            .iter()
            .filter(|(files, _)| files.contains(path))
            .all(|(_, previous)| {
                any = true;
                let seen = previous.iter().flat_map(|p| &p.seen);
                let mut last = seen.filter_map(|s| {
                    let file = s.files.iter().find(|(f, _)| f == path)?;
                    Some((file.1, &s.head))
                });
                last.next()
                    .is_some_and(|(done, old)| done && same(path, old))
            });
        any && all && !carried.iter().any(|f| &f.path == path)
    };
    let files = files.into_iter().filter(|f| !seen(&f.path)).collect();
    (files, carried)
}

/// 두 커밋을 합친 커밋을 워크트리 없이 만든다. 충돌하면 `None`이다.
/// 리뷰와 검사의 대상이다. 검사를 통과하면 기본 브랜치를 이 커밋으로 옮긴다(`merge/land.rs`).
pub(in crate::cmd) fn join(
    git: &GitCli,
    ours: &Sha,
    theirs: &Sha,
) -> Result<Option<Sha>, CliError> {
    let contains =
        |old: &Sha, new: &Sha| known(git.is_ancestor(old.as_str(), new.as_str()), "조상 관계");
    if contains(theirs, ours)? {
        return Ok(Some(ours.clone()));
    }
    if contains(ours, theirs)? {
        return Ok(Some(theirs.clone()));
    }
    let run =
        |args: &[&str]| super::super::merge::git_in(&git.repo_root, args, Duration::from_secs(120));
    let (a, b) = (ours.as_str(), theirs.as_str());
    let config = "merge.directoryRenames=false";
    let tree = run(&[
        "-c",
        config,
        "merge-tree",
        "--write-tree",
        "--no-messages",
        a,
        b,
    ]);
    if tree.status == fullops_ext::ProcStatus::Exited(1) {
        return Ok(None);
    }
    let failed = |out: &fullops_ext::ProcResult| {
        let why = out.stderr_text();
        let why = why.lines().next().unwrap_or("응답 없음").to_string();
        CliError::External(format!("통합 후보 커밋을 만들지 못했습니다: {why}"))
    };
    if !tree.ok() {
        return Err(failed(&tree));
    }
    let tree = tree.stdout_text().lines().next().unwrap_or("").to_string();
    // `git merge --no-edit`의 글과 같다: 검사를 통과하면 이 커밋이 그대로 기본 브랜치에 들어간다
    let message = format!("Merge commit '{theirs}'");
    let made = run(&["commit-tree", &tree, "-p", a, "-p", b, "-m", &message]);
    let sha = Sha::new(made.stdout_text().trim()).ok();
    match sha.filter(|_| made.ok()) {
        Some(sha) => Ok(Some(sha)),
        None => Err(failed(&made)),
    }
}

/// 묶음 상한은 기준 시점(기본 브랜치)의 설정을 쓴다.
fn policy(git: &GitCli, rev: &Sha) -> ReviewPolicy {
    let at = blobs(git, rev, &[layout::config_toml().into()]);
    fullops_store::baseline(text(&at[0]).as_deref()).review
}

/// 로컬과 원격 기본 브랜치 가운데 앞선 쪽.
fn tip(git: &GitCli, config: &Config) -> Result<Sha, CliError> {
    let local = known(
        git.rev_parse(&format!("refs/heads/{}", config.base)),
        "기본 브랜치",
    )?;
    let remote = git.rev_parse(&config.base_ref()).yes();
    let ahead = |r: &Sha| git.is_ancestor(local.as_str(), r.as_str()).yes() == Some(true);
    Ok(remote.filter(ahead).unwrap_or(local))
}

/// 리뷰가 필요한 그 과제를 모아 둘 것인가. 함께 리뷰할 다른 일이 없으면 지금처럼 바로 리뷰한다.
pub(in crate::cmd) fn gathers(state: &State, git: &GitCli, key: &TaskKey, need: &Need) -> bool {
    let policy = policy(git, &need.merge_base);
    if policy.batch_max_tasks <= 1 {
        return false;
    }
    let others = rules_of::waiting(state)
        .iter()
        .any(|c| c.key.as_ref() != Some(key));
    let busy = rules_of::busy(state, &[key], fullops_store::now());
    others || (busy && need.code_lines < policy.batch_max_lines)
}

/// 모은다: 보류 표시를 달고 그 보고를 처리한 것으로 적는다. lint 결과는 worker가 다음 과제로 덮기 전에 지금 옮긴다.
pub(in crate::cmd) fn gather(
    ctx: &Ctx,
    git: &GitCli,
    completion: &Completion,
    key: &TaskKey,
    need: &Need,
) -> Result<(), CliError> {
    let repo = ctx.repo()?;
    let dir = repo.review_dir(key, &need.head);
    keep_lint(git, &dir, &need.head)?;
    if need.code_files > 0
        && let Some(why) = lint_problem(git, &dir, &need.merge_base, &need.head)
    {
        return Err(refused("M-05", "evidence", &[key.as_str(), &why]));
    }
    let now = fullops_store::now();
    let mark = Gathered {
        lines: need.code_lines,
        key: None,
    };
    // 같은 과제의 앞선 보고는 이 커밋이 담고 있을 때만 물러난다. 다른 커밋이면 남아서 M-02가 고르게 한다
    let inside = |c: &&Completion| {
        c.id != completion.id
            && c.key.as_ref() == Some(key)
            && !c.direct
            && c.outcome == WorkOutcome::Succeeded
            && c.landed_at.is_none()
            && c.sha.as_ref().is_some_and(|old| {
                git.is_ancestor(old.as_str(), need.head.as_str()).yes() == Some(true)
            })
    };
    let state = load_state(ctx)?;
    let earlier = state.completions.iter().filter(inside);
    let earlier: Vec<_> = earlier.map(|c| c.id.clone()).collect();
    ctx.update_state(None, |state| {
        for c in state.completions.iter_mut() {
            if c.id == completion.id {
                let at = c.hold.as_ref().map_or(now, |h| h.at);
                c.hold = Some(hold(at, &mark));
                c.extra.remove("replaced");
            } else if earlier.contains(&c.id) {
                c.hold = None;
                c.extra.insert("replaced".into(), json!(completion.id));
            }
        }
        super::super::hold::ack(state, now, |m| {
            m.id == completion.id || earlier.contains(&m.id)
        });
    })
}

fn hold(at: i64, mark: &Gathered) -> Hold {
    Hold {
        reason: "묶음 리뷰를 기다린다".into(),
        owner: "fullops".into(),
        resume: "`fullops review batch`".into(),
        at,
        extra: [("batch".to_string(), json!(mark))].into_iter().collect(),
    }
}

/// `fullops review batch`: 모은 과제의 리뷰를 지금 시작하거나, 연 묶음의 다음 할 일을 알린다.
pub(super) fn command(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    let parsed = Parsed::new(args, &[], &[])?;
    if parsed.key.is_some() {
        return Err(CliError::Usage(
            "사용법: fullops review batch (모은 과제 전부. 빼려면 `fullops hold <KEY>`)".into(),
        ));
    }
    if let Some((text, json)) = start(ctx, &GitCli::cli(ctx.repo()?.root.clone()))? {
        ctx.print(&text, json);
    }
    Ok(EXIT_OK)
}

/// 출력할 글과 JSON. `None`이면 이미 출력했다.
type Shown = Option<(String, serde_json::Value)>;

/// 모은 과제를 리뷰할 때가 됐으면 그 까닭.
pub(in crate::cmd) fn due(ctx: &Ctx, git: &GitCli, state: &State) -> Option<String> {
    if rules_of::waiting(state).is_empty() {
        return None;
    }
    let tip = tip(git, ctx.config().ok()?).ok()?;
    rules_of::due(state, &policy(git, &tip), fullops_store::now())
}

/// 묶음을 연다. 이미 연 묶음이 있으면 그 묶음의 다음 할 일을 알린다(다시 불러도 같다).
pub(in crate::cmd) fn start(ctx: &Ctx, git: &GitCli) -> Result<Shown, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    if !ctx.caller()?.actor.is_lead() && !super::super::rsi::stand_in(ctx, None, "merge")? {
        return Err(refused("M-01", "", &[&ctx.caller()?.actor.label()]));
    }
    let _lock = fullops_store::lock::acquire(
        &repo.shared().join("review-batch.lock"),
        fullops_store::CLI_WAIT,
    )?;
    let state = load_state(ctx)?;
    if let Some(key) = rules_of::open(&state) {
        let batches = all(repo);
        if let Some(l) = batches.iter().rev().find(|l| l.batch.key == key) {
            return go_on(ctx, &state, l);
        }
        // 묶음 기록이 사라졌다: 표시만 남은 과제를 다시 모은 상태로 돌린다
        release(ctx, &key, |_| Some(None))?;
        ctx.note(&format!("{key}의 기록이 없어 그 과제들을 다시 모읍니다."));
        drop(_lock);
        return start(ctx, git);
    }
    let base = tip(git, config)?;
    let policy = policy(git, &base);
    let mut left_out: Vec<(TaskKey, String)> = Vec::new();
    let mut picked: Vec<(Completion, Member, Option<Previous>, Need)> = Vec::new();
    let mut head = base.clone();
    let mut lines = 0;
    for completion in rules_of::waiting(&state) {
        let (Some(key), Some(sha)) = (&completion.key, &completion.sha) else {
            continue;
        };
        let (need, _) = need_for(git, &base, sha)?;
        let need = incremental(repo, git, key, need)?;
        // 앞 과제가 들어가 이제 작아졌으면 리뷰 없이 병합할 수 있다
        if !need.required {
            unhold(ctx, completion)?;
            ctx.note(&format!(
                "{key}: 이제 리뷰가 필요 없습니다({}). `fullops merge {key}`",
                need.reason
            ));
            continue;
        }
        let full = picked.len() >= policy.batch_max_tasks.max(1) as usize
            || (!picked.is_empty() && lines + need.code_lines > policy.batch_max_lines);
        if full {
            left_out.push((key.clone(), "묶음 상한을 넘어 다음 묶음에 든다".into()));
            continue;
        }
        let Some(implementer) = implementer_of(&state, key, Some(completion)) else {
            left_out.push((key.clone(), "구현한 세션을 모른다".into()));
            continue;
        };
        let Some(joined) = join(git, &head, sha)? else {
            left_out.push((
                key.clone(),
                "앞의 과제나 기본 브랜치와 충돌한다. 앞의 것이 병합된 뒤 다시 본다".into(),
            ));
            continue;
        };
        head = joined;
        lines += need.code_lines;
        let changed = known(
            git.diff_names(need.merge_base.as_str(), sha.as_str()),
            "바뀐 파일",
        )?;
        let before = previous(repo, git, key, sha);
        let member = Member {
            key: key.clone(),
            sha: sha.clone(),
            files: changed,
            lines: need.code_lines,
            implementer,
            since: before.as_ref().map(|p| p.head.clone()),
        };
        picked.push((completion.clone(), member, before, need));
    }
    if picked.is_empty() {
        // 묶을 수 없는 것만 남았으면 첫 과제를 혼자 리뷰하는 길로 돌린다
        let first = left_out.first().and_then(|(key, _)| {
            let of = |c: &&&Completion| c.key.as_ref() == Some(key);
            rules_of::waiting(&state)
                .iter()
                .find(of)
                .map(|c| (*c).clone())
        });
        return match first {
            Some(c) => alone(ctx, &c),
            None => Ok(Some((
                "모아 둔 과제가 없습니다.".into(),
                json!({ "batch": null }),
            ))),
        };
    }
    if let [(completion, ..)] = picked.as_slice() {
        return alone(ctx, completion);
    }
    let key = next_key(repo, &state);
    let members: Vec<Member> = picked.iter().map(|(_, m, _, _)| m.clone()).collect();
    let batch = Batch {
        v: 1,
        key: key.clone(),
        base: base.clone(),
        head: head.clone(),
        members: members.clone(),
        left_out,
        at: fullops_store::now(),
    };
    let dir = repo.review_dir(&key, &head);
    fullops_store::write_json(&dir.join("batch.json"), &batch)?;
    // 묶음 커밋은 어느 브랜치에도 없다: ref가 없으면 git gc가 지운다
    let zero = Sha::new("0".repeat(40)).map_err(|e| CliError::Internal(e.to_string()))?;
    git.update_ref(&format!("refs/fullops/batch/{key}"), &head, &zero)?;
    let owners: Vec<(&[String], Option<&Previous>)> = picked
        .iter()
        .map(|(_, m, p, _)| (m.files.as_slice(), p.as_ref()))
        .collect();
    let mut note = String::from("\n## 묶음\n\n");
    for m in &members {
        let since = m.since.as_ref().map_or(String::new(), |s| {
            format!(", 앞선 리뷰 {} 뒤 달라진 파일만 대상", s.short(12))
        });
        note.push_str(&format!(
            "- {} {} ({}줄, 파일 {}개{since})\n",
            m.key,
            m.sha.short(12),
            m.lines,
            m.files.len()
        ));
    }
    note.push_str("\n지적마다 `task`에 고칠 과제 키를 적는다. 거절이면 미해결 critical·high가 있는 과제만 막히고 나머지는 나간다.\n");
    make_snapshot(
        ctx,
        git,
        &state,
        NewSnapshot {
            key: &key,
            base: &base,
            head: &head,
            implementer: Some(members[0].implementer.clone()),
            owners: &owners,
            note: &note,
        },
    )?;
    if fullops_store::read_route(repo, &key)
        .yes()
        .flatten()
        .is_none()
    {
        let list: Vec<&str> = members.iter().map(|m| m.key.as_str()).collect();
        fullops_store::write_route(repo, &batch_route(&key, &list)?)?;
    }
    let mine: Vec<_> = picked.iter().map(|(c, ..)| c.id.clone()).collect();
    ctx.update_state(None, |state| {
        for c in state
            .completions
            .iter_mut()
            .filter(|c| mine.contains(&c.id))
        {
            if let Some(mut mark) = c.gathered() {
                mark.key = Some(key.clone());
                c.hold = Some(hold(c.hold.as_ref().map_or(batch.at, |h| h.at), &mark));
            }
        }
    })?;
    // 리뷰하는 동안 같은 커밋을 검사해 둔다
    super::super::merge::ahead::kick(ctx);
    // 사람에게 묻는 것은 묶음에 한 번이다. 앞서 물은 과제의 재리뷰와 과제 선택 권한이 켜진 RSI 과제는 묻지 않는다
    let asks = picked.iter().any(|(_, m, before, need)| {
        need.action == NeedAction::Ask
            && before.is_none()
            && !super::super::rsi::agent_task(ctx, m.key.as_str())
    });
    if asks {
        let list: Vec<String> = members.iter().map(|m| m.key.to_string()).collect();
        let question = format!(
            "{key} {}: 과제 {}개({})의 {} 한 번에 진행할까요? 합쳐서 {lines}줄, 예상 비용: 리뷰 worker 한 번.",
            head.short(7),
            list.len(),
            list.join(", "),
            super::super::decision::ASKS_REVIEW
        );
        let floor = super::super::decision::floor(repo);
        let now = fullops_store::now();
        ctx.update_state(None, |state| {
            let ask = super::super::decision::Ask {
                key: Some(key.clone()),
                question,
                options: vec!["진행".into(), "생략".into()],
                blocks: list,
                sha: Some(head.clone()),
                ..Default::default()
            };
            super::super::decision::open(state, ask, now, floor)
        })?;
    }
    let loaded =
        load(dir).ok_or_else(|| CliError::Internal("묶음 기록을 읽지 못했습니다.".into()))?;
    go_on(ctx, &load_state(ctx)?, &loaded)
}

fn batch_route(key: &TaskKey, members: &[&str]) -> Result<Route, CliError> {
    let role = RoleId::new(REVIEWER).map_err(|e| CliError::Internal(e.to_string()))?;
    Ok(Route {
        v: 1,
        key: key.clone(),
        class: RouteClass::Direct,
        role: Some(role),
        deliverables: Vec::new(),
        origin: Origin::Bot,
        decided_by: DecidedBy::Manual,
        reason: format!("묶음 리뷰: {}", members.join(", ")),
        request_file: None,
        request_sha256: None,
        probabilities: Default::default(),
        thresholds: Default::default(),
        tuples: Default::default(),
        asked_at: None,
        created_at: fullops_store::now(),
        history: Vec::new(),
    })
}

fn next_key(repo: &Repo, state: &State) -> TaskKey {
    let folders = std::fs::read_dir(repo.root.join(layout::tasks_dir()));
    let names = folders.into_iter().flatten().flatten();
    let names = names.map(|e| e.file_name().to_string_lossy().into_owned());
    let known = state.dispatches.iter().map(|d| d.key.to_string());
    let last = names
        .chain(known)
        .filter_map(|n| n.strip_prefix(rules_of::PREFIX)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    TaskKey::new(format!("{}{}", rules_of::PREFIX, last + 1)).expect("묶음 키는 늘 올바르다")
}

/// 하나뿐이면 묶지 않는다: 모은 표시를 풀고 과제 하나의 리뷰 흐름으로 간다.
fn alone(ctx: &Ctx, completion: &Completion) -> Result<Shown, CliError> {
    unhold(ctx, completion)?;
    let key = completion.key.as_ref().map_or("", |k| k.as_str());
    super::super::merge::run(ctx, lexopt::Parser::from_args([key, "--alone"])).map(|_| None)
}

fn unhold(ctx: &Ctx, completion: &Completion) -> Result<(), CliError> {
    ctx.update_state(None, |state| {
        let found = |c: &&mut Completion| c.id == completion.id;
        if let Some(c) = state.completions.iter_mut().find(found) {
            c.hold = None;
        }
    })
}

/// 그 묶음에 든 보고의 표시를 바꾼다. `to`가 `None`이면 통합 대기로 풀고, `Some(k)`면 묶음 키를 `k`로 둔다.
pub(super) fn release(
    ctx: &Ctx,
    batch: &TaskKey,
    to: impl Fn(&TaskKey) -> Option<Option<TaskKey>>,
) -> Result<(), CliError> {
    ctx.update_state(None, |state| {
        for c in state.completions.iter_mut() {
            let (Some(mut mark), Some(key)) = (c.gathered(), c.key.clone()) else {
                continue;
            };
            if mark.key.as_ref() != Some(batch) {
                continue;
            }
            match to(&key) {
                None => c.hold = None,
                Some(next) => {
                    mark.key = next;
                    c.hold = Some(hold(c.hold.as_ref().map_or(0, |h| h.at), &mark));
                }
            }
        }
    })
}

/// 열린 묶음에서 다음에 할 일. 기다리는 중이면 기다리라고만 한다.
pub(in crate::cmd) fn next_step(state: &State, l: &Loaded) -> Result<String, CliError> {
    let (key, head) = (&l.batch.key, &l.batch.head);
    let decision = state
        .decisions
        .iter()
        .rev()
        .find(|d: &&Decision| super::asks_review(d, head));
    if let Some(d) = decision {
        let skip = d.answer.as_deref().map(str::trim) == Some("생략");
        match d.status {
            DecisionStatus::Answered if skip => {
                return Ok(format!(
                    "`fullops review waive {key} --decision {} --reason \"<사용자 지시 요지>\"`",
                    d.id
                ));
            }
            DecisionStatus::Answered => {}
            _ => return Err(ask(l, &d.id)),
        }
    }
    let reviews = |d: &&Dispatch| &d.key == key && !d.is_reservation();
    Ok(match state.dispatches.iter().rev().find(reviews) {
        None => format!("`fullops dispatch {key} --purpose review --sha {head}`"),
        Some(d) if d.settled.is_none() => {
            "리뷰가 도는 중이다. 턴을 끝낸다. 리뷰어의 보고가 오면 이어 간다".into()
        }
        Some(_) => format!("`fullops review check {key} --sha {head}`"),
    })
}

fn ask(l: &Loaded, id: &DecisionId) -> CliError {
    let keys: Vec<&str> = l.batch.members.iter().map(|m| m.key.as_str()).collect();
    CliError::Human {
        decision: Some(id.clone()),
        message: msg::human(
            "M-04",
            "ask",
            &[
                l.batch.key.as_str(),
                l.batch.head.short(7),
                &format!("과제 {}를 한 번에 본다", keys.join(", ")),
                id.as_str(),
                l.batch.head.as_str(),
            ],
        ),
    }
}

fn go_on(ctx: &Ctx, state: &State, l: &Loaded) -> Result<Shown, CliError> {
    for (key, why) in &l.batch.left_out {
        ctx.note(&format!("{key}: 이번 묶음에 넣지 않았습니다({why})."));
    }
    let next = next_step(state, l)?;
    Ok(Some((
        format!("{}\n다음: {next}", line(l)),
        json!({ "gathered": true, "batch": l.batch.key, "head": l.batch.head, "members": l.batch.members, "left_out": l.batch.left_out, "next": next }),
    )))
}

fn line(l: &Loaded) -> String {
    let members: Vec<String> = l
        .batch
        .members
        .iter()
        .map(|m| {
            let mark = match l.of(&m.key) {
                Standing::Open => "",
                Standing::Passed => " 통과",
                Standing::Waived => " 면제",
                Standing::Blocked => " 거절",
                Standing::Recheck => " 겹친 파일 다시 봄",
            };
            format!("{}{mark}", m.key)
        })
        .collect();
    format!(
        "묶음 리뷰 {} | {} | {}",
        l.batch.key,
        l.batch.head.short(12),
        members.join(", ")
    )
}

/// `fullops status`의 줄: 모아 둔 과제, 연 묶음과 다음 할 일, 결과가 나왔는데 아직 들어가지 않은 과제.
pub(in crate::cmd) fn lines(ctx: &Ctx, state: &State) -> Vec<String> {
    let Ok(repo) = ctx.repo() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let waiting = rules_of::waiting(state);
    if !waiting.is_empty() {
        let keys: Vec<&str> = waiting
            .iter()
            .filter_map(|c| c.key.as_ref().map(TaskKey::as_str))
            .collect();
        let git = GitCli::cli(repo.root.clone());
        let when = match due(ctx, &git, state) {
            Some(why) => format!("{why}. 다음: `fullops review batch`"),
            None => "다른 과제가 끝나거나 상한이 차면 리뷰한다. 지금 하려면 `fullops review batch`"
                .to_string(),
        };
        out.push(format!("리뷰를 모으는 중 | {} | {when}", keys.join(", ")));
    }
    let left = |l: &&Loaded| {
        state.completions.iter().any(|c| {
            let of = |m: &Member| c.key.as_ref() == Some(&m.key) && c.sha.as_ref() == Some(&m.sha);
            c.landed_at.is_none() && l.batch.members.iter().any(of)
        })
    };
    for l in all(repo).iter().filter(left) {
        let open = l.verdict.is_none() && !l.waived;
        let next = match next_step(state, l) {
            _ if !open => String::new(),
            Ok(next) => format!(" | 다음: {next}"),
            Err(_) => " | 사람의 답을 기다린다".into(),
        };
        out.push(format!("{}{next}", line(l)));
    }
    out
}

/// 면제한 묶음의 과제를 통합 대기로 돌린다. 이어서 병합할 명령을 돌려준다.
pub(super) fn waived(ctx: &Ctx, key: &TaskKey, head: &Sha) -> Result<Option<String>, CliError> {
    let repo = ctx.repo()?;
    let Some(l) = load(repo.review_dir(key, head)) else {
        return Ok(None);
    };
    release(ctx, key, |_| None)?;
    let keys: Vec<&str> = l.batch.members.iter().map(|m| m.key.as_str()).collect();
    Ok(Some(format!("`fullops merge {}`", keys.join(" "))))
}

/// 묶음의 구현 세션과 과제별 lint 증거의 문제(`review check`의 4번과 9번).
pub(super) fn problems(
    git: &GitCli,
    home: &Repo,
    l: &Loaded,
    reviewer: &str,
) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for m in &l.batch.members {
        if m.implementer == reviewer {
            out.push((4, format!("리뷰어가 {}을 구현한 세션입니다.", m.key)));
        }
        let dir = home.review_dir(&m.key, &m.sha);
        let base = git.merge_base(l.batch.base.as_str(), m.sha.as_str()).yes();
        if m.lines > 0
            && let Some(base) = base
            && let Some(why) = lint_problem(git, &dir, &base, &m.sha)
        {
            out.push((9, format!("{}: {why}", m.key)));
        }
    }
    out
}

/// 검사를 통과한 묶음 리뷰의 과제별 결과를 적고, 표시를 풀고, 다음 할 일을 돌려준다.
pub(super) fn settle(
    ctx: &Ctx,
    git: &GitCli,
    home: &Repo,
    l: &Loaded,
    mut result: ReviewResult,
) -> Result<(Verdict, String), CliError> {
    let members = &l.batch.members;
    let parts: Vec<Part> = members
        .iter()
        .map(|m| Part {
            key: &m.key,
            files: &m.files,
            contains: (0..members.len())
                .filter(|&j| members[j].key != m.key)
                .filter(|&j| {
                    let old = members[j].sha.as_str();
                    // 확인하지 못하면 담고 있다고 본다
                    git.is_ancestor(old, m.sha.as_str()).yes() != Some(false)
                })
                .collect(),
        })
        .collect();
    let fates = if result.conclusion.as_deref() == Some("accept") {
        vec![Fate::Passed; parts.len()]
    } else {
        rules_of::attribute(&parts, &mut result.findings);
        // 빠진 과제 키를 채운 글로 다시 써야 재리뷰가 그 지적을 이어받는다
        fullops_store::write_json(&l.dir.join("result.json"), &result)?;
        rules_of::fates(&parts, &result.findings)
    };
    let of = |want: Fate| -> Vec<TaskKey> {
        let mine = members.iter().zip(&fates).filter(|(_, f)| **f == want);
        mine.map(|(m, _)| m.key.clone()).collect()
    };
    let lint: serde_json::Map<String, serde_json::Value> = members
        .iter()
        .map(|m| {
            let path = home.review_dir(&m.key, &m.sha).join("lint.json");
            (m.key.to_string(), json!(file_sha256(&path)))
        })
        .collect();
    fullops_store::write_json(
        &l.dir.join("lint.json"),
        &json!({ "v": 1, "members": lint }),
    )?;
    let hash = |name: &str| file_sha256(&l.dir.join(name)).unwrap_or_default();
    let verdict = Verdict {
        v: 1,
        result_sha256: hash("result.json"),
        lint_sha256: hash("lint.json"),
        reviewer_session: result.reviewer_session.clone().unwrap_or_default(),
        passed: of(Fate::Passed),
        blocked: of(Fate::Blocked),
        recheck: of(Fate::Recheck),
        at: fullops_store::now(),
    };
    fullops_store::write_json(&l.dir.join("verdict.json"), &verdict)?;
    // 겹친 파일을 다시 볼 과제는 모은 상태로 남아 고친 과제와 함께 다음 묶음에 든다
    release(ctx, &l.batch.key, |key| {
        verdict.recheck.contains(key).then_some(None)
    })?;
    let names = |keys: &[TaskKey]| {
        let keys: Vec<&str> = keys.iter().map(TaskKey::as_str).collect();
        keys.join(" ")
    };
    let state = load_state(ctx)?;
    let mut next = Vec::new();
    if !verdict.passed.is_empty() {
        next.push(format!("통과: `fullops merge {}`", names(&verdict.passed)));
    }
    for key in &verdict.blocked {
        let report = state.completions.iter().rev();
        let mut report = report.filter(|c| c.key.as_ref() == Some(key));
        let role = report.next().and_then(|c| c.role.clone());
        let design = design_class(home, ctx.config()?, key, role.as_ref());
        next.push(format!(
            "거절 {key}: 수정 배정({})",
            fullops_core::messages::flow::fix_round(
                key.as_str(),
                role.as_ref().map(|r| r.as_str()),
                design.as_deref()
            )
        ));
    }
    if !verdict.recheck.is_empty() {
        next.push(format!(
            "거절된 과제와 같은 파일을 고친 {}: 그 파일만 다시 본다. 고친 과제와 함께 다음 묶음에 들고, 먼저 내보내려면 `fullops review batch`",
            names(&verdict.recheck)
        ));
    }
    Ok((verdict, next.join(". ")))
}

/// 모두 들어간 묶음의 배정·처리한 메시지 기록과 ref를 치운다. 묶음 키에는 완료 보고가 없어 보관(`archive_done`)이 닿지 않는다.
pub(in crate::cmd) fn tidy(ctx: &Ctx, git: &GitCli) -> Result<(), CliError> {
    // 묶음을 연 적이 없는 레포에서는 git을 부르지 않는다
    let common = &ctx.repo()?.common_dir;
    let packed = std::fs::read_to_string(common.join("packed-refs")).unwrap_or_default();
    if !common.join("refs/fullops/batch").is_dir()
        && !packed.contains("refs/fullops/batch/")
        && !common.join("reftable").is_dir()
    {
        return Ok(());
    }
    let argv = [
        "for-each-ref",
        "--format=%(refname:lstrip=3)",
        "refs/fullops/batch/",
    ];
    let refs = super::super::merge::git_in(&git.repo_root, &argv, Duration::from_secs(30));
    let refs = refs.stdout_text();
    if refs.trim().is_empty() {
        return Ok(());
    }
    let state = load_state(ctx)?;
    for l in all(ctx.repo()?) {
        let key = &l.batch.key;
        let used = refs.lines().any(|r| r == key.as_str());
        let left = l.batch.members.iter().any(|m| {
            let same = |c: &Completion| c.key.as_ref() == Some(&m.key) && c.landed_at.is_none();
            state.completions.iter().any(same)
        });
        if !used || left {
            continue;
        }
        let now = fullops_store::now();
        ctx.update_state(None, |state| {
            let done = |d: &Dispatch| &d.key == key && d.settled.is_some();
            let ids = state.dispatches.iter().filter(|d| done(d));
            let ids: Vec<_> = ids.map(|d| d.id.clone()).collect();
            let ours = |d: &Option<_>| d.as_ref().is_some_and(|d| ids.contains(d));
            super::super::hold::ack(state, now, |m| m.kind == "worker_done" && ours(&m.dispatch));
            state
                .messages
                .retain(|m| !(ours(&m.dispatch) && m.acked_at.is_some()));
            state.dispatches.retain(|d| !ids.contains(&d.id));
            state.tasks.remove(key);
        })?;
        sweep(ctx, git, Some(key.as_str()));
        let argv = ["update-ref", "-d", &format!("refs/fullops/batch/{key}")];
        let _ = super::super::merge::git_in(&git.repo_root, &argv, Duration::from_secs(30));
    }
    Ok(())
}

/// 병합 기록 커밋의 줄: 어느 묶음에서 리뷰했고, 들어간 글이 그때와 다른 파일이 있는가. `now`는 병합한 글이다.
pub(in crate::cmd) fn landed_line(
    all: &[Loaded],
    git: &GitCli,
    key: &TaskKey,
    sha: &Sha,
    now: &str,
) -> Option<(String, String)> {
    let (l, _) = standing(all, key, sha)?;
    let member = l.batch.members.iter().find(|m| &m.key == key)?;
    let moved = match l.batch.head.as_str() == now {
        true => Vec::new(),
        false => known(git.diff_names(l.batch.head.as_str(), now), "차이").ok()?,
    };
    let mine: Vec<&str> = member
        .files
        .iter()
        .filter(|f| moved.contains(f))
        .map(String::as_str)
        .collect();
    let list = match mine.as_slice() {
        [] => "없음".to_string(),
        files => files.join(", "),
    };
    Some((
        layout::review_dir(&l.batch.key, l.batch.head.short(12)),
        format!(
            "묶음 리뷰: {} {}, 리뷰한 글과 달라진 파일: {list}",
            l.batch.key,
            l.batch.head.short(12)
        ),
    ))
}
