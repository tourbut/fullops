//! RSI 드리밍과 교훈.

use super::*;

// ---- 드리밍: 레저와 교훈을 LLM 없이 정리할 재료 ----

/// 교훈의 근거로 쓸 수 없는 이유. 레저의 과제를 원본 기록(state.json, PLANS.md, 리뷰 기록, 커밋, 사건 신호)과 대조한다.
pub(super) fn ungrounded(i: &Item, v: &Seen) -> Vec<String> {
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
pub(super) fn dream_work(v: &Seen, tracks: &[Track], now: i64) -> (Value, Vec<String>) {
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

pub(super) fn work_count(work: &Value, overflow: &[String]) -> usize {
    let n = |k: &str| work[k].as_array().map_or(0, Vec::len);
    n("duplicates") + n("stale") + n("promote") + n("premises") + n("unfounded") + overflow.len()
}

/// 교훈 색인과 보관 파일을 레저에서 다시 쓴다(사람이 보는 파생 파일이다. 명령은 레저만 읽는다).
pub(super) fn write_lessons(repo: &Repo) {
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

/// 드리밍의 결정적 부분. 회차 하나를 쓴다(`tick`이 방금 연 회차가 있으면 그 회차에 든다).
/// 넘친 교훈을 보관으로 내리고, LLM 단계가 쓸 재료(중복·오래된 과제·교훈 후보·근거 없는 교훈)를 낸다. 지침·규칙·코드는 건드리지 않는다.
pub(super) fn dream_cmd(ctx: &Ctx, now: i64) -> Result<u8, CliError> {
    match dream_now(ctx, now)? {
        Ok((text, value)) => {
            ctx.print(&text, value);
            Ok(EXIT_OK)
        }
        Err(stop) => halt(ctx, stop),
    }
}

pub(super) fn dream_now(ctx: &Ctx, now: i64) -> Result<Result<(String, Value), Stop>, CliError> {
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
pub(super) fn lesson_evidence(i: &Item) -> bool {
    i.closed_at.is_some()
        && (i.status != "dropped" || i.note.as_deref().is_some_and(|n| !n.trim().is_empty()))
}

pub(super) fn lesson_cmd(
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
