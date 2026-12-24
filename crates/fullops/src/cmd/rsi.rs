//! `fullops rsi`: RSI 모드(정규화된 재귀적 자기개선 루프)의 결정적 부분(설계 8.16절).
//! 관찰·브레이크·레저·범위 검사만 한다. 후보 고르기와 구현은 LLM(스킬 `fullops-rsi`)과 기존 lead 흐름이 한다. `state.json`은 읽기만 한다.
//! 레저는 `<git-common-dir>/fullops/rsi/ledger.jsonl`(덧붙이기만 하는 사건 줄)이다. 모든 워크트리가 함께 보고 커밋하지 않는다.

use super::board;
use super::hold::value;
use crate::assets::{PLANS_MD, RSI_CYCLE_TEMPLATE};
use crate::cli::{CliError, Ctx, EXIT_ERROR, EXIT_OK, EXIT_REFUSED};
use fullops_core::config::{RsiAutonomy, RsiConfig};
use fullops_core::frontmatter::{FmValue, parse_front_matter};
use fullops_core::model::{
    ArchiveLine, ArchivedTask, Completion, Config, MessageId, Purpose, RunOwner, State, TaskKey,
    WorkOutcome,
};
use fullops_core::review::{ReviewResult, globs};
use fullops_core::rules::{RULES, Strength};
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

const DAY: i64 = 86_400;
/// 신호를 세는 창.
const WINDOW: i64 = 14 * DAY;
/// 판정의 기준 창: 넘기기 전 28일. 구현 기간의 사건을 빼고, 후보를 고른 14일 창보다 길게 잡아 평균 회귀를 줄인다.
const BASELINE: i64 = 2 * WINDOW;
/// 병합 뒤 판정까지 기다리는 최소 시간.
const JUDGE_AFTER: i64 = 7 * DAY;
/// 비용 규칙 ΔC ≤ β0 + β1·ΔS의 계수. β0는 RRSI 값이다. β1은 보정하지 않은 값이다(ΔS가 한 신호의 상대 감소율이라 RRSI의 β1과 단위가 다르다).
const BETA0: f64 = 0.10;
const BETA1: f64 = 1.0;
/// 사용량 파일은 60일만 남는다. 그만큼 읽는다.
const READ_BACK: i64 = 60 * DAY;
/// 규칙 프루닝 후보를 내려면 사용량 기록이 4창 넘게 쌓여야 한다.
const PRUNE_AFTER: i64 = 4 * WINDOW;
/// 이보다 오래 닫지 못한 과제는 드리밍이 닫을 후보로 표시한다(사용량 기록 60일이 지나기 전).
const STALE: i64 = 45 * DAY;
/// 교훈 색인의 줄 수. 넘치면 근거가 적고 오래된 것부터 보관으로 내린다.
const LESSON_MAX: usize = 12;
const LESSON_CHARS: usize = 200;
/// 같은 가설·교훈으로 보는 글자 2-gram 자카드 유사도.
const SIMILAR: f64 = 0.6;
const SHOW: usize = 8;
const PRUNE_SHOW: usize = 3;
/// 최근 닫힌 과제가 이만큼 모두 채택되지 않았으면 정체로 보고 아직 건드리지 않은 구성요소를 먼저 낸다.
const STALL: usize = 3;
const KINDS: &[&str] = &["improve", "feature", "prune"];
/// fullops 업스트림 제안: 원인이 실행본에 내장된 자산이라 이 레포에서 고칠 수 없다. lead에게 넘기지 않는다.
const UPSTREAM: &str = "upstream";
/// 레포에 사본이 있어도 실행본이 내장한 글만 쓰는 자산(`.fullops/` 기준). `task new`는 내장 지시서 양식으로 인박스를 만든다.
const EMBEDDED: &[&str] = &["templates/handover.md"];
/// 연속 실패로 세는 닫힘.
const FAILED: &[&str] = &["rejected", "no_effect", "regressed", "refuted"];
const CLOSED: &[&str] = &[
    "adopted",
    "rejected",
    "no_effect",
    "regressed",
    "refuted",
    "dropped",
    "reverted",
];
/// 이 상태의 과제가 있으면 같은 신호를 다시 후보로 내지 않는다(rejected·dropped는 다시 낼 수 있다).
const HOLDS_SIGNAL: &[&str] = &[
    "proposed",
    "started",
    "adopted",
    "no_effect",
    "regressed",
    "refuted",
    "reverted",
];
/// 외부 요인(사용 한도·크레딧·끊김)이라 하네스를 고쳐도 줄지 않는 재배정 원인.
const EXTERNAL_REASONS: &[&str] = &["limit", "credit", "lost"];

/// RSI가 바꿀 수 없는 경로(가변 하네스는 자기 권한 경계·채점기·감사 기록을 제어하지 않는다). 바꾸려면 사람 승인이다.
const PROTECTED: &[&str] = &[
    "**/fullops.toml",
    ".fullops/config/**",
    ".fullops/tasks/*/reviews/**",
    ".claude/settings*.json",
    "**/CODEOWNERS",
    ".github/**",
    ".gitlab-ci.yml",
    ".circleci/**",
    "**/Jenkinsfile",
    "crates/fullops-core/src/rules/**",
    // T-17·T-18이 명령을 가리는 셸 분류기
    "crates/fullops-core/src/shell.rs",
    "crates/fullops/src/cmd/rsi.rs",
    "crates/fullops/src/cmd/rsi/**",
    // 판정이 세는 사용량 기록기와 범위 검사를 강제하는 병합 게이트
    "crates/fullops/src/usage.rs",
    "crates/fullops/src/cmd/merge.rs",
    "plugin/skills/fullops-rsi/**",
];
/// 시험. 새로 더하는 것은 되고, 있는 것을 고치거나 지우면 안 된다.
const TESTS: &[&str] = &[
    "**/tests/**",
    "**/test/**",
    "**/__tests__/**",
    "**/*_test.*",
    "**/*.test.*",
    "**/*.spec.*",
    "**/test_*.py",
    "scenarios/**",
];
/// 규칙·지침 문서. 누출 검사와 복잡도 예산을 본다.
const GUIDES: &[&str] = &[
    ".fullops/guide/**",
    "plugin/skills/**",
    "**/SKILL.md",
    "**/AGENTS.md",
    "**/CLAUDE.md",
    ".claude/**/*.md",
];

/// 레저의 사건 한 줄. `ev`: `cycle`·`add`·`set`·`pause`·`resume`·`check`·`waive`·`dream`·`lesson`·`grant`·`record`·`release`·`landed`.
/// `landed` 줄은 완료 보고 없이 병합된 과제의 병합 기록이다: `metrics`의 `sha`·`base`·`at`(커밋 시각)·`violations`, `note`(`UNGATED`).
/// `release` 줄은 과제를 병합한 뒤 낸 릴리스다: `metrics`의 `version`(판)·`tag`, 사람 승인 없이 냈으면 `autonomy`.
/// `record` 줄은 회차 기록을 쓴 표시다: `note`(파일 이름), `metrics`의 `cycle`(그 회차 줄의 `t`).
/// `grant` 줄은 사람이 터미널에서 적은 과제 선택 권한 승인이다: `status`(`agent`), `metrics`의 `base`(기본 브랜치)·`sha`(그때의 끝 커밋).
/// `lesson` 줄은 `id`(L-n), `title`(교훈 글), `evidence`, `status`(`active`·`archived`·`retired`)를 쓴다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Line {
    /// 교훈의 근거 과제 ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    evidence: Option<Vec<String>>,
    t: i64,
    ev: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    component: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hypothesis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    done_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
    /// 닫을 때의 판정 값(ΔS·ΔC·δ·사건 수·커밋·위반).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metrics: Option<Value>,
    /// 넘길 때 적는 선택 근거(여러 후보 가운데 왜 이것인가).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    /// 과제 선택 권한이 켜진 채 사람 승인 없이 내린 판단(넘기기·버리기)의 줄에 `agent`를 적는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    autonomy: Option<String>,
    /// 해시 사슬: 바로 앞 줄(파일에 적힌 글 그대로)의 `link`. 첫 줄은 `GENESIS`. 2.6.0이 쓴 줄에는 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prev: Option<String>,
}

/// 레저를 접은 과제 하나. `id`는 그대로 과제 키다.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Item {
    id: String,
    kind: String,
    component: String,
    title: String,
    hypothesis: String,
    done_when: String,
    signal: Option<String>,
    status: String,
    added_at: i64,
    started_at: Option<i64>,
    closed_at: Option<i64>,
    note: Option<String>,
    metrics: Option<Value>,
    /// `merge`가 병합 전에 본 범위 검사의 (SHA, 기준). 병합 뒤 같은 기준으로 다시 본다.
    checked: Option<(String, String)>,
    /// 사람 승인(결정 카드)으로 위반을 면제한 SHA.
    waived: Option<String>,
    /// 그 면제의 (결정 ID, 면제한 위반). 같은 과제의 수정 SHA가 이어 받는지 가른다.
    #[serde(skip_serializing_if = "Option::is_none")]
    waiver: Option<(String, Vec<String>)>,
    /// 넘길 때 적은 선택 근거.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    /// 과제 선택 권한으로 사람 승인 없이 넘기거나 버린 과제.
    autonomous: bool,
    /// 이 과제를 병합한 뒤 낸 릴리스(`판 <판>, 태그 <태그>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    released: Option<String>,
    /// 그 릴리스를 적은 시각. 판정의 '뒤' 창이 여기서 시작한다(병합만으로는 세션에 닿지 않는다).
    #[serde(skip_serializing_if = "Option::is_none")]
    released_at: Option<i64>,
    /// 완료 보고 없이 병합된 과제의 병합 기록(`rsi land <ID> --sha`).
    #[serde(skip_serializing_if = "Option::is_none")]
    landed: Option<Landed>,
}

/// PR이나 git으로 직접 병합된 커밋. `base`부터 `sha`까지가 이 과제의 변경이다.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Landed {
    sha: String,
    base: String,
    at: i64,
}

/// `rsi land <ID> --sha`로 적은 병합의 표시. 그 커밋이 리뷰·lint 게이트를 거쳤다는 증거가 하네스에 없다.
const UNGATED: &str = "게이트 기록 없음";

/// 사람이 터미널에서 적은 과제 선택 권한 승인(`grant` 줄).
#[derive(Debug, Clone, PartialEq)]
struct Grant {
    t: i64,
    base: String,
    sha: String,
}

/// 드리밍이 다듬는 교훈 한 줄. 레저의 `lesson` 줄을 접은 것이다.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Lesson {
    id: String,
    text: String,
    evidence: Vec<String>,
    status: String,
    at: i64,
}

#[derive(Debug, Default)]
struct Ledger {
    items: Vec<Item>,
    cycles: Vec<i64>,
    paused_until: Option<i64>,
    resumed_at: i64,
    lessons: Vec<Lesson>,
    last_dream: i64,
    /// 해시 사슬이 끊긴 자리(`chain_break`). `fullops rsi` 밖에서 레저를 고친 흔적이다.
    broken: Option<String>,
    /// 가장 최근의 과제 선택 권한 승인.
    grant: Option<Grant>,
    /// 기록(`record` 줄)이 있는 회차의 시각.
    recorded: BTreeSet<i64>,
    /// 마지막 회차를 연 세션(`cycle` 줄의 `note`). 옛 줄과 세션 핸들 없는 실행은 없다.
    cycle_owner: Option<String>,
}

impl Ledger {
    fn fold(lines: &[Line]) -> Ledger {
        let mut l = Ledger::default();
        for line in lines {
            match line.ev.as_str() {
                "cycle" => {
                    l.cycles.push(line.t);
                    l.cycle_owner = line.note.clone();
                }
                // 대기는 늘리기만 한다(짧은 `pause`로 덮어써 풀 수 없다). 푸는 것은 `resume`뿐이다
                "pause" => l.paused_until = l.paused_until.max(line.until),
                "resume" => {
                    (l.paused_until, l.resumed_at) = (None, line.t);
                    // 끊긴 사슬을 확인하고 푼 것이면 그 앞의 승인은 거둔다(끼운 승인 줄이 확인과 함께 살아나지 않게)
                    if line.status.as_deref() == Some("tampered") {
                        l.grant = None;
                    }
                }
                "dream" => l.last_dream = line.t,
                "record" => {
                    let cycle = line.metrics.as_ref().and_then(|m| m["cycle"].as_i64());
                    l.recorded.extend(cycle);
                }
                "grant" => {
                    let field =
                        |k: &str| line.metrics.as_ref()?.get(k)?.as_str().map(str::to_string);
                    // 사슬에 이어진 줄만 승인으로 본다(사슬 앞에 끼운 `prev` 없는 줄은 듣지 않는다)
                    let chained = line.prev.as_ref().and(line.status.as_deref());
                    l.grant = match (chained, field("base"), field("sha")) {
                        (Some("agent"), Some(base), Some(sha)) => Some(Grant {
                            t: line.t,
                            base,
                            sha,
                        }),
                        _ => None,
                    };
                }
                "lesson" => {
                    let id = line.id.clone().unwrap_or_default();
                    if !l.lessons.iter().any(|x| x.id == id) {
                        l.lessons.push(Lesson {
                            id: id.clone(),
                            text: String::new(),
                            evidence: Vec::new(),
                            status: "active".into(),
                            at: line.t,
                        });
                    }
                    let Some(lesson) = l.lessons.iter_mut().find(|x| x.id == id) else {
                        continue;
                    };
                    lesson.at = line.t;
                    if let Some(text) = &line.title {
                        lesson.text = text.clone();
                    }
                    if let Some(evidence) = &line.evidence {
                        lesson.evidence = evidence.clone();
                    }
                    if let Some(status) = &line.status {
                        lesson.status = status.clone();
                    }
                }
                "check" | "waive" => {
                    let Some(item) = l.items.iter_mut().find(|i| Some(&i.id) == line.id.as_ref())
                    else {
                        continue;
                    };
                    let field = |k: &str| {
                        line.metrics
                            .as_ref()
                            .and_then(|m| m[k].as_str().map(str::to_string))
                    };
                    match (line.ev.as_str(), field("sha"), field("base")) {
                        ("check", Some(sha), Some(base)) => item.checked = Some((sha, base)),
                        ("waive", sha, _) => {
                            let violations = line
                                .metrics
                                .as_ref()
                                .and_then(|m| m["violations"].as_array())
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|v| v.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default();
                            item.waiver = line.note.clone().map(|d| (d, violations));
                            item.waived = sha;
                        }
                        _ => {}
                    }
                }
                "add" => l.items.push(Item {
                    id: line.id.clone().unwrap_or_default(),
                    kind: line.kind.clone().unwrap_or_default(),
                    component: line.component.clone().unwrap_or_default(),
                    title: line.title.clone().unwrap_or_default(),
                    hypothesis: line.hypothesis.clone().unwrap_or_default(),
                    done_when: line.done_when.clone().unwrap_or_default(),
                    signal: line.signal.clone(),
                    status: "proposed".into(),
                    added_at: line.t,
                    started_at: None,
                    closed_at: None,
                    note: None,
                    metrics: None,
                    checked: None,
                    waived: None,
                    waiver: None,
                    why: None,
                    autonomous: false,
                    released: None,
                    released_at: None,
                    landed: None,
                }),
                "landed" => {
                    let landed = line.metrics.as_ref().and_then(|m| {
                        Some(Landed {
                            sha: m["sha"].as_str()?.into(),
                            base: m["base"].as_str()?.into(),
                            at: m["at"].as_i64()?,
                        })
                    });
                    if let Some(item) = l.items.iter_mut().find(|i| Some(&i.id) == line.id.as_ref())
                    {
                        item.landed = landed;
                    }
                }
                "release" => {
                    if let Some(item) = l.items.iter_mut().find(|i| Some(&i.id) == line.id.as_ref())
                    {
                        item.released = released(line);
                        item.released_at = Some(line.t);
                    }
                }
                "set" => {
                    let Some(item) = l.items.iter_mut().find(|i| Some(&i.id) == line.id.as_ref())
                    else {
                        continue;
                    };
                    let status = line.status.clone().unwrap_or_default();
                    if status == "started" {
                        item.started_at = Some(line.t);
                    }
                    if CLOSED.contains(&status.as_str()) {
                        item.closed_at = Some(line.t);
                    }
                    item.status = status;
                    item.note = line.note.clone().or(item.note.take());
                    item.metrics = line.metrics.clone().or(item.metrics.take());
                    item.why = line.why.clone().or(item.why.take());
                    item.autonomous |= line.autonomy.as_deref() == Some("agent");
                }
                "note" => {
                    if let Some(item) = l.items.iter_mut().find(|i| Some(&i.id) == line.id.as_ref())
                    {
                        item.note = line.note.clone().or(item.note.take());
                    }
                }
                _ => {}
            }
        }
        l
    }

    fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// 닫힌 과제(`dropped` 뺌)를 닫힌 순서로.
    fn closed(&self) -> Vec<&Item> {
        let mut closed: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.closed_at.is_some() && i.status != "dropped")
            .collect();
        closed.sort_by_key(|i| i.closed_at);
        closed
    }

    /// `resume` 뒤에 닫힌 과제를 끝에서부터 본 연속 실패 수. 되돌린 과제도 실패다(`reverted`로 고쳐 적어 수를 지울 수 없다).
    fn streak(&self) -> u32 {
        self.closed()
            .iter()
            .rev()
            .take_while(|i| i.closed_at > Some(self.resumed_at))
            .take_while(|i| FAILED.contains(&i.status.as_str()) || i.status == "reverted")
            .count() as u32
    }

    /// 최근 `STALL`개 닫힘이 모두 채택이 아니다.
    fn stalled(&self) -> bool {
        let closed = self.closed();
        closed.len() >= STALL
            && closed
                .iter()
                .rev()
                .take(STALL)
                .all(|i| i.status != "adopted")
    }

    fn cycles_since(&self, t: i64) -> u32 {
        self.cycles.iter().filter(|c| **c >= t).count() as u32
    }

    /// 색인에 남는 교훈: 근거가 많고 새로 고친 것부터.
    fn active_lessons(&self) -> Vec<&Lesson> {
        let mut active: Vec<&Lesson> = self
            .lessons
            .iter()
            .filter(|l| l.status == "active")
            .collect();
        active.sort_by_key(|l| std::cmp::Reverse((l.evidence.len(), l.at)));
        active
    }

    /// 어느 교훈이든 근거로 든 과제.
    fn cited(&self, id: &str) -> bool {
        self.lessons
            .iter()
            .any(|l| l.evidence.iter().any(|e| e == id))
    }

    fn started_since(&self, t: i64) -> u32 {
        self.items
            .iter()
            .filter(|i| i.started_at.is_some_and(|s| s >= t))
            .count() as u32
    }

    /// 구성요소별 채택된 과제의 최대 ΔS.
    fn gains(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for i in self.items.iter().filter(|i| i.status == "adopted") {
            let ds = i
                .metrics
                .as_ref()
                .and_then(|m| m["ds"].as_f64())
                .unwrap_or(0.0);
            let best = out.entry(i.component.clone()).or_insert(ds);
            *best = f64::max(*best, ds);
        }
        out
    }
}

fn dir(repo: &Repo) -> PathBuf {
    repo.shared().join("rsi")
}

/// 레저의 글과 줄. 깨진 줄(쓰다 끊긴 끝 줄 등)은 건너뛴다.
fn read_lines(repo: &Repo) -> (String, Vec<Line>) {
    let text = std::fs::read_to_string(dir(repo).join("ledger.jsonl")).unwrap_or_default();
    let lines = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    (text, lines)
}

fn read_ledger(repo: &Repo) -> Ledger {
    let (text, lines) = read_lines(repo);
    let head = std::fs::read_to_string(dir(repo).join(HEAD)).ok();
    Ledger {
        broken: chain_break(&text, head.as_deref()),
        ..Ledger::fold(&lines)
    }
}

/// 사슬의 첫 줄이 가리키는 값.
const GENESIS: &str = "0000000000000000";
/// 끝 줄의 `link`를 적어 두는 파일. 끝 줄이 잘려 나간 것을 안다.
const HEAD: &str = "ledger.head";

/// 줄 하나의 지문: 파일에 적힌 글 그대로의 sha256 앞 16자.
fn link(raw: &str) -> String {
    let mut hex = fullops_core::model::sha256_hex(raw.as_bytes());
    hex.truncate(16);
    hex
}

/// 끝 줄의 지문. 빈 레저면 `GENESIS`.
fn tip(text: &str) -> String {
    let last = text.lines().rev().find(|l| !l.trim().is_empty());
    last.map_or(GENESIS.to_string(), link)
}

/// 해시 사슬이 끊긴 자리. `fullops rsi` 밖에서 줄을 고치거나 지우거나 끼우면 끊긴다.
/// `prev`가 없는 줄(2.6.0)은 사슬이 시작되기 전까지만 받는다. 사람이 `resume`한 줄 앞의 끊김은 확인한 것으로 본다.
/// 한계: 비밀 값이 없는 사슬이라 줄과 `ledger.head`를 함께 고치면(다시 계산해 쓰거나, 사슬 줄을 모두 자르고 head도 지우면) 알 수 없다(직접 쓰기는 T-18이 막는다).
fn chain_break(text: &str, head: Option<&str>) -> Option<String> {
    let (mut before, mut chained, mut broken) = (None::<&str>, false, None);
    for (n, raw) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        if let Ok(line) = serde_json::from_str::<Line>(raw) {
            let ok = match &line.prev {
                Some(prev) => *prev == before.map_or(GENESIS.to_string(), link),
                None => !chained,
            };
            chained |= line.prev.is_some();
            if !ok {
                broken.get_or_insert(format!("{}번째 줄", n + 1));
            } else if line.ev == "resume" && chained {
                broken = None;
            }
        }
        before = Some(raw);
    }
    // `ledger.head`가 있으면 사슬은 시작된 것이다: 사슬 줄을 모두 잘라 내 2.6.0 레저처럼 보이게 해도 어긋난다
    let cut = (chained || head.is_some()) && head.map(str::trim) != Some(tip(text).as_str());
    broken.or(cut.then(|| "끝 줄(`ledger.head`와 다름)".into()))
}

/// 레저에 한 줄을 잇는다. 레저 잠금 안에서 부른다(끝 줄을 읽고 잇는 사이에 다른 줄이 끼지 않게).
fn append(repo: &Repo, line: &Line) -> Result<(), CliError> {
    let path = dir(repo).join("ledger.jsonl");
    let prev = tip(&std::fs::read_to_string(&path).unwrap_or_default());
    let line = Line {
        prev: Some(prev),
        ..line.clone()
    };
    fullops_store::append_line(&path, &line)?;
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(std::fs::write(dir(repo).join(HEAD), tip(&now))?)
}

fn lock(repo: &Repo) -> Result<fullops_store::LockGuard, CliError> {
    fullops_store::lock::acquire(&dir(repo).join("lock"), fullops_store::CLI_WAIT)
        .map_err(|e| CliError::External(format!("RSI 레저 잠금: {e}")))
}

fn today(now: i64) -> i64 {
    now.div_euclid(DAY) * DAY
}

/// `[rsi]`는 기본 브랜치에 커밋된 값과 작업 트리 값 가운데 더 조이는 쪽이다.
/// 작업 트리에서 고친 값으로 브레이크를 풀 수 없고, 끄는 것은 커밋 없이도 바로 듣는다. 커밋된 값을 못 읽으면 작업 트리 값이다.
/// `autonomy`와 `release`만은 커밋된 값을 못 읽으면 꺼짐이다(권한과 릴리스 절차는 커밋된 값만 인정한다).
fn rsi_config(ctx: &Ctx) -> Result<RsiConfig, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    Ok(tighter(committed(repo, config), &config.rsi))
}

/// 기본 브랜치를 읽는 ref. 로컬 브랜치가 원격 추적 ref보다 뒤처져 있으면(로컬이 그 조상이면) 원격 추적 ref다:
/// 원격에 병합된 `[rsi]` 값을 로컬 브랜치를 당기기 전에도 듣는다. 갈라졌거나 확인하지 못하면 로컬이다.
fn base_ref(repo: &Repo, config: &Config) -> String {
    let local = format!("refs/heads/{}", config.base);
    let Some(remote) = &config.remote else {
        return local;
    };
    let tracking = format!("refs/remotes/{remote}/{}", config.base);
    match GitCli::cli(repo.root.clone())
        .is_ancestor(&local, &tracking)
        .yes()
    {
        Some(true) => tracking,
        _ => local,
    }
}

/// 기본 브랜치(`base_ref`)에 커밋된 `[rsi]`. 못 읽으면 `None`.
fn committed(repo: &Repo, config: &Config) -> Option<RsiConfig> {
    let blob = (
        base_ref(repo, config),
        fullops_core::layout::config_toml().to_string(),
    );
    let text = GitCli::cli(repo.root.clone())
        .show_blobs(&[blob])
        .yes()?
        .pop()??;
    let parsed = fullops_store::parse_config(&String::from_utf8_lossy(&text)).ok()?;
    Some(parsed.rsi)
}

/// `disabled`로 멈춘 까닭이 뒤처진 작업 트리일 때의 안내: 커밋된 값은 켜짐인데 이 작업 트리의 값만 꺼짐이다.
fn stale_tree(ctx: &Ctx) -> Option<String> {
    let (repo, config) = (ctx.repo().ok()?, ctx.config().ok()?);
    let from = base_ref(repo, config);
    (committed(repo, config)?.enabled && !config.rsi.enabled).then(|| {
        format!(
            " `{from}`에 커밋된 값은 켜짐인데 이 작업 트리의 `fullops.toml`은 꺼짐입니다. 작업 트리가 뒤처졌으면 `git checkout --detach {from}`(브랜치를 쓰는 체크아웃은 `git merge --ff-only {from}`)으로 맞춥니다."
        )
    })
}

fn tighter(committed: Option<RsiConfig>, tree: &RsiConfig) -> RsiConfig {
    let Some(c) = committed else {
        return RsiConfig {
            autonomy: RsiAutonomy::Off,
            release: None,
            ..tree.clone()
        };
    };
    RsiConfig {
        enabled: c.enabled && tree.enabled,
        max_cycles_per_day: c.max_cycles_per_day.min(tree.max_cycles_per_day),
        // 작업 트리 편집으로 레벨·상한을 올리지 못한다
        level: c.level().min(tree.level()),
        // 둘 다 적지 않았으면 그대로 0(낮은 쪽 레벨의 기본값)
        max_tasks_per_day: match (c.max_tasks_per_day, tree.max_tasks_per_day) {
            (0, 0) => 0,
            _ => c.tasks_per_day().min(tree.tasks_per_day()),
        },
        max_in_flight: c.max_in_flight.min(tree.max_in_flight),
        max_consecutive_failures: c
            .max_consecutive_failures
            .min(tree.max_consecutive_failures),
        dream_every_cycles: c.dream_every_cycles,
        // 커밋된 주소가 먼저다(작업 트리 편집으로 넘길 곳을 바꾸지 못한다)
        lead: c.lead.or_else(|| tree.lead.clone()),
        autonomy: match (c.autonomy, tree.autonomy) {
            (RsiAutonomy::Agent, RsiAutonomy::Agent) => RsiAutonomy::Agent,
            _ => RsiAutonomy::Off,
        },
        // 권한과 같다: 커밋된 절차만 듣고, 작업 트리에서 고치거나 지우면 듣지 않는다
        release: c.release.filter(|r| tree.release.as_ref() == Some(r)),
    }
}

/// 권한 키 줄을 찾는 낱말. 승인 뒤 이 낱말이 든 줄을 건드린 커밋이 있으면 승인은 무효다.
const AUTONOMY_KEY: &str = "autonomy";

/// 과제 선택 권한(설계 8.16절)이 켜져 있는가. 열쇠는 둘이다: 기본 브랜치에 커밋된 `[rsi] autonomy = "agent"`(`cfg`는 `tighter`를 거친 값)와
/// 사람이 터미널에서 적은 승인(`grant` 줄). 승인은 그때의 기본 브랜치와 커밋에 묶인다: 그 뒤 키 줄을 건드린 커밋이 있으면(`touched`) 무효다.
/// 꺼져 있으면 `Err`: 설정이 꺼짐이면 `None`, 설정은 `agent`인데 듣지 않으면 그 이유다. 확인하지 못하면 꺼짐이다.
fn autonomy<'a>(
    cfg: &RsiConfig,
    ledger: &'a Ledger,
    base: &str,
    touched: impl FnOnce(&Grant) -> Option<bool>,
) -> Result<&'a Grant, Option<String>> {
    if cfg.autonomy != RsiAutonomy::Agent {
        return Err(None);
    }
    let off = |why: &str| {
        Err(Some(format!(
            "`[rsi] autonomy = \"agent\"`가 커밋돼 있지만 듣지 않습니다: {why}. 사람이 터미널에서 직접 `fullops rsi resume --autonomy agent`로 승인합니다."
        )))
    };
    if ledger.broken.is_some() {
        return off("레저의 해시 사슬이 끊겼다");
    }
    let Some(grant) = &ledger.grant else {
        return off("사람의 승인 기록이 없다");
    };
    if grant.base != base {
        return off("승인한 기본 브랜치가 다르다");
    }
    match touched(grant) {
        Some(false) => Ok(grant),
        Some(true) => off("승인 뒤에 `autonomy` 줄을 건드린 커밋이 있다"),
        None => off("승인 뒤의 커밋을 git으로 확인하지 못했다"),
    }
}

/// 승인한 커밋 뒤로 기본 브랜치에 권한 키 줄을 건드린 커밋이 있는가. git이 실패하면 `None`.
/// shortcut: 병합 커밋 자체의 차이와 기본 브랜치를 되감은 것은 보지 않는다, 그런 우회가 실제로 보이면 `--diff-merges`를 더한다
fn key_touched(repo: &Repo, to: &str, grant: &Grant) -> Option<bool> {
    if grant.sha.is_empty() || !grant.sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let argv = [
        "git",
        "log",
        "--format=%H",
        "-G",
        AUTONOMY_KEY,
        &format!("{}..{to}", grant.sha),
        "--",
        fullops_core::layout::config_toml(),
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    out.ok().then(|| !out.stdout_text().trim().is_empty())
}

/// 지금 이 레포에서 듣는 권한. `Seen`을 읽지 않는 명령이 쓴다.
fn autonomy_now<'a>(
    ctx: &Ctx,
    cfg: &RsiConfig,
    ledger: &'a Ledger,
) -> Result<Result<&'a Grant, Option<String>>, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let to = base_ref(repo, config);
    Ok(autonomy(cfg, ledger, &config.base, |g| {
        key_touched(repo, &to, g)
    }))
}

/// 구성요소가 내장 자산의 레포 사본을 가리킨다. fullops 자신의 레포(자산 원본이 있다)는 뺀다.
fn embedded(repo: &Repo, component: &str) -> bool {
    let rel = component.trim().replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let rel = rel.strip_prefix(".fullops/").unwrap_or(rel);
    EMBEDDED.contains(&rel)
        && !repo
            .root
            .join("crates/fullops/assets/repo")
            .join(rel)
            .exists()
}

