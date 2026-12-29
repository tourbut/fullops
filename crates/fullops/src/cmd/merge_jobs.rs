//! 배치 병합과 백그라운드 병합(이슈 #89 제안 1). 병합 자체는 `merge/group.rs`가 한 번에 검사해 넣는다.
//! 작업은 `merge.lock`으로 줄을 선다. 차례가 된 작업이 뒤에 기다리던 작업의 과제까지 함께 넣는다.
//! 백그라운드는 같은 일을 분리된 프로세스로 돌리고, 끝나면 lead 세션에 Orca `merge_ready` 메시지로 결과를 알린다.
//! 기록은 `<git-common-dir>/fullops/merges/<작업 ID>.json`(진행 상태)과 `.log`(하위 프로세스의 stderr)다.

use super::merge::{Seen, group};
use crate::cli::{CliError, Ctx, EXIT_ERROR, EXIT_EXTERNAL, EXIT_HUMAN, EXIT_OK, EXIT_REFUSED};
use fullops_core::messages::merge as msg;
use fullops_core::model::{Completion, Known, Landing, Sha, State, TaskKey};
use fullops_store::Repo;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// 하위 `merge` 하나의 상한. 시험이 긴 레포도 넘기지 않게 넉넉히 둔다.
const ONE_MERGE: Duration = Duration::from_secs(3600);
/// 결과를 보내는 시간의 상한.
pub const TELL: Duration = Duration::from_secs(60);
/// 띄운 프로세스가 작업의 잠금을 잡기까지 기다리는 시간(초). 이만큼 지나도 잡지 않으면 뜨지 못한 것이다.
const STARTS: i64 = 60;
/// 앞 작업이 끝나기를 기다리는 시간.
const QUEUE: Duration = Duration::from_secs(4 * 3600);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub keys: Vec<TaskKey>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub results: Vec<JobResult>,
    /// 끝나면 알릴 Orca 주소. 없으면 알리지 않는다.
    pub notify: Option<String>,
    /// 알림 결과: `sent` 또는 실패 사유.
    #[serde(default)]
    pub notified: Option<String>,
    /// 옵션 없이 부른 작업인가. 이런 것끼리만 함께 넣는다.
    #[serde(default)]
    pub plain: bool,
    /// 부를 때 이미 있던 전체 보류와 열린 결정.
    #[serde(default)]
    pub seen: Seen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub key: TaskKey,
    /// `merged`·`gathered`(묶음 리뷰를 기다린다)·`conflict`(사람 손: 충돌이나 결정)·`test_failed`(병합한 글의 lint·시험 실패로 뺌)·`refused`·`external`·`error`.
    pub outcome: String,
    pub exit: u8,
    pub message: String,
}

impl JobResult {
    fn new(key: &TaskKey, outcome: &str, exit: u8, message: String) -> Self {
        Self {
            key: key.clone(),
            outcome: outcome.into(),
            exit,
            message,
        }
    }

    pub fn merged(key: &TaskKey, sha: &Sha, place: Landing) -> Self {
        let message = format!("{} (통합 위치 {place})", sha.short(7));
        Self::new(key, "merged", EXIT_OK, message)
    }

    pub fn gathered(key: &TaskKey) -> Self {
        let message = "리뷰가 필요해 모아 두었다. 아직 병합하지 않았다".into();
        Self::new(key, "gathered", EXIT_OK, message)
    }

    pub fn conflict(key: &TaskKey) -> Self {
        let message = format!(
            "기본 브랜치나 함께 넣는 과제와 충돌해 뺐다. `fullops merge {key} --foreground`로 충돌을 푼다"
        );
        Self::new(key, "conflict", EXIT_HUMAN, message)
    }

    pub fn failed(key: &TaskKey, tail: &str) -> Self {
        let r = msg::refusal("M-07", "group", &[key.as_str(), tail]);
        let message = format!("{} {} {}", r.rule, r.reason, r.escape);
        Self::new(key, "test_failed", EXIT_REFUSED, message)
    }

    pub fn env(key: &TaskKey, tail: &str) -> Self {
        let r = msg::refusal("M-07", "group_env", &[key.as_str(), tail]);
        let message = format!("{} {} {}", r.rule, r.reason, r.escape);
        Self::new(key, "refused", EXIT_REFUSED, message)
    }

