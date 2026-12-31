//! 병합할 검사를 미리 돌린다(설계 8.8절). 과제가 모이면 뒤에서 합친 커밋을 만들어 검사해 두고, 병합은 기본 브랜치를 그 커밋으로 옮기기만 한다.
//! 기본 브랜치나 과제의 커밋, 검사 명령의 실행 파일이 하나라도 달라지면 쓰지 않고 다시 검사한다.
//! 여기서는 아무것도 통과시키지 않는다: 리뷰와 승인 판정(M-02·M-04·M-05)은 병합할 때 지금의 기록으로 다시 한다.

use super::group::{self, PATIENT};
use super::*;
use fullops_core::model::{Config, Known};
use fullops_store::{LockGuard, Repo};
use serde::{Deserialize, Serialize};

/// 검사하는 `fullops lint`에 넘기는 파일. 이 파일이 생기면 돌던 명령을 끝낸다.
pub(super) const STOP: &str = "FULLOPS_LINT_STOP";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Member {
    pub key: TaskKey,
    pub sha: Sha,
    /// 두 커밋만으로 정해지는 판정이라 병합할 때 다시 셈하지 않는다.
    pub need: Need,
    /// worker가 좁혀서 건너뛴 명령이 있는 통과. 그 명령을 이 검사가 함께 돌린다.
    #[serde(default)]
    pub again: Vec<Narrowed>,
}

/// `<공용 폴더>/ahead.json`: 미리 검사한 통합 후보.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Ahead {
    v: u32,
    id: String,
    /// 검사를 시작한 때의 기본 브랜치와 통합 기준 ref.
    local: Sha,
    upstream: Option<Sha>,
    /// 둘 가운데 앞선 쪽. 여기에 과제를 합쳤다.
    pub base: Sha,
    pub tip: Sha,
    /// 합친 차례다.
    pub members: Vec<Member>,
    /// 검사 명령의 실행 파일과 환경 파일의 크기·고친 시각.
    tools: Vec<(String, String)>,
    /// `None`이면 검사가 도는 중이다.
    passed: Option<bool>,
    at: i64,
}

impl Ahead {
    /// 같은 기본 브랜치에 같은 과제를 합친 것인가.
    fn same(&self, other: &Self) -> bool {
        let of = |a: &Self| -> Vec<(TaskKey, Sha, Vec<Narrowed>)> {
            let members = a.members.iter();
            let one = |m: &Member| (m.key.clone(), m.sha.clone(), m.again.clone());
            members.map(one).collect()
        };
        (&self.local, &self.upstream) == (&other.local, &other.upstream)
            && of(self) == of(other)
            && self.tools == other.tools
    }

    /// worker의 검사가 건너뛴 명령이 있으면 그것까지 다시 본 검사인가.
    pub fn rechecked(&self, item: &group::Item) -> bool {
        let of = |m: &&Member| m.key == item.key;
        let seen = self.members.iter().find(of).map_or(&[][..], |m| &m.again);
        item.again.iter().all(|pass| seen.contains(pass))
    }

    /// 바로 이 과제들의 이 커밋인가. 부른 차례는 달라도 된다.
    fn holds(&self, state: &State, keys: &[TaskKey]) -> bool {
        self.members.len() == keys.len()
            && self.members.iter().all(|m| {
                let picked = pick(state, Some(&m.key), None, false).ok();
                keys.contains(&m.key) && picked.and_then(|c| c.sha).as_ref() == Some(&m.sha)
            })
    }

    /// 기본 브랜치와 통합 기준 ref가 검사한 때 그대로인가.
    pub fn stands_on(&self, local: &Sha, upstream: Option<&Sha>) -> bool {
        &self.local == local && self.upstream.as_ref() == upstream
    }

    fn stop_file(&self, repo: &Repo) -> PathBuf {
        repo.shared().join(format!("ahead-{}.stop", self.id))
    }
}

fn path(repo: &Repo) -> PathBuf {
    repo.shared().join("ahead.json")
}

fn read(repo: &Repo) -> Option<Ahead> {
    fullops_store::read_json(&path(repo)).yes().flatten()
}

/// 지금 돌던 검사를 끝내야 하는가(`fullops lint`가 명령을 기다리며 본다).
pub(in crate::cmd) fn stopped() -> bool {
    std::env::var_os(STOP).is_some_and(|path| Path::new(&path).exists())
}

