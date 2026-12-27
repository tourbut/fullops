//! RSI 관찰 출력(`tick`·`observe`).

use super::*;

/// `release` 줄의 판과 태그.
pub(super) fn released(l: &Line) -> Option<String> {
    let m = l.metrics.as_ref()?;
    Some(format!(
        "판 {}, 태그 {}",
        m["version"].as_str()?,
        m["tag"].as_str()?
    ))
}

/// 사람이 나중에 보는 에이전트 판단의 근거: 넘길 때의 선택 근거와, 권한으로 닫은 과제의 사유.
pub(super) fn judged(i: &Item) -> String {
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

/// `observe <ID>`: 닫힌 것을 포함해 한 항목과 그 사건 줄.
pub(super) fn item_cmd(ctx: &Ctx, id: String) -> Result<u8, CliError> {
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

pub(super) fn item_text(item: &Item, events: &[Line]) -> String {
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

pub(super) fn observe_cmd(
    ctx: &Ctx,
    now: i64,
    tick: bool,
    all: bool,
    dream: bool,
) -> Result<u8, CliError> {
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

/// 기본 브랜치에 이미 들어간 것으로 보이는데 레저에 제안이나 병합 전 진행으로 남은 과제의 알림. 상태는 고치지 않는다.
fn finished(v: &Seen, tracks: &[Track]) -> Vec<String> {
    let waiting = |i: &&Item| match i.status.as_str() {
        "proposed" => true,
        "started" => tracks.iter().any(|t| t.id == i.id && t.landed_at.is_none()),
        _ => false,
    };
    let open: Vec<&Item> = v.ledger.items.iter().filter(waiting).collect();
    let keys: Vec<(String, i64)> = open.iter().map(|i| (i.id.clone(), i.added_at)).collect();
    let found = already_landed(&v.repo, &v.config, &keys);
    let note = |i: &&Item| {
        let (id, commit) = (&i.id, found.get(&i.id)?);
        let next = match i.status.as_str() {
            "proposed" => format!(
                "끝난 일이면 `fullops rsi set {id} --status dropped --note \"<어느 커밋으로 끝났는지>\"`"
            ),
            _ if reported(&v.state, id) => format!("끝난 일이면 `fullops merge {id}`"),
            _ => format!(
                "끝난 일이면 `fullops rsi land {id} --sha {}`",
                &commit[..12]
            ),
        };
        Some(format!(
            "{id}는 레저에 {}로 남았지만 기본 브랜치에 그 키의 커밋이 있습니다({commit}). {next}",
            i.status
        ))
    };
    open.iter().filter_map(note).collect()
}

/// `observe`·`tick`의 본문: 출력할 글과 JSON. `tick`이면 브레이크에 걸릴 때 멈춤을 돌려준다.
pub(super) fn outlook(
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
    // 회차를 열지 않는 자리에서는 재지도 않는다: 잰 것을 기록할 회차가 없다. 세션을 모르는 `tick`도 점수를 내지 못한다.
    // `gate`는 세션을 띄우기 전에 부르므로 세션이 없어도 곧 뜰 새 세션이 할 일을 센다
    let known = !tick || crate::cli::session_handle().is_some();
    let open = known && !idle(reachable, &v.ledger);
    let score = score::outlook(ctx, &v, cfg, now, open);
    let dream_due = dream_due && score.stop.is_none();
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
    for note in finished(&v, &tracks) {
        v.signals.notes.push(note);
    }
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
        && match &score.stop {
            // 목표에 닿았거나 오르지 않아 멈춰도 점수 밖의 급한 과제는 넘긴다
            Some(("target" | "flat", ..)) => proposed.iter().any(|i| v.ledger.scores.urgent(&i.id)),
            _ => !candidates.is_empty() || !proposed.is_empty() || score.work,
        };
    // 잴 때가 됐으면(`measure`·`confirm`) 과제를 고르기 전에 잰다
    let todo = score.todo.filter(|_| gated.is_ok());
    let next = match (judge.is_empty(), todo, dream_due, can_propose) {
        (false, ..) => "judge",
        (true, Some(todo), ..) => todo,
        (true, None, true, _) => "dream",
        (true, None, false, true) => "propose",
        (true, None, false, false) => "stop",
    };
    // 판정 뒤 같은 회차에서 이어 할 일. 다시 `tick`하면 새 회차가 열리므로 여기서 알린다
    let then = match (next, todo, can_propose) {
        ("judge", Some(todo), _) => todo,
        ("judge", None, true) => "propose",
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
    out.extend(score.lines.iter().cloned());
    for t in &tracks {
        let verdict = t.judge.as_ref().map(|j| format!(", 판정 {}", j.verdict));
        let bad = t.check.as_ref().map_or(0, Check::blocking);
        out.push(format!(
            "- 진행 {} [{}{}{}{}] {}{}",
            t.id,
            t.phase,
            if t.ungated {
                format!(", {}", t.gate_note.as_deref().unwrap_or(UNGATED))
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
        out.extend(score::aim_line(&v.ledger, &i.id).map(|a| format!("  {a}")));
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
            "score": score.value,
            "in_flight": tracks, "judge": judge, "proposed": proposed, "upstream": upstream,
            "candidates": candidates, "lessons": lessons, "gains": v.ledger.gains(),
            "dream": { "due": dream_due, "cycles_since": since_dream, "work": work_count(&work, &overflow) },
            "records": { "cycle": current, "missing": missing, "waiting": waiting },
            "notes": v.signals.notes, "items": items,
            "wiki": ctx.config()?.wiki.brief(),
        }),
    )))
}
