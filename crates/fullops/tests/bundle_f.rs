//! 묶음 F(설치·이행·배포·스킬)의 시나리오(설계 12.2절 N2·N3, Q1~Q6, Q9·Q10, R8).
//! 시나리오 파일(`scenarios/<id>.toml`)을 `rs` 구동기로 돌리고, 파일로 적지 못하는 단언(가짜 호스트가 받은 호출, 홈에 생긴 파일)을 더 본다.
//! 실제 호스트 CLI와 사용자 홈은 건드리지 않는다: 홈은 임시 폴더이고 PATH는 가짜 실행 파일 폴더 하나다.

use fullops_testkit::driver::mismatches;
use fullops_testkit::{Driver, Scenario, StepResult};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(name: &str) -> Scenario {
    let path = repo_root().join("scenarios").join(format!("{name}.toml"));
    fullops_testkit::scenario::load(&path).unwrap_or_else(|e| panic!("{e}"))
}

/// 호스트 CLI를 찾는 명령은 PATH가 가짜 실행 파일 폴더 하나여야 한다.
/// 이 PC의 실제 `claude`·`codex`·`grok`·`agy`·`npx`가 잡히면 사용자 설정이 바뀐다.
fn guard(name: &str, scenario: &Scenario) {
    for step in &scenario.steps {
        let args = step.list("args");
        let touches_hosts = step.act == "runs_fullops"
            && matches!(args.first().map(String::as_str), Some("install" | "doctor"));
        if !touches_hosts {
            continue;
        }
        let path = step
            .args
            .get("env")
            .and_then(|env| env.get("PATH"))
            .and_then(|v| v.as_str());
        assert_eq!(
            path,
            Some("../bin"),
            "{name}: install·doctor 단계는 env.PATH가 \"../bin\"이어야 한다"
        );
        assert_eq!(
            step.args.get("raw").and_then(|v| v.as_bool()),
            Some(true),
            "{name}: install·doctor 단계는 raw = true여야 한다"
        );
    }
}

/// 시나리오를 끝까지 돌리고 구동기(임시 폴더)와 실행한 단계의 결과를 돌려준다. 기대와 다르면 그 단계에서 실패한다.
fn play(name: &str) -> (Driver, Vec<StepResult>) {
    let scenario = load(name);
    guard(name, &scenario);
    let mut driver = Driver::new(&scenario.setup);
    let mut results = Vec::new();
    for (index, step) in scenario.steps.iter().enumerate() {
        if step.pending.is_some() {
            continue;
        }
        let result = driver
            .step(step)
            .unwrap_or_else(|e| panic!("{name} {}단계: {e}", index + 1));
        if let Some(expect) = &step.expect {
            let diff = mismatches(expect, &result);
            assert!(
                diff.is_empty(),
                "{name} {}단계({}): {}\n출력: {}",
                index + 1,
                step.act,
                diff.join(", "),
                result.output
            );
        }
        results.push(result);
    }
    (driver, results)
}

/// 가짜 호스트가 받은 호출을 `<실행 파일> <인자…>` 한 줄씩으로.
fn host_lines(driver: &Driver) -> Vec<String> {
    driver
        .sb
        .host_calls()
        .iter()
        .map(|call| {
            let argv: Vec<&str> = call["argv"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            format!(
                "{} {}",
                call["program"].as_str().unwrap_or(""),
                argv.join(" ")
            )
        })
        .collect()
}

fn count(lines: &[String], needle: &str) -> usize {
    lines.iter().filter(|l| l.contains(needle)).count()
}

fn json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn fixed_bin(driver: &Driver) -> PathBuf {
    let name = format!("fullops{}", std::env::consts::EXE_SUFFIX);
    driver.sb.home.join(".fullops/bin").join(name)
}

/// 스킬 묶음의 수(내장 `deps.toml`).
const SKILL_BUNDLES: usize = 7;

#[test]
fn q1_dry_run_plans_four_hosts_without_touching_anything() {
    let (driver, results) = play("q1");
    let out = &results.last().unwrap().output;
    for line in [
        "[claude] claude plugin marketplace add tourbut/fullops",
        "[claude] claude plugin install fullops@fullops",
        "[claude] claude plugin update fullops@fullops --scope user",
        "[claude] claude plugin install ponytail@ponytail",
        "[claude] claude plugin marketplace add anthropics/claude-plugins-community",
        "[claude] claude plugin install eli5@claude-community",
        "[claude] claude plugin install skill-creator@anthropic-plugin-directory",
        "[codex] codex plugin marketplace add tourbut/fullops",
        "[codex] codex plugin add fullops@fullops",
        "[codex] codex plugin add ponytail@ponytail",
        "[grok] 조립: ",
        "[grok] grok plugin install ",
        "[grok] 쓰기: ",
        // 사용자 홈에 쓰는 자리는 모두 계획에 나온다
        "[runtime] 실행본과 deps.toml 복사 → ",
        "[runtime] 쓰기: ",
        "[skills] 있던 스킬 폴더의 백업 → ",
        "[기록] 쓰기: ",
        "[agy] 조립: ",
        "[agy] agy plugin install ",
        "[skills] npx --yes skills@latest add JuliusBrussee/caveman --skill caveman --global --agent claude-code codex grok antigravity-cli --yes",
        "[skills] npx --yes skills@latest add DietrichGebert/ponytail --skill * --global --agent grok antigravity-cli --yes",
    ] {
        assert!(out.contains(line), "계획에 없다: {line}\n{out}");
    }
    // eli5·skill-creator는 Claude Code에만, 내장 마켓은 등록하지 않는다. ponytail 플러그인은 grok·agy에 없다
    assert!(
        out.lines()
            .filter(|l| l.contains("eli5") || l.contains("skill-creator"))
            .all(|l| l.starts_with("[claude] "))
    );
    assert!(!out.contains("marketplace add anthropic-plugin-directory"));
    assert!(!out.contains("mattpocock") && !out.contains("pstack"));
    assert!(
        !out.contains("grok plugin install ponytail")
            && !out.contains("agy plugin install ponytail")
    );
    // 신뢰 인자와 npm 전역 설치가 없다(DF-17)
    for banned in ["--trust", "npm ", "install -g", "--help"] {
        assert!(!out.contains(banned), "계획에 `{banned}`가 있다\n{out}");
    }
    // 조립한 패키지와 hook 등록 파일의 경로가 임시 홈 아래다
    let home = driver.sb.home.to_string_lossy().replace('\\', "/");
    let shown = out.replace('\\', "/");
    assert!(shown.contains(&format!("{home}/.fullops/package/2.0.0/grok")));
    assert!(shown.contains(&format!("{home}/.grok/hooks/fullops.json")));
    // 호스트 CLI를 부르지 않았고 파일을 쓰지 않았다
    assert!(driver.sb.host_calls().is_empty());
    let home = &driver.sb.home;
    for path in [
        ".fullops/bin",
        ".fullops/package",
        ".fullops/deps-state.json",
        ".grok",
    ] {
        assert!(!home.join(path).exists(), "{path}가 생겼다");
    }
}

#[test]
fn q2_installs_four_hosts_and_reruns() {
    let (driver, _) = play("q2-install");
    let home = &driver.sb.home;
    let calls = host_lines(&driver);
    // 스킬 명령은 묶음마다 한 번이고 --agent에 대상 호스트가 모여 있다(두 번 실행했다).
    // 둘째 실행은 이름을 모르는 묶음(`*`, 하나)을 지난 설치가 끝났으므로 건너뛴다
    assert_eq!(
        count(&calls, "npx --yes skills@latest add "),
        SKILL_BUNDLES * 2 - 1
    );
    assert_eq!(
        count(
            &calls,
            "add JuliusBrussee/caveman --skill caveman --global --agent claude-code codex grok antigravity-cli --yes"
        ),
        2
    );
    // grok·agy에는 조립한 패키지의 경로가 넘어갔고 10.3절 표의 파일이 있다
    let package = home.join(".fullops/package/2.0.0");
    for (program, dir) in [("grok", "grok"), ("agy", "agy")] {
        let installs: Vec<&String> = calls
            .iter()
            .filter(|l| l.starts_with(&format!("{program} plugin install ")))
            .collect();
        assert_eq!(installs.len(), 2, "{calls:#?}");
        let given = installs[0].rsplit(' ').next().unwrap().replace('\\', "/");
        assert_eq!(
            given,
            package.join(dir).to_string_lossy().replace('\\', "/")
        );
    }
    for file in [
        "plugin.json",
        ".mcp.json",
        "skills/fullops-work/SKILL.md",
        "VERSION",
    ] {
        assert!(package.join("grok").join(file).is_file(), "grok/{file}");
    }
    assert!(!package.join("grok/bin").exists() && !package.join("grok/hooks").exists());
    for file in [
        "plugin.json",
        "hooks.json",
        "mcp_config.json",
        "skills/fullops-work/SKILL.md",
        "bin/fullops",
        "VERSION",
    ] {
        assert!(package.join("agy").join(file).is_file(), "agy/{file}");
    }
    assert!(!package.join("agy/hooks/hooks.json").exists());
    // grok의 hook 등록 파일이 임시 홈의 고정 위치 실행본을 가리킨다
    let hook = json(&home.join(".grok/hooks/fullops.json"));
    let command = hook["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert_eq!(Path::new(command), fixed_bin(&driver));
    assert!(fixed_bin(&driver).is_file());
    assert_eq!(
        hook["hooks"]["Stop"][0]["hooks"][0]["args"],
        serde_json::json!(["hook", "grok"])
    );
    // 신뢰 인자가 어디에도 없다(Q5)
    assert_eq!(count(&calls, "trust"), 0);
    assert_eq!(count(&calls, "--help"), 0);
    // 다시 실행: 등록된 마켓플레이스는 등록하지 않고 갱신한다
    assert_eq!(
        count(&calls, "claude plugin marketplace add tourbut/fullops"),
        1
    );
    assert_eq!(count(&calls, "claude plugin marketplace update fullops"), 1);
    assert_eq!(count(&calls, "claude plugin install fullops@fullops"), 2);
    // 설치 기록
    let state = json(&home.join(".fullops/deps-state.json"));
    for host in ["claude", "codex", "grok", "agy"] {
        assert_eq!(state["hosts"][host]["complete"], true, "{host}: {state}");
        assert_eq!(state["hosts"][host]["self_version"], "2.0.0");
    }
    assert_eq!(state["manifest_sha256"].as_str().unwrap().len(), 64);
    // 두 번째 조립이 옛 폴더를 옮겨 뒀고 --prune이 지운다
    let olds = |dir: &Path| {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".old-"))
            .count()
    };
    assert!(olds(&package) >= 2);
    let prune = driver.sb.fullops(
        &driver.sb.path("lead"),
        &["install", "--prune"],
        &[("PATH", "../bin")],
        b"",
    );
    assert_eq!(prune.code, Some(0), "{}", prune.stderr);
    assert_eq!(olds(&package), 0);
    assert!(package.join("grok/plugin.json").is_file());
}

