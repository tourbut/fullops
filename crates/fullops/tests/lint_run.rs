//! lint 명령의 실행: 명령마다의 제한 시간, 시험 나누기, 레포 단위 대기열.

use fullops_testkit::{Sandbox, Setup};
use serde_json::{Value, json};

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
