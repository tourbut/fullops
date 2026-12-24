//! RSI 점수: 레포의 기준표, 측정, 확정, 목표와 멈춤(설계 8.16절 "점수").
//! 단계와 합계는 여기서 계산한다. 세션은 잰 값과 근거만 준다.

use super::*;

/// 레포의 기준표. 승인된 글은 레저에 있고 이 파일은 사람이 읽고 고칠 것을 내는 자리다.
pub(super) const RUBRIC: &str = ".fullops/rsi/rubric.toml";
/// 레저가 생기기 전에 잰 측정(사람이 검토해 커밋한 것). 기본 브랜치에 커밋된 것만 읽는다.
pub(super) const SEEDS: &str = ".fullops/rsi/scores.json";
/// `rsi check`·`rsi observe`에서 기준표를 가리키는 말.
pub(super) const RUBRIC_ID: &str = "rubric";
/// 표본이 이보다 작으면 만점을 주지 않고 흔들림을 한 단계씩 둔다.
const SMALL: u64 = 20;
/// 이만큼 회차를 도는 동안 실제로 오르지 않았으면 멈춘다.
const FLAT_CYCLES: u32 = 12;
const LOSS_SHOW: usize = 8;
/// 점수에 안 잡혀도 먼저 하는 과제의 갈래(`--metric "none:<갈래> …"`).
const URGENT: &[&str] = &["결함", "보안", "손실", "지시"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rubric {
    schema: u32,
    /// 이 레포가 무엇을 위한 것인가.
    purpose: String,
    /// 눈금 맞춤: 어떤 비슷한 도구가 몇 점쯤인가.
    anchor: String,
    /// 채점 규칙.
    rules: Vec<String>,
    /// 다른 자리에서 옮겨 왔으면 원본과 바꾼 곳.
    #[serde(default)]
    #[allow(dead_code)]
    origin: Option<String>,
    #[serde(rename = "item")]
    items: Vec<Area>,
    #[serde(rename = "metric")]
    pub(super) metrics: Vec<Metric>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    id: String,
    title: String,
    why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum By {
    /// 스크립트나 명령으로 센다.
    Count,
    /// 모델이 읽고 판단한다.
    Judge,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Metric {
    pub(super) id: String,
    item: String,
    pub(super) title: String,
    points: f64,
    by: By,
    /// 재는 방법(명령이나 읽을 자리).
    how: String,
    /// 0·25·50·75·100%의 조건.
    steps: [String; 5],
    /// 잰 수로 단계를 정하는 지표의 25·50·75·100% 경계(경계값을 포함한다). 작아지는 순서면 작을수록 좋다.
    #[serde(default)]
    bounds: Option<[f64; 4]>,
    /// 최근 며칠의 기록으로 재는가. 0이면 지금 상태를 잰다.
    #[serde(default)]
    days: u32,
}

/// 측정 파일(`rsi record --score <파일>`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sheet {
    version: String,
    window: String,
    metrics: BTreeMap<String, Mark>,
}

/// 지표 하나를 잰 것. 세션이 적는 칸이다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Mark {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<f64>,
    /// 사람이 읽는 값(`195 ÷ 268 = 0.73`).
    #[serde(skip_serializing_if = "String::is_empty")]
    text: String,
    /// 표본 수(분모).
    #[serde(skip_serializing_if = "Option::is_none")]
    n: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    low: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    high: Option<u32>,
    /// 근거의 자리(명령, 파일:줄).
    #[serde(skip_serializing_if = "String::is_empty")]
    evidence: String,
    /// 단계가 앞 점수와 다른 까닭의 갈래: `real`·`method`·`window`.
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    /// 새 판 뒤의 기록만으로 잰 값. 공식 점수에 넣지 않는다.
    #[serde(skip_serializing_if = "Option::is_none")]
    fresh: Option<Box<Mark>>,
    /// 지금 고를 수 없는 까닭: `사람: …` 또는 `시간: …`.
    #[serde(skip_serializing_if = "Option::is_none")]
    wait: Option<String>,
}

/// 단계까지 정해진 지표.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Graded {
    step: u32,
    low: u32,
    high: u32,
    /// 실제로 잰 시각. 다시 재지 않은 지표는 앞 측정의 것이다.
    at: i64,
    mark: Mark,
    /// 새 판 뒤의 기록만으로 본 단계.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fresh: Option<u32>,
    /// 두 채점이 갈렸으면 (첫 채점, 둘째 채점). 낮은 쪽을 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    split: Option<(u32, u32)>,
}

/// 측정 하나. 레저의 `score` 줄(`status`는 `draft`·`official`)의 `metrics`다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Scored {
    #[serde(default)]
    t: i64,
    #[serde(default)]
    by: Option<String>,
    /// 잰 기준표의 sha256.
    rubric: String,
    version: String,
    window: String,
    marks: BTreeMap<String, Graded>,
    /// 총점의 흔들림을 따로 적은 옛 측정의 (아래, 위).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<(f64, f64)>,
    /// 이 측정으로 가린 과제의 가설.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    outcomes: Vec<Outcome>,
}

/// 커밋된 옛 측정 하나.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seed {
    at: i64,
    rubric: String,
    version: String,
    window: String,
    #[allow(dead_code)]
    note: String,
    range: Option<(f64, f64)>,
    metrics: BTreeMap<String, Mark>,
}

