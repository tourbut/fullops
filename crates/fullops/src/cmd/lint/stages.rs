//! lint 명령의 실행(설계 8.11절 7·8번): 명령 하나, 나눈 시험의 묶음, 단계의 차례.

use super::{line, tenths};
use fullops_core::lint_rules::{LintCommand, LintConfig, tests_run};
use fullops_core::messages::lint as msg;
use fullops_core::model::{LintCommandResult, LintShard, LintStatus, path_text};
use fullops_ext::ProcStatus;
use fullops_store::Repo;
use std::path::Path;
use std::time::{Duration, Instant};

pub fn entry(command: &LintCommand, status: LintStatus, reason: String) -> LintCommandResult {
    LintCommandResult {
        name: command.name.clone(),
        kind: command.kind.clone(),
        run: command.run.clone(),
        cwd: command.cwd.clone(),
        status,
        exit_code: None,
        seconds: 0.0,
        reason,
        output_tail: String::new(),
        log: String::new(),
        shards: Vec::new(),
    }
}

/// stdout 뒤에 stderr를 붙인다. 둘 다 있으면 경계 줄을 둔다: stderr는 시간 순서와 상관없이 끝에 모이므로,
/// 경계가 없으면 끝줄의 stderr를 마지막 단계의 출력으로 잘못 읽는다.
fn joined(mut stdout: String, stderr: &str) -> String {
    if !stdout.is_empty() && !stderr.is_empty() {
        if !stdout.ends_with('\n') {
            stdout.push('\n');
        }
        stdout.push_str("--- stderr ---\n");
    }
    stdout + stderr
}

/// 프로세스 하나의 결과.
struct Ran {
    status: LintStatus,
    exit_code: Option<i32>,
    reason: String,
    seconds: f64,
    output: String,
}

/// 파일은 있는데 띄우지 못한 까닭. `fullops doctor`도 같은 글을 쓴다.
pub const NOT_PROGRAM: &str = "Windows가 바로 띄울 수 없는 파일이다. `.fullops/config/lint.json`의 `run` 앞에 실행기(`node`, `bash`)를 적는다";

/// `argv`를 셸 없이 실행한다(설계 8.11절 8번).
fn spawn(repo: &Repo, command: &LintCommand, argv: &[String], limit: u64) -> Ran {
    // 실행 파일 찾기는 `fullops_ext::run`이 맡는다: PATHEXT를 붙이고 PATH의 상대 항목은 보지 않는다(R2-7)
    let clock = Instant::now();
    // 이 명령이 다시 부르는 `fullops lint`가 부른 쪽의 자리를 기다리지 않게 한다
    let (seat, queue) = line::seated_env(repo);
    let done = fullops_ext::run_until(
        argv,
        &repo.root.join(&command.cwd),
        Duration::from_secs(limit),
        &[(seat, &queue)],
        None,
        &crate::cmd::merge::ahead::stopped,
    );
    let (status, exit_code, reason) = match done.status {
        ProcStatus::Exited(0) => (LintStatus::Passed, Some(0), String::new()),
        // 셸이 명령을 찾지 못한 종료(POSIX 127, Windows cmd 9009)는 코드 실패가 아니라 실행 환경 오류다(LINT-ENV)
        ProcStatus::Exited(code @ (127 | 9009)) => (
            LintStatus::Unrunnable,
            Some(code),
            format!("종료 {code}: 명령을 찾지 못함(실행 환경)"),
        ),
        ProcStatus::Exited(code) => (LintStatus::Failed, Some(code), String::new()),
        ProcStatus::TimedOut => (
            LintStatus::Timeout,
            None,
            format!("제한 시간 {limit}초를 넘겨 프로세스 트리를 끝냄"),
        ),
        ProcStatus::NotFound => (
            LintStatus::Unrunnable,
            None,
            "실행 파일이나 cwd를 찾지 못함".into(),
        ),
        ProcStatus::NotProgram => (LintStatus::Unrunnable, None, NOT_PROGRAM.into()),
    };
    Ran {
        status,
        exit_code,
        reason,
        seconds: tenths(clock.elapsed()),
        output: joined(done.stdout_text(), &done.stderr_text()),
    }
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(count);
    lines[from..].join("\n")
}

