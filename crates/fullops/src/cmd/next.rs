//! `fullops dispatch --next`: 미리 써 둔 다음 지시서를 쉬는 역할에 배정한다(설계 8.5절). `[integration] take_next`를 켠 레포에서만 돈다.
//! worker 세션은 자기에게 배정하지 못한다(D-04. Orca 보고는 Run을 맡은 lead에게 간다). 그래서 `merge`가 끝에 이것을 불러 lead의 턴 없이 잇는다.

use super::dispatch::usage;
use super::dispatch::{CliFacts, step_refusal};
use super::{brief, done};
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::flow;
use fullops_core::layout;
use fullops_core::model::{
    Config, DecisionStatus, Dialect, DispatchRequest, Known, Purpose, RoleId, Stage, State, TaskKey,
};
use fullops_core::rules::approval::Policy;
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use serde_json::json;
use std::collections::BTreeSet;

/// 찜이 남은 채 죽은 프로세스를 기다리는 시간(초).
const CLAIM_TTL: i64 = 600;

/// 사람이 봐야 하는 일(배포·공개·삭제·돈·고객 발송)을 뜻하는 낱말. 지시서에 하나라도 있으면 lead가 직접 배정한다.
/// 하지 말라는 문장도 걸린다: 잘못 넘기는 것보다 손으로 한 번 배정하는 쪽이 싸다.
const OUTWARD: [&str; 22] = [
    "배포",
    "릴리스",
    "운영",
    "공개",
    "게시",
    "발행",
    "삭제",
    "지우",
    "지운",
    "파기",
    "초기화",
    "결제",
    "환불",
    "발송",
    "force-push",
    "publish",
    "deploy",
    "gh release",
    "npm publish",
    "drop table",
    "truncate",
    "rm -rf",
];

/// 물건의 이름에 붙는 말(`배포용 이미지`). 이 말만으로는 배포하라는 뜻이 아니다.
const NAMING: &str = "배포용";

/// `NAMING`이 있는 글에서 그 물건을 바깥에 내보내거나 돌리라는 표시. 하나라도 있으면 전처럼 lead에게 넘긴다.
/// 넓게 잡는다: 잘못 걸리면 손으로 한 번 배정하면 되지만, 빠지면 배포 과제가 스스로 시작한다.
const MOVES: [&str; 52] = [
    "올리",
    "올린",
    "올릴",
    "올려",
    "올라",
    "푸시",
    "push",
    "업로드",
    "upload",
    "등록",
    "내보내",
    "내보낸",
    "보내",
    "보낸",
    "전송",
    "전달",
    "옮기",
    "옮긴",
    "옮겨",
    "띄우",
    "띄운",
    "띄워",
    "돌리",
    "돌린",
    "돌려",
    "실행",
    "기동",
    "재시작",
    "restart",
    "교체",
    "갈아",
    "반영",
    "적용하",
    "적용한",
    "적용해",
    "설치",
    "출시",
    "롤아웃",
    "rollout",
    "롤백",
    "서버",
    "클러스터",
    "레지스트리",
    "registry",
    "스테이징",
    "production",
    "고객",
    "docker run",
    "compose up",
    "kubectl",
    "ssh",
    "scp",
];

/// 지시서가 바깥에 닿는 일을 담았으면 걸린 낱말이나 명령.
fn outward(policy: &Policy, text: &str) -> Option<String> {
    let low = text.to_lowercase();
    let bare = low.replace(NAMING, " ");
    if let Some(word) = OUTWARD.iter().find(|w| bare.contains(**w)) {
        return Some(word.to_string());
    }
    if bare != low
        && let Some(word) = MOVES.iter().find(|w| bare.contains(**w))
    {
        return Some(format!("{NAMING} … {word}"));
    }
    // `[approval]`이 승인을 요구하는 명령도 같다
    let hit = |command: &&str| {
        let place = |dir: &str| dir.to_string();
        !policy
            .gated(command, Dialect::Bash, &place, &mut |_, _| None)
            .is_empty()
    };
    let commands = text.lines().flat_map(brief::commands);
    commands.into_iter().find(hit).map(str::to_string)
}

