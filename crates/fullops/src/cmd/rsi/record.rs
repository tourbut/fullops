//! RSI 회차 기록: 회차마다 파일 하나.

use super::*;

// ---- 회차 기록: 회차마다 파일 하나(양식은 실행본에 내장) ----

/// 레포 안 회차 기록 폴더. 레저(`<git-common-dir>/fullops/rsi/`)와 다른 자리다(T-18은 이 자리를 막지 않는다).
pub(super) const CYCLES: &str = ".fullops/rsi/cycles";
/// 기록에 싣는 레저 사건과 후보의 수.
pub(super) const RECORD_SHOW: usize = 20;

/// 기본 브랜치에 들어가기를 기다리는 기록의 자리. rsi 워크트리는 분리된 HEAD라 커밋하지 않는다: `rsi land`가 옮겨 커밋한다.
pub(super) fn waiting_dir(repo: &Repo) -> PathBuf {
    dir(repo).join("records")
}

/// 기다리는 기록의 파일 이름(이름순).
pub(super) fn waiting(repo: &Repo) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(waiting_dir(repo))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
}

/// 회차의 이름(`<UTC 날짜>-<그날 순번>`)과 전체 순번(1부터).
pub(super) fn cycle_name(cycles: &[i64], t: i64) -> (String, usize) {
    let upto = |from: i64| cycles.iter().filter(|c| (from..=t).contains(*c)).count();
    let date = super::super::task::date_of(t);
    (format!("{date}-{:02}", upto(today(t))), upto(i64::MIN))
}

/// 기록이 빠진 가장 최근 회차의 이름. `open`이면 방금 연 회차(아직 도는 중)는 건너뛴다.
/// 가장 최근 회차 하나만 본다(이 기능 전의 옛 회차를 모두 알리지 않는다).
pub(super) fn unrecorded(ledger: &Ledger, open: bool) -> Option<String> {
    let t = *ledger.cycles.iter().rev().nth(usize::from(open))?;
    (!ledger.recorded.contains(&t)).then(|| cycle_name(&ledger.cycles, t).0)
}

/// 기록의 '한 일' 한 줄: 레저 사건, 그 ID, 근거.
pub(super) fn action(l: &Line) -> Option<String> {
    let id = l.id.as_deref().unwrap_or("");
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let because =
        |label: &str, v: Option<String>| v.map(|t| format!(" — {label}: {t}")).unwrap_or_default();
    let by = match l.autonomy {
        Some(_) => "(에이전트 판단)",
        None => "",
    };
    let evidence = || {
        let m = l.metrics.as_ref()?;
        m["evidence"].as_str().map(str::to_string)
    };
    Some(match (l.ev.as_str(), l.status.as_deref()) {
        ("add", _) => format!(
            "- {} {id} ({}) {}{}",
            match l.kind.as_deref() {
                Some(UPSTREAM) => "업스트림 제안",
                _ => "제안",
            },
            text(&l.kind),
            text(&l.title),
            because("가설", l.hypothesis.clone())
        ),
        ("set", Some("started")) => format!("- 넘기기 {id}{by}{}", because("근거", l.why.clone())),
        ("set", Some("dropped")) => format!("- 버리기 {id}{by}{}", because("근거", l.note.clone())),
        ("set", Some(status)) => format!(
            "- 판정 {id} → {status}{by}{}",
            because("근거", l.note.clone().or_else(evidence))
        ),
        ("lesson", status) => format!(
            "- 교훈 {id}({}) {}",
            status.unwrap_or("고침"),
            text(&l.title)
        ),
        ("check", _) => format!(
            "- 범위 검사 {id}: 위반 {}건",
            l.metrics
                .as_ref()
                .and_then(|m| m["violations"].as_array())
                .map_or(0, Vec::len)
        ),
        ("waive", _) => format!("- 위반 면제 {id}{}", because("결정", l.note.clone())),
        ("landed", _) => format!(
            "- 병합 기록 {id}{by}: {} ({}, 위반 {}건)",
            l.metrics
                .as_ref()
                .and_then(|m| m["sha"].as_str())
                .map_or("", |s| &s[..s.len().min(12)]),
            l.note.as_deref().unwrap_or(UNGATED),
            l.metrics
                .as_ref()
                .and_then(|m| m["violations"].as_array())
                .map_or(0, Vec::len)
        ),
        ("release", _) => format!("- 릴리스 {id}{by}: {}", released(l).unwrap_or_default()),
        ("note", _) => format!("- 메모 {id}{}", because("메모", l.note.clone())),
        ("dream", _) => "- 드리밍(레저와 교훈 정리)".into(),
        ("pause" | "resume" | "grant", _) => format!("- {}", l.ev),
        _ => return None,
    })
}

