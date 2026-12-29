//! 과제 기록의 숫자: 배정이 쓴 토큰, 역할이 쉰 시간과 까닭(설계 6.2.1절). 숫자와 시각만 읽고 대화 글은 남기지 않는다.
//! 읽지 못한 값은 비워 둔다. 어떤 실패도 부른 명령을 막지 않는다.

use super::doctor::claude_homes;
use super::migrate::epoch_of;
use fullops_core::model::{
    ArchiveLine, Completion, DispatchId, Idle, MessageId, Plan, RoleId, Route, Spent, State,
    TaskKey, TaskTokens,
};
use fullops_store::Repo;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

/// 세션 기록 파일들: 본 세션과 그 하위 에이전트. 첫 원소가 본 세션이다. 다른 프로필로 뜬 worker도 찾도록 Claude 홈을 모두 본다.
fn logs(sid: &str) -> Vec<PathBuf> {
    let projects = claude_homes().into_iter().map(|home| home.join("projects"));
    let folders = projects.flat_map(std::fs::read_dir).flatten().flatten();
    let Some(main) = folders
        .map(|slug| slug.path().join(format!("{sid}.jsonl")))
        .find(|path| path.is_file())
    else {
        return Vec::new();
    };
    let subs = std::fs::read_dir(main.with_extension("").join("subagents"));
    let subs = subs.into_iter().flatten().flatten().map(|e| e.path());
    let mut out = vec![main];
    out.extend(subs.filter(|p| p.extension().is_some_and(|e| e == "jsonl")));
    out
}

/// 기록에서 `[from, to)`에 든 응답의 토큰을 더한다. 같은 응답은 여러 줄에 같은 값으로 되풀이되므로 `message.id`로 한 번만 센다.
fn read(files: &[PathBuf], from: i64, to: i64) -> Option<Spent> {
    let mut seen: HashMap<String, TaskTokens> = HashMap::new();
    let mut out = Spent::default();
    for (nth, path) in files.iter().enumerate() {
        let mut lines = BufReader::new(std::fs::File::open(path).ok()?);
        let mut raw = Vec::new();
        while {
            raw.clear();
            lines.read_until(b'\n', &mut raw).ok()? > 0
        } {
            let Ok(line) = serde_json::from_slice::<Value>(&raw) else {
                continue;
            };
            let at = epoch_of(&line["timestamp"]).filter(|at| (from..to).contains(at));
            let (Some(at), Some("assistant")) = (at, line["type"].as_str()) else {
                continue;
            };
            let message = &line["message"];
            let (Some(id), Some(usage)) = (message["id"].as_str(), message["usage"].as_object())
            else {
                continue;
            };
            let count = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
            let tokens = TaskTokens {
                input: count("input_tokens"),
                output: count("output_tokens"),
                cache_read: count("cache_read_input_tokens"),
                cache_write: count("cache_creation_input_tokens"),
            };
            if nth == 0 && out.first_at.is_none() {
                out.first_at = Some(at);
                out.first_context = tokens.input + tokens.cache_read + tokens.cache_write;
            }
            seen.insert(id.to_string(), tokens);
        }
    }
    out.turns = seen.len() as u64;
    for t in seen.values() {
        out.tokens.input += t.input;
        out.tokens.output += t.output;
        out.tokens.cache_read += t.cache_read;
        out.tokens.cache_write += t.cache_write;
    }
    (out.turns > 0).then_some(out)
}

/// 배정마다 쓴 토큰.
pub(crate) type Tokens = BTreeMap<DispatchId, Spent>;

/// 통합돼 곧 완료 기록으로 옮길 과제들의 토큰. `landed`는 이번에 통합을 확인한 보고다.
pub(crate) fn closing(state: &State, landed: &[&MessageId]) -> Tokens {
    let done = |c: &&Completion| c.landed_at.is_some() || landed.contains(&&c.id);
    let closed = state.completions.iter().filter(done);
    let keys: Vec<TaskKey> = closed.filter_map(|c| c.key.clone()).collect();
    collect(state, &keys)
}

/// 그 과제들의 배정마다 쓴 토큰. 파일을 읽으므로 상태 잠금 밖에서 부르고, 결과는 `keep`으로 적는다.
pub(super) fn collect(state: &State, keys: &[TaskKey]) -> Tokens {
    let ours = state.dispatches.iter().filter(|d| keys.contains(&d.key));
    ours.filter_map(|d| {
        let sid = d.bound_session.as_ref()?;
        // 같은 세션을 이어 쓴 다음 배정의 몫은 뺀다
        let next = state
            .dispatches
            .iter()
            .filter(|n| n.bound_session.as_ref() == Some(sid) && n.started_at > d.started_at)
            .map(|n| n.started_at)
            .min();
        let spent = read(&logs(sid.as_str()), d.started_at, next.unwrap_or(i64::MAX))?;
        Some((d.id.clone(), spent))
    })
    .collect()
}

/// `collect`의 결과를 배정 기록에 적는다. `archive_done`이 과제 줄로 옮긴다.
pub(super) fn keep(state: &mut State, spent: &Tokens) {
    for d in &mut state.dispatches {
        if let Some(value) = spent.get(&d.id).and_then(|s| serde_json::to_value(s).ok()) {
            d.extra.insert("spent".into(), value);
        }
    }
}

/// 이 배정 전에 그 역할이 쉰 시간과 까닭. 앞선 일이 없으면 `None`.
/// `human`: 이 과제의 결정을 기다렸다. `no_work`: 분류한 과제가 없었거나 앞 과제가 병합되지 않았다. `assign`: 받을 일이 있는데 배정이 늦었다.
pub(super) fn idle(
    repo: &Repo,
    state: &State,
    plan: &Plan,
    route: Option<&Route>,
    key: &TaskKey,
    role: &RoleId,
    now: i64,
) -> Option<Idle> {
    let archive = fullops_store::read_archive(repo).yes().unwrap_or_default();
    idle_in(&archive, state, plan, route, key, role, now)
}

