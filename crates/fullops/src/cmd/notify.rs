//! 사람 결정 알리기(설계 8.10절): 열린 결정이 10분 넘게 답을 못 받으면 `[decision] notify`의 명령을 한 번 부른다.
//! 넘기는 것은 과제 키(없으면 `-`)와 결정 번호뿐이다. 질문 글은 보내지 않는다. 설정이 없으면 아무것도 하지 않는다.

use super::merge_jobs::{self_exe, spawn_detached};
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::model::{Config, Decision, DecisionStatus, State};
use fullops_store::Repo;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

const DELAY: i64 = 600;
/// 알릴 때가 이만큼 지났는데 알리지 않았으면 기다리던 프로세스가 죽은 것이다(PC를 껐다 켰다).
const LATE: i64 = 60;

fn waiting(d: &Decision, now: i64) -> bool {
    d.status == DecisionStatus::Open
        && !d.extra.contains_key("notified")
        && !super::decision::expired(d, now)
}

fn due(d: &Decision) -> Option<i64> {
    d.extra.get("notify_at")?.as_i64()
}

/// 아직 알림이 걸리지 않은 결정마다 기다리는 프로세스를 하나 띄운다. 결정을 여는 자리가 여럿이라 명령이 끝날 때마다 부른다.
/// 실패해도 부른 명령을 막지 않는다.
pub(crate) fn announce(repo: &Repo, config: &Config) {
    if config.notify.is_empty() {
        return;
    }
    let now = fullops_store::now();
    let unset = |d: &Decision| waiting(d, now) && due(d).is_none_or(|at| at + LATE < now);
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    if !state.decisions.iter().any(unset) {
        return;
    }
    let mark = |state: &mut State| {
        let fresh = state.decisions.iter_mut().filter(|d| unset(d));
        let marked = fresh.map(|d| {
            let at = due(d).map_or(now + DELAY, |_| now);
            d.extra.insert("notify_at".into(), at.into());
            d.id.clone()
        });
        marked.collect::<Vec<_>>()
    };
    let marked = fullops_store::update_state(repo, fullops_store::CLI_WAIT, None, mark);
    for id in marked.unwrap_or_default() {
        let Ok(exe) = self_exe() else { return };
        let args = ["decision", "notify", id.as_str(), "--repo"].map(String::from);
        let args = [&args[..], &[repo.root.to_string_lossy().into_owned()]].concat();
        let log = Path::new(if cfg!(windows) { "NUL" } else { "/dev/null" });
        // 기다리는 동안 레포 폴더를 붙잡지 않는다
        let _ = spawn_detached(&exe, &args, &std::env::temp_dir(), log);
    }
}

/// 기다렸다가 아직 열려 있으면 명령을 부른다. 부르기 전에 표시하므로 한 결정에 한 번만 간다.
pub(super) fn run(ctx: &Ctx, id: &str) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let done = |sent: bool| {
        ctx.print("", json!({ "id": id, "sent": sent }));
        Ok(EXIT_OK)
    };
    loop {
        let now = fullops_store::now();
        let state = fullops_store::read_state(repo).yes().unwrap_or_default();
        let found = state.decisions.iter().find(|d| d.id.as_str() == id);
        let Some(at) = found.filter(|d| waiting(d, now)).and_then(due) else {
            return done(false);
        };
        if now >= at {
            break;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    let claimed = ctx.update_state(None, |state| {
        let now = fullops_store::now();
        let d = state.decisions.iter_mut().find(|d| d.id.as_str() == id)?;
        waiting(d, now).then(|| {
            d.extra.insert("notified".into(), now.into());
            d.key.as_ref().map_or("-".to_string(), |k| k.to_string())
        })
    })?;
    let (Some(key), false) = (claimed, config.notify.is_empty()) else {
        return done(false);
    };
    let mut argv = config.notify.clone();
    argv.extend([key, id.to_string()]);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(60), &[], None);
    if !out.ok() {
        return Err(CliError::External(format!("{id} 알림 명령이 실패했다.")));
    }
    done(true)
}
