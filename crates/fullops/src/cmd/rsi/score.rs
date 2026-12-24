//! RSI 점수: 레포의 기준표, 측정, 확정, 목표와 멈춤(설계 8.16절 "점수").
//! 단계와 합계는 여기서 계산한다. 세션은 잰 값과 근거만 준다.

use super::*;

mod rubric;
mod weigh;

use rubric::*;
pub(super) use rubric::{rubric_cmd, rubric_to_land, show_rubric, submit_rubric};
use weigh::fixers;
pub(super) use weigh::{has_other_work, standing_line, stop_now, submit};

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
    /// 잴 차례를 채운 때. 다음 차례와 고친 쪽은 여기서부터 센다(확정한 때부터 세면 그 사이의 릴리스를 놓친다).
    #[serde(default)]
    clock: i64,
    /// 다른 세션이 따로 채점해야 하는 지표. 같은 세션이 초안을 다시 내도 줄지 않는다.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    check: BTreeSet<String>,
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
    /// 승인한 적이 있거나, 다른 글을 승인할 때 커밋돼 있어 밀려난 기준표의 해시(새 승인본으로 바꿔도 되는지 가린다).
    past: BTreeSet<String>,
    /// 승인할 때 커밋돼 있던 옛 측정의 해시. 그 글만 듣는다.
    seeds: Option<String>,
    /// 승인에 쓴 결정. 한 결정은 한 번만 쓴다.
    used: BTreeSet<String>,
    /// 지금 승인의 답이 난 때. 그보다 앞서 난 답으로 되돌리지 못한다.
    answered: i64,
    official: Vec<Scored>,
    draft: Option<Scored>,
    /// 과제마다의 가설. 점수 밖의 급한 과제는 빈 목록이다.
    aims: BTreeMap<String, Vec<Aim>>,
    /// 과제를 고친 쪽의 (시각, 세션, 과제).
    fixers: Vec<(i64, String, Option<String>)>,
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
                    let list = |k: &str| {
                        let list = m.and_then(|m| m.get(k)?.as_array()).into_iter().flatten();
                        list.filter_map(|v| v.as_str().map(str::to_string))
                    };
                    self.past.extend(list("replaces"));
                    self.seeds = field("seeds");
                    self.used
                        .extend(m.and_then(|m| Some(m.get("decision")?.as_str()?.to_string())));
                    let answered = m.and_then(|m| m.get("answered")?.as_i64());
                    self.answered = answered.unwrap_or(line.t);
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
            // 스스로 맡은 넘기기, 병합(범위 검사)·릴리스 기록, 대행을 한 세션은 고친 쪽이다
            ("landed" | "release" | "stand_in" | "check", _) => self.fixer(line),
            ("set", Some("started")) if line.note.is_none() => self.fixer(line),
            // 끊긴 레저의 점수도 믿지 않는다: 다시 승인하고 처음부터 잰다
            ("resume", Some("tampered")) => {
                (self.approved, self.draft) = (None, None);
                self.official.clear();
            }
            _ => {}
        }
    }

    fn fixer(&mut self, line: &Line) {
        let by = line.by.clone();
        self.fixers
            .extend(by.map(|session| (line.t, session, line.id.clone())));
    }

    /// 공식 점수를 잰 뒤에 이 세션이 그 과제의 고친 쪽으로 이미 적혔다.
    pub(super) fn fixed_by(&self, id: &str, session: &str) -> bool {
        let since = self.official.last().map_or(0, |s| s.clock);
        let mut all = self.fixers.iter();
        all.any(|(t, s, i)| *t > since && s == session && i.as_deref() == Some(id))
    }

    /// 점수 밖의 급한 과제(결함·보안·손실·주인 지시)로 적었다.
    pub(super) fn urgent(&self, id: &str) -> bool {
        self.aims.get(id).is_some_and(Vec::is_empty)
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

    /// 오르지 않음을 세기 시작한 때: 마지막으로 오른 때와 사람이 푼 때 중 뒤.
    fn flat_from(&self, ledger: &Ledger) -> i64 {
        self.risen_at().max(ledger.resumed_at)
    }

    /// 그 가운데 마지막으로 잰 때까지의 회차 수: 이만큼 돌고 다시 쟀는데도 오르지 않았다.
    fn flat_measured(&self, ledger: &Ledger) -> u32 {
        let after = |t: i64| ledger.cycles_since(t + 1);
        let clock = self.last().map_or(0, |l| l.clock);
        self.flat_cycles(ledger).saturating_sub(after(clock))
    }

    /// 오르지 않은 채 돈 회차 수.
    fn flat_cycles(&self, ledger: &Ledger) -> u32 {
        ledger.cycles_since(self.flat_from(ledger) + 1)
    }
}

