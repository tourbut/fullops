//! `fullops merge`: 리뷰 판정, 병합, lint, push, 기록, 동기화(설계 8.8절).
//! 어느 단계에서 끊겨도 다시 실행하면 이어 간다: 병합 기록 커밋이 있으면 M-04~M-08을 건너뛴다.
//! 여러 과제와 백그라운드 병합은 `merge/group.rs`가 한 번에 검사해 넣는다.
//! 기록 커밋 없이 기본 브랜치에 들어와 있는 SHA(날것 `git merge`)는 push 전이면 M-04·M-05를 다시 판정한다.

pub(super) mod ahead;
pub(super) mod auto;
pub(super) mod group;
mod land;

use super::decision::{self, Ask};
use super::hold::{
    ack, archive_done, fetch, is_record, known, landing, load_state, mark_landed, pick, refused,
    sweep_old, task_key, value,
};
use super::lint::line as lint_line;
use super::lint::scope::Narrowed;
use super::merge_jobs;
use super::review::{self, Evidence};
use super::sync::{self, SyncReport};
use crate::assets;
use crate::cli::{CliError, Ctx, EXIT_OK, session_handle};
use crate::hook::changes::{self, GitGate};
use fullops_core::layout;
use fullops_core::memo;
use fullops_core::messages::merge as msg;
use fullops_core::model::{
    AckBy, Completion, Decision, DecisionId, DecisionStatus, Derived, Dispatch, DispatchId, Hold,
    Landing, Need, NeedAction, RoleKind, Sha, State, TaskKey, ack_by, orca_wakes, path_text,
    same_path,
};
use fullops_ext::{Git, GitCli, MergeMode, MergeOutcome, Worktree};
use lexopt::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn git_in(cwd: &Path, args: &[&str], timeout: Duration) -> fullops_ext::ProcResult {
    let argv: Vec<String> = std::iter::once("git")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    fullops_ext::run(&argv, cwd, timeout, &[("GIT_TERMINAL_PROMPT", "0")], None)
}

/// M-04에서 리뷰가 필요할 때의 표(설계 8.8절). `role`은 그 보고를 쓴 역할, `design`은 그것이 설계 역할일 때의 route class다(수정 배정 안내).
fn review_gate(
    ctx: &Ctx,
    state: &State,
    key: &TaskKey,
    need: &Need,
    role: &str,
    design: &str,
) -> Result<(), CliError> {
    let repo = ctx.repo()?;
    let (k, short) = (key.as_str(), need.head.short(7));
    match review::evidence(repo, key, &need.base, &need.head) {
        Evidence::Accepted | Evidence::Waived => return Ok(()),
        Evidence::Rejected => return Err(refused("M-04", "rejected", &[k, short, role, design])),
        Evidence::Unfinished => return Err(refused("M-04", "unfinished", &[k, short])),
        Evidence::None | Evidence::Recheck | Evidence::Batched(_) => {}
    }
    // 과제 선택 권한이 켜진 RSI 과제는 사람을 기다리지 않고 리뷰를 받는다. 리뷰 면제(waive)는 그때도 사람만 한다
    // 묶음에서 이미 물은 과제의 재리뷰도 다시 묻지 않는다
    if need.action == NeedAction::Review
        || super::rsi::agent_task(ctx, k)
        || review::batch::reviewed(repo, key)
    {
        // 안내 경로(리뷰를 받으라는 첫 거절)는 사유를 갈라 RSI 후보에서 뺀다
        crate::usage::set_reason("M-04:auto".into());
        return Err(refused("M-04", "auto", &[k, short, &need.reason]));
    }
    let now = fullops_store::now();
    // 그 SHA에 묶인 결정(버린 것은 뺀다)
    let bound = |d: &&Decision| review::asks_review(d, &need.head);
    let ask = |id: &DecisionId| CliError::Human {
        decision: Some(id.clone()),
        message: msg::human(
            "M-04",
            "ask",
            &[k, short, &need.reason, id.as_str(), need.head.as_str()],
        ),
    };
    match state.decisions.iter().rev().find(bound) {
        Some(d) if d.status == DecisionStatus::Answered => {
            let skip = d.answer.as_deref().map(str::trim) == Some("생략");
            let case = if skip { "skip" } else { "proceed" };
            crate::usage::set_reason(format!("M-04:{case}"));
            Err(refused("M-04", case, &[k, short, d.id.as_str()]))
        }
        Some(d) if !decision::expired(d, now) => Err(ask(&d.id)),
        stale => {
            let stale = stale.map(|d| d.id.clone());
            let origin = fullops_store::read_route(repo, key)
                .yes()
                .flatten()
                .map(|r| r.origin);
            let question = format!(
                "{k} {short}: {} 진행할까요? 판정 사유: {} 예상 비용: 리뷰 worker 한 번(코드 파일 {}개, {}줄).",
                decision::ASKS_REVIEW,
                need.reason,
                need.code_files,
                need.code_lines
            );
            let floor = decision::floor(repo);
            let id = ctx.update_state(None, |state| {
                // 만료된 결정은 답을 받을 수 없으므로 닫고 다시 묻는다
                let old = |d: &&mut Decision| Some(&d.id) == stale.as_ref();
                if let Some(old) = state.decisions.iter_mut().find(old) {
                    old.status = DecisionStatus::Dropped;
                    old.drop_reason = Some("만료".into());
                    old.closed_at = Some(now);
                }
                let ask = Ask {
                    key: Some(key.clone()),
                    question,
                    options: vec!["진행".into(), "생략".into()],
                    blocks: vec![k.to_string()],
                    sha: Some(need.head.clone()),
                    origin,
                    ..Ask::default()
                };
                decision::open(state, ask, now, floor)
            })?;
            Err(ask(&id))
        }
    }
}

/// 병합 전 판정(M-04, M-05)의 결과.
pub(super) enum Gated {
    /// 병합 기록에 적을 줄과 지도 줄. `again`은 worker가 좁혀서 건너뛴 명령이 있는 통과다.
    Pass {
        body: Vec<String>,
        map: Vec<String>,
        again: Vec<Narrowed>,
    },
    /// 묶음 리뷰를 기다린다. 거절이 아니다.
    Wait,
}

/// 합친 결과를 어떻게 검사하는가(M-07). 기준과 설정은 언제나 `from`의 것이다.
pub(super) struct Check {
    pub from: Sha,
    /// worker가 좁혀서 건너뛴 명령이 있는 통과들. 그 명령을 함께 돌린다.
    pub again: Vec<Narrowed>,
}

/// 판정할 과제 하나.
pub(super) struct Candidate<'a> {
    pub key: &'a TaskKey,
    pub sha: &'a Sha,
    pub completion: &'a Completion,
    /// 병합할 변경의 시작.
    pub mb: &'a Sha,
    pub accept_lint: Option<&'a str>,
    /// 모으지 않고 이 과제만 리뷰한다.
    pub alone: bool,
    /// 미리 한 검사가 같은 두 커밋에서 셈해 둔 리뷰 필요 판정.
    pub need: Option<&'a Need>,
}

/// M-04와 M-05. 리뷰가 필요한데 함께 리뷰할 다른 일이 있으면 모아 둔다.
pub(super) fn gate(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    worktrees: &[Worktree],
    c: &Candidate,
) -> Result<Gated, CliError> {
    let (repo, config, k) = (ctx.repo()?, ctx.config()?, c.key.as_str());
    let role = c.completion.role.as_ref();
    let design = review::design_class(repo, config, c.key, role).unwrap_or_default();
    // RSI 과제는 범위 검사를 통과해야 한다(설계 8.16절). 레저에 없는 과제는 그대로 지나간다
    super::rsi::merge_gate(ctx, state, k, c.mb.as_str(), c.sha.as_str())?;
    let (need, fell_back) = match c.need {
        Some(need) => (need.clone(), false),
        None => review::need_for(git, c.mb, c.sha)?,
    };
    if fell_back {
        ctx.note("기준 시점 설정을 읽지 못해 기본값을 썼습니다.");
    }
    let need = review::incremental(repo, git, c.key, need)?;
    if need.required {
        let evidence = review::evidence(repo, c.key, &need.base, &need.head);
        // 이미 그 SHA로 사람에게 물었으면 그 결정의 흐름을 끝까지 간다
        let asked = || {
            let bound = |d: &Decision| review::asks_review(d, c.sha);
            state.decisions.iter().any(bound)
        };
        // 보고에 표시하기 전에 끊긴 묶음은 아무도 리뷰하지 않는다: 기다리지 않고 새로 리뷰한다
        let marked = |batch: &TaskKey| {
            let of = |c: &Completion| c.gathered().and_then(|g| g.key);
            state
                .completions
                .iter()
                .any(|c| of(c).as_ref() == Some(batch))
        };
        let gathers = match evidence {
            Evidence::Batched(batch) if marked(&batch) => return Ok(Gated::Wait),
            Evidence::Recheck => !c.alone,
            Evidence::None | Evidence::Batched(_) => {
                !c.alone && !asked() && review::batch::gathers(state, git, c.key, &need)
            }
            _ => false,
        };
        if gathers {
            review::batch::gather(ctx, git, c.completion, c.key, &need)?;
            return Ok(Gated::Wait);
        }
        review_gate(
            ctx,
            state,
            c.key,
            &need,
            role.map_or("", |r| r.as_str()),
            &design,
        )?;
    }
    let mut body = vec![format!("리뷰 판정: {}", need.reason)];
    let map = review::map_lines(&repo.root, git, c.mb.as_str(), c.sha.as_str());
    body.extend(map.iter().cloned());
    let again = if let Some(reason) = c.accept_lint {
        body.push(format!("lint 증거 없이 병합: {reason}"));
        Vec::new()
    } else {
        match skipped(git, state, worktrees, c.completion, c.mb, c.sha) {
            Some(passes)
                if need.code_files == 0
                    || lint_ok(git, state, worktrees, c.completion, c.mb, c.sha) =>
            {
                passes
            }
            _ => return Err(refused("M-05", "", &[k, c.sha.short(7), &config.base])),
        }
    };
    Ok(Gated::Pass { body, map, again })
}

