//! `fullops sync`: 예약된 워크트리 동기화(설계 8.8절). `merge`의 M-11이 같은 `sync_role`을 쓴다.

use super::hold::{known, load_state, refused, value};
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::layout;
use fullops_core::messages::merge as msg;
use fullops_core::model::{Config, RoleId, Sha, State, path_text, same_path};
use fullops_ext::{Git, GitCli, MergeMode, MergeOutcome, Worktree};
use lexopt::prelude::*;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

pub(super) enum Synced {
    Done,
    /// 지금은 반영하지 못한다. 글은 사유다.
    Pending(&'static str),
    /// 병합이 충돌해 되돌렸다.
    Conflict,
}

/// 커밋들을 그 워크트리에 차례로 반영한다: ff, 아니면 병합 커밋. 강제 reset과 삭제는 쓰지 않는다.
fn merge_into(worktree: &Path, steps: &[String]) -> Synced {
    let git = GitCli::cli(worktree.to_path_buf());
    for rev in steps {
        if git.merge(worktree, rev, MergeMode::FfOnly).is_ok() {
            continue;
        }
        match git.merge(worktree, rev, MergeMode::NoEdit) {
            Ok(MergeOutcome::Done) => {}
            Ok(MergeOutcome::Conflict) => {
                let _ = git.merge_abort(worktree);
                return Synced::Conflict;
            }
            Err(_) => return Synced::Pending("기본 브랜치를 병합하지 못했다"),
        }
    }
    Synced::Done
}

/// 새 자리(`.fullops/`)가 된 워크트리에 남은 옛 폴더를 `.fullops/local/legacy/`로 옮긴다(지우지 않는다).
/// 옛 `.gitignore`가 사라져 무시되던 파일이 드러나 워크트리를 더럽히기 때문이다. 추적 파일이 남았으면 두고 사람이 본다.
fn tidy_legacy(worktree: &Path) {
    let old = worktree.join(layout::LEGACY_DIR);
    if !worktree.join(layout::config_toml()).is_file() || std::fs::symlink_metadata(&old).is_err() {
        return;
    }
    let argv = ["git", "ls-files", "--", layout::LEGACY_DIR].map(String::from);
    let listed = fullops_ext::run(&argv, worktree, Duration::from_secs(60), &[], None);
    if !listed.ok() || !listed.stdout.is_empty() {
        return;
    }
    let local = worktree.join(layout::local_dir());
    let to = (1..)
        .map(|n| {
            local.join(if n == 1 {
                "legacy".into()
            } else {
                format!("legacy-{n}")
            })
        })
        .find(|to| std::fs::symlink_metadata(to).is_err())
        .expect("빈 이름이 있다");
    let _ = std::fs::create_dir_all(&local).and_then(|()| std::fs::rename(&old, to));
}

/// 역할 워크트리 하나의 동기화(M-11). 정산되지 않은 dispatch가 있거나 깨끗하지 않으면 예약으로 남긴다.
/// 반영한 뒤 옛 폴더 잔재를 옮기고 원본 체크아웃(`main`)의 `.env*`를 다시 잇는다.
pub(super) fn sync_role(
    state: &State,
    role: &RoleId,
    worktree: &Worktree,
    base_tip: &Sha,
    main: &Path,
) -> Synced {
    let looked = look(state, role, worktree, base_tip);
    apply(worktree, &looked, main)
}

fn apply(worktree: &Worktree, looked: &Looked, main: &Path) -> Synced {
    let synced = match looked {
        Ok(steps) => merge_into(&worktree.path, steps),
        Err(why) => Synced::Pending(why),
    };
    if matches!(synced, Synced::Done) {
        tidy_legacy(&worktree.path);
        super::env::link_env(main, &worktree.path);
    }
    synced
}

/// 반영할 커밋들이나 반영하지 못하는 까닭.
type Looked = Result<Vec<String>, &'static str>;

/// 역할 워크트리를 지금 동기화할 수 있는지 본다. 아무 커밋도 반영하지 않는다.
fn look(state: &State, role: &RoleId, worktree: &Worktree, base_tip: &Sha) -> Looked {
    // 지난 동기화가 잔재를 옮기지 못했으면 깨끗하지 않다고 남기 전에 다시 옮긴다
    tidy_legacy(&worktree.path);
    let path = path_text(&worktree.path);
    let working = |d: &fullops_core::model::Dispatch| {
        d.settled.is_none() && !d.is_reservation() && same_path(&d.worktree, &path)
    };
    if state.dispatches.iter().any(working) {
        return Err("정산되지 않은 dispatch가 있다");
    }
    match GitCli::cli(worktree.path.clone()).status(None).yes() {
        // dispatch의 4단계와 같은 순서로 병합한다(병합 전 재오픈이 옮긴 커밋이 먼저다)
        Some(changes) if changes.is_empty() => {
            Ok(super::dispatch::merge_steps(&worktree.path, role, base_tip))
        }
        Some(_) => Err("커밋하지 않은 변경이 있다"),
        None => Err("워크트리 상태를 읽지 못했다"),
    }
}

#[derive(Default)]
pub(super) struct SyncReport {
    pub done: Vec<RoleId>,
    pub pending: Vec<(RoleId, &'static str)>,
    pub conflict: Vec<RoleId>,
}

impl SyncReport {
    /// 반영하지 못한 역할과 사유.
    pub fn left(&self) -> Vec<String> {
        let pending = self.pending.iter().map(|(r, why)| format!("{r}({why})"));
        let conflict = self.conflict.iter().map(|r| format!("{r}(충돌)"));
        pending.chain(conflict).collect()
    }
}

/// 등록 역할(`only`가 있으면 그 역할만)의 워크트리를 동기화하고 `sync_pending`을 맞춘다.
pub(super) fn sync_roles(
    ctx: &Ctx,
    git: &GitCli,
    only: Option<&[RoleId]>,
) -> Result<SyncReport, CliError> {
    let config = ctx.config()?;
    let base_tip = known(
        git.rev_parse(&format!("refs/heads/{}", config.base)),
        "기본 브랜치 tip",
    )?;
    let worktrees = known(git.worktrees(), "워크트리 목록")?;
    let state = load_state(ctx)?;
    let main = super::dispatch::main_checkout(ctx.repo()?);
    let looked = look_all(config, &state, &worktrees, &base_tip, only);
    let report = apply_all(looked, &main);
    ctx.update_state(None, |state| settle(state, &report, &base_tip))?;
    Ok(report)
}

/// 여러 워크트리의 일을 함께 한다. 워크트리와 브랜치가 서로 달라 부딪히지 않는다.
fn each<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<Option<R>> {
    let work = &work;
    std::thread::scope(|s| {
        let running = items.into_iter().map(|item| s.spawn(move || work(item)));
        let running: Vec<_> = running.collect();
        running.into_iter().map(|t| t.join().ok()).collect()
    })
}

/// 동기화할 수 있는지 본 역할 워크트리.
pub(super) struct Target<'a> {
    role: &'a RoleId,
    worktree: &'a Worktree,
    looked: Looked,
}

/// 등록 역할의 워크트리마다 동기화할 수 있는지 본다.
pub(super) fn look_all<'a>(
    config: &'a Config,
    state: &State,
    worktrees: &'a [Worktree],
    base_tip: &Sha,
    only: Option<&[RoleId]>,
) -> Vec<Target<'a>> {
    let wanted = config.roles.iter().filter(|(role, def)| {
        only.is_none_or(|only| only.contains(role)) && def.branch != config.base
    });
    let found = wanted.filter_map(|(role, def)| {
        let checkout = |w: &&Worktree| w.branch.as_deref() == Some(def.branch.as_str());
        Some((role, worktrees.iter().find(checkout)?))
    });
    let looked = each(found.collect(), |(role, worktree)| Target {
        role,
        worktree,
        looked: look(state, role, worktree, base_tip),
    });
    looked.into_iter().flatten().collect()
}