/// 과제의 가설: 어느 지표를 몇 %에서 몇 %로.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Aim {
    metric: String,
    from: u32,
    to: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Outcome {
    id: String,
    #[serde(flatten)]
    aim: Aim,
    got: u32,
    /// `hit` 맞음, `miss` 틀림, `other` 단계는 닿았지만 까닭이 다름, `late` 새 판 기록에서만 닿음(다음에 다시 본다).
    result: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Text {
    pub(super) sha: String,
    pub(super) text: String,
}

/// 레저에서 접은 점수 기록.
#[derive(Debug, Clone, Default)]
pub(super) struct Scores {
    /// 사람이 승인한 기준표.
    pub(super) approved: Option<Text>,
    /// 승인을 기다리는 초안.
    pub(super) waiting: Option<Text>,
    /// 승인한 적이 있는 기준표의 해시(커밋된 옛 승인본을 새 승인본으로 바꿔도 되는지 가린다).
    past: BTreeSet<String>,
    official: Vec<Scored>,
    draft: Option<Scored>,
    /// 과제마다의 가설. 점수 밖의 급한 과제는 빈 목록이다.
    aims: BTreeMap<String, Vec<Aim>>,
    /// 과제를 고친 쪽의 (시각, 세션).
    fixers: Vec<(i64, String)>,
}

impl Scores {
    /// 레저의 줄 하나를 접는다.
    pub(super) fn fold(&mut self, line: &Line) {
        let m = line.metrics.as_ref();
        match (line.ev.as_str(), line.status.as_deref()) {
            // 사슬에 이어진 줄만 받는다(`grant`와 같다)
            ("rubric", Some(status)) if line.prev.is_some() => {
                let field = |k: &str| m?.get(k)?.as_str().map(str::to_string);
                let (Some(sha), Some(text)) = (field("sha"), field("text")) else {
                    return;
                };
                if sha != digest(&text) {
                    return;
                }
                let found = Text { sha, text };
                if status == "approved" {
                    self.past.insert(found.sha.clone());
                    // 기준표가 바뀌면 옛 기준표로 잰 초안은 확정하지 않는다
                    if self.approved.as_ref() != Some(&found) {
                        self.draft = None;
                    }
                    self.waiting = None;
                    self.approved = Some(found);
                } else {
                    self.waiting = Some(found);
                }
            }
            ("score", Some(status)) if line.prev.is_some() => {
                let Some(mut s) = m.and_then(|m| serde_json::from_value::<Scored>(m.clone()).ok())
                else {
                    return;
                };
                (s.t, s.by) = (line.t, line.by.clone());
                if status == "official" {
                    self.draft = None;
                    self.official.push(s);
                } else {
                    self.draft = Some(s);
                }
            }
            ("add", _) => {
                let aims = m.and_then(|m| serde_json::from_value(m.get("aims")?.clone()).ok());
                if let (Some(id), Some(aims)) = (&line.id, aims) {
                    self.aims.insert(id.clone(), aims);
                }
            }
            // 스스로 맡은 넘기기, 병합·릴리스 기록, 대행을 한 세션은 고친 쪽이다
            ("landed" | "release" | "stand_in", _) => self.fixer(line),
            ("set", Some("started")) if line.note.is_none() => self.fixer(line),
            ("resume", Some("tampered")) => self.approved = None,
            _ => {}
        }
    }

    fn fixer(&mut self, line: &Line) {
        self.fixers
            .extend(line.by.clone().map(|session| (line.t, session)));
    }

    /// 점수 밖의 급한 과제(결함·보안·손실·주인 지시)로 적었다.
    pub(super) fn urgent(&self, id: &str) -> bool {
        self.aims.get(id).is_some_and(Vec::is_empty)
    }
}

/// 줄 끝을 LF로 맞춘 글의 sha256(Windows 체크아웃과 git의 글이 같은 값이 된다).
fn digest(text: &str) -> String {
    fullops_core::model::sha256_hex(text.replace("\r\n", "\n").as_bytes())
}

/// 결정(`--sha`)에 묶는 40자. 결정 기록의 SHA 칸은 git 커밋 ID 꼴만 받는다.
fn pin(sha: &str) -> &str {
    &sha[..sha.len().min(40)]
}

/// 기준표를 읽고 빠진 것을 모두 낸다.
pub(super) fn parse_rubric(text: &str) -> Result<Rubric, Vec<String>> {
    let r: Rubric = toml::from_str(text).map_err(|e| vec![e.to_string()])?;
    let mut bad = Vec::new();
    let blank = |s: &String| s.trim().is_empty() || s.contains("<채운다>");
    if r.schema != 1 {
        bad.push(format!("schema는 1이다: {}", r.schema));
    }
    if [&r.purpose, &r.anchor].into_iter().any(blank) || r.rules.is_empty() {
        bad.push(
            "purpose(무엇을 위한 레포인가), anchor(눈금 맞춤), rules(채점 규칙)를 채운다".into(),
        );
    }
    let mut seen = BTreeSet::new();
    for a in &r.items {
        if !seen.insert(&a.id) || [&a.id, &a.title, &a.why].into_iter().any(blank) {
            bad.push(format!("항목 {:?}: id가 겹치거나 title·why가 비었다", a.id));
        }
        if !r.metrics.iter().any(|m| m.item == a.id) {
            bad.push(format!("항목 {:?}에 지표가 없다", a.id));
        }
    }
    let mut ids = BTreeSet::new();
    for m in &r.metrics {
        let id = &m.id;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if !ids.insert(id) || id.is_empty() || !id.chars().all(plain) || id == "none" {
            bad.push(format!(
                "지표 {id:?}: id가 겹치거나 영문자·숫자·-·_가 아니다"
            ));
        }
        if !seen.contains(&m.item) {
            bad.push(format!("지표 {id}: 없는 항목 {:?}", m.item));
        }
        if !(m.points.is_finite() && m.points > 0.0) {
            bad.push(format!("지표 {id}: 배점은 0보다 크다"));
        }
        if [&m.title, &m.how].into_iter().chain(&m.steps).any(blank) {
            bad.push(format!("지표 {id}: title·how·steps 다섯을 모두 채운다"));
        }
        let ordered = |b: &[f64; 4]| {
            b.iter().all(|x| x.is_finite())
                && (b.windows(2).all(|w| w[0] < w[1]) || b.windows(2).all(|w| w[0] > w[1]))
        };
        if m.bounds.as_ref().is_some_and(|b| !ordered(b)) {
            bad.push(format!("지표 {id}: bounds는 한쪽으로만 커지거나 작아진다"));
        }
        if m.by == By::Count && m.bounds.is_none() {
            bad.push(format!(
                "지표 {id}: 세는 지표(count)는 bounds로 단계를 정한다"
            ));
        }
    }
    let total: f64 = r.metrics.iter().map(|m| m.points).sum();
    if (total - 100.0).abs() > 0.01 {
        bad.push(format!("배점의 합이 100이 아니다: {total}"));
    }
    match bad.is_empty() {
        true => Ok(r),
        false => Err(bad),
    }
}

const STEPS: &[u32] = &[0, 25, 50, 75, 100];

/// 잰 것에서 단계와 흔들림을 정한다. 수로 재는 지표의 단계는 세션이 올려 적을 수 없다.
fn grade(m: &Metric, mark: &Mark, at: i64) -> Result<Graded, String> {
    let id = &m.id;
    if mark.evidence.trim().is_empty() {
        return Err(format!("{id}: 근거의 자리(evidence)가 없다"));
    }
    for step in [mark.step, mark.low, mark.high].into_iter().flatten() {
        if !STEPS.contains(&step) {
            return Err(format!("{id}: 단계는 0·25·50·75·100만 준다: {step}"));
        }
    }
    if let Some(wait) = &mark.wait
        && !["사람:", "시간:"].iter().any(|k| {
            wait.strip_prefix(k)
                .is_some_and(|rest| !rest.trim().is_empty())
        })
    {
        return Err(format!(
            "{id}: wait는 `사람: <까닭>`이나 `시간: <까닭>`이다"
        ));
    }
    let fresh = match &mark.fresh {
        // 새 판만의 값은 근거와 기다림을 따로 적지 않아도 된다
        Some(f) => Some(level(m, f)?.0),
        None => None,
    };
    let (step, mut low, mut high) = level(m, mark)?;
    // 적어 준 흔들림은 넓히기만 한다
    (low, high) = (
        low.min(mark.low.unwrap_or(low)),
        high.max(mark.high.unwrap_or(high)),
    );
    Ok(Graded {
        step,
        low,
        high,
        at,
        mark: mark.clone(),
        fresh,
        split: None,
    })
}

/// (단계, 아래, 위).
fn level(m: &Metric, mark: &Mark) -> Result<(u32, u32, u32), String> {
    let id = &m.id;
    if mark.unknown {
        return Ok((25, 0, 100));
    }
    let mut step = match (&m.bounds, mark.value) {
        (Some(bounds), Some(value)) if value.is_finite() => {
            let falling = bounds[0] > bounds[3];
            let met = |b: &&f64| if falling { value <= **b } else { value >= **b };
            let counted = 25 * bounds.iter().take_while(met).count() as u32;
            match mark.step {
                Some(given) if given > counted => {
                    return Err(format!(
                        "{id}: 잰 수 {value}는 {counted}%인데 {given}%로 적었다"
                    ));
                }
                // 수 밖의 조건을 못 채웠으면 낮춰 적을 수 있다
                Some(given) => given,
                None => counted,
            }
        }
        (Some(_), _) => return Err(format!("{id}: 잰 수(value)가 없다. 못 쟀으면 unknown이다")),
        (None, _) => mark
            .step
            .ok_or_else(|| format!("{id}: 단계(step)가 없다. 못 쟀으면 unknown이다"))?,
    };
    if !STEPS.contains(&step) {
        return Err(format!("{id}: 단계는 0·25·50·75·100만 준다: {step}"));
    }
    if mark.n.is_some_and(|n| n < SMALL) {
        step = step.min(75);
        return Ok((step, step.saturating_sub(25), step + 25));
    }
    Ok((step, step, step))
}

impl Scored {
    fn sum(&self, r: &Rubric, pick: impl Fn(&Graded) -> u32) -> f64 {
        r.metrics
            .iter()
            .filter_map(|m| Some(m.points * f64::from(pick(self.marks.get(&m.id)?)) / 100.0))
            .sum()
    }

    pub(super) fn total(&self, r: &Rubric) -> f64 {
        self.sum(r, |g| g.step)
    }

    fn span(&self, r: &Rubric) -> (f64, f64) {
        self.range
            .unwrap_or_else(|| (self.sum(r, |g| g.low), self.sum(r, |g| g.high)))
    }

    /// 새 판만의 값이 있는 지표를 그 값으로 바꾼 총점. 하나도 없으면 없다.
    fn fresh(&self, r: &Rubric) -> Option<f64> {
        let any = self.marks.values().any(|g| g.fresh.is_some());
        any.then(|| self.sum(r, |g| g.fresh.unwrap_or(g.step)))
    }

    /// 앞 점수에서 단계가 바뀐 지표와 점수 차이. 앞 점수가 없거나 기준표가 다르면 비었다.
    fn moved<'a>(&'a self, before: Option<&Scored>, r: &'a Rubric) -> Vec<(&'a Metric, u32, f64)> {
        let Some(before) = before.filter(|b| b.rubric == self.rubric) else {
            return Vec::new();
        };
        let change = |m: &'a Metric| {
            let (old, new) = (before.marks.get(&m.id)?.step, self.marks.get(&m.id)?.step);
            let gain = m.points * (f64::from(new) - f64::from(old)) / 100.0;
            (old != new).then_some((m, old, gain))
        };
        r.metrics.iter().filter_map(change).collect()
    }

    /// 까닭별 점수 차이.
    fn split(&self, before: Option<&Scored>, r: &Rubric) -> BTreeMap<&'static str, f64> {
        let mut out = BTreeMap::new();
        for (m, _, gain) in self.moved(before, r) {
            *out.entry(cause_of(&self.marks[&m.id])).or_insert(0.0) += gain;
        }
        out
    }
}

