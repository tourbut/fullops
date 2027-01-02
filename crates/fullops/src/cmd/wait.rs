//! `fullops wait`: 메시지 받기, 완료 보고 기록, 처리 표시(`--ack`), Orca가 깨울 수 없는 세션의 기다림(설계 8.6절).
//! 미리 보기(`--peek`)로 받은 것을 `state.json`에 기록한 다음에만 소비형 `check`를 부른다.

use super::dispatch::{step_refusal, usage, value};
use super::{merge::auto, merge_jobs};
use crate::cli::{CliError, Ctx, EXIT_OK, session_handle};
use fullops_core::flow::{self, body_shas};
use fullops_core::messages::flow as text;
use fullops_core::model::{
    AckBy, Config, Dispatch, DispatchId, Extra, Known, Landing, MessageId, OrcaMessage, RoleId,
    Run, RunId, RunOwner, Settled, SettledHow, Sha, State, TaskKey, Waiter, WorkOutcome, ack_by,
    orca_wakes,
};
use fullops_ext::{CheckMode, ExtError, Git, GitCli, Orca, OrcaCli};
use lexopt::prelude::*;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// 기다림을 깨우는 종류. `heartbeat`·`status`는 깨우는 조건에 없다.
const WAKE_TYPES: &[&str] = &[
    "worker_done",
    "question",
    "escalation",
    "dispatch",
    "merge_ready",
    "handoff",
    "decision_gate",
];
/// 한 번의 기다림 호출 상한(미정-M3).
const WAIT_SLICE: Duration = Duration::from_secs(600);
/// 배정 뒤 이만큼 지나도 첫 턴이 없으면(세션이 묶이지 않았으면) 시작하지 못한 것으로 본다.
const UNSTARTED_AFTER: i64 = 10 * 60;

/// 그 Run에서 배정 뒤 첫 턴을 시작하지 못한 worker. 크레딧·한도 시작 화면에서 멈추면 첫 프롬프트 hook이 돌지 않아 세션이 묶이지 않는다.
/// 첫 프롬프트 hook이 없는 호스트는 늘 묶이지 않으므로 빼고, 끝났거나(정산) 묶인 배정도 뺀다.
/// 시작 화면에서 읽은 원인: 크레딧이 모자라면 `credit`, 사용 한도면 `limit`, 그 밖은 없음.
/// shortcut: 영어 문구의 낱말로만 가른다, 호스트가 다른 말로 알리면 그 문구를 더한다
fn cause_of(screen: &[String]) -> Option<&'static str> {
    let text = screen.join("\n").to_lowercase();
    if text.contains("credit") {
        Some("credit")
    } else if text.contains("limit") {
        Some("limit")
    } else {
        None
    }
}

/// 배정 뒤 첫 턴이 없는 worker. `screen`은 터미널 화면 끝 줄을 읽는다(읽지 못하면 `None`, 알림은 그대로 낸다).
fn unstarted(
    state: &State,
    run: &RunId,
    now: i64,
    screen: impl Fn(&str) -> Option<Vec<String>>,
) -> Vec<Json> {
    state
        .dispatches
        .iter()
        .filter(|d| {
            &d.run == run
                && !d.is_reservation()
                && d.settled.is_none()
                && d.bound_session.is_none()
                && now - d.started_at >= UNSTARTED_AFTER
                && fullops_core::model::host_of_agent(&d.tuple.agent)
                    .is_some_and(|h| fullops_core::model::caps_of(h).prompt_event)
        })
        .map(|d| {
            let tail = d.terminal.as_deref().and_then(&screen);
            let cause = tail.as_deref().and_then(cause_of);
            json!({"dispatch": d.id, "key": d.key, "role": d.role, "terminal": d.terminal,
                   "minutes": (now - d.started_at) / 60, "screen": tail, "cause": cause})
        })
        .collect()
}

/// 다른 세션이 맡은 Run의 거절. `run-use`는 앞 세션이 살아 있어도 Run을 옮기므로 `--take`를 받아야 부른다.
/// 등록된 중계가 맡았으면 가져오는 길을 권하지 않는다.
pub(super) fn held(config: &Config, run: &RunId, holder: Option<&str>) -> CliError {
    match holder {
        Some(holder) if config.relays(holder) => step_refusal(
            "wait",
            format!(
                "Run `{run}`은 등록된 중계({holder})가 맡고 있다. 그 Run의 보고는 중계가 받는다."
            ),
            "이 세션이 연 Run을 쓴다. 없으면 `fullops dispatch`가 새로 만든다",
        ),
        _ => step_refusal(
            "wait",
            match holder {
                Some(holder) => {
                    format!("Run `{run}`은 다른 세션({holder})이 맡고 있어 가져오지 않았다.")
                }
                None => format!(
                    "Run `{run}`은 이 세션이 맡고 있다는 기록이 없다. 다른 세션이 맡았을 수 있어 가져오지 않았다."
                ),
            },
            &format!(
                "그 세션이 끝났을 때만 `fullops wait --run {run} --take`로 이어받는다. 아직 일하면 그대로 둔다"
            ),
        ),
    }
}

/// Orca가 `consumer_fenced`로 거절한 까닭. 코드는 하나이고 문구로만 갈린다(`docs/contracts/orca.md` 2.2절).
enum Fence {
    /// 다른 세션이 맡았다. 값은 그 세션의 주소다.
    Held(String),
    /// 아무도 맡지 않았다.
    Free,
    /// 이 세션은 다른 Run(값)에 묶여 있다. 물은 Run을 누가 맡았는지는 말하지 않는다.
    Elsewhere(String),
    /// 모르는 문구. 값은 그 원문이다.
    Other(String),
}

fn fenced(error: &ExtError) -> Option<Fence> {
    let ExtError::Failed { stderr, .. } = error else {
        return None;
    };
    let after = |mark: &str| {
        let word = stderr.split_once(mark)?.1.split_whitespace().next()?;
        Some(word.trim_end_matches(['.', ',']).to_string())
    };
    stderr.contains("consumer_fenced").then(|| {
        if let Some(holder) = after("which is bound to ") {
            Fence::Held(holder)
        } else if stderr.contains("has no coordinator now") {
            Fence::Free
        } else if let Some(run) = after("This caller is bound to Run ") {
            Fence::Elsewhere(run)
        } else {
            Fence::Other(stderr.trim().to_string())
        }
    })
}

