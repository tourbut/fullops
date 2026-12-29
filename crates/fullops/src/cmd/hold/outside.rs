//! 게이트 밖에서 들어간 병합과 밖에서 한 리뷰의 기록(설계 8.8절). 기록일 뿐이다: 리뷰·lint 판정을 대신하지 않는다.

use super::*;
use fullops_core::model::ReviewNote;

/// 그 과제가 `sha`로 기본 브랜치에 들어갔다고 적고 완료 기록 한 줄을 남긴다. 완료 보고가 있으면 그것을 닫고, 없으면 만든다.
/// 도는 배정이 있으면 줄은 그 배정이 정산된 뒤에 남는다(`false`).
pub(in crate::cmd) fn record(ctx: &Ctx, key: &TaskKey, sha: &Sha) -> Result<bool, CliError> {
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
        let open = |c: &Completion| {
            c.key.as_ref() == Some(key)
                && c.outcome == WorkOutcome::Succeeded
                && c.landed_at.is_none()
        };
        let mut ids: Vec<MessageId> = state
            .completions
            .iter()
            .filter(|c| open(c))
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
            c.sha = Some(sha.clone());
            c.sha_source = Some(ShaSource::Manual);
            c.extra.insert("outside".into(), json!(true));
        }
        for id in &ids {
            mark_landed(state, id, None, now);
        }
        archive_done(repo, state, &spent).contains(key)
    })
}

/// `fullops completion land <KEY> --sha <SHA>`: PR·squash·하위 에이전트로 들어가 완료 보고와 이어지지 않는 병합을 적는다.
pub(super) fn land(ctx: &Ctx, key: &str, sha: &str, reason: &str) -> Result<u8, CliError> {
    let key = task_key(Some(key.into()))?;
    let (repo, config) = (ctx.repo()?, ctx.config()?);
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
    if reason.trim().is_empty() && !message.stdout_text().contains(key.as_str()) {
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
    let archived = record(ctx, &key, &sha)?;
    let when = match archived {
        true => "완료 기록에 한 줄을 남겼습니다",
        false => "도는 배정이 끝나면 완료 기록에 남습니다",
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
