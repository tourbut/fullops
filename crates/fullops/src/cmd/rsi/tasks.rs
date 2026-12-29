//! RSI 과제의 제안·넘기기·검사·닫기.

use super::*;

/// 구성요소가 내장 자산의 레포 사본을 가리킨다. fullops 자신의 레포(자산 원본이 있다)는 뺀다.
pub(super) fn embedded(repo: &Repo, component: &str) -> bool {
    let rel = component.trim().replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let rel = rel.strip_prefix(".fullops/").unwrap_or(rel);
    EMBEDDED.contains(&rel)
        && !repo
            .root
            .join("crates/fullops/assets/repo")
            .join(rel)
            .exists()
}

/// 글자 2-gram 자카드로 본 같은 뜻의 글. 띄어쓰기·조사가 조금 달라도 잡는다.
pub(super) fn similar(a: &str, b: &str) -> bool {
    let grams = |text: &str| -> BTreeSet<(char, char)> {
        let chars: Vec<char> = text
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        chars.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (a, b) = (grams(a), grams(b));
    let both = a.intersection(&b).count();
    both > 0 && both as f64 / (a.len() + b.len() - both) as f64 >= SIMILAR
}

/// `rsi add --handoff`: 제안을 적고 바로 넘긴다. 넘기지 못하면 제안은 남고 그 까닭과 종료 코드가 결과다.
pub(super) fn add_and_handoff(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
    myself: bool,
) -> Result<u8, CliError> {
    // 근거가 빠진 넘기기는 제안을 적기 전에 거절한다(다시 부르면 같은 신호가 중복으로 걸린다)
    let ledger = read_ledger(ctx.repo()?);
    if autonomy_now(ctx, &rsi_config(ctx)?, &ledger)?.is_ok() && opt(opts, "why").is_none() {
        return Err(CliError::Usage(NEEDS_WHY.into()));
    }
    let added = match add(ctx, now, opts)? {
        Ok(added) => added,
        Err(stop) => return halt(ctx, stop),
    };
    if added.kind == UPSTREAM {
        return added.show(ctx);
    }
    ctx.note(&added.human);
    let id = added.id;
    // 보내지 못했어도 제안은 적혔다: 이 명령을 다시 부르면 겹치므로 `handoff`만 다시 부르게 한다
    handoff_cmd(ctx, now, id.clone(), opts, myself).map_err(|e| match e {
        CliError::External(why) => CliError::Internal(format!(
            "{why}. {id}는 제안으로 적혀 있습니다. `fullops rsi handoff {id}`만 다시 실행합니다."
        )),
        other => other,
    })
}

/// 레저에 적은 제안.
pub(super) struct Added {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) human: String,
}

impl Added {
    pub(super) fn show(&self, ctx: &Ctx) -> Result<u8, CliError> {
        ctx.print(&self.human, json!({ "id": self.id, "kind": self.kind }));
        Ok(EXIT_OK)
    }
}

pub(super) fn add_cmd(ctx: &Ctx, now: i64, opts: &BTreeMap<&str, String>) -> Result<u8, CliError> {
    match add(ctx, now, opts)? {
        Ok(added) => added.show(ctx),
        Err(stop) => halt(ctx, stop),
    }
}

