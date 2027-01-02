//! 여러 과제를 한 번에 병합한다(설계 8.8절). 통합 후보 커밋을 만들어 등록된 검사를 **한 번** 돌리고, 통과한 것만 기본 브랜치에 넣는다.
//! 검사는 통합 워크트리(`../.fullops-integration-*`)에서 돈다: 그동안 기본 워크트리의 잠금을 풀어 lead가 배정을 이어 간다.
//! 검사가 실패하면 묶음을 반으로 나누어 다시 돌려 막힌 과제만 뺀다.
//! 미리 해 둔 검사(`ahead.rs`)가 바로 이 커밋의 것이면 검사와 fetch를 되풀이하지 않는다. 원격이 달라졌으면 push가 거절하고, 그때 처음부터 다시 한다.

use super::super::merge_jobs::{JobResult, Options, one};
use super::ahead::{self, Ahead};
use super::*;
use fullops_core::model::{Config, HeadRef, Known, LintStatus, sha256_hex};
use fullops_store::LockGuard;
use serde::{Deserialize, Serialize};

/// 기본 워크트리의 잠금을 기다리는 시간. 뒤에서 도는 작업이라 넉넉히 기다린다. 앞의 병합이 검사 대기열에서 기다리는 시간도 든다.
pub(super) const PATIENT: Duration = Duration::from_secs(4 * 3600);
/// `[integration] setup`의 제한 시간.
const SET_UP: Duration = Duration::from_secs(3600);
/// 검사하는 동안 기본 브랜치의 코드가 움직이면 다시 검사한다. 이만큼 되풀이하면 잠근 채 검사한다.
const RETRIES: usize = 2;
/// 의존성을 정하는 파일. 바뀌면 통합 워크트리를 다시 준비한다.
const MANIFESTS: &[&str] = &[
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "pyproject.toml",
    "poetry.lock",
    "uv.lock",
    "requirements.txt",
    "Gemfile.lock",
    "composer.lock",
    "npm-shrinkwrap.json",
    "bun.lock",
    "bun.lockb",
    "Pipfile.lock",
    "Cargo.lock",
    "go.sum",
];

pub(super) struct Item {
    pub key: TaskKey,
    pub sha: Sha,
    pub completion: Completion,
    pub body: Vec<String>,
    /// worker가 좁혀서 건너뛴 명령이 있는 통과. 있으면 그 lint 결과를 그대로 쓰지 않는다.
    pub again: Vec<Narrowed>,
}

/// 묶음 병합의 결과와 다음 할 일.
pub(in crate::cmd) struct Outcome {
    pub results: Vec<JobResult>,
    pub next: String,
}

/// `<공용 폴더>/integration.json`: 통합 워크트리에서 이 레포의 검사가 도는가.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Bench {
    path: String,
    /// 의존성 파일의 지문. 달라지면 `fit`과 `proven`을 다시 정한다.
    manifests: String,
    /// `false`면 여기서는 돌지 않는 검사가 기본 워크트리에서는 돈다(의존성이 없다 등). 기본 워크트리에서 돌린다.
    fit: Option<bool>,
    /// 여기서 실제로 돌아 통과한 적이 있는 검사 명령. 이것만 실패했을 때 과제를 탓한다.
    #[serde(default)]
    proven: Vec<String>,
}

/// 통합 워크트리에서 한 검사.
enum Tried {
    Passed,
    /// 여기서 도는 것이 확인된 검사가 실패했다.
    Failed(String),
    /// 과제 탓인지 이 자리에서 돌지 않는 것인지 모른다.
    Unsure,
}

enum Lint {
    Passed,
    Failed(String),
    /// 등록 명령이 이 PC에서 시작하지 못했다(LINT-ENV).
    Env(String),
}

/// 두 커밋 사이가 기록 파일뿐인가: 앞의 검사 결과를 그대로 쓴다.
pub(super) fn records_only(git: &GitCli, from: &Sha, to: &Sha) -> bool {
    let names = git.diff_names(from.as_str(), to.as_str()).yes();
    names.is_some_and(|names| names.iter().all(|p| record_path(p)))
}

/// 병합 뒤 검사를 새로 돌려야 하는가. 충돌하면 아니다: 앞에서 병합해 사람이 푼다.
pub(super) fn heavy(git: &GitCli, tip: &Sha, sha: &Sha) -> Result<bool, CliError> {
    let joined = review::batch::join(git, tip, sha)?;
    Ok(joined.is_some_and(|joined| !records_only(git, sha, &joined)))
}

fn refusal(key: &TaskKey, e: &CliError) -> JobResult {
    JobResult::of_error(key, e)
}

/// 이미 들어와 있거나 기록만 남은 과제인가: 하나씩 이어 가는 길(`fullops merge <KEY>`)이 맡는다.
/// push까지 하고 끊겼으면 통합 기준 ref에만 들어 있다.
fn started(git: &GitCli, config: &Config, state: &State, key: &TaskKey) -> bool {
    let sha = pick(state, Some(key), None, false).ok().and_then(|c| c.sha);
    let local = format!("refs/heads/{}", config.base);
    let within = |base: &str| {
        let sha = sha.as_ref();
        sha.is_some_and(|sha| git.is_ancestor(sha.as_str(), base) == Known::Yes(true))
    };
    within(&local) || (config.remote.is_some() && within(&config.base_ref()))
}

