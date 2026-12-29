//! 과제별 상태판(이슈 #89). `status --summary`가 쓴다. 읽기만 하고 git을 부르지 않는다.

use fullops_core::model::{
    Completion, Config, DecisionStatus, Plan, PlanStatus, RoleId, RoleKind, State, TaskKey,
    WorkOutcome,
};
use serde::Serialize;
use std::collections::BTreeSet;

/// 과제의 자리. 위에서부터 먼저 맞는 것을 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// 사용자 결정이나 사람 확인을 기다린다.
    Decision,
    /// 병합은 끝났고 배포·운영 반영을 기다린다(PLANS.md 상태 칸의 글로 안다).
    Deploy,
    /// worker가 일하고 있다.
    Working,
    /// 보고를 받았고 리뷰 전이거나 리뷰 중이다.
    Review,
    /// 리뷰를 통과했거나 보류됐다. 병합 차례다.
    Merge,
}

impl Lane {
    pub fn label(self) -> &'static str {
        match self {
            Lane::Decision => "결정 대기",
            Lane::Deploy => "배포 대기",
            Lane::Working => "진행",
            Lane::Review => "리뷰",
            Lane::Merge => "병합 대기",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub key: TaskKey,
    pub lane: Lane,
    pub role: Option<RoleId>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Idle {
    pub role: RoleId,
    /// 그 역할이 마지막으로 보고한 과제가 아직 통합되지 않았으면 그 키.
    pub waiting_on: Option<TaskKey>,
}

/// PLANS.md 상태 글이 배포·운영 반영을 기다린다는 뜻인가.
fn deploy_text(text: &str) -> bool {
    ["배포", "운영", "개발기", "반영 대기"]
        .iter()
        .any(|w| text.contains(w))
}

fn open_report(c: &&Completion) -> bool {
    !c.direct && c.outcome == WorkOutcome::Succeeded && c.landed_at.is_none()
}

/// 과제별 자리. `accepted`는 (과제, 보고 SHA)에 유효한 수락 기록이 있는가다.
pub fn rows(state: &State, plan: &Plan, accepted: &dyn Fn(&Completion) -> bool) -> Vec<Row> {
    let mut keys: BTreeSet<TaskKey> = plan.rows.iter().map(|r| r.key.clone()).collect();
    keys.extend(state.tasks.keys().cloned());
    keys.extend(state.dispatches.iter().map(|d| d.key.clone()));
    keys.extend(state.completions.iter().filter_map(|c| c.key.clone()));
    keys.extend(state.decisions.iter().filter_map(|d| d.key.clone()));
    let mut out = Vec::new();
    for key in keys {
        let row = plan.rows.iter().find(|r| r.key == key);
        let decision = state.decisions.iter().find(|d| {
            d.status == DecisionStatus::Open
                && (d.key.as_ref() == Some(&key) || d.blocks.iter().any(|b| b == key.as_str()))
        });
        let working = state
            .dispatches
            .iter()
            .filter(|d| d.key == key && d.counts() && d.settled.is_none())
            .max_by_key(|d| d.started_at);
        let report = state
            .completions
            .iter()
            .filter(|c| c.key.as_ref() == Some(&key))
            .filter(open_report)
            .max_by_key(|c| c.received_at);
        let human = match row.map(|r| &r.status) {
            Some(PlanStatus::WaitHuman(t)) => Some(t.as_str()),
            _ => None,
        };
        let deploy = match row.map(|r| &r.status) {
            Some(PlanStatus::WaitHuman(t) | PlanStatus::Other(t)) if deploy_text(t) => {
                Some(t.as_str())
            }
            _ => None,
        };
        let (lane, role, detail) = if let Some(d) = decision {
            (Lane::Decision, None, format!("{} {}", d.id, d.question))
        } else if let Some(t) = deploy.filter(|_| working.is_none() && report.is_none()) {
            (Lane::Deploy, None, t.to_string())
        } else if let Some(t) = human {
            (Lane::Decision, None, t.to_string())
        } else if let Some(w) = state
            .tasks
            .get(&key)
            .and_then(|t| t.extra.get("reset_wait"))
            .filter(|_| report.is_none())
        {
            // `dispatch --wait-until`이 적은 리셋 대기. 다시 배정하면 지워진다.
            // 한도가 풀린 원래 worker가 보고했으면 리뷰·병합 대기다(아래 보고 가지)
            let text = |k: &str| w[k].as_str().unwrap_or("?").to_string();
            let role = state
                .dispatches
                .iter()
                .filter(|d| d.key == key && d.counts())
                .max_by_key(|d| d.started_at)
                .map(|d| d.role.clone());
            let detail = format!("{} 재배정 대기: {}까지", text("reason"), text("until"));
            (Lane::Working, role, detail)
        } else if let Some(d) = working {
            let mut detail = format!("{} {}", d.role, d.purpose);
            if let Some(reason) = d.reason {
                detail.push_str(&format!(" | 재배정 원인: {reason}"));
            }
            if let Some(hold) = d.hold() {
                detail.push_str(&format!(" | 보류: {}", hold.reason));
            }
            (Lane::Working, Some(d.role.clone()), detail)
        } else if let Some(c) = report {
            let sha = c.sha.as_ref().map_or("SHA 없음", |s| s.short(7));
            match &c.hold {
                Some(_) if c.gathered().is_some() => (
                    Lane::Review,
                    c.role.clone(),
                    format!("{sha} | 묶음 리뷰를 기다림"),
                ),
                Some(h) => (
                    Lane::Merge,
                    c.role.clone(),
                    format!("{sha} | 보류: {}", h.reason),
                ),
                None if accepted(c) => (Lane::Merge, c.role.clone(), format!("{sha} | 리뷰 통과")),
                None => (Lane::Review, c.role.clone(), format!("{sha} | 리뷰 전·중")),
            }
        } else {
            continue;
        };
        out.push(Row {
            key,
            lane,
            role: role.or_else(|| row.and_then(|r| r.role.clone())),
            detail,
        });
    }
    out.sort_by(|a, b| (a.lane, &a.key).cmp(&(b.lane, &b.key)));
    out
}

/// 열린 배정이 없는 역할(lead 자리 역할은 뺀다).
pub fn idle(state: &State, config: &Config) -> Vec<Idle> {
    config
        .roles
        .iter()
        .filter(|(_, r)| r.kind != RoleKind::Coordinator)
        .filter(|(id, _)| {
            !state
                .dispatches
                .iter()
                .any(|d| &&d.role == id && d.settled.is_none() && !d.is_reservation())
        })
        .map(|(id, _)| Idle {
            role: id.clone(),
            waiting_on: state
                .completions
                .iter()
                .filter(|c| c.role.as_ref() == Some(id))
                .filter(open_report)
                .max_by_key(|c| c.received_at)
                .and_then(|c| c.key.clone()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fullops_core::model::{Decision, MessageId, Origin, PlanRow};

    fn completion(key: &str, held: bool) -> Completion {
        serde_json::from_value(serde_json::json!({
            "id": format!("m-{key}"), "dispatch": null, "key": key, "role": "dev",
            "branch": null, "sha": null, "sha_source": null, "outcome": "succeeded",
            "received_at": 1, "landed_at": null, "drift": null, "released_hold": null,
            "hold": held.then(|| serde_json::json!({"reason": "운영 반영 뒤", "owner": "lead", "resume": "반영", "at": 1})),
        }))
        .unwrap()
    }

    #[test]
    fn a_report_outranks_a_reset_wait() {
        let mut state = State::default();
        let wait = |state: &mut State, key: &str| {
            let mut t: fullops_core::model::TaskCounters =
                serde_json::from_value(serde_json::json!({})).unwrap();
            t.extra.insert(
                "reset_wait".into(),
                serde_json::json!({"reason": "limit", "until": "12:00"}),
            );
            state.tasks.insert(TaskKey::new(key).unwrap(), t);
        };
        wait(&mut state, "A-1");
        wait(&mut state, "A-2");
        wait(&mut state, "A-3");
        state.completions = vec![completion("A-1", false), completion("A-2", false)];
        let accepted = |c: &Completion| c.id == MessageId::new("m-A-2").unwrap();
        let got: Vec<(String, Lane, bool)> = rows(&state, &Plan::default(), &accepted)
            .into_iter()
            .map(|r| (r.key.to_string(), r.lane, r.detail.contains("재배정 대기")))
            .collect();
        assert_eq!(
            got,
            vec![
                ("A-3".to_string(), Lane::Working, true),
                ("A-1".to_string(), Lane::Review, false),
                ("A-2".to_string(), Lane::Merge, false),
            ]
        );
    }

    #[test]
    fn lanes_follow_decision_deploy_report_order() {
        let mut state = State::default();
        state.completions = vec![
            completion("A-1", true),
            completion("A-2", false),
            completion("A-3", false),
        ];
        state.decisions.push(Decision {
            id: fullops_core::model::DecisionId::from_number(1),
            status: DecisionStatus::Open,
            key: Some(TaskKey::new("A-3").unwrap()),
            question: "어느 쪽?".into(),
            options: vec![],
            blocks: vec![],
            asked_at: 1,
            origin: Origin::User,
            sha: None,
            risks: vec![],
            allow: vec![],
            expires_at: None,
            answer: None,
            decided_by: None,
            via: None,
            closed_at: None,
            repository: None,
            drop_reason: None,
            extra: Default::default(),
        });
        let row = |key: &str, status: PlanStatus| PlanRow {
            key: TaskKey::new(key).unwrap(),
            goal: String::new(),
            role: None,
            status,
            after: vec![],
            source: String::new(),
            line: 1,
        };
        let plan = Plan {
            rows: vec![
                row("B-1", PlanStatus::Other("병합됨, 개발기 반영 대기".into())),
                row("B-2", PlanStatus::Ready),
            ],
            ..Default::default()
        };
        let accepted = |c: &Completion| c.id == MessageId::new("m-A-2").unwrap();
        let lanes: Vec<(String, Lane)> = rows(&state, &plan, &accepted)
            .into_iter()
            .map(|r| (r.key.to_string(), r.lane))
            .collect();
        assert_eq!(
            lanes,
            vec![
                ("A-3".to_string(), Lane::Decision),
                ("B-1".to_string(), Lane::Deploy),
                ("A-1".to_string(), Lane::Merge),
                ("A-2".to_string(), Lane::Merge),
            ]
        );
    }
}