/// 검사 결과를 바꿀 수 있는데 커밋에는 없는 것의 지문: 이 `fullops`, 검사 명령의 실행 파일, `.fullops/.env*`.
/// shortcut: 명령이 다시 부르는 도구(`npm run`이 쓰는 node 등)의 버전은 모른다, 문제가 되면 `lint.json`에 버전 명령을 적게 해 그 출력까지 본다
fn stamps(repo: &Repo, programs: impl Iterator<Item = String>) -> Vec<(String, String)> {
    let mark = |path: Option<PathBuf>| {
        let meta = path.and_then(|p| std::fs::metadata(p).ok());
        let time = |m: &std::fs::Metadata| m.modified().map(|t| format!("{t:?}"));
        meta.map_or_else(String::new, |m| {
            format!("{} {}", m.len(), time(&m).unwrap_or_default())
        })
    };
    let main = super::super::dispatch::main_checkout(repo).join(layout::DIR);
    let env = std::fs::read_dir(main).into_iter().flatten().flatten();
    let env = env.filter(|e| e.file_name().to_string_lossy().starts_with(".env"));
    let mut out: Vec<(String, String)> = programs
        .map(|name| (name.clone(), mark(fullops_ext::find_program(&name))))
        .chain(env.map(|e| {
            let name = format!("({})", e.file_name().to_string_lossy());
            (name, mark(Some(e.path())))
        }))
        .chain([("(fullops)".into(), mark(std::env::current_exe().ok()))])
        .collect();
    out.sort();
    out.dedup();
    out
}

/// 기준 시점의 검사 명령이 부르는 프로그램. 명령 자체는 기준 커밋에 있으므로 그 커밋이 같으면 같다.
fn programs(git: &GitCli, base: &Sha) -> Vec<String> {
    let item = (base.to_string(), layout::lint_json().to_string());
    let blob = git.show_blobs(&[item]).yes().and_then(|mut b| b.pop()?);
    let json: serde_json::Value = blob
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let commands = json["commands"].as_array().into_iter().flatten();
    commands
        .filter_map(|c| c["run"][0].as_str().map(str::to_string))
        .collect()
}

/// 이 과제들을 미리 검사해 둔 것. 기본 브랜치가 그대로인지는 잠근 뒤 `stands_on`으로 본다.
pub(super) fn usable(repo: &Repo, state: &State, keys: &[TaskKey]) -> Option<Ahead> {
    let found = read(repo)?;
    let names: Vec<String> = found.tools.iter().map(|(name, _)| name.clone()).collect();
    // 괄호로 싼 이름은 명령이 아니다
    let programs = names.into_iter().filter(|n| !n.starts_with('('));
    (found.passed == Some(true)
        && found.holds(state, keys)
        && stamps(repo, programs) == found.tools)
        .then_some(found)
}

pub(super) fn upstream(git: &GitCli, config: &Config) -> Option<Sha> {
    config.remote.as_ref()?;
    git.rev_parse(&config.base_ref()).yes()
}

/// 통합 워크트리를 얻는다. 같은 과제를 검사하는 중이면 끝나기를 기다리고, 다른 것을 검사하는 중이면 멈추게 한다.
pub(super) fn claim(repo: &Repo, state: &State, keys: &[TaskKey]) -> Result<LockGuard, CliError> {
    if let Some(now) = read(repo).filter(|a| a.passed.is_none())
        && !now.holds(state, keys)
    {
        std::fs::write(now.stop_file(repo), "")?;
    }
    lock(repo, PATIENT)
}

fn lock(repo: &Repo, wait: Duration) -> Result<LockGuard, CliError> {
    Ok(fullops_store::lock::acquire(
        &repo.shared().join("integration.lock"),
        wait,
    )?)
}

/// 미리 검사할 과제. 지금 병합할 수 있는 것이 먼저고, 없으면 리뷰를 받는 묶음이다: 리뷰와 검사가 같은 커밋을 본다.
fn wanted(state: &State, now: i64) -> Vec<&Completion> {
    let mut open: Vec<&Completion> = state
        .completions
        .iter()
        .filter(|c| {
            c.landed_at.is_none()
                && !c.direct
                && c.outcome == fullops_core::model::WorkOutcome::Succeeded
                && (c.hold.is_none() || c.gathered().is_some())
                && !c.replaced()
                && !c.merging(now)
        })
        .collect();
    open.sort_by_key(|c| c.received_at);
    open
}

