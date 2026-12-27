//! RSI 레저: 사건 줄, 접기, 해시 사슬, 잠금.

use super::*;

/// 레저의 사건 한 줄. `ev`: `cycle`·`add`·`set`·`pause`·`resume`·`check`·`waive`·`dream`·`lesson`·`grant`·`record`·`release`·`landed`.
/// `landed` 줄은 완료 보고 없이 병합된 과제의 병합 기록이다: `metrics`의 `sha`·`base`·`at`(커밋 시각)·`violations`·`lint`(찾았으면 lint를 통과한 커밋), `note`(`UNGATED`나 `with_lint`).
/// `release` 줄은 과제를 병합한 뒤 낸 릴리스다: `metrics`의 `version`(판)·`tag`, 사람 승인 없이 냈으면 `autonomy`.
/// `record` 줄은 회차 기록을 쓴 표시다: `note`(파일 이름), `metrics`의 `cycle`(그 회차 줄의 `t`).
/// `grant` 줄은 사람이 터미널에서 적은 과제 선택 권한 승인이다: `status`(`agent`), `metrics`의 `base`(기본 브랜치)·`sha`(그때의 끝 커밋).
/// `rubric` 줄은 기준표다: `status`(`draft`·`approved`), `metrics`의 `sha`·`text`, 승인이면 `decision`·`decided_by`.
/// `score` 줄은 측정이다: `status`(`draft`·`official`), `metrics`(`score::Scored`). `add` 줄의 `metrics.aims`는 과제의 점수 가설이다.
/// `lesson` 줄은 `id`(L-n), `title`(교훈 글), `evidence`, `status`(`active`·`archived`·`retired`)를 쓴다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Line {
    /// 교훈의 근거 과제 ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) evidence: Option<Vec<String>>,
    pub(super) t: i64,
    pub(super) ev: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) component: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) signal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) hypothesis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) done_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) until: Option<i64>,
    /// 닫을 때의 판정 값(ΔS·ΔC·δ·사건 수·커밋·위반).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) metrics: Option<Value>,
    /// 넘길 때 적는 선택 근거(여러 후보 가운데 왜 이것인가).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) why: Option<String>,
    /// 과제 선택 권한이 켜진 채 사람 승인 없이 내린 판단(넘기기·버리기)의 줄에 `agent`를 적는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) autonomy: Option<String>,
    /// 줄을 적은 세션. 점수를 잰 세션과 과제를 고친 세션을 가른다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) by: Option<String>,
    /// 해시 사슬: 바로 앞 줄(파일에 적힌 글 그대로)의 `link`. 첫 줄은 `GENESIS`. 2.6.0이 쓴 줄에는 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) prev: Option<String>,
}

/// 레저를 접은 과제 하나. `id`는 그대로 과제 키다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Item {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) component: String,
    pub(super) title: String,
    pub(super) hypothesis: String,
    pub(super) done_when: String,
    pub(super) signal: Option<String>,
    pub(super) status: String,
    pub(super) added_at: i64,
    pub(super) started_at: Option<i64>,
    pub(super) closed_at: Option<i64>,
    pub(super) note: Option<String>,
    pub(super) metrics: Option<Value>,
    /// `merge`가 병합 전에 본 범위 검사의 (SHA, 기준). 병합 뒤 같은 기준으로 다시 본다.
    pub(super) checked: Option<(String, String)>,
    /// 사람 승인(결정 카드)으로 위반을 면제한 SHA.
    pub(super) waived: Option<String>,
    /// 그 면제의 (결정 ID, 면제한 위반). 같은 과제의 수정 SHA가 이어 받는지 가른다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) waiver: Option<(String, Vec<String>)>,
    /// 넘길 때 적은 선택 근거.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) why: Option<String>,
    /// 과제 선택 권한으로 사람 승인 없이 넘기거나 버린 과제.
    pub(super) autonomous: bool,
    /// 이 과제를 병합한 뒤 낸 릴리스(`판 <판>, 태그 <태그>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) released: Option<String>,
    /// 그 릴리스를 적은 시각. 판정의 '뒤' 창이 여기서 시작한다(병합만으로는 세션에 닿지 않는다).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) released_at: Option<i64>,
    /// 완료 보고 없이 병합된 과제의 병합 기록(`rsi land <ID> --sha`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) landed: Option<Landed>,
}

/// PR이나 git으로 직접 병합된 커밋. `base`부터 `sha`까지가 이 과제의 변경이다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Landed {
    pub(super) sha: String,
    pub(super) base: String,
    pub(super) at: i64,
}