/// 글자 2-gram 자카드로 본 같은 뜻의 글. 띄어쓰기·조사가 조금 달라도 잡는다.
fn similar(a: &str, b: &str) -> bool {
    let grams = |text: &str| -> BTreeSet<(char, char)> {
        let chars: Vec<char> = text
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        chars.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (a, b) = (grams(a), grams(b));
    let both = a.intersection(&b).count();
    both > 0 && both as f64 / (a.len() + b.len() - both) as f64 >= SIMILAR
}

type Stop = (&'static str, String, Option<i64>);

/// 끊긴 레저의 멈춤. 관찰·넘기기뿐 아니라 검사와 판정 기록도 이 레저를 믿고 하지 않는다.
fn tampered(ledger: &Ledger) -> Option<Stop> {
    let at = ledger.broken.as_ref()?;
    Some((
        "tampered",
        format!(
            "RSI 레저의 해시 사슬이 {at}에서 끊겼습니다(`fullops rsi` 밖에서 고친 흔적). 사람이 레저를 확인한 뒤 터미널에서 직접 `fullops rsi resume`으로 풉니다."
        ),
        None,
    ))
}

/// 브레이크. 멈추면 (이유 코드, 글, 다시 볼 시각).
fn gate(cfg: &RsiConfig, ledger: &Ledger, now: i64) -> Result<(), Stop> {
    if !cfg.enabled {
        return Err((
            "disabled",
            "RSI 모드가 꺼져 있습니다(`fullops.toml`의 `[rsi] enabled = true`로 켭니다).".into(),
            None,
        ));
    }
    if let Some(stop) = tampered(ledger) {
        return Err(stop);
    }
    if let Some(until) = ledger.paused_until.filter(|u| *u > now) {
        let left = (until - now + 59) / 60;
        return Err((
            "paused",
            format!("사용 한도 대기 중입니다. {left}분 뒤(유닉스 초 {until}) 다시 봅니다."),
            Some(until),
        ));
    }
    let streak = ledger.streak();
    if streak >= cfg.max_consecutive_failures {
        return Err((
            "failures",
            format!(
                "RSI 과제가 {streak}번 연속 실패했습니다(상한 {}). 사람이 레저를 보고 터미널에서 직접 `fullops rsi resume`으로 풉니다.",
                cfg.max_consecutive_failures
            ),
            None,
        ));
    }
    if ledger.cycles_since(today(now)) >= cfg.max_cycles_per_day {
        return Err((
            "daily_cycles",
            format!(
                "오늘(UTC) 회차 상한 {}에 닿았습니다.",
                cfg.max_cycles_per_day
            ),
            Some(today(now) + DAY),
        ));
    }
    Ok(())
}

// ---- 관찰: 실패를 신호(군집)로 묶어 센다 ----

/// 신호 하나의 이름표. `min`은 후보로 내는 창 안 최소 사건 수다.
struct Meta {
    min: u32,
    label: String,
}

#[derive(Default)]
struct Signals {
    /// (신호, 시각)
    events: Vec<(String, i64)>,
    meta: BTreeMap<String, Meta>,
    /// 배정 시각(비용 규칙의 과제당 배정 수).
    dispatches: Vec<(String, i64)>,
    /// 활동량(노출): 사용량 기록 줄과 배정의 시각. 판정은 사건 수를 이것으로 나눈 비율을 비교한다.
    activity: Vec<i64>,
    /// 사용량 기록에서 pass·unknown 밖의 판정이 한 번이라도 난 규칙.
    fired: BTreeSet<String>,
    usage_days: usize,
    /// 가장 오래된 사용량 파일이 `PRUNE_AFTER`보다 오래됐다.
    usage_old: bool,
    notes: Vec<String>,
    /// 사유가 적힌 CLI 오류 사건: (신호, 사유, 시각). 후보는 이것만 센다(사유 없는 옛 줄은 원인을 짚을 수 없다).
    reasons: Vec<(String, String, i64)>,
}

impl Signals {
    fn push(&mut self, signal: String, t: i64, min: u32, label: impl FnOnce() -> String) {
        self.meta.entry(signal.clone()).or_insert_with(|| Meta {
            min,
            label: label(),
        });
        self.events.push((signal, t));
    }

    fn count(&self, signal: &str, from: i64, to: i64) -> u32 {
        self.events
            .iter()
            .filter(|(s, t)| s == signal && (from..to).contains(t))
            .count() as u32
    }

    /// 신호와 사유별 하위 신호(`<신호>:<사유>`)를 함께 센다. 사유가 붙기 전에 연 과제(`refuse:lint`)를 병합 뒤 줄과 이어 판정한다.
    fn count_family(&self, signal: &str, from: i64, to: i64) -> u32 {
        self.events
            .iter()
            .filter(|(s, t)| {
                (from..to).contains(t)
                    && s.strip_prefix(signal)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
            })
            .count() as u32
    }

    fn exposure(&self, from: i64, to: i64) -> u32 {
        self.activity
            .iter()
            .filter(|t| (from..to).contains(*t))
            .count() as u32
    }

    /// 창 안 과제당 배정 수. 배정이 없으면 `None`.
    fn cost(&self, from: i64, to: i64) -> Option<f64> {
        let inside: Vec<&String> = self
            .dispatches
            .iter()
            .filter(|(_, t)| (from..to).contains(t))
            .map(|(k, _)| k)
            .collect();
        let keys: BTreeSet<&&String> = inside.iter().collect();
        (!keys.is_empty()).then(|| inside.len() as f64 / keys.len() as f64)
    }
}

fn from_state(state: &State, now: i64, s: &mut Signals) {
    for d in state.dispatches.iter().filter(|d| d.counts()) {
        s.dispatches.push((d.key.to_string(), d.started_at));
        s.activity.push(d.started_at);
        // 외부 요인은 하네스 결함이 아니다(신호로 내지 않는다)
        if let Some(reason) = d.reason.filter(|r| !EXTERNAL_REASONS.contains(&r.as_str())) {
            s.push(format!("reassign:{reason}"), d.started_at, 2, || {
                format!("재배정 원인 `{reason}`")
            });
        }
        if d.purpose == Purpose::Fix {
            let role = d.role.clone();
            s.push(format!("rework:{role}"), d.started_at, 2, || {
                format!("{role} 역할의 수정 배정(리뷰·lint 재작업)")
            });
        }
    }
    for c in state.completions.iter().filter(|c| !c.direct) {
        let role = c.role.as_ref().map_or("-".to_string(), |r| r.to_string());
        if c.outcome == WorkOutcome::Failed {
            s.push(format!("failed:{role}"), c.received_at, 2, || {
                format!("{role} 역할의 실패 보고")
            });
        }
        let waited = c.landed_at.unwrap_or(now) - c.received_at;
        if c.outcome == WorkOutcome::Succeeded && c.hold.is_none() && waited > DAY {
            // 사건 시각은 기다림이 하루를 넘은 때다(방치된 보고가 매번 지금의 사건이 되지 않게)
            s.push("merge-wait".into(), c.received_at + DAY, 2, || {
                "완료 보고 뒤 병합까지 하루 넘게 기다린 보고".into()
            });
        }
    }
}

/// `state.json`과, 병합돼 `archive.jsonl`로 옮겨진 과제. `merge`는 병합한 과제의 완료 보고와 배정을 archive로 옮기므로
/// 그 완료 보고를 되살려 붙인다(읽기만 하는 사본이다. 다시 쓰지 않는다). 판정과 진행 중 상한은 이것으로 병합을 안다.
fn read_records(repo: &Repo) -> (State, Vec<ArchivedTask>) {
    let mut state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let lines = fullops_store::read_archive(repo).yes().unwrap_or_default();
    let tasks: Vec<ArchivedTask> = lines
        .into_iter()
        .filter_map(|l| match l {
            ArchiveLine::Task(t) => Some(t),
            ArchiveLine::Decision { .. } => None,
        })
        .collect();
    for t in &tasks {
        let Ok(id) = MessageId::new(format!("archive:{}", t.key)) else {
            continue;
        };
        state.completions.push(Completion {
            id,
            dispatch: None,
            key: Some(t.key.clone()),
            role: t.role.clone(),
            branch: None,
            sha: t.sha.clone(),
            sha_source: None,
            direct: t.direct,
            outcome: WorkOutcome::Succeeded,
            received_at: t.received_at,
            hold: None,
            released_hold: None,
            landed_at: t.landed_at,
            drift: None,
            extra: Default::default(),
        });
    }
    (state, tasks)
}

/// 병합된 과제의 배정과 실패 보고: 활동량, 과제당 배정 수, 재배정 원인, 수정 배정, 실패.
fn from_archive(tasks: &[ArchivedTask], s: &mut Signals) {
    for t in tasks {
        let role = t.role.as_ref().map_or("-".to_string(), |r| r.to_string());
        for at in &t.failed {
            s.push(format!("failed:{role}"), *at, 2, || {
                format!("{role} 역할의 실패 보고")
            });
        }
        for d in t.dispatches.iter().filter(|d| !d.sub) {
            s.dispatches.push((t.key.to_string(), d.started_at));
            s.activity.push(d.started_at);
            if let Some(reason) = d.reason.filter(|r| !EXTERNAL_REASONS.contains(&r.as_str())) {
                s.push(format!("reassign:{reason}"), d.started_at, 2, || {
                    format!("재배정 원인 `{reason}`")
                });
            }
            if d.purpose == Purpose::Fix {
                s.push(format!("rework:{role}"), d.started_at, 2, || {
                    format!("{role} 역할의 수정 배정(리뷰·lint 재작업)")
                });
            }
        }
    }
}

fn from_usage(repo: &Repo, now: i64, s: &mut Signals) {
    let Ok(entries) = std::fs::read_dir(repo.shared().join("usage")) else {
        s.notes
            .push("사용량 기록이 없습니다(규칙·명령·lint 신호를 건너뜁니다).".into());
        return;
    };
    let from = super::date_of(now - READ_BACK);
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    s.usage_days = files.len();
    let old = super::date_of(now - PRUNE_AFTER);
    s.usage_old = files.iter().any(|p| {
        p.file_stem()
            .is_some_and(|n| n.to_string_lossy().as_ref() <= old.as_str())
    });
    files.retain(|p| {
        p.file_stem()
            .is_some_and(|n| n.to_string_lossy().as_ref() >= from.as_str())
    });
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let t = v["t"].as_i64().unwrap_or(0);
            s.activity.push(t);
            for rule in v["rules"].as_array().into_iter().flatten() {
                let Some((id, verdict)) = rule.as_str().and_then(|r| r.split_once(':')) else {
                    continue;
                };
                if !matches!(verdict, "pass" | "unknown") {
                    s.fired.insert(id.to_string());
                }
                if matches!(verdict, "deny" | "block") {
                    s.push(format!("friction:{id}"), t, 5, || {
                        format!("hook 규칙 {id}의 거부·차단(지침·스킬 문구가 흐린지)")
                    });
                }
            }
            // 종료 4(바깥 도구 실패)는 외부 요인이라 세지 않는다
            if let Some(cmd) = v["cli"].as_str() {
                match v["exit"].as_u64() {
                    // 인자 없이 부른 사용법 보기는 마찰이 아니다
                    Some(1) if v["reason"] == "usage_bare" => {}
                    Some(1) => {
                        s.push(format!("cli:{cmd}"), t, 3, || {
                            format!("`fullops {cmd}`의 오류 종료")
                        });
                        if let Some(why) = v["reason"].as_str() {
                            s.reasons.push((format!("cli:{cmd}"), why.to_string(), t));
                        }
                    }
                    // 사유가 있으면 사유별로 나눈다. 사유가 없는 옛 줄은 `refuse:<명령>`으로 센다
                    Some(2) if designed_stop(cmd, v["sub"].as_str(), v["reason"].as_str()) => {}
                    Some(2) => match v["reason"].as_str() {
                        Some(why) => {
                            let signal = format!("refuse:{cmd}:{why}");
                            // 하위 갈래·위치 인자 수가 적힌 줄은 제목에 갈래별 건수로 붙인다
                            if let Some(args) = v["args"].as_u64() {
                                let case = v["case"].as_str().unwrap_or("-");
                                s.reasons
                                    .push((signal.clone(), format!("{case}/인자{args}"), t));
                            }
                            s.push(signal, t, 5, || {
                                format!("`fullops {cmd}`의 거절(종료 2, 사유 {why})")
                            })
                        }
                        None => s.push(format!("refuse:{cmd}"), t, 5, || {
                            format!("`fullops {cmd}`의 거절(종료 2)")
                        }),
                    },
                    _ => {}
                }
            }
            if v["passed"] == json!(false) {
                // 실패를 만든 ERROR 코드만 센다. `errors`가 없는 옛 줄은 함께 찍힌 코드를 모두 센다
                let failing = v["errors"].as_object().or_else(|| v["lint"].as_object());
                for code in failing.into_iter().flat_map(|m| m.keys()) {
                    s.push(format!("lint:{code}"), t, 2, || format!("lint {code} 실패"));
                }
            }
        }
    }
}

fn review_result(repo: &Repo, key: &str, sha: &str) -> Option<ReviewResult> {
    let head = sha.get(..12)?;
    let path = repo
        .root
        .join(fullops_core::layout::review_dir(key, head))
        .join("result.json");
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// `.fullops/tasks/*/reviews/*/result.json`의 미해결 critical·high 지적을 최상위 폴더별로 센다. 시각은 파일 수정 시각이다.
/// 같은 과제의 뒤 리뷰(head가 이 리뷰 head의 후손)로 대체된 리뷰는 세지 않는다.
fn from_reviews(repo: &Repo, s: &mut Signals) {
    let tasks = repo.root.join(".fullops").join("tasks");
    let Ok(keys) = std::fs::read_dir(tasks) else {
        return;
    };
    let git = GitCli::cli(repo.root.clone());
    for key in keys.filter_map(Result::ok) {
        let Ok(heads) = std::fs::read_dir(key.path().join("reviews")) else {
            continue;
        };
        let mut reviews = Vec::new();
        for head in heads.filter_map(Result::ok) {
            let path = head.path().join("result.json");
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(result) = serde_json::from_str::<ReviewResult>(&text) else {
                continue;
            };
            let t = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            reviews.push((result, t));
        }
        // 조상 관계를 모르면(git 실패) 대체되지 않은 것으로 보고 센다
        let older = |a: &str, b: &str| git.is_ancestor(a, b).yes() == Some(true);
        for (result, t) in current_reviews(reviews, older) {
            for f in &result.findings {
                if f.resolved || !matches!(f.severity.as_str(), "critical" | "high") {
                    continue;
                }
                let top = f.path.split('/').next().unwrap_or("").to_string();
                s.push(format!("review:{top}"), t, 2, || {
                    format!("`{top}/`의 미해결 critical·high 리뷰 지적")
                });
            }
        }
    }
}

/// 한 과제의 리뷰 가운데 뒤 리뷰로 대체되지 않은 것. `older(a, b)`는 커밋 a가 b의 조상인가다.
fn current_reviews(
    reviews: Vec<(ReviewResult, i64)>,
    older: impl Fn(&str, &str) -> bool,
) -> Vec<(ReviewResult, i64)> {
    let heads: Vec<String> = reviews.iter().map(|(r, _)| r.head.clone()).collect();
    reviews
        .into_iter()
        .filter(|(r, _)| !heads.iter().any(|h| *h != r.head && older(&r.head, h)))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Candidate {
    signal: String,
    kind: &'static str,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
}

/// 열린 GitHub 이슈(원격이 있고 `gh`가 있을 때만). 실패는 알림 한 줄로 넘긴다.
fn issues(repo: &Repo, remote: bool, notes: &mut Vec<String>) -> Vec<Candidate> {
    if !remote || std::env::var_os("FULLOPS_OFFLINE").is_some() {
        return Vec::new();
    }
    let Some(gh) = fullops_ext::proc::find_program("gh") else {
        notes.push("`gh`가 없어 GitHub 이슈를 건너뜁니다.".into());
        return Vec::new();
    };
    let argv: Vec<String> = [
        gh.to_string_lossy().as_ref(),
        "issue",
        "list",
        "--state",
        "open",
        "--limit",
        "10",
        "--json",
        "number,title,labels",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(20), &[], None);
    let Some(list) = out
        .ok()
        .then(|| serde_json::from_slice::<Vec<Value>>(&out.stdout).ok())
        .flatten()
    else {
        notes.push("GitHub 이슈를 읽지 못했습니다(`gh issue list` 실패).".into());
        return Vec::new();
    };
    list.iter()
        .filter_map(|i| {
            let number = i["number"].as_u64()?;
            let bug = i["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|l| l["name"].as_str().is_some_and(|n| n.contains("bug")));
            Some(Candidate {
                signal: format!("issue:{number}"),
                kind: if bug { "improve" } else { "feature" },
                title: format!("열린 이슈 #{number}: {}", i["title"].as_str().unwrap_or("")),
                count: None,
            })
        })
        .collect()
}

/// 프루닝 후보: 사용량 기록 동안 한 번도 걸리지 않은 hook 규칙, 효과가 없거나 나빠진 RSI 변경. 삭제·되돌림은 사람 승인이다.
fn prunes(s: &Signals, ledger: &Ledger) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = ledger
        .items
        .iter()
        .filter(|i| matches!(i.status.as_str(), "no_effect" | "regressed"))
        .map(|i| Candidate {
            signal: format!("revert:{}", i.id),
            kind: "prune",
            title: format!("{}({})가 {}였다. 되돌릴지", i.id, i.title, i.status),
            count: None,
        })
        .collect();
    if s.usage_old {
        out.extend(
            RULES
                .iter()
                .filter(|r| r.strength != Strength::Effect && !s.fired.contains(r.id))
                .map(|r| Candidate {
                    signal: format!("prune:rule:{}", r.id),
                    kind: "prune",
                    title: format!(
                        "hook 규칙 {}가 사용량 기록 {}일 동안 한 번도 걸리지 않음(지우거나 합칠지)",
                        r.id, s.usage_days
                    ),
                    count: None,
                }),
        );
    }
    out
}

fn area(signal: &str) -> &str {
    signal.split(':').next().unwrap_or(signal)
}

/// 창 안 사건 수가 바닥을 넘은 신호와 이슈·프루닝 후보를 합친다. 레저가 잡고 있는 신호는 뺀다.
/// 실패가 쌓인 구성요소는 뒤로 미루고, 정체면 아직 건드리지 않은 구성요소만 낸다(그런 후보가 있을 때).
fn candidates(s: &Signals, extra: Vec<Candidate>, ledger: &Ledger, now: i64) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = s
        .meta
        .iter()
        .filter_map(|(signal, meta)| {
            // dropped로 닫은 신호는 닫은 뒤의 사건만 센다(같은 판단을 회차마다 되풀이하지 않게)
            let dropped = ledger
                .items
                .iter()
                .filter(|i| i.status == "dropped" && i.signal.as_deref() == Some(signal.as_str()))
                .filter_map(|i| i.closed_at)
                .max();
            let from = dropped.map_or(now - WINDOW, |t| (t + 1).max(now - WINDOW));
            // 사유 없는 거절(`refuse:<명령>`)은 원인을 짚을 수 없어 후보로 내지 않는다
            if signal.starts_with("refuse:") && signal.matches(':').count() == 1 {
                return None;
            }
            let (n, why) = if signal.starts_with("cli:") {
                // CLI 오류는 사유가 적힌 사건만 세고 제목에 사유별 건수를 붙인다
                let mut by = BTreeMap::<&str, u32>::new();
                for (_, reason, _) in s
                    .reasons
                    .iter()
                    .filter(|(sg, _, t)| sg == signal && (from..now + 1).contains(t))
                {
                    *by.entry(reason.as_str()).or_default() += 1;
                }
                let parts: Vec<String> = by.iter().map(|(r, c)| format!("{r} {c}")).collect();
                (by.values().sum(), format!(" (사유: {})", parts.join(", ")))
            } else {
                let n = s.count(signal, from, now + 1);
                let mut by = BTreeMap::<&str, u32>::new();
                for (_, case, _) in s
                    .reasons
                    .iter()
                    .filter(|(sg, _, t)| sg == signal && (from..now + 1).contains(t))
                {
                    *by.entry(case.as_str()).or_default() += 1;
                }
                let parts: Vec<String> = by.iter().map(|(r, c)| format!("{r} {c}")).collect();
                let why = match parts.is_empty() {
                    true => String::new(),
                    false => format!(" (갈래: {})", parts.join(", ")),
                };
                (n, why)
            };
            (n >= meta.min).then(|| Candidate {
                signal: signal.clone(),
                kind: "improve",
                title: format!("{} 최근 14일 {n}회{why}", meta.label),
                count: Some(n),
            })
        })
        // 사건 수가 없는 후보(이슈·정리)는 dropped로 닫았으면 다시 내지 않는다
        .chain(extra.into_iter().filter(|c| {
            !ledger
                .items
                .iter()
                .any(|i| i.status == "dropped" && i.signal.as_deref() == Some(c.signal.as_str()))
        }))
        .filter(|c| {
            !ledger.items.iter().any(|i| {
                i.signal.as_deref() == Some(c.signal.as_str())
                    && HOLDS_SIGNAL.contains(&i.status.as_str())
            })
        })
        .collect();
    let in_area = |c: &Candidate, i: &Item| {
        i.component == area(&c.signal) || i.signal.as_deref().map(area) == Some(area(&c.signal))
    };
    let penalty = |c: &Candidate| {
        ledger
            .items
            .iter()
            .filter(|i| {
                in_area(c, i) && i.status != "adopted" && CLOSED.contains(&i.status.as_str())
            })
            .count()
    };
    let tried = |c: &Candidate| ledger.items.iter().any(|i| in_area(c, i));
    if ledger.stalled() && out.iter().any(|c| !tried(c)) {
        out.retain(|c| !tried(c));
    }
    out.sort_by_key(|c| {
        (
            penalty(c),
            KINDS.iter().position(|k| *k == c.kind),
            std::cmp::Reverse(c.count),
        )
    });
    let mut prunes = 0;
    out.retain(|c| {
        c.kind != "prune" || {
            prunes += 1;
            prunes <= PRUNE_SHOW
        }
    });
    out.truncate(SHOW);
    out
}

/// 사건으로 세는 신호의 영역.
const COUNTED: &[&str] = &[
    "reassign",
    "rework",
    "failed",
    "merge-wait",
    "friction",
    "cli",
    "refuse",
    "lint",
    "review",
];

/// 병합된 RSI 변경의 판정 값.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Judge {
    verdict: &'static str,
    /// '뒤' 창과 판정 대기가 시작하는 시각: 릴리스 기록이 있으면 그 시각, 없으면 병합 시각.
    #[serde(skip_serializing_if = "Option::is_none")]
    since: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<u32>,
    /// 기준 창의 활동량당 비율로 본 병합 뒤 기대 사건 수.
    #[serde(skip_serializing_if = "Option::is_none")]
    expected: Option<f64>,
    /// 노이즈 바닥 δ(2σ).
    #[serde(skip_serializing_if = "Option::is_none")]
    delta: Option<f64>,
    /// ΔS: 기대 대비 줄어든 비율.
    #[serde(skip_serializing_if = "Option::is_none")]
    ds: Option<f64>,
    /// ΔC: 과제당 배정 수의 변화율.
    #[serde(skip_serializing_if = "Option::is_none")]
    dc: Option<f64>,
}

fn manual() -> Judge {
    Judge {
        verdict: "manual",
        since: None,
        before: None,
        after: None,
        expected: None,
        delta: None,
        ds: None,
        dc: None,
    }
}

/// 넘기기 전 28일의 활동량당 사건 비율로 병합 뒤 기대 사건 수 E를 잡고, 실제 수 A가 노이즈 바닥 δ 넘게 줄었고 비용 규칙을 지킬 때만 `improved`다.
/// δ = 2·√(max(E·D, 1)·(1 + r)). r은 병합 뒤 활동량 ÷ 기준 활동량, D는 기준 창 일별 사건 수의 과분산(피어슨, 1 이상)이다.
/// (1 + r)은 E도 기준 창에서 추정한 값이라 붙는 분산이다(RRSI calibrate의 두 평가 차이 √2와 같은 항). 반복 실행 없이 기록으로 잰다.
fn verdict(s: &Signals, item: &Item, landed: i64, now: i64) -> Judge {
    let Some(signal) = item
        .signal
        .as_deref()
        .filter(|sg| COUNTED.contains(&area(sg)))
    else {
        return manual();
    };
    let start = item.started_at.map_or(landed, |t| t.min(landed));
    let from = start - BASELINE;
    // 릴리스를 적은 과제는 그때부터 효과가 세션에 닿는다. 병합과 릴리스 사이는 어느 창에도 넣지 않는다
    let landed = item.released_at.map_or(landed, |r| r.max(landed));
    let before = s.count_family(signal, from, start);
    let after = s.count_family(signal, landed, now + 1);
    let (base, post) = (s.exposure(from, start), s.exposure(landed, now + 1));
    let ratio = match base {
        0 => 0.0,
        _ => f64::from(post) / f64::from(base),
    };
    let expected = f64::from(before) * ratio;
    let rate = f64::from(before) / f64::from(base.max(1));
    // 활동이 있던 날만 본다(쉰 날은 사건도 없으므로 분산에 넣지 않는다)
    let days: Vec<f64> = (0..BASELINE / DAY)
        .map(|d| (from + d * DAY, from + (d + 1) * DAY))
        .filter(|(a, b)| s.exposure(*a, *b) > 0)
        .map(|(a, b)| {
            let mean = rate * f64::from(s.exposure(a, b));
            (f64::from(s.count_family(signal, a, b)) - mean).powi(2) / mean
        })
        .collect();
    let dispersion = match days.len() > 1 && rate > 0.0 {
        true => (days.iter().sum::<f64>() / (days.len() - 1) as f64).max(1.0),
        false => 1.0,
    };
    let delta = 2.0 * ((expected * dispersion).max(1.0) * (1.0 + ratio)).sqrt();
    let gap = expected - f64::from(after);
    let ds = (expected > 0.0).then(|| gap / expected);
    let dc = match (s.cost(from, start), s.cost(landed, now + 1)) {
        (Some(b), Some(a)) => Some((a - b) / b),
        _ => None,
    };
    let verdict = if now - landed < JUDGE_AFTER || base == 0 {
        "pending"
    } else if -gap > delta {
        "worse"
    } else if expected <= delta {
        // 0건이 되어도 바닥을 못 넘는 표본이다. 효과 없음으로 적지 않고 기다린다
        "pending"
    } else if gap > delta {
        if dc.unwrap_or(0.0) <= BETA0 + BETA1 * ds.unwrap_or(0.0) {
            "improved"
        } else {
            "costly"
        }
    } else {
        "within_noise"
    };
    Judge {
        verdict,
        since: Some(landed),
        before: Some(before),
        after: Some(after),
        expected: Some(expected),
        delta: Some(delta),
        ds,
        dc,
    }
}

// ---- 범위·누출·복잡도 검사 ----

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Check {
    sha: String,
    base: String,
    violations: Vec<String>,
    /// 규칙·지침 문서의 줄 순증(더한 줄 - 지운 줄).
    guide_net: i64,
    /// 이 SHA의 위반을 사람이 결정 카드로 승인했다.
    waived: bool,
    /// 앞 SHA의 면제를 이어 받았으면 원래 결정 ID와 원래(면제한) SHA.
    #[serde(skip_serializing_if = "Option::is_none")]
    carried: Option<Carried>,
}

impl Check {
    /// 병합·채택을 막는 위반 수.
    fn blocking(&self) -> usize {
        match self.waived {
            true => 0,
            false => self.violations.len(),
        }
    }

    /// 레저에 이 (SHA, 기준)의 `check` 줄이 이미 있다.
    fn recorded(&self, item: &Item) -> bool {
        item.checked.as_ref() == Some(&(self.sha.clone(), self.base.clone()))
    }
}

/// 결정에 답한 쪽: `--by`의 사람, 없으면 답이 들어온 길(`via`). 리뷰 면제 기록과 같은 규칙이다.
fn approver(d: &fullops_core::model::Decision) -> Option<String> {
    d.decided_by
        .clone()
        .filter(|by| !by.trim().is_empty())
        .or_else(|| d.via.map(|via| via.to_string()))
}

/// 기존 시험 파일에 새 최상위 항목(시험 함수·모듈)만 더했는가: 지운 줄이 없고, 더한 덩어리마다
/// 첫 줄이 들여쓰기 없이 닫는 괄호가 아닌 것으로 시작하며 괄호 짝이 맞는다. 기존 함수 본문에 넣은 줄은
/// 들여쓰기로 시작하므로 여기서 걸러져 계속 위반이다(단정을 약하게 만들 수 있다).
/// shortcut: `-U0` diff라 앞뒤 문맥 없이 더한 줄만 본다, 오판이 나오면 문맥 있는 diff로 함수 경계를 본다
fn adds_top_level_only(diff: &str, path: &str) -> bool {
    let (mut mine, mut hunks, mut cur) = (false, Vec::<Vec<&str>>::new(), None::<Vec<&str>>);
    for line in diff.lines() {
        if let Some(p) = line.strip_prefix("+++ ") {
            hunks.extend(cur.take());
            mine = p.strip_prefix("b/") == Some(path);
            continue;
        }
        if !mine || line.starts_with("--- ") {
            continue;
        }
        if line.starts_with("@@") {
            hunks.extend(cur.replace(Vec::new()));
        } else if line.starts_with('-') {
            return false;
        } else if let Some(added) = line.strip_prefix('+') {
            cur.get_or_insert_with(Vec::new).push(added);
        }
    }
    hunks.extend(cur);
    let whole = |lines: &Vec<&str>| {
        let first = lines.iter().find(|l| !l.trim().is_empty());
        let depth = |open: char, close: char| {
            lines.iter().flat_map(|l| l.chars()).fold(0i64, |d, c| {
                d + i64::from(c == open) - i64::from(c == close)
            })
        };
        first
            .is_some_and(|f| !f.starts_with(char::is_whitespace) && !f.starts_with(['}', ')', ']']))
            && depth('{', '}') == 0
            && depth('(', ')') == 0
            && depth('[', ']') == 0
    };
    !hunks.is_empty() && hunks.iter().all(whole)
}