/// 지금 기록으로 미리 검사할 통합 후보. 검사할 것이 없으면 `None`이다.
fn plan(ctx: &Ctx, git: &GitCli) -> Result<Option<Ahead>, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let local = known(
        git.rev_parse(&format!("refs/heads/{}", config.base)),
        "기본 브랜치",
    )?;
    let upstream = upstream(git, config);
    let within = |old: &Sha, new: &Sha| git.is_ancestor(old.as_str(), new.as_str());
    let base = match &upstream {
        Some(up) if within(&local, up) == Known::Yes(true) => up.clone(),
        Some(up) if within(up, &local) != Known::Yes(true) => return Ok(None),
        _ => local.clone(),
    };
    let state = load_state(ctx)?;
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    let (mut ready, mut batched, mut batch) = (Vec::new(), Vec::new(), None);
    for c in wanted(&state, fullops_store::now()) {
        let (Some(key), Some(sha)) = (&c.key, &c.sha) else {
            continue;
        };
        if pick(&state, Some(key), None, false).is_ok_and(|p| p.id != c.id) {
            continue;
        }
        let mb = known(git.merge_base(base.as_str(), sha.as_str()), "merge-base")?;
        if &mb == sha {
            continue;
        }
        let (need, fell_back) = review::need_for(git, &mb, sha)?;
        if fell_back {
            continue;
        }
        let settled = review::incremental(repo, git, key, need.clone())?;
        if need.code_files > 0 && !lint_ok(git, &state, &worktrees, c, &mb, sha) {
            continue;
        }
        let Some(again) = skipped(git, &state, &worktrees, c, &mb, sha) else {
            continue;
        };
        let member = Member {
            key: key.clone(),
            sha: sha.clone(),
            need,
            again,
        };
        let evidence = review::evidence(repo, key, &settled.base, sha);
        match evidence {
            _ if !settled.required => ready.push(member),
            Evidence::Accepted | Evidence::Waived => ready.push(member),
            Evidence::Batched(open) => {
                batch = Some(open);
                batched.push(member);
            }
            _ => {}
        }
    }
    let (mut tip, mut joined) = (base.clone(), Vec::new());
    let mut members = ready;
    if members.is_empty() {
        let all = review::batch::all(repo);
        let same = |l: &&review::batch::Loaded| {
            let theirs = l.batch.members.iter().map(|m| (&m.key, &m.sha));
            Some(&l.batch.key) == batch.as_ref()
                && l.batch.base == base
                && theirs.eq(batched.iter().map(|m| (&m.key, &m.sha)))
        };
        match all.iter().rev().find(same) {
            Some(l) => (tip, joined) = (l.batch.head.clone(), batched),
            None => members = batched,
        }
    }
    for m in members {
        // 충돌하는 과제는 병합할 때 사람이 푼다
        if let Some(next) = review::batch::join(git, &tip, &m.sha)? {
            tip = next;
            joined.push(m);
        }
    }
    // worker의 lint 결과를 그대로 쓰는 병합은 검사가 없다
    let reused = matches!(joined.as_slice(), [m] if m.again.is_empty() && group::records_only(git, &m.sha, &tip));
    if joined.is_empty() || reused {
        return Ok(None);
    }
    Ok(Some(Ahead {
        v: 1,
        id: format!("{}_{}", fullops_store::now(), std::process::id()),
        tools: stamps(repo, programs(git, &base).into_iter()),
        local,
        upstream,
        base,
        tip,
        members: joined,
        passed: None,
        at: fullops_store::now(),
    }))
}

