//! `fullops decision`: 사용자 결정 기록(설계 8.10절). 묻기 전에 기록하고, 닫힌 결정은 덮어쓰지 않는다.

use super::hold::{by_lead, commit, load_state, refused, task_key, value};
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::model::{
    Choice, Config, Decision, DecisionId, DecisionStatus, Dialect, OrcaMessage, Origin, SessionId,
    Sha, State, TaskKey, Turn, TurnKind,
};
use fullops_core::rules::approval::{
    Act, Approval, Bundle, Gated, NO, Policy, STANDING_DAYS, TTL, YES, bundle, place, reach,
};
use fullops_ext::GitCli;
use fullops_store::Repo;
use lexopt::prelude::*;
use serde_json::json;

/// 새 결정의 내용. `merge`의 M-04와 hook의 T-16(질문 카드)도 이것으로 연다.
#[derive(Default, PartialEq)]
pub(crate) struct Ask {
    pub key: Option<TaskKey>,
    pub question: String,
    pub options: Vec<String>,
    pub blocks: Vec<String>,
    pub sha: Option<Sha>,
    pub risks: Vec<String>,
    pub origin: Option<Origin>,
    pub allow: Vec<String>,
    pub repository: Option<String>,
    /// 배포·공개·삭제의 승인을 묻는 결정(T-21).
    pub approval: Option<Approval>,
}

/// 글에 적힌 결정 번호의 최댓값. 없으면 0.
fn highest_decision(text: &str) -> u32 {
    let numbers = DecisionId::numbers_in(text);
    numbers.into_iter().max().unwrap_or(0)
}

/// 글이 결정 ID(`D060`)를 낱말로 적었는가. 앞뒤가 ASCII 영숫자면 다른 낱말이다.
pub(crate) fn mentions(text: &str, id: &str) -> bool {
    let bytes = text.as_bytes();
    let glued = |i: Option<usize>| {
        i.and_then(|i| bytes.get(i))
            .is_some_and(u8::is_ascii_alphanumeric)
    };
    text.match_indices(id)
        .any(|(at, _)| !glued(at.checked_sub(1)) && !glued(Some(at + id.len())))
}

/// 새 결정 번호의 하한: `PLANS.md`에 이미 적힌 결정 번호(옛 번호 체계의 프로젝트 결정 포함) 다음. 읽지 못하면 0.
pub(crate) fn floor(repo: &Repo) -> u32 {
    std::fs::read_to_string(repo.plan_path()).map_or(0, |text| highest_decision(&text) + 1)
}

/// 결정을 연다. `update_state`의 잠금 안에서 부른다. `floor`는 [`floor`]의 값이다.
pub(crate) fn open(state: &mut State, ask: Ask, now: i64, floor: u32) -> DecisionId {
    let number = state.next_decision.max(floor);
    let id = DecisionId::from_number(number);
    state.next_decision = number + 1;
    // SHA에 고정된 결정과 한 번 쓰는 승인은 하루 안에 답을 받는다
    let once = ask.approval.as_ref().is_some_and(|a| a.days.is_none());
    let mut decision = Decision {
        id: id.clone(),
        status: DecisionStatus::Open,
        key: ask.key,
        question: ask.question,
        options: ask.options,
        blocks: ask.blocks,
        asked_at: now,
        origin: ask.origin.unwrap_or(Origin::User),
        expires_at: (once || ask.sha.is_some()).then_some(now + TTL),
        sha: ask.sha,
        risks: ask.risks,
        allow: ask.allow,
        answer: None,
        decided_by: None,
        via: None,
        closed_at: None,
        repository: ask.repository,
        drop_reason: None,
        extra: Default::default(),
    };
    if let Some(approval) = &ask.approval {
        decision.set_approval(approval);
    }
    state.decisions.push(decision);
    id
}