/// 판정의 결과: 병합할 것, 나머지의 결과, fetch하고 보니 이미 들어와 있는 것.
#[derive(Default)]
struct Sorted {
    items: Vec<Item>,
    results: Vec<JobResult>,
    inside: Vec<TaskKey>,
}

/// 과제마다 판정한다(M-02, M-04, M-05). `before`는 합칠 기본 브랜치의 커밋이고, `ahead`는 그 위에서 미리 검사한 것이다.
fn sort_out(
    ctx: &Ctx,
    git: &GitCli,
    before: &Sha,
    keys: &[TaskKey],
    opts: &Options,
    ahead: Option<&Ahead>,
) -> Result<Sorted, CliError> {
    let worktrees = match ahead {
        // 미리 검사한 과제는 worker 워크트리까지 보지 않아도 lint를 안다. 모르면 거절되고 처음부터 다시 한다
        Some(_) => Vec::new(),
        None => known(git.worktrees(), "워크트리 목록")?,
    };
    let mut out = Sorted::default();
    for key in keys {
        let state = load_state(ctx)?;
        let judged = (|| {
            let completion = pick(&state, Some(key), None, false)?;
            let Some(sha) = completion.sha.clone() else {
                return Err(refused("M-02", "nosha", &[completion.id.as_str()]));
            };
            let need = ahead.and_then(|a| a.members.iter().find(|m| &m.key == key));
            let need = need.map(|m| &m.need);
            let mb = match need {
                Some(need) => need.merge_base.clone(),
                None => known(git.merge_base(before.as_str(), sha.as_str()), "merge-base")?,
            };
            if mb == sha {
                out.inside.push(key.clone());
                return Ok(None);
            }
            let candidate = Candidate {
                key,
                sha: &sha,
                completion: &completion,
                mb: &mb,
                accept_lint: opts.accept_lint.as_deref(),
                alone: false,
                need,
            };
            match gate(ctx, git, &state, &worktrees, &candidate)? {
                Gated::Pass { body, again, .. } => Ok(Some(Item {
                    key: key.clone(),
                    sha,
                    completion,
                    body,
                    again,
                })),
                Gated::Wait => {
                    out.results.push(JobResult::gathered(key));
                    Ok(None)
                }
            }
        })();
        match judged {
            Ok(Some(item)) => out.items.push(item),
            Ok(None) => {}
            Err(e) => out.results.push(refusal(key, &e)),
        }
    }
    Ok(out)
}

fn base_worktree(
    repo: &fullops_store::Repo,
    git: &GitCli,
    config: &Config,
) -> Result<GitCli, CliError> {
    if let Some(parked) = fullops_store::parked(repo) {
        return Ok(GitCli::cli(parked.root));
    }
    // lead가 기본 워크트리에 있으면 목록을 묻지 않는다
    if matches!(fullops_store::head(repo), Ok(HeadRef::Branch(b)) if b == config.base) {
        return Ok(GitCli::cli(repo.root.clone()));
    }
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    let found = worktrees
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(config.base.as_str()));
    match found {
        Some(w) => Ok(GitCli::cli(w.path)),
        None => Err(refused("M-03", "nowt", &[&config.base])),
    }
}

/// 백그라운드로 넘기기 전에 앞에서 하는 판정. 모으거나 거절된 것은 바로 알린다. 넘길 과제와 나머지의 결과를 돌려준다.
pub(in crate::cmd) fn preview(
    ctx: &Ctx,
    keys: &[TaskKey],
    opts: &Options,
) -> Result<(Vec<TaskKey>, Vec<JobResult>), CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    let state = load_state(ctx)?;
    let (ready, fresh): (Vec<TaskKey>, Vec<TaskKey>) = keys
        .iter()
        .cloned()
        .partition(|k| started(&git, config, &state, k));
    let local = format!("refs/heads/{}", config.base);
    let before = known(git.rev_parse(&local), "기본 브랜치 tip")?;
    let sorted = sort_out(ctx, &git, &before, &fresh, opts, None)?;
    let pass = ready.into_iter().chain(sorted.inside);
    let pass = pass.chain(sorted.items.into_iter().map(|i| i.key));
    Ok((pass.collect(), sorted.results))
}

struct Group<'a> {
    ctx: &'a Ctx,
    git: &'a GitCli,
    base: &'a GitCli,
    /// 기본 워크트리의 잠금. 통합 워크트리에서 검사하는 동안 푼다.
    guard: Option<LockGuard>,
    /// 기본 브랜치가 거듭 움직여 잠금을 풀지 않는다.
    keep: bool,
    /// 로컬에 push하지 못한 커밋이 있는데 원격이 먼저 나아갔으면 그 원격의 끝.
    theirs: Option<Sha>,
    failed: Vec<(usize, String)>,
    env: Option<String>,
}