/// `run-use`로 Run을 이 세션에 묶고 적는다. Orca는 그때 이 세션이 맡은 다른 Run을 모두 푼다: 기록도 풀어야 X-05와
/// `dispatch`가 풀린 Run을 이 세션이 맡은 것으로 보지 않는다. 핸들이 없는 세션은 적을 것이 없다.
fn bind(
    ctx: &Ctx,
    orca: &OrcaCli,
    run: &RunId,
    handle: Option<&str>,
) -> Result<Result<(), ExtError>, CliError> {
    let generation = |id: &RunId| orca.run_show(id).ok().and_then(|(_, at)| at);
    let state = fullops_store::read_state(ctx.repo()?)
        .yes()
        .unwrap_or_default();
    let mine = |r: &&Run| {
        &r.id != run && r.closed_at.is_none() && orca_wakes(handle, r.coordinator.as_deref())
    };
    let others: Vec<_> = state
        .runs
        .iter()
        .filter(mine)
        .map(|r| (&r.id, generation(&r.id)))
        .collect();
    if let Err(e) = orca.run_use(run) {
        return Ok(Err(e));
    }
    let Some(handle) = handle else {
        return Ok(Ok(()));
    };
    // 딱 1 올랐을 때만 이 호출이 푼 것이다. 그 밖에는 이미 남이 맡았거나 그 사이에 맡았을 수 있어 모르는 것으로 둔다
    let freed: Vec<_> = others
        .into_iter()
        .map(|(id, before)| {
            let after = generation(id);
            (id, after.filter(|at| before == Some(at - 1)))
        })
        .collect();
    ctx.update_state(None, |s| {
        for r in s.runs.iter_mut() {
            if &r.id == run {
                r.hold(handle);
            } else if let Some((_, at)) = freed.iter().find(|(id, _)| **id == r.id) {
                r.release(*at);
            }
        }
    })?;
    if !freed.is_empty() {
        let ids: Vec<&str> = freed.iter().map(|(id, _)| id.as_str()).collect();
        ctx.note(&format!(
            "Orca는 한 Run을 이어받은 세션의 다른 Run을 푼다. 풀린 Run: {}. 그 보고는 이 세션을 깨우지 않는다. `{run}`의 worker가 끝난 뒤 `fullops wait --run <풀린 Run>`으로 받는다.",
            ids.join(", ")
        ));
    }
    Ok(Ok(()))
}

/// 맡은 세션이 `holder`라고 적는다.
fn record_holder(ctx: &Ctx, run: &RunId, holder: &str) -> Result<(), CliError> {
    ctx.update_state(None, |s| {
        if let Some(found) = s.runs.iter_mut().find(|r| &r.id == run) {
            found.hold(holder);
        }
    })
}

/// Orca 호출의 실패 처리(설계 8.6절 10단계): 바로 한 번 다시, 그래도 실패하면 30초 뒤 다시, 세 번이면 종료 코드 4.
/// `--take`를 받았거나 아무도 맡지 않은 Run일 때만 다시 하기 전에 `run-use`를 부른다. 다른 세션이 맡았으면 그 세션을 적고 바로 거절한다.
fn retry<T>(
    ctx: &Ctx,
    orca: &OrcaCli,
    run: &RunId,
    take: bool,
    handle: Option<&str>,
    mut call: impl FnMut() -> Result<T, ExtError>,
) -> Result<T, CliError> {
    let mut failures = 0;
    loop {
        let result = match call() {
            Err(first) if first != ExtError::NotFound => {
                let refuse = |reason: String, more: &str| {
                    let escape = format!(
                        "다른 세션이 맡고 있지 않을 때만 `fullops wait --run {run} --take`로 다시 묶는다{more}"
                    );
                    Err(step_refusal("wait", reason, &escape))
                };
                match fenced(&first).filter(|_| !take) {
                    Some(Fence::Held(holder)) => {
                        record_holder(ctx, run, &holder)?;
                        return Err(held(ctx.config()?, run, Some(&holder)));
                    }
                    Some(Fence::Elsewhere(other)) => {
                        ctx.update_state(None, |s| {
                            if let Some(found) = s.runs.iter_mut().find(|r| &r.id == run) {
                                found.release(None);
                            }
                        })?;
                        return refuse(
                            format!(
                                "Orca에서 이 세션은 Run `{other}`에 묶여 있고 Run `{run}`에는 묶여 있지 않다. `{run}`을 누가 맡았는지는 Orca가 말하지 않아 가져오지 않았다."
                            ),
                            &format!(". 그때 `{other}`의 묶음은 풀린다"),
                        );
                    }
                    Some(Fence::Other(text)) => {
                        return refuse(
                            format!("Orca가 Run `{run}`의 요청을 거절했다: {text}"),
                            &format!(
                                ". 그 Run의 상태는 `orca orchestration run-show --id {run}`으로 본다"
                            ),
                        );
                    }
                    free => {
                        if take || free.is_some() {
                            let _ = bind(ctx, orca, run, handle)?;
                        }
                    }
                }
                call()
            }
            first => first,
        };
        match result {
            Ok(value) => return Ok(value),
            Err(ExtError::NotFound) => {
                return Err(CliError::External("Orca 실행 파일을 찾지 못했다".into()));
            }
            Err(e) => {
                failures += 1;
                if failures >= 3 {
                    return Err(CliError::External(format!(
                        "Orca 호출이 세 번 연속 실패했다: {e}"
                    )));
                }
                std::thread::sleep(Duration::from_secs(30));
            }
        }
    }
}

/// 대기 표식 `waiters/<run>.json`. 30초마다 `heartbeat`를 갱신하고 끝날 때 지운다.
struct WaiterMark {
    path: std::path::PathBuf,
    stop: Arc<AtomicBool>,
}

