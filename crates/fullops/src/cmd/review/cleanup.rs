//! 리뷰 사본의 정리: `review cleanup`·`supersede`·`prune`. `cmd/review.rs`에서 옮겼다.

use super::*;

/// snapshot에 살아 있는 터미널. `patient`면 없어질 때까지 최대 8초 다시 본다.
fn live_terminals(repo: &Repo, path: &Path, patient: bool) -> Result<Vec<String>, String> {
    let orca = OrcaCli::new(repo.root.clone(), Duration::from_secs(10));
    let deadline = Instant::now() + Duration::from_secs(if patient { 8 } else { 0 });
    loop {
        match orca.terminals_in(path) {
            Ok(live) if live.is_empty() || Instant::now() >= deadline => return Ok(live),
            Ok(_) => std::thread::sleep(Duration::from_secs(1)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `git status --porcelain --ignored`의 한 줄이 무시된 생성 캐시인가. 리뷰어가 Python을 돌리면 남는다.
/// `git worktree remove`가 무시 파일을 함께 지우므로 cleanup을 막지 않는다.
pub(super) fn ignored_cache(line: &str) -> bool {
    const DIRS: [&str; 4] = ["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache"];
    line.strip_prefix("!! ").is_some_and(|path| {
        let path = path.trim_matches('"');
        path.ends_with(".pyc") || path.split('/').any(|part| DIRS.contains(&part))
    })
}

/// snapshot을 지운다(설계 8.9절 cleanup). 지우지 못하면 snapshot의 `hold`에 사유를 쓰고 그 사유를 돌려준다.
/// `abandon`은 중단 사유다. 있으면 `abandoned`로 닫고 `abandoned.json`을 쓴다. 없으면 앞선 시도가 hold에 남긴 사유를 쓴다.
/// `patient`가 거짓이면 터미널이 닫히기를 기다리지 않는다(`sweep`의 다시 보기).
pub(in crate::cmd) fn cleanup(
    ctx: &Ctx,
    git: &GitCli,
    review: &str,
    abandon: Option<&str>,
    patient: bool,
) -> Result<Option<String>, CliError> {
    let repo = ctx.repo()?;
    let open = |s: &Snapshot| {
        s.review == review && matches!(s.state, SnapshotState::Creating | SnapshotState::Active)
    };
    let state = load_state(ctx)?;
    let Some(snapshot) = state.snapshots.iter().find(|s| open(s)) else {
        return Err(refused("RV-00", "nosnapshot", &[review]));
    };
    let held = snapshot.hold.as_ref().and_then(|h| h.abandon.as_deref());
    let abandon = abandon.or(held);
    let path = PathBuf::from(&snapshot.path);
    let problem = if !path.exists() {
        None
    } else {
        match live_terminals(repo, &path, patient) {
            Err(e) => Some(format!("터미널을 확인하지 못했습니다({e}).")),
            Ok(live) if !live.is_empty() => {
                Some(format!("살아 있는 터미널이 있습니다: {}.", live.join(", ")))
            }
            Ok(_) => {
                let argv = [
                    "git",
                    "status",
                    "--porcelain",
                    "--untracked-files=all",
                    "--ignored",
                ];
                let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
                let status = fullops_ext::run(&argv, &path, Duration::from_secs(30), &[], None);
                if !status.ok() {
                    Some("snapshot의 상태를 읽지 못했습니다.".into())
                } else if !status.stdout_text().lines().all(ignored_cache) {
                    Some("snapshot에 미커밋·미추적·무시 파일이 있습니다.".into())
                } else {
                    git.worktree_remove(&path)
                        .err()
                        .map(|e| format!("git worktree remove가 실패했습니다({e})."))
                }
            }
        }
    };
    let now = fullops_store::now();
    ctx.update_state(None, |state| {
        for snapshot in state.snapshots.iter_mut().filter(|s| open(s)) {
            match &problem {
                Some(reason) => {
                    snapshot.hold = Some(SnapshotHold {
                        reason: reason.clone(),
                        at: now,
                        abandon: abandon.map(str::to_string),
                        extra: Default::default(),
                    })
                }
                None => {
                    snapshot.hold = None;
                    snapshot.state = match abandon {
                        Some(_) => SnapshotState::Abandoned,
                        None => SnapshotState::Removed,
                    };
                }
            }
        }
    })?;
    if let (None, Some(reason), Ok(key)) = (&problem, abandon, TaskKey::new(snapshot.key())) {
        let record =
            json!({ "v": 1, "key": key, "head": snapshot.head, "reason": reason, "at": now });
        fullops_store::write_json(
            &repo.review_dir(&key, &snapshot.head).join("abandoned.json"),
            &record,
        )?;
        // 버린 묶음의 과제는 다시 모은 상태로 돌아간다
        if fullops_core::batch::is_batch(&key) {
            batch::release(ctx, &key, |_| Some(None))?;
        }
    }
    Ok(problem)
}

/// 끝난 리뷰의 snapshot을 정리한다: `key`가 있으면 그 과제의 것(M-12), 그리고 앞서 정리하지 못해 hold가 남은 것 전부.
/// 리뷰어 터미널은 `worker_done` 뒤 Orca가 스스로 놓으므로(계약 2.3절) 그 뒤의 `merge`·`settle`·`review prune`이 다시 본다.
/// 살아 있는 터미널이나 남은 파일이 있으면 여전히 지우지 않고 hold만 고쳐 쓴다.
pub(in crate::cmd) fn sweep(ctx: &Ctx, git: &GitCli, key: Option<&str>) {
    let snapshots = load_state(ctx).map(|s| s.snapshots).unwrap_or_default();
    for snapshot in snapshots
        .iter()
        .filter(|s| s.state == SnapshotState::Active)
    {
        let own = key == Some(snapshot.key());
        if !own && snapshot.hold.is_none() {
            continue;
        }
        match cleanup(ctx, git, &snapshot.review, None, own) {
            Ok(Some(why)) if own => ctx.note(&format!(
                "snapshot {}를 정리하지 못해 사유를 적었습니다: {why} 터미널이 닫힌 뒤의 `fullops merge`·`settle`·`review prune`이 다시 정리합니다.",
                snapshot.review
            )),
            Ok(None) if !own => ctx.note(&format!(
                "앞서 정리하지 못한 snapshot {}를 정리했습니다.",
                snapshot.review
            )),
            _ => {}
        }
    }
}

pub(super) fn cleanup_command(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    let parsed = Parsed::new(args, &["sha", "reason"], &["finished", "abandon"])?;
    let key = task_key(parsed.key.clone())?;
    let reason = parsed.get("reason").filter(|r| !r.trim().is_empty());
    let abandon = match (parsed.flag("finished"), parsed.flag("abandon"), reason) {
        (true, false, None) => None,
        (false, true, Some(reason)) => Some(reason),
        _ => {
            return Err(CliError::Usage(
                "사용법: fullops review cleanup <KEY> [--sha <SHA>] (--finished | --abandon --reason \"<사유>\")".into(),
            ));
        }
    };
    let git = GitCli::cli(ctx.repo()?.root.clone());
    let state = load_state(ctx)?;
    let wanted = match parsed.get("sha") {
        Some(rev) => {
            let head = commit(&git, rev)
                .ok_or_else(|| CliError::Usage(format!("`{rev}`를 커밋으로 풀지 못했습니다.")))?;
            Some(format!("{key}@{}", head.short(12)))
        }
        None => None,
    };
    let open = |s: &&Snapshot| {
        matches!(s.state, SnapshotState::Creating | SnapshotState::Active)
            && s.key() == key.as_str()
            && wanted.as_ref().is_none_or(|w| &s.review == w)
    };
    let mut found = state.snapshots.iter().filter(open);
    let (Some(snapshot), None) = (found.next(), found.next()) else {
        return Err(refused("RV-00", "nosnapshot", &[key.as_str()]));
    };
    if let Some(why) = cleanup(ctx, &git, &snapshot.review, abandon, true)? {
        return Err(refused("RV-00", "held", &[&snapshot.review, &why]));
    }
    ctx.print(
        &format!("snapshot {}를 정리했습니다.", snapshot.review),
        json!({ "review": snapshot.review, "abandoned": abandon.is_some() }),
    );
    Ok(EXIT_OK)
}

pub(super) fn supersede(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    let parsed = Parsed::new(args, &["old", "new"], &[])?;
    let key = task_key(parsed.key.clone())?;
    let prefix = |name: &str| {
        let hex = |v: &&str| v.len() == 12 && v.bytes().all(|b| b.is_ascii_hexdigit());
        parsed.get(name).filter(hex).ok_or_else(|| {
            CliError::Usage(
                "사용법: fullops review supersede <KEY> --old <head 12자> --new <head 12자>".into(),
            )
        })
    };
    let (old, new) = (prefix("old")?, prefix("new")?);
    let repo = ctx.repo()?;
    let root = repo.root.join(layout::reviews_dir(&key));
    let (old_dir, new_dir) = (root.join(old), root.join(new));
    let no = |why: &str| refused("RV-00", "supersede", &[old, new, why]);
    let Some(targets) = read::<Targets>(&old_dir.join("targets.json")) else {
        return Err(no("옛 리뷰 기록이 없습니다."));
    };
    let Some(newer) = accepted(&new_dir) else {
        return Err(no("새 리뷰의 accepted.json이 없거나 유효하지 않습니다."));
    };
    let git = GitCli::cli(repo.root.clone());
    if targets.head == newer.head
        || git
            .is_ancestor(targets.head.as_str(), newer.head.as_str())
            .yes()
            != Some(true)
    {
        return Err(no("새 head가 옛 head의 후손이 아닙니다."));
    }
    let path = old_dir.join("superseded.json");
    if path.exists() {
        return Err(refused("RV-00", "exists", &[&rel(repo, path)]));
    }
    let record = json!({
        "by": newer.head,
        "old_result_sha256": file_sha256(&old_dir.join("result.json")),
        "new_result_sha256": newer.result_sha256,
        "at": fullops_store::now(),
    });
    fullops_store::write_json(&path, &record)?;
    ctx.print(
        &format!("{key} 리뷰 {old}를 {new}로 대체했다고 적었습니다."),
        json!({ "key": key, "old": old, "new": new }),
    );
    Ok(EXIT_OK)
}

pub(super) fn prune(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    if let Some(arg) = args.next()? {
        return Err(arg.unexpected().into());
    }
    let git = GitCli::cli(ctx.repo()?.root.clone());
    sweep(ctx, &git, None);
    let registered = known(git.worktrees(), "워크트리 목록")?;
    // S-03과 같다: 경로와 Git 등록이 모두 사라진 snapshot을 닫는다. 정리를 청하지 않은 워크트리는 지우지 않는다
    let gone = |s: &Snapshot| {
        matches!(s.state, SnapshotState::Creating | SnapshotState::Active)
            && !Path::new(&s.path).exists()
            && !registered
                .iter()
                .any(|w| same_path(&path_text(&w.path), &s.path))
    };
    let state = ctx.update_state(None, |state| {
        for snapshot in state.snapshots.iter_mut().filter(|s| gone(s)) {
            snapshot.state = SnapshotState::Missing;
        }
        state.clone()
    })?;
    let active: Vec<&Snapshot> = state
        .snapshots
        .iter()
        .filter(|s| s.state == SnapshotState::Active)
        .collect();
    let lines: Vec<String> = active
        .iter()
        .map(|s| {
            let hold = s
                .hold
                .as_ref()
                .map(|h| format!(" (정리 보류: {})", h.reason));
            format!("{} {}{}", s.review, s.path, hold.unwrap_or_default())
        })
        .collect();
    let human = if lines.is_empty() {
        "열린 snapshot이 없습니다.".to_string()
    } else {
        lines.join("\n")
    };
    ctx.print(&human, json!({ "active": active }));
    Ok(EXIT_OK)
}
