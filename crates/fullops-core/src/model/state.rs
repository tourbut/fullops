//! `state.json`, `archive.jsonl`, `status.json`의 형식(설계 6.2절).

use super::{
    DecisionId, DispatchId, Extra, Landing, MessageId, Mode, ModelTuple, Origin, Purpose, RoleId,
    RunId, SessionId, Sha, Stage, TaskKey, TestLevel, words,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 이 바이너리가 아는 `state.json`의 `v`.
pub const STATE_V: u32 = 1;

words!(SessionMode { Fresh = "fresh", Retain = "retain" });
words!(
    /// 재배정 원인(이슈 #89). `limit`만 D-07(같은 모델, 2회까지)을 따른다.
    DispatchReason { Limit = "limit", Credit = "credit", Conflict = "conflict", Lost = "lost", Other = "other" }
);
words!(SettledHow { Done = "done", Escalated = "escalated", Lost = "lost" });
words!(
    /// 완료 보고의 결과. Orca 메시지에 값이 없으면 `succeeded`다.
    WorkOutcome { Succeeded = "succeeded", Failed = "failed" }
);
words!(ShaSource { Done = "done", Body = "body", BranchTip = "branch_tip", Manual = "manual" });
words!(SnapshotState { Creating = "creating", Active = "active", Removed = "removed", Abandoned = "abandoned", Missing = "missing" });
words!(DecisionStatus { Open = "open", Answered = "answered", Dropped = "dropped" });

/// Run과 snapshot의 소유자. `"lead"` 또는 `"dispatch:<DispatchId>"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum RunOwner {
    Lead,
    Dispatch(DispatchId),
}

impl TryFrom<String> for RunOwner {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        if s == "lead" {
            return Ok(RunOwner::Lead);
        }
        s.strip_prefix("dispatch:")
            .and_then(|id| DispatchId::new(id).ok())
            .map(RunOwner::Dispatch)
            .ok_or_else(|| format!("owner 값을 읽을 수 없습니다: {s:?}"))
    }
}