/// 이 과제를 스스로 받을 수 없는 까닭. 받을 수 있으면 `None`.
fn blocked(
    ctx: &Ctx,
    state: &State,
    archive: &BTreeSet<TaskKey>,
    key: &TaskKey,
    after: &[TaskKey],
    text: &str,
) -> Result<Option<String>, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let waits = |d: &&fullops_core::model::Decision| {
        d.status == DecisionStatus::Open
            && (d.key.as_ref() == Some(key) || d.blocks.iter().any(|b| b == key.as_str()))
    };
    if let Some(d) = state.decisions.iter().find(waits) {
        return Ok(Some(format!("사람 결정 {}이 열려 있다", d.id)));
    }
    let landed = |k: &&TaskKey| fullops_core::stage_of(k, state, archive, false) < Stage::Merged;
    if let Some(k) = after.iter().find(landed) {
        return Ok(Some(format!("앞 과제 {k}가 병합되지 않았다")));
    }
    let Some(policy) = crate::approval::certain(repo, config) else {
        return Ok(Some("승인 정책(`[approval]`)을 읽지 못했다".into()));
    };
    if let Some(word) = outward(&policy, text) {
        return Ok(Some(format!("`{word}`가 들어 있어 lead가 직접 배정한다")));
    }
    if !done::has_todo(text) {
        return Ok(Some("할 일이 비어 있다".into()));
    }
    let empty = brief::empty_boxes(text);
    if brief::boxes(text).is_none() || !empty.is_empty() {
        return Ok(Some(format!("완료 기준의 빈칸: {}", empty.join(", "))));
    }
    Ok(None)
}

/// 과제와 역할을 함께 찜한다. 같은 과제나 같은 역할을 다른 프로세스가 찜했거나 이미 일이 돌면 `false`다.
fn claim(state: &mut State, key: &TaskKey, role: &RoleId, now: i64) -> bool {
    let claims = state.extra.entry("next_claims".into());
    let claims = claims.or_insert_with(|| json!({}));
    let Some(claims) = claims.as_object_mut() else {
        return false;
    };
    claims.retain(|_, c| {
        c["at"]
            .as_i64()
            .is_some_and(|at| (now - at).abs() < CLAIM_TTL)
    });
    let taken = claims.contains_key(key.as_str())
        || claims.values().any(|c| c["role"] == role.as_str())
        || state
            .dispatches
            .iter()
            .any(|d| d.settled.is_none() && !d.is_sub() && (&d.key == key || &d.role == role));
    if !taken {
        claims.insert(key.to_string(), json!({ "role": role, "at": now }));
    }
    !taken
}

fn release(ctx: &Ctx, key: &TaskKey) -> Result<(), CliError> {
    ctx.update_state(None, |state| {
        let claims = state.extra.get_mut("next_claims");
        if let Some(claims) = claims.and_then(|c| c.as_object_mut()) {
            claims.remove(key.as_str());
        }
    })
}

/// 준비한 지시서를 인박스로 옮겨 커밋한다. 기준 커밋은 `base`의 지금 끝으로 바꾼다. 커밋하지 못하면 되돌린다.
pub(super) fn promote(ctx: &Ctx, key: &TaskKey, role: &RoleId, base: &str) -> Result<(), CliError> {
    let repo = ctx.repo()?;
    let _base = super::merge::base_lock(ctx)?;
    let git = GitCli::cli(repo.root.clone());
    let (from, to) = (layout::next_brief(key, role), layout::inbox(role));
    let (old, new) = (repo.root.join(&from), repo.root.join(&to));
    let text = std::fs::read_to_string(&old)?;
    let Known::Yes(tip) = git.rev_parse(&format!("{base}^{{commit}}")) else {
        return Err(CliError::External(format!("기준 `{base}`를 읽지 못했다.")));
    };
    // 첫 `base:` 줄은 front matter의 것이다
    let mut changed = false;
    let lines = text.split_inclusive('\n').map(|line| {
        let first = !changed && line.starts_with("base:");
        changed |= first;
        match first {
            true => format!("base: {tip}\n"),
            false => line.to_string(),
        }
    });
    let moved: String = lines.collect();
    if new.exists() {
        return Err(step_refusal(
            "next",
            format!("`{to}`가 이미 있다."),
            "그 과제가 끝난 뒤 다시 실행한다",
        ));
    }
    fullops_store::write_atomic(&new, moved.as_bytes())?;
    std::fs::remove_file(&old)?;
    let message = format!("fullops: 다음 일 {key} ({role})");
    if let Err(e) = git.commit_only(&[from, to], &message) {
        fullops_store::write_atomic(&old, text.as_bytes())?;
        let _ = std::fs::remove_file(&new);
        return Err(e.into());
    }
    Ok(())
}