/// 바뀐 경로와 지침에 더한 줄을 본다. `keys`는 레포가 아는 과제 키(한 사례에 맞춘 글을 가린다).
fn violations(
    changes: &[(char, String)],
    diff: &str,
    keys: &BTreeSet<String>,
) -> (Vec<String>, i64) {
    let own = |set: &[&str]| globs(&set.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let (protected, tests, guides) = (own(PROTECTED), own(TESTS), own(GUIDES));
    let mut out = Vec::new();
    for (status, path) in changes {
        if protected.is_match(path) {
            out.push(format!("보호 경로 변경: {path}(사람 승인 필요)"));
        } else if tests.is_match(path)
            && *status != 'A'
            && !(*status == 'M' && adds_top_level_only(diff, path))
        {
            out.push(format!(
                "기존 시험 변경({status}): {path}(시험은 더하기만 한다)"
            ));
        }
    }
    // 이슈·PR 번호(`이슈 #N`, `issues/N`, 맨 `#N`), 12자 넘는 커밋 SHA, Orca 실행 ID
    let issue = fancy_regex::Regex::new(
        r"(?i)(이슈|\b(issues?|pr|pull))\s*[#/]\s*\d+|(?<![\w&#(/])#\d+\b(?![0-9a-f])|\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{12,40}\b|\b(task|ctx|req)_[0-9a-f]{8,}\b",
    )
    .expect("정규식");
    let test_mark =
        fancy_regex::Regex::new(r"#\[(cfg\(|\w+::)?test|\bdef test_|@Test\b").expect("정규식");
    let (mut net, mut file) = (0i64, None::<String>);
    // 파일별로 지운 시험 표지 - 더한 시험 표지(소스 안 인라인 시험)
    let mut tests_cut: BTreeMap<String, i64> = BTreeMap::new();
    // shortcut: 본문 줄이 `+++ `로 시작하면 머리로 읽는다. 지침 문서에는 거의 없어서 그대로 둔다
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_string);
            continue;
        }
        if line.starts_with("--- ") {
            continue;
        }
        let Some(path) = file.as_deref() else {
            continue;
        };
        let sign = match line.chars().next() {
            Some('-') => 1,
            Some('+') => -1,
            _ => continue,
        };
        if test_mark.is_match(line).unwrap_or(false) {
            *tests_cut.entry(path.to_string()).or_default() += sign;
        }
        if !guides.is_match(path) {
            continue;
        }
        net -= sign;
        if let Some(added) = line.strip_prefix('+') {
            // 문장 끝의 마침표는 낱말에서 뗀다(`KL-12.`)
            let words: BTreeSet<&str> = added
                .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map(|w| w.trim_matches('.'))
                .collect();
            if let Some(key) = keys.iter().find(|k| words.contains(k.as_str())) {
                out.push(format!(
                    "누출: {path}에 과제 키 {key}(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
            if issue.is_match(added).unwrap_or(false) {
                out.push(format!(
                    "누출: {path}에 이슈·PR 번호나 커밋·실행 ID(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
        }
    }
    for (path, _) in tests_cut.iter().filter(|(_, cut)| **cut > 0) {
        out.push(format!(
            "기존 시험 삭제: {path}의 시험 표지가 줄었다(시험은 더하기만 한다)"
        ));
    }
    if net > 0 {
        out.push(format!(
            "복잡도: 규칙·지침 {net}줄 순증(같은 양을 정리해야 채택한다)"
        ));
    }
    (out, net)
}

/// 성공했고 닫히지 않은 완료 보고가 있는가.
fn reported(state: &State, id: &str) -> bool {
    state.completions.iter().any(|c| {
        c.key.as_ref().is_some_and(|k| k.as_str() == id)
            && c.outcome == WorkOutcome::Succeeded
            && !c.extra.contains_key("closed")
    })
}

/// 판정에 쓰는 `rsi land --sha`의 기록. 그 뒤에 완료 보고가 생겼으면 보고가 정본이다(`land`는 보고가 있으면 적지 않는다).
fn ungated<'a>(item: &'a Item, state: &State) -> Option<&'a Landed> {
    item.landed.as_ref().filter(|_| !reported(state, &item.id))
}

/// 그 과제의 범위 검사: 완료 보고가 있으면 그 보고, 없으면 `rsi land --sha`로 적은 병합을 본다.
/// 적은 뒤에 보고가 생겼으면 적은 병합의 위반도 따로 이어 낸다(뒤의 보고로 덮이지 않고, 사람이 함께 보고 면제한다).
fn check(
    repo: &Repo,
    config: &Config,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
) -> Option<Check> {
    if let Some(l) = ungated(item, state) {
        return check_range(repo, state, plan_keys, item, &l.base, &l.sha)
            .map(|c| carry_waiver(repo, item, c));
    }
    let mut c = check_report(repo, config, state, plan_keys, item)?;
    if let Some(l) = &item.landed {
        let past = check_range(repo, state, plan_keys, item, &l.base, &l.sha)?;
        let approved = |v: &String| item.waiver.as_ref().is_some_and(|(_, w)| w.contains(v));
        for v in past.violations {
            let v = format!("앞서 적은 병합 {}: {v}", &l.sha[..l.sha.len().min(12)]);
            c.waived &= approved(&v);
            c.violations.push(v);
        }
    }
    Some(c)
}

/// 그 과제의 가장 최근 완료 보고 SHA를 기준과 비교한다. 병합 뒤에는 리뷰 기록의 base, 없으면 `merge`가 레저에 적은 기준으로 본다. 못 보면 `None`.
fn check_report(
    repo: &Repo,
    config: &Config,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
) -> Option<Check> {
    let id = item.id.as_str();
    let c = state
        .completions
        .iter()
        .filter(|c| c.key.as_ref().is_some_and(|k| k.as_str() == id) && c.sha.is_some())
        .max_by_key(|c| c.received_at)?;
    let sha = c.sha.as_ref()?.as_str().to_string();
    if c.direct {
        return direct_check(repo, state, plan_keys, item, c, &sha)
            .map(|c| carry_waiver(repo, item, c));
    }
    let base = match c.landed_at {
        Some(_) => review_result(repo, id, &sha).map(|r| r.base).or_else(|| {
            let (seen, base) = item.checked.as_ref()?;
            (*seen == sha).then(|| base.clone())
        })?,
        None => fork_point(repo, config, item, &sha)?,
    };
    check_range(repo, state, plan_keys, item, &base, &sha).map(|c| carry_waiver(repo, item, c))
}

/// 병합 전 과제의 비교 기준. 로컬 기본 브랜치가 원격보다 뒤처졌으면(`base_ref`) 원격 줄기를 따라 기준을 앞으로 옮긴다:
/// 로컬에 아직 없는 남의 병합을 이 과제의 변경으로 세지 않는다. 원격 ref가 없거나 로컬이 앞섰거나 갈라졌으면 로컬과의 갈림점이다.
/// 과제를 시작한 뒤의 커밋이나 과제 키가 있는 커밋은 이 과제의 것일 수 있어 건너뛰지 않는다(일부만 먼저 병합된 과제의 위반을 놓치지 않는다).
/// 시작하지 않은 과제와 줄기에서 자리를 찾지 못한 것도 로컬과의 갈림점으로 본다.
fn fork_point(repo: &Repo, config: &Config, item: &Item, sha: &str) -> Option<String> {
    let git = GitCli::cli(repo.root.clone());
    let fork = |target: &str| Some(git.merge_base(sha, target).yes()?.to_string());
    let local_ref = format!("refs/heads/{}", config.base);
    let local = fork(&local_ref)?;
    let target = base_ref(repo, config);
    let ahead = || {
        let started = item.started_at.filter(|_| target != local_ref)?;
        let (remote, commits) = (fork(&target)?, trunk(repo, &target)?);
        let at = |sha: &str| commits.iter().position(|c| c.sha == sha);
        let skipped = commits.get(at(&remote)?..at(&local)?)?;
        let own = skipped
            .iter()
            .rposition(|c| c.time >= started || c.titled(&item.id));
        let base = skipped.get(own.map_or(0, |i| i + 1))?;
        (base.sha != sha).then(|| base.sha.clone())
    };
    Some(ahead().unwrap_or(local))
}

/// dev 직접 작업의 범위 검사. 완료 SHA가 기본 브랜치 위에 있어 merge-base는 SHA 자신이고 범위가 빈다.
/// 그 과제 첫 차수 지시서(`done`이 완료 SHA에 함께 커밋한 기록)의 `base`(`task new` 때의 기본 브랜치 끝)부터 완료 SHA까지,
/// 이 브랜치에 직접 올린 커밋(첫 부모 줄기의 병합 아닌 커밋)만 본다: 당겨 온 병합(다른 PR)은 이 과제의 변경이 아니다. 못 읽으면 검사하지 못한 것이다.
/// shortcut: 그 사이 직접 올린 다른 과제의 커밋은 함께 세고 병합 커밋 안에서만 바뀐 줄은 못 본다, 그런 오탐·누락이 실제로 보이면 과제의 커밋을 표시해 고른다
fn direct_check(
    repo: &Repo,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    c: &Completion,
    sha: &str,
) -> Option<Check> {
    let git = GitCli::cli(repo.root.clone());
    let log = fullops_core::layout::handover_log(c.key.as_ref()?, c.role.as_ref()?, 0);
    let text = git.show_blobs(&[(sha.to_string(), log)]).yes()?.pop()??;
    let (fm, _) = parse_front_matter(&String::from_utf8_lossy(&text)).ok()?;
    // 레포의 글에서 온 값이다: 커밋 ID 꼴만 git에 넘긴다
    let base = fm
        .get("base")
        .filter(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_hexdigit()))?;
    let commits = first_parent(repo, &format!("{base}..{sha}"))?;
    let others = other_tasks(repo, &git, state, c.key.as_ref()?.as_str(), base, sha)?;
    let (mut changes, mut diff) = (Vec::<(char, String)>::new(), String::new());
    for commit in commits.iter().filter(|c| !others.contains(*c)) {
        let (now, text) = range_changes(&git, &format!("{commit}^"), commit)?;
        // 이 과제가 앞 커밋에서 더한 파일을 뒤 커밋이 고친 것은 더한 것이다(새 시험을 다듬은 것)
        let added: BTreeSet<String> = changes
            .iter()
            .filter(|(status, _)| *status == 'A')
            .map(|(_, path)| path.clone())
            .collect();
        changes.extend(now.into_iter().filter(|(_, path)| !added.contains(path)));
        diff.push_str(&text);
    }
    Some(inspect(state, plan_keys, item, base, sha, &changes, &diff))
}

/// `--first-parent --no-merges`로 본 범위의 커밋(오래된 것부터).
fn first_parent(repo: &Repo, range: &str) -> Option<Vec<String>> {
    let argv = [
        "git",
        "rev-list",
        "--first-parent",
        "--no-merges",
        "--reverse",
        range,
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    out.ok()
        .then(|| out.stdout_text().lines().map(str::to_string).collect())
}

/// 범위 안에 완료 기록 커밋(`fullops: 완료 기록 <KEY> (<역할>)`)이 있는 다른 과제의 커밋: 그 과제 지시서의 `base`부터 그 완료 기록까지다.
/// 커밋 제목만 믿지 않는다: 그 과제의 완료 기록(state)에 같은 키, 같은 SHA(또는 rebase된 같은 패치)가 있어야 뺀다(D017).
/// dev 직접 작업은 여러 과제를 한 브랜치에 잇달아 올리므로, 그 사이에 끼어든 다른 과제의 변경을 이 과제의 변경으로 세지 않는다.
/// shortcut: 완료 기록 커밋 제목과 지시서로만 가른다(완료 기록 없이 끼어든 커밋은 이 과제로 센다), 그런 누락이 보이면 커밋 제목의 과제 키로 더 가른다
fn other_tasks(
    repo: &Repo,
    git: &GitCli,
    state: &State,
    key: &str,
    base: &str,
    sha: &str,
) -> Option<BTreeSet<String>> {
    let argv = [
        "git",
        "log",
        "--first-parent",
        "--no-merges",
        "--format=%H%x09%s",
        &format!("{base}..{sha}"),
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    if !out.ok() {
        return None;
    }
    let mut others = BTreeSet::new();
    for line in out.stdout_text().lines() {
        let Some((commit, subject)) = line.split_once('\t') else {
            continue;
        };
        let Some((other, role)) = subject
            .strip_prefix("fullops: 완료 기록 ")
            .and_then(|rest| rest.split_once(" ("))
        else {
            continue;
        };
        let (Ok(other), Some(Ok(role))) = (
            TaskKey::new(other),
            role.strip_suffix(')').map(fullops_core::model::RoleId::new),
        ) else {
            continue;
        };
        // rebase로 SHA만 바뀐 기록도 받는다: 기록된 커밋과 같은 패치가 바로 이 커밋일 때다
        let same = |recorded: &str| {
            recorded == commit
                || (git.has_patch(commit, recorded).yes() == Some(true)
                    && git.has_patch(&format!("{commit}^"), recorded).yes() == Some(false))
        };
        let recorded = state.completions.iter().any(|c| {
            c.key.as_ref() == Some(&other) && c.sha.as_ref().is_some_and(|s| same(s.as_str()))
        });
        if other.as_str() == key || !recorded {
            continue;
        }
        let log = fullops_core::layout::handover_log(&other, &role, 0);
        let Some(Some(text)) = git
            .show_blobs(&[(commit.to_string(), log)])
            .yes()
            .and_then(|mut b| b.pop())
        else {
            continue;
        };
        let Ok((fm, _)) = parse_front_matter(&String::from_utf8_lossy(&text)) else {
            continue;
        };
        let Some(from) = fm
            .get("base")
            .filter(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_hexdigit()))
        else {
            continue;
        };
        others.extend(first_parent(repo, &format!("{from}..{commit}"))?);
    }
    Some(others)
}

/// 두 커밋 사이에 바뀐 경로와 `-U0` diff.
fn range_changes(git: &GitCli, base: &str, sha: &str) -> Option<(Vec<(char, String)>, String)> {
    let mut changes = Vec::new();
    for n in git.name_status(base, sha).yes()? {
        // 이름을 바꿔 보호 경로를 빠져나가지 못하게 옛 경로도 삭제로 본다
        changes.extend(n.old_path.map(|old| ('D', old)));
        changes.push((n.status, n.path));
    }
    Some((changes, git.diff_u0(base, sha).yes()?))
}

fn check_range(
    repo: &Repo,
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    base: &str,
    sha: &str,
) -> Option<Check> {
    let (changes, diff) = range_changes(&GitCli::cli(repo.root.clone()), base, sha)?;
    Some(inspect(state, plan_keys, item, base, sha, &changes, &diff))
}

fn inspect(
    state: &State,
    plan_keys: &BTreeSet<String>,
    item: &Item,
    base: &str,
    sha: &str,
    changes: &[(char, String)],
    diff: &str,
) -> Check {
    let mut keys: BTreeSet<String> = state.tasks.keys().map(TaskKey::to_string).collect();
    keys.extend(plan_keys.iter().cloned());
    keys.insert(item.id.clone());
    let (violations, guide_net) = violations(changes, diff, &keys);
    Check {
        sha: sha.to_string(),
        base: base.to_string(),
        violations,
        guide_net,
        waived: item.waived.as_deref() == Some(sha),
        carried: None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Carried {
    decision: String,
    sha: String,
}

/// 같은 과제의 앞 SHA에 내린 면제를 이 SHA가 이어 받는다: 위반이 모두 그때 면제한 것이고,
/// 위반에 나오는 경로가 면제한 SHA와 이 SHA 사이에 바뀌지 않았을 때다. 그 경로가 달라졌으면 다시 막는다.
fn carry_waiver(repo: &Repo, item: &Item, mut c: Check) -> Check {
    let (Some(from), Some((decision, waived))) = (item.waived.as_deref(), item.waiver.as_ref())
    else {
        return c;
    };
    if c.waived || c.violations.is_empty() || !c.violations.iter().all(|v| waived.contains(v)) {
        return c;
    }
    let Some(changed) = GitCli::cli(repo.root.clone())
        .name_status(from, &c.sha)
        .yes()
    else {
        return c;
    };
    let touched = changed
        .iter()
        .flat_map(|n| std::iter::once(&n.path).chain(n.old_path.as_ref()))
        .any(|path| c.violations.iter().any(|v| v.contains(path.as_str())));
    if !touched {
        c.waived = true;
        c.carried = Some(Carried {
            decision: decision.clone(),
            sha: from.to_string(),
        });
    }
    c
}

/// `merge`가 부른다. 레저의 RSI 과제는 범위 검사를 통과하거나 사람 승인(`rsi check --decision`)이 있어야 병합한다.
/// 레저에 없는 키는 그대로 지나간다. 검사하지 못하면 막는다.
/// 과제 선택 권한(`autonomy = agent`)이 켜져 있고 `key`가 레저의 RSI 과제인가. 병합 리뷰 판정의 `ask`를 사람 대신 리뷰 진행으로 돌린다.
pub(super) fn agent_task(ctx: &Ctx, key: &str) -> bool {
    let Ok(repo) = ctx.repo() else {
        return false;
    };
    let ledger = read_ledger(repo);
    ledger.broken.is_none()
        && ledger.item(key).is_some()
        && rsi_config(ctx)
            .is_ok_and(|cfg| autonomy_now(ctx, &cfg, &ledger).is_ok_and(|g| g.is_ok()))
}

/// 자동승인 모드(과제 선택 권한 `agent`)에서 lead가 아닌 세션이 lead 기록 명령(`what`)을 대신 해도 되는가.
/// lead 터미널이 닫혀 있어도 RSI 기록이 쌓이지 않게 한다. `key`가 있으면 레저의 RSI 과제여야 한다.
/// 되면 누가(호출자·세션) 어떤 근거로 했는지 레저에 `stand_in` 줄로 남긴다. 권한이 꺼져 있으면 지금처럼 lead 전용이다.
pub(super) fn stand_in(ctx: &Ctx, key: Option<&str>, what: &str) -> Result<bool, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let ledger = read_ledger(repo);
    let to = base_ref(repo, config);
    let granted = rsi_config(ctx).is_ok_and(|cfg| {
        may_stand_in(&cfg, &ledger, &config.base, key, |g| {
            key_touched(repo, &to, g)
        })
    });
    if !granted {
        return Ok(false);
    }
    let caller = ctx.caller()?;
    let who = match crate::cli::session_handle().or(caller.sid.map(|s| s.to_string())) {
        Some(session) => format!("{} {session}", caller.actor.label()),
        None => caller.actor.label(),
    };
    let _lock = lock(repo)?;
    append(
        repo,
        &Line {
            t: fullops_store::now(),
            ev: "stand_in".into(),
            id: key.map(str::to_string),
            note: Some(format!("{what}: {who} (근거: autonomy=agent)")),
            autonomy: Some("agent".into()),
            ..Line::default()
        },
    )?;
    Ok(true)
}

/// `stand_in`의 판단: 레저가 멀쩡하고, 키가 있으면 레저의 과제이고, 사람이 승인한 권한(`agent`)이 듣는다.
fn may_stand_in(
    cfg: &RsiConfig,
    ledger: &Ledger,
    base: &str,
    key: Option<&str>,
    touched: impl FnOnce(&Grant) -> Option<bool>,
) -> bool {
    ledger.broken.is_none()
        && key.is_none_or(|k| ledger.item(k).is_some())
        && autonomy(cfg, ledger, base, touched).is_ok()
}

pub(super) fn merge_gate(
    ctx: &Ctx,
    state: &State,
    key: &str,
    base: &str,
    sha: &str,
) -> Result<(), CliError> {
    let repo = ctx.repo()?;
    let human = |message: String| CliError::Human {
        decision: None,
        message,
    };
    let ledger = read_ledger(repo);
    // 고친 레저로는 어느 과제가 RSI 과제인지 믿을 수 없다(과제 줄을 지우면 이 검사를 건너뛴다)
    if let Some(at) = &ledger.broken {
        return Err(human(format!(
            "RSI 레저의 해시 사슬이 {at}에서 끊겼습니다(`fullops rsi` 밖에서 고친 흔적). 병합하지 않습니다. 사람이 레저를 확인한 뒤 터미널에서 직접 `fullops rsi resume`으로 풉니다."
        )));
    }
    let Some(item) = ledger.item(key).cloned() else {
        return Ok(());
    };
    let plan = fullops_store::read_plan(repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let plan_keys = plan.rows.iter().map(|r| r.key.to_string()).collect();
    let Some(c) = check_range(repo, state, &plan_keys, &item, base, sha) else {
        return Err(human(format!(
            "RSI 과제 {key}의 범위 검사를 하지 못했습니다(git diff 실패). 병합하지 않습니다."
        )));
    };
    // 막힌 병합을 다시 시도해도 같은 (SHA, 기준)의 줄을 또 쌓지 않는다
    if !c.recorded(&item) {
        let _lock = lock(repo)?;
        append(
            repo,
            &Line {
                t: fullops_store::now(),
                ev: "check".into(),
                id: Some(key.into()),
                metrics: Some(
                    json!({ "sha": c.sha, "base": c.base, "violations": c.violations, "waived": c.waived, "carried": c.carried }),
                ),
                ..Line::default()
            },
        )?;
    }
    if c.blocking() > 0 {
        return Err(human(format!(
            "RSI 과제 {key}의 범위 검사 위반 {}건:\n- {}\n수정 배정하거나, 결정 카드(`fullops decision add --key {key} --sha {sha} --question \"…\"`)로 사람 승인을 받은 뒤 `fullops rsi check {key} --decision <결정 ID>`로 면제를 적습니다.",
            c.violations.len(),
            c.violations.join("\n- ")
        )));
    }
    Ok(())
}

/// 시작한 RSI 과제의 자리(state.json에서 읽는다).
#[derive(Debug, Serialize)]
struct Track {
    id: String,
    title: String,
    hypothesis: String,
    done_when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    landed_at: Option<i64>,
    /// 완료 보고 없이 병합돼 리뷰·lint 게이트의 기록이 없다(`UNGATED`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ungated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    judge: Option<Judge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    check: Option<Check>,
    /// 이 과제가 잡고 있는 신호와 창 안 사건 수. 잡힌 신호는 후보에서 빠지므로 여기서 보인다.
    #[serde(skip_serializing_if = "Option::is_none")]
    signal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
}

/// 판정하고 고를 때 읽는 과제의 글.
fn told(hypothesis: &str, done_when: &str, note: Option<&str>) -> String {
    let note = note.map(|n| format!(" / 메모: {n}")).unwrap_or_default();
    format!("  가설: {hypothesis} / 완료 조건: {done_when}{note}")
}

/// 과제가 잡고 있는 신호의 창 안 사건 수를 줄 끝에 붙이는 글.
fn held(signal: Option<&str>, s: &Signals, now: i64) -> String {
    signal.map_or(String::new(), |sg| {
        let n = s.count(sg, now - WINDOW, now + 1);
        format!(" (신호 {sg} 최근 14일 {n}회)")
    })
}

/// 완료 보고가 기본 브랜치에 들어간 시각. dev 직접 작업은 `merge`를 거치지 않아 기록이 비므로,
/// 완료 SHA가 원격 기본 브랜치(없으면 로컬)의 조상이거나, push 전 rebase로 SHA가 바뀌었어도 같은 패치가 그 브랜치에 있으면
/// 들어간 것으로 보고 보고 시각을 쓴다.
/// shortcut: 직접 작업의 실제 병합 시각 대신 보고 시각을 쓴다(보통 몇 시간 안이다), 판정 창이 어긋나 보이면 병합 커밋 시각을 찾는다
fn landed_time(repo: &Repo, base: &str, c: &Completion) -> Option<i64> {
    // 보류 중이거나 병합하지 않고 닫은 보고(`completion close`)는 병합이 아니다
    if c.hold.is_some() || c.extra.contains_key("closed") {
        return None;
    }
    let in_base = |sha: &str| {
        let git = GitCli::cli(repo.root.clone());
        // 원격 기본 브랜치가 있으면 그것만 본다(push하지 않은 로컬 커밋은 아직 들어가지 않았다)
        let remote = format!("refs/remotes/origin/{base}");
        let target = match git.rev_parse(&remote).yes() {
            Some(_) => remote,
            None => format!("refs/heads/{base}"),
        };
        match (
            git.is_ancestor(sha, &target).yes(),
            git.has_patch(&target, sha).yes(),
        ) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        }
    };
    match (c.landed_at, c.sha.as_ref()) {
        // 통합 기록이 있어도 그 SHA가 기본 브랜치에 없으면(재오픈 전 보고를 닫은 것 등) 병합이 아니다. 확인하지 못하면 기록을 믿는다
        (Some(at), Some(sha)) => (in_base(sha.as_str()) != Some(false)).then_some(at),
        (Some(at), None) => Some(at),
        (None, Some(sha)) if c.direct => {
            (in_base(sha.as_str()) == Some(true)).then_some(c.received_at)
        }
        (None, _) => None,
    }
}

fn track(item: &Item, v: &Seen, now: i64) -> Track {
    let mine = |k: &Option<TaskKey>| k.as_ref().is_some_and(|k| k.as_str() == item.id);
    let completions: Vec<_> = v
        .state
        .completions
        .iter()
        .filter(|c| mine(&c.key))
        .collect();
    let landed = completions
        .iter()
        .filter_map(|c| landed_time(&v.repo, &v.config.base, c))
        .chain(ungated(item, &v.state).map(|l| l.at))
        .max();
    let failed = completions
        .iter()
        .max_by_key(|c| c.received_at)
        .is_some_and(|c| c.outcome == WorkOutcome::Failed);
    let row = v.rows.iter().find(|r| r.key.as_str() == item.id);
    let phase = match (landed, row) {
        (Some(_), _) => "landed".to_string(),
        (None, Some(r)) => r.lane.label().to_string(),
        (None, None) if failed => "failed".into(),
        (None, None) if v.state.tasks.keys().any(|k| k.as_str() == item.id) => "registered".into(),
        (None, None) => "unregistered".into(),
    };
    Track {
        id: item.id.clone(),
        title: item.title.clone(),
        hypothesis: item.hypothesis.clone(),
        done_when: item.done_when.clone(),
        note: item.note.clone(),
        phase,
        landed_at: landed,
        ungated: ungated(item, &v.state).is_some(),
        judge: landed.map(|t| verdict(&v.signals, item, t, now)),
        check: check(&v.repo, &v.config, &v.state, &v.plan_keys, item),
        signal: item.signal.clone(),
        count: item
            .signal
            .as_deref()
            .map(|sg| v.signals.count(sg, now - WINDOW, now + 1)),
    }
}

const NEEDS_WHY: &str = "과제 선택 권한이 켜져 있습니다. 여러 후보 가운데 이 과제를 고른 근거를 `--why \"…\"`로 적습니다(레저에 남아 사람이 나중에 봅니다).";

const NO_LEAD: &str = "lead 주소를 모릅니다(열린 lead Run이 없고 `[rsi] lead`도 없습니다). `fullops.toml`에 `[rsi] lead = \"<Orca 주소>\"`를 적어 커밋하거나, lead 세션에서 `handoff --self`로 돌립니다.";

/// 넘길 곳: lead 주소와, 넘길 수 있는지. 이 세션이 lead면 주소 없이도 `handoff --self`로 넘긴다.
fn destination(ctx: &Ctx, cfg: &RsiConfig) -> Result<(Option<String>, bool), CliError> {
    let state = fullops_store::read_state(ctx.repo()?)
        .yes()
        .unwrap_or_default();
    let lead = lead_address(&state, cfg);
    let reachable = lead.is_some() || ctx.caller().is_ok_and(|c| c.actor.is_lead());
    Ok((lead, reachable))
}

/// 할 일이 없는 회차: 넘길 곳이 없고 판정할 진행 중 과제도 없다. 회차로 적지 않고 세션도 띄우지 않는다.
fn idle(reachable: bool, ledger: &Ledger) -> bool {
    !reachable && !ledger.items.iter().any(|i| i.status == "started")
}

/// lead 세션의 Orca 주소: 열린 lead Run 가운데 가장 최근 것의 세션 핸들, 없으면 `[rsi] lead`의 고정 주소.
fn lead_address(state: &State, cfg: &RsiConfig) -> Option<String> {
    let handle = state
        .runs
        .iter()
        .filter(|r| r.owner == RunOwner::Lead && r.closed_at.is_none())
        .max_by_key(|r| r.opened_at)
        .and_then(|r| r.coordinator.clone())
        .or_else(|| cfg.lead.clone())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())?;
    Some(match handle.starts_with("term_") || handle.contains(':') {
        true => handle,
        false => format!("orca_session_id:{handle}"),
    })
}

/// 한 번 읽은 것.
struct Seen {
    repo: Repo,
    config: Config,
    state: State,
    rows: Vec<board::Row>,
    plan_keys: BTreeSet<String>,
    ledger: Ledger,
    signals: Signals,
}

fn see(ctx: &Ctx, now: i64) -> Result<Seen, CliError> {
    let (repo, config) = (ctx.repo()?.clone(), ctx.config()?.clone());
    let (state, archived) = read_records(&repo);
    let plan = fullops_store::read_plan(&repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let mut signals = Signals::default();
    from_state(&state, now, &mut signals);
    from_archive(&archived, &mut signals);
    from_usage(&repo, now, &mut signals);
    from_reviews(&repo, &mut signals);
    // 수락 여부는 보지 않는다(리뷰와 병합 대기를 가르지 않아도 된다)
    let rows = board::rows(&state, &plan, &|_| false);
    Ok(Seen {
        ledger: read_ledger(&repo),
        plan_keys: plan.rows.iter().map(|r| r.key.to_string()).collect(),
        repo,
        config,
        state,
        rows,
        signals,
    })
}

fn tracks(v: &Seen, now: i64) -> Vec<Track> {
    v.ledger
        .items
        .iter()
        .filter(|i| i.status == "started")
        .map(|i| track(i, v, now))
        .collect()
}

// ---- 드리밍: 레저와 교훈을 LLM 없이 정리할 재료 ----

/// 교훈의 근거로 쓸 수 없는 이유. 레저의 과제를 원본 기록(state.json, PLANS.md, 리뷰 기록, 커밋, 사건 신호)과 대조한다.
fn ungrounded(i: &Item, v: &Seen) -> Vec<String> {
    if !lesson_evidence(i) {
        return vec![format!("{}: 판정이 끝나지 않았다({})", i.id, i.status)];
    }
    let mut out = Vec::new();
    let metric = |k: &str| i.metrics.as_ref().map(|m| &m[k]);
    let verdict = metric("verdict").and_then(Value::as_str).unwrap_or("");
    let fits = match i.status.as_str() {
        "adopted" => matches!(verdict, "improved" | "manual"),
        "regressed" => verdict == "worse",
        "no_effect" => matches!(verdict, "within_noise" | "costly"),
        _ => i.note.is_some(),
    };
    if !fits {
        out.push(format!(
            "{}: 상태 {}를 받치는 판정 값이나 사유가 레저에 없다",
            i.id, i.status
        ));
    }
    if i.started_at.is_some() {
        let mine = |k: &TaskKey| k.as_str() == i.id;
        let commit = metric("commit").and_then(Value::as_str);
        let known = v.state.tasks.keys().any(mine)
            || v.state
                .completions
                .iter()
                .any(|c| c.key.as_ref().is_some_and(mine))
            || v.plan_keys.contains(&i.id)
            || v.repo.root.join(".fullops/tasks").join(&i.id).exists()
            || commit.is_some_and(|c| {
                GitCli::cli(v.repo.root.clone())
                    .rev_parse(c)
                    .yes()
                    .is_some()
            });
        if !known {
            out.push(format!(
                "{}: state.json·PLANS.md·리뷰 기록·커밋 어디에도 이 과제가 없다",
                i.id
            ));
        }
    }
    if let Some(signal) = i.signal.as_deref().filter(|s| COUNTED.contains(&area(s))) {
        let counted = metric("before").and_then(Value::as_u64).unwrap_or(0) > 0;
        if !counted && !v.signals.meta.contains_key(signal) {
            out.push(format!(
                "{}: 신호 {signal}의 사건이 state.json·사용량 기록·리뷰 기록에 없다",
                i.id
            ));
        }
    }
    out
}

/// 드리밍 재료와 보관으로 내릴 교훈 ID. 재료가 모두 비면 드리밍할 것이 없다.
fn dream_work(v: &Seen, tracks: &[Track], now: i64) -> (Value, Vec<String>) {
    let items = &v.ledger.items;
    // 중복: 앞선 과제와 신호나 가설이 같은 열린 제안
    let duplicates: Vec<Value> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.status == "proposed")
        .filter_map(|(n, i)| {
            let (of, why) = items[..n].iter().find_map(|o| {
                if o.status == "dropped" {
                    None
                } else if i.signal.is_some() && i.signal == o.signal {
                    Some((o, "signal"))
                } else {
                    similar(&i.hypothesis, &o.hypothesis).then_some((o, "hypothesis"))
                }
            })?;
            Some(json!({
                "id": i.id, "of": of.id, "of_status": of.status, "why": why,
                "hypothesis": i.hypothesis, "of_hypothesis": of.hypothesis,
            }))
        })
        .collect();
    // 오래 못 닫은 과제: 사용량 기록이 사라지기 전에 닫을지 본다
    let stale: Vec<Value> = items
        .iter()
        .filter_map(|i| {
            let since = match i.status.as_str() {
                "proposed" => i.added_at,
                "started" => i.started_at?,
                _ => return None,
            };
            let judged = tracks
                .iter()
                .any(|t| t.id == i.id && t.judge.as_ref().is_some_and(|j| j.verdict != "pending"));
            (now - since > STALE && !judged).then(|| {
                json!({
                    "id": i.id, "status": i.status, "days": (now - since) / DAY,
                    "title": i.title, "hypothesis": i.hypothesis, "note": i.note,
                })
            })
        })
        .collect();
    // 교훈 후보: 아직 어느 교훈도 근거로 들지 않았고 근거가 확인된 닫힌 과제가 같은 구성요소·같은 결과로 2건 이상
    let mut groups: BTreeMap<(String, String), Vec<&Item>> = BTreeMap::new();
    for i in items.iter().filter(|i| {
        i.closed_at.is_some()
            && i.status != "dropped"
            && !v.ledger.cited(&i.id)
            && ungrounded(i, v).is_empty()
    }) {
        groups
            .entry((i.component.clone(), i.status.clone()))
            .or_default()
            .push(i);
    }
    let promote: Vec<Value> = groups
        .iter()
        .filter(|(_, g)| g.len() >= 2)
        .map(|((component, status), g)| {
            json!({
                "component": component, "status": status,
                "evidence": g.iter().map(|i| &i.id).collect::<Vec<_>>(),
                "hypotheses": g.iter().map(|i| &i.hypothesis).collect::<Vec<_>>(),
                "notes": g.iter().filter_map(|i| i.note.as_ref()).collect::<Vec<_>>(),
            })
        })
        .collect();
    // 같은 신호를 겨눈 과제가 두 번 이상 실패했다: 그 과제들이 함께 기댄 전제를 의심한다
    let mut failed: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in items.iter().filter(|i| {
        matches!(
            i.status.as_str(),
            "rejected" | "no_effect" | "regressed" | "refuted"
        ) && !v.ledger.cited(&i.id)
    }) {
        if let Some(signal) = &i.signal {
            failed.entry(signal).or_default().push(i);
        }
    }
    let premises: Vec<Value> = failed
        .iter()
        .filter(|(_, g)| g.len() >= 2)
        .map(|(signal, g)| {
            json!({
                "signal": signal,
                "evidence": g.iter().map(|i| &i.id).collect::<Vec<_>>(),
                "hypotheses": g.iter().map(|i| &i.hypothesis).collect::<Vec<_>>(),
                "notes": g.iter().filter_map(|i| i.note.as_ref()).collect::<Vec<_>>(),
            })
        })
        .collect();
    // 근거 없는 교훈
    let active = v.ledger.active_lessons();
    let unfounded: Vec<Value> = active
        .iter()
        .filter_map(|l| {
            let mut problems: Vec<String> = l
                .evidence
                .iter()
                .flat_map(|id| match v.ledger.item(id) {
                    Some(i) => ungrounded(i, v),
                    None => vec![format!("{id}: 레저에 없다")],
                })
                .collect();
            if l.evidence.len() < 2 {
                problems.push("근거 과제가 2건 미만이다".into());
            }
            (!problems.is_empty())
                .then(|| json!({"id": l.id, "text": l.text, "problems": problems}))
        })
        .collect();
    let overflow = active
        .iter()
        .skip(LESSON_MAX)
        .map(|l| l.id.clone())
        .collect();
    (
        json!({"duplicates": duplicates, "stale": stale, "promote": promote, "premises": premises, "unfounded": unfounded}),
        overflow,
    )
}

fn work_count(work: &Value, overflow: &[String]) -> usize {
    let n = |k: &str| work[k].as_array().map_or(0, Vec::len);
    n("duplicates") + n("stale") + n("promote") + n("premises") + n("unfounded") + overflow.len()
}

/// 교훈 색인과 보관 파일을 레저에서 다시 쓴다(사람이 보는 파생 파일이다. 명령은 레저만 읽는다).
fn write_lessons(repo: &Repo) {
    let ledger = read_ledger(repo);
    let render = |status: &str| -> String {
        let mut picked: Vec<&Lesson> = ledger
            .lessons
            .iter()
            .filter(|l| l.status == status)
            .collect();
        picked.sort_by_key(|l| std::cmp::Reverse((l.evidence.len(), l.at)));
        picked
            .iter()
            .map(|l| format!("- {} [{}] {}\n", l.id, l.evidence.join(", "), l.text))
            .collect()
    };
    let _ = std::fs::write(dir(repo).join("lessons.md"), render("active"));
    let _ = std::fs::write(dir(repo).join("lessons-archive.md"), render("archived"));
}

// ---- 명령 ----

/// 레저의 과제를 가리키는 하위 명령.
const ID_VERBS: &[&str] = &["check", "observe", "handoff", "set", "release", "land"];

/// 사용법 오류에 붙이는 다음 할 일: 그 하위 명령의 사용법과, 레저의 ID를 채워 그대로 실행되는 읽기 명령.
/// 상태를 바꾸는 명령은 채워 주지 않는다. 잘못 적은 ID를 고쳐 실행하지도 않는다.
fn usage_hint(ctx: &Ctx, verb: Option<&str>, id: Option<&str>) -> String {
    let items = ctx.repo().map(|r| read_ledger(r).items).unwrap_or_default();
    let plain = |s: &str| {
        let s = s.chars().filter(char::is_ascii_alphanumeric);
        s.collect::<String>().to_ascii_lowercase()
    };
    // `rsi-7`·`RSI7`·`7`은 RSI-7을 뜻한 것이다
    let near = |x: &str| {
        let x = plain(x);
        let same = |i: &&Item| plain(&i.id) == x || plain(&i.id) == format!("rsi{x}");
        items.iter().find(same).map(|i| i.id.as_str())
    };
    let forms = verb.map_or(Vec::new(), |v| super::help::forms("rsi", v));
    let known = id.filter(|id| items.iter().any(|i| i.id == *id));
    let mut out = Vec::new();
    let Some(verb) = verb.filter(|_| !forms.is_empty()) else {
        let run = match verb.and_then(near) {
            Some(id) => format!("fullops rsi observe {id}"),
            None => "fullops rsi observe".into(),
        };
        out.push(format!("바로 실행: `{run}`(레저와 후보를 읽기만 한다)"));
        out.push("하위 명령 전부: `fullops help rsi`".into());
        return out.join("\n");
    };
    let form = forms.join("\n        ");
    out.push(format!(
        "사용법: {}",
        known.map_or(form.clone(), |id| form.replace("<ID>", id))
    ));
    if !ID_VERBS.contains(&verb) {
        return out.join("\n");
    }
    let reads = matches!(verb, "check" | "observe");
    match (known, id.and_then(near)) {
        (Some(id), _) if reads => out.push(format!("바로 실행: `fullops rsi {verb} {id}`")),
        (Some(_), _) => {}
        (None, Some(id)) if reads => out.push(format!("바로 실행: `fullops rsi {verb} {id}`")),
        (None, Some(id)) => out.push(format!("ID는 `{id}`로 적습니다.")),
        (None, None) => {
            if verb == "check" && id.is_some() {
                out.push(
                    "레저에 없는 과제는 범위 검사 대상이 아닙니다(병합도 이 검사로 막지 않습니다)."
                        .into(),
                );
            }
            let recent: Vec<&str> = items.iter().rev().take(5).map(|i| i.id.as_str()).collect();
            out.push(match recent.first() {
                Some(last) => format!(
                    "레저의 최근 ID: {}. 바로 실행: `fullops rsi observe {last}`",
                    recent.join(", ")
                ),
                None => "레저에 과제가 없습니다. 바로 실행: `fullops rsi observe`".into(),
            });
        }
    }
    out.join("\n")
}

pub fn run(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    let mut seen = (None, None);
    run_verb(ctx, args, &mut seen).map_err(|e| match e {
        CliError::Usage(why) => CliError::Usage(format!(
            "{why}\n{}",
            usage_hint(ctx, seen.0.as_deref(), seen.1.as_deref())
        )),
        other => other,
    })
}

/// `seen`에는 읽은 하위 명령과 ID를 남긴다(사용법 오류의 안내가 쓴다).
fn run_verb(
    ctx: &Ctx,
    mut args: lexopt::Parser,
    (verb, id): &mut (Option<String>, Option<String>),
) -> Result<u8, CliError> {
    let mut opts: BTreeMap<&'static str, String> = BTreeMap::new();
    let (mut myself, mut all, mut dream, mut hand) = (false, false, false, false);
    while let Some(arg) = args.next()? {
        let name = match arg {
            Long("kind") => "kind",
            Long("component") => "component",
            Long("title") => "title",
            Long("hypothesis") => "hypothesis",
            Long("done-when") => "done-when",
            Long("signal") => "signal",
            Long("status") => "status",
            Long("note") => "note",
            Long("evidence") => "evidence",
            Long("text") => "text",
            Long("decision") => "decision",
            Long("to") => "to",
            Long("minutes") => "minutes",
            Long("reason") => "reason",
            Long("why") => "why",
            Long("autonomy") => "autonomy",
            Long("summary") => "summary",
            Long("next") => "next",
            Long("end") => "end",
            Long("version") => "version",
            Long("tag") => "tag",
            Long("sha") => "sha",
            Long("self") => {
                myself = true;
                continue;
            }
            Long("all") => {
                all = true;
                continue;
            }
            Long("dream") => {
                dream = true;
                continue;
            }
            Long("handoff") => {
                hand = true;
                continue;
            }
            Long("supersede") => {
                opts.insert("supersede", String::new());
                continue;
            }
            Value(v) if verb.is_none() => {
                *verb = Some(v.string()?);
                continue;
            }
            Value(v) if id.is_none() => {
                *id = Some(v.string()?);
                continue;
            }
            other => return Err(other.unexpected().into()),
        };
        opts.insert(name, value(&mut args)?);
    }
    let now = fullops_store::now();
    let lesson = id.clone();
    let id = || {
        id.clone()
            .ok_or_else(|| CliError::Usage("과제 ID가 없습니다.".into()))
    };
    // 회차의 마지막 명령에 서술 셋을 함께 주면 기록까지 한 번에 끝낸다. 명령을 돌리기 전에 셋이 다 있는지 본다
    let closes = matches!(verb.as_deref(), Some("add" | "handoff" | "set" | "lesson"))
        && ["summary", "next", "end"]
            .iter()
            .any(|k| opts.contains_key(k));
    if closes {
        narration(&opts)?;
    }
    let done = match verb.as_deref() {
        Some("gate") => gate_cmd(ctx, now),
        Some("tick") => observe_cmd(ctx, now, true, all, dream),
        Some("observe") if lesson.is_some() => item_cmd(ctx, id()?),
        Some("observe") => observe_cmd(ctx, now, false, all, false),
        Some("add") if hand => add_and_handoff(ctx, now, &opts, myself),
        Some("add") => add_cmd(ctx, now, &opts),
        Some("handoff") => handoff_cmd(ctx, now, id()?, &opts, myself),
        Some("check") => check_cmd(ctx, now, id()?, &opts),
        Some("set") => set_cmd(ctx, now, id()?, &opts),
        Some("release") => release_cmd(ctx, now, id()?, &opts),
        Some("dream") => dream_cmd(ctx, now),
        Some("lesson") => lesson_cmd(ctx, now, lesson, &opts),
        Some("record") => record_cmd(ctx, now, &opts),
        Some("land") if lesson.is_some() || opts.contains_key("sha") => {
            let sha = opt(&opts, "sha")
                .ok_or_else(|| CliError::Usage("병합 커밋 `--sha`가 없습니다.".into()))?;
            land_sha_cmd(ctx, now, id()?, sha)
        }
        Some("land") => land_cmd(ctx),
        Some("pause") => pause_cmd(ctx, now, &opts),
        Some("resume") => {
            // 브레이크는 사람이 푼다: 에이전트의 도구 호출은 터미널에 붙어 있지 않다(hook이 없는 호스트와 T-17이 놓친 꼴을 여기서 막는다)
            if !std::io::stdin().is_terminal() {
                return halt(
                    ctx,
                    (
                        "human_only",
                        "`fullops rsi resume`은 사람이 터미널에서 직접 실행합니다(터미널에 붙지 않은 입력에서는 받지 않습니다).".into(),
                        None,
                    ),
                );
            }
            if let Some(mode) = opt(&opts, "autonomy") {
                return grant_cmd(ctx, now, mode);
            }
            let repo = ctx.repo()?;
            let _lock = lock(repo)?;
            let tampered = read_ledger(repo).broken.is_some();
            append(
                repo,
                &Line {
                    t: now,
                    ev: "resume".into(),
                    status: tampered.then(|| "tampered".into()),
                    ..Line::default()
                },
            )?;
            ctx.print(
                &format!(
                    "RSI 브레이크를 풀었습니다(한도 대기와 연속 실패 수를 지우고, 레저의 끊긴 사슬을 확인한 것으로 적었습니다).{}",
                    if tampered {
                        " 끊긴 레저에 있던 과제 선택 권한의 승인은 거뒀습니다. 다시 맡기려면 `fullops rsi resume --autonomy agent`로 승인합니다."
                    } else {
                        ""
                    }
                ),
                json!({ "resumed_at": now }),
            );
            Ok(EXIT_OK)
        }
        Some(other) => Err(CliError::Usage(format!("모르는 하위 명령입니다: {other}"))),
        None => Err(CliError::Usage("하위 명령이 없습니다.".into())),
    };
    if !closes {
        return done;
    }
    if !matches!(done, Ok(EXIT_OK)) {
        ctx.note("회차 기록은 적지 않았습니다. 멈춘 이유를 `--end`에 적어 `fullops rsi record`를 실행합니다.");
        return done;
    }
    // 앞 명령의 결과는 이미 stdout에 있다. 기록만 실패하면 그 까닭을 stderr에 적고 1로 끝낸다
    // (2는 앞 명령의 거절, 4는 전부 다시 실행하라는 뜻이라 쓰지 않는다)
    let why = match ctx.aside(|ctx| record_cmd(ctx, now, &opts)) {
        Ok(EXIT_OK) => return Ok(EXIT_OK),
        Ok(_) => String::new(),
        Err(e) => format!(" {}", e.message()),
    };
    ctx.note(&format!(
        "앞 명령은 적용됐고 회차 기록만 끝내지 못했습니다.{why} 앞 명령을 다시 부르지 않습니다. `fullops rsi observe`의 알림을 보고 `fullops rsi record`나 `fullops rsi land`를 실행합니다."
    ));
    Ok(EXIT_ERROR)
}

/// 과제 선택 권한의 승인(`rsi resume --autonomy agent`). 사람이 터미널에서만 적는다: `resume`의 터미널 확인과 T-17을 그대로 탄다.
/// 커밋된 `[rsi] autonomy = "agent"`가 있어야 받고, 그때의 기본 브랜치 끝 커밋에 묶는다. 브레이크는 풀지 않는다.
fn grant_cmd(ctx: &Ctx, now: i64, mode: &str) -> Result<u8, CliError> {
    if mode != "agent" {
        return Err(CliError::Usage(
            "`--autonomy`는 `agent`만 받습니다. 끄려면 `fullops.toml`의 `[rsi] autonomy`를 지우거나 `\"off\"`로 둡니다(커밋 없이도 바로 듣습니다).".into(),
        ));
    }
    let (repo, cfg, base) = (ctx.repo()?, rsi_config(ctx)?, &ctx.config()?.base);
    let _lock = lock(repo)?;
    if let Some(stop) = tampered(&read_ledger(repo)) {
        return halt(ctx, stop);
    }
    if cfg.autonomy != RsiAutonomy::Agent {
        return halt(
            ctx,
            (
                "not_committed",
                format!(
                    "기본 브랜치 `{base}`에 `[rsi] autonomy = \"agent\"`가 커밋돼 있지 않습니다(작업 트리 값도 같아야 합니다). 먼저 `fullops.toml`에 적어 커밋합니다."
                ),
                None,
            ),
        );
    }
    let Some(sha) = GitCli::cli(repo.root.clone())
        .rev_parse(&base_ref(repo, ctx.config()?))
        .yes()
    else {
        return Err(CliError::External(format!(
            "기본 브랜치 `{base}`의 끝 커밋을 읽지 못했습니다."
        )));
    };
    append(repo, &grant_line(now, base, sha.as_str()))?;
    ctx.print(
        &format!(
            "과제 선택 권한을 승인했습니다(`{base}` {}). RSI 과제를 고르고 배정하고 버리는 판단을 에이전트가 사람 승인 없이 합니다. 브레이크·범위 검사·되돌릴 수 없는 일의 사람 승인은 그대로입니다. 끄려면 `[rsi] autonomy`를 지우거나 `\"off\"`로 둡니다.",
            &sha.as_str()[..sha.as_str().len().min(12)]
        ),
        json!({ "autonomy": "agent", "base": base, "sha": sha.as_str(), "granted_at": now }),
    );
    Ok(EXIT_OK)
}

fn grant_line(t: i64, base: &str, sha: &str) -> Line {
    Line {
        t,
        ev: "grant".into(),
        status: Some("agent".into()),
        metrics: Some(json!({ "base": base, "sha": sha })),
        ..Line::default()
    }
}

/// `release` 줄의 판과 태그.
fn released(l: &Line) -> Option<String> {
    let m = l.metrics.as_ref()?;
    Some(format!(
        "판 {}, 태그 {}",
        m["version"].as_str()?,
        m["tag"].as_str()?
    ))
}

/// 사람이 나중에 보는 에이전트 판단의 근거: 넘길 때의 선택 근거와, 권한으로 닫은 과제의 사유.
fn judged(i: &Item) -> String {
    let why = i.why.as_ref().map(|w| format!("선택 근거: {w}"));
    let note = i
        .note
        .as_ref()
        .filter(|_| i.autonomous && i.closed_at.is_some())
        .map(|n| format!("닫은 사유: {n}"));
    let parts: Vec<String> = why.into_iter().chain(note).collect();
    match (i.autonomous, parts.is_empty()) {
        (false, true) => String::new(),
        (true, _) => format!(" — 사람 승인 없이 에이전트가 판단({})", parts.join("; ")),
        (false, false) => format!(" — {}", parts.join("; ")),
    }
}

/// 멈춤을 알리고 종료 코드 2로 끝낸다(상태는 바꾸지 않는다). Orca 자동화의 `--precheck`가 이 코드로 회차를 건너뛴다.
/// 마찰이 아니라 설계된 안내·멈춤인 종료 2: `rsi gate`의 사전 검사 멈춤과 리뷰를 받으라는 merge 안내.
fn designed_stop(cmd: &str, sub: Option<&str>, reason: Option<&str>) -> bool {
    (cmd == "rsi"
        && (sub == Some("gate")
            || (sub == Some("check") && matches!(reason, Some("not_checked" | "violation")))
            || (sub == Some("tick") && reason == Some("busy"))))
        || (cmd == "merge" && matches!(reason, Some("M-04:auto" | "M-04:skip" | "M-04:proceed")))
}

fn halt(ctx: &Ctx, (stop, mut why, resume_at): Stop) -> Result<u8, CliError> {
    if stop == "disabled" {
        why.push_str(&stale_tree(ctx).unwrap_or_default());
    }
    crate::usage::set_reason(stop.into());
    ctx.print(
        &format!("RSI 멈춤[{stop}]: {why}"),
        json!({ "go": false, "stop": stop, "why": why, "resume_at": resume_at }),
    );
    Ok(EXIT_REFUSED)
}

/// 다른 세션이 돌고 있다고 보는 시간: tick으로 연 회차가 이만큼 안에 기록(`record`)되지 않았으면 끝난 것으로 본다.
const BUSY_WINDOW: i64 = 30 * 60;

/// tick으로 열고 아직 기록하지 않은 최근 회차의 시각(다른 RSI 세션이 그 회차를 돌고 있다).
fn busy(ledger: &Ledger, now: i64) -> Option<i64> {
    ledger
        .cycles
        .last()
        .copied()
        .filter(|t| now - t < BUSY_WINDOW && !ledger.recorded.contains(t))
}

fn gate_cmd(ctx: &Ctx, now: i64) -> Result<u8, CliError> {
    let (cfg, ledger) = (rsi_config(ctx)?, read_ledger(ctx.repo()?));
    if let Err(stop) = gate(&cfg, &ledger, now) {
        return halt(ctx, stop);
    }
    // 자동화가 같은 워크트리에 세션을 겹쳐 띄우지 않게 한다
    if let Some(t) = busy(&ledger, now) {
        let why = format!(
            "다른 RSI 세션이 회차(유닉스 초 {t})를 돌고 있습니다. 기록하거나 {}분이 지나면 다시 봅니다.",
            BUSY_WINDOW / 60
        );
        return halt(ctx, ("busy", why, Some(t + BUSY_WINDOW)));
    }
    // 사전 검사가 여기서 멈추면 자동화가 세션을 띄우지 않는다
    if idle(destination(ctx, &cfg)?.1, &ledger) {
        return halt(ctx, ("no_lead", NO_LEAD.into(), None));
    }
    // tick과 같은 판단을 회차를 열지 않고 본다. 판정·드리밍·제안이 모두 없으면 빈 세션을 띄우지 않는다
    if let Ok((_, view)) = outlook(ctx, now, false, false)?
        && view["next"] == "stop"
    {
        let why = "판정할 과제·드리밍·넘길 후보가 없습니다(tick의 next가 stop).".to_string();
        return halt(ctx, ("idle", why, None));
    }
    ctx.print("RSI 진행 가능.", json!({ "go": true }));
    Ok(EXIT_OK)
}

/// `observe <ID>`: 닫힌 것을 포함해 한 항목과 그 사건 줄.
fn item_cmd(ctx: &Ctx, id: String) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let item = read_ledger(repo)
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?
        .clone();
    let events: Vec<Line> = read_lines(repo)
        .1
        .into_iter()
        .filter(|l| l.id.as_deref() == Some(id.as_str()))
        .collect();
    ctx.print(
        &item_text(&item, &events),
        json!({"item": item, "events": events}),
    );
    Ok(EXIT_OK)
}

fn item_text(item: &Item, events: &[Line]) -> String {
    let mut text = format!(
        "{} [{}] {} ({}, {})\n가설: {}\n완료 조건: {}",
        item.id,
        item.status,
        item.title,
        item.kind,
        item.component,
        item.hypothesis,
        item.done_when
    );
    for (name, value) in [
        ("메모", item.note.as_deref()),
        ("면제 SHA", item.waived.as_deref()),
    ] {
        if let Some(value) = value {
            text.push_str(&format!("\n{name}: {value}"));
        }
    }
    if let Some(metrics) = &item.metrics {
        text.push_str(&format!("\n판정: {metrics}"));
    }
    text.push_str("\n사건:");
    for line in events {
        text.push_str(&format!("\n- {} {}", line.t, line.ev));
        for value in [line.status.as_deref(), line.note.as_deref()]
            .into_iter()
            .flatten()
        {
            text.push_str(&format!(" | {value}"));
        }
    }
    text
}

fn observe_cmd(ctx: &Ctx, now: i64, tick: bool, all: bool, dream: bool) -> Result<u8, CliError> {
    match outlook(ctx, now, tick, all)? {
        Ok((mut text, mut value)) => {
            if dream && value["next"] == "dream" {
                match dream_now(ctx, now)? {
                    Ok((more, material)) => {
                        text = format!("{text}\n\n{more}");
                        value["dream"]["material"] = material;
                    }
                    Err(stop) => return halt(ctx, stop),
                }
            }
            ctx.print(&text, value);
            Ok(EXIT_OK)
        }
        Err(stop) => halt(ctx, stop),
    }
}

/// `observe`·`tick`의 본문: 출력할 글과 JSON. `tick`이면 브레이크에 걸릴 때 멈춤을 돌려준다.
fn outlook(
    ctx: &Ctx,
    now: i64,
    tick: bool,
    all: bool,
) -> Result<Result<(String, Value), Stop>, CliError> {
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let (lead, reachable) = destination(ctx, cfg)?;
    // 잠금은 회차를 적을 때까지만 잡는다(이슈 조회 동안 다른 명령을 막지 않는다)
    let (gated, opened) = {
        let _lock = if tick { Some(lock(repo)?) } else { None };
        let ledger = read_ledger(repo);
        let gated = gate(cfg, &ledger, now);
        // 할 일이 없는 회차는 적지 않는다(하루 회차 상한을 쓰지 않는다)
        let opened = tick && !idle(reachable, &ledger);
        if tick {
            if let Err(stop) = gated {
                return Ok(Err(stop));
            }
            let me = crate::cli::session_handle();
            // 다른 세션이 연 회차가 기록 전이면 같은 회차를 겹쳐 돌지 않는다(둘 다 세션을 알 때만 가린다)
            if let Some(t) = busy(&ledger, now)
                && me.is_some()
                && ledger.cycle_owner.is_some()
                && ledger.cycle_owner != me
            {
                let why = format!(
                    "다른 RSI 세션이 회차(유닉스 초 {t})를 돌고 있습니다. 기록하거나 {}분이 지나면 다시 봅니다.",
                    BUSY_WINDOW / 60
                );
                return Ok(Err(("busy", why, Some(t + BUSY_WINDOW))));
            }
            if opened {
                append(
                    repo,
                    &Line {
                        t: now,
                        ev: "cycle".into(),
                        note: me,
                        ..Line::default()
                    },
                )?;
            }
        }
        (gated, opened)
    };
    let mut v = see(ctx, now)?;
    let missing = unrecorded(&v.ledger, opened);
    // 이번 `tick`이 연 회차의 이름. 적지 않은 빈 회차면 없다(기록할 것이 없다)
    let current = v.ledger.cycles.last().filter(|_| opened);
    let current = current.map(|t| cycle_name(&v.ledger.cycles, *t).0);
    if let Some(name) = &missing {
        v.signals.notes.push(format!(
            "회차 {name}의 기록이 없습니다. 회차를 끝낼 때 `fullops rsi record`를 실행합니다."
        ));
    }
    // 커밋할 수 있는 자리(lead)에서만 알린다
    let waiting = waiting(repo).len();
    if waiting > 0 && ctx.caller().is_ok_and(|c| c.actor.is_lead()) {
        v.signals.notes.push(format!(
            "기본 브랜치에 들어가지 않은 회차 기록 {waiting}건: `fullops rsi land`로 커밋합니다."
        ));
    }
    let granted = autonomy_now(ctx, cfg, &v.ledger)?.map(|g| g.t);
    let mut extra = issues(repo, v.config.remote.is_some(), &mut v.signals.notes);
    extra.extend(prunes(&v.signals, &v.ledger));
    let candidates = candidates(&v.signals, extra, &v.ledger, now);
    let tracks = tracks(&v, now);
    let in_flight = tracks.iter().filter(|t| t.landed_at.is_none()).count() as u32;
    let started_today = v.ledger.started_since(today(now));
    let judge: Vec<&Track> = tracks
        .iter()
        .filter(|t| t.phase == "failed" || t.judge.as_ref().is_some_and(|j| j.verdict != "pending"))
        .collect();
    // 드리밍 차례: 지난 드리밍 뒤 회차가 주기만큼 쌓였고 정리할 것이 있다
    let (work, overflow) = dream_work(&v, &tracks, now);
    let since_dream = v.ledger.cycles_since(v.ledger.last_dream + 1);
    let dream_due = gated.is_ok()
        && cfg.dream_every_cycles > 0
        && since_dream >= cfg.dream_every_cycles
        && work_count(&work, &overflow) > 0;
    let proposed: Vec<&Item> = v
        .ledger
        .items
        .iter()
        .filter(|i| i.status == "proposed" && i.kind != UPSTREAM)
        .collect();
    let upstream: Vec<&Item> = v
        .ledger
        .items
        .iter()
        .filter(|i| i.status == "proposed" && i.kind == UPSTREAM)
        .collect();
    if !reachable {
        v.signals.notes.push(format!("넘기지 않습니다: {NO_LEAD}"));
    }
    if let Err(Some(why)) = &granted {
        v.signals.notes.push(format!("과제 선택 권한 꺼짐: {why}"));
    }
    // 넘길 곳이 없으면 제안하지 않는다(같은 제안을 회차마다 다시 넘기려다 상한을 쓰지 않게)
    let can_propose = gated.is_ok()
        && reachable
        && started_today < cfg.tasks_per_day()
        && in_flight < cfg.max_in_flight
        && (!candidates.is_empty() || !proposed.is_empty());
    let next = match (judge.is_empty(), dream_due, can_propose) {
        (false, _, _) => "judge",
        (true, true, _) => "dream",
        (true, false, true) => "propose",
        (true, false, false) => "stop",
    };
    // 판정 뒤 같은 회차에서 이어 할 일. 다시 `tick`하면 새 회차가 열리므로 여기서 알린다
    let then = match (next, can_propose) {
        ("judge", true) => "propose",
        _ => "stop",
    };
    // 교훈: 드리밍이 다듬은 색인(위 LESSON_MAX줄)과, 아직 교훈에 들지 않은 반증·악화·무효 가설.
    // 다음 회차는 이것만 읽고 같은 가설을 다시 내지 않는다
    let lessons: Vec<Value> = v
        .ledger
        .active_lessons()
        .iter()
        .take(LESSON_MAX)
        .map(|l| json!({"id": l.id, "lesson": l.text, "evidence": l.evidence}))
        .chain(
            v.ledger
                .items
                .iter()
                .filter(|i| matches!(i.status.as_str(), "refuted" | "regressed" | "no_effect"))
                .filter(|i| !v.ledger.cited(&i.id))
                .rev()
                .take(8)
                .map(|i| json!({"id": i.id, "status": i.status, "component": i.component, "hypothesis": i.hypothesis, "note": i.note})),
        )
        .collect();
    let budget = json!({
        "tasks_left_today": cfg.tasks_per_day().saturating_sub(started_today),
        "cycles_left_today": cfg.max_cycles_per_day.saturating_sub(v.ledger.cycles_since(today(now))),
        "in_flight": in_flight,
        "max_in_flight": cfg.max_in_flight,
        "failure_streak": v.ledger.streak(),
        "stalled": v.ledger.stalled(),
    });
    let mut out = vec![format!(
        "RSI {}: 다음 = {next}{}. 오늘 남은 과제 {} · 진행 중 {in_flight}/{} · 연속 실패 {}{}",
        if tick {
            "회차"
        } else {
            "관찰(읽기 전용)"
        },
        if next == "judge" {
            format!(", 판정 뒤 같은 회차에서 = {then}")
        } else {
            String::new()
        },
        budget["tasks_left_today"],
        cfg.max_in_flight,
        budget["failure_streak"],
        if v.ledger.stalled() { " · 정체" } else { "" },
    )];
    out.push(cfg.level_guide().to_string());
    if let Err((stop, why, _)) = &gated {
        out.push(format!("브레이크[{stop}]: {why}"));
    }
    out.push(format!(
        "lead 주소: {}",
        lead.as_deref()
            .unwrap_or("모름(열린 lead Run도 `[rsi] lead`도 없음)")
    ));
    if let Ok(at) = granted {
        out.push(format!(
            "과제 선택 권한: agent(사람 승인 유닉스 초 {at}). 고르고 배정하고 버리는 판단을 사람에게 묻지 않습니다. 근거는 `handoff --why`와 `set --note`로 레저에 남깁니다."
        ));
    }
    for t in &tracks {
        let verdict = t.judge.as_ref().map(|j| format!(", 판정 {}", j.verdict));
        let bad = t.check.as_ref().map_or(0, Check::blocking);
        out.push(format!(
            "- 진행 {} [{}{}{}{}] {}{}",
            t.id,
            t.phase,
            if t.ungated {
                format!(", {UNGATED}")
            } else {
                String::new()
            },
            verdict.unwrap_or_default(),
            if bad > 0 {
                format!(", 위반 {bad}")
            } else {
                String::new()
            },
            t.title,
            held(t.signal.as_deref(), &v.signals, now)
        ));
        // 판정에 쓸 글을 함께 낸다(항목을 다시 묻지 않게)
        if judge.iter().any(|j| j.id == t.id) {
            out.push(told(&t.hypothesis, &t.done_when, t.note.as_deref()));
        }
    }
    for i in &proposed {
        out.push(format!(
            "- 제안 {} ({}) {}{}",
            i.id,
            i.kind,
            i.title,
            held(i.signal.as_deref(), &v.signals, now)
        ));
        out.push(told(&i.hypothesis, &i.done_when, i.note.as_deref()));
    }
    for i in &upstream {
        out.push(format!(
            "- 업스트림 제안 {} [{}] {}{} — 이 레포에서 못 고침, lead에게 넘기지 않음",
            i.id,
            i.component,
            i.title,
            held(i.signal.as_deref(), &v.signals, now)
        ));
    }
    for c in &candidates {
        out.push(format!("- 후보 {} ({}) {}", c.signal, c.kind, c.title));
    }
    for l in &lessons {
        let text = |k: &str| l[k].as_str().unwrap_or("");
        out.push(match l["lesson"].as_str() {
            Some(lesson) => format!("- 교훈 {} {lesson}", text("id")),
            None => format!(
                "- 교훈 {} [{}] {}",
                text("id"),
                text("status"),
                text("hypothesis")
            ),
        });
    }
    if all {
        for l in v.ledger.lessons.iter().filter(|l| l.status != "active") {
            out.push(format!("- 교훈({}) {} {}", l.status, l.id, l.text));
        }
        for i in v
            .ledger
            .items
            .iter()
            .filter(|i| CLOSED.contains(&i.status.as_str()))
        {
            out.push(format!(
                "- 닫힘 {} [{}] {}{}{}",
                i.id,
                i.status,
                i.title,
                judged(i),
                i.released
                    .as_ref()
                    .map(|r| format!(" — 릴리스: {r}"))
                    .unwrap_or_default()
            ));
        }
    }
    out.extend(v.signals.notes.iter().map(|n| format!("알림: {n}")));
    let items: Vec<&Item> = match all {
        true => v.ledger.items.iter().collect(),
        false => Vec::new(),
    };
    Ok(Ok((
        out.join("\n"),
        json!({
            "now": now, "go": gated.is_ok(), "next": next, "then": then, "lead": lead, "budget": budget,
            "level": { "n": cfg.level(), "kinds": cfg.kinds(), "web": cfg.web_research(), "guide": cfg.level_guide() },
            "autonomy": if granted.is_ok() { "agent" } else { "off" },
            "in_flight": tracks, "judge": judge, "proposed": proposed, "upstream": upstream,
            "candidates": candidates, "lessons": lessons, "gains": v.ledger.gains(),
            "dream": { "due": dream_due, "cycles_since": since_dream, "work": work_count(&work, &overflow) },
            "records": { "cycle": current, "missing": missing, "waiting": waiting },
            "notes": v.signals.notes, "items": items,
            "wiki": ctx.config()?.wiki.brief(),
        }),
    )))
}

fn opt<'a>(opts: &'a BTreeMap<&str, String>, name: &str) -> Option<&'a str> {
    opts.get(name)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
}