pub(in crate::cmd) fn run(
    ctx: &Ctx,
    keys: &[TaskKey],
    opts: &Options,
    // 여기에 없던 전체 보류와 결정은 넣기 전에 듣는다
    seen: &Seen,
) -> Result<Outcome, CliError> {
    if let Some(done) = ready(ctx, keys, opts, seen)? {
        return Ok(done);
    }
    // 같은 과제를 검사하는 중이면 끝나기를 기다려 그 결과를 쓴다
    let _bench = ahead::claim(ctx.repo()?, &load_state(ctx)?, keys)?;
    match ready(ctx, keys, opts, seen)? {
        Some(done) => Ok(done),
        None => full(ctx, keys, opts, seen),
    }
}

/// 미리 해 둔 검사가 지금도 맞으면 바로 병합한다. 아니면 아무것도 하지 않고 `None`이다.
pub(in crate::cmd) fn ready(
    ctx: &Ctx,
    keys: &[TaskKey],
    opts: &Options,
    seen: &Seen,
) -> Result<Option<Outcome>, CliError> {
    // 옵션을 준 병합은 판정이 달라 미리 한 검사를 쓰지 않는다
    if opts.no_push || opts.accept_lint.is_some() {
        return Ok(None);
    }
    match ahead::usable(ctx.repo()?, &load_state(ctx)?, keys) {
        Some(found) => quick(ctx, keys, opts, &found, seen),
        None => Ok(None),
    }
}

/// 미리 검사한 커밋으로 기본 브랜치를 옮긴다. 하나라도 달라졌으면 아무것도 바꾸지 않고 `None`이다.
fn quick(
    ctx: &Ctx,
    keys: &[TaskKey],
    opts: &Options,
    found: &Ahead,
    seen: &Seen,
) -> Result<Option<Outcome>, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    let base = base_worktree(repo, &git, config)?;
    let guard = landing_lock(repo, PATIENT)?;
    let facts = land::Facts::read(&git, &base, config, &found.tip)?;
    if facts.merging
        || !facts.status.iter().all(|e| is_record(&e.path))
        || !found.stands_on(&facts.head, facts.upstream.as_ref())
    {
        return Ok(None);
    }
    // 합친 차례로 판정하고 기록한다
    let order: Vec<TaskKey> = found.members.iter().map(|m| m.key.clone()).collect();
    let sorted = sort_out(ctx, &git, &found.base, &order, opts, Some(found))?;
    if sorted.items.len() != keys.len() {
        return Ok(None);
    }
    let state = load_state(ctx)?;
    let items: Vec<&Item> = sorted.items.iter().collect();
    if items
        .iter()
        .any(|i| halted(&state, &i.key, &i.sha, seen).is_err() || !found.rechecked(i))
    {
        return Ok(None);
    }
    let lint = linted(&items, &found.base, "미리 ");
    let request = land::Request {
        git: &git,
        base: &base,
        state: &state,
        facts: &facts,
        tip: &found.tip,
        items: &items,
        lint: &lint,
        push: config.remote.as_deref().map(|r| (r, config.base.as_str())),
    };
    let (landed, spent) = land_counting(ctx, &request)?;
    let done = match landed {
        land::Landed::Done(done) => done,
        // 직접 만들 수 없는 레포다
        land::Landed::Unfit => return Ok(None),
        // fetch하지 않았으니 원격이 먼저 나아갔을 수 있다: 되돌리고 원격의 변경을 받아 처음부터 검사한다
        land::Landed::Unpushed { moved, why } => {
            moved.undo(&base)?;
            ctx.note(&format!(
                "push하지 못해 기본 브랜치를 되돌렸습니다({why}). 원격의 변경을 받아 다시 검사합니다."
            ));
            return Ok(None);
        }
    };
    let mut results = Vec::new();
    let landed = Pushed {
        spent,
        done,
        push: Ok(()),
    };
    let next = finish(ctx, &git, &state, &items, landed, guard, &mut results)?;
    Ok(Some(Outcome { results, next }))
}

/// 병합 기록에 적을 검사의 글.
fn linted(items: &[&Item], from: &Sha, when: &str) -> String {
    let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();
    match keys.as_slice() {
        [_] if !items[0].again.is_empty() => {
            format!("lint: worker의 검사가 건너뛴 명령까지 병합 전에 {when}다시 실행했다")
        }
        [_] => format!("lint: 병합 결과의 트리가 달라 병합 전에 {when}한 번 실행했다"),
        _ => format!(
            "lint: {}을 모은 커밋에서 {when}한 번 실행했다({}부터)",
            keys.join(", "),
            from.short(7)
        ),
    }
}

/// 기본 브랜치에 넣은 뒤의 사실.
struct Pushed {
    /// 과제들이 쓴 토큰.
    spent: super::super::spent::Tokens,
    done: land::Done,
    /// push하지 못했으면 그 까닭.
    push: Result<(), String>,
}

/// push를 기다리는 동안 과제들의 토큰을 센다. 세션 기록 파일이 커서 오래 걸릴 수 있다.
fn land_counting(
    ctx: &Ctx,
    request: &land::Request,
) -> Result<(land::Landed, super::super::spent::Tokens), CliError> {
    let keys: Vec<TaskKey> = request.items.iter().map(|i| i.key.clone()).collect();
    let state = request.state;
    std::thread::scope(|s| {
        let spent = s.spawn(|| super::super::spent::collect(state, &keys));
        let landed = land::land(ctx, request)?;
        Ok((landed, spent.join().unwrap_or_default()))
    })
}