/// 제안을 레저에 적는다. 출력은 부른 쪽이 한다.
pub(super) fn add(
    ctx: &Ctx,
    now: i64,
    opts: &BTreeMap<&str, String>,
) -> Result<Result<Added, Stop>, CliError> {
    let need = |name: &str| {
        opt(opts, name).ok_or_else(|| CliError::Usage(format!("--{name}가 없습니다.")))
    };
    let (kind, title, hypothesis, done_when) = (
        need("kind")?,
        need("title")?,
        need("hypothesis")?,
        need("done-when")?,
    );
    if !KINDS.contains(&kind) && kind != UPSTREAM {
        return Err(CliError::Usage(format!(
            "--kind는 improve·feature·prune·upstream 가운데 하나입니다: {kind}"
        )));
    }
    let level = rsi_config(ctx)?;
    if kind != UPSTREAM && !level.kinds().contains(&kind) {
        return Err(CliError::Usage(format!(
            "{}. 이 레벨의 갈래는 {}입니다(`[rsi] level`)",
            level.level_guide(),
            level.kinds().join("·")
        )));
    }
    let signal = opt(opts, "signal");
    let component = opt(opts, "component").or(signal.map(area)).unwrap_or(kind);
    let repo = ctx.repo()?;
    // 내장 자산의 레포 사본은 고쳐도 듣지 않는다: 이 레포 과제가 아니라 업스트림 제안으로 적는다
    let kind = match embedded(repo, component) {
        true => UPSTREAM,
        false => kind,
    };
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(old) = ledger.items.iter().find(|i| {
        matches!(i.status.as_str(), "refuted" | "regressed" | "no_effect")
            && similar(&i.hypothesis, hypothesis)
    }) {
        return Ok(Err((
            "refuted",
            format!(
                "{}에서 {}된 가설입니다. 다시 제안하지 않습니다.",
                old.id, old.status
            ),
            None,
        )));
    }
    // 업스트림 제안은 이 레포의 점수를 올리지 않는다
    let aims = match kind == UPSTREAM {
        true => None,
        false => score::aims(ctx, &ledger, opt(opts, "metric"))?,
    };
    if let Some(old) = signal.and_then(|sg| {
        ledger
            .items
            .iter()
            .find(|i| i.signal.as_deref() == Some(sg) && HOLDS_SIGNAL.contains(&i.status.as_str()))
    }) {
        return Ok(Err((
            "duplicate",
            format!(
                "신호 {}는 {}({})가 잡고 있습니다.",
                signal.unwrap_or(""),
                old.id,
                old.status
            ),
            None,
        )));
    }
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let taken = |n: &usize| {
        let key = format!("RSI-{n}");
        ledger.item(&key).is_some() || state.tasks.keys().any(|k| k.as_str() == key)
    };
    let n = (ledger.items.len() + 1..).find(|n| !taken(n)).unwrap_or(1);
    let id = format!("RSI-{n}");
    append(
        repo,
        &Line {
            t: now,
            ev: "add".into(),
            metrics: aims,
            id: Some(id.clone()),
            kind: Some(kind.into()),
            component: Some(component.into()),
            signal: signal.map(str::to_string),
            title: Some(title.into()),
            hypothesis: Some(hypothesis.into()),
            done_when: Some(done_when.into()),
            ..Line::default()
        },
    )?;
    let human = match kind == UPSTREAM {
        true => format!(
            "레저에 {id}를 fullops 업스트림 제안으로 적었습니다(원인이 실행본에 내장된 자산이라 이 레포에서 고칠 수 없습니다). lead에게 넘기지 않고 `fullops rsi observe`에 따로 보입니다."
        ),
        false => format!("레저에 {id}를 제안으로 적었습니다. 넘기기: `fullops rsi handoff {id}`"),
    };
    Ok(Ok(Added {
        id,
        kind: kind.into(),
        human,
    }))
}

