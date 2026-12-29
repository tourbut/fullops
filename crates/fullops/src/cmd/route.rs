//! `fullops route`: 분류와 tuple 기록(설계 8.3절). 분류는 lead가 `--class`·`--role`로 준다. 안 주면 폴백으로 적고 다음에 칠 명령을 알린다.

use super::dispatch::{usage, value};
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::explore;
use fullops_core::flow::refusal;
use fullops_core::layout;
use fullops_core::model::{
    DecidedBy, Known, Origin, RoleId, RoleKind, Route, RouteClass, RouteTuple, Routing, SessionId,
    TaskKey, TurnKind, path_text, same_path, sha256_hex,
};
use fullops_store::Repo;
use lexopt::prelude::*;
use std::collections::BTreeMap;
use std::path::Path;

const MAX_REQUEST_CHARS: usize = 4000;

/// 준 경로를 레포 상대 경로(슬래시 표기)로 바꾼다. 상대 경로는 레포 루트 기준이다. 레포 밖이면 `Err(슬래시 표기)`다.
fn repo_path(repo: &Repo, raw: &str) -> Result<String, String> {
    let text = path_text(Path::new(raw));
    let root = path_text(&repo.root);
    let rel = match Path::new(raw).is_absolute() {
        true => match text.get(..root.len()).zip(text.get(root.len()..)) {
            Some((head, rest)) if same_path(head, &root) && rest.starts_with('/') => rest,
            _ => return Err(text.clone()),
        },
        false => text.as_str(),
    };
    let mut parts: Vec<&str> = Vec::new();
    for piece in rel.split('/') {
        match piece {
            "" | "." => {}
            ".." if parts.pop().is_none() => return Err(text.clone()),
            ".." => {}
            other => parts.push(other),
        }
    }
    match parts.is_empty() {
        true => Err(text.clone()),
        false => Ok(parts.join("/")),
    }
}

/// 작업 트리의 경로 규칙(설계 8.14절 표). 걸리면 사유다: `sensitive path`·`symlink`·`not a file`.
fn path_refusal(repo: &Repo, rel: &str) -> Option<&'static str> {
    if !explore::sendable_path(rel) {
        return Some("sensitive path");
    }
    let mut at = repo.root.clone();
    for piece in rel.split('/') {
        at.push(piece);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Some("symlink"),
            Ok(_) => {}
            Err(_) => return Some("not a file"),
        }
    }
    if !at.is_file() {
        return Some("not a file");
    }
    // 준 이름이 별칭(8.3 짧은 이름, 끝의 점·공백, 다른 대소문자)이면 같은 파일이 다른 이름으로 열린다. 실제 이름으로 한 번 더 본다
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    let inside = real(&at)
        .zip(real(&repo.root))
        .and_then(|(file, root)| file.strip_prefix(root).ok().map(path_text));
    match inside {
        Some(rel) if explore::sendable_path(&rel) => None,
        _ => Some("sensitive path"),
    }
}

/// T-10의 차수 접미사(`-FIX`·`-RECHECK`·`-RETEST`·`-LOWS`·`-R<숫자>`, 뒤에 `-<숫자>` 허용)를 뗀 키.
fn rework_base(key: &str) -> Option<&str> {
    let upper = key.to_ascii_uppercase();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    upper.match_indices('-').find_map(|(at, _)| {
        let rest = upper.get(at + 1..)?;
        let (word, tail) = rest.split_once('-').unwrap_or((rest, ""));
        let suffix = matches!(word, "FIX" | "RECHECK" | "RETEST" | "LOWS")
            || word.strip_prefix('R').is_some_and(digits);
        (suffix && at > 0 && (tail.is_empty() || digits(tail))).then(|| key.get(..at))?
    })
}