/// `fullops dispatch --next`.
pub(super) fn run(ctx: &Ctx, only: Option<&RoleId>) -> Result<u8, CliError> {
    Ok(take(ctx, only)?.0.unwrap_or(EXIT_OK))
}

/// 받을 수 있는 첫 과제를 배정한다. `only`가 있으면 그 역할의 것만 본다. 받을 것이 없으면 `None`이다. 그 앞에서 건너뛴 과제와 까닭을 함께 돌려준다.
pub(super) fn take(
    ctx: &Ctx,
    only: Option<&RoleId>,
) -> Result<(Option<u8>, Vec<String>), CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    if !config.take_next {
        return Err(usage(
            "`--next`는 꺼져 있다. 쓰려면 `fullops.toml`에 `[integration] take_next = true`를 커밋한다.",
        ));
    }
    let caller = ctx.caller()?;
    if !caller.actor.is_lead() {
        return Err(CliError::Refused(vec![flow::refusal(
            "D-04",
            &[""],
            "lead 세션에서 실행한다",
            2,
        )]));
    }
    let git = GitCli::cli(repo.root.clone());
    super::hold::settle_merged(ctx, &git, &[])?;
    let state = super::hold::load_state(ctx)?;
    // 읽지 못한 기록을 '없음'으로 보면 받으면 안 되는 과제를 받을 수 있다
    let (Known::Yes(plan), Known::Yes(archive)) = (
        fullops_store::read_plan(repo, crate::assets::PLANS_MD),
        fullops_store::archive_keys(repo),
    ) else {
        return Err(CliError::Internal(
            "`PLANS.md`나 과제 기록을 읽지 못해 다음 일을 고르지 않았다.".into(),
        ));
    };
    let own = |role: &RoleId| {
        config.mode == fullops_core::model::Mode::Dev && config.primary_role.as_ref() == Some(role)
    };
    let mut skipped = Vec::new();
    for key in fullops_core::ready(&plan, &state, &archive, &|role| {
        repo.inbox_path(role).exists()
    }) {
        let Some(row) = plan.rows.iter().find(|row| row.key == key) else {
            continue;
        };
        for role in config.roles.keys() {
            let file = layout::next_brief(&key, role);
            let Some(text) = fullops_store::read_text(&repo.root.join(&file))
                .yes()
                .flatten()
            else {
                continue;
            };
            let other = row.role.as_ref().is_some_and(|r| r != role) || own(role);
            if other || only.is_some_and(|only| only != role) || repo.inbox_path(role).exists() {
                continue;
            }
            // 커밋은 다 썼다는 표시다. 쓰는 중인 지시서를 보내지 않는다
            if git.status(Some(&file)).yes().is_none_or(|e| !e.is_empty()) {
                skipped.push(format!("{key}: `{file}`이 커밋되지 않았다"));
                continue;
            }
            let whole = format!("{}\n{text}", row.goal);
            if let Some(why) = blocked(ctx, &state, &archive, &key, &row.after, &whole)? {
                skipped.push(format!("{key}: {why}"));
                continue;
            }
            // 인박스가 아직 없는 것(D-02)만 빼고 보통 배정과 같은 검사를 먼저 한다
            let request = DispatchRequest {
                key: key.clone(),
                role: Some(role.clone()),
                purpose: Purpose::Build,
                run: None,
                terminal: None,
                tuple: None,
                why: None,
                sha: None,
                reason: None,
                brief: None,
                sub: false,
            };
            let mut refused = flow::check_dispatch(&request, &mut CliFacts::new(ctx, &caller)?);
            refused.retain(|r| r.rule != "D-02");
            if !refused.is_empty() {
                let rules: Vec<String> = refused
                    .iter()
                    .map(|r| format!("{} {}", r.rule, r.reason))
                    .collect();
                skipped.push(format!("{key}: {}", rules.join(" / ")));
                continue;
            }
            let now = fullops_store::now();
            if !ctx.update_state(None, |state| claim(state, &key, role, now))? {
                skipped.push(format!("{key}: 다른 곳에서 이미 받았다"));
                continue;
            }
            let args = [key.as_str(), "--role", role.as_str()];
            let base = format!("refs/heads/{}", config.base);
            let out = promote(ctx, &key, role, &base)
                .and_then(|()| super::dispatch::run(ctx, lexopt::Parser::from_args(args)));
            release(ctx, &key)?;
            return out.map(|exit| (Some(exit), skipped));
        }
    }
    let why = match skipped.is_empty() {
        true => String::new(),
        false => format!(" 건너뛴 것: {}", skipped.join("; ")),
    };
    ctx.print(
        &format!("받을 다음 일이 없다.{why}"),
        json!({ "key": null, "skipped": skipped }),
    );
    Ok((None, skipped))
}