#[test]
fn q2_conflicting_marketplace_stops_only_that_host() {
    let (driver, _) = play("q2-conflict");
    let calls = host_lines(&driver);
    // Codex에는 목록 조회만 갔다
    let codex: Vec<&String> = calls.iter().filter(|l| l.starts_with("codex ")).collect();
    assert_eq!(codex, ["codex plugin marketplace list --json"]);
    assert!(count(&calls, "claude plugin install fullops@fullops") == 1);
    // 스킬 명령의 --agent에 codex가 없다
    let skills: Vec<&String> = calls.iter().filter(|l| l.starts_with("npx ")).collect();
    assert_eq!(skills.len(), SKILL_BUNDLES);
    assert!(skills.iter().all(|l| !l.contains(" codex")), "{skills:#?}");
    let state = json(&driver.sb.home.join(".fullops/deps-state.json"));
    assert_eq!(state["hosts"]["codex"]["complete"], false);
    assert!(
        !state["hosts"]["codex"]["failed"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(state["hosts"]["claude"]["complete"], true);
}

#[test]
fn q2_failed_skill_command_marks_its_hosts_and_continues() {
    let (driver, _) = play("q2-skill-fail");
    let calls = host_lines(&driver);
    assert_eq!(count(&calls, "npx --yes skills@latest add "), SKILL_BUNDLES);
    let state = json(&driver.sb.home.join(".fullops/deps-state.json"));
    for host in ["claude", "codex", "grok", "agy"] {
        assert_eq!(state["hosts"][host]["complete"], false, "{host}");
        let failed = state["hosts"][host]["failed"].as_array().unwrap();
        assert_eq!(failed.len(), 1);
        assert!(
            failed[0]
                .as_str()
                .unwrap()
                .contains("cathrynlavery/diagram-design")
        );
    }
}

#[test]
fn q2_without_package_folder_skips_grok_and_agy_plugins_only() {
    let (driver, _) = play("q2-no-package");
    let calls = host_lines(&driver);
    assert_eq!(count(&calls, "grok plugin install"), 0);
    assert_eq!(count(&calls, "agy plugin install"), 0);
    assert_eq!(count(&calls, "claude plugin install fullops@fullops"), 1);
    assert_eq!(count(&calls, "npx --yes skills@latest add "), SKILL_BUNDLES);
    assert!(driver.sb.home.join(".grok/hooks/fullops.json").is_file());
    assert!(!driver.sb.home.join(".fullops/package").exists());
}

#[test]
fn q3_missing_host_is_skipped() {
    let (driver, _) = play("q3");
    let calls = host_lines(&driver);
    assert_eq!(count(&calls, "codex plugin add fullops@fullops"), 1);
    assert!(calls.iter().all(|l| !l.starts_with("grok ")));
    let state = json(&driver.sb.home.join(".fullops/deps-state.json"));
    assert_eq!(state["hosts"]["codex"]["complete"], true);
    assert!(state["hosts"].get("grok").is_none());
}

#[test]
fn q4_offline_does_runtime_stage_only() {
    let (driver, _) = play("q4");
    assert!(driver.sb.host_calls().is_empty());
    assert!(fixed_bin(&driver).is_file());
    let record = json(&driver.sb.home.join(".fullops/install.json"));
    assert_eq!(record["version"], "2.0.0");
    assert_eq!(record["previous"], "0.0.1");
    assert_eq!(record["sha256"].as_str().unwrap().len(), 64);
    assert!(!driver.sb.home.join(".fullops/deps-state.json").exists());
}

#[test]
fn q5_no_trust_no_npx_and_single_backup() {
    let (driver, _) = play("q5-no-npx");
    let calls = host_lines(&driver);
    assert!(calls.iter().all(|l| !l.starts_with("npx ")));
    assert!(count(&calls, "grok plugin install ") == 1 && count(&calls, "trust") == 0);
    let state = json(&driver.sb.home.join(".fullops/deps-state.json"));
    assert_eq!(state["hosts"]["claude"]["complete"], false);
    assert_eq!(state["hosts"]["claude"]["failed"], serde_json::json!([]));

    let (driver, _) = play("q5-backup");
    let backups = driver.sb.home.join(".fullops/skill-backups/claude/caveman");
    let copies: Vec<_> = std::fs::read_dir(&backups).unwrap().flatten().collect();
    assert_eq!(copies.len(), 1);
    let kept = std::fs::read_to_string(copies[0].path().join("SKILL.md")).unwrap();
    assert!(kept.contains("사용자가 고친 스킬"));
    assert_eq!(copies[0].file_name().to_string_lossy().len(), 12);
    // Codex에는 `*` 묶음이 없다(2.9.24에서 mattpocock/skills를 뺐다). 이름이 정해진 묶음과 겹치지 않는 스킬은 남기지 않는다
    assert!(
        !driver
            .sb
            .home
            .join(".fullops/skill-backups/codex/my-own")
            .exists()
    );
}

#[test]
fn q6_check_and_doctor_report_missing_skill_and_stale_record() {
    let (driver, results) = play("q6");
    // 플러그인 목록을 읽은 확인: 없는 것과 꺼진 것만 낸다
    let listed = results
        .iter()
        .find(|r| r.output.contains("claude: plugin "))
        .map(|r| r.output.as_str())
        .unwrap_or_default();
    assert!(listed.contains("claude: plugin skill-creator@anthropic-plugin-directory"));
    assert!(!listed.contains("plugin fullops@fullops") && !listed.contains("plugin ponytail@"));
    // --check와 doctor는 설치 명령을 부르지 않는다
    let calls = host_lines(&driver);
    assert_eq!(count(&calls, "claude plugin install fullops@fullops"), 1);
    assert_eq!(count(&calls, "npx "), SKILL_BUNDLES - 1);
}

#[test]
fn q10_remove_hooks_deletes_only_the_fullops_file() {
    let scenario = load("q10");
    guard("q10", &scenario);
    let mut driver = Driver::new(&scenario.setup);
    let hooks = driver.sb.home.join(".grok/hooks");
    let mut calls_before_remove = 0;
    for step in &scenario.steps {
        let removing = step.list("args").contains(&"--remove-hooks".to_string());
        if removing {
            // 같은 폴더의 다른 도구 파일은 건드리지 않는다
            driver.sb.write(&hooks.join("orca-status.json"), "{}\n");
            assert!(hooks.join("fullops.json").is_file());
            calls_before_remove = driver.sb.host_calls().len();
        }
        let result = driver.step(step).unwrap();
        if let Some(expect) = &step.expect {
            let diff = mismatches(expect, &result);
            assert!(diff.is_empty(), "{}: {diff:?}\n{}", step.act, result.output);
        }
        if step.list("args").contains(&"--check".to_string()) {
            // 플러그인 목록의 이름만으로 로컬 경로로 설치한 fullops 플러그인을 알아본다
            assert!(
                !result.output.contains("grok: plugin fullops"),
                "{}",
                result.output
            );
            assert!(result.output.contains("grok: skill caveman"));
        }
        if removing {
            assert!(!hooks.join("fullops.json").exists());
            assert!(hooks.join("orca-status.json").is_file());
            assert_eq!(driver.sb.host_calls().len(), calls_before_remove);
        }
    }
    // 그 뒤의 확인도 설치 명령과 제거 명령을 부르지 않았다
    let calls = host_lines(&driver);
    assert_eq!(count(&calls, "uninstall"), 0);
    assert_eq!(count(&calls, "grok plugin install "), 1);
}

/// 고정 위치 폴더의 옛 실행본들.
fn old_bins(fixed: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(fixed.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("fullops.old-"))
        .map(|e| e.path())
        .collect()
}

/// 배포본 `bin/` 안에서 이 OS·CPU의 실행본 이름(install.rs의 platform_binary와 같다).
fn platform_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "fullops.exe",
        ("macos", "aarch64") => "fullops-darwin-arm64",
        ("macos", _) => "fullops-darwin-x64",
        ("linux", "aarch64") => "fullops-linux-arm64",
        _ => "fullops-linux-x64",
    }
}

/// 배포본에 이 OS의 실행본이 없으면 S-04는 실행본 단계를 하지 않는다(기록이 배포본 버전으로 바뀌지 않는다).
/// (2026-11-15 macOS·Linux CI에서 드러남: 그런 배포본으로 S-04가 돌면 실행본은 그대로인데 기록만 바뀌었다)
#[test]
fn runtime_stage_without_this_platforms_binary_keeps_the_record_honest() {
    let (driver, _) = play("n2");
    let sb = &driver.sb;
    let lead = sb.path("lead");
    let pkg = sb.root.join("pkg-no-binary");
    std::fs::create_dir_all(pkg.join("bin")).unwrap();
    sb.write(
        &pkg.join("VERSION"),
        "9.9.9
",
    );
    let start = serde_json::json!({"hook_event_name": "SessionStart", "session_id": "sid-nobin", "cwd": lead, "source": "startup"});
    let run = sb.hook(
        &["claude", "--plugin-root", &pkg.to_string_lossy()],
        &lead,
        &start,
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let record = json(&sb.home.join(".fullops/install.json"));
    assert_ne!(record["version"], "9.9.9", "{record}");
}

/// 고정 위치의 실행본을 직접 돌린다. 방금 바꿔 넣은 실행 파일은 백신이 잠깐 잡고 있을 수 있어 몇 번 다시 띄운다.
fn run_fixed(
    sb: &fullops_testkit::Sandbox,
    fixed: &Path,
    cwd: &Path,
    args: &[&str],
    stdin: &[u8],
) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = sb.command(fixed, cwd);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = (0..50)
        .find_map(|_| {
            cmd.spawn()
                .inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(200)))
                .ok()
        })
        .expect("고정 위치 실행본을 띄우지 못했다");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

/// N2: 플러그인 갱신 뒤의 SessionStart가 실행본을 스스로 올리고(S-04), 실행 중인 hook이 있어도 실행본을 바꿀 수 있으며,
/// 그 hook은 옛 실행본으로 끝까지 돈다.
#[test]
fn n2_runtime_swap_while_a_hook_is_running() {
    let (driver, _) = play("n2");
    let sb = &driver.sb;
    let fixed = fixed_bin(&driver);
    let lead = sb.path("lead");
    let pkg = sb.root.join("pkg");
    let record = || json(&sb.home.join(".fullops/install.json"));
    let start = |sid: &str| serde_json::json!({"hook_event_name": "SessionStart", "session_id": sid, "cwd": lead, "source": "startup"});
    let plugin_root = pkg.to_string_lossy().into_owned();

    // S-04: 통합 패키지의 VERSION(2.0.1)이 기록(2.0.0)보다 높은 SessionStart가 실행본 단계를 한다.
    // 시나리오의 단계가 이미 했으면 이 호출은 아무것도 바꾸지 않는다. 패키지에는 실제 실행본을 둔다
    // (hook이 실행본 단계를 플러그인 루트의 실행본에 맡기든 직접 하든 결과가 같아야 한다)
    std::fs::copy(
        fullops_testkit::bin("fullops"),
        pkg.join("bin").join(platform_name()),
    )
    .unwrap();
    // 방금 복사한 실행 파일은 백신이 잠깐 잡고 있을 수 있다. 그때 S-04는 조용히 실패하므로(hook은 통과) 새 세션으로 다시 본다
    for attempt in 0..20 {
        let sid = format!("sid-n2-a{attempt}");
        let auto = sb.hook(
            &["claude", "--plugin-root", &plugin_root],
            &lead,
            &start(&sid),
        );
        assert_eq!(auto.code, Some(0), "{}", auto.stderr);
        assert!(auto.stdout.trim_start().starts_with('{'), "{}", auto.stdout);
        // 등록 타임아웃(SessionStart 10초) 안에 끝난다. 다른 빌드가 도는 PC라 넉넉히 본다
        eprintln!("S-04를 실은 SessionStart hook: {}ms", auto.ms);
        assert!(auto.ms < 10_000, "S-04가 너무 오래 걸렸다: {}ms", auto.ms);
        if record()["version"] == "2.0.1" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    // 실패하면 마지막 시도의 추적(S-04 효과의 오류 종류)을 함께 보인다
    let why = sb.cli(&lead, &["why", "--session", "sid-n2-a19", "--json"]);
    assert_eq!(record()["version"], "2.0.1", "{}", why.stdout);
    assert_eq!(record()["previous"], "2.0.0");
    assert_eq!(old_bins(&fixed).len(), 1);
    // 버전이 같아진 뒤의 SessionStart는 다시 바꾸지 않는다
    let again = sb.hook(
        &["claude", "--plugin-root", &plugin_root],
        &lead,
        &start("sid-n2-b"),
    );
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert_eq!(old_bins(&fixed).len(), 1);

    let before = std::fs::read(&fixed).unwrap();
    // 고정 위치의 실행본으로 hook 하나를 띄워 stdin을 열어 둔다(입력을 기다리는 동안 실행 중이다)
    let mut hook = sb.command(&fixed, &lead);
    hook.args(["hook", "claude"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    // 방금 복사한 실행 파일은 백신이 잠깐 잡고 있을 수 있어 몇 번 다시 띄운다
    let mut running = (0..50)
        .find_map(|_| {
            hook.spawn()
                .inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(200)))
                .ok()
        })
        .expect("고정 위치 실행본을 띄우지 못했다");
    // 플러그인이 또 갱신됐다: 새 VERSION의 통합 패키지에서 실행본 단계를 사람이 다시 한다.
    // S-04가 기록의 source를 보관본(package/2.0.1/source)으로 바꿨으므로 새 배포본 폴더의 실행본으로 돌린 것처럼 source를 그 폴더로 둔다
    sb.write(&pkg.join("VERSION"), "2.0.2\n");
    let mut kept = record();
    assert!(
        kept["source"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with(".fullops/package/2.0.1/source")
    );
    kept["source"] = serde_json::json!(plugin_root);
    sb.write(&sb.home.join(".fullops/install.json"), &kept.to_string());
    let swapped = sb.fullops(
        &lead,
        &["install", "--only", "runtime"],
        &[("PATH", "../bin")],
        b"",
    );
    assert_eq!(swapped.code, Some(0), "{}", swapped.stderr);
    eprintln!("install --only runtime: {}ms", swapped.ms);
    // 옛 실행본은 이름만 바뀌어 남았다(같은 초에 바꿔도 앞의 옛 파일을 덮지 않는다)
    let olds = old_bins(&fixed);
    assert_eq!(olds.len(), 2);
    assert!(olds.iter().all(|old| std::fs::read(old).unwrap() == before));
    // 실행 중이던 hook은 옛 실행본으로 끝까지 돌아 통과를 낸다
    use std::io::Write;
    let event = serde_json::json!({"hook_event_name": "Stop", "session_id": "sid-n2", "cwd": lead});
    running
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let done = running.wait_with_output().unwrap();
    assert_eq!(done.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&done.stdout)
            .trim_start()
            .starts_with('{')
    );
    // 다음 호출부터 새 실행본이다
    assert_eq!(record()["version"], "2.0.2");
    assert_eq!(record()["previous"], "2.0.1");
    let version = run_fixed(sb, &fixed, &lead, &["--version"], b"");
    assert_eq!(version.status.code(), Some(0));

    // Codex처럼 고정 위치 실행본이 hook을 받는 경우: 실행 중인 자기 자신을 S-04가 바꾼다(Windows도 실행 중인 exe의 이름은 바꿀 수 있다)
    sb.write(&pkg.join("VERSION"), "2.0.3\n");
    let own = run_fixed(
        sb,
        &fixed,
        &lead,
        &["hook", "codex", "--plugin-root", &plugin_root],
        start("sid-n2-c").to_string().as_bytes(),
    );
    assert_eq!(own.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&own.stdout)
            .trim_start()
            .starts_with('{')
    );
    assert_eq!(record()["version"], "2.0.3");
    // 세 번째 교체에서 가장 오래된 옛 실행본을 지운다(최근 2개만 남긴다)
    assert_eq!(old_bins(&fixed).len(), 2);
    assert!(fixed.is_file());

    // --rollback은 가장 최근 옛 파일로 되돌린다
    let back = sb.fullops(
        &lead,
        &["install", "--rollback"],
        &[("PATH", "../bin")],
        b"",
    );
    assert_eq!(back.code, Some(0), "{}", back.stderr);
    assert_eq!(record()["version"], "2.0.2");
    assert_eq!(std::fs::read(&fixed).unwrap(), before);
    // 지우거나 되돌리는 인자에는 미리 보기가 없다: --dry-run과 함께 주면 아무것도 하지 않고 거절한다
    for args in [
        ["install", "--prune", "--dry-run"],
        ["install", "--rollback", "--dry-run"],
        ["install", "--remove-hooks", "--check"],
    ] {
        let refused = sb.fullops(&lead, &args, &[("PATH", "../bin")], b"");
        assert_eq!(refused.code, Some(1), "{args:?}: {}", refused.stderr);
    }
    assert_eq!(old_bins(&fixed).len(), 2);
    assert_eq!(record()["version"], "2.0.2");

    // 되돌린 버전은 고정된다: 플러그인(2.0.3)이 더 높아도 다음 SessionStart의 S-04가 다시 올리지 않는다
    assert_eq!(record()["pinned"], true);
    assert!(back.stdout.contains("고정했다"), "{}", back.stdout);
    let after = sb.hook(
        &["claude", "--plugin-root", &plugin_root],
        &lead,
        &start("sid-n2-d"),
    );
    assert_eq!(after.code, Some(0), "{}", after.stderr);
    assert_eq!(record()["version"], "2.0.2");
    assert_eq!(old_bins(&fixed).len(), 2);
    assert_eq!(std::fs::read(&fixed).unwrap(), before);
    let doctor = sb.fullops(&lead, &["doctor"], &[("PATH", "../bin")], b"");
    assert!(doctor.stdout.contains("고정돼 있다"), "{}", doctor.stdout);
    // 사람이 실행본 단계를 다시 하면 고정이 풀리고 플러그인의 버전이 올라간다
    let unpinned = sb.fullops(
        &lead,
        &["install", "--only", "runtime"],
        &[("PATH", "../bin")],
        b"",
    );
    assert_eq!(unpinned.code, Some(0), "{}", unpinned.stderr);
    assert_eq!(record()["version"], "2.0.3");
    assert!(record().get("pinned").is_none());
}