/// 양식의 `<이름>` 자리를 채운다. front matter의 값은 다시 읽어도 같은 글이 되게 `render`가 따옴표를 붙인다.
pub(super) fn render_record(fields: &[(&str, String)]) -> String {
    let fill = |text: &str| {
        fields.iter().fold(text.to_string(), |t, (k, v)| {
            t.replace(&format!("<{k}>"), v)
        })
    };
    let (mut fm, body_at) =
        parse_front_matter(RSI_CYCLE_TEMPLATE).expect("내장 양식의 front matter");
    for (_, value) in &mut fm.fields {
        if let FmValue::Text(text) = value {
            *text = fill(text);
        }
    }
    // lint(DOC-003)가 보는 필드 순서로 쓴다
    fullops_core::lint_rules::ordered(&fm).render() + &fill(&RSI_CYCLE_TEMPLATE[body_at..])
}

/// 회차 기록의 서술 셋(요약, 다음, 끝난 이유). 한 줄로 접는다(front matter에도 든다).
pub(super) fn narration(
    opts: &BTreeMap<&str, String>,
) -> Result<(String, String, String), CliError> {
    let need = |name: &str| {
        opt(opts, name)
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .ok_or_else(|| CliError::Usage(format!("`--{name}`이 필요합니다.")))
    };
    Ok((need("summary")?, need("next")?, need("end")?))
}