/// 모은 과제를 리뷰할 때가 됐으면 묶음을 열고, 아니면 기다린다고 알린다. 돌려준 글은 아직 출력하지 않은 것이다.
pub(super) fn gathered(
    ctx: &Ctx,
    git: &GitCli,
) -> Result<Option<(String, serde_json::Value)>, CliError> {
    let state = load_state(ctx)?;
    let due = review::batch::due(ctx, git, &state);
    if due.is_some() || fullops_core::batch::open(&state).is_some() {
        if let Some(why) = due {
            ctx.note(&format!("{why}. 모은 과제의 리뷰를 시작합니다."));
        }
        return review::batch::start(ctx, git);
    }
    let waiting = fullops_core::batch::waiting(&state);
    let keys: Vec<&TaskKey> = waiting.iter().filter_map(|c| c.key.as_ref()).collect();
    let list: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
    Ok(Some((
        format!(
            "리뷰를 모으는 중: {}. 병합하지 않았습니다. 다른 과제가 끝나거나 상한이 차면 한 번에 리뷰합니다. 기다릴 것이 남았으면 턴을 끝냅니다. 지금 리뷰하려면 `fullops review batch`",
            list.join(", ")
        ),
        json!({ "gathered": true, "waiting": keys }),
    )))
}

/// 기본 워크트리에 커밋을 넣는 동안의 잠금. `dispatch`의 준비 커밋과 병합이 서로의 커밋을 되돌리지 않게 한다.
/// 앞선 검사가 끊겨 기본 워크트리가 검사하던 커밋에 남아 있으면 먼저 기본 브랜치로 되돌린다.
pub(super) fn landing_lock(
    repo: &fullops_store::Repo,
    wait: Duration,
) -> Result<fullops_store::LockGuard, CliError> {
    let guard = fullops_store::lock::acquire(&repo.shared().join("landing.lock"), wait).map_err(
        |e| match e {
            // 쥔 병합은 검사 차례를 기다리는 중일 수도 있다
            fullops_store::StoreError::LockBusy => {
                let line = lint_line::summary(repo).map_or_else(String::new, |line| {
                    format!(" 그 병합은 검사 차례를 기다리는 중일 수 있습니다. {line}")
                });
                CliError::External(format!(
                    "기본 워크트리에서 다른 병합의 검사가 도는 중입니다. 끝난 뒤 다시 실행합니다.{line}"
                ))
            }
            other => other.into(),
        },
    )?;
    come_back(repo)?;
    Ok(guard)
}

/// 이 체크아웃이 기본 워크트리면, 여기에 커밋하는 동안 병합과 같은 잠금을 잡는다. 다른 체크아웃은 병합과 엇갈리지 않으므로 `None`이다.
pub(super) fn base_lock(ctx: &Ctx) -> Result<Option<fullops_store::LockGuard>, CliError> {
    let (repo, base) = (ctx.repo()?, &ctx.config()?.base);
    let here = fullops_store::head(repo)?;
    let here = matches!(here, fullops_core::model::HeadRef::Branch(b) if &b == base);
    here.then(|| landing_lock(repo, fullops_store::CLI_WAIT))
        .transpose()
}

/// 검사가 끊겨 기본 워크트리가 브랜치에서 떨어진 채 남았으면 그 사실을 알리는 글. git을 부르지 않는다.
pub(super) fn left_apart(repo: &fullops_store::Repo) -> Option<String> {
    let parked = fullops_store::parked(repo)?;
    // 잠금이 잡혀 있으면 아직 검사하는 중이다
    let lock = repo.shared().join("landing.lock");
    let _free = fullops_store::lock::acquire(&lock, Duration::ZERO).ok()?;
    let here = fullops_store::discover(&parked.root).ok().flatten()?;
    let head = fullops_store::raw_head(&here).ok()?;
    matches!(head, fullops_core::model::HeadRef::Detached(_)).then(|| {
        format!(
            "병합의 검사가 끊겨 기본 워크트리({})가 `{}`에서 떨어져 있습니다. 여기에 커밋하지 말고 하던 `fullops merge`를 다시 실행합니다. 먼저 `{1}`로 돌아온 뒤 다시 검사합니다.",
            path_text(&parked.root),
            parked.branch
        )
    })
}

/// 검사하느라 떼어 둔 기본 워크트리를 기본 브랜치로 되돌린다. 이미 브랜치에 있으면 표시만 지우고 `false`다.
/// 그 사이에 생긴 커밋이나 함께 옮길 수 없는 변경이 있으면 아무것도 건드리지 않고 멈춰 알린다.
fn come_back(repo: &fullops_store::Repo) -> Result<bool, CliError> {
    let Some(parked) = fullops_store::parked(repo) else {
        return Ok(false);
    };
    let (root, branch) = (&parked.root, &parked.branch);
    let here = fullops_store::discover(root).ok().flatten();
    let forget = || std::fs::remove_file(repo.parked_path());
    let at = match here.map(|r| fullops_store::raw_head(&r)) {
        Some(Ok(fullops_core::model::HeadRef::Detached(at))) => at,
        Some(Err(e)) => return Err(e.into()),
        Some(Ok(_)) | None => {
            forget()?;
            return Ok(false);
        }
    };
    let path = path_text(root);
    if at != parked.at {
        return Err(CliError::External(format!(
            "검사하는 동안 기본 워크트리({path})에 다른 커밋이 생겼습니다({}). 그 커밋과 `{branch}`는 건드리지 않았고 병합하지 않았습니다. 남길 커밋이면 `git switch {branch}` 뒤 `git cherry-pick {}..{at}`으로 옮기고, 아니면 `git switch {branch}`만 한 뒤 다시 실행합니다.",
            at.short(7),
            parked.at.short(12)
        )));
    }
    let out = git_in(
        root,
        &["checkout", "--quiet", branch, "--"],
        Duration::from_secs(300),
    );
    if !out.ok() {
        let git = GitCli::cli(root.clone());
        let trees = git.worktrees().yes().unwrap_or_default();
        let taken = trees
            .iter()
            .find(|w| w.branch.as_ref() == Some(branch) && !same_path(&path_text(&w.path), &path));
        let left = git.status(None).yes().unwrap_or_default();
        let left: Vec<String> = left.into_iter().map(|e| e.path).take(5).collect();
        let why = out.stderr_text();
        let why = why.lines().next().unwrap_or_default();
        let kept = format!("`{branch}`는 건드리지 않았고 병합하지 않았습니다.");
        return Err(CliError::External(match taken {
            Some(w) => format!(
                "검사하는 동안 다른 워크트리({})가 `{branch}`를 꺼내 기본 워크트리({path})가 돌아오지 못했습니다. {kept} 그 워크트리에서 `git switch --detach`를 한 뒤 다시 실행합니다.",
                path_text(&w.path)
            ),
            None if left.is_empty() => {
                format!("기본 워크트리({path})가 `{branch}`로 돌아오지 못했습니다. {kept} {why}")
            }
            None => format!(
                "검사하는 동안 기본 워크트리({path})의 파일이 바뀌어 `{branch}`로 돌아오지 못했습니다({}). 그 변경과 {kept} 쓰던 글이면 다른 곳에 옮기고, 검사 명령이 고친 것이면 `git restore -- <파일>`로 되돌린 뒤 다시 실행합니다. 검사 명령이 매번 고치는 파일이면 함께 병합은 늘 여기서 멈춥니다. `fullops merge <KEY> --foreground`로 하나씩 병합하고, 과제마다 그 전에 고쳐진 파일을 되돌립니다. {why}",
                left.join(", ")
            ),
        }));
    }
    forget()?;
    Ok(true)
}

/// 기본 브랜치를 `to`로 되돌린다. 끝이 이 명령이 만든 `ours`가 아니면 그 사이에 누가 커밋한 것이라 손대지 않는다.
fn roll_back(base: &GitCli, ours: &Sha, to: &Sha) -> Result<(), CliError> {
    let now = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
    if &now != ours {
        return Err(CliError::External(format!(
            "그 사이 기본 브랜치에 다른 커밋({})이 생겨 되돌리지 않았습니다. 다시 실행하면 원격에 없는 커밋을 모두 다시 검사합니다.",
            now.short(7)
        )));
    }
    Ok(base.reset_keep(&base.repo_root, to.as_str())?)
}

/// 그 과제에 답을 기다리는 결정.
fn asked<'a>(
    state: &'a State,
    key: &'a TaskKey,
    sha: &'a Sha,
) -> impl Iterator<Item = &'a Decision> {
    state.decisions.iter().filter(move |d| {
        d.status == DecisionStatus::Open
            && (d.key.as_ref() == Some(key)
                || d.sha.as_ref() == Some(sha)
                || d.blocks.iter().any(|b| b == key.as_str()))
    })
}

/// 병합을 부를 때 이미 있던 전체 보류와 열린 결정. 과제마다 적고, 적지 않은 과제는 아무것도 없던 것으로 본다.
/// 시각으로 가르지 않는다: 초 단위라 부르기 바로 전에 연 결정과 부른 뒤에 연 결정이 같은 시각일 수 있다.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Seen(BTreeMap<TaskKey, Before>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Before {
    decisions: Vec<DecisionId>,
    gate: Option<Hold>,
}

impl Seen {
    fn of(state: &State, keys: &[TaskKey]) -> Self {
        let open = state.decisions.iter();
        let open = open.filter(|d| d.status == DecisionStatus::Open);
        let before = Before {
            decisions: open.map(|d| d.id.clone()).collect(),
            gate: state.merge_gate.clone(),
        };
        Self(keys.iter().map(|k| (k.clone(), before.clone())).collect())
    }

    pub fn now(ctx: &Ctx, keys: &[TaskKey]) -> Result<Self, CliError> {
        Ok(Self::of(&load_state(ctx)?, keys))
    }

    /// 함께 넣을 다른 작업이 본 것을 더한다.
    pub fn join(&mut self, other: &Self) {
        self.0.extend(other.0.clone());
    }
}