/// `[decision].relay` 발신자의 메시지가 있으면 `human-relay` 턴을 한 줄 남긴다(hook의 T-11과 `wait`).
/// 터미널 방식 lead는 알림 글에 발신자가 없어 P-02가 가리지 못하고, 메시지를 읽을 때에야 안다. 쓰지 못하면 그 답으로 결정을 닫지 못하므로(DC-04) 실패를 돌려준다: hook은 추적에, `wait`는 stderr에 남긴다.
pub(crate) fn note_relay(
    repo: &Repo,
    config: &Config,
    sid: &SessionId,
    messages: &[OrcaMessage],
) -> std::io::Result<()> {
    let relayed = |m: &OrcaMessage| m.from.as_deref().is_some_and(|f| config.relays(f));
    if messages.iter().any(relayed) {
        // 발신자가 다른 메시지의 ID는 섞지 않는다
        let texts = messages.iter().filter(|m| relayed(m));
        let texts = texts.flat_map(|m| [m.subject.as_deref(), m.body.as_deref()]);
        let text: Vec<&str> = texts.flatten().collect();
        let turn = Turn {
            at: fullops_store::now(),
            sid: sid.clone(),
            kind: TurnKind::HumanRelay,
            ids: Turn::ids_in(&text.join("\n")),
        };
        fullops_store::append_turn(repo, &turn)?;
    }
    Ok(())
}

/// fullops가 스스로 여는 결정의 질문에 든 말. `by_fullops`가 이것으로 가린다.
pub(super) const ASKS_REVIEW: &str = "독립 리뷰를";
pub(super) const ASKS_LIMIT: &str = "한도 재배정 2회 초과";

/// fullops가 스스로 연 결정(M-04와 묶음의 리뷰 질문, D-07의 한도 재배정)인가. 길어진 재작업을 물은 것으로 세지 않는다.
pub(super) fn by_fullops(d: &Decision) -> bool {
    let review = d.sha.is_some() && d.options == ["진행", "생략"];
    (review && d.question.contains(ASKS_REVIEW)) || d.question.ends_with(ASKS_LIMIT)
}

pub(super) fn expired(decision: &Decision, now: i64) -> bool {
    decision.expires_at.is_some_and(|at| now > at)
}

/// 결정을 연 뒤에 사람 턴(`turns.jsonl`의 human. lead 세션의 사람 입력만 이 종류로 적힌다)이 있는가.
/// 에이전트가 사람 결정을 스스로 답하지 못하게 한다. `None`은 턴 기록이 없는 환경(hook이 돌지 않는다)이라 가릴 수 없다는 뜻이다.
/// 중계 턴(`human-relay`)은 SHA 없는 결정에만 센다: Orca 발신자 주소는 부르는 쪽이 정하는 값이라(`--from`,
/// `ORCA_AGENT_SESSION_ID`) 다른 에이전트가 꾸밀 수 있다. 리뷰 면제(SHA 고정 결정)는 lead 터미널의 사람 입력만 받는다(H22).
/// 배포·공개·삭제의 승인은 커밋에 묶였어도 중계를 센다(주인 결정 2026-12-24).
/// 중계는 다른 일로도 메시지를 보내므로 어느 결정이든 그 ID를 적은 것만 센다(주인 결정 2026-12-27).
/// 승인에는 사람 입력도 다른 결정 ID만 적은 것이면 세지 않는다.
fn human_turn(ctx: &Ctx, state: &State, decision: &Decision) -> Result<Option<bool>, CliError> {
    let turns = fullops_store::read_turns(ctx.repo()?)
        .yes()
        .unwrap_or_default();
    let approval = decision.approval().is_some();
    let named = |t: &Turn| t.ids.contains(&decision.id);
    let other = |t: &Turn| state.decisions.iter().any(|d| t.ids.contains(&d.id));
    let after = |t: &Turn| {
        t.at > decision.asked_at
            && match t.kind {
                TurnKind::Human => !approval || named(t) || !other(t),
                TurnKind::HumanRelay => named(t) && (approval || decision.sha.is_none()),
                _ => false,
            }
    };
    Ok((!turns.is_empty()).then(|| turns.iter().any(after)))
}