pub(super) fn handoff_body(item: &Item, granted: Option<&Grant>, release: Option<&str>) -> String {
    let id = &item.id;
    let mut body = vec![
        format!(
            "RSI 과제 {id} ({}, 구성요소 {}): {}",
            item.kind, item.component, item.title
        ),
        format!("가설: {}", item.hypothesis),
        format!("완료 조건(측정 가능): {}", item.done_when),
    ];
    if let Some(signal) = &item.signal {
        body.push(format!("관찰 신호: {signal}"));
    }
    // 권한이 켜진 프루닝 과제는 삭제도 맡긴 것이다(커밋으로 되돌릴 수 있는 레포 안 파일만)
    let free_prune = item.kind == "prune" && granted.is_some();
    let deletion = if free_prune { "" } else { "파일 삭제, " };
    // 권한이 켜져 있으면 병합·push와 릴리스는 맡긴 일이다. 사람 승인으로 남는 공개는 채널 게시뿐이다
    let public = match granted {
        Some(_) => "외부 공개 채널 게시(마켓플레이스·공지·다른 채널)",
        None => "외부 공개",
    };
    body.extend([
        String::new(),
        format!("과제 키는 {id}를 그대로 씁니다. fullops-orca 흐름대로 `fullops route {id} --request \"<위 내용>\"` → `fullops task new` → `fullops dispatch {id}` → 리뷰 → `fullops merge {id}`로 진행합니다. 지금 배정하지 못하면 `fullops plan add {id}`로 대기 행에 둡니다."),
        format!("`fullops merge {id}`가 범위 검사를 하고 위반(보호 경로·기존 시험 변경, 누출, 지침 줄 순증)이면 병합하지 않습니다. 따로 검사를 부르지 않아도 됩니다. 위반이면 수정 배정하거나 결정 카드로 올립니다. 사람이 승인했으면 `fullops rsi check {id} --decision <결정 ID>`로 면제를 적습니다."),
        "완료 보고에 이 변경이 안전한 근거 사실 하나와 그것을 시험·실행으로 증명했는지(증명함/못 함)를 적습니다.".into(),
        "규칙: 이 과제 하나만 바꿉니다. 기존 시험·lint 통과와 위 완료 조건이 채택 조건입니다. 시험은 바꾼 부분만 표적으로 돌리고, 새 시험은 더하기만 합니다. 특정 시험·정답·과제 키·이슈 번호에 맞춘 규칙이나 분기는 기각합니다. 새 LLM 리뷰·통합 시험·상시 eval을 더하지 않습니다. 지침·규칙 문서는 늘린 만큼 정리합니다.".into(),
        format!("사람 승인: 운영 배포, {deletion}기본 동작 변경, {public}, 시험·CI·권한·승인 게이트·`[rsi]` 설정 변경은 `fullops decision add --key {id} --sha <완료 보고 SHA> --question \"…\"`로 결정 카드를 열고 멈춥니다."),
    ]);
    if item.kind == "prune" {
        body.push(
            match free_prune {
                true => "이 과제는 삭제·되돌림 후보입니다. 주인이 맡겼으므로 결정 카드 없이 지웁니다. 지우는 것은 git이 추적하는 레포 안 파일뿐입니다(커밋으로 되돌릴 수 있는 것). 추적하지 않는 파일, 레포 밖의 것, 운영 데이터는 지우지 않습니다. 지운 파일과 근거를 완료 보고에 적습니다. 보호 경로와 기존 시험의 삭제는 전처럼 범위 검사가 막습니다.",
                false => "이 과제는 삭제·되돌림 후보입니다. 지우기 전에 결정 카드로 사람 승인을 받습니다.",
            }
            .into(),
        );
    }
    if let Some(grant) = granted {
        body.push(format!(
            "과제 선택 권한: 주인이 RSI 과제를 고르고 배정하고 버리는 판단을 에이전트에게 맡겼습니다(`[rsi] autonomy = \"agent\"`, 사람 승인 유닉스 초 {}). 이 과제를 등록·배정할지 사용자에게 묻지 않고 판단합니다. `PLANS.md` 행의 원천에는 RSI 레저 {id}를 적습니다. 받지 않기로 하면 `fullops rsi set {id} --status dropped --note \"<왜>\"`로 닫습니다. 위 '사람 승인' 항목과 범위 검사는 그대로입니다.",
            grant.t
        ));
        body.push(format!(
            "사람을 기다리지 않기: 병합의 리뷰 판정이 '물음'이면 `fullops merge {id}`가 사람에게 묻지 않고 리뷰 진행으로 처리합니다(다른 과제와 모아 한 번에 리뷰합니다). 리뷰 면제는 그때도 사람만 합니다. worker의 범위·제품 질문은 lead가 추천안으로 답하고 `fullops rsi set {id} --note \"질문: <요지> / 답: <추천안>\"`로 남깁니다. 수정 차수가 예산을 넘으면 사람에게 올리지 않고 `fullops rsi set {id} --status rejected --note \"<왜>\"`로 닫습니다. 위 '사람 승인' 항목은 그때도 멈춥니다."
        ));
        let merge = format!(
            "병합과 릴리스: 주인이 맡겼습니다. 리뷰와 범위 검사를 통과한 완료 보고는 사용자에게 묻지 않고 `fullops merge {id}`로 병합하고 push합니다."
        );
        body.push(match release {
            Some(how) => format!("{merge} 이어서 이 레포의 릴리스 절차(`[rsi] release`)대로 릴리스까지 사용자에게 묻지 않고 진행합니다(판 올림, 릴리스 노트, 태그, 배포본): {how}\n릴리스를 마치면 `fullops rsi release {id} --version <판> --tag <태그>`로 레저에 적습니다. 이 레포의 태그·GitHub 릴리스와 그 자산은 배포본이라 릴리스에 듭니다. 마켓플레이스·공지·다른 채널 게시와 운영 배포(서버에 올리는 일)는 릴리스에 들지 않습니다(위 '사람 승인'). 이 과제가 릴리스 절차 자체(그 문서, 릴리스 스크립트·워크플로)를 바꿨거나 절차가 도중에 실패하면 릴리스하지 않고 결정 카드로 올립니다."),
            None => format!("{merge} 이 레포에는 릴리스 절차(`fullops.toml`의 `[rsi] release`)가 커밋돼 있지 않아 병합까지만 합니다. 릴리스는 하지 않습니다."),
        });
    }
    body.push(
        "결과는 RSI 세션이 `fullops rsi tick`으로 state.json에서 읽습니다. 따로 알리지 않아도 됩니다. 쌓인 RSI 회차 기록은 `fullops route`가 커밋합니다."
            .into(),
    );
    body.join("\n")
}