const CAUSES: &[(&str, &str)] = &[
    ("real", "실제로 달라짐"),
    ("method", "세는 방법·기록이 바뀜"),
    ("window", "재는 기간이 밀림"),
];

fn cause_of(g: &Graded) -> &'static str {
    let given = g.mark.cause.as_deref();
    CAUSES
        .iter()
        .find(|(k, _)| Some(*k) == given)
        .map_or("method", |(k, _)| k)
}

fn label(cause: &str) -> &'static str {
    CAUSES
        .iter()
        .find(|(k, _)| *k == cause)
        .map_or("", |(_, l)| l)
}

/// 기본 브랜치에 커밋된 파일의 글.
fn committed_text(repo: &Repo, config: &Config, path: &str) -> Option<String> {
    let blob = (base_ref(repo, config), path.to_string());
    let text = GitCli::cli(repo.root.clone())
        .show_blobs(&[blob])
        .yes()?
        .pop()??;
    Some(String::from_utf8_lossy(&text).replace("\r\n", "\n"))
}

/// 승인을 물을 수 있는 기준표: 레저의 초안, 기본 브랜치에 커밋된 것, 작업 트리의 것. 이미 승인된 글은 뺀다.
fn proposals(repo: &Repo, config: &Config, scores: &Scores) -> Vec<Text> {
    let tree = std::fs::read_to_string(repo.root.join(RUBRIC)).ok();
    let files = [committed_text(repo, config, RUBRIC), tree];
    let files = files.into_iter().flatten().map(|text| Text {
        sha: digest(&text),
        text,
    });
    let mut out: Vec<Text> = Vec::new();
    for t in scores.waiting.iter().cloned().chain(files) {
        let known = scores.approved.as_ref().is_some_and(|a| a.sha == t.sha);
        if !known && !out.iter().any(|o| o.sha == t.sha) {
            out.push(t);
        }
    }
    out
}

fn ask_line(sha: &str) -> String {
    let (short, pin) = (&sha[..12], pin(sha));
    format!(
        "승인은 사람이 한다: lead가 `fullops decision add --sha {pin} --question \"RSI 기준표 {short}을 승인할까요?\"`로 묻고, 사용자가 lead 세션에 직접 답하면 `fullops decision answer <ID> --answer \"승인\" --sha {pin}` 뒤에 `fullops rsi check rubric --decision <ID>`로 적는다"
    )
}

/// 승인된 기준표로 읽은 점수. 레저 앞에 커밋된 옛 측정을 잇는다.
pub(super) struct Standing {
    pub(super) rubric: Rubric,
    sha: String,
    official: Vec<Scored>,
    draft: Option<Scored>,
}

impl Standing {
    pub(super) fn last(&self) -> Option<&Scored> {
        self.official.last()
    }

    pub(super) fn total(&self) -> Option<f64> {
        self.last().map(|s| s.total(&self.rubric))
    }

    /// 실제로 오른 마지막 측정의 시각(첫 측정 포함).
    fn risen_at(&self) -> i64 {
        let mut at = self.official.first().map_or(0, |s| s.t);
        for pair in self.official.windows(2) {
            let real = pair[1].split(Some(&pair[0]), &self.rubric);
            if real.get("real").is_some_and(|g| *g > 0.0) {
                at = pair[1].t;
            }
        }
        at
    }

    /// 오르지 않은 채 돈 회차 수.
    fn flat_cycles(&self, ledger: &Ledger) -> u32 {
        ledger.cycles_since(self.risen_at().max(ledger.resumed_at) + 1)
    }
}

/// 승인된 기준표가 있으면 점수 방식으로 돈다. 없으면 `None`이고 회차는 전처럼 돈다.
pub(super) fn standing(repo: &Repo, config: &Config, ledger: &Ledger) -> Option<Standing> {
    ledger.scores.approved.as_ref()?;
    stand(
        &ledger.scores,
        committed_text(repo, config, SEEDS).as_deref(),
    )
}

/// `standing`의 셈. `seeds`는 커밋된 옛 측정의 글이다.
pub(super) fn stand(scores: &Scores, seeds: Option<&str>) -> Option<Standing> {
    let approved = scores.approved.as_ref()?;
    let rubric = parse_rubric(&approved.text).ok()?;
    let seeds: Vec<Seed> = seeds
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    let of = |seed: Seed| -> Option<Scored> {
        let marks = rubric.metrics.iter().map(|m| {
            let g = grade(m, seed.metrics.get(&m.id)?, seed.at).ok()?;
            Some((m.id.clone(), g))
        });
        Some(Scored {
            t: seed.at,
            by: None,
            rubric: seed.rubric,
            version: seed.version,
            window: seed.window,
            marks: marks.collect::<Option<_>>()?,
            range: seed.range,
            outcomes: Vec::new(),
        })
    };
    let official = seeds
        .into_iter()
        .filter_map(of)
        .chain(scores.official.iter().cloned())
        // 다른 기준표로 잰 점수와는 견주지 않는다
        .filter(|s| s.rubric == approved.sha)
        .collect();
    Some(Standing {
        rubric,
        sha: approved.sha.clone(),
        official,
        draft: scores.draft.clone(),
    })
}