fn origin(text: &str) -> Result<Origin, CliError> {
    Origin::parse(text)
        .ok_or_else(|| CliError::Usage(format!("user 또는 bot이어야 합니다: {text}")))
}

fn sha(ctx: &Ctx, text: &str) -> Result<Sha, CliError> {
    match Sha::new(text) {
        Ok(sha) => Ok(sha),
        Err(_) => commit(&GitCli::cli(ctx.repo()?.root.clone()), text)
            .ok_or_else(|| CliError::Usage(format!("`{text}`를 커밋으로 풀지 못했습니다."))),
    }
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let verb = match args.next()? {
        Some(Value(v)) => v.string()?,
        _ => {
            return Err(CliError::Usage(
                "사용법: fullops decision add|answer|drop|list".into(),
            ));
        }
    };
    match verb.as_str() {
        "add" => add(ctx, args),
        "answer" | "drop" => close(ctx, args, verb == "drop"),
        "list" => list(ctx, args),
        "notify" => match args.next()? {
            Some(Value(id)) => super::notify::run(ctx, &id.string()?),
            _ => Err(CliError::Usage("결정 ID가 필요합니다.".into())),
        },
        other => Err(CliError::Usage(format!("모르는 하위 명령입니다: {other}"))),
    }
}

/// 읽으며 열어 본 스크립트(적힌 경로, 내용).
type Scripts = Vec<(String, Option<String>)>;

/// 명령 글에서 승인이 필요한 명령들. hook(T-21)이 막는 글과 같은 글이 되어야 승인이 맞는다.
fn gated(repo: &Repo, policy: &Policy, command: &str) -> (Vec<Gated>, Scripts) {
    let mut scripts = Vec::new();
    // 거절문의 글은 레포 루트 기준이다(`cd <폴더> &&`). 어느 폴더에서 붙여 넣어도 같은 글이 된다
    let at = |dir: &str| place(&repo.root, &repo.root, dir);
    // 거절문은 두 셸에 다 맞는 글을 준다. 경로는 이미 `/`다
    let found = policy.gated(command, Dialect::Bash, &at, &mut |dir, path| {
        let file = reach(&repo.root, dir, path)?;
        let text = fullops_store::read_text(&file).yes()?;
        scripts.push((path.to_string(), text.clone()));
        text
    });
    (found, scripts)
}

/// `--approve` 하나에서 승인받을 일을 읽는다.
fn wanted(repo: &Repo, policy: &Policy, command: &str) -> Result<(Gated, Scripts), CliError> {
    let (mut found, scripts) = gated(repo, policy, command);
    match (found.pop(), found.is_empty()) {
        (Some(only), true) if !only.open => Ok((only, scripts)),
        (Some(only), true) => Err(refused("DC-05", "open", &[&only.key])),
        (Some(_), false) => Err(refused("DC-05", "many", &[])),
        (None, _) => Err(refused("DC-05", "free", &[command])),
    }
}

