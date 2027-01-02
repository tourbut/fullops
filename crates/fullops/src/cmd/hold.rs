//! `fullops hold`: 보류, 재개, 통합 일괄 확인, SHA 지정(`hold`·`resume`·`settle`·`completion`)(설계 8.8절).
//! 통합 쪽 명령(`merge`·`sync`·`review`·`decision`)이 함께 쓰는 작은 함수도 여기에 둔다.

use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::layout;
use fullops_core::messages::merge as msg;
use fullops_core::model::{
    ArchiveLine, ArchivedDispatch, ArchivedTask, Completion, Config, Decision, DecisionId,
    DecisionStatus, Derived, Dispatch, DispatchId, Hold, Known, Landing, Message, MessageId, Route,
    Run, RunId, RunOwner, Settled, SettledHow, Sha, ShaSource, State, TaskKey, WorkOutcome,
};
use fullops_core::rules::approval::NO;
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde_json::json;
use std::collections::BTreeSet;
use std::time::Duration;

pub(super) mod outside;

/// 기록 경로(설계 6.6절). 이 경로만 바꾼 커밋과 미커밋 변경은 코드 변경으로 세지 않는다.
pub(super) use fullops_core::layout::is_record;

/// 옵션의 값.
pub(super) fn value(args: &mut lexopt::Parser) -> Result<String, CliError> {
    Ok(args.value()?.string()?)
}

pub(super) fn task_key(text: Option<String>) -> Result<TaskKey, CliError> {
    let text = text.ok_or_else(|| CliError::Usage("과제 키가 필요합니다.".into()))?;
    TaskKey::new(text).map_err(|e| CliError::Usage(e.to_string()))
}

pub(super) fn refused(rule: &'static str, case: &str, args: &[&str]) -> CliError {
    crate::usage::set_case(case);
    CliError::Refused(vec![msg::refusal(rule, case, args)])
}

/// git이 답하지 못하면 바깥 도구 실패(종료 코드 4)다.
pub(super) fn known<T>(value: Known<T>, what: &str) -> Result<T, CliError> {
    match value {
        Known::Yes(v) => Ok(v),
        Known::Unknown(why) => Err(CliError::External(format!(
            "git이 {what}에 답하지 못했습니다({why})."
        ))),
    }
}

/// `state.json`. 읽히지 않으면 `Ctx::update_state`의 복구 길(옮기고 종료 코드 1)을 탄다.
pub(super) fn load_state(ctx: &Ctx) -> Result<State, CliError> {
    match fullops_store::read_state(ctx.repo()?) {
        Known::Yes(state) => Ok(state),
        Known::Unknown(_) => ctx.update_state(None, |state| state.clone()),
    }
}

/// 짧은 SHA나 ref를 커밋으로 푼다.
pub(super) fn commit(git: &GitCli, rev: &str) -> Option<Sha> {
    git.rev_parse(&format!("{rev}^{{commit}}")).yes()
}

/// 원격이 있으면 기본 브랜치를 fetch한다. `FULLOPS_OFFLINE=1`이면 건너뛰고 알린다.
pub(super) fn fetch(ctx: &Ctx, git: &GitCli, config: &Config) -> Result<(), CliError> {
    let Some(remote) = &config.remote else {
        return Ok(());
    };
    if std::env::var("FULLOPS_OFFLINE").is_ok_and(|v| v == "1") {
        ctx.note("FULLOPS_OFFLINE=1이라 fetch를 건너뛰었습니다.");
        return Ok(());
    }
    git.fetch(remote, &config.base)
        .map_err(|e| CliError::External(format!("git fetch {remote} {}: {e}", config.base)))
}

/// 통합 위치(설계 6.6절).
pub(super) fn landing(git: &GitCli, config: &Config, sha: &Sha) -> Known<Landing> {
    let local = format!("refs/heads/{}", config.base);
    match git.is_ancestor(sha.as_str(), &config.base_ref()) {
        Known::Yes(true) => Known::Yes(Landing::Landed),
        Known::Yes(false) if config.remote.is_some() => {
            git.is_ancestor(sha.as_str(), &local).map(|merged| {
                if merged {
                    Landing::PushLeft
                } else {
                    Landing::MergeLeft
                }
            })
        }
        Known::Yes(false) => Known::Yes(Landing::MergeLeft),
        Known::Unknown(why) => Known::Unknown(why),
    }
}

/// 그 키의 아직 통합되지 않은 성공 보고 가운데 하나를 고른다(M-02). `held`가 참이면 보류된 것에서, 아니면 통합 대기에서 고른다.
/// 키가 없으면 메시지 ID로만 고른다: 키 없이 들어온 보고는 키로 가리킬 수 없다.
pub(super) fn pick(
    state: &State,
    key: Option<&TaskKey>,
    id: Option<&str>,
    held: bool,
) -> Result<Completion, CliError> {
    let open = |c: &&Completion| {
        key.is_none_or(|key| c.key.as_ref() == Some(key))
            && !c.direct
            && c.outcome == WorkOutcome::Succeeded
            && c.landed_at.is_none()
            && id.is_none_or(|id| c.id.as_str() == id)
    };
    // 묶음 리뷰를 기다리는 보고는 사람이 미룬 것이 아니다: 병합·보류가 고를 수 있다
    let by_hand = |c: &Completion| c.hold.is_some() && c.gathered().is_none();
    let (mut wanted, other): (Vec<&Completion>, Vec<&Completion>) = state
        .completions
        .iter()
        .filter(open)
        .partition(|c| by_hand(c) == held);
    // 뒤의 보고를 모을 때 물러난 앞의 보고(`replaced`)는 혼자 남았을 때만 고른다
    if wanted.iter().any(|c| !c.replaced()) {
        wanted.retain(|c| !c.replaced());
    }
    let key = key.map_or(id.unwrap_or_default(), |key| key.as_str());
    match (wanted.as_slice(), held) {
        ([one], _) => Ok((*one).clone()),
        ([], true) => Err(refused("HD-01", "", &[key])),
        ([], false) if !other.is_empty() => Err(refused("M-02", "held", &[key])),
        ([], false) => Err(refused("M-02", "none", &[key])),
        (many, _) => {
            let ids: Vec<&str> = many.iter().map(|c| c.id.as_str()).collect();
            Err(refused("M-02", "many", &[key, &ids.join(", ")]))
        }
    }
}