/// 지금 잴 것: (`measure`·`confirm`, 까닭, 지표).
type Due = (&'static str, String, Vec<String>);

/// 처음, 릴리스 뒤(하루에 한 번까지), 정한 간격, 오르지 않음을 확인할 때만 잰다.
/// 다시 재는 것은 세는 지표와, 그 사이 과제가 겨눈 판단 지표뿐이다.
fn due(s: &Standing, ledger: &Ledger, cfg: &RsiConfig, me: Option<&str>, now: i64) -> Option<Due> {
    if let Some(draft) = &s.draft {
        let mine = me.is_some() && draft.by.as_deref() == me;
        let changed = to_confirm(s, draft);
        return (!mine).then(|| {
            let why = "다른 세션이 잰 초안을 이 세션이 따로 채점한다".to_string();
            ("confirm", why, changed)
        });
    }
    let Some(last) = s.last() else {
        let all = s.rubric.metrics.iter().map(|m| m.id.clone()).collect();
        return Some(("measure", "첫 측정".into(), all));
    };
    let age = now - last.t;
    let released = ledger
        .items
        .iter()
        .any(|i| i.released_at > Some(last.t) && age >= DAY);
    let every = i64::from(cfg.score_every_days) * DAY;
    let why = if released {
        "지난 측정 뒤에 릴리스가 있다".to_string()
    } else if every > 0 && age >= every {
        format!("지난 측정에서 {}일이 지났다", age / DAY)
    } else if age >= DAY && last.t <= s.risen_at() && s.flat_cycles(ledger) >= FLAT_CYCLES {
        format!("{FLAT_CYCLES}회차 동안 다시 재지 않았다")
    } else {
        return None;
    };
    let touched: BTreeSet<&str> = ledger
        .items
        .iter()
        .filter(|i| i.closed_at.max(i.released_at) > Some(last.t))
        .filter_map(|i| ledger.scores.aims.get(&i.id))
        .flatten()
        .map(|a| a.metric.as_str())
        .collect();
    let ids = s.rubric.metrics.iter();
    let ids = ids.filter(|m| m.by == By::Count || touched.contains(m.id.as_str()));
    Some(("measure", why, ids.map(|m| m.id.clone()).collect()))
}

/// 초안에서 다른 세션이 따로 채점할 지표: 단계가 바뀐 것, 첫 측정이면 전부.
fn to_confirm(s: &Standing, draft: &Scored) -> Vec<String> {
    match s.last() {
        None => draft.marks.keys().cloned().collect(),
        Some(last) => {
            let moved = draft.moved(Some(last), &s.rubric);
            moved.iter().map(|(m, ..)| m.id.clone()).collect()
        }
    }
}

/// 점수로 멈출 까닭: 목표에 닿음, 오르지 않음. 확정된 점수만 본다.
/// 남은 잃은 점수가 모두 사람 결정이나 시간을 기다리면 `waiting`이다(다른 후보가 있으면 그것은 한다).
pub(super) fn stop(s: &Standing, ledger: &Ledger, cfg: &RsiConfig) -> Option<Stop> {
    let last = s.last()?;
    let total = last.total(&s.rubric);
    if let Some(target) = cfg.target_score.filter(|t| total >= f64::from(*t)) {
        let why = format!(
            "점수 {total:.1}이 목표 {target}에 닿았습니다. 사람에게 알리고 멈춥니다. 더 하려면 사람이 `[rsi] target_score`를 올립니다."
        );
        return Some(("target", why, None));
    }
    let lost = losses(s, ledger);
    if !lost.is_empty() && lost.iter().all(|l| l.wait.is_some()) {
        let why = |l: &Loss| format!("{}({})", l.metric, l.wait.as_deref().unwrap_or(""));
        let why = lost.iter().map(why).collect::<Vec<_>>().join(", ");
        let why = format!("남은 잃은 점수가 모두 기다리는 것입니다: {why}");
        return Some(("waiting", why, None));
    }
    let flat = s.flat_cycles(ledger);
    (flat >= FLAT_CYCLES && last.t > s.risen_at()).then(|| {
        let why = format!(
            "{flat}회차 동안 점수가 실제로 오르지 않았습니다({total:.1}). 사람이 까닭을 보고 터미널에서 `fullops rsi resume`으로 풉니다."
        );
        ("flat", why, None)
    })
}

/// 잃은 점수 하나.
#[derive(Debug, Serialize)]
struct Loss<'a> {
    metric: &'a str,
    title: &'a str,
    step: u32,
    lost: f64,
    /// 다음 단계로 오르면 얻는 점수와 그 조건.
    gain: f64,
    next: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    value: &'a str,
    /// 최근 며칠의 기록으로 재는 지표(고쳐도 늦게 움직인다).
    #[serde(skip_serializing_if = "is_zero")]
    days: u32,
    /// 지금 고를 수 없는 까닭.
    #[serde(skip_serializing_if = "Option::is_none")]
    wait: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// 잃은 점수가 큰 순서. 열린 과제가 겨눈 지표는 그 과제를 기다린다.
fn losses<'a>(s: &'a Standing, ledger: &Ledger) -> Vec<Loss<'a>> {
    let Some(last) = s.last() else {
        return Vec::new();
    };
    let holder = |id: &str| {
        let open = |i: &&Item| matches!(i.status.as_str(), "proposed" | "started");
        let aims = |i: &&Item| {
            let aims = ledger.scores.aims.get(&i.id);
            aims.is_some_and(|a| a.iter().any(|a| a.metric == id))
        };
        ledger.items.iter().filter(open).find(aims)
    };
    let mut out: Vec<Loss> = s
        .rubric
        .metrics
        .iter()
        .filter_map(|m| {
            let g = last.marks.get(&m.id).filter(|g| g.step < 100)?;
            Some(Loss {
                metric: &m.id,
                title: &m.title,
                step: g.step,
                lost: m.points * f64::from(100 - g.step) / 100.0,
                gain: m.points / 4.0,
                next: &m.steps[(g.step / 25) as usize + 1],
                value: &g.mark.text,
                days: m.days,
                wait: match holder(&m.id) {
                    Some(i) => Some(format!("과제: {}", i.id)),
                    None => g.mark.wait.clone(),
                },
            })
        })
        .collect();
    out.sort_by(|a, b| b.lost.total_cmp(&a.lost));
    out
}

/// `tick`·`observe`·`gate`가 쓰는 점수 쪽 판단.
#[derive(Default)]
pub(super) struct Outlook {
    pub(super) lines: Vec<String>,
    pub(super) value: Value,
    /// `measure`·`confirm`.
    pub(super) todo: Option<&'static str>,
    pub(super) stop: Option<Stop>,
    /// 고를 수 있는 잃은 점수가 있다.
    pub(super) work: bool,
}

pub(super) fn outlook(ctx: &Ctx, v: &Seen, cfg: &RsiConfig, now: i64) -> Outlook {
    let mut out = Outlook::default();
    let scores = &v.ledger.scores;
    let asked = proposals(&v.repo, &v.config, scores);
    let Some(s) = standing(&v.repo, &v.config, &v.ledger) else {
        let (state, line) = match asked.first() {
            Some(t) => (
                "needs_approval",
                format!("기준표가 승인을 기다립니다. {}.", ask_line(&t.sha)),
            ),
            None => (
                "no_rubric",
                "기준표가 없습니다. 이번 회차에 초안을 함께 냅니다(스킬의 score.md). 승인 전에는 전처럼 돕니다.".into(),
            ),
        };
        out.lines.push(format!("점수: {line}"));
        out.value = json!({ "state": state, "sha": asked.first().map(|t| &t.sha) });
        return out;
    };
    let caller = || ctx.caller().ok()?.sid.map(|s| s.to_string());
    let me = crate::cli::session_handle().or_else(caller);
    let due = due(&s, &v.ledger, cfg, me.as_deref(), now);
    out.stop = stop(&s, &v.ledger, cfg);
    let losses = losses(&s, &v.ledger);
    out.work = losses.iter().any(|l| l.wait.is_none());
    out.lines.push(match s.last() {
        Some(last) => head_line(&s, last, cfg),
        None => "점수: 아직 확정된 측정이 없습니다.".into(),
    });
    if let Some(t) = asked.first() {
        out.lines.push(format!(
            "점수: 승인되지 않은 기준표 {}이 있습니다. 승인된 기준표 {}로 계속 잽니다. {}.",
            &t.sha[..12],
            &s.sha[..12],
            ask_line(&t.sha)
        ));
    }
    if s.draft.is_some() && due.is_none() {
        out.lines
            .push("점수: 이 세션이 잰 초안은 다른 세션이 확정합니다.".into());
    }
    if let Some((what, why, ids)) = &due {
        out.todo = Some(what);
        out.lines.push(format!(
            "점수 할 일: {what}({why}). 지표 {}: {}",
            ids.len(),
            ids.join(", ")
        ));
    }
    if let Some((code, why, _)) = &out.stop {
        out.lines.push(format!("점수 멈춤[{code}]: {why}"));
    }
    for l in losses.iter().take(LOSS_SHOW) {
        out.lines.push(format!(
            "- 잃은 점수 {} {} {}% −{:.2} | 다음 단계 +{:.2}: {}{}",
            l.metric,
            l.title,
            l.step,
            l.lost,
            l.gain,
            l.next,
            l.wait
                .as_ref()
                .map(|w| format!(" [{w}]"))
                .unwrap_or_default()
        ));
    }
    let task = due.as_ref().map(|(what, why, ids)| {
        let of = |m: &&Metric| ids.contains(&m.id);
        let how = |m: &Metric| json!({ "id": m.id, "title": m.title, "by": if m.by == By::Count { "count" } else { "judge" }, "how": m.how, "steps": m.steps, "days": m.days });
        json!({ "what": what, "why": why, "metrics": s.rubric.metrics.iter().filter(of).map(how).collect::<Vec<_>>() })
    });
    let last = s.last();
    out.value = json!({
        "state": "on", "rubric": s.sha, "target": cfg.target_score,
        "total": s.total(), "range": last.map(|l| l.span(&s.rubric)), "fresh_total": last.and_then(|l| l.fresh(&s.rubric)),
        "at": last.map(|l| l.t), "version": last.map(|l| &l.version),
        "todo": task, "stop": out.stop.as_ref().map(|(code, why, _)| json!({ "code": code, "why": why })),
        "losses": losses.iter().take(LOSS_SHOW).collect::<Vec<_>>(),
    });
    out
}