/// 여러 `--approve`를 묶은 승인과 그 카드의 글. 묶지 못하는 것이 하나라도 있으면 까닭과 함께 거절한다.
fn bundled(
    repo: &Repo,
    policy: &Policy,
    list: Vec<(Gated, Scripts)>,
    undo: &str,
) -> Result<(Approval, String), CliError> {
    if list.len() > bundle::MOST {
        return Err(refused("DC-05", "most", &[&bundle::MOST.to_string()]));
    }
    let apart = |(gated, scripts): &(Gated, Scripts)| {
        let why = bundle::apart(gated, scripts)?;
        Some(format!("`{}`: {why}", gated.key))
    };
    let mut why: Vec<String> = list.iter().filter_map(apart).collect();
    let (found, scripts): (Vec<Gated>, Vec<Scripts>) = list.into_iter().unzip();
    let steps: Vec<bundle::Step> = found
        .iter()
        .map(|g| bundle::Step {
            acts: g.acts.clone(),
            command: g.key.clone(),
        })
        .collect();
    let keys: Vec<&str> = steps.iter().map(|s| s.command.as_str()).collect();
    if why.is_empty() {
        // 카드의 글대로 이었을 때 hook이 그 묶음으로 읽는지 미리 본다: 승인받고도 돌지 못하는 묶음을 묻지 않는다
        let back = format!(
            " && cd \"{}\" && ",
            repo.root.to_string_lossy().replace('\\', "/")
        );
        let line = keys.join(&back);
        let (again, _) = gated(repo, policy, &line);
        if !bundle::chained(&line, Dialect::Bash, &again, &steps) {
            why.push(
                "같은 명령이 두 번 있거나, `&&`로 이은 한 줄로 읽히지 않는 글자가 있다".into(),
            );
        }
    }
    if !why.is_empty() {
        return Err(refused("DC-05", "apart", &[&why.join("; ")]));
    }
    let mut acts: Vec<Act> = steps.iter().flat_map(|s| s.acts.clone()).collect();
    acts.sort();
    acts.dedup();
    let rows = steps.iter().enumerate();
    let rows = rows.map(|(at, s)| format!("{}. {}: `{}`", at + 1, Act::labels(&s.acts), s.command));
    let card = format!(
        "{}\n되돌리는 방법: {undo}\n적힌 차례대로 한 번씩만 돈다. 하나가 실패하면 뒤의 것은 멈추고 다시 묻는다",
        rows.collect::<Vec<_>>().join("\n")
    );
    let approval = Approval {
        acts,
        command: keys.join("\n"),
        days: None,
        used_at: None,
        used_by: None,
        bundle: Some(Bundle {
            scripts: bundle::digest(&scripts.concat()),
            steps,
            used_call: None,
        }),
    };
    Ok((approval, card))
}

/// 에이전트가 추천안으로 정한 것을 적는다. 결정 ID를 주지 않는다: 답하거나 승인으로 쓸 수 없다.
fn choose(ctx: &Ctx, key: TaskKey, texts: [String; 4]) -> Result<u8, CliError> {
    let [question, picked, why, undo] = texts.map(|text| {
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ")
    });
    if [&question, &picked, &why, &undo]
        .iter()
        .any(|t| t.is_empty())
    {
        return Err(CliError::Usage(
            "`--question`, `--chose`, `--why`, `--undo`에 빈 글을 줄 수 없습니다.".into(),
        ));
    }
    let choice = Choice {
        key,
        question,
        picked,
        why,
        undo,
        at: fullops_store::now(),
        extra: Default::default(),
    };
    ctx.update_state(None, |state| state.add_choice(choice.clone()))?;
    ctx.print(
        &format!(
            "에이전트가 정한 것으로 적었습니다(사람의 승인이 아닙니다): {}",
            chosen(&choice)
        ),
        json!({ "choice": choice }),
    );
    Ok(EXIT_OK)
}

/// 정한 것 한 줄. `decision list`와 완료 보고가 함께 쓴다.
pub(super) fn chosen(c: &Choice) -> String {
    format!(
        "{} → {} (까닭: {}, 되돌리기: {})",
        c.question, c.picked, c.why, c.undo
    )
}

