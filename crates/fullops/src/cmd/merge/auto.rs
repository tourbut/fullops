//! 단순한 완료의 자동 병합(설계 8.6절). `[integration] auto_merge_on_accept`를 켠 레포에서만 돈다.
//! `wait`가 받은 성공 보고 가운데 조건이 모두 맞는 것만 뒤에서 병합한다. 하나라도 아니거나 확인하지 못하면 전처럼 lead가 처리한다.

use super::super::merge_jobs::{Job, Options, launch};
use super::*;
use fullops_core::model::{Dialect, RunId, WorkOutcome};
use fullops_core::rules::approval::{place, reach};

/// 데이터를 바꾸거나 지울 수 있는 파일의 자리.
const DATA: [&str; 3] = ["migration", "migrations", "backfill"];

/// `wait` 한 번에서 한 일.
#[derive(Default)]
pub(in crate::cmd) struct Swept {
    pub job: Option<Job>,
    pub notes: Vec<String>,
    /// 병합을 불러 보기 전에 리뷰로 보낼 과제와 그 명령.
    pub review: Vec<(TaskKey, String)>,
}

/// 그 Run의 새 성공 보고를 가른다: 리뷰로 보낼 것, 뒤에서 병합할 것, lead가 볼 것.
pub(in crate::cmd) fn sweep(ctx: &Ctx, git: &GitCli, run: &RunId) -> Result<Swept, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let mut out = Swept::default();
    let now = fullops_store::now();
    let mine = |s: &State| -> Vec<TaskKey> {
        let of_run = |c: &&Completion| s.messages.iter().any(|m| m.id == c.id && &m.run == run);
        let mut open: Vec<&Completion> = s.pending().filter(|c| !c.merging(now)).collect();
        open.retain(of_run);
        open.sort_by_key(|c| c.received_at);
        let mut keys: Vec<TaskKey> = open.iter().filter_map(|c| c.key.clone()).collect();
        let mut seen = std::collections::BTreeSet::new();
        keys.retain(|k| seen.insert(k.clone()));
        keys
    };
    if mine(&load_state(ctx)?).is_empty() {
        return Ok(out);
    }
    // 함께 온 보고를 두 `wait`가 따로 띄우지 않게 한다
    let _lock = fullops_store::lock::acquire(
        &repo.shared().join("auto-merge.lock"),
        fullops_store::CLI_WAIT,
    )?;
    let auto = config.auto_merge_on_accept;
    let (mut go, mut ids) = (Vec::new(), Vec::new());
    for key in mine(&load_state(ctx)?) {
        // 앞의 과제를 모으면 다음 과제의 판정이 달라진다
        let state = load_state(ctx)?;
        let Ok(completion) = pick(&state, Some(&key), None, false) else {
            continue;
        };
        let need = match needs_review(ctx, git, &key, &completion) {
            Ok(need) => need,
            // 한 과제를 판정하지 못해도 앞의 과제에 한 일은 알린다
            Err(e) => {
                let why = e.message();
                out.notes
                    .push(format!("{key}: 미리 가르지 못해 lead가 처리합니다({why})."));
                continue;
            }
        };
        let Some(need) = need else {
            if !auto {
                continue;
            }
            match blocked(ctx, git, &state, &completion) {
                Some(why) => out
                    .notes
                    .push(format!("{key}: 자동 병합하지 않습니다({why}).")),
                None => {
                    ids.push(completion.id.clone());
                    go.push(key);
                }
            }
            continue;
        };
        let gathers = review::batch::gathers(&state, git, &key, &need);
        if auto && gathers {
            match review::batch::gather(ctx, git, &completion, &key, &need) {
                Ok(()) => out
                    .notes
                    .push(format!("{key}: 리뷰가 필요해 모아 두었습니다.")),
                Err(e) => out
                    .notes
                    .push(format!("{key}: 리뷰로 모으지 못했습니다. {}", e.message())),
            }
        } else if !gathers
            && (need.action == NeedAction::Review
                || super::super::rsi::agent_task(ctx, key.as_str()))
        {
            let next = format!(
                "`fullops review snapshot {key}`(리뷰가 필요하다: {})",
                need.reason
            );
            out.review.push((key, next));
        }
    }
    if go.is_empty() {
        return Ok(out);
    }
    if let Some(gate) = load_state(ctx)?.merge_gate {
        out.notes.push(format!(
            "병합 보류 중({})이라 자동 병합하지 않습니다.",
            gate.reason
        ));
        return Ok(out);
    }
    match start(ctx, &go, &ids) {
        Ok(job) => out.job = Some(job),
        Err(e) => out
            .notes
            .push(format!("자동 병합을 띄우지 못했습니다. {}", e.message())),
    }
    Ok(out)
}

