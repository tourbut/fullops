//! 배정할 워크트리의 준비: 기록 커밋, 기준 병합, 미보고 커밋 확인. `cmd/dispatch.rs`에서 옮겼다.

use super::*;

/// 인박스의 차수가 역할 브랜치에서 완료 기록(`tasks/<KEY>/<역할>.r<N>.md`)이 됐는가(D-02, `leftover`, reopen의 H-03).
pub(in crate::cmd) fn round_logged(git: &GitCli, branch: &str, inbox: &Inbox) -> bool {
    let log = layout::handover_log(&inbox.key, &inbox.role, inbox.round);
    git.rev_parse(&format!("refs/heads/{branch}:{log}"))
        .yes()
        .is_some()
}

/// 3단계 기록 게시(설계 8.5절): lead의 커밋을 로컬 기본 브랜치에 올린다. 원격 push는 하지 않는다. 이미 된 일은 건너뛴다.
/// `coming`은 준비 커밋이 곧 생긴다는 뜻이다(미리 맞추기): 올릴 것이 아직 없어도 올릴 자리의 조건을 본다.
pub(super) fn publish_records(
    repo: &Repo,
    config: &Config,
    git: &GitCli,
    coming: bool,
) -> Result<(), CliError> {
    let base_ref = format!("refs/heads/{}", config.base);
    let on_base = matches!(fullops_store::head(repo)?, HeadRef::Branch(b) if b == config.base);
    let head = git.rev_parse("HEAD").yes();
    let base_tip = git.rev_parse(&base_ref).yes();
    if let (false, Some(head), Some(base_tip)) = (on_base, &head, &base_tip)
        && (head != base_tip || coming)
    {
        if git.is_ancestor(base_tip.as_str(), head.as_str()) != Known::Yes(true) {
            return Err(step_refusal(
                "publish",
                format!(
                    "lead의 브랜치가 기본 브랜치 `{}`를 담지 않는다.",
                    config.base
                ),
                "`fullops sync --self`",
            ));
        }
        match worktree_of(git, &config.base) {
            Some(path) if !is_clean(&path) => {
                return Err(step_refusal(
                    "publish",
                    format!(
                        "기본 브랜치 워크트리({})에 커밋하지 않은 변경이 있다.",
                        path_text(&path)
                    ),
                    "그 워크트리의 변경을 커밋하거나 치운 뒤 다시 실행한다",
                ));
            }
            _ if head == base_tip => {}
            Some(path) => {
                git.merge(&path, head.as_str(), MergeMode::FfOnly)?;
            }
            None => git.update_ref(&base_ref, head, base_tip)?,
        }
    }
    // 원격에는 올리지 않는다: push는 승인 뒤(`fullops merge`의 M-09나 사람)다. worker는 같은 레포의 로컬 ref로 base를 받는다
    Ok(())
}

/// 기본 브랜치를 역할 워크트리에 병합할 순서(4단계와 `fullops sync`·M-11이 함께 쓴다).
/// 기본 브랜치가 이 역할의 인박스를 완료 기록으로 옮긴 뒤(병합 전 `task reopen`) 다음 차수 인박스를 만들었으면
/// 옮긴 커밋이 먼저다. 한 번에 병합하면 rename 감지가 새 인박스의 내용을 이전 차수의 완료 기록에 섞는다.
pub(in crate::cmd) fn merge_steps(target: &Path, role: &RoleId, base_tip: &Sha) -> Vec<String> {
    let inbox = layout::inbox(role);
    let range = format!("HEAD..{base_tip}");
    let argv = [
        "git",
        "log",
        "--format=%H",
        "--reverse",
        "--diff-filter=D",
        &range,
        "--",
        &inbox,
    ]
    .map(String::from);
    let moved = fullops_ext::run(&argv, target, Duration::from_secs(30), &[], None);
    let mut steps: Vec<String> = match moved.ok() {
        true => moved.stdout_text().lines().map(str::to_string).collect(),
        false => Vec::new(),
    };
    steps.push(base_tip.to_string());
    steps
}

/// 역할 브랜치에서 끝난 차수의 성공 보고가 오지 않았다: 그 키·역할의 가장 늦은 작업 배정이 정산됐는데
/// (실패 보고, 한도·끊김) 성공 보고가 하나도 없다. `done`이 push(R-07)에서 멈추면 `reported`가 없으므로 그것은 보지 않는다.
/// 성공 보고가 하나라도 있으면 뒤에 온 실패 보고와 상관없이 끝난 차수다(도착 순서로 결과가 갈리지 않게 한다).
/// 앞선 배정의 성공 보고도 그 SHA가 이 차수의 완료 기록 `log`를 담으면 같은 차수의 것이다(재배정이 실패로 끝나도 끝난 차수다).
pub(super) fn unreported(
    state: &State,
    key: &TaskKey,
    role: &RoleId,
    git: &GitCli,
    log: &str,
) -> bool {
    state
        .dispatches
        .iter()
        .filter(|d| d.counts() && d.is_work() && &d.key == key && &d.role == role)
        .max_by_key(|d| d.started_at)
        .is_some_and(|d| {
            let succeeded = state.completions.iter().any(|c| {
                c.outcome == WorkOutcome::Succeeded
                    && (c.dispatch.as_ref() == Some(&d.id)
                        || (c.key.as_ref() == Some(key)
                            && c.role.as_ref() == Some(role)
                            && c.sha.as_ref().is_some_and(|sha| {
                                git.rev_parse(&format!("{sha}:{log}")).yes().is_some()
                            })))
            });
            d.settled.is_some() && !succeeded
        })
}

/// 4단계 대상 워크트리 동기화. 실패하면 `sync_pending`에 적고 멈춘다.
/// `coming`이면(준비 커밋이 곧 생긴다) 지금 반영할 것이 없어도 대상이 깨끗해야 한다.
pub(super) fn sync_target(
    ctx: &Ctx,
    config: &Config,
    role: &RoleId,
    target: &Path,
    base_tip: &Sha,
    coming: bool,
) -> Result<(), CliError> {
    let git = GitCli::cli(target.to_path_buf());
    let current = git.is_ancestor(base_tip.as_str(), "HEAD") == Known::Yes(true);
    if current && !coming {
        return Ok(());
    }
    let pending = |ctx: &Ctx| {
        ctx.update_state(None, |s| {
            s.sync_pending.insert(role.clone(), base_tip.clone());
        })
    };
    if !is_clean(target) {
        pending(ctx)?;
        return Err(step_refusal(
            "sync",
            format!(
                "`{role}` 워크트리에 커밋하지 않은 변경이 있어 기본 브랜치 `{}`를 반영하지 못했다.",
                config.base
            ),
            &format!("그 worker의 완료 뒤 `fullops sync --role {role}`"),
        ));
    }
    if current {
        return Ok(());
    }
    let steps = merge_steps(target, role, base_tip);
    for rev in &steps {
        let merged = match git.merge(target, rev, MergeMode::FfOnly) {
            Ok(outcome) => outcome,
            Err(_) => git.merge(target, rev, MergeMode::NoEdit)?,
        };
        if merged == MergeOutcome::Conflict {
            git.merge_abort(target)?;
            pending(ctx)?;
            return Err(CliError::Human {
                decision: None,
                message: format!(
                    "`{role}` 워크트리에 기본 브랜치를 병합하다 충돌했다. 병합은 되돌렸다. 충돌을 풀고 `fullops sync --role {role}`"
                ),
            });
        }
    }
    ctx.update_state(None, |s| {
        s.sync_pending.remove(role);
    })
}