    pub fn push_left(key: &TaskKey, why: &str) -> Self {
        let message = format!(
            "병합했으나 push하지 못했다({why}). `fullops merge {key}`를 다시 실행하면 push만 한다"
        );
        Self::new(key, "external", EXIT_EXTERNAL, message)
    }

    /// 작업 프로세스가 끝까지 가지 못했다. `open`이면 아직 통합 대기다.
    fn lost(key: &TaskKey, open: bool) -> Self {
        let (outcome, exit, message) = match open {
            true => (
                "error",
                EXIT_ERROR,
                format!(
                    "병합하던 프로세스가 끝나기 전에 끊겼다. `fullops merge {key}`를 다시 실행하면 남은 일부터 한다"
                ),
            ),
            false => (
                "merged",
                EXIT_OK,
                "통합까지 끝난 뒤 병합하던 프로세스가 끊겼다".to_string(),
            ),
        };
        Self::new(key, outcome, exit, message)
    }

    pub fn of_error(key: &TaskKey, e: &CliError) -> Self {
        let outcome = match e {
            CliError::Refused(_) => "refused",
            CliError::Human { .. } => "conflict",
            CliError::External(_) => "external",
            _ => "error",
        };
        Self::new(key, outcome, e.exit(), e.message())
    }
}

/// 배치에 넘길 공통 옵션.
pub struct Options {
    pub no_push: bool,
    pub accept_lint: Option<String>,
}

fn dir(repo: &Repo) -> PathBuf {
    repo.shared().join("merges")
}

fn path(repo: &Repo, id: &str) -> PathBuf {
    dir(repo).join(format!("{id}.json"))
}

/// 작업 프로세스가 도는 동안 잡고 있는 잠금. 풀려 있는데 끝나지 않은 작업이면 프로세스가 죽었다.
fn lock_path(repo: &Repo, id: &str) -> PathBuf {
    dir(repo).join(format!("{id}.lock"))
}

/// 최근 것부터.
pub fn jobs(repo: &Repo) -> Vec<Job> {
    let mut out: Vec<Job> = std::fs::read_dir(dir(repo))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| fullops_store::read_json(&e.path()).yes().flatten())
        .collect();
    out.sort_by_key(|j| std::cmp::Reverse(j.started_at));
    out
}

/// 열린(끝나지 않은) 작업이 맡은 키. 죽은 작업은 [`reap`]이 먼저 닫는다.
fn running_keys(repo: &Repo) -> Vec<TaskKey> {
    let open = jobs(repo).into_iter().filter(|j| j.finished_at.is_none());
    open.flat_map(|j| j.keys).collect()
}

/// 끝까지 가지 못하고 죽은 작업을 닫는다: 결과를 적고, 보고를 통합 대기로 돌려놓고, 작업을 부른 lead에게 한 번 알린다.
/// 상태를 보거나 배정·병합·대기하는 명령과 종료 hook이 부른다. 돌려준 글은 부른 쪽이 보인다.
pub fn reap(repo: &Repo, wait: Duration) -> Vec<String> {
    let mut told = Vec::new();
    let open = |j: &Job| j.finished_at.is_none();
    for job in jobs(repo).into_iter().filter(open) {
        let lock = lock_path(repo, &job.id);
        if !lock.exists() && fullops_store::now() - job.started_at < STARTS {
            continue;
        }
        let Ok(guard) = fullops_store::lock::acquire(&lock, Duration::ZERO) else {
            continue;
        };
        // 잠금을 얻는 사이 끝났거나 다른 명령이 닫았다
        let now: Option<Job> = fullops_store::read_json(&path(repo, &job.id))
            .yes()
            .flatten();
        let Some(mut job) = now.filter(open) else {
            continue;
        };
        let Known::Yes(state) = fullops_store::read_state(repo) else {
            continue;
        };
        let waits = |k: &TaskKey| {
            let mut mine = state
                .completions
                .iter()
                .filter(|c| c.key.as_ref() == Some(k));
            mine.any(|c| c.landed_at.is_none())
        };
        let results = job.keys.iter().map(|k| JobResult::lost(k, waits(k)));
        let done = group::Outcome {
            results: results.collect(),
            next: String::new(),
        };
        close(repo, &mut job, &done, |to, id| {
            notify(repo, to, id, &done, wait)
        });
        told.push(format!(
            "병합 작업 {}이 끝나기 전에 끊겼습니다. {}",
            job.id,
            results_text(&job)
        ));
        drop(guard);
        let _ = std::fs::remove_file(lock);
    }
    // 맡은 작업이 없는 표시
    if marks(repo, |_| true) {
        let left = running_keys(repo);
        let _ = unmark(repo, |k| !left.contains(k));
    }
    told
}

