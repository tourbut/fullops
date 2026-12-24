//! RSI 브레이크와 과제 선택 권한: 커밋된 `[rsi]` 읽기, 승인, 멈춤, 대기.

use super::*;

pub(super) fn today(now: i64) -> i64 {
    now.div_euclid(DAY) * DAY
}

/// `[rsi]`는 기본 브랜치에 커밋된 값과 작업 트리 값 가운데 더 조이는 쪽이다.
/// 작업 트리에서 고친 값으로 브레이크를 풀 수 없고, 끄는 것은 커밋 없이도 바로 듣는다. 커밋된 값을 못 읽으면 작업 트리 값이다.
/// `autonomy`와 `release`만은 커밋된 값을 못 읽으면 꺼짐이다(권한과 릴리스 절차는 커밋된 값만 인정한다).
pub(super) fn rsi_config(ctx: &Ctx) -> Result<RsiConfig, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    Ok(tighter(committed(repo, config), &config.rsi))
}

/// 기본 브랜치를 읽는 ref. 로컬 브랜치가 원격 추적 ref보다 뒤처져 있으면(로컬이 그 조상이면) 원격 추적 ref다:
/// 원격에 병합된 `[rsi]` 값을 로컬 브랜치를 당기기 전에도 듣는다. 갈라졌거나 확인하지 못하면 로컬이다.
pub(super) fn base_ref(repo: &Repo, config: &Config) -> String {
    let local = format!("refs/heads/{}", config.base);
    let Some(remote) = &config.remote else {
        return local;
    };
    let tracking = format!("refs/remotes/{remote}/{}", config.base);
    match GitCli::cli(repo.root.clone())
        .is_ancestor(&local, &tracking)
        .yes()
    {
        Some(true) => tracking,
        _ => local,
    }
}

/// 기본 브랜치(`base_ref`)에 커밋된 `[rsi]`. 못 읽으면 `None`.
pub(super) fn committed(repo: &Repo, config: &Config) -> Option<RsiConfig> {
    let blob = (
        base_ref(repo, config),
        fullops_core::layout::config_toml().to_string(),
    );
    let text = GitCli::cli(repo.root.clone())
        .show_blobs(&[blob])
        .yes()?
        .pop()??;
    let parsed = fullops_store::parse_config(&String::from_utf8_lossy(&text)).ok()?;
    Some(parsed.rsi)
}

/// `disabled`로 멈춘 까닭이 뒤처진 작업 트리일 때의 안내: 커밋된 값은 켜짐인데 이 작업 트리의 값만 꺼짐이다.
pub(super) fn stale_tree(ctx: &Ctx) -> Option<String> {
    let (repo, config) = (ctx.repo().ok()?, ctx.config().ok()?);
    let from = base_ref(repo, config);
    (committed(repo, config)?.enabled && !config.rsi.enabled).then(|| {
        format!(
            " `{from}`에 커밋된 값은 켜짐인데 이 작업 트리의 `fullops.toml`은 꺼짐입니다. 작업 트리가 뒤처졌으면 `git checkout --detach {from}`(브랜치를 쓰는 체크아웃은 `git merge --ff-only {from}`)으로 맞춥니다."
        )
    })
}

pub(super) fn tighter(committed: Option<RsiConfig>, tree: &RsiConfig) -> RsiConfig {
    let Some(c) = committed else {
        return RsiConfig {
            autonomy: RsiAutonomy::Off,
            release: None,
            ..tree.clone()
        };
    };
    RsiConfig {
        enabled: c.enabled && tree.enabled,
        max_cycles_per_day: c.max_cycles_per_day.min(tree.max_cycles_per_day),
        // 작업 트리 편집으로 레벨·상한을 올리지 못한다
        level: c.level().min(tree.level()),
        // 둘 다 적지 않았으면 그대로 0(낮은 쪽 레벨의 기본값)
        max_tasks_per_day: match (c.max_tasks_per_day, tree.max_tasks_per_day) {
            (0, 0) => 0,
            _ => c.tasks_per_day().min(tree.tasks_per_day()),
        },
        max_in_flight: c.max_in_flight.min(tree.max_in_flight),
        max_consecutive_failures: c
            .max_consecutive_failures
            .min(tree.max_consecutive_failures),
        dream_every_cycles: c.dream_every_cycles,
        // 목표를 작업 트리에서 낮춰 닿은 것으로 만들거나, 재는 간격을 늘려 미루지 못한다
        target_score: c.target_score,
        score_every_days: c.score_every_days,
        // 커밋된 주소가 먼저다(작업 트리 편집으로 넘길 곳을 바꾸지 못한다)
        lead: c.lead.or_else(|| tree.lead.clone()),
        autonomy: match (c.autonomy, tree.autonomy) {
            (RsiAutonomy::Agent, RsiAutonomy::Agent) => RsiAutonomy::Agent,
            _ => RsiAutonomy::Off,
        },
        // 권한과 같다: 커밋된 절차만 듣고, 작업 트리에서 고치거나 지우면 듣지 않는다
        release: c.release.filter(|r| tree.release.as_ref() == Some(r)),
    }
}