fn add(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let mut ask = Ask::default();
    let (mut approve, mut standing, mut days, mut undo) = (Vec::new(), false, None, None);
    let (mut chose, mut why) = (None, None);
    while let Some(arg) = args.next()? {
        match arg {
            Long("question") => ask.question = value(&mut args)?,
            Long("key") => ask.key = Some(task_key(Some(value(&mut args)?))?),
            Long("option") => ask.options.push(value(&mut args)?),
            Long("blocks") => ask.blocks.push(value(&mut args)?),
            Long("sha") => ask.sha = Some(sha(ctx, &value(&mut args)?)?),
            Long("risk") => ask.risks.push(value(&mut args)?),
            Long("origin") => ask.origin = Some(origin(&value(&mut args)?)?),
            Long("allow") => ask.allow.push(value(&mut args)?),
            Long("repository") => ask.repository = Some(value(&mut args)?),
            Long("approve") => approve.push(value(&mut args)?),
            Long("undo") => undo = Some(value(&mut args)?),
            Long("chose") => chose = Some(value(&mut args)?),
            Long("why") => why = Some(value(&mut args)?),
            Long("standing") => standing = true,
            Long("days") => days = Some(args.value()?.parse::<u32>()?),
            other => return Err(other.unexpected().into()),
        }
    }
    if chose.is_some() || why.is_some() {
        // 사람에게 묻는 결정의 옵션과 섞지 않는다: 에이전트가 고른 것이 승인처럼 보이면 안 된다
        let asks = !approve.is_empty()
            || standing
            || days.is_some()
            || ask
                != Ask {
                    question: ask.question.clone(),
                    key: ask.key.clone(),
                    ..Ask::default()
                };
        return match (ask.key, chose, why, undo) {
            (Some(key), Some(picked), Some(why), Some(undo)) if !asks => {
                choose(ctx, key, [ask.question, picked, why, undo])
            }
            _ => Err(CliError::Usage(
                "묻지 않고 정한 것은 `fullops decision add --key <KEY> --question \"<무엇을>\" --chose \"<고른 것>\" --why \"<까닭>\" --undo \"<되돌리는 방법>\"`으로만 적습니다. 사람에게 물을 것이면 `--chose`와 `--why`를 뺍니다.".into(),
            )),
        };
    }
    let limit = days.unwrap_or(STANDING_DAYS);
    if (approve.len() < 2) != undo.is_none() || (standing && approve.len() > 1) {
        return Err(CliError::Usage(
            "`--approve`를 둘 이상 적어 묶으면 `--undo \"<되돌리는 방법>\"`을 함께 적습니다. `--undo`는 묶음에만, `--standing`은 명령 하나에만 씁니다.".into(),
        ));
    }
    if (approve.is_empty() && standing)
        || (!standing && days.is_some())
        || !(1..=365).contains(&limit)
    {
        return Err(CliError::Usage(
            "`--standing`은 `--approve`와, `--days <1~365>`는 `--standing`과 함께 씁니다.".into(),
        ));
    }
    if !approve.is_empty() {
        let repo = ctx.repo()?;
        let Some(policy) = crate::approval::current(repo, ctx.config()?) else {
            return Err(refused("DC-05", "off", &[]));
        };
        let mut list = Vec::new();
        for command in &approve {
            list.push(wanted(repo, &policy, command)?);
        }
        // 배포·공개 전에 모아 둔 과제부터 리뷰한다. 아직 기본 브랜치에 없으니 그대로 나가면 빠진다
        let state = super::hold::load_state(ctx)?;
        let gathered = state
            .completions
            .iter()
            .filter(|c| c.landed_at.is_none() && c.gathered().is_some());
        let gathered: Vec<&str> = gathered
            .filter_map(|c| Some(c.key.as_ref()?.as_str()))
            .collect();
        if list.iter().any(|(g, _)| g.acts != [Act::Delete]) && !gathered.is_empty() {
            ctx.note(&format!(
                "리뷰를 기다리는 과제가 있어 이 배포에는 빠집니다: {}. 함께 내보내려면 `fullops review batch`부터 끝냅니다.",
                gathered.join(", ")
            ));
        }
        let single = (list.len() == 1).then(|| list.pop()).flatten();
        if let Some((gated, scripts)) = single {
            // 판도 커밋도 밝히지 않는 배포·공개는 지금 커밋에 묶는다
            let outward = !standing && gated.acts != [Act::Delete];
            if outward && ask.sha.is_none() && !gated.names_version() {
                ask.sha = Some(sha(ctx, "HEAD")?);
            }
            if ask.question.trim().is_empty() {
                let pin = match &ask.sha {
                    Some(sha) => format!(" (커밋 {})", sha.short(7)),
                    None if outward => " (커밋에 묶지 않음)".into(),
                    None => String::new(),
                };
                let apart = bundle::apart(&gated, &scripts).filter(|_| !standing);
                ask.question = format!(
                    "{} 승인: `{}`{}{}",
                    Act::labels(&gated.acts),
                    gated.key,
                    pin,
                    if standing {
                        format!(", 앞으로 {limit}일 동안 묻지 않음")
                    } else {
                        apart.map_or(String::new(), |why| format!("\n따로 묻는 까닭: {why}"))
                    }
                );
            }
            ask.approval = Some(Approval {
                acts: gated.acts,
                command: gated.key,
                days: standing.then_some(limit),
                used_at: None,
                used_by: None,
                bundle: None,
            });
        } else {
            let undo = undo.unwrap_or_default();
            let (approval, card) = bundled(repo, &policy, list, &undo)?;
            // 묶음은 언제나 커밋 하나에 묶는다
            let sha = match ask.sha.take() {
                Some(sha) => sha,
                None => sha(ctx, "HEAD")?,
            };
            let title = match ask.question.trim() {
                "" => format!("{} 묶음 승인", Act::labels(&approval.acts)),
                text => text.to_string(),
            };
            ask.question = format!("{title} (커밋 {})\n{card}", sha.short(7));
            ask.sha = Some(sha);
            ask.approval = Some(approval);
        }
        if ask.options.is_empty() {
            ask.options = vec![YES.into(), NO.into()];
        }
    }
    if ask.question.trim().is_empty() {
        return Err(CliError::Usage("--question이 필요합니다.".into()));
    }
    let now = fullops_store::now();
    let floor = floor(ctx.repo()?);
    let (question, approves) = (ask.question.clone(), ask.approval.is_some());
    // 배정된 worker가 스스로 연 결정으로 종료 막힘(X-01, X-03)을 피하지 못하게 한다
    let lead = by_lead(ctx)?;
    let (id, expires) = ctx.update_state(None, |state| {
        let id = open(state, ask, now, floor);
        let opened = state.decisions.last_mut();
        let expires = opened.and_then(|d| {
            if lead {
                d.extra.insert("by_lead".into(), true.into());
            }
            d.expires_at
        });
        (id, expires)
    })?;
    let text = if approves {
        format!(
            "결정 {id}를 열었습니다. 사람에게 묻습니다: {id} {question}. 사람이 채팅에 직접 답하거나 등록된 중계가 `{id}`를 적어 답하면 `fullops decision answer {id} --answer {YES}`(거절이면 `{NO}`)"
        )
    } else {
        format!("결정 {id}를 열었습니다. 답은 `fullops decision answer {id} --answer \"<답>\"`")
    };
    ctx.print(
        &text,
        json!({ "id": id, "question": question, "expires_at": expires }),
    );
    Ok(EXIT_OK)
}

