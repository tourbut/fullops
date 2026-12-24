//! 측정을 받아 앞 점수에 얹고 확정한다. 회차 기록에 싣는 표도 여기서 만든다.

use super::*;

/// `rsi record --score <파일>`: 측정을 받는다. 단계가 바뀌지 않으면 바로 확정하고, 바뀌면 초안으로 두어 다른 세션이 확정한다.
/// 초안이 있고 부른 세션이 잰 세션도 고친 세션도 아니면 확정이다. 두 채점이 갈리면 낮은 쪽을 쓴다.
pub(in crate::cmd::rsi) fn submit(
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
pub(super) fn fixers(
    v: &Seen,
    ledger: &Ledger,
    since: i64,
    me: Option<&str>,
    sid: Option<&str>,
) -> bool {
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
pub(super) struct Weighed {
    pub(super) scored: Scored,
    pub(super) official: bool,
}

/// 측정을 앞 점수에 얹는다. 레저를 쓰지 않는다.
pub(super) fn weigh(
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
pub(super) fn settle(first: &Graded, second: Graded) -> Graded {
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
pub(super) fn outcomes(s: &Standing, ledger: &Ledger, now: &Scored) -> Vec<Outcome> {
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

pub(super) fn signed(x: f64) -> String {
    format!("{}{:.2}", if x < 0.0 { "−" } else { "+" }, x.abs())
}

/// 회차 기록에 싣는 앞뒤 점수와 지표 표.
pub(super) fn table(
    s: &Standing,
    before: Option<&Scored>,
    now: &Scored,
    cfg: &RsiConfig,
) -> String {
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
            why.push_str(&format!(
                "({}에 잰 값)",
                super::super::super::task::date_of(g.at)
            ));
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
pub(in crate::cmd::rsi) fn standing_line(v: &Seen, cfg: &RsiConfig) -> Option<String> {
    let s = standing(&v.repo, &v.config, &v.ledger)?;
    let last = s.last()?;
    Some(format!("- {}", head_line(&s, last, cfg)))
}