/// 넣은 과제를 닫고(M-10) 잠금을 푼 뒤 정리한다(M-11~M-13). 다음 할 일을 돌려준다.
fn finish(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    items: &[&Item],
    pushed: Pushed,
    guard: LockGuard,
    results: &mut Vec<JobResult>,
) -> Result<String, CliError> {
    let closing: Vec<_> = items
        .iter()
        .map(|i| (&i.key, &i.completion, &i.sha))
        .collect();
    let (places, expired) = close(ctx, git, state, &closing, &pushed.spent, &pushed.done)?;
    let mut merged = Vec::new();
    for (item, place) in items.iter().zip(places) {
        results.push(match &pushed.push {
            Ok(()) => JobResult::merged(&item.key, &item.sha, place),
            Err(e) => JobResult::push_left(&item.key, e),
        });
        merged.push((&item.key, &item.completion, place));
    }
    drop(guard);
    let dropped = results.iter().filter(|r| r.outcome != "merged");
    let dropped: Vec<TaskKey> = dropped.map(|r| r.key.clone()).collect();
    let synced = pushed.done.synced.map(|(report, _)| report);
    let next = after(ctx, git, state, &merged, &dropped, synced)?.next;
    // 뒤에서 도는 병합의 글은 이것만 lead에게 간다
    let lines = [Some(next).filter(|n| !n.is_empty()), expired];
    Ok(lines.into_iter().flatten().collect::<Vec<_>>().join("\n"))
}

/// fetch부터 검사까지 모두 하는 병합.
fn full(ctx: &Ctx, keys: &[TaskKey], opts: &Options, seen: &Seen) -> Result<Outcome, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    let base = base_worktree(repo, &git, config)?;
    let mut results = Vec::new();
    // 앞선 실행이 병합까지 한 과제는 하나씩 이어 끝낸다
    let state = load_state(ctx)?;
    let (resumed, fresh): (Vec<TaskKey>, Vec<TaskKey>) = keys
        .iter()
        .cloned()
        .partition(|k| started(&git, config, &state, k));
    for key in &resumed {
        results.push(one(repo, key, opts)?);
    }
    let mut group = Group {
        ctx,
        git: &git,
        base: &base,
        guard: Some(landing_lock(repo, PATIENT)?),
        keep: false,
        theirs: None,
        failed: Vec::new(),
        env: None,
    };
    if base.rev_parse("MERGE_HEAD").yes().is_some() {
        let first = keys.first().map_or("", |k| k.as_str());
        return Err(refused("M-03", "merging", &[first]));
    }
    let k = fresh.first().map_or("", |k| k.as_str()).to_string();
    // 원격과 합친 커밋은 아직 검사하지 않았다: 통합 후보에만 담고, 통합 기준 ref부터 검사한다
    if catch_up(ctx, &git, &base, config)? {
        group.theirs = git.rev_parse(&config.base_ref()).yes();
    }
    let before = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
    let Some(start) = group.start(&before)? else {
        // 충돌을 남겨 사람이 풀게 한다. 충돌하지 않았으면 검사하지 않은 것이니 되돌린다
        rejoin(&base, &config.base_ref(), &k)?;
        roll_back(
            &base,
            &known(base.rev_parse("HEAD"), "기본 브랜치 tip")?,
            &before,
        )?;
        return Err(moved());
    };
    let sorted = sort_out(ctx, &git, &start, &fresh, opts, None)?;
    let items = sorted.items;
    results.extend(sorted.results);

    let mut landed: Vec<usize> = Vec::new();
    let mut linted = false;
    let mut pushed = None;
    if !items.is_empty() {
        let mut tries = 0;
        let (before, tip, behind) = loop {
            let before = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
            let behind = match &group.theirs {
                Some(_) => None,
                None => unchecked(&git, config, &before)?,
            };
            let from = group.theirs.clone().or(behind.clone());
            let Some(start) = group.start(&before)? else {
                return Err(moved());
            };
            let done = |r: &JobResult| items.iter().any(|i| i.key == r.key);
            results.retain(|r| !done(r));
            let state = load_state(ctx)?;
            let mut all = Vec::new();
            for (i, item) in items.iter().enumerate() {
                match halted(&state, &item.key, &item.sha, seen) {
                    Ok(()) => all.push(i),
                    Err(e) => results.push(refusal(&item.key, &e)),
                }
            }
            let (tip, good, conflicts) = group.build(&start, &items, &all)?;
            for i in conflicts {
                results.push(JobResult::conflict(&items[i].key));
            }
            group.failed.clear();
            let single = matches!(good.as_slice(), [i] if items[*i].again.is_empty());
            let single = single && from.is_none();
            if good.is_empty() || (single && records_only(&git, &items[good[0]].sha, &tip)) {
                landed = good;
                break (before, tip, behind);
            }
            linted = true;
            // 커밋을 직접 만들 수 없는 레포도 미리 검사한 것과 기준 커밋과 파일이 모두 같으면 다시 검사하지 않는다
            let checked = from.is_none()
                && ahead::usable(repo, &load_state(ctx)?, &fresh).is_some_and(|a| {
                    let differs = git.diff_names(a.tip.as_str(), tip.as_str());
                    a.base == before
                        && good.iter().all(|&i| a.rechecked(&items[i]))
                        && differs.yes().is_some_and(|names| names.is_empty())
                });
            let (tip, good) = match checked {
                true => (tip, good),
                false => group.solve(&start, from.as_ref(), &items, good, tip)?,
            };
            landed = good;
            // 검사하는 동안 배정의 준비 커밋(기록)만 더해졌으면 그 결과를 쓴다
            group.lock()?;
            let now = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
            // 검사하는 동안 멈추게 한 과제가 있으면 그것을 빼고 다시 합쳐 검사한다
            let state = load_state(ctx)?;
            let stopped = |i: &usize| {
                let item = &items[*i];
                halted(&state, &item.key, &item.sha, seen).is_err()
            };
            if landed.iter().any(stopped) {
                continue;
            }
            if now == before || records_only(&git, &before, &now) {
                break (before, tip, behind);
            }
            tries += 1;
            group.keep = tries >= RETRIES;
        };
        for (i, tail) in std::mem::take(&mut group.failed) {
            let tail = match &behind {
                Some(from) => blame_earlier(from, &tail),
                None => tail,
            };
            results.push(JobResult::failed(&items[i].key, &tail));
        }
        if let Some(tail) = &group.env {
            let told: Vec<TaskKey> = results.iter().map(|r| r.key.clone()).collect();
            let left = items.iter().filter(|i| !told.contains(&i.key));
            results.extend(left.map(|i| JobResult::env(&i.key, tail)));
            landed.clear();
        }
        if !landed.is_empty() {
            let push = config.remote.as_deref().filter(|_| !opts.no_push);
            pushed = Some(group.land(&before, &tip, &items, &landed, linted, push)?);
        }
    }
    let mut next = Vec::new();
    if let Some(pushed) = pushed {
        let state = load_state(ctx)?;
        let merged: Vec<&Item> = landed.iter().map(|&i| &items[i]).collect();
        group.lock()?;
        let Some(guard) = group.guard.take() else {
            return Err(CliError::Internal("병합 잠금이 없습니다".into()));
        };
        next.push(finish(
            ctx,
            &git,
            &state,
            &merged,
            pushed,
            guard,
            &mut results,
        )?);
    }
    group.guard = None;
    for key in &sorted.inside {
        results.push(one(repo, key, opts)?);
    }
    if results.iter().any(|r| r.outcome == "gathered") {
        next.push(match gathered(ctx, &git) {
            Ok(shown) => shown.map(|(text, _)| text).unwrap_or_default(),
            Err(e) => {
                results.push(refusal(&results_key(&results), &e));
                e.message()
            }
        });
    }
    next.retain(|n| !n.is_empty());
    Ok(Outcome {
        results,
        next: next.join("\n"),
    })
}