/// `answer`와 `drop`. 이미 닫힌 결정은 덮어쓰지 않고 `already`로 답한다.
fn close(ctx: &Ctx, mut args: lexopt::Parser, drop: bool) -> Result<u8, CliError> {
    let (mut id, mut text, mut by, mut via, mut given) = (None, None, None, None, None);
    while let Some(arg) = args.next()? {
        match arg {
            Long("answer") if !drop => text = Some(value(&mut args)?),
            Long("reason") if drop => text = Some(value(&mut args)?),
            Long("by") if !drop => by = Some(value(&mut args)?),
            Long("via") if !drop => via = Some(origin(&value(&mut args)?)?),
            Long("sha") if !drop => given = Some(sha(ctx, &value(&mut args)?)?),
            Value(v) if id.is_none() => id = Some(v.string()?),
            other => return Err(other.unexpected().into()),
        }
    }
    let (Some(id), Some(mut text)) = (id, text.filter(|t| !t.trim().is_empty())) else {
        return Err(CliError::Usage(if drop {
            "사용법: fullops decision drop <ID> --reason \"<사유>\"".into()
        } else {
            "사용법: fullops decision answer <ID> --answer \"<답>\" [--by <사람>] [--via user|bot] [--sha <SHA>]".into()
        }));
    };
    let state = load_state(ctx)?;
    let Some(decision) = state.decisions.iter().find(|d| d.id.as_str() == id) else {
        return Err(refused("DC-00", "", &[&id]));
    };
    let now = fullops_store::now();
    let already = |d: &Decision| {
        ctx.print(
            &format!(
                "결정 {id}는 이미 닫혔습니다(답: {}). 기록을 바꾸지 않았습니다.",
                d.answer.as_deref().unwrap_or("없음")
            ),
            json!({ "already": true, "id": d.id, "status": d.status, "answer": d.answer }),
        );
        Ok(EXIT_OK)
    };
    let approval = decision.approval();
    // 상시 승인과 아직 쓰지 않은 승인은 답한 뒤에도 거둔다
    let revoke = drop
        && decision.status == DecisionStatus::Answered
        && approval
            .as_ref()
            .is_some_and(|a| a.days.is_some() || a.used_at.is_none())
        && decision.answer.as_deref() == Some(YES);
    if decision.status != DecisionStatus::Open && !revoke {
        return already(decision);
    }
    if approval.is_some() && !drop {
        // 카드에서 고른 label은 `(추천)`이 붙어 있을 수 있다
        text = text.trim().trim_end_matches("(추천)").trim().to_string();
        if text != YES && text != NO {
            return Err(refused("DC-05", "answer", &[&id, &text]));
        }
    }
    let mut verified = false;
    if !drop {
        if let Some(fixed) = decision.sha.as_ref().filter(|_| approval.is_none())
            && given.as_ref() != Some(fixed)
        {
            return Err(refused("DC-01", "", &[&id, fixed.as_str()]));
        }
        if expired(decision, now) {
            return Err(refused("DC-02", "", &[&id]));
        }
        let who = by.as_deref().unwrap_or("");
        if !decision.allow.is_empty() && !decision.allow.iter().any(|a| a == who) {
            return Err(refused(
                "DC-03",
                "",
                &[&id, who, &decision.allow.join(", ")],
            ));
        }
        // 질문 카드로 물은 결정(T-16이 `card`를 적는다)은 카드의 답이 사람 턴으로 잡히지 않아도 받는다.
        // SHA를 고정한 결정(리뷰 면제)은 카드를 띄웠다는 것만으로 받지 않는다(R1-5)
        // 배포·공개·삭제의 승인도 같다. 거절은 사람의 답인지 보지 않는다
        let card = decision.sha.is_none()
            && approval.is_none()
            && decision.extra.get("card") == Some(&json!(true));
        // 배정을 받은 세션에 온 답은 턴으로 적히지 않는다(P-02·T-11은 lead만): 답할 창을 알려 준다
        let bound = ctx.caller().is_ok_and(|c| c.actor.dispatch.is_some());
        match human_turn(ctx, &state, decision)? {
            Some(true) => verified = true,
            _ if approval.is_some() && text == NO => {}
            Some(false) if bound && !card => {
                let case = match decision.sha.is_some() && approval.is_none() {
                    true => "bound_sha",
                    false => "bound",
                };
                return Err(refused("DC-04", case, &[&id]));
            }
            found if approval.is_some() => {
                let case = if found.is_none() { "approval_blind" } else { "approval" };
                return Err(refused("DC-04", case, &[&id]));
            }
            // `--via bot`도 예외가 아니다: 봇은 사람의 답을 옮기는 통로이지 답하는 쪽이 아니다
            Some(false) if !card => {
                let relay = ctx.config()?.relay.join(", ");
                let case = if decision.sha.is_some() { "sha" } else { "" };
                return Err(refused("DC-04", case, &[&id, &relay]));
            }
            Some(false) => {}
            None => ctx.note(
                "사람 턴 기록이 없어(hook이 돌지 않는 환경) 사람의 답인지 확인하지 못했습니다. 기록에 `human_turn: false`로 남깁니다.",
            ),
        }
    }
    // 잠금 안에서 다시 본다: 그 사이 다른 쪽이 먼저 닫았으면 덮어쓰지 않는다
    let closed = ctx.update_state(None, |state| {
        let decision = state.decisions.iter_mut().find(|d| d.id.as_str() == id)?;
        if decision.status == DecisionStatus::Open || revoke {
            decision.closed_at = Some(now);
            if drop {
                decision.status = DecisionStatus::Dropped;
                decision.drop_reason = Some(text.clone());
            } else {
                decision.status = DecisionStatus::Answered;
                decision.answer = Some(text.clone());
                decision.decided_by = by.clone();
                decision.via = Some(via.unwrap_or(Origin::User));
                decision.extra.insert("human_turn".into(), verified.into());
                if let Some(approval) = &approval {
                    let days = approval.days.map(|d| i64::from(d) * TTL);
                    decision.expires_at = Some(now + days.unwrap_or(TTL));
                }
            }
            return None;
        }
        Some(decision.clone())
    })?;
    if let Some(decision) = closed {
        return already(&decision);
    }
    let status = if drop { "dropped" } else { "answered" };
    ctx.print(
        &format!("결정 {id}를 닫았습니다({status}): {text}"),
        json!({ "id": id, "status": status, "answer": (!drop).then_some(&text) }),
    );
    Ok(EXIT_OK)
}

