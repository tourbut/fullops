//! lint 명령의 실행: 명령마다의 제한 시간, 시험 나누기, 레포 단위 대기열.

use fullops_store::queue;
use fullops_testkit::{Run, Sandbox, Setup};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// macOS와 Linux에는 `python3`만 있을 수 있다.
const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// 기본 브랜치에 lint 설정을 두고 `dev`가 코드 하나를 커밋한 레포.
fn repo(lint: Value) -> Sandbox {
    let sb = Sandbox::with(&Setup::default());
    commit(&sb, "lead", ".fullops/config/lint.json", &lint.to_string());
    sb.git_ok(&sb.path("dev"), &["merge", "-q", "main"]);
    commit(&sb, "dev", "src/a.py", "print(1)\n");
    sb
}

fn commit(sb: &Sandbox, who: &str, path: &str, text: &str) {
    let root = sb.path(who);
    sb.write(&root.join(path), text);
    sb.git_ok(&root, &["add", "-A"]);
    sb.git_ok(&root, &["commit", "-q", "-m", path]);
}

fn lint(sb: &Sandbox) -> Value {
    let run = sb.cli(&sb.path("dev"), &["lint", "--from", "main", "--json"]);
    serde_json::from_str(run.stdout.trim())
        .unwrap_or_else(|e| panic!("{e}: {} / {}", run.stdout, run.stderr))
}

/// 명령에 적은 제한 시간이 레포 전체 값을 이긴다.
#[test]
fn a_command_has_its_own_time_limit() {
    let nap = |name: &str, seconds: &str| json!({ "name": name, "run": [PYTHON, "-c", format!("import time; time.sleep({seconds})")] });
    let mut own = nap("own", "1.5");
    own["timeout_seconds"] = json!(60);
    let sb = repo(
        json!({ "schema_version": 1, "timeout_seconds": 1, "commands": [own, nap("repo", "30")] }),
    );
    let out = lint(&sb);
    let status = |i: usize| out["commands"][i]["status"].clone();
    assert_eq!((status(0), status(1)), (json!("passed"), json!("timeout")));
    // 시간 초과는 이미 실패라 LINT-003을 겹쳐 내지 않는다
    assert!(!out["findings"].to_string().contains("LINT-003"), "{out}");
}

/// 이 레포의 대기열 폴더.
fn line(sb: &Sandbox) -> PathBuf {
    let repo = fullops_store::discover(&sb.path("dev")).unwrap().unwrap();
    repo.shared().join("lint-queue")
}

fn until(what: &str, done: impl Fn() -> bool) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed().as_secs() < 60, "{what}을 기다리다 끝났다");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn check(sb: &Sandbox, env: &[(&str, &str)]) -> Run {
    sb.fullops(
        &sb.path("dev"),
        &["lint", "--from", "main", "--json"],
        env,
        b"",
    )
}

/// 한 번에 도는 검사의 최대 수. 명령이 시작할 때 `+`, 끝날 때 `-`를 적는다.
fn busiest(slots: Option<u32>) -> usize {
    let roles = ["dev", "web"].map(|r| (r.to_string(), "worker".to_string()));
    let sb = Sandbox::with(&Setup {
        roles: roles.into(),
        ..Setup::default()
    });
    let log = sb.path("runs.txt");
    let code = format!(
        "import time\nopen(r'{0}','a').write('+')\ntime.sleep(1)\nopen(r'{0}','a').write('-')",
        log.display()
    );
    let lint = json!({ "schema_version": 1, "commands": [{ "name": "nap", "run": [PYTHON, "-c", code] }] });
    commit(&sb, "lead", ".fullops/config/lint.json", &lint.to_string());
    if let Some(slots) = slots {
        let toml = sb.path("lead").join(fullops_core::layout::config_toml());
        let text = std::fs::read_to_string(&toml).unwrap();
        let text = format!("{text}\n[test]\nlint_slots = {slots}\n");
        commit(&sb, "lead", fullops_core::layout::config_toml(), &text);
    }
    for who in ["dev", "web"] {
        sb.git_ok(&sb.path(who), &["merge", "-q", "main"]);
        commit(&sb, who, "src/a.py", "print(1)\n");
    }
    commit(&sb, "lead", "src/b.py", "print(1)\n");
    std::thread::scope(|s| {
        for who in ["dev", "web", "lead"] {
            let sb = &sb;
            s.spawn(move || {
                let run = sb.cli(&sb.path(who), &["lint", "--from", "HEAD~1"]);
                assert_eq!(run.code, Some(0), "{who}: {}{}", run.stdout, run.stderr);
            });
        }
    });
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.len(), 6, "{text}");
    let (mut now, mut most) = (0usize, 0);
    for c in text.chars() {
        now = if c == '+' { now + 1 } else { now - 1 };
        most = most.max(now);
    }
    most
}

