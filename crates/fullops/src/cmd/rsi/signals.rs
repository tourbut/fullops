//! RSI 관찰과 판정: 실패를 신호로 묶어 세고 후보와 판정을 낸다.

use super::*;

// ---- 관찰: 실패를 신호(군집)로 묶어 센다 ----

/// 신호 하나의 이름표. `min`은 후보로 내는 창 안 최소 사건 수다.
pub(super) struct Meta {
    pub(super) min: u32,
    pub(super) label: String,
}

#[derive(Default)]
pub(super) struct Signals {
    /// (신호, 시각)
    pub(super) events: Vec<(String, i64)>,
    pub(super) meta: BTreeMap<String, Meta>,
    /// 배정 시각(비용 규칙의 과제당 배정 수).
    pub(super) dispatches: Vec<(String, i64)>,
    /// 활동량(노출): 사용량 기록 줄과 배정의 시각. 판정은 사건 수를 이것으로 나눈 비율을 비교한다.
    pub(super) activity: Vec<i64>,
    /// 사용량 기록에서 pass·unknown 밖의 판정이 한 번이라도 난 규칙.
    pub(super) fired: BTreeSet<String>,
    pub(super) usage_days: usize,
    /// 가장 오래된 사용량 파일이 `PRUNE_AFTER`보다 오래됐다.
    pub(super) usage_old: bool,
    pub(super) notes: Vec<String>,
    /// 사유가 적힌 CLI 오류 사건: (신호, 사유, 시각). 후보는 이것만 센다(사유 없는 옛 줄은 원인을 짚을 수 없다).
    pub(super) reasons: Vec<(String, String, i64)>,
}

impl Signals {
    pub(super) fn push(
        &mut self,
        signal: String,
        t: i64,
        min: u32,
        label: impl FnOnce() -> String,
    ) {
        self.meta.entry(signal.clone()).or_insert_with(|| Meta {
            min,
            label: label(),
        });
        self.events.push((signal, t));
    }

    pub(super) fn count(&self, signal: &str, from: i64, to: i64) -> u32 {
        self.events
            .iter()
            .filter(|(s, t)| s == signal && (from..to).contains(t))
            .count() as u32
    }

    /// 신호와 사유별 하위 신호(`<신호>:<사유>`)를 함께 센다. 사유가 붙기 전에 연 과제(`refuse:lint`)를 병합 뒤 줄과 이어 판정한다.
    pub(super) fn count_family(&self, signal: &str, from: i64, to: i64) -> u32 {
        self.events
            .iter()
            .filter(|(s, t)| {
                (from..to).contains(t)
                    && s.strip_prefix(signal)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
            })
            .count() as u32
    }

    pub(super) fn exposure(&self, from: i64, to: i64) -> u32 {
        self.activity
            .iter()
            .filter(|t| (from..to).contains(*t))
            .count() as u32
    }

