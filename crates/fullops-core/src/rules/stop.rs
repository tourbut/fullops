//! Stop 규칙의 `check`(설계 7.5절). X-00부터 X-06까지 모두 평가하고 X-07은 그 가운데 걸린 것이 없을 때만 평가한다.

use super::{Effect, Finding, call, hit, hit_case, known};
use crate::derive::ready;
use crate::facts::Facts;
use crate::layout;
use crate::messages::flow::{ack_command, tally};
use crate::model::{
    AckBy, Actor, Completion, Decision, Dispatch, DispatchId, HookInput, Known, Landing, MessageId,
    Plan, RoleId, RunId, RunOwner, Seat, Settled, SettledHow, Sha, Snapshot, State, TaskKey,
    WorkOutcome, ack_by, orca_wakes, same_path,
};
use crate::model::{DecisionStatus, Purpose};
use crate::running::WAIT_LIMIT;
use std::collections::BTreeSet;

/// 하위 작업 남음(설계 6.6절). dispatch가 묶이지 않았거나 `state.json`을 읽지 못하면 거짓이다.
fn sub_open(facts: &mut dyn Facts, actor: &Actor) -> bool {
    let Some(id) = &actor.dispatch else {
        return false;
    };
    facts.state().yes().is_some_and(|s| s.sub_open(id))
}

/// 준비된 행의 키와 그 계획. lead 체크아웃의 인박스 파일을 본다. S-01과 X-07이 함께 쓴다.
pub(super) fn ready_rows(facts: &mut dyn Facts) -> Known<(Vec<TaskKey>, Plan)> {
    macro_rules! get {
        ($e:expr) => {
            match $e {
                Known::Yes(v) => v.clone(),
                Known::Unknown(why) => return Known::Unknown(why),
            }
        };
    }
    let plan = get!(facts.plan());
    let state = get!(facts.state());
    let archive = get!(facts.archive_keys());
    let root = call::root();
    let roles: BTreeSet<RoleId> = plan.rows.iter().filter_map(|r| r.role.clone()).collect();
    let busy: BTreeSet<RoleId> = roles
        .into_iter()
        .filter(|role| facts.path_exists(&root.join(layout::inbox(role))) == Known::Yes(true))
        .collect();
    let keys = ready(&plan, &state, &archive, &|role| busy.contains(role));
    Known::Yes((keys, plan))
}

/// X-00
pub(super) fn x00(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    match facts.policy_error() {
        Some(e) => hit(e.kind.as_str(), vec![e.detail]),
        None => Finding::None,
    }
}

/// X-01. 하위 작업 남음이면 걸리지 않는다: 하위 worker가 아직 이 워크트리에 쓰고 있다.
///
/// 기다리는 중이면 걸리지 않는다: 도는 백그라운드 결과, 답이 없는 질문, lead가 연 결정이나 건 보류, 그 과제에 배정한 살아 있는 worker. 모두 호스트나 기록에서 확인한다.
pub(super) fn x01(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let actor = known!(call::actor(facts));
    if sub_open(facts, &actor) {
        return Finding::None;
    }
    let changed = known!(facts.changed());
    if changed.code.is_empty() {
        return Finding::None;
    }
    let head = known!(facts.head());
    // 실행 중인 lint를 기다리는 Stop은 막지 않는다. 끝나면 다음 Stop이 통과 기록을 본다
    if changed.dirty.is_empty()
        && (facts.lint_running() || known!(facts.pass_covers(&head, &changed.start)))
    {
        return Finding::None;
    }
    if awaiting(input, facts) || waiting_for_others(facts, &actor) {
        return Finding::None;
    }
    let dirty: Vec<String> = changed
        .dirty
        .iter()
        .map(|(path, at)| format!("{path}@{at}"))
        .collect();
    let mut files = changed
        .code
        .iter()
        .take(5)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if changed.code.len() > 5 {
        files.push_str(&format!(" 외 {}개", changed.code.len() - 5));
    }
    if !changed.dirty.is_empty() {
        files.push_str(&format!(" (커밋하지 않은 파일 {}개)", changed.dirty.len()));
    }
    Finding::Hit {
        fp: format!("{head} {}", dirty.join(" ")),
        args: vec![changed.start.short(7).to_string(), files],
        case: "",
        // dev 직접 작업은 계속 막는다
        always: actor.direct_dev,
    }
}