impl WaiterMark {
    fn start(path: std::path::PathBuf, sid: Option<fullops_core::model::SessionId>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let write = {
            let (path, sid) = (path.clone(), sid);
            move || {
                let waiter = Waiter {
                    pid: std::process::id(),
                    sid: sid.clone(),
                    heartbeat: fullops_store::now(),
                };
                let _ = fullops_store::write_json(&path, &waiter);
            }
        };
        write();
        let flag = stop.clone();
        std::thread::spawn(move || {
            let mut ticks = 0;
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                ticks += 1;
                if ticks % 30 == 0 && !flag.load(Ordering::Relaxed) {
                    write();
                }
            }
        });
        Self { path, stop }
    }
}

impl Drop for WaiterMark {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 이번 호출에서 받은 메시지의 본문과 알림. 저장하지 않고 출력에만 쓴다.
#[derive(Default)]
struct Received {
    seen: BTreeMap<MessageId, (OrcaMessage, Vec<String>)>,
    heartbeats: BTreeSet<MessageId>,
    status: BTreeSet<MessageId>,
}

/// 메시지 묶음을 `state.json`에 기록한다. 짧은 SHA와 역할 브랜치 tip은 잠금 밖에서 미리 푼다.
fn record(
    ctx: &Ctx,
    git: &GitCli,
    run: &RunId,
    messages: &[OrcaMessage],
    received: &mut Received,
) -> Result<(), CliError> {
    let config = ctx.config()?;
    // git은 잠금 밖에서 미리 부른다: 본문의 hex 풀기와, 한 본문에 SHA가 여럿일 때의 조상 관계
    let mut resolved: BTreeMap<String, Option<Sha>> = BTreeMap::new();
    let mut ancestry: BTreeMap<(Sha, Sha), bool> = BTreeMap::new();
    for msg in messages.iter().filter(|m| m.kind == "worker_done") {
        let mut named = Vec::new();
        for hex in body_shas(msg.body.as_deref().unwrap_or_default()) {
            let sha = git.rev_parse(&format!("{hex}^{{commit}}")).yes();
            named.extend(sha.clone());
            resolved.insert(hex, sha);
        }
        for (older, newer) in named.iter().flat_map(|a| named.iter().map(move |b| (a, b))) {
            if older != newer {
                let is = git.is_ancestor(older.as_str(), newer.as_str()).yes() == Some(true);
                ancestry.insert((older.clone(), newer.clone()), is);
            }
        }
    }
    // 이미 통합된 SHA: 병합으로 보관된 과제의 보고가 Orca에 안 읽음으로 남아 다시 올 때 통합 대기로 되살리지 않는다
    let landed: BTreeSet<&Sha> = resolved
        .values()
        .flatten()
        .filter(|sha| super::hold::landing(git, config, sha) == Known::Yes(Landing::Landed))
        .collect();
    let tips: BTreeMap<&RoleId, Option<Sha>> = config
        .roles
        .iter()
        .map(|(id, role)| {
            (
                id,
                git.rev_parse(&format!("refs/heads/{}", role.branch)).yes(),
            )
        })
        .collect();
    let notes = ctx.update_state(None, |s| {
        messages
            .iter()
            .map(|msg| {
                let now = fullops_store::now();
                let note = flow::record_message(
                    s,
                    run,
                    msg,
                    now,
                    &mut |hex| resolved.get(hex).cloned().flatten(),
                    &mut |role| tips.get(role).cloned().flatten(),
                    &mut |older, newer| {
                        ancestry.get(&(older.clone(), newer.clone())) == Some(&true)
                    },
                );
                let done = note.completion.as_ref().and_then(|c| c.sha.as_ref());
                let orphan =
                    |c: &fullops_core::model::Completion| c.id == msg.id && c.dispatch.is_none();
                if done.is_some_and(|sha| landed.contains(sha)) && s.completions.iter().any(orphan)
                {
                    super::hold::mark_landed(s, &msg.id, None, now);
                }
                note
            })
            .collect::<Vec<_>>()
    })?;
    // 세션을 모르는 `wait`(hook 밖의 셸)는 턴을 남기지 않는다
    if let Some(sid) = ctx.caller().ok().and_then(|c| c.sid)
        && let Err(e) = super::note_relay(ctx.repo()?, config, &sid, messages)
    {
        ctx.note(&format!(
            "중계 답의 턴을 `turns.jsonl`에 쓰지 못했다({e}). 이 답으로는 `fullops decision answer`가 DC-04로 거절될 수 있다."
        ));
    }
    for (msg, note) in messages.iter().zip(notes) {
        match (note.absorbed, msg.kind.as_str()) {
            (true, "heartbeat") => drop(received.heartbeats.insert(msg.id.clone())),
            (true, _) => drop(received.status.insert(msg.id.clone())),
            (false, _) => {
                let entry = received
                    .seen
                    .entry(msg.id.clone())
                    .or_insert_with(|| (msg.clone(), Vec::new()));
                entry.1.extend(note.notes);
            }
        }
    }
    Ok(())
}

/// 종료 hook(X-03)이 Orca 조회만으로 먼저 정산한 작업 배정인가: 성공으로 끝났는데 보고 메시지가 기록되지 않았고, 그 작업을 그 역할에 다시 배정하지 않았다(리뷰·조사 배정은 재배정이 아니다).
fn report_unread(state: &State, at: usize) -> bool {
    let d = &state.dispatches[at];
    let done = d.settled.as_ref().is_some_and(|s| {
        s.how == SettledHow::Done
            && s.message.is_none()
            && s.outcome == Some(WorkOutcome::Succeeded)
    });
    let again = |later: &Dispatch| {
        !later.is_sub() && later.is_work() && later.key == d.key && later.role == d.role
    };
    done && d.counts() && d.is_work() && !state.dispatches[at + 1..].iter().any(again)
}

/// 기록 없이 읽음 처리된 완료 보고(채팅 방식 세션에 배달된 메일, hook 시간 초과 중의 날것 check 등)를 되찾는다.
/// 아직 정산되지 않은 이 Run 배정의 worker_done과, 종료 hook이 먼저 정산한 배정(`report_unread`)의 성공 보고만이다.
/// 뒤의 것은 Orca가 그 배정을 성공으로 알고 그 배정의 worker가 보낸 것일 때만 받는다. 확인하지 못하면 다음 `wait`가 다시 본다.
fn record_missed(
    ctx: &Ctx,
    git: &GitCli,
    orca: &OrcaCli,
    run: &RunId,
    received: &mut Received,
) -> Result<(), CliError> {
    let Ok(mail) = orca.inbox(run) else {
        return Ok(());
    };
    let state = fullops_store::read_state(ctx.repo()?)
        .yes()
        .unwrap_or_default();
    let open: BTreeSet<&DispatchId> = state
        .dispatches
        .iter()
        .filter(|d| &d.run == run && d.settled.is_none())
        .map(|d| &d.id)
        .collect();
    let unread: BTreeSet<&DispatchId> = (0..state.dispatches.len())
        .filter(|&at| &state.dispatches[at].run == run && report_unread(&state, at))
        .map(|at| &state.dispatches[at].id)
        .collect();
    let missed: Vec<OrcaMessage> = mail
        .into_iter()
        .filter(|m| m.kind == "worker_done")
        .filter(|m| !state.messages.iter().any(|known| known.id == m.id))
        .filter(|m| {
            m.dispatch_id.as_ref().is_some_and(|d| {
                open.contains(d) || (unread.contains(d) && sent_by_its_worker(ctx, orca, d, m))
            })
        })
        .collect();
    record(ctx, git, run, &missed, received)
}

/// Orca가 그 배정을 성공으로 알고, 보낸 핸들이 그 배정의 worker인가. 성공 보고를 확인하지 못해 버리면 알린다.
fn sent_by_its_worker(ctx: &Ctx, orca: &OrcaCli, dispatch: &DispatchId, msg: &OrcaMessage) -> bool {
    if msg.outcome.as_deref() != Some("succeeded") {
        return false;
    }
    let ok = orca.worker_show(dispatch).is_ok_and(|view| {
        view.state == "succeeded" && view.terminal.is_some() && view.terminal == msg.from
    });
    if !ok {
        ctx.note(&format!(
            "배정 `{dispatch}`의 완료 보고 `{}`를 적지 않았다: 그 배정의 worker가 보낸 성공 보고인지 Orca에서 확인하지 못했다. `orca orchestration worker-show --dispatch {dispatch}`로 상태를 본다.",
            msg.id
        ));
    }
    ok
}

/// 남은 배정(`left`: 끊긴 부모의 하위 배정, 병합된 과제의 옛 배정)을 정산하고 `(보고 없이 닫은 것, 남긴 것)`을 돌려준다.
/// Orca가 끝났다고 하고 그 Run의 메일을 모두 기록한 뒤에만 닫는다: 이어받은 배정이 그 메시지를 읽어야 `fullops done`이 통과한다(R-11).
/// 리뷰·조사 배정의 메시지는 적지 않는다: lead가 `wait`로 받아야 할 일이 남는다. 받지 않은 보고가 있으면 닫지도 않는다.
/// 도는 것과 Orca에 확인하지 못한 것은 남긴다. `limit`은 Orca를 기다리는 시간의 합이다.
pub(super) fn settle_ended(
    ctx: &Ctx,
    git: &GitCli,
    limit: Duration,
    left: &dyn Fn(&State) -> Vec<(DispatchId, RunId)>,
) -> Result<(Vec<DispatchId>, Vec<DispatchId>), CliError> {
    let repo = ctx.repo()?;
    let now_left = || left(&fullops_store::read_state(repo).yes().unwrap_or_default());
    let started = Instant::now();
    let orca = || {
        let left = limit.saturating_sub(started.elapsed());
        let once = left.min(Duration::from_secs(15));
        (!left.is_zero()).then(|| OrcaCli::new(repo.root.clone(), once))
    };
    // 상태를 먼저 묻는다: 메일을 먼저 보면 그 사이에 보고하고 끝난 것을 놓친다
    let mut reported = Vec::new();
    let (ended, mut kept): (Vec<_>, Vec<_>) = now_left().into_iter().partition(|(id, _)| {
        let Some(Ok(view)) = orca().map(|orca| orca.worker_show(id)) else {
            return false;
        };
        if view.state == "succeeded" {
            reported.push(id.clone());
        }
        view.settled() || view.liveness == "exited"
    });
    let mut read = Vec::new();
    for run in ended.iter().map(|(_, run)| run).collect::<BTreeSet<_>>() {
        // `check`는 그 Run의 조율자(끊긴 worker)만 부를 수 있다. `inbox`는 누구나 읽고 안 읽은 것도 준다
        let Some(Ok(mut messages)) = orca().map(|orca| orca.inbox(run)) else {
            continue;
        };
        let known = fullops_store::read_state(repo).yes().unwrap_or_default();
        let ours = |m: &OrcaMessage| {
            ended
                .iter()
                .any(|(id, _)| Some(id) == m.dispatch_id.as_ref())
        };
        messages.retain(|m| ours(m) && !known.messages.iter().any(|k| k.id == m.id));
        messages.retain(|m| {
            let from = m.dispatch_id.as_ref().and_then(|id| known.dispatch(id));
            let Some(d) = from.filter(|d| d.counts() && !d.is_work()) else {
                return true;
            };
            if m.kind == "worker_done" {
                reported.push(d.id.clone());
            }
            false
        });
        record(ctx, git, run, &messages, &mut Received::default())?;
        read.push(run);
    }
    let (closing, unread): (Vec<_>, Vec<_>) = now_left()
        .into_iter()
        .filter(|(id, _)| ended.iter().any(|(e, _)| e == id))
        // 보고했다는데 그 보고를 찾지 못한 것도 남긴다
        .partition(|(id, run)| read.contains(&run) && !reported.contains(id));
    kept.extend(unread);
    let ids = |list: Vec<(DispatchId, RunId)>| list.into_iter().map(|(id, _)| id).collect();
    let closing: Vec<DispatchId> = ids(closing);
    if !closing.is_empty() {
        ctx.update_state(None, |s| {
            for d in &mut s.dispatches {
                if d.settled.is_none() && closing.contains(&d.id) {
                    d.settled = Some(Settled {
                        how: SettledHow::Lost,
                        outcome: None,
                        message: None,
                        at: fullops_store::now(),
                        extra: Default::default(),
                    });
                }
            }
        })?;
    }
    Ok((closing, ids(kept)))
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut run, mut acks, mut max_minutes, mut no_wait) = (None, Vec::new(), None, false);
    let mut take = false;
    while let Some(arg) = args.next()? {
        match arg {
            Long("run") => run = Some(value(&mut args)?),
            Long("ack") => acks.push(value(&mut args)?),
            Long("max-minutes") => {
                let text = value(&mut args)?;
                max_minutes = Some(
                    text.parse::<u64>()
                        .map_err(|_| usage("`--max-minutes <N>`은 0 이상의 정수다."))?,
                );
            }
            Long("no-wait") => no_wait = true,
            Long("take") => take = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let caller = ctx.caller()?;
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let owner = match &caller.actor.dispatch {
        Some(id) => RunOwner::Dispatch(id.clone()),
        None => RunOwner::Lead,
    };

    let handle = session_handle();

    // 1. Run 정하기
    let run = match run {
        Some(run) => RunId::new(run).map_err(|e| usage(e.to_string()))?,
        None => {
            let mut own: Vec<&Run> = state
                .runs
                .iter()
                .filter(|r| r.closed_at.is_none() && state.owns(r, &owner))
                .collect();
            // 이 세션의 Run이 있으면 다른 세션이 맡은 것은 고르지 않는다
            let elsewhere = |r: &&Run| r.held_elsewhere(handle.as_deref());
            if !own.iter().all(elsewhere) {
                own.retain(|r| !elsewhere(r));
            }
            match own.as_slice() {
                [only] => only.id.clone(),
                [] => {
                    return Err(usage(
                        "이 세션이 소유한 열린 Run이 없다. `--run <ID>`를 준다.",
                    ));
                }
                many => {
                    let ids: Vec<&str> = many.iter().map(|r| r.id.as_str()).collect();
                    return Err(step_refusal(
                        "wait",
                        format!("열린 Run이 여럿이다: {}.", ids.join(", ")),
                        "`--run <ID>`로 고른다",
                    ));
                }
            }
        }
    };
    // 남의 Run을 이 세션에 다시 묶으면 그 Run의 보고가 소유자 대신 여기로 온다(lead가 worker의 하위 Run을 가로챈다).
    // 한도·끊김으로 정산된 전임 worker의 Run은 다시 배정된 worker가 이어받는다
    let bound = caller.actor.is_lead() || caller.actor.dispatch.is_some();
    let found = state.runs.iter().find(|r| r.id == run);
    if let (true, Some(found)) = (bound, found)
        && !state.owns(found, &owner)
    {
        return Err(step_refusal(
            "wait",
            format!(
                "Run `{run}`은 이 세션이 소유한 Run이 아니다(소유: {}).",
                String::from(found.owner.clone())
            ),
            "`--run`을 빼거나 자기 Run을 준다. 하위 Run의 보고는 그 Run을 만든 worker가 받는다",
        ));
    }
    let orca = OrcaCli::new(repo.root.clone(), Duration::from_secs(15));
    let git = GitCli::cli(repo.root.clone());

    // 2. 다시 묶기와 깨움 판정
    let mut coordinator = state
        .runs
        .iter()
        .find(|r| r.id == run)
        .and_then(|r| r.coordinator.clone());
    let known = found.is_some();
    // 끝난 것으로 정산된 전임 worker의 Run은 `--take` 없이 이어받는다
    let inherit = bound && found.is_some_and(|r| r.owner != owner);
    let released = found.and_then(Run::released).filter(|_| handle.is_some());
    let elsewhere = !take
        && !inherit
        && match released {
            // 풀린 뒤 아무도 맡지 않았을 때만 다시 묶는다. 처리 표시만 할 때는 묻지 않는다
            Some(at) if acks.is_empty() => match orca.run_show(&run) {
                Ok((Some(holder), _)) => {
                    record_holder(ctx, &run, &holder)?;
                    coordinator = Some(holder);
                    !orca_wakes(handle.as_deref(), coordinator.as_deref())
                }
                Ok((None, now)) => now.is_none() || now != at,
                Err(_) => true,
            },
            Some(_) => true,
            None => found.is_none_or(|r| r.held_elsewhere(handle.as_deref())),
        };
    // 한꺼번에 표시만 할 때는 아무도 맡지 않은 Run도 가져오지 않는다
    let every = acks.iter().any(|id| id == "all");
    let marks = every && no_wait && !take;
    let elsewhere = elsewhere || (marks && !orca_wakes(handle.as_deref(), coordinator.as_deref()));
    // 처리 표시는 `state.json`만 쓰므로 Run을 가져오지 않고 한다
    if elsewhere && (acks.is_empty() || !known) {
        return Err(held(config, &run, coordinator.as_deref()));
    }
    let rebind = take || !orca_wakes(handle.as_deref(), coordinator.as_deref());
    match &handle {
        Some(handle) if rebind && !elsewhere => match bind(ctx, &orca, &run, Some(handle))? {
            Ok(()) => coordinator = Some(handle.clone()),
            Err(e) => ctx.note(&format!(
                "Run `{run}`을 이 세션에 다시 묶지 못했다({e}). 이 세션에서 기다린다."
            )),
        },
        _ => {}
    };
    let wakes = orca_wakes(handle.as_deref(), coordinator.as_deref());

    // 3. 처리 표시. Orca는 부르지 않는다
    let mut marked = String::new();
    if !known || inherit || !acks.is_empty() {
        let (unknown, kinds) = ctx.update_state(None, |s| {
            match s.runs.iter_mut().find(|r| r.id == run) {
                Some(found) if inherit && !marks => found.owner = owner.clone(),
                Some(_) => {}
                None => s.runs.push(Run {
                    id: run.clone(),
                    owner: owner.clone(),
                    coordinator: coordinator.clone(),
                    opened_at: fullops_store::now(),
                    closed_at: None,
                    extra: Extra::new(),
                }),
            }
            // `all`: 이 호출 전에 받은 것만이다. 병합이 처리하는 완료 보고는 남긴다
            let open = |m: &&fullops_core::model::Message| {
                every && m.run == run && m.acked_at.is_none() && ack_by(s, &m.id) == AckBy::Ack
            };
            let open = s.messages.iter().filter(open);
            let (ids, kinds): (Vec<String>, Vec<String>) =
                open.map(|m| (m.id.to_string(), m.kind.clone())).unzip();
            acks.retain(|id| id != "all");
            acks.extend(ids);
            let mut unknown = Vec::new();
            for id in &acks {
                match s.messages.iter_mut().find(|m| m.id.as_str() == id) {
                    Some(m) => m.acked_at = m.acked_at.or(Some(fullops_store::now())),
                    None => unknown.push(id.clone()),
                }
            }
            (unknown, kinds)
        })?;
        if every {
            let kinds = kinds.iter().map(String::as_str);
            marked = match text::tally(kinds) {
                none if none.is_empty() => "처리 표시할 메시지가 없다.".into(),
                some => format!("처리 표시를 적었다: {some}."),
            };
        }
        for id in unknown {
            ctx.note(&format!("모르는 메시지 ID다: {id}"));
        }
    }

    if elsewhere {
        let holder = coordinator.as_deref().unwrap_or("모르는 세션");
        ctx.print(
            &format!(
                "{} Run `{run}`은 이 세션이 맡고 있지 않아(맡은 세션: {holder}) 메시지는 받지 않았다.",
                match marked.is_empty() {
                    true => "처리 표시를 적었다.",
                    false => marked.as_str(),
                }
            ),
            json!({"run": run, "acked": acks, "held_by": coordinator}),
        );
        return Ok(EXIT_OK);
    }

    // 4. 대기 표식
    let waiting = !no_wait && !wakes;
    let _mark = waiting.then(|| WaiterMark::start(repo.waiter_path(&run), caller.sid.clone()));
    let minutes = max_minutes.unwrap_or(config.wait.check_minutes);
    let (started, limit) = (Instant::now(), Duration::from_secs(minutes * 60));
    let mut received = Received::default();
    record_missed(ctx, &git, &orca, &run, &mut received)?;
    let (mut idle_timeout, mut expired, mut lost) = (false, false, Vec::new());
    let mut swept = auto::Swept::default();
    swept.notes.extend((!marked.is_empty()).then_some(marked));
    loop {
        // 5·6. 받기: 미리 보기를 기록한 뒤에 소비한다
        let peeked = retry(ctx, &orca, &run, take, handle.as_deref(), || {
            orca.check(Some(&run), CheckMode::Peek)
        })?;
        record(ctx, &git, &run, &peeked.messages, &mut received)?;
        if !peeked.messages.is_empty() {
            for _ in 0..10 {
                let got = retry(ctx, &orca, &run, take, handle.as_deref(), || {
                    orca.check(Some(&run), CheckMode::Consume)
                })?;
                if got.messages.is_empty() {
                    break;
                }
                record(ctx, &git, &run, &got.messages, &mut received)?;
                // 읽음 표시를 스스로 하지 않는 옛 Orca
                if let Some(delivery) = got.delivery_id {
                    let ids: Vec<&MessageId> = got.messages.iter().map(|m| &m.id).collect();
                    ctx.update_state(None, |s| {
                        for m in s.messages.iter_mut().filter(|m| ids.contains(&&m.id)) {
                            m.delivery = Some(delivery.clone());
                        }
                    })?;
                    let _ = orca.check(Some(&run), CheckMode::AckLegacy(delivery));
                }
            }
        }
        // 단순한 완료는 뒤에서 병합하고, 리뷰가 필요한 것은 병합을 불러 보기 전에 리뷰로 보낸다
        if caller.actor.is_lead() && owner == RunOwner::Lead {
            match auto::sweep(ctx, &git, &run) {
                Ok(more) => {
                    swept.job = more.job.or(swept.job);
                    swept.notes.extend(more.notes);
                    swept.review = more.review;
                }
                Err(e) => ctx.note(&format!("보고를 미리 가르지 못했다: {}", e.message())),
            }
        }
        // 죽은 병합의 보고는 이 자리에서 다시 통합 대기로 돌아온다
        merge_jobs::sweep(ctx);
        // 7. 반환 판단
        let now = fullops_store::read_state(repo).yes().unwrap_or_default();
        let job = swept
            .job
            .as_ref()
            .and_then(|j| merge_jobs::finished(repo, &j.id));
        if !waiting
            || job.is_some()
            || now
                .messages
                .iter()
                .any(|m| m.run == run && m.acked_at.is_none() && !merging(&now, m))
        {
            break;
        }
        // 9. 생존 확인
        if expired {
            let views = retry(ctx, &orca, &run, take, handle.as_deref(), || {
                orca.worker_list(&run)
            })?;
            let dead: Vec<_> = views
                .iter()
                .filter(|v| v.liveness == "exited")
                .map(|v| v.dispatch.clone())
                .collect();
            lost = ctx.update_state(None, |s| {
                let mut lost = Vec::new();
                for d in s
                    .dispatches
                    .iter_mut()
                    .filter(|d| d.run == run && d.settled.is_none() && dead.contains(&d.id))
                {
                    d.settled = Some(Settled {
                        how: SettledHow::Lost,
                        outcome: None,
                        message: None,
                        at: fullops_store::now(),
                        extra: Extra::new(),
                    });
                    lost.push(json!({"dispatch": d.id, "key": d.key, "role": d.role}));
                }
                lost
            })?;
            idle_timeout = true;
            break;
        }
        // 8. 기다리기. keepalive 줄은 stderr라 읽고 버려진다
        let left = limit.saturating_sub(started.elapsed());
        // 뒤에서 도는 자동 병합의 결과는 Orca가 깨우지 않는 세션에 메시지로 오지 않는다
        let most = match swept.job {
            Some(_) => Duration::from_secs(5),
            None => WAIT_SLICE,
        };
        let slice = left.clamp(Duration::from_secs(1), most);
        retry(ctx, &orca, &run, take, handle.as_deref(), || {
            orca.check(
                Some(&run),
                CheckMode::PeekWait {
                    types: WAKE_TYPES,
                    timeout: slice,
                },
            )
        })?;
        expired = started.elapsed() >= limit;
    }

    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let left = super::dispatch::leftover(repo, config, &state, &caller.actor);
    // 병합할 과제가 모이는 대로 합친 커밋을 뒤에서 검사해 둔다. 자동 병합이 맡은 것은 거기서 검사한다
    if caller.actor.is_lead() && owner == RunOwner::Lead && !received.seen.is_empty() {
        super::merge::ahead::kick(ctx);
    }
    let (actionable, next) = report(&state, &run, &received, wakes, &left, &swept.review);
    // 스스로 모으거나 병합한 보고는 메시지를 보이지 않는다. 그 보고가 확인하라고 한 것은 따로 보인다
    let shown = |id: &MessageId| actionable.iter().any(|m| m["id"] == json!(id));
    let hidden = received.seen.iter().filter(|(id, _)| !shown(id));
    let hidden: Vec<String> = hidden
        .flat_map(|(id, seen)| unseen(&state, id, seen))
        .collect();
    swept.notes.extend(hidden);
    let due = caller
        .actor
        .is_lead()
        .then(|| super::review::batch::due(ctx, &git, &state))
        .flatten();
    let next = match due {
        Some(why) => format!("{why}: `fullops review batch`로 모은 과제를 리뷰한다. {next}"),
        None => next,
    };
    let merged = swept
        .job
        .as_ref()
        .map(|j| merge_jobs::finished(repo, &j.id).unwrap_or(j.clone()));
    // 생존 확인으로 끝난 것을 알아낸 배정은 이번에 정산돼 다음 wait에는 나오지 않는다. 지금 다시 배정하게 명령을 준다
    let redispatch: Vec<String> = lost
        .iter()
        .filter_map(|l| l["key"].as_str())
        .map(|k| format!("`fullops dispatch {k} --reason lost`"))
        .collect();
    let next = match redispatch.is_empty() {
        true => next,
        false => format!(
            "끝난 worker의 과제를 다시 배정한다: {}. 그다음 {next}",
            redispatch.join(", ")
        ),
    };
    let unstarted = unstarted(&state, &run, fullops_store::now(), |t| {
        orca.screen_tail(t, 5).ok()
    });
    let out = json!({
        "run": run, "idle_timeout": idle_timeout, "check_minutes": minutes, "actionable": actionable,
        "absorbed": {"heartbeats": received.heartbeats.len(), "status": received.status.len()},
        "auto_merge": merged, "notes": swept.notes,
        "lost": lost, "unstarted": unstarted, "orca_wakes": wakes, "next": next,
    });
    let mut human: Vec<String> = actionable
        .iter()
        .map(|m| {
            let text = |name: &str| m[name].as_str().unwrap_or("-").to_string();
            let mut line = format!(
                "- {} {} | 과제 {} | 역할 {} | SHA {} | 처리: {}",
                text("id"),
                text("type"),
                text("key"),
                text("role"),
                text("sha"),
                text("ack_by")
            );
            if let Some(body) = m["body"].as_str().filter(|b| !b.is_empty()) {
                line.push_str(&format!("\n  {body}"));
            }
            for note in m["notes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
            {
                line.push_str(&format!("\n  알림: {note}"));
            }
            line
        })
        .collect();
    human.extend(swept.notes.iter().map(|n| format!("알림: {n}")));
    if let Some(job) = &merged {
        human.push(match job.finished_at {
            Some(_) => format!("자동 병합 결과: {}", merge_jobs::results_text(job)),
            None => {
                let keys: Vec<&str> = job.keys.iter().map(TaskKey::as_str).collect();
                format!(
                    "단순한 완료라 뒤에서 병합한다: {}. {}",
                    keys.join(", "),
                    merge_jobs::told(job)
                )
            }
        });
    }
    if actionable.is_empty() {
        human.push("처리할 메시지가 없다.".into());
    }
    if idle_timeout {
        human.push(format!(
            "{minutes}분 동안 메시지가 없었다. 끝난 worker: {}건",
            lost.len()
        ));
    }
    for l in &lost {
        let text = |name: &str| l[name].as_str().unwrap_or("-").to_string();
        human.push(format!(
            "끝난 worker: 과제 {} | 역할 {} | 배정 {} | 보고 없이 끝났다. 워크트리에 남은 변경은 `fullops task recover --role {} --key {}`로 살리고 `fullops dispatch {} --reason lost`로 다시 배정한다",
            text("key"),
            text("role"),
            text("dispatch"),
            text("role"),
            text("key"),
            text("key")
        ));
    }
    for u in &unstarted {
        let text = |name: &str| u[name].as_str().unwrap_or("-").to_string();
        let reason = u["cause"].as_str().unwrap_or("limit|credit");
        let mut line = format!(
            "시작하지 못한 worker: 과제 {} | 역할 {} | 터미널 {} | 배정 {}분 뒤에도 첫 턴이 없다{}. 터미널 화면(한도·크레딧 시작 화면)을 확인하고 `fullops dispatch {} --reason {reason}`로 다시 배정한다",
            text("key"),
            text("role"),
            text("terminal"),
            u["minutes"],
            u["cause"]
                .as_str()
                .map(|c| format!(" | 원인 {c}"))
                .unwrap_or_default(),
            text("key")
        );
        for l in u["screen"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
        {
            line.push_str(&format!("\n  화면: {l}"));
        }
        human.push(line);
    }
    human.push(format!("다음: {next}"));
    ctx.print(&human.join("\n"), out);
    Ok(EXIT_OK)
}

/// 보이지 않는 완료 보고에서 lead가 알아야 할 것: 기록할 때 생긴 알림과 본문의 `확인 필요`(R-14, 화면 견주기)와 `묻지 않고 정한 것` 칸.
fn unseen(state: &State, id: &MessageId, seen: &(OrcaMessage, Vec<String>)) -> Vec<String> {
    let of = |c: &&fullops_core::model::Completion| &c.id == id;
    let Some(key) = state
        .completions
        .iter()
        .find(of)
        .and_then(|c| c.key.as_ref())
    else {
        return Vec::new();
    };
    let body = seen.0.body.as_deref().unwrap_or_default().lines();
    let asks = body.flat_map(|line| line.split(" | "));
    let asks = asks.filter(|p| p.starts_with("확인 필요:") || p.starts_with("묻지 않고 정한 것:"));
    let notes = seen.1.iter().map(String::as_str);
    notes
        .chain(asks)
        .map(|n| format!("{key}: {}", n.trim()))
        .collect()
}

/// 뒤에서 병합하는 중인 보고의 메시지인가. 끝나면 결과가 따로 온다.
fn merging(state: &State, m: &fullops_core::model::Message) -> bool {
    let now = fullops_store::now();
    let mut done = state.completions.iter().filter(|c| c.id == m.id);
    done.any(|c| c.merging(now))
}

/// 그 Run의 처리 표시가 없는 메시지 전부와 다음 할 일(설계 8.6절의 반환).
fn report(
    state: &State,
    run: &RunId,
    received: &Received,
    wakes: bool,
    left: &[String],
    // 병합 대신 바로 리뷰로 보낼 과제와 그 명령
    review: &[(TaskKey, String)],
) -> (Vec<Json>, String) {
    let (mut merges, mut ack_ids): (Vec<String>, Vec<&str>) = (Vec::new(), Vec::new());
    let mut ack_kinds: Vec<&str> = Vec::new();
    let mut questions = Vec::new();
    // 과제 키 → 통합 대기인 보고들(받은 순서)
    let mut by_key: Vec<(&TaskKey, Vec<&MessageId>)> = Vec::new();
    let mut actionable = Vec::new();
    for m in state
        .messages
        .iter()
        .filter(|m| &m.run == run && m.acked_at.is_none() && !merging(state, m))
    {
        let dispatch = m.dispatch.as_ref().and_then(|id| state.dispatch(id));
        let completion = state.completions.iter().find(|c| c.id == m.id);
        let key: Option<&TaskKey> = completion
            .and_then(|c| c.key.as_ref())
            .or(dispatch.map(|d| &d.key));
        let by = ack_by(state, &m.id);
        match (by, key) {
            (AckBy::Merge, Some(key)) => match by_key.iter_mut().find(|(k, _)| *k == key) {
                Some((_, ids)) => ids.push(&m.id),
                None => by_key.push((key, vec![&m.id])),
            },
            (AckBy::Merge, None) => merges.push(format!(
                "`fullops completion set-sha {} <SHA> --key <KEY>` 뒤 `fullops merge <KEY>`",
                m.id
            )),
            (AckBy::Ack, _) if m.kind == "question" => {
                questions.push(fullops_core::messages::flow::answer_question(
                    run.as_str(),
                    m.id.as_str(),
                    key.map(TaskKey::as_str),
                ))
            }
            (AckBy::Ack, _) => {
                ack_ids.push(m.id.as_str());
                ack_kinds.push(m.kind.as_str());
            }
        }
        let seen = received.seen.get(&m.id);
        let outcome = completion.map(|c| c.outcome).or(dispatch
            .and_then(|d| d.settled.as_ref())
            .and_then(|s| s.outcome));
        actionable.push(json!({
            "id": m.id, "delivery": m.delivery, "type": m.kind, "ack_by": by,
            "from": seen.and_then(|(msg, _)| msg.from.clone()),
            "subject": seen.and_then(|(msg, _)| msg.subject.clone()),
            "key": key,
            "role": completion.and_then(|c| c.role.as_ref()).or(dispatch.map(|d| &d.role)),
            "sha": completion.and_then(|c| c.sha.as_ref()),
            "sha_source": completion.and_then(|c| c.sha_source),
            "outcome": outcome,
            "body": seen.and_then(|(msg, _)| msg.body.clone()),
            "notes": seen.map(|(_, notes)| notes.clone()).unwrap_or_default(),
        }));
    }
    // 같은 과제의 보고가 여럿이면(병합 전 수정 배정) 가장 늦은 것을 고른다. `fullops merge <KEY>`만으로는 M-02에 걸린다
    let mut next: Vec<String> = by_key
        .iter()
        .map(|(key, ids)| match ids.as_slice() {
            _ if review.iter().any(|(k, _)| k == *key) => {
                let found = review.iter().find(|(k, _)| k == *key);
                found.map(|(_, next)| next.clone()).unwrap_or_default()
            }
            _ if state.on_hold(key) => {
                format!("{key}는 보류한 과제다. 풀 때 `fullops resume {key}`")
            }
            [.., last] if state.pending().filter(|c| c.key.as_ref() == Some(*key)).count() > 1 => format!(
                "`fullops merge {key} --completion {last}`(처리 표시까지 한다. 그 SHA에 담긴 앞선 보고도 함께 닫는다)"
            ),
            _ => format!("`fullops merge {key}`(처리 표시까지 한다)"),
        })
        .collect();
    next.append(&mut merges);
    if !ack_ids.is_empty() {
        // `all`은 질문도 표시한다
        let first = match ack_ids.len() > 1 && !questions.is_empty() {
            true => format!("질문 {}개에 답하고 ", questions.len()),
            false => String::new(),
        };
        next.push(format!(
            "그 밖의 {}는 {first}처리한 뒤 {}(표시만으로는 Run을 가져오지 않는다)",
            text::tally(ack_kinds),
            text::ack_command(run.as_str(), &ack_ids)
        ));
    }
    next.append(&mut questions);
    if !left.is_empty() {
        next.push(format!("이어서 할 일: {}", left.join(", ")));
    }
    next.push(if wakes {
        "기다릴 것이 남았으면 턴을 끝낸다. Orca가 깨운다".to_string()
    } else {
        format!("`fullops wait --run {run}`로 이어 기다린다")
    });
    (actionable, next.join(". "))
}
