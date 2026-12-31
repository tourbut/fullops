//! `fullops lint`: lint 실행과 통과 기록(설계 8.11절).

pub(super) mod line;
mod scope;

use crate::assets;
use crate::cli::{CliError, Ctx, EXIT_OK, EXIT_REFUSED};
use crate::hook::changes::own_role;
use fullops_core::config::is_code;
use fullops_core::layout;
use fullops_core::lint_rules::{self as rules, FileChange, LintCommand, LintConfig};
use fullops_core::messages::lint as msg;
use fullops_core::model::{
    DirectPass, HeadRef, Known, LintCommandResult, LintPass, LintProof, LintResult, LintStatus,
    Refusal, RoleKind, Seat, Severity, Sha, TestLevel, path_text,
};
use fullops_ext::{Git, GitCli, ProcStatus};
use fullops_store::StoreError;
use lexopt::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// git을 읽지 못하면 실행 실패(종료 코드 1)다.
const LINT_JSON: &str = layout::lint_json();

fn known<T>(value: Known<T>) -> Result<T, CliError> {
    match value {
        Known::Yes(value) => Ok(value),
        Known::Unknown(why) => Err(CliError::Internal(format!(
            "git 호출이 실패했습니다({why})."
        ))),
    }
}

fn tenths(elapsed: Duration) -> f64 {
    (elapsed.as_secs_f64() * 10.0).round() / 10.0
}

/// `--from`이 없을 때의 시작점: `changed()`의 시작점과 같은 함수다(설계 6.6절 1~3번).
pub(super) fn default_start(ctx: &Ctx, head: &Sha) -> Result<Sha, CliError> {
    use crate::hook::changes::{GitGate, start_candidate, start_point};
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let caller = ctx.caller()?;
    let design = own_role(config, &caller.actor)
        .and_then(|r| config.roles.get(&r))
        .is_some_and(|r| r.kind == RoleKind::Design);
    // 설계 역할의 보고는 바닥부터 리뷰된다(RV-09): 다시 배정된 세션의 anchor로 좁히면 반려된 앞 세션의 커밋을 덮지 못한다
    let anchor = caller.session.and_then(|s| s.anchor).filter(|_| !design);
    let candidate = start_candidate(repo, config, &caller.actor, anchor);
    let mut gate = GitGate::cli(repo.root.clone());
    start_point(&mut gate, head, &config.base_ref(), candidate)
        .yes()
        .ok_or_else(|| {
            CliError::Usage("lint의 기준을 정할 수 없습니다. `--from <ref>`를 줍니다.".into())
        })
}

fn entry(command: &LintCommand, status: LintStatus, reason: String) -> LintCommandResult {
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

/// 명령 하나를 셸 없이 실행한다. 출력 전체는 `logs/<name>.log`에, 끝 40줄은 결과에 둔다(설계 8.11절 8번).
fn execute(
    repo: &fullops_store::Repo,
    logs: &Path,
    command: &LintCommand,
    timeout: u64,
) -> LintCommandResult {
    let seconds = command.timeout_seconds.unwrap_or(timeout);
    // 실행 파일 찾기는 `fullops_ext::run`이 맡는다: PATHEXT를 붙이고 PATH의 상대 항목은 보지 않는다(R2-7)
    let argv = command.run.clone();
    let clock = Instant::now();
    // 이 명령이 다시 부르는 `fullops lint`가 부른 쪽의 자리를 기다리지 않게 한다
    let (seat, queue) = line::seated_env(repo);
    let done = fullops_ext::run_until(
        &argv,
        &repo.root.join(&command.cwd),
        Duration::from_secs(seconds),
        &[(seat, &queue)],
        None,
        &super::merge::ahead::stopped,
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
            format!("제한 시간 {seconds}초를 넘겨 프로세스 트리를 끝냄"),
        ),
        ProcStatus::NotFound => (
            LintStatus::Unrunnable,
            None,
            "실행 파일이나 cwd를 찾지 못함".into(),
        ),
    };
    let mut entry = entry(command, status, reason);
    entry.exit_code = exit_code;
    entry.seconds = tenths(clock.elapsed());
    let output = joined(done.stdout_text(), &done.stderr_text());
    let lines: Vec<&str> = output.lines().collect();
    entry.output_tail = lines
        .get(lines.len().saturating_sub(40)..)
        .unwrap_or_default()
        .join("\n");
    if !output.is_empty() {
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
            .and_then(|()| std::fs::write(&log, &output))
            .is_ok()
        {
            entry.log = path_text(&log);
        }
    }
    entry
}