/// 이번 회차(가장 최근 `cycle` 줄)의 기록을 쓴다. 기계가 아는 칸은 레저와 관찰에서 채우고, 세션은 서술 셋(`--summary`·`--next`·`--end`)만 준다.
/// 회차마다 한 번이다(이미 기록한 회차면 `recorded`로 멈춘다).
pub(super) fn record_cmd(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let (summary, next, end) = narration(opts)?;
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let Some(&cycle) = v.ledger.cycles.last() else {
        return halt(
            ctx,
            (
                "no_cycle",
                "기록할 회차가 없습니다(`fullops rsi tick`이 회차를 적은 뒤에 실행합니다).".into(),
                None,
            ),
        );
    };
    let (name, n) = cycle_name(&v.ledger.cycles, cycle);
    // 회차마다 한 번이다: 회차를 적지 않은 빈 `tick` 뒤에 앞 회차의 기록을 덮어쓰지 않는다
    if v.ledger.recorded.contains(&cycle) {
        return halt(
            ctx,
            (
                "recorded",
                format!("회차 {name}은 이미 기록했습니다. 기록은 회차마다 한 번 씁니다."),
                None,
            ),
        );
    }
    // 점수와 기준표 초안은 기록보다 먼저 받는다. 맞지 않으면 기록도 쓰지 않아 고쳐서 다시 부를 수 있다
    let mut scored = Vec::new();
    if let Some(path) = opt(opts, "rubric") {
        scored.push(score::submit_rubric(repo, &v.config, now, path)?);
    }
    if let Some(path) = opt(opts, "score") {
        scored.push(score::submit(ctx, &v, cfg, now, path)?);
    }
    let granted = autonomy_now(ctx, cfg, &v.ledger)?;
    let gate = match gate(cfg, &v.ledger, now) {
        Ok(()) => "go",
        Err((stop, ..)) => stop,
    };
    // 관찰: 신호 후보(이슈 조회는 하지 않는다)와 과제 수
    let found = candidates(&v.signals, prunes(&v.signals, &v.ledger), &v.ledger, now);
    // 점수로 멈췄으면 다음 회차도 돌지 않는다(`rsi gate`와 같은 판단)
    let halted = score::stop_now(ctx, &v, cfg, now)?;
    let gate = match gate {
        "go" => halted.unwrap_or("go"),
        stop => stop,
    };
    let count = |status: &str| v.ledger.items.iter().filter(|i| i.status == status).count();
    let mut observed = vec![format!(
        "- 신호 후보 {}개 · 진행 중 과제 {} · 열린 제안 {}",
        found.len(),
        count("started"),
        count("proposed")
    )];
    observed.extend(found.iter().take(RECORD_SHOW).map(|c| {
        let times = c.count.map(|n| format!(", {n}건")).unwrap_or_default();
        format!("- 후보 `{}`({}{times}) {}", c.signal, c.kind, c.title)
    }));
    let (_, lines) = read_lines(repo);
    let from = lines.iter().rposition(|l| l.ev == "cycle").unwrap_or(0);
    let mut actions: Vec<String> = lines[from..].iter().filter_map(action).collect();
    if actions.is_empty() {
        actions.push("- 레저에 적은 일 없음".into());
    }
    if actions.len() > RECORD_SHOW {
        let more = actions.len() - RECORD_SHOW;
        actions.truncate(RECORD_SHOW);
        actions.push(format!("- … 외 {more}건(`fullops rsi observe --all`)"));
    }
    let seconds = cycle.rem_euclid(DAY);
    let at = format!(
        "{}T{:02}:{:02}:{:02}Z",
        super::super::task::date_of(cycle),
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    );
    // 회차가 시작하기 전 HEAD(첫 부모 줄기)부터 지금까지 바뀐 부분. 지도 원천이 없으면 줄이 없다
    let before = format!("--before=@{cycle}");
    let start = super::super::merge::git_in(
        &repo.root,
        &["rev-list", "-1", "--first-parent", &before, "HEAD"],
        std::time::Duration::from_secs(30),
    );
    let start = start.stdout_text().trim().to_string();
    let map = match start.is_empty() {
        true => Vec::new(),
        false => super::super::review::map_lines(
            &repo.root,
            &GitCli::cli(repo.root.clone()),
            &start,
            "HEAD",
        ),
    };
    if !map.is_empty() {
        observed.push(format!("- {}", map.join("\n- ")));
    }
    let told: Vec<String> = match scored.is_empty() {
        true => score::standing_line(&v, cfg).into_iter().collect(),
        false => scored.iter().map(|r| r.text.clone()).collect(),
    };
    if !told.is_empty() {
        observed.push(format!("\n### 점수\n\n{}", told.join("\n")));
    }
    let text = render_record(&[
        ("이름", name.clone()),
        ("날짜", super::super::task::date_of(cycle)),
        ("회차", n.to_string()),
        ("시각", at),
        ("판", env!("CARGO_PKG_VERSION").into()),
        ("gate", gate.into()),
        (
            "autonomy",
            if granted.is_ok() { "agent" } else { "off" }.into(),
        ),
        (
            "권한",
            match &granted {
                Ok(g) => format!("agent(사람 승인 유닉스 초 {})", g.t),
                Err(Some(why)) => format!("off — {why}"),
                Err(None) => "off".into(),
            },
        ),
        ("관찰", observed.join("\n")),
        ("한 일", actions.join("\n")),
        ("요약", summary),
        ("끝난 이유", end),
        ("다음", next),
    ]);
    let file = format!("{name}.md");
    {
        let _lock = lock(repo)?;
        std::fs::create_dir_all(waiting_dir(repo))?;
        std::fs::write(waiting_dir(repo).join(&file), &text)?;
        append(
            repo,
            &Line {
                t: now,
                ev: "record".into(),
                note: Some(file.clone()),
                metrics: Some(json!({ "cycle": cycle })),
                ..Line::default()
            },
        )?;
    }
    // 점수로 새로 멈추면 lead에게 한 번 알린다(자동화는 다음 사전 검사에서 말없이 멈춘다)
    // 다른 할 일이 남았으면 `waiting`은 멈춤이 아니다
    let stopped = scored.iter().find_map(|r| r.stop.clone());
    let stopped = stopped.filter(|s| s.0 != "waiting" || halted == Some("waiting"));
    if let Some((code, why, _)) = &stopped
        && let Some(to) = lead_address(&v.state, cfg)
        && let Err(e) = tell(repo, &to, "status", &format!("RSI 멈춤[{code}]"), why)
    {
        ctx.note(&format!("lead에게 멈춤을 알리지 못했습니다: {e}"));
    }
    // lead 세션에서 돈 회차(`handoff --self`)는 바로 커밋한다
    let landed = match ctx.caller().is_ok_and(|c| c.actor.is_lead()) {
        // 기록은 이미 적었다: 지금 커밋하지 못하면 까닭을 알리고 기다리는 기록으로 남긴다
        true => land_apart(ctx).unwrap_or_else(|e| {
            ctx.note(&e.message());
            0
        }),
        false => 0,
    };
    let path = format!("{CYCLES}/{file}");
    ctx.print(
        &(match landed {
            0 => format!(
                "회차 기록 {name}을 적었습니다. lead가 기본 브랜치에서 `fullops rsi land`로 `{path}`에 커밋합니다(기다리는 기록 {}건).",
                waiting(repo).len()
            ),
            _ => format!("회차 기록을 `{path}`에 커밋했습니다(push하지 않았습니다)."),
        } + &map.iter().map(|l| format!("\n{l}")).collect::<String>()
            + &told.iter().map(|l| format!("\n{l}")).collect::<String>()
            + &match &stopped {
                Some((code, why, _)) => format!("\nRSI 멈춤[{code}]: {why}"),
                None => String::new(),
            }
            + &format!("\n다음 회차: {gate}")),
        json!({ "gate": gate, "score": scored.iter().map(|r| &r.value).collect::<Vec<_>>(), "stop": stopped.as_ref().map(|s| s.0), "map": map, "record": name, "cycle": n, "path": path, "landed": landed > 0, "waiting": waiting(repo).len() }),
    );
    Ok(EXIT_OK)
}