/// 처리 표시(설계 6.2.1절 `acked_at`).
pub(super) fn ack(state: &mut State, now: i64, which: impl Fn(&Message) -> bool) {
    for message in &mut state.messages {
        if message.acked_at.is_none() && which(message) {
            message.acked_at = Some(now);
        }
    }
}

/// 통합이 확인된 completion을 닫는다: `landed_at`, 보류는 `released_hold`로, 그 보고 메시지의 처리 표시.
pub(super) fn mark_landed(state: &mut State, id: &MessageId, drift: Option<u32>, now: i64) {
    let open = |c: &&mut Completion| &c.id == id && c.landed_at.is_none();
    if let Some(completion) = state.completions.iter_mut().find(open) {
        completion.landed_at = Some(now);
        completion.drift = drift;
        if let Some(hold) = completion.hold.take() {
            completion.released_hold = Some(hold);
        }
    }
    ack(state, now, |m| &m.id == id);
}

/// 그 과제가 받은 실패 보고(직접 보고 제외)의 시각. 과제와 함께 state에서 빠지므로 archive 줄에 남긴다.
fn failed_at(state: &State, key: &TaskKey) -> Vec<i64> {
    let ours = |c: &&Completion| {
        c.key.as_ref() == Some(key) && c.outcome == WorkOutcome::Failed && !c.direct
    };
    state
        .completions
        .iter()
        .filter(ours)
        .map(|c| c.received_at)
        .collect()
}

const DAY: i64 = 24 * 60 * 60;

/// 병합이나 배정에 딸린 정산이 Orca를 기다리는 시간의 합. 병합은 잠금을 쥐고 있다. 넘으면 남겨 두고 다음 `settle`이나 배정이 다시 본다.
pub(super) const SETTLE_ASIDE: Duration = Duration::from_secs(5);

/// 그 배정 뒤에 받은 같은 과제·역할의 보고가 통합됐는가. `closing`은 지금 닫는 보고다.
fn landed_after(state: &State, d: &Dispatch, closing: &[&MessageId]) -> bool {
    state.completions.iter().any(|c| {
        c.key.as_ref() == Some(&d.key)
            && c.role.as_ref() == Some(&d.role)
            && (c.landed_at.is_some() || closing.contains(&&c.id))
            // 앞 차수의 보고는 도는 수정 차수보다 늦게 통합되기도 한다
            && c.received_at > d.started_at
    })
}

/// 병합된 과제에 정산되지 않고 남은 옛 배정(실패하거나 끊겨 다시 배정한 것, 멈춘 리뷰)을 정산한다(이슈 #216). 남으면 그 역할의 다음 배정이 D-10에 걸린다.
/// 리뷰는 보고 뒤에 시작하므로 시각을 보지 않는다. 묶음 리뷰는 통합되는 보고도 `task recover`를 돌릴 워크트리도 없어 늘 본다.
/// Orca가 끝났다고 답한 것만 닫고, 아직 돌거나 `limit` 안에 확인하지 못해 남긴 것을 돌려준다.
pub(super) fn settle_merged(
    ctx: &Ctx,
    git: &GitCli,
    closing: &[&MessageId],
    limit: Duration,
) -> Result<Vec<DispatchId>, CliError> {
    let left = |state: &State| -> Vec<(DispatchId, RunId)> {
        let landed = |d: &Dispatch| {
            state.completions.iter().any(|c| {
                c.key.as_ref() == Some(&d.key)
                    && (c.landed_at.is_some() || closing.contains(&&c.id))
            })
        };
        let over = |d: &Dispatch| match d.is_work() {
            true => landed_after(state, d, closing),
            false => landed(d) || fullops_core::batch::is_batch(&d.key),
        };
        let old = |d: &&Dispatch| d.counts() && d.settled.is_none() && over(d);
        let old = state.dispatches.iter().filter(old);
        old.map(|d| (d.id.clone(), d.run.clone())).collect()
    };
    let state = load_state(ctx)?;
    let mut old = left(&state);
    if old.is_empty() {
        return Ok(Vec::new());
    }
    let (_, kept) = super::wait::settle_ended(ctx, git, limit, &left)?;
    // 이때 되찾은 작업 배정의 실패 보고는 병합으로 이미 처리된 것이다. 리뷰와 조사의 메시지는 건드리지 않는다
    old.retain(|(id, _)| state.dispatch(id).is_some_and(Dispatch::is_work));
    if old.is_empty() {
        return Ok(kept);
    }
    ctx.update_state(None, |state| {
        let waits: Vec<MessageId> = state.pending().map(|c| c.id.clone()).collect();
        ack(state, fullops_store::now(), |m| {
            m.kind == "worker_done"
                && old.iter().any(|(id, _)| m.dispatch.as_ref() == Some(id))
                && !waits.contains(&m.id)
        });
    })?;
    Ok(kept)
}