fn head_line(s: &Standing, last: &Scored, cfg: &RsiConfig) -> String {
    let (low, high) = last.span(&s.rubric);
    let target = cfg.target_score;
    format!(
        "점수: {:.1} / 100(흔들림 {low:.1}~{high:.1}, 목표 {}, {} 판, {})",
        last.total(&s.rubric),
        target.map_or("없음".into(), |t| t.to_string()),
        last.version,
        super::super::task::date_of(last.t)
    )
}

/// `rsi add --metric`: `4c:25`, `3b:50,3c:75`, 점수 밖이면 `none:<결함|보안|손실|지시> <까닭>`.
/// 확정된 점수가 있는 레포에서는 반드시 적는다. 없으면 적을 것이 없다.
pub(super) fn aims(
    ctx: &Ctx,
    ledger: &Ledger,
    given: Option<&str>,
) -> Result<Option<Value>, CliError> {
    let usage = |why: String| Err(CliError::Usage(why));
    let standing = standing(ctx.repo()?, ctx.config()?, ledger);
    let last = standing.as_ref().and_then(Standing::last);
    let (Some(s), Some(last)) = (&standing, last) else {
        return match given {
            Some(_) => usage("확정된 점수가 없어 `--metric`을 받지 않습니다.".into()),
            None => Ok(None),
        };
    };
    let Some(given) = given else {
        return usage(
            "어느 지표를 몇 %로 올리는 과제인지 `--metric <지표>:<단계>`로 적습니다(여럿이면 쉼표). 점수에 안 잡히는 결함·보안·손실·지시는 `--metric \"none:<갈래> <까닭>\"`입니다.".into(),
        );
    };
    if let Some(why) = given.strip_prefix("none:") {
        let why = why.trim();
        let named = |k: &&str| {
            why.strip_prefix(*k)
                .is_some_and(|rest| !rest.trim().is_empty())
        };
        if !URGENT.iter().any(|k| named(&k)) {
            return usage(format!(
                "`none:` 뒤에는 {} 가운데 하나와 까닭을 적습니다.",
                URGENT.join("·")
            ));
        }
        return Ok(Some(json!({ "aims": [], "urgent": why })));
    }
    let mut out: Vec<Aim> = Vec::new();
    for part in given.split(',') {
        let (id, to) = part.trim().split_once(':').unwrap_or((part.trim(), ""));
        let Some(from) = last.marks.get(id).map(|g| g.step) else {
            let ids: Vec<&str> = s.rubric.metrics.iter().map(|m| m.id.as_str()).collect();
            return usage(format!(
                "기준표에 없는 지표입니다: {id}. {}",
                ids.join(", ")
            ));
        };
        let to = to.trim_end_matches('%').parse().unwrap_or(1);
        if !STEPS.contains(&to) || to <= from {
            return usage(format!(
                "{id}는 지금 {from}%입니다. 그보다 높은 단계(25·50·75·100)를 적습니다."
            ));
        }
        out.push(Aim {
            metric: id.into(),
            from,
            to,
        });
    }
    Ok(Some(json!({ "aims": out })))
}

/// 넘기는 본문에 싣는 가설 줄.
pub(super) fn aim_line(ledger: &Ledger, id: &str) -> Option<String> {
    let aims = ledger.scores.aims.get(id)?;
    if aims.is_empty() {
        return Some("점수: 점수에 안 잡히는 급한 과제입니다.".into());
    }
    let one = |a: &Aim| format!("{} {}% → {}%", a.metric, a.from, a.to);
    let aims: Vec<String> = aims.iter().map(one).collect();
    Some(format!(
        "점수 가설: {}. 기준표(`{RUBRIC}`)와 점수 기록은 고치지 않습니다. 다른 지표를 떨어뜨리면 완료 보고에 적습니다.",
        aims.join(", ")
    ))
}

/// 이번 회차가 남긴 점수 쪽 결과.
#[derive(Default)]
pub(super) struct Report {
    /// 회차 기록에 싣는 글.
    pub(super) text: String,
    pub(super) value: Value,
    /// 이 측정으로 새로 생긴 멈춤.
    pub(super) stop: Option<Stop>,
}

fn load(path: &str) -> Result<String, CliError> {
    std::fs::read_to_string(path)
        .map_err(|e| CliError::Usage(format!("{path}를 읽지 못했습니다: {e}")))
}

/// `rsi record --rubric <파일>`: 기준표 초안을 레저에 둔다. 승인 전에는 아무것도 바꾸지 않는다.
pub(super) fn submit_rubric(repo: &Repo, now: i64, path: &str) -> Result<Report, CliError> {
    let text = load(path)?.replace("\r\n", "\n");
    parse_rubric(&text).map_err(|bad| {
        CliError::Usage(format!("기준표가 맞지 않습니다:\n- {}", bad.join("\n- ")))
    })?;
    let sha = digest(&text);
    let _lock = lock(repo)?;
    append(repo, &rubric_line(now, "draft", &sha, &text, json!({})))?;
    Ok(Report {
        text: format!("- 기준표 초안 {}을 냈다. {}.", &sha[..12], ask_line(&sha)),
        value: json!({ "rubric": sha, "status": "draft" }),
        stop: None,
    })
}

pub(super) fn rubric_line(t: i64, status: &str, sha: &str, text: &str, more: Value) -> Line {
    let mut metrics = json!({ "sha": sha, "text": text });
    if let (Some(m), Some(more)) = (metrics.as_object_mut(), more.as_object()) {
        m.extend(more.clone());
    }
    Line {
        t,
        ev: "rubric".into(),
        status: Some(status.into()),
        metrics: Some(metrics),
        ..Line::default()
    }
}

/// `rsi check rubric [--decision <ID>]`: 기준표를 검사하고, 사람이 승인한 결정이 있으면 적는다.
pub(super) fn rubric_cmd(ctx: &Ctx, now: i64, decision: Option<&str>) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(stop) = tampered(&ledger) {
        return halt(ctx, stop);
    }
    let asked = proposals(repo, config, &ledger.scores);
    let approved = ledger.scores.approved.as_ref();
    let Some(decision) = decision else {
        let Some(t) = asked.first() else {
            let Some(a) = approved else {
                let why = format!(
                    "기준표가 없습니다. `fullops rsi observe rubric`의 양식으로 초안을 만들어 `fullops rsi record … --rubric <파일>`로 냅니다(레포의 자리는 `{RUBRIC}`)."
                );
                return halt(ctx, ("no_rubric", why, None));
            };
            ctx.print(
                &format!("기준표 {}은 승인된 그대로입니다.", &a.sha[..12]),
                json!({ "approved": a.sha }),
            );
            return Ok(EXIT_OK);
        };
        if let Err(bad) = parse_rubric(&t.text) {
            let why = format!("기준표가 맞지 않습니다:\n- {}", bad.join("\n- "));
            return halt(ctx, ("invalid", why, None));
        }
        let why = format!(
            "기준표 {}은 승인되지 않았습니다. {}.",
            t.sha,
            ask_line(&t.sha)
        );
        return halt(ctx, ("unapproved", why, None));
    };
    let refuse = |why: &str| {
        let why = format!("결정 {decision}으로 기준표를 승인하지 않습니다: {why}");
        halt(ctx, ("decision", why, None))
    };
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let found = state.decisions.iter().find(|d| {
        d.id.as_str() == decision && d.status == fullops_core::model::DecisionStatus::Answered
    });
    let Some(d) = found else {
        return refuse("답이 난 결정이 아닙니다.");
    };
    let bound = |t: &&Text| d.sha.as_ref().is_some_and(|s| s.as_str() == pin(&t.sha));
    let Some(t) = asked.iter().find(bound) else {
        return refuse(
            "지금 승인을 기다리는 기준표의 해시에 묶이지 않았습니다(글이 바뀌었으면 새로 묻습니다).",
        );
    };
    // 보호 경로 면제와 같은 규칙: 사람 입력이 확인된 답만 받는다
    if d.extra.get("human_turn") != Some(&json!(true)) {
        return refuse(
            "사람 입력을 확인하지 못한 답입니다. 새로 열어 lead 세션에서 사용자가 직접 답합니다.",
        );
    }
    // `승인하지 않음`을 승인으로 읽지 않게 낱말이 같을 때만 받는다
    let answer = d.answer.as_deref().unwrap_or("").replace("(추천)", "");
    let answer = answer.trim().trim_end_matches(['.', '!']);
    if !["승인", "승인함", "승인합니다"].contains(&answer) {
        return refuse("답이 `승인`이 아닙니다.");
    }
    if let Err(bad) = parse_rubric(&t.text) {
        return refuse(&format!("기준표가 맞지 않습니다: {}", bad.join("; ")));
    }
    let more = json!({ "decision": decision, "decided_by": approver(d), "before": approved.map(|a| &a.sha) });
    append(repo, &rubric_line(now, "approved", &t.sha, &t.text, more))?;
    ctx.print(
        &format!(
            "기준표 {}의 승인을 적었습니다(결정 {decision}). 다음 회차가 첫 점수를 잽니다.",
            &t.sha[..12]
        ),
        json!({ "approved": t.sha, "decision": decision }),
    );
    Ok(EXIT_OK)
}