fn list(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let mut only_open = false;
    while let Some(arg) = args.next()? {
        match arg {
            Long("open") => only_open = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let now = fullops_store::now();
    let state = load_state(ctx)?;
    let choices = if only_open { Vec::new() } else { state.choices };
    let decisions: Vec<Decision> = state
        .decisions
        .into_iter()
        .filter(|d| !only_open || d.status == DecisionStatus::Open)
        .collect();
    let lines: Vec<String> = decisions
        .iter()
        .map(|d| {
            let mut line = format!("{} [{}] {}", d.id, d.status, d.question);
            if let Some(key) = &d.key {
                line.push_str(&format!(" (과제 {key})"));
            }
            if !d.options.is_empty() {
                line.push_str(&format!(" 선택지: {}", d.options.join("/")));
            }
            if d.status == DecisionStatus::Open && expired(d, now) {
                line.push_str(" 만료됨: 다시 묻는다");
            }
            if let Some(answer) = &d.answer {
                line.push_str(&format!(" 답: {answer}"));
            }
            line
        })
        .chain(
            choices
                .iter()
                .map(|c| format!("[에이전트가 정함] {} {}", c.key, chosen(c))),
        )
        .collect();
    let human = if lines.is_empty() {
        "결정이 없습니다.".to_string()
    } else {
        lines.join("\n")
    };
    ctx.print(
        &human,
        json!({ "decisions": decisions, "choices": choices }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::highest_decision;

    #[test]
    fn highest_decision_reads_only_standalone_ids() {
        assert_eq!(highest_decision("결정 D059, (D160)과 D0007.\n"), 160);
        // 커밋 해시, 자릿수가 다른 것, 낱말에 붙은 것은 결정 번호가 아니다
        let not_ids = "d904655 D904655 ABD123 D12 D160a D99999";
        assert_eq!(highest_decision(not_ids), 0);
        assert_eq!(highest_decision(""), 0);
    }
}