/// 오래된 기록을 정리한다(설계 6.8절). `merge`가 `archive_done` 앞에 부른다: 부모를 잃은 하위 dispatch가 열려 있으면
/// 그 과제가 보관되지 않고 그 워크트리의 동기화가 계속 미뤄진다. 닫힌 snapshot은 M-04의 구현자 확인이 쓰므로 두고,
/// 예약 기록은 아무것도 막지 않고 지우면 같은 요청 ID로 다시 보낼 수 없어 둔다.
pub(super) fn sweep_old(repo: &Repo, state: &mut State, now: i64) {
    // 부모가 돌아오지 않는 것이 확실할 때만 고아다: 기록이 없거나, 완료를 보고했거나, 그 배정 뒤에 받은 보고가 통합됐다.
    // 한도·끊김(`escalated`·`lost`)으로 정산된 부모는 이어서 일하거나 다시 배정된다
    let orphaned = |owner: &RunOwner| match owner {
        RunOwner::Dispatch(parent) => state.dispatch(parent).is_none_or(|p| {
            let how = p.settled.as_ref().map(|s| s.how);
            how == Some(SettledHow::Done) || (how.is_some() && landed_after(state, p, &[]))
        }),
        RunOwner::Lead => false,
    };
    // 방금 끝난 부모의 하위 worker는 아직 쓰고 있을 수 있다. Run은 다시 쓰이므로 하위 배정마다 본다
    let recent = |run: &Run| {
        state.dispatches.iter().any(|d| {
            d.run == run.id
                && d.settled.is_none()
                && !d.is_reservation()
                && now - d.started_at <= DAY
        })
    };
    let orphans: Vec<RunId> = state
        .runs
        .iter()
        .filter(|r| {
            r.closed_at.is_none() && now - r.opened_at > DAY && orphaned(&r.owner) && !recent(r)
        })
        // 다시 배정된 worker가 이어받을 Run은 남긴다
        .filter(|r| {
            !state
                .dispatches
                .iter()
                .any(|d| d.settled.is_none() && state.owns(r, &RunOwner::Dispatch(d.id.clone())))
        })
        .map(|r| r.id.clone())
        .collect();
    for dispatch in &mut state.dispatches {
        if dispatch.settled.is_none()
            && !dispatch.is_reservation()
            && orphans.contains(&dispatch.run)
        {
            dispatch.settled = Some(Settled {
                how: SettledHow::Lost,
                outcome: None,
                message: None,
                at: now,
                extra: Default::default(),
            });
        }
    }
    for run in state.runs.iter_mut().filter(|r| orphans.contains(&r.id)) {
        run.closed_at = Some(now);
    }

    // 닫힌 지(기한이 있으면 그 기한이) 30일 지난 결정은 archive.jsonl에 줄로 남긴다. 쓰지 못하면 그대로 둔다.
    // 상시 승인은 기한까지 state에 있어야 듣는다. 그동안은 거절도 남긴다: 먼저 치우면 거절한 명령이 상시 승인으로 돈다
    let standing = state.decisions.iter().any(|d| {
        d.approval().is_some_and(|a| a.days.is_some()) && d.expires_at.is_none_or(|at| now <= at)
    });
    state.decisions.retain(|d| {
        let last = d.closed_at.max(d.expires_at);
        let refused = d.answer.as_deref() == Some(NO) && d.approval().is_some();
        let old = d.status != DecisionStatus::Open
            && last.is_some_and(|at| now - at > 30 * DAY)
            && !(standing && refused);
        let line = || ArchiveLine::Decision {
            decision: d.clone(),
        };
        !(old && fullops_store::append_archive(repo, &line()).is_ok())
    });
}