/// [`reap`]을 부르고 닫은 작업을 알린다. 레포 밖이면 할 일이 없다.
pub fn sweep(ctx: &Ctx) {
    let told = ctx.repo().map(|repo| reap(repo, TELL));
    for line in told.unwrap_or_default() {
        ctx.note(&line);
    }
}

/// 작업의 끝을 적는다. 결과가 먼저다: 그 뒤에 끊겨도 [`reap`]이 남은 표시를 지운다.
fn close(
    repo: &Repo,
    job: &mut Job,
    done: &group::Outcome,
    tell: impl FnOnce(&str, &str) -> String,
) {
    let ours = |r: &&JobResult| job.keys.contains(&r.key);
    job.results = done.results.iter().filter(ours).cloned().collect();
    job.finished_at = Some(fullops_store::now());
    let _ = fullops_store::write_json(&path(repo, &job.id), &job);
    let _ = unmark(repo, |k| job.keys.contains(k));
    if let Some(to) = job.notify.clone() {
        job.notified = Some(tell(&to, &job.id));
        let _ = fullops_store::write_json(&path(repo, &job.id), &job);
    }
}

fn outcome_label(outcome: &str) -> &'static str {
    match outcome {
        "merged" => "병합",
        "gathered" => "리뷰 모음",
        "conflict" => "사람 손(충돌·결정)",
        "test_failed" => "검사 실패(뺌)",
        "refused" => "거절",
        "external" => "바깥 도구 실패",
        _ => "오류",
    }
}

pub fn job_line(job: &Job) -> String {
    let results: Vec<String> = job
        .results
        .iter()
        .map(|r| format!("{} {}", r.key, outcome_label(&r.outcome)))
        .collect();
    let left = job.keys.len().saturating_sub(job.results.len());
    let state = match job.finished_at {
        Some(_) => "끝남".to_string(),
        None => format!("진행 중(남은 {left}건)"),
    };
    format!(
        "병합 작업 {} | {state} | {}",
        job.id,
        if results.is_empty() {
            "결과 없음".into()
        } else {
            results.join(", ")
        }
    )
}

/// 끝난 작업이면 그 기록.
pub fn finished(repo: &Repo, id: &str) -> Option<Job> {
    let job: Job = fullops_store::read_json(&path(repo, id)).yes().flatten()?;
    job.finished_at.is_some().then_some(job)
}

/// 과제별 결과의 글.
pub fn results_text(job: &Job) -> String {
    let one = |r: &JobResult| format!("{}: {} {}", r.key, outcome_label(&r.outcome), r.message);
    job.results.iter().map(one).collect::<Vec<_>>().join(" / ")
}

/// `fullops merge --status`.
pub fn print_status(ctx: &Ctx) -> Result<u8, CliError> {
    sweep(ctx);
    let jobs = jobs(ctx.repo()?);
    if ctx.json {
        ctx.print("", json!({ "jobs": jobs }));
        return Ok(EXIT_OK);
    }
    if jobs.is_empty() {
        println!("병합 작업이 없습니다.");
        return Ok(EXIT_OK);
    }
    for job in jobs.iter().take(10) {
        println!("{}", job_line(job));
        for r in &job.results {
            println!(
                "  {} | {} | {}",
                r.key,
                outcome_label(&r.outcome),
                r.message
            );
        }
    }
    Ok(EXIT_OK)
}