/// 세 워크트리에서 함께 불러도 `lint_slots`(적지 않으면 1)를 넘지 않는다.
#[test]
fn checks_of_all_worktrees_share_the_slots() {
    assert_eq!(busiest(None), 1);
    assert!(busiest(Some(2)) <= 2);
}

/// 기다린 시간은 제한 시간과 결과의 초에 들지 않는다. 기다리는 동안 새로 커밋한 글을 검사한다. status가 한 줄로 알린다.
#[test]
fn a_waiting_check_is_shown_and_checks_the_latest_commit() {
    let mut fast = json!({ "name": "fast", "run": ["git", "--version"] });
    fast["timeout_seconds"] = json!(2);
    let sb = repo(json!({ "schema_version": 1, "commands": [fast] }));
    let held = queue::join(&line(&sb), vec!["B-2".into()], true).unwrap();
    assert!(held.start(1).unwrap().is_none());
    let run = std::thread::scope(|s| {
        let waiting = s.spawn(|| check(&sb, &[]));
        until("줄 서기", || queue::list(&line(&sb)).len() == 2);
        let status = sb.cli(&sb.path("lead"), &["status"]);
        assert!(
            status.stderr.contains("검사 대기열: 도는 중 B-2 병합"),
            "{}",
            status.stderr
        );
        assert!(
            status.stderr.contains("기다림 fullops/dev"),
            "{}",
            status.stderr
        );
        commit(&sb, "dev", "src/b.py", "print(2)\n");
        std::thread::sleep(Duration::from_secs(3));
        assert!(!waiting.is_finished());
        drop(held);
        waiting.join().unwrap()
    });
    let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(run.code, Some(0), "{out}");
    assert!(
        run.stderr.contains("검사 대기열에서 기다립니다"),
        "{}",
        run.stderr
    );
    let head = sb.git_ok(&sb.path("dev"), &["rev-parse", "HEAD"]);
    assert_eq!(out["head"], json!(head));
    assert!(out["seconds"].as_f64().unwrap() < 3.0, "{}", out["seconds"]);
    assert!(queue::list(&line(&sb)).is_empty());
}

/// 줄을 건너뛰는 표시는 차례만 바꾼다: 검사는 그대로 돌고 실패는 실패다. 다른 레포의 표시는 듣지 않는다.
#[test]
fn a_seat_marker_skips_the_line_but_never_the_check() {
    let lint = json!({ "schema_version": 1, "commands": [{ "name": "bad", "run": ["git", "no-such-subcommand"] }] });
    let sb = repo(lint);
    let held = queue::join(&line(&sb), vec!["B-2".into()], true).unwrap();
    assert!(held.start(1).unwrap().is_none());
    let here = line(&sb).to_string_lossy().into_owned();
    let run = check(&sb, &[("FULLOPS_LINT_SEAT", &here)]);
    let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(
        (run.code, &out["passed"]),
        (Some(2), &json!(false)),
        "{out}"
    );
    assert_eq!(out["commands"][0]["status"], json!("failed"));
    let dev = fullops_store::discover(&sb.path("dev")).unwrap().unwrap();
    assert!(!dev.lint_dir().join("pass.json").exists());

    let other = sb.path("elsewhere").to_string_lossy().into_owned();
    std::thread::scope(|s| {
        let waiting = s.spawn(|| check(&sb, &[("FULLOPS_LINT_SEAT", &other)]));
        until("줄 서기", || queue::list(&line(&sb)).len() == 2);
        drop(held);
        assert_eq!(waiting.join().unwrap().code, Some(2));
    });
}

