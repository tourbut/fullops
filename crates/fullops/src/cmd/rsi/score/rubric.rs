//! 기준표: 양식 검사, 초안, 사람 승인, 레포에 넣기.

use super::*;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::cmd::rsi) struct Rubric {
    pub(super) schema: u32,
    /// 이 레포가 무엇을 위한 것인가.
    pub(super) purpose: String,
    /// 눈금 맞춤: 어떤 비슷한 도구가 몇 점쯤인가.
    pub(super) anchor: String,
    /// 채점 규칙.
    pub(super) rules: Vec<String>,
    /// 다른 자리에서 옮겨 왔으면 원본과 바꾼 곳.
    #[serde(default)]
    #[allow(dead_code)]
    pub(super) origin: Option<String>,
    #[serde(rename = "item")]
    pub(super) items: Vec<Area>,
    #[serde(rename = "metric")]
    pub(in crate::cmd::rsi) metrics: Vec<Metric>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Area {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum By {
    /// 스크립트나 명령으로 센다.
    Count,
    /// 모델이 읽고 판단한다.
    Judge,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::cmd::rsi) struct Metric {
    pub(in crate::cmd::rsi) id: String,
    pub(super) item: String,
    pub(in crate::cmd::rsi) title: String,
    pub(super) points: f64,
    pub(super) by: By,
    /// 재는 방법(명령이나 읽을 자리).
    pub(super) how: String,
    /// 0·25·50·75·100%의 조건.
    pub(super) steps: [String; 5],
    /// 잰 수로 단계를 정하는 지표의 25·50·75·100% 경계(경계값을 포함한다). 작아지는 순서면 작을수록 좋다.
    #[serde(default)]
    pub(super) bounds: Option<[f64; 4]>,
    /// 최근 며칠의 기록으로 재는가. 0이면 지금 상태를 잰다.
    #[serde(default)]
    pub(super) days: u32,
}

/// 줄 끝을 LF로 맞춘 글의 sha256(Windows 체크아웃과 git의 글이 같은 값이 된다).
pub(super) fn digest(text: &str) -> String {
    fullops_core::model::sha256_hex(text.replace("\r\n", "\n").as_bytes())
}

/// 결정(`--sha`)에 묶는 40자. 결정 기록의 SHA 칸은 git 커밋 ID 꼴만 받는다.
/// 함께 듣게 될 옛 측정이 커밋돼 있으면 그 글도 묶는다: 답이 난 뒤에 바꾸면 그 답을 쓰지 못한다.
fn pin(sha: &str, seeds: Option<&str>) -> String {
    let bound = seeds.map(|text| digest(&format!("{sha} {}", digest(text))));
    bound.as_deref().unwrap_or(sha)[..40].to_string()
}

/// 기준표를 읽고 빠진 것을 모두 낸다.
pub(in crate::cmd::rsi) fn parse_rubric(text: &str) -> Result<Rubric, Vec<String>> {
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

/// 기본 브랜치에 커밋된 파일의 글.
pub(super) fn committed_text(repo: &Repo, config: &Config, path: &str) -> Option<String> {
    text_at(repo, base_ref(repo, config), path)
}

fn text_at(repo: &Repo, rev: String, path: &str) -> Option<String> {
    let blob = (rev, path.to_string());
    let text = GitCli::cli(repo.root.clone())
        .show_blobs(&[blob])
        .yes()?
        .pop()??;
    Some(String::from_utf8_lossy(&text).replace("\r\n", "\n"))
}

/// 승인을 물을 수 있는 기준표: 레저의 초안, 기본 브랜치에 커밋된 것, 작업 트리의 것.
/// 지금 승인된 글은 빼고, 파일에 남은 옛 승인본도 뺀다(되돌리려면 초안으로 다시 낸다).
pub(super) fn proposals(repo: &Repo, config: &Config, scores: &Scores) -> Vec<Text> {
    let tree = std::fs::read_to_string(repo.root.join(RUBRIC)).ok();
    let files = [committed_text(repo, config, RUBRIC), tree];
    let files = files.into_iter().flatten().map(|text| Text {
        sha: digest(&text),
        text,
    });
    let mut out: Vec<Text> = Vec::new();
    let old = |t: &Text| scores.approved.is_some() && scores.past.contains(&t.sha);
    let files = files.filter(|t| !old(t));
    for t in scores.waiting.iter().cloned().chain(files) {
        let known = scores.approved.as_ref().is_some_and(|a| a.sha == t.sha);
        if !known && !out.iter().any(|o| o.sha == t.sha) {
            out.push(t);
        }
    }
    out
}

pub(super) fn ask_line(repo: &Repo, config: &Config, t: &Text) -> String {
    let seeds = committed_text(repo, config, SEEDS);
    let (short, pin) = (&t.sha[..12], pin(&t.sha, seeds.as_deref()));
    // 사람이 무엇을 함께 승인하는지 보고 답하게 한다
    let scores = Scores {
        approved: Some(t.clone()),
        ..Scores::default()
    };
    let old = stand(&scores, seeds.as_deref()).and_then(|s| Some((s.official.len(), s.total()?)));
    let old = old.map_or(String::new(), |(n, total)| {
        format!(" 커밋된 옛 측정 {n}건(마지막 {total:.1}점)도 공식 점수가 됩니다.")
    });
    format!(
        "승인은 사람이 한다: lead가 `fullops decision add --sha {pin} --question \"RSI 기준표 {short}을 승인할까요?{old}\"`로 묻고, 사용자가 lead 세션에 직접 답하면 `fullops decision answer <ID> --answer \"승인\" --sha {pin}` 뒤에 `fullops rsi check rubric --decision <ID>`로 적는다"
    )
}

/// `rsi record --rubric <파일>`: 기준표 초안을 레저에 둔다. 승인 전에는 아무것도 바꾸지 않는다.
pub(in crate::cmd::rsi) fn submit_rubric(
    repo: &Repo,
    config: &Config,
    now: i64,
    path: &str,
) -> Result<Report, CliError> {
    let text = load(path)?.replace("\r\n", "\n");
    parse_rubric(&text).map_err(|bad| {
        CliError::Usage(format!("기준표가 맞지 않습니다:\n- {}", bad.join("\n- ")))
    })?;
    let sha = digest(&text);
    let _lock = lock(repo)?;
    append(repo, &rubric_line(now, "draft", &sha, &text, json!({})))?;
    let ask = ask_line(
        repo,
        config,
        &Text {
            sha: sha.clone(),
            text,
        },
    );
    Ok(Report {
        text: format!("- 기준표 초안 {}을 냈다. {}.", &sha[..12], ask),
        value: json!({ "rubric": sha, "status": "draft" }),
        stop: None,
    })
}

pub(in crate::cmd::rsi) fn rubric_line(
    t: i64,
    status: &str,
    sha: &str,
    text: &str,
    more: Value,
) -> Line {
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
pub(in crate::cmd::rsi) fn rubric_cmd(
    ctx: &Ctx,
    now: i64,
    decision: Option<&str>,
) -> Result<u8, CliError> {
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
            ask_line(repo, config, t)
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
    let old = committed_text(repo, config, SEEDS);
    let bound = |t: &&Text| {
        let pin = pin(&t.sha, old.as_deref());
        d.sha.as_ref().is_some_and(|s| s.as_str() == pin)
    };
    let Some(t) = asked.iter().find(bound) else {
        return refuse(
            "지금 승인을 기다리는 기준표의 해시에 묶이지 않았습니다(기준표나 옛 측정의 글이 바뀌었으면 새로 묻습니다).",
        );
    };
    // 옛 결정으로 옛 기준표를 되살리지 못한다
    if ledger.scores.used.contains(decision) {
        return refuse("이미 승인에 쓴 결정입니다. 새로 묻습니다.");
    }
    if d.closed_at.is_none_or(|t| t <= ledger.scores.answered) {
        return refuse("지금 기준표를 승인한 답보다 먼저 난 답입니다. 새로 묻습니다.");
    }
    // 때가 미래로 적힌 옛 측정은 다음 재기 차례를 막는다
    if read_seeds(old.as_deref()).iter().any(|s| s.at > now) {
        return refuse(&format!(
            "`{SEEDS}`에 때(at, 유닉스 초)가 미래인 측정이 있습니다. 고쳐 커밋하고 새로 묻습니다."
        ));
    }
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
    // 이 승인으로 밀려나는 커밋된 글. 다시 묻지 않고 `land`가 승인본으로 바꾼다(커밋하지 않은 글은 덮지 않는다)
    let committed = [
        committed_text(repo, config, RUBRIC),
        text_at(repo, "HEAD".into(), RUBRIC),
    ];
    let committed = committed.iter().flatten().map(|text| digest(text));
    let replaces: BTreeSet<String> = committed.filter(|sha| *sha != t.sha).collect();
    let seeds = old.as_deref().map(digest);
    let more = json!({ "replaces": replaces, "seeds": seeds, "decision": decision, "decided_by": approver(d), "answered": d.closed_at, "before": approved.map(|a| &a.sha) });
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
pub(in crate::cmd::rsi) fn show_rubric(ctx: &Ctx) -> Result<u8, CliError> {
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

/// 승인된 글 중 레포에 커밋할 것. 파일이 없거나 밀려난 글일 때, 파일은 승인본인데 HEAD가 다를 때다(사람이 고치던 글을 덮지 않는다).
pub(in crate::cmd::rsi) fn rubric_to_land(repo: &Repo) -> Option<String> {
    let scores = read_ledger(repo).scores;
    let approved = scores.approved?;
    let file = std::fs::read_to_string(repo.root.join(RUBRIC)).ok();
    let found = match file.as_deref().map(digest) {
        None => true,
        // 사람이 고친 파일을 그대로 승인했으면 파일은 같고 커밋만 없다
        Some(sha) if sha == approved.sha => {
            let head = text_at(repo, "HEAD".into(), RUBRIC);
            head.is_none_or(|text| digest(&text) != approved.sha)
        }
        Some(sha) => scores.past.contains(&sha),
    };
    found.then_some(approved.text)
}