/// `rsi observe rubric`: 승인된 기준표, 없으면 승인을 기다리는 것, 그것도 없으면 양식.
pub(super) fn show_rubric(ctx: &Ctx) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let scores = read_ledger(repo).scores;
    let asked = proposals(repo, config, &scores);
    let (state, sha, text) = match (&scores.approved, asked.first()) {
        (Some(a), _) => ("approved", Some(&a.sha), a.text.as_str()),
        (None, Some(t)) => ("needs_approval", Some(&t.sha), t.text.as_str()),
        (None, None) => ("template", None, crate::assets::RSI_RUBRIC_TEMPLATE),
    };
    ctx.print(text, json!({ "state": state, "sha": sha, "text": text, "waiting": asked.first().map(|t| &t.sha) }));
    Ok(EXIT_OK)
}

/// 승인된 초안을 레포에 옮길 글. 레포의 파일이 없거나 예전에 승인한 글일 때만이다(사람이 고치던 글을 덮지 않는다).
pub(super) fn rubric_to_land(repo: &Repo) -> Option<String> {
    let scores = read_ledger(repo).scores;
    let approved = scores.approved?;
    let file = std::fs::read_to_string(repo.root.join(RUBRIC)).ok();
    let stale = file.is_none_or(|f| {
        let sha = digest(&f);
        sha != approved.sha && scores.past.contains(&sha)
    });
    stale.then_some(approved.text)
}

/// `rsi record --score <파일>`: 측정을 받는다. 단계가 바뀌지 않으면 바로 확정하고, 바뀌면 초안으로 두어 다른 세션이 확정한다.
/// 초안이 있고 부른 세션이 잰 세션도 고친 세션도 아니면 확정이다. 두 채점이 갈리면 낮은 쪽을 쓴다.
pub(super) fn submit(
    ctx: &Ctx,
    v: &Seen,
    cfg: &RsiConfig,
    now: i64,
    path: &str,
) -> Result<Report, CliError> {
    let sheet: Sheet = serde_json::from_str(&load(path)?)
        .map_err(|e| CliError::Usage(format!("{path}: 측정 파일이 맞지 않습니다: {e}")))?;
    let _lock = lock(&v.repo)?;
    // 잠금 안에서 다시 읽는다: 그 사이 다른 세션이 초안을 냈거나 확정했을 수 있다
    let ledger = read_ledger(&v.repo);
    if let Some((_, why, _)) = tampered(&ledger) {
        return Err(CliError::Usage(why));
    }
    let Some(s) = standing(&v.repo, &v.config, &ledger) else {
        return Err(CliError::Usage(
            "승인된 기준표가 없어 점수를 받지 않습니다(`fullops rsi check rubric`).".into(),
        ));
    };
    let caller = ctx.caller().ok().and_then(|c| c.sid.map(|s| s.to_string()));
    let me = crate::cli::session_handle().or(caller.clone());
    let done = weigh(&s, &ledger, cfg, &sheet, me.as_deref(), now, &|since| {
        fixers(v, &ledger, since, me.as_deref(), caller.as_deref())
    })
    .map_err(|bad| CliError::Usage(format!("측정을 받지 않습니다:\n- {}", bad.join("\n- "))))?;
    let line = Line {
        t: now,
        ev: "score".into(),
        status: Some(if done.official { "official" } else { "draft" }.into()),
        metrics: Some(serde_json::to_value(&done.scored).unwrap_or(Value::Null)),
        by: me.clone(),
        ..Line::default()
    };
    append(&v.repo, &line)?;
    if !done.official {
        let ids = to_confirm(&s, &done.scored);
        let text = format!(
            "- 점수 초안을 냈다({}개 지표의 단계가 바뀜: {}). 다른 세션이 따로 채점해 확정할 때까지 공식 점수는 그대로다.",
            ids.len(),
            ids.join(", ")
        );
        return Ok(Report {
            text,
            value: json!({ "status": "draft", "confirm": ids }),
            stop: None,
        });
    }
    let after = standing(&v.repo, &v.config, &read_ledger(&v.repo));
    let text = table(&s, s.last(), &done.scored, cfg);
    let stopped = after.as_ref().and_then(|a| stop(a, &ledger, cfg));
    Ok(Report {
        text,
        value: json!({
            "status": "official", "before": s.total(), "total": done.scored.total(&s.rubric),
            "range": done.scored.span(&s.rubric), "fresh_total": done.scored.fresh(&s.rubric),
            "by_cause": done.scored.split(s.last(), &s.rubric), "outcomes": done.scored.outcomes,
        }),
        stop: stopped.filter(|new| stop(&s, &ledger, cfg).is_none_or(|old| old.0 != new.0)),
    })
}

/// 부른 세션이 지난 확정 뒤에 RSI 과제를 고친 쪽인가: 스스로 맡았거나, 병합·릴리스를 적었거나, 그 과제를 배정받았다.
fn fixers(v: &Seen, ledger: &Ledger, since: i64, me: Option<&str>, sid: Option<&str>) -> bool {
    let own = |s: &str| Some(s) == me || Some(s) == sid;
    let wrote = ledger.scores.fixers.iter();
    let mut wrote = wrote.filter(|(t, _)| *t > since);
    wrote.any(|(_, s)| own(s))
        || v.state.dispatches.iter().any(|d| {
            d.started_at > since
                && d.is_work()
                && ledger.item(d.key.as_str()).is_some()
                && (d.terminal.as_deref().is_some_and(own)
                    || d.bound_session.as_ref().is_some_and(|b| own(b.as_str())))
        })
}

#[derive(Debug)]
struct Weighed {
    scored: Scored,
    official: bool,
}