/// 검사하는 동안 이 과제를 멈추게 한 일: 보류, 바뀐 보고, `seen`에 없던 전체 보류와 결정. 넣기 바로 전에 지금의 기록으로 본다.
fn halted(state: &State, key: &TaskKey, sha: &Sha, seen: &Seen) -> Result<(), CliError> {
    let before = seen.0.get(key).cloned().unwrap_or_default();
    let k = key.as_str();
    let now = state.completions.iter().filter(|c| {
        c.key.as_ref() == Some(key) && c.sha.as_ref() == Some(sha) && c.landed_at.is_none()
    });
    if now
        .clone()
        .any(|c| c.hold.is_some() && c.gathered().is_none())
    {
        return Err(refused("M-02", "held", &[k]));
    }
    if now.count() == 0 {
        return Err(refused("M-02", "changed", &[k]));
    }
    if let Some(gate) = &state.merge_gate
        && before.gate.as_ref() != Some(gate)
    {
        return Err(refused("M-02", "gate", &[k, &gate.reason]));
    }
    if let Some(d) = asked(state, key, sha).find(|d| !before.decisions.contains(&d.id)) {
        return Err(refused("M-02", "asked", &[k, d.id.as_str()]));
    }
    Ok(())
}

/// lint 결과에 닿지 않는 `.fullops/` 기록 파일인가: `PLANS.md`, 인박스, RSI 기록, 과제 폴더 바로 아래 파일(회차 기록·route·요청).
/// lint 설정(`config/`)·지침·문서·양식과 과제의 `qa/`·`reviews/`(lint가 검사한다)는 아니다.
fn record_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix(".fullops/") else {
        return false;
    };
    rest == "PLANS.md"
        || rest.starts_with("inbox/")
        || rest.starts_with("rsi/")
        || rest
            .strip_prefix("tasks/")
            .and_then(|t| t.split_once('/'))
            .is_some_and(|(_, file)| !file.contains('/'))
}

/// M-05: `reported.lint_head`가 SHA를 덮는가. 아니면 worker 워크트리의 `lint/pass.json`이 덮는가.
/// `mb`는 병합할 변경의 시작(merge-base)이다. `done`이 범위를 확인하지 않은 `pass.json`은 `mb`부터 검사한 것만 받는다.
/// 보고가 다른 커밋의 통과를 가리키면 그 `pass.json`이 [`exact_pass`]이기도 해야 한다.
/// 어느 쪽이든 `paths`를 견준 시작점(`paths_from`)이 지금 기본 브랜치에 있어야 한다. 되돌린 병합을 합친 과제는 그 변경이 검사에서 빠졌다.
/// 덮어도 건너뛴 명령이 있을 수 있다: 그것은 [`skipped`]가 본다.
fn lint_ok(
    git: &GitCli,
    state: &State,
    worktrees: &[Worktree],
    completion: &Completion,
    mb: &Sha,
    sha: &Sha,
) -> bool {
    let dispatch = completion.dispatch.as_ref();
    let report = dispatch.and_then(|id| state.dispatch(id)?.reported.as_ref());
    let reported = report.and_then(|r| r.lint_head.clone());
    let in_base = |from: &str| git.is_ancestor(from, mb.as_str()).yes() == Some(true);
    let scoped = report.and_then(|r| r.extra.get("paths_from"));
    if reported
        .as_ref()
        .is_some_and(|h| review::covers(git, h, sha))
        && scoped.is_none_or(|from| from.as_str().is_some_and(in_base))
    {
        return true;
    }
    worker_repo(state, worktrees, completion).is_some_and(|repo| {
        let mut gate = GitGate::cli(git.repo_root.clone());
        let pass = changes::pass_covers(&mut gate, &repo, sha, Some(mb));
        let proof = fullops_store::read_lint_proof(&repo).yes().flatten();
        let (Some(pass), Some(proof)) = (pass.yes().flatten(), proof) else {
            return false;
        };
        proof.pass == pass
            && proof
                .paths_from
                .as_ref()
                .is_none_or(|m| in_base(m.as_str()))
            && (reported.is_none() || exact_pass(git, &proof, mb, sha))
    })
}

/// 그 보고를 쓴 worker의 체크아웃: 배정의 워크트리, 배정이 없으면 그 브랜치를 꺼낸 워크트리.
fn worker_repo(
    state: &State,
    worktrees: &[Worktree],
    completion: &Completion,
) -> Option<fullops_store::Repo> {
    let of_branch = |w: &&Worktree| w.branch.is_some() && w.branch == completion.branch;
    let dispatch = completion.dispatch.as_ref();
    let path = dispatch
        .and_then(|id| state.dispatch(id))
        .map(|d| PathBuf::from(&d.worktree))
        .or_else(|| worktrees.iter().find(of_branch).map(|w| w.path.clone()));
    path.and_then(|path| fullops_store::discover(&path).ok().flatten())
}

/// `sha`까지의 검사 가운데 좁힌 `paths` 탓에 건너뛴 명령이 있는 통과들. 그 명령은 병합이 합친 결과에서 돌린다.
/// 증거를 묻지 않는 과제(코드 파일이 0)에도 본다: `done`의 검사가 통과했다고 보고 넘어온 것이다.
/// 이 과제의 통과만 보지 않는다. 아직 기본 브랜치에 없는 앞 회차나 앞 과제의 커밋이 담겨 있으면 그 보고의 것도 함께 들어간다.
/// 좁혔다고 적혀 있는데 그 기록을 읽지 못하면 `None`이다. 다만 그 뒤에 바로 이 변경을 검사한 통과([`exact_pass`])가 있으면 그것을 따른다.
fn skipped(
    git: &GitCli,
    state: &State,
    worktrees: &[Worktree],
    completion: &Completion,
    mb: &Sha,
    sha: &Sha,
) -> Option<Vec<Narrowed>> {
    let within =
        |old: &Sha, new: &Sha| git.is_ancestor(old.as_str(), new.as_str()).yes() == Some(true);
    let open = |key: Option<&TaskKey>| {
        let mut all = state.completions.iter();
        all.any(|c| c.landed_at.is_none() && c.key.as_ref() == key)
    };
    let reports = state.dispatches.iter();
    let reports = reports.filter_map(|d| Some((Some(&d.key), d.reported.as_ref()?)));
    let reports = reports.map(|(key, r)| (key, &r.sha, &r.extra));
    // 배정 없이 한 완료 보고는 completion에 적혀 있다
    let direct = state.completions.iter();
    let direct = direct.filter_map(|c| Some((c.key.as_ref(), c.sha.as_ref()?, &c.extra)));
    let proof = worker_repo(state, worktrees, completion)
        .and_then(|repo| fullops_store::read_lint_proof(&repo).yes().flatten());
    let pass = |at: &Sha, extra: &fullops_core::model::Extra| {
        let sha = |name: &str| Sha::new(extra.get(name)?.as_str()?).ok();
        match extra.get("recheck_from")?.is_null() {
            true => Some(None),
            false => Some(Some(Narrowed {
                base: sha("recheck_from")?,
                main: sha("paths_from")?,
                head: at.clone(),
            })),
        }
    };
    let mut again = Vec::new();
    for (key, at, extra) in reports.chain(direct) {
        // `mb`가 `sha`면 이미 들어와 있어 커밋으로는 무엇이 새 것인지 모른다: 아직 닫지 않은 과제의 것을 본다
        let new = || match mb == sha {
            true => open(key),
            false => !within(at, mb),
        };
        if extra.contains_key("paths_from") && within(at, sha) && new() {
            match pass(at, extra) {
                Some(pass) => again.extend(pass),
                None if proof.as_ref().is_some_and(|p| exact_pass(git, p, mb, sha)) => {}
                None => return None,
            }
        }
    }
    if let Some(proof) = &proof
        && let (Some(base), Some(main)) = (proof.recheck_from(), &proof.paths_from)
        && review::covers(git, &proof.pass.head, sha)
    {
        again.push(Narrowed {
            base: base.clone(),
            main: main.clone(),
            head: proof.pass.head.clone(),
        });
    }
    Some(again)
}

/// 이미 들어와 있는 `sha`가 들어오기 전의 기본 브랜치 tip. 병합 커밋 없이(ff) 들어왔으면 worker가 마지막으로 합친 기본 브랜치의 커밋으로 본다.
fn entered(git: &GitCli, base: &Path, sha: &Sha, again: &[Narrowed]) -> Option<Sha> {
    let range = format!("{sha}..HEAD");
    let argv = ["rev-list", "--first-parent", "--parents", &range];
    let log = git_in(base, &argv, Duration::from_secs(30)).stdout_text();
    let joined = log.lines().find_map(|line| {
        let mut commits = line.split(' ').skip(1);
        let first = commits.next()?;
        commits
            .any(|c| c == sha.as_str())
            .then(|| first.to_string())
    });
    let newer = |a: Sha, b: Sha| match git.is_ancestor(a.as_str(), b.as_str()).yes() {
        Some(true) => b,
        _ => a,
    };
    let main = again.iter().map(|pass| pass.main.clone()).reduce(newer);
    joined.and_then(|first| Sha::new(first).ok()).or(main)
}

/// 보고 뒤에 남은 통과가 병합할 바로 그 변경의 것인가: head·base·설정 지문·시험 레벨이 모두 같고 검사한 폴더가 깨끗했다.
fn exact_pass(git: &GitCli, proof: &fullops_core::model::LintProof, mb: &Sha, sha: &Sha) -> bool {
    let at = |path: &str| (mb.to_string(), path.to_string());
    let items = [at(layout::lint_json()), at(layout::config_toml())];
    let Some(blobs) = git.show_blobs(&items).yes() else {
        return false;
    };
    let blob = |i: usize| blobs.get(i).and_then(|b| b.as_deref());
    let toml = blob(1).map(|b| String::from_utf8_lossy(b).into_owned());
    let pass = &proof.pass;
    proof.clean
        && pass.head == *sha
        && pass.base == *mb
        && pass.config_sha256 == fullops_core::lint_rules::config_sha256(blob(0), assets::LINT_JSON)
        && pass.test_level == fullops_store::baseline(toml.as_deref()).test_level
}

