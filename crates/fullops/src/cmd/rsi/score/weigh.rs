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
    // 레저의 줄에 남는 세션과 같은 값만 쓴다(hook의 세션 ID로는 고친 쪽과 견줄 수 없다)
    let me = crate::cli::session_handle();
    let fixed = fixers(v, &ledger, &s, me.as_deref(), caller.as_deref());
    let done = weigh(&s, &ledger, cfg, &sheet, me.as_deref(), now, fixed)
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
        let ids: Vec<&str> = done.scored.check.iter().map(String::as_str).collect();
        let text = format!(
            "- 점수 초안을 냈다(따로 채점할 지표 {}개: {}). 다른 세션이 확정할 때까지 공식 점수는 그대로다.",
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
        // `waiting`은 앞서 다른 할 일 때문에 알리지 않았을 수 있어 잴 때마다 낸다
        stop: stopped.filter(|new| {
            new.0 == "waiting" || stop(&s, &ledger, cfg).is_none_or(|old| old.0 != new.0)
        }),
    })
}

/// 부른 세션이 확정된 측정을 잰 뒤에 RSI 과제를 고친 쪽인가: 스스로 맡았거나, 병합·릴리스를 적었거나, 그때까지 닫히지 않은 과제를 배정받았다.
/// shortcut: 보관된 배정에는 세션이 없어 이미 거둔 배정의 worker는 모른다, 보관 기록에 세션을 남기게 되면 함께 본다.
pub(super) fn fixers(
    v: &Seen,
    ledger: &Ledger,
    s: &Standing,
    me: Option<&str>,
    sid: Option<&str>,
) -> bool {
    let since = s.last().map_or(0, |l| l.clock);
    let own = |s: &str| Some(s) == me || Some(s) == sid;
    let wrote = ledger.scores.fixers.iter();
    let mut wrote = wrote.filter(|(t, ..)| *t > since);
    let open = |i: &Item| i.closed_at.max(i.released_at).is_none_or(|t| t > since);
    wrote.any(|(_, s, _)| own(s))
        || v.state.dispatches.iter().any(|d| {
            d.is_work()
                && ledger.item(d.key.as_str()).is_some_and(open)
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
    fixed: bool,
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
    let mine = s.draft.as_ref().filter(|_| other.is_none());
    let confirming = other.map(|d| &d.check);
    if me.is_none() {
        // 세션을 모르면 잰 쪽과 고친 쪽을 가릴 수 없다
        bad.push("세션을 알 수 없어 점수를 받지 않는다(Orca 세션에서 잰다)".into());
    }
    let mut marks = BTreeMap::new();
    for (id, mark) in &sheet.metrics {
        let Some(m) = s.rubric.metrics.iter().find(|m| m.id == *id) else {
            bad.push(format!("{id}: 기준표에 없는 지표다"));
            continue;
        };
        let bare = |k: &Mark| m.by == By::Count && !k.unknown && k.n.is_none();
        if bare(mark) || mark.fresh.as_deref().is_some_and(bare) {
            bad.push(format!(
                "{id}: 세는 지표는 표본 수(n)를 적는다(fresh도 같다)"
            ));
        }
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
    // 자기 초안을 고쳐 다시 내도 잴 차례의 지표와 앞 초안에서 바뀐 지표를 모두 낸다: 떨어진 지표를 빼지 못한다
    let turn = measure_due(s, ledger, cfg, now);
    let needed: BTreeSet<String> = match confirming {
        Some(ids) => ids.clone(),
        None => {
            let ids = turn.iter().flat_map(|(_, _, ids)| ids);
            ids.chain(mine.iter().flat_map(|d| &d.check))
                .cloned()
                .collect()
        }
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
        if draft.by.is_none() {
            bad.push("초안을 잰 세션을 알 수 없어 확정하지 못한다".into());
        } else if fixed {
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
                // 맡은 지표 밖의 값도 첫 채점과 다르면 버리지 않고 낮은 쪽을 쓴다
                let first = merged.marks.get(&id);
                let differs = |f: &&Graded| draft.check.contains(&id) || f.step != second.step;
                if let Some(first) = first.filter(differs) {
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
                // 새 판만의 값은 잰 그때의 것이다
                (g.fresh, g.mark.fresh) = (None, None);
            }
            // 고친 세션이 잰 것은 그대로라는 지표까지 모두 다른 세션이 확인한다.
            // 기다린다고 새로 적은 지표도 그렇다: 혼자 멈춤을 만들지 못한다
            let waits = |id: &String, g: &Graded| {
                g.mark.wait.is_some() && all.get(id).is_some_and(|b| b.mark.wait.is_none())
            };
            let doubt = marks.iter().filter(|(id, g)| fixed || waits(id, g));
            let doubt: Vec<String> = doubt.map(|(id, _)| id.clone()).collect();
            all.extend(marks);
            let mut scored = Scored {
                t: now,
                by: me.map(str::to_string),
                rubric: s.sha.clone(),
                version: sheet.version.trim().into(),
                window: sheet.window.trim().into(),
                marks: all,
                // 차례가 아닐 때 스스로 잰 것은 다음 차례를 미루지 않는다
                clock: match (&turn, last) {
                    (None, Some(l)) => l.clock,
                    _ => now,
                },
                check: mine.map(|d| d.check.clone()).unwrap_or_default(),
                range: None,
                outcomes: Vec::new(),
            };
            // 단계가 바뀐 것, 첫 측정이면 전부
            let moved: Vec<String> = match last {
                None => scored.marks.keys().cloned().collect(),
                _ => {
                    let moved = scored.moved(last, &s.rubric);
                    moved.iter().map(|(m, ..)| m.id.clone()).collect()
                }
            };
            scored.check.extend(moved);
            scored.check.extend(doubt);
            scored
        }
    };
    let official = other.is_some() || scored.check.is_empty();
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
    out.at = first.at.min(second.at);
    out.low = first.low.min(second.low);
    out.high = first.high.max(second.high);
    out.fresh = first.fresh.min(second.fresh);
    // 둘 다 기다린다고 해야 고르는 목록에서 뺀다
    out.mark.wait = first
        .mark
        .wait
        .clone()
        .filter(|_| second.mark.wait.is_some());
    out.split = (first.step != second.step).then_some((first.step, second.step));
    let doubted = [first, &second]
        .into_iter()
        .find(|g| g.mark.cause.as_deref().is_some_and(|c| c != "real"));
    if let Some(g) = doubted {
        (out.mark.cause, out.mark.why) = (g.mark.cause.clone(), g.mark.why.clone());
    } else if first.mark.cause.is_some() != second.mark.cause.is_some() {
        // 한 채점만 앞 점수에서 바뀌었다고 했다: 둘 다 `real`이라 해야 실제로 달라진 것이다
        let why = "한 채점에서만 단계가 바뀌었다".to_string();
        (out.mark.cause, out.mark.why) = (Some("method".into()), Some(why));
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
            // 릴리스한 과제는 릴리스 뒤에 잰 것으로만 가린다
            let since = i.released_at.or(i.closed_at);
            let measured = since.is_some_and(|t| g.at > t);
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

/// 방금 적은 측정까지 본 점수 쪽 멈춤. 판정이나 넘길 것이 남았으면 `rsi gate`처럼 멈춤이 아니다.
pub(in crate::cmd::rsi) fn stop_now(
    ctx: &Ctx,
    v: &Seen,
    cfg: &RsiConfig,
    now: i64,
) -> Result<Option<&'static str>, CliError> {
    let ledger = read_ledger(&v.repo);
    let s = standing(&v.repo, &v.config, &ledger);
    let Some((code, ..)) = s.and_then(|s| stop(&s, &ledger, cfg)) else {
        return Ok(None);
    };
    let view = super::super::view::outlook(ctx, now, false, false)?;
    let view = view.ok().filter(|(_, view)| view["next"] == "stop");
    Ok(view.map(|(_, view)| match code {
        "waiting" if has_other_work(&view) => "idle",
        code => code,
    }))
}

/// 상한 때문에 지금 못 넘길 뿐인 제안이나 후보가 있다. 그러면 `waiting`이 아니다.
pub(in crate::cmd::rsi) fn has_other_work(view: &Value) -> bool {
    ["proposed", "candidates"]
        .iter()
        .any(|k| view[k].as_array().is_some_and(|a| !a.is_empty()))
}