/// 통합되고 열린 dispatch가 없는 과제를 `archive.jsonl`로 옮긴다(설계 6.2.1절). `update_state`의 잠금 안에서 부른다.
/// 줄을 먼저 쓰고 state에서 뺀다: 중간에 죽으면 줄이 겹칠 수는 있어도 과제가 사라지지는 않는다.
/// `spent`는 잠금 밖에서 센 토큰이다(`spent::collect`). 옮긴 과제와, 함께 닫은 만료된 결정을 돌려준다.
pub(crate) fn archive_done(
    repo: &Repo,
    state: &mut State,
    spent: &super::spent::Tokens,
) -> (Vec<TaskKey>, Vec<DecisionId>) {
    super::spent::keep(state, spent);
    let keys: BTreeSet<TaskKey> = state
        .completions
        .iter()
        .filter_map(|c| c.key.clone())
        .collect();
    let mut done = Vec::new();
    for key in keys {
        let succeeded = || {
            let ours = |c: &&Completion| {
                c.key.as_ref() == Some(&key) && c.outcome == WorkOutcome::Succeeded
            };
            state.completions.iter().filter(ours)
        };
        let working = |d: &&Dispatch| d.key == key && d.settled.is_none() && !d.is_reservation();
        let Some(last) = succeeded().max_by_key(|c| c.received_at) else {
            continue;
        };
        // 병합 없이 닫은 보고(`completion close`)는 통합이 아니라 archive로 옮기지 않고 기록으로 남긴다
        if succeeded().any(|c| c.landed_at.is_none() || c.extra.contains_key("closed"))
            || state.dispatches.iter().any(|d| working(&d))
        {
            continue;
        }
        let ours = |d: &&Dispatch| d.key == key && !d.is_reservation();
        let route = fullops_store::read_route(repo, &key).yes().flatten();
        let routed = |r: &Route| r.history.iter().map(|h| h.created_at).min();
        let line = ArchiveLine::Task(ArchivedTask {
            key: key.clone(),
            role: last.role.clone(),
            sha: last.sha.clone(),
            received_at: last.received_at,
            landed_at: last.landed_at,
            rounds: state.tasks.get(&key).map_or(0, |t| t.rounds),
            dispatches: state
                .dispatches
                .iter()
                .filter(ours)
                .map(|d| ArchivedDispatch {
                    purpose: d.purpose,
                    started_at: d.started_at,
                    reason: d.reason,
                    sub: d.is_sub(),
                    role: Some(d.role.clone()),
                    reported_at: d.reported.as_ref().map(|r| r.at),
                    settled_at: d.settled.as_ref().map(|s| s.at),
                    idle: d.noted("idle"),
                    spent: d.noted("spent"),
                })
                .collect(),
            direct: last.direct,
            failed: failed_at(state, &key),
            outside: last.extra.contains_key("outside"),
            reported: succeeded()
                .filter_map(|c| Sha::new(c.extra.get("reported_sha")?.as_str()?).ok())
                .collect(),
            reviews: state
                .tasks
                .get(&key)
                .map(outside::reviews)
                .unwrap_or_default(),
            asked_at: route.as_ref().and_then(|r| r.asked_at),
            routed_at: route.as_ref().map(|r| routed(r).unwrap_or(r.created_at)),
        });
        if fullops_store::append_archive(repo, &line).is_err() {
            continue;
        }
        let dispatches: Vec<DispatchId> = state
            .dispatches
            .iter()
            .filter(ours)
            .map(|d| d.id.clone())
            .collect();
        let reports: Vec<MessageId> = state
            .completions
            .iter()
            .filter(|c| c.key.as_ref() == Some(&key))
            .map(|c| c.id.clone())
            .collect();
        // 처리 표시가 없는 메시지(질문 등)는 남긴다
        state.messages.retain(|m| {
            let ours = reports.contains(&m.id)
                || m.dispatch.as_ref().is_some_and(|d| dispatches.contains(d));
            !(ours && m.acked_at.is_some())
        });
        state.dispatches.retain(|d| !dispatches.contains(&d.id));
        state.completions.retain(|c| c.key.as_ref() != Some(&key));
        state.tasks.remove(&key);
        done.push(key);
    }
    (done, drop_expired(repo, state))
}

/// 정리가 닫은 만료된 결정을 알리는 글.
pub(super) fn told_expired(ids: &[DecisionId]) -> String {
    let ids: Vec<&str> = ids.iter().map(DecisionId::as_str).collect();
    format!(
        "만료된 결정을 닫았습니다(과제가 이미 보관됐다): {}. 답이 아직 필요하면 다시 묻습니다.",
        ids.join(", ")
    )
}

/// 답을 받지 못한 채 만료됐고 과제도 보관된 결정을 사유 `만료`로 닫고 그 ID를 돌려준다.
/// 만료가 없는 결정과, 같은 키의 일이 아직 남은 결정은 그대로 둔다.
fn drop_expired(repo: &Repo, state: &mut State) -> Vec<DecisionId> {
    let now = fullops_store::now();
    let over = |d: &Decision| {
        let key = d.key.as_ref().filter(|_| d.status == DecisionStatus::Open);
        key.is_some_and(|key| {
            super::decision::expired(d, now)
                && !state.dispatches.iter().any(|x| &x.key == key)
                && !state
                    .completions
                    .iter()
                    .any(|c| c.key.as_ref() == Some(key))
        })
    };
    let old: Vec<usize> = (0..state.decisions.len())
        .filter(|&at| over(&state.decisions[at]))
        .collect();
    let mut dropped = Vec::new();
    if old.is_empty() {
        return dropped;
    }
    let archived = fullops_store::archive_keys(repo).yes().unwrap_or_default();
    for at in old {
        let d = &mut state.decisions[at];
        if d.key.as_ref().is_some_and(|key| archived.contains(key)) {
            d.status = DecisionStatus::Dropped;
            d.drop_reason = Some("만료".into());
            d.closed_at = Some(now);
            dropped.push(d.id.clone());
        }
    }
    dropped
}

