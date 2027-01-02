//! 게이트 밖에서 들어간 병합과 밖에서 한 리뷰의 기록(설계 8.8절). 기록일 뿐이다: 리뷰·lint 판정을 대신하지 않는다.

use super::*;
use fullops_core::model::ReviewNote;

/// 병합을 기다리는 그 과제의 성공 보고인가.
fn open(c: &Completion, key: &TaskKey) -> bool {
    c.key.as_ref() == Some(key) && c.outcome == WorkOutcome::Succeeded && c.landed_at.is_none()
}

/// 그 과제가 `sha`로 기본 브랜치에 들어갔다고 적고 완료 기록 한 줄을 남긴다. 완료 보고가 있으면 닫고(`only`가 있으면 그것만), 없으면 만든다.
/// 보고한 커밋이 다르면 `reported`에 남긴다. 도는 배정이나 남은 보고가 있으면 줄은 그것이 끝난 뒤에 남는다(`false`).
pub(in crate::cmd) fn record(
    ctx: &Ctx,
    key: &TaskKey,
    sha: &Sha,
    only: Option<&MessageId>,
) -> Result<bool, CliError> {
    let repo = ctx.repo()?;
    let role = fullops_store::read_route(repo, key)
        .yes()
        .flatten()
        .and_then(|r| r.role);
    let id = MessageId::new(format!("land_{}", sha.short(12)))
        .map_err(|e| CliError::Internal(e.to_string()))?;
    let now = fullops_store::now();
    let spent = super::super::spent::collect(&load_state(ctx)?, std::slice::from_ref(key));
    ctx.update_state(None, |state| {
        let mut ids: Vec<MessageId> = state
            .completions
            .iter()
            .filter(|c| open(c, key) && only.is_none_or(|id| &c.id == id))
            .map(|c| c.id.clone())
            .collect();
        if ids.is_empty() {
            state.completions.push(Completion {
                id: id.clone(),
                dispatch: None,
                key: Some(key.clone()),
                role,
                branch: None,
                sha: None,
                sha_source: None,
                direct: false,
                outcome: WorkOutcome::Succeeded,
                received_at: now,
                hold: None,
                released_hold: None,
                landed_at: None,
                drift: None,
                extra: Default::default(),
            });
            ids.push(id.clone());
        }
        for c in state.completions.iter_mut().filter(|c| ids.contains(&c.id)) {
            if let Some(was) = c.sha.replace(sha.clone()).filter(|was| was != sha) {
                c.extra.insert("reported_sha".into(), json!(was));
            }
            c.sha_source = Some(ShaSource::Manual);
            c.extra.insert("outside".into(), json!(true));
        }
        for id in &ids {
            mark_landed(state, id, None, now);
        }
        archive_done(repo, state, &spent).0.contains(key)
    })
}

/// `fullops completion land <KEY> --sha <SHA>`: PR·squash·하위 에이전트로 들어가 완료 보고와 이어지지 않는 병합을 적는다.
/// 다른 과제의 커밋으로 보고를 닫지 않게, 키는 낱말로 찾고 보고한 커밋이 담겨 있지 않으면 사유를 받는다.
pub(super) fn land(
    ctx: &Ctx,
    key: &str,
    sha: &str,
    reason: &str,
    id: Option<&str>,
) -> Result<u8, CliError> {
    let key = task_key(Some(key.into()))?;
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    if !by_lead(ctx)? {
        return Err(refused("HD-02", "lead", &[]));
    }
    let git = GitCli::cli(repo.root.clone());
    let sha = commit(&git, sha).ok_or_else(|| refused("HD-02", "sha", &[sha]))?;
    fetch(ctx, &git, config)?;
    if known(landing(&git, config, &sha), "통합 위치")? != Landing::Landed {
        return Err(refused(
            "HD-02",
            "not_landed",
            &[sha.short(12), &config.base],
        ));
    }
    let argv = ["log", "-1", "--format=%B", sha.as_str()];
    let message = super::super::merge::git_in(&repo.root, &argv, Duration::from_secs(30));
    if reason.trim().is_empty() && !super::super::rsi::names(&message.stdout_text(), key.as_str()) {
        return Err(refused("HD-02", "no_key", &[sha.short(12), key.as_str()]));
    }
    let lines = known(fullops_store::read_archive(repo), "완료 기록")?;
    let same = |l: &ArchiveLine| matches!(l, ArchiveLine::Task(t) if t.key == key && t.sha.as_ref() == Some(&sha));
    if lines.iter().any(same) {
        ctx.print(
            &format!("{key} {}: 이미 적혀 있습니다.", sha.short(12)),
            json!({ "key": key, "sha": sha, "archived": true }),
        );
        return Ok(EXIT_OK);
    }
    let state = load_state(ctx)?;
    let mut waiting: Vec<&Completion> =
        state.completions.iter().filter(|c| open(c, &key)).collect();
    if let Some(id) = id {
        waiting.retain(|c| c.id.as_str() == id);
        if waiting.is_empty() {
            return Err(refused("HD-02", "unknown", &[id]));
        }
    }
    if waiting.len() > 1 {
        let ids: Vec<&str> = waiting.iter().map(|c| c.id.as_str()).collect();
        return Err(refused("HD-02", "many", &[key.as_str(), &ids.join(", ")]));
    }
    let one = waiting.first();
    if let Some(was) = one.and_then(|c| c.sha.as_ref())
        && reason.trim().is_empty()
        && git.is_ancestor(was.as_str(), sha.as_str()) != Known::Yes(true)
    {
        let args = [sha.short(12), key.as_str(), was.short(12)];
        return Err(refused("HD-02", "differs", &args));
    }
    let archived = record(ctx, &key, &sha, one.map(|c| &c.id))?;
    let when = match archived {
        true => "완료 기록에 한 줄을 남겼습니다",
        false => "도는 배정과 남은 완료 보고가 끝나면 완료 기록에 남습니다",
    };
    ctx.print(
        &format!(
            "{key} {}: {when}. `fullops merge`를 거치지 않아 리뷰와 lint는 판정하지 않았습니다.",
            sha.short(12)
        ),
        json!({ "key": key, "sha": sha, "archived": archived }),
    );
    Ok(EXIT_OK)
}

/// `fullops review note`: 하위 에이전트나 PR에서 한 리뷰를 적는다. 병합 판정(M-04)은 이 기록을 보지 않는다.
pub(in crate::cmd) fn note_review(
    ctx: &Ctx,
    key: &TaskKey,
    note: ReviewNote,
) -> Result<(), CliError> {
    ctx.update_state(None, |state| {
        let task = state.tasks.entry(key.clone()).or_default();
        let mut notes: Vec<ReviewNote> = reviews(task);
        notes.push(note);
        task.extra.insert("reviews".into(), json!(notes));
    })
}

pub(super) fn reviews(task: &fullops_core::model::TaskCounters) -> Vec<ReviewNote> {
    let notes = task.extra.get("reviews").cloned();
    notes
        .and_then(|n| serde_json::from_value(n).ok())
        .unwrap_or_default()
}