/// lead에게 Orca 메시지를 보낸다. 못 보냈으면 그 까닭의 첫 줄이다.
pub(super) fn tell(
    repo: &Repo,
    to: &str,
    kind: &str,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    let orca = fullops_ext::orca_program();
    let argv = [
        orca.as_str(),
        "orchestration",
        "send",
        "--to",
        to,
        "--type",
        kind,
        "--subject",
        subject,
        "--body",
        body,
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(60), &[], None);
    if out.ok() {
        return Ok(());
    }
    let why = out.stderr_text();
    Err(why.lines().next().unwrap_or("orca 응답 없음").to_string())
}

pub(super) fn handoff_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
    myself: bool,
) -> Result<u8, CliError> {
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    let item = ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?
        .clone();
    if item.status != "proposed" {
        return halt(
            ctx,
            (
                "status",
                format!("{id}는 이미 {}입니다.", item.status),
                None,
            ),
        );
    }
    if item.kind == UPSTREAM {
        return halt(
            ctx,
            (
                "upstream",
                format!(
                    "{id}는 fullops 업스트림 제안입니다(원인이 실행본에 내장된 자산). 이 레포 과제로 넘기지 않습니다."
                ),
                None,
            ),
        );
    }
    // 회차 상한은 이미 연 회차의 넘기기를 막지 않는다
    match gate(cfg, &ledger, now) {
        Err(stop) if stop.0 != "daily_cycles" => return halt(ctx, stop),
        _ => {}
    }
    // 점수로 멈췄으면 점수 밖의 급한 과제만 넘긴다
    if !ledger.scores.urgent(&id)
        && let Some(s) = score::standing(repo, ctx.config()?, &ledger)
        && let Some(stop @ ("target" | "flat", ..)) = score::stop(&s, &ledger, cfg)
    {
        return halt(ctx, stop);
    }
    if ledger.started_since(today(now)) >= cfg.tasks_per_day() {
        return halt(
            ctx,
            (
                "daily_tasks",
                format!("오늘(UTC) 과제 상한 {}에 닿았습니다.", cfg.tasks_per_day()),
                Some(today(now) + DAY),
            ),
        );
    }
    if let Some(cycle) = ledger
        .cycles
        .last()
        .filter(|c| ledger.started_since(**c) > 0)
    {
        return halt(
            ctx,
            (
                "edit_budget",
                format!(
                    "이 회차(유닉스 초 {cycle})에 이미 과제 하나를 넘겼습니다. 회차당 하나입니다."
                ),
                None,
            ),
        );
    }
    let state = read_records(repo).0;
    let base = ctx.config()?.base.clone();
    let landed = |i: &Item| {
        ungated(i, &state).is_some()
            || state.completions.iter().any(|c| {
                c.key.as_ref().is_some_and(|k| k.as_str() == i.id)
                    && landed_time(repo, &base, c).is_some()
            })
    };
    let in_flight = ledger
        .items
        .iter()
        .filter(|i| i.status == "started" && !landed(i))
        .count() as u32;
    if in_flight >= cfg.max_in_flight {
        return halt(
            ctx,
            (
                "in_flight",
                format!(
                    "진행 중인 RSI 과제가 {in_flight}개입니다(상한 {}). 그것부터 끝냅니다.",
                    cfg.max_in_flight
                ),
                None,
            ),
        );
    }
    // 권한이 켜져 있으면 사람이 고르지 않는다: 고른 근거를 레저에 남겨야 넘긴다
    let granted = autonomy_now(ctx, cfg, &ledger)?.ok();
    let why = opt(opts, "why");
    if granted.is_some() && why.is_none() {
        return Err(CliError::Usage(NEEDS_WHY.into()));
    }
    let mut body = handoff_body(&item, granted, cfg.release.as_deref());
    if let Some(aim) = score::aim_line(&ledger, &id) {
        body.push_str(&format!("\n{aim}"));
    }
    let mut sent_to = None;
    if !myself {
        let Some(to) = opt(opts, "to")
            .map(str::to_string)
            .or_else(|| lead_address(&state, cfg))
        else {
            return halt(ctx, ("no_lead", NO_LEAD.into(), None));
        };
        tell(
            repo,
            &to,
            "handoff",
            &format!("RSI {id}: {}", item.title),
            &body,
        )
        .map_err(|why| {
            CliError::External(format!(
                "lead에게 넘기지 못했습니다(레저는 그대로입니다): {why}"
            ))
        })?;
        sent_to = Some(to);
    }
    append(
        repo,
        &Line {
            t: now,
            ev: "set".into(),
            id: Some(id.clone()),
            status: Some("started".into()),
            note: sent_to.as_ref().map(|to| format!("handoff → {to}")),
            why: why.map(str::to_string),
            autonomy: granted.map(|_| "agent".into()),
            ..Line::default()
        },
    )?;
    let human = match &sent_to {
        Some(to) => format!("{id}를 lead({to})에게 넘기고 레저에 시작으로 적었습니다."),
        None => format!(
            "{id}를 레저에 시작으로 적었습니다. lead인 이 세션이 아래대로 진행합니다.\n\n{body}"
        ),
    };
    ctx.print(&human, json!({ "id": id, "to": sent_to, "body": body }));
    Ok(EXIT_OK)
}