/// 통합 시점에 기본 브랜치가 보고 SHA 뒤의 역할 브랜치 커밋(기록 경로만 바꾼 커밋 제외)을 함께 담았으면 그 수(설계 8.8절).
fn drift(repo: &Repo, git: &GitCli, config: &Config, completion: &Completion) -> Option<u32> {
    let (sha, branch) = (completion.sha.as_ref()?, completion.branch.as_ref()?);
    let tip = git.rev_parse(&format!("refs/heads/{branch}")).yes()?;
    let contains = |old: &Sha, new: &str| git.is_ancestor(old.as_str(), new).yes() == Some(true);
    if &tip == sha || !contains(sha, tip.as_str()) || !contains(&tip, &config.base_ref()) {
        return None;
    }
    let mut argv: Vec<String> = [
        "git",
        "rev-list",
        "--count",
        "--first-parent",
        "--no-merges",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    argv.extend([format!("{sha}..{tip}"), "--".into(), ".".into()]);
    argv.extend(layout::RECORDS.iter().map(|p| format!(":(exclude){p}")));
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    let count: u32 = out.ok().then(|| out.stdout_text().trim().parse().ok())??;
    (count > 0).then_some(count)
}

/// 통합되지 않은 성공 보고마다 통합 위치를 다시 계산한다. 통합된 것의 (ID, drift)와 나머지의 위치를 돌려준다.
pub(super) fn recompute(
    repo: &Repo,
    git: &GitCli,
    config: &Config,
    state: &State,
) -> (Vec<(MessageId, Option<u32>)>, Derived) {
    let mut landed = Vec::new();
    let mut derived = Derived::default();
    let open = |c: &&Completion| c.landed_at.is_none() && c.outcome == WorkOutcome::Succeeded;
    for completion in state.completions.iter().filter(open) {
        let Some(sha) = &completion.sha else { continue };
        match landing(git, config, sha) {
            Known::Yes(Landing::Landed) => {
                landed.push((completion.id.clone(), drift(repo, git, config, completion)))
            }
            Known::Yes(other) => {
                derived.landing.insert(completion.id.to_string(), other);
            }
            Known::Unknown(_) => {}
        }
    }
    (landed, derived)
}

pub fn run(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    match ctx.command {
        "hold" => hold(ctx, args),
        "resume" => resume(ctx, args),
        "settle" => settle(ctx, args),
        _ => completion(ctx, args),
    }
}

fn hold(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut key, mut id, mut all) = (None, None, false);
    let (mut reason, mut owner, mut resume) = (String::new(), String::new(), String::new());
    while let Some(arg) = args.next()? {
        match arg {
            Long("reason") => reason = value(&mut args)?,
            Long("owner") => owner = value(&mut args)?,
            Long("resume") => resume = value(&mut args)?,
            Long("completion") => id = Some(value(&mut args)?),
            Long("all") => all = true,
            Value(v) if key.is_none() => key = Some(v.string()?),
            other => return Err(other.unexpected().into()),
        }
    }
    if all {
        if key.is_some() || id.is_some() {
            return Err(CliError::Usage(
                "--all에는 과제 키나 --completion을 함께 주지 않습니다.".into(),
            ));
        }
        return hold_all(ctx, reason, owner, resume);
    }
    // 키 없는 보고는 `--completion <메시지 ID>`만으로 보류한다(X-06의 탈출구)
    let key = match (key, &id) {
        (None, Some(_)) => None,
        (key, _) => Some(task_key(key)?),
    };
    if [&reason, &owner, &resume]
        .iter()
        .any(|v| v.trim().is_empty())
    {
        return Err(CliError::Usage(
            "보류에는 --reason, --owner, --resume 셋이 모두 필요합니다.".into(),
        ));
    }
    let now = fullops_store::now();
    let state = load_state(ctx)?;
    // 보고가 없거나 보고 뒤에 재작업이 돌면 멈추려는 것은 도는 worker다
    if let (Some(key), None) = (&key, &id) {
        let waiting = state.completions.iter().filter(|c| c.is_pending());
        let after = waiting.filter(|c| c.key.as_ref() == Some(key));
        let after = after.map(|c| c.received_at).max();
        let busy = running(&state, key, |d| {
            after.is_none_or(|at| d.is_work() && d.started_at > at)
        });
        if !busy.is_empty() {
            return hold_running(ctx, key, &busy, new_hold(&reason, &owner, &resume, now)?);
        }
    }
    let picked = pick(&state, key.as_ref(), id.as_deref(), false)?;
    let running = running_merge(&[&picked], now);
    // 보고를 골라 걸면 그 보고만의 보류다. 과제의 뒤 보고는 붙들지 않는다(`State::on_hold`)
    let only = id.iter().map(|_| ("report".to_string(), json!(true)));
    let extra: fullops_core::model::Extra = only.collect();
    ctx.update_state(None, |state| {
        let open = |c: &&mut Completion| c.id == picked.id;
        if let Some(completion) = state.completions.iter_mut().find(open) {
            completion.hold = Some(Hold {
                reason: reason.clone(),
                owner: owner.clone(),
                resume: resume.clone(),
                at: now,
                extra: extra.clone(),
            });
        }
        // 보류는 lead가 그 보고를 처리했다는 뜻이다
        ack(state, now, |m| m.id == picked.id);
    })?;
    let human = match &key {
        Some(key) => format!(
            "{key} 보류: {reason} (담당 {owner}, 재개 조건 {resume}). 재개는 `fullops resume {key}`"
        ),
        None => format!(
            "완료 보고 {id} 보류: {reason} (담당 {owner}, 재개 조건 {resume}). 재개는 `fullops completion set-sha {id} <SHA> --key <KEY>`로 키를 적은 뒤 `fullops resume <KEY>`",
            id = picked.id
        ),
    };
    let only = match id {
        Some(_) => ". 이 보고만 보류하고, 뒤에 오는 보고는 막지 않는다",
        None => "",
    };
    let human = format!("{human}{only}{running}");
    ctx.print(
        &human,
        json!({ "key": key, "completion": picked.id, "held": true }),
    );
    Ok(EXIT_OK)
}

/// 보류한 보고를 뒤에서 병합하는 중이면 덧붙일 글.
fn running_merge(held: &[&Completion], now: i64) -> &'static str {
    match held.iter().any(|c| c.merging(now)) {
        true => {
            ". 뒤에서 도는 병합이 이 보고를 검사하고 있다. 넣기 바로 전에 보류를 보고 뺀다. 이미 넣는 중이었으면 들어갈 수 있으니 병합 결과의 알림으로 확인한다"
        }
        false => "",
    }
}

