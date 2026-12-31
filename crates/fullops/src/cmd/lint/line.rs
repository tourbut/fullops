//! 레포 단위 대기열에 서기(`docs/design-changes.md` 51절). 워크트리를 넘어 동시에 도는 검사를 `[test] lint_slots`까지로 묶는다.
//! 여기서 정하는 것은 차례뿐이다. 자리가 있든 없든 검사는 그대로 돈다.

use crate::assets;
use crate::cli::{CliError, Ctx};
use fullops_core::config::is_code;
use fullops_core::layout;
use fullops_core::lint_rules as rules;
use fullops_core::model::{HeadRef, RoleId, Sha, path_text, same_path};
use fullops_ext::{Git, GitCli};
use fullops_store::queue::{self, Place, Ticket};
use fullops_store::{Repo, StoreError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 이 레포의 자리를 이미 쥔 쪽이 부른 lint라는 표시. 값은 그 대기열의 경로라, 물려받아도 다른 레포에서는 듣지 않는다.
const SEAT: &str = "FULLOPS_LINT_SEAT";
const POLL: Duration = Duration::from_millis(200);

fn dir(repo: &Repo) -> PathBuf {
    repo.shared().join("lint-queue")
}

/// 자리를 쥐고 부르는 하위 프로세스에 넘길 환경.
pub fn seated_env(repo: &Repo) -> (&'static str, String) {
    (SEAT, dir(repo).to_string_lossy().into_owned())
}

pub(super) fn seated(repo: &Repo) -> bool {
    // 같은 폴더를 워크트리마다 다르게 적을 수 있다. 잘못 읽으면 부른 쪽을 끝없이 기다린다
    let real = |path: PathBuf| path_text(&std::fs::canonicalize(&path).unwrap_or(path));
    std::env::var_os(SEAT).is_some_and(|at| same_path(&real(at.into()), &real(dir(repo))))
}

/// 이 체크아웃의 검사를 부를 이름: 지금 과제, 없으면 브랜치.
pub(super) fn name(ctx: &Ctx, role: Option<&RoleId>) -> String {
    let Ok(repo) = ctx.repo() else {
        return String::new();
    };
    let inbox = role.and_then(|r| fullops_store::read_inbox(repo, r).yes().flatten());
    match (inbox, fullops_store::head(repo)) {
        (Some(inbox), _) => inbox.key.to_string(),
        (None, Ok(HeadRef::Branch(branch))) => branch,
        _ => "브랜치 없음".into(),
    }
}

/// 차례를 기다려 자리를 얻는다. 이미 자리를 쥔 쪽이 불렀으면 `None`이다. `stop`이 참이 되면 그만둔다.
pub(super) fn take(
    ctx: &Ctx,
    who: Vec<String>,
    merge: bool,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Place>, CliError> {
    let repo = ctx.repo()?;
    if seated(repo) {
        return Ok(None);
    }
    let slots = ctx.config().map_or(1, |c| c.lint_slots) as usize;
    let place = queue::join(&dir(repo), who, merge)?;
    let (clock, mut told) = (Instant::now(), false);
    loop {
        match place.start(slots) {
            Ok(None) => break,
            Ok(Some(before)) if !told => {
                told = true;
                ctx.note(&format!(
                    "검사 대기열에서 기다립니다(동시에 {slots}개). 앞: {}. 차례가 오면 스스로 시작합니다. 오래 걸리면 백그라운드로 돌려 두고, 급하면 `fullops lint --first <KEY>`로 앞에 세웁니다.",
                    before.iter().map(|t| t.who.join(", ")).collect::<Vec<_>>().join(" / ")
                ));
            }
            // 목록의 잠금을 잠깐 얻지 못한 것이다
            Ok(Some(_)) | Err(StoreError::LockBusy) => {}
            Err(e) => return Err(e.into()),
        }
        if stop() {
            return Err(CliError::External("기다리던 검사를 그만뒀습니다.".into()));
        }
        std::thread::sleep(POLL);
    }
    if told {
        ctx.note(&format!(
            "차례가 와서 검사를 시작합니다({} 기다림).",
            span(clock.elapsed().as_secs())
        ));
    }
    Ok(Some(place))
}

/// `from`부터 `tip`까지를 검사하면 도는 명령이 있는가. 없으면 줄을 설 까닭이 없다. 읽지 못하면 있다고 본다.
fn will_run(git: &GitCli, from: &Sha, tip: &Sha) -> bool {
    let ask = || {
        let mb = git.merge_base(from.as_str(), tip.as_str()).yes()?;
        let at = |path: &str| (mb.to_string(), path.to_string());
        let blobs = git.show_blobs(&[at(layout::lint_json()), at(layout::config_toml())]);
        let mut texts = blobs
            .yes()?
            .into_iter()
            .map(|blob| blob.map(|b| String::from_utf8_lossy(&b).into_owned()));
        let (lint, toml) = (texts.next()?, texts.next()?);
        let config = rules::parse_lint_config(lint.as_deref(), assets::LINT_JSON).ok()?;
        let baseline = fullops_store::baseline(toml.as_deref());
        let exclude = rules::lint_excludes(lint.as_deref(), assets::LINT_JSON);
        let items = git.name_status(mb.as_str(), tip.as_str()).yes()?;
        let changed: Vec<String> = items
            .into_iter()
            .flat_map(|i| i.old_path.into_iter().chain([i.path]))
            .collect();
        let code = changed.iter().any(|p| is_code(p, &baseline.code, &exclude));
        let skipped = |c| rules::skip_reason(c, baseline.test_level, &changed, code).is_some();
        Some(!config.commands.iter().all(skipped))
    };
    ask().unwrap_or(true)
}

/// 병합의 검사 자리. `from`의 시작점마다 `tip`까지 검사한다. 도는 명령이 없으면 기다리지 않고 `None`이다.
/// 잠금의 차례는 `landing.lock` 다음이 자리다. 자리를 쥐고 `landing.lock`을 기다리는 쪽은 곧 포기해야 한다.
pub fn for_merge(
    ctx: &Ctx,
    git: &GitCli,
    (from, tip): (&[Sha], &Sha),
    who: Vec<String>,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Place>, CliError> {
    match from.iter().any(|from| will_run(git, from, tip)) {
        true => take(ctx, who, true, stop),
        false => Ok(None),
    }
}

/// `fullops lint --first <KEY>`.
pub fn put_first(ctx: &Ctx, key: &str) -> Result<usize, CliError> {
    let dir = dir(ctx.repo()?);
    if !dir.is_dir() {
        return Ok(0);
    }
    Ok(queue::put_first(&dir, key)?)
}

fn span(seconds: u64) -> String {
    match seconds {
        s if s < 60 => format!("{s}초"),
        s => format!("{}분", s / 60),
    }
}

/// `status`에 낼 한 줄. 도는 것뿐이거나 비어 있으면 `None`이다.
pub fn summary(repo: &Repo) -> Option<String> {
    let all = queue::list(&dir(repo));
    let now = fullops_store::now();
    let show = |t: &Ticket| {
        let since = now.saturating_sub(t.started_at.unwrap_or(t.at)).max(0) as u64;
        let kind = if t.merge { " 병합" } else { "" };
        format!("{}{kind} {}", t.who.join(", "), span(since))
    };
    let (running, waiting): (Vec<_>, Vec<_>) = all.iter().partition(|t| t.started_at.is_some());
    let text = |list: Vec<&Ticket>| list.into_iter().map(show).collect::<Vec<_>>().join(" / ");
    (!waiting.is_empty()).then(|| {
        format!(
            "검사 대기열: 도는 중 {}. 기다림 {}.",
            text(running),
            text(waiting)
        )
    })
}