impl From<RunOwner> for String {
    fn from(owner: RunOwner) -> String {
        match owner {
            RunOwner::Lead => "lead".to_string(),
            RunOwner::Dispatch(id) => format!("dispatch:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub v: u32,
    /// `update_state`가 쓸 때마다 1 올린다.
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default)]
    pub dispatches: Vec<Dispatch>,
    #[serde(default)]
    pub completions: Vec<Completion>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub tasks: BTreeMap<TaskKey, TaskCounters>,
    /// 역할 → 반영해야 할 기본 브랜치 SHA.
    #[serde(default)]
    pub sync_pending: BTreeMap<RoleId, Sha>,
    #[serde(default)]
    pub snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub decisions: Vec<Decision>,
    /// 다음 결정 ID의 번호.
    #[serde(default = "one")]
    pub next_decision: u32,
    /// 레포 전체 병합 보류(`hold --all`). 있으면 자동 병합이 수락된 보고를 이 사유로 보류한다(이슈 #89).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_gate: Option<Hold>,
    /// 역할 없이 작업한 체크아웃의 검사 통과. 완료 보고도 리뷰 기록도 아니다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lint_passes: Vec<DirectPass>,
    /// 에이전트가 묻지 않고 정한 것. 사람의 결정(`decisions`)과 섞지 않는다: 승인을 찾는 코드는 여기를 보지 않는다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `choices[]`의 한 줄.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub key: TaskKey,
    pub question: String,
    pub picked: String,
    pub why: String,
    pub undo: String,
    pub at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// 남기는 `choices`의 수.
const CHOICES: usize = 200;

/// `lint_passes[]`의 한 줄: 무엇을 어느 기준에서 검사해 통과했는가.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectPass {
    /// 분리된 HEAD면 없다.
    pub branch: Option<String>,
    pub base: Sha,
    pub head: Sha,
    pub test_level: TestLevel,
    pub at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// 남기는 `lint_passes`의 수.
const LINT_PASSES: usize = 100;

impl State {
    pub fn add_choice(&mut self, choice: Choice) {
        self.choices.push(choice);
        let over = self.choices.len().saturating_sub(CHOICES);
        self.choices.drain(..over);
    }

    /// 통과를 적는다. 같은 브랜치(분리된 HEAD면 같은 커밋)의 앞 줄은 바꾼다: 병합된 것에 가까운 마지막 통과만 뜻이 있다.
    pub fn add_lint_pass(&mut self, pass: DirectPass) {
        let same = |p: &DirectPass| match &pass.branch {
            Some(branch) => p.branch.as_ref() == Some(branch),
            None => p.head == pass.head,
        };
        self.lint_passes.retain(|p| !same(p));
        self.lint_passes.push(pass);
        let over = self.lint_passes.len().saturating_sub(LINT_PASSES);
        self.lint_passes.drain(..over);
    }
}

fn one() -> u32 {
    1
}

impl Default for State {
    fn default() -> Self {
        Self {
            v: STATE_V,
            seq: 0,
            runs: Vec::new(),
            dispatches: Vec::new(),
            completions: Vec::new(),
            messages: Vec::new(),
            tasks: BTreeMap::new(),
            sync_pending: BTreeMap::new(),
            snapshots: Vec::new(),
            decisions: Vec::new(),
            next_decision: 1,
            merge_gate: None,
            lint_passes: Vec::new(),
            choices: Vec::new(),
            extra: Extra::new(),
        }
    }
}

impl State {
    pub fn dispatch(&self, id: &DispatchId) -> Option<&Dispatch> {
        self.dispatches.iter().find(|d| &d.id == id)
    }

    pub fn dispatch_mut(&mut self, id: &DispatchId) -> Option<&mut Dispatch> {
        self.dispatches.iter_mut().find(|d| &d.id == id)
    }

    /// 통합 대기 completion(설계 6.6절).
    pub fn pending(&self) -> impl Iterator<Item = &Completion> {
        self.completions.iter().filter(|c| c.is_pending())
    }

    /// lead가 `hold <KEY>`로 보류한 채 아직 풀지 않은 과제인가. 어느 보고나 배정에 적혔든 과제의 보류다.
    /// `hold --completion <ID>`는 그 보고만의 보류이고, 묶음 리뷰를 기다리는 표시는 사람이 건 보류가 아니다.
    pub fn on_hold(&self, key: &TaskKey) -> bool {
        let report = |c: &Completion| {
            c.key.as_ref() == Some(key)
                && c.landed_at.is_none()
                && c.gathered().is_none()
                && c.hold
                    .as_ref()
                    .is_some_and(|h| !h.extra.contains_key("report"))
        };
        let work = |d: &Dispatch| &d.key == key && d.counts() && d.hold().is_some();
        self.completions.iter().any(report) || self.dispatches.iter().any(work)
    }

    /// 하위 작업 남음(설계 6.6절): `parent`가 소유한 열린 Run에 정산되지 않은 dispatch나 미처리 메시지가 있다.
    /// X-01·X-03이 건너뛰는 조건이고 `done`의 R-11이 거절하는 조건이다. 예약 기록은 세지 않는다.
    pub fn sub_open(&self, parent: &DispatchId) -> bool {
        let open = |run: &RunId| {
            let waiting =
                |d: &Dispatch| &d.run == run && d.settled.is_none() && !d.is_reservation();
            self.dispatches.iter().any(waiting)
                || self
                    .messages
                    .iter()
                    .any(|m| &m.run == run && m.acked_at.is_none())
        };
        let parent = RunOwner::Dispatch(parent.clone());
        self.runs
            .iter()
            .any(|r| r.closed_at.is_none() && self.owns(r, &parent) && open(&r.id))
    }

    /// 그 dispatch가 보낸 질문(`question`) 가운데 lead가 처리 표시하지 않은 것이 있다. Orca가 답으로 worker를 깨우므로
    /// X-03이 건너뛴다.
    pub fn asking(&self, dispatch: &DispatchId) -> bool {
        self.messages.iter().any(|m| {
            m.kind == "question" && m.dispatch.as_ref() == Some(dispatch) && m.acked_at.is_none()
        })
    }

    /// 그 Run의 보고를 `owner`가 받는가. 소유한 dispatch가 한도·끊김으로 정산됐으면 같은 키·역할·워크트리에
    /// 다시 낸 배정이 이어받는다(하위 배정은 이어받지 않는다). lead는 worker의 Run을 받지 않는다.
    pub fn owns(&self, run: &Run, owner: &RunOwner) -> bool {
        if &run.owner == owner {
            return true;
        }
        let (RunOwner::Dispatch(was), RunOwner::Dispatch(now)) = (&run.owner, owner) else {
            return false;
        };
        let (Some(was), Some(now)) = (self.dispatch(was), self.dispatch(now)) else {
            return false;
        };
        was.settled
            .as_ref()
            .is_some_and(|s| s.how != SettledHow::Done)
            && was.counts()
            && now.counts()
            && was.key == now.key
            && was.role == now.role
            && super::same_path(&was.worktree, &now.worktree)
    }
}

impl Run {
    /// 기록상 이 세션(`handle`)이 아닌 세션이 맡고 있는가. 맡은 세션이나 이 세션의 핸들을 모르면 거짓이다.
    pub fn held_elsewhere(&self, handle: Option<&str>) -> bool {
        let known = |text: Option<&str>| text.is_some_and(|t| !t.is_empty());
        let holder = self.coordinator.as_deref();
        known(handle) && known(holder) && !super::orca_wakes(handle, holder)
    }

    pub fn hold(&mut self, holder: &str) {
        self.coordinator = Some(holder.to_string());
        self.extra.remove("released");
    }

    /// 이 Run을 맡던 세션이 놓았다. `generation`은 놓은 직후 Orca의 `consumer_generation`이고, 모르면 `None`이다.
    pub fn release(&mut self, generation: Option<i64>) {
        self.coordinator = None;
        self.extra
            .insert("released".into(), serde_json::json!(generation));
    }

    /// 놓은 Run이면 그때의 `generation`. 처음부터 맡은 세션을 모르는 Run은 `None`이다.
    /// 옛 판은 이어받아도 이 필드를 남기므로, 맡은 세션이 적혀 있으면 놓은 Run이 아니다.
    pub fn released(&self) -> Option<Option<i64>> {
        let holder = self.coordinator.as_deref().unwrap_or_default();
        let at = self.extra.get("released").filter(|_| holder.is_empty());
        at.map(serde_json::Value::as_i64)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub owner: RunOwner,
    /// 그 Run이 Orca에서 묶여 있는 세션의 세션 핸들. Orca가 깨우는 대상이다(X-05).
    pub coordinator: Option<String>,
    pub opened_at: i64,
    pub closed_at: Option<i64>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dispatch {
    /// Orca dispatch ID. 예약 기록은 `pending:<request>`다.
    pub id: DispatchId,
    /// `fullops dispatch`가 만든 요청 ID(`req_` + 16진수 16자). `worker-start --retry-request`의 값이다.
    pub request: String,
    /// Orca task ID. 예약 기록은 `null`.
    pub task_id: Option<String>,
    pub run: RunId,
    pub key: TaskKey,
    pub role: RoleId,
    pub purpose: Purpose,
    pub tuple: ModelTuple,
    pub terminal: Option<String>,
    /// 대상 워크트리. `path_text` 표기.
    pub worktree: String,
    pub session_mode: SessionMode,
    pub reason: Option<DispatchReason>,
    pub started_at: i64,
    pub bound_session: Option<SessionId>,
    /// 하위 배정이면 부모 dispatch의 ID.
    pub sub_of: Option<DispatchId>,
    /// 하위 배정에 준 `--brief` 글의 sha256 앞 16자. 글은 저장하지 않는다.
    pub brief: Option<String>,
    pub reported: Option<Reported>,
    pub settled: Option<Settled>,
    #[serde(default)]
    pub limit_escalated: bool,
    /// 작업 배정이 보낸 인박스의 차수. 인박스 없이 받는 배정과 이 필드가 생기기 전의 기록은 `null`이다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Dispatch {
    /// Build·Fix dispatch인가. completion은 이 둘에서만 생긴다.
    pub fn is_work(&self) -> bool {
        matches!(self.purpose, Purpose::Build | Purpose::Fix)
    }

    /// Orca 응답을 받기 전의 예약 기록인가. dispatch로 세지 않는다.
    pub fn is_reservation(&self) -> bool {
        self.id.as_str().starts_with("pending:")
    }

    /// 하위 배정인가. completion을 만들지 않고 단계·지표·`status.json`의 `tasks`에서 건너뛴다.
    pub fn is_sub(&self) -> bool {
        self.sub_of.is_some()
    }

    /// lead가 `fullops hold`로 멈춰 둔 배정이면 그 보류다(X-03이 막지 않는다).
    pub fn hold(&self) -> Option<Hold> {
        self.noted("hold")
    }

    /// `extra`에 적어 둔 값. 없거나 모양이 다르면 `None`.
    pub fn noted<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_value(self.extra.get(name)?.clone()).ok()
    }

    /// 과제의 배정으로 세는가: 예약 기록도 하위 배정도 아니다(`stage_of`, D-03, D-10).
    pub fn counts(&self) -> bool {
        !self.is_reservation() && !self.is_sub()
    }
}

/// `fullops done`이 쓴 완료 준비 기록.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reported {
    pub branch: String,
    pub sha: Sha,
    /// `lint/pass.json`의 head. `--no-checks`로 끝냈으면 `null`.
    pub lint_head: Option<Sha>,
    #[serde(default)]
    pub followups: Vec<Followup>,
    pub at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Followup {
    pub role: RoleId,
    pub text: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settled {
    pub how: SettledHow,
    /// `how == done`일 때만 있다.
    #[serde(default)]
    pub outcome: Option<WorkOutcome>,
    #[serde(default)]
    pub message: Option<MessageId>,
    pub at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    /// 보고 메시지의 ID. dev 직접 작업은 `direct:<sha 앞 12자>`.
    pub id: MessageId,
    pub dispatch: Option<DispatchId>,
    /// 과제 키를 못 찾았으면 `null`(설계 8.6절).
    pub key: Option<TaskKey>,
    pub role: Option<RoleId>,
    pub branch: Option<String>,
    /// `null`이면 통합 대기로 센다.
    pub sha: Option<Sha>,
    pub sha_source: Option<ShaSource>,
    #[serde(default)]
    pub direct: bool,
    pub outcome: WorkOutcome,
    pub received_at: i64,
    pub hold: Option<Hold>,
    pub released_hold: Option<Hold>,
    pub landed_at: Option<i64>,
    pub drift: Option<u32>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Completion {
    /// 통합 대기인가: 직접 작업이 아니고, 성공했고, 보류가 없고, 아직 통합되지 않았고, 뒤 보고에 자리를 내주지 않았다.
    pub fn is_pending(&self) -> bool {
        !self.direct
            && self.outcome == WorkOutcome::Succeeded
            && self.hold.is_none()
            && self.landed_at.is_none()
            && !self.replaced()
    }

    /// 같은 과제의 뒤 보고가 이 커밋을 담고 있고, 그 보고를 묶음 리뷰로 모았는가. 뒤 보고가 닫히면 풀린다.
    pub fn replaced(&self) -> bool {
        self.extra.contains_key("replaced")
    }

    /// 묶음 리뷰를 기다리는 보류인가(`hold.batch`. 설계 8.9절). 사람이 적은 보류에는 이 표시가 없다.
    pub fn gathered(&self) -> Option<Gathered> {
        serde_json::from_value(self.hold.as_ref()?.extra.get("batch")?.clone()).ok()
    }

    /// 뒤에서 도는 병합 작업이 맡고 있는가. 작업이 죽어 표시가 남아도 `MERGING_LIMIT`이 지나면 아니다.
    pub fn merging(&self, now: i64) -> bool {
        self.extra
            .get("merging")
            .and_then(serde_json::Value::as_i64)
            .is_some_and(|at| (0..MERGING_LIMIT).contains(&(now - at)))
    }
}

/// 병합 작업 하나를 믿고 기다리는 시간(초).
pub const MERGING_LIMIT: i64 = 3600;

/// `hold.batch`: 묶음 리뷰를 기다리는 보고.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gathered {
    /// 그 과제가 바꾼 코드 줄 수.
    pub lines: u32,
    /// 리뷰가 끝나지 않은 묶음의 키. 아직 묶음에 들지 않았으면 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<TaskKey>,
}

/// 보류. 사유·담당·재개 조건 셋을 다 가진다(설계 5절 불변식 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hold {
    pub reason: String,
    pub owner: String,
    pub resume: String,
    pub at: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// 처리할 메시지(`heartbeat`·`status`가 아닌 모든 종류). 본문은 넣지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    /// 옛 Orca가 준 전달 ID. 현재 Orca는 주지 않아 보통 `null`이다.
    pub delivery: Option<String>,
    pub run: RunId,
    /// Orca의 메시지 종류 그대로(`worker_done`, `question`, `escalation`, `dispatch`, 모르는 종류 등).
    #[serde(rename = "type")]
    pub kind: String,
    pub dispatch: Option<DispatchId>,
    pub received_at: i64,
    /// `null`이면 미처리다.
    pub acked_at: Option<i64>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `tasks[<KEY>]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskCounters {
    #[serde(default)]
    pub rounds: u32,
    #[serde(default = "default_budget")]
    pub budget: u32,
    #[serde(default)]
    pub limit_redispatch: u32,
    #[serde(default)]
    pub last_tuple: Option<ModelTuple>,
    /// 첫 `task reopen`의 시각. 2.17.2까지 재작업을 시작한 과제에는 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reworked_at: Option<i64>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// 반복 예산의 기본값(설계 8.4절).
pub const DEFAULT_BUDGET: u32 = 2;

fn default_budget() -> u32 {
    DEFAULT_BUDGET
}

impl Default for TaskCounters {
    fn default() -> Self {
        Self {
            rounds: 0,
            budget: DEFAULT_BUDGET,
            limit_redispatch: 0,
            last_tuple: None,
            reworked_at: None,
            extra: Extra::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// `<KEY>@<head 앞 12자>`.
    pub review: String,
    /// snapshot 워크트리. `path_text` 표기.
    pub path: String,
    pub head: Sha,
    pub base: Sha,
    pub state: SnapshotState,
    pub implementer_session: Option<String>,
    pub reviewer_dispatch: Option<DispatchId>,
    pub owner: RunOwner,
    pub created_at: i64,
    /// 정리하지 못한 사유.
    pub hold: Option<SnapshotHold>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `snapshots[].hold`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotHold {
    pub reason: String,
    pub at: i64,
    /// 정리를 `--abandon`으로 청했으면 그 중단 사유. 다시 정리할 때 `abandoned`로 닫는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abandon: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Snapshot {
    /// `review`의 과제 키 부분.
    pub fn key(&self) -> &str {
        self.review
            .split_once('@')
            .map_or(&self.review, |(key, _)| key)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub id: DecisionId,
    pub status: DecisionStatus,
    pub key: Option<TaskKey>,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// 멈출 과제 키 또는 메시지 ID.
    #[serde(default)]
    pub blocks: Vec<String>,
    pub asked_at: i64,
    pub origin: Origin,
    /// 있으면 답도 같은 SHA를 내야 하고 24시간 뒤 만료된다.
    pub sha: Option<Sha>,
    #[serde(default)]
    pub risks: Vec<String>,
    /// 있으면 답하는 사람이 이 안에 있어야 한다.
    #[serde(default)]
    pub allow: Vec<String>,
    pub expires_at: Option<i64>,
    pub answer: Option<String>,
    pub decided_by: Option<String>,
    pub via: Option<Origin>,
    pub closed_at: Option<i64>,
    /// `decision add --repository`. 설계 6.2.1절 예시에 없어 값이 있을 때만 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// `decision drop --reason`. 설계 6.2.1절 예시에 없어 값이 있을 때만 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_reason: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Decision {
    /// lead가 `decision add`로 연 결정인가. 배정된 worker가 연 것과 이 표시가 없던 옛 기록은 아니다(X-01, X-03).
    pub fn by_lead(&self) -> bool {
        self.extra.get("by_lead") == Some(&serde_json::json!(true))
    }
}

/// `archive.jsonl`의 한 줄. 과제 줄이거나 `{"decision":{…}}` 줄이다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArchiveLine {
    Task(ArchivedTask),
    Decision { decision: Decision },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedTask {
    pub key: TaskKey,
    pub role: Option<RoleId>,
    pub sha: Option<Sha>,
    pub received_at: i64,
    pub landed_at: Option<i64>,
    #[serde(default)]
    pub rounds: u32,
    #[serde(default)]
    pub dispatches: Vec<ArchivedDispatch>,
    #[serde(default)]
    pub direct: bool,
    /// 병합 전에 받은 실패 보고(직접 보고 제외)의 시각. 없으면 쓰지 않는다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<i64>,
    /// `fullops merge`를 거치지 않은 병합이라 리뷰와 lint를 판정하지 않았다(`completion land`, `rsi land --sha`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    /// 손으로 적은 통합(`outside`)의 커밋과 다른, worker가 보고한 커밋.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reported: Vec<Sha>,
    /// 하위 에이전트나 PR에서 한 리뷰의 기록. 독립 리뷰를 대신하지 않는다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<ReviewNote>,
    /// 사람이 부탁한 시각과 처음 분류한 시각(`route.json`). 모르면 쓰지 않는다. 아래 `ArchivedDispatch`의 선택 필드도 같다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routed_at: Option<i64>,
}

/// `fullops review note`가 적는 리뷰 하나.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewNote {
    /// `subagent` 또는 `pr`.
    pub by: String,
    /// 어디에 있는가(PR 주소, 세션, 보고서 경로)와 결론.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<Sha>,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskTokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

/// 배정 하나가 쓴 것. 호스트의 세션 기록에서 센 숫자와 시각뿐이다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spent {
    pub tokens: TaskTokens,
    /// 모델 응답 수(하위 에이전트 포함).
    pub turns: u64,
    /// 첫 응답이 읽은 토큰: 일을 시작할 때의 문맥 크기.
    pub first_context: u64,
    pub first_at: Option<i64>,
}

/// 배정 전에 그 역할이 쉰 시간과 까닭(`human`·`no_work`·`assign`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Idle {
    pub secs: i64,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedDispatch {
    pub purpose: Purpose,
    pub started_at: i64,
    pub reason: Option<DispatchReason>,
    /// 하위 배정이었다.
    #[serde(default)]
    pub sub: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
    /// `done`이 완료를 준비한 시각과 배정이 정산된 시각.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle: Option<Idle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spent: Option<Spent>,
}

/// `status.json`(설계 6.2.3절). token, 본문, 프롬프트는 넣지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub v: u32,
    pub generated_at: i64,
    /// 설정을 읽지 못했으면 이전 값, 그것도 없으면 `null`.
    pub mode: Option<Mode>,
    /// 이 파일을 쓴 실행본의 버전.
    pub version: String,
    pub tasks: Vec<StatusTask>,
    pub dispatches: Vec<StatusDispatch>,
    pub pending: Vec<StatusPending>,
    pub decisions: Vec<StatusDecision>,
    /// 유도값. lead 문맥이 넘긴 것만 바뀐다.
    pub ready: Vec<TaskKey>,
    /// 역할 → 기본 브랜치 SHA 앞 7자.
    pub sync_pending: BTreeMap<RoleId, String>,
    /// 유도값. `status`와 `merge`가 계산해 넘긴 것만 바뀐다. 계산된 적이 없으면 `at`이 0이다.
    pub metrics: Metrics,
    /// v1에서는 항상 `null`(이슈 자동 모드 자리).
    pub issue: Option<serde_json::Value>,
}

/// `update_state`에 넘기는 유도값(설계 6.2.3절, 10.2절). 넘긴 것만 `status.json`에서 바뀌고 나머지는 이전 값을 잇는다.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Derived {
    /// lead 문맥이 lead 체크아웃에서 계산한 `ready()`.
    pub ready: Option<Vec<TaskKey>>,
    /// completion ID → 그 호출이 계산한 통합 위치.
    pub landing: BTreeMap<String, Landing>,
    /// `fullops status`와 `merge`(M-13)가 잠금 밖에서 계산한 지표.
    pub metrics: Option<Metrics>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusTask {
    pub key: TaskKey,
    pub role: Option<RoleId>,
    pub stage: Stage,
    pub rounds: u32,
    pub budget: u32,
    /// 가장 늦은 completion의 SHA 앞 7자.
    pub sha: Option<String>,
    pub held: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusDispatch {
    pub key: TaskKey,
    pub role: RoleId,
    pub purpose: Purpose,
    pub agent: String,
    pub model: String,
    pub started_at: i64,
    pub settled: bool,
    /// 하위 배정이다.
    pub sub: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusPending {
    /// 그 completion의 ID. 유도값 `landing`을 잇는 키다.
    pub id: MessageId,
    pub key: Option<TaskKey>,
    /// SHA 앞 7자. SHA가 없으면 `null`.
    pub sha: Option<String>,
    /// 유도값. `merge_left`·`push_left`·`null`(아직 계산하지 않았다).
    pub landing: Option<Landing>,
    pub hold_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusDecision {
    pub id: DecisionId,
    pub key: Option<TaskKey>,
    pub question: String,
    pub options: Vec<String>,
    pub asked_at: i64,
    pub expires_at: Option<i64>,
}

/// 지표(설계 6.7절). 어떤 규칙의 조건으로도 쓰지 않는다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Metrics {
    /// 계산한 시각. 계산된 적이 없으면 0.
    pub at: i64,
    /// 첫 사람 턴의 시각. 사람 턴이 없으면 0.
    pub since: i64,
    pub human_turns: u32,
    pub done_tasks: u32,
    /// 완료 과제가 0이면 `null`.
    pub turns_per_task: Option<f64>,
    pub unattended_dispatches: u32,
    pub unattended_tasks: u32,
    /// `turns.jsonl`에서 `kind == "subagent"`인 줄 수.
    pub subagent_calls: u32,
    /// `kind == "workflow"`인 줄 수.
    pub workflow_runs: u32,
    /// `state.json`과 `archive.jsonl`에서 하위 배정인 dispatch 수.
    pub sub_dispatches: u32,
}