/// 하위 `merge --json`의 결과를 하나로 줄인다.
fn classify(key: &TaskKey, exit: u8, stdout: &str, stderr: &str) -> JobResult {
    let out: serde_json::Value = stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let refused = out["refused"].as_array().cloned().unwrap_or_default();
    let (outcome, message) = match exit {
        0 => (
            "merged",
            format!(
                "{} ({}, 통합 위치 {})",
                text(&out["sha"]).get(..7).unwrap_or_default(),
                text(&out["merge"]),
                text(&out["landing"])
            ),
        ),
        3 => ("conflict", text(&out["human"]["message"])),
        2 => (
            if refused.iter().any(|r| r["rule"] == "M-07") {
                "test_failed"
            } else {
                "refused"
            },
            refused
                .iter()
                .map(|r| format!("{} {}", text(&r["rule"]), text(&r["reason"])))
                .collect::<Vec<_>>()
                .join(" / "),
        ),
        4 => ("external", text(&out["error"]["message"])),
        _ => ("error", text(&out["error"]["message"])),
    };
    let message = if message.trim().is_empty() {
        stderr.lines().next().unwrap_or_default().to_string()
    } else {
        message
    };
    JobResult {
        key: key.clone(),
        outcome: outcome.into(),
        exit,
        message,
    }
}

pub(super) fn self_exe() -> Result<PathBuf, CliError> {
    std::env::current_exe().map_err(|e| CliError::Internal(format!("실행 파일 경로: {e}")))
}

fn forwarded(opts: &Options) -> Vec<String> {
    let mut args = Vec::new();
    if opts.no_push {
        args.push("--no-push".into());
    }
    if let Some(reason) = &opts.accept_lint {
        args.push(format!("--accept-missing-lint={reason}"));
    }
    args
}

/// lead 세션에 닿는 Orca 주소. 세션 ID는 `orca_session_id:` 꼴로, 터미널 핸들은 그대로 쓴다.
pub fn lead_address() -> Option<String> {
    let get = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    get("ORCA_AGENT_SESSION_ID")
        .map(|id| match id.starts_with("orca_session_id:") {
            true => id,
            false => format!("orca_session_id:{id}"),
        })
        .or_else(|| get("ORCA_TERMINAL_HANDLE"))
}

/// 백그라운드 병합을 띄우고 바로 돌아온다.
pub fn start(ctx: &Ctx, keys: Vec<TaskKey>, opts: &Options, seen: Seen) -> Result<u8, CliError> {
    let job = launch(ctx, keys, opts, seen)?;
    let list: Vec<&str> = job.keys.iter().map(TaskKey::as_str).collect();
    ctx.print(
        &format!(
            "백그라운드 병합 {} 시작: {}. {}",
            job.id,
            list.join(", "),
            told(&job)
        ),
        json!({ "background": true, "job": job.id, "keys": job.keys, "notify": job.notify }),
    );
    Ok(EXIT_OK)
}

/// 띄운 작업의 결과를 어떻게 받는가.
pub fn told(job: &Job) -> &'static str {
    match job.notify {
        Some(_) => {
            "끝나면 결과를 Orca 메시지(merge_ready)로 이 세션에 알립니다. 상태를 되풀이해 묻지 않고 배정 같은 다음 일을 이어 갑니다"
        }
        None => "세션 핸들이 없어 알림은 보내지 않습니다. 결과는 `fullops merge --status`",
    }
}

/// 과제 여럿을 옵션 없이 부른 병합. 판정은 바로 하고, 알릴 세션이 있으면 병합과 검사는 뒤로 보낸다.
pub fn several(
    ctx: &Ctx,
    keys: Vec<TaskKey>,
    opts: &Options,
    foreground: bool,
) -> Result<u8, CliError> {
    if foreground || lead_address().is_none() {
        return batch(ctx, keys, None, opts);
    }
    let seen = Seen::now(ctx, &keys)?;
    if opts.accept_lint.is_none()
        && !opts.no_push
        && let Some(exit) = ready(ctx, &keys, &seen)?
    {
        return Ok(exit);
    }
    let (pass, results) = group::preview(ctx, &keys, opts)?;
    // 모은 것이 있으면 묶음을 열거나 기다린다고 알리는 일까지 작업이 맡는다
    let gathered = results.iter().filter(|r| r.outcome == "gathered");
    let gathered: Vec<TaskKey> = gathered.map(|r| r.key.clone()).collect();
    if pass.is_empty() {
        return match results.iter().all(|r| r.outcome == "gathered") {
            true => {
                let git = fullops_ext::GitCli::cli(ctx.repo()?.root.clone());
                if let Some((text, json)) = super::merge::gathered(ctx, &git)? {
                    ctx.print(&text, json);
                }
                Ok(EXIT_OK)
            }
            false => batch(ctx, keys, None, opts),
        };
    }
    for r in &results {
        ctx.note(&format!(
            "{}: {} {}",
            r.key,
            outcome_label(&r.outcome),
            r.message
        ));
    }
    start(ctx, pass.into_iter().chain(gathered).collect(), opts, seen)
}