/// `rsi land <ID> --sha`로 적은 병합의 표시. 그 커밋이 리뷰·lint 게이트를 거쳤다는 증거가 하네스에 없다.
pub(super) const UNGATED: &str = "게이트 기록 없음";

/// 그 병합의 lint 통과 기록은 찾았을 때의 표시. `head`는 통과한 커밋이다. 리뷰 기록은 여전히 없다.
pub(super) fn with_lint(head: &str) -> String {
    format!("리뷰 기록 없음, lint 통과 {}", &head[..head.len().min(12)])
}

/// 사람이 터미널에서 적은 과제 선택 권한 승인(`grant` 줄).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Grant {
    pub(super) t: i64,
    pub(super) base: String,
    pub(super) sha: String,
}

/// 드리밍이 다듬는 교훈 한 줄. 레저의 `lesson` 줄을 접은 것이다.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Lesson {
    pub(super) id: String,
    pub(super) text: String,
    pub(super) evidence: Vec<String>,
    pub(super) status: String,
    pub(super) at: i64,
}

#[derive(Debug, Default)]
pub(super) struct Ledger {
    pub(super) items: Vec<Item>,
    pub(super) cycles: Vec<i64>,
    pub(super) paused_until: Option<i64>,
    pub(super) resumed_at: i64,
    pub(super) lessons: Vec<Lesson>,
    pub(super) last_dream: i64,
    /// 해시 사슬이 끊긴 자리(`chain_break`). `fullops rsi` 밖에서 레저를 고친 흔적이다.
    pub(super) broken: Option<String>,
    /// 가장 최근의 과제 선택 권한 승인.
    pub(super) grant: Option<Grant>,
    /// 기록(`record` 줄)이 있는 회차의 시각.
    pub(super) recorded: BTreeSet<i64>,
    /// 마지막 회차를 연 세션(`cycle` 줄의 `note`). 옛 줄과 세션 핸들 없는 실행은 없다.
    pub(super) cycle_owner: Option<String>,
    /// 완료 보고 없이 병합된 과제의 게이트 표시(`UNGATED`나 `with_lint`). 키는 과제 ID다.
    pub(super) gate_notes: BTreeMap<String, String>,
    /// 기준표와 점수.
    pub(super) scores: score::Scores,
}

