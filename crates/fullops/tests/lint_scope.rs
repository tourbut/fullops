//! 기본 브랜치를 합친 과제의 lint: 명령의 `paths`는 과제가 바꾼 파일에만 견준다. 가릴 수 없으면 넓게 본다.

use fullops_testkit::{Sandbox, Setup};
use serde_json::Value;

const LINT: &str = r#"{"schema_version":1,"commands":[{"name":"api","run":["git","--version"],"paths":["src/**"]}],"exclude":[],"rules":[]}"#;

struct Task {
    sb: Sandbox,
    /// 과제를 배정한 때의 커밋.
    from: String,
}

impl Task {
    fn new() -> Self {
        let sb = Sandbox::with(&Setup::default());
        let mut task = Self {
            sb,
            from: String::new(),
        };
        task.commit("lead", ".fullops/config/lint.json", LINT);
        task.from = task.commit("lead", "src/a.py", "print(0)\n");
        task.git("dev", &["merge", "-q", "main"]);
        task
    }

    fn git(&self, who: &str, args: &[&str]) -> String {
        self.sb.git_ok(&self.sb.path(who), args)
    }

    fn commit(&self, who: &str, path: &str, text: &str) -> String {
        self.sb.write(&self.sb.path(who).join(path), text);
        self.git(who, &["add", "-A"]);
        self.git(who, &["commit", "-q", "-m", path]);
        self.git(who, &["rev-parse", "HEAD"])
    }

    /// `api` 명령의 상태와 좁힌 시작점.
    fn lint(&self, who: &str, more: &[&str]) -> (String, Option<String>) {
        let args = [&["lint", "--from", &self.from, "--json"], more].concat();
        let run = self.sb.cli(&self.sb.path(who), &args);
        let out: Value = serde_json::from_str(run.stdout.trim())
            .unwrap_or_else(|e| panic!("{e}: {} / {}", run.stdout, run.stderr));
        let status = out["commands"][0]["status"].as_str().unwrap().to_string();
        (status, out["paths_from"].as_str().map(String::from))
    }
}

/// main의 코드가 섞여 들어온 문서 과제는 코드 검사를 돌리지 않는다. 기본 브랜치의 lint는 좁히지 않는다.
#[test]
fn changes_that_came_from_main_do_not_run_a_paths_command() {
    let t = Task::new();
    t.commit("dev", "docs/a.md", "# 글\n");
    let main = t.commit("lead", "src/a.py", "print(1)\n");
    t.git("dev", &["merge", "-q", "--no-edit", "main"]);
    assert_eq!(t.lint("dev", &[]), ("skipped".into(), Some(main)));
    assert_eq!(t.lint("dev", &["--level", "full"]), ("passed".into(), None));
    assert_eq!(t.lint("lead", &[]), ("passed".into(), None));
    // 역할이 없는 브랜치의 통과는 PR로 올라간다: 건너뛴 명령을 다시 돌릴 병합이 없어 좁히지 않는다
    t.git("dev", &["checkout", "-q", "-b", "topic"]);
    assert_eq!(t.lint("dev", &[]), ("passed".into(), None));
    t.git("dev", &["checkout", "-q", "fullops/dev"]);
    // 병합 뒤 과제가 코드를 고치면 돈다
    t.commit("dev", "src/b.py", "print(2)\n");
    assert_eq!(t.lint("dev", &[]).0, "passed");
}

/// 손으로 고친 충돌은 과제의 변경이다.
#[test]
fn a_conflict_resolved_by_hand_counts_as_the_task() {
    let t = Task::new();
    t.commit("dev", "src/a.py", "print('dev')\n");
    let main = t.commit("lead", "src/a.py", "print('main')\n");
    t.sb.git(&t.sb.path("dev"), &["merge", "-q", "main"]);
    t.commit("dev", "src/a.py", "print('both')\n");
    assert_eq!(t.lint("dev", &[]), ("passed".into(), Some(main)));
}

/// 병합으로 합친 것이 아니거나 공통 조상이 둘이면 전처럼 전부 본다.
#[test]
fn an_unclear_history_keeps_the_wide_scope() {
    let t = Task::new();
    t.commit("lead", "src/a.py", "print(1)\n");
    t.git("dev", &["merge", "-q", "--ff-only", "main"]);
    t.commit("dev", "docs/a.md", "# 글\n");
    assert_eq!(t.lint("dev", &[]), ("passed".into(), None));

    let t = Task::new();
    let ours = t.commit("dev", "docs/a.md", "# 글\n");
    let theirs = t.commit("lead", "src/a.py", "print(1)\n");
    t.git("dev", &["merge", "-q", "--no-edit", &theirs]);
    t.git("lead", &["merge", "-q", "--no-edit", &ours]);
    t.commit("lead", "src/c.py", "print(3)\n");
    assert_eq!(t.lint("dev", &[]), ("passed".into(), None));
}