/// 미리 해 둔 검사가 맞으면 뒤로 보내지 않고 바로 병합한다. 아니거나 다른 병합이 도는 중이면 `None`이다.
pub fn ready(ctx: &Ctx, keys: &[TaskKey], seen: &Seen) -> Result<Option<u8>, CliError> {
    let queue =
        fullops_store::lock::acquire(&ctx.repo()?.shared().join("merge.lock"), Duration::ZERO);
    if queue.is_err() {
        return Ok(None);
    }
    let opts = Options {
        no_push: false,
        accept_lint: None,
    };
    let done = group::ready(ctx, keys, &opts, seen)?;
    Ok(done.map(|done| show(ctx, &done)))
}

/// 작업 기록을 쓰고 분리된 프로세스를 띄운다.
pub fn launch(ctx: &Ctx, keys: Vec<TaskKey>, opts: &Options, seen: Seen) -> Result<Job, CliError> {
    let repo = ctx.repo()?;
    sweep(ctx);
    let busy = running_keys(repo);
    if let Some(key) = keys.iter().find(|k| busy.contains(k)) {
        return Err(CliError::Usage(format!(
            "{key}는 이미 진행 중인 병합 작업에 있습니다. 끝나면 알리므로 다시 넣지 않습니다."
        )));
    }
    let now = fullops_store::now();
    let id = format!("merge_{now}_{}", std::process::id());
    let job = Job {
        id: id.clone(),
        keys: keys.clone(),
        started_at: now,
        finished_at: None,
        results: Vec::new(),
        notify: lead_address(),
        notified: None,
        plain: !opts.no_push && opts.accept_lint.is_none(),
        seen,
    };
    fullops_store::write_json(&path(repo, &id), &job)?;
    // 도는 동안 D-03·X-05·X-06은 이 보고를 기다리는 것으로 본다
    ctx.update_state(None, |state| {
        for c in state.completions.iter_mut().filter(|c| c.is_pending()) {
            if c.key.as_ref().is_some_and(|k| keys.contains(k)) {
                c.extra.insert("merging".into(), json!(now));
            }
        }
    })?;
    let mut args = vec!["merge".to_string()];
    args.extend(keys.iter().map(|k| k.to_string()));
    args.extend(["--job".into(), id.clone()]);
    args.extend(forwarded(opts));
    let log = dir(repo).join(format!("{id}.log"));
    if let Err(e) = spawn_detached(&self_exe()?, &args, &repo.root, &log) {
        let _ = std::fs::remove_file(path(repo, &id));
        unmark(repo, |k| keys.contains(k))?;
        return Err(e);
    }
    Ok(job)
}

fn marked(c: &Completion, which: impl Fn(&TaskKey) -> bool) -> bool {
    c.extra.contains_key("merging") && c.key.as_ref().is_some_and(which)
}

/// 백그라운드 병합에 들었다는 표시가 있는가.
pub fn marks(repo: &Repo, which: impl Fn(&TaskKey) -> bool) -> bool {
    let state = fullops_store::read_state(repo).yes();
    state.is_some_and(|s| s.completions.iter().any(|c| marked(c, &which)))
}

/// 그 표시를 지운다.
fn unmark(repo: &Repo, which: impl Fn(&TaskKey) -> bool) -> Result<(), CliError> {
    if !marks(repo, &which) {
        return Ok(());
    }
    fullops_store::update_state(repo, fullops_store::CLI_WAIT, None, |state: &mut State| {
        for c in state.completions.iter_mut().filter(|c| marked(c, &which)) {
            c.extra.remove("merging");
        }
    })?;
    Ok(())
}