/// `task new`가 바쁜 역할의 새 과제를 준비해 둘 자리. 꺼져 있거나 같은 과제의 인박스면 `None`이다.
pub(super) fn prepare(
    config: &Config,
    repo: &Repo,
    key: &TaskKey,
    role: &RoleId,
) -> Option<String> {
    let inbox = fullops_store::read_inbox(repo, role).yes().flatten()?;
    let file = layout::next_brief(key, role);
    let free = config.take_next && inbox.key != *key && !repo.root.join(&file).exists();
    free.then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_not_an_order_to_deploy() {
        let stops = |line: &str| {
            let brief = crate::assets::HANDOVER_TEMPLATE.replace("구체적 작업", line);
            outward(&Policy::default(), &brief).is_some()
        };
        for name in [
            "`Dockerfile`을 고친다",
            "배포용 이미지 이름을 `app:2`로 바꾼다",
            "배포용 이미지는 `ghcr.io/acme/app`이다. 크기를 줄인다",
        ] {
            assert!(!stops(name), "{name}");
        }
        for order in [
            "새 판을 배포한다",
            "배포용 이미지를 만들어 배포한다",
            "배포용 이미지를 올린다",
            "배포용 이미지를 만든다. 다 되면 서버에서 바꿔 끼운다",
            "배포용 이미지를 `docker push app:2`로 넘긴다",
            "배포용 스크립트를 실행한다",
            "배포용 이미지를 고객 장비에 설치한다",
            "배포용 이미지를 운영에 넣는다",
            "배포용 이미지를 공개한다",
            "옛 배포용 이미지를 삭제한다",
            // 하지 말라는 문장도 전처럼 넘긴다
            "배포용 이미지만 만들고 배포는 하지 않는다",
        ] {
            assert!(stops(order), "{order}");
        }
    }

    #[test]
    fn one_task_and_one_role_are_claimed_once() {
        let mut state = State::default();
        let key = |k: &str| TaskKey::new(k).unwrap();
        let role = |r: &str| RoleId::new(r).unwrap();
        assert!(claim(&mut state, &key("A-1"), &role("dev"), 1000));
        assert!(!claim(&mut state, &key("A-1"), &role("web"), 1001));
        assert!(!claim(&mut state, &key("A-2"), &role("dev"), 1001));
        assert!(claim(&mut state, &key("A-2"), &role("web"), 1001));
        // 죽은 프로세스의 찜은 시간이 지나면 풀린다
        assert!(claim(
            &mut state,
            &key("A-1"),
            &role("dev"),
            1000 + CLAIM_TTL
        ));
    }
}