/// 검사하던 프로세스를 죽여도 자리가 잠긴 채 남지 않는다. 돌릴 명령이 없는 검사는 줄을 서지 않는다.
#[test]
fn a_killed_check_frees_its_seat() {
    let nap = json!({ "name": "nap", "run": [PYTHON, "-c", "import time; time.sleep(20)"], "paths": ["src/a.py"] });
    let quick = json!({ "name": "quick", "run": ["git", "--version"], "paths": ["src/b.py"] });
    let sb = repo(json!({ "schema_version": 1, "commands": [nap, quick] }));
    let mut cmd = sb.command(fullops_testkit::bin("fullops"), &sb.path("dev"));
    let mut child = cmd.args(["lint", "--from", "main"]).spawn().unwrap();
    until("시작", || {
        queue::list(&line(&sb))
            .iter()
            .any(|t| t.started_at.is_some())
    });
    // 도는 검사가 있어도 돌릴 명령이 없으면 바로 끝난다
    commit(&sb, "lead", "docs/a.md", "# 글\n");
    let docs = sb.cli(&sb.path("lead"), &["lint", "--from", "HEAD~1"]);
    assert_eq!(docs.code, Some(0), "{}{}", docs.stdout, docs.stderr);
    child.kill().unwrap();
    child.wait().unwrap();
    commit(&sb, "lead", "src/b.py", "print(1)\n");
    let next = sb.cli(&sb.path("lead"), &["lint", "--from", "HEAD~1"]);
    assert_eq!(next.code, Some(0), "{}{}", next.stdout, next.stderr);
}

/// `{shard}`가 `bad`면 `how`로 끝나고 나머지는 시험 3개를 통과한 것처럼 적는 명령.
fn sharded(bad: &str, how: &str) -> Value {
    let code = format!(
        "import sys,time\nif sys.argv[1] == '{bad}': {how}\nprint(sys.argv[1], 'of', sys.argv[2])\nprint('3 passed in 0.01s')"
    );
    json!({ "schema_version": 1, "timeout_seconds": 5, "commands": [
        { "name": "unit", "kind": "test", "shards": 3, "run": [PYTHON, "-c", code, "{shard}", "{shards}"] }] })
}

/// 묶음을 모두 돌려 한 명령의 결과로 합치고, 묶음마다의 시험 수를 남긴다. 읽지 못한 수는 지어내지 않는다.
#[test]
fn shards_are_joined_into_one_result() {
    let sb = repo(sharded("2", "sys.exit(print('end'))"));
    let out = lint(&sb);
    let unit = &out["commands"][0];
    assert_eq!(
        (&out["passed"], &unit["status"]),
        (&json!(true), &json!("passed")),
        "{out}"
    );
    let shards = unit["shards"].as_array().unwrap();
    let tests: Vec<_> = shards
        .iter()
        .map(|s| (s["shard"].clone(), s["tests"].clone()))
        .collect();
    assert_eq!(
        tests,
        [
            (json!(1), json!(3)),
            (json!(2), Value::Null),
            (json!(3), json!(3))
        ]
    );
    let log = std::fs::read_to_string(unit["log"].as_str().unwrap()).unwrap();
    assert!(log.contains("묶음 2/3: passed, 시험 모름"), "{log}");
    assert!(log.contains("1 of 3") && log.contains("3 of 3"), "{log}");
}