/// 묶음을 모두 동시에 돌려 한 명령의 결과로 합친다. 하나라도 통과하지 못하면 통과가 아니다.
/// 모두 시작하지 못했을 때만 실행 환경 탓이다: 일부만 시작하지 못했으면 돌지 않은 시험이 있는 실패다.
fn split(repo: &Repo, command: &LintCommand, shards: u32, limit: u64) -> (Ran, Vec<LintShard>) {
    let clock = Instant::now();
    let ran: Vec<Ran> = std::thread::scope(|scope| {
        let one = |shard| spawn(repo, command, &command.shard_args(shard), limit);
        let handles: Vec<_> = (1..=shards)
            .map(|shard| scope.spawn(move || one(shard)))
            .collect();
        let lost = || Ran {
            status: LintStatus::Unrunnable,
            exit_code: None,
            reason: "실행 중 내부 오류".into(),
            seconds: 0.0,
            output: String::new(),
        };
        let join = |h: std::thread::ScopedJoinHandle<'_, Ran>| h.join().unwrap_or_else(|_| lost());
        handles.into_iter().map(join).collect()
    });
    let list: Vec<LintShard> = (1..)
        .zip(&ran)
        .map(|(shard, ran)| LintShard {
            shard,
            status: ran.status,
            exit_code: ran.exit_code,
            seconds: ran.seconds,
            tests: tests_run(&ran.output),
        })
        .collect();
    let has = |status| list.iter().any(|s| s.status == status);
    let status = if list.iter().all(|s| s.status == LintStatus::Passed) {
        LintStatus::Passed
    } else if list.iter().all(|s| s.status == LintStatus::Unrunnable) {
        LintStatus::Unrunnable
    } else if has(LintStatus::Failed) || has(LintStatus::Unrunnable) {
        LintStatus::Failed
    } else {
        LintStatus::Timeout
    };
    let bad: Vec<(u32, &Ran)> = (1..)
        .zip(&ran)
        .filter(|(_, r)| r.status != LintStatus::Passed)
        .collect();
    let why = bad.iter().map(|(shard, r)| match r.reason.as_str() {
        "" => format!(
            "묶음 {shard}/{shards} 실패(종료 {})",
            r.exit_code.unwrap_or(-1)
        ),
        reason => format!("묶음 {shard}/{shards}: {reason}"),
    });
    let titled = |shard: u32, text: &str| {
        let s = &list[shard as usize - 1];
        let tests = tests_text(s.tests);
        format!(
            "=== 묶음 {shard}/{shards}: {}, 시험 {tests}, {}초 ===\n{text}",
            s.status, s.seconds
        )
    };
    // 로그의 끝에는 막힌 묶음이 오게 한다: 결과에는 끝줄만 남는다
    let (good, rest): (Vec<_>, Vec<_>) = (1..)
        .zip(&ran)
        .partition(|(_, r)| r.status == LintStatus::Passed);
    let output: Vec<String> = good
        .into_iter()
        .chain(rest)
        .map(|(shard, r)| titled(shard, r.output.trim_end()))
        .collect();
    let whole = Ran {
        status,
        exit_code: match status {
            LintStatus::Passed => Some(0),
            _ => bad.iter().find_map(|(_, r)| r.exit_code),
        },
        reason: why.collect::<Vec<_>>().join(", "),
        seconds: tenths(clock.elapsed()),
        output: output.join("\n") + "\n",
    };
    (whole, list)
}

/// 시험 수의 글. 읽지 못했으면 `모름`이다.
pub fn tests_text(tests: Option<u32>) -> String {
    tests.map_or_else(|| "모름".into(), |n| n.to_string())
}