/// 함께 검사하는 과제들의 통과. 같은 앞 과제를 담았으면 겹친다.
fn union<'a>(all: impl Iterator<Item = &'a Vec<Narrowed>>) -> Vec<Narrowed> {
    let mut out: Vec<Narrowed> = Vec::new();
    for pass in all.flatten() {
        if !out.contains(pass) {
            out.push(pass.clone());
        }
    }
    out
}

fn moved() -> CliError {
    CliError::External(
        "검사하는 동안 기본 브랜치가 움직여 통합 후보와 충돌했습니다. 다시 실행합니다.".into(),
    )
}

/// 묶음을 열다 난 거절·질문을 붙일 과제.
fn results_key(results: &[JobResult]) -> TaskKey {
    let gathered = results.iter().rev().find(|r| r.outcome == "gathered");
    gathered.map_or_else(|| results[0].key.clone(), |r| r.key.clone())
}

impl Group<'_> {
    fn lock(&mut self) -> Result<(), CliError> {
        if self.guard.is_none() {
            self.guard = Some(landing_lock(self.ctx.repo()?, PATIENT)?);
        }
        Ok(())
    }

    /// 통합 후보의 시작: 기본 브랜치에 원격의 변경까지 합친 커밋. 기본 브랜치에는 검사한 뒤에만 넣는다. 충돌하면 `None`이다.
    fn start(&self, head: &Sha) -> Result<Option<Sha>, CliError> {
        match &self.theirs {
            Some(theirs) => review::batch::join(self.git, head, theirs),
            None => Ok(Some(head.clone())),
        }
    }

    /// `start` 위에 차례로 합친 통합 후보. 충돌한 과제는 빼고 따로 돌려준다.
    fn build(
        &self,
        start: &Sha,
        items: &[Item],
        which: &[usize],
    ) -> Result<(Sha, Vec<usize>, Vec<usize>), CliError> {
        let (mut tip, mut good, mut conflicts) = (start.clone(), Vec::new(), Vec::new());
        for &i in which {
            match review::batch::join(self.git, &tip, &items[i].sha)? {
                Some(joined) => {
                    tip = joined;
                    good.push(i);
                }
                None => conflicts.push(i),
            }
        }
        Ok((tip, good, conflicts))
    }

    /// `which`를 합친 `tip`을 검사한다. 실패하면 반으로 나누어 막힌 과제를 찾는다. 돌려준 커밋은 늘 검사를 통과한 것이다(남은 과제가 없으면 `start`).
    fn solve(
        &mut self,
        start: &Sha,
        from: Option<&Sha>,
        items: &[Item],
        which: Vec<usize>,
        tip: Sha,
    ) -> Result<(Sha, Vec<usize>), CliError> {
        let who = which.iter().map(|&i| items[i].key.to_string()).collect();
        let check = Check {
            from: from.unwrap_or(start).clone(),
            again: union(which.iter().map(|&i| &items[i].again)),
        };
        let tail = match self.lint(&check, &tip, who)? {
            Lint::Passed => return Ok((tip, which)),
            Lint::Env(tail) => {
                self.env = Some(tail);
                return Ok((start.clone(), Vec::new()));
            }
            Lint::Failed(tail) => tail,
        };
        if let [only] = which.as_slice() {
            self.failed.push((*only, tail));
            return Ok((start.clone(), Vec::new()));
        }
        let (mut tip, mut good) = (start.clone(), Vec::new());
        for half in which.chunks(which.len().div_ceil(2)) {
            let (joined, kept, lost) = self.build(&tip, items, half)?;
            let lost = lost.into_iter();
            self.failed
                .extend(lost.map(|i| (i, "함께 넣은 과제를 빼자 충돌했다".to_string())));
            if kept.is_empty() {
                continue;
            }
            let (next, mut passed) = self.solve(&tip, from, items, kept, joined)?;
            tip = next;
            good.append(&mut passed);
            if self.env.is_some() {
                return Ok((start.clone(), Vec::new()));
            }
        }
        Ok((tip, good))
    }

    /// 통합 후보 하나를 검사한다. 통합 워크트리에서 실패했는데 그곳이 맞는 자리인지 모르면 기본 워크트리에서 한 번 더 가린다.
    fn lint(&mut self, check: &Check, tip: &Sha, who: Vec<String>) -> Result<Lint, CliError> {
        let mut bench = bench(self.ctx, self.git, tip);
        if !self.keep {
            self.guard = None;
        }
        let sit = |who| lint_line::for_merge(self.ctx, self.git, (check, tip), who, &|| false);
        let mut seat = sit(who.clone())?;
        if bench.fit != Some(false) {
            match bench.lint(self.ctx, check, &[], seat.as_ref()) {
                Tried::Passed => return Ok(Lint::Passed),
                Tried::Failed(tail) => return Ok(Lint::Failed(tail)),
                Tried::Unsure => {}
            }
        }
        // 자리를 쥔 채 잠금을 오래 기다리지 않는다: 잠금을 쥔 병합이 이 자리를 기다리고 있을 수 있다
        if self.guard.is_none() {
            let repo = self.ctx.repo()?;
            match landing_lock(repo, fullops_store::CLI_WAIT) {
                Ok(guard) => self.guard = Some(guard),
                Err(_) => {
                    drop(seat.take());
                    self.guard = Some(landing_lock(repo, PATIENT)?);
                    seat = sit(who)?;
                }
            }
        }
        let root = &self.base.repo_root;
        let back = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
        let Some(here) = review::batch::join(self.git, &back, tip)? else {
            return Err(moved());
        };
        // 기본 브랜치는 그대로 두고 HEAD만 떼어 후보를 꺼낸다: 도중에 끊겨도 검사하지 않은 글이 기본 브랜치에 없다.
        // 끊긴 뒤에는 다음에 잠금을 얻는 명령이 되돌린다(`come_back`)
        let repo = self.ctx.repo()?;
        let parked = fullops_store::Parked {
            root: root.clone(),
            branch: self.ctx.config()?.base.clone(),
            at: here.clone(),
        };
        fullops_store::write_json(&repo.parked_path(), &parked)?;
        let argv = ["checkout", "--quiet", "--detach", here.as_str()];
        let out = git_in(root, &argv, Duration::from_secs(300));
        if !out.ok() {
            come_back(repo)?;
            return Err(CliError::External(format!(
                "기본 워크트리에서 통합 후보를 꺼내지 못했습니다: {}",
                out.stderr_text().trim()
            )));
        }
        let ran = run_lint(self.ctx, root, check, &[], seat.as_ref());
        drop(seat);
        let env = ran.is_err() && env_only(root);
        if !come_back(repo)? {
            return Err(CliError::External(
                "검사하는 동안 기본 워크트리의 브랜치가 바뀌어 그 결과를 쓰지 않습니다. 다시 실행합니다.".into(),
            ));
        }
        Ok(match ran {
            Ok(()) => {
                if bench.fit.is_none() {
                    bench.fit = Some(false);
                    save(self.ctx, &bench);
                    self.ctx.note("이 레포의 검사는 통합 워크트리에서 돌지 않아 기본 워크트리에서 돌립니다. `fullops.toml`의 `[integration] setup`에 의존성을 까는 명령을 적으면 병합 중에도 배정할 수 있습니다.");
                }
                Lint::Passed
            }
            Err(tail) if env => Lint::Env(tail),
            Err(tail) => Lint::Failed(tail),
        })
    }

    /// 검사를 통과한 과제들을 기본 브랜치에 넣고 push한다(M-06, M-08, M-09). 넣은 글이 검사한 글과 기록 파일 말고 다르면 되돌린다.
    fn land(
        &self,
        before: &Sha,
        tip: &Sha,
        items: &[Item],
        which: &[usize],
        linted: bool,
        push: Option<&str>,
    ) -> Result<Pushed, CliError> {
        let (root, config) = (&self.base.repo_root, self.ctx.config()?);
        let back = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
        let picked: Vec<&Item> = which.iter().map(|&i| &items[i]).collect();
        let lint = match linted {
            false => "lint: worker의 lint 결과를 재사용했다".to_string(),
            true => self::linted(&picked, before, ""),
        };
        let state = load_state(self.ctx)?;
        // 검사하는 동안 배정의 준비 커밋이 더해졌으면 그 위에 다시 합친다
        let on = match &back == before {
            true => Some(tip.clone()),
            false => {
                let start = self.start(&back)?.ok_or_else(moved)?;
                let (joined, good, _) = self.build(&start, items, which)?;
                let same = good.len() == which.len() && records_only(self.git, tip, &joined);
                same.then_some(joined)
            }
        };
        if let Some(on) = &on {
            let facts = land::Facts::read(self.git, self.base, config, on)?;
            let request = land::Request {
                git: self.git,
                base: self.base,
                state: &state,
                facts: &facts,
                tip: on,
                items: &picked,
                lint: &lint,
                push: push.map(|r| (r, config.base.as_str())),
            };
            match land_counting(self.ctx, &request)? {
                (land::Landed::Done(done), spent) => {
                    return Ok(Pushed {
                        spent,
                        done,
                        push: Ok(()),
                    });
                }
                (land::Landed::Unpushed { why, .. }, spent) => {
                    return Ok(Pushed {
                        spent,
                        done: Default::default(),
                        push: Err(why),
                    });
                }
                (land::Landed::Unfit, _) => {}
            }
        }
        let undo = |ours: &Sha, why: String| match roll_back(self.base, ours, &back) {
            Ok(()) => CliError::External(format!(
                "{why} 기본 브랜치를 되돌렸습니다. 다시 실행합니다."
            )),
            Err(e) => CliError::External(format!("{why} {}", e.message())),
        };
        let theirs = self.theirs.iter().map(|sha| (sha, "원격의 변경"));
        let ours = picked.iter().map(|i| (&i.sha, i.key.as_str()));
        let mut head = back.clone();
        for (sha, name) in theirs.chain(ours) {
            match self.base.merge(root, sha.as_str(), MergeMode::NoEdit) {
                Ok(MergeOutcome::Done) => {
                    head = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
                }
                Ok(MergeOutcome::Conflict) => {
                    self.base.merge_abort(root)?;
                    return Err(undo(&head, format!("{name}를 넣다가 충돌했습니다.")));
                }
                Err(e) => return Err(undo(&head, format!("{name}를 넣지 못했습니다({e})."))),
            }
        }
        if &head != tip && !records_only(self.git, tip, &head) {
            return Err(undo(&head, "넣은 글이 검사한 글과 다릅니다.".into()));
        }
        for item in which.iter().map(|&i| &items[i]) {
            let mut body = item.body.clone();
            body.push(lint.clone());
            record(
                self.ctx,
                self.base,
                &state,
                &item.completion,
                &item.key,
                &item.sha,
                &body,
            )?;
        }
        let push = match push {
            Some(remote) => {
                let pushed = self.git.push(remote, &config.base);
                pushed.map_err(|e| e.to_string())
            }
            None => Ok(()),
        };
        let keys: Vec<TaskKey> = picked.iter().map(|i| i.key.clone()).collect();
        Ok(Pushed {
            spent: super::super::spent::collect(&state, &keys),
            done: Default::default(),
            push,
        })
    }
}