fn show(ctx: &Ctx, route: &Route, note: &str) {
    let tuples: Vec<String> = route
        .tuples
        .iter()
        .map(|(slot, t)| format!("{slot}={}/{}/{}", t.agent, t.model, t.effort))
        .collect();
    let human = format!(
        "{note}{}: {} → {} ({}){}{}",
        route.key,
        route.class,
        route.role.as_ref().map_or("미정", RoleId::as_str),
        route.decided_by,
        if route.deliverables.is_empty() {
            String::new()
        } else {
            format!(" 산출물 {}", route.deliverables.join(","))
        },
        if tuples.is_empty() {
            String::new()
        } else {
            format!(" tuple {}", tuples.join(" "))
        },
    );
    ctx.print(&human, serde_json::to_value(route).unwrap_or_default());
}

/// 이 세션이 마지막으로 부탁받은 시각: 사람의 입력(봇이 들여온 과제면 Orca 메시지도).
fn asked_at(repo: &Repo, sid: &SessionId, origin: Origin) -> Option<i64> {
    let asks = |kind: &TurnKind| match kind {
        TurnKind::Human | TurnKind::HumanRelay => true,
        TurnKind::OrcaMessage => origin == Origin::Bot,
        _ => false,
    };
    let turns = fullops_store::read_turns(repo).yes()?;
    let ours = turns.iter().filter(|t| &t.sid == sid && asks(&t.kind));
    ours.map(|t| t.at).max()
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut key, mut request, mut request_file, mut class, mut role) =
        (None, None, None, None, None);
    let (mut reason, mut agent, mut model, mut effort, mut why) = (None, None, None, None, None);
    let (mut origin, mut deliverables) = (Origin::User, Vec::new());
    let (mut force, mut distinct, mut tuple_only) = (false, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Value(v) if key.is_none() => key = Some(v.string()?),
            Long("request") => request = Some(value(&mut args)?),
            Long("request-file") => request_file = Some(value(&mut args)?),
            Long("class") => {
                let word = value(&mut args)?;
                class = Some(
                    RouteClass::parse(&word)
                        .filter(|c| *c != RouteClass::Untracked)
                        .ok_or_else(|| {
                            usage(format!(
                                "모르는 분류다: {word}. direct|design|product|unresolved"
                            ))
                        })?,
                );
            }
            Long("role") => role = Some(value(&mut args)?),
            Long("reason") => reason = Some(value(&mut args)?),
            Long("agent") => agent = Some(value(&mut args)?),
            Long("model") => model = Some(value(&mut args)?),
            Long("effort") => effort = Some(value(&mut args)?),
            Long("why") => why = Some(value(&mut args)?),
            Long("origin") => {
                let word = value(&mut args)?;
                origin = Origin::parse(&word)
                    .ok_or_else(|| usage(format!("모르는 origin이다: {word}. user|bot")))?;
            }
            Long("deliverable") => deliverables.push(value(&mut args)?),
            Long("force") => force = true,
            Long("distinct") => distinct = true,
            Long("tuple-only") => tuple_only = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let raw_key = key.ok_or_else(|| {
        usage("사용법: fullops route <KEY> (--request-file <경로> | --request \"<글>\") …")
    })?;
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let caller = ctx.caller()?;
    let refuse = |rule: &'static str, args: &[&str], escape: &str| {
        Err(CliError::Refused(vec![refusal(rule, args, escape, 2)]))
    };
    if !caller.actor.is_lead() && !super::rsi::stand_in(ctx, Some(raw_key.as_str()), "route")? {
        let escape = match caller.actor.dispatch {
            Some(_) => fullops_core::messages::flow::BOUND,
            None => "lead 세션에서 실행한다",
        };
        return refuse("RT-01", &[], escape);
    }
    let Ok(key) = TaskKey::new(raw_key.as_str()) else {
        return refuse(
            "RT-02",
            &["syntax", &raw_key],
            "영문자·숫자로 시작하고 `.`·`_`·`-`만 쓰는 64자 이하의 키를 준다",
        );
    };
    let tuple = match (agent, model, effort) {
        (Some(agent), Some(model), Some(effort)) => Some(RouteTuple {
            agent,
            model,
            effort,
            why: why.unwrap_or_default(),
        }),
        (None, None, None) if !tuple_only => None,
        _ => {
            return refuse(
                "RT-05",
                &[],
                "`--agent <CLI> --model <모델> --effort <effort>`",
            );
        }
    };
    // RT-06: 후보 목록 밖의 tuple은 `--why`가 있어야 기록한다. tuple을 실제로 기록하는 자리에서만 본다
    let off_list = |slot: &str| -> Option<CliError> {
        let t = tuple.as_ref().filter(|t| t.why.trim().is_empty())?;
        let list = config.off_list(slot, &t.tuple())?;
        Some(CliError::Refused(vec![refusal(
            "RT-06",
            &[slot, &format!("{}/{}/{}", t.agent, t.model, t.effort)],
            &format!(
                "후보에서 고른다({}). 사용자가 정한 조합이면 `--why \"<근거>\"`",
                fullops_core::model::candidates_text(list)
            ),
            2,
        )]))
    };
    // 읽지 못한 기록을 '없음'으로 보면 tuple·이력을 잃고 덮어쓴다
    let Known::Yes(existing) = fullops_store::read_route(repo, &key) else {
        return Err(usage(format!(
            "`{}`을 읽을 수 없다. JSON을 고치거나 다른 이름으로 옮긴 뒤 다시 분류한다.",
            layout::route(&key)
        )));
    };
    super::rsi::land_waiting(ctx, key.as_str());
    let blank = |class, role: Option<RoleId>, decided_by| Route {
        v: 1,
        key: key.clone(),
        class,
        role,
        deliverables: Vec::new(),
        origin,
        decided_by,
        reason: String::new(),
        request_file: None,
        request_sha256: None,
        probabilities: BTreeMap::new(),
        thresholds: BTreeMap::new(),
        tuples: BTreeMap::new(),
        created_at: fullops_store::now(),
        asked_at: caller
            .sid
            .as_ref()
            .and_then(|sid| asked_at(repo, sid, origin)),
        history: Vec::new(),
    };

    if tuple_only {
        // 호출 없이 tuple만 쓴다. 기록이 없으면 untracked로 만든다
        let slot =
            role.ok_or_else(|| usage("`--tuple-only`에는 `--role <역할|reviewer>`가 필요하다."))?;
        if let Some(refused) = off_list(&slot) {
            return Err(refused);
        }
        let mut route =
            existing.unwrap_or_else(|| blank(RouteClass::Untracked, None, DecidedBy::Manual));
        if let Some(tuple) = tuple {
            route.tuples.insert(slot, tuple);
        }
        fullops_store::write_route(repo, &route)?;
        show(ctx, &route, "tuple 기록 ");
        return Ok(EXIT_OK);
    }

    if let (false, Some(base)) = (distinct, rework_base(key.as_str()))
        && let Ok(base) = TaskKey::new(base)
        && repo.route_path(&base).is_file()
    {
        // 수정은 lead가 연 구현 역할의 다음 차수다: 그 키를 보고한 구현 역할(tester·설계 역할이 아니다), 없으면 구현 역할인 route 역할
        let state = fullops_store::read_state(repo).yes().unwrap_or_default();
        let base_route = fullops_store::read_route(repo, &base).yes().flatten();
        let implementer = |role: &&RoleId| {
            config
                .roles
                .get(*role)
                .is_some_and(|r| r.kind == RoleKind::Worker)
        };
        let role = state
            .completions
            .iter()
            .filter(|c| c.key.as_ref() == Some(&base))
            .filter_map(|c| {
                c.role
                    .as_ref()
                    .filter(implementer)
                    .map(|r| (c.received_at, r))
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, r)| r)
            // route 역할로 내려갈 때는 설계 역할만 뺀다(tester로 분류된 direct 과제는 그 역할이 고친다)
            .or(base_route
                .as_ref()
                .and_then(|r| r.role.as_ref())
                .filter(|role| {
                    config
                        .roles
                        .get(*role)
                        .is_some_and(|r| r.kind != RoleKind::Design)
                }));
        let mut fix =
            fullops_core::messages::flow::fix_round(base.as_str(), role.map(|r| r.as_str()), None);
        let brief = super::task::pending_brief(config, &state, &base);
        // 리뷰가 반려한 설계 역할의 보고는 병합할 수 없다: 그 설계 역할에 다시 맡긴다
        let rejected = brief.filter(|c| {
            c.sha
                .as_ref()
                .is_some_and(|sha| super::review::rejected(repo, &base, sha))
        });
        if let Some(brief) = rejected {
            let class = super::review::design_class(repo, config, &base, brief.role.as_ref());
            fix = fullops_core::messages::flow::fix_round(
                base.as_str(),
                brief.role.as_ref().map(|r| r.as_str()),
                class.as_deref(),
            );
        } else if let Some(brief) = brief {
            // 설계 역할의 지시서 보고가 병합 전이면 그것을 먼저 병합한다(reopen이 이전 차수 기록을 가져오기 전에)
            fix = format!(
                "먼저 설계 역할의 지시서 보고를 병합(`fullops merge {base} --completion {}`)한 뒤 수정 배정({fix})",
                brief.id
            );
        }
        // 요청이 바뀌어 설계 자체를 다시 써야 할 때만 설계 역할에 다시 맡긴다
        if let (None, Some(design), Some(r)) = (rejected, config.design_role(), &base_route)
            && matches!(r.class, RouteClass::Design | RouteClass::Product)
        {
            fix.push_str(&format!(
                ". 요청이 바뀌어 설계를 다시 써야 하면 `fullops route {base} --force --request \"<바뀐 요청>\" --class {} --role {design}` → `fullops dispatch {base} --role {design}`",
                r.class
            ));
        }
        return refuse(
            "RT-02",
            &["rework", key.as_str(), base.as_str()],
            &format!("{fix}. 정말 다른 과제면 `--distinct`"),
        );
    }
    // 요청 파일은 설계 역할에 넘어가고 커밋된다. 경로 규칙(설계 8.14절)을 거친 레포 안의 파일만 읽는다
    let request_file = match (&request, request_file) {
        (None, Some(file)) => {
            let refused = |why: &str| {
                usage(format!(
                    "요청 파일로 쓸 수 없다: {file} ({why}). 레포 안의 일반 파일을 주거나 `--request \"<글>\"`로 준다."
                ))
            };
            let rel = repo_path(repo, &file).map_err(|_| refused("outside repo"))?;
            match path_refusal(repo, &rel) {
                Some(why) => return Err(refused(why)),
                None => Some(rel),
            }
        }
        (_, file) => file,
    };
    let text = match (&request, &request_file) {
        (Some(text), _) => text.clone(),
        (None, Some(file)) => std::fs::read_to_string(repo.root.join(file))
            .map_err(|e| usage(format!("요청 파일을 읽지 못했다: {file}: {e}")))?,
        (None, None) => {
            return Err(usage(
                "`--request-file <경로>`나 `--request \"<글>\"`이 필요하다.",
            ));
        }
    };
    let chars = text.chars().count();
    if chars > MAX_REQUEST_CHARS {
        return refuse(
            "RT-03",
            &[&chars.to_string()],
            "요약한 요청으로 다시 실행한다",
        );
    }
    if let (Some(found), false) = (&existing, force) {
        show(ctx, found, "기존 기록 ");
        return Ok(EXIT_OK);
    }
    let role = role
        .map(|r| {
            RoleId::new(r.as_str())
                .ok()
                .filter(|id| config.roles.contains_key(id))
                .ok_or_else(|| usage(format!("등록된 역할이 아니다: {r}")))
        })
        .transpose()?;

    let (class, role, decided_by) = match class {
        Some(class) => {
            if class != RouteClass::Unresolved && role.is_none() {
                return refuse("RT-04", &["role"], "`--role <역할>`");
            }
            let role = role.filter(|_| class != RouteClass::Unresolved);
            (class, role, DecidedBy::Manual)
        }
        None => match config.design_role() {
            Some(design) if config.routing != Routing::Split => (
                RouteClass::Design,
                Some(design.clone()),
                DecidedBy::Fallback,
            ),
            _ => (RouteClass::Unresolved, None, DecidedBy::Fallback),
        },
    };
    if let (Some(old), Some(new), None) = (
        existing.as_ref().and_then(|r| r.role.as_ref()),
        &role,
        &reason,
    ) && old != new
        && decided_by == DecidedBy::Manual
    {
        return refuse(
            "RT-04",
            &["change", old.as_str(), new.as_str()],
            "`--reason \"<근거>\"`",
        );
    }

    let mut route = blank(class, role, decided_by);
    for id in deliverables {
        if !route.deliverables.contains(&id) {
            route.deliverables.push(id);
        }
    }
    route.reason = reason.unwrap_or_default();
    // `--request "<글>"`도 기록 옆에 남긴다: 인박스 없이 받는 설계 역할은 이 파일로 할 일을 안다(준비 커밋에 들어간다)
    route.request_file = match (&request, request_file) {
        (Some(text), _) if explore::sendable_text(text) => {
            let file = layout::request(&key);
            fullops_store::write_atomic(&repo.root.join(&file), text.as_bytes())?;
            Some(file)
        }
        // 비밀값 무늬가 있는 글은 커밋되는 자리에 쓰지 않는다. 워크트리들이 함께 보는 Git 공용 디렉터리에 둔다
        (Some(text), _) => {
            let path = repo.shared().join("requests").join(format!("{key}.md"));
            fullops_store::write_atomic(&path, text.as_bytes())?;
            ctx.note("요청 글에 비밀값 무늬가 있어 커밋되지 않는 자리에 남겼다. 설계 역할에는 그 경로가 간다.");
            Some(path_text(&path))
        }
        (None, file) => file,
    };
    route.request_sha256 = Some(sha256_hex(text.as_bytes()));
    // 재분류: tuple 기록은 잇고, 이전 객체는 history 끝에 넣는다
    if let Some(mut old) = existing {
        route.tuples = old.tuples.clone();
        route.asked_at = old.asked_at.or(route.asked_at);
        route.history = std::mem::take(&mut old.history);
        route.history.push(old);
    }
    if let Some(refused) = route.role.as_ref().and_then(|r| off_list(r.as_str())) {
        return Err(refused);
    }
    match (tuple, &route.role) {
        (Some(tuple), Some(role)) => {
            route.tuples.insert(role.to_string(), tuple);
        }
        (Some(_), None) => ctx.note("역할이 정해지지 않아 tuple을 기록하지 않았다. `fullops route <KEY> --tuple-only --role <역할> …`"),
        _ => {}
    }
    fullops_store::write_route(repo, &route)?;
    if let Some(sid) = &caller.sid {
        // 세션 파일이 없으면(hook이 돌지 않은 세션) 건너뛴다
        let _ = fullops_store::update_session(repo, sid, fullops_store::CLI_WAIT, |s| {
            s.add_routed(&key);
            s.routed_at.insert(key.clone(), fullops_store::now());
        });
    }
    show(ctx, &route, "분류 ");
    if decided_by == DecidedBy::Fallback {
        // 비밀값 무늬가 있어 레포 밖에 둔 요청 글은 `--request-file`로 다시 줄 수 없다
        let request = match &route.request_file {
            Some(file) if std::path::Path::new(file).is_relative() => {
                format!("--request-file {file}")
            }
            _ => "--request \"<글>\"".to_string(),
        };
        // 역할을 바꾸는 재분류에는 근거가 필요하다(RT-04)
        let reason = match route.role {
            Some(_) => " --reason \"<근거>\"",
            None => "",
        };
        ctx.note(&format!(
            "--class가 없어 폴백으로 적었다. 바로 맡길 과제면 다음을 실행한다: `fullops route {key} --force {request} --class direct --role <역할>{reason}`"
        ));
    }
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::rework_base;

    #[test]
    fn rework_suffix_follows_t10() {
        assert_eq!(rework_base("PAY-12-FIX"), Some("PAY-12"));
        assert_eq!(rework_base("PAY-12-r2"), Some("PAY-12"));
        assert_eq!(rework_base("PAY-12-RETEST-3"), Some("PAY-12"));
        assert_eq!(rework_base("PAY-12"), None);
        assert_eq!(rework_base("FIX-12"), None);
        assert_eq!(rework_base("PAY-FIXTURE"), None);
        assert_eq!(rework_base("PAY-R"), None);
    }
}