/// 도는 백그라운드 결과를 기다리는 중인가. 명령은 처음 본 뒤 `WAIT_LIMIT`까지만 봐준다: 끝나지 않는 명령을 글만 보고 다 가릴 수 없다.
fn awaiting(input: &HookInput, facts: &mut dyn Facts) -> bool {
    input.awaiting || still_fresh(&input.waits, facts)
}

/// 처음 본 뒤 한계 안인 명령이 하나라도 있는가.
fn still_fresh(ids: &[String], facts: &mut dyn Facts) -> bool {
    let now = facts.now();
    let seen = facts.session().yes().map(|s| &s.waits);
    let fresh = |id: &String| {
        seen.and_then(|seen| seen.get(id))
            .is_none_or(|at| (0..WAIT_LIMIT).contains(&(now - at)))
    };
    ids.iter().any(fresh)
}

/// X-01: 이 과제가 다른 사람이나 세션의 답을 기다린다는 기록이 있는가. 확인하지 못하면 아니다.
fn waiting_for_others(facts: &mut dyn Facts, actor: &Actor) -> bool {
    if let Some(id) = &actor.dispatch {
        if paused(facts, id) {
            return true;
        }
        // 처리 표시가 안 된 질문은 답이 왔어도 남는다: 답이 없는지는 Orca에 묻는다
        let settled = facts
            .state()
            .yes()
            .is_some_and(|s| s.dispatch(id).is_some_and(|d| d.settled.is_some()));
        return !settled
            && facts.orca_settled(id) == Known::Yes(false)
            && facts.orca_question_open(id) == Known::Yes(true);
    }
    // dev 직접 작업: 주 담당 인박스의 과제에 묶인 것만 본다
    let role = facts.config().ok().and_then(|c| c.primary_role.clone());
    let inbox = role.filter(|_| actor.direct_dev).map(|r| facts.inbox(&r));
    let Some(Known::Yes(Some(inbox))) = inbox else {
        return false;
    };
    let Some(state) = facts.state().yes() else {
        return false;
    };
    // 묻는 일은 한 번뿐이라 가장 새 배정만 본다
    let sent = state
        .dispatches
        .iter()
        .filter(|d| d.key == inbox.key && d.settled.is_none() && !d.is_reservation())
        .max_by_key(|d| d.started_at)
        .map(|d| d.id.clone());
    asked(facts, &inbox.key) || sent.is_some_and(|id| facts.orca_running(&id) == Known::Yes(true))
}

/// 그 과제에 묶여 아직 답을 받을 수 있는 열린 결정인가.
/// 만료된 결정은 답을 받을 수 없다. 카드의 답은 도구가 바로 돌려주므로 턴 끝에는 기다릴 것이 없다.
fn unanswered(d: &Decision, key: &TaskKey, now: i64) -> bool {
    d.status == DecisionStatus::Open
        && d.key.as_ref() == Some(key)
        && d.expires_at.is_none_or(|at| now <= at)
        && !d.extra.contains_key("card")
}

/// lead가 이 배정을 멈춰 두었거나, 이 과제에 lead가 연 결정이 답을 기다리는가(X-01, X-03).
/// worker가 스스로 연 결정은 세지 않는다. 하위 배정은 부모가 답하므로 보지 않는다.
fn paused(facts: &mut dyn Facts, id: &DispatchId) -> bool {
    let now = facts.now();
    facts.state().yes().is_some_and(|state| {
        let open = |d: &&Dispatch| d.settled.is_none() && d.counts();
        state.dispatch(id).filter(open).is_some_and(|d| {
            let asks = |q: &Decision| q.by_lead() && unanswered(q, &d.key, now);
            d.hold().is_some() || state.decisions.iter().any(asks)
        })
    })
}