/// 통합 워크트리에서는 돌지 않는 검사가 있는 레포인가. 미리 검사하지 않는다: 기본 워크트리를 lead 모르게 쓸 수 없다.
pub(super) fn unfit(repo: &fullops_store::Repo) -> bool {
    let saved: Option<Bench> = fullops_store::read_json(&repo.shared().join("integration.json"))
        .yes()
        .flatten();
    saved.is_some_and(|b| b.fit == Some(false))
}

/// 통합 후보 하나를 통합 워크트리에서만 검사한다. 이 자리가 맞는지 모르는 실패는 `None`이다: 병합할 때 가린다.
pub(super) fn check(
    ctx: &Ctx,
    git: &GitCli,
    from: &Sha,
    next: &Ahead,
    stop: &Path,
) -> Option<bool> {
    let tip = &next.tip;
    let mut bench = bench(ctx, git, tip);
    if bench.fit == Some(false) {
        return None;
    }
    let who = next.members.iter().map(|m| m.key.to_string()).collect();
    let check = Check {
        from: from.clone(),
        again: union(next.members.iter().map(|m| &m.again)),
    };
    let seat = lint_line::for_merge(ctx, git, (&check, tip), who, &|| stop.exists()).ok()?;
    let (name, stop) = ahead::stop_env(stop);
    match bench.lint(ctx, &check, &[(name, &stop)], seat.as_ref()) {
        Tried::Passed => Some(true),
        Tried::Failed(_) => Some(false),
        Tried::Unsure => None,
    }
}

