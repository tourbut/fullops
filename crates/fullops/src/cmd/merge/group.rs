//! 여러 과제를 한 번에 병합한다(설계 8.8절). 통합 후보 커밋을 만들어 등록된 검사를 **한 번** 돌리고, 통과한 것만 기본 브랜치에 넣는다.
//! 검사는 통합 워크트리(`../.fullops-integration-*`)에서 돈다: 그동안 기본 워크트리의 잠금을 풀어 lead가 배정을 이어 간다.
//! 검사가 실패하면 묶음을 반으로 나누어 다시 돌려 막힌 과제만 뺀다.

use super::super::merge_jobs::{JobResult, Options, one};
use super::*;
use fullops_core::model::{Config, Known, sha256_hex};
use fullops_store::LockGuard;
use serde::{Deserialize, Serialize};

/// 기본 워크트리의 잠금을 기다리는 시간. 뒤에서 도는 작업이라 넉넉히 기다린다.
const PATIENT: Duration = Duration::from_secs(3600);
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
];

struct Item {
    key: TaskKey,
    sha: Sha,
    completion: Completion,
    body: Vec<String>,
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
    /// 의존성 파일의 지문. 달라지면 `fit`을 다시 정한다.
    manifests: String,
    /// `false`면 여기서는 돌지 않는 검사가 기본 워크트리에서는 돈다(의존성이 없다 등). 기본 워크트리에서 돌린다.
    fit: Option<bool>,
}

enum Lint {
    Passed,
    Failed(String),
    /// 등록 명령이 이 PC에서 시작하지 못했다(LINT-ENV).
    Env(String),
}

/// 두 커밋 사이가 기록 파일뿐인가: 앞의 검사 결과를 그대로 쓴다.
fn records_only(git: &GitCli, from: &Sha, to: &Sha) -> bool {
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
fn started(git: &GitCli, config: &Config, state: &State, key: &TaskKey) -> bool {
    let sha = pick(state, Some(key), None, false).ok().and_then(|c| c.sha);
    let base = format!("refs/heads/{}", config.base);
    sha.is_some_and(|sha| git.is_ancestor(sha.as_str(), &base) == Known::Yes(true))
}

/// 과제마다 판정한다(M-02, M-04, M-05). 통과한 것과 나머지의 결과를 돌려준다.
fn sort_out(
    ctx: &Ctx,
    git: &GitCli,
    base: &GitCli,
    keys: &[TaskKey],
    opts: &Options,
) -> Result<(Vec<Item>, Vec<JobResult>), CliError> {
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    let before = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
    let (mut items, mut results) = (Vec::new(), Vec::new());
    for key in keys {
        let state = load_state(ctx)?;
        let judged = (|| {
            let completion = pick(&state, Some(key), None, false)?;
            let Some(sha) = completion.sha.clone() else {
                return Err(refused("M-02", "nosha", &[completion.id.as_str()]));
            };
            let mb = known(git.merge_base(before.as_str(), sha.as_str()), "merge-base")?;
            let candidate = Candidate {
                key,
                sha: &sha,
                completion: &completion,
                mb: &mb,
                accept_lint: opts.accept_lint.as_deref(),
                alone: false,
            };
            Ok(match gate(ctx, git, &state, &worktrees, &candidate)? {
                Gated::Pass { body, .. } => Some(Item {
                    key: key.clone(),
                    sha,
                    completion,
                    body,
                }),
                Gated::Wait => None,
            })
        })();
        match judged {
            Ok(Some(item)) => items.push(item),
            Ok(None) => results.push(JobResult::gathered(key)),
            Err(e) => results.push(refusal(key, &e)),
        }
    }
    Ok((items, results))
}

fn base_worktree(git: &GitCli, config: &Config) -> Result<GitCli, CliError> {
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
    let base = base_worktree(&git, config)?;
    let state = load_state(ctx)?;
    let (ready, fresh): (Vec<TaskKey>, Vec<TaskKey>) = keys
        .iter()
        .cloned()
        .partition(|k| started(&git, config, &state, k));
    let (items, results) = sort_out(ctx, &git, &base, &fresh, opts)?;
    let pass = ready.into_iter().chain(items.into_iter().map(|i| i.key));
    Ok((pass.collect(), results))
}

struct Group<'a> {
    ctx: &'a Ctx,
    git: &'a GitCli,
    base: &'a GitCli,
    /// 기본 워크트리의 잠금. 통합 워크트리에서 검사하는 동안 푼다.
    guard: Option<LockGuard>,
    /// 잠금을 풀지 않는다(기본 브랜치가 거듭 움직였거나 원격과 합친 커밋을 아직 검사하지 않았다).
    keep: bool,
    failed: Vec<(usize, String)>,
    env: Option<String>,
}