/// 승인된 기준표가 있으면 점수 방식으로 돈다. 없으면 `None`이고 회차는 전처럼 돈다.
pub(super) fn standing(repo: &Repo, config: &Config, ledger: &Ledger) -> Option<Standing> {
    ledger.scores.approved.as_ref()?;
    let bound = |text: &String| ledger.scores.seeds.as_ref() == Some(&digest(text));
    let seeds = committed_text(repo, config, SEEDS).filter(bound);
    stand(&ledger.scores, seeds.as_deref())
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
            clock: seed.at,
            check: BTreeSet::new(),
            range: seed.range,
            outcomes: Vec::new(),
        })
    };
    // 때가 미래로 적힌 측정은 다음 차례를 막는다
    let now = fullops_store::now();
    let official = seeds
        .into_iter()
        .filter(|s| s.at <= now)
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

/// 초안이 있으면 확정이 먼저다. 잰 세션과 고친 세션(`fixed`)에는 주지 않는다.
fn due(
    s: &Standing,
    ledger: &Ledger,
    cfg: &RsiConfig,
    me: Option<&str>,
    fixed: bool,
    now: i64,
) -> Option<Due> {
    let Some(draft) = &s.draft else {
        return measure_due(s, ledger, cfg, now);
    };
    let mine = me.is_some() && draft.by.as_deref() == me;
    (!mine && !fixed).then(|| {
        let why = "다른 세션이 잰 초안을 이 세션이 따로 채점한다".to_string();
        ("confirm", why, draft.check.iter().cloned().collect())
    })
}

/// 처음, 릴리스 뒤(하루에 한 번까지), 정한 간격, 오르지 않음을 확인할 때만 잰다. 초안은 차례를 바꾸지 않는다.
/// 다시 재는 것은 세는 지표와, 그 사이 과제가 겨눈 판단 지표, 기다림을 적은 지표뿐이다.
fn measure_due(s: &Standing, ledger: &Ledger, cfg: &RsiConfig, now: i64) -> Option<Due> {
    let Some(last) = s.last() else {
        let all = s.rubric.metrics.iter().map(|m| m.id.clone()).collect();
        return Some(("measure", "첫 측정".into(), all));
    };
    let age = now - last.clock;
    let released = ledger
        .items
        .iter()
        .any(|i| i.released_at > Some(last.clock) && age >= DAY);
    let mut every = i64::from(cfg.score_every_days) * DAY;
    if every == 0 && all_wait(&losses(s, ledger)) {
        // 기다림이 끝났는지는 다시 재야 안다: 멈춘 채 남지 않게 한다
        every = 14 * DAY;
    }
    let why = if released {
        "지난 측정 뒤에 릴리스가 있다".to_string()
    } else if every > 0 && age >= every {
        format!("지난 측정에서 {}일이 지났다", age / DAY)
    } else if age >= DAY
        && s.flat_measured(ledger) < FLAT_CYCLES
        && s.flat_cycles(ledger) >= FLAT_CYCLES
    {
        format!("{FLAT_CYCLES}회차 동안 오르지 않아 확인한다")
    } else {
        return None;
    };
    let touched: BTreeSet<&str> = ledger
        .items
        .iter()
        .filter(|i| i.closed_at.max(i.released_at) > Some(last.clock))
        .filter_map(|i| ledger.scores.aims.get(&i.id))
        .flatten()
        .map(|a| a.metric.as_str())
        .collect();
    let ids = s.rubric.metrics.iter();
    // 기다림이 끝났는지도 다시 재야 안다
    let waits = |id: &String| last.marks.get(id).is_some_and(|g| g.mark.wait.is_some());
    let ids = ids.filter(|m| m.by == By::Count || touched.contains(m.id.as_str()) || waits(&m.id));
    let mut ids: Vec<String> = ids.map(|m| m.id.clone()).collect();
    if ids.is_empty() {
        // 세는 지표가 없는 기준표: 잴 것이 없으면 차례가 끝나지 않으므로 전부 다시 잰다
        ids = s.rubric.metrics.iter().map(|m| m.id.clone()).collect();
    }
    Some(("measure", why, ids))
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
    let flat = s.flat_cycles(ledger);
    if s.flat_measured(ledger) >= FLAT_CYCLES {
        let why = format!(
            "{flat}회차 동안 점수가 실제로 오르지 않았습니다({total:.1}). 사람이 까닭을 보고 터미널에서 `fullops rsi resume`으로 풉니다."
        );
        return Some(("flat", why, None));
    }
    let lost = losses(s, ledger);
    all_wait(&lost).then(|| {
        let why = |l: &Loss| format!("{}({})", l.metric, l.wait.as_deref().unwrap_or(""));
        let why = lost.iter().map(why).collect::<Vec<_>>().join(", ");
        let why = format!("남은 잃은 점수가 모두 기다리는 것입니다: {why}");
        ("waiting", why, None)
    })
}