/// 통합 기준 ref 위에 검사한 기록이 없는 변경이 쌓여 있으면 그 ref의 커밋. 다음 병합과 함께 push되므로 거기부터 검사한다.
/// 첫 부모 줄기의 마지막 병합 기록까지는 `fullops merge`가 검사한 것이다. 배정이 커밋하는 기록 파일은 검사할 것이 아니다.
fn unchecked(
    git: &GitCli,
    config: &fullops_core::model::Config,
    tip: &Sha,
) -> Result<Option<Sha>, CliError> {
    let Some(upstream) = ahead::upstream(git, config).filter(|up| up != tip) else {
        return Ok(None);
    };
    let argv = [
        "log",
        "--first-parent",
        "--max-count=1",
        "--format=%H",
        "--grep=^fullops: 병합 기록 ",
        &format!("{upstream}..{tip}"),
    ];
    let log = git_in(&git.repo_root, &argv, Duration::from_secs(30));
    let seen = Sha::new(log.stdout_text().trim()).unwrap_or_else(|_| upstream.clone());
    let names = known(git.diff_names(seen.as_str(), tip.as_str()), "바뀐 파일")?;
    let ours = |p: &String| {
        record_path(p) || (p.starts_with(".fullops/tasks/") && p.ends_with("/qa/report.md"))
    };
    Ok((!names.iter().all(ours)).then_some(upstream))
}

/// 앞선 커밋까지 검사하다 실패했을 때 그 과제만 탓하지 않게 붙이는 글.
fn blame_earlier(from: &Sha, tail: &str) -> String {
    format!(
        "(원격에 없고 검사한 기록도 없는 앞선 커밋이 있어 {}부터 검사했습니다. 그 커밋의 문제일 수 있습니다) {tail}",
        from.short(7)
    )
}