impl Bench {
    /// 통합 워크트리에서 검사한다. 과제를 탓하는 것은 여기서 통과한 적이 있는 명령만 실패했을 때다.
    fn lint(
        &mut self,
        ctx: &Ctx,
        check: &Check,
        env: &[(&str, &str)],
        seat: Option<&fullops_store::queue::Place>,
    ) -> Tried {
        let path = PathBuf::from(&self.path);
        let ran = run_lint(ctx, &path, check, env, seat);
        let result = lint_result(&path);
        let told = result.is_some();
        let commands = result.map_or_else(Vec::new, |r| r.commands);
        let (passed, rest): (Vec<_>, Vec<_>) = commands
            .into_iter()
            .filter(|c| c.status != LintStatus::Skipped)
            .partition(|c| c.status == LintStatus::Passed);
        let known = self.proven.len();
        for c in passed {
            if !self.proven.contains(&c.name) {
                self.proven.push(c.name);
            }
        }
        if self.proven.len() > known {
            save(ctx, self);
        }
        let ours =
            told && !self.proven.is_empty() && rest.iter().all(|c| self.proven.contains(&c.name));
        match ran {
            Ok(()) => Tried::Passed,
            Err(tail) if ours && !env_only(&path) => Tried::Failed(tail),
            Err(_) => Tried::Unsure,
        }
    }
}