/// 권한 키 줄을 찾는 낱말. 승인 뒤 이 낱말이 든 줄을 건드린 커밋이 있으면 승인은 무효다.
pub(super) const AUTONOMY_KEY: &str = "autonomy";

/// 과제 선택 권한(설계 8.16절)이 켜져 있는가. 열쇠는 둘이다: 기본 브랜치에 커밋된 `[rsi] autonomy = "agent"`(`cfg`는 `tighter`를 거친 값)와
/// 사람이 터미널에서 적은 승인(`grant` 줄). 승인은 그때의 기본 브랜치와 커밋에 묶인다: 그 뒤 키 줄을 건드린 커밋이 있으면(`touched`) 무효다.
/// 꺼져 있으면 `Err`: 설정이 꺼짐이면 `None`, 설정은 `agent`인데 듣지 않으면 그 이유다. 확인하지 못하면 꺼짐이다.
pub(super) fn autonomy<'a>(
    cfg: &RsiConfig,
    ledger: &'a Ledger,
    base: &str,
    touched: impl FnOnce(&Grant) -> Option<bool>,
) -> Result<&'a Grant, Option<String>> {
    if cfg.autonomy != RsiAutonomy::Agent {
        return Err(None);
    }
    let off = |why: &str| {
        Err(Some(format!(
            "`[rsi] autonomy = \"agent\"`가 커밋돼 있지만 듣지 않습니다: {why}. 사람이 터미널에서 직접 `fullops rsi resume --autonomy agent`로 승인합니다."
        )))
    };
    if ledger.broken.is_some() {
        return off("레저의 해시 사슬이 끊겼다");
    }
    let Some(grant) = &ledger.grant else {
        return off("사람의 승인 기록이 없다");
    };
    if grant.base != base {
        return off("승인한 기본 브랜치가 다르다");
    }
    match touched(grant) {
        Some(false) => Ok(grant),
        Some(true) => off("승인 뒤에 `autonomy` 줄을 건드린 커밋이 있다"),
        None => off("승인 뒤의 커밋을 git으로 확인하지 못했다"),
    }
}

/// 승인한 커밋 뒤로 기본 브랜치에 권한 키 줄을 건드린 커밋이 있는가. git이 실패하면 `None`.
/// shortcut: 병합 커밋 자체의 차이와 기본 브랜치를 되감은 것은 보지 않는다, 그런 우회가 실제로 보이면 `--diff-merges`를 더한다
pub(super) fn key_touched(repo: &Repo, to: &str, grant: &Grant) -> Option<bool> {
    if grant.sha.is_empty() || !grant.sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let argv = [
        "git",
        "log",
        "--format=%H",
        "-G",
        AUTONOMY_KEY,
        &format!("{}..{to}", grant.sha),
        "--",
        fullops_core::layout::config_toml(),
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    out.ok().then(|| !out.stdout_text().trim().is_empty())
}

/// 지금 이 레포에서 듣는 권한. `Seen`을 읽지 않는 명령이 쓴다.
pub(super) fn autonomy_now<'a>(
    ctx: &Ctx,
    cfg: &RsiConfig,
    ledger: &'a Ledger,
) -> Result<Result<&'a Grant, Option<String>>, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let to = base_ref(repo, config);
    Ok(autonomy(cfg, ledger, &config.base, |g| {
        key_touched(repo, &to, g)
    }))
}