/// 작업 프로세스를 띄운다. `Command`로 바로 띄우면 이 프로세스의 출력 파이프까지 물려받아, 부른 쪽(에이전트의 도구 호출)이
/// 작업이 끝날 때까지 돌아오지 않는다. `Start-Process`는 물려주지 않는다.
/// shortcut: PowerShell을 한 번 거쳐 0.5초쯤 든다, std의 `inherit_handles`가 안정판에 들어오면 바꾼다
#[cfg(windows)]
pub(super) fn spawn_detached(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    log: &Path,
) -> Result<(), CliError> {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW. 부모 셸의 작업 개체를 벗어날 수 있으면 벗어난다(CREATE_BREAKAWAY_FROM_JOB)
    const FLAGS: [u32; 2] = [0x0800_0000 | 0x0100_0000, 0x0800_0000];
    const START: &str = "$ErrorActionPreference='Stop'; Start-Process -WindowStyle Hidden -FilePath $env:ComSpec -WorkingDirectory $env:FULLOPS_JOB_CWD -ArgumentList $env:FULLOPS_JOB_LINE";
    // 경로와 인자는 환경 변수로 넘긴다: cmd는 값을 한 번만 펼치고, 따옴표 안의 특수 문자를 해석하지 않는다
    let mut line = String::from("/d /v:off /s /c \"\"%FULLOPS_JOB_EXE%\"");
    let mut command = Command::new("powershell");
    for (i, arg) in args.iter().enumerate() {
        line.push_str(&format!(" \"%FULLOPS_JOB_ARG{i}%\""));
        let arg = arg.replace('"', "'").replace(['\r', '\n'], " ");
        command.env(format!("FULLOPS_JOB_ARG{i}"), arg);
    }
    line.push_str(" > \"%FULLOPS_JOB_LOG%\" 2>&1\"");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", START])
        .env("FULLOPS_JOB_LINE", line)
        .env("FULLOPS_JOB_EXE", exe)
        .env("FULLOPS_JOB_CWD", cwd)
        .env("FULLOPS_JOB_LOG", log)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = FLAGS.iter().any(|flags| {
        command.creation_flags(*flags);
        command.status().is_ok_and(|s| s.success())
    });
    if started {
        return Ok(());
    }
    Err(CliError::External(
        "백그라운드 병합을 띄우지 못했습니다. `fullops merge <KEY> --foreground`로 앞에서 병합합니다.".into(),
    ))
}

#[cfg(not(windows))]
pub(super) fn spawn_detached(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    log: &Path,
) -> Result<(), CliError> {
    let log = std::fs::File::create(log)?;
    let mut command = Command::new(exe);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop).map_err(Into::into)
}

/// 과제 하나를 하위 프로세스로 병합한다: 앞선 실행이 병합까지 한 과제를 이어 끝낸다.
pub fn one(repo: &Repo, key: &TaskKey, opts: &Options) -> Result<JobResult, CliError> {
    let mut argv = vec![
        self_exe()?.to_string_lossy().into_owned(),
        "merge".into(),
        key.to_string(),
        "--foreground".into(),
        "--json".into(),
    ];
    argv.extend(forwarded(opts));
    let out = fullops_ext::run(&argv, &repo.root, ONE_MERGE, &[], None);
    let exit = match out.status {
        fullops_ext::ProcStatus::Exited(code) => u8::try_from(code).unwrap_or(EXIT_ERROR),
        _ => EXIT_ERROR,
    };
    Ok(classify(key, exit, &out.stdout_text(), &out.stderr_text()))
}