/// `base`에서 `fullops lint --from <시작점>`을 돌린다(M-07). 실패하면 출력의 끝 몇 줄을 돌려준다.
/// 같은 체크아웃의 다른 lint 때문에 시작하지 못한 것은 검사의 실패가 아니다: 그것이 끝나기를 기다려 다시 돌린다.
/// `seat`는 부르기 전에 얻은 대기열의 자리다. 있으면 그 lint는 줄을 서지 않는다: 부른 쪽을 기다리지 않고, 기다린 시간이 아래 제한에 들지 않는다.
fn run_lint(
    ctx: &Ctx,
    base: &Path,
    check: &Check,
    env: &[(&str, &str)],
    seat: Option<&fullops_store::queue::Place>,
) -> Result<(), String> {
    let stopped = || {
        let mut stop = env.iter().filter(|(name, _)| *name == ahead::STOP);
        stop.any(|(_, path)| Path::new(path).exists())
    };
    let repo = fullops_store::discover(base).ok().flatten();
    // 띄우기 전에 본다: 기다리는 동안 되풀이해 띄우면 그 종료가 오류로 사용 기록에 쌓인다
    let busy = || {
        repo.as_ref()
            .is_some_and(|r| super::lint::busy(r, seat.is_some()))
    };
    let mut told = false;
    while busy() || !lint_once(base, check, env, seat)? {
        if stopped() {
            return Err(super::lint::BUSY.into());
        }
        if !told {
            told = true;
            ctx.note(&format!(
                "병합의 검사가 기다립니다: {}에서 다른 `fullops lint`가 돌거나 차례를 기다리는 중입니다. 그것이 끝나면 스스로 시작합니다.",
                path_text(base)
            ));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

/// 한 번 돌린다. 다른 lint 때문에 시작하지 못했으면 `false`다.
fn lint_once(
    base: &Path,
    check: &Check,
    env: &[(&str, &str)],
    seat: Option<&fullops_store::queue::Place>,
) -> Result<bool, String> {
    let mut env = env.to_vec();
    let seated = seat.and_then(|_| fullops_store::discover(base).ok().flatten());
    let seated = seated.map(|repo| lint_line::seated_env(&repo));
    env.extend(seated.as_ref().map(|(name, at)| (*name, at.as_str())));
    // 시작하지 못하고 끝나면 lint가 옛 결과를 지우지 못한다: 앞선 결과를 이번 것으로 읽지 않게 먼저 지운다
    if let Some(repo) = fullops_store::discover(base).ok().flatten() {
        let _ = std::fs::remove_file(repo.lint_dir().join("result.json"));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut argv = vec![
        exe.to_string_lossy().into_owned(),
        "lint".into(),
        "--from".into(),
        check.from.to_string(),
    ];
    let again = check.again.iter();
    argv.extend(again.flat_map(|pass| ["--recheck".into(), pass.to_string()]));
    let out = fullops_ext::run(&argv, base, Duration::from_secs(3600), &env, None);
    if out.ok() {
        return Ok(true);
    }
    let text = format!("{}{}", out.stdout_text(), out.stderr_text());
    // 검사가 실패하면 종료 코드가 2다: 명령의 출력에 같은 글이 있어도 섞이지 않는다
    if out.status == fullops_ext::ProcStatus::Exited(1) && text.contains(super::lint::BUSY) {
        return Ok(false);
    }
    let mut tail: Vec<&str> = text.lines().rev().take(5).collect();
    tail.reverse();
    let tail = tail.join(" / ");
    Err(match lint_result(base).and_then(|r| skipped_failure(&r)) {
        Some(note) => format!("{note} {tail}"),
        None => tail,
    })
}

/// worker가 건너뛰어 병합이 돌린 명령이 실패했으면 붙일 글. 과제와 무관하게 기본 브랜치에서도 실패하는 것일 수 있다.
fn skipped_failure(result: &fullops_core::model::LintResult) -> Option<String> {
    use fullops_core::model::LintStatus::{Passed, Skipped};
    let bad = result
        .commands
        .iter()
        .filter(|c| result.rechecked.contains(&c.name) && !matches!(c.status, Passed | Skipped));
    let bad: Vec<_> = bad.collect();
    let names: Vec<&str> = bad.iter().map(|c| c.name.as_str()).collect();
    let runs = bad.iter().map(|c| match c.cwd.as_str() {
        "." | "" => format!("`{}`", c.run.join(" ")),
        cwd => format!("`{}`({cwd}에서)", c.run.join(" ")),
    });
    let runs: Vec<String> = runs.collect();
    (!bad.is_empty()).then(|| msg::skipped_failed(&names.join(", "), &runs.join(", ")))
}

/// 병합 뒤 lint의 실패가 실행 환경뿐인가(LINT-ENV): 오류는 없고 시작하지 못한 명령만 있다. 기본 워크트리의 `lint/result.json`을 읽는다.
fn env_only(base: &Path) -> bool {
    lint_result(base).is_some_and(|r| r.errors == 0 && r.unrunnable > 0)
}

/// 그 워크트리에서 마지막으로 끝난 lint의 결과.
fn lint_result(base: &Path) -> Option<fullops_core::model::LintResult> {
    let repo = fullops_store::discover(base).ok().flatten()?;
    let bytes = std::fs::read(repo.lint_dir().join("result.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 이스케이프되지 않은 `|`의 자리.
fn pipes(line: &str) -> Vec<usize> {
    let mut previous = ' ';
    let mut out = Vec::new();
    for (at, c) in line.char_indices() {
        if c == '|' && previous != '\\' {
            out.push(at);
        }
        previous = c;
    }
    out
}

/// 과제 표의 그 줄(1부터 센다)에서 상태 칸만 바꾼다. 표를 찾지 못하면 `None`.
fn set_status(text: &str, line: u32, status: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let row = (line as usize).checked_sub(1)?;
    let separator = |l: &str| {
        let l = l.trim();
        l.starts_with('|') && l.contains('-') && l.chars().all(|c| "|-: \t".contains(c))
    };
    let above = |i: &usize| lines.get(*i).is_some_and(|l| separator(l));
    let header = lines.get((1..row).rev().find(above)? - 1)?;
    let cuts = pipes(header);
    let cells: Vec<&str> = cuts.windows(2).map(|w| &header[w[0] + 1..w[1]]).collect();
    let key = cells
        .iter()
        .position(|c| c.contains("과제") || c.contains("키"))?;
    let at = (0..cells.len()).find(|i| *i != key && cells[*i].contains("상태"))?;
    let target = lines.get(row)?;
    let body = target.trim_end_matches(['\r', '\n']);
    let cuts = pipes(body);
    let start = cuts.get(at)? + 1;
    let end = cuts.get(at + 1).copied().unwrap_or(body.len());
    let changed = format!(
        "{} {status} {}{}",
        &body[..start],
        &body[end..],
        &target[body.len()..]
    );
    let mut out: Vec<&str> = lines.clone();
    out[row] = &changed;
    Some(out.concat())
}

/// 그 제목의 절 끝에 줄을 덧붙인다. 절이 없으면 파일 끝에 만든다. 이미 있는 줄은 다시 넣지 않는다.
fn append_section(text: &mut String, heading: &str, lines: &[String]) {
    let fresh: Vec<&String> = lines
        .iter()
        .filter(|l| !text.lines().any(|t| t.trim_end() == l.as_str()))
        .collect();
    if fresh.is_empty() {
        return;
    }
    let block: String = fresh.iter().map(|l| format!("{l}\n")).collect();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    // 절 안의 마지막 내용 줄 뒤
    let (mut offset, mut end, mut inside) = (0, None, false);
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if inside && trimmed.starts_with('#') {
            break;
        }
        inside |= trimmed == heading;
        offset += line.len();
        if inside && !trimmed.is_empty() {
            end = Some((offset, trimmed == heading));
        }
    }
    match end {
        Some((at, true)) => text.insert_str(at, &format!("\n{block}")),
        Some((at, false)) => text.insert_str(at, &block),
        None => text.push_str(&format!("\n{heading}\n\n{block}")),
    }
}

/// 에폭 초를 `YYYY-MM-DD HH:MM`으로 적는다. `at`은 지역 시간대 오프셋을 더한 값이다.
pub(super) fn stamp(at: i64) -> String {
    let seconds = at.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}",
        super::task::date_of(at),
        seconds / 3_600,
        seconds % 3_600 / 60
    )
}

/// 병합 기록이 `PLANS.md`에 적는 글의 재료. 묶음에 한 번 읽는다.
struct PlanNotes {
    /// 이미 통합된 과제와 그 시각.
    landed: BTreeMap<TaskKey, i64>,
    issues: Vec<memo::Issue>,
    /// 지역 시간대 오프셋(초).
    offset: i64,
}

impl PlanNotes {
    fn read(ctx: &Ctx, root: &Path, offset: i64) -> Result<Self, CliError> {
        let archived = fullops_store::archive_landed(ctx.repo()?).yes();
        let issues = ctx.config().map(|c| super::doctor::memo_issues(root, c));
        Ok(Self {
            landed: archived.unwrap_or_default(),
            issues: issues.unwrap_or_default(),
            offset,
        })
    }

    /// 상태 칸·배정 기록·후속 요청을 더한 글.
    fn apply(
        &self,
        ctx: &Ctx,
        state: &State,
        completion: &Completion,
        key: &TaskKey,
        sha: &Sha,
        mut text: String,
    ) -> Result<String, CliError> {
        let plan = fullops_core::parse_plan(&text, assets::PLANS_MD);
        if let Some(row) = plan.rows.iter().find(|r| &r.key == key)
            && let Some(changed) = set_status(&text, row.line, &format!("완료({})", sha.short(7)))
        {
            text = changed;
        }
        let route = fullops_store::read_route(ctx.repo()?, key).yes().flatten();
        let ours: Vec<&Dispatch> = state
            .dispatches
            .iter()
            .filter(|d| &d.key == key && !d.is_reservation())
            .collect();
        let assigned: Vec<String> = ours
            .iter()
            .map(|d| {
                // 리뷰·수정 배정은 정상 흐름이다: `--reason`이 붙은 다시 배정(한도·끊김 등)만 센다
                let again = ours
                    .iter()
                    .filter(|o| {
                        o.role == d.role && o.reason.is_some() && o.started_at <= d.started_at
                    })
                    .count();
                let why = route.as_ref().and_then(|r| r.tuples.get(d.role.as_str()));
                let why = match (d.reason, d.is_sub(), why) {
                    (Some(reason), _, _) => reason.to_string(),
                    (None, true, _) => "하위 배정".to_string(),
                    (None, false, Some(t)) if !t.why.trim().is_empty() => t.why.clone(),
                    _ => "-".to_string(),
                };
                format!(
                    "- {} {key} → {} | {} | {}/{}/{} | {} | run {} | 재배정 {again} | {why}",
                    stamp(d.started_at + self.offset),
                    d.role,
                    d.purpose,
                    d.tuple.agent,
                    d.tuple.model,
                    d.tuple.effort,
                    d.session_mode,
                    d.run
                )
            })
            .collect();
        append_section(&mut text, "## 배정 기록", &assigned);
        let reported = completion
            .dispatch
            .as_ref()
            .and_then(|id| state.dispatch(id))
            .and_then(|d| d.reported.as_ref());
        let followups: Vec<String> = reported
            .into_iter()
            .flat_map(|r| &r.followups)
            .map(|f| format!("- [ ] {}: {} ({key})", f.role, f.text))
            .collect();
        append_section(&mut text, "## 완료 보고 후속 요청", &followups);
        // 후속을 맡은 과제가 지금 통합되거나 그 뒤에 통합됐으면 닫는다(#162 제안 3)
        let landed = |k: &TaskKey| match k == key {
            true => Some(i64::MAX),
            false => self.landed.get(k).copied(),
        };
        if let Some(closed) = fullops_core::plan::close_followups(&text, &landed) {
            text = closed;
        }
        // 메모 위생 경고가 있으면 정리 과제 행을 하나 더한다. 열린 정리 행이 있으면 다시 넣지 않는다(설계 6.1.6절)
        if let Ok(config) = ctx.config() {
            let fallback = config.primary_role.as_ref().or_else(|| {
                config
                    .roles
                    .iter()
                    .find(|(_, r)| r.kind == RoleKind::Coordinator)
                    .map(|(id, _)| id)
            });
            let plan = fullops_core::parse_plan(&text, assets::PLANS_MD);
            let today = super::task::date_of(fullops_store::now() + self.offset);
            if let Some((tidy, role, goal)) = memo::tidy_row(&self.issues, &plan, &today, fallback)
                && let Some(lines) = super::plan::add_row(
                    &text,
                    &tidy,
                    role.as_str(),
                    &goal,
                    "fullops doctor 메모",
                    "대기",
                )
            {
                text = lines.concat();
                ctx.note(&format!(
                    "메모 경고 {}건: `PLANS.md`에 정리 과제 `{tidy}`({role})를 더했다.",
                    self.issues.len()
                ));
            }
        }
        Ok(text)
    }
}

/// M-08: 병합 기록 커밋 하나. `PLANS.md`의 상태 칸·배정 기록·후속 요청과 그 과제의 미커밋 리뷰 파일(lead 체크아웃의 것)을 넣는다.
fn record(
    ctx: &Ctx,
    base: &GitCli,
    state: &State,
    completion: &Completion,
    key: &TaskKey,
    sha: &Sha,
    body: &[String],
) -> Result<(), CliError> {
    let plan_path = base.repo_root.join(layout::plans());
    let before = std::fs::read_to_string(&plan_path).unwrap_or_default();
    let offset = super::task::local_offset(&base.repo_root);
    let notes = PlanNotes::read(ctx, &base.repo_root, offset)?;
    let text = notes.apply(ctx, state, completion, key, sha, before.clone())?;
    if text != before {
        std::fs::write(&plan_path, &text)?;
    }
    let size = text.lines().count();
    if size > fullops_core::plan::COMPACT_AT {
        ctx.note(&format!(
            "PLANS.md가 {size}줄이다. `fullops plan compact --dry-run`으로 옮길 끝난 기록을 본다."
        ));
    }
    // 리뷰 기록은 lead 체크아웃에 쓰인다. lead가 기본 워크트리 밖(coordinator 워크트리)이면 기본 워크트리로 옮겨 적는다
    let (lead, reviews) = (&ctx.repo()?.root, layout::reviews_dir(key));
    let mut moved = Vec::new();
    if !same_path(&path_text(lead), &path_text(&base.repo_root)) {
        let changed = GitCli::cli(lead.clone()).status(Some(&reviews));
        for entry in known(changed, "lead 체크아웃 상태")? {
            let (from, to) = (lead.join(&entry.path), base.repo_root.join(&entry.path));
            if from.is_file() {
                std::fs::create_dir_all(to.parent().unwrap_or(&base.repo_root))?;
                std::fs::copy(&from, &to)?;
                moved.push(entry.path);
            }
        }
    }
    let mut paths = vec![layout::plans().to_string(), reviews.clone()];
    let mut body = body.to_vec();
    if let Some((folder, line)) =
        review::batch::landed_line(&review::batch::all(ctx.repo()?), base, key, sha, "HEAD")
    {
        body.push(line);
        // 묶음 기록은 남은 과제의 증거이기도 하다: 같은 글을 기본 워크트리에도 두고 lead 쪽은 아래에서 함께 치운다
        if !same_path(&path_text(lead), &path_text(&base.repo_root)) {
            for entry in known(GitCli::cli(lead.clone()).status(Some(&folder)), "묶음 기록")? {
                let (from, to) = (lead.join(&entry.path), base.repo_root.join(&entry.path));
                if from.is_file() {
                    std::fs::create_dir_all(to.parent().unwrap_or(&base.repo_root))?;
                    std::fs::copy(&from, &to)?;
                    moved.push(entry.path);
                }
            }
        }
        paths.push(folder);
    }
    let message = format!("fullops: 병합 기록 {key}\n\n{}", body.join("\n"));
    base.commit_only(&paths, &message)
        .map_err(|e| CliError::Internal(format!("병합 기록 커밋을 만들지 못했습니다: {e}")))?;
    // 커밋에 담겼으니 lead 쪽 사본을 치운다. 미추적으로 남으면 M-11이 lead 체크아웃에 기본 브랜치를 반영하지 못한다.
    // 추적되던 파일은 lead 브랜치의 것으로 되돌려 두고 동기화가 새 글을 가져온다
    if !moved.is_empty() {
        clear(lead, &moved);
    }
    Ok(())
}

/// 커밋에 담긴 리뷰 기록의 사본을 lead 체크아웃에서 치운다. 추적되던 파일은 그 브랜치의 글로 되돌린다.
fn clear(lead: &Path, copies: &[String]) {
    for path in copies {
        let _ = std::fs::remove_file(lead.join(path));
    }
    // 추적하지 않던 파일은 건너뛰고 나머지를 꺼낸다
    let mut argv = vec!["checkout-index", "--force", "--quiet", "--index", "--"];
    argv.extend(copies.iter().map(String::as_str));
    let _ = git_in(lead, &argv, Duration::from_secs(30));
}

/// 충돌한 채 남은 파일.
fn unmerged(base: &GitCli) -> String {
    let entries = base.status(None).yes().unwrap_or_default();
    let conflicted = entries.into_iter().filter(|e| {
        matches!(
            (e.index, e.worktree),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    });
    conflicted.map(|e| e.path).collect::<Vec<_>>().join(", ")
}

/// M-03: 기본 워크트리가 깨끗한지 보고 원격의 변경을 받는다. 로컬에 push하지 못한 커밋이 있는데 원격이 먼저 나아갔으면 `true`다.
fn catch_up(
    ctx: &Ctx,
    git: &GitCli,
    base: &GitCli,
    config: &fullops_core::model::Config,
) -> Result<bool, CliError> {
    let (base_root, upstream) = (base.repo_root.clone(), config.base_ref());
    // 기록 경로의 미커밋 변경(리뷰 파일, PLANS.md)은 병합 기록 커밋이 담으므로 더러운 것으로 세지 않는다
    let dirty: Vec<String> = known(base.status(None), "기본 워크트리 상태")?
        .into_iter()
        .map(|e| e.path)
        .filter(|p| !is_record(p))
        .take(5)
        .collect();
    if !dirty.is_empty() {
        let path = base_root.to_string_lossy();
        return Err(refused("M-03", "dirty", &[&path, &dirty.join(", ")]));
    }
    fetch(ctx, git, config)?;
    if config.remote.is_none() || git.rev_parse(&upstream).yes().is_none() {
        return Ok(false);
    }
    let Err(e) = base.merge(&base_root, &upstream, MergeMode::FfOnly) else {
        return Ok(false);
    };
    let ahead = |a: &str, b: &str| known(git.is_ancestor(a, b), "조상 관계");
    let local = format!("refs/heads/{}", config.base);
    if ahead(&local, &upstream)? {
        return Err(CliError::External(format!(
            "기본 브랜치를 {upstream}로 fast-forward하지 못했습니다: {e}"
        )));
    }
    Ok(!ahead(&upstream, &local)?)
}

/// 원격이 먼저 나아갔으면 기본 워크트리에서 통합 기준 ref를 병합해 잇는다. 충돌하면 병합을 남기고 사람에게 묻는다.
fn rejoin(base: &GitCli, upstream: &str, k: &str) -> Result<(), CliError> {
    match base.merge(&base.repo_root, upstream, MergeMode::NoEdit)? {
        MergeOutcome::Done => Ok(()),
        MergeOutcome::Conflict => Err(CliError::Human {
            decision: None,
            message: msg::human("M-03", "diverged", &[k, upstream, &unmerged(base)]),
        }),
    }
}

/// 이 커밋들이 모두 통합 기준 ref에 들어 있는가. 하나라도 아니거나 읽지 못하면 거짓이다.
fn all_landed(git: &GitCli, config: &fullops_core::model::Config, shas: &[&Sha]) -> bool {
    let mut argv = vec!["rev-list", "--max-count=1"];
    argv.extend(shas.iter().map(|sha| sha.as_str()));
    let upstream = config.base_ref();
    argv.extend(["--not", &upstream, "--"]);
    let left = git_in(&git.repo_root, &argv, Duration::from_secs(30));
    left.ok() && left.stdout.is_empty()
}

/// M-10: 원격까지 들어갔으면 그 과제들의 보고를 닫는다. 통합 위치는 준 차례대로 돌려준다.
/// `done.landed`가 아니면 통합 위치를 과제마다 본다. 함께 닫은 만료된 결정을 알리는 글도 돌려준다.
fn close(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    merged: &[(&TaskKey, &Completion, &Sha)],
    spent: &super::spent::Tokens,
    done: &land::Done,
) -> Result<(Vec<Landing>, Option<String>), CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let place = |sha: &Sha| match done.landed {
        true => Ok(Landing::Landed),
        false => known(landing(git, config, sha), "통합 위치"),
    };
    let places: Vec<Landing> = merged
        .iter()
        .map(|(.., sha)| place(sha))
        .collect::<Result<_, _>>()?;
    let closing: Vec<_> = merged
        .iter()
        .zip(&places)
        .filter(|(_, place)| **place == Landing::Landed)
        .map(|(m, _)| m)
        .collect();
    if closing.is_empty() && done.synced.is_none() {
        return Ok((places, None));
    }
    let ids: Vec<_> = closing.iter().map(|(_, c, _)| &c.id).collect();
    if let Err(e) = super::hold::settle_merged(ctx, git, &ids, super::hold::SETTLE_ASIDE) {
        ctx.note(&format!(
            "병합한 과제의 옛 배정을 정산하지 못했습니다. `fullops settle`로 다시 합니다: {}",
            e.message()
        ));
    }
    // 같은 과제의 앞선 보고(병합 전 수정 배정 앞의 SHA)도 병합한 SHA에 담겼으면 함께 닫는다. 남기면 D-03이 다음 배정을 막는다
    let mut others = load_state(ctx)?;
    others.completions.retain(|c| {
        let ours = closing
            .iter()
            .any(|(key, own, _)| c.key.as_ref() == Some(key) && c.id != own.id);
        ours && state.completions.iter().any(|s| s.id == c.id)
    });
    let earlier = super::hold::recompute(repo, git, config, &others).0;
    let now = fullops_store::now();
    let expired = ctx.update_state(None, |state| {
        if let Some((report, tip)) = &done.synced {
            sync::settle(state, report, tip);
        }
        for (_, completion, _) in &closing {
            mark_landed(state, &completion.id, None, now);
        }
        for (id, drift) in &earlier {
            mark_landed(state, id, *drift, now);
        }
        // 병합이 끝났으면 그 과제의 리뷰 보고와 앞선 실패 보고도 처리된 것이다
        let of_task = |d: &&Dispatch| closing.iter().any(|(key, ..)| *key == &d.key);
        let ours: Vec<DispatchId> = state
            .dispatches
            .iter()
            .filter(of_task)
            .map(|d| d.id.clone())
            .collect();
        ack(state, now, |m| {
            m.kind == "worker_done" && m.dispatch.as_ref().is_some_and(|d| ours.contains(d))
        });
        sweep_old(repo, state, now);
        archive_done(repo, state, spent).1
    })?;
    let told = (!expired.is_empty()).then(|| super::hold::told_expired(&expired));
    Ok((places, told))
}

/// 병합 뒤의 정리(M-11~M-13)와 다음 할 일.
struct After {
    synced: SyncReport,
    unacked: Vec<String>,
    working: Vec<String>,
    ready: Vec<TaskKey>,
    next: String,
}

fn after(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    merged: &[(&TaskKey, &Completion, Landing)],
    // 이번 병합에서 빠진 과제. 까닭을 따로 알리므로 다시 병합하라고 하지 않는다
    dropped: &[TaskKey],
    // 이미 동기화했으면 그 결과
    synced: Option<SyncReport>,
) -> Result<After, CliError> {
    let (repo, config, caller) = (ctx.repo()?, ctx.config()?, ctx.caller()?);
    let now = fullops_store::now();
    let mut derived = Derived::default();
    for (_, completion, place) in merged {
        if *place != Landing::Landed {
            derived.landing.insert(completion.id.to_string(), *place);
        }
    }
    // M-11. 동기화하지 못한 역할은 예약만 남기고 계속한다
    let synced = synced.unwrap_or_else(|| {
        sync::sync_roles(ctx, git, None).unwrap_or_else(|e| {
            ctx.note(&format!("역할 워크트리를 동기화하지 못했습니다: {e:?}"));
            SyncReport::default()
        })
    });

    // M-12
    for (key, ..) in merged {
        review::sweep(ctx, git, Some(key.as_str()));
    }
    review::batch::tidy(ctx, git)?;

    // 미리 써 둔 다음 일을 이어 배정한다. 병합은 이미 끝났으므로 실패는 알리기만 한다
    let mut untaken = Vec::new();
    if config.take_next {
        let landed = merged
            .iter()
            .filter(|(.., place)| *place == Landing::Landed);
        for _ in landed {
            match ctx.aside(|ctx| super::next::take(ctx, None)) {
                Ok((started, skipped)) => {
                    untaken = skipped;
                    if started.is_none() {
                        break;
                    }
                }
                Err(e) => {
                    let why = format!("다음 일을 배정하지 못했습니다: {}", e.message());
                    ctx.note(&why);
                    untaken = vec![why.replace('\n', " ")];
                    break;
                }
            }
        }
    }

    // M-13
    let plan = fullops_store::read_plan(repo, assets::PLANS_MD)
        .yes()
        .unwrap_or_default();
    let archive = fullops_store::archive_keys(repo).yes().unwrap_or_default();
    let inbox = |role: &fullops_core::model::RoleId| repo.inbox_path(role).exists();
    let after = load_state(ctx)?;
    let ready = fullops_core::ready(&plan, &after, &archive, &inbox);
    let mut metrics = fullops_core::metrics(
        &fullops_store::read_turns(repo).yes().unwrap_or_default(),
        &after,
        &fullops_store::read_archive(repo).yes().unwrap_or_default(),
    );
    metrics.at = now;
    derived.ready = Some(ready.clone());
    derived.metrics = Some(metrics);
    ctx.update_state(Some(&derived), |_| ())?;

    let runs: Vec<fullops_core::model::RunId> = merged
        .iter()
        .filter_map(|(_, completion, _)| {
            let dispatch = completion.dispatch.as_ref();
            let sent = dispatch.and_then(|id| state.dispatch(id));
            sent.map(|d| d.run.clone()).or_else(|| {
                let report = state.messages.iter().find(|m| m.id == completion.id);
                report.map(|m| m.run.clone())
            })
        })
        .collect();
    let run = runs.first();
    let in_run = |r: &fullops_core::model::RunId| runs.contains(r);
    let unacked: Vec<&str> = after
        .messages
        .iter()
        .filter(|m| in_run(&m.run) && m.acked_at.is_none())
        .map(|m| m.id.as_str())
        .collect();
    let working: Vec<String> = after
        .dispatches
        .iter()
        .filter(|d| in_run(&d.run) && d.settled.is_none() && !d.is_reservation())
        .map(|d| format!("{}({})", d.key, d.role))
        .collect();
    let run_text = run.as_ref().map_or("<R>", |r| r.as_str());
    let mut next = Vec::new();
    for (key, _, place) in merged {
        if *place != Landing::Landed {
            next.push(format!(
                "push가 남았습니다: `fullops merge {key}`를 다시 실행합니다"
            ));
        }
    }
    let by_merge = |id: &&str| {
        let id = fullops_core::model::MessageId::new(*id);
        id.is_ok_and(|id| ack_by(&after, &id) == AckBy::Merge)
    };
    let (to_merge, to_ack): (Vec<&str>, Vec<&str>) = unacked.iter().copied().partition(by_merge);
    for id in to_merge {
        let report = after.completions.iter().find(|c| c.id.as_str() == id);
        let key = report.and_then(|c| c.key.as_ref());
        if let Some(key) = key.filter(|k| !dropped.contains(k)) {
            next.push(format!("`fullops merge {key}`(처리 표시까지 한다)"));
        }
    }
    if !to_ack.is_empty() {
        let acks: Vec<String> = to_ack.iter().map(|id| format!("--ack {id}")).collect();
        next.push(format!(
            "그 밖의 메시지는 처리한 뒤 `fullops wait --run {run_text} {} --no-wait`",
            acks.join(" ")
        ));
    }
    if !untaken.is_empty() {
        next.push(format!(
            "이어 배정하지 않은 다음 일: {}",
            untaken.join("; ")
        ));
    }
    if !ready.is_empty() {
        next.push("준비된 행은 `fullops task new` → `fullops dispatch`".to_string());
    }
    // 표에 없어도 이어 갈 일: 병합으로 들어온 지시서(설계 완료 뒤의 구현 지시서)와 실패한 채 남은 과제
    let left = super::dispatch::leftover(repo, config, &after, &caller.actor);
    if !left.is_empty() {
        next.push(format!("이어서 할 일: {}", left.join(", ")));
    }
    if !working.is_empty() {
        let coordinator = after
            .runs
            .iter()
            .find(|r| in_run(&r.id))
            .and_then(|r| r.coordinator.as_deref());
        next.push(if orca_wakes(session_handle().as_deref(), coordinator) {
            "기다릴 것이 남았으면 턴을 끝낸다. Orca가 깨운다".to_string()
        } else {
            format!(
                "`fullops wait --run {run_text}`로 이어 기다린다. 다른 세션이 맡은 Run은 그 세션이 끝났을 때만 `--take`로 이어받는다"
            )
        });
    }
    // 이번에 넣지 않은 과제의 통합 후보는 기본 브랜치가 움직여 다시 검사해야 한다
    ahead::kick(ctx);
    if let Some(why) = review::batch::due(ctx, git, &after) {
        next.push(format!(
            "{why}: 모은 과제의 리뷰를 `fullops review batch`로 시작한다"
        ));
    }
    Ok(After {
        synced,
        unacked: unacked.iter().map(|id| id.to_string()).collect(),
        working,
        ready,
        next: next.join(". "),
    })
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut keys, mut id, mut accept_lint, mut job) = (Vec::new(), None, None, None);
    let (mut no_push, mut resume, mut abort) = (false, false, false);
    let (mut background, mut status) = (false, false);
    let (mut foreground, mut alone, mut check_ahead) = (false, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Long("completion") => id = Some(value(&mut args)?),
            Long("accept-missing-lint") => accept_lint = Some(value(&mut args)?),
            Long("no-push") => no_push = true,
            Long("continue") => resume = true,
            Long("abort") => abort = true,
            Long("background") => background = true,
            Long("foreground") => foreground = true,
            Long("status") => status = true,
            // 미리 검사하는 하위 프로세스만 쓴다
            Long("ahead") => check_ahead = true,
            // 모으지 않고 이 과제만 리뷰한다. `review batch`가 과제 하나만 남았을 때도 쓴다
            Long("alone") => alone = true,
            // 백그라운드 작업의 하위 프로세스만 쓴다
            Long("job") => job = Some(value(&mut args)?),
            Value(v) => keys.push(task_key(Some(v.string()?))?),
            other => return Err(other.unexpected().into()),
        }
    }
    if status {
        return merge_jobs::print_status(ctx);
    }
    if check_ahead {
        return ahead::run(ctx);
    }
    if background || job.is_some() || keys.len() > 1 {
        if id.is_some() || resume || abort {
            return Err(CliError::Usage(
                "--completion·--continue·--abort는 과제 하나를 앞에서 병합할 때만 씁니다.".into(),
            ));
        }
        if keys.is_empty() {
            return Err(CliError::Usage("과제 키가 필요합니다.".into()));
        }
        if !ctx.caller()?.actor.is_lead()
            && !keys
                .iter()
                .all(|k| super::rsi::stand_in(ctx, Some(k.as_str()), "merge").unwrap_or(false))
        {
            return Err(refused("M-01", "", &[&ctx.caller()?.actor.label()]));
        }
        let opts = merge_jobs::Options {
            no_push,
            accept_lint,
        };
        return match (background, &job) {
            (true, _) => {
                let seen = Seen::now(ctx, &keys)?;
                merge_jobs::start(ctx, keys, &opts, seen)
            }
            (false, Some(_)) => merge_jobs::batch(ctx, keys, job, &opts, Seen::default()),
            (false, None) => merge_jobs::several(ctx, keys, &opts, foreground),
        };
    }
    let key = task_key(keys.pop().map(|k| k.to_string()))?;
    let one = std::slice::from_ref(&key);
    // 한 번만 적는다: 아래에서 잠금을 기다리거나 되돌리는 동안 생긴 것도 부른 뒤의 일이다
    let seen = Seen::now(ctx, one)?;
    // 이 과제 하나를 미리 검사해 두었으면 그 커밋으로 옮긴다
    let plain = !(no_push || resume || abort || foreground || alone);
    if plain
        && id.is_none()
        && accept_lint.is_none()
        && ctx.caller()?.actor.is_lead()
        && let Some(exit) = merge_jobs::ready(ctx, one, &seen)?
    {
        return Ok(exit);
    }
    if accept_lint.as_ref().is_some_and(|r| r.trim().is_empty()) || (resume && abort) {
        return Err(CliError::Usage(
            "--accept-missing-lint에는 사유가 필요하고, --continue와 --abort는 함께 쓰지 않습니다."
                .into(),
        ));
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let k = key.as_str();

    // M-01
    let caller = ctx.caller()?;
    if !caller.actor.is_lead() && !super::rsi::stand_in(ctx, Some(k), "merge")? {
        return Err(refused("M-01", "", &[&caller.actor.label()]));
    }
    // M-02
    let state = load_state(ctx)?;
    let completion = pick(&state, Some(&key), id.as_deref(), false)?;
    let Some(sha) = completion.sha.clone() else {
        return Err(refused("M-02", "nosha", &[completion.id.as_str()]));
    };
    let role = completion.role.as_ref().map_or("", |r| r.as_str());
    let design =
        review::design_class(repo, config, &key, completion.role.as_ref()).unwrap_or_default();
    // M-03
    let landing_guard = landing_lock(repo, fullops_store::CLI_WAIT)?;
    let git = GitCli::cli(repo.root.clone());
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    let on_base = |w: &&Worktree| w.branch.as_deref() == Some(config.base.as_str());
    let Some(base_wt) = worktrees.iter().find(on_base).map(|w| w.path.clone()) else {
        return Err(refused("M-03", "nowt", &[&config.base]));
    };
    let base = GitCli::cli(base_wt.clone());
    let merge_head = base.rev_parse("MERGE_HEAD").yes();
    let merging = merge_head.is_some();
    let upstream = config.base_ref();
    // 충돌을 푼 병합을 끝낸다(`--continue`)
    let finish = || {
        let argv = ["commit", "--no-edit", "--quiet"];
        let out = git_in(&base_wt, &argv, Duration::from_secs(60));
        if out.ok() {
            return Ok(());
        }
        let why = out.stderr_text();
        let why = why.lines().next().unwrap_or("해결되지 않은 파일이 있다");
        Err(CliError::Human {
            decision: None,
            message: msg::human("M-06", "", &[k, why]),
        })
    };
    // 진행 중인 병합이 이 과제의 SHA면 게이트(M-04·M-05)를 다시 본 뒤 M-06에서 끝낸다
    let ours = merge_head.as_ref() == Some(&sha);
    // 원격이 먼저 나아가 통합 기준 ref를 합쳤으면, 합치기 전의 로컬 tip
    let mut rejoined = None;
    if abort {
        if merging {
            base.merge_abort(&base_wt)?;
        }
        let human = if merging {
            "진행 중이던 병합을 취소했습니다."
        } else {
            "진행 중인 병합이 없습니다."
        };
        ctx.print(human, json!({ "key": key, "aborted": merging }));
        return Ok(EXIT_OK);
    }
    if merging {
        if !resume {
            return Err(refused("M-03", "merging", &[k]));
        }
        if !ours {
            let local = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
            finish()?;
            if merge_head == git.rev_parse(&upstream).yes() {
                rejoined = Some(local);
            }
        }
    } else if catch_up(ctx, &git, &base, config)? {
        rejoined = Some(known(base.rev_parse("HEAD"), "기본 브랜치 tip")?);
        rejoin(&base, &upstream, k)?;
    }

    let before = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
    let merged = known(base.is_ancestor(sha.as_str(), "HEAD"), "조상 관계")?;
    let landed = known(landing(&git, config, &sha), "통합 위치")? == Landing::Landed;
    // 병합 기록 커밋이 있으면 `fullops merge`가 게이트를 거쳐 병합한 SHA다
    let subject = format!("fullops: 병합 기록 {key}");
    let range = format!("{sha}..HEAD");
    let log = git_in(
        &base_wt,
        &["log", "--ancestry-path", "--format=%s", &range],
        Duration::from_secs(30),
    );
    let recorded = log.ok() && log.stdout_text().lines().any(|l| l == subject);
    // 게이트 없이(날것 git merge·push) 통합 기준 ref에 이미 들어간 SHA. 막을 것이 없으므로 그 사실만 남긴다
    let ungated = landed && !recorded;
    let mut body = Vec::new();
    let mut map = Vec::new();
    // 검사한 기록이 없는 앞선 커밋이 있으면 검사를 시작할 통합 기준 ref
    let mut behind = None;
    // worker가 좁혀서 건너뛴 명령이 있는 통과
    let mut again = Vec::new();
    // 검사 대기열의 자리
    let mut seat = None;
    if ungated {
        body.push(
            "리뷰 판정: 병합 기록 커밋 없이 통합된 SHA라 리뷰·lint를 판정하지 못했다".to_string(),
        );
        // 원격이 없으면 건너뛴 검사를 마치기 전에 끊긴 병합도 이렇게 보인다: 그 검사는 마저 한다
        if config.remote.is_none() && accept_lint.is_none() {
            again = skipped(&git, &state, &worktrees, &completion, &sha, &sha)
                .ok_or_else(|| refused("M-05", "", &[k, sha.short(7), &config.base]))?;
        }
    } else if !recorded {
        // M-04. 날것 git merge로 먼저 들어온 SHA는 통합 기준 ref에서 갈라진 곳부터 본다
        if merged {
            ctx.note(&format!(
                "{k} {}: 병합 기록 커밋 없이 기본 브랜치에 들어와 있어 push 전에 리뷰·lint 판정을 다시 합니다.",
                sha.short(7)
            ));
        }
        let from = if merged { &upstream } else { before.as_str() };
        let mb = known(git.merge_base(from, sha.as_str()), "merge-base")?;
        let candidate = Candidate {
            key: &key,
            sha: &sha,
            completion: &completion,
            mb: &mb,
            accept_lint: accept_lint.as_deref(),
            alone,
            need: None,
        };
        let gated = gate(ctx, &git, &state, &worktrees, &candidate);
        // 넣지 않으면 원격과 합친 커밋도 남기지 않는다: 아직 검사하지 않았다
        if let Some(local) = &rejoined
            && !matches!(gated, Ok(Gated::Pass { .. }))
        {
            roll_back(&base, &before, local)?;
        }
        match gated? {
            Gated::Pass {
                body: lines,
                map: m,
                again: passes,
            } => (body, map, again) = (lines, m, passes),
            Gated::Wait => {
                drop(landing_guard);
                if let Some((text, json)) = gathered(ctx, &git)? {
                    ctx.print(&text, json);
                }
                return Ok(EXIT_OK);
            }
        }
        behind = match (&rejoined, merged) {
            (None, false) => unchecked(&git, config, &before)?,
            _ => None,
        };
        // 병합 뒤 검사가 오래 도는 병합은 뒤로 보낸다: lead는 그동안 배정과 다른 일을 이어 간다
        if !foreground
            && !merged
            && !merging
            && id.is_none()
            && rejoined.is_none()
            && merge_jobs::lead_address().is_some()
            && (behind.is_some() || !again.is_empty() || group::heavy(&git, &before, &sha)?)
        {
            drop(landing_guard);
            let opts = merge_jobs::Options {
                no_push,
                accept_lint,
            };
            return merge_jobs::start(ctx, vec![key], &opts, seen);
        }
        // 병합 뒤 검사가 돌 것이면 병합하기 전에 차례를 기다린다: 검사하지 않은 글이 기본 브랜치에서 기다리지 않게 한다
        let wait = || -> Result<_, CliError> {
            let joined = match ours {
                true => Some(sha.clone()),
                false => review::batch::join(&git, &before, &sha)?,
            };
            let Some(joined) = joined.filter(|_| !merged) else {
                return Ok(None);
            };
            let from = match &rejoined {
                Some(_) => git.rev_parse(&upstream).yes(),
                None => behind.clone(),
            };
            let reused = !ours
                && from.is_none()
                && again.is_empty()
                && group::records_only(&git, &sha, &joined);
            if reused {
                return Ok(None);
            }
            let check = Check {
                from: from.unwrap_or_else(|| before.clone()),
                again: again.clone(),
            };
            let who = vec![key.to_string()];
            let seat = lint_line::for_merge(ctx, &git, (&check, &joined), who, &|| false)?;
            if known(base.rev_parse("HEAD"), "기본 브랜치 tip")? != before {
                return Err(CliError::External(
                    "차례를 기다리는 동안 기본 브랜치가 움직였습니다. 다시 실행합니다.".into(),
                ));
            }
            Ok(seat)
        };
        seat = match (wait(), &rejoined) {
            (Err(e), Some(local)) => {
                roll_back(&base, &before, local)?;
                return Err(e);
            }
            (waited, _) => waited?,
        };
        // M-06
        if ours {
            finish()?;
        } else if !merged
            && base.merge(&base_wt, sha.as_str(), MergeMode::NoEdit)? == MergeOutcome::Conflict
        {
            return Err(CliError::Human {
                decision: None,
                message: msg::human("M-06", "", &[k, &unmerged(&base)]),
            });
        }
    }

    // M-07, M-08. 병합 기록 커밋이 이미 있으면 둘 다 끝난 것이다
    let head = known(base.rev_parse("HEAD"), "기본 브랜치 tip")?;
    let how = match (merged, head == sha) {
        (true, _) => "already",
        (false, true) => "ff",
        (false, false) => "merge",
    };
    let mut lint = "reused";
    // 병합 전 tip: 이번에 병합했으면 그때의 HEAD, 다시 실행이면 병합 커밋의 첫 부모.
    // 원격의 변경을 합쳤거나 언제 들어왔는지 모르면 push할 전부(통합 기준 ref부터)를 다시 본다
    let (pre, back) = match (&rejoined, merged) {
        (Some(local), _) => (git.rev_parse(&upstream).yes(), Some(local.clone())),
        _ if recorded || landed => (None, None),
        (None, false) => (
            behind.clone().or(Some(before.clone())),
            Some(before.clone()),
        ),
        (None, true) if base.rev_parse("HEAD^2").yes().as_ref() == Some(&sha) => {
            let first = known(base.rev_parse("HEAD^1"), "병합 전 tip")?;
            behind = unchecked(&git, config, &first)?;
            (behind.clone().or(Some(first.clone())), Some(first))
        }
        (None, true) => (git.rev_parse(&upstream).yes(), None),
    };
    let tree = |rev: &str| base.rev_parse(&format!("{rev}^{{tree}}")).yes();
    // worker가 통과한 트리와 `.fullops/`의 기록 파일만 다르면 그 lint 결과를 그대로 쓴다. 확인하지 못하면 다시 돈다
    let records_only = || {
        base.diff_names(sha.as_str(), "HEAD")
            .yes()
            .is_some_and(|names| names.iter().all(|p| record_path(p)))
    };
    let pre = pre.filter(|_| {
        rejoined.is_some()
            || behind.is_some()
            || (tree("HEAD") != tree(sha.as_str()) && !records_only())
    });
    // worker가 건너뛴 명령이 있으면 트리가 같아도 돌린다
    let from = pre.or_else(|| match (again.is_empty(), merged) {
        (true, _) => None,
        (false, false) => Some(before.clone()),
        (false, true) => entered(&git, &base_wt, &sha, &again),
    });
    if let Some(from) = from {
        let check = Check {
            from,
            again: again.clone(),
        };
        if seat.is_none() {
            let who = vec![key.to_string()];
            seat = lint_line::for_merge(ctx, &git, (&check, &head), who, &|| false)?;
        }
        let ran = run_lint(ctx, &base_wt, &check, &[], seat.as_ref());
        drop(seat);
        if let Err(tail) = ran {
            let tail = match &behind {
                Some(from) => blame_earlier(from, &tail),
                None => tail,
            };
            // 등록 명령이 이 PC에서 시작하지 못했을 뿐이면 코드 실패가 아니다: 병합을 그대로 두고 보류를 권한다
            if env_only(&base_wt) {
                return Err(refused("M-07", "env", &[k, &tail]));
            }
            // 이 명령이 넣은 것이 아니면 되돌릴 자리를 모른다: 그대로 두고 push하지 않는다
            let Some(back) = &back else {
                return Err(refused("M-07", "kept", &[k, &config.base, &tail]));
            };
            roll_back(&base, &head, back)?;
            return Err(refused(
                "M-07",
                "",
                &[k, back.short(7), &tail, role, &design],
            ));
        }
        lint = "ran";
    }
    // 검사하는 동안 건 보류와 새로 연 결정을 듣는다
    if !merged && let Err(stop) = halted(&load_state(ctx)?, &key, &sha, &seen) {
        roll_back(&base, &head, rejoined.as_ref().unwrap_or(&before))?;
        return Err(stop);
    }
    if !recorded {
        body.push(
            match lint {
                "ran" if !again.is_empty() => {
                    "lint: worker의 검사가 건너뛴 명령까지 병합 뒤 다시 실행했다"
                }
                "ran" => "lint: 병합 결과의 트리가 달라 병합 뒤 한 번 실행했다",
                _ => "lint: worker의 lint 결과를 재사용했다",
            }
            .to_string(),
        );
        record(ctx, &base, &state, &completion, &key, &sha, &body)?;
    }

    // M-09
    let pushed = match (&config.remote, no_push) {
        (Some(remote), false) => {
            git.push(remote, &config.base).map_err(|e| {
                CliError::External(format!(
                    "git push {remote} {}가 실패했습니다: {e} 완료 보고는 통합 대기로 남았습니다. 다시 실행하면 push만 합니다. 원격이 먼저 나아가 거절됐으면 `FULLOPS_OFFLINE` 없이 다시 실행해 원격의 변경을 합칩니다.",
                    config.base
                ))
            })?;
            true
        }
        _ => false,
    };

    // M-10
    let spent = super::spent::collect(&state, std::slice::from_ref(&key));
    let (places, expired) = close(
        ctx,
        &git,
        &state,
        &[(&key, &completion, &sha)],
        &spent,
        &land::Done::default(),
    )?;
    let place = places[0];
    if let Some(told) = expired {
        ctx.note(&told);
    }
    drop(landing_guard);
    let After {
        synced,
        unacked,
        working,
        ready,
        next,
    } = after(ctx, &git, &state, &[(&key, &completion, place)], &[], None)?;
    let done: Vec<&str> = synced.done.iter().map(|r| r.as_str()).collect();
    let ready_text: Vec<&str> = ready.iter().map(TaskKey::as_str).collect();
    let list = |items: &[&str]| match items {
        [] => "없음".to_string(),
        items => items.join(", "),
    };
    let left = synced.left();
    let unacked_text: Vec<&str> = unacked.iter().map(String::as_str).collect();
    let working_text: Vec<&str> = working.iter().map(String::as_str).collect();
    let left_text: Vec<&str> = left.iter().map(String::as_str).collect();
    ctx.print(
        &format!(
            "{key} 병합: {} ({how}, lint {lint}, 통합 위치 {place}).{}{}\n동기화한 역할: {}. 예약으로 남은 역할: {}.\n미처리 메시지: {}. 미정산 dispatch: {}.\n준비된 행: {}.\n다음: {}",
            sha.short(7),
            if ungated {
                " 이 SHA는 병합 기록 커밋 없이 통합돼 있어 리뷰·lint 게이트를 판정하지 못했습니다."
            } else {
                ""
            },
            map.iter().map(|l| format!("\n{l}")).collect::<String>(),
            list(&done),
            list(&left_text),
            list(&unacked_text),
            list(&working_text),
            list(&ready_text),
            if next.is_empty() { "없음" } else { &next }
        ),
        json!({
            "key": key, "sha": sha, "merge": how, "lint": lint, "pushed": pushed, "landing": place,
            "ungated": ungated, "map": map,
            "synced": done, "sync_pending": left, "unacked": unacked, "unsettled": working,
            "ready": ready, "next": next,
        }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::record_path;

    #[test]
    fn only_record_files_let_the_worker_lint_stand() {
        for p in [
            ".fullops/PLANS.md",
            ".fullops/inbox/to_dev.md",
            ".fullops/rsi/cycles/2026-12-10.md",
            ".fullops/tasks/A-1/dev.r0.md",
            ".fullops/tasks/A-1/route.json",
        ] {
            assert!(record_path(p), "{p}");
        }
        for p in [
            ".fullops/config/lint.json",
            ".fullops/fullops.toml",
            ".fullops/guide/lint.md",
            ".fullops/docs/design-docs/a.md",
            ".fullops/templates/handover.md",
            ".fullops/tasks/A-1/qa/report.md",
            ".fullops/tasks/A-1/reviews/0123456789ab/result.json",
            "src/a.rs",
        ] {
            assert!(!record_path(p), "{p}");
        }
    }
}