    /// 창 안 과제당 배정 수. 배정이 없으면 `None`.
    pub(super) fn cost(&self, from: i64, to: i64) -> Option<f64> {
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

pub(super) fn from_state(state: &State, now: i64, s: &mut Signals) {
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
pub(super) fn read_records(repo: &Repo) -> (State, Vec<ArchivedTask>) {
    let mut state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let lines = fullops_store::read_archive(repo).yes().unwrap_or_default();
    let tasks: Vec<ArchivedTask> = lines
        .into_iter()
        .filter_map(|l| match l {
            ArchiveLine::Task(t) => Some(t),
            ArchiveLine::Decision { .. } => None,
        })
        .collect();
    // 게이트 밖에서 들어간 것(`rsi land --sha`)은 완료 보고가 아니다: 레저의 기록이 정본이다
    for t in tasks.iter().filter(|t| !t.outside) {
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
pub(super) fn from_archive(tasks: &[ArchivedTask], s: &mut Signals) {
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

pub(super) fn from_usage(repo: &Repo, now: i64, s: &mut Signals) {
    let Ok(entries) = std::fs::read_dir(repo.shared().join("usage")) else {
        s.notes
            .push("사용량 기록이 없습니다(규칙·명령·lint 신호를 건너뜁니다).".into());
        return;
    };
    let from = super::super::date_of(now - READ_BACK);
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    s.usage_days = files.len();
    let old = super::super::date_of(now - PRUNE_AFTER);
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

pub(super) fn review_result(repo: &Repo, key: &str, sha: &str) -> Option<ReviewResult> {
    let head = sha.get(..12)?;
    let path = repo
        .root
        .join(fullops_core::layout::review_dir(key, head))
        .join("result.json");
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// `.fullops/tasks/*/reviews/*/result.json`의 미해결 critical·high 지적을 최상위 폴더별로 센다. 시각은 파일 수정 시각이다.
/// 같은 과제의 뒤 리뷰(head가 이 리뷰 head의 후손)로 대체된 리뷰는 세지 않는다.
pub(super) fn from_reviews(repo: &Repo, s: &mut Signals) {
    let tasks = repo.root.join(".fullops").join("tasks");
    let Ok(keys) = std::fs::read_dir(tasks) else {
        return;
    };
    let git = GitCli::cli(repo.root.clone());
    let mut push = |path: &str, t: i64| {
        let top = path.split('/').next().unwrap_or("").to_string();
        s.push(format!("review:{top}"), t, 2, || {
            format!("`{top}/`의 미해결 critical·high 리뷰 지적")
        });
    };
    // 묶음은 과제마다 뒤 리뷰가 다르므로 과제별로 센다
    for (finding, t) in crate::cmd::review::batch::open_findings(repo) {
        push(&finding.path, t);
    }
    let batch = |e: &std::fs::DirEntry| {
        let name = e.file_name();
        name.to_string_lossy()
            .starts_with(fullops_core::batch::PREFIX)
    };
    for key in keys.filter_map(Result::ok).filter(|e| !batch(e)) {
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
                push(&f.path, t);
            }
        }
    }
}

/// 한 과제의 리뷰 가운데 뒤 리뷰로 대체되지 않은 것. `older(a, b)`는 커밋 a가 b의 조상인가다.
pub(super) fn current_reviews(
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
pub(super) struct Candidate {
    pub(super) signal: String,
    pub(super) kind: &'static str,
    pub(super) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) count: Option<u32>,
}

/// 열린 GitHub 이슈(원격이 있고 `gh`가 있을 때만). 실패는 알림 한 줄로 넘긴다.
pub(super) fn issues(repo: &Repo, remote: bool, notes: &mut Vec<String>) -> Vec<Candidate> {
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
pub(super) fn prunes(s: &Signals, ledger: &Ledger) -> Vec<Candidate> {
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

pub(super) fn area(signal: &str) -> &str {
    signal.split(':').next().unwrap_or(signal)
}

/// 창 안 사건 수가 바닥을 넘은 신호와 이슈·프루닝 후보를 합친다. 레저가 잡고 있는 신호는 뺀다.
/// 실패가 쌓인 구성요소는 뒤로 미루고, 정체면 아직 건드리지 않은 구성요소만 낸다(그런 후보가 있을 때).
pub(super) fn candidates(
    s: &Signals,
    extra: Vec<Candidate>,
    ledger: &Ledger,
    now: i64,
) -> Vec<Candidate> {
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
pub(super) const COUNTED: &[&str] = &[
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
pub(super) struct Judge {
    pub(super) verdict: &'static str,
    /// '뒤' 창과 판정 대기가 시작하는 시각: 릴리스 기록이 있으면 그 시각, 없으면 병합 시각.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) since: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) before: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) after: Option<u32>,
    /// 기준 창의 활동량당 비율로 본 병합 뒤 기대 사건 수.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) expected: Option<f64>,
    /// 노이즈 바닥 δ(2σ).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) delta: Option<f64>,
    /// ΔS: 기대 대비 줄어든 비율.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) ds: Option<f64>,
    /// ΔC: 과제당 배정 수의 변화율.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dc: Option<f64>,
}

pub(super) fn manual() -> Judge {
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
pub(super) fn verdict(s: &Signals, item: &Item, landed: i64, now: i64) -> Judge {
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