fn idle_in(
    archive: &[ArchiveLine],
    state: &State,
    plan: &Plan,
    route: Option<&Route>,
    key: &TaskKey,
    role: &RoleId,
    now: i64,
) -> Option<Idle> {
    let tasks = || {
        archive.iter().filter_map(|line| match line {
            ArchiveLine::Task(task) => Some(task),
            ArchiveLine::Decision { .. } => None,
        })
    };
    let live = state.dispatches.iter().filter(|d| d.counts());
    let live = live.filter(|d| &d.role == role).filter_map(|d| {
        let settled = d.settled.as_ref().map(|s| s.at);
        settled.or(d.reported.as_ref().map(|r| r.at))
    });
    let old = tasks().flat_map(|t| &t.dispatches);
    let old = old
        .filter(|d| !d.sub && d.role.as_ref() == Some(role))
        .filter_map(|d| d.settled_at.or(d.reported_at));
    let since = live.chain(old).filter(|at| *at <= now).max()?;

    let waited = |d: &fullops_core::model::Decision| {
        (d.key.as_ref() == Some(key) || d.blocks.iter().any(|b| b == key.as_str()))
            && d.asked_at < now
            && d.closed_at.is_none_or(|at| at > since)
    };
    let row = plan.rows.iter().find(|row| &row.key == key);
    let landed = tasks()
        .filter(|t| row.is_some_and(|row| row.after.contains(&t.key)))
        .filter_map(|t| t.landed_at)
        .max();
    // 이때부터 받을 수 있었다
    let open = route.map(|r| r.created_at).max(landed);
    let why = match open {
        _ if state.decisions.iter().any(waited) => "human",
        // 틈의 절반 넘게 받을 일이 없었다
        Some(at) if at - since > now - at => "no_work",
        _ => "assign",
    };
    Some(Idle {
        secs: now - since,
        why: why.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(id: &str, at: &str, output: u64) -> String {
        let usage = json!({"input_tokens": 1, "output_tokens": output,
            "cache_read_input_tokens": 100, "cache_creation_input_tokens": 10});
        json!({"type": "assistant", "timestamp": at, "message": {"id": id, "usage": usage}})
            .to_string()
    }

    #[test]
    fn counts_each_response_once_inside_the_window() {
        let dir = std::env::temp_dir().join(format!("fullops-spent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let text = [
            line("before", "1970-01-01T00:00:09.000Z", 7),
            line("a", "1970-01-01T00:00:10.000Z", 5),
            line("a", "1970-01-01T00:00:11.000Z", 5),
            "깨진 줄".into(),
            json!({"type": "user", "timestamp": "1970-01-01T00:00:12.000Z"}).to_string(),
            line("b", "1970-01-01T00:00:13.000Z", 2),
            line("after", "1970-01-01T00:00:20.000Z", 7),
        ];
        std::fs::write(&path, text.join("\n")).unwrap();
        let spent = read(std::slice::from_ref(&path), 10, 20).unwrap();
        assert_eq!((spent.turns, spent.first_at), (2, Some(10)));
        assert_eq!(spent.first_context, 111);
        let t = &spent.tokens;
        assert_eq!(
            (t.input, t.output, t.cache_read, t.cache_write),
            (2, 7, 200, 20)
        );
        // 읽을 것이 없으면 0이 아니라 빈 값이다
        assert!(read(&[path], 30, 40).is_none());
        assert!(read(&[], 0, i64::MAX).is_none());
        assert!(read(&[dir.join("none.jsonl")], 0, i64::MAX).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn idle_names_what_the_role_waited_for() {
        let key = TaskKey::new("B-1").unwrap();
        let role = RoleId::new("impl").unwrap();
        let archive = |landed: i64| -> Vec<ArchiveLine> {
            let task = |key: &str, landed: i64, role: &str| {
                serde_json::from_value(json!({
                    "key": key, "role": role, "sha": null, "received_at": 90, "landed_at": landed,
                    "dispatches": [{"purpose": "build", "started_at": 10, "reason": null,
                        "role": role, "reported_at": 90, "settled_at": 100}]
                }))
                .unwrap()
            };
            vec![task("A-1", 105, "impl"), task("A-2", landed, "other")]
        };
        let plan = Plan {
            rows: vec![fullops_core::model::PlanRow {
                key: key.clone(),
                goal: String::new(),
                role: Some(role.clone()),
                status: fullops_core::model::PlanStatus::Ready,
                after: vec![TaskKey::new("A-2").unwrap()],
                source: String::new(),
                line: 1,
            }],
            ..Plan::default()
        };
        let why = |landed: i64, state: &State| {
            let idle = idle_in(&archive(landed), state, &plan, None, &key, &role, 200).unwrap();
            assert_eq!(idle.secs, 100);
            idle.why
        };
        let mut state = State::default();
        assert_eq!(why(190, &state), "no_work");
        assert_eq!(why(110, &state), "assign");
        let decision = json!({"id": "D001", "status": "open", "key": null, "question": "",
            "blocks": ["B-1"], "asked_at": 120, "origin": "user", "sha": null, "expires_at": null,
            "answer": null, "decided_by": null, "via": null, "closed_at": null});
        state
            .decisions
            .push(serde_json::from_value(decision).unwrap());
        assert_eq!(why(110, &state), "human");
        // 처음 일하는 역할은 쉰 시간이 없다
        let other = RoleId::new("new").unwrap();
        assert!(idle_in(&archive(110), &state, &plan, None, &key, &other, 200).is_none());
    }
}
