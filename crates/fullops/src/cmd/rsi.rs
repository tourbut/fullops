//! `fullops rsi`: RSI 모드(정규화된 재귀적 자기개선 루프)의 결정적 부분(설계 8.16절).
//! 관찰·브레이크·레저·범위 검사만 한다. 후보 고르기와 구현은 LLM(스킬 `fullops-rsi`)과 기존 lead 흐름이 한다. `state.json`은 읽기만 한다.
//! 레저는 `<git-common-dir>/fullops/rsi/ledger.jsonl`(덧붙이기만 하는 사건 줄)이다. 모든 워크트리가 함께 보고 커밋하지 않는다.

use super::board;
use super::hold::value;
use crate::assets::PLANS_MD;
use crate::cli::{CliError, Ctx, EXIT_OK, EXIT_REFUSED};
use fullops_core::config::RsiConfig;
use fullops_core::model::{Config, Purpose, RunOwner, State, TaskKey, WorkOutcome};
use fullops_core::review::{ReviewResult, globs};
use fullops_core::rules::{RULES, Strength};
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

const DAY: i64 = 86_400;
/// 신호를 세는 창.
const WINDOW: i64 = 14 * DAY;
/// 병합 뒤 판정까지 기다리는 최소 시간.
const JUDGE_AFTER: i64 = 7 * DAY;
/// 병합 뒤 기대 사건 수가 이보다 적으면 판정하지 않고 기다린다(2σ로 0건과 가를 수 있는 최소 표본).
const MIN_EXPECTED: f64 = 5.0;
/// 비용 규칙 ΔC ≤ β0 + β1·ΔS의 계수(RRSI 기본값).
const BETA0: f64 = 0.10;
const BETA1: f64 = 1.0;
/// 사용량 파일은 60일만 남는다. 그만큼 읽는다.
const READ_BACK: i64 = 60 * DAY;
/// 규칙 프루닝 후보를 내려면 사용량 기록이 이만큼(일 파일 수) 있어야 한다.
const PRUNE_MIN_DAYS: usize = 14;
const SHOW: usize = 8;
const PRUNE_SHOW: usize = 3;
/// 최근 닫힌 과제가 이만큼 모두 채택되지 않았으면 정체로 보고 아직 건드리지 않은 구성요소를 먼저 낸다.
const STALL: usize = 3;
const KINDS: &[&str] = &["improve", "feature", "prune"];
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
    "crates/fullops/src/cmd/rsi.rs",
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

/// 레저의 사건 한 줄. `ev`: `cycle`·`add`·`set`·`pause`·`resume`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Line {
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
}

#[derive(Debug, Default)]
struct Ledger {
    items: Vec<Item>,
    cycles: Vec<i64>,
    paused_until: Option<i64>,
    resumed_at: i64,
}