/// 그 과제의 열린 결정이 사람의 답을 기다리는가. 확인하지 못하면 아니다(X-01, X-07).
fn asked(facts: &mut dyn Facts, key: &TaskKey) -> bool {
    let now = facts.now();
    let at = facts.state().yes().and_then(|state| {
        let open = state.decisions.iter().filter(|d| unanswered(d, key, now));
        open.map(|d| d.asked_at).max()
    });
    // 물은 뒤 사람이 말했으면 답이 왔을 수 있다: 결정을 닫을 때까지 기다림으로 치지 않는다
    at.is_some_and(|at| facts.human_since(at) == Known::Yes(false))
}

/// 그 완료 보고의 뒤를 맡은 배정이 돌고 있는가: 과제의 독립 리뷰, 또는 보고 뒤에 같은 역할로 보낸 재작업.
/// Orca가 살아 있다고 볼 때만이다: 죽은 배정은 병합 남음으로 알린다. `sure`면 살아 있다고 확인한 것만 센다(X-06).
///
/// 리뷰어가 보고 없이 턴을 끝냈다는 알림(escalation)은 배정을 `escalated`로 적지만 리뷰는 이어질 수 있다. 그 커밋의 리뷰면 함께 본다.
fn followed(facts: &mut dyn Facts, done: &Completion, sure: bool) -> bool {
    let Some(state) = facts.state().yes() else {
        return false;
    };
    let same_commit = |d: &Dispatch| {
        let copy = |s: &&Snapshot| same_path(&s.path, &d.worktree);
        crate::batch::is_batch(&d.key)
            || state.snapshots.iter().rev().find(copy).map(|s| &s.head) == done.sha.as_ref()
    };
    // 다시 맡긴 리뷰가 있으면 앞서 멈춘 것은 기다리지 않는다
    let mut reviews = state.dispatches.iter().rev().filter(|d| {
        done.key.as_ref() == Some(&d.key) && d.purpose == Purpose::Review && !d.is_reservation()
    });
    let last = reviews.next().map(|d| &d.id);
    let stuck = |d: &Dispatch| {
        let how = d.settled.as_ref().map(|s| s.how);
        how == Some(SettledHow::Escalated) && last == Some(&d.id) && same_commit(d)
    };
    let mut sent: Vec<&Dispatch> = state
        .dispatches
        .iter()
        .filter(|d| done.key.as_ref() == Some(&d.key) && !d.is_reservation())
        .filter(|d| d.settled.is_none() || stuck(d))
        .filter(|d| {
            d.purpose == Purpose::Review
                || (d.is_work()
                    && !d.is_sub()
                    && done.role.as_ref() == Some(&d.role)
                    && d.started_at > done.received_at)
        })
        .collect();
    // Orca에는 한 번만 묻는다: 열린 배정을 먼저 본다
    sent.sort_by_key(|d| d.settled.is_some());
    let sent = sent
        .into_iter()
        .map(|d| (d.id.clone(), d.settled.is_some()));
    let sent: Vec<(DispatchId, bool)> = sent.collect();
    sent.iter()
        .any(|(id, stuck)| facts.orca_live(id, sure || *stuck) == Known::Yes(true))
}

