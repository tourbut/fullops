//! RSI 과제의 자리와 한 번 읽은 기록.

use super::*;

/// 시작한 RSI 과제의 자리(state.json에서 읽는다).
#[derive(Debug, Serialize)]
pub(super) struct Track {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) hypothesis: String,
    pub(super) done_when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
    pub(super) phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) landed_at: Option<i64>,
    /// 완료 보고 없이 병합돼 리뷰·lint 게이트의 기록이 없다(`UNGATED`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) ungated: bool,
    /// 그 병합의 게이트 표시. lint 통과 기록을 찾았으면 그 커밋이 들어 있다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) gate_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) judge: Option<Judge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) check: Option<Check>,
    /// 이 과제가 잡고 있는 신호와 창 안 사건 수. 잡힌 신호는 후보에서 빠지므로 여기서 보인다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) signal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) count: Option<u32>,
}

/// 판정하고 고를 때 읽는 과제의 글.
pub(super) fn told(hypothesis: &str, done_when: &str, note: Option<&str>) -> String {
    let note = note.map(|n| format!(" / 메모: {n}")).unwrap_or_default();
    format!("  가설: {hypothesis} / 완료 조건: {done_when}{note}")
}

/// 과제가 잡고 있는 신호의 창 안 사건 수를 줄 끝에 붙이는 글.
pub(super) fn held(signal: Option<&str>, s: &Signals, now: i64) -> String {
    signal.map_or(String::new(), |sg| {
        let n = s.count(sg, now - WINDOW, now + 1);
        format!(" (신호 {sg} 최근 14일 {n}회)")
    })
}