impl Ledger {
    fn fold(lines: &[Line]) -> Ledger {
        let mut l = Ledger::default();
        for line in lines {
            match line.ev.as_str() {
                "cycle" => l.cycles.push(line.t),
                "pause" => l.paused_until = line.until,
                "resume" => (l.paused_until, l.resumed_at) = (None, line.t),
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
                }),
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

    /// `resume` 뒤에 닫힌 과제를 끝에서부터 본 연속 실패 수.
    fn streak(&self) -> u32 {
        self.closed()
            .iter()
            .rev()
            .take_while(|i| i.closed_at > Some(self.resumed_at))
            .take_while(|i| FAILED.contains(&i.status.as_str()))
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

fn read_ledger(repo: &Repo) -> Ledger {
    let text = std::fs::read_to_string(dir(repo).join("ledger.jsonl")).unwrap_or_default();
    // 깨진 줄(쓰다 끊긴 끝 줄 등)은 건너뛴다
    let lines: Vec<Line> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    Ledger::fold(&lines)
}

fn append(repo: &Repo, line: &Line) -> Result<(), CliError> {
    Ok(fullops_store::append_line(
        &dir(repo).join("ledger.jsonl"),
        line,
    )?)
}

fn lock(repo: &Repo) -> Result<fullops_store::LockGuard, CliError> {
    fullops_store::lock::acquire(&dir(repo).join("lock"), fullops_store::CLI_WAIT)
        .map_err(|e| CliError::External(format!("RSI 레저 잠금: {e}")))
}

fn today(now: i64) -> i64 {
    now.div_euclid(DAY) * DAY
}

type Stop = (&'static str, String, Option<i64>);

/// 브레이크. 멈추면 (이유 코드, 글, 다시 볼 시각).
fn gate(cfg: &RsiConfig, ledger: &Ledger, now: i64) -> Result<(), Stop> {
    if !cfg.enabled {
        return Err((
            "disabled",
            "RSI 모드가 꺼져 있습니다(`fullops.toml`의 `[rsi] enabled = true`로 켭니다).".into(),
            None,
        ));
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
                "RSI 과제가 {streak}번 연속 실패했습니다(상한 {}). 사람이 레저를 보고 `fullops rsi resume`으로 풉니다.",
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
    /// 사용량 기록에서 pass·unknown 밖의 판정이 한 번이라도 난 규칙.
    fired: BTreeSet<String>,
    usage_days: usize,
    notes: Vec<String>,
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
            s.push("merge-wait".into(), c.landed_at.unwrap_or(now), 2, || {
                "완료 보고 뒤 병합까지 하루 넘게 기다린 보고".into()
            });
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
                    Some(1) => s.push(format!("cli:{cmd}"), t, 3, || {
                        format!("`fullops {cmd}`의 오류 종료")
                    }),
                    Some(2) => s.push(format!("refuse:{cmd}"), t, 5, || {
                        format!("`fullops {cmd}`의 거절(종료 2)")
                    }),
                    _ => {}
                }
            }
            if v["passed"] == json!(false) {
                for code in v["lint"].as_object().into_iter().flat_map(|m| m.keys()) {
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
fn from_reviews(repo: &Repo, s: &mut Signals) {
    let tasks = repo.root.join(".fullops").join("tasks");
    let Ok(keys) = std::fs::read_dir(tasks) else {
        return;
    };
    for key in keys.filter_map(Result::ok) {
        let Ok(heads) = std::fs::read_dir(key.path().join("reviews")) else {
            continue;
        };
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
    if s.usage_days >= PRUNE_MIN_DAYS {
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
            let n = s.count(signal, now - WINDOW, now + 1);
            (n >= meta.min).then(|| Candidate {
                signal: signal.clone(),
                kind: "improve",
                title: format!("{} 최근 14일 {n}회", meta.label),
                count: Some(n),
            })
        })
        .chain(extra)
        .filter(|c| {
            !ledger.items.iter().any(|i| {
                i.signal.as_deref() == Some(c.signal.as_str())
                    && HOLDS_SIGNAL.contains(&i.status.as_str())
            })
        })
        .collect();
    let in_area = |c: &Candidate, i: &Item| i.component == area(&c.signal);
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
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<u32>,
    /// 병합 전 비율로 본 병합 뒤 기대 사건 수.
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
        before: None,
        after: None,
        expected: None,
        delta: None,
        ds: None,
        dc: None,
    }
}

/// 병합 전 14일 비율로 기대한 수보다 병합 뒤 사건이 노이즈 바닥 δ 넘게 줄었고 비용 규칙을 지킬 때만 `improved`다.
/// δ는 포아송 분산과 병합 전 일별 사건 수의 경험 분산 가운데 큰 쪽의 2σ다(반복 실행 없이 기록으로 잰다).
fn verdict(s: &Signals, item: &Item, landed: i64, now: i64) -> Judge {
    let Some(signal) = item
        .signal
        .as_deref()
        .filter(|sg| COUNTED.contains(&area(sg)))
    else {
        return manual();
    };
    let span = now - landed;
    let before = s.count(signal, landed - WINDOW, landed);
    let after = s.count(signal, landed, now + 1);
    let expected = f64::from(before) * span as f64 / WINDOW as f64;
    let days: Vec<f64> = (0..WINDOW / DAY)
        .map(|d| {
            f64::from(s.count(
                signal,
                landed - WINDOW + d * DAY,
                landed - WINDOW + (d + 1) * DAY,
            ))
        })
        .collect();
    let mean = days.iter().sum::<f64>() / days.len() as f64;
    let var = days.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / (days.len() - 1) as f64;
    let delta = 2.0 * expected.max(var * span as f64 / DAY as f64).max(1.0).sqrt();
    let gap = expected - f64::from(after);
    let ds = (expected > 0.0).then(|| gap / expected);
    let dc = match (s.cost(landed - WINDOW, landed), s.cost(landed, now + 1)) {
        (Some(b), Some(a)) => Some((a - b) / b),
        _ => None,
    };
    let verdict = if span < JUDGE_AFTER || expected < MIN_EXPECTED {
        "pending"
    } else if gap > delta {
        if dc.unwrap_or(0.0) <= BETA0 + BETA1 * ds.unwrap_or(0.0) {
            "improved"
        } else {
            "costly"
        }
    } else if -gap > delta {
        "worse"
    } else {
        "within_noise"
    };
    Judge {
        verdict,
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
        } else if tests.is_match(path) && *status != 'A' {
            out.push(format!(
                "기존 시험 변경({status}): {path}(시험은 더하기만 한다)"
            ));
        }
    }
    let issue = fancy_regex::Regex::new(r"(?i)(이슈|issue|pr)\s*#\d+").expect("정규식");
    let (mut net, mut file) = (0i64, None::<String>);
    // shortcut: 본문 줄이 `+++ `로 시작하면 머리로 읽는다. 지침 문서에는 거의 없어서 그대로 둔다
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").map(str::to_string);
            continue;
        }
        if line.starts_with("--- ") {
            continue;
        }
        let Some(path) = file.as_deref().filter(|p| guides.is_match(p)) else {
            continue;
        };
        if line.starts_with('-') {
            net -= 1;
        } else if let Some(added) = line.strip_prefix('+') {
            net += 1;
            let words: BTreeSet<&str> = added
                .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .collect();
            if let Some(key) = keys.iter().find(|k| words.contains(k.as_str())) {
                out.push(format!(
                    "누출: {path}에 과제 키 {key}(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
            if issue.is_match(added).unwrap_or(false) {
                out.push(format!(
                    "누출: {path}에 이슈 번호(규칙은 한 사례에 맞추지 않는다)"
                ));
            }
        }
    }
    if net > 0 {
        out.push(format!(
            "복잡도: 규칙·지침 {net}줄 순증(같은 양을 정리해야 채택한다)"
        ));
    }
    (out, net)
}

/// 그 과제의 가장 최근 완료 보고 SHA를 기준과 비교한다. 병합 뒤에는 리뷰 기록의 base로 본다. 못 보면 `None`.
fn check(
    repo: &Repo,
    config: &Config,
    state: &State,
    plan_keys: &BTreeSet<String>,
    id: &str,
) -> Option<Check> {
    let c = state
        .completions
        .iter()
        .filter(|c| c.key.as_ref().is_some_and(|k| k.as_str() == id) && c.sha.is_some())
        .max_by_key(|c| c.received_at)?;
    let sha = c.sha.as_ref()?.as_str().to_string();
    let git = GitCli::cli(repo.root.clone());
    let base = match c.landed_at {
        Some(_) => review_result(repo, id, &sha)?.base,
        None => git
            .merge_base(&sha, &format!("refs/heads/{}", config.base))
            .yes()?
            .to_string(),
    };
    let changes: Vec<(char, String)> = git
        .name_status(&base, &sha)
        .yes()?
        .into_iter()
        .map(|n| (n.status, n.path))
        .collect();
    let diff = git.diff_u0(&base, &sha).yes()?;
    let mut keys: BTreeSet<String> = state.tasks.keys().map(TaskKey::to_string).collect();
    keys.extend(plan_keys.iter().cloned());
    keys.insert(id.to_string());
    let (violations, guide_net) = violations(&changes, &diff, &keys);
    Some(Check {
        sha,
        base,
        violations,
        guide_net,
    })
}

/// 시작한 RSI 과제의 자리(state.json에서 읽는다).
#[derive(Debug, Serialize)]
struct Track {
    id: String,
    title: String,
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    landed_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    judge: Option<Judge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    check: Option<Check>,
}

fn track(item: &Item, v: &Seen, now: i64) -> Track {
    let mine = |k: &Option<TaskKey>| k.as_ref().is_some_and(|k| k.as_str() == item.id);
    let completions: Vec<_> = v
        .state
        .completions
        .iter()
        .filter(|c| mine(&c.key))
        .collect();
    let landed = completions.iter().filter_map(|c| c.landed_at).max();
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
        phase,
        landed_at: landed,
        judge: landed.map(|t| verdict(&v.signals, item, t, now)),
        check: check(&v.repo, &v.config, &v.state, &v.plan_keys, &item.id),
    }
}

/// lead 세션의 Orca 주소: 열린 lead Run 가운데 가장 최근 것의 세션 핸들.
fn lead_address(state: &State) -> Option<String> {
    let handle = state
        .runs
        .iter()
        .filter(|r| r.owner == RunOwner::Lead && r.closed_at.is_none())
        .max_by_key(|r| r.opened_at)?
        .coordinator
        .clone()?;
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
    let state = fullops_store::read_state(&repo).yes().unwrap_or_default();
    let plan = fullops_store::read_plan(&repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let mut signals = Signals::default();
    from_state(&state, now, &mut signals);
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

// ---- 명령 ----

const USAGE: &str = "사용법: fullops rsi gate | tick | observe [--all] | add --kind improve|feature|prune --title \"…\" --hypothesis \"…\" --done-when \"…\" [--signal <신호>] [--component <구성요소>] | handoff <ID> [--to <주소>|--self] | check <ID> | set <ID> --status <상태> [--note \"…\"] [--evidence \"…\"] | pause --minutes <N> [--reason limit|credit] | resume";

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut verb, mut id) = (None, None);
    let mut opts: BTreeMap<&'static str, String> = BTreeMap::new();
    let (mut myself, mut all) = (false, false);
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
            Long("to") => "to",
            Long("minutes") => "minutes",
            Long("reason") => "reason",
            Long("self") => {
                myself = true;
                continue;
            }
            Long("all") => {
                all = true;
                continue;
            }
            Value(v) if verb.is_none() => {
                verb = Some(v.string()?);
                continue;
            }
            Value(v) if id.is_none() => {
                id = Some(v.string()?);
                continue;
            }
            other => return Err(other.unexpected().into()),
        };
        opts.insert(name, value(&mut args)?);
    }
    let now = fullops_store::now();
    let id = || id.clone().ok_or_else(|| CliError::Usage(USAGE.into()));
    match verb.as_deref() {
        Some("gate") => gate_cmd(ctx, now),
        Some("tick") => observe_cmd(ctx, now, true, all),
        Some("observe") => observe_cmd(ctx, now, false, all),
        Some("add") => add_cmd(ctx, now, &opts),
        Some("handoff") => handoff_cmd(ctx, now, id()?, &opts, myself),
        Some("check") => check_cmd(ctx, now, id()?),
        Some("set") => set_cmd(ctx, now, id()?, &opts),
        Some("pause") => pause_cmd(ctx, now, &opts),
        Some("resume") => {
            let repo = ctx.repo()?;
            let _lock = lock(repo)?;
            append(
                repo,
                &Line {
                    t: now,
                    ev: "resume".into(),
                    ..Line::default()
                },
            )?;
            ctx.print(
                "RSI 브레이크를 풀었습니다(한도 대기와 연속 실패 수를 지웠습니다).",
                json!({ "resumed_at": now }),
            );
            Ok(EXIT_OK)
        }
        _ => Err(CliError::Usage(USAGE.into())),
    }
}

/// 멈춤을 알리고 종료 코드 2로 끝낸다(상태는 바꾸지 않는다). Orca 자동화의 `--precheck`가 이 코드로 회차를 건너뛴다.
fn halt(ctx: &Ctx, (stop, why, resume_at): Stop) -> Result<u8, CliError> {
    ctx.print(
        &format!("RSI 멈춤[{stop}]: {why}"),
        json!({ "go": false, "stop": stop, "why": why, "resume_at": resume_at }),
    );
    Ok(EXIT_REFUSED)
}

fn gate_cmd(ctx: &Ctx, now: i64) -> Result<u8, CliError> {
    match gate(&ctx.config()?.rsi, &read_ledger(ctx.repo()?), now) {
        Err(stop) => halt(ctx, stop),
        Ok(()) => {
            ctx.print("RSI 진행 가능.", json!({ "go": true }));
            Ok(EXIT_OK)
        }
    }
}

fn observe_cmd(ctx: &Ctx, now: i64, tick: bool, all: bool) -> Result<u8, CliError> {
    let (repo, cfg) = (ctx.repo()?, &ctx.config()?.rsi);
    let _lock = if tick { Some(lock(repo)?) } else { None };
    let gated = gate(cfg, &read_ledger(repo), now);
    if tick {
        if let Err(stop) = gated {
            return halt(ctx, stop);
        }
        append(
            repo,
            &Line {
                t: now,
                ev: "cycle".into(),
                ..Line::default()
            },
        )?;
    }
    let mut v = see(ctx, now)?;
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
    let proposed: Vec<&Item> = v
        .ledger
        .items
        .iter()
        .filter(|i| i.status == "proposed")
        .collect();
    let can_propose = gated.is_ok()
        && started_today < cfg.max_tasks_per_day
        && in_flight < cfg.max_in_flight
        && (!candidates.is_empty() || !proposed.is_empty());
    let next = match (judge.is_empty(), can_propose) {
        (false, _) => "judge",
        (true, true) => "propose",
        (true, false) => "stop",
    };
    // 교훈: 반증되거나 나빠진 가설. 다음 회차는 이것만 읽고 같은 가설을 다시 내지 않는다
    let lessons: Vec<Value> = v
        .ledger
        .items
        .iter()
        .filter(|i| matches!(i.status.as_str(), "refuted" | "regressed" | "no_effect"))
        .rev()
        .take(20)
        .map(|i| json!({"id": i.id, "status": i.status, "component": i.component, "hypothesis": i.hypothesis, "note": i.note}))
        .collect();
    let lead = lead_address(&v.state);
    let budget = json!({
        "tasks_left_today": cfg.max_tasks_per_day.saturating_sub(started_today),
        "cycles_left_today": cfg.max_cycles_per_day.saturating_sub(v.ledger.cycles_since(today(now))),
        "in_flight": in_flight,
        "max_in_flight": cfg.max_in_flight,
        "failure_streak": v.ledger.streak(),
        "stalled": v.ledger.stalled(),
    });
    let mut out = vec![format!(
        "RSI {}: 다음 = {next}. 오늘 남은 과제 {} · 진행 중 {in_flight}/{} · 연속 실패 {}{}",
        if tick {
            "회차"
        } else {
            "관찰(읽기 전용)"
        },
        budget["tasks_left_today"],
        cfg.max_in_flight,
        budget["failure_streak"],
        if v.ledger.stalled() { " · 정체" } else { "" },
    )];
    if let Err((stop, why, _)) = &gated {
        out.push(format!("브레이크[{stop}]: {why}"));
    }
    out.push(format!(
        "lead 주소: {}",
        lead.as_deref().unwrap_or("모름(열린 lead Run이 없음)")
    ));
    for t in &tracks {
        let verdict = t.judge.as_ref().map(|j| format!(", 판정 {}", j.verdict));
        let bad = t.check.as_ref().map_or(0, |c| c.violations.len());
        out.push(format!(
            "- 진행 {} [{}{}{}] {}",
            t.id,
            t.phase,
            verdict.unwrap_or_default(),
            if bad > 0 {
                format!(", 위반 {bad}")
            } else {
                String::new()
            },
            t.title
        ));
    }
    for i in &proposed {
        out.push(format!("- 제안 {} ({}) {}", i.id, i.kind, i.title));
    }
    for c in &candidates {
        out.push(format!("- 후보 {} ({}) {}", c.signal, c.kind, c.title));
    }
    for l in &lessons {
        let text = |k: &str| l[k].as_str().unwrap_or("").to_string();
        out.push(format!(
            "- 교훈 {} [{}] {}",
            text("id"),
            text("status"),
            text("hypothesis")
        ));
    }
    if all {
        for i in v
            .ledger
            .items
            .iter()
            .filter(|i| CLOSED.contains(&i.status.as_str()))
        {
            out.push(format!("- 닫힘 {} [{}] {}", i.id, i.status, i.title));
        }
    }
    out.extend(v.signals.notes.iter().map(|n| format!("알림: {n}")));
    let items: Vec<&Item> = match all {
        true => v.ledger.items.iter().collect(),
        false => Vec::new(),
    };
    ctx.print(
        &out.join("\n"),
        json!({
            "go": gated.is_ok(), "next": next, "lead": lead, "budget": budget,
            "in_flight": tracks, "judge": judge, "proposed": proposed,
            "candidates": candidates, "lessons": lessons, "gains": v.ledger.gains(),
            "notes": v.signals.notes, "items": items,
        }),
    );
    Ok(EXIT_OK)
}

fn norm(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn opt<'a>(opts: &'a BTreeMap<&str, String>, name: &str) -> Option<&'a str> {
    opts.get(name)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
}

fn add_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    let need = |name: &str| {
        opt(opts, name).ok_or_else(|| CliError::Usage(format!("--{name}가 없습니다. {USAGE}")))
    };
    let (kind, title, hypothesis, done_when) = (
        need("kind")?,
        need("title")?,
        need("hypothesis")?,
        need("done-when")?,
    );
    if !KINDS.contains(&kind) {
        return Err(CliError::Usage(format!(
            "--kind는 improve·feature·prune 가운데 하나입니다: {kind}"
        )));
    }
    let signal = opt(opts, "signal");
    let component = opt(opts, "component").or(signal.map(area)).unwrap_or(kind);
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(old) = ledger.items.iter().find(|i| {
        matches!(i.status.as_str(), "refuted" | "regressed")
            && norm(&i.hypothesis) == norm(hypothesis)
    }) {
        return halt(
            ctx,
            (
                "refuted",
                format!(
                    "{}에서 {}된 가설입니다. 다시 제안하지 않습니다.",
                    old.id, old.status
                ),
                None,
            ),
        );
    }
    if let Some(old) = signal.and_then(|sg| {
        ledger
            .items
            .iter()
            .find(|i| i.signal.as_deref() == Some(sg) && HOLDS_SIGNAL.contains(&i.status.as_str()))
    }) {
        return halt(
            ctx,
            (
                "duplicate",
                format!(
                    "신호 {}는 {}({})가 잡고 있습니다.",
                    signal.unwrap_or(""),
                    old.id,
                    old.status
                ),
                None,
            ),
        );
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
    ctx.print(
        &format!("레저에 {id}를 제안으로 적었습니다. 넘기기: `fullops rsi handoff {id}`"),
        json!({ "id": id }),
    );
    Ok(EXIT_OK)
}

fn handoff_body(item: &Item) -> String {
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
    body.extend([
        String::new(),
        format!("과제 키는 {id}를 그대로 씁니다. fullops-orca 흐름대로 `fullops route {id} --request \"<위 내용>\"` → `fullops task new` → `fullops dispatch {id}` → 리뷰 → `fullops merge {id}`로 진행합니다. 지금 배정하지 못하면 `fullops plan add {id}`로 대기 행에 둡니다."),
        format!("병합 전에 `fullops rsi check {id}`를 실행합니다. 종료 코드 2(보호 경로·기존 시험 변경, 누출, 지침 줄 순증)면 병합하지 않고 수정 배정하거나 결정 카드로 올립니다."),
        "규칙: 이 과제 하나만 바꿉니다. 기존 시험·lint 통과와 위 완료 조건이 채택 조건입니다. 시험은 바꾼 부분만 표적으로 돌리고, 새 시험은 더하기만 합니다. 특정 시험·정답·과제 키·이슈 번호에 맞춘 규칙이나 분기는 기각합니다. 새 LLM 리뷰·통합 시험·상시 eval을 더하지 않습니다. 지침·규칙 문서는 늘린 만큼 정리합니다.".into(),
        format!("사람 승인: 운영 배포, 파일 삭제, 기본 동작 변경, 외부 공개, 시험·CI·권한·승인 게이트·`[rsi]` 설정 변경은 `fullops decision add --key {id} --question \"…\"`로 결정 카드를 열고 멈춥니다."),
    ]);
    if item.kind == "prune" {
        body.push(
            "이 과제는 삭제·되돌림 후보입니다. 지우기 전에 결정 카드로 사람 승인을 받습니다."
                .into(),
        );
    }
    body.push(
        "결과는 RSI 세션이 `fullops rsi tick`으로 state.json에서 읽습니다. 따로 알리지 않아도 됩니다."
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
    let (repo, cfg) = (ctx.repo()?, &ctx.config()?.rsi);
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
    // 회차 상한은 이미 연 회차의 넘기기를 막지 않는다
    match gate(cfg, &ledger, now) {
        Err(stop) if stop.0 != "daily_cycles" => return halt(ctx, stop),
        _ => {}
    }
    if ledger.started_since(today(now)) >= cfg.max_tasks_per_day {
        return halt(
            ctx,
            (
                "daily_tasks",
                format!(
                    "오늘(UTC) 과제 상한 {}에 닿았습니다.",
                    cfg.max_tasks_per_day
                ),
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
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let landed = |i: &Item| {
        state
            .completions
            .iter()
            .any(|c| c.key.as_ref().is_some_and(|k| k.as_str() == i.id) && c.landed_at.is_some())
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
    let body = handoff_body(&item);
    let mut sent_to = None;
    if !myself {
        let to = opt(opts, "to")
            .map(str::to_string)
            .or_else(|| lead_address(&state))
            .ok_or_else(|| CliError::Usage("lead 주소를 모릅니다(열린 lead Run이 없습니다). `--to <주소>`를 주거나, lead 세션이면 `--self`를 씁니다.".into()))?;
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

fn check_cmd(ctx: &Ctx, now: i64, id: String) -> Result<u8, CliError> {
    let v = see(ctx, now)?;
    let Some(c) = check(&v.repo, &v.config, &v.state, &v.plan_keys, &id) else {
        return Err(CliError::Usage(format!(
            "{id}의 완료 보고 SHA나 비교 기준을 찾지 못해 검사하지 못했습니다."
        )));
    };
    let mut human = vec![format!(
        "{id} 검사({}..{}): 위반 {}건",
        &c.base[..c.base.len().min(12)],
        &c.sha[..12],
        c.violations.len()
    )];
    human.extend(c.violations.iter().map(|x| format!("- {x}")));
    ctx.print(&human.join("\n"), json!({ "check": c }));
    Ok(match c.violations.is_empty() {
        true => EXIT_OK,
        false => EXIT_REFUSED,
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
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let reverting = status == "reverted"
        && matches!(item.status.as_str(), "no_effect" | "regressed" | "adopted");
    if item.closed_at.is_some() && !reverting {
        return halt(
            ctx,
            (
                "closed",
                format!("{id}는 이미 {}로 닫혔습니다.", item.status),
                None,
            ),
        );
    }
    let t = (item.status == "started").then(|| track(item, &v, now));
    if matches!(status, "adopted" | "no_effect" | "regressed") {
        let Some(t) = t.as_ref().filter(|t| t.landed_at.is_some()) else {
            return halt(
                ctx,
                (
                    "not_landed",
                    format!("{id}는 아직 병합되지 않았습니다. 판정은 병합 뒤에 합니다."),
                    None,
                ),
            );
        };
        let verdict = t.judge.as_ref().map_or("manual", |j| j.verdict);
        let bad = t.check.as_ref().map_or(0, |c| c.violations.len());
        let refuse = |code: &'static str, why: String| halt(ctx, (code, why, None));
        if status == "adopted" {
            if bad > 0 {
                return refuse(
                    "violation",
                    format!(
                        "{id}에 범위·누출·복잡도 위반이 {bad}건 있습니다(`fullops rsi check {id}`). 채택하지 않습니다."
                    ),
                );
            }
            match verdict {
                "pending" => {
                    return refuse(
                        "pending",
                        format!("{id}는 표본이 모자라 아직 판정할 수 없습니다. 기다립니다."),
                    );
                }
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
            m
        })
    });
    let note = match (note, evidence) {
        (Some(n), Some(e)) => Some(format!("{n} | 증거: {e}")),
        (n, e) => n.map(str::to_string).or(e.map(|e| format!("증거: {e}"))),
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
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("{id}를 {status}로 적었습니다."),
        json!({ "id": id, "status": status }),
    );
    Ok(EXIT_OK)
}

fn pause_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    let minutes: i64 = opt(opts, "minutes")
        .and_then(|m| m.parse().ok())
        .filter(|m| *m > 0)
        .ok_or_else(|| CliError::Usage(USAGE.into()))?;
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
        }
    }

    #[test]
    fn verdict_needs_drop_beyond_noise_floor_and_cost_rule() {
        let landed = 100 * DAY;
        let now = landed + 14 * DAY;
        // 병합 전 14일 10건, 뒤 14일 0건: 기대 10, 관측 0
        let before: Vec<i64> = (0..10).map(|i| landed - DAY * (i + 1)).collect();
        assert_eq!(
            verdict(&signals(&before), &item(), landed, now).verdict,
            "improved"
        );
        // 뒤에도 8건: 노이즈 안
        let mut same = before.clone();
        same.extend((0..8).map(|i| landed + DAY * (i + 1)));
        assert_eq!(
            verdict(&signals(&same), &item(), landed, now).verdict,
            "within_noise"
        );
        // 병합 전 2건: 기대가 작아 기다린다(한두 건 차이로 판단하지 않는다)
        assert_eq!(
            verdict(&signals(&before[..2]), &item(), landed, now).verdict,
            "pending"
        );
        assert_eq!(
            verdict(&signals(&before), &item(), landed, landed + DAY).verdict,
            "pending"
        );
        // 과제당 배정이 1에서 3으로 늘면 비용 규칙에 걸린다
        let mut costly = signals(&before);
        costly.dispatches = vec![
            ("A".into(), landed - DAY),
            ("B".into(), landed + DAY),
            ("B".into(), landed + DAY),
            ("B".into(), landed + DAY),
        ];
        assert_eq!(verdict(&costly, &item(), landed, now).verdict, "costly");
        let mut issue = item();
        issue.signal = Some("issue:7".into());
        assert_eq!(
            verdict(&signals(&before), &issue, landed, now).verdict,
            "manual"
        );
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
    }
}