/// `rsi add --handoff`: 제안을 적고 바로 넘긴다. 넘기지 못하면 제안은 남고 그 까닭과 종료 코드가 결과다.
fn add_and_handoff(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
    myself: bool,
) -> Result<u8, CliError> {
    // 근거가 빠진 넘기기는 제안을 적기 전에 거절한다(다시 부르면 같은 신호가 중복으로 걸린다)
    let ledger = read_ledger(ctx.repo()?);
    if autonomy_now(ctx, &rsi_config(ctx)?, &ledger)?.is_ok() && opt(opts, "why").is_none() {
        return Err(CliError::Usage(NEEDS_WHY.into()));
    }
    let added = match add(ctx, now, opts)? {
        Ok(added) => added,
        Err(stop) => return halt(ctx, stop),
    };
    if added.kind == UPSTREAM {
        return added.show(ctx);
    }
    ctx.note(&added.human);
    let id = added.id;
    // 보내지 못했어도 제안은 적혔다: 이 명령을 다시 부르면 겹치므로 `handoff`만 다시 부르게 한다
    handoff_cmd(ctx, now, id.clone(), opts, myself).map_err(|e| match e {
        CliError::External(why) => CliError::Internal(format!(
            "{why}. {id}는 제안으로 적혀 있습니다. `fullops rsi handoff {id}`만 다시 실행합니다."
        )),
        other => other,
    })
}

/// 레저에 적은 제안.
struct Added {
    id: String,
    kind: String,
    human: String,
}

impl Added {
    fn show(&self, ctx: &Ctx) -> Result<u8, CliError> {
        ctx.print(&self.human, json!({ "id": self.id, "kind": self.kind }));
        Ok(EXIT_OK)
    }
}

fn add_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    match add(ctx, now, opts)? {
        Ok(added) => added.show(ctx),
        Err(stop) => halt(ctx, stop),
    }
}

/// 제안을 레저에 적는다. 출력은 부른 쪽이 한다.
fn add(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
) -> Result<Result<Added, Stop>, CliError> {
    let need = |name: &str| {
        opt(opts, name).ok_or_else(|| CliError::Usage(format!("--{name}가 없습니다.")))
    };
    let (kind, title, hypothesis, done_when) = (
        need("kind")?,
        need("title")?,
        need("hypothesis")?,
        need("done-when")?,
    );
    if !KINDS.contains(&kind) && kind != UPSTREAM {
        return Err(CliError::Usage(format!(
            "--kind는 improve·feature·prune·upstream 가운데 하나입니다: {kind}"
        )));
    }
    let level = rsi_config(ctx)?;
    if kind != UPSTREAM && !level.kinds().contains(&kind) {
        return Err(CliError::Usage(format!(
            "{}. 이 레벨의 갈래는 {}입니다(`[rsi] level`)",
            level.level_guide(),
            level.kinds().join("·")
        )));
    }
    let signal = opt(opts, "signal");
    let component = opt(opts, "component").or(signal.map(area)).unwrap_or(kind);
    let repo = ctx.repo()?;
    // 내장 자산의 레포 사본은 고쳐도 듣지 않는다: 이 레포 과제가 아니라 업스트림 제안으로 적는다
    let kind = match embedded(repo, component) {
        true => UPSTREAM,
        false => kind,
    };
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(old) = ledger.items.iter().find(|i| {
        matches!(i.status.as_str(), "refuted" | "regressed" | "no_effect")
            && similar(&i.hypothesis, hypothesis)
    }) {
        return Ok(Err((
            "refuted",
            format!(
                "{}에서 {}된 가설입니다. 다시 제안하지 않습니다.",
                old.id, old.status
            ),
            None,
        )));
    }
    if let Some(old) = signal.and_then(|sg| {
        ledger
            .items
            .iter()
            .find(|i| i.signal.as_deref() == Some(sg) && HOLDS_SIGNAL.contains(&i.status.as_str()))
    }) {
        return Ok(Err((
            "duplicate",
            format!(
                "신호 {}는 {}({})가 잡고 있습니다.",
                signal.unwrap_or(""),
                old.id,
                old.status
            ),
            None,
        )));
    }
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let taken = |n: &usize| {
        let key = format!("RSI-{n}");
        ledger.item(&key).is_some() || state.tasks.keys().any(|k| k.as_str() == key)
    };
    let n = (ledger.items.len() + 1..).find(|n| !taken(n)).unwrap_or(1);
    let id = format!("RSI-{n}");
    append(
        repo,
        &Line {
            t: now,
            ev: "add".into(),
            id: Some(id.clone()),
            kind: Some(kind.into()),
            component: Some(component.into()),
            signal: signal.map(str::to_string),
            title: Some(title.into()),
            hypothesis: Some(hypothesis.into()),
            done_when: Some(done_when.into()),
            ..Line::default()
        },
    )?;
    let human = match kind == UPSTREAM {
        true => format!(
            "레저에 {id}를 fullops 업스트림 제안으로 적었습니다(원인이 실행본에 내장된 자산이라 이 레포에서 고칠 수 없습니다). lead에게 넘기지 않고 `fullops rsi observe`에 따로 보입니다."
        ),
        false => format!("레저에 {id}를 제안으로 적었습니다. 넘기기: `fullops rsi handoff {id}`"),
    };
    Ok(Ok(Added {
        id,
        kind: kind.into(),
        human,
    }))
}