/// 통합 워크트리에서 이 레포의 검사가 도는지 적어 둔다.
fn save(ctx: &Ctx, bench: &Bench) {
    if let Ok(repo) = ctx.repo() {
        let _ = fullops_store::write_json(&repo.shared().join("integration.json"), bench);
    }
}

/// 통합 워크트리를 `tip`에 맞춘다. 만들지 못하면 `fit`이 `false`다.
fn bench(ctx: &Ctx, git: &GitCli, tip: &Sha) -> Bench {
    set_up(ctx, git, tip).unwrap_or_else(|e| {
        ctx.note(&format!(
            "통합 워크트리를 준비하지 못해 기본 워크트리에서 검사합니다: {}",
            e.message()
        ));
        Bench {
            fit: Some(false),
            ..Bench::default()
        }
    })
}

fn set_up(ctx: &Ctx, git: &GitCli, tip: &Sha) -> Result<Bench, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let main = super::super::dispatch::main_checkout(repo);
    let name = &sha256_hex(path_text(&repo.common_dir).as_bytes())[..8];
    let path = main
        .parent()
        .unwrap_or(&main)
        .join(format!(".fullops-integration-{name}"));
    let text = path_text(&path);
    let saved: Option<Bench> = fullops_store::read_json(&repo.shared().join("integration.json"))
        .yes()
        .flatten();
    let trees = known(git.ls_tree(tip.as_str()), "파일 목록")?;
    let manifests: String = trees
        .iter()
        .filter(|t| MANIFESTS.contains(&t.path.rsplit('/').next().unwrap_or_default()))
        .map(|t| format!("{} {}\n", t.path, t.oid))
        .collect();
    let manifests = sha256_hex(format!("{manifests}{:?}", config.integration_setup).as_bytes());
    let mut bench = saved.filter(|b| b.path == text).unwrap_or_default();
    let registered = known(git.worktrees(), "워크트리 목록")?;
    let exists = path.is_dir()
        && registered
            .iter()
            .any(|w| same_path(&path_text(&w.path), &text));
    if exists && bench.manifests == manifests && bench.fit == Some(false) {
        return Ok(bench);
    }
    if exists {
        // 이 워크트리는 검사만 돈다: 검사가 남긴 추적 파일의 변경은 버린다
        let argv = ["checkout", "--quiet", "--force", "--detach", tip.as_str()];
        let out = git_in(&path, &argv, Duration::from_secs(300));
        if !out.ok() {
            return Err(CliError::External(out.stderr_text()));
        }
    } else {
        git.worktree_add_detached(&path, tip.as_str())?;
    }
    if !exists || bench.manifests != manifests {
        super::super::env::link_env(&main, &path);
        bench = Bench {
            path: text,
            manifests,
            ..Bench::default()
        };
        if !config.integration_setup.is_empty() {
            let argv = &config.integration_setup;
            let out = fullops_ext::run(argv, &path, SET_UP, &[], None);
            if !out.ok() {
                let why = out.stderr_text();
                let why = why.lines().last().unwrap_or("응답 없음").to_string();
                ctx.note(&format!("`[integration] setup`이 실패했습니다: {why}"));
                bench.fit = Some(false);
            }
        }
        save(ctx, &bench);
    }
    Ok(bench)
}