/// 할 일이 있으면 뒤에서 미리 검사하게 한다. 알릴 세션이 없으면 백그라운드 병합처럼 띄우지 않는다. 실패해도 부른 명령은 그대로다.
pub(in crate::cmd) fn kick(ctx: &Ctx) {
    let start = || -> Result<(), CliError> {
        let repo = ctx.repo()?;
        if merge_jobs::lead_address().is_none() || group::unfit(repo) {
            return Ok(());
        }
        let state = load_state(ctx)?;
        let open = wanted(&state, fullops_store::now());
        let keys: Vec<TaskKey> = open.iter().filter_map(|c| c.key.clone()).collect();
        if keys.is_empty() || current(ctx, repo, &state, &keys)? {
            return Ok(());
        }
        let log = repo.shared().join("ahead.log");
        let args = ["merge", "--ahead"].map(String::from);
        merge_jobs::spawn_detached(&merge_jobs::self_exe()?, &args, &repo.root, &log)
    };
    if let Err(e) = start() {
        ctx.note(&format!(
            "검사를 미리 띄우지 못했습니다. 병합할 때 검사합니다: {}",
            e.message()
        ));
    }
}

/// 배정의 준비 커밋이 기본 브랜치를 움직여 미리 한 검사가 낡았으면 다시 띄운다.
pub(in crate::cmd) fn refresh(ctx: &Ctx) {
    if ctx.repo().is_ok_and(|repo| path(repo).is_file()) {
        kick(ctx);
    }
}

/// 지금 기본 브랜치에서 바로 이 과제들을 이미 검사했거나 검사하는 중인가.
fn current(ctx: &Ctx, repo: &Repo, state: &State, keys: &[TaskKey]) -> Result<bool, CliError> {
    let Some(now) = read(repo).filter(|a| a.holds(state, keys)) else {
        return Ok(false);
    };
    // 검사하던 프로세스가 죽었으면 잠금이 풀려 있다
    if now.passed.is_none() && lock(repo, Duration::ZERO).is_ok() {
        return Ok(false);
    }
    let config = ctx.config()?;
    let git = GitCli::cli(repo.root.clone());
    let local = git.rev_parse(&format!("refs/heads/{}", config.base)).yes();
    let upstream = upstream(&git, config);
    Ok(local.is_some_and(|local| now.stands_on(&local, upstream.as_ref())))
}

/// `fullops merge --ahead`: 뒤에서 도는 프로세스의 일. 결과는 `ahead.json`에만 남긴다.
pub(super) fn run(ctx: &Ctx) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    if group::unfit(repo) {
        return Ok(EXIT_OK);
    }
    // 받지 못해도 아는 데까지 검사한다: 원격이 달라졌으면 병합할 때 쓰지 않는다
    if let Err(e) = fetch(ctx, &git, config) {
        ctx.note(&e.message());
    }
    let covered = |next: &Ahead| read(repo).filter(|now| now.same(next));
    let _bench = match lock(repo, Duration::ZERO) {
        Ok(bench) => bench,
        // 다른 검사가 돈다. 같은 것이면 맡기고, 쓸 곳이 없어진 것이면 멈추게 한다
        Err(_) => {
            let Some(next) = plan(ctx, &git)? else {
                return Ok(EXIT_OK);
            };
            if covered(&next).is_some() {
                return Ok(EXIT_OK);
            }
            if let Some(old) = read(repo).filter(|a| a.passed.is_none()) {
                std::fs::write(old.stop_file(repo), "")?;
            }
            lock(repo, PATIENT)?
        }
    };
    let Some(mut next) = plan(ctx, &git)? else {
        return Ok(EXIT_OK);
    };
    if covered(&next).is_some_and(|now| now.passed.is_some()) {
        return Ok(EXIT_OK);
    }
    for entry in std::fs::read_dir(repo.shared())?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("ahead-") && name.ends_with(".stop") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    fullops_store::write_json(&path(repo), &next)?;
    let stop = next.stop_file(repo);
    let from = unchecked(&git, config, &next.base)?.unwrap_or_else(|| next.base.clone());
    let passed = group::check(ctx, &git, &from, &next, &stop);
    let kept = !stop.exists() && {
        let names: Vec<String> = programs(&git, &next.base);
        stamps(repo, names.into_iter()) == next.tools
    };
    match passed {
        Some(passed) if kept => {
            next.passed = Some(passed);
            fullops_store::write_json(&path(repo), &next)?;
        }
        _ => {
            let _ = std::fs::remove_file(path(repo));
        }
    }
    let _ = std::fs::remove_file(stop);
    Ok(EXIT_OK)
}

/// 검사 명령에 넘길 환경.
pub(super) fn stop_env(stop: &Path) -> (&'static str, String) {
    (STOP, path_text(stop))
}