/// 그 과제의 아직 정산되지 않은 배정 가운데 `which`인 것의 ID.
fn running(state: &State, key: &TaskKey, which: impl Fn(&Dispatch) -> bool) -> Vec<DispatchId> {
    let mine = |d: &&Dispatch| d.key == *key && d.counts() && d.settled.is_none() && which(d);
    let ids = state.dispatches.iter().filter(mine).map(|d| d.id.clone());
    ids.collect()
}

/// lead가 불렀는가. 워크트리로 가른 좌석만으로는 lead 체크아웃으로 옮겨 가 부른 worker를 모른다: 터미널도 본다.
pub(super) fn by_lead(ctx: &Ctx) -> Result<bool, CliError> {
    let mine =
        ["ORCA_AGENT_SESSION_ID", "ORCA_TERMINAL_HANDLE"].map(|name| std::env::var(name).ok());
    let worker = load_state(ctx)?
        .dispatches
        .iter()
        .filter(|d| d.settled.is_none() || d.is_sub())
        .any(|d| d.terminal.is_some() && mine.contains(&d.terminal));
    Ok(!worker && ctx.caller()?.actor.is_lead())
}

/// 도는 배정을 멈춰 둔다. X-03이 이 기록을 보고 worker를 막지 않으므로 lead만 적는다.
fn hold_running(ctx: &Ctx, key: &TaskKey, ids: &[DispatchId], hold: Hold) -> Result<u8, CliError> {
    if !by_lead(ctx)? {
        return Err(refused("HD-01", "lead", &[key.as_str()]));
    }
    ctx.update_state(None, |state| {
        for d in state.dispatches.iter_mut().filter(|d| ids.contains(&d.id)) {
            d.extra.insert("hold".into(), json!(hold));
        }
    })?;
    ctx.print(
        &format!(
            "{key}의 도는 배정 {}건 보류: {} (담당 {}, 재개 조건 {}). 멈출 것이면 worker에게 알린다. 그 전에 완료 보고가 와도 자동으로 병합하지 않는다. 재개는 `fullops resume {key}`",
            ids.len(),
            hold.reason,
            hold.owner,
            hold.resume
        ),
        json!({ "key": key, "dispatches": ids, "held": true }),
    );
    Ok(EXIT_OK)
}

fn new_hold(reason: &str, owner: &str, resume: &str, at: i64) -> Result<Hold, CliError> {
    if [reason, owner, resume].iter().any(|v| v.trim().is_empty()) {
        return Err(CliError::Usage(
            "보류에는 --reason, --owner, --resume 셋이 모두 필요합니다.".into(),
        ));
    }
    Ok(Hold {
        reason: reason.into(),
        owner: owner.into(),
        resume: resume.into(),
        at,
        extra: Default::default(),
    })
}

/// `hold --all`: 지금 통합 대기인 보고를 모두 보류하고 레포 전체 병합 보류를 건다(이슈 #89).
/// 보류가 걸려 있는 동안 `[integration] auto_merge_on_accept`는 수락된 보고를 병합하지 않고 같은 사유로 보류한다.
fn hold_all(ctx: &Ctx, reason: String, owner: String, resume: String) -> Result<u8, CliError> {
    let now = fullops_store::now();
    let gate = new_hold(&reason, &owner, &resume, now)?;
    let (held, running) = ctx.update_state(None, |state| {
        let mut held = Vec::new();
        let pending: Vec<&Completion> = state.pending().collect();
        let running = running_merge(&pending, now);
        for c in state.completions.iter_mut().filter(|c| c.is_pending()) {
            c.hold = Some(gate.clone());
            held.push(c.id.clone());
        }
        ack(state, now, |m| held.contains(&m.id));
        state.merge_gate = Some(gate.clone());
        (held, running)
    })?;
    ctx.print(
        &format!(
            "병합 보류: {reason} (담당 {owner}, 재개 조건 {resume}). 지금 보류한 보고 {}건. 이후 자동 병합도 이 사유로 보류한다. 해제와 한꺼번에 병합은 `fullops resume --all --merge`{running}",
            held.len()
        ),
        json!({ "held": held, "gate": true }),
    );
    Ok(EXIT_OK)
}

/// `resume --all [--merge]`: 레포 전체 보류를 풀고 보류된 보고를 모두 통합 대기로 돌린다. `--merge`면 그 과제들을 백그라운드로 병합한다.
fn resume_all(ctx: &Ctx, merge: bool) -> Result<u8, CliError> {
    let (released, left) = ctx.update_state(None, |state| {
        state.merge_gate = None;
        let mut keys: Vec<TaskKey> = Vec::new();
        for c in state
            .completions
            .iter_mut()
            .filter(|c| c.hold.is_some() && c.gathered().is_none() && c.landed_at.is_none())
        {
            c.released_hold = c.hold.take();
            if let Some(key) = c.key.clone().filter(|k| !keys.contains(k)) {
                keys.push(key);
            }
        }
        let held = |d: &&Dispatch| d.counts() && d.hold().is_some();
        let left = state.dispatches.iter().filter(held);
        let left: BTreeSet<TaskKey> = left.map(|d| d.key.clone()).collect();
        (keys, left)
    })?;
    let list: Vec<&str> = released.iter().map(TaskKey::as_str).collect();
    // 배정의 보류는 worker를 멈춰 둔 것일 수 있어 함께 풀지 않는다
    let each: Vec<String> = left
        .iter()
        .map(|k| format!("`fullops resume {k}`"))
        .collect();
    let rest = match each.as_slice() {
        [] => String::new(),
        each => format!(" 배정에 건 보류는 남았습니다. 풀 때: {}", each.join(", ")),
    };
    if merge && !released.is_empty() {
        ctx.note(&format!("보류를 풀었습니다: {}.{rest}", list.join(", ")));
        let opts = super::merge_jobs::Options {
            no_push: false,
            accept_lint: None,
        };
        let seen = super::merge::Seen::now(ctx, &released)?;
        return super::merge_jobs::start(ctx, released, &opts, seen);
    }
    let next = match list.as_slice() {
        [] => "보류된 보고가 없습니다.".to_string(),
        keys => format!(
            "통합 대기로 돌아갔습니다: {}. 다음: `fullops merge {}`",
            keys.join(", "),
            keys.join(" ")
        ),
    };
    ctx.print(
        &format!("병합 보류를 풀었습니다. {next}{rest}"),
        json!({ "released": released, "gate": false, "held_dispatches": left }),
    );
    Ok(EXIT_OK)
}