/// 측정을 앞 점수에 얹는다. 레저를 쓰지 않는다.
fn weigh(
    s: &Standing,
    ledger: &Ledger,
    cfg: &RsiConfig,
    sheet: &Sheet,
    me: Option<&str>,
    now: i64,
    fixed: &dyn Fn(i64) -> bool,
) -> Result<Weighed, Vec<String>> {
    let mut bad = Vec::new();
    if sheet.version.trim().is_empty() || sheet.window.trim().is_empty() {
        bad.push("version(잰 판)과 window(기록의 기간)를 적는다".to_string());
    }
    let last = s.last();
    let other = s
        .draft
        .as_ref()
        .filter(|d| me.is_none() || d.by.as_deref() != me);
    let confirming = other.map(|d| to_confirm(s, d));
    // 확정은 갈린 지표만 본다(스크립트가 낸 다른 지표가 섞여 와도 된다)
    let wanted = |id: &str| {
        confirming
            .as_ref()
            .is_none_or(|c| c.iter().any(|x| x == id))
    };
    let mut marks = BTreeMap::new();
    for (id, mark) in sheet.metrics.iter().filter(|(id, _)| wanted(id)) {
        let Some(m) = s.rubric.metrics.iter().find(|m| m.id == *id) else {
            bad.push(format!("{id}: 기준표에 없는 지표다"));
            continue;
        };
        match grade(m, mark, now) {
            Ok(g) => {
                let before = last.and_then(|l| l.marks.get(id)).map(|b| b.step);
                let named = |c: &String| CAUSES.iter().any(|(k, _)| k == c);
                let told = mark.cause.as_ref().is_some_and(named)
                    && mark.why.as_ref().is_some_and(|w| !w.trim().is_empty());
                if before.is_some_and(|b| b != g.step) && !told {
                    bad.push(format!(
                        "{id}: {}% → {}%다. 까닭의 갈래(cause: real·method·window)와 설명(why)을 적는다",
                        before.unwrap_or(0),
                        g.step
                    ));
                }
                marks.insert(id.clone(), g);
            }
            Err(why) => bad.push(why),
        }
    }
    let needed = match (&confirming, due(s, ledger, cfg, me, now)) {
        (Some(ids), _) => ids.clone(),
        (None, Some((_, _, ids))) => ids,
        // 이 세션이 자기 초안을 고쳐 다시 내는 것이면 첫 측정은 여전히 전부다
        (None, None) if last.is_none() => s.rubric.metrics.iter().map(|m| m.id.clone()).collect(),
        (None, None) => Vec::new(),
    };
    let missing: Vec<&str> = needed
        .iter()
        .filter(|id| !sheet.metrics.contains_key(*id))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        bad.push(format!("빠진 지표: {}", missing.join(", ")));
    }
    if marks.is_empty() && bad.is_empty() {
        bad.push("잰 지표가 없다".into());
    }
    if let Some(draft) = other {
        // 잰 세션과 고친 세션은 확정하지 못한다. 세션을 모르면 가릴 수 없다
        if me.is_none() || draft.by.is_none() {
            bad.push("세션을 알 수 없어 확정하지 못한다(Orca 세션에서 잰다)".into());
        } else if fixed(last.map_or(0, |l| l.t)) {
            bad.push(
                "지난 확정 뒤에 RSI 과제를 고친 세션은 점수를 확정하지 못한다. 다른 세션이 한다"
                    .into(),
            );
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let mut scored = match other {
        Some(draft) => {
            let mut merged = draft.clone();
            for (id, second) in marks {
                if let Some(first) = merged.marks.get(&id) {
                    let both = settle(first, second);
                    merged.marks.insert(id, both);
                }
            }
            merged
        }
        None => {
            // 재지 않은 지표는 앞 점수를 잇는다
            let mut all = last.map(|l| l.marks.clone()).unwrap_or_default();
            for g in all.values_mut() {
                (g.mark.cause, g.mark.why, g.split) = (None, None, None);
            }
            all.extend(marks);
            Scored {
                t: now,
                by: me.map(str::to_string),
                rubric: s.sha.clone(),
                version: sheet.version.trim().into(),
                window: sheet.window.trim().into(),
                marks: all,
                range: None,
                outcomes: Vec::new(),
            }
        }
    };
    let official = other.is_some() || (last.is_some() && scored.moved(last, &s.rubric).is_empty());
    // 잰 세션을 모르는 초안은 아무도 확정하지 못한다
    if !official && me.is_none() {
        return Err(vec![
            "세션을 알 수 없어 단계가 바뀐 측정을 받지 않는다(Orca 세션에서 잰다)".into(),
        ]);
    }
    if official {
        scored.outcomes = outcomes(s, ledger, &scored);
    }
    Ok(Weighed { scored, official })
}

/// 두 채점을 하나로: 낮은 단계, 넓은 흔들림. 둘 다 `real`일 때만 실제로 달라진 것으로 친다.
fn settle(first: &Graded, second: Graded) -> Graded {
    let mut out = match second.step < first.step {
        true => second.clone(),
        false => first.clone(),
    };
    out.low = first.low.min(second.low);
    out.high = first.high.max(second.high);
    out.fresh = first.fresh.min(second.fresh);
    out.split = (first.step != second.step).then_some((first.step, second.step));
    let doubted = [first, &second]
        .into_iter()
        .find(|g| g.mark.cause.as_deref().is_some_and(|c| c != "real"));
    if let Some(g) = doubted {
        (out.mark.cause, out.mark.why) = (g.mark.cause.clone(), g.mark.why.clone());
    }
    out
}

/// 끝난 과제의 가설이 이번 측정에서 맞았는가. 이번에 다시 잰 지표만 본다.
fn outcomes(s: &Standing, ledger: &Ledger, now: &Scored) -> Vec<Outcome> {
    let settled: BTreeSet<(&str, &str)> = s
        .official
        .iter()
        .flat_map(|o| &o.outcomes)
        .filter(|o| o.result != "late")
        .map(|o| (o.id.as_str(), o.aim.metric.as_str()))
        .collect();
    let done = |i: &&Item| {
        i.released_at.is_some()
            || matches!(i.status.as_str(), "adopted" | "no_effect" | "regressed")
    };
    let mut out = Vec::new();
    for i in ledger.items.iter().filter(done) {
        for aim in ledger.scores.aims.get(&i.id).into_iter().flatten() {
            let Some(g) = now.marks.get(&aim.metric) else {
                continue;
            };
            let measured = Some(g.at) > i.closed_at.min(i.released_at).or(i.closed_at);
            if settled.contains(&(i.id.as_str(), aim.metric.as_str())) || !measured {
                continue;
            }
            let result = match (g.step >= aim.to, cause_of(g)) {
                (true, "real") => "hit",
                (true, _) => "other",
                (false, _) if g.fresh.is_some_and(|f| f >= aim.to) => "late",
                (false, _) => "miss",
            };
            out.push(Outcome {
                id: i.id.clone(),
                aim: aim.clone(),
                got: g.step,
                result: result.into(),
            });
        }
    }
    out
}

fn signed(x: f64) -> String {
    format!("{}{:.2}", if x < 0.0 { "−" } else { "+" }, x.abs())
}

/// 회차 기록에 싣는 앞뒤 점수와 지표 표.
fn table(s: &Standing, before: Option<&Scored>, now: &Scored, cfg: &RsiConfig) -> String {
    let r = &s.rubric;
    let total = now.total(r);
    let mut out = vec![format!("- {}", head_line(s, now, cfg))];
    let moved = now.moved(before, r);
    if let Some(b) = before {
        let was = b.total(r);
        out.push(format!(
            "- 앞뒤: {was:.1} → {total:.1}({})",
            signed(total - was)
        ));
        for (cause, gain) in now.split(before, r) {
            out.push(format!("- {}: {}", label(cause), signed(gain)));
        }
    }
    let down: Vec<String> = moved
        .iter()
        .filter(|(.., gain)| *gain < 0.0)
        .map(|(m, old, gain)| {
            let new = now.marks[&m.id].step;
            format!("{} {} {old}% → {new}%({})", m.id, m.title, signed(*gain))
        })
        .collect();
    if !down.is_empty() {
        out.push(format!("- 떨어진 지표: {}", down.join(", ")));
    }
    if let Some(fresh) = now.fresh(r) {
        out.push(format!(
            "- 새 판 뒤의 기록만으로 보면 {fresh:.1}(공식 점수가 아니다)"
        ));
    }
    for o in &now.outcomes {
        let word = match o.result.as_str() {
            "hit" => "맞음",
            "other" => "단계는 닿았지만 까닭이 다름",
            "late" => "새 판 기록에서만 닿음(다음에 다시 본다)",
            _ => "틀림",
        };
        out.push(format!(
            "- 가설 {} {} {}% → {}%: {word}(지금 {}%)",
            o.id, o.aim.metric, o.aim.from, o.aim.to, o.got
        ));
    }
    out.push(format!("- 잰 기간: {}", now.window));
    out.push(String::new());
    out.push("| 지표 | 단계 | 흔들림 | 점수 | 값 | 새 판만 | 까닭 | 근거 |".into());
    out.push("|---|---|---|---|---|---|---|---|".into());
    let cell = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace('|', "\\|")
    };
    for m in &r.metrics {
        let Some(g) = now.marks.get(&m.id) else {
            continue;
        };
        let old = moved.iter().find(|(x, ..)| x.id == m.id);
        let step = match old {
            Some((_, old, _)) => format!("{old}% → {}%", g.step),
            None => format!("{}%", g.step),
        };
        let mut why = old.map_or(String::new(), |_| {
            let why = g.mark.why.as_deref().unwrap_or("");
            format!("{}: {why}", label(cause_of(g)))
        });
        if let Some((a, b)) = g.split {
            why.push_str(&format!(" (두 채점 {a}%·{b}%, 낮은 쪽)"));
        }
        if g.at < now.t {
            why.push_str(&format!("({}에 잰 값)", super::super::task::date_of(g.at)));
        }
        out.push(format!(
            "| {} {} | {step} | {}~{}% | {:.2} / {} | {} | {} | {} | {} |",
            m.id,
            cell(&m.title),
            g.low,
            g.high,
            m.points * f64::from(g.step) / 100.0,
            m.points,
            if g.mark.unknown {
                "모름".into()
            } else {
                cell(&g.mark.text)
            },
            g.fresh.map(|f| format!("{f}%")).unwrap_or_default(),
            cell(&why),
            cell(&g.mark.evidence)
        ));
    }
    out.join("\n")
}