/// X-03. 하위 작업 남음이면 Orca 조회 없이 걸리지 않는다: 탈출구인 `fullops done`을 R-11이 거절한다.
///
/// 백그라운드 결과를 기다리는 중이면 걸리지 않는다: 끝나면 호스트가 세션을 깨우고 그 Stop에서 다시 본다.
pub(super) fn x03(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let actor = known!(call::actor(facts));
    let Some(id) = actor.dispatch else {
        return Finding::None;
    };
    // lead가 멈춰 두었거나 답을 기다리는 worker는 풀릴 때까지 할 일이 없다
    if awaiting(input, facts) || paused(facts, &id) {
        return Finding::None;
    }
    // state.json의 기록: 없으면(또는 읽지 못하면) Orca에 묻는다
    let recorded = match facts.state() {
        Known::Yes(state) if state.sub_open(&id) || state.asking(&id) => return Finding::None,
        Known::Yes(state) => state.dispatch(&id).map(|d| d.settled.is_some()),
        Known::Unknown(_) => None,
    };
    if recorded == Some(true) {
        return Finding::None;
    }
    if known!(facts.orca_settled(&id)) {
        if recorded.is_some() {
            call::effect(Effect::MarkSettled(id));
        }
        return Finding::None;
    }
    // 막기 직전에만 묻는다. 확인하지 못했거나 답이 왔으면 막는다
    if facts.orca_question_open(&id) == Known::Yes(true) {
        return Finding::None;
    }
    // 배정이 묶였는데 역할 좌석이 아니면 `fullops done`은 늘 R-01로 거절된다
    let case = match actor.seat {
        Seat::Role { .. } => "",
        _ => "no_role",
    };
    hit_case(id.as_str(), vec![id.to_string()], case)
}

/// X-04
pub(super) fn x04(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let (routed, routed_at) = match facts.session() {
        Known::Yes(session) if !session.routed.is_empty() => {
            (session.routed.clone(), session.routed_at.clone())
        }
        _ => return Finding::None,
    };
    let mut dispatched: BTreeSet<TaskKey> = known!(facts.state())
        .dispatches
        .iter()
        .filter(|d| !d.is_reservation())
        .map(|d| d.key.clone())
        .collect();
    // 병합으로 닫힌 과제는 배정 기록이 보관으로 옮겨진다. 인박스 없는 과제(설계·질문 전달)는 logs도 없어 이것만 남는다.
    // 다만 병합 뒤에 다시 분류(`route --force`)만 하고 배정하지 않은 키는 면제하지 않는다
    let landed = known!(facts.archive_landed()).clone();
    for key in &routed {
        if let Some(at) = landed.get(key)
            && facts
                .route(key)
                .yes()
                .flatten()
                .is_none_or(|route| route.created_at <= *at)
        {
            dispatched.insert(key.clone());
        }
    }
    // 분류한 뒤에 난 성공 보고가 있으면 끝난 과제다. 지시서와 배정 기록이 다른 브랜치에만 있어도 안다
    for key in routed
        .iter()
        .filter(|k| !dispatched.contains(*k))
        .cloned()
        .collect::<Vec<_>>()
    {
        let route = facts.route(&key).yes().flatten().map(|r| r.created_at);
        let at = routed_at.get(&key).copied().or(route);
        let done = |c: &Completion| {
            c.key.as_ref() == Some(&key)
                && c.outcome == WorkOutcome::Succeeded
                && at.is_some_and(|at| c.received_at > at)
        };
        if known!(facts.state()).completions.iter().any(done) {
            dispatched.insert(key);
        }
    }
    let planned: BTreeSet<TaskKey> = known!(facts.plan())
        .rows
        .iter()
        .map(|r| r.key.clone())
        .collect();
    let roles: Vec<RoleId> = match facts.config() {
        Ok(config) => config.roles.keys().cloned().collect(),
        Err(_) => return Finding::Unknown,
    };
    let inboxes: BTreeSet<TaskKey> = roles
        .iter()
        .filter_map(|role| facts.inbox(role).yes().flatten())
        .map(|inbox| inbox.key)
        .collect();
    let root = call::root();
    // shortcut: Facts에 폴더 훑기가 없어 `tasks/<KEY>/<역할>.r0~r9.md`만 본다, 차수가 10을 넘는 과제가 생기면 Facts에 목록 조회를 더한다
    let mut logged = |key: &TaskKey| {
        roles.iter().any(|role| {
            (0..10).any(|round| {
                facts.path_exists(&root.join(layout::handover_log(key, role, round)))
                    == Known::Yes(true)
            })
        })
    };
    let left: Vec<String> = routed
        .iter()
        .filter(|key| {
            !dispatched.contains(key)
                && !inboxes.contains(key)
                && !planned.contains(key)
                && !logged(key)
        })
        .map(|key| key.to_string())
        .collect();
    if left.is_empty() {
        return Finding::None;
    }
    hit(left.join(","), vec![left.join(", ")])
}