pub(super) fn check_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let reported = v
        .state
        .completions
        .iter()
        .any(|c| c.key.as_ref().is_some_and(|k| k.as_str() == id));
    // 완료 보고 전(worker의 자기 확인)에는 기본 브랜치와의 갈림점..현재 HEAD를 본다
    let found = check(&v.repo, &v.config, &v.state, &v.plan_keys, item).or_else(|| {
        let git = GitCli::cli(v.repo.root.clone());
        let head = git.rev_parse("HEAD").yes()?.to_string();
        let base = fork_point(&v.repo, &v.config, item, &head)?;
        if reported || base == head {
            return None;
        }
        check_range(&v.repo, &v.state, &v.plan_keys, item, &base, &head)
    });
    let Some(mut c) = found else {
        crate::usage::set_reason("not_checked".into());
        ctx.print(
            &format!(
                "{id}의 완료 보고 SHA나 비교 기준을 찾지 못해 검사하지 못했습니다. 기본 브랜치 위에 이 과제의 커밋이 없으면 완료 보고 뒤 lead가 병합 전에 검사합니다."
            ),
            json!({ "check": null, "stop": "not_checked" }),
        );
        return Ok(EXIT_REFUSED);
    };
    // 사람 승인: 이 과제와 이 SHA에 묶여 답이 난 결정이 있으면 면제를 레저에 적는다
    if let Some(decision) = opt(opts, "decision") {
        let approved = v.state.decisions.iter().find(|d| {
            d.id.as_str() == decision
                && d.status == fullops_core::model::DecisionStatus::Answered
                && d.key.as_ref().is_some_and(|k| k.as_str() == id)
                && d.sha.as_ref().is_some_and(|s| s.as_str() == c.sha)
                // 배포·공개의 승인은 이 면제의 승인이 아니다
                && d.approval().is_none()
        });
        let Some(d) = approved else {
            return halt(
                ctx,
                (
                    "decision",
                    format!(
                        "결정 {decision}은 {id}의 SHA {}에 묶여 답이 난 결정이 아닙니다(`fullops decision add --key {id} --sha <SHA>`).",
                        &c.sha[..12]
                    ),
                    None,
                ),
            );
        };
        let Some(by) = approver(d) else {
            return halt(
                ctx,
                (
                    "decision",
                    format!(
                        "결정 {decision}의 기록에 답한 사람이 없어 면제를 적지 않습니다. 결정을 새로 열고 `fullops decision answer <ID> --answer \"…\" --by <사람> --sha <SHA>`로 답합니다."
                    ),
                    None,
                ),
            );
        };
        // 같은 SHA의 면제를 이미 적었으면 줄을 또 쌓지 않는다(옛 면제도 그대로 통한다)
        if !c.waived {
            let human_turn = d.extra.get("human_turn") == Some(&json!(true));
            if !human_turn {
                return halt(
                    ctx,
                    (
                        "decision",
                        format!(
                            "결정 {decision}의 답은 사람 입력을 확인하지 못한 채 기록돼 면제를 적지 않습니다. 결정을 새로 열고 lead 세션에서 사용자가 직접 답한 뒤 `fullops decision answer <ID> --answer \"…\" --sha <SHA>`로 기록합니다."
                        ),
                        None,
                    ),
                );
            }
            let _lock = lock(&v.repo)?;
            append(
                &v.repo,
                &Line {
                    t: now,
                    ev: "waive".into(),
                    id: Some(id.clone()),
                    note: Some(decision.into()),
                    metrics: Some(json!({
                        "sha": c.sha, "decided_by": by, "via": d.via, "human_turn": human_turn,
                        "violations": c.violations,
                    })),
                    ..Line::default()
                },
            )?;
            c.waived = true;
        }
    }
    let mut human = vec![format!(
        "{id} 검사({}..{}): 위반 {}건{}",
        &c.base[..c.base.len().min(12)],
        &c.sha[..12],
        c.violations.len(),
        match (&c.carried, c.waived) {
            (Some(k), _) => format!(
                "(결정 {}의 면제를 SHA {}에서 이어 받음: 위반 경로가 그대로다)",
                k.decision,
                &k.sha[..k.sha.len().min(12)]
            ),
            (None, true) => "(사람 승인으로 면제)".into(),
            (None, false) => String::new(),
        }
    )];
    human.extend(c.violations.iter().map(|x| format!("- {x}")));
    ctx.print(&human.join("\n"), json!({ "check": c }));
    Ok(match c.blocking() {
        0 => EXIT_OK,
        _ => {
            // 위반은 사람 승인을 부르는 설계된 멈춤이다(마찰 후보로 세지 않는다)
            crate::usage::set_reason("violation".into());
            EXIT_REFUSED
        }
    })
}