/// 시험을 하나도 돌리지 않은 묶음은 알리기만 한다. 수를 읽지 못한 묶음은 0으로 치지 않는다.
#[test]
fn a_shard_without_tests_is_warned_but_passes() {
    let warned = |how: &str| {
        let out = lint(&repo(sharded("2", how)));
        assert_eq!(out["passed"], json!(true), "{out}");
        let found = out["findings"].as_array().unwrap();
        let mut found = found.iter().filter(|f| f["code"] == "LINT-004");
        found.next().cloned()
    };
    let found = warned("sys.exit(print('no tests ran in 0.01s'))").unwrap();
    assert_eq!(found["severity"], json!("WARNING"));
    assert!(found["message"].as_str().unwrap().contains("묶음 2"));
    assert_eq!(warned("sys.exit(print('end'))"), None);
}

/// 묶음 하나라도 실패하거나 시간을 넘기거나 시작하지 못하면 명령 전체가 통과가 아니다.
#[test]
fn one_bad_shard_fails_the_command() {
    let cases = [
        ("sys.exit(1)", "failed", json!(1), "묶음 2/3 실패"),
        ("time.sleep(30)", "timeout", Value::Null, "제한 시간 5초"),
        // 셸이 명령을 찾지 못한 종료다. 일부만이면 돌지 않은 시험이 있는 실패다
        ("sys.exit(127)", "failed", json!(127), "명령을 찾지 못함"),
    ];
    for (how, status, exit, why) in cases {
        let sb = repo(sharded("2", how));
        let out = lint(&sb);
        let unit = &out["commands"][0];
        assert_eq!(out["passed"], json!(false), "{how}: {out}");
        assert_eq!(
            (&unit["status"], &unit["exit_code"]),
            (&json!(status), &exit),
            "{how}"
        );
        assert!(unit["reason"].as_str().unwrap().contains(why), "{unit}");
        assert_eq!(out["errors"], json!(1), "{how}");
        let ok = unit["shards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["status"] == "passed");
        assert_eq!(ok.count(), 2, "{how}");
    }
    // 하나도 시작하지 못했으면 전처럼 실행 환경 탓이다
    let mut none = sharded("2", "pass");
    none["commands"][0]["run"] = json!(["no-such-program-here", "{shard}"]);
    let out = lint(&repo(none));
    assert_eq!(out["commands"][0]["status"], json!("unrunnable"));
    assert_eq!(
        (&out["passed"], &out["errors"]),
        (&json!(false), &json!(0)),
        "{out}"
    );
}

/// Windows에서 `.sh`를 바로 등록하면 lint와 doctor가 같은 까닭을 알린다. 상대 경로는 명령의 `cwd`에서 찾는다.
#[cfg(windows)]
#[test]
fn a_script_windows_cannot_start_is_explained() {
    let sb = Sandbox::with(&Setup::default());
    commit(&sb, "lead", "tools/bin/check.sh", "exit 0\n");
    commit(&sb, "lead", "tools/bin/ok.cmd", "@exit /b 0\r\n");
    let command =
        |name: &str| json!({ "name": name, "cwd": "tools", "run": [format!("bin/{name}")] });
    let config =
        json!({ "schema_version": 1, "commands": [command("check.sh"), command("ok.cmd")] });
    commit(
        &sb,
        "lead",
        ".fullops/config/lint.json",
        &config.to_string(),
    );
    sb.git_ok(&sb.path("dev"), &["merge", "-q", "main"]);
    commit(&sb, "dev", "src/a.py", "print(1)\n");

    let out = lint(&sb);
    let why = "Windows가 바로 띄울 수 없는 파일";
    assert_eq!(out["commands"][0]["status"], json!("unrunnable"), "{out}");
    assert!(out["commands"][0]["reason"].as_str().unwrap().contains(why));
    assert_eq!(out["commands"][1]["status"], json!("passed"), "{out}");

    let doctor = sb.fullops(&sb.path("lead"), &["doctor"], &[("PATH", "../bin")], b"");
    let row = doctor.stdout.lines().find(|l| l.contains(why));
    let row = row.unwrap_or_else(|| panic!("{}", doctor.stdout));
    assert!(row.contains("check.sh") && !row.contains("ok.cmd"), "{row}");
}