/// X-05가 보는 Run 하나.
struct RunView {
    id: RunId,
    coordinator: Option<String>,
    /// 맡던 세션이 다른 Run을 이어받을 때 풀린 Run이다. 보고가 와도 Orca가 아무도 깨우지 않는다.
    released: bool,
    /// `fullops merge`가 처리 표시까지 하는 완료 보고: `KEY(메시지 ID)`와 그 기록.
    merge: Vec<(String, Option<Completion>)>,
    /// 리뷰·재작업·결정이 끝나기를 기다리는 보고가 있다. 막지 않지만 Run을 닫지도 않는다.
    waiting: bool,
    /// 처리한 뒤 `wait --ack`로 표시할 메시지 ID와 종류.
    ack: Vec<(MessageId, String)>,
    /// 정산되지 않은 배정. 풀린 Run은 아래 `unread`의 배정도 센다: 세지 않으면 보고를 받지 않은 채 Run을 닫는다.
    unsettled: Vec<DispatchId>,
    /// worker의 종료 hook이 먼저 정산해 보고를 아직 받지 않은 배정이 있다.
    unread: bool,
}

/// X-05
pub(super) fn x05(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let actor = known!(call::actor(facts));
    let owner = match &actor.dispatch {
        Some(id) => RunOwner::Dispatch(id.clone()),
        None => RunOwner::Lead,
    };
    let state = known!(facts.state());
    let mut runs: Vec<RunView> = state
        .runs
        .iter()
        .filter(|r| r.closed_at.is_none() && state.owns(r, &owner))
        .map(|run| {
            let (mut merge, mut ack) = (Vec::new(), Vec::new());
            for m in state.messages.iter().filter(|m| m.run == run.id) {
                if m.acked_at.is_some() {
                    continue;
                }
                if ack_by(state, &m.id) == AckBy::Merge {
                    let done = state.completions.iter().find(|c| c.id == m.id);
                    let key = done.and_then(|c| c.key.as_ref());
                    let key = key.map_or("키 없음".to_string(), |k| k.to_string());
                    merge.push((format!("{key}({})", m.id), done.cloned()));
                } else {
                    ack.push((m.id.clone(), m.kind.clone()));
                }
            }
            let released = run.released().is_some();
            let (mut unsettled, mut unread) = (Vec::new(), false);
            for d in state.dispatches.iter().filter(|d| d.run == run.id) {
                let by_hook = |s: &Settled| s.how == SettledHow::Done && s.message.is_none();
                let hooked = d.settled.as_ref().is_some_and(by_hook);
                unread |= hooked;
                if (d.settled.is_none() || (hooked && released)) && !d.is_reservation() {
                    unsettled.push(d.id.clone());
                }
            }
            RunView {
                id: run.id.clone(),
                coordinator: run.coordinator.clone(),
                released,
                merge,
                waiting: false,
                ack,
                unsettled,
                unread,
            }
        })
        .collect();
    // 이미 통합된 보고(날것 git merge·push)는 미처리로 세지 않는다: 같은 호출의 X-06 효과가 처리 표시를 한다
    if owner == RunOwner::Lead {
        let decided = decided(known!(facts.state()));
        for run in &mut runs {
            run.merge.retain(|(_, done)| {
                let Some(done) = done else {
                    return true;
                };
                let landed = done
                    .sha
                    .as_ref()
                    .is_some_and(|sha| facts.landing(sha) == Known::Yes(Landing::Landed));
                let waits = !landed
                    && done.outcome == WorkOutcome::Succeeded
                    && in_progress(facts, &decided, done, false);
                run.waiting |= waits;
                !(landed || waits)
            });
        }
    }
    let terminal = match facts.session() {
        Known::Yes(session) => session.terminal.clone(),
        Known::Unknown(_) => facts.session_handle(),
    };
    let background = facts.caps().background_wake;
    let (mut fp, mut args, mut close) = (Vec::new(), Vec::new(), Vec::new());
    let mut case = "";
    // 이 세션이 맡은 Run의 보고를 기다리는 중인가. 그동안 풀린 Run을 다시 받으라고 하면 맡은 Run이 풀려 둘을 끝없이 오간다
    let busy = runs.iter().any(|r| {
        orca_wakes(terminal.as_deref(), r.coordinator.as_deref())
            && (r.unread || !r.unsettled.is_empty())
    });
    for run in runs {
        let holder = run.coordinator.as_deref().unwrap_or_default();
        let mine = orca_wakes(terminal.as_deref(), Some(holder));
        let relayed = !mine && facts.config().is_ok_and(|c| c.relays(holder));
        if !(run.merge.is_empty() && run.ack.is_empty()) {
            // (a) 미처리 메시지
            case = "a";
            let ack: Vec<&str> = run.ack.iter().map(|(id, _)| id.as_str()).collect();
            let merge: Vec<&str> = run.merge.iter().map(|(text, _)| text.as_str()).collect();
            fp.push(format!(
                "{}:a:{}:{}",
                run.id,
                merge.join(","),
                ack.join(",")
            ));
            let mut text = format!("Run {}에 처리하지 않은 메시지가 있다.", run.id);
            if !merge.is_empty() {
                let more = match merge.len().saturating_sub(5) {
                    0 => String::new(),
                    n => format!(" 외 {n}개"),
                };
                text.push_str(&format!(
                    " `fullops merge <KEY>`로 처리할 완료 보고 {}개: {}{more}.",
                    merge.len(),
                    merge.iter().take(5).copied().collect::<Vec<_>>().join(", ")
                ));
            }
            if !ack.is_empty() {
                text.push_str(&format!(
                    " 그 밖의 {}는 처리한 뒤 {}로 표시한다.",
                    tally(run.ack.iter().map(|(_, kind)| kind.as_str())),
                    ack_command(run.id.as_str(), &ack)
                ));
            }
            // 이미 읽은 메시지라 중계의 `check`에는 나오지 않는다
            if relayed {
                text.push_str(&format!(
                    " 이 Run은 등록된 중계({holder})가 맡고 있으니 가져오지 말고, 답이 필요하면 그 중계에 알린다."
                ));
            }
            args.push(text);
        } else if run.unsettled.is_empty() {
            if !run.waiting {
                close.push(run.id);
            }
        } else {
            // (b) 실행 중인 worker가 있는데 깨움 보장이 없다
            // 등록된 중계가 맡은 Run의 보고는 그 중계가 받는다
            let woken = mine
                || relayed
                || (run.released && busy)
                || (background
                    && match facts.waiter_alive(&run.id) {
                        Known::Yes(alive) => alive,
                        // 대기 표식을 읽지 못하면 막지 않는다
                        Known::Unknown(_) => true,
                    });
            if woken {
                continue;
            }
            if case.is_empty() {
                case = "b";
            }
            let ids: Vec<&str> = run.unsettled.iter().map(|id| id.as_str()).collect();
            fp.push(format!("{}:b:{}", run.id, ids.join(",")));
            // 세션 핸들이 없는 세션은 Run을 가져올 수 없고 기다리기만 한다
            args.push(match terminal.is_some() && !holder.is_empty() {
                _ if run.released => format!(
                    "Run {0}은 다른 Run을 이어받을 때 풀려, worker의 보고가 와도 이 세션을 깨우지 않는다. `fullops wait --run {0}`로 받는다.",
                    run.id
                ),
                true => format!(
                    "Run {0}의 worker가 실행 중이고 다른 세션({holder})이 맡고 있다. 그 세션이 끝났을 때만 `fullops wait --run {0} --take`로 이어받는다. 아직 일하면 그대로 두고 다시 끝낸다.",
                    run.id
                ),
                false => format!(
                    "Run {}의 worker가 실행 중인데 이 세션을 깨울 수단이 없다(`fullops wait --run {}`).",
                    run.id, run.id
                ),
            });
        }
    }
    if !close.is_empty() {
        call::effect(Effect::CloseRuns(close));
    }
    if fp.is_empty() {
        return Finding::None;
    }
    hit_case(fp.join(" "), args, case)
}