/// 과제들을 한 번에 병합한다. 하나가 막혀도 나머지는 들어간다. 백그라운드 작업이면 뒤에 기다리던 작업의 과제까지 맡는다.
pub fn batch(
    ctx: &Ctx,
    keys: Vec<TaskKey>,
    job_id: Option<String>,
    opts: &Options,
) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    // 도는 동안 잡고 있어, 죽으면 `reap`이 안다
    let alive = match &job_id {
        Some(id) => Some(fullops_store::lock::acquire(
            &lock_path(repo, id),
            fullops_store::CLI_WAIT,
        )?),
        None => None,
    };
    let mut seen = match &job_id {
        Some(_) => Seen::default(),
        None => Seen::now(ctx, &keys)?,
    };
    let queue = fullops_store::lock::acquire(&repo.shared().join("merge.lock"), QUEUE);
    let mut mine: Vec<Job> = Vec::new();
    if let Some(id) = &job_id {
        let open: Vec<Job> = jobs(repo)
            .into_iter()
            .filter(|j| j.finished_at.is_none())
            .collect();
        let Some(own) = open.iter().find(|j| &j.id == id).cloned() else {
            // 앞 작업이 이 작업의 과제까지 끝냈다
            return Ok(EXIT_OK);
        };
        let together = own.plain && queue.is_ok();
        mine.push(own);
        // 잠금을 얻었으니 끝나지 않은 다른 작업은 모두 기다리는 중이거나 죽은 것이다
        mine.extend(
            open.into_iter()
                .filter(|j| together && j.plain && &j.id != id),
        );
        mine.sort_by_key(|j| j.started_at);
    }
    let mut all = Vec::new();
    for key in mine.iter().flat_map(|j| j.keys.iter()).chain(&keys) {
        if !all.contains(key) {
            all.push(key.clone());
        }
    }
    for job in &mine {
        seen.join(&job.seen);
    }
    let done = match &queue {
        Ok(_) => group::run(ctx, &all, opts, &seen),
        Err(_) => Err(CliError::External(
            "앞의 병합이 끝나지 않아 기다리기를 멈췄습니다. `fullops merge --status`로 확인한 뒤 다시 실행합니다.".into(),
        )),
    };
    // 어디서 실패해도 결과를 적고 알린다
    let done = done.unwrap_or_else(|e| group::Outcome {
        results: all.iter().map(|k| JobResult::of_error(k, &e)).collect(),
        next: String::new(),
    });
    let mut told: Vec<(String, String)> = Vec::new();
    for job in &mut mine {
        // 한 세션에는 한 번만 알린다
        close(repo, job, &done, |to, id| {
            if let Some((_, how)) = told.iter().find(|(address, _)| address == to) {
                return how.clone();
            }
            let how = notify(repo, to, id, &done, TELL);
            told.push((to.to_string(), how.clone()));
            how
        });
    }
    drop(alive);
    if let Some(id) = &job_id {
        let _ = std::fs::remove_file(lock_path(repo, id));
    }
    Ok(show(ctx, &done))
}

/// 과제별 결과를 알리고 가장 큰 종료 코드를 돌려준다.
fn show(ctx: &Ctx, done: &group::Outcome) -> u8 {
    if ctx.json {
        ctx.print("", json!({ "results": done.results, "next": done.next }));
    } else {
        for r in &done.results {
            println!("{}: {} {}", r.key, outcome_label(&r.outcome), r.message);
        }
        if !done.next.is_empty() {
            println!("다음: {}", done.next);
        }
    }
    done.results.iter().map(|r| r.exit).max().unwrap_or(EXIT_OK)
}

/// 결과를 lead 세션에 알린다. 실패해도 작업 기록과 `merge --status`에 결과가 남는다.
fn notify(repo: &Repo, to: &str, id: &str, done: &group::Outcome, wait: Duration) -> String {
    let mut body: Vec<String> = done
        .results
        .iter()
        .map(|r| format!("{}: {} {}", r.key, outcome_label(&r.outcome), r.message))
        .collect();
    if !done.next.is_empty() {
        body.push(format!("다음: {}", done.next));
    }
    let argv: Vec<String> = [
        fullops_ext::orca_program().as_str(),
        "orchestration",
        "send",
        "--to",
        to,
        "--type",
        "merge_ready",
        "--subject",
        &format!("fullops 병합 결과 {id}"),
        "--body",
        &body.join("\n"),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = fullops_ext::run(&argv, &repo.root, wait, &[], None);
    if out.ok() {
        "sent".into()
    } else {
        let why = out.stderr_text();
        format!("실패: {}", why.lines().next().unwrap_or("orca 응답 없음"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_reads_merge_json() {
        let key = TaskKey::new("A-1").unwrap();
        let ok = classify(
            &key,
            0,
            r#"{"ok":true,"sha":"0123456789abcdef","merge":"merge","landing":"landed"}"#,
            "",
        );
        assert_eq!(
            (ok.outcome.as_str(), ok.message.as_str()),
            ("merged", "0123456 (merge, 통합 위치 landed)")
        );
        let lint = classify(
            &key,
            2,
            r#"{"ok":false,"refused":[{"rule":"M-07","reason":"lint 실패"}]}"#,
            "",
        );
        assert_eq!(lint.outcome, "test_failed");
        let human = classify(
            &key,
            3,
            r#"{"ok":false,"human":{"message":"충돌: a.rs"}}"#,
            "",
        );
        assert_eq!(
            (human.outcome.as_str(), human.message.as_str()),
            ("conflict", "충돌: a.rs")
        );
    }
}