fn resume(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut key, mut id, mut all, mut merge) = (None, None, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Long("completion") => id = Some(value(&mut args)?),
            Long("all") => all = true,
            Long("merge") => merge = true,
            Value(v) if key.is_none() => key = Some(v.string()?),
            other => return Err(other.unexpected().into()),
        }
    }
    if all {
        if key.is_some() || id.is_some() {
            return Err(CliError::Usage(
                "--all에는 과제 키나 --completion을 함께 주지 않습니다.".into(),
            ));
        }
        return resume_all(ctx, merge);
    }
    if merge {
        return Err(CliError::Usage("--merge는 --all과 함께 씁니다.".into()));
    }
    let key = task_key(key)?;
    let state = load_state(ctx)?;
    let picked = pick(&state, Some(&key), id.as_deref(), true);
    // 한도나 실패로 정산된 배정의 보류도 다음 보고에 이어지므로 함께 푼다
    let held = state.dispatches.iter();
    let held = held.filter(|d| d.key == key && d.counts() && d.hold().is_some());
    let held: Vec<DispatchId> = held.map(|d| d.id.clone()).collect();
    if id.is_none() && !held.is_empty() {
        ctx.update_state(None, |state| {
            for d in state.dispatches.iter_mut().filter(|d| held.contains(&d.id)) {
                d.extra.remove("hold");
            }
        })?;
        let text = format!(
            "{key}의 배정 {}건의 보류를 풀었습니다. 멈춘 worker가 있으면 이어 가라고 알린다.",
            held.len()
        );
        if picked.is_err() {
            ctx.print(
                &text,
                json!({ "key": key, "dispatches": held, "held": false }),
            );
            return Ok(EXIT_OK);
        }
        ctx.note(&text);
    }
    let picked = picked?;
    ctx.update_state(None, |state| {
        let open = |c: &&mut Completion| c.id == picked.id;
        if let Some(completion) = state.completions.iter_mut().find(open) {
            completion.released_hold = completion.hold.take();
        }
    })?;
    ctx.print(
        &format!("{key} 재개: 통합 대기로 돌아갔습니다. 다음: `fullops merge {key}`"),
        json!({ "key": key, "completion": picked.id, "held": false }),
    );
    Ok(EXIT_OK)
}