/// 열린 결정이 걸린 과제들.
fn decided(state: &State) -> BTreeSet<TaskKey> {
    state
        .decisions
        .iter()
        .filter(|d| d.status == DecisionStatus::Open)
        .filter_map(|d| d.key.clone())
        .collect()
}

/// 그 완료 보고가 병합 전에 무엇을 기다리는 중인가: 열린 결정, 또는 살아 있는 리뷰·재작업(X-05와 X-06이 함께 쓴다).
fn in_progress(
    facts: &mut dyn Facts,
    decided: &BTreeSet<TaskKey>,
    done: &Completion,
    sure: bool,
) -> bool {
    done.key.as_ref().is_some_and(|key| decided.contains(key))
        || done.merging(facts.now())
        || followed(facts, done, sure)
}

/// 묶음 리뷰를 기다리는 보고에 lead가 할 일이 남았는가: 모은 것을 리뷰할 때가 됐거나, 연 묶음의 리뷰가 돌지도 묻지도 않는다.
fn stalled(facts: &mut dyn Facts, decided: &BTreeSet<TaskKey>, done: &Completion) -> bool {
    let Some(gathered) = done.gathered() else {
        return false;
    };
    let Some(key) = gathered.key else {
        let now = facts.now();
        let policy = facts.config().map(|c| c.review.clone());
        let state = facts.state().yes();
        return policy
            .ok()
            .zip(state)
            .is_some_and(|(policy, state)| crate::batch::due(state, &policy, now).is_some());
    };
    let review = Completion {
        key: Some(key),
        ..done.clone()
    };
    !in_progress(facts, decided, &review, true)
}

