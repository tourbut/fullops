//! 묶음 리뷰의 순수 판정(설계 8.9절): 언제 시작하는가, 거절된 묶음에서 무엇이 통과하는가.

use crate::model::{Completion, Purpose, ReviewPolicy, State, TaskKey};
use crate::review::ReviewFinding;

/// 묶음의 과제 키 앞부분. 뒤에 번호가 붙는다.
pub const PREFIX: &str = "REVIEW-BATCH-";
/// 묶음 리뷰를 배정하는 자리. 역할 워크트리를 쓰지 않아 `[roles]`에 없어도 된다.
pub const REVIEWER: &str = "reviewer";

pub fn is_batch(key: &TaskKey) -> bool {
    key.as_str().starts_with(PREFIX)
}

/// 묶음에 들 차례를 기다리는 보고(받은 순서).
pub fn waiting(state: &State) -> Vec<&Completion> {
    let mut out: Vec<&Completion> = state
        .completions
        .iter()
        .filter(|c| c.landed_at.is_none() && c.gathered().is_some_and(|g| g.key.is_none()))
        .collect();
    out.sort_by_key(|c| c.received_at);
    out
}

/// 리뷰가 끝나지 않은 묶음의 키.
pub fn open(state: &State) -> Option<TaskKey> {
    let of = |c: &Completion| c.gathered().and_then(|g| g.key);
    state
        .completions
        .iter()
        .filter(|c| c.landed_at.is_none())
        .find_map(of)
}

/// `except` 말고 아직 끝나지 않아 함께 리뷰할 수 있는 일이 있는가: 도는 구현·수정 배정, 병합 판정 전의 보고, 끝나지 않은 묶음.
pub fn busy(state: &State, except: &[&TaskKey], now: i64) -> bool {
    let other = |key: &TaskKey| !except.contains(&key);
    open(state).is_some()
        || state.dispatches.iter().any(|d| {
            matches!(d.purpose, Purpose::Build | Purpose::Fix)
                && d.counts()
                && d.settled.is_none()
                && d.hold().is_none()
                && other(&d.key)
        })
        || state.pending().any(|c| {
            // 고쳐서 다시 모은 과제의 옛 보고는 새 보고와 함께 닫힌다
            let again = |key| waiting(state).iter().any(|w| w.key.as_ref() == Some(key));
            !c.merging(now) && c.key.as_ref().is_some_and(|k| other(k) && !again(k))
        })
}

/// 모아 둔 것을 지금 리뷰할 까닭. `None`이면 더 모은다.
pub fn due(state: &State, policy: &ReviewPolicy, now: i64) -> Option<String> {
    let waiting = waiting(state);
    let first = waiting.iter().filter_map(|c| c.hold.as_ref()).map(|h| h.at);
    let hours = (now - first.min()?) / 3_600;
    if open(state).is_some() {
        return None;
    }
    let lines: u32 = waiting
        .iter()
        .filter_map(|c| c.gathered())
        .map(|g| g.lines)
        .sum();
    if waiting.len() >= policy.batch_max_tasks as usize {
        Some(format!("과제 {}개가 모였다", waiting.len()))
    } else if lines >= policy.batch_max_lines {
        Some(format!("{lines}줄이 모였다"))
    } else if hours >= i64::from(policy.batch_max_hours) {
        Some(format!("{hours}시간을 기다렸다"))
    } else if !busy(state, &[], now) {
        Some("맡긴 과제가 모두 끝났다".into())
    } else {
        None
    }
}

/// 묶음의 과제 하나. `contains`는 그 커밋이 이미 담고 있는 다른 과제의 자리다.
pub struct Part<'a> {
    pub key: &'a TaskKey,
    pub files: &'a [String],
    pub contains: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Passed,
    /// 미해결 critical·high가 있거나, 그런 과제의 커밋을 담고 있다.
    Blocked,
    /// 막힌 과제와 같은 파일을 고쳤다: 그 과제를 빼면 리뷰한 글과 달라지므로 그 파일만 다시 본다.
    Recheck,
}