pub(in crate::cmd) fn run(
    ctx: &Ctx,
    keys: &[TaskKey],
    opts: &Options,
) -> Result<Outcome, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    let base = base_worktree(&git, config)?;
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
        failed: Vec::new(),
        env: None,
    };
    if base.rev_parse("MERGE_HEAD").yes().is_some() {
        let first = keys.first().map_or("", |k| k.as_str());
        return Err(refused("M-03", "merging", &[first]));
    }
    let k = fresh.first().map_or("", |k| k.as_str()).to_string();
    let rejoined = prepare(ctx, &git, &base, config, &k)?;
    // 원격과 합친 커밋은 아직 검사하지 않았다: 통합 기준 ref부터 검사하고, 끝까지 잠근다
    let from = match &rejoined {
        Some(_) => git.rev_parse(&config.base_ref()).yes(),
        None => None,
    };
    group.keep = from.is_some();
    let (items, mut judged) = sort_out(ctx, &git, &base, &fresh, opts)?;
    results.append(&mut judged);

    let mut landed: Vec<usize> = Vec::new();
    let mut linted = false;
    if !items.is_empty() {
        let mut tries = 0;
        let (before, tip) = loop {
            let before = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
            let all: Vec<usize> = (0..items.len()).collect();
            let (tip, good, conflicts) = group.build(&before, &items, &all)?;
            let done = |r: &JobResult| items.iter().any(|i| i.key == r.key);
            results.retain(|r| !done(r));
            for i in conflicts {
                results.push(JobResult::conflict(&items[i].key));
            }
            group.failed.clear();
            let single = matches!(good.as_slice(), [_]) && from.is_none();
            if good.is_empty() || (single && records_only(&git, &items[good[0]].sha, &tip)) {
                landed = good;
                break (before, tip);
            }
            linted = true;
            let (tip, good) = group.solve(&before, from.as_ref(), &items, good, tip)?;
            landed = good;
            // 검사하는 동안 배정의 준비 커밋(기록)만 더해졌으면 그 결과를 쓴다
            group.lock()?;
            let now = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
            if now == before || records_only(&git, &before, &now) {
                break (before, tip);
            }
            tries += 1;
            group.keep = tries >= RETRIES;
        };
        for (i, tail) in std::mem::take(&mut group.failed) {
            results.push(JobResult::failed(&items[i].key, &tail));
        }
        if let Some(tail) = &group.env {
            let told: Vec<TaskKey> = results.iter().map(|r| r.key.clone()).collect();
            let left = items.iter().filter(|i| !told.contains(&i.key));
            results.extend(left.map(|i| JobResult::env(&i.key, tail)));
            landed.clear();
        }
        if landed.is_empty()
            && let Some(local) = &rejoined
        {
            base.reset_keep(&base.repo_root, local.as_str())?;
        }
        if !landed.is_empty() {
            group.land(&before, &tip, &items, &landed, linted)?;
        }
    }
    let mut next = Vec::new();
    if !landed.is_empty() {
        let pushed = match (&config.remote, opts.no_push) {
            (Some(remote), false) => git.push(remote, &config.base).map_err(|e| e.to_string()),
            _ => Ok(()),
        };
        let state = load_state(ctx)?;
        let mut merged = Vec::new();
        for item in landed.iter().map(|&i| &items[i]) {
            let place = close(ctx, &git, &state, &item.key, &item.completion, &item.sha)?;
            results.push(match &pushed {
                Ok(()) => JobResult::merged(&item.key, &item.sha, place),
                Err(e) => JobResult::push_left(&item.key, e),
            });
            merged.push((&item.key, &item.completion, place));
        }
        group.guard = None;
        let dropped = results.iter().filter(|r| r.outcome != "merged");
        let dropped: Vec<TaskKey> = dropped.map(|r| r.key.clone()).collect();
        next.push(after(ctx, &git, &state, &merged, &dropped)?.next);
    }
    group.guard = None;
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
        let tail = match self.lint(from.unwrap_or(start), &tip)? {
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
    fn lint(&mut self, from: &Sha, tip: &Sha) -> Result<Lint, CliError> {
        let mut bench = self.bench(tip);
        if bench.fit != Some(false) {
            if !self.keep {
                self.guard = None;
            }
            let path = PathBuf::from(&bench.path);
            match run_lint(&path, from) {
                Ok(()) => {
                    bench.fit = Some(true);
                    self.save(&bench);
                    return Ok(Lint::Passed);
                }
                Err(tail) if bench.fit == Some(true) && !env_only(&path) => {
                    return Ok(Lint::Failed(tail));
                }
                Err(_) => {}
            }
        }
        self.lock()?;
        let root = &self.base.repo_root;
        let back = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
        let Some(here) = review::batch::join(self.git, &back, tip)? else {
            return Err(CliError::External(
                "검사하는 동안 기본 브랜치가 움직여 통합 후보와 충돌했습니다. 다시 실행합니다."
                    .into(),
            ));
        };
        self.base.merge(root, here.as_str(), MergeMode::FfOnly)?;
        let ran = run_lint(root, from);
        let env = ran.is_err() && env_only(root);
        self.base.reset_keep(root, back.as_str())?;
        Ok(match ran {
            Ok(()) => {
                if bench.fit.is_none() {
                    bench.fit = Some(false);
                    self.save(&bench);
                    self.ctx.note("이 레포의 검사는 통합 워크트리에서 돌지 않아 기본 워크트리에서 돌립니다. `fullops.toml`의 `[integration] setup`에 의존성을 까는 명령을 적으면 병합 중에도 배정할 수 있습니다.");
                }
                Lint::Passed
            }
            Err(tail) if env => Lint::Env(tail),
            Err(tail) => Lint::Failed(tail),
        })
    }

    fn save(&self, bench: &Bench) {
        if let Ok(repo) = self.ctx.repo() {
            let _ = fullops_store::write_json(&repo.shared().join("integration.json"), bench);
        }
    }

    /// 통합 워크트리를 `tip`에 맞춘다. 만들지 못하면 `fit`이 `false`다.
    fn bench(&self, tip: &Sha) -> Bench {
        self.set_up(tip).unwrap_or_else(|e| {
            self.ctx.note(&format!(
                "통합 워크트리를 준비하지 못해 기본 워크트리에서 검사합니다: {}",
                e.message()
            ));
            Bench {
                fit: Some(false),
                ..Bench::default()
            }
        })
    }

    fn set_up(&self, tip: &Sha) -> Result<Bench, CliError> {
        let (repo, config) = (self.ctx.repo()?, self.ctx.config()?);
        let main = super::super::dispatch::main_checkout(repo);
        let name = &sha256_hex(path_text(&repo.common_dir).as_bytes())[..8];
        let path = main
            .parent()
            .unwrap_or(&main)
            .join(format!(".fullops-integration-{name}"));
        let text = path_text(&path);
        let saved: Option<Bench> =
            fullops_store::read_json(&repo.shared().join("integration.json"))
                .yes()
                .flatten();
        let trees = known(self.git.ls_tree(tip.as_str()), "파일 목록")?;
        let manifests: String = trees
            .iter()
            .filter(|t| MANIFESTS.contains(&t.path.rsplit('/').next().unwrap_or_default()))
            .map(|t| format!("{} {}\n", t.path, t.oid))
            .collect();
        let manifests = sha256_hex(format!("{manifests}{:?}", config.integration_setup).as_bytes());
        let mut bench = saved.filter(|b| b.path == text).unwrap_or_default();
        let registered = known(self.git.worktrees(), "워크트리 목록")?;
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
            self.git.worktree_add_detached(&path, tip.as_str())?;
        }
        if !exists || bench.manifests != manifests {
            super::super::env::link_env(&main, &path);
            bench = Bench {
                path: text,
                manifests,
                fit: None,
            };
            if !config.integration_setup.is_empty() {
                let argv = &config.integration_setup;
                let out = fullops_ext::run(argv, &path, PATIENT, &[], None);
                if !out.ok() {
                    let why = out.stderr_text();
                    let why = why.lines().last().unwrap_or("응답 없음").to_string();
                    self.ctx
                        .note(&format!("`[integration] setup`이 실패했습니다: {why}"));
                    bench.fit = Some(false);
                }
            }
            self.save(&bench);
        }
        Ok(bench)
    }

    /// 검사를 통과한 과제들을 기본 브랜치에 넣는다(M-06, M-08). 넣은 글이 검사한 글과 기록 파일 말고 다르면 되돌린다.
    fn land(
        &self,
        before: &Sha,
        tip: &Sha,
        items: &[Item],
        which: &[usize],
        linted: bool,
    ) -> Result<(), CliError> {
        let root = &self.base.repo_root;
        let back = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
        let undo = |why: String| {
            let _ = self.base.reset_keep(root, back.as_str());
            CliError::External(format!(
                "{why} 기본 브랜치를 되돌렸습니다. 다시 실행합니다."
            ))
        };
        for item in which.iter().map(|&i| &items[i]) {
            match self.base.merge(root, item.sha.as_str(), MergeMode::NoEdit) {
                Ok(MergeOutcome::Done) => {}
                Ok(MergeOutcome::Conflict) => {
                    self.base.merge_abort(root)?;
                    return Err(undo(format!("{}를 넣다가 충돌했습니다.", item.key)));
                }
                Err(e) => return Err(undo(format!("{}를 넣지 못했습니다({e}).", item.key))),
            }
        }
        let head = known(self.base.rev_parse("HEAD"), "기본 브랜치 tip")?;
        if &head != tip && !records_only(self.git, tip, &head) {
            return Err(undo("넣은 글이 검사한 글과 다릅니다.".into()));
        }
        let state = load_state(self.ctx)?;
        let keys: Vec<&str> = which.iter().map(|&i| items[i].key.as_str()).collect();
        for item in which.iter().map(|&i| &items[i]) {
            let mut body = item.body.clone();
            body.push(match (linted, keys.len()) {
                (false, _) => "lint: worker의 lint 결과를 재사용했다".to_string(),
                (true, 1) => "lint: 병합 결과의 트리가 달라 병합 전에 한 번 실행했다".to_string(),
                (true, _) => format!(
                    "lint: {}을 모은 커밋에서 한 번 실행했다({}부터)",
                    keys.join(", "),
                    before.short(7)
                ),
            });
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
        Ok(())
    }
}