/// X-06
pub(super) fn x06(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    // dev 직접 작업의 완료 기록은 통합을 기다리지 않는다. 기본 브랜치에 들어갔으면 통합 시각만 적는다(RSI가 병합을 안다)
    let state = known!(facts.state());
    // 그 과제의 독립 리뷰나 재작업이 돌고 있거나 결정이 열려 있으면 병합하지 않고 기다리는 중이다(M-04 흐름)
    let decided = decided(state);
    let open: Vec<Completion> = state
        .completions
        .iter()
        .filter(|c| c.outcome == WorkOutcome::Succeeded && c.landed_at.is_none())
        .cloned()
        .collect();
    let mut batch = Vec::new();
    let open: Vec<(MessageId, Option<TaskKey>, Option<Sha>, bool)> = open
        .into_iter()
        .map(|c| {
            if stalled(facts, &decided, &c) {
                batch.extend(c.key.as_ref().map(|k| k.to_string()));
            }
            let held = !c.is_pending() || in_progress(facts, &decided, &c, true);
            (c.id, c.key, c.sha, held)
        })
        .collect();
    let (mut landed, mut left) = (Vec::new(), Vec::new());
    if !batch.is_empty() {
        left.push(format!(
            "{}(묶음 리뷰 차례, `fullops review batch`)",
            batch.join("·")
        ));
    }
    for (id, key, sha, held) in open {
        // 키가 없는 건은 `merge <KEY>`·`hold <KEY>`로 가리킬 수 없다: 탈출구가 쓰는 메시지 ID를 적는다
        let label = |what: String| match &key {
            Some(key) => format!("{key}({what})"),
            None => format!("키 없음(메시지 {id}, {what})"),
        };
        let Some(sha) = sha else {
            if !held {
                left.push(label("SHA 없음".into()));
            }
            continue;
        };
        // 통합 위치를 모르는 건은 대기로 세지 않는다
        let what = match facts.landing(&sha) {
            Known::Yes(Landing::Landed) => {
                landed.push(id.clone());
                continue;
            }
            Known::Yes(Landing::MergeLeft) => "병합 남음",
            // 이 세션이 백그라운드로 돌린 `fullops merge`가 push 전 lint를 도는 중이다. 끝나면 호스트가 깨운다
            Known::Yes(Landing::PushLeft)
                if still_fresh(&input.merging, facts) && facts.lint_running() =>
            {
                continue;
            }
            Known::Yes(Landing::PushLeft) => "push 남음",
            Known::Unknown(_) => continue,
        };
        if !held {
            left.push(label(format!("{}, {what}", sha.short(7))));
        }
    }
    if !landed.is_empty() {
        call::effect(Effect::MarkLanded(landed));
    }
    if left.is_empty() {
        return Finding::None;
    }
    hit(left.join(","), vec![left.join(", ")])
}