/// 뒤에서 병합한다. 실패한 것을 되풀이하지 않게 한 보고에 한 번만 한다.
pub(in crate::cmd) fn start(
    ctx: &Ctx,
    keys: &[TaskKey],
    ids: &[fullops_core::model::MessageId],
) -> Result<Job, CliError> {
    let opts = Options {
        no_push: false,
        accept_lint: None,
    };
    // 전체 보류도 열린 결정도 없는 것만 여기 온다: 판정한 뒤에 생긴 것은 모두 듣는다
    let job = launch(ctx, keys.to_vec(), &opts, Seen::default())?;
    ctx.update_state(None, |state| {
        for c in state.completions.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.extra.insert("auto_merge".into(), json!(job.id));
        }
    })?;
    Ok(job)
}

/// 아직 리뷰하지 않았는데 리뷰가 필요하면 그 판정.
fn needs_review(
    ctx: &Ctx,
    git: &GitCli,
    key: &TaskKey,
    completion: &Completion,
) -> Result<Option<Need>, CliError> {
    let Some(sha) = &completion.sha else {
        return Ok(None);
    };
    let (repo, mb) = (ctx.repo()?, start_of(ctx, git, sha)?);
    let need = review::incremental(repo, git, key, review::need_for(git, &mb, sha)?.0)?;
    let open = matches!(
        review::evidence(repo, key, &need.base, &need.head),
        Evidence::None | Evidence::Recheck
    );
    Ok((need.required && open).then_some(need))
}

/// 병합할 변경의 시작.
fn start_of(ctx: &Ctx, git: &GitCli, sha: &Sha) -> Result<Sha, CliError> {
    let base = format!("refs/heads/{}", ctx.config()?.base);
    known(git.merge_base(&base, sha.as_str()), "merge-base")
}

/// 자동으로 병합하지 않는 까닭. 모두 맞으면 `None`이다. 확인하지 못한 것도 까닭이다.
pub(in crate::cmd) fn blocked(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    c: &Completion,
) -> Option<String> {
    judge(ctx, git, state, c).unwrap_or_else(|e| Some(format!("확인하지 못했다: {}", e.message())))
}

fn judge(
    ctx: &Ctx,
    git: &GitCli,
    state: &State,
    c: &Completion,
) -> Result<Option<String>, CliError> {
    let why = |text: &str| Ok(Some(text.to_string()));
    let (Some(key), Some(sha)) = (&c.key, &c.sha) else {
        return why("과제 키나 SHA가 없다");
    };
    if !c.is_pending() {
        return why("성공한 통합 대기 보고가 아니거나 보류돼 있다");
    }
    if c.extra.contains_key("auto_merge") {
        return why("앞서 한 자동 병합이 끝까지 가지 못했다");
    }
    if fullops_core::derive::last_failed(key, state).is_some() {
        return why("가장 늦은 보고가 실패다");
    }
    let open = |o: &&Completion| {
        o.key == c.key && o.outcome == WorkOutcome::Succeeded && o.landed_at.is_none() && !o.direct
    };
    let newest = state.completions.iter().filter(open);
    if let Some(new) = newest
        .max_by_key(|o| o.received_at)
        .filter(|o| o.id != c.id)
    {
        return why(&format!(
            "더 새 보고가 따로 있다({}). 보류했으면 `fullops resume {key}`로 푼다",
            new.id
        ));
    }
    // 재작업의 새 보고도, 재작업 앞의 보고도 과제의 보류를 지나치지 않는다
    if state.on_hold(key) {
        return why(&format!(
            "그 과제의 보류를 풀지 않았다. 풀 때 `fullops resume {key}`"
        ));
    }
    if asked(state, key, sha).next().is_some() {
        return why("답을 기다리는 결정이 있다");
    }
    let working = |d: &Dispatch| &d.key == key && d.settled.is_none() && !d.is_reservation();
    if state.dispatches.iter().any(working) {
        return why("그 과제의 배정이 아직 돈다");
    }
    let repo = ctx.repo()?;
    let mb = start_of(ctx, git, sha)?;
    let need = review::incremental(repo, git, key, review::need_for(git, &mb, sha)?.0)?;
    if need.required
        && !matches!(
            review::evidence(repo, key, &need.base, &need.head),
            Evidence::Accepted
        )
    {
        return why("리뷰가 수락되지 않았다");
    }
    // 크기가 작아 리뷰를 요구하지 않는 보고도, 리뷰를 맡긴 적이 있으면 그 결과를 따른다
    if let Some(text) = review::unvouched(repo, git, key, &mb, sha)? {
        return why(&text);
    }
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    if !lint_ok(git, state, &worktrees, c, &mb, sha) {
        return why("그 SHA를 덮는 lint 통과 기록이 없다");
    }
    super::super::rsi::merge_gate(ctx, state, key.as_str(), mb.as_str(), sha.as_str())?;
    outward(ctx, git, c, key, &mb, sha)
}