pub(super) fn set_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    const SETTABLE: &[&str] = &[
        "adopted",
        "no_effect",
        "regressed",
        "rejected",
        "refuted",
        "dropped",
        "reverted",
    ];
    // `--note`만 주면 상태를 그대로 두고 메모만 갱신한다(제안의 전달 경과 등)
    if opt(opts, "status").is_none()
        && let Some(note) = opt(opts, "note")
    {
        return note_cmd(ctx, now, id, note);
    }
    let status = opt(opts, "status")
        .filter(|s| SETTABLE.contains(s))
        .ok_or_else(|| {
            CliError::Usage(format!(
                "--status는 {} 가운데 하나입니다.",
                SETTABLE.join("·")
            ))
        })?;
    let (note, evidence) = (opt(opts, "note"), opt(opts, "evidence"));
    if matches!(status, "refuted" | "regressed") && note.is_none() {
        return Err(CliError::Usage(format!(
            "{status}에는 왜 틀렸는지 `--note`가 필요합니다(다음 회차의 교훈이 됩니다)."
        )));
    }
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let reverting = status == "reverted"
        && matches!(item.status.as_str(), "no_effect" | "regressed" | "adopted");
    // 정정: 닫힌 판정을 지우지 않고 새 판정 사건을 덧붙인다. 사유와 근거가 모두 있어야 하고 판정 검사는 그대로 받는다
    let superseding = opts.contains_key("supersede") && item.closed_at.is_some();
    if superseding && (note.is_none() || evidence.is_none() || item.status == status) {
        return Err(CliError::Usage(format!(
            "정정(`--supersede`)에는 지금({})과 다른 상태, 정정 사유 `--note`, 근거 `--evidence`가 모두 필요합니다.",
            item.status
        )));
    }
    if item.closed_at.is_some() && !reverting && !superseding {
        return halt(
            ctx,
            (
                "closed",
                format!("{id}는 이미 {}로 닫혔습니다.", item.status),
                None,
            ),
        );
    }
    // 권한으로 버리는 과제는 사람이 승인하지 않는다: 사유를 레저에 남겨야 닫는다
    let discarding = matches!(status, "dropped" | "rejected")
        && autonomy_now(ctx, &rsi_config(ctx)?, &v.ledger)?.is_ok();
    if discarding && note.is_none() {
        return Err(CliError::Usage(format!(
            "과제 선택 권한이 켜져 있습니다. {status}에는 왜 버리는지 `--note`가 필요합니다(레저에 남아 사람이 나중에 봅니다)."
        )));
    }
    // 업스트림 제안은 이 레포에서 병합되는 것이 없다: 반영된 판을 확인한 근거로 채택한다
    let upstream_adopted = item.kind == UPSTREAM && status == "adopted";
    if upstream_adopted && evidence.is_none() {
        return Err(CliError::Usage(
            "업스트림 제안의 채택에는 반영된 판과 확인 결과(`--evidence \"<판과 확인>\"`)가 필요합니다.".into(),
        ));
    }
    let t = (item.status == "started" || superseding).then(|| track(item, &v, now));
    if matches!(status, "adopted" | "no_effect" | "regressed") && !upstream_adopted {
        let Some(t) = t.as_ref().filter(|t| t.landed_at.is_some()) else {
            return halt(
                ctx,
                (
                    "not_landed",
                    format!(
                        "{id}는 아직 병합되지 않았습니다. 판정은 병합 뒤에 합니다. 완료 보고 없이 PR이나 git으로 병합했으면 `fullops rsi land {id} --sha <병합 커밋>`으로 먼저 적습니다."
                    ),
                    None,
                ),
            );
        };
        let verdict = t.judge.as_ref().map_or("manual", |j| j.verdict);
        let refuse = |code: &'static str, why: String| halt(ctx, (code, why, None));
        // 표본이 모자란 과제는 어느 쪽으로도 닫지 않는다(근거 없는 교훈과 되돌림 후보를 만들지 않는다)
        if verdict == "pending" {
            return refuse(
                "pending",
                format!(
                    "{id}는 표본이 모자라 아직 판정할 수 없습니다. 기다리거나, 더 잴 수 없으면 `dropped`로 닫습니다."
                ),
            );
        }
        if status == "adopted" {
            if t.ungated
                && let Some(why) = item.landed.as_ref().and_then(|l| outdated(&v, &id, l))
            {
                return refuse("outdated", why);
            }
            // 검사하지 못한 변경은 채택하지 않는다
            let Some(bad) = t.check.as_ref().map(Check::blocking) else {
                return refuse(
                    "unchecked",
                    format!(
                        "{id}의 범위 검사를 하지 못했습니다(리뷰 기록도 병합 때의 검사 기록도 없습니다). 채택하지 않습니다."
                    ),
                );
            };
            if bad > 0 {
                return refuse(
                    "violation",
                    format!(
                        "{id}에 범위·누출·복잡도 위반이 {bad}건 있습니다(`fullops rsi check {id}`). 채택하지 않습니다."
                    ),
                );
            }
            match verdict {
                "within_noise" | "worse" | "costly" => {
                    return refuse(
                        "noise",
                        format!(
                            "{id}의 판정이 {verdict}입니다(노이즈 바닥 안, 악화, 또는 비용 규칙 위반). no_effect·regressed로 적습니다."
                        ),
                    );
                }
                "manual" if evidence.is_none() => {
                    return Err(CliError::Usage("신호로 잴 수 없는 과제는 완료 조건을 확인한 증거(`--evidence \"<명령과 결과>\"`)가 필요합니다.".into()));
                }
                _ => {}
            }
        }
    }
    let metrics = t.as_ref().and_then(|t| {
        (t.judge.is_some() || t.check.is_some()).then(|| {
            let mut m = serde_json::to_value(&t.judge).unwrap_or(Value::Null);
            if !m.is_object() {
                m = json!({});
            }
            m["commit"] = json!(t.check.as_ref().map(|c| &c.sha));
            m["violations"] = json!(t.check.as_ref().map(|c| &c.violations));
            m["guide_net"] = json!(t.check.as_ref().map(|c| c.guide_net));
            if t.ungated {
                m["ungated"] = json!(true);
            }
            m
        })
    });
    let note = match (note, evidence) {
        (Some(n), Some(e)) => Some(format!("{n} | 증거: {e}")),
        (n, e) => n.map(str::to_string).or(e.map(|e| format!("증거: {e}"))),
    };
    // 정정은 누가 했는지 남긴다: 세션 핸들(없으면 터미널)과, 과제 선택 권한이 켜져 있으면 에이전트 판단
    let agent_fix = superseding && autonomy_now(ctx, &rsi_config(ctx)?, &v.ledger)?.is_ok();
    let note = match superseding {
        true => note.map(|n| {
            let by = crate::cli::session_handle().unwrap_or_else(|| "터미널".into());
            let actor = if agent_fix {
                "에이전트(과제 선택 권한)"
            } else {
                "사람"
            };
            format!("정정({}→{status}, {by}, {actor}): {n}", item.status)
        }),
        false => note,
    };
    append(
        repo,
        &Line {
            t: now,
            ev: "set".into(),
            id: Some(id.clone()),
            status: Some(status.into()),
            note,
            metrics,
            autonomy: (discarding || agent_fix).then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!(
            "{id}를 {status}로 적었습니다.{}",
            match &t {
                Some(t) if t.ungated => format!(" ({})", t.gate_note.as_deref().unwrap_or(UNGATED)),
                _ => String::new(),
            }
        ),
        json!({ "id": id, "status": status }),
    );
    Ok(EXIT_OK)
}