fn all_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                out.push(
                    path.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn sorted_keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .map(|o| o.keys().map(String::as_str).collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

/// Q9: `xtask dist`가 통합 패키지와 디렉터리판을 만든다. 호스트 CLI의 검증은 돌리지 않는다(`--no-validate`).
#[test]
fn q9_dist_builds_native_and_directory_packages() {
    let sb = fullops_testkit::Sandbox::empty();
    let prebuilt = sb.root.join("prebuilt");
    let binaries = [
        "fullops.exe",
        "fullops-darwin-arm64",
        "fullops-darwin-x64",
        "fullops-linux-x64",
        "fullops-linux-arm64",
    ];
    for name in binaries {
        sb.write(&prebuilt.join(name), name);
    }
    let out_root = sb.root.join("out");
    let mut cmd = sb.command(fullops_testkit::bin("xtask"), &sb.root);
    cmd.arg("dist")
        .arg("--root")
        .arg(&out_root)
        .arg("--prebuilt")
        .arg(&prebuilt)
        .arg("--no-validate")
        .env("PATH", &sb.bin_dir);
    let run = sb.run(cmd, b"");
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);

    let native = out_root.join("dist/native/fullops");
    let directory = out_root.join("dist/directory/fullops");
    let version = env!("CARGO_PKG_VERSION");
    let packaged = std::fs::read_to_string(native.join("VERSION")).unwrap();
    assert_eq!(packaged.trim(), version);

    // 네 매니페스트
    let claude = json(&native.join(".claude-plugin/plugin.json"));
    assert_eq!(claude["name"], "fullops");
    assert_eq!(claude["version"], version);
    assert_eq!(claude["skills"], "./skills/");
    assert!(
        claude.get("hooks").is_none(),
        "Claude Code는 기본 자리(hooks/hooks.json)를 쓴다"
    );
    let wanted = serde_json::json!([
        {"name": "ponytail", "marketplace": "ponytail"},
        {"name": "eli5", "marketplace": "claude-community"},
        {"name": "skill-creator", "marketplace": "anthropic-plugin-directory"},
    ]);
    assert_eq!(claude["dependencies"], wanted);
    let codex = json(&native.join(".codex-plugin/plugin.json"));
    assert_eq!(codex["hooks"], "./hooks/codex.json");
    let grok = json(&native.join("hosts/grok/plugin.json"));
    assert_eq!(sorted_keys(&grok), ["description", "name", "version"]);
    let agy = json(&native.join("hosts/agy/plugin.json"));
    assert_eq!(
        sorted_keys(&agy),
        ["description", "displayName", "name", "version"]
    );

    // hook 등록 파일 셋: 타임아웃과 매처가 7.1·7.2절의 표와 같다
    let timeouts = [
        ("SessionStart", 10),
        ("UserPromptSubmit", 5),
        ("PreToolUse", 8),
        ("Stop", 20),
        ("StopFailure", 15),
    ];
    let hooks = json(&native.join("hooks/hooks.json"));
    for (event, seconds) in timeouts {
        let handler = &hooks["hooks"][event][0]["hooks"][0];
        assert_eq!(handler["timeout"], seconds, "{event}");
        assert_eq!(handler["command"], "${CLAUDE_PLUGIN_ROOT}/bin/fullops");
        assert_eq!(
            handler["args"],
            serde_json::json!(["hook", "claude", "--plugin-root", "${CLAUDE_PLUGIN_ROOT}"])
        );
        assert_eq!(handler["onFailure"], "continue");
        assert!(handler.get("shell").is_none());
    }
    assert_eq!(
        hooks["hooks"]["PreToolUse"][0]["matcher"],
        "Bash|PowerShell|Write|Edit|MultiEdit|Agent|Task|Workflow|AskUserQuestion"
    );
    assert!(hooks["hooks"]["SessionStart"][0].get("matcher").is_none());
    let codex_hooks = json(&native.join("hooks/codex.json"));
    assert_eq!(
        sorted_keys(&codex_hooks["hooks"]),
        ["PreToolUse", "SessionStart", "Stop", "UserPromptSubmit"]
    );
    assert_eq!(
        codex_hooks["hooks"]["PreToolUse"][0]["matcher"],
        "Bash|apply_patch|spawn_agent"
    );
    let start = &codex_hooks["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(start["additionalContextLimit"], 20000);
    assert_eq!(start["timeout"], 10);
    let posix = start["command"].as_str().unwrap();
    assert!(posix.starts_with("exec sh -c '") && posix.contains("$HOME/.fullops/bin/fullops"));
    let windows = start["commandWindows"].as_str().unwrap();
    assert!(windows.contains(r"%USERPROFILE%\.fullops\bin\fullops.exe"));
    assert!(windows.contains(r"${PLUGIN_ROOT}\bin\fullops.exe") && !windows.contains("$HOME"));
    let agy_hooks = json(&native.join("hosts/agy/hooks.json"));
    assert_eq!(
        sorted_keys(&agy_hooks["fullops"]),
        ["PreToolUse", "SessionStart", "Stop"]
    );
    assert_eq!(
        agy_hooks["fullops"]["Stop"][0]["command"],
        "\"bin/fullops\" hook agy --event Stop --in-place"
    );
    assert_eq!(agy_hooks["fullops"]["Stop"][0]["timeout"], 20);
    // agy 매처는 `|`를 못 써서 도구 이름마다 한 항목이다
    let matchers: Vec<&str> = agy_hooks["fullops"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["matcher"].as_str().unwrap())
        .collect();
    assert_eq!(matchers, fullops_core::deps::AGY_PRE_TOOLS);
    assert_eq!(
        agy_hooks["fullops"]["PreToolUse"][0]["hooks"][0]["command"],
        "\"bin/fullops\" hook agy --event PreToolUse --in-place"
    );

    // MCP 파일 셋: Context7 원격 HTTP
    let url = "https://mcp.context7.com/mcp";
    for file in [".mcp.json", "hosts/grok/.mcp.json"] {
        let server = &json(&native.join(file))["mcpServers"]["context7"];
        assert_eq!(server["url"], url, "{file}");
        assert!(server.get("command").is_none());
    }
    assert_eq!(
        json(&native.join("hosts/agy/mcp_config.json")),
        serde_json::json!({"mcpServers": {"context7": {"url": url}}})
    );

    // 바이너리와 런처, 의존 목록
    for name in binaries.iter().chain(&["fullops"]) {
        assert!(native.join("bin").join(name).is_file(), "bin/{name}");
    }
    let launcher = std::fs::read_to_string(native.join("bin/fullops")).unwrap();
    assert!(launcher.starts_with("#!/bin/sh\n") && !launcher.contains('\r'));
    assert_eq!(
        std::fs::read(native.join("deps.toml")).unwrap(),
        std::fs::read(repo_root().join("plugin/deps.toml")).unwrap()
    );
    assert!(native.join("INSTALL.md").is_file() && native.join("releases/2.0.0.md").is_file());

    // 디렉터리판: Codex 파일, hosts/, 의존 선언이 없고 hook이 --in-place다
    for gone in [".codex-plugin", "hooks/codex.json", "hosts"] {
        assert!(!directory.join(gone).exists(), "디렉터리판에 {gone}");
    }
    let dir_manifest = json(&directory.join(".claude-plugin/plugin.json"));
    assert!(dir_manifest.get("dependencies").is_none());
    assert!(dir_manifest["userConfig"].get("context7_api_key").is_some());
    let dir_hooks = json(&directory.join("hooks/hooks.json"));
    assert_eq!(
        dir_hooks["hooks"]["Stop"][0]["hooks"][0]["args"],
        serde_json::json!(["hook", "claude", "--in-place"])
    );
    let dir_mcp = json(&directory.join(".mcp.json"));
    assert_eq!(dir_mcp["mcpServers"]["context7"]["url"], url);

    for package in [&native, &directory] {
        let files = all_files(package);
        // 스킬 아홉 개가 하위 폴더째 있다
        for file in all_files(&repo_root().join("plugin/skills")) {
            assert!(files.contains(&format!("skills/{file}")), "skills/{file}");
        }
        assert!(files.contains(&"skills/fullops-motion/templates/README.md".to_string()));
        let skills: std::collections::BTreeSet<&str> = files
            .iter()
            .filter_map(|f| f.strip_prefix("skills/")?.split('/').next())
            .collect();
        assert_eq!(skills.len(), 10, "{skills:?}");
        // G4: 배포본의 스크립트는 스킬이 부르는 둘뿐이다
        let scripts: Vec<&String> = files
            .iter()
            .filter(|f| {
                [".py", ".js", ".cjs", ".mjs"]
                    .iter()
                    .any(|ext| f.ends_with(ext))
            })
            .collect();
        assert_eq!(
            scripts,
            [
                "skills/fullops-frontend/measure.mjs",
                "skills/fullops-motion/render.mjs"
            ]
        );
        // SHA256SUMS가 모든 파일을 덮고 값이 맞다
        let sums = std::fs::read_to_string(package.join("SHA256SUMS")).unwrap();
        let listed: Vec<(&str, &str)> = sums.lines().filter_map(|l| l.split_once("  ")).collect();
        assert_eq!(listed.len(), files.len() - 1);
        for (hash, file) in listed {
            let bytes = std::fs::read(package.join(file)).unwrap();
            assert_eq!(hash, sha256(&bytes), "{file}");
        }
    }

    // 루트의 마켓플레이스 카탈로그 둘이 통합 패키지 폴더를 가리킨다
    let claude_market = json(&out_root.join(".claude-plugin/marketplace.json"));
    assert_eq!(claude_market["name"], "fullops");
    assert_eq!(claude_market["plugins"][0]["name"], "fullops");
    assert_eq!(
        claude_market["plugins"][0]["source"],
        "./dist/native/fullops"
    );
    let codex_market = json(&out_root.join(".agents/plugins/marketplace.json"));
    assert_eq!(
        codex_market["plugins"][0]["source"]["path"],
        "./dist/native/fullops"
    );
    assert!(!out_root.join(".grok-plugin").exists());
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 스킬 문서에 나오지만 `fullops`의 것이 아닌 옵션: Orca의 `worker_done --outcome`과 `reply --id --body`, 호스트 CLI의 `--trust`, `npx --yes`, Orca의 `--approve`.
const FOREIGN_OPTIONS: &[&str] = &[
    // fullops-frontend의 measure.mjs
    "setup",
    "by",
    "why",
    "outcome",
    "id",
    "body",
    "trust",
    "yes",
    "approve",
    // fullops-test의 browser.md(Chrome의 옵션)
    "headless",
    "user-data-dir",
    "screenshot",
    "dump-dom",
    // fullops-rsi의 rsi 워크트리·Orca 자동화 예시(`orca worktree create`, `orca automations create`, `git checkout`)
    "name",
    "base-branch",
    "detach",
    "provider",
    "workspace",
    "trigger",
    "time",
    "fresh-session",
    "precheck",
    "prompt",
];

/// 인자 해석기가 받는 긴 옵션 이름. 소스에서 읽는다: `Long("이름")`, 공통 옵션의 `"--이름"`, `review`의 `Parsed::new` 목록.
/// 어느 명령의 옵션인지는 가리지 않는다(문서의 오타와 없어진 옵션을 잡는 것이 목적이다).
fn cli_options() -> std::collections::BTreeSet<String> {
    let src = repo_root().join("crates/fullops/src");
    let mut text = std::fs::read_to_string(src.join("cli.rs")).unwrap();
    for file in all_files(&src.join("cmd")) {
        text.push_str(&std::fs::read_to_string(src.join("cmd").join(file)).unwrap());
    }
    let mut options = std::collections::BTreeSet::new();
    let name = |rest: &str| -> String {
        rest.chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect()
    };
    for mark in ["Long(\"", "\"--"] {
        options.extend(text.split(mark).skip(1).map(name));
    }
    for call in text.split("Parsed::new(args, ").skip(1) {
        let lists = call.split(")?").next().unwrap_or_default();
        options.extend(lists.split('"').skip(1).step_by(2).map(str::to_string));
    }
    options.remove("");
    options
}

/// 스킬 문서와 INSTALL.md: Python 표기가 없고, 가리키는 명령과 스킬 이름이 실제와 같다(설계 18.2절 F의 확인).
#[test]
fn skill_docs_name_real_commands_and_skills() {
    let sb = fullops_testkit::Sandbox::empty();
    let help = sb.cli(&sb.root, &["help"]).stdout;
    let commands: std::collections::BTreeSet<&str> = help
        .lines()
        .filter_map(|l| l.strip_prefix("  "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(commands.contains("dispatch") && commands.contains("install"));
    let skills_dir = repo_root().join("plugin/skills");
    let mut known: std::collections::BTreeSet<String> = std::fs::read_dir(&skills_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(known.len(), 10, "{known:?}");
    // 의존 목록이 설치하는 스킬의 이름. OCR CLI와 그 delegate 스킬은 목록에 없다
    let deps = std::fs::read_to_string(repo_root().join("plugin/deps.toml")).unwrap();
    for name in [
        "caveman",
        "diagram-design",
        "frontend-design",
        "ui-ux-pro-max",
        "impeccable",
        "web-design-guidelines",
    ] {
        assert!(deps.contains(&format!("names = [\"{name}\"]")), "{name}");
        known.insert(name.to_string());
    }
    // 스킬이 아니라 Orca 패널 플러그인의 id다(INSTALL.md의 Orca 패널 절)
    known.insert("fullops-panel".to_string());
    for banned in ["open-code-review", "\"ocr\"", "npm "] {
        assert!(
            !deps.to_lowercase().contains(banned),
            "deps.toml에 {banned}"
        );
    }

    let options = cli_options();
    assert!(options.contains("request-file") && options.contains("finished"));
    let mut docs: Vec<PathBuf> = all_files(&skills_dir)
        .into_iter()
        .filter(|f| f.ends_with("SKILL.md") && !f.starts_with("fullops-motion/"))
        .map(|f| skills_dir.join(f))
        .collect();
    assert_eq!(docs.len(), 9);
    docs.push(repo_root().join("plugin/INSTALL.md"));
    // 스킬의 참조 파일(점진적 공개)도 같은 명령·옵션 검사를 받는다. 실행본 경로 표기는 본문에만 요구한다
    let references: Vec<PathBuf> = all_files(&skills_dir)
        .into_iter()
        .filter(|f| {
            f.ends_with(".md") && !f.ends_with("SKILL.md") && !f.starts_with("fullops-motion/")
        })
        .map(|f| skills_dir.join(f))
        .collect();
    assert!(references.len() >= 5, "{references:?}");
    for doc in docs.into_iter().chain(references) {
        let is_reference = !doc.ends_with("SKILL.md") && !doc.ends_with("INSTALL.md");
        let text = std::fs::read_to_string(&doc).unwrap();
        let name = doc.display();
        for banned in [
            "python3",
            " python ",
            ".py",
            "subagent_level",
            "squad/fullops.json",
        ] {
            assert!(!text.contains(banned), "{name}: `{banned}`");
        }
        // `fullops <명령>`은 실제 명령이어야 한다
        let mut words = text
            .split(|c: char| c.is_whitespace() || c == '`' || c == '(' || c == ')')
            .peekable();
        while let Some(word) = words.next() {
            let is_program =
                word == "fullops" || word.ends_with("/fullops") || word.ends_with("fullops.exe");
            let Some(next) = words.peek() else { break };
            let is_command = !next.is_empty() && next.chars().all(|c| c.is_ascii_lowercase());
            if is_program && is_command {
                assert!(
                    commands.contains(next) || *next == "hook",
                    "{name}: `fullops {next}`는 없는 명령이다"
                );
            }
        }
        // `--옵션`은 인자 해석기가 받는 이름이어야 한다(Orca와 호스트 CLI의 옵션은 따로 적는다)
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
            let Some(option) = word.strip_prefix("--").filter(|o| !o.is_empty()) else {
                continue;
            };
            assert!(
                options.contains(option) || FOREIGN_OPTIONS.contains(&option),
                "{name}: `--{option}`은 없는 옵션이다"
            );
        }
        // 가리키는 스킬 이름이 있다
        for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
            let looks_like_skill = (word.starts_with("fullops-") && word != "fullops-squad")
                || word == "setup-fullops"
                || word == "update-fullops";
            if looks_like_skill {
                assert!(known.contains(word), "{name}: 스킬 `{word}`가 없다");
            }
        }
        // Windows 경로 표기(설계 10.3절): 플러그인 폴더의 실행본을 적는 문서는 .exe 경로를 함께 적는다
        if text.contains("<플러그인 폴더>/bin/fullops") {
            assert!(text.contains(r"<플러그인 폴더>\bin\fullops.exe"), "{name}");
        }
        assert!(
            is_reference || text.contains(r"%USERPROFILE%\.fullops\bin\fullops.exe"),
            "{name}: Windows의 고정 위치 실행본 경로가 없다"
        );
    }
}

/// `fullops-orca`가 worker 질문에 답하는 길, 설계 완료 뒤의 배정, 환경 파일 연결을 말한다(1.24.0 스킬의 절).
/// 본문이나 본문이 가리키는 참조 파일 어딘가에 있으면 된다(점진적 공개).
/// Orca 명령은 계약 문서(`docs/contracts/orca.md`)에 있는 꼴 그대로다.
#[test]
fn orca_skill_tells_how_to_answer_questions_and_continue_after_design() {
    let read = |path: &str| std::fs::read_to_string(repo_root().join(path)).unwrap();
    let core = read("plugin/skills/fullops-orca/SKILL.md");
    let mut skill = core.clone();
    for reference in ["questions.md", "recovery.md", "models.md"] {
        assert!(
            core.contains(&format!("]({reference})")),
            "본문이 {reference}를 가리키지 않는다"
        );
        skill.push_str(&read(&format!("plugin/skills/fullops-orca/{reference}")));
    }
    let reply = "orca orchestration reply --id <질문 메시지 ID> --body \"<답>\"";
    assert!(skill.contains(reply));
    assert!(read("docs/contracts/orca.md").contains("orchestration reply --id <msg_id> --body"));
    for needle in [
        "## 질문: lead가 전달한다",
        "--class design --role <설계 역할>",
        "fullops decision add --question \"<질문>\" --key <KEY> --blocks <KEY> --blocks <질문 메시지 ID>",
        "## 설계 완료 뒤",
        "fullops dispatch <KEY> --role <역할> --agent <CLI> --model <모델> --effort <effort>",
        "tester의 지시서는 구현 역할의 완료 보고를 병합한 뒤에 배정한다",
        "`fullops sync --role <역할>`",
    ] {
        assert!(skill.contains(needle), "fullops-orca: `{needle}`가 없다");
    }
    assert!(read("plugin/skills/fullops-work/SKILL.md").contains("preamble의 `ask`로 묻는다"));
}

fn toml_of(path: &Path) -> toml::Table {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// N3: Python판 레포를 전환했다가 되돌린다. 전환 직후와 되돌린 뒤의 레포를 본다.
#[test]
fn n3_migrate_round_trip() {
    let scenario = load("n3");
    guard("n3", &scenario);
    let mut driver = Driver::new(&scenario.setup);
    let lead = driver.sb.path("lead");
    // 전환은 옛 자리에서 하고 같은 실행에서 새 자리로 옮긴다. 되돌리기는 자리 옮김 커밋을 revert한 옛 자리에서 한다
    let (squad, fresh) = (lead.join(".fullops-squad"), lead.join(".fullops"));
    let mut migrated = false;
    for (index, step) in scenario.steps.iter().enumerate() {
        if step.pending.is_some() {
            continue;
        }
        let result = driver
            .step(step)
            .unwrap_or_else(|e| panic!("n3 {}단계: {e}", index + 1));
        if let Some(expect) = &step.expect {
            let diff = mismatches(expect, &result);
            assert!(
                diff.is_empty(),
                "n3 {}단계: {diff:?}\n{}",
                index + 1,
                result.output
            );
        }
        let args = step.list("args");
        if args == ["migrate", "--from-python", "--dry-run"] {
            // --dry-run은 아무것도 바꾸지 않는다
            assert!(squad.join("fullops.json").is_file() && !squad.join("fullops.toml").exists());
            assert!(result.output.contains("만들 fullops.toml"));
        }
        if args == ["migrate", "--from-python"] && !migrated {
            migrated = true;
            // 표식이 바뀌었고 레포 폴더가 새 자리로 갔다. 커밋 둘이 생겼고 작업 트리는 깨끗하다
            assert!(!squad.exists(), "옛 자리가 남았다");
            assert!(fresh.join("fullops.json.py-1.24.0").is_file());
            assert_eq!(
                driver.sb.git_ok(&lead, &["log", "--format=%s", "-2"]),
                "fullops: .fullops 자리로 옮김\nfullops: Python판에서 전환"
            );
            assert_eq!(driver.sb.git_ok(&lead, &["status", "--porcelain"]), "");
            let config = toml_of(&fresh.join("fullops.toml"));
            assert_eq!(
                config["applied_version"].as_str(),
                Some(env!("CARGO_PKG_VERSION"))
            );
            assert_eq!(config["schema"].as_integer(), Some(2));
            assert_eq!(config["mode"].as_str(), Some("coor"));
            assert_eq!(config["test_level"].as_str(), Some("lite"));
            assert_eq!(config["parallel"].as_str(), Some("read"));
            assert_eq!(config["routing"].as_str(), Some("legacy"));
            assert_eq!(config["git"]["remote"].as_str(), Some("origin"));
            assert_eq!(
                config["roles"]["architecture"]["kind"].as_str(),
                Some("design")
            );
            assert_eq!(config["roles"]["dev"]["kind"].as_str(), Some("worker"));
            assert_eq!(
                config["roles"]["dev"]["about"].as_str(),
                Some("서버 코드 구현과 테스트")
            );
            assert_eq!(config["review"]["min_code_lines"].as_integer(), Some(300));
            assert_eq!(config["review"]["always"][0].as_str(), Some("db/**"));
            // 보고서: 옮긴 값, 읽지 못한 줄, 사람이 고친 delegation.md
            for line in [
                "subagent_level lite → parallel = \"read\"",
                "구현까지 하위 에이전트로 나누려면 사람이 `on`으로, 끄려면 `off`로 고친다",
                "읽지 못한 표식 줄: - 형식이 다른 줄",
                "병렬 방침(8.15절)에 맞게 고친다",
                "열린 결정 1건, 보류 1건",
                "선행 과제 A-1는 끝난 것으로 넣었다",
                "`.fullops/` 자리로 옮겼다",
                "git revert",
            ] {
                assert!(
                    result.output.contains(line),
                    "보고서에 없다: {line}\n{}",
                    result.output
                );
            }
            assert!(!result.output.contains("이 줄은 라우팅 기준이 아니다"));
            let delegation =
                std::fs::read_to_string(fresh.join("guide/rules/delegation.md")).unwrap();
            assert!(delegation.contains("이 레포가 고쳐 쓴 규칙이다"));
            // 관리 블록 셋, 없던 .gitignore, 없는 템플릿, 빈 인박스 파일
            let agents = std::fs::read_to_string(lead.join("AGENTS.md")).unwrap();
            assert!(agents.contains("<!-- fullops:start -->") && agents.contains("fullops status"));
            assert!(!agents.contains("fullops-squad:start") && agents.starts_with("# 안내"));
            for name in ["CLAUDE.md", "GEMINI.md"] {
                let text = std::fs::read_to_string(lead.join(name)).unwrap();
                assert!(text.contains("<!-- fullops:start -->"), "{name}");
            }
            let ignore = std::fs::read_to_string(fresh.join(".gitignore")).unwrap();
            assert!(ignore.lines().any(|l| l == "local/") && !ignore.contains("jev"));
            assert!(ignore.lines().any(|l| l == "**/raw/"));
            assert!(
                fresh.join("guide/FULLOPS.md").is_file()
                    && fresh.join("config/lint.json").is_file()
            );
            assert!(fresh.join("templates/handover.md").is_file());
            assert!(!fresh.join("inbox/to_dev.md").exists());
            // 상태: 열린 결정과 보류만 가져왔고, 선행 과제는 끝난 것으로 들어갔다
            let state = json(&lead.join(".git/fullops/state.json"));
            let decisions = state["decisions"].as_array().unwrap();
            assert_eq!(decisions.len(), 1);
            assert_eq!(decisions[0]["id"], "D001");
            assert_eq!(decisions[0]["blocks"], serde_json::json!(["B-2"]));
            assert_eq!(decisions[0]["asked_at"], 1_793_502_000);
            // 닫힌 결정 D002는 가져오지 않지만 번호는 잇는다(새 결정이 Python판의 번호와 겹치지 않는다)
            assert_eq!(state["next_decision"], 3);
            assert_eq!(state["completions"][0]["key"], "C-3");
            assert_eq!(state["completions"][0]["hold"]["reason"], "검수 대기");
            let archive = std::fs::read_to_string(lead.join(".git/fullops/archive.jsonl")).unwrap();
            assert!(archive.contains("\"key\":\"A-1\"") && archive.contains("\"landed_at\""));
            // Python판 상태 폴더는 그대로이고 사본이 생겼다
            assert!(lead.join(".git/fullops-decisions/D001.json").is_file());
            assert!(
                lead.join(".git/fullops/py-backup/fullops-decisions/D002.json")
                    .is_file()
            );
        }
    }
    assert!(migrated);
    assert!(!fresh.exists(), "자리 옮김을 되돌린 뒤 새 자리가 남았다");
    // 되돌린 뒤: Python판 표식과 블록, 빈 인박스 파일이 돌아왔고 새 표식은 이름이 바뀌어 남았다
    assert!(squad.join("fullops.json").is_file() && !squad.join("fullops.json.py-1.24.0").exists());
    assert!(
        !squad.join("fullops.toml").exists() && squad.join("fullops.toml.rolled-back").is_file()
    );
    let agents = std::fs::read_to_string(lead.join("AGENTS.md")).unwrap();
    assert!(
        agents.contains("<!-- fullops-squad:start -->")
            && !agents.contains("<!-- fullops:start -->")
    );
    assert!(!lead.join("CLAUDE.md").exists());
    assert_eq!(
        std::fs::read_to_string(squad.join("handovers/to_dev.md")).unwrap(),
        ""
    );
    // 전환이 만든 .gitignore와 템플릿은 전환 전에 없던 파일이라 되돌리면 없어진다
    assert!(!squad.join(".gitignore").exists() && !squad.join("FULLOPS.md").exists());
    assert!(lead.join(".git/fullops/state.json").is_file());
}

/// R8: `subagent_level`을 `parallel`로 옮긴다. 기본값 lite와 값이 없던 레포는 `read`, 사람이 올린 값만 `on`이 되고 보고서가 그 사실을 낸다.
#[test]
fn r8_migrate_moves_subagent_level_to_parallel() {
    for (name, parallel) in [
        ("off", "off"),
        ("lite", "read"),
        ("full", "on"),
        ("missing", "read"),
    ] {
        let (driver, results) = play(&format!("r8-{name}"));
        let config = toml_of(&driver.sb.path("lead").join(".fullops/fullops.toml"));
        assert_eq!(config["parallel"].as_str(), Some(parallel), "{name}");
        let report = &results.last().unwrap().output;
        let off_notice = report.contains("1.24.0에서는 하위 위임이 꺼져 있었다");
        assert_eq!(off_notice, name == "missing", "{name}: {report}");
        if parallel == "on" {
            assert!(report.contains("읽기 전용만 허용하려면 `read`, 끄려면 `off`로 고친다"));
        }
        if parallel == "read" {
            assert!(report.contains("구현까지 하위 에이전트로 나누려면 사람이 `on`으로"));
        }
    }
}

/// Python판(1.24.0) 레포: N3의 준비 단계(전환 전 커밋)까지만 돌린다. 돌려주는 것은 구동기와 lead 체크아웃이다.
fn python_repo() -> (Driver, PathBuf) {
    let scenario = load("n3");
    let mut driver = Driver::new(&scenario.setup);
    for step in scenario
        .steps
        .iter()
        .take_while(|s| s.act != "runs_fullops")
    {
        driver.step(step).unwrap_or_else(|e| panic!("n3 준비: {e}"));
    }
    let lead = driver.sb.path("lead");
    assert_eq!(driver.sb.git_ok(&lead, &["status", "--porcelain"]), "");
    (driver, lead)
}

fn commit_all(sb: &fullops_testkit::Sandbox, repo: &Path, message: &str) {
    sb.git_ok(repo, &["add", "-A"]);
    sb.git_ok(repo, &["commit", "-q", "-m", message]);
}

const PY_MARKER: &str = ".fullops-squad/fullops.json";
const PY_MARKER_MOVED: &str = ".fullops-squad/fullops.json.py-1.24.0";
/// 자리를 옮긴 뒤의 옛 표식.
const PY_MARKER_AT_NEW: &str = ".fullops/fullops.json.py-1.24.0";

/// 자리 옮김 커밋을 되돌려 옛 자리로 돌아간다. `migrate --rollback`은 옛 자리에서만 된다(설계 13.3절).
fn revert_layout(sb: &fullops_testkit::Sandbox, repo: &Path) {
    let sha = sb.git_ok(
        repo,
        &[
            "log",
            "--format=%H",
            "-1",
            "--grep",
            "fullops: .fullops 자리로 옮김",
        ],
    );
    sb.git_ok(repo, &["revert", "--no-edit", &sha]);
}

/// 전환은 전부 되거나 전혀 안 된다: 중간에 실패하면 쓴 것을 되돌려 두 판의 표식이 함께 남지 않고,
/// 중간에 멈춘 전환은 `--rollback`과 다시 실행이 알아보고 끝낸다.
#[test]
fn migrate_is_all_or_nothing() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    let (squad, fresh) = (lead.join(".fullops-squad"), lead.join(".fullops"));
    let pre = sb.git_ok(&lead, &["rev-parse", "HEAD"]);
    let agents = std::fs::read(lead.join("AGENTS.md")).unwrap();
    let untouched = |when: &str| {
        assert!(
            squad.join("fullops.json").is_file() && !squad.join("fullops.toml").exists(),
            "{when}"
        );
        assert_eq!(sb.git_ok(&lead, &["status", "--porcelain"]), "", "{when}");
        assert_eq!(
            std::fs::read(lead.join("AGENTS.md")).unwrap(),
            agents,
            "{when}"
        );
    };
    // 전환이 끝나면 새 자리다
    let switched = || {
        !squad.exists()
            && fresh.join("fullops.json.py-1.24.0").is_file()
            && fresh.join("fullops.toml").is_file()
    };
    // 7단계 직전에 프로세스가 죽은 상태: 새 표식과 바뀐 파일이 있는데 Python판 표식이 그대로이고 아무것도 커밋되지 않았다.
    // 전환 커밋(자리 옮김 바로 앞 커밋)의 글을 전환 전 커밋 위에 풀어 놓고 옮긴 표식을 뺀다
    let half_done = || {
        let switch = sb.git_ok(&lead, &["rev-parse", "HEAD~1"]);
        sb.git_ok(&lead, &["reset", "-q", "--hard", &pre]);
        sb.git_ok(&lead, &["checkout", &switch, "--", "."]);
        sb.git_ok(&lead, &["reset", "-q"]);
        std::fs::remove_file(lead.join(PY_MARKER_MOVED)).unwrap();
    };

    // 쓰다가 실패할 것이 미리 보이면 시작하지 않는다: 읽기 전용 파일(Windows에서 편집기가 잡은 파일과 같다)
    let read_only = |on: bool| {
        let mut perm = std::fs::metadata(lead.join("AGENTS.md"))
            .unwrap()
            .permissions();
        perm.set_readonly(on);
        std::fs::set_permissions(lead.join("AGENTS.md"), perm).unwrap();
    };
    read_only(true);
    let blocked = sb.cli(&lead, &["migrate", "--from-python"]);
    read_only(false);
    assert_eq!(blocked.code, Some(2), "{}", blocked.stderr);
    assert!(blocked.stderr.contains("읽기 전용"), "{}", blocked.stderr);
    untouched("읽기 전용 파일로 거절된 뒤");

    // 마지막 단계(git mv)가 실패한다: 다른 git 프로세스가 색인을 잡고 있다
    let lock = lead.join(".git/index.lock");
    sb.write(&lock, "");
    let failed = sb.cli(&lead, &["migrate", "--from-python"]);
    std::fs::remove_file(&lock).unwrap();
    assert_ne!(failed.code, Some(0), "{}", failed.stdout);
    assert!(
        failed.stderr.contains("바꾼 것을 되돌렸다"),
        "{}",
        failed.stderr
    );
    untouched("실패한 전환 뒤");
    assert!(!lead.join(".git/fullops/py-backup/migrate.json").exists());
    // 새 판의 hook은 여전히 비활성이다
    let hook = sb.hook(
        &["claude"],
        &lead,
        &serde_json::json!({"hook_event_name": "SessionStart", "session_id": "sid-half", "cwd": lead, "source": "startup"}),
    );
    assert_eq!(hook.stdout.trim(), "{}");
    // 되돌릴 전환이 없으면 --rollback은 거절한다
    assert_eq!(sb.cli(&lead, &["migrate", "--rollback"]).code, Some(2));

    // 원인이 사라지면 다시 실행이 된다
    let again = sb.cli(&lead, &["migrate", "--from-python"]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(switched());

    half_done();
    assert!(lead.join(PY_MARKER).is_file() && squad.join("fullops.toml").is_file());
    // --rollback이 알아보고 전환 전으로 되돌린다
    let back = sb.cli(&lead, &["migrate", "--rollback"]);
    assert_eq!(back.code, Some(0), "{}", back.stderr);
    assert!(
        back.stdout.contains("끝나지 않은 전환을 되돌렸다"),
        "{}",
        back.stdout
    );
    untouched("끝나지 않은 전환을 --rollback으로 되돌린 뒤");

    // 같은 상태에서 다시 실행하면 먼저 되돌린 뒤 전환을 끝낸다
    assert_eq!(sb.cli(&lead, &["migrate", "--from-python"]).code, Some(0));
    half_done();
    let resumed = sb.cli(&lead, &["migrate", "--from-python"]);
    assert_eq!(resumed.code, Some(0), "{}", resumed.stderr);
    assert!(
        resumed.stderr.contains("끝나지 않은 전환을 되돌리고"),
        "{}",
        resumed.stderr
    );
    assert!(switched());
}

/// 심볼릭 링크인 엔트리 문서는 건너뛰고 알린다. 링크를 일반 파일로 바꾸지 않는다.
#[test]
fn migrate_skips_symlinked_entry_doc() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    // CLAUDE.md가 정본이고 AGENTS.md가 그 링크인 레포
    std::fs::rename(lead.join("AGENTS.md"), lead.join("CLAUDE.md")).unwrap();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file("CLAUDE.md", lead.join("AGENTS.md"));
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink("CLAUDE.md", lead.join("AGENTS.md"));
    if made.is_err() {
        eprintln!("심볼릭 링크를 만들 권한이 없는 환경이라 건너뛴다");
        return;
    }
    sb.git_ok(&lead, &["config", "core.symlinks", "true"]);
    commit_all(sb, &lead, "AGENTS.md는 CLAUDE.md의 링크");
    let is_link = || {
        std::fs::symlink_metadata(lead.join("AGENTS.md"))
            .unwrap()
            .file_type()
            .is_symlink()
    };

    let run = sb.cli(&lead, &["migrate", "--from-python"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(is_link());
    assert!(
        run.stdout
            .contains("심볼릭 링크라 건드리지 않는 것: AGENTS.md"),
        "{}",
        run.stdout
    );
    // 전환과 자리 옮김의 두 커밋 어디에도 링크는 들어가지 않았다
    let touched = sb.git_ok(&lead, &["diff", "--name-only", "HEAD~2", "HEAD"]);
    assert!(!touched.lines().any(|l| l == "AGENTS.md"), "{touched}");
    // 링크 대상인 CLAUDE.md는 자기 차례에 블록이 바뀐다
    let claude = std::fs::read_to_string(lead.join("CLAUDE.md")).unwrap();
    assert!(claude.contains("<!-- fullops:start -->") && !claude.contains("fullops-squad:start"));

    revert_layout(sb, &lead);
    assert_eq!(sb.cli(&lead, &["migrate", "--rollback"]).code, Some(0));
    assert!(is_link());
    let claude = std::fs::read_to_string(lead.join("CLAUDE.md")).unwrap();
    assert!(claude.contains("<!-- fullops-squad:start -->") && !claude.contains("fullops:start"));
}

/// 1.24.0의 `docs/agents/document-writing.md` 그대로(LF).
const DOC_WRITING_1_24: &str = "# 문서 작성 규칙\n\nFullOps가 작성하는 Markdown 문서에 적용한다. 기획·설계·실행 계획·핸드오버·컨텍스트·QA·리뷰·조립 문서를 포함한다.\n기존 문서는 다음 수정 때 적용한다. 빈 인박스와 원본 외부 문서·도구 로그는 그대로 보존한다. 플러그인 스킬의 front matter는 호스트의 스킬 스키마를 따른다.\n\n## Front matter\n\n문서 맨 위에 `title`, `status`, `updated`, `owner`, `summary`를 등록한다. 과제 문서는 `tasks`에 과제 키를 연결한다.\n`status`는 문서 승인 상태(`draft`, `review`, `approved`)다. 작업 진행 상태는 본문에 쓴다. `approved`에는 승인 근거가 필요하다.\n`updated`는 마지막 수정 날짜다. `owner`는 담당 역할이다. `summary`는 목적과 핵심 내용을 설명하는 한 줄이다. 검색은 `title`과 `summary`를 사용하므로 파일명 반복으로 채우지 않는다.\n\n`python3 <deliverables.py> --repo <레포 루트> --stamp --path <.fullops-squad 기준 경로> --owner <역할> --summary <한 줄 요약> --task <과제 키>`로 쓴다.\nD01–D13 원천 문서는 같은 명령에 `--id DNN`을 추가한다. 이때 `id`와 인덱스 상태도 관리한다. 기존 front matter와 본문은 보존된다.\n`work.py new`는 핸드오버의 front matter를 생성한다. 본문 첫 줄은 `# <과제 키> — <목표>`로 유지한다.\n코드 위치는 `jev_find.py find --scope code`로 찾는다. 문서는 `--scope documents`로 별도 탐색한다. 두 지도를 분리해 문서 후보가 코드 후보를 밀어내는 것을 방지한다. 커밋된 HEAD만 검색한다. 메타데이터가 없는 기존 문서는 본문 제목을 사용한다.\n\n## 한국어 STE 작성 원칙\n\n[ASD-STE100](https://www.asd-ste100.org/about_STE.html)의 명확한 기술 문장 원칙을 한국어에 적용한다. 영어 사전과 문법을 검증한 ASD-STE100 준수 문서로 표시하지 않는다.\n\n- 한 문장에 한 가지 사실이나 동작을 쓴다. 긴 문장은 나눈다.\n- 주체와 대상을 명시한다. 동작은 능동형으로 쓴다. 절차는 실행 순서대로 번호를 붙인다.\n- 한 단계에는 한 동작을 쓴다. 조건을 동작 앞에 쓴다. 동작 뒤에 확인 가능한 결과를 쓴다.\n- 같은 개념에는 같은 용어를 쓴다. 프로젝트 정본의 용어를 사용하고 새 약어는 처음에 설명한다.\n- 수치·단위·경로·버전·완료 조건을 명시한다. 추측은 미확정으로 표시하고 필요한 근거를 적는다.\n- 경고는 관련 동작 앞에 쓴다. 위험과 피하는 방법을 명시한다.\n- 코드·식별자·명령·인용문은 원문을 유지한다. 한국어 문장에 영어 단어 수 제한을 기계적으로 적용하지 않는다.\n\n작성자와 검토자는 front matter, 용어 일관성, 문장별 단일 의미, 절차 순서, 확인 가능한 결과를 확인한다. 자동 메타데이터 검사는 문장의 의미나 STE 준수를 보증하지 않는다.\n";

/// 1.24.0 기본 글 그대로인 템플릿 문서는 새 템플릿으로 바꾸고(setup이 찍은 front matter는 남긴다),
/// 사람이 고친 문서는 두고 남은 Python판 명령을 파일과 줄로 알린다. 되돌리면 옛 글이 그대로 돌아온다.
#[test]
fn migrate_replaces_stock_templates_and_reports_python_commands() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    let (squad, fresh) = (lead.join(".fullops-squad"), lead.join(".fullops"));
    let front = "---\ntitle: 문서 작성 규칙\nstatus: draft\nupdated: 2026-11-01\nowner: coordinator\nsummary: 문서 작성 규칙\n---\n";
    let triage = squad.join("docs/agents/document-writing.md");
    sb.write(&triage, &format!("{front}\n{DOC_WRITING_1_24}"));
    let edited = "# Lint 게이트\n\n우리 팀은 `python3 scripts/lint.py --repo .`로 돌린다.\n파이썬 이야기가 없는 줄.\n끝나면 work.py finish를 부른다.\n";
    sb.write(&squad.join("lint/README.md"), edited);
    sb.write(&squad.join(".gitignore"), "*.log");
    commit_all(sb, &lead, "1.24.0 템플릿");

    for args in [
        &["migrate", "--from-python", "--dry-run"][..],
        &["migrate", "--from-python"],
    ] {
        let run = sb.cli(&lead, args);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let replaced = run
            .stdout
            .lines()
            .find(|l| l.contains("새 템플릿으로 바꾸는 파일"))
            .unwrap_or_else(|| panic!("{}", run.stdout));
        assert!(
            replaced.contains(".fullops-squad/docs/agents/document-writing.md"),
            "{replaced}"
        );
        assert!(!replaced.contains("lint/README.md"), "{replaced}");
        assert!(
            run.stdout
                .contains(".fullops-squad/lint/README.md 3, 5번 줄"),
            "{}",
            run.stdout
        );
    }
    let template = std::fs::read_to_string(
        repo_root().join("crates/fullops/assets/repo/guide/agents/document-writing.md"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    // 바꾼 글은 새 자리에 있다
    assert_eq!(
        std::fs::read_to_string(fresh.join("guide/agents/document-writing.md")).unwrap(),
        format!("{front}\n{template}")
    );
    assert_eq!(
        std::fs::read_to_string(fresh.join("guide/lint.md")).unwrap(),
        edited
    );
    // 전환은 .gitignore에 줄을 더하지 않고, 자리 옮김이 새 템플릿의 줄을 더한다
    assert_eq!(
        std::fs::read_to_string(fresh.join(".gitignore")).unwrap(),
        "*.log\n.env*\n!.env.example\nlocal/\n**/raw/\n"
    );

    revert_layout(sb, &lead);
    assert_eq!(sb.cli(&lead, &["migrate", "--rollback"]).code, Some(0));
    assert_eq!(
        std::fs::read_to_string(&triage).unwrap(),
        format!("{front}\n{DOC_WRITING_1_24}")
    );
    assert_eq!(
        std::fs::read_to_string(squad.join(".gitignore")).unwrap(),
        "*.log"
    );
}

/// 되돌린 문서는 바이트까지 원래대로다. 닫힌 결정의 번호를 건너뛰고, 되돌린 사이 Python판에서 닫힌 결정과 풀린 보류는
/// 다시 전환할 때 열린 채 남지 않는다. `--dry-run` 보고서에도 PLANS.md 문법 오류가 나온다.
#[test]
fn migrate_again_after_rollback_follows_python_state() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    let squad = lead.join(".fullops-squad");
    let state = || json(&lead.join(".git/fullops/state.json"));
    let ids = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_string())
            .collect()
    };
    // 블록 앞에 빈 줄이 여럿인 문서와 문법이 틀린 PLANS.md 행
    let agents = "# 안내\n\n\n\n<!-- fullops-squad:start -->\n## FullOps Squad\n<!-- fullops-squad:end -->\n";
    sb.write(&lead.join("AGENTS.md"), agents);
    let plans = std::fs::read_to_string(squad.join("PLANS.md")).unwrap();
    sb.write(
        &squad.join("PLANS.md"),
        &plans.replace("| B-2 |", "| B/2 |"),
    );
    commit_all(sb, &lead, "준비");

    let dry = sb.cli(&lead, &["migrate", "--from-python", "--dry-run"]);
    assert_eq!(dry.code, Some(0), "{}", dry.stderr);
    assert!(dry.stdout.contains("PLANS.md 문법 오류"), "{}", dry.stdout);
    let first = sb.cli(&lead, &["migrate", "--from-python"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert!(first.stdout.contains("PLANS.md 문법 오류"));

    // Python판의 닫힌 결정 D002와 번호가 겹치지 않는다
    let added = sb.cli(
        &lead,
        &["decision", "add", "--question", "새 질문", "--key", "B-9"],
    );
    assert!(added.stdout.contains("D003"), "{}", added.stdout);
    // 전환 뒤 사람이 전환이 만든 CLAUDE.md에 자기 절을 더했다
    let claude = std::fs::read_to_string(lead.join("CLAUDE.md")).unwrap();
    sb.write(&lead.join("CLAUDE.md"), &format!("{claude}\n## 우리 절\n"));
    commit_all(sb, &lead, "전환 뒤 작업");

    // 새 자리에서는 되돌리지 않는다. 자리 옮김 커밋을 되돌린 옛 자리에서 한다
    let refused = sb.cli(&lead, &["migrate", "--rollback"]);
    assert_eq!(refused.code, Some(2), "{}", refused.stdout);
    assert!(refused.stderr.contains("git revert"), "{}", refused.stderr);
    revert_layout(sb, &lead);
    let back = sb.cli(&lead, &["migrate", "--rollback"]);
    assert_eq!(back.code, Some(0), "{}", back.stderr);
    // 전환이 쓴 그대로인 문서는 전환 전 바이트로 돌아오고, 사람이 고친 문서는 전환이 넣은 블록만 빠진다
    assert_eq!(
        std::fs::read_to_string(lead.join("AGENTS.md")).unwrap(),
        agents
    );
    let claude = std::fs::read_to_string(lead.join("CLAUDE.md")).unwrap();
    assert!(claude.contains("## 우리 절") && !claude.contains("fullops:start"));
    assert!(!lead.join("GEMINI.md").exists());
    commit_all(sb, &lead, "되돌림");

    // 되돌린 사이 Python판에서 D001에 답하고 보류를 풀었다
    let decision = lead.join(".git/fullops-decisions/D001.json");
    let answered = std::fs::read_to_string(&decision)
        .unwrap()
        .replace("\"status\": \"open\"", "\"status\": \"answered\"");
    sb.write(&decision, &answered);
    sb.write(
        &lead.join(".git/fullops-integration/held.json"),
        "{\"message\": \"msg_held_1\", \"key\": \"C-3\", \"sha\": null, \"integrated\": true}",
    );
    assert_eq!(ids(&state()["decisions"]), ["D001", "D003"]);
    let second = sb.cli(&lead, &["migrate", "--from-python"]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    assert!(
        second.stdout.contains("열린 결정 0건, 보류 0건")
            && second.stdout.contains("2건은 state.json에서 뺐다"),
        "{}",
        second.stdout
    );
    // 새 판에서 연 결정은 그대로다
    assert_eq!(ids(&state()["decisions"]), ["D003"]);
    assert!(ids(&state()["completions"]).is_empty());
    let status = sb.cli(&lead, &["status"]);
    assert!(!status.stdout.contains("D001"), "{}", status.stdout);
}

/// `init`은 Python판 레포를 거절하고(두 판의 표식을 함께 만들지 않는다), 표식이 한 쌍이 아닌 관리 블록은 고치지 않고 알린다.
#[test]
fn init_refuses_python_repo_and_keeps_broken_block() {
    let (driver, lead) = python_repo();
    let refused = driver
        .sb
        .cli(&lead, &["init", "--roles", "dev", "--local-only"]);
    assert_eq!(refused.code, Some(2), "{}", refused.stdout);
    assert!(
        refused.stderr.contains("FullOps[init]")
            && refused.stderr.contains("fullops migrate --from-python"),
        "{}",
        refused.stderr
    );
    assert!(!lead.join(".fullops/fullops.toml").exists());
    assert_eq!(driver.sb.git_ok(&lead, &["status", "--porcelain"]), "");

    let sb = fullops_testkit::Sandbox::empty();
    let repo = sb.init_repo("fresh");
    let made = sb.cli(&repo, &["init", "--roles", "dev", "--local-only"]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    // 사람이 끝 표식 줄을 지우고 그 아래에 자기 절을 썼다
    let agents = std::fs::read_to_string(repo.join("AGENTS.md")).unwrap();
    let edited =
        agents.replace("<!-- fullops:end -->", "") + "\n## 우리 팀 규칙\n지우면 안 되는 내용\n";
    sb.write(&repo.join("AGENTS.md"), &edited);
    for round in 0..2 {
        let again = sb.cli(&repo, &["init"]);
        assert_eq!(again.code, Some(0), "{}", again.stderr);
        assert!(
            again.stdout.contains("표식이 한 쌍이 아니라") && again.stdout.contains("AGENTS.md"),
            "{}",
            again.stdout
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("AGENTS.md")).unwrap(),
            edited,
            "{round}번째 다시 실행"
        );
    }
    // upgrade의 필수 적용 검사도 깨진 블록을 통과로 보지 않는다
    let path = repo.join(".fullops/fullops.toml");
    let lowered = std::fs::read_to_string(&path).unwrap().replace(
        &format!("applied_version = \"{}\"", env!("CARGO_PKG_VERSION")),
        "applied_version = \"1.24.0\"",
    );
    sb.write(&path, &lowered);
    let verify = sb.cli(&repo, &["upgrade", "--verify"]);
    assert_eq!(verify.code, Some(2), "{}", verify.stdout);
    assert!(
        verify.stdout.contains("[managed-block]"),
        "{}",
        verify.stdout
    );
}

/// `init`: 없는 파일만 만들고, 다시 실행하면 이어서 하며, `--parallel`과 원격 역할 브랜치를 다룬다.
#[test]
fn init_mode_and_upgrade() {
    let sb = fullops_testkit::Sandbox::empty();
    let repo = sb.init_repo("fresh");
    let origin = sb.root.join("origin.git");
    let origin_text = origin.to_string_lossy().into_owned();
    sb.git_ok(
        &sb.root,
        &["init", "-q", "--bare", "-b", "main", &origin_text],
    );
    sb.git_ok(&repo, &["remote", "add", "origin", &origin_text]);
    sb.git_ok(&repo, &["push", "-q", "-u", "origin", "main"]);
    let squad = repo.join(".fullops");
    let init = [
        "init",
        "--roles",
        "coor,designer,dev",
        "--kind",
        "designer=design",
        "--kind",
        "coor=coordinator",
    ];

    // --dry-run은 쓰지 않는다
    let dry: Vec<&str> = init.iter().copied().chain(["--dry-run"]).collect();
    let planned = sb.cli(&repo, &dry);
    assert_eq!(planned.code, Some(0), "{}", planned.stderr);
    assert!(planned.stdout.contains("origin/fullops/dev") && !squad.exists());

    let made = sb.cli(&repo, &init);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    let config = toml_of(&squad.join("fullops.toml"));
    assert_eq!(config["parallel"].as_str(), Some("read"));
    assert_eq!(config["test_level"].as_str(), Some("lite"));
    assert_eq!(config["mode"].as_str(), Some("coor"));
    assert_eq!(config["roles"]["designer"]["kind"].as_str(), Some("design"));
    assert_eq!(
        config["roles"]["dev"]["branch"].as_str(),
        Some("fullops/dev")
    );
    for file in [
        "fullops.toml",
        "PLANS.md",
        ".gitignore",
        ".env.example",
        "config/lint.json",
        "config/review.json",
        "guide/FULLOPS.md",
        "guide/project.md",
        "guide/lint.md",
        "guide/rules/delegation.md",
        "guide/rules/common/testing.md",
        "guide/agents/document-writing.md",
        "templates/handover.md",
        "templates/review-report.md",
        "templates/intent.md",
        "inbox/.gitkeep",
        "tasks/.gitkeep",
        "docs/deliverables/README.md",
    ] {
        assert!(squad.join(file).is_file(), "{file}");
    }
    // 2.2.0: 모델 후보는 fullops.toml의 [models]이고 orca-agents.md는 만들지 않는다
    assert!(!squad.join("guide/orca-agents.md").exists());
    let delegation = std::fs::read_to_string(squad.join("guide/rules/delegation.md")).unwrap();
    assert!(delegation.contains("병렬 진행") && delegation.contains("--brief"));
    for name in ["AGENTS.md", "CLAUDE.md", "GEMINI.md"] {
        let text = std::fs::read_to_string(repo.join(name)).unwrap();
        assert!(
            text.contains("<!-- fullops:start -->") && text.contains("fullops status"),
            "{name}"
        );
    }
    // 원격 역할 브랜치가 생겼다. 커밋은 하지 않았다
    let heads = sb.git_ok(&repo, &["ls-remote", "--heads", "origin"]);
    for branch in ["fullops/coor", "fullops/designer", "fullops/dev"] {
        assert!(heads.contains(&format!("refs/heads/{branch}")), "{branch}");
    }
    assert!(
        sb.git_ok(&repo, &["status", "--porcelain"])
            .contains(".fullops/")
    );
    assert_eq!(sb.git_ok(&repo, &["rev-list", "--count", "HEAD"]), "1");

    // 다시 실행: 사람이 고친 파일은 그대로이고 역할과 방침만 더한다
    sb.write(&squad.join("guide/project.md"), "# 이 레포의 정본\n");
    let mut agents = std::fs::read_to_string(repo.join("AGENTS.md")).unwrap();
    agents.insert_str(0, "# 우리 안내\n\n");
    sb.write(&repo.join("AGENTS.md"), &agents);
    let again = sb.cli(&repo, &["init", "--roles", "ops", "--parallel", "ultra"]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert_eq!(
        std::fs::read_to_string(squad.join("guide/project.md")).unwrap(),
        "# 이 레포의 정본\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("AGENTS.md")).unwrap(),
        agents
    );
    let config = toml_of(&squad.join("fullops.toml"));
    assert_eq!(config["parallel"].as_str(), Some("ultra"));
    assert_eq!(config["roles"]["ops"]["kind"].as_str(), Some("worker"));
    assert!(config["roles"].get("dev").is_some());
    let unknown = sb.cli(&repo, &["init", "--roles", "dev", "--parallel", "max"]);
    assert_eq!(unknown.code, Some(1));

    // doctor의 병렬 방침 행: ultra면 사용량과 권한 모드를 알린다
    let doctor = sb.fullops(&repo, &["doctor"], &[("PATH", "../bin")], b"");
    assert_eq!(doctor.code, Some(0), "{}", doctor.stderr);
    assert!(
        doctor
            .stdout
            .contains("울트라코드로 띄운다. 사용량이 빨리 준다")
    );
    assert!(
        doctor
            .stdout
            .contains("auto나 bypass가 아니면 Workflow 실행마다 승인 창에서 멈춘다")
    );

    // mode: 등록 역할만 주 담당이 된다. dev → coor는 없다
    assert_eq!(
        sb.cli(&repo, &["mode", "dev", "--primary-role", "nobody"])
            .code,
        Some(1)
    );
    assert_eq!(sb.cli(&repo, &["mode", "coor"]).code, Some(1));
    let switched = sb.cli(&repo, &["mode", "dev", "--primary-role", "dev"]);
    assert_eq!(switched.code, Some(0), "{}", switched.stderr);
    let config = toml_of(&squad.join("fullops.toml"));
    assert_eq!(config["mode"].as_str(), Some("dev"));
    assert_eq!(config["primary_role"].as_str(), Some("dev"));
    assert_eq!(config["primary_branch"].as_str(), Some("main"));
    assert_eq!(config["parallel"].as_str(), Some("ultra"));

    // 이미 dev 모드면 다른 브랜치에서 init을 다시 불러도 주 담당 브랜치는 그대로다
    sb.git_ok(&repo, &["switch", "-q", "-c", "side"]);
    let dev = ["init", "--mode", "dev", "--primary-role", "ops"];
    let rerun = sb.cli(&repo, &dev);
    assert_eq!(rerun.code, Some(0), "{}", rerun.stderr);
    let path = squad.join("fullops.toml");
    let config = toml_of(&path);
    assert_eq!(config["primary_role"].as_str(), Some("ops"));
    assert_eq!(config["primary_branch"].as_str(), Some("main"));
    // coor에서 dev로 바꿀 때는 지금 브랜치를 적는다
    let text = std::fs::read_to_string(&path).unwrap();
    sb.write(&path, &text.replace("mode = \"dev\"", "mode = \"coor\""));
    assert_eq!(sb.cli(&repo, &dev).code, Some(0));
    assert_eq!(toml_of(&path)["primary_branch"].as_str(), Some("side"));
    sb.git_ok(&repo, &["switch", "-q", "main"]);
    sb.write(&path, &text);

    // upgrade: 적용 버전이 낮으면 릴리스 노트와 필수 적용을 내고, 통과한 --verify만 버전을 올린다
    let path = squad.join("fullops.toml");
    let lowered = std::fs::read_to_string(&path).unwrap().replace(
        &format!("applied_version = \"{}\"", env!("CARGO_PKG_VERSION")),
        "applied_version = \"1.24.0\"",
    );
    sb.write(&path, &lowered);
    std::fs::remove_file(repo.join("AGENTS.md")).unwrap();
    let notes = sb.cli(&repo, &["upgrade"]);
    assert_eq!(notes.code, Some(0), "{}", notes.stderr);
    assert!(notes.stdout.contains("릴리스 2.0.0") && notes.stdout.contains("[managed-block]"));
    assert_eq!(sb.cli(&repo, &["upgrade", "--verify"]).code, Some(2));
    assert_eq!(toml_of(&path)["applied_version"].as_str(), Some("1.24.0"));
    assert_eq!(sb.cli(&repo, &["init"]).code, Some(0));
    let verified = sb.cli(&repo, &["upgrade", "--verify"]);
    assert_eq!(
        verified.code,
        Some(0),
        "{}{}",
        verified.stdout,
        verified.stderr
    );
    assert_eq!(
        toml_of(&path)["applied_version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

/// RSI-41: 넘김 알림은 세션 핸들과 설치 판마다 한 번이다. 넘김은 매번 하고, 핸들이 없으면 매번 알린다.
#[test]
fn stale_forward_notice_is_once_per_session_and_version() {
    let sb = fullops_testkit::Sandbox::empty();
    let cwd = sb.path("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let fixed = sb
        .home
        .join(".fullops/bin")
        .join(format!("fullops{}", std::env::consts::EXE_SUFFIX));
    std::fs::create_dir_all(fixed.parent().unwrap()).unwrap();
    std::fs::copy(fullops_testkit::bin("fullops"), &fixed).unwrap();
    let install = |v: &str| {
        std::fs::write(
            sb.home.join(".fullops/install.json"),
            format!(r#"{{"version":"{v}"}}"#),
        )
        .unwrap()
    };
    install("99.0.0");
    let session = [("ORCA_AGENT_SESSION_ID", "s-1")];
    let noticed = |env: &[(&str, &str)]| {
        let run = sb.fullops(&cwd, &["why"], env, b"");
        // 넘겨받은 고정 위치 실행본이 답했다(낡은 실행본이 직접 답하지 않았다)
        assert!(run.code.is_some(), "{}", run.stderr);
        run.stderr.contains("보다 낮아")
    };
    assert!(noticed(&session));
    assert!(!noticed(&session));
    assert!(noticed(&[("ORCA_AGENT_SESSION_ID", "s-2")]));
    install("99.0.1");
    assert!(noticed(&session));
    assert!(!noticed(&session));
    // 세션 핸들이 없으면 매번
    assert!(noticed(&[]) && noticed(&[]));
}

/// 이슈 #84: 세션 PATH의 실행본이 설치본보다 낮으면 CLI는 경고하고 고정 위치 실행본으로 넘기고, doctor는 불일치를 알린다.
#[test]
fn stale_path_binary_forwards_to_fixed_and_doctor_reports() {
    let sb = fullops_testkit::Sandbox::empty();
    let cwd = sb.path("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let fixed = sb
        .home
        .join(".fullops/bin")
        .join(format!("fullops{}", std::env::consts::EXE_SUFFIX));
    std::fs::create_dir_all(fixed.parent().unwrap()).unwrap();
    std::fs::copy(fullops_testkit::bin("fullops"), &fixed).unwrap();
    std::fs::write(
        sb.home.join(".fullops/install.json"),
        r#"{"version":"99.0.0"}"#,
    )
    .unwrap();

    let run = sb.fullops(&cwd, &["why"], &[], b"");
    assert!(
        run.stderr.contains("설치본(99.0.0)보다 낮아"),
        "{}",
        run.stderr
    );
    // 넘겨받은 고정 위치 실행본은 자신이므로 다시 넘기지 않는다
    assert_eq!(run.stderr.matches("보다 낮아").count(), 1, "{}", run.stderr);

    let doctor = sb.fullops(&cwd, &["doctor"], &[("PATH", "../bin")], b"");
    assert!(!doctor.stderr.contains("보다 낮아"), "{}", doctor.stderr);
    assert!(
        doctor.stdout.contains("고정 위치 실행본(99.0.0)보다 낮다"),
        "{}",
        doctor.stdout
    );
}

/// P3·P6: doctor는 Python판 잔재와 지금 환경이 보지 않는 다른 홈을 알리기만 한다. 홈은 임시 폴더다(`APPDATA`도 그 아래).
#[test]
fn doctor_reports_python_leftovers_and_other_homes() {
    let sb = fullops_testkit::Sandbox::empty();
    let cwd = sb.path("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let doctor = |env: &[(&str, &str)]| {
        let mut all = vec![("PATH", "../bin"), ("FULLOPS_OFFLINE", "0")];
        all.extend_from_slice(env);
        let run = sb.fullops(&cwd, &["doctor"], &all, b"");
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        run.stdout
    };
    // 아무것도 없으면 두 행이 나오지 않는다
    let clean = doctor(&[]);
    assert!(
        !clean.contains("Python판 잔재") && !clean.contains("다른 홈"),
        "{clean}"
    );

    sb.install_fakes(&["claude"]);
    sb.host_rule(serde_json::json!({
        "when": ["claude", "plugin", "list"],
        // 꺼진 옛 플러그인도 잔재다(Orca 프로필마다 켜짐이 다르다)
        "stdout": [{ "id": "fullops-squad@fullops-squad", "enabled": false }, { "id": "fullops-meter@fullops-squad" }],
    }));
    // doctor의 orca_data와 같은 자리: Windows는 APPDATA(Sandbox가 홈 아래로 준다), 그 밖은 Electron 기본 경로
    let orca = if cfg!(windows) {
        sb.home.join("AppData/Roaming/orca")
    } else if cfg!(target_os = "macos") {
        sb.home.join("Library/Application Support/orca")
    } else {
        sb.home.join(".config/orca")
    };
    let profile = orca.join("claude-profiles/p1/home");
    let orca_codex = orca.join("codex-runtime-home/home");
    std::fs::create_dir_all(sb.home.join(".fullops-squad/runtime")).unwrap();
    std::fs::create_dir_all(sb.home.join(".claude")).unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    sb.write(&sb.home.join(".codex/fullops-deps.json"), "{}");
    sb.write(&orca_codex.join("fullops-deps.json"), "{}");
    let out = doctor(&[("CLAUDE_CONFIG_DIR", profile.to_str().unwrap())]);
    let row = |name: &str| -> String {
        let start = out
            .find(&format!("] {name}:"))
            .unwrap_or_else(|| panic!("{name}: {out}"));
        let rest = &out[start..];
        let end = rest[1..].find("\n[").map_or(rest.len(), |i| i + 1);
        rest[..end].to_string()
    };
    let python = row("Python판 잔재");
    assert!(
        python.contains("claude: fullops-squad@fullops-squad"),
        "{python}"
    );
    assert!(!python.contains("fullops-meter"), "{python}");
    assert!(
        python.contains("runtime") && python.contains("--retire-python"),
        "{python}"
    );
    assert_eq!(python.matches("fullops-deps.json").count(), 2, "{python}");
    let homes = row("다른 홈");
    // 지금 환경의 홈(프로필 p1, ~/.codex)은 빼고, ~/.claude와 Orca Codex 홈을 그 환경 변수로 안내한다
    // 임시 폴더 이름에 `p1`이 끼일 수 있어(macOS `/var/folders/q2/p1…`) 프로필 경로 조각으로 본다
    assert!(!homes.contains("claude-profiles"), "{homes}");
    assert!(
        homes.contains("`CLAUDE_CONFIG_DIR`") && homes.contains("--hosts claude"),
        "{homes}"
    );
    assert!(
        homes.contains("`CODEX_HOME`") && homes.contains("codex-runtime-home"),
        "{homes}"
    );
    // 에이전트가 따라 실행하지 않도록 사람이 정한다고 적는다
    assert!(homes.contains("사람이 정한다"), "{homes}");
    // 알리기만 한다: 아무것도 지우지 않았고 플러그인 목록 말고는 부르지 않았다
    assert!(sb.home.join(".fullops-squad/runtime").is_dir());
    assert!(orca_codex.join("fullops-deps.json").is_file());
    let calls = sb.host_calls();
    assert!(
        calls.iter().all(|c| {
            let argv = c["argv"].to_string();
            argv.contains("list") || argv.contains("--version")
        }),
        "{calls:?}"
    );
}

/// P5: `migrate --finalize`는 전환 2주 뒤 옛 판 상태를 `py-retired/<시각>/`로 옮긴다. 기본은 계획만 낸다.
#[test]
fn migrate_finalize_retires_python_state_after_two_weeks() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    let git = lead.join(".git");
    // 전환하지 않은 레포는 거절한다
    let early = sb.cli(&lead, &["migrate", "--finalize"]);
    assert_eq!(early.code, Some(2), "{}", early.stdout);
    assert!(
        early.stderr.contains("전환한 레포가 아니다"),
        "{}",
        early.stderr
    );
    assert_eq!(sb.cli(&lead, &["migrate", "--from-python"]).code, Some(0));
    // 옛 판에 남은 워크트리(전환과 자리 옮김의 두 커밋 앞)
    sb.git_ok(
        &lead,
        &["worktree", "add", "-q", "--detach", "../old", "HEAD~2"],
    );
    let old = sb.path("old");
    sb.write(&git.join("worktrees/old/fullops-gate/x.json"), "{}");

    // 2주가 지나지 않았다 / 옛 판 워크트리가 있다
    let young = sb.cli(&lead, &["migrate", "--finalize"]);
    assert_eq!(young.code, Some(2));
    assert!(
        young.stderr.contains("전환한 지 0일이다"),
        "{}",
        young.stderr
    );
    assert!(
        young.stderr.contains("아직 Python판 표식이 있는 워크트리"),
        "{}",
        young.stderr
    );
    // 그 워크트리도 전환 커밋을 받는다. 날짜는 아직이다
    let head = sb.git_ok(&lead, &["rev-parse", "HEAD"]);
    sb.git_ok(&old, &["checkout", "-q", "--detach", &head]);
    assert_eq!(sb.cli(&lead, &["migrate", "--finalize"]).code, Some(2));
    // --early는 날짜만 넘긴다
    assert_eq!(
        sb.cli(&lead, &["migrate", "--finalize", "--early"]).code,
        Some(0)
    );
    let record = git.join("fullops/py-backup/migrate.json");
    let mut value = json(&record);
    value["at"] = serde_json::json!(value["at"].as_i64().unwrap() - 15 * 24 * 60 * 60);
    sb.write(&record, &value.to_string());

    // 계획: 옮기지 않는다
    let plan = sb.cli(&lead, &["migrate", "--finalize"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    for line in [
        "계획",
        "fullops/py-backup",
        "fullops-decisions",
        "worktrees/old/fullops-gate",
        "git rm .fullops/fullops.json.py-1.24.0",
    ] {
        assert!(plan.stdout.contains(line), "{line}\n{}", plan.stdout);
    }
    assert!(record.is_file() && git.join("fullops-decisions").is_dir());

    // 실행: 지우지 않고 옮긴다. 새 판 상태와 레포 파일은 그대로다
    let applied = sb.cli(&lead, &["migrate", "--finalize", "--apply", "--json"]);
    assert_eq!(applied.code, Some(0), "{}", applied.stderr);
    let out: Value = serde_json::from_str(&applied.stdout).unwrap();
    let to = PathBuf::from(out["to"].as_str().unwrap());
    assert!(to.join("fullops/py-backup/migrate.json").is_file());
    assert!(to.join("fullops-decisions/D001.json").is_file());
    assert!(to.join("worktrees/old/fullops-gate/x.json").is_file());
    assert!(!git.join("fullops/py-backup").exists() && !git.join("fullops-decisions").exists());
    assert!(git.join("fullops/state.json").is_file());
    assert!(lead.join(PY_MARKER_AT_NEW).is_file());
    assert_eq!(sb.git_ok(&lead, &["status", "--porcelain"]), "");

    // 다시: 옮길 것이 없고 되돌리기 기록이 없다고 알린다
    let again = sb.cli(&lead, &["migrate", "--finalize"]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(
        again.stdout.contains("옮길 것이 없다") && again.stdout.contains("migrate.json"),
        "{}",
        again.stdout
    );
    // 다른 동작과 섞은 인자는 사용법 오류다
    for args in [
        &["migrate", "--finalize", "--dry-run"][..],
        &["migrate", "--rollback", "--apply"],
    ] {
        assert_ne!(sb.cli(&lead, args).code, Some(0), "{args:?}");
    }
}

/// 정리의 가장자리: 읽지 못한 되돌리기 기록은 '없음'이 아니다. 1.24.0이 쓰던 파일도 옮긴다.
/// 하나를 옮기지 못하면 나머지는 옮기고 되돌리기 재료는 남기며, 옮긴 것과 그 자리를 알린다.
#[test]
fn migrate_finalize_edge_cases() {
    let (driver, lead) = python_repo();
    let sb = &driver.sb;
    let git = lead.join(".git");
    assert_eq!(sb.cli(&lead, &["migrate", "--from-python"]).code, Some(0));
    let record = git.join("fullops/py-backup/migrate.json");
    let good = std::fs::read_to_string(&record).unwrap();

    // 깨진 기록: --early 없이는 거절하고, 기록이 없다고 하지 않는다
    sb.write(&record, "{ not json");
    let broken = sb.cli(&lead, &["migrate", "--finalize", "--apply"]);
    assert_eq!(broken.code, Some(2), "{}", broken.stdout);
    assert!(broken.stderr.contains("`at`"), "{}", broken.stderr);
    assert!(record.is_file() && git.join("fullops-decisions").is_dir());
    let plan = sb.cli(&lead, &["migrate", "--finalize", "--early"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    assert!(!plan.stdout.contains("이 PC에 없다"), "{}", plan.stdout);
    sb.write(&record, &good);

    // 1.24.0의 policy.py·setup.py·lint.py가 Git 디렉터리에 쓰던 파일
    for file in [
        "fullops-mode-transition.json",
        "fullops-setup.json",
        "fullops-lint.lock",
    ] {
        sb.write(&git.join(file), "{}");
    }
    let plan = sb.cli(&lead, &["migrate", "--finalize", "--early", "--json"]);
    let moves: Value = serde_json::from_str(&plan.stdout).unwrap();
    let moves: Vec<&str> = moves["moves"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for file in [
        "fullops-mode-transition.json",
        "fullops-setup.json",
        "fullops-lint.lock",
    ] {
        assert!(moves.contains(&file), "{file} {moves:?}");
    }
    // 되돌리기 재료가 맨 마지막이다
    assert_eq!(moves.last(), Some(&"fullops/py-backup"), "{moves:?}");

    // 열린 파일 때문에 하나를 옮기지 못한다(Windows에서 백신·색인기·옛 세션이 잡고 있는 경우)
    #[cfg(windows)]
    {
        sb.write(&git.join("fullops-search/code.json"), "{}");
        let held = std::fs::File::open(git.join("fullops-search/code.json")).unwrap();
        let partial = sb.cli(&lead, &["migrate", "--finalize", "--apply", "--early"]);
        drop(held);
        assert_eq!(partial.code, Some(1), "{}", partial.stdout);
        for line in [
            "py-retired",
            "  fullops-decisions",
            "fullops-search:",
            "fullops/py-backup:",
        ] {
            assert!(partial.stderr.contains(line), "{line}\n{}", partial.stderr);
        }
        assert!(record.is_file() && git.join("fullops-search/code.json").is_file());
        assert!(!git.join("fullops-decisions").exists());
        // 닫고 다시 실행하면 남은 것만 옮긴다
        let rest = sb.cli(&lead, &["migrate", "--finalize", "--apply", "--early"]);
        assert_eq!(rest.code, Some(0), "{}", rest.stderr);
        assert!(!record.exists() && !git.join("fullops-search").exists());
    }
}

/// 플러그인 목록을 읽지 못한 호스트는 빠졌다고도 정상이라고도 하지 않는다. 목록을 읽으면 그 알림이 없다.
#[test]
fn unread_plugin_lists_are_told_apart_from_missing_plugins() {
    for (code, unread) in [(1, true), (0, false)] {
        let sb = fullops_testkit::Sandbox::empty();
        let cwd = sb.path("work");
        std::fs::create_dir_all(&cwd).unwrap();
        sb.install_fakes(&["codex"]);
        sb.host_rule(serde_json::json!({
            "when": ["codex", "plugin", "list"], "stdout": { "installed": [] }, "exit": code,
        }));
        let run = |args: &[&str]| {
            let env = [("PATH", "../bin"), ("FULLOPS_OFFLINE", "0")];
            sb.fullops(&cwd, args, &env, b"")
        };
        let note = "codex: 플러그인 목록을 읽지 못해 플러그인이 빠졌는지 모른다. `codex plugin list --json`";
        let lost = "codex: plugin fullops@fullops";
        let check = run(&["install", "--check", "--hosts", "codex"]);
        // 설치 기록이 없어 어느 쪽이든 2다. 읽지 못한 것은 종료 코드를 바꾸지 않는다
        assert_eq!(check.code, Some(2), "{}{}", check.stdout, check.stderr);
        for text in [check.stdout, run(&["doctor"]).stdout] {
            assert_eq!(text.contains(note), unread, "{text}");
            assert_eq!(text.contains(lost), !unread, "{text}");
        }
    }
}

/// doctor의 `화면 확인 브라우저` 행: 적지 않았으면 Orca 안에서 orca, 밖에서 chrome이다. 적은 값은 쓸 수 없어도 바꾸지 않고 알린다.
#[test]
fn doctor_shows_the_browser_for_looking_at_pages() {
    let sb = fullops_testkit::Sandbox::empty();
    let repo = sb.path("repo");
    std::fs::create_dir_all(&repo).unwrap();
    sb.git_ok(&repo, &["init", "-q"]);
    sb.git_ok(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let init = sb.cli(&repo, &["init", "--roles", "dev", "--local-only"]);
    assert_eq!(init.code, Some(0), "{}", init.stderr);
    let config = repo.join(".fullops/fullops.toml");
    let plain = std::fs::read_to_string(&config).unwrap();
    let doctor = |browser: Option<&str>, in_orca: bool| {
        let table = browser.map(|b| format!("\n[test]\nbrowser = \"{b}\"\n"));
        sb.write(&config, &format!("{plain}{}", table.unwrap_or_default()));
        let mut env = vec![("PATH", "../bin")];
        if in_orca {
            env.push(("ORCA_TERMINAL_HANDLE", "term_1"));
        }
        let run = sb.fullops(&repo, &["doctor"], &env, b"");
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        run.stdout
    };
    let lost = |browser: &str| format!("지금 {browser} 브라우저를 쓸 수 없다");
    for (browser, in_orca, shown, missing) in [
        (None, true, "[정상] 화면 확인 브라우저: orca(기본값)", None),
        (
            None,
            false,
            "화면 확인 브라우저: chrome(기본값은 orca인데",
            None,
        ),
        (Some("orca"), true, "[정상] 화면 확인 브라우저: orca(", None),
        (
            Some("orca"),
            false,
            "[알림] 화면 확인 브라우저: orca(",
            Some("orca"),
        ),
        (
            Some("ego"),
            true,
            "[알림] 화면 확인 브라우저: ego(",
            Some("ego"),
        ),
        (
            Some("chrome"),
            true,
            "화면 확인 브라우저: chrome(`[test] browser`",
            None,
        ),
    ] {
        let text = doctor(browser, in_orca);
        assert!(text.contains(shown), "{browser:?} {in_orca}: {text}");
        if let Some(name) = missing {
            assert!(text.contains(&lost(name)), "{text}");
        }
    }
    // Orca 실행 파일이 없으면 다른 이름을 찾지 않고 chrome이다. Chrome도 없으면 "바꾸지 않았다"고 하지 않는다
    sb.write(&config, &plain);
    let env = [
        ("PATH", "../bin"),
        ("ORCA_TERMINAL_HANDLE", "term_1"),
        ("ORCA_CLI_COMMAND", "../bin/no-orca"),
        ("ProgramFiles", ""),
        // Windows가 시작할 때 이 값으로 ProgramFiles를 되돌린다
        ("ProgramW6432", ""),
        ("ProgramFiles(x86)", ""),
        ("LOCALAPPDATA", ""),
    ];
    let bare = sb.fullops(&repo, &["doctor"], &env, b"").stdout;
    assert!(
        bare.contains("(`../bin/no-orca`)이 없어 chrome으로 넘어갔다"),
        "{bare}"
    );
    assert!(!bare.contains("바꾸지 않았다"), "{bare}");
    // macOS는 `/Applications`의 Chrome을 가릴 수 없다
    assert!(
        cfg!(target_os = "macos") || bare.contains(&lost("chrome")),
        "{bare}"
    );
    assert!(doctor(Some("ego"), true).contains("적은 값이라 다른 브라우저로 바꾸지 않았다"));
    // 에이전트가 읽는 안내도 doctor와 같은 이름을 본다
    let guide = repo_root().join("plugin/skills/fullops-test/browser.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    for name in [
        "ORCA_AGENT_SESSION_ID",
        "ORCA_TERMINAL_HANDLE",
        "ORCA_CLI_COMMAND",
        "ORCA_DEV_REPO_ROOT",
        "orca-dev",
        "orca-ide",
    ] {
        assert!(guide.contains(&format!("`{name}`")), "{name}");
    }
    let unknown = doctor(Some("safari"), true);
    assert!(
        unknown.contains("fullops.toml: ") && unknown.contains("safari"),
        "{unknown}"
    );
    assert!(!unknown.contains("화면 확인 브라우저"), "{unknown}");
}

/// grok의 `trusted_folders.toml`이 TOML로 읽히지 않으면(옛 판이 같은 폴더를 두 번 적은 경우) doctor가 "신뢰 없음"이 아니라 그 원인을 알린다.
#[test]
fn doctor_names_a_broken_grok_trust_file() {
    let sb = fullops_testkit::Sandbox::empty();
    sb.install_fakes(&["grok"]);
    let repo = sb.path("repo");
    std::fs::create_dir_all(&repo).unwrap();
    sb.git_ok(&repo, &["init", "-q"]);
    sb.git_ok(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    // grok 행은 활성 레포에서만 나온다
    let init = sb.cli(&repo, &["init", "--roles", "dev", "--local-only"]);
    assert_eq!(init.code, Some(0), "{}", init.stderr);
    let grok_home = sb.root.join("grok-home");
    sb.write(
        &grok_home.join("trusted_folders.toml"),
        "[folders.\"/w/a\"]\ntrusted = true\n\n[folders.'/w/a']\ntrusted = true\n",
    );
    let run = sb.fullops(
        &repo,
        &["doctor"],
        &[
            ("PATH", "../bin"),
            ("FULLOPS_OFFLINE", "0"),
            ("GROK_HOME", &grok_home.to_string_lossy()),
        ],
        b"",
    );
    assert!(
        run.stdout.contains("TOML로 읽지 못한다") && !run.stdout.contains("폴더 신뢰가 필요하다"),
        "{}{}",
        run.stdout,
        run.stderr
    );
}

/// `light`는 최근 세션이 쓰지 않은 것만 고르고, 레포의 설정에 없는 항목만 더한다. 사용자의 전역 설정은 그대로다.
#[test]
fn light_drops_only_what_recent_sessions_never_used() {
    let sb = Driver::new(&Default::default()).sb;
    let lead = sb.path("lead");
    let config = sb.home.join("claude-home");
    let plugin = |name: &str, deps: Value, hook: bool| {
        let dir = sb.home.join("plugins").join(name);
        sb.write(
            &dir.join(".claude-plugin/plugin.json"),
            &serde_json::json!({ "dependencies": deps }).to_string(),
        );
        sb.write(&dir.join("skills/a/SKILL.md"), "");
        if hook {
            sb.write(&dir.join("hooks/hooks.json"), "{}");
        }
        serde_json::json!({ "id": format!("{name}@m"), "enabled": true, "installPath": dir })
    };
    let none = || serde_json::json!([]);
    sb.install_fakes(&["claude"]);
    sb.host_rule(serde_json::json!({
        "when": ["claude", "plugin", "list"],
        "stdout": [
            plugin("fullops", serde_json::json!(["base@m"]), true),
            plugin("base", none(), false),
            plugin("idle", none(), false),
            plugin("busy", none(), false),
            plugin("hooked", none(), true),
        ],
    }));
    sb.host_rule(serde_json::json!({
        "when": ["claude", "mcp", "list"],
        "stdout": "Checking…\n\nclaude.ai Wiki: https://w - ok\nclaude.ai Mail: https://m - ok\nlocal: npx x - ok\nplugin:idle:db: https://d - ok\n",
    }));
    sb.write(&lead.join("CLAUDE.md"), "`named` 스킬을 쓴다.\n");
    let settings = lead.join(".claude/settings.json");
    let old = "{\n  \"hooks\": {},\n  \"skillOverrides\": { \"mine\": \"on\" }\n}\n";
    sb.write(&settings, old);
    let global = config.join("settings.json");
    sb.write(&global, "{}");
    let line = |v: Value| format!("{v}\n");
    let call = |name: &str, input: Value| {
        line(
            serde_json::json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": name, "input": input }] } }),
        )
    };
    let names = [
        "called", "typed", "readme", "named", "mine", "kept", "caveman", "never", "base:a",
        "idle:a", "busy:a", "hooked:a",
    ];
    let record = [
        line(serde_json::json!({ "attachment": { "type": "skill_listing", "isInitial": true, "names": names } })),
        line(serde_json::json!({ "type": "user", "message": { "content": "<command-name>/typed</command-name>" } })),
        call("Skill", serde_json::json!({ "skill": "called" })),
        call("Skill", serde_json::json!({ "skill": "busy:a" })),
        call("Read", serde_json::json!({ "file_path": "C:\\x\\skills\\readme\\SKILL.md" })),
        call("mcp__claude_ai_Wiki__find", serde_json::json!({})),
    ]
    .concat();
    let folder: String = lead
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let light = |args: &[&str]| {
        let args = [&["light", "--json"], args].concat();
        let env = [("CLAUDE_CONFIG_DIR", config.to_str().unwrap())];
        sb.fullops(&lead, &args, &env, b"")
    };
    let session = |n: usize| {
        sb.write(
            &config.join(format!("projects/{folder}/{n}.jsonl")),
            &record,
        );
    };
    // 기록이 적으면 고르지 않는다
    session(0);
    assert_eq!(light(&["--write"]).code, Some(2));
    (1..10).for_each(session);
    let shown = light(&["--keep", "kept"]);
    assert_eq!(shown.code, Some(0), "{}", shown.stderr);
    let add = serde_json::json!({
        "skillOverrides": { "never": "user-invocable-only" },
        "enabledPlugins": { "idle@m": false },
        "deniedMcpServers": [{ "serverName": "claude.ai Mail" }, { "serverName": "local" }],
    });
    let out: Value = serde_json::from_str(&shown.stdout).unwrap();
    assert_eq!(out["add"], add);
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        old,
        "보여 주기만 한다"
    );
    assert_eq!(light(&["--keep", "kept", "--write"]).code, Some(0));
    let new = std::fs::read_to_string(&settings).unwrap();
    assert!(
        new.contains("\"hooks\": {}") && new.contains("\"mine\": \"on\""),
        "{new}"
    );
    let new: Value = serde_json::from_str(&new).unwrap();
    assert_eq!(
        new["skillOverrides"],
        serde_json::json!({ "mine": "on", "never": "user-invocable-only" })
    );
    // 다시 돌려도 더할 것이 없다
    let again: Value = serde_json::from_str(&light(&["--keep", "kept"]).stdout).unwrap();
    assert_eq!(again["add"], serde_json::json!({}));
    // 계정 연결을 하나도 안 쓰면 한 번에 끄고, 읽지 못하는 설정은 고치지 않는다
    for n in 0..10 {
        sb.write(
            &config.join(format!("projects/{folder}/{n}.jsonl")),
            &record.replace("claude_ai_Wiki", "other"),
        );
    }
    sb.write(&settings, "");
    let all: Value = serde_json::from_str(&light(&[]).stdout).unwrap();
    assert_eq!(all["add"]["disableClaudeAiConnectors"], true);
    assert_eq!(
        all["add"]["deniedMcpServers"],
        serde_json::json!([{ "serverName": "local" }])
    );
    sb.write(&settings, "{ // 주석\n}");
    assert_eq!(light(&["--write"]).code, Some(1));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{ // 주석\n}");
    assert_eq!(std::fs::read_to_string(&global).unwrap(), "{}");
}