fn handoff_body(item: &Item, granted: Option<&Grant>, release: Option<&str>) -> String {
    let id = &item.id;
    let mut body = vec![
        format!(
            "RSI 과제 {id} ({}, 구성요소 {}): {}",
            item.kind, item.component, item.title
        ),
        format!("가설: {}", item.hypothesis),
        format!("완료 조건(측정 가능): {}", item.done_when),
    ];
    if let Some(signal) = &item.signal {
        body.push(format!("관찰 신호: {signal}"));
    }
    // 권한이 켜진 프루닝 과제는 삭제도 맡긴 것이다(커밋으로 되돌릴 수 있는 레포 안 파일만)
    let free_prune = item.kind == "prune" && granted.is_some();
    let deletion = if free_prune { "" } else { "파일 삭제, " };
    // 권한이 켜져 있으면 병합·push와 릴리스는 맡긴 일이다. 사람 승인으로 남는 공개는 채널 게시뿐이다
    let public = match granted {
        Some(_) => "외부 공개 채널 게시(마켓플레이스·공지·다른 채널)",
        None => "외부 공개",
    };
    body.extend([
        String::new(),
        format!("과제 키는 {id}를 그대로 씁니다. fullops-orca 흐름대로 `fullops route {id} --request \"<위 내용>\"` → `fullops task new` → `fullops dispatch {id}` → 리뷰 → `fullops merge {id}`로 진행합니다. 지금 배정하지 못하면 `fullops plan add {id}`로 대기 행에 둡니다."),
        format!("병합 전에 `fullops rsi check {id}`를 실행합니다. 종료 코드 2(보호 경로·기존 시험 변경, 누출, 지침 줄 순증)면 수정 배정하거나 결정 카드로 올립니다. `fullops merge {id}`도 같은 검사를 하고 위반이면 병합하지 않습니다. 사람이 승인했으면 `fullops rsi check {id} --decision <결정 ID>`로 면제를 적습니다."),
        "완료 보고에 이 변경이 안전한 근거 사실 하나와 그것을 시험·실행으로 증명했는지(증명함/못 함)를 적습니다.".into(),
        "규칙: 이 과제 하나만 바꿉니다. 기존 시험·lint 통과와 위 완료 조건이 채택 조건입니다. 시험은 바꾼 부분만 표적으로 돌리고, 새 시험은 더하기만 합니다. 특정 시험·정답·과제 키·이슈 번호에 맞춘 규칙이나 분기는 기각합니다. 새 LLM 리뷰·통합 시험·상시 eval을 더하지 않습니다. 지침·규칙 문서는 늘린 만큼 정리합니다.".into(),
        format!("사람 승인: 운영 배포, {deletion}기본 동작 변경, {public}, 시험·CI·권한·승인 게이트·`[rsi]` 설정 변경은 `fullops decision add --key {id} --sha <완료 보고 SHA> --question \"…\"`로 결정 카드를 열고 멈춥니다."),
    ]);
    if item.kind == "prune" {
        body.push(
            match free_prune {
                true => "이 과제는 삭제·되돌림 후보입니다. 주인이 맡겼으므로 결정 카드 없이 지웁니다. 지우는 것은 git이 추적하는 레포 안 파일뿐입니다(커밋으로 되돌릴 수 있는 것). 추적하지 않는 파일, 레포 밖의 것, 운영 데이터는 지우지 않습니다. 지운 파일과 근거를 완료 보고에 적습니다. 보호 경로와 기존 시험의 삭제는 전처럼 범위 검사가 막습니다.",
                false => "이 과제는 삭제·되돌림 후보입니다. 지우기 전에 결정 카드로 사람 승인을 받습니다.",
            }
            .into(),
        );
    }
    if let Some(grant) = granted {
        body.push(format!(
            "과제 선택 권한: 주인이 RSI 과제를 고르고 배정하고 버리는 판단을 에이전트에게 맡겼습니다(`[rsi] autonomy = \"agent\"`, 사람 승인 유닉스 초 {}). 이 과제를 등록·배정할지 사용자에게 묻지 않고 판단합니다(`fullops rsi observe`의 `autonomy`로 확인합니다). `PLANS.md` 행의 원천에는 RSI 레저 {id}를 적습니다. 받지 않기로 하면 `fullops rsi set {id} --status dropped --note \"<왜>\"`로 닫습니다. 위 '사람 승인' 항목과 범위 검사는 그대로입니다.",
            grant.t
        ));
        body.push(format!(
            "사람을 기다리지 않기: 병합의 리뷰 판정이 '물음'이면 `fullops merge {id}`가 사람에게 묻지 않고 리뷰 진행으로 처리합니다(`fullops review snapshot {id}`). 리뷰 면제는 그때도 사람만 합니다. worker의 범위·제품 질문은 lead가 추천안으로 답하고 `fullops rsi set {id} --note \"질문: <요지> / 답: <추천안>\"`로 남깁니다. 수정 차수가 예산을 넘으면 사람에게 올리지 않고 `fullops rsi set {id} --status rejected --note \"<왜>\"`로 닫습니다. 위 '사람 승인' 항목은 그때도 멈춥니다."
        ));
        let merge = format!(
            "병합과 릴리스: 주인이 맡겼습니다. 리뷰와 범위 검사를 통과한 완료 보고는 사용자에게 묻지 않고 `fullops merge {id}`로 병합하고 push합니다."
        );
        body.push(match release {
            Some(how) => format!("{merge} 이어서 이 레포의 릴리스 절차(`[rsi] release`)대로 릴리스까지 사용자에게 묻지 않고 진행합니다(판 올림, 릴리스 노트, 태그, 배포본): {how}\n릴리스를 마치면 `fullops rsi release {id} --version <판> --tag <태그>`로 레저에 적습니다. 이 레포의 태그·GitHub 릴리스와 그 자산은 배포본이라 릴리스에 듭니다. 마켓플레이스·공지·다른 채널 게시와 운영 배포(서버에 올리는 일)는 릴리스에 들지 않습니다(위 '사람 승인'). 이 과제가 릴리스 절차 자체(그 문서, 릴리스 스크립트·워크플로)를 바꿨거나 절차가 도중에 실패하면 릴리스하지 않고 결정 카드로 올립니다."),
            None => format!("{merge} 이 레포에는 릴리스 절차(`fullops.toml`의 `[rsi] release`)가 커밋돼 있지 않아 병합까지만 합니다. 릴리스는 하지 않습니다."),
        });
    }
    body.push(
        "결과는 RSI 세션이 `fullops rsi tick`으로 state.json에서 읽습니다. 따로 알리지 않아도 됩니다. 등록하기 전에 `fullops rsi land`를 한 번 실행해 쌓인 RSI 회차 기록을 커밋합니다(없으면 아무 일도 하지 않습니다)."
            .into(),
    );
    body.join("\n")
}

fn handoff_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
    myself: bool,
) -> Result<u8, CliError> {
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    let item = ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?
        .clone();
    if item.status != "proposed" {
        return halt(
            ctx,
            (
                "status",
                format!("{id}는 이미 {}입니다.", item.status),
                None,
            ),
        );
    }
    if item.kind == UPSTREAM {
        return halt(
            ctx,
            (
                "upstream",
                format!(
                    "{id}는 fullops 업스트림 제안입니다(원인이 실행본에 내장된 자산). 이 레포 과제로 넘기지 않습니다."
                ),
                None,
            ),
        );
    }
    // 회차 상한은 이미 연 회차의 넘기기를 막지 않는다
    match gate(cfg, &ledger, now) {
        Err(stop) if stop.0 != "daily_cycles" => return halt(ctx, stop),
        _ => {}
    }
    if ledger.started_since(today(now)) >= cfg.tasks_per_day() {
        return halt(
            ctx,
            (
                "daily_tasks",
                format!("오늘(UTC) 과제 상한 {}에 닿았습니다.", cfg.tasks_per_day()),
                Some(today(now) + DAY),
            ),
        );
    }
    if let Some(cycle) = ledger
        .cycles
        .last()
        .filter(|c| ledger.started_since(**c) > 0)
    {
        return halt(
            ctx,
            (
                "edit_budget",
                format!(
                    "이 회차(유닉스 초 {cycle})에 이미 과제 하나를 넘겼습니다. 회차당 하나입니다."
                ),
                None,
            ),
        );
    }
    let state = read_records(repo).0;
    let base = ctx.config()?.base.clone();
    let landed = |i: &Item| {
        ungated(i, &state).is_some()
            || state.completions.iter().any(|c| {
                c.key.as_ref().is_some_and(|k| k.as_str() == i.id)
                    && landed_time(repo, &base, c).is_some()
            })
    };
    let in_flight = ledger
        .items
        .iter()
        .filter(|i| i.status == "started" && !landed(i))
        .count() as u32;
    if in_flight >= cfg.max_in_flight {
        return halt(
            ctx,
            (
                "in_flight",
                format!(
                    "진행 중인 RSI 과제가 {in_flight}개입니다(상한 {}). 그것부터 끝냅니다.",
                    cfg.max_in_flight
                ),
                None,
            ),
        );
    }
    // 권한이 켜져 있으면 사람이 고르지 않는다: 고른 근거를 레저에 남겨야 넘긴다
    let granted = autonomy_now(ctx, cfg, &ledger)?.ok();
    let why = opt(opts, "why");
    if granted.is_some() && why.is_none() {
        return Err(CliError::Usage(NEEDS_WHY.into()));
    }
    let body = handoff_body(&item, granted, cfg.release.as_deref());
    let mut sent_to = None;
    if !myself {
        let Some(to) = opt(opts, "to")
            .map(str::to_string)
            .or_else(|| lead_address(&state, cfg))
        else {
            return halt(ctx, ("no_lead", NO_LEAD.into(), None));
        };
        let argv: Vec<String> = [
            fullops_ext::orca_program().as_str(),
            "orchestration",
            "send",
            "--to",
            &to,
            "--type",
            "handoff",
            "--subject",
            &format!("RSI {id}: {}", item.title),
            "--body",
            &body,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(60), &[], None);
        if !out.ok() {
            let why = out.stderr_text();
            return Err(CliError::External(format!(
                "lead에게 넘기지 못했습니다(레저는 그대로입니다): {}",
                why.lines().next().unwrap_or("orca 응답 없음")
            )));
        }
        sent_to = Some(to);
    }
    append(
        repo,
        &Line {
            t: now,
            ev: "set".into(),
            id: Some(id.clone()),
            status: Some("started".into()),
            note: sent_to.as_ref().map(|to| format!("handoff → {to}")),
            why: why.map(str::to_string),
            autonomy: granted.map(|_| "agent".into()),
            ..Line::default()
        },
    )?;
    let human = match &sent_to {
        Some(to) => format!("{id}를 lead({to})에게 넘기고 레저에 시작으로 적었습니다."),
        None => format!(
            "{id}를 레저에 시작으로 적었습니다. lead인 이 세션이 아래대로 진행합니다.\n\n{body}"
        ),
    };
    ctx.print(&human, json!({ "id": id, "to": sent_to, "body": body }));
    Ok(EXIT_OK)
}

fn check_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let reported = v
        .state
        .completions
        .iter()
        .any(|c| c.key.as_ref().is_some_and(|k| k.as_str() == id));
    // 완료 보고 전(worker의 자기 확인)에는 기본 브랜치와의 갈림점..현재 HEAD를 본다
    let found = check(&v.repo, &v.config, &v.state, &v.plan_keys, item).or_else(|| {
        let git = GitCli::cli(v.repo.root.clone());
        let head = git.rev_parse("HEAD").yes()?.to_string();
        let base = fork_point(&v.repo, &v.config, item, &head)?;
        if reported || base == head {
            return None;
        }
        check_range(&v.repo, &v.state, &v.plan_keys, item, &base, &head)
    });
    let Some(mut c) = found else {
        crate::usage::set_reason("not_checked".into());
        ctx.print(
            &format!(
                "{id}의 완료 보고 SHA나 비교 기준을 찾지 못해 검사하지 못했습니다. 기본 브랜치 위에 이 과제의 커밋이 없으면 완료 보고 뒤 lead가 병합 전에 검사합니다."
            ),
            json!({ "check": null, "stop": "not_checked" }),
        );
        return Ok(EXIT_REFUSED);
    };
    // 사람 승인: 이 과제와 이 SHA에 묶여 답이 난 결정이 있으면 면제를 레저에 적는다
    if let Some(decision) = opt(opts, "decision") {
        let approved = v.state.decisions.iter().find(|d| {
            d.id.as_str() == decision
                && d.status == fullops_core::model::DecisionStatus::Answered
                && d.key.as_ref().is_some_and(|k| k.as_str() == id)
                && d.sha.as_ref().is_some_and(|s| s.as_str() == c.sha)
        });
        let Some(d) = approved else {
            return halt(
                ctx,
                (
                    "decision",
                    format!(
                        "결정 {decision}은 {id}의 SHA {}에 묶여 답이 난 결정이 아닙니다(`fullops decision add --key {id} --sha <SHA>`).",
                        &c.sha[..12]
                    ),
                    None,
                ),
            );
        };
        let Some(by) = approver(d) else {
            return halt(
                ctx,
                (
                    "decision",
                    format!(
                        "결정 {decision}의 기록에 답한 사람이 없어 면제를 적지 않습니다. 결정을 새로 열고 `fullops decision answer <ID> --answer \"…\" --by <사람> --sha <SHA>`로 답합니다."
                    ),
                    None,
                ),
            );
        };
        // 같은 SHA의 면제를 이미 적었으면 줄을 또 쌓지 않는다(옛 면제도 그대로 통한다)
        if !c.waived {
            let human_turn = d.extra.get("human_turn") == Some(&json!(true));
            if !human_turn {
                return halt(
                    ctx,
                    (
                        "decision",
                        format!(
                            "결정 {decision}의 답은 사람 입력을 확인하지 못한 채 기록돼 면제를 적지 않습니다. 결정을 새로 열고 lead 세션에서 사용자가 직접 답한 뒤 `fullops decision answer <ID> --answer \"…\" --sha <SHA>`로 기록합니다."
                        ),
                        None,
                    ),
                );
            }
            let _lock = lock(&v.repo)?;
            append(
                &v.repo,
                &Line {
                    t: now,
                    ev: "waive".into(),
                    id: Some(id.clone()),
                    note: Some(decision.into()),
                    metrics: Some(json!({
                        "sha": c.sha, "decided_by": by, "via": d.via, "human_turn": human_turn,
                        "violations": c.violations,
                    })),
                    ..Line::default()
                },
            )?;
            c.waived = true;
        }
    }
    let mut human = vec![format!(
        "{id} 검사({}..{}): 위반 {}건{}",
        &c.base[..c.base.len().min(12)],
        &c.sha[..12],
        c.violations.len(),
        match (&c.carried, c.waived) {
            (Some(k), _) => format!(
                "(결정 {}의 면제를 SHA {}에서 이어 받음: 위반 경로가 그대로다)",
                k.decision,
                &k.sha[..k.sha.len().min(12)]
            ),
            (None, true) => "(사람 승인으로 면제)".into(),
            (None, false) => String::new(),
        }
    )];
    human.extend(c.violations.iter().map(|x| format!("- {x}")));
    ctx.print(&human.join("\n"), json!({ "check": c }));
    Ok(match c.blocking() {
        0 => EXIT_OK,
        _ => {
            // 위반은 사람 승인을 부르는 설계된 멈춤이다(마찰 후보로 세지 않는다)
            crate::usage::set_reason("violation".into());
            EXIT_REFUSED
        }
    })
}

fn set_cmd(ctx: &Ctx, now: i64, id: String, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    const SETTABLE: &[&str] = &[
        "adopted",
        "no_effect",
        "regressed",
        "rejected",
        "refuted",
        "dropped",
        "reverted",
    ];
    // `--note`만 주면 상태를 그대로 두고 메모만 갱신한다(제안의 전달 경과 등)
    if opt(opts, "status").is_none()
        && let Some(note) = opt(opts, "note")
    {
        return note_cmd(ctx, now, id, note);
    }
    let status = opt(opts, "status")
        .filter(|s| SETTABLE.contains(s))
        .ok_or_else(|| {
            CliError::Usage(format!(
                "--status는 {} 가운데 하나입니다.",
                SETTABLE.join("·")
            ))
        })?;
    let (note, evidence) = (opt(opts, "note"), opt(opts, "evidence"));
    if matches!(status, "refuted" | "regressed") && note.is_none() {
        return Err(CliError::Usage(format!(
            "{status}에는 왜 틀렸는지 `--note`가 필요합니다(다음 회차의 교훈이 됩니다)."
        )));
    }
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let reverting = status == "reverted"
        && matches!(item.status.as_str(), "no_effect" | "regressed" | "adopted");
    // 정정: 닫힌 판정을 지우지 않고 새 판정 사건을 덧붙인다. 사유와 근거가 모두 있어야 하고 판정 검사는 그대로 받는다
    let superseding = opts.contains_key("supersede") && item.closed_at.is_some();
    if superseding && (note.is_none() || evidence.is_none() || item.status == status) {
        return Err(CliError::Usage(format!(
            "정정(`--supersede`)에는 지금({})과 다른 상태, 정정 사유 `--note`, 근거 `--evidence`가 모두 필요합니다.",
            item.status
        )));
    }
    if item.closed_at.is_some() && !reverting && !superseding {
        return halt(
            ctx,
            (
                "closed",
                format!("{id}는 이미 {}로 닫혔습니다.", item.status),
                None,
            ),
        );
    }
    // 권한으로 버리는 과제는 사람이 승인하지 않는다: 사유를 레저에 남겨야 닫는다
    let discarding = matches!(status, "dropped" | "rejected")
        && autonomy_now(ctx, &rsi_config(ctx)?, &v.ledger)?.is_ok();
    if discarding && note.is_none() {
        return Err(CliError::Usage(format!(
            "과제 선택 권한이 켜져 있습니다. {status}에는 왜 버리는지 `--note`가 필요합니다(레저에 남아 사람이 나중에 봅니다)."
        )));
    }
    // 업스트림 제안은 이 레포에서 병합되는 것이 없다: 반영된 판을 확인한 근거로 채택한다
    let upstream_adopted = item.kind == UPSTREAM && status == "adopted";
    if upstream_adopted && evidence.is_none() {
        return Err(CliError::Usage(
            "업스트림 제안의 채택에는 반영된 판과 확인 결과(`--evidence \"<판과 확인>\"`)가 필요합니다.".into(),
        ));
    }
    let t = (item.status == "started" || superseding).then(|| track(item, &v, now));
    if matches!(status, "adopted" | "no_effect" | "regressed") && !upstream_adopted {
        let Some(t) = t.as_ref().filter(|t| t.landed_at.is_some()) else {
            return halt(
                ctx,
                (
                    "not_landed",
                    format!(
                        "{id}는 아직 병합되지 않았습니다. 판정은 병합 뒤에 합니다. 완료 보고 없이 PR이나 git으로 병합했으면 `fullops rsi land {id} --sha <병합 커밋>`으로 먼저 적습니다."
                    ),
                    None,
                ),
            );
        };
        let verdict = t.judge.as_ref().map_or("manual", |j| j.verdict);
        let refuse = |code: &'static str, why: String| halt(ctx, (code, why, None));
        // 표본이 모자란 과제는 어느 쪽으로도 닫지 않는다(근거 없는 교훈과 되돌림 후보를 만들지 않는다)
        if verdict == "pending" {
            return refuse(
                "pending",
                format!(
                    "{id}는 표본이 모자라 아직 판정할 수 없습니다. 기다리거나, 더 잴 수 없으면 `dropped`로 닫습니다."
                ),
            );
        }
        if status == "adopted" {
            if t.ungated
                && let Some(why) = item.landed.as_ref().and_then(|l| outdated(&v, &id, l))
            {
                return refuse("outdated", why);
            }
            // 검사하지 못한 변경은 채택하지 않는다
            let Some(bad) = t.check.as_ref().map(Check::blocking) else {
                return refuse(
                    "unchecked",
                    format!(
                        "{id}의 범위 검사를 하지 못했습니다(리뷰 기록도 병합 때의 검사 기록도 없습니다). 채택하지 않습니다."
                    ),
                );
            };
            if bad > 0 {
                return refuse(
                    "violation",
                    format!(
                        "{id}에 범위·누출·복잡도 위반이 {bad}건 있습니다(`fullops rsi check {id}`). 채택하지 않습니다."
                    ),
                );
            }
            match verdict {
                "within_noise" | "worse" | "costly" => {
                    return refuse(
                        "noise",
                        format!(
                            "{id}의 판정이 {verdict}입니다(노이즈 바닥 안, 악화, 또는 비용 규칙 위반). no_effect·regressed로 적습니다."
                        ),
                    );
                }
                "manual" if evidence.is_none() => {
                    return Err(CliError::Usage("신호로 잴 수 없는 과제는 완료 조건을 확인한 증거(`--evidence \"<명령과 결과>\"`)가 필요합니다.".into()));
                }
                _ => {}
            }
        }
    }
    let metrics = t.as_ref().and_then(|t| {
        (t.judge.is_some() || t.check.is_some()).then(|| {
            let mut m = serde_json::to_value(&t.judge).unwrap_or(Value::Null);
            if !m.is_object() {
                m = json!({});
            }
            m["commit"] = json!(t.check.as_ref().map(|c| &c.sha));
            m["violations"] = json!(t.check.as_ref().map(|c| &c.violations));
            m["guide_net"] = json!(t.check.as_ref().map(|c| c.guide_net));
            if t.ungated {
                m["ungated"] = json!(true);
            }
            m
        })
    });
    let note = match (note, evidence) {
        (Some(n), Some(e)) => Some(format!("{n} | 증거: {e}")),
        (n, e) => n.map(str::to_string).or(e.map(|e| format!("증거: {e}"))),
    };
    // 정정은 누가 했는지 남긴다: 세션 핸들(없으면 터미널)과, 과제 선택 권한이 켜져 있으면 에이전트 판단
    let agent_fix = superseding && autonomy_now(ctx, &rsi_config(ctx)?, &v.ledger)?.is_ok();
    let note = match superseding {
        true => note.map(|n| {
            let by = crate::cli::session_handle().unwrap_or_else(|| "터미널".into());
            let actor = if agent_fix {
                "에이전트(과제 선택 권한)"
            } else {
                "사람"
            };
            format!("정정({}→{status}, {by}, {actor}): {n}", item.status)
        }),
        false => note,
    };
    append(
        repo,
        &Line {
            t: now,
            ev: "set".into(),
            id: Some(id.clone()),
            status: Some(status.into()),
            note,
            metrics,
            autonomy: (discarding || agent_fix).then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!(
            "{id}를 {status}로 적었습니다.{}",
            match &t {
                Some(t) if t.ungated => format!(" ({UNGATED})"),
                _ => String::new(),
            }
        ),
        json!({ "id": id, "status": status }),
    );
    Ok(EXIT_OK)
}

/// 과제를 병합한 뒤 낸 릴리스를 레저에 적는다(판, 태그). lead가 부른다. 권한이 켜져 있으면 사람 승인 없이 낸 것으로 남는다.
fn release_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let (Some(version), Some(tag)) = (opt(opts, "version"), opt(opts, "tag")) else {
        return Err(CliError::Usage(
            "--version과 --tag가 모두 필요합니다.".into(),
        ));
    };
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(stop) = tampered(&ledger) {
        return halt(ctx, stop);
    }
    if ledger.item(&id).is_none() {
        return Err(CliError::Usage(format!("레저에 {id}가 없습니다.")));
    }
    let granted = autonomy_now(ctx, cfg, &ledger)?.is_ok();
    append(
        repo,
        &Line {
            t: now,
            ev: "release".into(),
            id: Some(id.clone()),
            metrics: Some(json!({ "version": version, "tag": tag })),
            autonomy: granted.then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("{id}의 릴리스를 레저에 적었습니다(판 {version}, 태그 {tag})."),
        json!({ "id": id, "version": version, "tag": tag }),
    );
    Ok(EXIT_OK)
}

/// `rsi set <ID> --note`(상태 없이): 열린 항목의 메모만 바꾸는 `note` 줄을 남긴다.
fn note_cmd(ctx: &Ctx, now: i64, id: String, note: &str) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(stop) = tampered(&ledger) {
        return halt(ctx, stop);
    }
    let item = ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    if item.closed_at.is_some() {
        let why = format!("{id}는 이미 {}로 닫혔습니다.", item.status);
        return halt(ctx, ("closed", why, None));
    }
    let status = item.status.clone();
    append(
        repo,
        &Line {
            t: now,
            ev: "note".into(),
            id: Some(id.clone()),
            note: Some(note.to_string()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("{id}의 메모를 바꿨습니다(상태 {status} 그대로)."),
        json!({ "id": id, "status": status, "note": note }),
    );
    Ok(EXIT_OK)
}

/// 드리밍의 결정적 부분. 회차 하나를 쓴다(`tick`이 방금 연 회차가 있으면 그 회차에 든다).
/// 넘친 교훈을 보관으로 내리고, LLM 단계가 쓸 재료(중복·오래된 과제·교훈 후보·근거 없는 교훈)를 낸다. 지침·규칙·코드는 건드리지 않는다.
fn dream_cmd(ctx: &Ctx, now: i64) -> Result<u8, CliError> {
    match dream_now(ctx, now)? {
        Ok((text, value)) => {
            ctx.print(&text, value);
            Ok(EXIT_OK)
        }
        Err(stop) => halt(ctx, stop),
    }
}

fn dream_now(ctx: &Ctx, now: i64) -> Result<Result<(String, Value), Stop>, CliError> {
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    let opened = ledger.cycles.last().is_some_and(|c| *c > ledger.last_dream);
    match gate(cfg, &ledger, now) {
        Err(stop) if !(opened && stop.0 == "daily_cycles") => return Ok(Err(stop)),
        _ => {}
    }
    for ev in ["cycle", "dream"].into_iter().skip(usize::from(opened)) {
        append(
            repo,
            &Line {
                t: now,
                ev: ev.into(),
                ..Line::default()
            },
        )?;
    }
    let v = see(ctx, now)?;
    let (work, overflow) = dream_work(&v, &tracks(&v, now), now);
    for id in &overflow {
        append(
            repo,
            &Line {
                t: now,
                ev: "lesson".into(),
                id: Some(id.clone()),
                status: Some("archived".into()),
                ..Line::default()
            },
        )?;
    }
    write_lessons(repo);
    let lessons = read_ledger(repo);
    let lessons = lessons.active_lessons();
    let count = |k: &str| work[k].as_array().map_or(0, Vec::len);
    let mut out = vec![format!(
        "RSI 드리밍: 중복 제안 {} · 오래된 과제 {} · 교훈 후보 {} · 의심할 전제 {} · 근거 없는 교훈 {} · 보관으로 내림 {} · 색인 {}줄",
        count("duplicates"),
        count("stale"),
        count("promote"),
        count("premises"),
        count("unfounded"),
        overflow.len(),
        lessons.len()
    )];
    out.push(cfg.level_guide().to_string());
    for (k, label) in [
        ("duplicates", "중복"),
        ("stale", "오래됨"),
        ("promote", "후보"),
        ("premises", "전제"),
        ("unfounded", "근거 없음"),
    ] {
        out.extend(
            work[k]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| format!("- {label} {w}")),
        );
    }
    Ok(Ok((
        out.join("\n"),
        json!({
            "level": cfg.level(),
            "duplicates": work["duplicates"], "stale": work["stale"], "promote": work["promote"],
            "premises": work["premises"], "unfounded": work["unfounded"], "archived": overflow, "lessons": lessons,
        }),
    )))
}

/// 교훈을 적거나(`<L-ID>` 없음) 고치거나 합치거나 내린다. LLM이 쓰는 것은 글뿐이고 근거는 여기서 확인한다.
/// 교훈의 근거가 되는 항목: 판정이 끝난 과제, 또는 버린 이유(note)를 적은 dropped 항목.
fn lesson_evidence(i: &Item) -> bool {
    i.closed_at.is_some()
        && (i.status != "dropped" || i.note.as_deref().is_some_and(|n| !n.trim().is_empty()))
}

fn lesson_cmd(
    ctx: &Ctx,
    now: i64,
    id: Option<String>,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    let old = match &id {
        Some(id) => Some(
            ledger
                .lessons
                .iter()
                .find(|l| l.id == *id)
                .ok_or_else(|| CliError::Usage(format!("교훈 {id}가 없습니다.")))?,
        ),
        None => None,
    };
    let (text, status, note) = (opt(opts, "text"), opt(opts, "status"), opt(opts, "note"));
    let evidence: Option<Vec<String>> = opt(opts, "evidence").map(|e| {
        let ids: BTreeSet<String> = e
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        ids.into_iter().collect()
    });
    let usage = |why: &str| Err(CliError::Usage(why.to_string()));
    if old.is_none() && (text.is_none() || evidence.is_none()) {
        return usage("새 교훈에는 --text와 --evidence가 필요합니다.");
    }
    if !status.is_none_or(|s| matches!(s, "active" | "retired")) {
        return usage("--status는 active·retired 가운데 하나입니다.");
    }
    if status == Some("retired") && note.is_none() {
        return usage("교훈을 내릴 때는 왜 내리는지 --note가 필요합니다.");
    }
    if text.is_some_and(|t| t.contains('\n') || t.chars().count() > LESSON_CHARS) {
        // 길이 거절은 다른 사용법 오류와 갈라 usage 기록에 남긴다(관찰 후보에서 원인을 가린다)
        crate::usage::set_case("too_long");
        return usage(&format!("교훈은 한 줄, {LESSON_CHARS}자까지입니다."));
    }
    // 근거: 판정이 끝난 과제 2건 이상(한 번의 결과는 교훈으로 올리지 않는다)
    if let Some(evidence) = &evidence {
        let judged = |id: &String| ledger.item(id).is_some_and(lesson_evidence);
        if let Some(bad) = evidence.iter().find(|id| !judged(id)) {
            return halt(
                ctx,
                (
                    "evidence",
                    format!(
                        "{bad}는 레저에서 판정이 끝난 과제나 note를 적은 dropped 항목이 아닙니다."
                    ),
                    None,
                ),
            );
        }
        if evidence.len() < 2 {
            return halt(
                ctx,
                (
                    "single",
                    "교훈은 닫힌 과제 2건 이상이 같은 것을 보였을 때만 적습니다.".into(),
                    None,
                ),
            );
        }
    }
    if let (None, Some(text)) = (old, text)
        && let Some(same) = ledger
            .active_lessons()
            .into_iter()
            .find(|l| similar(&l.text, text))
    {
        return halt(
            ctx,
            (
                "duplicate",
                format!(
                    "{}와 같은 뜻입니다. 그 교훈을 고칩니다: `fullops rsi lesson {} --text \"…\" --evidence <ID,ID>`",
                    same.id, same.id
                ),
                None,
            ),
        );
    }
    let id = id.unwrap_or_else(|| format!("L-{}", ledger.lessons.len() + 1));
    append(
        repo,
        &Line {
            t: now,
            ev: "lesson".into(),
            id: Some(id.clone()),
            title: text.map(str::to_string),
            evidence,
            // 고쳐 쓴 교훈은 색인으로 돌아온다
            status: Some(status.unwrap_or("active").to_string()),
            note: note.map(str::to_string),
            ..Line::default()
        },
    )?;
    write_lessons(repo);
    ctx.print(
        &format!("교훈 {id}를 적었습니다."),
        json!({ "id": id, "status": status.unwrap_or("active") }),
    );
    Ok(EXIT_OK)
}

// ---- 회차 기록: 회차마다 파일 하나(양식은 실행본에 내장) ----

/// 레포 안 회차 기록 폴더. 레저(`<git-common-dir>/fullops/rsi/`)와 다른 자리다(T-18은 이 자리를 막지 않는다).
const CYCLES: &str = ".fullops/rsi/cycles";
/// 기록에 싣는 레저 사건과 후보의 수.
const RECORD_SHOW: usize = 20;

/// 기본 브랜치에 들어가기를 기다리는 기록의 자리. rsi 워크트리는 분리된 HEAD라 커밋하지 않는다: `rsi land`가 옮겨 커밋한다.
fn waiting_dir(repo: &Repo) -> PathBuf {
    dir(repo).join("records")
}

/// 기다리는 기록의 파일 이름(이름순).
fn waiting(repo: &Repo) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(waiting_dir(repo))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
}

/// 회차의 이름(`<UTC 날짜>-<그날 순번>`)과 전체 순번(1부터).
fn cycle_name(cycles: &[i64], t: i64) -> (String, usize) {
    let upto = |from: i64| cycles.iter().filter(|c| (from..=t).contains(*c)).count();
    let date = super::task::date_of(t);
    (format!("{date}-{:02}", upto(today(t))), upto(i64::MIN))
}

/// 기록이 빠진 가장 최근 회차의 이름. `open`이면 방금 연 회차(아직 도는 중)는 건너뛴다.
/// 가장 최근 회차 하나만 본다(이 기능 전의 옛 회차를 모두 알리지 않는다).
fn unrecorded(ledger: &Ledger, open: bool) -> Option<String> {
    let t = *ledger.cycles.iter().rev().nth(usize::from(open))?;
    (!ledger.recorded.contains(&t)).then(|| cycle_name(&ledger.cycles, t).0)
}

/// 기록의 '한 일' 한 줄: 레저 사건, 그 ID, 근거.
fn action(l: &Line) -> Option<String> {
    let id = l.id.as_deref().unwrap_or("");
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let because =
        |label: &str, v: Option<String>| v.map(|t| format!(" — {label}: {t}")).unwrap_or_default();
    let by = match l.autonomy {
        Some(_) => "(에이전트 판단)",
        None => "",
    };
    let evidence = || {
        let m = l.metrics.as_ref()?;
        m["evidence"].as_str().map(str::to_string)
    };
    Some(match (l.ev.as_str(), l.status.as_deref()) {
        ("add", _) => format!(
            "- {} {id} ({}) {}{}",
            match l.kind.as_deref() {
                Some(UPSTREAM) => "업스트림 제안",
                _ => "제안",
            },
            text(&l.kind),
            text(&l.title),
            because("가설", l.hypothesis.clone())
        ),
        ("set", Some("started")) => format!("- 넘기기 {id}{by}{}", because("근거", l.why.clone())),
        ("set", Some("dropped")) => format!("- 버리기 {id}{by}{}", because("근거", l.note.clone())),
        ("set", Some(status)) => format!(
            "- 판정 {id} → {status}{by}{}",
            because("근거", l.note.clone().or_else(evidence))
        ),
        ("lesson", status) => format!(
            "- 교훈 {id}({}) {}",
            status.unwrap_or("고침"),
            text(&l.title)
        ),
        ("check", _) => format!(
            "- 범위 검사 {id}: 위반 {}건",
            l.metrics
                .as_ref()
                .and_then(|m| m["violations"].as_array())
                .map_or(0, Vec::len)
        ),
        ("waive", _) => format!("- 위반 면제 {id}{}", because("결정", l.note.clone())),
        ("landed", _) => format!(
            "- 병합 기록 {id}{by}: {} ({UNGATED}, 위반 {}건)",
            l.metrics
                .as_ref()
                .and_then(|m| m["sha"].as_str())
                .map_or("", |s| &s[..s.len().min(12)]),
            l.metrics
                .as_ref()
                .and_then(|m| m["violations"].as_array())
                .map_or(0, Vec::len)
        ),
        ("release", _) => format!("- 릴리스 {id}{by}: {}", released(l).unwrap_or_default()),
        ("note", _) => format!("- 메모 {id}{}", because("메모", l.note.clone())),
        ("dream", _) => "- 드리밍(레저와 교훈 정리)".into(),
        ("pause" | "resume" | "grant", _) => format!("- {}", l.ev),
        _ => return None,
    })
}