/// 거절된 묶음의 과제별 결과. 어느 과제의 지적인지 정할 수 없으면 모두 막는다.
pub fn fates(parts: &[Part], findings: &[ReviewFinding]) -> Vec<Fate> {
    let named: Vec<&str> = findings
        .iter()
        .filter(|f| f.blocking())
        .map(|f| f.task.as_str())
        .collect();
    let known = |k: &&str| parts.iter().any(|p| p.key.as_str() == *k);
    if named.is_empty() || !named.iter().all(&known) {
        return vec![Fate::Blocked; parts.len()];
    }
    let mut out: Vec<Fate> = parts
        .iter()
        .map(|p| match named.contains(&p.key.as_str()) {
            true => Fate::Blocked,
            false => Fate::Passed,
        })
        .collect();
    // 담고 있는 관계는 이행적이다(커밋의 조상). 한 번 훑으면 된다
    let spread = |out: &mut Vec<Fate>, fate: Fate| {
        for i in 0..parts.len() {
            if out[i] == Fate::Passed && parts[i].contains.iter().any(|&j| out[j] == fate) {
                out[i] = fate;
            }
        }
    };
    spread(&mut out, Fate::Blocked);
    for i in 0..parts.len() {
        let shares = |j: usize| parts[i].files.iter().any(|f| parts[j].files.contains(f));
        if out[i] == Fate::Passed && (0..parts.len()).any(|j| out[j] == Fate::Blocked && shares(j))
        {
            out[i] = Fate::Recheck;
        }
    }
    spread(&mut out, Fate::Recheck);
    out
}

/// 과제 키가 빠진 지적에 과제를 채운다: 그 파일을 고친 과제가 하나뿐일 때만이다.
pub fn attribute(parts: &[Part], findings: &mut [ReviewFinding]) {
    for finding in findings.iter_mut().filter(|f| f.task.trim().is_empty()) {
        let mut owners = parts.iter().filter(|p| p.files.contains(&finding.path));
        if let (Some(one), None) = (owners.next(), owners.next()) {
            finding.task = one.key.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(completions: serde_json::Value) -> State {
        State {
            completions: serde_json::from_value(completions).unwrap(),
            ..State::default()
        }
    }

    fn report(key: &str, at: i64, batch: serde_json::Value) -> serde_json::Value {
        let hold = (!batch.is_null())
            .then(|| json!({"reason": "r", "owner": "o", "resume": "x", "at": at, "batch": batch}));
        json!({"id": format!("msg_{key}"), "key": key, "sha": "a".repeat(40),
            "outcome": "succeeded", "received_at": at, "hold": hold})
    }

    #[test]
    fn a_batch_starts_when_nothing_else_runs_or_a_cap_is_hit() {
        let policy = ReviewPolicy::default();
        let small = |key: &str| report(key, 100, json!({"lines": 500}));
        let due = |s: &State, now: i64| due(s, &policy, now).is_some();
        assert!(!due(&state(json!([])), 100));
        assert!(due(&state(json!([small("A-1"), small("A-2")])), 200));
        // 아직 병합 판정을 받지 않은 보고가 있으면 더 모은다. 시간·과제 수·줄 수 상한이 먼저 차면 시작한다
        let plain = report("B-1", 100, json!(null));
        let mixed = state(json!([small("A-1"), plain]));
        assert!(!due(&mixed, 200));
        assert!(due(&mixed, 100 + 4 * 3_600));
        let many: Vec<_> = (0..5).map(|i| small(&format!("A-{i}"))).collect();
        let mut many = state(json!(many));
        many.completions.extend(state(json!([plain])).completions);
        assert!(due(&many, 200));
        let big = report("A-1", 100, json!({"lines": 4000}));
        assert!(due(&state(json!([big, plain])), 200));
        // 앞 묶음의 리뷰가 끝나지 않았으면 새 묶음을 열지 않는다
        let inside = report("C-1", 100, json!({"lines": 500, "key": "REVIEW-BATCH-1"}));
        assert!(!due(&state(json!([small("A-1"), inside])), 100 + 9 * 3_600));
    }

    #[test]
    fn a_rejected_batch_blocks_only_the_named_task_and_what_leans_on_it() {
        let keys: Vec<TaskKey> = ["A-1", "A-2", "A-3", "A-4"]
            .map(|k| TaskKey::new(k).unwrap())
            .into();
        let files: Vec<Vec<String>> = [&["a", "s"][..], &["b"], &["s", "c"], &["d"]]
            .map(|f| f.iter().map(|p| p.to_string()).collect())
            .into();
        let part = |i: usize, contains: &[usize]| Part {
            key: &keys[i],
            files: &files[i],
            contains: contains.to_vec(),
        };
        let parts = [part(0, &[]), part(1, &[]), part(2, &[]), part(3, &[0])];
        let finding = |task: &str, path: &str| ReviewFinding {
            task: task.into(),
            path: path.into(),
            severity: "high".into(),
            ..Default::default()
        };
        use Fate::*;
        assert_eq!(
            fates(&parts, &[finding("A-1", "a")]),
            [Blocked, Passed, Recheck, Blocked]
        );
        // 과제를 정할 수 없는 거절은 모두 막는다
        assert_eq!(fates(&parts, &[finding("", "a")]), [Blocked; 4]);
        assert_eq!(fates(&parts, &[]), [Blocked; 4]);
        let mut found = [finding("", "b"), finding("", "s")];
        attribute(&parts, &mut found);
        assert_eq!(
            (found[0].task.as_str(), found[1].task.as_str()),
            ("A-2", "")
        );
    }
}