/// 명령 하나를 실행한다. 출력 전체는 `logs/<name>.log`에, 끝 40줄은 결과에 둔다(설계 8.11절 8번).
fn execute(repo: &Repo, logs: &Path, command: &LintCommand, timeout: u64) -> LintCommandResult {
    let limit = command.timeout_seconds.unwrap_or(timeout);
    let (ran, shards) = match command.shards {
        Some(shards) if shards > 1 => split(repo, command, shards, limit),
        _ => (
            spawn(repo, command, &command.shard_args(1), limit),
            Vec::new(),
        ),
    };
    let mut entry = entry(command, ran.status, ran.reason);
    entry.exit_code = ran.exit_code;
    entry.seconds = ran.seconds;
    entry.shards = shards;
    entry.output_tail = last_lines(&ran.output, 40);
    if !ran.output.is_empty() {
        let name: String = command
            .name
            .chars()
            .map(|c| match c {
                c if c.is_alphanumeric() || "_.-".contains(c) => c,
                _ => '_',
            })
            .collect();
        let log = logs.join(format!("{name}.log"));
        if std::fs::create_dir_all(logs)
            .and_then(|()| std::fs::write(&log, &ran.output))
            .is_ok()
        {
            entry.log = path_text(&log);
        }
    }
    entry
}

/// 건너뛰지 않은 명령을 실행해 빈자리를 채운다(설계 8.11절 7번).
/// 시험이 아닌 명령을 차례로 모두 돌리고, 하나라도 실패하면 시험 명령은 건너뛴다. 통과하면 시험 명령을 동시에 돌린다.
pub fn run_stages(
    repo: &Repo,
    logs: &Path,
    config: &LintConfig,
    results: &mut [Option<LintCommandResult>],
) {
    let pending = |results: &[Option<LintCommandResult>], test: bool| -> Vec<usize> {
        (0..results.len().min(config.commands.len()))
            .filter(|&i| results[i].is_none() && config.commands[i].is_test() == test)
            .collect()
    };
    let exec = |i: usize| execute(repo, logs, &config.commands[i], config.timeout_seconds);
    let failed =
        |r: &LintCommandResult| matches!(r.status, LintStatus::Failed | LintStatus::Timeout);
    let mut broke = false;
    for i in pending(results, false) {
        let done = exec(i);
        broke |= failed(&done);
        results[i] = Some(done);
    }
    let tests = pending(results, true);
    if broke || tests.len() < 2 || !config.parallel_tests {
        // 차례로 돌 때는 시험 하나가 실패하면 남은 시험을 건너뛴다
        for i in tests {
            let done = if broke {
                entry(
                    &config.commands[i],
                    LintStatus::Skipped,
                    msg::SKIP_EARLIER.into(),
                )
            } else {
                exec(i)
            };
            broke |= failed(&done);
            results[i] = Some(done);
        }
        return;
    }
    let done: Vec<LintCommandResult> = std::thread::scope(|scope| {
        let handles: Vec<_> = tests
            .iter()
            .map(|&i| (i, scope.spawn(move || exec(i))))
            .collect();
        handles
            .into_iter()
            .map(|(i, handle)| {
                handle.join().unwrap_or_else(|_| {
                    entry(
                        &config.commands[i],
                        LintStatus::Unrunnable,
                        "실행 중 내부 오류".into(),
                    )
                })
            })
            .collect()
    });
    for (i, done) in tests.into_iter().zip(done) {
        results[i] = Some(done);
    }
}

#[cfg(test)]
mod tests {
    use super::joined;

    #[test]
    fn stderr_follows_stdout_after_a_marker_line() {
        assert_eq!(joined("out".into(), "err\n"), "out\n--- stderr ---\nerr\n");
        assert_eq!(joined("out\n".into(), "err"), "out\n--- stderr ---\nerr");
        assert_eq!(joined("out\n".into(), ""), "out\n");
        assert_eq!(joined(String::new(), "err\n"), "err\n");
    }
}