/// X-07
pub(super) fn x07(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let (keys, plan) = known!(ready_rows(facts));
    // 사람의 답이나, 앞 과제의 리뷰·재작업·결정이 끝나기를 기다리는 과제는 이어 갈 일이 아니다
    let unlanded: Vec<Completion> = known!(facts.state()).pending().cloned().collect();
    let mut blocked = |key: &TaskKey| {
        let row = plan.rows.iter().find(|r| &r.key == key);
        let before = row.map(|r| r.after.clone()).unwrap_or_default();
        asked(facts, key)
            || unlanded
                .iter()
                .filter(|c| c.key.as_ref().is_some_and(|k| before.contains(k)))
                .any(|c| {
                    c.key.as_ref().is_some_and(|k| asked(facts, k)) || followed(facts, c, false)
                })
    };
    let mut keys: Vec<String> = keys
        .iter()
        .filter(|k| !blocked(k))
        .map(|k| k.to_string())
        .collect();
    // 표에 없어도 이어 갈 일: 배정되지 않은 지시서(설계 완료 뒤의 구현 지시서)와 실패한 채 남은 과제
    let actor = known!(call::actor(facts));
    let state = facts.state().yes().cloned();
    if let (Ok(config), Some(state)) = (facts.config().cloned(), state) {
        let own = |id: &RoleId| actor.direct_dev && config.primary_role.as_ref() == Some(id);
        let mut inboxes = Vec::new();
        for (id, role) in config.roles.iter().filter(|(id, _)| !own(id)) {
            let Some(inbox) = facts.inbox(id).yes().flatten() else {
                continue;
            };
            // Facts는 역할 브랜치를 읽지 않는다: 그 키·역할을 맡았던 워크트리의 완료 기록을 본다
            let log = layout::handover_log(&inbox.key, &inbox.role, inbox.round);
            let worktree = state
                .dispatches
                .iter()
                .rev()
                .find(|d| d.key == inbox.key && d.role == inbox.role && d.counts());
            let finished = worktree.is_some_and(|d| {
                let path = std::path::Path::new(&d.worktree).join(&log);
                facts.path_exists(&path) == Known::Yes(true)
            });
            inboxes.push((inbox, role.kind, finished));
        }
        keys.extend(crate::flow::leftover(&state, &plan, &inboxes));
    }
    if keys.is_empty() {
        return Finding::None;
    }
    hit(keys.join(","), vec![keys.join(", ")])
}