/// 과제를 병합한 뒤 낸 릴리스를 레저에 적는다(판, 태그). lead가 부른다. 권한이 켜져 있으면 사람 승인 없이 낸 것으로 남는다.
pub(super) fn release_cmd(
    ctx: &Ctx,
    now: i64,
    id: String,
    opts: &BTreeMap<&str, String>,
) -> Result<u8, CliError> {
    let (Some(version), Some(tag)) = (opt(opts, "version"), opt(opts, "tag")) else {
        return Err(CliError::Usage(
            "--version과 --tag가 모두 필요합니다.".into(),
        ));
    };
    let (repo, cfg) = (ctx.repo()?, &rsi_config(ctx)?);
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(stop) = tampered(&ledger) {
        return halt(ctx, stop);
    }
    if ledger.item(&id).is_none() {
        return Err(CliError::Usage(format!("레저에 {id}가 없습니다.")));
    }
    let granted = autonomy_now(ctx, cfg, &ledger)?.is_ok();
    append(
        repo,
        &Line {
            t: now,
            ev: "release".into(),
            id: Some(id.clone()),
            metrics: Some(json!({ "version": version, "tag": tag })),
            autonomy: granted.then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("{id}의 릴리스를 레저에 적었습니다(판 {version}, 태그 {tag})."),
        json!({ "id": id, "version": version, "tag": tag }),
    );
    Ok(EXIT_OK)
}

/// `rsi set <ID> --note`(상태 없이): 열린 항목의 메모만 바꾸는 `note` 줄을 남긴다.
pub(super) fn note_cmd(ctx: &Ctx, now: i64, id: String, note: &str) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let _lock = lock(repo)?;
    let ledger = read_ledger(repo);
    if let Some(stop) = tampered(&ledger) {
        return halt(ctx, stop);
    }
    let item = ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    if item.closed_at.is_some() {
        let why = format!("{id}는 이미 {}로 닫혔습니다.", item.status);
        return halt(ctx, ("closed", why, None));
    }
    let status = item.status.clone();
    append(
        repo,
        &Line {
            t: now,
            ev: "note".into(),
            id: Some(id.clone()),
            note: Some(note.to_string()),
            ..Line::default()
        },
    )?;
    ctx.print(
        &format!("{id}의 메모를 바꿨습니다(상태 {status} 그대로)."),
        json!({ "id": id, "status": status, "note": note }),
    );
    Ok(EXIT_OK)
}