pub(super) type Stop = (&'static str, String, Option<i64>);

/// 끊긴 레저의 멈춤. 관찰·넘기기뿐 아니라 검사와 판정 기록도 이 레저를 믿고 하지 않는다.
pub(super) fn tampered(ledger: &Ledger) -> Option<Stop> {
    let at = ledger.broken.as_ref()?;
    Some((
        "tampered",
        format!(
            "RSI 레저의 해시 사슬이 {at}에서 끊겼습니다(`fullops rsi` 밖에서 고친 흔적). 사람이 레저를 확인한 뒤 터미널에서 직접 `fullops rsi resume`으로 풉니다."
        ),
        None,
    ))
}

/// 브레이크. 멈추면 (이유 코드, 글, 다시 볼 시각).
pub(super) fn gate(cfg: &RsiConfig, ledger: &Ledger, now: i64) -> Result<(), Stop> {
    if !cfg.enabled {
        return Err((
            "disabled",
            "RSI 모드가 꺼져 있습니다(`fullops.toml`의 `[rsi] enabled = true`로 켭니다).".into(),
            None,
        ));
    }
    if let Some(stop) = tampered(ledger) {
        return Err(stop);
    }
    if let Some(until) = ledger.paused_until.filter(|u| *u > now) {
        let left = (until - now + 59) / 60;
        return Err((
            "paused",
            format!("사용 한도 대기 중입니다. {left}분 뒤(유닉스 초 {until}) 다시 봅니다."),
            Some(until),
        ));
    }
    let streak = ledger.streak();
    if streak >= cfg.max_consecutive_failures {
        return Err((
            "failures",
            format!(
                "RSI 과제가 {streak}번 연속 실패했습니다(상한 {}). 사람이 레저를 보고 터미널에서 직접 `fullops rsi resume`으로 풉니다.",
                cfg.max_consecutive_failures
            ),
            None,
        ));
    }
    if ledger.cycles_since(today(now)) >= cfg.max_cycles_per_day {
        return Err((
            "daily_cycles",
            format!(
                "오늘(UTC) 회차 상한 {}에 닿았습니다.",
                cfg.max_cycles_per_day
            ),
            Some(today(now) + DAY),
        ));
    }
    Ok(())
}

/// 과제 선택 권한의 승인(`rsi resume --autonomy agent`). 사람이 터미널에서만 적는다: `resume`의 터미널 확인과 T-17을 그대로 탄다.
/// 커밋된 `[rsi] autonomy = "agent"`가 있어야 받고, 그때의 기본 브랜치 끝 커밋에 묶는다. 브레이크는 풀지 않는다.
pub(super) fn grant_cmd(ctx: &Ctx, now: i64, mode: &str) -> Result<u8, CliError> {
    if mode != "agent" {
        return Err(CliError::Usage(
            "`--autonomy`는 `agent`만 받습니다. 끄려면 `fullops.toml`의 `[rsi] autonomy`를 지우거나 `\"off\"`로 둡니다(커밋 없이도 바로 듣습니다).".into(),
        ));
    }
    let (repo, cfg, base) = (ctx.repo()?, rsi_config(ctx)?, &ctx.config()?.base);
    let _lock = lock(repo)?;
    if let Some(stop) = tampered(&read_ledger(repo)) {
        return halt(ctx, stop);
    }
    if cfg.autonomy != RsiAutonomy::Agent {
        return halt(
            ctx,
            (
                "not_committed",
                format!(
                    "기본 브랜치 `{base}`에 `[rsi] autonomy = \"agent\"`가 커밋돼 있지 않습니다(작업 트리 값도 같아야 합니다). 먼저 `fullops.toml`에 적어 커밋합니다."
                ),
                None,
            ),
        );
    }
    let Some(sha) = GitCli::cli(repo.root.clone())
        .rev_parse(&base_ref(repo, ctx.config()?))
        .yes()
    else {
        return Err(CliError::External(format!(
            "기본 브랜치 `{base}`의 끝 커밋을 읽지 못했습니다."
        )));
    };
    append(repo, &grant_line(now, base, sha.as_str()))?;
    ctx.print(
        &format!(
            "과제 선택 권한을 승인했습니다(`{base}` {}). RSI 과제를 고르고 배정하고 버리는 판단을 에이전트가 사람 승인 없이 합니다. 브레이크·범위 검사·되돌릴 수 없는 일의 사람 승인은 그대로입니다. 끄려면 `[rsi] autonomy`를 지우거나 `\"off\"`로 둡니다.",
            &sha.as_str()[..sha.as_str().len().min(12)]
        ),
        json!({ "autonomy": "agent", "base": base, "sha": sha.as_str(), "granted_at": now }),
    );
    Ok(EXIT_OK)
}

pub(super) fn grant_line(t: i64, base: &str, sha: &str) -> Line {
    Line {
        t,
        ev: "grant".into(),
        status: Some("agent".into()),
        metrics: Some(json!({ "base": base, "sha": sha })),
        ..Line::default()
    }
}

/// 멈춤을 알리고 종료 코드 2로 끝낸다(상태는 바꾸지 않는다). Orca 자동화의 `--precheck`가 이 코드로 회차를 건너뛴다.
/// 마찰이 아니라 설계된 안내·멈춤인 종료 2: `rsi gate`의 사전 검사 멈춤과 리뷰를 받으라는 merge 안내.
pub(super) fn designed_stop(cmd: &str, sub: Option<&str>, reason: Option<&str>) -> bool {
    (cmd == "rsi"
        && (sub == Some("gate")
            || (sub == Some("check") && matches!(reason, Some("not_checked" | "violation")))
            || (sub == Some("tick") && reason == Some("busy"))))
        || (cmd == "merge" && matches!(reason, Some("M-04:auto" | "M-04:skip" | "M-04:proceed")))
}

pub(super) fn halt(ctx: &Ctx, (stop, mut why, resume_at): Stop) -> Result<u8, CliError> {
    if stop == "disabled" {
        why.push_str(&stale_tree(ctx).unwrap_or_default());
    }
    crate::usage::set_reason(stop.into());
    ctx.print(
        &format!("RSI 멈춤[{stop}]: {why}"),
        json!({ "go": false, "stop": stop, "why": why, "resume_at": resume_at }),
    );
    Ok(EXIT_REFUSED)
}

/// 다른 세션이 돌고 있다고 보는 시간: tick으로 연 회차가 이만큼 안에 기록(`record`)되지 않았으면 끝난 것으로 본다.
pub(super) const BUSY_WINDOW: i64 = 30 * 60;

/// tick으로 열고 아직 기록하지 않은 최근 회차의 시각(다른 RSI 세션이 그 회차를 돌고 있다).
pub(super) fn busy(ledger: &Ledger, now: i64) -> Option<i64> {
    ledger
        .cycles
        .last()
        .copied()
        .filter(|t| now - t < BUSY_WINDOW && !ledger.recorded.contains(t))
}

pub(super) fn gate_cmd(ctx: &Ctx, now: i64) -> Result<u8, CliError> {
    let (cfg, ledger) = (rsi_config(ctx)?, read_ledger(ctx.repo()?));
    if let Err(stop) = gate(&cfg, &ledger, now) {
        return halt(ctx, stop);
    }
    // 자동화가 같은 워크트리에 세션을 겹쳐 띄우지 않게 한다
    if let Some(t) = busy(&ledger, now) {
        let why = format!(
            "다른 RSI 세션이 회차(유닉스 초 {t})를 돌고 있습니다. 기록하거나 {}분이 지나면 다시 봅니다.",
            BUSY_WINDOW / 60
        );
        return halt(ctx, ("busy", why, Some(t + BUSY_WINDOW)));
    }
    // 사전 검사가 여기서 멈추면 자동화가 세션을 띄우지 않는다
    if idle(destination(ctx, &cfg)?.1, &ledger) {
        return halt(ctx, ("no_lead", NO_LEAD.into(), None));
    }
    // tick과 같은 판단을 회차를 열지 않고 본다. 판정·드리밍·제안이 모두 없으면 빈 세션을 띄우지 않는다
    if let Ok((_, view)) = outlook(ctx, now, false, false)?
        && view["next"] == "stop"
    {
        // 점수로 멈춘 것이면 그 까닭을 낸다(target·flat·waiting)
        let stop = &view["score"]["stop"];
        if let Some(why) = stop["why"].as_str()
            && !(stop["code"] == "waiting" && score::has_other_work(&view))
        {
            let code = match view["score"]["stop"]["code"].as_str() {
                Some("target") => "target",
                Some("flat") => "flat",
                _ => "waiting",
            };
            return halt(ctx, (code, why.into(), None));
        }
        let why = "판정할 과제·드리밍·넘길 후보가 없습니다(tick의 next가 stop).".to_string();
        return halt(ctx, ("idle", why, None));
    }
    ctx.print("RSI 진행 가능.", json!({ "go": true }));
    Ok(EXIT_OK)
}

pub(super) fn pause_cmd(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let minutes: i64 = opt(opts, "minutes")
        .and_then(|m| m.parse().ok())
        .filter(|m| *m > 0)
        .ok_or_else(|| CliError::Usage("--minutes에 1 이상의 분을 적습니다.".into()))?;
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let until = now + minutes * 60;
    append(
        repo,
        &Line {
            t: now,
            ev: "pause".into(),
            until: Some(until),
            note: opt(opts, "reason").map(str::to_string),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("RSI를 {minutes}분(유닉스 초 {until}까지) 멈춥니다."),
        json!({ "until": until }),
    );
    Ok(EXIT_OK)
}