impl Ledger {
    pub(super) fn fold(lines: &[Line]) -> Ledger {
        let mut l = Ledger::default();
        for line in lines {
            l.scores.fold(line);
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
                        let note = line.note.clone().unwrap_or(UNGATED.into());
                        l.gate_notes.insert(item.id.clone(), note);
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

    pub(super) fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// 닫힌 과제(`dropped` 뺌)를 닫힌 순서로.
    pub(super) fn closed(&self) -> Vec<&Item> {
        let mut closed: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.closed_at.is_some() && i.status != "dropped")
            .collect();
        closed.sort_by_key(|i| i.closed_at);
        closed
    }

    /// `resume` 뒤에 닫힌 과제를 끝에서부터 본 연속 실패 수. 되돌린 과제도 실패다(`reverted`로 고쳐 적어 수를 지울 수 없다).
    pub(super) fn streak(&self) -> u32 {
        self.closed()
            .iter()
            .rev()
            .take_while(|i| i.closed_at > Some(self.resumed_at))
            .take_while(|i| FAILED.contains(&i.status.as_str()) || i.status == "reverted")
            .count() as u32
    }

    /// 최근 `STALL`개 닫힘이 모두 채택이 아니다.
    pub(super) fn stalled(&self) -> bool {
        let closed = self.closed();
        closed.len() >= STALL
            && closed
                .iter()
                .rev()
                .take(STALL)
                .all(|i| i.status != "adopted")
    }

    pub(super) fn cycles_since(&self, t: i64) -> u32 {
        self.cycles.iter().filter(|c| **c >= t).count() as u32
    }

    /// 색인에 남는 교훈: 근거가 많고 새로 고친 것부터.
    pub(super) fn active_lessons(&self) -> Vec<&Lesson> {
        let mut active: Vec<&Lesson> = self
            .lessons
            .iter()
            .filter(|l| l.status == "active")
            .collect();
        active.sort_by_key(|l| std::cmp::Reverse((l.evidence.len(), l.at)));
        active
    }

    /// 어느 교훈이든 근거로 든 과제.
    pub(super) fn cited(&self, id: &str) -> bool {
        self.lessons
            .iter()
            .any(|l| l.evidence.iter().any(|e| e == id))
    }

    pub(super) fn started_since(&self, t: i64) -> u32 {
        self.items
            .iter()
            .filter(|i| i.started_at.is_some_and(|s| s >= t))
            .count() as u32
    }

    /// 구성요소별 채택된 과제의 최대 ΔS.
    pub(super) fn gains(&self) -> BTreeMap<String, f64> {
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

pub(super) fn dir(repo: &Repo) -> PathBuf {
    repo.shared().join("rsi")
}

/// `rsi export [<파일>]`: 기록 폴더 안 파일의 원문을 그대로 낸다. T-18이 막는 스크립트가 기록을 직접 열지 않고 이 출력을 받는다.
pub(super) fn export_cmd(ctx: &Ctx, file: Option<&str>) -> Result<u8, CliError> {
    use std::io::Write;
    let dir = dir(ctx.repo()?);
    let file = file.unwrap_or("ledger.jsonl");
    let missing = |_| CliError::Usage(format!("기록 폴더에 `{file}`이 없습니다."));
    let root = dir.canonicalize().map_err(missing)?;
    let path = root.join(file).canonicalize().map_err(missing)?;
    // `..`·절대 경로·링크로 기록 폴더를 벗어나지 않는다
    if !path.starts_with(&root) || !path.is_file() {
        return Err(CliError::Usage(format!(
            "`{file}`은 기록 폴더의 파일이 아닙니다. 예: `ledger.jsonl`, `lessons.md`, `records/<이름>`"
        )));
    }
    let bytes = std::fs::read(&path).map_err(missing)?;
    // 받는 쪽이 먼저 닫아도(`| head`) 오류가 아니다
    let _ = std::io::stdout().write_all(&bytes);
    Ok(EXIT_OK)
}

/// 레저의 글과 줄. 깨진 줄(쓰다 끊긴 끝 줄 등)은 건너뛴다.
pub(super) fn read_lines(repo: &Repo) -> (String, Vec<Line>) {
    let text = std::fs::read_to_string(dir(repo).join("ledger.jsonl")).unwrap_or_default();
    let lines = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    (text, lines)
}

pub(super) fn read_ledger(repo: &Repo) -> Ledger {
    let (text, lines) = read_lines(repo);
    let head = std::fs::read_to_string(dir(repo).join(HEAD)).ok();
    Ledger {
        broken: chain_break(&text, head.as_deref()),
        ..Ledger::fold(&lines)
    }
}

/// 사슬의 첫 줄이 가리키는 값.
pub(super) const GENESIS: &str = "0000000000000000";
/// 끝 줄의 `link`를 적어 두는 파일. 끝 줄이 잘려 나간 것을 안다.
pub(super) const HEAD: &str = "ledger.head";

/// 줄 하나의 지문: 파일에 적힌 글 그대로의 sha256 앞 16자.
pub(super) fn link(raw: &str) -> String {
    let mut hex = fullops_core::model::sha256_hex(raw.as_bytes());
    hex.truncate(16);
    hex
}

/// 끝 줄의 지문. 빈 레저면 `GENESIS`.
pub(super) fn tip(text: &str) -> String {
    let last = text.lines().rev().find(|l| !l.trim().is_empty());
    last.map_or(GENESIS.to_string(), link)
}

/// 해시 사슬이 끊긴 자리. `fullops rsi` 밖에서 줄을 고치거나 지우거나 끼우면 끊긴다.
/// `prev`가 없는 줄(2.6.0)은 사슬이 시작되기 전까지만 받는다. 사람이 `resume`한 줄 앞의 끊김은 확인한 것으로 본다.
/// 한계: 비밀 값이 없는 사슬이라 줄과 `ledger.head`를 함께 고치면(다시 계산해 쓰거나, 사슬 줄을 모두 자르고 head도 지우면) 알 수 없다(직접 쓰기는 T-18이 막는다).
pub(super) fn chain_break(text: &str, head: Option<&str>) -> Option<String> {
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
pub(super) fn append(repo: &Repo, line: &Line) -> Result<(), CliError> {
    let path = dir(repo).join("ledger.jsonl");
    let prev = tip(&std::fs::read_to_string(&path).unwrap_or_default());
    let line = Line {
        prev: Some(prev),
        by: line.by.clone().or_else(crate::cli::session_handle),
        ..line.clone()
    };
    fullops_store::append_line(&path, &line)?;
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(std::fs::write(dir(repo).join(HEAD), tip(&now))?)
}

pub(super) fn lock(repo: &Repo) -> Result<fullops_store::LockGuard, CliError> {
    fullops_store::lock::acquire(&dir(repo).join("lock"), fullops_store::CLI_WAIT)
        .map_err(|e| CliError::External(format!("RSI 레저 잠금: {e}")))
}