/// 완료 보고가 기본 브랜치에 들어간 시각. dev 직접 작업은 `merge`를 거치지 않아 기록이 비므로,
/// 완료 SHA가 원격 기본 브랜치(없으면 로컬)의 조상이거나, push 전 rebase로 SHA가 바뀌었어도 같은 패치가 그 브랜치에 있으면
/// 들어간 것으로 보고 보고 시각을 쓴다.
/// shortcut: 직접 작업의 실제 병합 시각 대신 보고 시각을 쓴다(보통 몇 시간 안이다), 판정 창이 어긋나 보이면 병합 커밋 시각을 찾는다
pub(in crate::cmd) fn landed_time(repo: &Repo, base: &str, c: &Completion) -> Option<i64> {
    // 보류 중이거나 병합하지 않고 닫은 보고(`completion close`)는 병합이 아니다
    if c.hold.is_some() || c.extra.contains_key("closed") {
        return None;
    }
    let in_base = |sha: &str| {
        let git = GitCli::cli(repo.root.clone());
        // 원격 기본 브랜치가 있으면 그것만 본다(push하지 않은 로컬 커밋은 아직 들어가지 않았다)
        let remote = format!("refs/remotes/origin/{base}");
        let target = match git.rev_parse(&remote).yes() {
            Some(_) => remote,
            None => format!("refs/heads/{base}"),
        };
        let ancestor = git.is_ancestor(sha, &target).yes();
        if ancestor == Some(true) {
            // 같은 패치 찾기는 느리다. 답이 났으면 부르지 않는다
            return Some(true);
        }
        match (ancestor, git.has_patch(&target, sha).yes()) {
            (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        }
    };
    match (c.landed_at, c.sha.as_ref()) {
        // 통합 기록이 있어도 그 SHA가 기본 브랜치에 없으면(재오픈 전 보고를 닫은 것 등) 병합이 아니다. 확인하지 못하면 기록을 믿는다
        (Some(at), Some(sha)) => (in_base(sha.as_str()) != Some(false)).then_some(at),
        (Some(at), None) => Some(at),
        (None, Some(sha)) if c.direct => {
            (in_base(sha.as_str()) == Some(true)).then_some(c.received_at)
        }
        (None, _) => None,
    }
}

pub(super) fn track(item: &Item, v: &Seen, now: i64) -> Track {
    let mine = |k: &Option<TaskKey>| k.as_ref().is_some_and(|k| k.as_str() == item.id);
    let completions: Vec<_> = v
        .state
        .completions
        .iter()
        .filter(|c| mine(&c.key))
        .collect();
    let landed = completions
        .iter()
        .filter_map(|c| landed_time(&v.repo, &v.config.base, c))
        .chain(ungated(item, &v.state).map(|l| l.at))
        .max();
    let failed = completions
        .iter()
        .max_by_key(|c| c.received_at)
        .is_some_and(|c| c.outcome == WorkOutcome::Failed);
    let row = v.rows.iter().find(|r| r.key.as_str() == item.id);
    let phase = match (landed, row) {
        (Some(_), _) => "landed".to_string(),
        (None, Some(r)) => r.lane.label().to_string(),
        (None, None) if failed => "failed".into(),
        (None, None) if v.state.tasks.keys().any(|k| k.as_str() == item.id) => "registered".into(),
        (None, None) => "unregistered".into(),
    };
    Track {
        id: item.id.clone(),
        title: item.title.clone(),
        hypothesis: item.hypothesis.clone(),
        done_when: item.done_when.clone(),
        note: item.note.clone(),
        phase,
        landed_at: landed,
        ungated: ungated(item, &v.state).is_some(),
        gate_note: ungated(item, &v.state).and(v.ledger.gate_notes.get(&item.id).cloned()),
        judge: landed.map(|t| verdict(&v.signals, item, t, now)),
        check: check(&v.repo, &v.config, &v.state, &v.plan_keys, item),
        signal: item.signal.clone(),
        count: item
            .signal
            .as_deref()
            .map(|sg| v.signals.count(sg, now - WINDOW, now + 1)),
    }
}

pub(super) const NEEDS_WHY: &str = "과제 선택 권한이 켜져 있습니다. 여러 후보 가운데 이 과제를 고른 근거를 `--why \"…\"`로 적습니다(레저에 남아 사람이 나중에 봅니다).";

pub(super) const NO_LEAD: &str = "lead 주소를 모릅니다(열린 lead Run이 없고 `[rsi] lead`도 없습니다). `fullops.toml`에 `[rsi] lead = \"<Orca 주소>\"`를 적어 커밋하거나, lead 세션에서 `handoff --self`로 돌립니다.";

/// 넘길 곳: lead 주소와, 넘길 수 있는지. 이 세션이 lead면 주소 없이도 `handoff --self`로 넘긴다.
pub(super) fn destination(ctx: &Ctx, cfg: &RsiConfig) -> Result<(Option<String>, bool), CliError> {
    let state = fullops_store::read_state(ctx.repo()?)
        .yes()
        .unwrap_or_default();
    let lead = lead_address(&state, cfg);
    let reachable = lead.is_some() || ctx.caller().is_ok_and(|c| c.actor.is_lead());
    Ok((lead, reachable))
}

/// 할 일이 없는 회차: 넘길 곳이 없고 판정할 진행 중 과제도 없다. 회차로 적지 않고 세션도 띄우지 않는다.
pub(super) fn idle(reachable: bool, ledger: &Ledger) -> bool {
    !reachable && !ledger.items.iter().any(|i| i.status == "started")
}

/// lead 세션의 Orca 주소: 맡은 세션이 있는 열린 lead Run 가운데 가장 최근 것의 세션 핸들, 없으면 `[rsi] lead`의 고정 주소.
pub(super) fn lead_address(state: &State, cfg: &RsiConfig) -> Option<String> {
    let handle = state
        .runs
        .iter()
        .filter(|r| r.owner == RunOwner::Lead && r.closed_at.is_none())
        .filter(|r| {
            r.coordinator
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty())
        })
        .max_by_key(|r| r.opened_at)
        .and_then(|r| r.coordinator.clone())
        .or_else(|| cfg.lead.clone())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())?;
    Some(match handle.starts_with("term_") || handle.contains(':') {
        true => handle,
        false => format!("orca_session_id:{handle}"),
    })
}

/// 한 번 읽은 것.
pub(super) struct Seen {
    pub(super) repo: Repo,
    pub(super) config: Config,
    pub(super) state: State,
    pub(super) rows: Vec<board::Row>,
    pub(super) plan_keys: BTreeSet<String>,
    pub(super) ledger: Ledger,
    pub(super) signals: Signals,
}

pub(super) fn see(ctx: &Ctx, now: i64) -> Result<Seen, CliError> {
    let (repo, config) = (ctx.repo()?.clone(), ctx.config()?.clone());
    let (state, archived) = read_records(&repo);
    let plan = fullops_store::read_plan(&repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let mut signals = Signals::default();
    from_state(&state, now, &mut signals);
    from_archive(&archived, &mut signals);
    from_usage(&repo, now, &mut signals);
    from_reviews(&repo, &mut signals);
    // 수락 여부는 보지 않는다(리뷰와 병합 대기를 가르지 않아도 된다)
    let rows = board::rows(&state, &plan, &|_| false);
    Ok(Seen {
        ledger: read_ledger(&repo),
        plan_keys: plan.rows.iter().map(|r| r.key.to_string()).collect(),
        repo,
        config,
        state,
        rows,
        signals,
    })
}

pub(super) fn tracks(v: &Seen, now: i64) -> Vec<Track> {
    v.ledger
        .items
        .iter()
        .filter(|i| i.status == "started")
        .map(|i| track(i, v, now))
        .collect()
}