/// 배포·공개·삭제가 든 과제인가: 바뀐 파일의 이름, 지시서의 배포 절, 지시서에 적힌 명령으로 본다.
fn outward(
    ctx: &Ctx,
    git: &GitCli,
    c: &Completion,
    key: &TaskKey,
    mb: &Sha,
    sha: &Sha,
) -> Result<Option<String>, CliError> {
    let files = known(git.diff_names(mb.as_str(), sha.as_str()), "바뀐 파일")?;
    let risky = |path: &&String| {
        !path.starts_with(".fullops/")
            && (path.starts_with(".github/workflows/")
                || crate::approval::outward(path)
                || path.split(['/', '.', '_', '-']).any(|w| DATA.contains(&w)))
    };
    if let Some(path) = files.iter().find(risky) {
        return Ok(Some(format!(
            "배포·공개·데이터에 닿을 수 있는 파일을 바꿨다: {path}"
        )));
    }
    let folder = format!("{}/", layout::task_dir(key));
    let round = |path: &&String| {
        let name = path
            .strip_prefix(&folder)
            .and_then(|n| n.strip_suffix(".md"));
        name.is_some_and(|n| !n.contains('/') && n.contains(".r"))
    };
    let mut paths: Vec<String> = files.iter().filter(round).cloned().collect();
    if paths.is_empty() {
        paths.extend(c.role.as_ref().map(layout::inbox));
    }
    let items: Vec<_> = paths.iter().map(|p| (sha.to_string(), p.clone())).collect();
    let briefs: Vec<String> = known(git.show_blobs(&items), "지시서")?
        .into_iter()
        .flatten()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .filter(|text| text.contains(key.as_str()))
        .collect();
    if briefs.is_empty() {
        return Ok(Some("지시서를 찾지 못해 배포가 드는지 모른다".into()));
    }
    if briefs.iter().any(|b| deploys(b)) {
        return Ok(Some("지시서에 운영 배포 작업이 있다".into()));
    }
    let repo = ctx.repo()?;
    let Some(policy) = crate::approval::certain(repo, ctx.config()?) else {
        return Ok(Some("승인 정책(`[approval]`)을 읽지 못했다".into()));
    };
    let at = |dir: &str| place(&repo.root, &repo.root, dir);
    let mut read = |dir: &str, path: &str| {
        let path = reach(&repo.root, dir, path)?;
        fullops_store::read_text(&path).yes().flatten()
    };
    for command in briefs.iter().flat_map(|b| commands(b)) {
        if let Some(found) = policy
            .gated(&command, Dialect::Bash, &at, &mut read)
            .first()
        {
            return Ok(Some(format!(
                "지시서에 승인이 필요한 명령이 있다: {}",
                found.key
            )));
        }
    }
    Ok(None)
}

/// `운영 배포 작업` 절이 있고 첫 줄이 `해당 없음`이 아니다. 채우지 않은 양식도 배포로 본다.
fn deploys(brief: &str) -> bool {
    let mut lines = brief.lines();
    let found = lines.any(|l| l.starts_with('#') && l.contains("운영 배포"));
    let first = lines
        .map(|l| l.trim_start_matches(['-', '*', ' ']))
        .find(|l| !l.is_empty());
    found && !first.is_some_and(|l| l.starts_with("해당 없음"))
}

/// 글에 적힌 명령: 코드 블록의 줄과 백틱 안의 글.
fn commands(text: &str) -> Vec<String> {
    let (mut out, mut fenced) = (Vec::new(), false);
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if fenced {
            out.push(line.to_string());
        } else {
            out.extend(line.split('`').skip(1).step_by(2).map(str::to_string));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_tells_deploys_and_commands() {
        assert!(!deploys("# A-1\n\n할 일\n"));
        assert!(!deploys("### 운영 배포 작업\n\n- 해당 없음\n"));
        assert!(deploys(
            "### 운영 배포 작업\n\n없으면 해당 없음. worker는 …\n"
        ));
        assert!(deploys("### 운영 배포 작업\n\n서버에 올린다\n"));
        let found = commands("`npm test` 뒤 `gh release create`\n```\nmake it\n```\n");
        assert_eq!(found, ["npm test", "gh release create", "make it"]);
    }
}