fn all_wait(lost: &[Loss]) -> bool {
    !lost.is_empty() && lost.iter().all(|l| l.wait.is_some())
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

/// `open`은 회차를 열 수 있는 자리인가다. 아니면 재거나 확정하라고 하지 않는다.
pub(super) fn outlook(ctx: &Ctx, v: &Seen, cfg: &RsiConfig, now: i64, open: bool) -> Outlook {
    let mut out = Outlook::default();
    let scores = &v.ledger.scores;
    let asked = proposals(&v.repo, &v.config, scores);
    let Some(s) = standing(&v.repo, &v.config, &v.ledger) else {
        let (state, line) = match asked.first() {
            Some(t) => (
                "needs_approval",
                format!("기준표가 승인을 기다립니다. {}.", ask_line(&v.repo, &v.config, t)),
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
    let sid = caller();
    let me = crate::cli::session_handle();
    let fixed = s.draft.is_some() && fixers(v, &v.ledger, &s, me.as_deref(), sid.as_deref());
    let due = due(&s, &v.ledger, cfg, me.as_deref(), fixed, now).filter(|_| open);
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
            ask_line(&v.repo, &v.config, t)
        ));
    }
    if open && s.draft.is_some() && due.is_none() {
        out.lines.push(
            "점수: 이 세션은 초안을 확정하지 못합니다(잰 세션이거나 RSI 과제를 고친 세션). 다른 세션이 확정합니다."
                .into(),
        );
    }
    if me.is_none() {
        out.lines
            .push("점수: Orca 세션이 아니라 재거나 확정하지 않습니다.".into());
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
        let due = |ledger: &Ledger, s: &Standing, now| due(s, ledger, &cfg, Some("A"), false, now);
        assert!(due(&ledger, &s, at + 13 * DAY).is_none());
        let (what, _, ids) = due(&ledger, &s, at + 14 * DAY).expect("간격");
        assert_eq!((what, ids.len()), ("measure", 11));
        assert!(!ids.contains(&"8a".to_string()));
        let mut judged = stand(&ledger.scores, None).expect("기준표");
        judged.official = s.official.clone();
        judged.rubric.metrics.retain(|m| m.by == By::Judge);
        let (_, _, ids) = due(&ledger, &judged, at + 14 * DAY).expect("간격");
        assert_eq!(ids.len(), 17);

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
        (again.t, again.clock) = (at + DAY, at + DAY);
        flat.official.push(again);
        let stopped = stop(&flat, &ledger, &cfg).expect("멈춤");
        assert_eq!(stopped.0, "flat");
        // 잰 뒤에 쌓인 회차만으로는 멈추지 않는다: 다시 재고 알린다
        let mut early = stand(&ledger.scores, None).expect("기준표");
        early.official = flat.official.clone();
        early.official.last_mut().expect("측정").clock = at + 5;
        assert!(stop(&early, &ledger, &cfg).is_none());
        assert!(due(&ledger, &early, at + 2 * DAY).is_some());
        // 사람이 풀면 다시 세고, 회차가 다시 쌓여도 다시 재기 전에는 멈추지 않는다
        ledger.resumed_at = at + DAY;
        assert!(stop(&flat, &ledger, &cfg).is_none());
        ledger.cycles = (1..=12).map(|n| at + DAY + n).collect();
        assert!(stop(&flat, &ledger, &cfg).is_none());
        let (_, why, _) = due(&ledger, &flat, at + 2 * DAY).expect("다시 잰다");
        assert!(why.contains("12회차"), "{why}");

        // 남은 것이 모두 기다리는 것이면 까닭을 낸다
        for g in flat.official.iter_mut().flat_map(|o| o.marks.values_mut()) {
            g.mark.wait = Some("사람: 결정 D1".into());
        }
        let (code, why, _) = stop(&flat, &ledger, &cfg).expect("멈춤");
        assert_eq!(code, "waiting");
        assert!(why.contains("3a(사람: 결정 D1)"), "{why}");
        // 정한 간격이 없어도 기다림은 다시 재고, 오르지 않음을 가리지 않는다
        let never = RsiConfig {
            score_every_days: 0,
            ..RsiConfig::default()
        };
        let clock = flat.official.last().expect("측정").clock;
        ledger.cycles.clear();
        assert!(measure_due(&flat, &ledger, &never, clock + 14 * DAY).is_some());
        ledger.resumed_at = 0;
        ledger.cycles = (1..=12).map(|n| at + n).collect();
        assert_eq!(stop(&flat, &ledger, &cfg).expect("멈춤").0, "flat");
    }

    /// 마지막 측정의 세는 지표를 그대로 옮긴 측정 파일.
    fn same(s: &Standing) -> Sheet {
        let last = s.last().expect("측정");
        let count = s.rubric.metrics.iter().filter(|m| m.by == By::Count);
        let one = |m: &Metric| {
            let g = &last.marks[&m.id];
            let mark = Mark {
                n: g.mark.n.or(Some(100)),
                step: (!g.mark.unknown).then_some(g.step),
                cause: None,
                why: None,
                fresh: None,
                wait: None,
                ..g.mark.clone()
            };
            (m.id.clone(), mark)
        };
        Sheet {
            version: "3".into(),
            window: "30일".into(),
            metrics: count.map(one).collect(),
        }
    }

    fn drop_3b(sheet: &mut Sheet) {
        let mark = sheet.metrics.get_mut("3b").expect("3b");
        (mark.unknown, mark.value, mark.step) = (false, Some(1e9), None);
        (mark.cause, mark.why) = (Some("real".into()), Some("나빠졌다".into()));
    }

    /// 잰 세션은 떨어진 지표를 빼거나 되돌려 다시 내도 혼자 공식으로 만들지 못하고, 차례가 아닌 측정은 차례를 미루지 않는다.
    #[test]
    fn a_session_cannot_drop_a_fallen_metric_and_confirm_alone() {
        let (ledger, mut s) = ours();
        let cfg = RsiConfig::default();
        let at = s.last().expect("측정").clock;
        let now = at + 14 * DAY;
        let run = |s: &Standing, sheet: &Sheet, me: &str, now| {
            weigh::weigh(s, &ledger, &cfg, sheet, Some(me), now, false)
        };
        let good = same(&s);
        let early = run(&s, &good, "A", at + DAY).expect("스스로 잰 것");
        assert!(early.official);
        assert_eq!(early.scored.clock, at);
        assert!(early.scored.marks.values().all(|g| g.fresh.is_none()));

        let mut fallen = good.clone();
        drop_3b(&mut fallen);
        let first = run(&s, &fallen, "A", now).expect("초안");
        assert!(!first.official);
        assert_eq!(first.scored.clock, now);
        s.draft = Some(first.scored);
        let mut without = good.clone();
        without.metrics.remove("3b");
        let bad = run(&s, &without, "A", now + 1).expect_err("빠진 지표");
        assert!(bad.iter().any(|b| b.contains("빠진 지표: 3b")), "{bad:?}");
        let again = run(&s, &good, "A", now + 1).expect("되돌린 초안");
        // 고친 세션이 재면 그대로라는 지표까지 모두 확인받고, 확인하는 세션이 낸 떨어진 값은 버리지 않는다
        let mut plain = stand(&ledger.scores, None).expect("기준표");
        plain.official = s.official.clone();
        let hid = weigh::weigh(&plain, &ledger, &cfg, &good, Some("L"), now, true).expect("초안");
        assert_eq!(hid.scored.check.len(), good.metrics.len());
        let mut hid = hid.scored;
        hid.check.remove("3b");
        plain.draft = Some(hid);
        let found = run(&plain, &fallen, "B", now + 1).expect("확정");
        assert_eq!(found.scored.marks["3b"].step, 0);
        plain.draft = None;
        // 기다린다고 새로 적은 것도 혼자 공식으로 만들지 못한다
        let mut lazy = good.clone();
        lazy.metrics.get_mut("3b").expect("3b").wait = Some("사람: 나중".into());
        let lazy = run(&plain, &lazy, "A", now).expect("초안");
        assert_eq!(lazy.scored.check, BTreeSet::from(["3b".to_string()]));
        assert!(!again.official);
        assert!(again.scored.check.contains("3b"));
        // 다른 세션이 떨어진 값을 확인하면 낮은 쪽이 공식이다. 시계는 초안의 것이다
        s.draft = Some(again.scored);
        let done = run(&s, &fallen, "B", now + 9).expect("확정");
        assert!(done.official);
        assert_eq!(done.scored.marks["3b"].step, 0);
        assert_eq!(done.scored.clock, now + 1);
        // 한쪽만 달라졌다고 한 것은 실제로 달라진 것이 아니다
        assert_eq!(cause_of(&done.scored.marks["3b"]), "method");

        // 확정은 고친 세션에 주지 않는다
        let due = |fixed| due(&s, &ledger, &cfg, Some("B"), fixed, now + 9);
        assert_eq!(due(false).map(|d| d.0), Some("confirm"));
        assert!(due(true).is_none());

        // 세는 지표의 표본 수는 생략할 수 없다
        let mut bare = good.clone();
        bare.metrics.get_mut("3b").expect("3b").n = None;
        s.draft = None;
        let bad = run(&s, &bare, "A", now).expect_err("표본 수");
        assert!(bad.iter().any(|b| b.contains("표본 수")), "{bad:?}");
    }

    /// 초안과 확정 사이의 릴리스도 다음 차례를 부르고, 릴리스 전에 잰 값으로 가설을 틀렸다 하지 않는다.
    #[test]
    fn a_release_between_draft_and_confirm_is_not_lost() {
        let (base, mut s) = ours();
        let cfg = RsiConfig::default();
        let clock = s.last().expect("측정").clock;
        let line = |ev: &str, t: i64, metrics| Line {
            t,
            ev: ev.into(),
            id: Some("RSI-1".into()),
            by: Some("M".into()),
            prev: Some(GENESIS.into()),
            metrics,
            ..Line::default()
        };
        let aims = json!({ "aims": [{ "metric": "8a", "from": 75, "to": 100 }] });
        let version = json!({ "version": "3", "tag": "v3" });
        let mut ledger = Ledger::fold(&[
            line("add", clock, Some(aims)),
            line("check", clock + 5, None),
            line("release", clock + 10, Some(version)),
        ]);
        ledger.scores.approved = base.scores.approved.clone();
        // 병합의 범위 검사를 적은 세션도 고친 쪽이다
        assert!(ledger.scores.fixed_by("RSI-1", "M"));
        assert!(!ledger.scores.fixed_by("RSI-1", "B"));
        // 그 뒤에 새로 잰 공식 점수가 있으면 다시 적어야 한다
        let mut later = ledger.scores.clone();
        let mut newer = s.last().expect("측정").clone();
        newer.clock = clock + 11;
        later.official.push(newer);
        assert!(!later.fixed_by("RSI-1", "M"));

        // 릴리스 앞에 재고 릴리스 뒤에 확정했다
        let last = s.official.last_mut().expect("측정");
        last.t = clock + 20;
        assert!(weigh::outcomes(&s, &ledger, s.last().expect("측정")).is_empty());
        let (what, why, ids) = due(&s, &ledger, &cfg, None, false, clock + DAY).expect("차례");
        assert_eq!(what, "measure");
        assert!(why.contains("릴리스"), "{why}");
        assert!(ids.contains(&"8a".to_string()));
        let mut now = s.last().expect("측정").clone();
        now.marks.get_mut("8a").expect("8a").at = clock + 11;
        assert_eq!(weigh::outcomes(&s, &ledger, &now)[0].result, "miss");

        // 기다림을 적은 판단 지표는 기다림이 끝났는지 다시 잰다
        let mark = s.official.last_mut().and_then(|l| l.marks.get_mut("8b"));
        mark.expect("8b").mark.wait = Some("시간: 내년".into());
        let (_, _, ids) = due(&s, &ledger, &cfg, None, false, clock + DAY).expect("차례");
        assert!(ids.contains(&"8b".to_string()));
    }
}