/// 기다리는 회차 기록을 이 작업 트리의 `CYCLES`로 옮겨 기록만 담은 커밋 하나로 만든다. 새 파일만 더하므로 다른 작업과 충돌하지 않는다.
/// 커밋한 뒤에 기다리는 파일을 지운다(커밋이 실패하면 남아 다음에 다시 한다). push하지 않는다.
pub(super) fn land(repo: &Repo) -> Result<usize, CliError> {
    let _lock = lock(repo)?;
    let names = waiting(repo);
    // 사람이 승인한 기준표도 함께 넣는다
    let rubric = score::rubric_to_land(repo);
    if names.is_empty() && rubric.is_none() {
        return Ok(0);
    }
    std::fs::create_dir_all(repo.root.join(CYCLES))?;
    for name in &names {
        std::fs::copy(
            waiting_dir(repo).join(name),
            repo.root.join(CYCLES).join(name),
        )?;
    }
    let mut paths: Vec<String> = names.iter().map(|n| format!("{CYCLES}/{n}")).collect();
    let mut what = format!("fullops: RSI 회차 기록 {}건", names.len());
    if let Some(text) = &rubric {
        std::fs::write(repo.root.join(score::RUBRIC), text)?;
        paths.push(score::RUBRIC.into());
        what.push_str(", 승인된 기준표");
    }
    GitCli::cli(repo.root.clone())
        .commit_only(&paths, &what)
        .map_err(|e| CliError::External(format!("회차 기록 커밋을 만들지 못했다: {e}")))?;
    for name in &names {
        let _ = std::fs::remove_file(waiting_dir(repo).join(name));
    }
    Ok(paths.len())
}

/// 커밋할 것이 있으면 병합과 엇갈리지 않게 [`land`]를 한다.
fn land_apart(ctx: &Ctx) -> Result<usize, CliError> {
    let repo = ctx.repo()?;
    if waiting(repo).is_empty() && score::rubric_to_land(repo).is_none() {
        return Ok(0);
    }
    let _base = super::super::merge::base_lock(ctx)?;
    land(repo)
}

fn on_branch(repo: &Repo) -> bool {
    let head = fullops_store::head(repo);
    matches!(head, Ok(fullops_core::model::HeadRef::Branch(_)))
}

/// lead가 RSI 과제를 `route`할 때 기다리는 회차 기록을 함께 커밋한다. 못 해도 `route`는 막지 않는다.
/// 기본 브랜치(dev 모드는 lead의 주 담당 브랜치)에서만 한다: 기능 브랜치에 커밋하면 기록이 묻힐 수 있다.
pub(in crate::cmd) fn land_waiting(ctx: &Ctx, key: &str) {
    let (Ok(repo), Ok(config)) = (ctx.repo(), ctx.config()) else {
        return;
    };
    let on_base = matches!(fullops_store::head(repo), Ok(fullops_core::model::HeadRef::Branch(b)) if b.as_str() == config.base.as_str());
    let lead = config.mode == fullops_core::model::Mode::Dev
        && ctx.caller().is_ok_and(|c| c.actor.is_lead());
    if !config.rsi.enabled || !(lead || on_base) || read_ledger(repo).item(key).is_none() {
        return;
    }
    match land_apart(ctx) {
        Ok(0) => {}
        Ok(n) => ctx.note(&format!("쌓인 RSI 회차 기록 {n}건을 커밋했습니다.")),
        Err(e) => ctx.note(&format!(
            "RSI 회차 기록을 커밋하지 못했습니다: {}",
            e.message()
        )),
    }
}

pub(super) fn land_cmd(ctx: &Ctx) -> Result<u8, CliError> {
    // 분리된 HEAD에 커밋하면 기록이 어느 브랜치에도 남지 않는다: 자동승인 모드의 대행도 브랜치 위에서만 한다
    let on_branch = on_branch(ctx.repo()?);
    if !ctx.caller()?.actor.is_lead() && !(on_branch && stand_in(ctx, None, "rsi land")?) {
        return halt(
            ctx,
            (
                "not_lead",
                "회차 기록은 lead 자리(기본 브랜치를 체크아웃한 작업 트리)에서 커밋합니다. 과제 선택 권한(`autonomy = agent`)이 켜져 있으면 브랜치를 체크아웃한 worker도 커밋합니다. rsi 워크트리는 분리된 HEAD라 커밋하지 않습니다.".into(),
                None,
            ),
        );
    }
    let n = land_apart(ctx)?;
    ctx.print(
        &match n {
            0 => "커밋할 회차 기록이 없습니다.".to_string(),
            n => format!("RSI 회차 기록 {n}건을 `{CYCLES}/`에 커밋했습니다(push하지 않았습니다)."),
        },
        json!({ "landed": n }),
    );
    Ok(EXIT_OK)
}