/// 양식의 `<이름>` 자리를 채운다. front matter의 값은 다시 읽어도 같은 글이 되게 `render`가 따옴표를 붙인다.
fn render_record(fields: &[(&str, String)]) -> String {
    let fill = |text: &str| {
        fields.iter().fold(text.to_string(), |t, (k, v)| {
            t.replace(&format!("<{k}>"), v)
        })
    };
    let (mut fm, body_at) =
        parse_front_matter(RSI_CYCLE_TEMPLATE).expect("내장 양식의 front matter");
    for (_, value) in &mut fm.fields {
        if let FmValue::Text(text) = value {
            *text = fill(text);
        }
    }
    // lint(DOC-003)가 보는 필드 순서로 쓴다
    fullops_core::lint_rules::ordered(&fm).render() + &fill(&RSI_CYCLE_TEMPLATE[body_at..])
}

/// 회차 기록의 서술 셋(요약, 다음, 끝난 이유). 한 줄로 접는다(front matter에도 든다).
fn narration(opts: &BTreeMap<&str, String>) -> Result<(String, String, String), CliError> {
    let need = |name: &str| {
        opt(opts, name)
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .ok_or_else(|| CliError::Usage(format!("`--{name}`이 필요합니다.")))
    };
    Ok((need("summary")?, need("next")?, need("end")?))
}

/// 이번 회차(가장 최근 `cycle` 줄)의 기록을 쓴다. 기계가 아는 칸은 레저와 관찰에서 채우고, 세션은 서술 셋(`--summary`·`--next`·`--end`)만 준다.
/// 회차마다 한 번이다(이미 기록한 회차면 `recorded`로 멈춘다).
fn record_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    let (summary, next, end) = narration(opts)?;
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let Some(&cycle) = v.ledger.cycles.last() else {
        return halt(
            ctx,
            (
                "no_cycle",
                "기록할 회차가 없습니다(`fullops rsi tick`이 회차를 적은 뒤에 실행합니다).".into(),
                None,
            ),
        );
    };
    let (name, n) = cycle_name(&v.ledger.cycles, cycle);
    // 회차마다 한 번이다: 회차를 적지 않은 빈 `tick` 뒤에 앞 회차의 기록을 덮어쓰지 않는다
    if v.ledger.recorded.contains(&cycle) {
        return halt(
            ctx,
            (
                "recorded",
                format!("회차 {name}은 이미 기록했습니다. 기록은 회차마다 한 번 씁니다."),
                None,
            ),
        );
    }
    let granted = autonomy_now(ctx, cfg, &v.ledger)?;
    let gate = match gate(cfg, &v.ledger, now) {
        Ok(()) => "go",
        Err((stop, ..)) => stop,
    };
    // 관찰: 신호 후보(이슈 조회는 하지 않는다)와 과제 수
    let found = candidates(&v.signals, prunes(&v.signals, &v.ledger), &v.ledger, now);
    let count = |status: &str| v.ledger.items.iter().filter(|i| i.status == status).count();
    let mut observed = vec![format!(
        "- 신호 후보 {}개 · 진행 중 과제 {} · 열린 제안 {}",
        found.len(),
        count("started"),
        count("proposed")
    )];
    observed.extend(found.iter().take(RECORD_SHOW).map(|c| {
        let times = c.count.map(|n| format!(", {n}건")).unwrap_or_default();
        format!("- 후보 `{}`({}{times}) {}", c.signal, c.kind, c.title)
    }));
    let (_, lines) = read_lines(repo);
    let from = lines.iter().rposition(|l| l.ev == "cycle").unwrap_or(0);
    let mut actions: Vec<String> = lines[from..].iter().filter_map(action).collect();
    if actions.is_empty() {
        actions.push("- 레저에 적은 일 없음".into());
    }
    if actions.len() > RECORD_SHOW {
        let more = actions.len() - RECORD_SHOW;
        actions.truncate(RECORD_SHOW);
        actions.push(format!("- … 외 {more}건(`fullops rsi observe --all`)"));
    }
    let seconds = cycle.rem_euclid(DAY);
    let at = format!(
        "{}T{:02}:{:02}:{:02}Z",
        super::task::date_of(cycle),
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    );
    // 회차가 시작하기 전 HEAD(첫 부모 줄기)부터 지금까지 바뀐 부분. 지도 원천이 없으면 줄이 없다
    let before = format!("--before=@{cycle}");
    let start = super::merge::git_in(
        &repo.root,
        &["rev-list", "-1", "--first-parent", &before, "HEAD"],
        std::time::Duration::from_secs(30),
    );
    let start = start.stdout_text().trim().to_string();
    let map = match start.is_empty() {
        true => Vec::new(),
        false => {
            super::review::map_lines(&repo.root, &GitCli::cli(repo.root.clone()), &start, "HEAD")
        }
    };
    if !map.is_empty() {
        observed.push(format!("- {}", map.join("\n- ")));
    }
    let text = render_record(&[
        ("이름", name.clone()),
        ("날짜", super::task::date_of(cycle)),
        ("회차", n.to_string()),
        ("시각", at),
        ("판", env!("CARGO_PKG_VERSION").into()),
        ("gate", gate.into()),
        (
            "autonomy",
            if granted.is_ok() { "agent" } else { "off" }.into(),
        ),
        (
            "권한",
            match &granted {
                Ok(g) => format!("agent(사람 승인 유닉스 초 {})", g.t),
                Err(Some(why)) => format!("off — {why}"),
                Err(None) => "off".into(),
            },
        ),
        ("관찰", observed.join("\n")),
        ("한 일", actions.join("\n")),
        ("요약", summary),
        ("끝난 이유", end),
        ("다음", next),
    ]);
    let file = format!("{name}.md");
    {
        let _lock = lock(repo)?;
        std::fs::create_dir_all(waiting_dir(repo))?;
        std::fs::write(waiting_dir(repo).join(&file), &text)?;
        append(
            repo,
            &Line {
                t: now,
                ev: "record".into(),
                note: Some(file.clone()),
                metrics: Some(json!({ "cycle": cycle })),
                ..Line::default()
            },
        )?;
    }
    // lead 세션에서 돈 회차(`handoff --self`)는 바로 커밋한다
    let landed = match ctx.caller().is_ok_and(|c| c.actor.is_lead()) {
        true => land(repo)?,
        false => 0,
    };
    let path = format!("{CYCLES}/{file}");
    ctx.print(
        &(match landed {
            0 => format!(
                "회차 기록 {name}을 적었습니다. lead가 기본 브랜치에서 `fullops rsi land`로 `{path}`에 커밋합니다(기다리는 기록 {}건).",
                waiting(repo).len()
            ),
            _ => format!("회차 기록을 `{path}`에 커밋했습니다(push하지 않았습니다)."),
        } + &map.iter().map(|l| format!("\n{l}")).collect::<String>()),
        json!({ "map": map, "record": name, "cycle": n, "path": path, "landed": landed > 0, "waiting": waiting(repo).len() }),
    );
    Ok(EXIT_OK)
}

/// 기다리는 회차 기록을 이 작업 트리의 `CYCLES`로 옮겨 기록만 담은 커밋 하나로 만든다. 새 파일만 더하므로 다른 작업과 충돌하지 않는다.
/// 커밋한 뒤에 기다리는 파일을 지운다(커밋이 실패하면 남아 다음에 다시 한다). push하지 않는다.
fn land(repo: &Repo) -> Result<usize, CliError> {
    let _lock = lock(repo)?;
    let names = waiting(repo);
    if names.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(repo.root.join(CYCLES))?;
    for name in &names {
        std::fs::copy(
            waiting_dir(repo).join(name),
            repo.root.join(CYCLES).join(name),
        )?;
    }
    let paths: Vec<String> = names.iter().map(|n| format!("{CYCLES}/{n}")).collect();
    GitCli::cli(repo.root.clone())
        .commit_only(&paths, &format!("fullops: RSI 회차 기록 {}건", names.len()))
        .map_err(|e| CliError::External(format!("회차 기록 커밋을 만들지 못했다: {e}")))?;
    for name in &names {
        let _ = std::fs::remove_file(waiting_dir(repo).join(name));
    }
    Ok(names.len())
}

fn land_cmd(ctx: &Ctx) -> Result<u8, CliError> {
    // 분리된 HEAD에 커밋하면 기록이 어느 브랜치에도 남지 않는다: 자동승인 모드의 대행도 브랜치 위에서만 한다
    let on_branch = matches!(
        fullops_store::head(ctx.repo()?)?,
        fullops_core::model::HeadRef::Branch(_)
    );
    if !ctx.caller()?.actor.is_lead() && !(on_branch && stand_in(ctx, None, "rsi land")?) {
        return halt(
            ctx,
            (
                "not_lead",
                "회차 기록은 lead 자리(기본 브랜치를 체크아웃한 작업 트리)에서 커밋합니다. 과제 선택 권한(`autonomy = agent`)이 켜져 있으면 브랜치를 체크아웃한 worker도 커밋합니다. rsi 워크트리는 분리된 HEAD라 커밋하지 않습니다.".into(),
                None,
            ),
        );
    }
    let n = land(ctx.repo()?)?;
    ctx.print(
        &match n {
            0 => "커밋할 회차 기록이 없습니다.".to_string(),
            n => format!("RSI 회차 기록 {n}건을 `{CYCLES}/`에 커밋했습니다(push하지 않았습니다)."),
        },
        json!({ "landed": n }),
    );
    Ok(EXIT_OK)
}