/// 건너뛰지 않은 명령을 실행해 빈자리를 채운다(설계 8.11절 7번).
/// 시험이 아닌 명령을 차례로 모두 돌리고, 하나라도 실패하면 시험 명령은 건너뛴다. 통과하면 시험 명령을 동시에 돌린다.
fn run_stages(
    repo: &fullops_store::Repo,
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

fn human(result: &LintResult) -> String {
    let mut lines = Vec::new();
    for c in &result.commands {
        let note = match c.status {
            LintStatus::Skipped => format!(" (건너뜀: {})", c.reason),
            _ if c.kind == "rule" => String::new(),
            _ => format!(" ({}초)", c.seconds),
        };
        lines.push(format!(
            "[{}] {}: {}{note}",
            c.status,
            c.name,
            c.run.join(" ")
        ));
        if matches!(
            c.status,
            LintStatus::Failed | LintStatus::Timeout | LintStatus::Unrunnable
        ) {
            lines.extend(
                [&c.reason, &c.output_tail]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .cloned(),
            );
            if !c.log.is_empty() {
                lines.push(format!("전체 출력: {}", c.log));
            }
        }
    }
    for f in &result.findings {
        let line = f.line.map(|n| format!(":{n}")).unwrap_or_default();
        let place = format!("{}{line}", f.path);
        let parts = [
            f.severity.as_str(),
            &f.code,
            &place,
            &f.message,
            &f.suggestion,
        ];
        lines.push(
            parts
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    lines.push(format!(
        "{}: head {} / ERROR {} / WARNING {} / 실행 불가 {}",
        if result.passed { "통과" } else { "미통과" },
        result.head.short(12),
        result.errors,
        result.warnings,
        result.unrunnable
    ));
    lines.join("\n")
}

struct Options {
    from: Option<String>,
    raise: Option<TestLevel>,
    out: Option<PathBuf>,
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut from, mut raise, mut out) = (None, None, None);
    while let Some(arg) = args.next()? {
        match arg {
            Long("from") => from = Some(args.value()?.string()?),
            Long("level") => {
                let text = args.value()?.string()?;
                raise = Some(TestLevel::parse(&text).ok_or_else(|| {
                    CliError::Usage(format!(
                        "--level은 minimal·lite·standard·full·exhaustive 가운데 하나입니다: {text}"
                    ))
                })?);
            }
            Long("out") => out = Some(PathBuf::from(args.value()?)),
            // 검사하지 않는다: 기다리는 검사를 앞에 세운다
            Long("first") => {
                let key = args.value()?.string()?;
                let moved = line::put_first(ctx, &key)?;
                let text = match moved {
                    0 => format!("{key}: 기다리는 검사가 없습니다."),
                    _ => format!("{key}: 기다리는 검사를 앞에 세웠습니다."),
                };
                ctx.print(&text, serde_json::json!({ "key": key, "moved": moved }));
                return Ok(EXIT_OK);
            }
            other => return Err(other.unexpected().into()),
        }
    }
    let options = Options { from, raise, out };
    let mut seat = None;
    // 차례를 기다리는 동안 커밋이나 작업 폴더가 바뀌었으면 자리를 쥔 채 처음부터 다시 셈한다
    loop {
        if let Some(code) = check(ctx, &options, &mut seat)? {
            return Ok(code);
        }
    }
}

/// 한 번의 검사. 기다리는 동안 검사할 글이 바뀌었으면 `None`이다.
fn check(
    ctx: &Ctx,
    Options { from, raise, out }: &Options,
    seat: &mut Option<fullops_store::queue::Place>,
) -> Result<Option<u8>, CliError> {
    let repo = ctx.repo()?;
    // 리뷰 사본은 읽기 전용이다(설계 8.9절): 설치된 의존성이 없어 명령이 환경 탓에 실패하고, 실행 산출물이 사본을 더럽혀 정리를 막는다
    if ctx.caller()?.actor.seat == Seat::Reviewer {
        crate::usage::set_reason("review-copy".into());
        return Err(CliError::Refused(vec![Refusal {
            rule: "LINT",
            reason: msg::reason("LINT-SNAPSHOT", &[]).unwrap_or_default(),
            escape: "lint 증거는 Review folder의 `lint.json`(구현자의 결과 사본)으로 봅니다. 없거나 head를 덮지 못하면 finding으로 남깁니다.".into(),
            exit: EXIT_REFUSED,
        }]));
    }
    let git = GitCli::cli(repo.root.clone());

    // 1. 깨끗한 작업 트리와 기준
    // 기록 경로(6.6절)의 미커밋 변경은 검사 대상이 아니다. 리뷰 뒤 lead 체크아웃에는 미커밋 리뷰 파일이 있다(M-07)
    let mut dirty = known(git.status(None))?;
    dirty.retain(|e| !layout::is_record(&e.path));
    if !dirty.is_empty() {
        let files: Vec<&str> = dirty.iter().take(3).map(|e| e.path.as_str()).collect();
        crate::usage::set_reason("dirty-tree".into());
        return Err(CliError::Refused(vec![Refusal {
            rule: "LINT",
            reason: msg::reason("LINT", &[files.join(", ")]).unwrap_or_default(),
            escape: "커밋한 뒤 다시 실행합니다. 통과 뒤 완료 기록만 바꾼 커밋은 다시 돌리지 않아도 됩니다.".into(),
            exit: EXIT_REFUSED,
        }]));
    }
    let head = known(git.rev_parse("HEAD^{commit}"))?;
    let base = match from {
        Some(from) => git
            .rev_parse(&format!("{from}^{{commit}}"))
            .yes()
            .ok_or_else(|| CliError::Usage(format!("--from {from}을 커밋으로 풀 수 없습니다.")))?,
        None => default_start(ctx, &head)?,
    };

    // 2. 잠금과 이전 결과 지우기
    let dir = repo.lint_dir();
    let _lock =
        fullops_store::lock::acquire(&dir.join("lock"), Duration::ZERO).map_err(|e| match e {
            StoreError::LockBusy => CliError::Internal(
                "이 체크아웃의 lint가 실행 중입니다. 끝난 뒤 다시 실행합니다.".into(),
            ),
            other => other.into(),
        })?;
    let logs = dir.join("logs");
    for stale in ["result.json", "pass.json"] {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    let _ = std::fs::remove_dir_all(&logs);
    let (started_at, clock) = (fullops_store::now(), Instant::now());

    // 3. 기준 시점의 설정. 브랜치가 스스로 규칙을 느슨하게 하지 못한다
    let mb = known(git.merge_base(base.as_str(), head.as_str()))?;
    let at = |rev: &Sha, path: &str| (rev.as_str().to_string(), path.to_string());
    let settings = known(git.show_blobs(&[
        at(&mb, LINT_JSON),
        at(&mb, layout::config_toml()),
        at(&head, LINT_JSON),
        at(&head, layout::deliverables_index()),
    ]))?;
    let bytes = |i: usize| settings.get(i).and_then(|blob| blob.as_deref());
    let text = |i: usize| bytes(i).map(|b| String::from_utf8_lossy(b).into_owned());
    let lint_json = text(0);
    let config =
        rules::parse_lint_config(lint_json.as_deref(), assets::LINT_JSON).map_err(|e| {
            CliError::Internal(format!(
                "기준 시점({})의 lint.json을 쓸 수 없습니다: {e}",
                mb.short(12)
            ))
        })?;
    let baseline = fullops_store::baseline(text(1).as_deref());
    if baseline.fell_back {
        ctx.note("기준 시점 설정을 읽지 못해 기본값을 썼다.");
    }
    let exclude = rules::lint_excludes(lint_json.as_deref(), assets::LINT_JSON);
    let doc_exclude = rules::doc_excludes(lint_json.as_deref(), assets::LINT_JSON);
    let config_sha256 = rules::config_sha256(bytes(0), assets::LINT_JSON);
    let level = raise.map_or(baseline.test_level, |l| l.max(baseline.test_level));
    let index = rules::parse_deliverable_index(&text(3).unwrap_or_default());
    let mut findings = Vec::new();
    if bytes(0) != bytes(2) {
        findings.push(rules::config_finding("LINT-001", LINT_JSON));
    }

    // 4. 바뀐 파일과 추가된 줄
    // 추가 줄은 git의 diff에서 얻는다. git이 그 파일의 diff를 내지 않았는데 글이 다르면 아래에서 모든 줄을 추가된 것으로 본다
    let items = known(git.name_status(mb.as_str(), head.as_str()))?;
    let added = rules::added_lines(&known(git.diff_u0(mb.as_str(), head.as_str()))?);
    let old_path = |item: &fullops_ext::NameStatus| match item.status {
        'A' => None,
        _ => Some(item.old_path.clone().unwrap_or_else(|| item.path.clone())),
    };
    let mut wanted = Vec::new();
    for item in items.iter().filter(|i| i.status != 'D') {
        wanted.push(at(&head, &item.path));
        if let (Some(old), false) = (old_path(item), exclude.is_match(&item.path)) {
            wanted.push(at(&mb, &old));
        }
    }
    // NUL이 든 바이너리와 blob이 아닌 것(서브모듈)은 내용 검사를 건너뛴다
    let contents: HashMap<(String, String), String> = wanted
        .iter()
        .cloned()
        .zip(known(git.show_blobs(&wanted))?)
        .filter_map(|(key, blob)| {
            let blob = blob.filter(|b| !b.contains(&0))?;
            Some((key, String::from_utf8_lossy(&blob).into_owned()))
        })
        .collect();

    // 9. 내장 검사와 정규식 규칙
    let (regex_rules, broken) = rules::compile_rules(&config.rules);
    let (mut added_total, mut changed, mut code_changed) = (0u32, Vec::new(), false);
    for item in &items {
        let deleted = item.status == 'D';
        let old_path = old_path(item);
        let paths: Vec<&str> = old_path
            .as_deref()
            .into_iter()
            .chain((!deleted).then_some(item.path.as_str()))
            .collect();
        changed.extend(paths.iter().map(|p| p.to_string()));
        code_changed |= paths.iter().any(|p| is_code(p, &baseline.code, &exclude));
        let new = contents
            .get(&at(&head, &item.path))
            .filter(|_| !deleted)
            .map(String::as_str);
        if let Some(new) = new.filter(|_| !doc_exclude.is_match(&item.path)) {
            findings.extend(rules::doc_findings(&item.path, new, &index));
        }
        if exclude.is_match(&item.path) {
            continue;
        }
        findings.extend(rules::dependency_finding(&item.path, &paths));
        if deleted {
            findings.extend(rules::deleted_test_finding(&item.path));
            continue;
        }
        // 기준 시점의 글이 바이너리(UTF-16 등)였으면 새 파일처럼 검사한다
        let old = old_path
            .as_ref()
            .and_then(|path| contents.get(&at(&mb, path)))
            .map(String::as_str);
        let Some(new) = new else { continue };
        let lines = match added.get(&item.path) {
            Some(lines) => lines.clone(),
            // 속성·설정이 diff를 가렸거나 옛 글이 바이너리였다: 검사하지 못한 줄을 통과로 치지 않는다
            None if old != Some(new) => (1..=new.lines().count() as u32).collect(),
            None => Vec::new(),
        };
        added_total += lines.len() as u32;
        let change = FileChange {
            path: &item.path,
            old,
            new,
            added: &lines,
        };
        findings.extend(rules::check_file(
            &change,
            &config,
            &regex_rules,
            &baseline.code,
        ));
    }
    findings.extend(rules::diff_size_finding(
        added_total,
        config.size.max_diff_added,
    ));
    // QA-001·QA-002: 바뀐 QA 폴더의 증거. 이미지의 장 수와 크기는 검사 대상 커밋의 tree에서 읽는다
    let qa_changed: Vec<&str> = items
        .iter()
        .filter(|item| item.status != 'D' && rules::qa_evidence(&item.path).is_some())
        .map(|item| item.path.as_str())
        .collect();
    if !qa_changed.is_empty() {
        let keys: Vec<&str> = qa_changed
            .iter()
            .filter_map(|p| rules::qa_evidence(p))
            .collect();
        let tree = known(git.ls_tree(head.as_str()))?;
        let images: Vec<_> = tree
            .iter()
            .filter(|e| rules::qa_image(&e.path))
            .filter(|e| rules::qa_evidence(&e.path).is_some_and(|key| keys.contains(&key)))
            .collect();
        let oids: Vec<String> = images.iter().map(|e| e.oid.clone()).collect();
        let sizes = known(git.blob_prefixes(&oids, 1))?;
        let images: Vec<(String, u64)> = images
            .iter()
            .zip(sizes)
            .map(|(e, blob)| (e.path.clone(), blob.map_or(0, |(size, _)| size)))
            .collect();
        findings.extend(rules::qa_findings(&qa_changed, &images));
    }

    // 6~8. 명령 선택과 실행
    // 문서 머리글 오류는 어차피 미통과다: 오래 걸리는 명령을 돌리지 않고 바로 알린다
    let bad_docs = findings
        .iter()
        .any(|f| f.severity == Severity::Error && matches!(f.code.as_str(), "DOC-002" | "DOC-003"));
    // 기본 브랜치를 합친 과제는 `paths`를 과제의 변경에만 견준다. `--level`은 전체를 다시 볼 때라 좁히지 않는다
    let narrow = raise.is_none() && config.commands.iter().any(|c| c.paths.is_some());
    let own = narrow
        .then(|| scope::merged_from(repo, &git, ctx.config().ok()?, &mb, &head))
        .flatten()
        .and_then(|from| {
            let items = git.name_status(from.as_str(), head.as_str()).yes()?;
            let both = |i: fullops_ext::NameStatus| i.old_path.into_iter().chain([i.path]);
            Some((from, items.into_iter().flat_map(both).collect::<Vec<_>>()))
        });
    let paths_from = own.as_ref().map(|(from, _)| from.clone());
    let changed = own.map_or(changed, |(_, names)| names);
    let mut results: Vec<Option<LintCommandResult>> = config
        .commands
        .iter()
        .map(|command| {
            rules::skip_reason(command, level, &changed, code_changed)
                .map(|reason| match &paths_from {
                    Some(from) if reason == msg::SKIP_PATHS => {
                        format!("{reason}(합친 기본 브랜치 {} 뒤의 변경)", from.short(12))
                    }
                    _ => reason,
                })
                .or_else(|| bad_docs.then(|| msg::SKIP_DOCS.into()))
                .map(|reason| entry(command, LintStatus::Skipped, reason))
        })
        .collect();
    let mut waited = Duration::ZERO;
    if seat.is_none() && results.iter().any(Option::is_none) {
        let role = ctx.config().ok().zip(ctx.caller().ok());
        let role = role.and_then(|(config, caller)| own_role(config, &caller.actor));
        let who = vec![line::name(ctx, role.as_ref())];
        let queued = Instant::now();
        *seat = line::take(ctx, who, false, &super::merge::ahead::stopped)?;
        waited = queued.elapsed();
        let same = known(git.rev_parse("HEAD^{commit}"))? == head;
        let left = known(git.status(None))?;
        if !same || left.iter().any(|e| !layout::is_record(&e.path)) {
            return Ok(None);
        }
    }
    run_stages(repo, &logs, &config, &mut results);
    let mut commands: Vec<LintCommandResult> = results.into_iter().flatten().collect();
    for (command, done) in config.commands.iter().zip(&commands) {
        if done.status != LintStatus::Skipped {
            findings.extend(rules::slow_finding(command, done.seconds, LINT_JSON));
        }
        if matches!(done.status, LintStatus::Passed | LintStatus::Failed) {
            let limit = command.timeout_seconds.unwrap_or(config.timeout_seconds);
            let near = rules::limit_finding(command, done.seconds, limit, LINT_JSON);
            findings.extend(near);
        }
    }
    if config.commands.is_empty() {
        findings.push(rules::config_finding("LINT-000", LINT_JSON));
    }
    // 시작조차 못 한 등록 명령은 코드 실패와 가른다. `merge`는 이것만 있으면 병합을 되돌리지 않는다(M-07)
    let unstarted: Vec<&str> = commands
        .iter()
        .filter(|c| c.status == LintStatus::Unrunnable)
        .map(|c| c.name.as_str())
        .collect();
    if !unstarted.is_empty() {
        findings.push(rules::env_finding(&unstarted.join(", "), LINT_JSON));
    }
    // 컴파일하지 못한 정규식 규칙은 실행 불가 한 건으로 센다
    commands.extend(broken.into_iter().map(|(code, error)| LintCommandResult {
        reason: format!("정규식 규칙 {code}를 컴파일하지 못함: {error}"),
        name: code,
        kind: "rule".into(),
        run: Vec::new(),
        cwd: String::new(),
        status: LintStatus::Unrunnable,
        exit_code: None,
        seconds: 0.0,
        output_tail: String::new(),
        log: String::new(),
    }));

    // 10~12. 결과와 통과 기록
    let count = |statuses: &[LintStatus]| {
        commands
            .iter()
            .filter(|c| statuses.contains(&c.status))
            .count() as u32
    };
    let severity = |s: Severity| findings.iter().filter(|f| f.severity == s).count() as u32;
    let errors = severity(Severity::Error) + count(&[LintStatus::Failed, LintStatus::Timeout]);
    let (warnings, unrunnable) = (
        severity(Severity::Warning),
        count(&[LintStatus::Unrunnable]),
    );
    let result = LintResult {
        v: 1,
        base,
        merge_base: mb,
        head,
        config_sha256,
        test_level: level,
        started_at,
        seconds: tenths(clock.elapsed().saturating_sub(waited)),
        commands,
        findings,
        errors,
        warnings,
        unrunnable,
        passed: errors == 0 && unrunnable == 0,
    };
    crate::usage::lint(
        repo,
        result.findings.iter().map(|f| f.code.as_str()),
        result
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .map(|f| f.code.as_str()),
        result.commands.iter().map(|c| c.status.as_str()),
        result.passed,
    );
    if !result.passed {
        // 사유: 실패한 error finding의 규칙 ID와 실패·시간 초과·실행 불가 명령의 상태
        let codes = result
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .map(|f| crate::usage::code_name(&f.code));
        let statuses = result
            .commands
            .iter()
            .map(|c| c.status.as_str())
            .filter(|s| matches!(*s, "failed" | "timeout" | "unrunnable"));
        crate::usage::set_reason(crate::usage::bundle(codes.chain(statuses)));
    }
    let result_path = dir.join("result.json");
    fullops_store::write_json(&result_path, &result)?;
    // 다음 실행이 logs/를 지우므로 실패한 실행은 따로 남긴다(흔들리는 검사를 뒤에 추적한다). 통과 실행은 건드리지 않는다
    let last_fail = (!result.passed).then(|| keep_failure(&dir, &logs, &result_path));
    if let Some(out) = out {
        fullops_store::write_json(out, &result)?;
    }
    if result.passed {
        let tree = known(git.rev_parse(&format!("{}^{{tree}}", result.head)))?;
        // 검사하는 동안 커밋이 바뀌었거나 명령이 파일을 고쳤으면 검사한 글이 이 커밋의 글이라고 할 수 없다
        let still = git.rev_parse("HEAD^{commit}").yes().as_ref() == Some(&result.head);
        let status = git.status(None).yes();
        let clean = still && status.is_some_and(|s| s.iter().all(|e| layout::is_record(&e.path)));
        let pass = LintPass {
            v: 1,
            base: result.merge_base.clone(),
            head: result.head.clone(),
            tree,
            config_sha256: result.config_sha256.clone(),
            test_level: level,
            at: fullops_store::now(),
        };
        let proof = LintProof {
            pass,
            clean,
            paths_from: paths_from.clone(),
        };
        fullops_store::write_json(&dir.join("pass.json"), &proof)?;
        // 기록을 못 적어도 검사 결과는 그대로다
        if note_direct(ctx, &proof.pass).is_err() {
            ctx.note("이 통과를 공용 기록(`state.json`)에 적지 못했습니다. 검사 결과에는 영향이 없습니다.");
        }
    }
    let mut fields = serde_json::to_value(&result)
        .map_err(|e| CliError::Internal(format!("결과를 JSON으로 쓰지 못했습니다: {e}")))?;
    fields["ok"] = result.passed.into();
    fields["result"] = path_text(&result_path).into();
    if let Some(from) = &paths_from {
        fields["paths_from"] = from.as_str().into();
    }
    let mut text = human(&result);
    if let Some(kept) = &last_fail {
        fields["last_fail"] = path_text(kept).into();
        text.push_str(&format!(
            "\n실패 기록: {} (다음 실행이 지우지 않는다)",
            path_text(kept)
        ));
    }
    ctx.print(&text, fields);
    Ok(Some(if result.passed { EXIT_OK } else { EXIT_REFUSED }))
}

/// 역할 없이 작업한 체크아웃(PR로 바로 올리는 변경)의 통과를 `state.json`에 남긴다. 역할이 있으면 `fullops done`이 남긴다.
/// 기본 브랜치의 lint는 병합 확인이라 적지 않는다.
fn note_direct(ctx: &Ctx, pass: &LintPass) -> Result<(), CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let branch = match fullops_store::head(repo) {
        Ok(HeadRef::Branch(name)) => Some(name),
        _ => None,
    };
    if own_role(config, &ctx.caller()?.actor).is_some()
        || branch.as_ref() == Some(&config.base)
        || pass.head == pass.base
    {
        return Ok(());
    }
    let line = DirectPass {
        branch,
        base: pass.base.clone(),
        head: pass.head.clone(),
        test_level: pass.test_level,
        at: pass.at,
        extra: Default::default(),
    };
    ctx.update_state(None, |state| state.add_lint_pass(line))?;
    ctx.note("이 통과를 공용 기록(`state.json`의 `lint_passes`)에 남겼습니다. 리뷰나 완료 보고를 한 것은 아닙니다.");
    Ok(())
}

/// 실패한 실행의 결과와 명령 로그를 `last-fail/`에 옮겨 둔다(앞 실패 기록은 바꾼다). 복사하지 못한 파일은 건너뛴다.
fn keep_failure(dir: &Path, logs: &Path, result: &Path) -> std::path::PathBuf {
    let kept = dir.join("last-fail");
    let _ = std::fs::remove_dir_all(&kept);
    let _ = std::fs::create_dir_all(&kept);
    let _ = std::fs::copy(result, kept.join("result.json"));
    for entry in std::fs::read_dir(logs).into_iter().flatten().flatten() {
        let _ = std::fs::copy(entry.path(), kept.join(entry.file_name()));
    }
    kept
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
