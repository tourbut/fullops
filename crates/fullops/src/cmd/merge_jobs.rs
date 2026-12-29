//! 배치 병합과 백그라운드 병합(이슈 #89 제안 1). 과제마다 `fullops merge <KEY> --json`을 하위 프로세스로 돌려 결과만 모은다.
//! 백그라운드는 같은 배치를 분리된 프로세스로 돌리고, 끝나면 lead 세션에 Orca `merge_ready` 메시지로 결과를 알린다.
//! 기록은 `<git-common-dir>/fullops/merges/<작업 ID>.json`(진행 상태)과 `.log`(하위 프로세스의 stderr)다.

use crate::cli::{CliError, Ctx, EXIT_ERROR, EXIT_OK};
use fullops_core::model::TaskKey;
use fullops_store::Repo;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// 하위 `merge` 하나의 상한. 시험이 긴 레포도 넘기지 않게 넉넉히 둔다.
const ONE_MERGE: Duration = Duration::from_secs(3600);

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResult {
    pub key: TaskKey,
    /// `merged`·`conflict`(사람 손: 충돌이나 결정)·`test_failed`(병합 뒤 lint·시험 실패로 되돌림)·`refused`·`external`·`error`.
    pub outcome: String,
    pub exit: u8,
    pub message: String,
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

/// 열린(끝나지 않은) 작업이 맡은 키.
pub fn running_keys(repo: &Repo) -> Vec<TaskKey> {
    jobs(repo)
        .into_iter()
        .filter(|j| j.finished_at.is_none())
        .flat_map(|j| {
            let done: Vec<TaskKey> = j.results.iter().map(|r| r.key.clone()).collect();
            j.keys.into_iter().filter(move |k| !done.contains(k))
        })
        .collect()
}

fn outcome_label(outcome: &str) -> &'static str {
    match outcome {
        "merged" => "병합",
        "conflict" => "사람 손(충돌·결정)",
        "test_failed" => "병합 뒤 시험 실패(되돌림)",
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
    let left = job.keys.len() - job.results.len();
    let state = match job.finished_at {
        Some(_) => "끝남".to_string(),
        // shortcut: 프로세스가 죽었는지는 보지 않는다, 오래 끝나지 않는 작업이 실제로 문제가 되면 pid를 남겨 확인한다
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

/// `fullops merge --status`.
pub fn print_status(ctx: &Ctx) -> Result<u8, CliError> {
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
fn lead_address() -> Option<String> {
    let get = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    get("ORCA_AGENT_SESSION_ID")
        .map(|id| match id.starts_with("orca_session_id:") {
            true => id,
            false => format!("orca_session_id:{id}"),
        })
        .or_else(|| get("ORCA_TERMINAL_HANDLE"))
}

/// 백그라운드 병합을 띄우고 바로 돌아온다.
pub fn start(ctx: &Ctx, keys: Vec<TaskKey>, opts: &Options) -> Result<u8, CliError> {
    let job = launch(ctx.repo()?, keys, opts)?;
    let list: Vec<&str> = job.keys.iter().map(TaskKey::as_str).collect();
    let note = if job.notify.is_some() {
        "끝나면 결과를 Orca 메시지(merge_ready)로 이 세션에 알립니다"
    } else {
        "세션 핸들이 없어 알림은 보내지 않습니다"
    };
    ctx.print(
        &format!(
            "백그라운드 병합 {} 시작: {}. {note}. 진행: `fullops merge --status`",
            job.id,
            list.join(", ")
        ),
        json!({ "job": job.id, "keys": job.keys, "notify": job.notify }),
    );
    Ok(EXIT_OK)
}

/// 작업 기록을 쓰고 분리된 프로세스를 띄운다.
pub fn launch(repo: &Repo, keys: Vec<TaskKey>, opts: &Options) -> Result<Job, CliError> {
    let busy = running_keys(repo);
    if let Some(key) = keys.iter().find(|k| busy.contains(k)) {
        return Err(CliError::Usage(format!(
            "{key}는 이미 진행 중인 병합 작업에 있습니다. `fullops merge --status`로 봅니다."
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
    };
    fullops_store::write_json(&path(repo, &id), &job)?;
    let log = std::fs::File::create(dir(repo).join(format!("{id}.log")))?;
    let mut command = Command::new(self_exe()?);
    command
        .arg("merge")
        .args(keys.iter().map(TaskKey::as_str))
        .args(forwarded(opts))
        .args(["--job", &id, "--repo"])
        .arg(&repo.root)
        .current_dir(&repo.root)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    spawn_detached(command)?;
    Ok(job)
}

#[cfg(windows)]
pub(super) fn spawn_detached(mut command: Command) -> Result<(), CliError> {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP. 부모 셸의 작업 개체를 벗어날 수 있으면 벗어난다(CREATE_BREAKAWAY_FROM_JOB)
    const BASE: u32 = 0x0800_0000 | 0x0000_0200;
    command.creation_flags(BASE | 0x0100_0000);
    if command.spawn().is_ok() {
        return Ok(());
    }
    command.creation_flags(BASE);
    command.spawn().map(drop).map_err(Into::into)
}

#[cfg(not(windows))]
pub(super) fn spawn_detached(mut command: Command) -> Result<(), CliError> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map(drop).map_err(Into::into)
}

/// 키마다 차례로 병합한다. 충돌·결정(사람 손)이나 바깥 도구 실패에서 멈춘다: 기본 워크트리가 병합 중이거나 다음 것도 같은 이유로 실패한다.
pub fn batch(
    ctx: &Ctx,
    keys: Vec<TaskKey>,
    job_id: Option<String>,
    opts: &Options,
) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let exe = self_exe()?;
    let mut job = job_id.as_deref().and_then(|id| {
        fullops_store::read_json::<Job>(&path(repo, id))
            .yes()
            .flatten()
    });
    let mut results = Vec::new();
    for key in &keys {
        let mut argv = vec![
            exe.to_string_lossy().into_owned(),
            "merge".into(),
            key.to_string(),
            "--json".into(),
        ];
        argv.extend(forwarded(opts));
        let out = fullops_ext::run(&argv, &repo.root, ONE_MERGE, &[], None);
        let exit = match out.status {
            fullops_ext::ProcStatus::Exited(code) => u8::try_from(code).unwrap_or(EXIT_ERROR),
            _ => EXIT_ERROR,
        };
        let result = classify(key, exit, &out.stdout_text(), &out.stderr_text());
        let stop = matches!(result.outcome.as_str(), "conflict" | "external" | "error");
        if !ctx.json {
            println!(
                "{key}: {} {}",
                outcome_label(&result.outcome),
                result.message
            );
        }
        results.push(result);
        if let Some(job) = job.as_mut() {
            job.results = results.clone();
            let _ = fullops_store::write_json(&path(repo, &job.id), job);
        }
        if stop {
            break;
        }
    }
    let exit = results.iter().map(|r| r.exit).max().unwrap_or(EXIT_OK);
    if let Some(mut job) = job {
        job.finished_at = Some(fullops_store::now());
        if let Some(to) = job.notify.clone() {
            job.notified = Some(notify(repo, &to, &job));
        }
        let _ = fullops_store::write_json(&path(repo, &job.id), &job);
    }
    let skipped: Vec<&TaskKey> = keys.iter().skip(results.len()).collect();
    if ctx.json {
        ctx.print("", json!({ "results": results, "skipped": skipped }));
    } else if !skipped.is_empty() {
        let list: Vec<&str> = skipped.iter().map(|k| k.as_str()).collect();
        println!(
            "멈춰서 남은 과제: {}. 앞의 문제를 푼 뒤 다시 넣습니다.",
            list.join(", ")
        );
    }
    Ok(exit)
}

/// 결과를 lead 세션에 알린다. 실패해도 작업 기록과 `merge --status`에 결과가 남는다.
fn notify(repo: &Repo, to: &str, job: &Job) -> String {
    let body: Vec<String> = job
        .results
        .iter()
        .map(|r| format!("{}: {} {}", r.key, outcome_label(&r.outcome), r.message))
        .chain(
            job.keys
                .iter()
                .skip(job.results.len())
                .map(|k| format!("{k}: 앞에서 멈춰 하지 않음")),
        )
        .collect();
    let argv: Vec<String> = [
        fullops_ext::orca_program().as_str(),
        "orchestration",
        "send",
        "--to",
        to,
        "--type",
        "merge_ready",
        "--subject",
        &format!("fullops 병합 결과 {}", job.id),
        "--body",
        &body.join("\n"),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(60), &[], None);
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