/// 완료 보고 없이 PR이나 git으로 병합된 과제의 병합을 레저에 적는다. 이미 원격 기본 브랜치의 첫 부모 줄기에 있는 커밋만 받는다.
/// 병합을 하거나 게이트를 대신하지 않는다: `UNGATED`로 표시하고, 범위 검사 위반이 있으면 `set adopted`가 전처럼 거절한다.
fn land_sha_cmd(ctx: &Ctx, now: i64, id: String, sha: &str) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let lead = ctx.caller()?.actor.is_lead();
    if !lead && !stand_in(ctx, Some(&id), "rsi land --sha")? {
        return halt(
            ctx,
            (
                "not_lead",
                "병합 기록은 lead 자리에서 적습니다. 과제 선택 권한(`autonomy = agent`)이 켜져 있으면 worker도 레저의 RSI 과제에 적습니다.".into(),
                None,
            ),
        );
    }
    let _lock = lock(repo)?;
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let refuse = |code: &'static str, why: String| halt(ctx, (code, why, None));
    let Some(started) = item.started_at.filter(|_| item.status == "started") else {
        return refuse(
            "status",
            format!(
                "{id}는 {}입니다. 시작한 과제의 병합만 적습니다.",
                item.status
            ),
        );
    };
    // 완료 보고가 있으면 게이트를 거치는 길이 있다
    if reported(&v.state, &id) {
        return refuse(
            "reported",
            format!("{id}에는 완료 보고가 있습니다. `fullops merge {id}`로 통합을 기록합니다."),
        );
    }
    let Some(remote) = &config.remote else {
        return refuse(
            "no_remote",
            "원격 기본 브랜치가 없어 병합을 확인하지 못합니다(`[git] remote`).".into(),
        );
    };
    let target = format!("refs/remotes/{remote}/{}", config.base);
    // 작업 트리의 설정으로 다른 원격이나 브랜치를 기본 브랜치라고 하지 못하게, 그 브랜치에 커밋된 설정과 맞춘다.
    // shortcut: 다른 브랜치에 바꾼 설정까지 커밋해 push한 것은 못 가른다, 그런 일이 보이면 원격의 HEAD 브랜치와도 맞춘다
    let same = GitCli::cli(repo.root.clone())
        .show_blobs(&[(
            target.clone(),
            fullops_core::layout::config_toml().to_string(),
        )])
        .yes()
        .and_then(|mut blobs| blobs.pop()?)
        .and_then(|text| fullops_store::parse_config(&String::from_utf8_lossy(&text)).ok())
        .is_some_and(|c| c.base == config.base && c.remote == config.remote);
    if !same {
        return refuse(
            "base_differs",
            format!(
                "작업 트리의 `[git]` base·remote가 {remote}/{}에 커밋된 설정과 다르거나 그 설정을 읽지 못했습니다.",
                config.base
            ),
        );
    }
    let absent = || {
        format!(
            "{sha}가 {remote}/{}의 첫 부모 줄기에 없습니다. `git fetch` 뒤 PR의 병합 커밋(squash 커밋이나 merge 커밋)을 줍니다.",
            config.base
        )
    };
    // 커밋 ID 꼴만 git에 넘긴다
    let hex = sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit());
    let full = hex
        .then(|| {
            GitCli::cli(repo.root.clone())
                .rev_parse(&format!("{sha}^{{commit}}"))
                .yes()
        })
        .flatten();
    let trunk = trunk(repo, &target);
    let (Some(full), Some(trunk)) = (full, trunk) else {
        return refuse("not_on_base", absent());
    };
    let Some(at) = trunk.iter().position(|c| c.sha == full.as_str()) else {
        return refuse("not_on_base", absent());
    };
    if item.landed.as_ref().is_some_and(|l| l.sha == full.as_str()) {
        return refuse("landed", format!("{id}의 병합은 이미 {sha}로 적었습니다."));
    }
    let landed_at = trunk[at].time;
    if landed_at < started {
        return refuse(
            "before_start",
            format!("{sha}는 {id}를 시작하기 전의 커밋입니다. 이 과제의 병합이 아닙니다."),
        );
    }
    if !names(&trunk[at].message, &id) {
        return refuse(
            "no_key",
            format!(
                "{sha}의 커밋 메시지에 과제 키 {id}가 없어 이 과제의 병합인지 확인하지 못합니다. PR 제목이나 병합 커밋 메시지에 과제 키를 넣어야 적을 수 있습니다."
            ),
        );
    }
    // 뒤에 올린 같은 과제의 커밋을 빼고 적지 못한다
    if let Some(newer) = trunk[..at].iter().find(|c| c.titled(&id)) {
        return refuse(
            "newer",
            format!(
                "{id}의 더 새 커밋이 있습니다: {}. 그 커밋으로 적으면 앞 커밋까지 함께 검사합니다.",
                &newer.sha[..12]
            ),
        );
    }
    let Some((first, base)) = task_base(&trunk[at..], &id, started) else {
        return refuse(
            "not_checked",
            format!("{sha}의 부모 커밋이 없어 범위를 검사하지 못했습니다."),
        );
    };
    // 과제를 시작한 뒤 들어왔지만 키가 없어 검사하지 않은 커밋
    let outside: Vec<&str> = trunk[..at]
        .iter()
        .chain(&trunk[at + first + 1..])
        .filter(|c| c.time >= started)
        .map(|c| &c.sha[..12])
        .collect();
    let checked = check_range(repo, &v.state, &v.plan_keys, item, base, full.as_str());
    let Some(c) = checked.map(|c| carry_waiver(repo, item, c)) else {
        return refuse(
            "not_checked",
            format!("{id}의 범위 검사를 하지 못했습니다(git diff 실패). 적지 않습니다."),
        );
    };
    append(
        repo,
        &Line {
            t: now,
            ev: "landed".into(),
            id: Some(id.clone()),
            note: Some(UNGATED.into()),
            metrics: Some(json!({
                "sha": c.sha, "base": c.base, "at": landed_at, "violations": c.violations, "ungated": true, "outside": outside,
            })),
            autonomy: (!lead).then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    let mut human = vec![format!(
        "{id}의 병합을 레저에 적었습니다: {}..{} ({UNGATED}: 리뷰·lint 게이트를 거쳤는지 하네스가 모릅니다). 범위 검사 위반 {}건.",
        &c.base[..c.base.len().min(12)],
        &c.sha[..12],
        c.violations.len()
    )];
    human.extend(c.violations.iter().map(|x| format!("- {x}")));
    if !outside.is_empty() {
        human.push(format!(
            "과제를 시작한 뒤 들어왔지만 제목에 {id}가 없어 검사하지 않은 커밋 {}건: {}. 이 과제의 커밋이 있으면 직접 확인합니다.",
            outside.len(),
            outside.join(", ")
        ));
    }
    if c.blocking() > 0 {
        human.push(format!(
            "위반이 있어 `adopted`로 닫지 못합니다. 사람이 승인한 결정이 있으면 `fullops rsi check {id} --decision <결정 ID>`로 면제를 적습니다."
        ));
    }
    ctx.print(
        &human.join("\n"),
        json!({ "id": id, "sha": c.sha, "ungated": true, "outside": outside, "check": c }),
    );
    Ok(EXIT_OK)
}

/// `rsi land --sha`로 적은 뒤 기본 브랜치가 달라져 그 기록으로 채택할 수 없는 이유. 적은 뒤에 올린 같은 과제의 커밋을 놓치지 않는다.
fn outdated(v: &Seen, id: &str, l: &Landed) -> Option<String> {
    let again = format!("`fullops rsi land {id} --sha <병합 커밋>`으로 다시 적습니다.");
    let seen = v.config.remote.as_ref().and_then(|remote| {
        let trunk = trunk(&v.repo, &format!("refs/remotes/{remote}/{}", v.config.base))?;
        let at = trunk.iter().position(|c| c.sha == l.sha)?;
        Some(
            trunk[..at]
                .iter()
                .find(|c| c.titled(id))
                .map(|c| c.sha.clone()),
        )
    });
    match seen {
        None => Some(format!(
            "{id}의 병합으로 적은 {}를 원격 기본 브랜치에서 찾지 못했습니다. {again}",
            l.sha
        )),
        Some(Some(newer)) => Some(format!(
            "{id}의 병합을 적은 뒤에 올린 커밋이 있습니다: {newer}. {again}"
        )),
        Some(None) => None,
    }
}

/// 기본 브랜치 첫 부모 줄기의 커밋 하나.
struct TrunkCommit {
    sha: String,
    time: i64,
    message: String,
}

/// 글에 과제 키가 낱말로 있는가(`RSI-1`은 `RSI-11`과 다르다).
fn names(text: &str, id: &str) -> bool {
    text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
        .any(|w| w == id)
}

impl TrunkCommit {
    /// 제목에 과제 키가 있는가. merge 커밋은 본문 첫 줄(GitHub의 PR 제목)도 제목으로 본다.
    /// 본문에서 언급만 한 커밋(릴리스 노트, 후속 과제)은 세지 않는다.
    fn titled(&self, id: &str) -> bool {
        let mut lines = self.message.lines().filter(|l| !l.trim().is_empty());
        let subject = lines.next().unwrap_or_default();
        names(subject, id)
            || (subject.starts_with("Merge ") && lines.next().is_some_and(|l| names(l, id)))
    }
}

/// 첫 부모 줄기의 커밋(새것부터). 읽지 못하면 `None`.
fn trunk(repo: &Repo, target: &str) -> Option<Vec<TrunkCommit>> {
    let argv = [
        "git",
        "log",
        "--no-show-signature",
        "--first-parent",
        "--format=%H %ct %B%x00",
        target,
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    let parse = |entry: &str| {
        let mut parts = entry.trim_start().splitn(3, ' ');
        Some(TrunkCommit {
            sha: parts.next().filter(|s| s.len() >= 12)?.into(),
            time: parts.next()?.parse().ok()?,
            message: parts.next().unwrap_or_default().into(),
        })
    };
    out.ok()
        .then(|| out.stdout_text().split('\0').filter_map(parse).collect())
}

/// 이 과제의 변경이 시작하는 기준과, 거기까지의 커밋 가운데 가장 앞의 자리: 병합 커밋의 첫 부모.
/// 커밋 여럿을 fast-forward로 올렸으면 과제를 시작한 뒤의, 제목에 과제 키가 있는 가장 앞 커밋까지 넓힌다.
/// 그 사이의 다른 커밋도 함께 검사한다(범위는 넓어지기만 한다).
/// shortcut: 키가 없는 앞 커밋은 못 보고 `outside`로 알리기만 한다, 그런 누락이 실제로 보이면 기준을 인자로 받는다
fn task_base<'a>(commits: &'a [TrunkCommit], id: &str, started: i64) -> Option<(usize, &'a str)> {
    let first = commits
        .iter()
        .rposition(|c| c.time >= started && c.titled(id))
        .unwrap_or(0);
    commits.get(first + 1).map(|c| (first, c.sha.as_str()))
}

fn pause_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    let minutes: i64 = opt(opts, "minutes")
        .and_then(|m| m.parse().ok())
        .filter(|m| *m > 0)
        .ok_or_else(|| CliError::Usage("--minutes에 1 이상의 분을 적습니다.".into()))?;
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let until = now + minutes * 60;
    append(
        repo,
        &Line {
            t: now,
            ev: "pause".into(),
            until: Some(until),
            note: opt(opts, "reason").map(str::to_string),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("RSI를 {minutes}분(유닉스 초 {until}까지) 멈춥니다."),
        json!({ "until": until }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superseded_reviews_are_not_counted() {
        let review = |head: &str| ReviewResult {
            head: head.into(),
            ..Default::default()
        };
        // a(reject) → b(accept)로 대체, c는 갈래가 달라 남는다
        let older = |x: &str, y: &str| x == "a" && y == "b";
        let kept = current_reviews(
            vec![(review("a"), 1), (review("b"), 2), (review("c"), 3)],
            older,
        );
        let heads: Vec<&str> = kept.iter().map(|(r, _)| r.head.as_str()).collect();
        assert_eq!(heads, ["b", "c"]);
        // 조상 관계를 모르면 모두 센다
        assert_eq!(
            current_reviews(vec![(review("a"), 1), (review("b"), 2)], |_, _| false).len(),
            2
        );
    }

    fn line(t: i64, ev: &str, id: &str, status: &str) -> Line {
        Line {
            t,
            ev: ev.into(),
            id: (!id.is_empty()).then(|| id.into()),
            status: (!status.is_empty()).then(|| status.into()),
            signal: Some(format!("lint:{id}")),
            component: Some("lint".into()),
            hypothesis: Some(format!("가설 {id}")),
            ..Line::default()
        }
    }

    #[test]
    fn streak_counts_trailing_failures_after_resume() {
        let lines = vec![
            line(1, "add", "RSI-1", ""),
            line(2, "add", "RSI-2", ""),
            line(3, "add", "RSI-3", ""),
            line(4, "set", "RSI-1", "adopted"),
            line(5, "set", "RSI-2", "rejected"),
            line(6, "set", "RSI-3", "no_effect"),
        ];
        let ledger = Ledger::fold(&lines);
        assert_eq!(ledger.streak(), 2);
        let cfg = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        assert_eq!(gate(&cfg, &ledger, 10).unwrap_err().0, "failures");
        let mut resumed = lines.clone();
        resumed.push(line(7, "resume", "", ""));
        assert!(gate(&cfg, &Ledger::fold(&resumed), 10).is_ok());
        assert_eq!(
            gate(&RsiConfig::default(), &ledger, 10).unwrap_err().0,
            "disabled"
        );
    }

    #[test]
    fn gate_stops_on_pause_and_daily_cycles() {
        let cfg = RsiConfig {
            enabled: true,
            max_cycles_per_day: 2,
            ..RsiConfig::default()
        };
        let day = 100 * DAY;
        let pause = Line {
            t: day,
            ev: "pause".into(),
            until: Some(day + 600),
            ..Line::default()
        };
        assert_eq!(
            gate(&cfg, &Ledger::fold(&[pause]), day + 60).unwrap_err().0,
            "paused"
        );
        let cycles = vec![
            line(day - 10, "cycle", "", ""),
            line(day + 1, "cycle", "", ""),
            line(day + 2, "cycle", "", ""),
        ];
        let (stop, _, resume) = gate(&cfg, &Ledger::fold(&cycles), day + 3).unwrap_err();
        assert_eq!((stop, resume), ("daily_cycles", Some(day + DAY)));
        assert!(gate(&cfg, &Ledger::fold(&cycles[..2]), day + 3).is_ok());
    }

    #[test]
    fn refusals_split_by_reason_and_old_lines_stay_whole() {
        let dir = std::env::temp_dir().join(format!("fullops-rsi-reason-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        };
        let usage = repo.shared().join("usage");
        std::fs::create_dir_all(&usage).unwrap();
        let now = 400 * DAY;
        let t = now - 60;
        let text = [
            json!({"cli": "lint", "exit": 2, "t": t}),
            json!({"cli": "lint", "exit": 2, "reason": "DOC-003", "t": t}),
            json!({"cli": "lint", "exit": 2, "reason": "DOC-003", "t": t}),
            json!({"cli": "lint", "exit": 2, "reason": "dirty-tree", "t": t}),
        ]
        .map(|v| v.to_string())
        .join("\n");
        std::fs::write(
            usage.join(format!("{}.jsonl", super::super::date_of(t))),
            text,
        )
        .unwrap();
        let mut s = Signals::default();
        from_usage(&repo, now, &mut s);
        assert_eq!(s.count("refuse:lint", 0, now), 1);
        assert_eq!(s.count("refuse:lint:DOC-003", 0, now), 2);
        assert_eq!(s.count("refuse:lint:dirty-tree", 0, now), 1);
        // 판정은 옛 신호에 사유별 하위 신호를 이어 센다(`refuse:lint-x` 같은 이웃은 빼고)
        s.push("refuse:lint-x".into(), t, 5, String::new);
        assert_eq!(s.count_family("refuse:lint", 0, now), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_level_sets_kinds_default_task_cap_and_web_research() {
        let at = |level: u8, max: u32| RsiConfig {
            level,
            max_tasks_per_day: max,
            ..RsiConfig::default()
        };
        // 기본은 레벨 2: 레벨 도입 전과 같은 갈래·상한
        let base = RsiConfig::default();
        assert_eq!((base.level(), base.tasks_per_day()), (2, 2));
        assert!(base.kinds().contains(&"feature") && !base.web_research());
        assert_eq!((at(1, 0).tasks_per_day(), at(3, 0).tasks_per_day()), (1, 6));
        assert!(!at(1, 0).kinds().contains(&"feature") && at(3, 0).web_research());
        // 적은 상한이 레벨 기본값보다 먼저, 범위 밖 레벨은 끝으로
        assert_eq!(
            (at(3, 4).tasks_per_day(), at(9, 0).level(), at(0, 0).level()),
            (4, 3, 1)
        );
        // 작업 트리에서 레벨을 올려도 커밋된 쪽이 남는다
        let kept = tighter(Some(at(2, 0)), &at(3, 0));
        assert_eq!((kept.level, kept.tasks_per_day()), (2, 2));
    }

    #[test]
    fn a_scope_violation_stop_is_not_a_refusal_candidate() {
        assert!(designed_stop("rsi", Some("check"), Some("violation")));
        // 사유 없이 적힌 옛 줄(other)은 그대로 거절로 센다
        assert!(!designed_stop("rsi", Some("check"), Some("other")));
    }

    #[test]
    fn designed_stops_are_not_refusals() {
        let dir = std::env::temp_dir().join(format!("fullops-rsi-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        };
        let usage = repo.shared().join("usage");
        std::fs::create_dir_all(&usage).unwrap();
        let now = 400 * DAY;
        let t = now - 60;
        let lines = [
            json!({"cli": "rsi", "sub": "gate", "exit": 2, "reason": "idle", "t": t}),
            json!({"cli": "rsi", "sub": "tick", "exit": 2, "reason": "paused", "t": t}),
            json!({"cli": "rsi", "sub": "check", "exit": 2, "reason": "not_checked", "t": t}),
            json!({"cli": "rsi", "sub": "tick", "exit": 2, "reason": "busy", "t": t}),
            json!({"cli": "merge", "exit": 2, "reason": "M-04:auto", "t": t}),
            json!({"cli": "merge", "exit": 2, "reason": "M-04:proceed", "t": t}),
            json!({"cli": "merge", "exit": 2, "reason": "M-04", "t": t}),
        ];
        let text = lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(
            usage.join(format!("{}.jsonl", super::super::date_of(t))),
            text,
        )
        .unwrap();
        let mut s = Signals::default();
        from_usage(&repo, now, &mut s);
        assert_eq!(s.count("refuse:rsi:idle", 0, now), 0);
        assert_eq!(s.count("refuse:rsi:paused", 0, now), 1);
        assert_eq!(s.count("refuse:rsi:not_checked", 0, now), 0);
        assert_eq!(s.count("refuse:rsi:busy", 0, now), 0);
        assert_eq!(s.count("refuse:merge:M-04:auto", 0, now), 0);
        assert_eq!(s.count("refuse:merge:M-04:proceed", 0, now), 0);
        // 실제 반려는 그대로 센다
        assert_eq!(s.count("refuse:merge:M-04", 0, now), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn candidates_count_only_failing_lint_codes_and_reasoned_cli_errors() {
        let dir = std::env::temp_dir().join(format!("fullops-rsi-warn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        };
        let usage = repo.shared().join("usage");
        std::fs::create_dir_all(&usage).unwrap();
        let now = 400 * DAY;
        let t = now - 60;
        let fail = json!({"lint": {"DOC-003": 1, "SIZE-002": 1}, "errors": {"DOC-003": 1}, "passed": false, "t": t});
        let old = json!({"lint": {"OLD-1": 1}, "passed": false, "t": t});
        let mut lines = vec![fail.clone(), fail, old.clone(), old];
        for reason in ["usage", "usage", "usage", "R-02"] {
            lines.push(json!({"cli": "done", "exit": 1, "reason": reason, "t": t}));
        }
        for _ in 0..3 {
            lines.push(json!({"cli": "merge", "exit": 1, "t": t}));
            lines.push(json!({"cli": "merge", "exit": 2, "t": t}));
        }
        let text = lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(
            usage.join(format!("{}.jsonl", super::super::date_of(t))),
            text,
        )
        .unwrap();
        let mut s = Signals::default();
        from_usage(&repo, now, &mut s);
        let found = candidates(&s, Vec::new(), &Ledger::default(), now);
        let names: Vec<&str> = found.iter().map(|c| c.signal.as_str()).collect();
        // WARNING 코드는 빠지고, `errors`가 없는 옛 줄은 함께 찍힌 코드를 센다
        assert!(
            names.contains(&"lint:DOC-003") && names.contains(&"lint:OLD-1"),
            "{names:?}"
        );
        assert!(!names.contains(&"lint:SIZE-002"), "{names:?}");
        // 사유 없는 CLI 오류·거절은 후보가 아니고, 남은 후보에는 사유별 건수가 붙는다
        assert!(!names.iter().any(|n| n.contains("merge")), "{names:?}");
        let done = found.iter().find(|c| c.signal == "cli:done").unwrap();
        assert!(
            done.title.ends_with("(사유: R-02 1, usage 3)"),
            "{}",
            done.title
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refusal_candidates_break_down_by_case_and_positional_count() {
        let dir = std::env::temp_dir().join(format!("fullops-rsi-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        };
        let usage = repo.shared().join("usage");
        std::fs::create_dir_all(&usage).unwrap();
        let now = 400 * DAY;
        let t = now - 60;
        let mut lines = Vec::new();
        for (case, args) in [("none", 1), ("none", 1), ("many", 1), ("none", 0)] {
            lines.push(json!({"cli": "merge", "exit": 2, "reason": "M-02", "case": case, "args": args, "t": t}));
        }
        // 갈래가 적히기 전의 옛 줄도 건수에는 든다
        lines.push(json!({"cli": "merge", "exit": 2, "reason": "M-02", "t": t}));
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(
            usage.join(format!("{}.jsonl", super::super::date_of(t))),
            text.join("\n"),
        )
        .unwrap();
        let mut s = Signals::default();
        from_usage(&repo, now, &mut s);
        let found = candidates(&s, Vec::new(), &Ledger::default(), now);
        let merge = found
            .iter()
            .find(|c| c.signal == "refuse:merge:M-02")
            .unwrap();
        assert_eq!(merge.count, Some(5));
        assert!(
            merge
                .title
                .ends_with("(갈래: many/인자1 1, none/인자0 1, none/인자1 2)"),
            "{}",
            merge.title
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unrecorded_recent_cycle_keeps_the_gate_busy() {
        let mut ledger = Ledger::default();
        assert_eq!(busy(&ledger, 1000), None);
        ledger.cycles.push(1000);
        assert_eq!(busy(&ledger, 1000 + 60), Some(1000));
        assert_eq!(
            busy(&ledger, 1000 + BUSY_WINDOW),
            None,
            "오래된 회차는 끝난 것으로 본다"
        );
        ledger.recorded.insert(1000);
        assert_eq!(busy(&ledger, 1000 + 60), None, "기록한 회차");
    }

    #[test]
    fn dropped_items_with_a_note_count_as_lesson_evidence() {
        let mut i = item();
        assert!(!lesson_evidence(&i), "열린 항목");
        i.closed_at = Some(1);
        i.status = "dropped".into();
        i.note = None;
        assert!(!lesson_evidence(&i), "note 없는 dropped");
        i.note = Some("--help 탐색이라 고칠 것 없음".into());
        assert!(lesson_evidence(&i));
        i.status = "no_effect".into();
        i.note = None;
        assert!(lesson_evidence(&i));
    }

    fn signals(times: &[i64]) -> Signals {
        let mut s = Signals::default();
        for t in times {
            s.push("lint:E1".into(), *t, 2, || "lint E1 실패".into());
        }
        s
    }

    fn item() -> Item {
        Item {
            id: "RSI-1".into(),
            kind: "improve".into(),
            component: "lint".into(),
            title: String::new(),
            hypothesis: String::new(),
            done_when: String::new(),
            signal: Some("lint:E1".into()),
            status: "started".into(),
            added_at: 0,
            started_at: Some(0),
            closed_at: None,
            note: None,
            metrics: None,
            checked: None,
            waived: None,
            waiver: None,
            why: None,
            autonomous: false,
            released: None,
            released_at: None,
            landed: None,
        }
    }

    /// 하루에 활동 한 번, `from`일 전부터 `to`일 뒤까지(넘긴 날 = 병합한 날 = `landed`).
    fn active(mut s: Signals, landed: i64, from: i64, to: i64) -> Signals {
        s.activity = (-from..to).map(|d| landed + d * DAY + 1).collect();
        s
    }

    /// RSI-40: 릴리스 기록이 있으면 '뒤' 창과 판정 대기가 릴리스 시각에서 시작한다. 병합과 릴리스 사이 사건·활동은 세지 않는다.
    #[test]
    fn the_after_window_starts_at_the_release() {
        let landed = 100 * DAY;
        let release = landed + 3 * DAY;
        let mut it = item();
        it.started_at = Some(landed);
        let before: Vec<i64> = (0..20).map(|i| landed - DAY * (i + 1)).collect();
        // 병합과 릴리스 사이 10건(옛 실행본이 낸 사건)과 릴리스 뒤 1건
        let mut events = before.clone();
        events.extend((0..10).map(|i| landed + 1 + i * 6 * 3600));
        events.push(release + DAY);
        let s = active(signals(&events), landed, 28, 15);
        let now = landed + 14 * DAY;
        let merged_only = verdict(&s, &it, landed, now);
        assert_eq!(merged_only.after, Some(11));
        assert_eq!(merged_only.since, Some(landed));
        it.released_at = Some(release);
        let j = verdict(&s, &it, landed, now);
        assert_eq!((j.after, j.since), (Some(1), Some(release)), "{j:?}");
        // 활동량도 릴리스 뒤 11일치만 센다: 기대 20·11/28
        assert!(
            (j.expected.unwrap() - 20.0 * 11.0 / 28.0).abs() < 0.5,
            "{j:?}"
        );
        // 판정 대기 7일도 릴리스부터 센다
        assert_eq!(
            verdict(&s, &it, landed, release + 6 * DAY).verdict,
            "pending"
        );
    }

    #[test]
    fn verdict_compares_rates_per_activity_with_two_sided_noise_floor() {
        let landed = 100 * DAY;
        let now = landed + 14 * DAY;
        let mut it = item();
        it.started_at = Some(landed);
        // 기준 28일 20건, 뒤 14일 0건: 기대 10, δ = 2·√(10·1.5) ≈ 7.7
        let before: Vec<i64> = (0..20).map(|i| landed - DAY * (i + 1)).collect();
        let quiet = active(signals(&before), landed, 28, 15);
        let j = verdict(&quiet, &it, landed, now);
        assert_eq!(j.verdict, "improved", "{j:?}");
        assert!((j.expected.unwrap() - 10.0).abs() < 0.5 && j.delta.unwrap() > 7.0);
        // 뒤에도 8건: 노이즈 안
        let mut same = before.clone();
        same.extend((0..8).map(|i| landed + DAY * (i + 1)));
        assert_eq!(
            verdict(&active(signals(&same), landed, 28, 15), &it, landed, now).verdict,
            "within_noise"
        );
        // 한쪽 분산만 세던 옛 바닥(2·√10 ≈ 6.3)으로는 개선이던 차이(기대 10, 실제 3)가 이제 노이즈다
        let mut seven = before.clone();
        seven.extend((0..3).map(|i| landed + DAY * (i + 1)));
        assert_eq!(
            verdict(&active(signals(&seven), landed, 28, 15), &it, landed, now).verdict,
            "within_noise"
        );
        // 기준 8건: 0건이 되어도 바닥을 못 넘는다. 효과 없음이 아니라 기다린다
        assert_eq!(
            verdict(
                &active(signals(&before[..8]), landed, 28, 15),
                &it,
                landed,
                now
            )
            .verdict,
            "pending"
        );
        // 7일이 안 됐다
        assert_eq!(
            verdict(&quiet, &it, landed, landed + DAY).verdict,
            "pending"
        );
        // 병합 뒤 일을 쉬었다(활동 1회): 0건이어도 개선이 아니다
        let idle = active(signals(&before), landed, 28, 1);
        assert_eq!(verdict(&idle, &it, landed, now).verdict, "pending");
        // 활동 기록이 없으면 비율을 못 잡는다
        assert_eq!(
            verdict(&signals(&before), &it, landed, now).verdict,
            "pending"
        );
        // 기준 2건이던 신호가 뒤에 12건: 표본이 작아도 악화는 잡는다
        let mut worse = before[..2].to_vec();
        worse.extend((0..12).map(|i| landed + DAY * (i + 1)));
        assert_eq!(
            verdict(&active(signals(&worse), landed, 28, 15), &it, landed, now).verdict,
            "worse"
        );
        // 구현 기간(넘긴 뒤 병합 전)의 사건은 기준에 넣지 않는다
        let mut late = item();
        late.started_at = Some(landed - 5 * DAY);
        let j = verdict(&quiet, &late, landed, now);
        assert_eq!(j.before, Some(15), "{j:?}");
        // 과제당 배정이 1에서 3으로 늘면 비용 규칙에 걸린다
        let mut costly = quiet;
        costly.dispatches = vec![
            ("A".into(), landed - DAY),
            ("B".into(), landed + DAY),
            ("B".into(), landed + DAY),
            ("B".into(), landed + DAY),
        ];
        assert_eq!(verdict(&costly, &it, landed, now).verdict, "costly");
        let mut issue = item();
        issue.signal = Some("issue:7".into());
        assert_eq!(
            verdict(&signals(&before), &issue, landed, now).verdict,
            "manual"
        );
    }

    #[test]
    fn note_lines_keep_status_and_replace_note() {
        let note = Line {
            note: Some("lead에게 넘김".into()),
            ..line(2, "note", "E1", "")
        };
        let l = Ledger::fold(&[line(1, "add", "E1", ""), note]);
        let item = l.item("E1").unwrap();
        assert_eq!(
            (item.status.as_str(), item.note.as_deref()),
            ("proposed", Some("lead에게 넘김"))
        );
        assert!(item.closed_at.is_none() && item.started_at.is_none());
    }

    #[test]
    fn dropped_signals_count_only_events_after_closing() {
        let now = 100 * DAY;
        let mut s = signals(&[now - 3 * DAY, now - 2 * DAY]);
        let closed = now - DAY;
        let dropped = Ledger::fold(&[
            line(1, "add", "E1", ""),
            line(closed, "set", "E1", "dropped"),
        ]);
        assert!(candidates(&s, Vec::new(), &dropped, now).is_empty());
        // 닫은 뒤 새 사건이 생기면 그 사건 수로 다시 나온다
        s.push("lint:E1".into(), now - 2, 2, || "lint E1 실패".into());
        s.push("lint:E1".into(), now - 1, 2, || "lint E1 실패".into());
        let found = candidates(&s, Vec::new(), &dropped, now);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].count, Some(2));
        // 사건 수가 없는 후보(이슈)도 dropped면 빠진다
        let issue = Candidate {
            signal: "lint:E1".into(),
            kind: "fix",
            title: "이슈".into(),
            count: None,
        };
        let none = signals(&[]);
        assert!(candidates(&none, vec![issue], &dropped, now).is_empty());
    }

    #[test]
    fn candidates_skip_held_signals_noise_and_tried_areas_when_stalled() {
        let now = 100 * DAY;
        let mut s = signals(&[now - DAY, now - 2 * DAY]);
        s.push("cli:merge".into(), now - DAY, 3, || "x".into());
        let found = candidates(&s, Vec::new(), &Ledger::default(), now);
        // cli:merge는 1건이라 바닥(3) 아래다
        assert_eq!(
            found.iter().map(|c| c.signal.as_str()).collect::<Vec<_>>(),
            ["lint:E1"]
        );
        let held = Ledger::fold(&[line(1, "add", "E1", "")]);
        assert!(candidates(&s, Vec::new(), &held, now).is_empty());
        let rejected = Ledger::fold(&[line(1, "add", "E1", ""), line(2, "set", "E1", "rejected")]);
        assert_eq!(candidates(&s, Vec::new(), &rejected, now).len(), 1);
        // 정체: lint 영역에서 세 번 실패했으면 아직 안 건드린 영역(review)만 낸다
        let mut stalled = Vec::new();
        for (n, id) in ["X1", "X2", "X3"].iter().enumerate() {
            stalled.push(line(n as i64 * 2 + 1, "add", id, ""));
            stalled.push(line(n as i64 * 2 + 2, "set", id, "rejected"));
        }
        s.push("review:src".into(), now - DAY, 2, || "r".into());
        s.push("review:src".into(), now - DAY, 2, || "r".into());
        let found = candidates(&s, Vec::new(), &Ledger::fold(&stalled), now);
        assert_eq!(
            found.iter().map(|c| c.signal.as_str()).collect::<Vec<_>>(),
            ["review:src"]
        );
    }

    #[test]
    fn new_top_level_tests_in_an_existing_file_are_not_violations() {
        let keys = BTreeSet::new();
        let m = [('M', "crates/fullops/tests/flow.rs".to_string())];
        let head = "--- a/crates/fullops/tests/flow.rs\n+++ b/crates/fullops/tests/flow.rs\n";
        let added = format!(
            "{head}@@ -10,0 +11,6 @@\n+#[test]\n+fn new_one() {{\n+    let x = f(1);\n+    assert_eq!(x, 2);\n+}}\n+\n"
        );
        assert_eq!(violations(&m, &added, &keys).0, Vec::<String>::new());
        // 기존 함수 본문에 줄을 넣거나 지우면 계속 위반이다
        let inside = format!("{head}@@ -12,0 +13,1 @@\n+    if skip {{ return; }}\n");
        assert_eq!(violations(&m, &inside, &keys).0.len(), 1);
        let cut =
            format!("{head}@@ -12,1 +12,1 @@\n-    assert_eq!(x, 2);\n+    assert!(x > 0);\n");
        assert_eq!(violations(&m, &cut, &keys).0.len(), 1);
        // 닫는 괄호로 시작하거나 짝이 안 맞는 덩어리(함수 경계를 넘나든다)도 위반이다
        let shifted = format!("{head}@@ -12,0 +13,3 @@\n+}}\n+\n+fn other() {{\n");
        assert_eq!(violations(&m, &shifted, &keys).0.len(), 1);
    }

    #[test]
    fn violations_cover_scope_tests_leak_and_complexity() {
        let changes = vec![
            ('M', ".fullops/fullops.toml".to_string()),
            ('M', "crates/x/tests/a.rs".to_string()),
            ('A', "crates/x/tests/b.rs".to_string()),
            ('M', "src/lib.rs".to_string()),
        ];
        let diff = "--- a/plugin/skills/fullops-work/SKILL.md\n+++ b/plugin/skills/fullops-work/SKILL.md\n@@ -1,0 +2,2 @@\n+KL-12 과제처럼 하면 된다.\n+이슈 #42를 따른다.\n";
        let keys: BTreeSet<String> = ["KL-12".to_string()].into();
        let (found, net) = violations(&changes, diff, &keys);
        assert_eq!(net, 2);
        assert_eq!(found.len(), 5, "{found:?}");
        assert!(found[0].contains("fullops.toml"));
        assert!(found[1].contains("tests/a.rs"));
        let clean = "+++ b/plugin/skills/x/SKILL.md\n@@ -1 +1 @@\n-옛 줄\n+새 줄\n";
        assert_eq!(
            violations(&[('M', "src/lib.rs".into())], clean, &keys),
            (Vec::new(), 0)
        );
        // 문장 끝 과제 키, 이슈 URL, 커밋 SHA, 지운 인라인 시험. 줄 수는 그대로라 복잡도 위반은 없다
        let sly = "+++ b/AGENTS.md\n@@ -1,3 +1,3 @@\n-a\n-b\n-c\n+전례는 KL-12.\n+github.com/o/r/issues/42 참고\n+커밋 3e714423abcd 처럼\n+++ b/src/lib.rs\n@@ -9 +8,0 @@\n-    #[test]\n";
        let (found, net) = violations(&[('M', "src/lib.rs".into())], sly, &keys);
        assert_eq!(net, 0);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[3].contains("src/lib.rs"));
        // 시험을 옮기기만 했거나 색 코드·목차 링크는 걸리지 않는다
        let fine = "+++ b/AGENTS.md\n@@ -1,2 +1,2 @@\n-a\n-b\n+색은 #003D94, [목차](#3-규칙)\n+expr/2\n+++ b/src/lib.rs\n@@ -9 +9 @@\n-    #[test]\n+    #[tokio::test]\n";
        assert_eq!(violations(&[], fine, &keys), (Vec::new(), 0));
    }

    #[test]
    fn working_tree_config_can_tighten_brakes_but_not_loosen_them() {
        let committed = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        let loose = RsiConfig {
            enabled: true,
            max_cycles_per_day: 99,
            max_consecutive_failures: 99,
            ..RsiConfig::default()
        };
        assert_eq!(tighter(Some(committed.clone()), &loose), committed);
        assert!(!tighter(Some(committed.clone()), &RsiConfig::default()).enabled);
        assert_eq!(tighter(None, &loose), loose);
    }

    fn agent() -> RsiConfig {
        RsiConfig {
            enabled: true,
            autonomy: RsiAutonomy::Agent,
            ..RsiConfig::default()
        }
    }

    /// `rsi resume --autonomy agent`가 적는 줄(`append`가 `prev`를 잇는다).
    fn grant(t: i64, base: &str, sha: &str) -> Line {
        Line {
            prev: Some(GENESIS.into()),
            ..grant_line(t, base, sha)
        }
    }

    #[test]
    fn autonomy_listens_only_to_the_committed_key() {
        let off = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        // 커밋된 값과 작업 트리 값이 모두 agent일 때만 켜진다
        assert_eq!(
            tighter(Some(agent()), &agent()).autonomy,
            RsiAutonomy::Agent
        );
        // 작업 트리에서만 켠 값(커밋 전)은 듣지 않는다
        assert_eq!(
            tighter(Some(off.clone()), &agent()).autonomy,
            RsiAutonomy::Off
        );
        // 커밋된 값을 못 읽으면 브레이크와 달리 꺼짐이다
        assert_eq!(tighter(None, &agent()).autonomy, RsiAutonomy::Off);
        // 끄는 것은 커밋 없이도 바로 듣는다
        assert_eq!(tighter(Some(agent()), &off).autonomy, RsiAutonomy::Off);
        // 기본은 꺼짐이고, 모르는 값은 설정 오류다
        assert_eq!(RsiConfig::default().autonomy, RsiAutonomy::Off);
        let parse = |v: &str| serde_json::from_value::<RsiConfig>(json!({ "autonomy": v }));
        assert_eq!(parse("agent").unwrap().autonomy, RsiAutonomy::Agent);
        assert!(parse("yolo").is_err());
    }

    #[test]
    fn autonomy_needs_a_human_grant_bound_to_the_commit() {
        let clean = |_: &Grant| Some(false);
        let granted = Ledger::fold(&[grant(5, "main", "abc123")]);
        assert_eq!(autonomy(&agent(), &granted, "main", clean).unwrap().t, 5);
        // 설정이 꺼져 있으면 승인이 있어도 꺼짐이고 알릴 것도 없다
        let off = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        assert_eq!(autonomy(&off, &granted, "main", clean), Err(None));
        // 커밋만 있고 사람의 승인이 없다(에이전트가 스스로 커밋해 켠 경우)
        let why = |r: Result<&Grant, Option<String>>| r.unwrap_err().unwrap();
        assert!(
            why(autonomy(&agent(), &Ledger::default(), "main", clean)).contains("승인 기록이 없다")
        );
        // 승인 뒤 키 줄을 건드린 커밋(껐다가 다시 켠 경우), 다른 기본 브랜치, git 실패, 끊긴 레저는 모두 꺼짐이다
        assert!(why(autonomy(&agent(), &granted, "main", |_| Some(true))).contains("건드린 커밋"));
        assert!(why(autonomy(&agent(), &granted, "other", clean)).contains("기본 브랜치"));
        assert!(why(autonomy(&agent(), &granted, "main", |_| None)).contains("확인하지 못했다"));
        let broken = Ledger {
            broken: Some("3번째 줄".into()),
            ..Ledger::fold(&[grant(5, "main", "abc123")])
        };
        assert!(why(autonomy(&agent(), &broken, "main", clean)).contains("사슬"));
        // 승인 줄은 `resume`이 아니다: 브레이크를 풀지 않는다
        assert_eq!(granted.resumed_at, 0);
        // 브레이크만 푼 `resume`은 승인을 건드리지 않고, 끊긴 사슬을 확인한 `resume`은 그 앞의 승인을 거둔다
        let resumed = |status: &str| {
            Ledger::fold(&[grant(5, "main", "abc123"), line(6, "resume", "", status)]).grant
        };
        assert!(resumed("").is_some());
        assert_eq!(resumed("tampered"), None);
        // 사슬에 이어지지 않은 줄(사슬 앞에 끼운 줄)은 승인이 아니다
        let loose = Ledger::fold(&[grant_line(5, "main", "abc123")]);
        assert_eq!(loose.grant, None);
    }

    #[test]
    fn autonomy_keeps_brakes_and_scope_check() {
        let cfg = agent();
        let mut lines = vec![
            grant(1, "main", "abc123"),
            line(2, "add", "RSI-1", ""),
            line(3, "add", "RSI-2", ""),
            line(4, "set", "RSI-1", "no_effect"),
            line(5, "set", "RSI-2", "regressed"),
        ];
        // 연속 실패 브레이크
        assert_eq!(
            gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
            "failures"
        );
        lines.push(line(6, "resume", "", ""));
        // 한도 대기
        lines.push(Line {
            until: Some(5000),
            ..line(7, "pause", "", "")
        });
        assert_eq!(
            gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
            "paused"
        );
        // 하루 회차 상한
        let cycles: Vec<Line> = (0..cfg.max_cycles_per_day as i64)
            .map(|t| line(t, "cycle", "", ""))
            .collect();
        assert_eq!(
            gate(&cfg, &Ledger::fold(&cycles), 10).unwrap_err().0,
            "daily_cycles"
        );
        // 작업 트리에서 상한을 풀어도 커밋된 쪽이 남는다(권한이 켜져 있어도)
        let loose = RsiConfig {
            max_tasks_per_day: 99,
            max_in_flight: 99,
            ..agent()
        };
        let kept = tighter(Some(agent()), &loose);
        assert_eq!((kept.max_tasks_per_day, kept.max_in_flight), (2, 1));
        // RSI 과제가 자기 권한 설정을 바꾸면 범위 검사 위반이다(사람 승인 필요)
        let (found, _) = violations(
            &[('M', ".fullops/fullops.toml".into())],
            "",
            &BTreeSet::new(),
        );
        assert!(found[0].contains("보호 경로"), "{found:?}");
    }

    #[test]
    fn agent_choices_leave_their_reason_in_the_ledger() {
        let lines = [
            line(1, "add", "RSI-1", ""),
            Line {
                why: Some("사건 수가 가장 많다".into()),
                autonomy: Some("agent".into()),
                ..line(2, "set", "RSI-1", "started")
            },
            line(3, "add", "RSI-2", ""),
            Line {
                note: Some("RSI-1과 같은 원인".into()),
                autonomy: Some("agent".into()),
                ..line(4, "set", "RSI-2", "dropped")
            },
            line(5, "add", "RSI-3", ""),
            line(6, "set", "RSI-3", "started"),
            line(7, "set", "RSI-1", "adopted"),
        ];
        let l = Ledger::fold(&lines);
        let (picked, dropped, plain) = (&l.items[0], &l.items[1], &l.items[2]);
        // 닫은 뒤에도 선택 근거가 남는다
        assert_eq!(picked.why.as_deref(), Some("사건 수가 가장 많다"));
        assert!(picked.autonomous && dropped.autonomous && !plain.autonomous);
        assert!(judged(picked).contains("선택 근거: 사건 수가 가장 많다"));
        assert!(judged(dropped).contains("닫은 사유: RSI-1과 같은 원인"));
        assert_eq!(judged(plain), "");
        // 넘기는 본문: 권한이 켜졌을 때만 lead에게 묻지 말라고 적는다. 사람 승인 항목은 어느 쪽에도 남는다
        let g = Grant {
            t: 9,
            base: "main".into(),
            sha: "abc123".into(),
        };
        let (on, off) = (
            handoff_body(plain, Some(&g), None),
            handoff_body(plain, None, None),
        );
        assert!(on.contains("과제 선택 권한") && on.contains("묻지 않고"));
        assert!(!off.contains("과제 선택 권한"));
        assert!(on.contains("사람 승인: 운영 배포") && off.contains("사람 승인: 운영 배포"));
        // 권한이 켜졌을 때만 사람을 기다리지 않는다. 안전 근거 한 줄은 어느 쪽에도 있다
        assert!(on.contains("사람을 기다리지 않기") && !off.contains("사람을 기다리지 않기"));
        assert!(on.contains("--status rejected") && on.contains("리뷰 면제는 그때도 사람만"));
        assert!(on.contains("증명함/못 함") && off.contains("증명함/못 함"));
    }

    #[test]
    fn a_worker_stands_in_for_lead_records_only_with_autonomy() {
        let clean = |_: &Grant| Some(false);
        let ledger = Ledger::fold(&[grant(5, "main", "abc123"), line(6, "add", "RSI-1", "")]);
        // 허용: 권한이 듣고, 키가 레저의 RSI 과제다(키 없는 `rsi land`도)
        assert!(may_stand_in(
            &agent(),
            &ledger,
            "main",
            Some("RSI-1"),
            clean
        ));
        assert!(may_stand_in(&agent(), &ledger, "main", None, clean));
        // 거절: 권한 꺼짐, 승인 없음, 레저에 없는 키, 끊긴 레저
        let off = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        assert!(!may_stand_in(&off, &ledger, "main", Some("RSI-1"), clean));
        let unapproved = Ledger::fold(&[line(6, "add", "RSI-1", "")]);
        assert!(!may_stand_in(&agent(), &unapproved, "main", None, clean));
        assert!(!may_stand_in(
            &agent(),
            &ledger,
            "main",
            Some("OTHER-1"),
            clean
        ));
        let broken = Ledger {
            broken: Some("3번째 줄".into()),
            ..Ledger::fold(&[grant(5, "main", "abc123"), line(6, "add", "RSI-1", "")])
        };
        assert!(!may_stand_in(&agent(), &broken, "main", None, clean));
    }

    #[test]
    fn merge_and_release_are_delegated_only_with_autonomy() {
        let g = Grant {
            t: 9,
            base: "main".into(),
            sha: "abc123".into(),
        };
        let how = "docs/build.md의 릴리스 워크플로";
        // 권한이 꺼져 있으면 릴리스 절차가 적혀 있어도 맡기지 않는다
        let off = handoff_body(&item(), None, Some(how));
        assert!(!off.contains("병합과 릴리스") && off.contains("기본 동작 변경, 외부 공개, 시험"));
        // 켜져 있고 절차가 있으면 병합·push와 릴리스까지, 절차가 없으면 병합까지다
        let on = handoff_body(&item(), Some(&g), Some(how));
        assert!(on.contains("묻지 않고 `fullops merge RSI-1`") && on.contains(how));
        assert!(on.contains("`fullops rsi release RSI-1 --version <판> --tag <태그>`"));
        // 레포의 태그·GitHub 릴리스는 배포본이라 릴리스에 든다
        assert!(on.contains("GitHub 릴리스와 그 자산은 배포본"));
        let merge_only = handoff_body(&item(), Some(&g), None);
        assert!(merge_only.contains("병합까지만") && !merge_only.contains("rsi release"));
        // 운영 배포, 외부 공개 채널 게시, 범위 검사 위반의 면제는 그대로 사람 승인이다
        for body in [&on, &merge_only] {
            assert!(body.contains("사람 승인: 운영 배포") && body.contains("외부 공개 채널 게시"));
            assert!(body.contains("채널 게시(마켓플레이스·공지·다른 채널)"));
            assert!(body.contains("`fullops rsi check RSI-1 --decision <결정 ID>`"));
        }
        // 릴리스 절차는 커밋된 값만 듣는다: 작업 트리에서 고치거나 지운 값, 못 읽은 커밋은 없음이다
        let with = |release: Option<&str>| RsiConfig {
            release: release.map(str::to_string),
            ..agent()
        };
        let heard = |c: Option<&str>, t: Option<&str>| tighter(Some(with(c)), &with(t)).release;
        assert_eq!(heard(Some(how), Some(how)).as_deref(), Some(how));
        assert_eq!(heard(Some(how), Some("다른 절차")), None);
        assert_eq!(heard(Some(how), None), None);
        assert_eq!(heard(None, Some(how)), None);
        assert_eq!(tighter(None, &with(Some(how))).release, None);
        // 릴리스는 레저 줄로 남아 과제와 회차 기록에 나온다(판, 태그)
        let release = Line {
            t: 3,
            ev: "release".into(),
            id: Some("RSI-1".into()),
            metrics: Some(json!({ "version": "1.2.3", "tag": "v1.2.3" })),
            autonomy: Some("agent".into()),
            ..Line::default()
        };
        let l = Ledger::fold(&[line(1, "add", "RSI-1", ""), release.clone()]);
        assert_eq!(
            l.items[0].released.as_deref(),
            Some("판 1.2.3, 태그 v1.2.3")
        );
        assert_eq!(
            action(&release).unwrap(),
            "- 릴리스 RSI-1(에이전트 판단): 판 1.2.3, 태그 v1.2.3"
        );
    }

    #[test]
    fn prune_deletion_needs_no_decision_card_only_with_autonomy() {
        let g = Grant {
            t: 9,
            base: "main".into(),
            sha: "abc123".into(),
        };
        let prune = Item {
            kind: "prune".into(),
            ..item()
        };
        let card = "지우기 전에 결정 카드로 사람 승인";
        // 권한이 꺼져 있으면 전처럼 삭제 전에 사람 승인이다
        let off = handoff_body(&prune, None, None);
        assert!(off.contains(card) && off.contains("운영 배포, 파일 삭제, 기본 동작 변경"));
        // 켜져 있으면 프루닝의 삭제만 맡긴다: 되돌릴 수 있는 레포 안 파일로 좁히고 나머지 사람 승인은 남는다
        let on = handoff_body(&prune, Some(&g), None);
        assert!(!on.contains(card) && on.contains("결정 카드 없이 지웁니다"));
        assert!(
            on.contains("git이 추적하는 레포 안 파일뿐") && on.contains("범위 검사가 막습니다")
        );
        assert!(on.contains("사람 승인: 운영 배포, 기본 동작 변경, 외부 공개 채널 게시"));
        // 프루닝이 아닌 과제의 파일 삭제는 권한이 켜져도 사람 승인이다
        let other = handoff_body(&item(), Some(&g), None);
        assert!(other.contains("운영 배포, 파일 삭제, 기본 동작 변경"));
        // 보호 경로와 기존 시험의 삭제는 어느 쪽이든 범위 검사 위반이다
        let gone = [
            ('D', "crates/fullops-core/src/rules/tool.rs".to_string()),
            ('D', "crates/fullops/tests/flow.rs".to_string()),
        ];
        assert_eq!(violations(&gone, "", &BTreeSet::new()).0.len(), 2);
    }

    #[test]
    fn archived_tasks_still_count_as_dispatches_and_rework() {
        let task: ArchivedTask = serde_json::from_value(json!({
            "key": "KL-1", "role": "dev", "sha": null, "received_at": 50, "landed_at": 60,
            "dispatches": [
                {"purpose": "build", "started_at": 10, "reason": null},
                {"purpose": "fix", "started_at": 20, "reason": "conflict"},
                {"purpose": "fix", "started_at": 30, "reason": "limit"},
                {"purpose": "build", "started_at": 40, "reason": null, "sub": true},
            ],
            "failed": [15, 25],
        }))
        .unwrap();
        let mut s = Signals::default();
        from_archive(&[task], &mut s);
        // 하위 배정은 세지 않고, 외부 요인(limit)은 신호로 내지 않는다
        assert_eq!(s.exposure(0, 100), 3);
        assert_eq!(s.cost(0, 100), Some(3.0));
        assert_eq!(s.count("rework:dev", 0, 100), 2);
        assert_eq!(s.count("reassign:conflict", 0, 100), 1);
        assert_eq!(s.count("reassign:limit", 0, 100), 0);
        // 병합 전에 받은 실패 보고도 병합 뒤에 센다
        assert_eq!(s.count("failed:dev", 0, 100), 2);
    }

    #[test]
    fn repeated_check_is_not_recorded_twice_and_waiver_names_who_answered() {
        let mut lines = vec![line(1, "add", "RSI-1", "")];
        let c = Check {
            sha: "abc".into(),
            base: "def".into(),
            violations: vec!["보호 경로 변경: x".into()],
            guide_net: 0,
            waived: false,
            carried: None,
        };
        assert!(!c.recorded(Ledger::fold(&lines).item("RSI-1").unwrap()));
        lines.push(Line {
            t: 2,
            ev: "check".into(),
            id: Some("RSI-1".into()),
            metrics: Some(json!({"sha": "abc", "base": "def"})),
            ..Line::default()
        });
        let ledger = Ledger::fold(&lines);
        let item = ledger.item("RSI-1").unwrap();
        assert!(c.recorded(item));
        // 수정본(다른 SHA)은 새 줄이다
        let fixed = Check {
            sha: "fff".into(),
            ..c.clone()
        };
        assert!(!fixed.recorded(item));

        let decision = |by: Value, via: Value| -> fullops_core::model::Decision {
            serde_json::from_value(json!({
                "id": "D001", "status": "answered", "key": "RSI-1", "question": "q",
                "asked_at": 1, "origin": "user", "sha": null, "expires_at": null,
                "answer": "진행", "decided_by": by, "via": via, "closed_at": 2,
            }))
            .unwrap()
        };
        assert_eq!(
            approver(&decision(json!("kim"), json!("user"))).as_deref(),
            Some("kim")
        );
        // `--by` 없이 답했으면 답이 들어온 길을 적는다. 그것도 없으면 면제하지 않는다
        assert_eq!(
            approver(&decision(Value::Null, json!("user"))).as_deref(),
            Some("user")
        );
        assert_eq!(approver(&decision(json!(" "), Value::Null)), None);
    }

    #[test]
    fn similar_catches_reworded_hypotheses_only() {
        let a = "lint E1 실패는 스킬 문서가 형식을 안 알려 줘서 생긴다";
        assert!(similar(
            a,
            "lint E1 실패는 스킬문서가 형식을 안 알려줘서 생긴다."
        ));
        assert!(!similar(
            a,
            "리뷰 지적은 handover에 완료 조건이 없어서 생긴다"
        ));
        assert!(!similar("", ""));
    }

    #[test]
    fn ledger_folds_lessons_checks_and_dreams() {
        let lesson =
            |t: i64, id: &str, text: Option<&str>, ev: &[&str], status: Option<&str>| Line {
                t,
                ev: "lesson".into(),
                id: Some(id.into()),
                title: text.map(str::to_string),
                evidence: (!ev.is_empty()).then(|| ev.iter().map(|e| e.to_string()).collect()),
                status: status.map(str::to_string),
                ..Line::default()
            };
        let mut lines = vec![
            line(1, "add", "RSI-1", ""),
            line(2, "cycle", "", ""),
            lesson(3, "L-1", Some("하나"), &["RSI-1", "RSI-2"], None),
            lesson(4, "L-2", Some("둘"), &["RSI-1", "RSI-2", "RSI-3"], None),
            line(5, "dream", "", ""),
            line(6, "cycle", "", ""),
            lesson(7, "L-1", None, &[], Some("archived")),
        ];
        lines.push(Line {
            t: 8,
            ev: "check".into(),
            id: Some("RSI-1".into()),
            metrics: Some(json!({"sha": "abc", "base": "def"})),
            ..Line::default()
        });
        lines.push(Line {
            t: 9,
            ev: "waive".into(),
            id: Some("RSI-1".into()),
            metrics: Some(json!({"sha": "abc"})),
            ..Line::default()
        });
        let l = Ledger::fold(&lines);
        assert_eq!(l.last_dream, 5);
        assert_eq!(l.cycles_since(l.last_dream + 1), 1);
        // 보관으로 내린 교훈은 글과 근거를 지킨 채 색인에서 빠진다
        let active: Vec<&str> = l.active_lessons().iter().map(|x| x.id.as_str()).collect();
        assert_eq!(active, ["L-2"]);
        assert_eq!(l.lessons[0].text, "하나");
        assert!(l.cited("RSI-2") && !l.cited("RSI-9"));
        let item = l.item("RSI-1").unwrap();
        assert_eq!(item.checked, Some(("abc".into(), "def".into())));
        assert_eq!(item.waived.as_deref(), Some("abc"));
        // 근거가 많은 교훈이 색인 앞이다. 넘친 뒤쪽이 보관 후보다
        let many: Vec<Line> = (0..LESSON_MAX + 2)
            .map(|n| {
                let ev: Vec<&str> = ["RSI-1", "RSI-2", "RSI-3"][..2 + usize::from(n == 5)].to_vec();
                lesson(n as i64, &format!("L-{n}"), Some("글"), &ev, None)
            })
            .collect();
        let l = Ledger::fold(&many);
        let order = l.active_lessons();
        assert_eq!(order[0].id, "L-5");
        let overflow: Vec<&str> = order
            .iter()
            .skip(LESSON_MAX)
            .map(|x| x.id.as_str())
            .collect();
        assert_eq!(overflow, ["L-1", "L-0"]);
    }

    fn seen(lines: &[Line]) -> Seen {
        let text = "schema = 2\napplied_version = \"2.6.0\"\nmode = \"coor\"\nrouting = \"legacy\"\ntest_level = \"lite\"\nparallel = \"on\"\n\n[git]\nbase = \"main\"\n\n[roles.dev]\nbranch = \"fullops/dev\"\nkind = \"worker\"\n";
        let nowhere = PathBuf::from("fullops-rsi-test-nowhere");
        Seen {
            repo: Repo {
                root: nowhere.clone(),
                git_dir: nowhere.clone(),
                common_dir: nowhere,
            },
            config: fullops_store::parse_config(text).expect("valid"),
            state: State::default(),
            rows: Vec::new(),
            plan_keys: ["RSI-1".to_string(), "RSI-2".to_string()].into(),
            ledger: Ledger::fold(lines),
            signals: Signals::default(),
        }
    }

    #[test]
    fn dream_marks_duplicates_stale_candidates_and_unfounded_lessons() {
        let now = 100 * DAY;
        let closed = |t: i64, id: &str, status: &str| Line {
            note: Some("왜".into()),
            metrics: Some(json!({"verdict": "within_noise", "before": 9})),
            ..line(t, "set", id, status)
        };
        let mut lines = vec![
            // RSI-1·RSI-2: 넘겼고 판정이 끝났고 PLANS.md에 있다. 같은 구성요소·같은 결과
            line(1, "add", "RSI-1", ""),
            line(2, "set", "RSI-1", "started"),
            closed(3, "RSI-1", "no_effect"),
            line(4, "add", "RSI-2", ""),
            line(5, "set", "RSI-2", "started"),
            closed(6, "RSI-2", "no_effect"),
            // RSI-3: 넘겼다고 적혔지만 원본 기록 어디에도 없다
            line(7, "add", "RSI-3", ""),
            line(8, "set", "RSI-3", "started"),
            closed(9, "RSI-3", "no_effect"),
            // RSI-4: 46일째 열린 제안. RSI-5: RSI-1과 가설이 같은 열린 제안
            line(now - 46 * DAY, "add", "RSI-4", ""),
            line(now - DAY, "add", "RSI-5", ""),
        ];
        lines.last_mut().unwrap().hypothesis = Some("가설 RSI-1".into());
        lines[9].hypothesis = Some("전혀 다른 이야기".into());
        let v = seen(&lines);
        let (work, overflow) = dream_work(&v, &[], now);
        assert!(overflow.is_empty());
        assert_eq!(work["duplicates"][0]["id"], "RSI-5");
        assert_eq!(work["duplicates"][0]["of"], "RSI-1");
        assert_eq!(work["stale"][0]["id"], "RSI-4");
        assert_eq!(work["promote"].as_array().unwrap().len(), 1, "{work}");
        assert_eq!(work["promote"][0]["evidence"], json!(["RSI-1", "RSI-2"]));
        assert_eq!(work_count(&work, &overflow), 3);
        // 교훈: 근거가 확인된 것은 조용하고, 원본 기록에 없는 과제를 든 것은 표시된다
        let lesson = |id: &str, ev: [&str; 2]| Line {
            t: 50,
            ev: "lesson".into(),
            id: Some(id.into()),
            title: Some("글".into()),
            evidence: Some(ev.iter().map(|e| e.to_string()).collect()),
            ..Line::default()
        };
        lines.push(lesson("L-1", ["RSI-1", "RSI-2"]));
        lines.push(lesson("L-2", ["RSI-1", "RSI-3"]));
        let (work, _) = dream_work(&seen(&lines), &[], now);
        let unfounded = work["unfounded"].as_array().unwrap();
        assert_eq!(unfounded.len(), 1, "{work}");
        assert_eq!(unfounded[0]["id"], "L-2");
        assert!(
            unfounded[0]["problems"][0]
                .as_str()
                .unwrap()
                .contains("RSI-3")
        );
        // 교훈이 근거로 든 과제는 다시 후보로 내지 않는다
        assert!(work["promote"].as_array().unwrap().is_empty());
        assert!(work["premises"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dream_names_premises_of_repeated_failures_on_one_signal() {
        let same = |t: i64, ev: &str, id: &str, status: &str| Line {
            signal: Some("lint:E1".into()),
            ..line(t, ev, id, status)
        };
        let lines = vec![
            same(1, "add", "RSI-1", ""),
            same(2, "set", "RSI-1", "rejected"),
            same(3, "add", "RSI-2", ""),
            same(4, "set", "RSI-2", "no_effect"),
            // 다른 신호의 실패와 같은 신호의 채택은 묶지 않는다
            line(5, "add", "RSI-3", ""),
            line(6, "set", "RSI-3", "rejected"),
            same(7, "add", "RSI-4", ""),
            same(8, "set", "RSI-4", "adopted"),
        ];
        let (work, _) = dream_work(&seen(&lines), &[], 100 * DAY);
        let premises = work["premises"].as_array().unwrap();
        assert_eq!(premises.len(), 1, "{work}");
        assert_eq!(premises[0]["signal"], "lint:E1");
        assert_eq!(premises[0]["evidence"], json!(["RSI-1", "RSI-2"]));
    }

    /// `append`가 쓰는 대로 사슬을 이은 레저 글.
    fn chained(lines: &[Line]) -> String {
        let mut text = String::new();
        for line in lines {
            let line = Line {
                prev: Some(tip(&text)),
                ..line.clone()
            };
            text.push_str(&serde_json::to_string(&line).unwrap());
            text.push('\n');
        }
        text
    }

    #[test]
    fn chain_break_finds_edited_removed_inserted_and_cut_lines() {
        let lines = [
            line(1, "add", "RSI-1", ""),
            line(2, "cycle", "", ""),
            Line {
                until: Some(999),
                ..line(3, "pause", "", "")
            },
        ];
        let text = chained(&lines);
        let head = tip(&text);
        assert_eq!(chain_break(&text, Some(&head)), None);
        assert_eq!(chain_break(&text, Some(&format!("{head}\n"))), None);
        assert_eq!(chain_break("", None), None);
        let rows: Vec<&str> = text.lines().collect();
        let join = |rows: &[&str]| rows.iter().map(|r| format!("{r}\n")).collect::<String>();
        // 가운데 줄을 고치거나 지우면 그 다음 줄에서, 손으로 쓴 줄을 끼우면 그 줄에서 끊긴다
        let edited = text.replace("\"ev\":\"cycle\"", "\"ev\":\"resume\"");
        assert_eq!(
            chain_break(&edited, Some(&head)).as_deref(),
            Some("3번째 줄")
        );
        let removed = join(&[rows[0], rows[2]]);
        assert_eq!(
            chain_break(&removed, Some(&head)).as_deref(),
            Some("2번째 줄")
        );
        let forged = join(&[rows[0], rows[1], "{\"t\":9,\"ev\":\"resume\"}", rows[2]]);
        assert_eq!(
            chain_break(&forged, Some(&head)).as_deref(),
            Some("3번째 줄")
        );
        // 끝 줄(대기)을 잘라 내면 사슬은 맞아도 `ledger.head`와 어긋난다. head를 지워도 같다
        let cut = join(&rows[..2]);
        assert!(chain_break(&cut, Some(&head)).is_some_and(|at| at.contains("ledger.head")));
        assert!(chain_break(&text, None).is_some());
        // 사람이 `resume`하면 그 앞의 끊김은 확인한 것으로 본다. 그 뒤에 또 끊기면 다시 잡는다
        let mut fixed = removed.clone();
        let resume = Line {
            prev: Some(tip(&fixed)),
            ..line(4, "resume", "", "")
        };
        fixed.push_str(&format!("{}\n", serde_json::to_string(&resume).unwrap()));
        assert_eq!(chain_break(&fixed, Some(&tip(&fixed))), None);
        let again = format!("{fixed}{{\"t\":5,\"ev\":\"cycle\"}}\n");
        assert_eq!(
            chain_break(&again, Some(&tip(&again))).as_deref(),
            Some("4번째 줄")
        );

        // 2.6.0의 사슬 없는 레저는 그대로 받고, 2.7.0이 처음 이은 줄부터 본다
        let old = "{\"t\":1,\"ev\":\"add\",\"id\":\"RSI-1\"}\n{\"t\":2,\"ev\":\"cycle\"}\n";
        assert_eq!(chain_break(old, None), None);
        let first = Line {
            prev: Some(tip(old)),
            ..line(3, "cycle", "", "")
        };
        let mixed = format!("{old}{}\n", serde_json::to_string(&first).unwrap());
        assert_eq!(chain_break(&mixed, Some(&tip(&mixed))), None);
        let legacy_after = format!("{mixed}{{\"t\":4,\"ev\":\"cycle\"}}\n");
        assert!(chain_break(&legacy_after, Some(&tip(&legacy_after))).is_some());
        // 사슬 줄을 모두 잘라 내 2.6.0 레저처럼 보이게 하거나 레저를 통째로 지워도 남은 head와 어긋난다
        assert!(chain_break(old, Some(&tip(&mixed))).is_some());
        assert!(chain_break("", Some(&tip(&mixed))).is_some());

        // 끊긴 레저는 브레이크다
        let cfg = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        let broken = Ledger {
            broken: Some("2번째 줄".into()),
            ..Ledger::default()
        };
        assert_eq!(gate(&cfg, &broken, 10).unwrap_err().0, "tampered");
    }

    #[test]
    fn handoff_goes_to_open_lead_run_then_fixed_address_and_idles_without_either() {
        let fixed = RsiConfig {
            lead: Some("term_fixed".into()),
            ..RsiConfig::default()
        };
        let run = |closed: Option<i64>| State {
            runs: vec![
                serde_json::from_value(json!({
                    "id": "run_1", "owner": "lead", "coordinator": "abc",
                    "opened_at": 1, "closed_at": closed,
                }))
                .expect("run"),
            ],
            ..State::default()
        };
        // 열린 lead Run이 먼저, 닫혔으면 `[rsi] lead`, 둘 다 없으면 모른다
        assert_eq!(
            lead_address(&run(None), &fixed).as_deref(),
            Some("orca_session_id:abc")
        );
        assert_eq!(
            lead_address(&run(Some(2)), &fixed).as_deref(),
            Some("term_fixed")
        );
        assert_eq!(lead_address(&run(Some(2)), &RsiConfig::default()), None);
        // 커밋된 주소가 작업 트리 값보다 먼저다
        let tree = RsiConfig {
            lead: Some("term_tree".into()),
            ..RsiConfig::default()
        };
        assert_eq!(tighter(Some(fixed.clone()), &tree).lead, fixed.lead);
        assert_eq!(tighter(Some(RsiConfig::default()), &tree).lead, tree.lead);
        // 넘길 곳이 없어도 판정할 진행 중 과제가 있으면 회차를 연다
        let proposed = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
        assert!(idle(false, &proposed));
        assert!(!idle(true, &proposed));
        let started = Ledger::fold(&[
            line(1, "add", "RSI-1", ""),
            line(2, "set", "RSI-1", "started"),
        ]);
        assert!(!idle(false, &started));
    }

    #[test]
    fn embedded_asset_copies_are_upstream_and_held_signals_show_their_count() {
        let repo = seen(&[]).repo;
        assert!(embedded(&repo, "templates/handover.md"));
        assert!(embedded(&repo, ".fullops\\templates\\handover.md"));
        assert!(!embedded(&repo, "lint"));
        assert!(!embedded(&repo, ".fullops/guide/project.md"));
        let now = 20 * DAY;
        let s = signals(&[now - DAY, now - 2 * DAY, now - 15 * DAY]);
        assert_eq!(
            held(Some("lint:E1"), &s, now),
            " (신호 lint:E1 최근 14일 2회)"
        );
        assert_eq!(held(None, &s, now), "");
    }

    #[test]
    fn session_commands_cannot_release_brakes() {
        let cfg = RsiConfig {
            enabled: true,
            ..RsiConfig::default()
        };
        let pause = |t, until| Line {
            until: Some(until),
            ..line(t, "pause", "", "")
        };
        // 짧은 대기로 덮어써도 긴 대기가 남는다. 푸는 것은 `resume`뿐이다
        let mut lines = vec![pause(1, 5000), pause(2, 100)];
        assert_eq!(Ledger::fold(&lines).paused_until, Some(5000));
        assert_eq!(
            gate(&cfg, &Ledger::fold(&lines), 200).unwrap_err().0,
            "paused"
        );
        lines.push(line(3, "resume", "", ""));
        assert!(gate(&cfg, &Ledger::fold(&lines), 200).is_ok());

        // 실패로 닫은 과제를 `reverted`로 고쳐 적어도 연속 실패 수는 줄지 않는다
        let mut lines = vec![
            line(1, "add", "RSI-1", ""),
            line(2, "add", "RSI-2", ""),
            line(3, "set", "RSI-1", "no_effect"),
            line(4, "set", "RSI-2", "regressed"),
        ];
        assert_eq!(Ledger::fold(&lines).streak(), 2);
        lines.push(line(5, "set", "RSI-2", "reverted"));
        assert_eq!(Ledger::fold(&lines).streak(), 2);
        assert_eq!(
            gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
            "failures"
        );
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// 커밋 하나가 있는 임시 git 레포(기본 브랜치 `main`).
    fn git_repo(name: &str) -> Repo {
        let dir = std::env::temp_dir().join(format!("fullops-rsi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".fullops")).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for pair in ["user.name=t", "user.email=t@t", "commit.gpgsign=false"] {
            let (k, v) = pair.split_once('=').unwrap();
            git(&dir, &["config", k, v]);
        }
        commit(&dir, ".fullops/fullops.toml", CONFIG);
        Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        }
    }

    const CONFIG: &str = "schema = 2\napplied_version = \"2.8.0\"\nmode = \"coor\"\nrouting = \"legacy\"\ntest_level = \"lite\"\nparallel = \"on\"\n\n[git]\nbase = \"main\"\nremote = \"origin\"\n\n[roles.dev]\nbranch = \"fullops/dev\"\nkind = \"worker\"\n";

    fn commit(dir: &std::path::Path, path: &str, text: &str) -> String {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), text).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", path]);
        git(dir, &["rev-parse", "HEAD"])
    }

    #[test]
    fn a_waiver_carries_to_a_fix_round_that_leaves_the_waived_path_alone() {
        let repo = git_repo("carry");
        let a = commit(
            &repo.root,
            "tests/test_a.py",
            "def test_a():\n    assert 1\n",
        );
        let b = commit(&repo.root, "src/b.py", "x = 1\n");
        let v = "기존 시험 변경(M): tests/test_a.py(시험은 더하기만 한다)".to_string();
        let mut item = item();
        item.waived = Some(a.clone());
        item.waiver = Some(("D001".into(), vec![v.clone()]));
        let check = |sha: &str, violations: Vec<String>| Check {
            sha: sha.into(),
            base: a.clone(),
            violations,
            guide_net: 0,
            waived: false,
            carried: None,
        };
        // 위반 경로가 면제한 SHA 그대로면 이어 받는다
        let got = carry_waiver(&repo, &item, check(&b, vec![v.clone()]));
        assert_eq!(
            (got.waived, got.carried),
            (
                true,
                Some(Carried {
                    decision: "D001".into(),
                    sha: a.clone()
                })
            )
        );
        // 그 경로를 다시 바꿨거나 면제하지 않은 위반이 있으면 다시 막는다
        let c = commit(&repo.root, "tests/test_a.py", "def test_a():\n    pass\n");
        let got = carry_waiver(&repo, &item, check(&c, vec![v.clone()]));
        assert_eq!((got.waived, got.carried), (false, None));
        let other = "보호 경로 변경: .github/ci.yml(사람 승인 필요)".to_string();
        let got = carry_waiver(&repo, &item, check(&b, vec![v, other]));
        assert!(!got.waived);
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    #[test]
    fn a_direct_check_skips_commits_of_another_task_finished_in_between() {
        let repo = git_repo("others");
        let base = git(&repo.root, &["rev-parse", "HEAD"]);
        let at = |msg: &str, path: &str, text: &str| {
            commit(&repo.root, path, text);
            git(&repo.root, &["commit", "-q", "--amend", "-m", msg]);
            git(&repo.root, &["rev-parse", "HEAD"])
        };
        // 그 사이 다른 과제가 시작부터 완료 기록까지 끝났다
        let other = at(
            "install: 옛 실행본 정리 (UP-X)",
            "tests/test_b.py",
            "def test_b():\n    pass\n",
        );
        let log = format!("---\nkey: UP-X\nbase: {base}\n---\n# UP-X\n");
        let record = at(
            "fullops: 완료 기록 UP-X (dev)",
            ".fullops/tasks/UP-X/dev.r0.md",
            &log,
        );
        // 완료 기록 뒤 rebase로 SHA만 바뀌었다(같은 패치)
        git(
            &repo.root,
            &[
                "commit",
                "-q",
                "--amend",
                "--no-edit",
                "--date=2001-01-01T00:00:00",
            ],
        );
        let (before, record) = (record, git(&repo.root, &["rev-parse", "HEAD"]));
        assert_ne!(before, record);
        let mine = at("wait: 알림 (RSI-1)", "src/w.py", "x = 1\n");
        let git_cli = GitCli::cli(repo.root.clone());
        let state = recorded("UP-X", &before);
        let others = other_tasks(&repo, &git_cli, &state, "RSI-1", &base, &mine).unwrap();
        assert_eq!(others, BTreeSet::from([other, record]));
        // 자기 완료 기록은 빼지 않는다
        assert!(
            other_tasks(&repo, &git_cli, &state, "UP-X", &base, &mine)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    /// `key`의 dev 직접 작업 완료 기록이 `sha`에 있는 상태.
    fn recorded(key: &str, sha: &str) -> State {
        let mut state = State::default();
        state.completions.push(Completion {
            id: MessageId::new(format!("direct:{}", &sha[..12])).unwrap(),
            dispatch: None,
            key: Some(TaskKey::new(key).unwrap()),
            role: Some(fullops_core::model::RoleId::new("dev").unwrap()),
            branch: None,
            sha: Some(fullops_core::model::Sha::new(sha).unwrap()),
            sha_source: None,
            direct: true,
            outcome: WorkOutcome::Succeeded,
            received_at: 0,
            hold: None,
            released_hold: None,
            landed_at: None,
            drift: None,
            extra: Default::default(),
        });
        state
    }

    #[test]
    fn a_forged_completion_record_commit_still_counts_as_this_task() {
        let repo = git_repo("forged");
        let base = git(&repo.root, &["rev-parse", "HEAD"]);
        let at = |msg: &str, path: &str, text: &str| {
            commit(&repo.root, path, text);
            git(&repo.root, &["commit", "-q", "--amend", "-m", msg]);
            git(&repo.root, &["rev-parse", "HEAD"])
        };
        let log = |key: &str| format!("---\nkey: {key}\nbase: {base}\n---\n# {key}\n");
        at(
            "tests 고침",
            "tests/test_b.py",
            "def test_b():\n    assert True\n",
        );
        // 없는 키의 완료 기록, 기록과 다른 SHA의 완료 기록
        let ghost = at(
            "fullops: 완료 기록 UP-GHOST (dev)",
            ".fullops/tasks/UP-GHOST/dev.r0.md",
            &log("UP-GHOST"),
        );
        let fake = at(
            "fullops: 완료 기록 UP-X (dev)",
            ".fullops/tasks/UP-X/dev.r0.md",
            &log("UP-X"),
        );
        let mine = at("wait: 알림 (RSI-1)", "src/w.py", "x = 1\n");
        let git_cli = GitCli::cli(repo.root.clone());
        // UP-X의 기록은 다른 SHA(ghost)를 가리킨다
        let state = recorded("UP-X", &ghost);
        assert_ne!(ghost, fake);
        assert!(
            other_tasks(&repo, &git_cli, &state, "RSI-1", &base, &mine)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    #[test]
    fn item_text_shows_a_closed_item_and_its_events() {
        let item = Ledger::fold(&[
            Line {
                t: 1,
                ev: "add".into(),
                id: Some("RSI-9".into()),
                kind: Some("improve".into()),
                component: Some("rsi".into()),
                title: Some("제목".into()),
                hypothesis: Some("가설".into()),
                done_when: Some("조건".into()),
                ..Line::default()
            },
            Line {
                t: 2,
                ev: "set".into(),
                id: Some("RSI-9".into()),
                status: Some("dropped".into()),
                note: Some("이유".into()),
                ..Line::default()
            },
        ])
        .item("RSI-9")
        .cloned()
        .unwrap();
        let events = [Line {
            t: 2,
            ev: "set".into(),
            status: Some("dropped".into()),
            note: Some("이유".into()),
            ..Line::default()
        }];
        let text = item_text(&item, &events);
        assert!(
            text.starts_with("RSI-9 [dropped] 제목 (improve, rsi)"),
            "{text}"
        );
        assert!(
            text.contains("메모: 이유") && text.ends_with("- 2 set | dropped | 이유"),
            "{text}"
        );
    }

    #[test]
    fn direct_dev_check_compares_against_the_handover_base() {
        // dev 직접 작업의 완료 SHA는 기본 브랜치 위에 있다: merge-base로는 범위가 비어 보호 경로 변경을 놓친다
        let repo = git_repo("direct");
        let base = git(&repo.root, &["rev-parse", "HEAD"]);
        // 그 사이 당겨 온 다른 PR의 병합은 이 과제의 변경이 아니다
        git(&repo.root, &["checkout", "-q", "-b", "other"]);
        commit(&repo.root, ".github/ci.yml", "on: push\n");
        git(&repo.root, &["checkout", "-q", "main"]);
        git(
            &repo.root,
            &["merge", "-q", "--no-ff", "-m", "merge", "other"],
        );
        commit(
            &repo.root,
            ".fullops/fullops.toml",
            &format!("{CONFIG}\n[rsi]\nenabled = true\n"),
        );
        let log = format!("---\nkey: RSI-1\nbase: {base}\n---\n# RSI-1\n");
        let sha = commit(&repo.root, ".fullops/tasks/RSI-1/dev.r0.md", &log);
        let mut state = State::default();
        state.completions.push(
            serde_json::from_value(json!({
                "id": "direct:abc", "key": "RSI-1", "role": "dev", "sha": sha, "direct": true,
                "outcome": "succeeded", "received_at": 1,
            }))
            .expect("완료 기록"),
        );
        let config = fullops_store::parse_config(CONFIG).expect("valid");
        let ledger = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
        let item = ledger.item("RSI-1").unwrap();
        let c = check(&repo, &config, &state, &BTreeSet::new(), item).expect("검사");
        assert_eq!(c.base, base);
        assert_eq!(c.violations.len(), 1, "{c:?}");
        assert!(c.violations[0].contains("fullops.toml"), "{c:?}");
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    #[test]
    fn committed_rsi_follows_the_tracking_ref_when_local_base_is_behind() {
        let repo = git_repo("behind");
        let config = fullops_store::parse_config(CONFIG).expect("valid");
        let old = git(&repo.root, &["rev-parse", "HEAD"]);
        let new = commit(
            &repo.root,
            ".fullops/fullops.toml",
            &format!("{CONFIG}\n[rsi]\nenabled = true\n"),
        );
        // 원격에는 새 커밋이 있고 로컬 main은 그 앞에 머문다(fetch만 하고 당기지 않은 체크아웃)
        git(
            &repo.root,
            &["update-ref", "refs/remotes/origin/main", &new],
        );
        git(&repo.root, &["reset", "-q", "--hard", &old]);
        assert_eq!(base_ref(&repo, &config), "refs/remotes/origin/main");
        assert!(committed(&repo, &config).expect("커밋된 값").enabled);
        // 로컬이 앞서거나 갈라지면 로컬을 읽는다
        commit(&repo.root, "x.txt", "x");
        assert_eq!(base_ref(&repo, &config), "refs/heads/main");
        assert!(!committed(&repo, &config).expect("커밋된 값").enabled);
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    /// 뒤처진 로컬 때문에 섞인 남의 변경만 빠지고, 이 과제의 위반은 어느 경우에도 남는다.
    #[test]
    fn pending_check_skips_only_trunk_commits_from_before_the_task() {
        const TRACKING: &str = "refs/remotes/origin/main";
        let repo = git_repo("fork-point");
        let root = repo.root.clone();
        let config = fullops_store::parse_config(CONFIG).expect("valid");
        let ledger = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
        let mut item = ledger.item("RSI-1").unwrap().clone();
        let found = |item: &Item, sha: &str| {
            let mut state = State::default();
            state.completions.push(
                serde_json::from_value(json!({
                    "id": "m1", "key": "RSI-1", "role": "dev", "sha": sha,
                    "outcome": "succeeded", "received_at": 1,
                }))
                .expect("완료 기록"),
            );
            let c = check(&repo, &config, &state, &BTreeSet::new(), item).expect("검사");
            let has = |name: &str| c.violations.iter().any(|v| v.contains(name));
            (has("others.yml"), has("RSI-1.yml"))
        };
        let at = |name: &str, sha: &str| git(&root, &["update-ref", name, sha]);
        let old = git(&root, &["rev-parse", "HEAD"]);
        // 과제를 시작하기 전에 남의 변경이 원격 main에 들어갔고, 과제는 그 위에서 갈라졌다
        git(&root, &["checkout", "-q", "-b", "task"]);
        commit(&root, ".github/workflows/others.yml", "a: 1\n");
        let amend = std::process::Command::new("git")
            .current_dir(&root)
            .env("GIT_COMMITTER_DATE", "1500000000 +0000")
            .args(["commit", "-q", "--amend", "--no-edit"])
            .status();
        assert!(amend.unwrap().success());
        let others = git(&root, &["rev-parse", "HEAD"]);
        let clean = commit(&root, "src/a.rs", "fn a() {}\n");
        let bad = commit(&root, ".github/workflows/RSI-1.yml", "b: 1\n");
        let more = commit(&root, "src/b.rs", "fn b() {}\n");

        item.started_at = Some(1_600_000_000);
        // 원격 ref가 없다: 로컬과 견준다
        assert_eq!(found(&item, &clean), (true, false));
        // 로컬이 뒤처졌다: 남의 변경은 빠지고 이 과제의 위반은 남는다
        at(TRACKING, &others);
        assert_eq!(found(&item, &clean), (false, false));
        assert_eq!(found(&item, &bad), (false, true));
        // 시작하지 않은 과제는 전처럼 로컬과 견준다
        let mut proposed = item.clone();
        proposed.started_at = None;
        assert_eq!(found(&proposed, &clean), (true, false));
        // 이미 원격에 들어간 과제: 전부(fast-forward)이든 일부만이든 위반이 남는다
        at(TRACKING, &bad);
        assert_eq!(found(&item, &bad), (false, true));
        assert_eq!(found(&item, &more), (false, true));
        // 시작 시각보다 앞선 커밋이라도 과제 키가 있으면 건너뛰지 않는다
        let mut late = item.clone();
        late.started_at = Some(i64::MAX);
        assert_eq!(found(&late, &more), (false, true));
        // 병합 커밋으로 들어갔고, 그 원격을 당긴 뒤 이어서 커밋했다
        git(&root, &["checkout", "-q", "--detach", &others]);
        git(&root, &["merge", "-q", "--no-ff", "-m", "Merge", &bad]);
        at(TRACKING, "HEAD");
        assert!(found(&item, &bad).1);
        assert!(found(&item, &more).1);
        let pulled = commit(&root, "src/c.rs", "fn c() {}\n");
        assert_eq!(found(&item, &pulled), (false, true));
        git(&root, &["checkout", "-q", "task"]);
        git(&root, &["merge", "-q", "--no-ff", "-m", "Pull", TRACKING]);
        let pulled = commit(&root, "src/c.rs", "fn c() {}\n");
        assert_eq!(found(&item, &pulled), (false, true));
        // 로컬이 앞섰거나 갈라졌다: 로컬과의 갈림점이다
        at("refs/heads/main", &others);
        at(TRACKING, &old);
        assert_eq!(found(&item, &bad), (false, true));
        git(&root, &["checkout", "-q", "--detach", &old]);
        let apart = commit(&root, "y.txt", "y");
        at(TRACKING, &apart);
        assert_eq!(found(&item, &bad), (false, true));
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    #[test]
    fn cycle_record_fills_the_built_in_form_and_passes_doc_lint() {
        let fields = [
            ("이름", "2026-12-09-02".to_string()),
            ("날짜", "2026-12-09".into()),
            ("회차", "7".into()),
            ("시각", "2026-12-09T03:00:00Z".into()),
            ("판", "2.8.0".into()),
            ("gate", "go".into()),
            ("autonomy", "off".into()),
            ("권한", "off".into()),
            ("관찰", "- 신호 후보 1개".into()),
            ("한 일", "- 넘기기 RSI-3 — 근거: 가장 잦다".into()),
            ("요약", "제안 하나: \"lint\" 줄이기 #1".into()),
            ("끝난 이유", "stop: 넘긴 뒤 끝".into()),
            ("다음", "RSI-3 병합 여부".into()),
        ];
        let text = render_record(&fields);
        let path = format!("{CYCLES}/2026-12-09-02.md");
        let found = fullops_core::lint_rules::doc_findings(&path, &text, &[]);
        assert!(found.is_empty(), "{found:?}");
        let (fm, _) = parse_front_matter(&text).expect("front matter");
        assert_eq!(fm.get("summary"), Some("제안 하나: \"lint\" 줄이기 #1"));
        assert_eq!(fm.get("cycle"), Some("7"));
        for (key, value) in &fields {
            assert!(!text.contains(&format!("<{key}>")), "{key}");
            assert!(text.contains(value.as_str()), "{key}");
        }
        // 기록 폴더는 레저 자리가 아니다: T-18이 막지 않는다
        assert!(!fullops_core::shell::rsi_record(&path));
    }

    #[test]
    fn a_cycle_without_a_record_is_reported_and_records_land_as_one_commit() {
        let day = 20_000 * DAY;
        let mut lines = vec![
            line(day + 10, "cycle", "", ""),
            line(day + 20, "cycle", "", ""),
        ];
        let ledger = Ledger::fold(&lines);
        assert_eq!(
            cycle_name(&ledger.cycles, day + 20),
            ("2024-10-04-02".into(), 2)
        );
        // 방금 연 회차는 건너뛰고 그 앞 회차의 빠진 기록을 알린다
        assert_eq!(unrecorded(&ledger, true).as_deref(), Some("2024-10-04-01"));
        assert_eq!(unrecorded(&ledger, false).as_deref(), Some("2024-10-04-02"));
        lines.push(Line {
            t: day + 15,
            ev: "record".into(),
            metrics: Some(json!({ "cycle": day + 10 })),
            ..Line::default()
        });
        assert_eq!(unrecorded(&Ledger::fold(&lines), true), None);
        assert_eq!(unrecorded(&Ledger::default(), false), None);
        // 한 일: 레저 사건마다 ID와 근거
        let handed = Line {
            why: Some("가장 잦다".into()),
            autonomy: Some("agent".into()),
            ..line(1, "set", "RSI-1", "started")
        };
        assert_eq!(
            action(&handed).as_deref(),
            Some("- 넘기기 RSI-1(에이전트 판단) — 근거: 가장 잦다")
        );
        assert_eq!(action(&line(1, "cycle", "", "")), None);

        // 기다리는 기록은 기본 브랜치의 기록 폴더로 옮겨져 커밋 하나가 된다
        let repo = git_repo("land");
        std::fs::create_dir_all(waiting_dir(&repo)).unwrap();
        for name in ["2024-10-04-01.md", "2024-10-04-02.md"] {
            std::fs::write(waiting_dir(&repo).join(name), "---\ntitle: t\n---\n").unwrap();
        }
        let before = git(&repo.root, &["rev-list", "--count", "HEAD"]);
        assert_eq!(land(&repo).expect("land"), 2);
        assert_eq!(
            git(&repo.root, &["rev-list", "--count", "HEAD"]),
            "2",
            "{before}"
        );
        assert_eq!(
            git(&repo.root, &["show", "--name-only", "--format=", "HEAD"])
                .lines()
                .count(),
            2
        );
        assert!(waiting(&repo).is_empty());
        assert_eq!(land(&repo).expect("land"), 0);
        let _ = std::fs::remove_dir_all(&repo.root);
    }

    #[test]
    fn an_ungated_range_only_widens_to_keyed_commits_after_the_start() {
        let commit = |sha: &str, time: i64, message: &str| TrunkCommit {
            sha: sha.into(),
            time,
            message: message.into(),
        };
        // 새것부터. RSI-1은 10에 시작했다. 시각이 뒤섞인 커밋(d)이 끼어도 그 앞을 본다
        let log = [
            commit("f", 14, "뒤 커밋 (RSI-1)"),
            commit("e", 13, "RSI-11: 다른 과제"),
            commit("d", 3, "시계가 어긋난 커밋"),
            commit("c", 12, "Merge pull request #1 from x\n\nRSI-1: 앞 커밋"),
            commit("b", 9, "RSI-1: 시작 전 제안 문서"),
            commit("a", 1, "처음"),
        ];
        assert_eq!(task_base(&log, "RSI-1", 10), Some((3, "b")));
        assert_eq!(task_base(&log[1..], "RSI-11", 10), Some((0, "d")));
        // 제목에 키가 있는 앞 커밋이 없으면 첫 부모다. 본문의 언급으로는 넓히지 않는다
        let release = [
            commit("h", 15, "RSI-1: 병합"),
            commit("g", 14, "릴리스\n\nRSI-1을 담았다"),
            commit("f", 13, "앞"),
        ];
        assert_eq!(task_base(&release, "RSI-1", 10), Some((0, "g")));
        // 부모가 없으면 범위를 정하지 못한다
        assert_eq!(task_base(&[commit("a", 11, "RSI-1")], "RSI-1", 10), None);
    }

    #[test]
    fn a_landed_line_folds_into_the_item() {
        let line = |ev: &str, metrics: Option<Value>| Line {
            t: 5,
            ev: ev.into(),
            id: Some("RSI-1".into()),
            metrics,
            ..Line::default()
        };
        let landed = json!({"sha": "a", "base": "b", "at": 4, "violations": [], "ungated": true});
        let lines = [line("add", None), line("landed", Some(landed))];
        let folded = Ledger::fold(&lines);
        let want = Landed {
            sha: "a".into(),
            base: "b".into(),
            at: 4,
        };
        assert_eq!(folded.items[0].landed, Some(want));
        assert!(action(&lines[1]).unwrap().contains(UNGATED));
    }
}