fn settle(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    if let Some(arg) = args.next()? {
        return Err(arg.unexpected().into());
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    fetch(ctx, &git, config)?;
    let state = load_state(ctx)?;
    let (landed, derived) = recompute(repo, &git, config, &state);
    let ids: Vec<&MessageId> = landed.iter().map(|(id, _)| id).collect();
    for id in settle_merged(ctx, &git, &ids, Duration::from_secs(60))? {
        ctx.note(&format!(
            "옛 배정 `{id}`은 남겼습니다. 아직 돌고 있거나, 보고를 받지 않았거나(`fullops wait`로 받습니다), Orca에 확인하지 못했습니다. 끝난 뒤 이 명령을 다시 실행합니다."
        ));
    }
    let now = fullops_store::now();
    let spent = super::spent::closing(&state, &ids);
    let (archived, expired) = ctx.update_state(Some(&derived), |state| {
        for (id, drift) in &landed {
            mark_landed(state, id, *drift, now);
        }
        archive_done(repo, state, &spent)
    })?;
    super::review::sweep(ctx, &git, None);
    let ids: Vec<&str> = landed.iter().map(|(id, _)| id.as_str()).collect();
    let drifted: Vec<String> = landed
        .iter()
        .filter_map(|(id, drift)| Some(format!("{id}(+{}커밋)", (*drift)?)))
        .collect();
    let mut human = format!(
        "통합 확인 {}건, 통합 대기로 남은 것 {}건.",
        landed.len(),
        derived.landing.len()
    );
    if !drifted.is_empty() {
        human.push_str(&format!(
            " 기본 브랜치가 보고 SHA 뒤의 커밋을 함께 담았습니다: {}.",
            drifted.join(", ")
        ));
    }
    if !expired.is_empty() {
        human.push_str(&format!(" {}", told_expired(&expired)));
    }
    ctx.print(
        &human,
        json!({ "landed": ids, "archived": archived, "pending": derived.landing, "expired": expired }),
    );
    Ok(EXIT_OK)
}

fn completion(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut words, mut key) = (Vec::new(), None);
    let (mut how, mut reason, mut decision, mut land) = (None, String::new(), None, None);
    let mut report = None;
    while let Some(arg) = args.next()? {
        match arg {
            Long("key") => key = Some(task_key(Some(value(&mut args)?))?),
            Long("as") => how = Some(value(&mut args)?),
            Long("reason") => reason = value(&mut args)?,
            Long("decision") => decision = Some(value(&mut args)?),
            Long("sha") => land = Some(value(&mut args)?),
            Long("completion") => report = Some(value(&mut args)?),
            Value(v) => words.push(v.string()?),
            other => return Err(other.unexpected().into()),
        }
    }
    if let [verb, id] = words.as_slice()
        && verb == "close"
    {
        return close(ctx, id, how, reason, decision);
    }
    if let ([verb, key], Some(sha)) = (words.as_slice(), &land)
        && verb == "land"
    {
        return outside::land(ctx, key, sha, &reason, report.as_deref());
    }
    let [verb, id, rev] = words.as_slice() else {
        return Err(CliError::Usage(
            "사용법: fullops completion set-sha <메시지 ID> <SHA> [--key <KEY>] | fullops completion close <메시지 ID> --as abandoned|superseded --reason \"<사유>\" [--decision <ID>] | fullops completion land <KEY> --sha <기본 브랜치의 커밋> [--completion <메시지 ID>] [--reason \"<사유>\"]".into(),
        ));
    };
    if verb != "set-sha" {
        return Err(CliError::Usage(format!("모르는 하위 명령입니다: {verb}")));
    }
    let git = GitCli::cli(ctx.repo()?.root.clone());
    let sha = commit(&git, rev).ok_or_else(|| refused("HD-02", "sha", &[rev.as_str()]))?;
    let found = |c: &Completion| c.id.as_str() == id;
    match load_state(ctx)?.completions.iter().find(|c| found(c)) {
        None => return Err(refused("HD-02", "unknown", &[id.as_str()])),
        Some(c) if c.landed_at.is_some() => return Err(refused("HD-02", "landed", &[id.as_str()])),
        Some(_) => {}
    }
    ctx.update_state(None, |state| {
        if let Some(completion) = state.completions.iter_mut().find(|c| found(c)) {
            completion.sha = Some(sha.clone());
            completion.sha_source = Some(ShaSource::Manual);
            if key.is_some() {
                completion.key = key.clone();
            }
        }
    })?;
    ctx.print(
        &format!("완료 보고 {id}의 SHA를 {sha}로 적었습니다."),
        json!({ "completion": id, "sha": sha, "key": key }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_reports_of_a_task_are_kept_for_the_archive_line() {
        let report = |id: &str, key: &str, outcome, direct, at| Completion {
            id: MessageId::new(id).unwrap(),
            dispatch: None,
            key: Some(TaskKey::new(key).unwrap()),
            role: None,
            branch: None,
            sha: None,
            sha_source: None,
            direct,
            outcome,
            received_at: at,
            hold: None,
            released_hold: None,
            landed_at: None,
            drift: None,
            extra: Default::default(),
        };
        let state = State {
            completions: vec![
                report("m1", "KL-1", WorkOutcome::Failed, false, 10),
                report("m2", "KL-1", WorkOutcome::Succeeded, false, 20),
                report("m3", "KL-1", WorkOutcome::Failed, true, 30),
                report("m4", "KL-2", WorkOutcome::Failed, false, 40),
            ],
            ..State::default()
        };
        // 그 과제의 실패 보고만, 직접 보고는 빼고
        assert_eq!(failed_at(&state, &TaskKey::new("KL-1").unwrap()), [10]);
    }
}

/// 병합하지 않을 완료 보고를 닫는다(주인이 중단한 작업 `abandoned`, 다른 SHA로 이미 들어간 보고 `superseded`).
/// 통합 대기·보류에서 빠지고(`landed_at`), 무엇으로 닫았는지는 `closed`에 남는다. archive로 옮기지 않는다.
fn close(
    ctx: &Ctx,
    id: &str,
    how: Option<String>,
    reason: String,
    decision: Option<String>,
) -> Result<u8, CliError> {
    let how = how.filter(|h| h == "abandoned" || h == "superseded");
    let (Some(how), false) = (how, reason.trim().is_empty()) else {
        return Err(CliError::Usage(
            "사용법: fullops completion close <메시지 ID> --as abandoned|superseded --reason \"<사유>\" [--decision <ID>]".into(),
        ));
    };
    let found = |c: &Completion| c.id.as_str() == id;
    match load_state(ctx)?.completions.iter().find(|c| found(c)) {
        None => return Err(refused("HD-02", "unknown", &[id])),
        Some(c) if c.landed_at.is_some() => return Err(refused("HD-02", "landed", &[id])),
        Some(_) => {}
    }
    let now = fullops_store::now();
    let closed = json!({ "how": how, "reason": reason, "decision": decision, "at": now });
    ctx.update_state(None, |state| {
        if let Some(c) = state.completions.iter_mut().find(|c| found(c)) {
            c.extra.insert("closed".into(), closed.clone());
            let id = c.id.clone();
            mark_landed(state, &id, None, now);
        }
        // 이 보고에 자리를 내준 앞의 보고는 통합 대기로 돌아온다
        for c in &mut state.completions {
            if c.extra.get("replaced").and_then(|v| v.as_str()) == Some(id) {
                c.extra.remove("replaced");
            }
        }
    })?;
    ctx.print(
        &format!("완료 보고 {id}를 병합 없이 닫았습니다({how}). 통합 대기와 보류에서 빠지고 기록은 state에 남습니다."),
        json!({ "completion": id, "closed": closed }),
    );
    Ok(EXIT_OK)
}