/// 본 대로 동기화한다. 결과는 `settle`로 적는다.
pub(super) fn apply_all(targets: Vec<Target>, main: &Path) -> SyncReport {
    let roles: Vec<RoleId> = targets.iter().map(|t| t.role.clone()).collect();
    let done = each(targets, |t| apply(t.worktree, &t.looked, main));
    let mut report = SyncReport::default();
    for (role, synced) in roles.into_iter().zip(done) {
        match synced {
            Some(Synced::Done) => report.done.push(role),
            Some(Synced::Pending(why)) => report.pending.push((role, why)),
            Some(Synced::Conflict) => report.conflict.push(role),
            None => report.pending.push((role, "동기화가 끝나지 못했다")),
        }
    }
    report
}

/// 동기화한 결과를 `sync_pending`에 적는다.
pub(super) fn settle(state: &mut State, report: &SyncReport, base_tip: &Sha) {
    for role in &report.done {
        state.sync_pending.remove(role);
    }
    let left = report.pending.iter().map(|(r, _)| r);
    for role in left.chain(&report.conflict) {
        state.sync_pending.insert(role.clone(), base_tip.clone());
    }
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut role, mut own) = (None, false);
    while let Some(arg) = args.next()? {
        match arg {
            Long("role") => {
                let id = RoleId::new(value(&mut args)?).map_err(|e| CliError::Usage(e.to_string()));
                role = Some(id?);
            }
            Long("self") => own = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let git = GitCli::cli(repo.root.clone());
    if own {
        let base_tip = known(
            git.rev_parse(&format!("refs/heads/{}", config.base)),
            "기본 브랜치 tip",
        )?;
        return match merge_into(&repo.root, &[base_tip.to_string()]) {
            Synced::Done => {
                ctx.print(
                    "이 체크아웃에 기본 브랜치를 반영했습니다.",
                    json!({ "self": true }),
                );
                Ok(EXIT_OK)
            }
            Synced::Conflict => Err(CliError::Human {
                decision: None,
                message: msg::human("M-11", "conflict", &["이 체크아웃"]),
            }),
            Synced::Pending(why) => Err(refused("M-11", "pending", &[why])),
        };
    }
    let roles: Vec<RoleId> = match role {
        Some(role) => vec![role],
        None => load_state(ctx)?.sync_pending.into_keys().collect(),
    };
    let report = sync_roles(ctx, &git, Some(&roles))?;
    if !report.conflict.is_empty() {
        return Err(CliError::Human {
            decision: None,
            message: msg::human("M-11", "conflict", &[&report.left().join(", ")]),
        });
    }
    if !report.pending.is_empty() {
        return Err(refused("M-11", "pending", &[&report.left().join(", ")]));
    }
    let done: Vec<&str> = report.done.iter().map(RoleId::as_str).collect();
    ctx.print(
        &format!(
            "동기화한 역할: {}",
            if done.is_empty() {
                "없음".into()
            } else {
                done.join(", ")
            }
        ),
        json!({ "synced": done }),
    );
    Ok(EXIT_OK)
}
