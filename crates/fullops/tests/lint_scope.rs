//! 기본 브랜치를 합친 과제의 lint: 명령의 `paths`는 과제가 바꾼 파일에만 견준다. 가릴 수 없으면 넓게 본다.

use fullops_testkit::{Sandbox, Setup};
use serde_json::{Value, json};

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

/// `lint --recheck`: worker가 건너뛴 명령을 지금 기준(`--from`)의 설정으로 돌린다. 옛 커밋은 고를 때만 쓴다.
/// 옛 설정에서 worker는 `api`와 `lib`을 돌리고 `web`과 `e2e`를 건너뛰었다.
#[test]
fn a_skipped_command_is_picked_by_the_old_commit_and_run_by_the_new_settings() {
    let one = |name: &str, paths: &str| json!({ "name": name, "run": ["git", "--version"], "paths": [paths] });
    let with = |mut command: Value, more: Value| {
        let more = more.as_object().unwrap().clone();
        command.as_object_mut().unwrap().extend(more);
        command
    };
    let (web, api) = (one("web", "web/**"), one("api", "api/**"));
    let test = json!({ "kind": "test", "level": "standard" });
    let e2e = with(one("e2e", "web/**"), test);
    // 이름이 겹쳐도 읽는다: 이 `lib`은 worker가 돌렸고, 건너뛴 `lib`은 따로 있다
    let (lib, lib2) = (
        one("lib", "api/**"),
        with(one("lib", "web/**"), json!({ "cwd": "web" })),
    );
    let lint = |commands: &[&Value]| json!({ "schema_version": 1, "commands": commands, "exclude": [], "rules": [] });

    let t = Task::new();
    let path = ".fullops/config/lint.json";
    // 레벨도 그때의 것이다: `e2e`는 옛 커밋의 `standard`에서만 돈다
    let toml = ".fullops/fullops.toml";
    let lite = std::fs::read_to_string(t.sb.path("lead").join(toml)).unwrap();
    let standard = lite.replace("test_level = \"lite\"", "test_level = \"standard\"");
    assert_ne!(lite, standard);
    t.commit("lead", toml, &standard);
    // 옛 설정은 규칙 위반을 막고 제한 시간이 짧다
    let old = with(
        lint(&[&web, &e2e, &api, &lib, &lib2]),
        json!({ "timeout_seconds": 1, "rules": [{ "code": "X-001", "description": "금지",
            "pattern": "FORBIDDEN", "file_extensions": [".py"], "severity": "ERROR",
            "suggestion": "지운다", "enabled": true }] }),
    );
    let base = t.commit("lead", path, &old.to_string());
    t.git("dev", &["merge", "-q", "main"]);
    t.commit("dev", "api/a.py", "print(1)\n");
    let main = t.commit("lead", "web/a.py", "x = 'FORBIDDEN'\n");
    t.git("dev", &["merge", "-q", "--no-edit", "main"]);
    let head = t.git("dev", &["rev-parse", "HEAD"]);
    t.commit("lead", toml, &lite);
    let pass = format!("{base}..{main}..{head}");
    let run = |pass: &str| {
        let args = ["lint", "--from", "HEAD", "--recheck", pass, "--json"];
        let run = t.sb.cli(&t.sb.path("lead"), &args);
        let out: Value = serde_json::from_str(run.stdout.trim())
            .unwrap_or_else(|e| panic!("{e}: {} / {}", run.stdout, run.stderr));
        assert_eq!(out["passed"], json!(true), "{out}");
        let ran = out["commands"].as_array().unwrap().iter();
        let ran = ran.filter(|c| c["status"] == "passed");
        let ran: Vec<String> = ran.map(|c| c["name"].as_str().unwrap().into()).collect();
        let named = out["rechecked"].as_array().cloned().unwrap_or_default();
        assert_eq!(json!(ran), json!(named), "{out}");
        (ran.join(" "), out)
    };

    // 옛 제한 시간(1초)이면 LINT-003이 켜질 만큼 걸린다
    let python = if cfg!(windows) { "python" } else { "python3" };
    let slow = json!({ "run": [python, "-c", "import time;time.sleep(0.9)"] });
    let same = [&web, &e2e, &lib2];
    let keep = |more: &[&Value]| lint(&[&same[..], more].concat());
    let spelled = json!({ "cwd": ".", "kind": "lint", "required": false, "level": null });
    let docs = one("docs", "docs/**");
    let rows = [
        // 건너뛴 명령이 글자 그대로 있으면 그것만
        ("그대로다", keep(&[&api, &lib]), "web e2e lib lib"),
        (
            "새 명령이 생겼다",
            keep(&[&api, &one("new", "web/**")]),
            "web e2e lib",
        ),
        (
            "worker가 돌린 명령이 달라졌다",
            keep(&[&one("api", "web/**")]),
            "web e2e lib",
        ),
        (
            "명령 밖의 설정이 바뀌었다",
            with(
                keep(&[&api]),
                json!({ "timeout_seconds": 60, "parallel_tests": false, "exclude": ["web/**"] }),
            ),
            "web e2e lib",
        ),
        (
            "차례가 바뀌고 기본값을 적었다",
            lint(&[&docs, &e2e, &lib2, &with(web.clone(), spelled)]),
            "e2e lib web",
        ),
        // 하나라도 사라졌거나 달라졌으면 그 이름의 것과 새로 생기거나 달라진 것 모두
        (
            "run이 바뀌었다",
            lint(&[&with(web.clone(), slow), &e2e, &lib2, &api]),
            "web e2e lib",
        ),
        (
            "paths가 바뀌었다",
            lint(&[&one("web", "site/**"), &e2e, &lib2, &api]),
            "web e2e lib",
        ),
        (
            "최소 레벨이 올랐다",
            lint(&[
                &web,
                &with(e2e.clone(), json!({ "level": "exhaustive" })),
                &lib2,
                &api,
            ]),
            "web e2e lib",
        ),
        (
            "제한 시간과 묶음이 바뀌었다",
            lint(&[
                &with(web.clone(), json!({ "timeout_seconds": 60 })),
                &with(e2e.clone(), json!({ "shards": 1 })),
                &lib2,
                &api,
            ]),
            "web e2e lib",
        ),
        (
            "이름이 바뀌었다",
            lint(&[&one("site", "web/**"), &e2e, &lib2, &api, &docs]),
            "site e2e lib docs",
        ),
        (
            "이름과 paths가 함께 바뀌었다",
            lint(&[&one("site", "site/**"), &e2e, &lib2, &api, &docs]),
            "site e2e lib docs",
        ),
        (
            "이름이 바뀌고 옛 이름을 다른 명령이 쓴다",
            lint(&[
                &one("web", "docs/**"),
                &one("web-e2e", "web/**"),
                &e2e,
                &lib2,
                &api,
            ]),
            "web web-e2e e2e lib",
        ),
        (
            "둘로 나뉘고 옛 이름이 남았다",
            lint(&[
                &one("web", "web/unit/**"),
                &one("web2", "web/**"),
                &e2e,
                &lib2,
                &api,
            ]),
            "web web2 e2e lib",
        ),
        (
            "둘 다 새 이름으로 나뉘었다",
            lint(&[&one("w1", "web/**"), &one("w2", "x/**"), &e2e, &lib2]),
            "w1 w2 e2e lib",
        ),
        (
            "건너뛴 것이 하나로 합쳐졌다",
            lint(&[&one("all", "x/**"), &api]),
            "all",
        ),
        (
            "있던 명령에 합쳐졌다",
            lint(&[
                &with(api.clone(), json!({ "paths": ["api/**", "web/**"] })),
                &e2e,
                &lib2,
                &docs,
            ]),
            "api e2e lib docs",
        ),
        (
            "두 명령의 이름이 서로 바뀌었다",
            lint(&[&one("api", "web/**"), &one("web", "api/**"), &e2e, &lib2]),
            "api web e2e lib",
        ),
        (
            "후임의 paths가 바뀌고 다른 새 명령이 같은 파일을 본다",
            lint(&[
                &one("style", "web/**"),
                &one("real", "site/**"),
                &e2e,
                &lib2,
                &api,
            ]),
            "style real e2e lib",
        ),
        (
            "둘이 사라지고 후임 하나만 같은 파일을 본다",
            lint(&[&one("site", "web/**"), &one("deep", "x/**"), &lib2, &api]),
            "site deep lib",
        ),
        (
            // 코드 파일이 0인 과제에서는 `--recheck`만이 돌린다
            "후임이 paths 없는 시험 명령이다",
            lint(&[
                &one("style", "web/**"),
                &json!({ "name": "real", "kind": "test", "run": ["git", "--version"] }),
                &e2e,
                &lib2,
            ]),
            "style real e2e lib",
        ),
        (
            "이름이 겹치는 명령 가운데 건너뛴 것이 옮겨 갔다",
            lint(&[&web, &e2e, &lib, &one("lib-web", "web/**")]),
            "web e2e lib lib-web",
        ),
        (
            "사라졌고 새것이 없다",
            lint(&[&web, &api, &lib]),
            "web api lib",
        ),
        ("모두 사라졌고 새것이 없다", lint(&[&api]), "api"),
    ];
    for (what, json, want) in rows {
        t.commit("lead", path, &json.to_string());
        let (ran, out) = run(&pass);
        assert_eq!(ran, want, "{what}");
        let text = out["findings"].to_string();
        assert!(
            !text.contains("LINT-003") && !text.contains("X-001"),
            "{what}: {text}"
        );
    }
    // 옛 커밋을 읽지 못하면 모두 돌린다
    t.commit("lead", path, &lint(&[&web, &docs]).to_string());
    let gone = format!("{}..{main}..{head}", "1".repeat(40));
    assert_eq!(run(&gone).0, "web docs");
}
