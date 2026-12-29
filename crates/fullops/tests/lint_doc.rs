//! 묶음 D의 통합 시험: `fullops lint`와 `fullops doc`을 실제 프로세스로 돌린다.
//! 시나리오 파일(`scenarios/g3.toml`, `scenarios/lint-*.toml`)은 판정과 사람용 출력을, 이 파일의 나머지는 결과 파일과 문서 내용을 본다.

use fullops_core::model::sha256_hex;
use fullops_testkit::{Run, Sandbox, Setup, run_scenario, scenario};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const LINT_TEMPLATE: &str = include_str!("../assets/repo/config/lint.json");
const INDEX_TEMPLATE: &str = include_str!("../assets/repo/docs/deliverables/README.md");

fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

fn run_file(name: &str) {
    let scenario = scenario::load(&scenarios_dir().join(format!("{name}.toml")))
        .unwrap_or_else(|e| panic!("{e}"));
    if let Err(e) = run_scenario(&scenario) {
        panic!("{e}");
    }
}

macro_rules! scenario_tests {
    ($($name:ident => $file:literal),+ $(,)?) => {
        $(#[test] fn $name() { run_file($file); })+
        const SCENARIOS: &[&str] = &[$($file),+];
    };
}

scenario_tests! {
    g3_branch_cannot_loosen_lint_config => "g3",
    lint_size_001 => "lint-size-001",
    lint_size_002 => "lint-size-002",
    lint_dep_001 => "lint-dep-001",
    lint_anti_002 => "lint-anti-002",
    lint_anti_003 => "lint-anti-003",
    lint_anti_004 => "lint-anti-004",
    lint_anti_005 => "lint-anti-005",
    lint_sec_001 => "lint-sec-001",
    lint_doc_001 => "lint-doc-001",
    lint_doc_002 => "lint-doc-002",
    lint_doc_003 => "lint-doc-003",
    lint_qa_001 => "lint-qa-001",
    lint_qa_002 => "lint-qa-002",
    lint_lint_000 => "lint-lint-000",
    lint_lint_001 => "lint-lint-001",
    lint_lint_002 => "lint-lint-002",
    lint_regex_rules => "lint-rules",
    lint_command_selection => "lint-commands",
}

/// LINT-002의 검출 사례. 명령이 실제로 120초를 넘겨야 해서 평소에는 돌리지 않는다.
#[test]
#[ignore = "2분 넘게 걸린다. cargo test -p fullops --test lint_doc -- --ignored"]
fn lint_lint_002_slow() {
    run_file("lint-lint-002-slow");
}

#[test]
fn every_builtin_code_has_a_scenario() {
    for code in [
        "SIZE-001", "SIZE-002", "DEP-001", "ANTI-002", "ANTI-003", "ANTI-004", "ANTI-005",
        "SEC-001", "DOC-001", "DOC-002", "DOC-003", "QA-001", "QA-002", "LINT-000", "LINT-001",
        "LINT-002",
    ] {
        let file = format!("lint-{}", code.to_lowercase());
        assert!(
            SCENARIOS.contains(&file.as_str()),
            "{code}의 시나리오가 없다"
        );
    }
    // 폴더에 있는 이 묶음의 시나리오가 빠짐없이 돈다
    for entry in std::fs::read_dir(scenarios_dir()).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".toml") else {
            continue;
        };
        if stem.starts_with("lint-") && stem != "lint-lint-002-slow" {
            assert!(SCENARIOS.contains(&stem), "{name}이 시험 목록에 없다");
        }
    }
}

// ---- lint: 결과 파일 ----

fn commit(sb: &Sandbox, dir: &Path, message: &str) -> String {
    sb.git_ok(dir, &["add", "-A"]);
    sb.git_ok(dir, &["commit", "-q", "-m", message]);
    sb.git_ok(dir, &["rev-parse", "HEAD"])
}