/// 측정하지 않은 회차의 기록에 싣는 한 줄.
pub(super) fn standing_line(v: &Seen, cfg: &RsiConfig) -> Option<String> {
    let s = standing(&v.repo, &v.config, &v.ledger)?;
    let last = s.last()?;
    Some(format!("- {}", head_line(&s, last, cfg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 이 레포의 기준표를 승인한 레저와 커밋된 두 측정.
    fn ours() -> (Ledger, Standing) {
        let text = |p: &str| {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../").to_string() + p;
            let text = std::fs::read_to_string(path).expect("레포의 파일");
            text.replace("\r\n", "\n")
        };
        let rubric = text(RUBRIC);
        let mut line = rubric_line(1, "approved", &digest(&rubric), &rubric, json!({}));
        line.prev = Some(GENESIS.into());
        let ledger = Ledger::fold(&[line]);
        let s = stand(&ledger.scores, Some(&text(SEEDS))).expect("승인된 기준표");
        (ledger, s)
    }

    /// 옮긴 기준표와 두 측정이 원본의 값(48.0, 52.125, 새 판만 53.125)과 까닭별 증감을 그대로 낸다.
    #[test]
    fn our_rubric_and_first_measurements_keep_their_numbers() {
        let (ledger, s) = ours();
        let r = &s.rubric;
        assert_eq!((r.items.len(), r.metrics.len()), (9, 28));
        let totals: Vec<f64> = s.official.iter().map(|o| o.total(r)).collect();
        assert_eq!(totals, [48.0, 52.125]);
        let last = s.last().expect("둘째 측정");
        assert_eq!(last.fresh(r), Some(53.125));
        assert_eq!(last.span(r), (37.75, 70.5));
        let split = last.split(s.official.first(), r);
        assert_eq!(
            split,
            BTreeMap::from([("method", 1.0), ("real", 2.125), ("window", 1.0)])
        );
        let losses = losses(&s, &ledger);
        assert_eq!((losses[0].metric, losses[0].lost), ("3a", 6.0));
        assert_eq!(losses[0].next, "40% 이하");
    }

    /// 표본이 작으면 만점이 없고, 모름은 25%이며, 경계값은 그 단계에 든다. 수보다 높은 단계는 거절하고 낮은 단계는 받는다.
    #[test]
    fn steps_come_from_the_numbers() {
        let (_, s) = ours();
        let m = s.rubric.metrics.iter().find(|m| m.id == "3c").expect("3c");
        let mark = |value: f64, n: u64| Mark {
            value: Some(value),
            n: Some(n),
            evidence: "x".into(),
            ..Mark::default()
        };
        let got = |mark: Mark| grade(m, &mark, 0).map(|g| (g.step, g.low, g.high));
        assert_eq!(got(mark(2.0, 100)), Ok((50, 50, 50)));
        assert_eq!(got(mark(2.01, 100)), Ok((25, 25, 25)));
        assert_eq!(got(mark(0.1, 19)), Ok((75, 50, 100)));
        let unknown = Mark {
            unknown: true,
            ..mark(0.1, 100)
        };
        assert_eq!(got(unknown), Ok((25, 0, 100)));
        let stepped = |step| Mark {
            step: Some(step),
            ..mark(2.0, 100)
        };
        assert_eq!(got(stepped(25)), Ok((25, 25, 25)));
        assert!(got(stepped(75)).is_err());
        assert!(got(stepped(30)).is_err());
        let bare = Mark {
            evidence: String::new(),
            ..mark(2.0, 100)
        };
        assert!(got(bare).is_err());
    }

    /// 재는 때는 릴리스 뒤와 정한 간격뿐이고, 판단 지표는 과제가 겨눈 것만 다시 잰다. 오르지 않으면 멈춘다.
    #[test]
    fn measuring_is_rare_and_a_flat_score_stops() {
        let (mut ledger, s) = ours();
        let cfg = RsiConfig {
            target_score: Some(90),
            ..RsiConfig::default()
        };
        let at = s.last().expect("측정").t;
        let due = |ledger: &Ledger, s: &Standing, now| due(s, ledger, &cfg, Some("A"), now);
        assert!(due(&ledger, &s, at + 13 * DAY).is_none());
        let (what, _, ids) = due(&ledger, &s, at + 14 * DAY).expect("간격");
        assert_eq!((what, ids.len()), ("measure", 11));
        assert!(!ids.contains(&"8a".to_string()));

        let line = |ev: &str, t: i64| Line {
            t,
            ev: ev.into(),
            id: Some("RSI-1".into()),
            prev: Some(GENESIS.into()),
            ..Line::default()
        };
        let aims = json!({ "aims": [{ "metric": "8a", "from": 75, "to": 100 }] });
        let add = Line {
            metrics: Some(aims),
            ..line("add", at)
        };
        let release = Line {
            metrics: Some(json!({ "version": "3", "tag": "v3" })),
            ..line("release", at + 9)
        };
        let scores = ledger.scores.clone();
        ledger = Ledger::fold(&[add, release]);
        (ledger.scores.approved, ledger.scores.waiting) = (scores.approved, None);
        assert!(due(&ledger, &s, at + DAY - 1).is_none());
        let (_, _, ids) = due(&ledger, &s, at + DAY).expect("릴리스 뒤");
        assert_eq!(ids.len(), 12);
        assert!(ids.contains(&"8a".to_string()));

        // 회차가 쌓여도 다시 재서 오르지 않음을 본 뒤에만 멈춘다
        ledger.cycles = (1..=12).map(|n| at + n).collect();
        assert!(stop(&s, &ledger, &cfg).is_none());
        let mut flat = stand(&ledger.scores, None).expect("기준표");
        flat.official = s.official.clone();
        let mut again = s.last().expect("측정").clone();
        again.t = at + DAY;
        flat.official.push(again);
        let stopped = stop(&flat, &ledger, &cfg).expect("멈춤");
        assert_eq!(stopped.0, "flat");
        // 사람이 풀면 다시 센다
        ledger.resumed_at = at + DAY;
        assert!(stop(&flat, &ledger, &cfg).is_none());

        // 남은 것이 모두 기다리는 것이면 까닭을 낸다
        for g in flat.official.iter_mut().flat_map(|o| o.marks.values_mut()) {
            g.mark.wait = Some("사람: 결정 D1".into());
        }
        let (code, why, _) = stop(&flat, &ledger, &cfg).expect("멈춤");
        assert_eq!(code, "waiting");
        assert!(why.contains("3a(사람: 결정 D1)"), "{why}");
    }
}