fn lint_dir(sb: &Sandbox, dir: &Path) -> PathBuf {
    PathBuf::from(sb.git_ok(dir, &["rev-parse", "--absolute-git-dir"])).join("fullops/lint")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn stdout_json(run: &Run) -> Value {
    serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {run:?}"))
}

#[test]
fn lint_writes_result_and_pass_from_the_default_start() {
    let sb = Sandbox::with(&Setup::default());
    let dev = sb.path("dev");
    let dir = lint_dir(&sb, &dev);
    let floor = sb.git_ok(&dev, &["rev-parse", "refs/remotes/origin/main"]);
    sb.write(&dev.join("src/a.py"), "\"\"\"결제.\"\"\"\nvalue = 1\n");
    let head = commit(&sb, &dev, "구현");

    // 인박스도 세션도 없으면 통합 기준 ref와의 merge-base가 시작점이다. 기준 시점에 lint.json이 없어 내장 템플릿을 쓴다
    let out = sb.root.join("out/lint.json");
    let run = sb.cli(&dev, &["lint", "--out", &out.to_string_lossy()]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("통과: head") && run.stdout.contains("WARNING LINT-000"));
    let result = read_json(&dir.join("result.json"));
    assert_eq!(result, read_json(&out));
    let template_sha = sha256_hex(LINT_TEMPLATE.as_bytes());
    for (field, want) in [
        ("v", json!(1)),
        ("base", json!(floor)),
        ("merge_base", json!(floor)),
        ("head", json!(head)),
        ("config_sha256", json!(template_sha)),
        ("test_level", json!("lite")),
        ("commands", json!([])),
        ("errors", json!(0)),
        ("warnings", json!(1)),
        ("unrunnable", json!(0)),
        ("passed", json!(true)),
    ] {
        assert_eq!(result[field], want, "{field}");
    }
    assert_eq!(result["findings"][0]["code"], "LINT-000");
    assert_eq!(result["findings"][0]["severity"], "WARNING");
    assert!(
        result["started_at"]
            .as_i64()
            .is_some_and(|at| at > 1_700_000_000)
    );
    let pass = read_json(&dir.join("pass.json"));
    let tree = sb.git_ok(&dev, &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(
        (&pass["v"], &pass["base"], &pass["head"], &pass["tree"]),
        (&json!(1), &json!(floor), &json!(head), &json!(tree))
    );
    assert_eq!(
        (&pass["config_sha256"], &pass["test_level"]),
        (&json!(template_sha), &json!("lite"))
    );
    assert!(pass["at"].as_i64().is_some());

    // ERROR가 있으면 미통과다: 종료 코드 2, pass.json이 없다. --json은 결과를 그대로 낸다
    sb.write(
        &dev.join("src/a.py"),
        "\"\"\"결제.\"\"\"\nvalue = eval(\"1\")\n",
    );
    let head = commit(&sb, &dev, "금지 표현");
    let run = sb.cli(&dev, &["lint", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let printed = stdout_json(&run);
    assert_eq!(
        (&printed["ok"], &printed["passed"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(printed["head"], json!(head));
    assert_eq!(printed["findings"][0]["code"], "ANTI-002");
    assert_eq!(printed["findings"][0]["line"], 2);
    assert!(!dir.join("pass.json").exists());
    assert_eq!(read_json(&dir.join("result.json"))["errors"], 1);

    // 작업 트리가 깨끗하지 않으면 거절한다
    sb.write(&dev.join("src/b.py"), "\"\"\"미커밋.\"\"\"\n");
    let run = sb.cli(&dev, &["lint"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("FullOps[LINT]") && run.stderr.contains("src/b.py"));
    std::fs::remove_file(dev.join("src/b.py")).unwrap();

    // 인박스가 있으면 그 base가 시작점이다: 앞 커밋의 금지 표현은 검사 범위 밖이 된다
    sb.write(
        &dev.join(".fullops/inbox/to_dev.md"),
        &format!(
            "---\nid: handover-dev\ntitle: PAY-12 — 결제\nstatus: draft\nupdated: 2026-11-14\nowner: dev\nsummary: 결제\n\
             key: PAY-12\nrole: dev\ngoal: 결제\nbase: {head}\nroute: direct\nfrom: lead\nround: 0\nbudget: 2\n\
             test_level: lite\nparallel: on\n---\n# PAY-12 — 결제\n"
        ),
    );
    commit(&sb, &dev, "지시서");
    let run = sb.cli(&dev, &["lint"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(read_json(&dir.join("result.json"))["base"], json!(head));
    assert!(dir.join("pass.json").exists());

    // 잘못된 인자와 풀리지 않는 기준은 실행 실패다
    for args in [
        &["lint", "--level", "bogus"][..],
        &["lint", "--from", "no-such-ref"],
        &["lint", "--bogus"],
    ] {
        assert_eq!(sb.cli(&dev, args).code, Some(1), "{args:?}");
    }
}

/// 역할 없이 작업한 변경의 통과는 공용 기록에 남는다. 완료 보고나 리뷰처럼 보이는 것은 남기지 않고, 역할 체크아웃과 기본 브랜치는 적지 않는다.
#[test]
fn a_pass_without_a_role_is_kept_in_the_shared_state() {
    let sb = Sandbox::with(&Setup::default());
    let (dev, lead) = (sb.path("dev"), sb.path("lead"));
    let state = || read_json(&lead.join(".git/fullops/state.json"));
    let lint = |note: bool| {
        let run = sb.cli(&dev, &["lint", "--from", "origin/main"]);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        assert_eq!(
            run.stderr.contains("리뷰나 완료 보고를 한 것은 아닙니다"),
            note,
            "{}",
            run.stderr
        );
    };
    sb.write(&dev.join("src/a.py"), "print(1)\n");
    commit(&sb, &dev, "역할 브랜치");
    lint(false);
    assert!(!lead.join(".git/fullops/state.json").exists());

    sb.git_ok(&dev, &["checkout", "-q", "-b", "feature/x"]);
    lint(true);
    sb.write(&dev.join("src/a.py"), "print(2)\n");
    let head = commit(&sb, &dev, "둘째");
    lint(true);
    let kept = state();
    let passes = kept["lint_passes"].as_array().unwrap();
    assert_eq!(
        (passes.len(), &passes[0]["branch"], &passes[0]["head"]),
        (1, &Value::from("feature/x"), &Value::from(head))
    );
    assert_eq!(kept["completions"], Value::Array(Vec::new()));
}

/// 문서 머리글 오류가 있으면 등록한 명령을 돌리지 않고 바로 미통과로 알린다. 고치면 명령이 돈다.
#[test]
fn a_front_matter_error_is_told_before_the_commands_run() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let config = r#"{"schema_version": 1, "commands": [{"name": "build", "kind": "build", "run": ["git", "--version"]}, {"name": "unit", "kind": "test", "required": true, "run": ["git", "--version"]}]}"#;
    sb.write(&lead.join(".fullops/config/lint.json"), config);
    let base = commit(&sb, &lead, "기준");
    let doc = lead.join(".fullops/docs/x.md");
    let lint = |text: &str| {
        sb.write(&doc, text);
        commit(&sb, &lead, "문서");
        let run = sb.cli(&lead, &["lint", "--from", &base, "--json"]);
        let result = stdout_json(&run);
        let status = |i: usize| result["commands"][i]["status"].clone();
        (run.code, result["errors"].clone(), [status(0), status(1)])
    };
    let skipped = [json!("skipped"), json!("skipped")];
    assert_eq!(lint("# 머리글 없음\n"), (Some(2), json!(1), skipped));
    let good =
        "---\ntitle: x\nstatus: draft\nupdated: 2026-12-27\nowner: dev\nsummary: x\n---\n\n# x\n";
    let passed = [json!("passed"), json!("passed")];
    assert_eq!(lint(good), (Some(0), json!(0), passed));
}

#[test]
fn lint_keeps_logs_and_reports_setup_problems() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let dir = lint_dir(&sb, &lead);
    let config = r#"{"schema_version": 1, "commands": [{"name": "ver sion/1", "run": ["git", "--version"]}]}"#;
    sb.write(&lead.join(".fullops/config/lint.json"), config);
    // 기준 시점의 fullops.toml이 읽히지 않는다
    let toml = std::fs::read_to_string(lead.join(".fullops/fullops.toml")).unwrap();
    sb.write(&lead.join(".fullops/fullops.toml"), "schema = \n");
    let base = commit(&sb, &lead, "기준");
    sb.write(&lead.join(".fullops/fullops.toml"), &toml);
    sb.write(&lead.join("notes/a.txt"), "메모\n");
    commit(&sb, &lead, "변경");

    // 출력 전체는 logs/<이름>.log에, 끝 줄은 결과에 남는다. 기준 시점 설정을 못 읽으면 기본값으로 돌고 한 줄 알린다
    let run = sb.cli(&lead, &["lint", "--from", &base]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stderr
            .contains("기준 시점 설정을 읽지 못해 기본값을 썼다"),
        "{run:?}"
    );
    let result = read_json(&dir.join("result.json"));
    let command = &result["commands"][0];
    assert_eq!(
        (
            &command["status"],
            &command["exit_code"],
            &command["kind"],
            &command["cwd"]
        ),
        (&json!("passed"), &json!(0), &json!("lint"), &json!("."))
    );
    assert!(
        command["output_tail"]
            .as_str()
            .unwrap()
            .starts_with("git version")
    );
    let log = PathBuf::from(command["log"].as_str().unwrap());
    assert_eq!(log, dir.join("logs/ver_sion_1.log"));
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .starts_with("git version")
    );
    assert_eq!(
        result["config_sha256"],
        json!(sha256_hex(config.as_bytes()))
    );
    assert_eq!(result["test_level"], "lite");

    // 다른 lint가 잠금을 쥐고 있으면 실행 실패다. 이전 결과는 그대로다
    let lock = std::fs::File::create(dir.join("lock")).unwrap();
    lock.lock().unwrap();
    let run = sb.cli(&lead, &["lint", "--from", &base]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("lint가 실행 중"));
    assert!(dir.join("pass.json").exists());
    drop(lock);

    // 기준 시점의 lint.json을 쓸 수 없으면 실행 실패다
    for broken in [
        r#"{"schema_version": 2}"#,
        r#"{"schema_version": 1, "commands": [{"name": "out", "run": ["git"], "cwd": "../.."}]}"#,
        "깨진 글",
    ] {
        sb.write(&lead.join(".fullops/config/lint.json"), broken);
        let base = commit(&sb, &lead, "깨진 설정");
        sb.write(&lead.join("notes/a.txt"), &format!("{broken}\n"));
        commit(&sb, &lead, "변경");
        let run = sb.cli(&lead, &["lint", "--from", &base]);
        assert_eq!(run.code, Some(1), "{broken}: {run:?}");
        assert!(run.stderr.contains("lint.json을 쓸 수 없습니다"), "{run:?}");
        assert!(!dir.join("pass.json").exists() && !dir.join("result.json").exists());
    }
}

// ---- doc ----

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn squad(sb: &Sandbox) -> PathBuf {
    sb.path("lead").join(".fullops")
}

/// 내장 템플릿의 인덱스에서 그 ID 행의 상태 칸을 바꾼다.
fn index_with(statuses: &[(&str, &str)]) -> String {
    INDEX_TEMPLATE
        .lines()
        .map(|line| {
            match statuses
                .iter()
                .find(|(id, _)| line.starts_with(&format!("| {id} |")))
            {
                Some((_, status)) => line.replace("| 미작성 |", &format!("| {status} |")),
                None => line.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn doc(fields: &str) -> String {
    format!("---\n{fields}---\n\n# 본문\n")
}

/// 1.24.0이 쓴 꼴의 문서들(JSON 따옴표 값, 목록, `statuses` 객체, 주석, BOM과 CRLF)에서 판정이 1.24.0과 같다.
/// 기대값은 py-baseline(v1.24.0)의 `deliverables.py --repo <레포> [--strict]` 출력과 견줘 확인한 것이다.
#[test]
fn doc_check_judges_like_1_24_0() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let base = squad(&sb);
    let put = |path: &str, text: &str| sb.write(&base.join(path), text);
    put(
        "docs/deliverables/README.md",
        &index_with(&[
            ("D01", "draft"),
            ("D02", "review"),
            ("D03", "approved"),
            ("D04", "범위 밖"),
            ("D05", "draft"),
            ("D06", "review"),
            ("D07", "draft"),
            ("D08", "draft"),
            ("D09", "approved"),
            ("D10", "review"),
            ("D11", "draft"),
            ("D12", "approved"),
        ]),
    );
    // D01: BOM과 CRLF가 있어도 형식이 같다
    put(
        "docs/planning/business-plan.md",
        &format!(
            "\u{feff}{}",
            doc("id: D01\ntitle: 사업계획서\nstatus: draft\nupdated: 2026-09-24\nowner: arch\ntasks: [JUMP-3]\nupstream: [D02]\ndownstream: [D05, D10]\nsummary: 한 줄 요약\n")
                .replace('\n', "\r\n")
        ),
    );
    // D02(폴더 원천): JSON으로 감싼 값은 통과, 상태가 다른 문서는 걸린다. Markdown이 아닌 파일은 보지 않는다
    put(
        "docs/planning/product-specs/a/login.md",
        &doc(
            "id: D02\ntitle: \"로그인: 소셜\"\nstatus: review\nupdated: 2026-09-24\nowner: plan\ntasks: [\"A-1, 둘\", \"B-2\"]\nsummary: \"요약, 쉼표\"\n",
        ),
    );
    put(
        "docs/planning/product-specs/b.md",
        &doc(
            "id: D02\ntitle: 결제\nstatus: draft\nupdated: 2026-09-24\nowner: plan\nsummary: 요약\n",
        ),
    );
    put("docs/planning/product-specs/c.txt", "메모\n");
    // D03: 필수 필드가 없고 둘째 원천이 없다
    put(
        "docs/design-docs/architecture.md",
        &doc(
            "id: D03\ntitle: 아키텍처설계서\nstatus: approved\nupdated: 2026-09-24\nsummary: 요약\n",
        ),
    );
    // D05: 주석이 있어 정해진 형식과 다르다
    put(
        "docs/design-docs/interface-design.md",
        &doc(
            "id: D05\ntitle: 인터페이스설계서\nstatus: draft  # 검토 전\nupdated: 2026-09-24\nowner: arch\nsummary: 요약\n",
        ),
    );
    // D06·D07·D09가 함께 가진 원천: 상태는 statuses[ID]다
    put(
        "docs/design-docs/data-model.md",
        &doc(
            "id: [D06, D07, D09]\ntitle: 데이터 모델\nstatus: draft\nstatuses: {\"D06\": \"review\", \"D07\": \"draft\", \"D09\": \"draft\"}\nupdated: 2026-09-24\nowner: arch\nsummary: 엔티티와 DB와 CRUD\n",
        ),
    );
    // D08: front matter가 없다
    put("docs/generated/db-schema.md", "# 테이블\n");
    // D10: 다른 ID, 날짜 형식, 목록이 아닌 tasks
    put(
        "docs/design-docs/module-design.md",
        &doc(
            "id: D11\ntitle: 프로그램설계서\nstatus: review\nupdated: 2026/09/24\nowner: dev\ntasks: A-1\nsummary: 요약\n",
        ),
    );
    // D11: JSON 문자열이 깨졌다
    put(
        "docs/operations/user-guide.md",
        &doc(
            "id: D11\ntitle: \"a\\qb\"\nstatus: draft\nupdated: 2026-09-24\nowner: ops\nsummary: 요약\n",
        ),
    );
    // D12: 갖지 않은 ID의 statuses
    put(
        "docs/operations/ops-guide.md",
        &doc(
            "id: D12\ntitle: 운영자설명서\nstatus: approved\nstatuses: {\"D13\": \"draft\"}\nupdated: 2026-09-24\nowner: ops\nsummary: 요약\n",
        ),
    );
    // 조립 문서의 링크
    put(
        "docs/deliverables/D01_사업계획서.md",
        "[원천](../planning/business-plan.md#개요) [없음](../planning/none.md) [웹](https://example.invalid/x) [앵커](#절)\n",
    );

    let warnings = [
        "D02 docs/planning/product-specs/b.md: 인덱스 상태(review)와 문서 상태(draft)가 다름",
        "D03 docs/design-docs/architecture.md: 필수 필드 없음: owner",
        "D05 docs/design-docs/interface-design.md: 정해진 형식과 다름(필드 순서·목록 표기·주석)",
        "D08 docs/generated/db-schema.md: front matter 없음",
        "D09 docs/design-docs/data-model.md: 인덱스 상태(approved)와 문서 상태(draft)가 다름",
        "D10 docs/design-docs/module-design.md: id가 D10가 아님: D11",
        "D10 docs/design-docs/module-design.md: updated는 YYYY-MM-DD: 2026/09/24",
        "D10 docs/design-docs/module-design.md: tasks는 [a, b] 목록",
        "D11 docs/operations/user-guide.md: front matter 없음",
        "D12 docs/operations/ops-guide.md: statuses는 소유한 산출물 ID와 draft/review/approved 상태의 객체여야 함",
    ];
    let errors = [
        "D01_사업계획서.md 링크 없음: ../planning/none.md",
        "D03 원천 없음: docs/design-docs/tech-stack.md",
    ];

    let run = sb.cli(&lead, &["doc", "check", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let out = stdout_json(&run);
    assert_eq!(out["errors"], json!(errors));
    assert_eq!(out["warnings"], json!(warnings));
    assert_eq!(
        (&out["ok"], &out["checked"], &out["unwritten"]),
        (&json!(false), &json!(13), &json!(1))
    );

    // 사람용 출력의 끝 줄, --strict(front matter 문제도 오류), --id(한 행만)
    let run = sb.cli(&lead, &["doc", "check"]);
    assert!(
        run.stdout.contains(&format!("경고: {}", warnings[0])),
        "{run:?}"
    );
    assert!(
        run.stdout
            .trim_end()
            .ends_with("검사: 13 / 미작성: 1 / 문제: 2 / 경고: 10"),
        "{run:?}"
    );
    let strict = stdout_json(&sb.cli(&lead, &["doc", "check", "--strict", "--json"]));
    assert_eq!(strict["errors"].as_array().map(Vec::len), Some(12));
    assert_eq!(strict["warnings"], json!([]));
    let run = sb.cli(&lead, &["doc", "check", "--id", "D02"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout
            .starts_with("D02: review / 원천: docs/planning/product-specs/\n"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .trim_end()
            .ends_with("검사: D02 / 미작성: 0 / 문제: 0 / 경고: 1"),
        "{run:?}"
    );

    // 없는 ID와 D01–D13이 아닌 인덱스는 실행 실패다
    assert_eq!(
        sb.cli(&lead, &["doc", "check", "--id", "D99"]).code,
        Some(1)
    );
    put(
        "docs/deliverables/README.md",
        "| D01 | 착수 | 사업계획서 | `a.md` | draft |\n",
    );
    assert_eq!(sb.cli(&lead, &["doc", "check"]).code, Some(1));
    assert_eq!(sb.cli(&lead, &["doc"]).code, Some(1));
}

fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// `updated` 줄을 고정 글로 바꾼 문서 글.
fn stamped(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    let date = text
        .lines()
        .find_map(|l| l.strip_prefix("updated: "))
        .unwrap_or_else(|| panic!("updated가 없다: {text}"));
    assert!(is_date(date), "{date}");
    text.replace(&format!("updated: {date}"), "updated: <오늘>")
}

#[test]
fn doc_stamp_rewrites_front_matter_in_fixed_order() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let base = squad(&sb);
    sb.write(
        &base.join("docs/deliverables/README.md"),
        &index_with(&[("D03", "review")]),
    );
    let stamp = |args: &[&str]| {
        let args: Vec<&str> = ["doc", "stamp"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        sb.cli(&lead, &args)
    };

    // 일반 문서: 처음 쓸 때 owner·summary가 빠지면 부른 역할과 제목으로 채운다. 제목은 본문의 첫 제목이고 본문은 그대로다
    let note = base.join("docs/notes/meeting.md");
    sb.write(&note, "# 회의록\n\n내용\n");
    let run = stamp(&["--path", "docs/notes/meeting.md"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        stamped(&note).contains("owner: lead\nsummary: 회의록\n"),
        "{}",
        stamped(&note)
    );
    let run = stamp(&[
        "--path",
        "docs/notes/meeting.md",
        "--owner",
        "lead",
        "--summary",
        "주간 회의: 결제",
    ]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.stdout.trim(), ".fullops/docs/notes/meeting.md");
    assert_eq!(
        stamped(&note),
        "---\ntitle: 회의록\nstatus: draft\nupdated: <오늘>\nowner: lead\nsummary: \"주간 회의: 결제\"\n---\n\n# 회의록\n\n내용\n"
    );
    // 다시 쓰면 과제 키가 tasks에 쌓이고 상태가 바뀐다. 레포 루트 기준 경로도 받는다
    stamp(&[
        "--path",
        "docs/notes/meeting.md",
        "--task",
        "PAY-12",
        "--status",
        "review",
    ]);
    let run = stamp(&["--path", ".fullops/docs/notes/meeting.md", "--task", "57"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    stamp(&["--path", "docs/notes/meeting.md", "--task", "57"]);
    assert_eq!(
        stamped(&note),
        "---\ntitle: 회의록\nstatus: review\nupdated: <오늘>\nowner: lead\ntasks: [PAY-12, 57]\nsummary: \"주간 회의: 결제\"\n---\n\n# 회의록\n\n내용\n"
    );

    // 1.24.0이 쓴 문서: 값을 그대로 읽어 정해진 순서로 다시 쓴다. 모르는 키는 뒤에 이름순으로 둔다
    let old = base.join("docs/notes/old.md");
    sb.write(
        &old,
        "---\nzeta: 끝\nsummary: \"요약, 쉼표\"\nowner: arch # 담당\ntitle: 옛 문서\ntasks: A-1\nalpha: [x, y]\nupdated: 2025-01-02\nstatus: approved\n---\n본문 첫 줄\n",
    );
    assert_eq!(stamp(&["--path", "docs/notes/old.md"]).code, Some(0));
    assert_eq!(
        stamped(&old),
        "---\ntitle: 옛 문서\nstatus: approved\nupdated: <오늘>\nowner: arch\ntasks: [A-1]\nsummary: \"요약, 쉼표\"\nalpha: [x, y]\nzeta: 끝\n---\n본문 첫 줄\n"
    );

    // 산출물 원천 문서: 없으면 만든다. id와 제목은 인덱스에서, 상태는 인덱스의 값에서 온다
    let run = stamp(&[
        "--path",
        "docs/design-docs/architecture.md",
        "--owner",
        "arch",
        "--summary",
        "구조",
    ]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        stamped(&base.join("docs/design-docs/architecture.md")),
        "---\nid: D03\ntitle: 아키텍처설계서\nstatus: review\nupdated: <오늘>\nowner: arch\nsummary: 구조\n---\n\n# 아키텍처설계서\n"
    );
    // 산출물 셋이 함께 가진 원천: id는 목록, 상태는 ID별 statuses다
    let run = stamp(&[
        "--path",
        "docs/design-docs/data-model.md",
        "--owner",
        "arch",
        "--summary",
        "모델",
        "--status",
        "review",
    ]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        stamped(&base.join("docs/design-docs/data-model.md")),
        "---\nid: [D06, D07, D09]\ntitle: data-model\nstatus: draft\nstatuses: {\"D06\": \"review\", \"D07\": \"review\", \"D09\": \"review\"}\nupdated: <오늘>\nowner: arch\nsummary: 모델\n---\n\n# data-model\n"
    );

    // stamp가 쓴 문서는 lint의 DOC-002·DOC-003에 걸리지 않고 doc check의 front matter 검사를 통과한다
    let from = sb.git_ok(&lead, &["rev-parse", "HEAD"]);
    commit(&sb, &lead, "문서");
    let run = sb.cli(&lead, &["lint", "--from", &from]);
    assert_eq!(run.code, Some(0), "{run:?}");
    // 인덱스 README는 init이 깐 안내 문서라 front matter가 없어도 DOC-003이 아니다(#56)
    assert!(!run.stdout.contains(" DOC-00"), "{run:?}");
    let check = stdout_json(&sb.cli(
        &lead,
        &["doc", "check", "--strict", "--id", "D03", "--json"],
    ));
    assert_eq!(
        check["errors"],
        json!(["D03 원천 없음: docs/design-docs/tech-stack.md"])
    );

    // 받지 않는 경로와 값, 읽을 수 없는 front matter
    for args in [
        &["--path", "../outside.md", "--owner", "a", "--summary", "b"][..],
        &[
            "--path",
            "docs/notes/data.json",
            "--owner",
            "a",
            "--summary",
            "b",
        ],
        &["--path", "docs/notes/meeting.md", "--status", "done"],
        &["--owner", "a"],
    ] {
        assert_eq!(stamp(args).code, Some(1), "{args:?}");
    }
    sb.write(
        &base.join("docs/notes/broken.md"),
        "---\ntitle: \"a\\qb\"\n---\n",
    );
    let run = stamp(&[
        "--path",
        "docs/notes/broken.md",
        "--owner",
        "a",
        "--summary",
        "b",
    ]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("front matter를 읽을 수 없습니다"));
}

/// 검증 R1-2: 브랜치가 커밋한 `.gitattributes`의 `-diff`나 저장소 설정 `diff.noprefix`가 추가 줄 검사를 끄지 못한다.
#[test]
fn attributes_and_diff_config_do_not_blind_added_line_checks() {
    let sb = Sandbox::with(&Setup::default());
    let dev = sb.path("dev");
    let codes = |run: &Run| -> Vec<String> {
        let findings = stdout_json(run)["findings"].as_array().unwrap().clone();
        let code = |f: &Value| f["code"].as_str().unwrap().to_string();
        findings.iter().map(code).collect()
    };
    sb.write(
        &dev.join("src/a.py"),
        "x = eval(input())\npassword = \"hunter2hunter2\"\n",
    );
    commit(&sb, &dev, "구현");
    let honest = sb.cli(&dev, &["lint", "--json"]);
    assert_eq!(honest.code, Some(2), "{honest:?}");

    sb.write(&dev.join(".gitattributes"), "*.py -diff\n");
    commit(&sb, &dev, "속성");
    for (key, value) in [
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.external", "git --version"),
    ] {
        sb.git_ok(&dev, &["config", key, value]);
        let run = sb.cli(&dev, &["lint", "--json"]);
        assert_eq!(run.code, Some(2), "{key}: {run:?}");
        assert_eq!(codes(&run), codes(&honest), "{key}");
    }
    assert!(codes(&honest).contains(&"ANTI-002".to_string()));
    assert!(codes(&honest).contains(&"SEC-001".to_string()));
}

/// 검증 R1-9: 기준 시점의 글이 바이너리(UTF-16)였던 파일을 텍스트로 바꾸면 새 파일처럼 모든 줄을 검사한다.
#[test]
fn text_that_replaces_a_binary_blob_is_checked() {
    let sb = Sandbox::with(&Setup::default());
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    let utf16: Vec<u8> = "print(1)\n"
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    std::fs::create_dir_all(lead.join("src")).unwrap();
    std::fs::write(lead.join("src/tool.py"), utf16).unwrap();
    commit(&sb, &lead, "utf16");
    sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    sb.git_ok(&dev, &["merge", "-q", "main"]);
    sb.write(
        &dev.join("src/tool.py"),
        "print(1)\nx = eval(input())\npassword = \"hunter2hunter2\"\n",
    );
    commit(&sb, &dev, "utf8");
    let run = sb.cli(&dev, &["lint", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let findings = stdout_json(&run)["findings"].as_array().unwrap().clone();
    let at = |code: &str| {
        let hit = findings.iter().find(|f| f["code"] == code);
        hit.map(|f| f["line"].clone())
    };
    assert_eq!(
        (at("ANTI-002"), at("SEC-001")),
        (Some(json!(2)), Some(json!(3)))
    );
}

/// R2-7: lint.json의 명령도 PATH의 상대 항목(`.`)에 심은 실행 파일을 집지 않는다(다른 외부 호출과 같은 찾기 규칙).
#[test]
fn lint_commands_ignore_relative_path_entries() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    // 확장자까지 적은 이름은 절대 경로 항목에서 그대로 찾는다
    let config = json!({"schema_version": 1, "commands": [
        {"name": "planted", "run": ["planted-tool"]},
        {"name": "git", "run": [exe("git"), "--version"]}]});
    sb.write(&lead.join(".fullops/config/lint.json"), &config.to_string());
    let base = commit(&sb, &lead, "기준");
    sb.write(&lead.join("notes/a.txt"), "메모\n");
    commit(&sb, &lead, "변경");
    sb.write(
        &lead.join(".git/info/exclude"),
        &format!("{}\n", exe("planted-tool")),
    );
    std::fs::copy(
        fullops_testkit::bin("fake-host"),
        lead.join(exe("planted-tool")),
    )
    .unwrap();
    let real_git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .find(|dir| dir.is_absolute() && dir.join(exe("git")).is_file())
        .expect("PATH에 git이 있다");
    let path = std::env::join_paths([PathBuf::from("."), sb.bin_dir.clone(), real_git]).unwrap();
    // `Sandbox::fullops`는 상대 PATH를 절대 경로로 바꾸므로 명령을 직접 만든다
    let mut cmd = sb.command(fullops_testkit::bin("fullops"), &lead);
    cmd.args(["lint", "--from", &base]).env("PATH", path);
    let run = sb.run(cmd, b"");
    let result = read_json(&lint_dir(&sb, &lead).join("result.json"));
    assert_eq!(result["commands"][0]["status"], "unrunnable", "{run:?}");
    assert_eq!(result["commands"][1]["status"], "passed", "{run:?}");
    assert!(sb.host_calls().is_empty(), "{:?}", sb.host_calls());
}

/// 설계 8.12절: `updated`는 지역 시간대의 오늘이다(UTC가 아니다). 시간대는 git이 아는 값(TZ)을 따른다.
#[test]
fn doc_stamp_dates_follow_the_local_time_zone() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let note = squad(&sb).join("docs/notes/tz.md");
    let date_in = |tz: &str| {
        sb.write(&note, "# 시간대\n\n내용\n");
        let args = [
            "doc",
            "stamp",
            "--path",
            "docs/notes/tz.md",
            "--owner",
            "lead",
            "--summary",
            "시간대",
        ];
        let run = sb.fullops(&lead, &args, &[("TZ", tz)], b"");
        assert_eq!(run.code, Some(0), "{run:?}");
        let text = std::fs::read_to_string(&note).unwrap();
        text.lines()
            .find_map(|l| l.strip_prefix("updated: "))
            .unwrap()
            .to_string()
    };
    // UTC+14와 UTC-11은 25시간 떨어져 있어 언제 돌려도 날짜가 다르다
    let (east, west) = (date_in("XYZ-14"), date_in("XYZ+11"));
    assert!(is_date(&east) && is_date(&west));
    assert!(east > west, "{east} / {west}");
}

#[test]
fn a_failed_lint_run_keeps_its_logs_past_the_next_pass() {
    let sb = Sandbox::with(&Setup {
        remote: false,
        roles: Default::default(),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let dir = lint_dir(&sb, &lead);
    // 추적 중인 flag.txt가 없으면 실패하는 검사
    let config = r#"{"schema_version": 1, "commands": [{"name": "flag", "run": ["git", "ls-files", "--error-unmatch", "flag.txt"]}]}"#;
    sb.write(&lead.join(".fullops/config/lint.json"), config);
    let base = commit(&sb, &lead, "기준");
    sb.write(&lead.join("notes/a.txt"), "메모\n");
    commit(&sb, &lead, "변경");

    let run = sb.cli(&lead, &["lint", "--from", &base]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let kept = dir.join("last-fail");
    assert!(run.stdout.contains("실패 기록:"), "{run:?}");
    assert!(
        std::fs::read_to_string(kept.join("flag.log"))
            .unwrap()
            .contains("flag.txt")
    );
    assert_eq!(read_json(&kept.join("result.json"))["passed"], json!(false));

    // 다음 통과 실행이 logs/를 새로 써도 실패 기록은 남는다
    sb.write(&lead.join("flag.txt"), "있다\n");
    commit(&sb, &lead, "고침");
    let run = sb.cli(&lead, &["lint", "--from", &base, "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(stdout_json(&run).get("last_fail").is_none());
    assert!(
        std::fs::read_to_string(kept.join("flag.log"))
            .unwrap()
            .contains("flag.txt")
    );
    assert!(
        !std::fs::read_to_string(dir.join("logs/flag.log"))
            .unwrap()
            .contains("error")
    );
}

/// 산출물 맞추기(설계 8.12절)를 실제 `doc check --changed`·`done`으로 본다: 코드만, 설계만, 도중의 설계 변경, 머리글만,
/// 기능 삭제, 대체된 문서, 막는 설정, 산출물이 없는 레포.
#[test]
fn deliverables_follow_code_and_design_changes() {
    let sb = Sandbox::with(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    let lead = sb.path("lead");
    let base = squad(&sb);
    let put = |path: &str, text: &str| sb.write(&lead.join(path), text);
    let commit = |what: &str| {
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-qm", what]);
        sb.git_ok(&lead, &["rev-parse", "HEAD"]).trim().to_string()
    };
    let changed = |from: &str| {
        let out = sb.cli(&lead, &["doc", "check", "--changed", "--from", from]);
        assert_eq!(out.code, Some(0), "{}", out.stderr);
        out.stdout
    };
    let head = |id: &str, more: &str| {
        format!(
            "---\nid: {id}\ntitle: 문서\nstatus: draft\nupdated: 2026-01-01\nowner: dev\n{more}summary: 요약\n---\n\n"
        )
    };
    let api = ".fullops/docs/design-docs/interface-design.md";
    let module = ".fullops/docs/design-docs/module-design.md";
    let table = ".fullops/docs/generated/db-schema.md";

    // 산출물이 없는 레포: 조용하다
    put("src/pay.py", "def pay_order(order_id):\n    return 1\n");
    let empty = commit("코드");
    assert!(changed(&format!("{empty}^")).contains("영향받는 산출물: 없음"));

    put(
        ".fullops/docs/deliverables/README.md",
        &index_with(&[("D05", "draft"), ("D08", "draft"), ("D10", "draft")]),
    );
    put(
        api,
        &format!(
            "{}# API\n\n- API-12 `pay_order`\n",
            head("D05", "downstream: [D10]\n")
        ),
    );
    put(
        module,
        &format!(
            "{}# 모듈\n\n`src/pay.py`의 `pay_order`. API-12를 맡는다.\n",
            head("D10", "")
        ),
    );
    put(
        table,
        &format!("{}# 표\n\n| order |\n", head("D08", "describes: [db/**]\n")),
    );
    put(
        ".fullops/docs/planning/refund.md",
        "---\ntitle: 환불\nstatus: draft\nupdated: 2026-01-01\nowner: dev\nsummary: 환불\n---\n\n`src/refund.py`를 설명한다.\n",
    );
    put("src/refund.py", "def refund_order():\n    return 1\n");
    let start = commit("산출물");

    // 코드만 바꿈: 경로와 이름이 함께 이어진 문서와, 머리글에 적은 경로의 문서
    put("src/pay.py", "def pay_order_v2(order_id):\n    return 1\n");
    put("db/001.sql", "create table orders();\n");
    commit("코드만");
    let out = changed(&start);
    assert!(out.contains("[안 고침] D10(module-design.md)"), "{out}");
    assert!(
        out.contains("[안 고침] D08(db-schema.md): 머리글에 적은 `db/001.sql`"),
        "{out}"
    );

    // 머리글과 날짜만 고침: 고친 것이 아니다. 본문을 고치면 고침이다
    sb.write(
        &lead.join(module),
        &read(&lead.join(module)).replace("2026-01-01", "2026-02-02"),
    );
    commit("날짜");
    assert!(
        changed(&start).contains("[안 고침] D10"),
        "{}",
        changed(&start)
    );
    sb.write(
        &lead.join(module),
        &read(&lead.join(module)).replace("`pay_order`", "`pay_order_v2`"),
    );
    let fixed = commit("본문");
    assert!(
        changed(&start).contains("[고침] D10"),
        "{}",
        changed(&start)
    );

    // 도중에 설계가 바뀜: 설계만 바꾼 커밋에서 같은 ID를 맡는 뒤 문서가 나온다. ID는 그대로고 내용만 바뀌었다
    let text = read(&lead.join(api)).replace("`pay_order`", "`pay_order`, 응답에 영수증을 더한다");
    sb.write(&lead.join(api), &text);
    commit("설계만");
    let out = changed(&fixed);
    let want = "[안 고침] D10(module-design.md): interface-design.md의 `API-12`";
    assert!(out.contains(want), "{out}");
    assert!(!out.contains("db-schema.md"), "{out}");

    // 기능을 없앰: 그 코드만 설명하던 문서를 함께 처리하게 한다. 대체됨을 적으면 처리한 것이다
    std::fs::remove_file(lead.join("src/refund.py")).unwrap();
    let removed = commit("환불 삭제");
    let out = changed(&format!("{removed}^"));
    assert!(
        out.contains("[안 고침] refund.md: 설명하던 코드가 모두 없어진 문서"),
        "{out}"
    );
    let stale = sb.cli(&lead, &["doc", "check", "--stale"]).stdout;
    assert!(
        stale.contains("refund.md: 설명하던 코드가 없어짐: `src/refund.py`"),
        "{stale}"
    );
    let old = lead.join(".fullops/docs/planning/refund.md");
    sb.write(
        &old,
        &read(&old).replace(
            "`src/refund.py`를",
            "> 대체됨: [API](../design-docs/interface-design.md)\n\n`src/refund.py`를",
        ),
    );
    commit("대체됨");
    assert!(changed(&format!("{removed}^")).contains("[고침] refund.md"));
    let stale = sb.cli(&lead, &["doc", "check", "--stale"]).stdout;
    assert!(stale.contains("refund.md: 새 문서로 대체됨"), "{stale}");
    assert!(old.exists());

    // 과제를 끝낼 때: 기본은 알리고 지나가며, 설정을 켠 뒤 시작한 과제만 막는다
    let finish = |key: &str, require: bool, answer: &str| {
        if require {
            let toml = base.join("fullops.toml");
            sb.write(
                &toml,
                &format!("{}\n[deliverables]\nrequire = true\n", read(&toml)),
            );
            commit("설정");
        }
        // 이 과제의 시작점: 원격 기본 브랜치에 있는 커밋까지는 이번 변경이 아니다
        sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
        let new = sb.cli(
            &lead,
            &[
                "task", "new", "--role", "dev", "--key", key, "--goal", "결제",
            ],
        );
        assert_eq!(new.code, Some(0), "{}", new.stderr);
        let pay = lead.join("src/pay.py");
        sb.write(
            &pay,
            &read(&pay)
                .replace("pay_order_v2", "pay_order_v3")
                .replace("return 1", "return pay_order_v2"),
        );
        put(&format!("db/{key}.sql"), "alter table orders;\n");
        let inbox = base.join("inbox/to_dev.md");
        sb.write(&inbox, &format!("{}\n마쳤다.\n{answer}\n", read(&inbox)));
        commit("구현");
        sb.cli(&lead, &["done", "--no-checks", "시험"])
    };
    let noticed = finish("A-1", false, "");
    assert_eq!(noticed.code, Some(0), "{}", noticed.stderr);
    assert!(
        noticed.stderr.contains("D08(db-schema.md)"),
        "{}",
        noticed.stderr
    );
    let refused = finish("A-2", true, "산출물: D10 고칠 필요 없음 — 이름만 바뀌었다");
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("FullOps[R-14]") && refused.stderr.contains("D08"),
        "{}",
        refused.stderr
    );
    assert!(!refused.stderr.contains("D10("), "{}", refused.stderr);
    let inbox = base.join("inbox/to_dev.md");
    sb.write(
        &inbox,
        &format!(
            "{}산출물: D08 고칠 필요 없음 — 표의 열은 그대로다\n",
            read(&inbox)
        ),
    );
    commit("까닭");
    let done = sb.cli(&lead, &["done", "--no-checks", "시험"]);
    assert_eq!(done.code, Some(0), "{}", done.stderr);
}
