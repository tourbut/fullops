//! 흐름 명령(묶음 C)의 통합 시험. `scenarios/`의 C 몫 시나리오를 `rs` 구동기로 돌리고,
//! 시나리오 파일이 단언하지 못하는 것(fake-orca가 받은 인자와 spec, `state.json`, 실행 중에 정해지는 SHA, 강제 종료)을 본다.
//! 실제 Orca·네트워크·사용자 홈은 건드리지 않는다.

use fullops_testkit::driver::mismatches;
use fullops_testkit::scenario::{load, parse};
use fullops_testkit::{Driver, Run, Sandbox, Setup, StepResult, bin, orca_shapes, run_scenario};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn scenario(id: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scenarios")
        .join(format!("{id}.toml"));
    let scenario = load(&path).unwrap_or_else(|e| panic!("{e}"));
    let results = run_scenario(&scenario).unwrap_or_else(|e| panic!("{id}: {e}"));
    // 다른 묶음에 기대던 단계까지 실제로 돈다
    assert!(results.iter().all(|r| r.verdict != "pending"), "{id}");
}

macro_rules! scenarios {
    ($($name:ident => $id:literal),+ $(,)?) => {
        $(#[test] fn $name() { scenario($id) })+
    };
}

scenarios! {
    scenario_d1 => "d1", scenario_d2 => "d2", scenario_d3 => "d3", scenario_d4 => "d4",
    scenario_d5 => "d5", scenario_d6 => "d6", scenario_d8 => "d8",
    scenario_h4 => "h4", scenario_h5 => "h5",
    scenario_i5 => "i5", scenario_i6 => "i6", scenario_i7 => "i7", scenario_j5 => "j5",
    scenario_r2 => "r2", scenario_r2_off => "r2-off", scenario_r2_ultra => "r2-ultra",
    scenario_r3 => "r3", scenario_r3_off => "r3-off", scenario_r4 => "r4",
    scenario_r6 => "r6", scenario_r6_off => "r6-off",
}

/// 단계 묶음을 돌리고 단계에 적은 기대를 단언한다.
fn steps(driver: &mut Driver, text: &str) -> Vec<StepResult> {
    let scenario = parse(&format!("name = \"flow\"\n{text}")).unwrap();
    scenario
        .steps
        .iter()
        .map(|step| {
            let result = driver.step(step).unwrap();
            let diff = step.expect.as_ref().map(|e| mismatches(e, &result));
            assert!(
                diff.as_ref().is_none_or(Vec::is_empty),
                "{}: {diff:?}\n{}",
                step.act,
                result.output
            );
            result
        })
        .collect()
}

const DISPATCH: &str = "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n";
const SUBDISPATCH: &str = "[[step]]\nact = \"worker_subdispatches\"\nrole = \"dev\"\nkey = \"A-1\"\nbrief = \"src/b.py를 맡는다\"\nexpect = { verdict = \"pass\" }\n";

/// 인박스의 완료 보고 절을 채우고 커밋한다.
fn report(role: &str) -> String {
    format!(
        "[[step]]\nact = \"edits_file\"\nwho = \"{role}\"\npath = \".fullops/inbox/to_{role}.md\"\nold = \"## 완료 보고\\n\"\n\
         new = \"## 완료 보고\\n\\n구현과 확인을 마쳤다.\\n\"\n[[step]]\nact = \"commits\"\nwho = \"{role}\"\n"
    )
}

fn state(sb: &Sandbox) -> Value {
    let path = sb.path("lead").join(".git/fullops/state.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("state.json"))
        .expect("state.json 형식")
}

fn out(run: &Run) -> Value {
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

fn calls(sb: &Sandbox, word: &str) -> Vec<Value> {
    let has = |call: &Value| {
        call["argv"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == word))
    };
    sb.orca_calls().into_iter().filter(has).collect()
}

/// 호출의 `--이름` 다음 값.
fn flag(call: &Value, name: &str) -> Option<String> {
    let argv = call["argv"].as_array()?;
    let at = argv.iter().position(|a| a == name)?;
    argv.get(at + 1)?.as_str().map(str::to_string)
}

/// 그 역할 워크트리의 설정에 `[git].push_role_branch = true`를 넣고 커밋한다(다른 PC의 worker를 쓰는 레포. R-07).
fn push_role_branch(sb: &Sandbox, who: &str) {
    let dir = sb.path(who);
    let path = dir.join(".fullops/fullops.toml");
    let text = read(&path).replace(
        "[git]
",
        "[git]
push_role_branch = true
",
    );
    sb.write(&path, &text);
    sb.git_ok(&dir, &["commit", "-qam", "push_role_branch"]);
}

fn head(sb: &Sandbox, who: &str) -> String {
    sb.git_ok(&sb.path(who), &["rev-parse", "HEAD"])
}

/// 상태 파일과 Orca 인자에 쓰는 경로 표기(`/` 구분).
fn path_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "기다리다 끝났다: {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn dispatch_records_state_and_sends_the_spec() {
    let mut d = Driver::new(&Setup::default());
    // 원본 체크아웃의 미추적 환경 파일은 대상 워크트리에 연결된다
    d.sb.write(
        &d.sb.path("lead").join(".fullops/.env"),
        "TOKEN_FOR_TEST=1\n",
    );
    // worker의 첫 프롬프트 hook이 상태 기록보다 먼저 돌아 세션 파일에만 묶였다
    let worker = fullops_store::discover(&d.sb.path("dev")).unwrap().unwrap();
    let session = json!({"v": 1, "sid": "w1", "host": "claude", "started_at": 1, "last_seen": 1, "terminal": "term_1",
        "mode_at_start": ["coor", null, null], "anchor": null, "turn": 1, "prompt_fp": null,
        "dispatch": {"id": "ctx_1", "task": "task_1", "bound_by": "preamble"}, "routed": [], "blocks": {}, "noticed": []});
    d.sb.write(
        &worker.local().join("sessions/w1.json"),
        &session.to_string(),
    );
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let st = state(sb);
    let dispatch = &st["dispatches"][0];
    assert_eq!(dispatch["bound_session"], "w1");
    assert_eq!(st["dispatches"].as_array().map(Vec::len), Some(1));
    for (name, value) in [
        ("id", "ctx_1"),
        ("task_id", "task_1"),
        ("terminal", "term_1"),
        ("run", "run_1"),
        ("key", "A-1"),
        ("role", "dev"),
        ("purpose", "build"),
        ("session_mode", "fresh"),
    ] {
        assert_eq!(dispatch[name], value, "{name}");
    }
    assert_eq!(
        dispatch["tuple"],
        json!({"agent": "claude", "model": "test-model", "effort": "medium"})
    );
    assert!(dispatch["sub_of"].is_null() && dispatch["settled"].is_null());
    let request = dispatch["request"].as_str().unwrap();
    assert!(
        request.len() == 36
            && request.split('-').map(str::len).eq([8, 4, 4, 4, 12])
            && request.as_bytes()[14] == b'4',
        "{request}"
    );
    assert_eq!(st["runs"][0]["id"], "run_1");
    assert_eq!(st["runs"][0]["owner"], "lead");
    assert_eq!(st["tasks"]["A-1"]["last_tuple"]["agent"], "claude");

    let start = &calls(sb, "worker-start")[0];
    let dev = sb.path("dev").to_string_lossy().replace('\\', "/");
    assert_eq!(flag(start, "--worktree"), Some(format!("path:{dev}")));
    for (name, value) in [
        ("--run", "run_1"),
        ("--spec-file", "-"),
        ("--agent", "claude"),
        ("--model", "test-model"),
        ("--effort", "medium"),
        ("--timeout-ms", "90000"),
        ("--retry-request", request),
    ] {
        assert_eq!(flag(start, name).as_deref(), Some(value), "{name}");
    }
    let spec = start["stdin"].as_str().unwrap();
    let base = sb.git_ok(&sb.path("lead"), &["rev-parse", "HEAD~1"]);
    assert!(
        spec.starts_with(&format!(
            "Task key: A-1; Purpose: implementation; Role: dev; Handover: {dev}/.fullops/inbox/to_dev.md; \
             Base: {base}; Test level: lite; Parallel: on. 병렬 방침 on: "
        )),
        "{spec}"
    );
    assert!(
        spec.contains("(`Agent`)")
            && spec.contains("`fullops dispatch A-1 --brief \"<맡길 파일 묶음과 완료 조건>\"`")
    );
    assert!(
        spec.ends_with(
            "끝나면 fullops done을 실행하고 출력된 본문으로 preamble의 worker_done을 한 번 보낸다"
        ),
        "{spec}"
    );
    assert!(!spec.contains("ultracode") && !spec.contains("Read only"));

    // 준비 커밋이 기본 브랜치·대상 워크트리에 갔다. 원격에는 올리지 않는다(push는 승인 뒤)
    let lead = sb.path("lead");
    assert_eq!(
        sb.git_ok(&lead, &["log", "-1", "--format=%s"]),
        "fullops: 배정 준비 A-1"
    );
    assert_eq!(sb.git_ok(&lead, &["rev-parse", "main"]), head(sb, "lead"));
    assert_ne!(
        sb.git_ok(&lead, &["rev-parse", "origin/main"]),
        head(sb, "lead")
    );
    assert!(sb.path("dev").join(".fullops/inbox/to_dev.md").is_file());
    assert_eq!(
        std::fs::read_to_string(sb.path("dev").join(".fullops/.env")).unwrap(),
        "TOKEN_FOR_TEST=1\n"
    );
    let status: Value = serde_json::from_str(
        &std::fs::read_to_string(lead.join(".git/fullops/status.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(status["dispatches"][0]["key"], "A-1");
    assert_eq!(status["tasks"][0]["stage"], "assigned");
}

#[test]
fn ultra_starts_only_new_claude_terminals_with_ultracode() {
    let mut d = Driver::new(&Setup {
        parallel: "ultra".into(),
        ..Setup::default()
    });
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"orca_sends\"\n[[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nterminal = \"term_1\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\n[[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nagent = \"codex\"\nmodel = \"m\"\neffort = \"high\"\nexpect = {{ verdict = \"pass\" }}\n"
        ),
    );
    // 같은 과제의 배정을 다시 내려면 앞의 것이 정산돼야 한다(D-10). 그래서 앞 배정의 보고를 받고 다음을 냈다
    let starts = calls(&d.sb, "worker-start");
    assert_eq!(flag(&starts[0], "--effort").as_deref(), Some("ultracode"));
    assert!(
        starts[0]["stdin"]
            .as_str()
            .unwrap()
            .contains("울트라코드가 켜져 있으면")
    );
    // 있는 터미널에는 agent·model·effort를 넘기지 않는다
    assert_eq!(flag(&starts[1], "--terminal").as_deref(), Some("term_1"));
    assert!(flag(&starts[1], "--effort").is_none() && flag(&starts[1], "--agent").is_none());
    assert_eq!(flag(&starts[2], "--effort").as_deref(), Some("high"));
    assert!(
        starts[2]["stdin"]
            .as_str()
            .unwrap()
            .contains("(`spawn_agent`)")
    );
    // 기록에는 준 값 그대로 남는다
    let st = state(&d.sb);
    assert_eq!(st["dispatches"][0]["tuple"]["effort"], "medium");
    assert_eq!(st["dispatches"][1]["session_mode"], "retain");
}

#[test]
fn dispatch_killed_midway_starts_the_worker_once() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\n",
    );
    let sb = &d.sb;
    sb.orca_rule(json!({"when": ["orchestration", "run-create"], "times": 1, "stdout": orca_shapes::run_created("run_1")}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1, "sleep_ms": 3000,
                        "stdout": orca_shapes::worker_started("run_1", "ctx_k", "task_k", Some("term_k"))}));
    let lead = sb.path("lead");
    let mut child = sb
        .command(bin("fullops"), &lead)
        .args(["dispatch", "A-1", "--role", "dev"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Orca가 요청을 받은 뒤, 응답을 받기 전에 죽인다
    wait_until("worker-start 호출", || {
        calls(sb, "worker-start").len() == 1
    });
    child.kill().unwrap();
    child.wait().unwrap();
    let st = state(sb);
    let request = st["dispatches"][0]["request"].as_str().unwrap().to_string();
    assert_eq!(st["dispatches"][0]["id"], format!("pending:{request}"));

    // 다시 실행하면 같은 요청 ID로 Orca가 기록해 둔 결과를 받는다
    let again = sb.cli(&lead, &["dispatch", "A-1", "--role", "dev", "--json"]);
    assert_eq!(out(&again)["dispatch"], "ctx_k");
    let starts = calls(sb, "worker-start");
    assert_eq!(starts.len(), 2);
    assert!(
        starts
            .iter()
            .all(|c| flag(c, "--retry-request").as_deref() == Some(&request))
    );
    assert_eq!(
        (starts[0]["replayed"].clone(), starts[1]["replayed"].clone()),
        (json!(false), json!(true))
    );
    let st = state(sb);
    assert_eq!(st["dispatches"].as_array().map(Vec::len), Some(1));
    assert_eq!(st["dispatches"][0]["id"], "ctx_k");
    assert_eq!(st["dispatches"][0]["terminal"], "term_k");
    assert_eq!(calls(sb, "run-create").len(), 1);
}

#[test]
fn refused_starts_leave_no_reservation() {
    scenario("i7");
    // 같은 흐름을 다시 돌려 요청 ID와 예약 기록을 본다
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\n",
    );
    let sb = &d.sb;
    sb.orca_rule(json!({"when": ["orchestration", "run-create"], "times": 1, "stdout": orca_shapes::run_created("run_1")}));
    sb.orca_rule(
        json!({"when": ["orchestration", "worker-start"], "times": 1, "exit": 1,
                        "stdout": orca_shapes::worker_start_failed("run_1", "ctx_f", "task_f")}),
    );
    sb.orca_rule(
        json!({"when": ["orchestration", "worker-start"], "times": 1, "exit": 1,
                        "stdout": orca_shapes::error("nested_worker_depth_exceeded", "가짜 거절")}),
    );
    let lead = sb.path("lead");
    for _ in 0..2 {
        let run = sb.cli(&lead, &["dispatch", "A-1", "--role", "dev"]);
        assert_eq!(run.code, Some(4), "{}", run.stderr);
        assert_eq!(state(sb)["dispatches"], json!([]));
    }
    // Orca 실행 파일이 없어도 예약 기록이 남지 않는다
    let missing = sb.fullops(
        &lead,
        &["dispatch", "A-1", "--role", "dev"],
        &[("ORCA_CLI_COMMAND", "fullops-no-such-orca")],
        b"",
    );
    assert_eq!(missing.code, Some(4), "{}", missing.stderr);
    assert_eq!(state(sb)["dispatches"], json!([]));
    let starts = calls(sb, "worker-start");
    assert_eq!(starts.len(), 2);
    assert_ne!(
        flag(&starts[0], "--retry-request"),
        flag(&starts[1], "--retry-request")
    );
}

#[test]
fn sub_dispatch_stays_in_the_parents_worktree() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let (lead_head, dev_head) = (head(&d.sb, "lead"), head(&d.sb, "dev"));
    steps(&mut d, SUBDISPATCH);
    let sb = &d.sb;
    let st = state(sb);
    let sub = &st["dispatches"][1];
    assert_eq!(
        (
            sub["id"].clone(),
            sub["sub_of"].clone(),
            sub["key"].clone(),
            sub["role"].clone()
        ),
        (json!("ctx_2"), json!("ctx_1"), json!("A-1"), json!("dev"))
    );
    assert_eq!(sub["brief"].as_str().map(str::len), Some(16));
    assert_eq!(sub["tuple"], st["dispatches"][0]["tuple"]);
    assert_eq!(st["runs"][1]["owner"], "dispatch:ctx_1");
    assert_eq!(st["runs"][1]["coordinator"], "term_1");
    // 글은 Orca로만 가고 상태 파일에는 없다
    assert!(!st.to_string().contains("src/b.py"));
    let start = &calls(sb, "worker-start")[1];
    let dev = sb.path("dev").to_string_lossy().replace('\\', "/");
    assert_eq!(flag(start, "--worktree"), Some(format!("path:{dev}")));
    assert_eq!(flag(start, "--run").as_deref(), Some("run_2"));
    let spec = start["stdin"].as_str().unwrap();
    assert!(
        spec.contains("; Sub of: ctx_1; Scope: src/b.py를 맡는다. 병렬 방침 on:"),
        "{spec}"
    );
    assert!(
        spec.ends_with("preamble의 worker_done을 한 번 보낸다")
            && spec.contains("커밋·lint·fullops done은 하지 않는다")
    );
    assert!(
        !spec.contains("--brief"),
        "하위 worker의 spec에는 하위 배정 문장이 없다"
    );
    // 인박스·커밋·push가 없다
    assert_eq!((head(sb, "lead"), head(sb, "dev")), (lead_head, dev_head));

    // 하위 보고는 completion을 만들지 않고 부모가 처리 표시한다
    sb.orca_mail(
        "run_2",
        orca_shapes::message(
            "msg_sub",
            "worker_done",
            "ctx_2",
            "task_2",
            "끝",
            "src/b.py를 고쳤다",
            Some("succeeded"),
        ),
    );
    let got = sb.fullops(
        &sb.path("dev"),
        &["wait", "--run", "run_2", "--json"],
        &[("ORCA_TERMINAL_HANDLE", "term_1")],
        b"",
    );
    let got = out(&got);
    assert_eq!(got["orca_wakes"], true);
    assert_eq!(got["actionable"][0]["ack_by"], "ack");
    let st = state(sb);
    assert_eq!(st["completions"], json!([]));
    assert_eq!(st["dispatches"][1]["settled"]["how"], "done");
    assert_eq!(calls(sb, "--wait").len(), 0);
}

#[test]
fn wait_takes_messages_that_arrive_between_peek_and_consume() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let done = orca_shapes::message(
        "msg_1",
        "worker_done",
        "ctx_1",
        "task_1",
        "끝",
        "A-1 끝",
        Some("failed"),
    );
    let question = orca_shapes::message(
        "msg_2",
        "question",
        "ctx_1",
        "task_1",
        "질문",
        "어느 쪽",
        None,
    );
    sb.orca_rule(json!({"when": ["orchestration", "check", "--peek"], "times": 1, "stdout": orca_shapes::checked(vec![done.clone()])}));
    sb.orca_rule(json!({"when": ["orchestration", "check"], "times": 1, "stdout": orca_shapes::checked(vec![done, question])}));
    let got = out(&sb.cli(
        &sb.path("lead"),
        &["wait", "--run", "run_1", "--no-wait", "--json"],
    ));
    let ids: Vec<&str> = got["actionable"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, ["msg_1", "msg_2"]);
    // 실패 보고와 질문은 lead가 처리한 뒤 --ack로 표시한다
    assert_eq!(got["actionable"][0]["outcome"], "failed");
    assert_eq!(
        (
            got["actionable"][0]["ack_by"].clone(),
            got["actionable"][1]["ack_by"].clone()
        ),
        (json!("ack"), json!("ack"))
    );
    assert_eq!(got["actionable"][1]["body"], "어느 쪽");
    let next = got["next"].as_str().unwrap();
    assert!(next.contains("--ack msg_1 --no-wait"), "{got}");
    assert!(
        next.contains("`orca orchestration reply --id msg_2 --body \"<답>\"` 뒤 `fullops wait --run run_1 --ack msg_2 --no-wait`"),
        "{got}"
    );
    let st = state(sb);
    assert_eq!(st["messages"].as_array().map(Vec::len), Some(2));
    assert!(
        !st.to_string().contains("어느 쪽"),
        "본문은 저장하지 않는다"
    );
    // 기록이 소비보다 먼저다: --peek 다음에 소비형
    let checks: Vec<bool> = calls(sb, "check")
        .iter()
        .map(|c| c["argv"].to_string().contains("--peek"))
        .collect();
    assert_eq!(checks.get(..2), Some(&[true, false][..]));
}

/// 시작하지 못한 worker 알림에 터미널 화면 끝 줄과 그 화면에서 읽은 원인(limit·credit)이 붙는다.
#[test]
fn wait_attaches_the_screen_and_cause_to_unstarted_workers() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let lead = sb.path("lead");
    let path = lead.join(".git/fullops/state.json");
    let mut st = state(sb);
    let started = st["dispatches"][0]["started_at"].as_i64().unwrap();
    st["dispatches"][0]["started_at"] = json!(started - 3600);
    std::fs::write(&path, st.to_string()).unwrap();
    let screen = |lines: &[&str]| {
        sb.orca_rule(json!({"when": ["terminal", "read", "--screen"], "times": 1,
            "stdout": {"ok": true, "result": {"terminal": {"handle": "term_1", "status": "running", "tail": lines, "truncated": false}}}}));
    };
    let wait = || out(&sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    screen(&["> ", "You've hit your usage limit · resets 6pm", "", ""]);
    let u = wait()["unstarted"][0].clone();
    assert_eq!(u["cause"], json!("limit"), "{u}");
    assert_eq!(
        u["screen"].as_array().and_then(|s| s.last()).cloned(),
        Some(json!("You've hit your usage limit · resets 6pm")),
        "{u}"
    );
    screen(&["Credit balance is too low"]);
    assert_eq!(wait()["unstarted"][0]["cause"], json!("credit"));
    screen(&["Welcome", "> "]);
    let u = wait()["unstarted"][0].clone();
    assert_eq!(
        (u["cause"].clone(), u["screen"][0].clone()),
        (json!(null), json!("Welcome")),
        "{u}"
    );
    // 사람용 줄에 원인과 화면이 나오고 재배정 원인이 채워진다
    screen(&["API Error: usage limit reached"]);
    let human = sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    assert!(
        human.stdout.contains("| 원인 limit")
            && human
                .stdout
                .contains("화면: API Error: usage limit reached")
            && human
                .stdout
                .contains("`fullops dispatch A-1 --reason limit`"),
        "{}",
        human.stdout
    );
    // 화면을 읽지 못해도 알림은 그대로다(각본이 다 쓰였다)
    let u = wait()["unstarted"][0].clone();
    assert_eq!(
        (u["key"].clone(), u["screen"].clone(), u["cause"].clone()),
        (json!("A-1"), json!(null), json!(null)),
        "{u}"
    );
}

/// 배정 뒤 첫 턴을 시작하지 못한 worker(한도·크레딧 시작 화면)를 `wait`가 알린다.
#[test]
fn wait_names_workers_that_never_started_a_turn() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let lead = sb.path("lead");
    let path = lead.join(".git/fullops/state.json");
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut st = state(sb);
        f(&mut st["dispatches"][0]);
        std::fs::write(&path, st.to_string()).unwrap();
    };
    let wait = || sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]);
    // 막 배정한 것은 아직 기다린다
    assert_eq!(out(&wait())["unstarted"], json!([]));
    let started = state(sb)["dispatches"][0]["started_at"].as_i64().unwrap();
    edit(&|d| d["started_at"] = json!(started - 3600));
    let got = out(&wait());
    let u = &got["unstarted"][0];
    assert_eq!(
        (u["key"].clone(), u["role"].clone()),
        (json!("A-1"), json!("dev")),
        "{got}"
    );
    assert!(u.get("terminal").is_some());
    let human = sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    assert!(
        human.stdout.contains("시작하지 못한 worker: 과제 A-1")
            && human
                .stdout
                .contains("`fullops dispatch A-1 --reason limit|credit`"),
        "{}",
        human.stdout
    );
    // 첫 프롬프트 hook이 없는 호스트와 세션이 묶인 배정은 알리지 않는다
    edit(&|d| d["tuple"]["agent"] = json!("antigravity"));
    assert_eq!(out(&wait())["unstarted"], json!([]));
    edit(&|d| {
        d["tuple"]["agent"] = json!("claude");
        d["bound_session"] = json!("sid-1");
    });
    assert_eq!(out(&wait())["unstarted"], json!([]));
}

/// worker 질문을 받은 lead가 `wait`의 다음 안내만 따라 답하고 표시까지 닫는다(R6-4). hook은 날것 `reply`를 막지 않는다.
#[test]
fn wait_question_next_leads_to_reply_and_ack() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    sb.orca_mail(
        "run_1",
        orca_shapes::message(
            "msg_q",
            "question",
            "ctx_1",
            "task_1",
            "질문",
            "어느 쪽",
            None,
        ),
    );
    let lead = sb.path("lead");
    let got = out(&sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    let next = got["next"].as_str().unwrap();
    let pick = |start: &str| {
        let from = next
            .find(start)
            .unwrap_or_else(|| panic!("{start}: {next}"))
            + 1;
        next[from..from + next[from..].find('`').unwrap()].to_string()
    };
    let (reply, ack) = (pick("`orca orchestration reply"), pick("`fullops wait"));
    let decision = pick("`fullops decision add");
    assert_eq!(
        decision,
        "fullops decision add --question \"<질문>\" --key A-1 --blocks A-1 --blocks msg_q"
    );
    // lead의 PreToolUse가 안내된 답하기 명령을 그대로 통과시킨다
    let event = json!({"hook_event_name": "PreToolUse", "session_id": "lead", "cwd": lead,
        "tool_name": "Bash", "tool_input": {"command": reply.replace("<답>", "공개 API는 그대로 둔다")}});
    let hook = sb.hook(&["claude"], &sb.home, &event);
    assert_eq!(
        (hook.code, hook.stdout.trim()),
        (Some(0), "{}"),
        "{}",
        hook.stderr
    );
    // 사용자 결정 길도 받아들여진다
    let decision = decision.replace("<질문>", "범위를 넓힐까");
    let words: Vec<&str> = decision
        .split('"')
        .enumerate()
        .flat_map(|(i, part)| {
            if i % 2 == 1 {
                vec![part]
            } else {
                part.split_whitespace().collect()
            }
        })
        .skip(1)
        .collect();
    out(&sb.cli(&lead, &[&words[..], &["--json"]].concat()));
    let ack: Vec<&str> = ack.split_whitespace().skip(1).chain(["--json"]).collect();
    out(&sb.cli(&lead, &ack));
    let st = state(sb);
    let q = st["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "msg_q")
        .unwrap();
    assert!(q["acked_at"].is_u64(), "{st}");
    assert_eq!(
        st["decisions"][0]["blocks"],
        json!(["A-1", "msg_q"]),
        "{st}"
    );
}

#[test]
fn wait_killed_before_consuming_keeps_one_record() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!("{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n"),
    );
    let sb = &d.sb;
    let done = orca_shapes::message(
        "msg_k",
        "worker_done",
        "ctx_1",
        "task_1",
        "끝",
        "A-1 끝",
        Some("succeeded"),
    );
    sb.orca_rule(json!({"when": ["orchestration", "check", "--peek"], "times": 1, "stdout": orca_shapes::checked(vec![done.clone()])}));
    sb.orca_rule(json!({"when": ["orchestration", "check"], "times": 1, "sleep_ms": 3000, "stdout": orca_shapes::checked(vec![done.clone()])}));
    let lead = sb.path("lead");
    let mut child = sb
        .command(bin("fullops"), &lead)
        .args(["wait", "--run", "run_1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("소비형 check 호출", || calls(sb, "check").len() == 2);
    child.kill().unwrap();
    child.wait().unwrap();
    // 미리 보기에서 본 메시지는 이미 state에 있다
    let st = state(sb);
    assert_eq!(st["messages"][0]["id"], "msg_k");
    assert_eq!(st["completions"][0]["sha"], head(sb, "dev"));

    // 다시 실행하면 같은 메시지가 중복 없이 남아 있다
    sb.orca_mail("run_1", done);
    let got = out(&sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    assert_eq!(got["actionable"].as_array().map(Vec::len), Some(1));
    assert_eq!(got["actionable"][0]["ack_by"], "merge");
    let st = state(sb);
    assert_eq!(
        (
            st["messages"].as_array().map(Vec::len),
            st["completions"].as_array().map(Vec::len)
        ),
        (Some(1), Some(1))
    );
}

/// jevpet RSI-86: 기록 없이 읽음 처리된 worker_done(hook 시간 초과 중의 날것 check)을 wait가 Orca 메일함에서 되찾는다.
#[test]
fn wait_recovers_a_worker_done_read_outside_fullops() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!("{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n"),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let done = orca_shapes::message(
        "msg_l",
        "worker_done",
        "ctx_1",
        "task_1",
        "끝",
        "A-1 끝",
        Some("succeeded"),
    );
    // check에는 더 오지 않고(이미 읽음), 메일함에만 있다. 모르는 배정의 보고는 되찾지 않는다
    let other = orca_shapes::message(
        "msg_x",
        "worker_done",
        "ctx_9",
        "task_9",
        "끝",
        "B-1 끝",
        Some("succeeded"),
    );
    sb.orca_rule(json!({"when": ["orchestration", "inbox"], "stdout": {"ok": true, "result": {"messages": [done, other]}}}));
    let got = out(&sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    assert_eq!(got["actionable"][0]["ack_by"], "merge", "{got}");
    let st = state(sb);
    assert_eq!(st["messages"].as_array().map(Vec::len), Some(1), "{st}");
    assert_eq!(st["completions"][0]["sha"], head(sb, "dev"));
    // 다시 불러도 겹쳐 적지 않는다
    sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]);
    assert_eq!(state(sb)["messages"].as_array().map(Vec::len), Some(1));
}

/// 실제 Orca의 `inbox`처럼 답한다: `--full`이면 온전한 기록(payload는 JSON 글, `from_handle`), 아니면 본문을 200자로 자르고 payload에 ID만 둔다.
/// `mail`은 보낸 순서의 (메시지, 배정, 보낸 핸들, 결과, 본문)이고 응답은 최신순이다. `check`는 비어 있다(이미 읽음).
fn read_mail(sb: &Sandbox, mail: &[(&str, &str, &str, &str, &str)]) {
    let full: Vec<Value> = mail
        .iter()
        .enumerate()
        .rev()
        .map(|(at, (id, dispatch, from, outcome, body))| {
            let payload = json!({"taskId": "task_1", "dispatchId": dispatch, "outcome": outcome});
            json!({"id": id, "run_id": "run_1", "type": "worker_done", "from_handle": from, "to_handle": "run:run_1",
                "subject": "끝", "body": body, "payload": payload.to_string(), "read": 1, "sequence": at})
        })
        .collect();
    let brief: Vec<Value> = mail
        .iter()
        .map(|(id, dispatch, from, _, body)| {
            json!({"id": id, "type": "worker_done", "from": from, "to": "run:run_1", "subject": "끝", "handled": true,
                "body": body.chars().take(200).collect::<String>(), "payload": {"taskId": "task_1", "dispatchId": dispatch}})
        })
        .collect();
    let reply = |messages: Vec<Value>| json!({"ok": true, "result": {"messages": messages}});
    sb.orca_rule(json!({"when": ["orchestration", "inbox", "--full"], "stdout": reply(full)}));
    sb.orca_rule(json!({"when": ["orchestration", "inbox"], "stdout": reply(brief)}));
}

/// 배정부터 worker의 종료까지. 보고가 읽힌 뒤 X-03이 Orca 조회로 정산을 먼저 적는다(`message`는 비어 있다).
fn settled_by_the_stop_hook(chat: bool, orca_state: &str) -> Driver {
    let mut d = Driver::new(&Setup::default());
    let dispatch = match chat {
        true => DISPATCH.replace("expect", "chat = true\nexpect"),
        false => DISPATCH.to_string(),
    };
    steps(
        &mut d,
        &format!(
            "{dispatch}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev")
        ),
    );
    let mut view = orca_shapes::worker("run_1", "ctx_1", "task_1", "worker_1", true, "exited");
    view["state"] = json!(orca_state);
    d.sb.orca_rule(
        json!({"when": ["worker-show", "ctx_1"], "stdout": {"ok": true, "result": view}}),
    );
    steps(
        &mut d,
        "[[step]]\nact = \"stops\"\nwho = \"dev\"\nexpect = { verdict = \"pass\" }\n",
    );
    let settled = &state(&d.sb)["dispatches"][0]["settled"];
    assert_eq!(settled["how"], "done", "{settled}");
    assert!(settled["message"].is_null(), "{settled}");
    d
}

/// 채팅 방식 lead는 보고가 대화로 배달되는 순간 읽음이 되고, worker의 종료 hook(X-03)이 정산을 먼저 적기도 한다.
/// 그래도 `wait`가 그 보고를 되찾아 병합할 수 있다. 터미널 방식 lead도 같다.
#[test]
fn wait_recovers_a_read_report_after_the_stop_hook_settled_it() {
    for chat in [true, false] {
        let mut d = settled_by_the_stop_hook(chat, "succeeded");
        let lead = d.sb.path("lead");
        let session = match chat {
            true => ("ORCA_AGENT_SESSION_ID", "session_lead"),
            false => ("ORCA_TERMINAL_HANDLE", "term_lead"),
        };
        d.sb.orca_rule(
            json!({"when": ["orchestration", "run-use"], "stdout": orca_shapes::run_created("run_1")}),
        );
        let wait = |sb: &Sandbox| {
            let args = ["wait", "--run", "run_1", "--json"];
            out(&sb.fullops(&lead, &args, &[session], b""))
        };
        // 정산됐다는 것만으로는 완료가 아니다
        let got = wait(&d.sb);
        assert_eq!(got["actionable"], json!([]), "{got}");
        let refused = d.sb.cli(&lead, &["merge", "A-1"]);
        assert!(
            refused.stderr.contains("FullOps[M-02]"),
            "{}",
            refused.stderr
        );

        // 보고보다 먼저 배정한 독립 리뷰는 재배정이 아니다
        let mut st = state(&d.sb);
        let mut review = st["dispatches"][0].clone();
        (review["id"], review["task_id"]) = (json!("ctx_r"), json!("task_r"));
        (review["purpose"], review["reported"]) = (json!("review"), json!(null));
        st["dispatches"].as_array_mut().unwrap().push(review);
        std::fs::write(lead.join(".git/fullops/state.json"), st.to_string()).unwrap();
        read_mail(
            &d.sb,
            &[("msg_r", "ctx_1", "worker_1", "succeeded", "A-1 끝")],
        );
        let got = wait(&d.sb);
        assert_eq!(
            got["actionable"][0]["ack_by"], "merge",
            "chat {chat}: {got}"
        );
        // 다시 불러도 겹쳐 적지 않는다
        wait(&d.sb);
        let st = state(&d.sb);
        assert_eq!(st["messages"].as_array().map(Vec::len), Some(1), "{st}");
        assert_eq!(st["completions"].as_array().map(Vec::len), Some(1), "{st}");
        assert_eq!(st["completions"][0]["sha_source"], "done", "{st}");
        assert_eq!(st["dispatches"][0]["settled"]["message"], "msg_r", "{st}");
        steps(
            &mut d,
            "[[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
        );
        // 병합한 보고를 되살리지 않는다
        let got = wait(&d.sb);
        assert_eq!(got["actionable"], json!([]), "{got}");
        assert_eq!(state(&d.sb)["completions"], json!([]));
    }
}

/// 되찾지 않는 것: 남이 보낸 보고, 실패 보고, 취소·끊김으로 정산된 배정, 다시 배정된 배정, Orca가 성공이라고 하지 않는 배정.
#[test]
fn wait_does_not_recover_reports_that_are_not_a_live_success() {
    let good = ("msg_r", "ctx_1", "worker_1", "succeeded", "A-1 끝");
    let as_is = |_: &mut Value| {};
    let settled = |how: &'static str, outcome: Value| {
        move |st: &mut Value| {
            st["dispatches"][0]["settled"]["how"] = json!(how);
            st["dispatches"][0]["settled"]["outcome"] = outcome.clone();
        }
    };
    let again = |st: &mut Value| {
        let mut later = st["dispatches"][0].clone();
        (later["id"], later["task_id"]) = (json!("ctx_2"), json!("task_2"));
        (later["settled"], later["reported"]) = (json!(null), json!(null));
        st["dispatches"].as_array_mut().unwrap().push(later);
    };
    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, &str, _, Edit)> = vec![
        (
            "남이 보냄",
            "succeeded",
            ("msg_r", "ctx_1", "worker_9", "succeeded", "A-1 끝"),
            Box::new(as_is),
        ),
        (
            "다른 배정",
            "succeeded",
            ("msg_r", "ctx_9", "worker_1", "succeeded", "A-1 끝"),
            Box::new(as_is),
        ),
        (
            "실패 보고",
            "succeeded",
            ("msg_r", "ctx_1", "worker_1", "failed", "A-1 실패"),
            Box::new(as_is),
        ),
        ("실패한 배정", "failed", good, Box::new(as_is)),
        ("멈춘 배정", "stopped", good, Box::new(as_is)),
        (
            "끊김",
            "succeeded",
            good,
            Box::new(settled("lost", json!(null))),
        ),
        (
            "올려 보냄",
            "succeeded",
            good,
            Box::new(settled("escalated", json!(null))),
        ),
        ("재배정", "succeeded", good, Box::new(again)),
        (
            "이미 보고함",
            "succeeded",
            good,
            Box::new(|st: &mut Value| st["dispatches"][0]["settled"]["message"] = json!("msg_0")),
        ),
        (
            "리뷰 배정",
            "succeeded",
            good,
            Box::new(|st: &mut Value| st["dispatches"][0]["purpose"] = json!("review")),
        ),
        (
            "하위 배정",
            "succeeded",
            good,
            Box::new(|st: &mut Value| st["dispatches"][0]["sub_of"] = json!("ctx_0")),
        ),
    ];
    for (name, orca_state, mail, edit) in cases {
        let d = settled_by_the_stop_hook(true, orca_state);
        let lead = d.sb.path("lead");
        let mut st = state(&d.sb);
        edit(&mut st);
        std::fs::write(lead.join(".git/fullops/state.json"), st.to_string()).unwrap();
        read_mail(&d.sb, &[mail]);
        let run =
            d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]);
        assert_eq!(out(&run)["actionable"], json!([]), "{name}");
        assert_eq!(state(&d.sb)["completions"], json!([]), "{name}");
        assert_eq!(state(&d.sb)["dispatches"], st["dispatches"], "{name}");
        // 성공 보고를 확인하지 못해 버렸으면 까닭을 알린다
        let told = run.stderr.contains("완료 보고 `msg_r`를 적지 않았다");
        let unsure = ["남이 보냄", "멈춘 배정"].contains(&name);
        assert_eq!(told, unsure, "{name}: {}", run.stderr);
    }
}

/// 메일함은 최신순이다. 실패를 알린 뒤 성공을 보고했으면 성공이 남는다.
#[test]
fn wait_recovers_reports_in_the_order_they_were_sent() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!("{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n"),
    );
    let failed = ("msg_1", "ctx_1", "worker_1", "failed", "A-1 실패");
    let good = ("msg_2", "ctx_1", "worker_1", "succeeded", "A-1 끝");
    read_mail(&d.sb, &[failed, good]);
    d.sb.cli(&d.sb.path("lead"), &["wait", "--run", "run_1", "--no-wait"]);
    let settled = &state(&d.sb)["dispatches"][0]["settled"];
    assert_eq!(settled["message"], "msg_2", "{settled}");
    assert_eq!(settled["outcome"], "succeeded", "{settled}");
}

/// 정산 전에 읽힌 실패 보고를 성공으로 적지 않는다: `--full` 없는 `inbox`에는 결과가 없다.
#[test]
fn wait_recovers_a_failed_report_as_failed() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!("{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n"),
    );
    let lead = d.sb.path("lead");
    // 200자 뒤에 적힌 SHA도 읽는다
    let body = format!(
        "[실패] A-1 | {} | SHA {}",
        "사유 ".repeat(80),
        head(&d.sb, "dev")
    );
    read_mail(&d.sb, &[("msg_f", "ctx_1", "worker_1", "failed", &body)]);
    let got = out(&d
        .sb
        .cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    assert_eq!(got["actionable"][0]["ack_by"], "ack", "{got}");
    let st = state(&d.sb);
    assert_eq!(st["completions"][0]["outcome"], "failed", "{st}");
    assert_eq!(st["completions"][0]["sha_source"], "body", "{st}");
}

#[test]
fn wait_absorbs_heartbeats_and_only_waits_where_orca_cannot_wake() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let lead = sb.path("lead");
    for id in ["hb_1", "hb_2", "hb_3"] {
        sb.orca_mail(
            "run_1",
            orca_shapes::message(id, "heartbeat", "ctx_1", "task_1", "", "", None),
        );
    }
    sb.orca_mail(
        "run_1",
        orca_shapes::message("st_1", "status", "ctx_1", "task_1", "", "", None),
    );
    // Orca가 깨우는 세션: run-use 뒤 바로 돌아오고 폴링과 대기 표식이 없다
    sb.orca_rule(json!({"when": ["orchestration", "run-use"], "times": 1, "stdout": orca_shapes::run_created("run_1")}));
    let woken = sb.fullops(
        &lead,
        &["wait", "--run", "run_1", "--json"],
        &[("ORCA_TERMINAL_HANDLE", "term_new")],
        b"",
    );
    let woken = out(&woken);
    assert_eq!(woken["absorbed"], json!({"heartbeats": 3, "status": 1}));
    assert_eq!(
        (woken["orca_wakes"].clone(), woken["idle_timeout"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(woken["actionable"], json!([]));
    assert_eq!(state(sb)["runs"][0]["coordinator"], "term_new");
    assert_eq!(state(sb)["messages"], json!([]));
    assert_eq!(
        (calls(sb, "--wait").len(), calls(sb, "worker-list").len()),
        (0, 0)
    );
    assert!(!lead.join(".git/fullops/waiters/run_1.json").exists());

    // run-use가 실패한 세션: 대기 표식을 쓰고 기다린 뒤 생존을 확인한다. 끝난 worker는 lost로 적는다
    sb.orca_rule(json!({"when": ["orchestration", "check", "--wait"], "times": 1, "sleep_ms": 1500, "stdout": {"ok": true, "result": {"messages": [], "timedOut": true}}}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-list"], "stdout": {"ok": true, "result": {"workers": [
        orca_shapes::worker("run_1", "ctx_1", "task_1", "term_1", false, "exited")]}}}));
    let child = sb
        .command(bin("fullops"), &lead)
        .args([
            "wait",
            "--run",
            "run_1",
            "--take",
            "--max-minutes",
            "0",
            "--json",
        ])
        .env("ORCA_TERMINAL_HANDLE", "term_other")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("대기 표식", || {
        lead.join(".git/fullops/waiters/run_1.json").exists()
    });
    let finished = child.wait_with_output().unwrap();
    let waited: Value = serde_json::from_slice(&finished.stdout).unwrap();
    assert_eq!(
        (waited["orca_wakes"].clone(), waited["idle_timeout"].clone()),
        (json!(false), json!(true))
    );
    assert_eq!(
        waited["lost"],
        json!([{"dispatch": "ctx_1", "key": "A-1", "role": "dev"}])
    );
    assert_eq!(state(sb)["dispatches"][0]["settled"]["how"], "lost");
    let waits = calls(sb, "--wait");
    assert_eq!(waits.len(), 1);
    assert_eq!(
        flag(&waits[0], "--types").as_deref(),
        Some("worker_done,question,escalation,dispatch,merge_ready,handoff,decision_gate")
    );
    assert!(
        !lead.join(".git/fullops/waiters/run_1.json").exists(),
        "끝날 때 지운다"
    );
}

/// RSI-45: 생존 확인으로 끝난 worker는 과제 키·역할과 다시 배정할 명령을 글 출력과 next에 낸다.
#[test]
fn wait_names_a_lost_worker_and_the_redispatch_command() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let lead = sb.path("lead");
    sb.orca_rule(json!({"when": ["orchestration", "check", "--wait"], "stdout": {"ok": true, "result": {"messages": [], "timedOut": true}}}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-list"], "stdout": {"ok": true, "result": {"workers": [
        orca_shapes::worker("run_1", "ctx_1", "task_1", "term_1", false, "exited")]}}}));
    let run = sb.fullops(
        &lead,
        &["wait", "--run", "run_1", "--max-minutes", "0"],
        &[("ORCA_TERMINAL_HANDLE", "term_other")],
        b"",
    );
    assert!(
        run.stdout.contains("끝난 worker: 과제 A-1 | 역할 dev")
            && run.stdout.contains("`fullops dispatch A-1 --reason lost`"),
        "{}",
        run.stdout
    );
    // 이미 정산됐으니 다음 wait에는 없다(출력은 지금과 같다)
    let again = out(&sb.fullops(
        &lead,
        &["wait", "--run", "run_1", "--max-minutes", "0", "--json"],
        &[("ORCA_TERMINAL_HANDLE", "term_other")],
        b"",
    ));
    assert_eq!(again["lost"], json!([]));
    assert!(
        !again["next"].as_str().unwrap().contains("--reason lost"),
        "{again}"
    );
}

#[test]
fn wait_puts_the_redispatch_command_in_next_json() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let lead = sb.path("lead");
    sb.orca_rule(json!({"when": ["orchestration", "check", "--wait"], "stdout": {"ok": true, "result": {"messages": [], "timedOut": true}}}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-list"], "stdout": {"ok": true, "result": {"workers": [
        orca_shapes::worker("run_1", "ctx_1", "task_1", "term_1", false, "exited")]}}}));
    let got = out(&sb.fullops(
        &lead,
        &["wait", "--run", "run_1", "--max-minutes", "0", "--json"],
        &[("ORCA_TERMINAL_HANDLE", "term_other")],
        b"",
    ));
    assert_eq!(got["lost"][0]["key"], "A-1", "{got}");
    assert!(
        got["next"]
            .as_str()
            .unwrap()
            .contains("`fullops dispatch A-1 --reason lost`"),
        "{got}"
    );
}

#[test]
fn done_without_hooks_reaches_the_lead_with_a_sha() {
    let mut d = Driver::new(&Setup {
        roles: [("dev", "worker"), ("qa", "worker")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into(),
        ..Setup::default()
    });
    // 세션 핸들이 dispatch의 터미널과 같은 worker. 묻지 않고 정한 것은 보고 본문에 모인다
    let sent = steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"runs_fullops\"\nwho = \"dev\"\nraw = true\nargs = [\"decision\", \"add\", \"--key\", \"A-1\", \"--question\", \"정렬\", \"--chose\", \"최신순\", \"--why\", \"목록이 짧다\", \"--undo\", \"정렬 값 하나\"]\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"file\"\nwho = \"dev\"\npath = \"src/a.py\"\ncontent = \"print(1)\\n\"\n{}\
             [[step]]\nact = \"runs_fullops\"\nwho = \"dev\"\nraw = true\nargs = [\"done\", \"--no-checks\", \"시험\", \"--followup\", \"qa: 독립 QA\"]\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev")
        ),
    );
    let picked = " | 묻지 않고 정한 것: 정렬 → 최신순 (까닭: 목록이 짧다, 되돌리기: 정렬 값 하나)";
    assert!(sent.last().unwrap().output.contains(picked));
    let st = state(&d.sb);
    assert_eq!(st["decisions"], json!([]), "사람의 결정으로 적지 않는다");
    let reported = &st["dispatches"][0]["reported"];
    assert_eq!(
        (reported["sha"].clone(), reported["branch"].clone()),
        (json!(head(&d.sb, "dev")), json!("fullops/dev"))
    );
    assert_eq!(
        reported["followups"],
        json!([{"role": "qa", "text": "독립 QA"}])
    );
    assert!(reported["lint_head"].is_null());
    assert_eq!(
        d.sb.git_ok(&d.sb.path("dev"), &["log", "-1", "--format=%B"]),
        "fullops: 완료 기록 A-1 (dev)\n\nlint 생략: 시험"
    );
    assert!(
        d.sb.path("dev")
            .join(".fullops/tasks/A-1/dev.r0.md")
            .is_file()
    );
    // 역할 브랜치는 원격에 올리지 않는다(R-07의 기본. lead의 merge는 로컬 커밋을 병합한다)
    assert_ne!(
        d.sb.git_ok(&d.sb.path("dev"), &["rev-parse", "origin/fullops/dev"]),
        head(&d.sb, "dev")
    );

    // dispatch 기록이 없는 worker: 본문으로만 전달된다
    let finished = steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"lead_routes\"\nkey = \"C-3\"\nrole = \"qa\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"C-3\"\nrole = \"qa\"\n\
             [[step]]\nact = \"commits\"\n[[step]]\nact = \"git\"\nwho = \"qa\"\nargs = [\"merge\", \"-q\", \"main\"]\n{}\
             [[step]]\nact = \"runs_fullops\"\nwho = \"qa\"\nraw = true\nargs = [\"done\"]\nexpect = {{ verdict = \"pass\", escape = \"dispatch를 찾지 못해\" }}\n",
            report("qa")
        ),
    );
    let sb = &d.sb;
    let body = finished
        .last()
        .unwrap()
        .output
        .lines()
        .find(|l| l.starts_with("[완료] C-3"))
        .unwrap()
        .to_string();
    assert!(
        body.contains(&format!("SHA {}", head(sb, "qa"))) && body.contains("브랜치 fullops/qa"),
        "{body}"
    );

    sb.orca_mail(
        "run_1",
        orca_shapes::message(
            "msg_a",
            "worker_done",
            "ctx_1",
            "task_1",
            "끝",
            "",
            Some("succeeded"),
        ),
    );
    sb.orca_mail(
        "run_1",
        orca_shapes::message(
            "msg_c",
            "worker_done",
            "ctx_gone",
            "task_gone",
            "끝",
            &body,
            Some("succeeded"),
        ),
    );
    let got = out(&sb.cli(
        &sb.path("lead"),
        &["wait", "--run", "run_1", "--no-wait", "--json"],
    ));
    let by_id = |id: &str| {
        got["actionable"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .cloned()
            .unwrap()
    };
    let (a, c) = (by_id("msg_a"), by_id("msg_c"));
    assert_eq!(
        (a["sha"].clone(), a["sha_source"].clone(), a["key"].clone()),
        (json!(head(sb, "dev")), json!("done"), json!("A-1"))
    );
    assert_eq!(
        (c["sha"].clone(), c["sha_source"].clone(), c["key"].clone()),
        (json!(head(sb, "qa")), json!("body"), json!("C-3"))
    );
    assert_eq!(
        (a["ack_by"].clone(), c["ack_by"].clone()),
        (json!("merge"), json!("merge"))
    );
    let next = got["next"].as_str().unwrap();
    assert!(
        next.contains("`fullops merge A-1`") && next.contains("`fullops merge C-3`"),
        "{next}"
    );
}

#[test]
fn done_interrupted_at_push_finishes_on_rerun() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}",
            report("dev")
        ),
    );
    push_role_branch(&d.sb, "dev");
    let dev = d.sb.path("dev");
    let origin = d.sb.git_ok(&dev, &["remote", "get-url", "origin"]);
    let missing = d.sb.root.join("missing.git").to_string_lossy().into_owned();
    d.sb.git_ok(&dev, &["remote", "set-url", "origin", &missing]);
    // push에서 끊긴다: 완료 기록 커밋은 남고 state에는 아직 없다
    steps(
        &mut d,
        "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nno_checks = \"시험\"\nexpect = { verdict = \"external\", exit = 4 }\n",
    );
    assert_eq!(
        d.sb.git_ok(&dev, &["log", "-1", "--format=%s"]),
        "fullops: 완료 기록 A-1 (dev)"
    );
    assert!(state(&d.sb)["dispatches"][0]["reported"].is_null());
    let recorded = head(&d.sb, "dev");

    // 다시 실행하면 R-06을 건너뛰고 push와 기록, 본문 출력을 마친다
    d.sb.git_ok(&dev, &["remote", "set-url", "origin", &origin]);
    steps(
        &mut d,
        "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = { verdict = \"pass\", escape = \"[완료] A-1 | 브랜치 fullops/dev | SHA \" }\n",
    );
    assert_eq!(head(&d.sb, "dev"), recorded, "완료 기록 커밋은 하나다");
    assert_eq!(state(&d.sb)["dispatches"][0]["reported"]["sha"], recorded);
    assert_eq!(
        d.sb.git_ok(&dev, &["rev-parse", "origin/fullops/dev"]),
        recorded
    );
}

#[test]
fn review_dispatch_goes_to_the_snapshot_in_a_separate_session() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nno_checks = \"시험\"\n[[step]]\nact = \"orca_sends\"\n[[step]]\nact = \"lead_waits\"\n\
             [[step]]\nact = \"runs_fullops\"\nargs = [\"route\", \"A-1\", \"--tuple-only\", \"--role\", \"reviewer\", \"--agent\", \"codex\", \"--model\", \"rm\", \"--effort\", \"high\"]\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev")
        ),
    );
    // `review snapshot`(묶음 E)이 하는 일을 손으로 한다: detached 워크트리와 state의 active snapshot
    let sha = head(&d.sb, "dev");
    let lead = d.sb.path("lead");
    let snapshot =
        d.sb.root
            .join("review-1")
            .to_string_lossy()
            .replace('\\', "/");
    d.sb.git_ok(
        &lead,
        &["worktree", "add", "-q", "--detach", &snapshot, &sha],
    );
    let state_path = lead.join(".git/fullops/state.json");
    let mut st = state(&d.sb);
    st["snapshots"] = json!([{"review": format!("A-1@{}", &sha[..12]), "path": snapshot, "head": sha, "base": head(&d.sb, "lead"),
        "state": "active", "implementer_session": "sid-dev", "reviewer_dispatch": null, "owner": "lead", "created_at": 1, "hold": null}]);
    std::fs::write(&state_path, st.to_string()).unwrap();

    let review = |extra: &str, expect: &str| {
        format!(
            "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"review\"\nsha = \"{sha}\"\nbare = true\n{extra}expect = {expect}\n"
        )
    };
    steps(
        &mut d,
        &review(
            "terminal = \"term_1\"\n",
            "{ verdict = \"deny\", rule = \"D-06\" }",
        ),
    );
    steps(&mut d, &review("", "{ verdict = \"pass\" }"));
    let start = calls(&d.sb, "worker-start").pop().unwrap();
    assert_eq!(flag(&start, "--worktree"), Some(format!("path:{snapshot}")));
    assert_eq!(flag(&start, "--agent").as_deref(), Some("codex"));
    let spec = start["stdin"].as_str().unwrap();
    assert!(spec.contains(&format!("; Review SHA: {sha}; Implementer session: sid-dev; Reviewer session: separate; Review folder: ")), "{spec}");
    assert!(
        spec.contains(&format!(
            ".fullops/tasks/A-1/reviews/{}; Read only: true. ",
            &sha[..12]
        )) && spec.contains("Purpose: review")
    );
    assert!(!spec.contains("Handover:") && spec.contains("[리뷰] A-1"));
    // 리뷰어는 result.json을 채우고 check가 통과한 뒤에 보고한다
    assert!(
        spec.contains("`result.json`") && spec.contains(" review check A-1`가 통과한 뒤"),
        "{spec}"
    );
    // 리뷰 보고는 completion을 만들지 않는다
    let reviewer = state(&d.sb)["dispatches"][1].clone();
    assert_eq!(
        (
            reviewer["purpose"].clone(),
            reviewer["tuple"]["agent"].clone()
        ),
        (json!("review"), json!("codex"))
    );
    let (id, task) = (
        reviewer["id"].as_str().unwrap(),
        reviewer["task_id"].as_str().unwrap(),
    );
    d.sb.orca_mail(
        "run_1",
        orca_shapes::message(
            "msg_r",
            "worker_done",
            id,
            task,
            "리뷰",
            "[리뷰] A-1",
            Some("succeeded"),
        ),
    );
    let got = out(&d
        .sb
        .cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    let review_msg = got["actionable"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "msg_r")
        .unwrap();
    assert_eq!(review_msg["ack_by"], "ack");
    assert_eq!(
        state(&d.sb)["completions"].as_array().map(Vec::len),
        Some(1)
    );

    // snapshot이 깨끗하지 않으면 배정하지 않는다
    d.sb.write(Path::new(&snapshot).join("stray.txt").as_path(), "x\n");
    steps(
        &mut d,
        &review(
            "",
            "{ verdict = \"deny\", rule = \"D-06\", escape = \"fullops review snapshot A-1\" }",
        ),
    );
}

/// `--class` 없는 route는 폴백으로 적고 다음에 칠 명령을 알린다. 그 명령은 그대로 통한다.
#[test]
fn route_without_class_falls_back_and_names_the_next_command() {
    let design = || Setup {
        roles: [("dev", "worker"), ("architecture", "design")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into(),
        ..Setup::default()
    };
    for (setup, class, role) in [
        (design(), "design", json!("architecture")),
        (Setup::default(), "unresolved", Value::Null),
    ] {
        let sb = Sandbox::with(&setup);
        let lead = sb.path("lead");
        let route = |args: &[&str]| sb.cli(&lead, args);
        let run = route(&["route", "A-1", "--request", "버튼 색을 바꾼다", "--json"]);
        let routed = out(&run);
        assert_eq!(
            (&routed["class"], &routed["role"], &routed["decided_by"]),
            (&json!(class), &role, &json!("fallback"))
        );
        let file = routed["request_file"].as_str().unwrap();
        let next = format!("fullops route A-1 --force --request-file {file} --class direct --role");
        assert!(run.stderr.contains(&next), "{}", run.stderr);
        assert_eq!(run.stderr.contains("--reason"), !role.is_null());
        let args = [
            "route",
            "A-1",
            "--force",
            "--request-file",
            file,
            "--class",
            "direct",
            "--role",
            "dev",
            "--reason",
            "바로 맡긴다",
            "--json",
        ];
        let direct = out(&route(&args));
        assert_eq!(
            (&direct["class"], &direct["role"], &direct["decided_by"]),
            (&json!("direct"), &json!("dev"), &json!("manual"))
        );
        // 비밀값 무늬가 있어 레포 밖에 둔 글은 다시 `--request`로 준다
        let run = route(&["route", "B-2", "--request", "password: hunter2 를 고친다"]);
        assert!(
            run.stderr.contains("--force --request \"<글>\""),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn route_rules_and_tuple_records() {
    let sb = Sandbox::with(&Setup::default());
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    let run = |cwd: &Path, args: &[&str]| sb.cli(cwd, args);
    let refused = |run: Run, rule: &str| {
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(
            run.stderr.contains(&format!("FullOps[{rule}]")),
            "{}",
            run.stderr
        );
    };
    refused(
        run(
            &dev,
            &[
                "route",
                "A-1",
                "--request",
                "x",
                "--class",
                "direct",
                "--role",
                "dev",
            ],
        ),
        "RT-01",
    );
    refused(run(&lead, &["route", "A 1", "--request", "x"]), "RT-02");
    refused(
        run(&lead, &["route", "A-1", "--request", &"가".repeat(4001)]),
        "RT-03",
    );
    refused(
        run(
            &lead,
            &["route", "A-1", "--request", "x", "--class", "direct"],
        ),
        "RT-04",
    );
    refused(
        run(
            &lead,
            &[
                "route",
                "A-1",
                "--request",
                "x",
                "--class",
                "direct",
                "--role",
                "dev",
                "--agent",
                "claude",
            ],
        ),
        "RT-05",
    );

    let made = out(&run(
        &lead,
        &[
            "route",
            "A-1",
            "--request",
            "x",
            "--class",
            "direct",
            "--role",
            "dev",
            "--deliverable",
            "D03",
            "--json",
        ],
    ));
    assert_eq!(
        (
            made["class"].clone(),
            made["decided_by"].clone(),
            made["deliverables"].clone()
        ),
        (json!("direct"), json!("manual"), json!(["D03"]))
    );
    assert!(made["requires_packet"].is_null());
    // 기록이 있으면 호출하지 않고 기존 기록을 낸다
    let kept = out(&run(
        &lead,
        &[
            "route",
            "A-1",
            "--request",
            "다른 글",
            "--class",
            "unresolved",
            "--json",
        ],
    ));
    assert_eq!(kept["class"], "direct");
    // 재작업 키는 새로 분류하지 않는다
    let rework = run(
        &lead,
        &[
            "route",
            "A-1-FIX",
            "--request",
            "x",
            "--class",
            "direct",
            "--role",
            "dev",
        ],
    );
    assert!(
        rework.stderr.contains("fullops task reopen"),
        "{}",
        rework.stderr
    );
    refused(rework, "RT-02");
    assert_eq!(
        run(
            &lead,
            &[
                "route",
                "A-1-FIX",
                "--request",
                "x",
                "--class",
                "direct",
                "--role",
                "dev",
                "--distinct"
            ]
        )
        .code,
        Some(0)
    );

    // --tuple-only는 분류 없이 tuple만 쓴다. 기록이 없으면 untracked다
    let tuple = out(&run(
        &lead,
        &[
            "route",
            "R-9",
            "--tuple-only",
            "--role",
            "reviewer",
            "--agent",
            "antigravity",
            "--model",
            "m",
            "--effort",
            "high",
            "--why",
            "리뷰",
            "--json",
        ],
    ));
    assert_eq!(tuple["class"], "untracked");
    assert_eq!(
        tuple["tuples"]["reviewer"],
        json!({"agent": "antigravity", "model": "m", "effort": "high", "why": "리뷰"})
    );

    // 2.1.0에서 패킷을 뗐다. 1.24.0 기록의 requires_packet은 옮기지 않고,
    // 그 키가 남은 2.0.x의 route 기록도 읽혀 재분류가 이어진다(키는 버린다)
    sb.write(
        &lead.join(".fullops/docs/evaluations/jev/P-6-route.json"),
        "{\"requires_packet\": true}",
    );
    let moved = out(&run(
        &lead,
        &[
            "route",
            "P-6",
            "--request",
            "x",
            "--class",
            "direct",
            "--role",
            "dev",
            "--json",
        ],
    ));
    assert!(moved["requires_packet"].is_null());
    let record = lead.join(".fullops/tasks/P-6/route.json");
    let mut old: Value = serde_json::from_str(&read(&record)).unwrap();
    old["requires_packet"] = json!(true);
    sb.write(&record, &old.to_string());
    let again = out(&run(
        &lead,
        &[
            "route",
            "P-6",
            "--request",
            "y",
            "--class",
            "unresolved",
            "--force",
            "--json",
        ],
    ));
    assert_eq!(
        (
            again["requires_packet"].clone(),
            again["class"].clone(),
            again["history"][0]["class"].clone()
        ),
        (Value::Null, json!("unresolved"), json!("direct"))
    );
}

#[test]
fn task_new_reopen_and_recover() {
    let mut d = Driver::new(&Setup {
        roles: [("dev", "worker"), ("architecture", "design")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into(),
        ..Setup::default()
    });
    // design 과제의 타 역할 지시서는 lead가 쓰지 못한다
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"Z-9\"\nrole = \"architecture\"\nclass = \"design\"\n\
         [[step]]\nact = \"lead_writes_task\"\nkey = \"Z-9\"\nrole = \"dev\"\nexpect = { verdict = \"deny\", rule = \"H-02\" }\n\
         [[step]]\nact = \"lead_writes_task\"\nkey = \"Q-0\"\nrole = \"dev\"\nexpect = { verdict = \"deny\", rule = \"H-01\", escape = \"fullops route\" }\n",
    );
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    let inbox = std::fs::read_to_string(dev.join(".fullops/inbox/to_dev.md")).unwrap();
    let (front, body) = fullops_core::parse_front_matter(&inbox).unwrap();
    let parsed = fullops_core::frontmatter::inbox_of(&front).expect("인박스 전용 필드 열 개");
    assert_eq!(
        (
            parsed.key.as_str(),
            parsed.role.as_str(),
            parsed.round,
            parsed.budget,
            parsed.from.as_str()
        ),
        ("A-1", "dev", 0, 2, "lead")
    );
    assert_eq!(front.get("id"), Some("handover-dev"));
    assert_eq!(front.get("title"), Some("A-1 — A-1 구현"));
    assert!(inbox[body..].starts_with("# A-1 — A-1 구현\n") && inbox.contains("## 완료 보고"));

    // recover: 미커밋 변경을 WIP 커밋으로 보존하고 기본 브랜치를 병합한다
    sb.write(&dev.join("src/wip.py"), "print(1)\n");
    sb.write(&lead.join("docs/later.md"), "뒤에 온 문서\n");
    sb.git_ok(&lead, &["add", "-A"]);
    sb.git_ok(&lead, &["commit", "-q", "-m", "기본 브랜치가 앞서 간다"]);
    let recovered = out(&sb.cli(
        &dev,
        &["task", "recover", "--role", "dev", "--key", "A-1", "--json"],
    ));
    assert!(recovered["wip"].is_string());
    // 끊긴 worker의 배정을 정산해 같은 배정을 다시 낼 수 있게 한다(D-10)
    assert_eq!(state(sb)["dispatches"][0]["settled"]["how"], "lost");
    assert_eq!(
        sb.git_ok(&dev, &["log", "--format=%s", "--grep", "wip"]),
        "wip(dev): A-1"
    );
    assert!(
        dev.join("docs/later.md").is_file()
            && sb.git_ok(&dev, &["status", "--porcelain"]).is_empty()
    );

    // 충돌하면 병합을 되돌리고 WIP 커밋은 남긴다
    sb.write(&lead.join("README.md"), "lead가 고친 글\n");
    sb.git_ok(&lead, &["commit", "-q", "-am", "README"]);
    sb.write(&dev.join("README.md"), "worker가 고친 글\n");
    let conflict = sb.cli(&dev, &["task", "recover", "--role", "dev", "--key", "A-1"]);
    assert_eq!(conflict.code, Some(3), "{}", conflict.stderr);
    assert_eq!(
        sb.git_ok(&dev, &["log", "-1", "--format=%s"]),
        "wip(dev): A-1"
    );
    assert!(
        sb.git(&dev, &["rev-parse", "--verify", "-q", "MERGE_HEAD"])
            .code
            != Some(0)
    );

    // reopen: 완료 기록이 있어야 하고 차수와 재작업 수가 오른다
    let none = sb.cli(
        &lead,
        &[
            "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정",
        ],
    );
    assert_eq!(none.code, Some(2), "인박스가 남아 있다: {}", none.stderr);
    std::fs::rename(lead.join(".fullops/inbox/to_dev.md"), {
        std::fs::create_dir_all(lead.join(".fullops/tasks/A-1")).unwrap();
        lead.join(".fullops/tasks/A-1/dev.r0.md")
    })
    .unwrap();
    let dup = sb.cli(
        &lead,
        &[
            "task", "new", "--role", "dev", "--key", "A-1", "--goal", "다시",
        ],
    );
    assert!(
        dup.code == Some(2)
            && dup.stderr.contains("FullOps[H-04]")
            && dup.stderr.contains("fullops task reopen"),
        "{}",
        dup.stderr
    );
    let reopened = out(&sb.cli(
        &lead,
        &[
            "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정", "--json",
        ],
    ));
    assert_eq!(reopened["round"], 1);
    assert_eq!(state(sb)["tasks"]["A-1"]["rounds"], 1);
}

/// `task recover`는 끊긴 worker가 띄운 하위 배정을 정산한다: 보고한 것은 기록하고, 보고 없이 끝난 것은 닫고, 도는 것은 남긴다.
#[test]
fn recover_settles_subs_that_are_no_longer_running() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let dev = sb.path("dev");
    let mut st = state(sb);
    let mut run = st["runs"][0].clone();
    (run["id"], run["owner"]) = (json!("run_s"), json!("dispatch:ctx_1"));
    st["runs"].as_array_mut().unwrap().push(run);
    // (하위 배정, Orca의 state, liveness)
    for (id, orca, liveness) in [
        ("ctx_done", "succeeded", "exited"),
        ("ctx_dead", "ready", "exited"),
        ("ctx_failed", "failed", "live"),
        ("ctx_asked", "ready", "exited"),
        ("ctx_live", "ready", "live"),
        ("ctx_unknown", "", ""),
        ("ctx_nomail", "ready", "exited"),
        ("ctx_lostmail", "succeeded", "exited"),
        ("ctx_key", "ready", "exited"),
        ("ctx_tree", "ready", "exited"),
    ] {
        let mut sub = st["dispatches"][0].clone();
        (sub["id"], sub["run"]) = (json!(id), json!("run_s"));
        (sub["sub_of"], sub["task_id"]) = (json!("ctx_1"), json!(format!("task_{id}")));
        match id {
            "ctx_nomail" => sub["run"] = json!("run_m"),
            "ctx_key" => sub["key"] = json!("B-1"),
            "ctx_tree" => sub["worktree"] = json!(path_slashes(&sb.path("lead"))),
            _ => {}
        }
        st["dispatches"].as_array_mut().unwrap().push(sub);
        let mut view = orca_shapes::worker("run_s", id, "t", "term_s", false, liveness);
        view["state"] = json!(orca);
        sb.orca_rule(match orca {
            "" => json!({"when": ["worker-show", id], "exit": 1, "stderr": "끊김"}),
            _ => json!({"when": ["worker-show", id], "stdout": {"ok": true, "result": view}}),
        });
    }
    let path = sb.path("lead").join(".git/fullops/state.json");
    std::fs::write(&path, st.to_string()).unwrap();
    let done = orca_shapes::message(
        "msg_s",
        "worker_done",
        "ctx_done",
        "task_ctx_done",
        "끝",
        "맡은 파일 끝",
        Some("succeeded"),
    );
    let asked = orca_shapes::message(
        "msg_q",
        "escalation",
        "ctx_asked",
        "task_ctx_asked",
        "막힘",
        "반만 했다",
        None,
    );
    // 실제 Orca처럼 조율자가 아닌 세션의 `check --run`은 거절한다
    sb.orca_rule(json!({"when": ["check", "--run"], "exit": 1, "stderr": "consumer_fenced"}));
    sb.orca_rule(json!({"when": ["inbox", "run_m"], "exit": 1, "stderr": "끊김"}));
    sb.orca_rule(json!({"when": ["inbox", "run_s"], "stdout": {"ok": true, "result": {"messages": [done, asked]}}}));

    let run = sb.cli(&dev, &["task", "recover", "--role", "dev", "--key", "A-1"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let told = |id: &str| run.stderr.contains(&format!("`{id}`"));
    assert!(
        told("ctx_live") && told("ctx_dead") && !told("ctx_done") && !told("ctx_key"),
        "{}",
        run.stderr
    );
    let st = state(sb);
    let how: Vec<(&str, Option<&str>)> = st["dispatches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["id"].as_str().unwrap(), d["settled"]["how"].as_str()))
        .collect();
    assert_eq!(
        how,
        [
            ("ctx_1", Some("lost")),
            ("ctx_done", Some("done")),
            ("ctx_dead", Some("lost")),
            ("ctx_failed", Some("lost")),
            ("ctx_asked", Some("escalated")),
            ("ctx_live", None),
            ("ctx_unknown", None),
            ("ctx_nomail", None),
            ("ctx_lostmail", None),
            ("ctx_key", None),
            ("ctx_tree", None),
        ]
    );
    // 이어받은 배정이 읽을 메시지는 처리 표시 없이 남고 Run도 열려 있다(R-11, X-05)
    let unread: std::collections::BTreeSet<&str> = st["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["acked_at"].is_null())
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(unread, ["msg_q", "msg_s"].into());
    assert!(st["runs"][1]["closed_at"].is_null());
}

#[test]
fn task_new_writes_a_lint_clean_qa_report() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, args);
    let routed = run(&[
        "route",
        "Q-1",
        "--request",
        "r",
        "--force",
        "--class",
        "direct",
        "--role",
        "dev",
        "--reason",
        "r",
    ]);
    assert_eq!(routed.code, Some(0), "{}", routed.stderr);
    let made = run(&[
        "task",
        "new",
        "--role",
        "dev",
        "--key",
        "Q-1",
        "--goal",
        "보고 골격",
    ]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    let path = ".fullops/tasks/Q-1/qa/report.md";
    let text = std::fs::read_to_string(lead.join(path)).unwrap();
    assert!(
        text.contains("owner: dev\n") && text.contains("summary: 보고 골격\n"),
        "{text}"
    );
    assert!(
        fullops_core::lint_rules::doc_findings(path, &text, &[]).is_empty(),
        "{text}"
    );
    // 이미 있으면 다시 쓰지 않는다
    std::fs::write(lead.join(path), "손으로 쓴 본문").unwrap();
    run(&[
        "task",
        "new",
        "--role",
        "dev",
        "--key",
        "Q-1",
        "--goal",
        "보고 골격",
    ]);
    assert_eq!(
        std::fs::read_to_string(lead.join(path)).unwrap(),
        "손으로 쓴 본문"
    );
}

#[test]
fn rsi_gate_stays_idle_until_there_is_something_to_do() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    // `[rsi]`는 기본 브랜치에 커밋한 값만 듣는다
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let gate = || {
        let run = sb.cli(&lead, &["rsi", "gate", "--json"]);
        let out: Value = serde_json::from_str(&run.stdout).unwrap_or(Value::Null);
        (run.code, out["stop"].clone())
    };
    // 판정·드리밍·후보·제안이 없으면 빈 세션을 띄우지 않는다
    assert_eq!(gate(), (Some(2), json!("idle")));
    let added = sb.cli(
        &lead,
        &[
            "rsi",
            "add",
            "--kind",
            "improve",
            "--title",
            "t",
            "--hypothesis",
            "h",
            "--done-when",
            "d",
        ],
    );
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    // 열린 제안이 생기면 진행한다
    assert_eq!(gate().0, Some(0));
}

#[test]
fn rsi_check_before_the_report_checks_the_branch_head() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let rsi = |args: &[&str]| {
        let mut all = vec!["rsi"];
        all.extend_from_slice(args);
        sb.cli(&lead, &all)
    };
    let added = rsi(&[
        "add",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    // 기본 브랜치 위에 과제 커밋이 없으면 usage 오류가 아니라 전용 사유로 멈춘다
    let none = rsi(&["check", "RSI-1"]);
    assert_eq!(none.code, Some(2), "{}{}", none.stdout, none.stderr);
    assert!(
        none.stdout.contains("lead가 병합 전에 검사"),
        "{}",
        none.stdout
    );
    // 완료 보고 전 worker 브랜치에서는 갈림점..HEAD를 검사한다
    sb.git_ok(&lead, &["switch", "-qc", "work"]);
    std::fs::write(lead.join("note.txt"), "x").unwrap();
    sb.git_ok(&lead, &["add", "note.txt"]);
    sb.git_ok(&lead, &["commit", "-qm", "work"]);
    let pre = rsi(&["check", "RSI-1"]);
    assert_eq!(pre.code, Some(0), "{}{}", pre.stdout, pre.stderr);
    assert!(pre.stdout.contains("RSI-1 검사("), "{}", pre.stdout);
}

#[test]
fn a_second_session_does_not_tick_into_an_open_cycle() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let added = sb.cli(
        &lead,
        &[
            "rsi",
            "add",
            "--kind",
            "improve",
            "--title",
            "t",
            "--hypothesis",
            "h",
            "--done-when",
            "d",
        ],
    );
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let tick = |who: &str| {
        let run = sb.fullops(
            &lead,
            &["rsi", "tick", "--json"],
            &[("ORCA_TERMINAL_HANDLE", who)],
            b"",
        );
        let out: Value = serde_json::from_str(&run.stdout).unwrap_or(Value::Null);
        (run.code, out["stop"].clone())
    };
    assert_eq!(tick("term_a").0, Some(0));
    // 기록 전 회차를 다른 세션이 쥐고 있으면 멈추고, 연 세션은 다시 볼 수 있다
    assert_eq!(tick("term_b"), (Some(2), json!("busy")));
    assert_eq!(tick("term_a").0, Some(0));
}

#[test]
fn tick_says_what_follows_the_judging_in_the_same_cycle() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let added = sb.cli(
        &lead,
        &[
            "rsi",
            "add",
            "--kind",
            "improve",
            "--title",
            "t",
            "--hypothesis",
            "h",
            "--done-when",
            "d",
        ],
    );
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let run = sb.cli(&lead, &["rsi", "tick", "--json"]);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    // 판정할 것이 없으면 `then`은 `stop`이다(판정이 있을 때만 같은 회차의 후속 단계가 된다)
    assert_eq!(
        (out["next"].clone(), out["then"].clone()),
        (json!("propose"), json!("stop")),
        "{}",
        run.stdout
    );
}

#[test]
fn upstream_proposals_close_as_adopted_with_evidence() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let rsi = |args: &[&str]| {
        let mut all = vec!["rsi"];
        all.extend_from_slice(args);
        sb.cli(&lead, &all)
    };
    let added = rsi(&[
        "add",
        "--kind",
        "upstream",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let id = "RSI-1";
    // 근거 없이는 닫지 않는다
    assert_ne!(rsi(&["set", id, "--status", "adopted"]).code, Some(0));
    let set = rsi(&[
        "set",
        id,
        "--status",
        "adopted",
        "--evidence",
        "2.9.2에 반영, tick 후보 사라짐",
    ]);
    assert_eq!(set.code, Some(0), "{}{}", set.stdout, set.stderr);
    let tick = rsi(&["observe", "--all", "--json"]);
    let out: Value = serde_json::from_str(&tick.stdout).unwrap();
    assert_eq!(out["upstream"], json!([]), "{}", tick.stdout);
    assert!(tick.stdout.contains("adopted"), "{}", tick.stdout);
}

/// RSI-80: 닫힌 판정은 지우지 않고 사유·근거를 갖춘 정정 사건으로만 바꾼다.
#[test]
fn a_closed_rsi_verdict_is_corrected_by_an_appended_supersede() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
    )
    .unwrap();
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    let rsi = |args: &[&str]| {
        let mut all = vec!["rsi"];
        all.extend_from_slice(args);
        sb.cli(&lead, &all)
    };
    let added = rsi(&[
        "add",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert_eq!(rsi(&["set", "RSI-1", "--status", "rejected"]).code, Some(0));
    // 닫힌 과제는 그냥은 바꾸지 않고, 정정도 사유와 근거가 없으면 거절한다
    assert_eq!(rsi(&["set", "RSI-1", "--status", "dropped"]).code, Some(2));
    assert_eq!(
        rsi(&[
            "set",
            "RSI-1",
            "--status",
            "dropped",
            "--supersede",
            "--note",
            "잘못 잼"
        ])
        .code,
        Some(1)
    );
    let fixed = rsi(&[
        "set",
        "RSI-1",
        "--status",
        "dropped",
        "--supersede",
        "--note",
        "잘못 잼",
        "--evidence",
        "다시 잼",
    ]);
    assert_eq!(fixed.code, Some(0), "{}{}", fixed.stdout, fixed.stderr);
    let seen: Value = serde_json::from_str(&rsi(&["observe", "RSI-1", "--json"]).stdout).unwrap();
    assert_eq!(seen["item"]["status"], "dropped");
    let events: Vec<&str> = seen["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["status"].as_str())
        .collect();
    assert_eq!(events, ["rejected", "dropped"], "원 사건이 남는다");
    assert!(
        seen["item"]["note"]
            .as_str()
            .unwrap()
            .starts_with("정정(rejected→dropped, 터미널, 사람): 잘못 잼"),
        "{seen}"
    );
    // observe <ID> 글에 원 사건과 정정 사건이 둘 다 보인다
    let text = rsi(&["observe", "RSI-1"]).stdout;
    assert!(
        text.contains("set | rejected") && text.contains("set | dropped | 정정("),
        "{text}"
    );
}

#[test]
fn plan_set_takes_role_and_usage_keeps_flag_names_only() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, args);
    let add = [
        "plan", "add", "A-1", "--role", "dev", "--goal", "g", "--source", "x",
    ];
    assert_eq!(run(&add).code, Some(0));
    let set = run(&[
        "plan",
        "set",
        "A-1",
        "--role",
        "tester",
        "--status",
        "대기(qq)",
    ]);
    assert_eq!(set.code, Some(0), "{}", set.stderr);
    let rows = out(&run(&["plan", "list", "--json"]))["rows"].clone();
    assert_eq!(rows[0]["status"], "대기(qq)");
    assert_eq!(rows[0]["role"], "tester");
    // 인자 없이 부른 하위 명령은 사용법 보기로 따로 적는다
    assert_eq!(run(&["plan", "set"]).code, Some(1));
    let dir = lead.join(".git/fullops/usage");
    let text: String = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let plan: Vec<&Value> = lines
        .iter()
        .filter(|v| v["cli"] == "plan" && v["sub"] == "set")
        .collect();
    assert_eq!(plan[0]["flags"], json!(["--role", "--status"]), "{plan:?}");
    assert_eq!(plan[1]["reason"], "usage_bare", "{plan:?}");
    // 값은 남지 않는다
    assert!(!text.contains("tester") && !text.contains("qq"), "{text}");
}

#[test]
fn plan_compact_moves_finished_records_to_archive() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, args);
    for (key, status) in [
        ("A-1", "대기"),
        ("A-2", "완료(abc1234)"),
        ("A-3", "대기 선행: A-2"),
    ] {
        let add = [
            "plan", "add", key, "--role", "dev", "--goal", "g", "--source", "x", "--status", status,
        ];
        assert_eq!(run(&add).code, Some(0));
    }
    let path = lead.join(".fullops/PLANS.md");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n## 배정 기록\n\n- 2020-01-01 09:00 A-2 → dev | 첫\n\n## 완료 보고 후속 요청\n\n- [x] dev: 끝 (A-2)\n- [ ] dev: 열림\n");
    std::fs::write(&path, &text).unwrap();
    let ready = out(&run(&["plan", "ready", "--json"]))["ready"].clone();

    let dry = out(&run(&["plan", "compact", "--dry-run", "--json"]));
    assert_eq!(
        (
            dry["rows"].clone(),
            dry["assigned"].clone(),
            dry["followups"].clone()
        ),
        (json!(["A-2"]), json!(1), json!(1))
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    let done = run(&["plan", "compact", "--json"]);
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(!after.contains("| A-2 |") && !after.contains("2020-01-01") && !after.contains("[x]"));
    assert!(after.contains("- [ ] dev: 열림") && after.contains("| A-3 |"));
    let archived =
        std::fs::read_to_string(lead.join(out(&done)["archive"].as_str().unwrap())).unwrap();
    assert!(
        archived.contains("| 과제 키")
            && archived.contains("| A-2 |")
            && archived.contains("- [x] dev: 끝 (A-2)")
    );
    assert_eq!(out(&run(&["plan", "ready", "--json"]))["ready"], ready);
    // 다시 부르면 옮길 것이 없다
    assert_eq!(out(&run(&["plan", "compact", "--json"]))["rows"], json!([]));
}

#[test]
fn plan_set_takes_status_flag() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, args);
    let add = [
        "plan", "add", "A-1", "--role", "dev", "--goal", "g", "--source", "x",
    ];
    assert_eq!(run(&add).code, Some(0));
    assert_eq!(
        run(&["plan", "set", "A-1", "--status", "보류(x)"]).code,
        Some(0)
    );
    let rows = out(&run(&["plan", "list", "--json"]))["rows"].clone();
    assert_eq!(rows[0]["status"], "보류(x)");
    // 있는 행에 add를 다시 부르면 set의 --status 꼴을 알린다
    let again = run(&add);
    assert_eq!(again.code, Some(1));
    assert!(
        again.stderr.contains("plan set A-1 --status"),
        "{}",
        again.stderr
    );
}

#[test]
fn plan_edits_only_the_task_table() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, args);
    assert_eq!(
        run(&[
            "plan",
            "add",
            "A-1",
            "--role",
            "dev",
            "--goal",
            "목표 | 파이프",
            "--source",
            "사용자 지시"
        ])
        .code,
        Some(0)
    );
    assert_eq!(
        run(&[
            "plan",
            "add",
            "B-2",
            "--role",
            "dev",
            "--goal",
            "둘째",
            "--source",
            "사용자 지시",
            "--after",
            "A-1,C-3"
        ])
        .code,
        Some(0)
    );
    assert_eq!(
        run(&[
            "plan",
            "add",
            "C-3",
            "--role",
            "dev",
            "--goal",
            "셋째",
            "--source",
            "사용자 지시",
            "--status",
            "대기(사람: 배포)"
        ])
        .code,
        Some(0)
    );
    assert_eq!(
        run(&[
            "plan", "add", "A-1", "--role", "dev", "--goal", "중복", "--source", "x"
        ])
        .code,
        Some(1)
    );
    let rows = out(&run(&["plan", "list", "--json"]))["rows"].clone();
    assert_eq!(rows.as_array().map(Vec::len), Some(3));
    assert_eq!(
        (
            rows[0]["goal"].clone(),
            rows[0]["status"].clone(),
            rows[0]["role"].clone()
        ),
        (json!("목표 | 파이프"), json!("대기"), json!("dev"))
    );
    assert_eq!(rows[1]["after"], json!(["A-1", "C-3"]));
    assert_eq!(rows[2]["status"], "대기(사람: 배포)");
    // 선행이 끝나지 않은 행과 사람 대기 행은 준비된 행이 아니다
    assert_eq!(
        out(&run(&["plan", "ready", "--json"]))["ready"],
        json!(["A-1"])
    );
    assert_eq!(run(&["plan", "set", "A-1", "보류(나중에)"]).code, Some(0));
    assert_eq!(out(&run(&["plan", "ready", "--json"]))["ready"], json!([]));
    assert_eq!(out(&run(&["plan", "check", "--json"]))["errors"], json!([]));
    let text = std::fs::read_to_string(lead.join(".fullops/PLANS.md")).unwrap();
    assert!(text.starts_with("# 현재 작업\n\n| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n|---|---|---|---|---|\n| A-1 | 목표 \\| 파이프 | dev | 보류(나중에) | 사용자 지시 |\n"), "{text}");
    assert!(text.ends_with("\n\n## 위임 범위\n\n"), "{text}");
}

#[test]
fn status_reports_metrics_landing_and_the_first_lines() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{SUBDISPATCH}"));
    let sb = &d.sb;
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    // hook(묶음 B)이 남기는 턴 줄을 손으로 둔다
    let turns: String = [
        "human",
        "subagent",
        "subagent",
        "subagent",
        "workflow",
        "machine:orca-message",
    ]
    .iter()
    .map(|kind| format!("{{\"at\":1,\"sid\":\"sid-lead\",\"kind\":\"{kind}\"}}\n"))
    .collect();
    sb.write(&lead.join(".git/fullops/turns.jsonl"), &turns);
    let status = out(&sb.cli(&lead, &["status", "--json"]));
    let m = &status["metrics"];
    assert_eq!(
        (
            m["human_turns"].clone(),
            m["subagent_calls"].clone(),
            m["workflow_runs"].clone(),
            m["sub_dispatches"].clone()
        ),
        (json!(1), json!(3), json!(1), json!(1))
    );
    assert!(m["at"].as_i64().unwrap() > 0 && m["turns_per_task"].is_null());
    assert_eq!(status["dispatches"][1]["sub"], true);
    assert_eq!(
        status["tasks"].as_array().map(Vec::len),
        Some(1),
        "하위 배정은 과제로 세지 않는다"
    );

    // 첫머리: 역할, 인박스, 병렬 방침. lead에게는 열린 Run이 이어진다
    let human = sb.cli(&lead, &["status"]).stdout;
    assert!(
        human.starts_with("역할: lead")
            && human.contains("병렬 방침 on: 이 과제는 병렬 진행을 요청한다")
            && human.contains("열린 Run: run_1"),
        "{human}"
    );
    // 하위 worker는 같은 워크트리의 다른 호스트 세션이다. 그 세션의 hook이 지나간 뒤의 CLI가 하위 worker로 읽힌다
    let worker = steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nwho = \"dev\"\nsession = \"sub\"\nargs = [\"status\"]\n\
         env = { ORCA_TERMINAL_HANDLE = \"term_2\" }\nexpect = { verdict = \"pass\" }\n",
    )
    .remove(0)
    .output;
    let sb = &d.sb;
    assert!(
        worker.starts_with("역할: dev(worker)")
            && worker.contains("하위 worker다")
            && worker.contains("인박스: .fullops/inbox/to_dev.md (과제 A-1)"),
        "{worker}"
    );

    // 통합 위치: 병합 전 → push 전 → 통합됨(처리 표시까지)
    sb.write(&dev.join("src/a.py"), "print(1)\n");
    sb.git_ok(&dev, &["add", "-A"]);
    sb.git_ok(&dev, &["commit", "-q", "-m", "A-1 구현"]);
    sb.orca_mail(
        "run_1",
        orca_shapes::message(
            "msg_1",
            "worker_done",
            "ctx_1",
            "task_1",
            "끝",
            "",
            Some("succeeded"),
        ),
    );
    out(&sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait", "--json"]));
    let landing =
        |sb: &Sandbox| out(&sb.cli(&lead, &["status", "--json"]))["pending"][0]["landing"].clone();
    assert_eq!(landing(sb), "merge_left");
    sb.git_ok(&lead, &["merge", "-q", "--no-edit", "fullops/dev"]);
    assert_eq!(landing(sb), "push_left");
    sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    let done = out(&sb.cli(&lead, &["status", "--json"]));
    assert_eq!(done["pending"], json!([]));
    let st = state(sb);
    assert!(st["completions"][0]["landed_at"].is_i64() && st["messages"][0]["acked_at"].is_i64());
    assert_eq!(done["tasks"][0]["stage"], "merged");
}

#[test]
fn dev_direct_done_after_more_commits_moves_the_completion_sha() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "A-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let first = head(sb, "lead");
    // 완료 기록 뒤에 결정 조건을 반영한 커밋을 보탠다
    sb.write(&lead.join("src/a.py"), "print(2)\n");
    sb.git_ok(&lead, &["commit", "-qam", "조건 반영"]);
    let later = head(sb, "lead");
    let run = sb.cli(&lead, &["done"]);
    assert_eq!(
        run.code,
        Some(2),
        "보탠 코드도 lint 통과가 덮어야 한다: {run:?}"
    );
    assert!(run.stderr.contains("R-03"), "{run:?}");
    let run = sb.cli(&lead, &["done", "--no-checks", "시험"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout.contains(&format!(
            "완료 기록 SHA를 옮겼다: A-1 ({} → {later})",
            &first[..12]
        )),
        "{run:?}"
    );
    let st = state(sb);
    let mine: Vec<&Value> = st["completions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["key"] == "A-1")
        .collect();
    assert_eq!(mine.len(), 1, "완료 보고는 과제당 하나다");
    assert_eq!(mine[0]["sha"], json!(later));
}

#[test]
fn dev_direct_done_records_a_direct_completion() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    // dev 주 담당은 route 없이 자기 인박스를 만들고 직접 구현한다
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "A-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done"]
expect = {{ verdict = "deny", rule = "R-03" }}
[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험", "--json"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let sha = head(sb, "lead");
    let st = state(sb);
    let c = &st["completions"][0];
    assert_eq!(
        (
            c["id"].clone(),
            c["direct"].clone(),
            c["key"].clone(),
            c["sha"].clone()
        ),
        (
            json!(format!("direct:{}", &sha[..12])),
            json!(true),
            json!("A-1"),
            json!(sha)
        )
    );
    assert_ne!(
        sb.git_ok(&lead, &["rev-parse", "origin/main"]),
        sha,
        "기본 브랜치 위 직접 작업은 승인 전이라 push하지 않는다"
    );
    assert!(lead.join(".fullops/tasks/A-1/dev.r0.md").is_file());
    // 직접 작업은 통합 대기로 세지 않는다
    assert_eq!(
        out(&sb.cli(&lead, &["status", "--json"]))["pending"],
        json!([])
    );
    // 보낼 것이 없는 워크트리에서는 알리기만 한다
    let idle = sb.cli(&lead, &["done"]);
    assert_eq!(idle.code, Some(0), "{}", idle.stderr);
}

/// RSI-42: PLANS 행이 완료이고 마지막 보고가 성공한 직접 작업인 과제는 status 글 출력에서 건수 한 줄로 접힌다. --json은 그대로다.
#[test]
fn status_folds_finished_direct_tasks_in_text_only() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    let direct = |key: &str| {
        format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "{key}", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/{key}.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        )
    };
    steps(
        &mut d,
        &format!("{}{}{}", direct("A-1"), direct("A-2"), direct("B-3")),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    for key in ["A-1", "A-2", "B-3"] {
        let add = sb.cli(
            &lead,
            &[
                "plan", "add", key, "--role", "dev", "--goal", "g", "--source", "x",
            ],
        );
        assert_eq!(add.code, Some(0), "{}", add.stderr);
    }
    for key in ["A-1", "A-2"] {
        assert_eq!(
            sb.cli(&lead, &["plan", "set", key, "완료(1.0.0)"]).code,
            Some(0)
        );
    }
    // B-3은 보고했지만 PLANS 행이 완료가 아니다(아직 할 일이 있다)

    let text = sb.cli(&lead, &["status"]);
    assert!(
        text.stdout.contains("끝난 직접 작업 과제 2건은 접었다"),
        "{}",
        text.stdout
    );
    assert!(
        !text.stdout.contains("과제 A-1 ") && !text.stdout.contains("과제 A-2 "),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("과제 B-3 "), "{}", text.stdout);
    let keys: Vec<Value> = out(&sb.cli(&lead, &["status", "--json"]))["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["key"].clone())
        .collect();
    assert_eq!(keys.len(), 3, "{keys:?}");
}

/// 끝난 직접 작업의 행은 `plan compact`로 옮겨지고, 옮긴 뒤에도 status 글이 같다. 열린 행의 과제는 남는다.
#[test]
fn plan_compact_moves_rows_of_finished_direct_tasks() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    let direct = |key: &str| {
        format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "{key}", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/{key}.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        )
    };
    steps(
        &mut d,
        &format!("{}{}{}", direct("A-1"), direct("A-2"), direct("B-3")),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    for (key, status) in [
        ("A-1", "완료(1.0.0)"),
        ("A-2", "버림: 중복"),
        ("B-3", "대기"),
    ] {
        let add = [
            "plan", "add", key, "--role", "dev", "--goal", "g", "--source", "x", "--status", status,
        ];
        assert_eq!(sb.cli(&lead, &add).code, Some(0));
    }
    let shown = || {
        let text = sb.cli(&lead, &["status"]).stdout;
        let lines = text.lines().filter(|l| l.contains("과제 "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };
    let before = shown();
    assert!(
        before.iter().any(|l| l.contains("과제 2건은 접었다"))
            && before.iter().any(|l| l.starts_with("과제 B-3 ")),
        "{before:?}"
    );

    let done = sb.cli(&lead, &["plan", "compact", "--json"]);
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert_eq!(out(&done)["rows"], json!(["A-1", "A-2"]));
    assert_eq!(shown(), before);
}

/// KnowsLink RSI-100: 통합 기록(landed_at)이 있어도 그 SHA가 기본 브랜치에 없거나 보고가 보류 중이면 rsi는 병합으로 보지 않는다.
#[test]
fn rsi_does_not_take_an_unmerged_or_held_report_as_landed() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    {
        let sb = &d.sb;
        let lead = sb.path("lead");
        let toml = lead.join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
        )
        .unwrap();
        sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
        sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
        let added = sb.cli(
            &lead,
            &[
                "rsi",
                "add",
                "--kind",
                "improve",
                "--title",
                "t",
                "--hypothesis",
                "h",
                "--done-when",
                "d",
            ],
        );
        assert_eq!(added.code, Some(0), "{}", added.stderr);
        // 넘기면 과제가 시작된다(fake-orca가 lead에 보낸다)
        sb.orca_rule(json!({"when": ["orchestration", "send"], "stdout": json!({"ok": true, "result": {}}).to_string()}));
        let started = sb.cli(&lead, &["rsi", "handoff", "RSI-1"]);
        assert_eq!(
            started.code,
            Some(0),
            "{}{}",
            started.stdout,
            started.stderr
        );
    }
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "RSI-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험", "--json"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let phase = || {
        let run = sb.cli(&lead, &["rsi", "observe", "--json"]);
        let out: Value = serde_json::from_str(&run.stdout).unwrap_or(Value::Null);
        out["in_flight"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["id"] == "RSI-1"))
            .map(|t| (t["phase"].clone(), t["judge"].is_null()))
    };
    let path = lead.join(".git/fullops/state.json");
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut st: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        f(&mut st["completions"][0]);
        std::fs::write(&path, st.to_string()).unwrap();
    };
    // 재오픈 전 보고처럼 통합 기록만 붙고 SHA는 기본 브랜치에 없다
    edit(&|c| c["landed_at"] = json!(1));
    let (unmerged, no_judge) = phase().unwrap();
    assert_ne!(unmerged, json!("landed"));
    assert!(no_judge);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    sb.git_ok(&lead, &["fetch", "-q", "origin"]);
    assert_eq!(phase().unwrap().0, json!("landed"));
    // 보류 중인 보고는 병합이 아니다
    edit(&|c| c["hold"] = json!({"reason": "r", "owner": "o", "resume": "x", "at": 1}));
    assert_ne!(phase().unwrap().0, json!("landed"));
}

#[test]
fn a_direct_rsi_task_lands_when_its_commit_reaches_the_remote_base() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    {
        let sb = &d.sb;
        let lead = sb.path("lead");
        let toml = lead.join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[rsi]\nenabled = true\nlead = \"term_lead\"\n"),
        )
        .unwrap();
        sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
        sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
        let added = sb.cli(
            &lead,
            &[
                "rsi",
                "add",
                "--kind",
                "improve",
                "--title",
                "t",
                "--hypothesis",
                "h",
                "--done-when",
                "d",
            ],
        );
        assert_eq!(added.code, Some(0), "{}", added.stderr);
        // 넘기면 과제가 시작된다(fake-orca가 lead에 보낸다)
        sb.orca_rule(json!({"when": ["orchestration", "send"], "stdout": json!({"ok": true, "result": {}}).to_string()}));
        let started = sb.cli(&lead, &["rsi", "handoff", "RSI-1"]);
        assert_eq!(
            started.code,
            Some(0),
            "{}{}",
            started.stdout,
            started.stderr
        );
    }
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "RSI-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "print(1)\n"
{}[[step]]
act = "runs_fullops"
args = ["done", "--no-checks", "시험", "--json"]
expect = {{ verdict = "pass" }}
"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let phase = || {
        let run = sb.cli(&lead, &["rsi", "observe", "--json"]);
        let out: Value = serde_json::from_str(&run.stdout).unwrap_or(Value::Null);
        out["in_flight"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["id"] == "RSI-1"))
            .map(|t| t["phase"].clone())
    };
    // push하기 전에는 들어가지 않았다
    assert_ne!(phase(), Some(json!("landed")));
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    sb.git_ok(&lead, &["fetch", "-q", "origin"]);
    assert_eq!(phase(), Some(json!("landed")));
}

#[test]
fn dispatch_publishes_from_a_coordinator_branch_and_guards_the_baseline() {
    let roles = [
        ("dev", "worker"),
        ("art", "worker"),
        ("coor", "coordinator"),
    ];
    let sb = Sandbox::with(&Setup {
        roles: roles.map(|(a, b)| (a.to_string(), b.to_string())).into(),
        ..Setup::default()
    });
    let (lead, coor) = (sb.path("lead"), sb.path("coor"));
    let prepare = |key: &str, role: &str, agent: &str| {
        let routed = sb.cli(
            &coor,
            &[
                "route",
                key,
                "--request",
                "요청",
                "--class",
                "direct",
                "--role",
                role,
                "--agent",
                agent,
                "--model",
                "m",
                "--effort",
                "medium",
            ],
        );
        assert_eq!(routed.code, Some(0), "{}", routed.stderr);
        let tasked = sb.cli(
            &coor,
            &[
                "task", "new", "--role", role, "--key", key, "--goal", "목표",
            ],
        );
        assert_eq!(tasked.code, Some(0), "{}", tasked.stderr);
    };
    let started = |n: u32| {
        sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1,
            "stdout": orca_shapes::worker_started("run_1", &format!("ctx_{n}"), &format!("task_{n}"), Some(&format!("term_{n}")))}));
    };
    sb.orca_rule(json!({"when": ["orchestration", "run-create"], "times": 1, "stdout": orca_shapes::run_created("run_1")}));

    // coordinator 브랜치의 준비 커밋이 기본 브랜치 워크트리(ff)와 대상 워크트리로 간다. 원격에는 가지 않는다
    prepare("A-1", "dev", "claude");
    started(1);
    let remote_before = sb.git_ok(&lead, &["rev-parse", "origin/main"]);
    let run = sb.cli(&coor, &["dispatch", "A-1"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(head(&sb, "lead"), head(&sb, "coor"));
    assert_eq!(
        sb.git_ok(&lead, &["rev-parse", "origin/main"]),
        remote_before
    );
    assert!(sb.path("dev").join(".fullops/inbox/to_dev.md").is_file());

    // 기본 브랜치 워크트리가 더러우면 게시하지 않는다
    prepare("B-2", "art", "grok");
    sb.write(&lead.join("stray.txt"), "x\n");
    let dirty = sb.cli(&coor, &["dispatch", "B-2"]);
    assert!(
        dirty.code == Some(2) && dirty.stderr.contains("FullOps[publish]"),
        "{}",
        dirty.stderr
    );
    std::fs::remove_file(lead.join("stray.txt")).unwrap();

    // grok worker는 원본 레포의 폴더 신뢰가 없으면 알린다(막지 않는다)
    started(2);
    let untrusted = sb.cli(&coor, &["dispatch", "B-2"]);
    assert!(
        untrusted.code == Some(0)
            && untrusted
                .stderr
                .contains("grok worker는 원본 레포의 폴더 신뢰가 필요하다"),
        "{}",
        untrusted.stderr
    );
    let grok_home = sb.root.join("grok-home");
    let root = path_slashes(&sb.root);
    sb.write(
        &grok_home.join("trusted_folders.toml"),
        &format!("[folders.'{root}']\ntrusted = true\ndecided_at = 1\n"),
    );
    started(3);
    let trusted = sb.fullops(
        &coor,
        &["dispatch", "B-2", "--purpose", "fix", "--reason", "limit"],
        &[("GROK_HOME", &grok_home.to_string_lossy())],
        b"",
    );
    assert!(
        trusted.code == Some(0) && !trusted.stderr.contains("폴더 신뢰"),
        "{}",
        trusted.stderr
    );

    // 원격의 기본 브랜치가 앞서 있으면 대상이 통합 기준을 담지 못한다
    sb.git_ok(&lead, &["checkout", "-q", "-b", "ahead"]);
    sb.write(&lead.join("docs/ahead.md"), "원격에만 있는 문서\n");
    sb.git_ok(&lead, &["add", "-A"]);
    sb.git_ok(&lead, &["commit", "-q", "-m", "원격이 앞서 간다"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "ahead:main"]);
    sb.git_ok(&lead, &["checkout", "-q", "main"]);
    // 같은 수정 배정이 실행 중이므로 한도 재배정으로 다시 낸다(D-10의 예외)
    let behind = sb.cli(
        &coor,
        &["dispatch", "B-2", "--purpose", "fix", "--reason", "limit"],
    );
    assert!(
        behind.code == Some(2)
            && behind.stderr.contains("FullOps[D-11]")
            && behind.stderr.contains("fullops settle"),
        "{}",
        behind.stderr
    );
    assert_eq!(calls(&sb, "worker-start").len(), 3);
}

#[test]
fn dispatch_stops_when_the_target_conflicts_with_the_base() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let sb = &d.sb;
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    for (dir, text) in [(&lead, "lead가 고친 글\n"), (&dev, "worker가 고친 글\n")] {
        sb.write(&dir.join("README.md"), text);
        sb.git_ok(dir, &["commit", "-q", "-am", "README"]);
    }
    // 같은 과제의 배정이 실행 중이므로 한도 재배정으로 다시 낸다(D-10의 예외)
    let run = sb.cli(
        &lead,
        &["dispatch", "A-1", "--purpose", "fix", "--reason", "limit"],
    );
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("fullops sync --role dev"),
        "{}",
        run.stderr
    );
    // 병합은 되돌리고 동기화를 예약한다. worker는 뜨지 않는다
    assert!(
        sb.git(&dev, &["rev-parse", "--verify", "-q", "MERGE_HEAD"])
            .code
            != Some(0)
    );
    assert_eq!(state(sb)["sync_pending"]["dev"], head(sb, "lead"));
    assert_eq!(calls(sb, "worker-start").len(), 1);
}

/// K4: 과제 3개가 route → task → dispatch → 작업 → lint → done → wait → merge로 실제로 이어진다.
/// 시나리오 파일의 기대에 더해 끝난 뒤의 저장소와 상태를 본다.
#[test]
fn k4_three_tasks_run_end_to_end() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/k4.toml");
    let k4 = load(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut d = Driver::new(&k4.setup);
    for (index, step) in k4.steps.iter().enumerate() {
        assert!(step.pending.is_none(), "{}단계가 보류다", index + 1);
        let result = d.step(step).unwrap();
        let diff = step.expect.as_ref().map(|e| mismatches(e, &result));
        assert!(
            diff.as_ref().is_none_or(Vec::is_empty),
            "{}단계({}): {diff:?}\n{}",
            index + 1,
            step.act,
            result.output
        );
    }
    let sb = &d.sb;
    let lead = sb.path("lead");
    // 두 과제의 코드가 기본 브랜치와 원격에 있다
    let files = sb.git_ok(&lead, &["ls-tree", "-r", "--name-only", "origin/main"]);
    assert!(
        files.contains("src/a-1.py") && files.contains("src/b-2.py"),
        "{files}"
    );
    assert_eq!(
        sb.git_ok(&lead, &["rev-parse", "main"]),
        sb.git_ok(&lead, &["rev-parse", "origin/main"])
    );
    assert_eq!(sb.git_ok(&lead, &["status", "--porcelain"]), "");
    // 배정은 과제마다 한 번, 사람 결정은 없다
    assert_eq!(calls(sb, "worker-start").len(), 2);
    let st = state(sb);
    assert_eq!(st["decisions"].as_array().map_or(0, Vec::len), 0, "{st}");
    let status = out(&sb.cli(&lead, &["status", "--json"]));
    assert_eq!(status["pending"], json!([]), "{status}");
    let plans = std::fs::read_to_string(lead.join(".fullops/PLANS.md")).unwrap();
    assert!(
        plans.contains("| C-3 |") && plans.contains("대기(사람: 배포)"),
        "{plans}"
    );
}

// ── 검증(R4·R6)에서 찾은 결함의 회귀 시험 ─────────────────────────────

fn roles(items: &[(&str, &str)]) -> Setup {
    Setup {
        roles: items
            .iter()
            .map(|(id, kind)| (id.to_string(), kind.to_string()))
            .collect(),
        ..Setup::default()
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// 리뷰어가 lead 체크아웃의 `reviews/A-1/<head 12자>/result.json`에 결론을 적는다.
fn review(sb: &Sandbox, sha: &str, conclusion: &str) {
    review_of(sb, "A-1", sha, conclusion)
}

fn review_of(sb: &Sandbox, key: &str, sha: &str, conclusion: &str) {
    let path = sb
        .path("lead")
        .join(".fullops/tasks")
        .join(key)
        .join("reviews")
        .join(&sha[..12])
        .join("result.json");
    let mut result: Value = serde_json::from_str(&read(&path)).expect("result.json");
    result["reviewer_session"] = json!("sid-reviewer");
    result["conclusion"] = json!(conclusion);
    for file in result["files"].as_array_mut().unwrap() {
        file["review_status"] = json!("reviewed");
    }
    result["findings"] = json!([]);
    std::fs::write(&path, serde_json::to_string_pretty(&result).unwrap()).unwrap();
}

/// worker가 큰 변경을 커밋하고 완료 보고를 채워 `done`까지 한 뒤, lead가 그 보고를 받는다.
fn round(lines: usize, message: &str) -> String {
    round_of("A-1", lines, message)
}

fn round_of(key: &str, lines: usize, message: &str) -> String {
    format!(
        "[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"{key}\"\npath = \"src/big.py\"\nlines = {lines}\n{}\
         [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
         [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
         [[step]]\nact = \"orca_sends\"\nid = \"{message}\"\n\
         [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n",
        report("dev")
    )
}

/// R4-1·R4-3: 리뷰 reject 뒤 사람 없이 이어진다. reopen → fix 배정 → 수정 → done → 새 SHA 리뷰 → 병합.
/// 이전 차수의 완료 기록은 한 글자도 바뀌지 않고, 수정 차수의 지시서와 완료 기록이 남는다.
#[test]
fn review_reject_reopens_and_the_fix_round_merges() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{}", round(400, "msg_r0")));
    let (lead, dev) = (d.sb.path("lead"), d.sb.path("dev"));
    let logs = ".fullops/tasks";
    let inbox = ".fullops/inbox/to_dev.md";
    let old = head(&d.sb, "dev");
    let record = read(&dev.join(logs).join("A-1/dev.r0.md"));
    assert!(record.contains("구현과 확인을 마쳤다"), "{record}");

    // 리뷰어가 reject했다: 병합은 거절되고 탈출구는 수정 배정이다
    let snapshot = d.sb.cli(&lead, &["review", "snapshot", "A-1"]);
    assert_eq!(
        snapshot.code,
        Some(0),
        "{}{}",
        snapshot.stdout,
        snapshot.stderr
    );
    review(&d.sb, &old, "reject");
    let merge = d.sb.cli(&lead, &["merge", "A-1"]);
    assert_eq!(merge.code, Some(2), "{}{}", merge.stdout, merge.stderr);
    assert!(
        merge.stderr.contains("FullOps[M-04]") && merge.stderr.contains("fullops task reopen"),
        "{}",
        merge.stderr
    );

    // 그 탈출구가 실제로 통한다: 병합 전인데도 다음 차수 인박스가 생긴다
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"리뷰 지적 수정\"]\nexpect = { verdict = \"pass\" }\n",
    );
    assert_eq!(read(&lead.join(logs).join("A-1/dev.r0.md")), record);
    let fresh = read(&lead.join(inbox));
    assert!(
        fresh.contains("round: 1") && fresh.contains("리뷰 지적 수정"),
        "{fresh}"
    );
    d.sb.write(
        &lead.join(inbox),
        &fresh.replacen(
            "- [ ] 구체적 작업과 수정할 파일",
            "- [ ] 경계 검사를 넣는다",
            1,
        ),
    );
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );

    // 수정 지시는 worker 워크트리의 인박스로 갔고 spec의 Handover가 그 파일을 가리킨다
    let delivered = read(&dev.join(inbox));
    assert!(
        delivered.contains("round: 1") && delivered.contains("경계 검사를 넣는다"),
        "{delivered}"
    );
    assert_eq!(read(&dev.join(logs).join("A-1/dev.r0.md")), record);
    let starts = calls(&d.sb, "worker-start");
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    assert!(spec.contains("Purpose: fix"), "{spec}");
    let handover = spec.split("Handover: ").nth(1).unwrap();
    let handover = handover.split(';').next().unwrap();
    assert!(Path::new(handover).is_file(), "{handover}");

    // worker의 done이 R-04·R-06을 거쳐 새 차수의 완료 기록을 남긴다
    let checked = "[[step]]\nact = \"edits_file\"\nwho = \"dev\"\npath = \".fullops/inbox/to_dev.md\"\nold = \"- [ ] 경계 검사를\"\nnew = \"- [x] 경계 검사를\"\n";
    let fix = format!("{checked}{}", round(401, "msg_r1"));
    let waited = steps(&mut d, &fix).pop().unwrap();
    let new = head(&d.sb, "dev");
    assert_eq!(
        d.sb.git_ok(&dev, &["log", "-1", "--format=%s"]),
        "fullops: 완료 기록 A-1 (dev)"
    );
    let second = read(&dev.join(logs).join("A-1/dev.r1.md"));
    assert!(second.contains("경계 검사를 넣는다") && !dev.join(inbox).exists());
    assert_eq!(read(&dev.join(logs).join("A-1/dev.r0.md")), record);
    // 같은 과제의 보고가 둘이면 안내가 고를 ID를 준다
    assert!(
        waited
            .output
            .contains("`fullops merge A-1 --completion msg_r1`"),
        "{}",
        waited.output
    );

    // 새 SHA를 리뷰하고 병합한다
    d.sb.orca_rule(json!({ "when": ["terminal", "list"], "stdout": orca_shapes::terminals(&[]) }));
    for args in [
        vec![
            "review",
            "cleanup",
            "A-1",
            "--sha",
            old.as_str(),
            "--finished",
        ],
        vec!["review", "snapshot", "A-1", "--sha", new.as_str()],
    ] {
        let run = d.sb.cli(&lead, &args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
    }
    review(&d.sb, &new, "accept");
    let checked =
        d.sb.cli(&lead, &["review", "check", "A-1", "--sha", new.as_str()]);
    assert_eq!(
        checked.code,
        Some(0),
        "{}{}",
        checked.stdout,
        checked.stderr
    );
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"merge\", \"A-1\", \"--completion\", \"msg_r1\"]\nexpect = { verdict = \"pass\" }\n",
    );
    for name in ["A-1/dev.r0.md", "A-1/dev.r1.md"] {
        assert!(lead.join(logs).join(name).is_file(), "{name}");
    }
    assert_eq!(read(&lead.join(logs).join("A-1/dev.r0.md")), record);
    assert!(!lead.join(inbox).exists());
    // 앞선 보고(병합한 SHA의 조상)도 함께 닫혀 다음 배정이 바로 이어진다
    let st = state(&d.sb);
    let open = |c: &&Value| c["landed_at"].is_null();
    assert_eq!(
        st["completions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(open)
            .count(),
        0,
        "{}",
        st["completions"]
    );
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"B-1\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n",
    );
}

/// R4-1: 병합 뒤 lint가 실패해(M-07) 되돌린 과제도 같은 길로 이어진다. reopen → fix 배정 → 수정 → done → 병합.
#[test]
fn lint_failure_after_merge_reopens_and_the_fix_round_merges() {
    let mut d = Driver::new(&Setup::default());
    let code = |text: &str| {
        format!(
            "[[step]]\nact = \"file\"\nwho = \"dev\"\npath = \"src/a.py\"\ncontent = \"{text}\\n\"\n[[step]]\nact = \"commits\"\nwho = \"dev\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev")
        )
    };
    // worker가 보고한 뒤 기본 브랜치에 그 코드를 막는 검사가 들어온다
    let rule = r#"{"schema_version":1,"commands":[],"exclude":[],"rules":[{"code":"OLD-001","description":"옛 API","pattern":"OLD_API","severity":"ERROR"}]}"#;
    steps(
        &mut d,
        &format!(
            "{DISPATCH}{}[[step]]\nact = \"orca_sends\"\nid = \"msg_r0\"\n[[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"file\"\npath = \".fullops/config/lint.json\"\ncontent = '''{rule}'''\n\
             [[step]]\nact = \"commits\"\nmessage = \"옛 API 검사\"\n\
             [[step]]\nact = \"git\"\nargs = [\"push\", \"-q\", \"origin\", \"main\"]\n\
             [[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\n\
             expect = {{ verdict = \"deny\", rule = \"M-07\", escape = \"fullops task reopen --role dev --key A-1\" }}\n\
             [[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"옛 API를 걷어낸다\"]\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n\
             {}[[step]]\nact = \"orca_sends\"\nid = \"msg_r1\"\n[[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"runs_fullops\"\nargs = [\"merge\", \"A-1\", \"--completion\", \"msg_r1\"]\nexpect = {{ verdict = \"pass\" }}\n",
            code("OLD_API()"),
            code("NEW_API()")
        ),
    );
    let logs = d.sb.path("lead").join(".fullops/tasks");
    assert!(read(&logs.join("A-1/dev.r1.md")).contains("옛 API를 걷어낸다"));
    assert!(read(&logs.join("A-1/dev.r0.md")).contains("구현과 확인을 마쳤다"));
    let st = state(&d.sb);
    let open = |c: &&Value| c["landed_at"].is_null();
    let completions = st["completions"].as_array().unwrap();
    assert_eq!(
        completions.iter().filter(open).count(),
        0,
        "{completions:?}"
    );
}

/// R4-1: 끝난 차수의 인박스로 그대로 배정하면 지시서가 worker에게 가지 않으므로 거절하고 reopen을 안내한다.
#[test]
fn finished_round_inbox_is_not_dispatched_again() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{}", round(3, "msg_r0")));
    let dev = d.sb.path("dev");
    let record = read(&dev.join(".fullops/tasks/A-1/dev.r0.md"));
    let refused = steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\n\
         expect = { verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }\n",
    );
    assert!(
        refused[0].output.contains("완료 기록"),
        "{}",
        refused[0].output
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 1);
    assert_eq!(read(&dev.join(".fullops/tasks/A-1/dev.r0.md")), record);
    // 다음 차수를 연 뒤 앞 차수의 보고를 먼저 병합해도 기록과 새 인박스가 섞이지 않는다
    let lead = d.sb.path("lead");
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"후속 수정\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
    );
    assert_eq!(read(&lead.join(".fullops/tasks/A-1/dev.r0.md")), record);
    let next = read(&lead.join(".fullops/inbox/to_dev.md"));
    assert!(
        next.contains("round: 1")
            && next.contains("후속 수정")
            && !next.contains("구현과 확인을 마쳤다"),
        "{next}"
    );
    // 보고를 받기 전의 재오픈은 서로를 가리키지 않는 탈출구로 거절된다
    let mut early = Driver::new(&Setup::default());
    steps(&mut early, DISPATCH);
    let run = early.sb.cli(
        &early.sb.path("lead"),
        &[
            "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정",
        ],
    );
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("FullOps[H-03]")
            && run.stderr.contains("fullops wait")
            && !run.stderr.contains("fullops task new"),
        "{}",
        run.stderr
    );
}

/// R4-1: 수정 배정의 동기화가 미뤄져 `fullops sync`가 대신 반영해도 새 인박스가 이전 차수의 완료 기록에 섞이지 않는다.
#[test]
fn sync_after_reopen_keeps_the_record_apart_from_the_new_inbox() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{}", round(3, "msg_r0")));
    let (lead, dev) = (d.sb.path("lead"), d.sb.path("dev"));
    let log = dev.join(".fullops/tasks/A-1/dev.r0.md");
    let record = read(&log);
    // worker 워크트리가 더러워 배정의 동기화가 멈춘다
    d.sb.write(&dev.join("stray.txt"), "치우지 않은 파일\n");
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"수정\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"deny\", rule = \"sync\", escape = \"fullops sync --role dev\" }\n",
    );
    std::fs::remove_file(dev.join("stray.txt")).unwrap();
    // 거절된 배정은 준비 커밋을 남기지 않는다. lead가 새 인박스를 직접 커밋한 경우를 본다
    d.sb.git_ok(&lead, &["add", "-A"]);
    d.sb.git_ok(&lead, &["commit", "-q", "-m", "다음 차수 인박스"]);
    let synced = d.sb.cli(&lead, &["sync", "--role", "dev"]);
    assert_eq!(synced.code, Some(0), "{}{}", synced.stdout, synced.stderr);
    assert_eq!(read(&log), record);
    let inbox = read(&dev.join(".fullops/inbox/to_dev.md"));
    assert!(inbox.contains("round: 1"), "{inbox}");
}

/// R4-2: 미리 보기만 기록되고 Orca에서 읽음이 되지 않은 보고가 병합·보관 뒤 다시 와도 통합 대기로 되살아나지 않는다.
#[test]
fn merged_report_peeked_again_does_not_block_the_next_dispatch() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        "[[step]]\nact = \"worker_reports\"\nrole = \"dev\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
    );
    // 소비형 check가 일어나지 않았다: Orca에는 안 읽음으로 남았다
    std::fs::remove_file(d.sb.orca_dir.join("mail.read")).unwrap();
    let got = steps(
        &mut d,
        "[[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"B-1\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n",
    );
    assert!(
        got[1].output.contains("처리할 메시지가 없다"),
        "{}",
        got[1].output
    );
    let st = state(&d.sb);
    let pending = |c: &&Value| c["landed_at"].is_null();
    assert_eq!(
        st["completions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(pending)
            .count(),
        0,
        "{}",
        st["completions"]
    );
}

/// R4-4: 성공한 배정을 다시 실행해도 같은 워크트리에 worker가 하나 더 뜨지 않는다. 하위 배정도 같다.
#[test]
fn dispatch_rerun_after_success_starts_no_second_worker() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\n\
         expect = { verdict = \"deny\", rule = \"D-10\", escape = \"fullops wait --run run_1\" }\n",
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 1);
    assert_eq!(state(&d.sb)["dispatches"].as_array().map(Vec::len), Some(1));

    let other = SUBDISPATCH.replace("src/b.py", "src/c.py");
    let again = SUBDISPATCH.replace("\"pass\"", "\"deny\", rule = \"D-10\"");
    steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{SUBDISPATCH}{again}{other}"
        ),
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 3);
}

/// R-12: UI 파일을 바꾼 과제는 완료 보고의 `디자인 스킬:` 줄 없이 끝나지 않는다.
#[test]
fn done_wants_the_design_skill_line_for_ui_files() {
    let mut d = Driver::new(&Setup::default());
    let finish = "[[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n\
                  [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\n";
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\npath = \"web/app.css\"\n{}\
             {finish}expect = {{ verdict = \"deny\", rule = \"R-12\", escape = \"디자인 스킬:\" }}\n",
            report("dev")
        ),
    );
    steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"edits_file\"\nwho = \"dev\"\npath = \".fullops/inbox/to_dev.md\"\nold = \"구현과 확인을 마쳤다.\"\n\
             new = \"구현과 확인을 마쳤다.\\n디자인 스킬: impeccable(다듬기)\"\n[[step]]\nact = \"commits\"\nwho = \"dev\"\n\
             {finish}expect = {{ verdict = \"pass\" }}\n"
        ),
    );
}

/// 화면을 크게 바꾼 과제가 전후를 재지 않았으면 알리고 통과한다. 작은 변경과 까닭을 적은 과제에는 조용하다.
#[test]
fn done_tells_a_big_screen_change_to_compare_and_never_blocks() {
    let done = |lines: usize, compare: &str, device: &str| {
        let mut d = Driver::new(&Setup {
            mode: "dev".into(),
            primary_role: Some("dev".into()),
            ..Setup::default()
        });
        steps(
            &mut d,
            "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"new\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"화면\"]\nexpect = { verdict = \"pass\" }\n",
        );
        let (sb, lead) = (&d.sb, d.sb.path("lead"));
        let inbox = lead.join(".fullops/inbox/to_dev.md");
        let report = format!("## 완료 보고\n\n디자인 스킬: 없음(시험)\n{compare}\n");
        sb.write(&inbox, &read(&inbox).replacen("## 완료 보고\n", &report, 1));
        sb.write(&lead.join("web/app.css"), &"a { top: 0 }\n".repeat(lines));
        sb.write(
            &lead.join("DESIGN.md"),
            &format!("| {device} | PC 전용 |\n"),
        );
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-qm", "화면"]);
        let run = sb.cli(&lead, &["done", "--no-checks", "시험"]);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        ["화면 견주기", "쓰는 기기"].map(|word| run.stderr.contains(word))
    };
    let excused = "화면 견주기: 못 잼(Playwright가 없다)";
    assert_eq!(done(30, "", "전체"), [true, false]);
    assert_eq!(done(29, "", "`/admin`"), [false, false]);
    assert_eq!(done(30, excused, "`/admin`"), [false, true]);
    assert_eq!(done(30, excused, "전체"), [false, false]);
}

/// R-13: 할 일을 다 확인하지 않은 과제는 다른 거절과 함께 한 번에 돌아오고, 문구대로 고치면 다음 `done`이 통과한다.
#[test]
fn done_returns_unchecked_items_once_with_the_other_refusals() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    steps(
        &mut d,
        r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "A-1", "--goal", "직접 구현"]
expect = { verdict = "pass" }
[[step]]
act = "file"
path = "src/a.py"
content = "value = 1\n"
"#,
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let inbox = lead.join(".fullops/inbox/to_dev.md");
    let placeholder = "- [ ] 구체적 작업과 수정할 파일\n";
    let todo = "- [x] 끝낸 일\n- [ ] 저장한 값을 다시 읽어\n  화면에 보인다\n- [ ] 둘째\n- [ ] 셋째\n- [ ] 넷째\n- [ ] 다섯째\n- [ ] 여섯째\n\n```\n- [ ] 보기 글\n```\n";
    let fresh = read(&inbox);
    assert!(fresh.contains(placeholder), "{fresh}");
    let asked = fresh
        .replacen(placeholder, &format!("{placeholder}{todo}"), 1)
        .replacen(
            "## 제약·협업·후속\n",
            "## 제약·협업·후속\n\n- [ ] 다른 절의 줄\n",
            1,
        );
    let commit = |text: &str| {
        sb.write(&inbox, text);
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-qm", "인박스"]);
    };
    commit(&asked);

    // lint 기록도 완료 보고도 없다: 셋이 한 번에 나온다
    let refused = sb.cli(&lead, &["done"]);
    assert_eq!(refused.code, Some(2), "{}", said(&refused));
    for want in [
        "FullOps[R-03]",
        "FullOps[R-04]",
        "FullOps[R-13]",
        "항목이 6개",
        "저장한 값을 다시 읽어 화면에 보인다",
        "다섯째 외 1개",
        "`- [x]`",
        "`못 함: <까닭>`",
    ] {
        assert!(refused.stderr.contains(want), "{want}: {}", said(&refused));
    }
    for other in ["끝낸 일", "여섯째", "보기 글", "다른 절", "구체적 작업"] {
        assert!(
            !refused.stderr.contains(other),
            "{other}: {}",
            said(&refused)
        );
    }
    // 사용량 기록에는 규칙 ID만 남는다
    let usage: String = std::fs::read_dir(lead.join(".git/fullops/usage"))
        .unwrap()
        .map(|e| read(&e.unwrap().path()))
        .collect();
    assert!(usage.contains("\"R-03+R-04+R-13\""), "{usage}");
    assert!(!usage.contains("다섯째"), "{usage}");

    // 실패 보고는 그대로 나간다
    let failed = sb.cli(&lead, &["done", "--failed", "막혔다"]);
    assert_eq!(failed.code, Some(0), "{}", said(&failed));
    assert_eq!(read(&inbox), asked);

    // 문구대로 한 번 고치면 통과한다. 양식의 자리표시 줄과 다른 절의 줄은 그대로 둔다
    let mut answered = asked
        .replacen(
            "화면에 보인다\n",
            "화면에 보인다 — 못 함: 화면이 아직 없다\n",
            1,
        )
        .replacen(
            "## 완료 보고\n",
            "## 완료 보고\n\n마쳤다.\n- [ ] 후속 요청\n",
            1,
        );
    for item in ["둘째", "셋째", "넷째", "다섯째", "여섯째"] {
        answered = answered.replacen(&format!("- [ ] {item}"), &format!("- [x] {item}"), 1);
    }
    commit(&answered);
    let passed = sb.cli(&lead, &["done", "--lint"]);
    assert_eq!(passed.code, Some(0), "{}", said(&passed));
    assert!(!inbox.exists());
    // 인박스가 없으면 볼 것이 없다
    let again = sb.cli(&lead, &["done"]);
    assert_eq!(again.code, Some(0), "{}", said(&again));
}

/// R4-5: 읽을 수 없는 인박스를 '없음'으로 보고 R-04·R-06을 건너뛰지 않는다.
#[test]
fn done_refuses_an_inbox_it_cannot_read() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n\
             [[step]]\nact = \"edits_file\"\nwho = \"dev\"\npath = \".fullops/inbox/to_dev.md\"\nold = \"round: 0\"\nnew = \"round: 1차\"\n\
             [[step]]\nact = \"commits\"\nwho = \"dev\"\n\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"deny\", rule = \"R-04\", escape = \"round\" }}\n"
        ),
    );
    let dev = d.sb.path("dev");
    assert!(dev.join(".fullops/inbox/to_dev.md").is_file());
    assert!(!dev.join(".fullops/tasks/A-1/dev.r0.md").exists());
    assert!(state(&d.sb)["dispatches"][0]["reported"].is_null());
    // 실패 보고는 그대로 보낼 수 있다
    steps(
        &mut d,
        "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nfailed = \"인박스를 읽을 수 없다\"\nexpect = { verdict = \"pass\" }\n",
    );

    // 읽지 못한 분류 기록도 '없음'이 아니다: 재분류가 기록을 덮어쓰지 않는다
    let lead = d.sb.path("lead");
    let route = lead.join(".fullops/tasks/A-1/route.json");
    d.sb.write(&route, "{ 쓰다 만");
    let rerouted = d.sb.cli(
        &lead,
        &[
            "route",
            "A-1",
            "--request",
            "다시",
            "--class",
            "direct",
            "--role",
            "dev",
            "--force",
        ],
    );
    assert_ne!(rerouted.code, Some(0), "{}", rerouted.stdout);
    assert_eq!(read(&route), "{ 쓰다 만");
}

/// R4-6·R4-7: `plan add`·`plan set`은 고치지 않는 줄의 줄 끝 표기를 바꾸지 않고, BOM 뒤에서 시작하는 표도 읽는다.
#[test]
fn plan_keeps_line_endings_and_reads_a_table_after_a_bom() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let plan = lead.join(".fullops/PLANS.md");
    let row = "| A-1 | 첫째 | Dev | 대기 | 요청 |\r\n";
    let crlf = format!(
        "# 현재 작업\r\n\r\n| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\r\n|---|---|---|---|---|\r\n{row}\r\n## 위임 범위\r\n\r\n- 묻지 말고 끝까지\r\n"
    );
    std::fs::write(&plan, &crlf).unwrap();
    let ok = |args: &[&str]| {
        let run = sb.cli(&lead, args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
        run.stdout
    };
    ok(&[
        "plan", "add", "B-2", "--role", "dev", "--goal", "둘째", "--source", "요청",
    ]);
    let added = crlf.replace(row, &format!("{row}| B-2 | 둘째 | dev | 대기 | 요청 |\r\n"));
    assert_eq!(read(&plan), added);
    ok(&["plan", "set", "A-1", "보류(사람 확인)"]);
    assert_eq!(
        read(&plan),
        added.replace(row, "| A-1 | 첫째 | Dev | 보류(사람 확인) | 요청 |\r\n")
    );

    let bom =
        "\u{feff}| 과제 | 상태 | 담당 | 원천 |\n|---|---|---|---|\n| C-3 | 대기 | dev | 요청 |\n";
    std::fs::write(&plan, bom).unwrap();
    assert!(ok(&["plan", "list"]).contains("C-3"));
    ok(&[
        "plan", "add", "D-4", "--role", "dev", "--goal", "넷째", "--source", "요청",
    ]);
    assert_eq!(read(&plan), format!("{bom}| D-4 | 대기 | dev | 요청 |\n"));
    assert!(ok(&["plan", "ready"]).contains("C-3"));
}

/// R4-8: `v`는 같은데 이 실행본이 모르는 값이 든 `state.json`은 옮기지 않고 거절한다.
#[test]
fn state_with_an_unknown_value_is_refused_not_quarantined() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let add = |question: &str| {
        sb.cli(
            &lead,
            &[
                "decision",
                "add",
                "--question",
                question,
                "--option",
                "a",
                "--option",
                "b",
            ],
        )
    };
    assert_eq!(add("q0").code, Some(0));
    let dir = lead.join(".git/fullops");
    let path = dir.join("state.json");
    let unknown = read(&path).replacen("\"status\": \"open\"", "\"status\": \"deferred\"", 1);
    assert!(unknown.contains("deferred"));
    std::fs::write(&path, &unknown).unwrap();
    let run = add("q1");
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("새 형식"), "{}", run.stderr);
    assert_eq!(read(&path), unknown);
    let moved = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains("broken"));
    assert!(!moved);
}

/// R6-1: `route --request "<글>"`로 분류한 설계 과제를 인박스 없이 배정하면 설계 역할이 요청 글을 받는다.
#[test]
fn design_dispatch_without_an_inbox_carries_the_request() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    let text = "결제 화면에 재시도 버튼을 넣고 실패 사유를 보여 준다";
    let route = |key: &str| {
        format!(
            "[[step]]\nact = \"runs_fullops\"\nargs = [\"route\", \"{key}\", \"--request\", \"{text}\", \"--class\", \"design\", \"--role\", \"architecture\", \"--agent\", \"claude\", \"--model\", \"m\", \"--effort\", \"medium\"]\nexpect = {{ verdict = \"pass\" }}\n"
        )
    };
    steps(
        &mut d,
        &format!(
            "{}[[step]]\nact = \"lead_dispatches\"\nkey = \"F-9\"\nrole = \"architecture\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n",
            route("F-9")
        ),
    );
    let file = ".fullops/tasks/F-9/request.md";
    let starts = calls(&d.sb, "worker-start");
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    assert!(spec.contains(&format!("Request: {file}")), "{spec}");
    assert_eq!(read(&d.sb.path("architecture").join(file)), text);
    let lead = d.sb.path("lead");
    let recorded: Value =
        serde_json::from_str(&read(&lead.join(".fullops/tasks/F-9/route.json"))).unwrap();
    assert_eq!(recorded["request_file"], file);

    // 비밀값 무늬가 있는 글은 커밋되는 자리에 쓰지 않고 Git 공용 디렉터리에 남긴다
    let secret = "API_KEY=abcd1234 로 결제 호출을 다시 시도한다";
    let run = d.sb.cli(
        &lead,
        &[
            "route",
            "F-7",
            "--request",
            secret,
            "--class",
            "design",
            "--role",
            "architecture",
            "--json",
        ],
    );
    let local = out(&run)["request_file"].as_str().unwrap().to_string();
    assert!(!lead.join(".fullops/tasks/F-7/request.md").exists());
    assert!(local.contains("/.git/fullops/requests/F-7.md"), "{local}");
    assert_eq!(read(Path::new(&local)), secret);

    // 요청 글이 없는 기록(옛 실행본이 쓴 것)으로는 인박스 없는 설계 배정을 하지 않는다
    steps(&mut d, &route("F-8"));
    let path = lead.join(".fullops/tasks/F-8/route.json");
    let mut old: Value = serde_json::from_str(&read(&path)).unwrap();
    old["request_file"] = Value::Null;
    std::fs::write(&path, old.to_string()).unwrap();
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"F-8\"\nrole = \"architecture\"\nbare = true\n\
         expect = { verdict = \"deny\", rule = \"D-02\", escape = \"fullops route F-8 --force --request\" }\n",
    );
}

/// R6-2: 설계 완료를 병합하면 설계 역할이 쓴 구현 지시서의 배정이 안내되고, 배정할 때까지 lead의 Stop이 한 번 막는다.
#[test]
fn design_merge_leads_to_dispatching_the_written_inbox() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    let got = steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"F-1\"\nrole = \"architecture\"\nclass = \"design\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"architecture\"\nbare = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"session_starts\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"preamble_arrives\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"writes_file\"\nwho = \"architecture\"\npath = \".fullops/docs/design-docs/f-1.md\"\ncontent = \"---\\nstatus: draft\\n---\\n# F-1 설계\\n\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"task\", \"new\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"F-1 구현\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"commits\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"lint\"]\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"done\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"orca_sends\"\n\
         [[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_merges\"\nkey = \"F-1\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"stops\"\nexpect = { verdict = \"block\", rule = \"X-07\" }\n",
    );
    let next = "`fullops dispatch F-1 --role dev";
    let (merged, stopped) = (&got[got.len() - 2], &got[got.len() - 1]);
    assert!(merged.output.contains(next), "{}", merged.output);
    assert!(stopped.output.contains(next), "{}", stopped.output);
    let lead = d.sb.path("lead");
    let status = d.sb.cli(&lead, &["status"]);
    assert!(status.stdout.contains(next), "{}", status.stdout);

    // C2-3: X-07의 탈출구대로 PLANS.md에서 미루면 더 묻지 않고, 되돌리면 다시 안내한다
    let cli = |args: &[&str]| {
        let run = d.sb.cli(&lead, args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
        run.stdout
    };
    cli(&[
        "plan",
        "add",
        "F-1",
        "--role",
        "dev",
        "--goal",
        "F-1 구현",
        "--source",
        "설계",
    ]);
    cli(&["plan", "set", "F-1", "보류(사람 확인)"]);
    assert!(!cli(&["status"]).contains("이어서 할 일"));
    cli(&["plan", "set", "F-1", "대기"]);
    assert!(cli(&["status"]).contains(next));

    // 안내대로 배정하면 더 묻지 않는다
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"dev\"\nbare = true\nagent = \"claude\"\nmodel = \"m\"\neffort = \"medium\"\nexpect = { verdict = \"pass\" }\n",
    );
    let status = d.sb.cli(&lead, &["status"]);
    assert!(!status.stdout.contains("이어서 할 일"), "{}", status.stdout);
    assert!(d.sb.path("dev").join(".fullops/inbox/to_dev.md").is_file());
}

/// (F6): 인박스 없이 받은 설계 과제(설계 문서만 만든 과제, 질문 전달 과제)를 같은 lead 세션에서 병합까지 하면
/// 배정 기록이 보관으로 옮겨져도 X-04가 '분류만 하고 배정하지 않은 과제'로 막지 않는다.
#[test]
fn merged_design_task_without_an_inbox_does_not_trip_x04() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    steps(
        &mut d,
        "[[step]]\nact = \"session_starts\"\n\
         [[step]]\nact = \"lead_routes\"\nkey = \"F-1-Q1\"\nrole = \"architecture\"\nclass = \"design\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1-Q1\"\nrole = \"architecture\"\nbare = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"session_starts\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"preamble_arrives\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"writes_file\"\nwho = \"architecture\"\npath = \".fullops/docs/design-docs/f-1-q1.md\"\ncontent = \"---\\nstatus: draft\\n---\\n# 답\\n\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"commits\"\nwho = \"architecture\"\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"lint\"]\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"done\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"orca_sends\"\n\
         [[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_merges\"\nkey = \"F-1-Q1\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"stops\"\nexpect = { verdict = \"pass\" }\n",
    );
    // 병합 뒤 새 lead 세션에서 다시 분류만 하고 배정하지 않은 키는 보관 기록으로 면제되지 않는다(시각은 초 단위)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    steps(
        &mut d,
        "[[step]]\nact = \"session_starts\"\nsession = \"lead-2\"\n\
         [[step]]\nact = \"runs_fullops\"\nargs = [\"route\", \"F-1-Q1\", \"--force\", \"--request\", \"바뀐 요청\", \"--class\", \"design\", \"--role\", \"architecture\", \"--reason\", \"요청 바뀜\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"stops\"\nexpect = { verdict = \"block\", rule = \"X-04\" }\n",
    );
}

/// R6-6: lead의 `status`는 worker가 만든 하위 Run을 이어받을 Run으로 보여 주지 않고, `wait --run`으로도 가로채지 못한다.
#[test]
fn lead_does_not_take_over_a_workers_sub_run() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{SUBDISPATCH}"
        ),
    );
    let lead = d.sb.path("lead");
    let status = d.sb.cli(&lead, &["status"]);
    assert!(
        status.stdout.contains("열린 Run: run_1 (") && !status.stdout.contains("run_2"),
        "{}",
        status.stdout
    );
    let before = state(&d.sb)["runs"].clone();
    let taken = d.sb.cli(&lead, &["wait", "--run", "run_2", "--no-wait"]);
    assert_eq!(taken.code, Some(2), "{}{}", taken.stdout, taken.stderr);
    assert!(taken.stderr.contains("FullOps[wait]"), "{}", taken.stderr);
    assert_eq!(state(&d.sb)["runs"], before);
    assert!(calls(&d.sb, "run-use").is_empty());
}

/// R6-7: 실패 보고는 처리 표시 뒤에도 다시 배정하거나 미룰 때까지 안내되고, 그 과제를 선행으로 둔 행은 준비되지 않는다.
#[test]
fn failed_report_is_followed_up_until_redispatched_or_put_off() {
    let mut d = Driver::new(&roles(&[("art", "worker"), ("dev", "worker")]));
    let got = steps(
        &mut d,
        "[[step]]\nact = \"lead_plans\"\nkey = \"B-1\"\nrole = \"art\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_plans\"\nkey = \"C-1\"\nrole = \"dev\"\nafter = \"B-1\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"B-1\"\nrole = \"art\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"session_starts\"\nwho = \"art\"\n\
         [[step]]\nact = \"preamble_arrives\"\nwho = \"art\"\n\
         [[step]]\nact = \"runs_fullops\"\nwho = \"art\"\nargs = [\"done\", \"--failed\", \"빌드 도구가 없다\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] B-1 | 사유: 빌드 도구가 없다\"\n\
         [[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_waits\"\nack = [\"msg_f\"]\nno_wait = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"stops\"\nexpect = { verdict = \"block\", rule = \"X-07\" }\n",
    );
    let next = "`fullops dispatch B-1 --role art`";
    let (waited, stopped) = (&got[got.len() - 3], &got[got.len() - 1]);
    assert!(waited.output.contains(next), "{}", waited.output);
    assert!(
        stopped.output.contains(next) && stopped.output.contains("보류"),
        "{}",
        stopped.output
    );
    let lead = d.sb.path("lead");
    let cli = |args: &[&str]| {
        let run = d.sb.cli(&lead, args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
        run.stdout
    };
    // 선행 과제가 실패했으면 뒤 과제는 준비된 행이 아니다
    assert!(!cli(&["plan", "ready"]).contains("C-1"));
    assert!(cli(&["status"]).contains(next));
    // 미루면 더 묻지 않는다
    cli(&["plan", "set", "B-1", "보류(도구 설치 대기)"]);
    assert!(!cli(&["status"]).contains("이어서 할 일"));
    cli(&["plan", "set", "B-1", "대기"]);
    assert!(cli(&["status"]).contains(next));
    // 다시 배정해도 더 묻지 않는다
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"B-1\"\nrole = \"art\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );
    let status = d.sb.cli(&lead, &["status"]);
    assert!(!status.stdout.contains("이어서 할 일"), "{}", status.stdout);
}

// ── 검증(C2)에서 찾은 결함의 회귀 시험 ─────────────────────────────

/// Orca가 그 배정의 한도 escalation을 보내고 lead가 받는다.
fn escalate(dispatch: &str) -> String {
    format!(
        "[[step]]\nact = \"orca_sends\"\ntype = \"escalation\"\ndispatch = \"{dispatch}\"\nsubject = \"[fullops:limit] 사용 한도\"\n\
         [[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = {{ verdict = \"pass\" }}\n"
    )
}

/// C2-1: `done`을 마치고 `worker_done`만 못 보낸 채 한도로 멈춘 차수는 한도 재배정이 D-02로 막히지 않고,
/// 새 worker의 `done` 다시 실행이 R-06을 건너뛰어 보고를 끝낸다. 보고를 받은 차수의 재배정은 여전히 D-02다.
#[test]
fn limit_redispatch_after_an_unsent_done_finishes_the_report() {
    unsent_done(false);
    unsent_done(true);
}

/// `advance`: 그 사이 기본 브랜치가 앞서 가 재배정의 동기화가 병합 커밋을 만든다.
fn unsent_done(advance: bool) {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n{}",
            report("dev"),
            escalate("ctx_1")
        ),
    );
    let dev = d.sb.path("dev");
    let logs = ".fullops/tasks";
    let record = read(&dev.join(logs).join("A-1/dev.r0.md"));
    let reported = head(&d.sb, "dev");
    if advance {
        steps(
            &mut d,
            "[[step]]\nact = \"file\"\npath = \"docs/later.md\"\ncontent = \"나중 문서\\n\"\n[[step]]\nact = \"commits\"\nmessage = \"문서\"\n",
        );
    }
    // 끝난 차수지만 보고가 오지 않았다: task reopen은 H-03으로 막히므로 탈출구는 재배정이다
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"수정\"]\nexpect = { verdict = \"deny\", rule = \"H-03\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nreason = \"limit\"\nexpect = { verdict = \"pass\" }\n",
    );
    // spec의 Handover는 그 차수의 완료 기록을 가리킨다
    let starts = calls(&d.sb, "worker-start");
    assert_eq!(starts.len(), 2);
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    let handover = spec.split("Handover: ").nth(1).unwrap();
    let handover = handover.split(';').next().unwrap();
    assert!(handover.ends_with("tasks/A-1/dev.r0.md"), "{spec}");
    assert!(Path::new(handover).is_file(), "{handover}");

    // 새 worker가 done을 다시 실행한다: 완료 기록은 다시 만들지 않고 새 배정에 reported를 쓴다.
    // 받아 온 기본 브랜치가 있으면 그것까지 덮는 lint를 먼저 요구한다(R-03)
    let lint = "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = { verdict = \"deny\", rule = \"R-03\" }\n\
                [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n";
    let finished = steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"session_starts\"\nwho = \"dev\"\n[[step]]\nact = \"preamble_arrives\"\nwho = \"dev\"\n{}\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n",
            if advance { lint } else { "" }
        ),
    );
    let body = &finished.last().unwrap().output;
    assert!(body.contains("[완료] A-1"), "{body}");
    assert_eq!(read(&dev.join(logs).join("A-1/dev.r0.md")), record);
    let subjects =
        d.sb.git_ok(&dev, &["log", "--format=%s", &format!("{reported}..HEAD")]);
    assert!(!subjects.contains("완료 기록"), "{subjects}");
    let st = state(&d.sb);
    assert!(st["dispatches"][1]["reported"]["sha"].is_string(), "{st}");

    // 보고를 받으면 그 차수는 끝났다: 같은 인박스로 다시 배정하면 D-02이고, 보고는 병합된다
    steps(
        &mut d,
        "[[step]]\nact = \"orca_sends\"\nid = \"msg_r0\"\n[[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\n\
         expect = { verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }\n\
         [[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 2);
    assert_eq!(
        read(&d.sb.path("lead").join(logs).join("A-1/dev.r0.md")),
        record
    );
}

/// C2-2: 한도로 다시 배정된 worker는 전임자의 하위 Run을 이어받아(소유자가 바뀐다) 하위 worker의 보고를 받고,
/// 그 보고를 처리할 때까지 Stop(X-05)과 `done`(R-11)이 그 Run을 본다. lead는 여전히 가져가지 못한다.
#[test]
fn redispatched_worker_inherits_the_predecessors_sub_run() {
    let mut d = Driver::new(&Setup::default());
    // 새 worker는 새 터미널의 새 세션(w2)이다
    let w2 = |step: &str| {
        format!("[[step]]\nact = \"runs_fullops\"\nwho = \"dev\"\nsession = \"w2\"\n{step}")
    };
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{SUBDISPATCH}{}\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nreason = \"limit\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nrun = \"run_2\"\ndispatch = \"ctx_2\"\nid = \"msg_sub\"\nbody = \"src/b.py를 마쳤다\"\n\
             [[step]]\nact = \"session_starts\"\nwho = \"dev\"\nsession = \"w2\"\n[[step]]\nact = \"preamble_arrives\"\nwho = \"dev\"\nsession = \"w2\"\n",
            escalate("ctx_1")
        ),
    );
    let lead = d.sb.path("lead");
    let st = state(&d.sb);
    let heir = st["dispatches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["reason"] == "limit")
        .unwrap()["id"]
        .clone();
    let owner = |sb: &Sandbox| {
        let st = state(sb);
        let run = st["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "run_2")
            .cloned();
        run.map(|r| r["owner"].clone()).unwrap_or_default()
    };
    // 새 worker의 Stop은 전임자의 하위 Run을 본다
    let stopped = steps(
        &mut d,
        "[[step]]\nact = \"stops\"\nwho = \"dev\"\nsession = \"w2\"\nexpect = { verdict = \"block\", rule = \"X-05\", escape = \"fullops wait --run run_2\" }\n",
    );
    assert!(stopped[0].output.contains("run_2"), "{}", stopped[0].output);
    // lead는 가져가지 못한다
    let taken = d.sb.cli(&lead, &["wait", "--run", "run_2", "--no-wait"]);
    assert_eq!(taken.code, Some(2), "{}{}", taken.stdout, taken.stderr);
    assert_eq!(owner(&d.sb), "dispatch:ctx_1");

    // 새 worker는 `--run` 없이도 그 Run을 이어받아 하위 worker의 보고를 받는다
    let got = steps(
        &mut d,
        &w2("args = [\"wait\", \"--no-wait\"]\nexpect = { verdict = \"pass\" }\n"),
    );
    assert!(got[0].output.contains("msg_sub"), "{}", got[0].output);
    assert_eq!(owner(&d.sb), format!("dispatch:{}", heir.as_str().unwrap()));
    let st = state(&d.sb);
    let sub = st["dispatches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "ctx_2")
        .unwrap();
    assert_eq!(sub["settled"]["how"], "done", "{sub}");
    let taken = d.sb.cli(&lead, &["wait", "--run", "run_2", "--no-wait"]);
    assert_eq!(taken.code, Some(2), "{}{}", taken.stdout, taken.stderr);
    assert!(taken.stderr.contains("FullOps[wait]"), "{}", taken.stderr);
    let status = d.sb.cli(&lead, &["status"]);
    assert!(!status.stdout.contains("run_2"), "{}", status.stdout);

    // 하위 보고를 처리 표시할 때까지 done은 R-11, 표시한 뒤에는 보고를 끝낸다
    steps(
        &mut d,
        &format!(
            "{}{}{}{}{}",
            report("dev"),
            w2("args = [\"lint\"]\nexpect = { verdict = \"pass\" }\n"),
            w2(
                "args = [\"done\"]\nexpect = { verdict = \"deny\", rule = \"R-11\", escape = \"fullops wait --run run_2\" }\n"
            ),
            w2(
                "args = [\"wait\", \"--run\", \"run_2\", \"--ack\", \"msg_sub\", \"--no-wait\"]\nexpect = { verdict = \"pass\" }\n"
            ),
            w2("args = [\"done\"]\nexpect = { verdict = \"pass\" }\n"),
        ),
    );
    assert!(
        state(&d.sb)["dispatches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == heir && x["reported"].is_object())
    );
}

// ── 검증(C3)에서 찾은 결함의 회귀 시험 ─────────────────────────────

/// 설계 역할이 dev 지시서를 써서 병합되고 lead가 그 지시서를 dev에 배정하기까지.
const DESIGNED: &str = "[[step]]\nact = \"lead_routes\"\nkey = \"F-1\"\nrole = \"architecture\"\nclass = \"design\"\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"architecture\"\nbare = true\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"session_starts\"\nwho = \"architecture\"\n\
     [[step]]\nact = \"preamble_arrives\"\nwho = \"architecture\"\n\
     [[step]]\nact = \"writes_file\"\nwho = \"architecture\"\npath = \".fullops/docs/design-docs/f-1.md\"\ncontent = \"---\\nstatus: draft\\n---\\n# F-1 설계\\n\"\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"task\", \"new\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"F-1 구현\"]\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"commits\"\nwho = \"architecture\"\n\
     [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"lint\"]\n\
     [[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nargs = [\"done\"]\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"orca_sends\"\n\
     [[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"lead_merges\"\nkey = \"F-1\"\nexpect = { verdict = \"pass\" }\n\
     [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"dev\"\nbare = true\nagent = \"claude\"\nmodel = \"m\"\neffort = \"medium\"\nexpect = { verdict = \"pass\" }\n";

/// C3-1: 설계 과제의 구현이 리뷰 reject를 받으면 안내된 수정 배정이 그대로 통한다.
/// 설계 → 구현 → reject → lead의 reopen → fix 배정 → 수정 → 새 SHA 리뷰 → 병합.
/// 설계 역할은 코드를 고치지 않으므로 설계 역할 배정의 spec에는 반려된 SHA가 실리지 않는다.
#[test]
fn design_task_reject_reopens_and_the_fix_round_merges() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    steps(
        &mut d,
        &format!("{DESIGNED}{}", round_of("F-1", 400, "msg_r0")),
    );
    let lead = d.sb.path("lead");
    let old = head(&d.sb, "dev");
    let cli = |d: &Driver, args: &[&str]| d.sb.cli(&lead, args);
    let snapshot = cli(&d, &["review", "snapshot", "F-1"]);
    assert_eq!(
        snapshot.code,
        Some(0),
        "{}{}",
        snapshot.stdout,
        snapshot.stderr
    );
    review_of(&d.sb, "F-1", &old, "reject");

    // 안내는 구현 역할을 가리키는 수정 배정이다
    let fix = "`fullops dispatch F-1 --role dev --purpose fix`";
    let checked = cli(&d, &["review", "check", "F-1", "--sha", &old]);
    assert_eq!(
        checked.code,
        Some(0),
        "{}{}",
        checked.stdout,
        checked.stderr
    );
    assert!(
        checked
            .stdout
            .contains("fullops task reopen --role dev --key F-1")
            && checked.stdout.contains(fix),
        "{}",
        checked.stdout
    );
    let merge = cli(&d, &["merge", "F-1"]);
    assert!(
        merge.stderr.contains("FullOps[M-04]") && merge.stderr.contains("--purpose fix"),
        "{}",
        merge.stderr
    );

    let planned = cli(
        &d,
        &["dispatch", "F-1", "--role", "architecture", "--dry-run"],
    );
    assert!(
        !planned.stdout.contains(&old) && !planned.stdout.contains("Rejected"),
        "{}{}",
        planned.stdout,
        planned.stderr
    );

    // 안내대로: lead가 다음 차수를 열고 수정을 배정한다
    let reopened = steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"리뷰 지적 수정\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );
    assert!(reopened[0].output.contains(fix), "{}", reopened[0].output);
    steps(&mut d, &round_of("F-1", 401, "msg_r1"));
    let new = head(&d.sb, "dev");
    d.sb.orca_rule(json!({ "when": ["terminal", "list"], "stdout": orca_shapes::terminals(&[]) }));
    for args in [
        vec![
            "review",
            "cleanup",
            "F-1",
            "--sha",
            old.as_str(),
            "--finished",
        ],
        vec!["review", "snapshot", "F-1", "--sha", new.as_str()],
    ] {
        let run = cli(&d, &args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
    }
    review_of(&d.sb, "F-1", &new, "accept");
    let checked = cli(&d, &["review", "check", "F-1", "--sha", &new]);
    assert_eq!(
        checked.code,
        Some(0),
        "{}{}",
        checked.stdout,
        checked.stderr
    );
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"merge\", \"F-1\", \"--completion\", \"msg_r1\"]\nexpect = { verdict = \"pass\" }\n",
    );
    let logs = lead.join(".fullops/tasks");
    assert!(read(&logs.join("F-1/dev.r1.md")).contains("리뷰 지적 수정"));
    let status = cli(&d, &["status"]);
    assert!(!status.stdout.contains("이어서 할 일"), "{}", status.stdout);

    // C3 3-4: 모두 병합된 설계 과제의 재작업 요청(RT-02)은 lead의 수정 차수를 안내하고,
    // 요청이 바뀐 경우에만 요청 글을 남기는 `route --force` → 설계 역할 배정을 덧붙인다. 그 길도 통한다
    let rework = cli(
        &d,
        &[
            "route",
            "F-1-FIX",
            "--request",
            "F-1의 경계 버그를 고친다",
            "--class",
            "design",
            "--role",
            "architecture",
        ],
    );
    assert_eq!(rework.code, Some(2), "{}{}", rework.stdout, rework.stderr);
    assert!(
        rework.stderr.contains("FullOps[RT-02]")
            && rework.stderr.contains("`fullops task reopen --role")
            && rework
                .stderr
                .contains("`fullops route F-1 --force --request \"<바뀐 요청>\" --class design --role architecture`")
            && rework
                .stderr
                .contains("`fullops dispatch F-1 --role architecture`"),
        "{}",
        rework.stderr
    );
    let routed = cli(
        &d,
        &[
            "route",
            "F-1",
            "--force",
            "--request",
            "F-1의 경계 버그를 고친다",
            "--class",
            "design",
            "--role",
            "architecture",
        ],
    );
    assert_eq!(routed.code, Some(0), "{}{}", routed.stdout, routed.stderr);
    let planned = cli(
        &d,
        &["dispatch", "F-1", "--role", "architecture", "--dry-run"],
    );
    assert_eq!(
        planned.code,
        Some(0),
        "{}{}",
        planned.stdout,
        planned.stderr
    );
    assert!(
        planned
            .stdout
            .contains("Request: .fullops/tasks/F-1/request.md")
            && !planned.stdout.contains("Rejected SHA"),
        "{}",
        planned.stdout
    );
    assert!(
        read(&lead.join(".fullops/tasks/F-1/request.md")).contains("경계 버그"),
        "{}",
        planned.stdout
    );
}

/// C3-2: `worker_done` 뒤에 온 한도 escalation은 끝난 차수를 되살리지 않는다. 재배정은 D-02로 막히고 worker는 하나다.
#[test]
fn limit_escalation_after_worker_done_keeps_the_round_finished() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_r0\"\n{}\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nreason = \"limit\"\n\
             expect = {{ verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }}\n",
            report("dev"),
            escalate("ctx_1")
        ),
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 1);
    let st = state(&d.sb);
    let first = &st["dispatches"][0];
    assert_eq!(first["settled"]["how"], "done", "{first}");
    assert_eq!(first["limit_escalated"], true, "{first}");
    // 보고 하나가 그대로 병합된다
    steps(
        &mut d,
        "[[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
    );
}

/// C3-3: 같은 키·역할의 build가 끝나지 않았으면 fix 배정도 D-10이다(같은 워크트리에 worker 둘).
/// 수정 차수가 실패하면 안내는 reopen 출력과 같은 수정 배정 명령이다.
#[test]
fn build_and_fix_of_the_same_task_are_one_assignment() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\n\
             expect = {{ verdict = \"deny\", rule = \"D-10\" }}\n{}\
             [[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"A-1\", \"--goal\", \"수정\"]\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nexpect = {{ verdict = \"deny\", rule = \"D-10\" }}\n\
             [[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nfailed = \"도구가 없다\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] A-1 | 사유: 도구가 없다\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n",
            round(3, "msg_r0")
        ),
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 2);
    let status = d.sb.cli(&d.sb.path("lead"), &["status"]);
    assert!(
        status
            .stdout
            .contains("`fullops dispatch A-1 --role dev --purpose fix`"),
        "{}",
        status.stdout
    );
}

// ── 검증(C3 2바퀴)에서 찾은 결함의 회귀 시험 ─────────────────────────────

/// 설계 과제의 구현(dev)이 reject를 받은 데까지.
fn designed_and_rejected(d: &mut Driver) -> String {
    steps(d, &format!("{DESIGNED}{}", round_of("F-1", 400, "msg_r0")));
    let lead = d.sb.path("lead");
    let old = head(&d.sb, "dev");
    let snapshot = d.sb.cli(&lead, &["review", "snapshot", "F-1"]);
    assert_eq!(
        snapshot.code,
        Some(0),
        "{}{}",
        snapshot.stdout,
        snapshot.stderr
    );
    review_of(&d.sb, "F-1", &old, "reject");
    old
}

/// C3-4·C3-7: 설계 과제의 수정 배정 안내(M-04, RT-02)는 반려된 보고를 쓴 역할(dev)을 적는다. 설계 역할도 `<역할>`도 아니다.
#[test]
fn design_task_fix_guidance_names_the_reported_role() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    designed_and_rejected(&mut d);
    let lead = d.sb.path("lead");
    let fix = [
        "`fullops task reopen --role dev --key F-1",
        "`fullops dispatch F-1 --role dev --purpose fix`",
    ];
    let merge = d.sb.cli(&lead, &["merge", "F-1"]);
    assert!(
        merge.stderr.contains("FullOps[M-04]")
            && fix.iter().all(|f| merge.stderr.contains(f))
            && !merge.stderr.contains("<역할>"),
        "{}",
        merge.stderr
    );
    let rework = d.sb.cli(
        &lead,
        &[
            "route",
            "F-1-FIX",
            "--request",
            "리뷰 지적 수정",
            "--class",
            "design",
            "--role",
            "architecture",
        ],
    );
    assert_eq!(rework.code, Some(2), "{}{}", rework.stdout, rework.stderr);
    assert!(
        rework.stderr.contains("FullOps[RT-02]")
            && fix.iter().all(|f| rework.stderr.contains(f))
            && !rework.stderr.contains("reopen --role architecture"),
        "{}",
        rework.stderr
    );
}

/// C3-6: 다음 차수가 열린 설계 과제에서 Stop → merge(M-04) → reopen의 안내가 열린 dev 차수의 배정으로 이어진다.
/// (b) 설계 역할이 다음 차수를 써 병합된 경우, (a) lead가 연 수정 차수가 실패한 경우.
#[test]
fn open_round_of_a_design_task_leads_to_dispatching_it() {
    let reopen_then_dispatch = |d: &mut Driver| {
        let lead = d.sb.path("lead");
        let merge = d.sb.cli(&lead, &["merge", "F-1"]);
        assert!(
            merge.stderr.contains("FullOps[M-04]")
                && merge.stderr.contains("task reopen --role dev --key F-1"),
            "{}",
            merge.stderr
        );
        let reopen = d.sb.cli(
            &lead,
            &[
                "task",
                "reopen",
                "--role",
                "dev",
                "--key",
                "F-1",
                "--goal",
                "리뷰 지적 수정",
            ],
        );
        assert_eq!(reopen.code, Some(2), "{}{}", reopen.stdout, reopen.stderr);
        assert!(
            reopen.stderr.contains("FullOps[H-03]")
                && reopen
                    .stderr
                    .contains("`fullops dispatch F-1 --role dev --purpose fix`")
                && !reopen.stderr.contains("FullOps[H-02]")
                && !reopen.stderr.contains("--role architecture"),
            "{}",
            reopen.stderr
        );
        steps(
            d,
            "[[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
        );
    };

    // (b) 설계 역할이 다음 차수의 지시서를 쓰고 병합됐다
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    designed_and_rejected(&mut d);
    let a2 = |step: &str| {
        format!(
            "[[step]]\nact = \"runs_fullops\"\nwho = \"architecture\"\nsession = \"a2\"\n{step}"
        )
    };
    steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"architecture\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"session_starts\"\nwho = \"architecture\"\nsession = \"a2\"\n\
             [[step]]\nact = \"preamble_arrives\"\nwho = \"architecture\"\nsession = \"a2\"\n{}\
             [[step]]\nact = \"commits\"\nwho = \"architecture\"\n{}{}\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_a1\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"runs_fullops\"\nargs = [\"merge\", \"F-1\", \"--completion\", \"msg_a1\"]\nexpect = {{ verdict = \"pass\" }}\n",
            a2(
                "args = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"리뷰 지적 수정\"]\nexpect = { verdict = \"pass\" }\n"
            ),
            a2("args = [\"lint\"]\n"),
            a2("args = [\"done\"]\nexpect = { verdict = \"pass\" }\n"),
        ),
    );
    reopen_then_dispatch(&mut d);

    // (a) lead가 연 수정 차수가 실패했다
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    designed_and_rejected(&mut d);
    steps(
        &mut d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"리뷰 지적 수정\"]\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"F-1\"\n\
         [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nfailed = \"도구가 없다\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] F-1 | 사유: 도구가 없다\"\n\
         [[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n",
    );
    reopen_then_dispatch(&mut d);
}

/// C3-5: 설계 역할이 쓴 N차 지시서는 앞 차수의 보고 수로 배정 여부를 정하지 않는다.
/// 앞 차수가 보관됐거나(A) 같은 차수의 보고가 둘이어도(B) 배정 안내가 나온다. 역할 브랜치에 그 차수의 완료 기록이 있으면 끝난 차수다.
#[test]
fn design_written_round_is_listed_after_archive_and_duplicate_reports() {
    use fullops_core::model::{
        Inbox, Parallel, Plan, RoleId, RoleKind, RouteClass, Sha, State, TaskKey, TestLevel,
    };
    let inbox = Inbox {
        key: TaskKey::new("F-1").unwrap(),
        role: RoleId::new("dev").unwrap(),
        goal: "g".into(),
        base: Sha::new("a".repeat(40)).unwrap(),
        route: RouteClass::Design,
        from: "architecture".into(),
        round: 2,
        budget: 2,
        test_level: TestLevel::Lite,
        parallel: Parallel::On,
    };
    let dispatch = |id: &str, at: i64| {
        json!({"id": id, "request": "r", "task_id": "t", "run": "run_1", "key": "F-1", "role": "dev", "purpose": "build",
            "tuple": {"agent": "claude", "model": "m", "effort": "medium"}, "terminal": null, "worktree": "w",
            "session_mode": "fresh", "reason": null, "started_at": at, "bound_session": null, "sub_of": null,
            "brief": null, "reported": null,
            "settled": {"how": "done", "outcome": "succeeded", "message": null, "at": at + 1}})
    };
    let report = |id: &str, at: i64| {
        json!({"id": id, "dispatch": null, "key": "F-1", "role": "dev", "branch": null, "sha": null,
            "sha_source": null, "outcome": "succeeded", "received_at": at, "hold": null,
            "released_hold": null, "landed_at": null, "drift": null})
    };
    let listed = |dispatches: Value, completions: Value, finished: bool| {
        let state: State = serde_json::from_value(
            json!({"v": 1, "dispatches": dispatches, "completions": completions}),
        )
        .unwrap();
        let boxes = [(inbox.clone(), RoleKind::Worker, finished)];
        let out = fullops_core::flow::leftover(&state, &Plan::default(), &boxes);
        out.iter().any(|line| line.contains("--role dev"))
    };
    // A: 0차는 병합·보관됐다. 1차의 배정(30)과 보고(40)만 남았다
    assert!(listed(
        json!([dispatch("ctx_2", 30)]),
        json!([report("msg_r1", 40)]),
        false
    ));
    // B: 0차의 보고가 둘(20, 21), 1차의 배정(50)과 보고(60)
    let two = json!([
        dispatch("ctx_1", 10),
        dispatch("ctx_2", 15),
        dispatch("ctx_3", 50)
    ]);
    let reports = json!([
        report("msg_a", 20),
        report("msg_b", 21),
        report("msg_r1", 60)
    ]);
    assert!(listed(two.clone(), reports.clone(), false));
    // 2차를 배정했으면 나오지 않고, 그 차수가 역할 브랜치에서 끝났어도 나오지 않는다
    let mut assigned = two.as_array().unwrap().clone();
    assigned.push(dispatch("ctx_4", 70));
    assert!(!listed(Value::Array(assigned), reports.clone(), false));
    assert!(!listed(two, reports, true));
}

// ── 검증(C3 3바퀴)에서 찾은 결함의 회귀 시험 ─────────────────────────────

/// C3 3-1: `done`이 완료 기록을 커밋한 뒤(R-06) push가 실패해(R-07) 실패 보고를 보낸 차수.
/// status와 H-03이 가리키는 재배정이 D-02로 막히지 않고 그 완료 기록을 지시서로 다시 보내며, worker의 `done` 다시 실행이 보고를 끝낸다.
#[test]
fn failed_report_after_done_redispatches_the_record() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] A-1 | 사유: 푸시 실패\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev")
        ),
    );
    let lead = d.sb.path("lead");
    let logs = ".fullops/tasks";
    let record = read(&d.sb.path("dev").join(logs).join("A-1/dev.r0.md"));
    let next = "`fullops dispatch A-1 --role dev`";
    let status = d.sb.cli(&lead, &["status"]);
    assert!(status.stdout.contains(next), "{}", status.stdout);
    let reopen = d.sb.cli(
        &lead,
        &[
            "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정",
        ],
    );
    assert_eq!(reopen.code, Some(2), "{}{}", reopen.stdout, reopen.stderr);
    assert!(
        reopen.stderr.contains("FullOps[H-03]") && reopen.stderr.contains(next),
        "{}",
        reopen.stderr
    );
    // 안내대로 다시 배정하면 그 차수의 완료 기록이 지시서로 간다
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );
    let starts = calls(&d.sb, "worker-start");
    assert_eq!(starts.len(), 2);
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    let handover = spec.split("Handover: ").nth(1).unwrap();
    let handover = handover.split(';').next().unwrap();
    assert!(handover.ends_with("tasks/A-1/dev.r0.md"), "{spec}");
    // 새 worker의 done 다시 실행이 보고를 끝내고, 그 보고가 병합된다. 보고를 받은 차수의 재배정은 다시 D-02다
    steps(
        &mut d,
        "[[step]]\nact = \"session_starts\"\nwho = \"dev\"\n[[step]]\nact = \"preamble_arrives\"\nwho = \"dev\"\n\
         [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"orca_sends\"\nid = \"msg_r0\"\n[[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n\
         [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\n\
         expect = { verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }\n\
         [[step]]\nact = \"lead_merges\"\nkey = \"A-1\"\nexpect = { verdict = \"pass\" }\n",
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 2);
    assert_eq!(read(&lead.join(logs).join("A-1/dev.r0.md")), record);
}

/// C3 3-3·C4-1: 설계 역할이 다음 차수의 지시서를 보낸 보고(msg_a1)가 병합 전이면 RT-02는 그 보고의 병합을 먼저 안내하고
/// 수정 배정은 반려된 보고를 쓴 dev를 적는다. 그 전에 lead가 reopen하면 H-03으로 거절되고 0차 완료 기록은 그대로다.
/// 안내대로 병합하면 설계 역할이 쓴 1차 지시서가 남고 그 차수가 dev에 배정된다.
#[test]
fn rework_waits_for_the_design_roles_pending_brief() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    designed_and_rejected(&mut d);
    let record = read(&d.sb.path("dev").join(".fullops/tasks/F-1/dev.r0.md"));
    let a2 = |step: &str| {
        format!(
            "[[step]]
act = \"runs_fullops\"
who = \"architecture\"
session = \"a2\"
{step}"
        )
    };
    steps(
        &mut d,
        &format!(
            "[[step]]
act = \"lead_dispatches\"
key = \"F-1\"
role = \"architecture\"
bare = true
expect = {{ verdict = \"pass\" }}
             [[step]]
act = \"session_starts\"
who = \"architecture\"
session = \"a2\"
             [[step]]
act = \"preamble_arrives\"
who = \"architecture\"
session = \"a2\"
{}",
            a2(
                "args = [\"task\", \"reopen\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"설계 변경 반영\"]
expect = { verdict = \"pass\" }
"
            ),
        ),
    );
    // 설계 역할이 1차 지시서 본문을 채운다
    let brief = d.sb.path("architecture").join(".fullops/inbox/to_dev.md");
    let text = format!(
        "{}
- [ ] 설계가 새로 정한 경계 규칙
",
        read(&brief)
    );
    d.sb.write(&brief, &text);
    steps(
        &mut d,
        &format!(
            "[[step]]
act = \"commits\"
who = \"architecture\"
{}{}             [[step]]
act = \"orca_sends\"
id = \"msg_a1\"
             [[step]]
act = \"lead_waits\"
expect = {{ verdict = \"pass\" }}
",
            a2("args = [\"lint\"]
"),
            a2("args = [\"done\"]
expect = { verdict = \"pass\" }
"),
        ),
    );
    let lead = d.sb.path("lead");
    let rework = d.sb.cli(
        &lead,
        &[
            "route",
            "F-1-FIX",
            "--request",
            "리뷰 지적 수정",
            "--class",
            "design",
            "--role",
            "architecture",
        ],
    );
    assert_eq!(rework.code, Some(2), "{}{}", rework.stdout, rework.stderr);
    assert!(
        rework.stderr.contains("FullOps[RT-02]")
            && rework
                .stderr
                .contains("`fullops merge F-1 --completion msg_a1`")
            && rework
                .stderr
                .contains("`fullops task reopen --role dev --key F-1")
            && !rework.stderr.contains("reopen --role architecture"),
        "{}",
        rework.stderr
    );

    // 병합 전에 lead가 reopen하면 거절되고 기록·인박스는 그대로다
    let logs = lead.join(".fullops/tasks");
    let inbox = lead.join(".fullops/inbox/to_dev.md");
    let before = read(&inbox);
    let reopen = d.sb.cli(
        &lead,
        &[
            "task", "reopen", "--role", "dev", "--key", "F-1", "--goal", "수정",
        ],
    );
    assert_eq!(reopen.code, Some(2), "{}{}", reopen.stdout, reopen.stderr);
    assert!(
        reopen.stderr.contains("FullOps[H-03]")
            && reopen
                .stderr
                .contains("`fullops merge F-1 --completion msg_a1`"),
        "{}",
        reopen.stderr
    );
    assert!(!logs.join("F-1/dev.r0.md").exists());
    assert_eq!(read(&inbox), before);

    // 안내대로 먼저 병합하면 0차 기록은 dev의 것 그대로, 인박스는 설계 역할이 쓴 1차 지시서다
    steps(
        &mut d,
        "[[step]]
act = \"runs_fullops\"
args = [\"merge\", \"F-1\", \"--completion\", \"msg_a1\"]
expect = { verdict = \"pass\" }
",
    );
    assert_eq!(read(&logs.join("F-1/dev.r0.md")), record);
    let next = read(&inbox);
    assert!(
        next.contains("round: 1") && next.contains("설계가 새로 정한 경계 규칙"),
        "{next}"
    );
    let reopen = d.sb.cli(
        &lead,
        &[
            "task", "reopen", "--role", "dev", "--key", "F-1", "--goal", "수정",
        ],
    );
    assert!(
        reopen.stderr.contains("FullOps[H-03]")
            && reopen
                .stderr
                .contains("`fullops dispatch F-1 --role dev --purpose fix`"),
        "{}",
        reopen.stderr
    );
    steps(
        &mut d,
        "[[step]]
act = \"lead_dispatches\"
key = \"F-1\"
role = \"dev\"
purpose = \"fix\"
bare = true
expect = { verdict = \"pass\" }
",
    );
    let delivered = read(&d.sb.path("dev").join(".fullops/inbox/to_dev.md"));
    assert!(
        delivered.contains("설계가 새로 정한 경계 규칙"),
        "{delivered}"
    );
}

/// C4-1: 역할이 그 차수를 받은 뒤 lead의 인박스가 바뀌었으면 reopen은 완료 기록으로 덮어쓰지 않고 거절한다.
/// 탈출구대로 그 차수의 지시서로 되돌리면 reopen이 통하고 기록은 역할 브랜치의 것과 같다.
#[test]
fn reopen_does_not_overwrite_a_changed_inbox_with_the_record() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{}", round(3, "msg_r0")));
    let lead = d.sb.path("lead");
    let record = read(&d.sb.path("dev").join(".fullops/tasks/A-1/dev.r0.md"));
    let inbox = ".fullops/inbox/to_dev.md";
    let changed = format!(
        "{}
- [ ] lead가 나중에 덧붙인 지시
",
        read(&lead.join(inbox))
    );
    d.sb.write(&lead.join(inbox), &changed);
    d.sb.git_ok(&lead, &["commit", "-q", "-am", "지시 덧붙임"]);
    let reopen = |d: &Driver| {
        d.sb.cli(
            &lead,
            &[
                "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정",
            ],
        )
    };
    let refused = reopen(&d);
    assert_eq!(
        refused.code,
        Some(2),
        "{}{}",
        refused.stdout,
        refused.stderr
    );
    assert!(
        refused.stderr.contains("FullOps[reopen]") && refused.stderr.contains("git checkout "),
        "{}",
        refused.stderr
    );
    let logs = lead.join(".fullops/tasks");
    assert!(!logs.join("A-1/dev.r0.md").exists());
    assert_eq!(read(&lead.join(inbox)), changed);

    // 탈출구: 그 차수의 지시서로 되돌려 커밋한 뒤 다시 실행한다
    let fork =
        d.sb.git_ok(&lead, &["merge-base", "HEAD", "refs/heads/fullops/dev"]);
    d.sb.git_ok(&lead, &["checkout", fork.trim(), "--", inbox]);
    d.sb.git_ok(&lead, &["commit", "-q", "-m", "지시 되돌림"]);
    let passed = reopen(&d);
    assert_eq!(passed.code, Some(0), "{}{}", passed.stdout, passed.stderr);
    assert_eq!(read(&logs.join("A-1/dev.r0.md")), record);
}

/// C4-2: `done`이 완료 기록을 커밋한 뒤 push(R-07)에서 멈춰 `reported` 없이 실패 보고를 보낸 차수도
/// 재배정이 D-02로 막히지 않고 그 완료 기록을 지시서로 다시 보낸다(D-02 ↔ H-03 고리가 없다).
#[test]
fn failed_report_after_a_push_stop_redispatches_the_record() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}",
            report("dev")
        ),
    );
    push_role_branch(&d.sb, "dev");
    let dev = d.sb.path("dev");
    let origin = d.sb.git_ok(&dev, &["remote", "get-url", "origin"]);
    let missing = d.sb.root.join("missing.git").to_string_lossy().into_owned();
    d.sb.git_ok(&dev, &["remote", "set-url", "origin", &missing]);
    steps(
        &mut d,
        "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nno_checks = \"시험\"\nexpect = { verdict = \"external\", exit = 4 }\n\
         [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] A-1 | 사유: 푸시 실패\"\n\
         [[step]]\nact = \"lead_waits\"\nexpect = { verdict = \"pass\" }\n",
    );
    assert!(state(&d.sb)["dispatches"][0]["reported"].is_null());
    d.sb.git_ok(&dev, &["remote", "set-url", "origin", &origin]);
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );
    let starts = calls(&d.sb, "worker-start");
    assert_eq!(starts.len(), 2);
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    let handover = spec.split("Handover: ").nth(1).unwrap();
    assert!(
        handover
            .split(';')
            .next()
            .unwrap()
            .ends_with("tasks/A-1/dev.r0.md"),
        "{spec}"
    );
}

/// C4-3: 같은 배정에 성공 보고 뒤 실패 보고가 와도 끝난 차수다. 재배정은 D-02이고 실패 과제로 안내하지 않는다.
#[test]
fn failure_after_success_of_the_same_dispatch_keeps_the_round_finished() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}{}[[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] A-1 | 사유: 늦게 온 실패\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\n\
             expect = {{ verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }}\n",
            round(3, "msg_r0")
        ),
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 1);
    let status = d.sb.cli(&d.sb.path("lead"), &["status"]);
    assert!(
        !status.stdout.contains("실패 보고 뒤 멈췄다"),
        "{}",
        status.stdout
    );
}

// ── 검증(C4 2바퀴)에서 찾은 결함의 회귀 시험 ─────────────────────────────

/// 설계 역할의 한 바퀴: 세션 시작 → 설계 문서(첫 바퀴면 dev 지시서도) → 커밋 → lint → done → 보고를 lead가 받는다.
fn design_round(session: &str, doc: &str, brief: bool, message: &str) -> String {
    let a =
        |rest: &str| format!("[[step]]\nwho = \"architecture\"\nsession = \"{session}\"\n{rest}");
    let task = a(
        "act = \"runs_fullops\"\nargs = [\"task\", \"new\", \"--role\", \"dev\", \"--key\", \"F-1\", \"--goal\", \"F-1 구현\"]\nexpect = { verdict = \"pass\" }\n",
    );
    format!(
        "{}{}{}{}[[step]]\nact = \"commits\"\nwho = \"architecture\"\n{}{}\
         [[step]]\nact = \"orca_sends\"\nid = \"{message}\"\n[[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n",
        a("act = \"session_starts\"\n"),
        a("act = \"preamble_arrives\"\n"),
        a(&format!(
            "act = \"writes_file\"\npath = \".fullops/docs/design-docs/f-1.md\"\ncontent = \"---\\ntitle: F-1 설계\\nstatus: draft\\nupdated: 2026-01-01\\nowner: architecture\\nsummary: F-1 설계\\n---\\n# F-1 설계\\n\\n{doc}\\n\"\nexpect = {{ verdict = \"pass\" }}\n"
        )),
        if brief { task } else { String::new() },
        a("act = \"runs_fullops\"\nargs = [\"lint\"]\nexpect = { verdict = \"pass\" }\n"),
        a("act = \"runs_fullops\"\nargs = [\"done\"]\nexpect = { verdict = \"pass\" }\n"),
    )
}

/// 설계 문서도 리뷰를 받는 설계 과제에서 설계 역할의 첫 보고(msg_a0)를 받은 데까지. 그 보고의 SHA를 돌려준다.
fn designed_report(d: &mut Driver) -> String {
    let lead = d.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let always = "[review]\nalways = [\".fullops/docs/design-docs/**\"]";
    let text = read(&config).replace("[review]", always);
    d.sb.write(&config, &text);
    d.sb.git_ok(&lead, &["commit", "-q", "-am", "설계 문서도 리뷰"]);
    d.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    steps(
        d,
        &format!(
            "[[step]]\nact = \"lead_routes\"\nkey = \"F-1\"\nrole = \"architecture\"\nclass = \"design\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"architecture\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n{}",
            design_round("a1", "첫 설계", true, "msg_a0")
        ),
    );
    head(&d.sb, "architecture")
}

/// 설계 역할 자신의 보고가 반려됐을 때의 수정 배정 안내: 반려 사유를 요청 글로 남겨 설계 역할에 다시 맡긴다.
const DESIGN_FIX: [&str; 2] = [
    "`fullops route F-1 --force --request \"<반려 사유를 담은 재작업 글>\" --class design --role architecture`",
    "`fullops dispatch F-1 --role architecture`",
];

/// 반려 뒤 새 설계 보고(msg_a1)를 받아 새 SHA로 리뷰하고 병합한다. `old`는 반려된 보고의 SHA다.
fn redesign_and_merge(d: &mut Driver, old: &str, request: &str, doc: &str) {
    let lead = d.sb.path("lead");
    let ok = |run: Run| assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    ok(d.sb.cli(
        &lead,
        &[
            "route",
            "F-1",
            "--force",
            "--request",
            request,
            "--class",
            "design",
            "--role",
            "architecture",
        ],
    ));
    steps(
        d,
        &format!(
            "[[step]]\nact = \"lead_dispatches\"\nkey = \"F-1\"\nrole = \"architecture\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n{}",
            design_round("a2", doc, false, "msg_a1")
        ),
    );
    // spec이 반려 사유를 담은 요청 글을 싣는다
    let starts = calls(&d.sb, "worker-start");
    let spec = starts.last().unwrap()["stdin"].as_str().unwrap();
    let file = ".fullops/tasks/F-1/request.md";
    assert!(spec.contains(&format!("Request: {file}")), "{spec}");
    assert_eq!(read(&d.sb.path("architecture").join(file)), request);
    let new = head(&d.sb, "architecture");
    d.sb.orca_rule(json!({ "when": ["terminal", "list"], "stdout": orca_shapes::terminals(&[]) }));
    for args in [
        vec!["review", "cleanup", "F-1", "--sha", old, "--finished"],
        vec!["review", "snapshot", "F-1", "--sha", new.as_str()],
    ] {
        ok(d.sb.cli(&lead, &args));
    }
    review_of(&d.sb, "F-1", &new, "accept");
    ok(d.sb.cli(&lead, &["review", "check", "F-1", "--sha", &new]));
    steps(
        d,
        "[[step]]\nact = \"runs_fullops\"\nargs = [\"merge\", \"F-1\", \"--completion\", \"msg_a1\"]\nexpect = { verdict = \"pass\" }\n",
    );
    let merged = read(&lead.join(".fullops/docs/design-docs/f-1.md"));
    assert!(merged.contains(doc), "{merged}");
}

/// C4-4: 설계 역할의 보고가 리뷰 reject를 받으면 review check·M-04·RT-02가 모두 설계 역할 재배정을 안내하고
/// (`task reopen --role architecture`도, 먼저 병합하라는 안내도 아니다) 안내대로 하면 새 보고가 리뷰를 거쳐 병합된다.
#[test]
fn rejected_design_report_goes_back_to_the_design_role() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    let old = designed_report(&mut d);
    let lead = d.sb.path("lead");
    let cli = |args: &[&str]| d.sb.cli(&lead, args);
    let snapshot = cli(&["review", "snapshot", "F-1"]);
    assert_eq!(
        snapshot.code,
        Some(0),
        "{}{}",
        snapshot.stdout,
        snapshot.stderr
    );
    review_of(&d.sb, "F-1", &old, "reject");
    let guided = |text: &str| {
        DESIGN_FIX.iter().all(|f| text.contains(f))
            && !text.contains("reopen --role architecture")
            && !text.contains("--purpose fix")
    };
    let checked = cli(&["review", "check", "F-1", "--sha", &old]);
    assert_eq!(
        checked.code,
        Some(0),
        "{}{}",
        checked.stdout,
        checked.stderr
    );
    assert!(guided(&checked.stdout), "{}", checked.stdout);
    let merge = cli(&["merge", "F-1"]);
    assert!(
        merge.stderr.contains("FullOps[M-04]") && guided(&merge.stderr),
        "{}",
        merge.stderr
    );
    let rework = cli(&[
        "route",
        "F-1-FIX",
        "--request",
        "설계 지적 반영",
        "--class",
        "design",
        "--role",
        "architecture",
    ]);
    assert_eq!(rework.code, Some(2), "{}{}", rework.stdout, rework.stderr);
    assert!(
        rework.stderr.contains("FullOps[RT-02]")
            && guided(&rework.stderr)
            && !rework.stderr.contains("--completion msg_a0"),
        "{}",
        rework.stderr
    );
    // 안내대로 하면 새 보고가 병합된다
    redesign_and_merge(
        &mut d,
        &old,
        "리뷰 반려: 경계 규칙이 빠졌다",
        "경계 규칙을 더한 설계",
    );
}

/// C4-4: 설계 역할의 보고가 병합 뒤 lint에 걸려(M-07) 되돌려지면 안내는 설계 역할 재배정이고, 그 길이 통한다.
#[test]
fn design_report_failing_lint_after_merge_goes_back_to_the_design_role() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("architecture", "design")]));
    let old = designed_report(&mut d);
    let lead = d.sb.path("lead");
    let ok = |run: Run| assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    ok(d.sb.cli(&lead, &["review", "snapshot", "F-1"]));
    review_of(&d.sb, "F-1", &old, "accept");
    ok(d.sb.cli(&lead, &["review", "check", "F-1", "--sha", &old]));
    // 보고 뒤 기본 브랜치에 설계 문서의 낱말을 막는 검사가 들어온다
    let rule = r#"{"schema_version":1,"commands":[],"exclude":[],"rules":[{"code":"OLD-001","description":"옛 설계","pattern":"첫 설계","severity":"ERROR"}]}"#;
    d.sb.write(&lead.join(".fullops/config/lint.json"), rule);
    d.sb.git_ok(&lead, &["add", "-A"]);
    d.sb.git_ok(&lead, &["commit", "-q", "-m", "옛 설계 검사"]);
    d.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    let merge = d.sb.cli(&lead, &["merge", "F-1"]);
    assert!(
        merge.stderr.contains("FullOps[M-07]")
            && DESIGN_FIX.iter().all(|f| merge.stderr.contains(f))
            && !merge.stderr.contains("reopen --role architecture"),
        "{}",
        merge.stderr
    );
    redesign_and_merge(
        &mut d,
        &old,
        "병합 뒤 lint 실패: 옛 낱말을 걷어낸다",
        "새 설계",
    );
}

/// C4-5: 0차 배정의 성공 보고가 한도 재배정 뒤에 늦게 오고 재배정이 실패로 끝나도 그 차수는 끝났다.
/// 같은 차수의 재전송은 D-02이고 status는 실패 과제로 안내하지 않는다.
#[test]
fn failed_redispatch_after_the_rounds_success_keeps_it_finished() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n{}\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\nreason = \"limit\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_r0\"\ndispatch = \"ctx_1\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"orca_sends\"\nid = \"msg_f\"\noutcome = \"failed\"\nbody = \"[실패] A-1 | 사유: 도구가 없다\"\n\
             [[step]]\nact = \"lead_waits\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nbare = true\n\
             expect = {{ verdict = \"deny\", rule = \"D-02\", escape = \"fullops task reopen --role dev --key A-1\" }}\n",
            report("dev"),
            escalate("ctx_1")
        ),
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), 2);
    let status = d.sb.cli(&d.sb.path("lead"), &["status"]);
    assert!(
        !status.stdout.contains("실패 보고 뒤 멈췄다"),
        "{}",
        status.stdout
    );
}

/// C4-6: RT-02의 수정 배정은 구현 역할(worker)을 적는다. 그 키를 나중에 보고한 tester가 아니다.
#[test]
fn rework_guidance_skips_the_tester() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("qa", "tester")]));
    steps(&mut d, &format!("{DISPATCH}{}", round(3, "msg_r0")));
    // 같은 키의 tester 보고가 뒤에 왔다
    let mut st = state(&d.sb);
    let mut qa = st["completions"][0].clone();
    qa["id"] = json!("msg_qa");
    qa["dispatch"] = Value::Null;
    qa["role"] = json!("qa");
    qa["received_at"] = json!(qa["received_at"].as_i64().unwrap() + 1);
    st["completions"].as_array_mut().unwrap().push(qa);
    let path = d.sb.path("lead").join(".git/fullops/state.json");
    std::fs::write(&path, st.to_string()).unwrap();
    let rework = d.sb.cli(
        &d.sb.path("lead"),
        &[
            "route",
            "A-1-FIX",
            "--request",
            "수정",
            "--class",
            "direct",
            "--role",
            "dev",
        ],
    );
    assert_eq!(rework.code, Some(2), "{}{}", rework.stdout, rework.stderr);
    assert!(
        rework.stderr.contains("FullOps[RT-02]")
            && rework
                .stderr
                .contains("`fullops task reopen --role dev --key A-1")
            && !rework.stderr.contains("--role qa"),
        "{}",
        rework.stderr
    );
}

/// 거절된 배정은 준비 커밋도 Run도 남기지 않는다. 걸림을 풀고 다시 실행하면 worker가 한 번만 뜬다.
#[test]
fn refused_dispatch_leaves_no_preparation_commit_or_run() {
    let mut d = Driver::new(&Setup::default());
    let (lead, dev) = (d.sb.path("lead"), d.sb.path("dev"));
    // 대상 워크트리가 더러워 준비 커밋을 반영하지 못한다
    d.sb.write(&dev.join("stray.txt"), "치우지 않은 파일\n");
    let refused = "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\nagent = \"claude\"\nmodel = \"other-model\"\neffort = \"medium\"\n\
                   expect = { verdict = \"deny\", rule = \"sync\" }\n";
    for _ in 0..2 {
        steps(&mut d, refused);
        let log = d.sb.git_ok(&lead, &["log", "--format=%s", "--all"]);
        assert!(!log.contains("배정 준비"), "{log}");
        // 커밋에 넣으려던 tuple 기록도 쓰지 않았다
        let route = read(&lead.join(".fullops/tasks/A-1/route.json"));
        assert!(!route.contains("other-model"), "{route}");
        assert_eq!(state(&d.sb)["runs"], json!([]));
        assert!(d.sb.orca_calls().is_empty());
    }
    std::fs::remove_file(dev.join("stray.txt")).unwrap();
    steps(&mut d, DISPATCH);
    let log = d.sb.git_ok(&lead, &["log", "--format=%s", "main"]);
    assert_eq!(log.matches("배정 준비").count(), 1, "{log}");
    assert_eq!(head(&d.sb, "dev"), head(&d.sb, "lead"));
    assert_eq!(calls(&d.sb, "run-create").len(), 1);
    assert_eq!(calls(&d.sb, "worker-start").len(), 1);
    assert_eq!(state(&d.sb)["dispatches"].as_array().map(Vec::len), Some(1));
}

/// `done`이 끝난 차수의 인박스를 모두 `tasks/<KEY>/`로 옮기면 git은 그것을 폴더 이름 변경(`inbox/` → `tasks/<KEY>/`)으로 읽는다.
/// fullops의 병합은 그 감지를 끄므로 lead 브랜치의 새 인박스가 제자리에 남고 `sync --self`가 충돌하지 않는다.
#[test]
fn sync_self_keeps_a_new_inbox_when_the_base_moved_finished_rounds() {
    let sb = Sandbox::with(&roles(&[
        ("dev", "worker"),
        ("art", "worker"),
        ("coor", "coordinator"),
    ]));
    let (lead, coor) = (sb.path("lead"), sb.path("coor"));
    let commit = |dir: &Path, message: &str| {
        sb.git_ok(dir, &["add", "-A"]);
        sb.git_ok(dir, &["commit", "-q", "-m", message]);
    };
    for role in ["dev", "art"] {
        let inbox = format!(".fullops/inbox/to_{role}.md");
        sb.write(
            &lead.join(inbox),
            &format!("{role}의 지시서\n하나\n둘\n셋\n"),
        );
    }
    commit(&lead, "인박스 둘");
    sb.git_ok(&coor, &["merge", "-q", "--ff-only", "main"]);
    // lead 브랜치(coordinator)에는 다음 지시서가 있고, 기본 브랜치에서는 두 차수가 끝나 인박스가 완료 기록으로 옮겨졌다
    sb.write(&coor.join(".fullops/inbox/to_qa.md"), "다음 지시서\n");
    commit(&coor, "다음 인박스");
    std::fs::create_dir_all(lead.join(".fullops/tasks/A-1")).unwrap();
    for role in ["dev", "art"] {
        let from = format!(".fullops/inbox/to_{role}.md");
        let to = format!(".fullops/tasks/A-1/{role}.r0.md");
        sb.git_ok(&lead, &["mv", &from, &to]);
        commit(&lead, &format!("완료 {role}"));
    }
    // 날것 병합은 새 인박스를 옮겨진 폴더로 보내려다 충돌한다
    let raw = sb.git(&coor, &["merge", "--no-edit", "main"]);
    assert_ne!(raw.code, Some(0), "{}{}", raw.stdout, raw.stderr);
    assert!(raw.stdout.contains("file location"), "{}", raw.stdout);
    sb.git_ok(&coor, &["merge", "--abort"]);

    let synced = sb.cli(&coor, &["sync", "--self"]);
    assert_eq!(synced.code, Some(0), "{}{}", synced.stdout, synced.stderr);
    assert!(coor.join(".fullops/inbox/to_qa.md").is_file());
    assert!(coor.join(".fullops/tasks/A-1/dev.r0.md").is_file());
    assert!(!coor.join(".fullops/inbox/to_dev.md").exists());
    assert_eq!(sb.git_ok(&coor, &["status", "--porcelain"]), "");
}

/// `[rsi]`를 켠 레포와 시작한 과제 `n`개. `granted`면 사람이 승인한 과제 선택 권한까지 켠다.
fn rsi_repo(n: usize, granted: bool) -> Sandbox {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let autonomy = if granted {
        "autonomy = \"agent\"\n"
    } else {
        ""
    };
    let text = format!(
        "{}\n[rsi]\nenabled = true\nlead = \"term_lead\"\nmax_in_flight = 9\nmax_tasks_per_day = 9\n{autonomy}",
        read(&toml)
    );
    sb.write(&toml, &text);
    sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    if granted {
        // 사람이 터미널에서 `rsi resume --autonomy agent`로 적는 줄과 같은 꼴
        let line = json!({"t": 1, "ev": "grant", "status": "agent",
            "metrics": {"base": "main", "sha": head(&sb, "lead")}, "prev": "0000000000000000"})
        .to_string();
        let dir = lead.join(".git/fullops/rsi");
        sb.write(&dir.join("ledger.jsonl"), &format!("{line}\n"));
        let link = fullops_core::model::sha256_hex(line.as_bytes());
        sb.write(&dir.join("ledger.head"), &link[..16]);
    }
    for i in 1..=n {
        let (id, hypothesis) = (format!("RSI-{i}"), format!("가설 {i}번"));
        let add = [
            "rsi",
            "add",
            "--kind",
            "improve",
            "--title",
            &id,
            "--hypothesis",
            &hypothesis,
            "--done-when",
            "d",
        ];
        let run = sb.cli(&lead, &add);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        let run = sb.cli(&lead, &["rsi", "handoff", &id, "--self", "--why", "w"]);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    }
    sb
}

/// 기본 브랜치에 커밋 하나를 만든다(push하지 않는다).
fn trunk_commit(sb: &Sandbox, path: &str, subject: &str) -> String {
    let lead = sb.path("lead");
    sb.write(&lead.join(path), subject);
    sb.git_ok(&lead, &["add", "-A"]);
    sb.git_ok(&lead, &["commit", "-qm", subject]);
    head(sb, "lead")
}

fn said(run: &Run) -> String {
    format!("{}{}", run.stdout, run.stderr)
}

/// 완료 보고 없이 PR이나 git으로 병합한 과제: 원격 기본 브랜치에 있는 커밋만 적고, 적은 뒤에야 판정한다.
#[test]
fn a_merge_without_a_report_is_recorded_as_ungated() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let old = head(&sb, "lead");
    let sha = trunk_commit(&sb, "src/a.py", "기능 하나 (RSI-1)");
    let land = |sha: &str| sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", sha]);
    let adopt = || {
        sb.cli(
            &lead,
            &[
                "rsi",
                "set",
                "RSI-1",
                "--status",
                "adopted",
                "--evidence",
                "확인함",
            ],
        )
    };
    let track = || {
        let run = sb.cli(&lead, &["rsi", "observe", "--json"]);
        let seen: Value = serde_json::from_str(&run.stdout).unwrap();
        seen["in_flight"][0].clone()
    };

    // 원격 기본 브랜치에 없는 커밋, 커밋 ID가 아닌 글은 거절하고 아무것도 적지 않는다
    for bad in [sha.as_str(), "0123456789abcdef", "HEAD", "--all"] {
        let run = sb.cli(&lead, &["rsi", "land", "RSI-1", &format!("--sha={bad}")]);
        assert_eq!(run.code, Some(2), "{bad}: {}", said(&run));
        assert!(said(&run).contains("not_on_base"), "{}", said(&run));
    }
    let run = adopt();
    assert_eq!(run.code, Some(2));
    assert!(said(&run).contains("not_landed"), "{}", said(&run));
    assert_ne!(track()["phase"], "landed");

    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let run = land(&sha[..12]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(run.stdout.contains("게이트 기록 없음"), "{}", run.stdout);
    let seen = track();
    assert_eq!(
        (&seen["phase"], &seen["ungated"]),
        (&json!("landed"), &json!(true))
    );
    assert_eq!(seen["check"]["sha"], json!(sha));
    assert_eq!(seen["check"]["base"], json!(old));
    let text = sb.cli(&lead, &["rsi", "observe"]).stdout;
    assert!(text.contains("landed, 게이트 기록 없음"), "{text}");
    // 같은 커밋은 한 번만 적는다
    assert_eq!(land(&sha).code, Some(2));

    let run = adopt();
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(run.stdout.contains("게이트 기록 없음"), "{}", run.stdout);
    let item = out(&sb.cli(&lead, &["rsi", "observe", "RSI-1", "--json"]));
    assert_eq!(item["item"]["metrics"]["ungated"], json!(true));
    let landed = item["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["ev"] == "landed");
    assert_eq!(landed.unwrap()["note"], "게이트 기록 없음");
}

/// 병합 커밋이 들인 PR 머리의 lint 통과를 찾아 적는다. 병합하면서 내용이 달라졌거나 squash면 인정하지 않는다.
#[test]
fn a_landed_merge_names_the_lint_pass_of_its_pr_head() {
    let sb = rsi_repo(3, false);
    let (lead, dev) = (sb.path("lead"), sb.path("dev"));
    let land = |id: &str, sha: &str| {
        let run = sb.cli(&lead, &["rsi", "land", id, "--sha", sha, "--json"]);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        out(&run)
    };
    // PR 브랜치: 역할 없는 자리에서 커밋하고 lint를 통과시킨다
    let pr = |name: &str| {
        sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
        sb.git_ok(&dev, &["fetch", "-q"]);
        sb.git_ok(&dev, &["checkout", "-q", "-B", name, "origin/main"]);
        sb.write(&dev.join(format!("src/{name}.py")), "print(1)\n");
        sb.git_ok(&dev, &["add", "-A"]);
        sb.git_ok(&dev, &["commit", "-qm", "기능"]);
        let run = sb.cli(&dev, &["lint", "--from", "origin/main"]);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        head(&sb, "dev")
    };

    let passed = pr("one");
    sb.git_ok(
        &lead,
        &["merge", "-q", "--no-ff", "-m", "RSI-1: 하나", "one"],
    );
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let got = land("RSI-1", &head(&sb, "lead"));
    assert_eq!(
        (&got["lint"], &got["ungated"]),
        (&json!(passed), &json!(true))
    );
    let text = sb.cli(&lead, &["rsi", "observe"]).stdout;
    let mark = format!("landed, 리뷰 기록 없음, lint 통과 {}", &passed[..12]);
    assert!(text.contains(&mark), "{text}");

    // 그 사이 기본 브랜치가 나아가 병합 결과의 내용이 다르다
    pr("two");
    trunk_commit(&sb, "src/other.py", "다른 변경");
    sb.git_ok(&lead, &["merge", "-q", "--no-ff", "-m", "RSI-2: 둘", "two"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    assert_eq!(land("RSI-2", &head(&sb, "lead"))["lint"], Value::Null);

    pr("three");
    sb.git_ok(&lead, &["merge", "-q", "--squash", "three"]);
    sb.git_ok(&lead, &["commit", "-qm", "RSI-3: 셋"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    assert_eq!(land("RSI-3", &head(&sb, "lead"))["lint"], Value::Null);
}

/// lint 통과를 찾은 과제는 `rsi set`의 출력과 회차 기록에도 그 통과를 적고, 못 찾은 과제는 전처럼 게이트 기록이 없다고 적는다.
#[test]
fn a_found_lint_pass_reaches_the_verdict_and_the_cycle_record() {
    let sb = rsi_repo(2, false);
    let lead = sb.path("lead");
    let rsi = |args: &[&str]| {
        let run = sb.cli(&lead, &[&["rsi"], args].concat());
        assert_eq!(run.code, Some(0), "{}", said(&run));
        run.stdout
    };
    rsi(&["tick"]);
    let bare = trunk_commit(&sb, "src/a.py", "RSI-2: 검사 없음");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    // 역할 없는 자리의 PR 브랜치에서 lint를 통과시키고 빨리 감기로 합친다
    let dev = sb.path("dev");
    sb.git_ok(&dev, &["fetch", "-q"]);
    sb.git_ok(&dev, &["checkout", "-q", "-B", "pr", "origin/main"]);
    sb.write(&dev.join("src/b.py"), "print(1)\n");
    sb.git_ok(&dev, &["add", "-A"]);
    sb.git_ok(&dev, &["commit", "-qm", "RSI-1: 검사함"]);
    let run = sb.cli(&dev, &["lint", "--from", "origin/main"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    let passed = head(&sb, "dev");
    sb.git_ok(&lead, &["merge", "-q", "--ff-only", "pr"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    rsi(&["land", "RSI-1", "--sha", &passed]);
    rsi(&["land", "RSI-2", "--sha", &bare]);
    let set = |id: &str| rsi(&["set", id, "--status", "adopted", "--evidence", "확인함"]);
    let mark = format!("리뷰 기록 없음, lint 통과 {}", &passed[..12]);
    let one = set("RSI-1");
    assert!(
        one.contains(&mark) && !one.contains("게이트 기록 없음"),
        "{one}"
    );
    assert!(set("RSI-2").contains("(게이트 기록 없음)"));
    let args = [
        "record",
        "--summary",
        "s",
        "--next",
        "n",
        "--end",
        "e",
        "--json",
    ];
    let made: Value = serde_json::from_str(&rsi(&args)).unwrap();
    let text = read(&lead.join(made["path"].as_str().unwrap()));
    assert!(text.contains(&format!("({mark}, 위반 0건)")), "{text}");
    assert!(text.contains("(게이트 기록 없음, 위반 0건)"), "{text}");
}

/// 이미 기준 브랜치에 들어갔는데 레저와 PLANS에 열려 있는 과제를 알리기만 한다. 배정 준비 커밋과 되돌린 것은 세지 않는다.
#[test]
fn work_already_on_the_base_is_pointed_out_but_not_changed() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let add = "rsi add --kind improve --title 제안 --hypothesis 다른가설 --done-when d";
    let run = sb.cli(&lead, &add.split(' ').collect::<Vec<_>>());
    assert_eq!(run.code, Some(0), "{}", said(&run));
    for key in ["A-1", "A-2", "A-3", "A-4"] {
        let row = [
            "plan", "add", key, "--role", "dev", "--goal", "g", "--source", "s",
        ];
        let run = sb.cli(&lead, &row);
        assert_eq!(run.code, Some(0), "{}", said(&run));
    }
    let notes = || {
        let seen = sb.cli(&lead, &["rsi", "observe", "--json"]);
        let doctor = sb
            .fullops(&lead, &["doctor"], &[("FULLOPS_OFFLINE", "1")], b"")
            .stdout;
        (out(&seen)["notes"].to_string(), doctor)
    };
    let (rsi, doctor) = notes();
    assert!(!rsi.contains("기본 브랜치에 그 키의 커밋"), "{rsi}");
    assert!(
        doctor.contains("열린 행 4개, 이미 들어간 것으로 보이는 행 0개"),
        "{doctor}"
    );

    let started = trunk_commit(&sb, "src/a.py", "RSI-1: 시작한 과제");
    let proposed = trunk_commit(&sb, "src/b.py", "RSI-2: 제안");
    trunk_commit(&sb, "src/c.py", "A-1: 끝난 일");
    trunk_commit(&sb, "src/d.py", "fullops: 배정 준비 A-2");
    trunk_commit(&sb, "src/e.py", "A-3: 되돌릴 일");
    trunk_commit(&sb, "src/f.py", "Revert \"A-3: 되돌릴 일\"");
    let plans = read(&lead.join(".fullops/PLANS.md"));
    let ledger = read(&lead.join(".git/fullops/rsi/ledger.jsonl"));
    let (rsi, doctor) = notes();
    let land = format!("fullops rsi land RSI-1 --sha {}", &started[..12]);
    assert!(rsi.contains(&land), "{rsi}");
    let drop = "fullops rsi set RSI-2 --status dropped --note";
    assert!(rsi.contains(drop) && rsi.contains(&proposed[..12]), "{rsi}");
    assert!(
        doctor.contains("이미 들어간 것으로 보이는 행 1개"),
        "{doctor}"
    );
    assert!(
        doctor.contains("A-1(") && !doctor.contains("A-2("),
        "{doctor}"
    );
    assert_eq!(plans, read(&lead.join(".fullops/PLANS.md")));
    assert_eq!(ledger, read(&lead.join(".git/fullops/rsi/ledger.jsonl")));
}

/// 위반이 있으면 적은 뒤에도 채택하지 않는다. 여러 커밋을 fast-forward로 올렸으면 과제 키가 있는 앞 커밋의 위반도 본다.
#[test]
fn an_ungated_merge_with_a_violation_is_not_adopted() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    trunk_commit(&sb, ".github/workflows/ci.yml", "RSI-1: 앞 커밋");
    let sha = trunk_commit(&sb, "src/a.py", "RSI-1: 뒤 커밋");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let run = sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", &sha]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(
        run.stdout
            .contains("보호 경로 변경: .github/workflows/ci.yml"),
        "{}",
        run.stdout
    );
    let adopt = [
        "rsi",
        "set",
        "RSI-1",
        "--status",
        "adopted",
        "--evidence",
        "확인함",
    ];
    let run = sb.cli(&lead, &adopt);
    assert_eq!(run.code, Some(2), "{}", said(&run));
    assert!(said(&run).contains("violation"), "{}", said(&run));
}

/// lead가 아닌 세션은 사람이 승인한 과제 선택 권한이 있을 때만 적고, 시작하지 않은 과제는 적지 않는다.
#[test]
fn only_a_lead_or_a_granted_session_records_an_ungated_merge() {
    for granted in [false, true] {
        let sb = rsi_repo(1, granted);
        let sha = trunk_commit(&sb, "src/a.py", "기능 하나 (RSI-1)");
        sb.git_ok(&sb.path("lead"), &["push", "-q", "origin", "HEAD"]);
        sb.git_ok(&sb.path("dev"), &["merge", "-q", "main"]);
        let land = |id: &str| sb.cli(&sb.path("dev"), &["rsi", "land", id, "--sha", &sha]);
        let run = land("RSI-1");
        let ledger = read(&sb.path("lead").join(".git/fullops/rsi/ledger.jsonl"));
        if granted {
            assert_eq!(run.code, Some(0), "{}", said(&run));
            assert!(ledger.contains("rsi land --sha: "), "{ledger}");
            // 레저에 없는 과제는 대행하지 않는다
            assert!(said(&land("RSI-9")).contains("not_lead"));
        } else {
            assert_eq!(run.code, Some(2), "{}", said(&run));
            assert!(said(&run).contains("not_lead"), "{}", said(&run));
            assert!(!ledger.contains("\"landed\""), "{ledger}");
        }
    }
    // 제안만 된 과제
    let sb = rsi_repo(0, false);
    let lead = sb.path("lead");
    let add = [
        "rsi",
        "add",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ];
    assert_eq!(sb.cli(&lead, &add).code, Some(0));
    let run = sb.cli(
        &lead,
        &["rsi", "land", "RSI-1", "--sha", &head(&sb, "lead")],
    );
    assert_eq!(run.code, Some(2), "{}", said(&run));
    assert!(
        said(&run).contains("시작한 과제의 병합만"),
        "{}",
        said(&run)
    );
}

/// 이 과제의 병합이 아닌 커밋과, 뒤에 올린 커밋을 감추는 기록은 받지 않는다(독립 리뷰의 재현).
#[test]
fn an_ungated_merge_must_be_the_newest_commit_of_the_task() {
    let sb = rsi_repo(0, false);
    let lead = sb.path("lead");
    let early = trunk_commit(&sb, "src/early.py", "RSI-1: 시작 전 커밋");
    // 커밋 시각은 초 단위라 시작과 갈라 놓는다
    std::thread::sleep(Duration::from_millis(1100));
    let add = [
        "rsi",
        "add",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ];
    assert_eq!(sb.cli(&lead, &add).code, Some(0));
    let start = ["rsi", "handoff", "RSI-1", "--self"];
    assert_eq!(sb.cli(&lead, &start).code, Some(0));
    let clean = trunk_commit(&sb, "src/a.py", "RSI-1: 무해한 앞 커밋");
    let other = trunk_commit(&sb, "src/b.py", "RSI-11: 다른 과제");
    // merge 커밋으로 올린 브랜치의 위반
    sb.git_ok(&lead, &["checkout", "-q", "-b", "side"]);
    let side = trunk_commit(&sb, ".github/workflows/ci.yml", "RSI-1: 브랜치 안 커밋");
    sb.git_ok(&lead, &["checkout", "-q", "main"]);
    let merge = [
        "merge",
        "-q",
        "--no-ff",
        "side",
        "-m",
        "Merge pull request\n\nRSI-1: 제목",
    ];
    sb.git_ok(&lead, &merge);
    let merged = head(&sb, "lead");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);

    let land = |sha: &str| sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", sha]);
    for (sha, why) in [
        (&early, "before_start"),
        (&other, "no_key"),
        (&side, "not_on_base"),
        (&clean, "newer"),
    ] {
        let run = land(sha);
        assert_eq!(run.code, Some(2), "{why}: {}", said(&run));
        assert!(said(&run).contains(why), "{why}: {}", said(&run));
    }
    let run = land(&merged);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(
        run.stdout
            .contains("보호 경로 변경: .github/workflows/ci.yml"),
        "{}",
        run.stdout
    );
}

/// 완료 보고가 있으면 `fullops merge`로 보내고, 적은 뒤에 생긴 보고는 옛 기록으로 덮지 않는다.
#[test]
fn a_report_takes_over_from_an_ungated_merge() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let sha = trunk_commit(&sb, "src/a.py", "RSI-1: 병합");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let land = || sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", &sha]);
    let phase = || {
        let run = sb.cli(&lead, &["rsi", "observe", "--json"]);
        let seen: Value = serde_json::from_str(&run.stdout).unwrap();
        (
            seen["in_flight"][0]["phase"].clone(),
            seen["in_flight"][0]["check"]["sha"].clone(),
        )
    };
    // 아직 병합되지 않은 새 보고
    let dev = sb.path("dev");
    sb.write(&dev.join("src/b.py"), "print(1)\n");
    sb.git_ok(&dev, &["add", "-A"]);
    sb.git_ok(&dev, &["commit", "-qm", "RSI-1: 뒤의 수정"]);
    let next = head(&sb, "dev");
    let report = |outcome: &str| {
        let state = json!({"v": 1, "completions": [{"id": "msg_1", "dispatch": null, "key": "RSI-1", "role": "dev",
            "branch": "fullops/dev", "sha": next, "sha_source": "done", "outcome": outcome, "received_at": 20}]});
        sb.write(&lead.join(".git/fullops/state.json"), &state.to_string());
    };
    report("succeeded");
    assert!(said(&land()).contains("reported"));
    // 실패한 보고는 병합 기록을 막지 않는다
    report("failed");
    let run = land();
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert_eq!(phase(), (json!("landed"), json!(sha)));
    report("succeeded");
    let (now, checked) = phase();
    assert_ne!(now, json!("landed"));
    assert_eq!(checked, json!(next));
    let adopt = [
        "rsi",
        "set",
        "RSI-1",
        "--status",
        "adopted",
        "--evidence",
        "확인함",
    ];
    assert!(said(&sb.cli(&lead, &adopt)).contains("not_landed"));
}

/// 작업 트리에서 기본 브랜치 설정을 바꿔 다른 브랜치의 커밋을 병합으로 적지 못한다.
#[test]
fn an_ungated_merge_uses_the_committed_base() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    sb.git_ok(&lead, &["checkout", "-q", "-b", "side"]);
    let sha = trunk_commit(&sb, "src/a.py", "RSI-1: 병합 전");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let toml = lead.join(".fullops/fullops.toml");
    sb.write(
        &toml,
        &read(&toml).replace("base = \"main\"", "base = \"side\""),
    );
    let run = sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", &sha]);
    assert_eq!(run.code, Some(2), "{}", said(&run));
    let ledger = read(&lead.join(".git/fullops/rsi/ledger.jsonl"));
    assert!(!ledger.contains("\"landed\""), "{ledger}");
}

/// 적은 뒤에 올린 같은 과제의 커밋은 다시 적기 전까지 채택을 막는다. 본문에서 언급만 한 커밋은 막지 않는다.
#[test]
fn a_later_commit_of_the_task_reopens_an_ungated_merge() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let push = || sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let land = |sha: &str| sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", sha]);
    let adopt = || {
        let args = [
            "rsi",
            "set",
            "RSI-1",
            "--status",
            "adopted",
            "--evidence",
            "확인함",
        ];
        said(&sb.cli(&lead, &args))
    };
    let first = trunk_commit(&sb, "src/a.py", "RSI-1: 무해한 커밋");
    let note = trunk_commit(&sb, "src/note.py", "릴리스\n\nRSI-1을 담았다");
    push();
    assert_eq!(land(&first).code, Some(0));
    let second = trunk_commit(&sb, ".github/workflows/ci.yml", "RSI-1: 뒤의 커밋");
    push();
    let text = adopt();
    assert!(
        text.contains("outdated") && text.contains(&second),
        "{text}"
    );
    let run = land(&second);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(
        !run.stdout.contains(&note[..12]),
        "사이의 커밋은 검사 범위에 든다: {}",
        run.stdout
    );
    assert!(adopt().contains("violation"));
}

/// 위반이 있는 병합을 적은 뒤 깨끗한 보고가 생겨도 앞의 위반이 `rsi check`에 따로 보인다.
#[test]
fn a_later_report_keeps_the_violations_of_an_ungated_merge() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let sha = trunk_commit(&sb, ".github/workflows/ci.yml", "RSI-1: 병합");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    assert_eq!(
        sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", &sha]).code,
        Some(0)
    );
    let dev = sb.path("dev");
    sb.write(&dev.join("src/b.py"), "print(1)\n");
    sb.git_ok(&dev, &["add", "-A"]);
    sb.git_ok(&dev, &["commit", "-qm", "RSI-1: 뒤의 수정"]);
    let state = json!({"v": 1, "completions": [{"id": "msg_1", "dispatch": null, "key": "RSI-1", "role": "dev",
        "branch": "fullops/dev", "sha": head(&sb, "dev"), "sha_source": "done", "outcome": "succeeded", "received_at": 20}]});
    sb.write(&lead.join(".git/fullops/state.json"), &state.to_string());
    let run = sb.cli(&lead, &["rsi", "check", "RSI-1"]);
    assert_eq!(run.code, Some(2), "{}", said(&run));
    let want = format!(
        "앞서 적은 병합 {}: 보호 경로 변경: .github/workflows/ci.yml",
        &sha[..12]
    );
    assert!(run.stdout.contains(&want), "{}", run.stdout);
}

/// 보호 경로 면제는 사람 입력을 확인한 답(`human_turn: true`)만 받는다. 이미 적힌 면제는 다시 묻지 않는다.
#[test]
fn a_protected_path_waiver_needs_a_human_turn() {
    let sb = rsi_repo(1, false);
    let lead = sb.path("lead");
    let sha = trunk_commit(&sb, ".github/workflows/ci.yml", "RSI-1: 병합");
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let land = sb.cli(&lead, &["rsi", "land", "RSI-1", "--sha", &sha]);
    assert_eq!(land.code, Some(0), "{}", said(&land));
    let check = |human: Value| {
        let state = json!({"v": 1, "decisions": [{"id": "D001", "status": "answered", "key": "RSI-1", "question": "q",
            "asked_at": 1, "origin": "bot", "sha": sha, "expires_at": null, "answer": "진행", "decided_by": "owner",
            "via": "bot", "closed_at": 2, "human_turn": human}]});
        sb.write(&lead.join(".git/fullops/state.json"), &state.to_string());
        sb.cli(&lead, &["rsi", "check", "RSI-1", "--decision", "D001"])
    };
    let ledger = || read(&lead.join(".git/fullops/rsi/ledger.jsonl"));
    for human in [json!(false), Value::Null] {
        let run = check(human);
        assert_eq!(run.code, Some(2), "{}", said(&run));
        assert!(
            said(&run).contains("사람 입력을 확인하지 못한"),
            "{}",
            said(&run)
        );
        assert!(!ledger().contains("\"waive\""));
    }
    let run = check(json!(true));
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(ledger().contains("\"waive\""));
    // 이미 면제한 SHA는 그대로 통한다
    let run = check(json!(false));
    assert_eq!(run.code, Some(0), "{}", said(&run));
}

/// `rsi`의 사용법 오류가 권하는 명령을 그대로 실행하면 이어진다. 잘못 적은 ID를 고쳐 실행하지는 않는다.
#[test]
fn rsi_usage_errors_give_a_command_that_runs() {
    let sb = Sandbox::with(&Setup::default());
    let lead = sb.path("lead");
    let run = |args: &[&str]| sb.cli(&lead, &[&["rsi"], args].concat());
    // 거절 글에서 "바로 실행" 명령을 꺼내 그대로 실행한다
    let follow = |args: &[&str]| {
        let refused = run(args);
        assert_eq!(refused.code, Some(1), "{args:?}: {}", refused.stdout);
        let command = refused
            .stderr
            .split("바로 실행: `fullops rsi ")
            .nth(1)
            .and_then(|rest| rest.split('`').next())
            .unwrap_or_else(|| panic!("{args:?}: {}", refused.stderr))
            .to_string();
        let next = run(&command.split(' ').collect::<Vec<_>>());
        // 검사할 것이 없으면(2) `check`는 까닭을 답한다. 사용법 오류(1)로 되돌아가지 않는다
        assert_ne!(next.code, Some(1), "{command}: {}", next.stderr);
        (command, refused.stderr)
    };
    assert_eq!(follow(&["check", "A-1"]).0, "observe");
    let added = run(&[
        "add",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);

    for wrong in ["rsi-1", "RSI1", "1"] {
        assert_eq!(follow(&["check", wrong]).0, "check RSI-1");
    }
    assert_eq!(
        follow(&["check", "RSI-1", "--sha", "abc", "extra"]).0,
        "check RSI-1"
    );
    let (command, text) = follow(&["check", "A-1"]);
    assert_eq!(command, "observe RSI-1");
    assert!(text.contains("범위 검사 대상이 아닙니다"), "{text}");
    assert!(
        text.contains("사용법: fullops rsi check <ID>") && !text.contains("fullops rsi set"),
        "{text}"
    );
    assert_eq!(follow(&["check"]).0, "observe RSI-1");
    assert_eq!(follow(&["list"]).0, "observe");
    assert_eq!(follow(&["RSI-1"]).0, "observe RSI-1");
    // 상태를 바꾸는 명령은 ID를 채운 사용법만 준다
    let run = run(&["set", "RSI-1", "--status", "started"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr
            .contains("사용법: fullops rsi set RSI-1 --status <adopted|")
            && !run.stderr.contains("바로 실행"),
        "{}",
        run.stderr
    );
}

/// 한 회차를 tick → add 두 번으로 끝낸다: 넘기기와 기록이 이어지고 stdout에는 넘긴 결과 하나만 나온다.
#[test]
fn an_rsi_cycle_is_added_handed_off_and_recorded_in_one_call() {
    let sb = rsi_repo(0, true);
    let lead = sb.path("lead");
    let rsi = |args: &[&str]| sb.cli(&lead, &[&["rsi"], args].concat());
    let observed =
        || -> Value { serde_json::from_str(&rsi(&["observe", "--all", "--json"]).stdout).unwrap() };
    let add = |more: &[&str]| {
        let base = [
            "add",
            "--handoff",
            "--self",
            "--json",
            "--title",
            "t",
            "--done-when",
            "d",
        ];
        rsi(&[&base, more].concat())
    };
    let words = ["--summary", "넘겼다", "--next", "본다", "--end", "propose"];
    assert_eq!(rsi(&["tick"]).code, Some(0));

    // 고른 근거나 서술 하나가 빠지면 아무것도 적지 않고 거절한다
    let improve = ["--kind", "improve", "--hypothesis", "가설 하나"];
    let bare = add(&[&improve[..], &words].concat());
    assert_eq!(bare.code, Some(1), "{}", said(&bare));
    let short = add(&[&improve[..], &["--why", "w", "--summary", "s"]].concat());
    assert_eq!(short.code, Some(1), "{}", said(&short));
    assert_eq!(observed()["items"], json!([]));

    // 업스트림 제안은 적기만 한다
    let up = add(&[
        "--kind",
        "upstream",
        "--hypothesis",
        "다른 뜻",
        "--why",
        "w",
    ]);
    assert_eq!(up.code, Some(0), "{}", said(&up));
    let shown: Value = serde_json::from_str(&up.stdout).unwrap();
    assert_eq!(
        (shown["id"].clone(), shown["kind"].clone()),
        (json!("RSI-1"), json!("upstream"))
    );
    assert_eq!(observed()["items"][0]["status"], "proposed");

    let done = add(&[&improve[..], &["--why", "w"], &words].concat());
    assert_eq!(done.code, Some(0), "{}", said(&done));
    let out: Value = serde_json::from_str(&done.stdout).unwrap();
    assert!(out["body"].as_str().unwrap().contains("가설 하나"), "{out}");
    let now = observed();
    assert_eq!(now["items"][1]["status"], "started", "{now}");
    assert_eq!(now["records"]["missing"], Value::Null, "{now}");
    let again = rsi(&[
        "record",
        "--summary",
        "s",
        "--next",
        "n",
        "--end",
        "e",
        "--json",
    ]);
    assert!(again.stdout.contains("recorded"), "{}", said(&again));

    // 넘기기가 멈추면(회차당 하나) 제안은 남고, 끝난 이유가 달라졌으므로 기록하지 않는다
    let over = [
        "--kind",
        "improve",
        "--hypothesis",
        "셋째 생각",
        "--why",
        "w",
    ];
    let over = add(&[&over[..], &words].concat());
    assert_eq!(over.code, Some(2), "{}", said(&over));
    assert!(over.stdout.contains("edit_budget"), "{}", said(&over));
    assert!(
        over.stderr.contains("회차 기록은 적지 않았습니다"),
        "{}",
        said(&over)
    );
    assert_eq!(observed()["items"][2]["status"], "proposed");
}

/// `tick --dream`은 드리밍 차례에만 재료까지 낸다. 재료에 판단할 글이 들어 과제를 다시 묻지 않는다.
#[test]
fn tick_can_carry_the_dream_and_the_words_to_judge_by() {
    let sb = rsi_repo(0, false);
    let lead = sb.path("lead");
    let rsi = |args: &[&str]| sb.cli(&lead, &[&["rsi"], args].concat());
    let tick = |args: &[&str]| -> Value {
        let run = rsi(&[&["tick", "--json"], args].concat());
        serde_json::from_str(&run.stdout).unwrap_or_else(|_| panic!("{}", said(&run)))
    };
    for _ in 0..2 {
        let add = [
            "--title",
            "t",
            "--hypothesis",
            "같은 가설",
            "--done-when",
            "d",
        ];
        let run = rsi(&[&["add", "--kind", "improve"], &add[..]].concat());
        assert_eq!(run.code, Some(0), "{}", said(&run));
    }
    let first = tick(&["--dream"]);
    assert_eq!(first["next"], "propose", "{first}");
    assert!(
        first["dream"]["material"].is_null() && first["now"].is_i64(),
        "{first}"
    );
    let toml = lead.join(".fullops/fullops.toml");
    let text = read(&toml).replace("max_in_flight", "dream_every_cycles = 1\nmax_in_flight");
    sb.write(&toml, &text);
    sb.git_ok(&lead, &["commit", "-qam", "주기"]);
    sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    let due = tick(&["--dream"]);
    assert_eq!(due["next"], "dream", "{due}");
    let twin = &due["dream"]["material"]["duplicates"][0];
    assert_eq!(twin["hypothesis"], "같은 가설", "{due}");
    assert!(due["dream"]["material"]["premises"].is_array(), "{due}");
    let text = rsi(&["observe"]).stdout;
    assert!(text.contains("가설: 같은 가설 / 완료 조건: d"), "{text}");
}

/// `done --lint`는 통과 기록이 없을 때 검사를 돌리고, 검사가 떨어지면 전처럼 R-03으로 거절한다.
#[test]
fn done_can_run_the_missing_lint_but_not_skip_it() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "A-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "value = eval('1')\n"
{}"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let both = sb.cli(&lead, &["done", "--lint", "--no-checks", "x"]);
    assert_eq!(both.code, Some(1), "{}", said(&both));
    let bad = sb.cli(&lead, &["done", "--lint"]);
    assert_eq!(bad.code, Some(2), "{}", said(&bad));
    assert!(
        bad.stderr.contains("R-03") && bad.stderr.contains("미통과"),
        "{}",
        said(&bad)
    );
    // 문서만 남은 과제도 검사를 거친다
    sb.git_ok(&lead, &["rm", "-q", "src/a.py"]);
    sb.write(&lead.join(".fullops/docs/x.md"), "# front matter 없음\n");
    sb.git_ok(&lead, &["add", "-A"]);
    sb.git_ok(&lead, &["commit", "-qm", "문서만"]);
    let doc = sb.cli(&lead, &["done", "--lint"]);
    assert_eq!(doc.code, Some(2), "{}", said(&doc));
    assert!(
        doc.stderr.contains("DOC-003") && doc.stderr.contains("R-03"),
        "{}",
        said(&doc)
    );
    sb.git_ok(&lead, &["rm", "-q", ".fullops/docs/x.md"]);
    sb.write(&lead.join("src/a.py"), "value = 1\n");
    sb.git_ok(&lead, &["add", "-A"]);
    sb.git_ok(&lead, &["commit", "-qm", "고침"]);
    let good = sb.cli(&lead, &["done", "--lint", "--json"]);
    assert_eq!(good.code, Some(0), "{}", said(&good));
    assert!(
        serde_json::from_str::<Value>(&good.stdout).is_ok(),
        "{}",
        good.stdout
    );
}

/// lint가 부른 명령이 파일을 고치면 `done --lint`는 R-02로 거절한다(통과한 트리와 보고할 커밋이 다르다).
#[test]
fn done_with_lint_refuses_files_the_lint_changed() {
    let mut d = Driver::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    let lead = d.sb.path("lead");
    let config = json!({"schema_version": 1, "commands": [
        {"name": "fix", "run": ["git", "config", "-f", "made.cfg", "a.b", "1"]}]});
    d.sb.write(&lead.join(".fullops/config/lint.json"), &config.to_string());
    d.sb.git_ok(&lead, &["add", "-A"]);
    d.sb.git_ok(&lead, &["commit", "-qm", "검사 명령"]);
    d.sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
    steps(
        &mut d,
        &format!(
            r#"[[step]]
act = "runs_fullops"
args = ["task", "new", "--role", "dev", "--key", "A-1", "--goal", "직접 구현"]
expect = {{ verdict = "pass" }}
[[step]]
act = "file"
path = "src/a.py"
content = "value = 1\n"
{}"#,
            report("lead").replace("to_lead.md", "to_dev.md")
        ),
    );
    let run = d.sb.cli(&lead, &["done", "--lint"]);
    assert!(lead.join("made.cfg").is_file(), "{}", said(&run));
    assert_eq!(run.code, Some(2), "{}", said(&run));
    assert!(run.stderr.contains("R-02"), "{}", said(&run));
}

/// 이 세션이 맡지 않은 lead Run에는 배정하지 않는다: 다른 세션의 Run은 `--run`으로 줘도 거절하고, 주지 않으면 새 Run을 만든다.
/// `--run`으로 준 모르는 Run을 Orca가 거절하면 기록에 남기지 않는다.
#[test]
fn dispatch_does_not_use_a_run_held_by_another_session() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\n",
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let st = json!({"v": 1, "runs": [{"id": "run_old", "owner": "lead", "coordinator": "term_old", "opened_at": 5, "closed_at": null},
        {"id": "run_freed", "owner": "lead", "coordinator": null, "opened_at": 9, "closed_at": null}]});
    sb.write(
        &lead.join(".git/fullops/state.json"),
        &serde_json::to_string(&st).unwrap(),
    );
    sb.orca_rule(json!({"when": ["orchestration", "run-create"], "times": 1, "stdout": orca_shapes::run_created("run_new")}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1, "exit": 1,
                        "stdout": {"ok": false, "error": {"code": "consumer_fenced", "message": "거절"}}}));
    sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1,
                        "stdout": orca_shapes::worker_started("run_new", "ctx_n", "task_n", Some("term_n"))}));
    let window = [("ORCA_TERMINAL_HANDLE", "term_win")];
    let dispatch = ["dispatch", "A-1", "--role", "dev", "--json"];
    let given = [&dispatch[..], &["--run", "run_old"]].concat();
    let refused = sb.fullops(&lead, &given, &window, b"");
    assert!(
        refused.code == Some(2) && refused.stderr.contains("다른 세션(term_old)"),
        "{}{}",
        refused.stdout,
        refused.stderr
    );
    assert!(calls(sb, "worker-start").is_empty() && calls(sb, "run-use").is_empty());
    let unseen = [&dispatch[..], &["--run", "run_x"]].concat();
    let refused = sb.fullops(&lead, &unseen, &window, b"");
    assert!(
        refused.code != Some(0) && refused.stderr.contains("배정을 거절했다"),
        "{}",
        refused.stderr
    );
    assert_eq!(state(sb)["runs"].as_array().map(Vec::len), Some(2));
    out(&sb.fullops(&lead, &dispatch, &window, b""));
    let starts = calls(sb, "worker-start");
    assert_eq!(flag(&starts[1], "--run").as_deref(), Some("run_new"));
    assert_eq!(state(sb)["runs"][0]["coordinator"], "term_old");
    assert_eq!(state(sb)["runs"][2]["coordinator"], "term_win");
}

/// 중계가 맡은 Run은 `--run`으로 줘도 거절하고 `--take`를 권하지 않는다. 풀린 Run을 주면 Orca가 거절하고 기록은 그대로다.
#[test]
fn dispatch_refuses_a_run_of_the_relay_and_keeps_a_released_one() {
    let mut d = Driver::new(&Setup::default());
    let config = d.sb.path("lead").join(".fullops/fullops.toml");
    let text = read(&config) + "\n[decision]\nrelay = [\"orca_session_id:kooeo\"]\n";
    d.sb.write(&config, &text);
    d.sb.git_ok(&d.sb.path("lead"), &["commit", "-qam", "relay"]);
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\n",
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let st = json!({"v": 1, "runs": [
        {"id": "run_bot", "owner": "lead", "coordinator": "kooeo", "opened_at": 5, "closed_at": null},
        {"id": "run_freed", "owner": "lead", "coordinator": null, "released": 3, "opened_at": 9, "closed_at": null}]});
    sb.write(&lead.join(".git/fullops/state.json"), &st.to_string());
    sb.orca_rule(
        json!({"when": ["orchestration", "worker-start"], "times": 1, "exit": 1,
                        "stdout": orca_shapes::error("consumer_fenced", "거절")}),
    );
    let window = [("ORCA_TERMINAL_HANDLE", "term_win")];
    let on = |run: &str| {
        let args = ["dispatch", "A-1", "--role", "dev", "--run", run];
        sb.fullops(&lead, &args, &window, b"")
    };
    let bot = on("run_bot");
    assert!(
        bot.code == Some(2) && bot.stderr.contains("등록된 중계") && !bot.stderr.contains("--take"),
        "{}",
        bot.stderr
    );
    assert!(calls(sb, "worker-start").is_empty());
    let freed = on("run_freed");
    assert!(
        freed.code == Some(4) && freed.stderr.contains("배정을 거절했다"),
        "{}",
        freed.stderr
    );
    let runs = &state(sb)["runs"];
    assert_eq!(runs.as_array().map(Vec::len), Some(2));
    assert_eq!(runs[1]["released"], 3);
}

/// 이 세션이 맡은 Run과 더 늦게 연 풀린 Run이 있으면 맡은 Run에 배정한다.
#[test]
fn dispatch_uses_the_run_this_session_holds() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n[[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\n",
    );
    let sb = &d.sb;
    let lead = sb.path("lead");
    let st = json!({"v": 1, "runs": [
        {"id": "run_mine", "owner": "lead", "coordinator": "term_win", "opened_at": 5, "closed_at": null},
        {"id": "run_freed", "owner": "lead", "coordinator": null, "released": 3, "opened_at": 9, "closed_at": null}]});
    sb.write(&lead.join(".git/fullops/state.json"), &st.to_string());
    sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1,
                        "stdout": orca_shapes::worker_started("run_mine", "ctx_n", "task_n", Some("term_n"))}));
    let window = [("ORCA_TERMINAL_HANDLE", "term_win")];
    out(&sb.fullops(
        &lead,
        &["dispatch", "A-1", "--role", "dev", "--json"],
        &window,
        b"",
    ));
    let start = &calls(sb, "worker-start")[0];
    assert_eq!(flag(start, "--run").as_deref(), Some("run_mine"));
    assert!(calls(sb, "run-create").is_empty() && calls(sb, "run-use").is_empty());
}

/// 모아 둔 과제와 스스로 병합한 과제의 산출물·화면 알림도 lead에게 보이고, 모아 둔 과제 위에서 한 다음 과제의 것으로 세지 않는다.
#[test]
fn notices_reach_the_lead_for_gathered_and_auto_merged_tasks() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("api", "worker")]));
    let lead = d.sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = read(&toml).replace("auto = false", "auto = true");
    d.sb.write(
        &toml,
        &format!("{text}\n[integration]\nauto_merge_on_accept = true\n"),
    );
    d.sb.write(
        &lead.join(".fullops/docs/design-docs/ui.md"),
        "---\nid: D04\ntitle: 화면\nstatus: draft\nupdated: 2026-01-01\nowner: dev\ndescribes: [web/**]\nsummary: 화면\n---\n\n# 화면\n",
    );
    d.sb.git_ok(&lead, &["add", "-A"]);
    d.sb.git_ok(&lead, &["commit", "-qm", "설정과 산출물"]);
    d.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    d.sb.orca_rule(json!({ "when": ["terminal", "list"], "stdout": orca_shapes::terminals(&[]) }));

    let start = |d: &mut Driver, key: &str, role: &str| {
        steps(
            d,
            &format!(
                "[[step]]\nact = \"lead_dispatches\"\nkey = \"{key}\"\nrole = \"{role}\"\nexpect = {{ verdict = \"pass\" }}\n"
            ),
        );
    };
    // worker가 일하고 `done`이 낸 본문 그대로 보고한다. `done`의 출력과 `wait`의 출력을 돌려준다
    let finish = |d: &mut Driver, key: &str, role: &str, path: &str, lines: usize| {
        let report = report(role).replace(
            "구현과 확인을 마쳤다.",
            "구현과 확인을 마쳤다.\\n디자인 스킬: 없음(시험)",
        );
        let work = format!(
            "[[step]]\nact = \"worker_works\"\nrole = \"{role}\"\nkey = \"{key}\"\npath = \"{path}\"\nlines = {lines}\n{report}\
             [[step]]\nact = \"worker_lints\"\nrole = \"{role}\"\nexpect = {{ verdict = \"pass\" }}\n\
             [[step]]\nact = \"worker_finishes\"\nrole = \"{role}\"\nexpect = {{ verdict = \"pass\" }}\n"
        );
        let done = steps(d, &work).pop().unwrap().output;
        let body = done.lines().find(|l| l.starts_with("[완료]")).unwrap();
        let st = state(&d.sb);
        let mine = |x: &&Value| x["key"] == json!(key);
        let dispatch = st["dispatches"]
            .as_array()
            .unwrap()
            .iter()
            .find(mine)
            .unwrap();
        let (id, task) = (&dispatch["id"], &dispatch["task_id"]);
        let wait = format!(
            "[[step]]\nact = \"orca_sends\"\nid = \"msg_{key}\"\ndispatch = {id}\ntask = {task}\nbody = {}\n\
             [[step]]\nact = \"lead_waits\"\nno_wait = true\nexpect = {{ verdict = \"pass\" }}\n",
            json!(body)
        );
        (done.clone(), steps(d, &wait).pop().unwrap().output)
    };

    start(&mut d, "C-1", "api");
    start(&mut d, "A-1", "dev");
    let (_, waited) = finish(&mut d, "A-1", "dev", "web/app.css", 450);
    for want in [
        "A-1: 리뷰가 필요해 모아 두었습니다",
        "A-1: 확인 필요: 산출물 ui.md; 화면 견주기",
    ] {
        assert!(waited.contains(want), "{want}\n{waited}");
    }

    // 같은 역할이 모아 둔 과제 위에서 이어 한다
    start(&mut d, "B-1", "dev");
    let (done, waited) = finish(&mut d, "B-1", "dev", "src/b.py", 3);
    assert!(
        !done.contains("산출물") && !done.contains("화면"),
        "앞 과제의 것이다: {done}"
    );
    // B-1의 커밋에는 아직 리뷰하지 않은 A-1이 들어 있다: 작아도 먼저 들어가지 않는다
    assert!(waited.contains("B-1: 리뷰가 필요해 모아"), "{waited}");

    let (_, waited) = finish(&mut d, "C-1", "api", "web/c.css", 31);
    for want in [
        "뒤에서 병합한다: C-1",
        "C-1: 확인 필요: 산출물 ui.md; 화면 견주기",
    ] {
        assert!(waited.contains(want), "{want}\n{waited}");
    }
    let from = std::time::Instant::now();
    while !d
        .sb
        .cli(&lead, &["merge", "--status"])
        .stdout
        .contains("끝남")
    {
        assert!(from.elapsed().as_secs() < 60, "병합이 끝나지 않는다");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let main =
        d.sb.git_ok(&lead, &["ls-tree", "-r", "--name-only", "origin/main"]);
    assert!(main.contains("web/c.css") && !main.contains("web/app.css"));
}

/// `take_next`: 두 역할의 과제를 함께 병합하면 미리 써 둔 다음 과제가 역할마다 한 번씩 배정된다. 배정이 실패해도 병합은 끝난 것이다.
#[test]
fn next_briefs_start_once_per_landed_task_and_never_fail_the_merge() {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("app", "worker")]));
    let lead = d.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = format!("{}\n[integration]\ntake_next = true\n", read(&config));
    d.sb.write(&config, &text);
    let save = |sb: &Sandbox, message: &str| {
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-qm", message]);
        sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    };
    save(&d.sb, "설정");
    let report = |key: &str, role: &str| {
        format!(
            "[[step]]\nact = \"worker_reports\"\nkey = \"{key}\"\nrole = \"{role}\"\nexpect = {{ verdict = \"pass\" }}\n"
        )
    };
    let dispatch = DISPATCH.replace("\"dev\"", "\"app\"").replace("A-1", "B-1");
    steps(&mut d, &format!("{DISPATCH}{dispatch}"));
    // 두 역할이 일하는 동안 다음 지시서를 써 둔다
    for (key, role) in [("C-1", "dev"), ("D-1", "app")] {
        steps(
            &mut d,
            &format!("[[step]]\nact = \"lead_routes\"\nkey = \"{key}\"\nrole = \"{role}\"\n"),
        );
        let new = [
            "task",
            "new",
            "--role",
            role,
            "--key",
            key,
            "--goal",
            "다음 일",
        ];
        let run = d.sb.cli(&lead, &new);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        let add = [
            "plan",
            "add",
            key,
            "--goal",
            "다음 일",
            "--source",
            "시험",
            "--role",
            role,
        ];
        let run = d.sb.cli(&lead, &add);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        let file = lead.join(format!(".fullops/tasks/{key}/{role}.next.md"));
        let mut brief = read(&file).replace("구체적 작업과 수정할 파일", "src/next.py를 고친다");
        for name in ["목표 숫자:", "확인 명령:", "낮추지 않을 조건:", "멈출 때:"]
        {
            brief = brief.replace(name, &format!("{name} `python -V`"));
        }
        d.sb.write(&file, &brief);
    }
    save(&d.sb, "다음 지시서");
    steps(
        &mut d,
        &format!("{}{}", report("A-1", "dev"), report("B-1", "app")),
    );

    let sb = &d.sb;
    let before = calls(sb, "worker-start").len();
    sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "times": 1,
                        "stdout": orca_shapes::worker_started("run_1", "ctx_next", "task_next", Some("term_next"))}));
    sb.orca_rule(
        json!({"when": ["orchestration", "worker-start"], "times": 1, "exit": 1,
                        "stdout": orca_shapes::error("runtime_error", "시작하지 못했다")}),
    );
    let run = sb.cli(&lead, &["merge", "A-1", "B-1", "--foreground"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(
        run.stderr.contains("다음 일을 배정하지 못했습니다"),
        "{}",
        said(&run)
    );
    let starts = calls(sb, "worker-start").split_off(before);
    assert_eq!(starts.len(), 2, "{starts:?}");
    let st = state(sb);
    let landed: Vec<_> = st["completions"].as_array().into_iter().flatten().collect();
    assert!(landed.is_empty(), "{landed:?}");
    let next = st["dispatches"].as_array().unwrap().iter();
    let next: Vec<_> = next.filter(|d| d["id"] == "ctx_next").collect();
    assert_eq!(next.len(), 1);
}

const REPORTS: &str = "[[step]]\nact = \"worker_reports\"\nkey = \"A-1\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n";

fn save_state(sb: &Sandbox, st: &Value) {
    let path = sb.path("lead").join(".git/fullops/state.json");
    std::fs::write(path, st.to_string()).unwrap();
}

/// 이슈 #216의 상태: A-1의 첫 배정(ctx_1)이 보고 없이 끝나 다시 배정했고, 다시 낸 배정이 보고까지 했다.
fn redispatched_after_a_failure() -> Driver {
    let mut d = Driver::new(&roles(&[("dev", "worker"), ("app", "worker")]));
    let again = DISPATCH.replace("role = \"dev\"", "role = \"dev\"\nreason = \"lost\"");
    steps(&mut d, &format!("{DISPATCH}{again}{REPORTS}"));
    let mut st = state(&d.sb);
    let first = &mut st["dispatches"][0];
    first["started_at"] = json!(first["started_at"].as_i64().unwrap() - 100);
    save_state(&d.sb, &st);
    assert_eq!(unsettled(&d.sb), ["ctx_1"]);
    d
}

/// Orca가 그 배정을 `state`와 `liveness`로 답하게 한다.
fn orca_says(sb: &Sandbox, id: &str, state: &str, liveness: &str) {
    let mut view = orca_shapes::worker("run_1", id, "t", "term_x", false, liveness);
    view["state"] = json!(state);
    sb.orca_rule(json!({"when": ["worker-show", id], "stdout": {"ok": true, "result": view}}));
}

fn orca_mailbox(sb: &Sandbox, messages: Value) {
    let all = json!({"ok": true, "result": {"messages": messages}});
    sb.orca_rule(json!({"when": ["inbox", "run_1"], "stdout": all}));
}

fn unsettled(sb: &Sandbox) -> Vec<String> {
    let st = state(sb);
    let all = st["dispatches"].as_array().unwrap().iter();
    let open = all.filter(|d| d["settled"].is_null());
    open.map(|d| d["id"].as_str().unwrap().to_string())
        .collect()
}

/// 이슈 #216: 과제를 병합하면 실패로 끝난 그 과제의 옛 배정도 정산돼 같은 역할이 다음 과제를 받는다.
#[test]
fn merging_a_task_settles_its_failed_dispatches() {
    let mut d = redispatched_after_a_failure();
    let lead = d.sb.path("lead");
    orca_says(&d.sb, "ctx_1", "failed", "exited");
    // lead가 읽지 못한 실패 보고가 우편함에 남아 있었다
    let failed = Some("failed");
    let mail = orca_shapes::message("msg_f", "worker_done", "ctx_1", "t", "끝", "실패", failed);
    orca_mailbox(&d.sb, json!([mail]));
    let run = d.sb.cli(&lead, &["merge", "A-1", "--foreground"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    // 남은 배정이 없으니 과제도 보관된다
    let st = state(&d.sb);
    assert_eq!(
        (&st["dispatches"], &st["completions"]),
        (&json!([]), &json!([]))
    );
    // 그 실패 보고도 과제의 기록에 남고, 읽지 않은 메시지로 남지 않는다
    let mut mail = st["messages"].as_array().unwrap().iter();
    assert!(mail.all(|m| !m["acked_at"].is_null()), "{st}");
    let archive = read(&lead.join(".git/fullops/archive.jsonl"));
    let task: Value = serde_json::from_str(archive.lines().last().unwrap()).unwrap();
    assert_eq!(task["failed"].as_array().map(Vec::len), Some(1), "{task}");
    steps(&mut d, &DISPATCH.replace("A-1", "B-1"));
}

/// 이미 걸린 레포를 `settle`이나 다음 배정이 푼다. 도는 배정, 확인하지 못한 배정, 병합 뒤에 낸 배정, 다른 과제의 배정은 남긴다.
fn frees_a_stuck_repo(by_settle: bool) {
    let mut d = redispatched_after_a_failure();
    let lead = d.sb.path("lead");
    // Orca가 답하지 않는 동안 병합했다: 옛 배정은 남는다
    d.sb.orca_rule(json!({"when": ["worker-show"], "times": 1, "exit": 1, "stderr": "끊김"}));
    let run = d.sb.cli(&lead, &["merge", "A-1", "--foreground"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert_eq!(unsettled(&d.sb), ["ctx_1"]);

    // 정산하면 안 되는 배정을 더한다. 역할이 `app`이라 `dev`의 배정을 막지 않는다
    let mut st = state(&d.sb);
    let old = st["dispatches"][0].clone();
    let mut landed = st["completions"][0].clone();
    (landed["id"], landed["role"]) = (json!("msg_app"), json!("app"));
    st["completions"].as_array_mut().unwrap().push(landed);
    let kept = ["ctx_live", "ctx_dark", "ctx_later", "ctx_other"];
    for id in kept {
        let mut one = old.clone();
        (one["id"], one["role"]) = (json!(id), json!("app"));
        one["task_id"] = json!(format!("task_{id}"));
        match id {
            "ctx_later" => one["started_at"] = json!(old["started_at"].as_i64().unwrap() + 9_999),
            "ctx_other" => one["key"] = json!("Z-1"),
            _ => {}
        }
        st["dispatches"].as_array_mut().unwrap().push(one);
    }
    save_state(&d.sb, &st);
    orca_mailbox(&d.sb, json!([]));
    orca_says(&d.sb, "ctx_1", "failed", "exited");
    orca_says(&d.sb, "ctx_live", "ready", "live");
    d.sb.orca_rule(json!({"when": ["worker-show", "ctx_dark"], "exit": 1, "stderr": "끊김"}));
    orca_says(&d.sb, "ctx_later", "failed", "exited");
    orca_says(&d.sb, "ctx_other", "failed", "exited");

    if by_settle {
        let run = d.sb.cli(&lead, &["settle"]);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        let told = |id: &str| run.stderr.contains(&format!("`{id}`"));
        assert!(told("ctx_live") && told("ctx_dark"), "{}", said(&run));
        assert_eq!(unsettled(&d.sb), kept);
    }
    // 미리 보기는 아무것도 적지 않는다
    let before = state(&d.sb);
    d.sb.cli(&lead, &["dispatch", "A-1", "--role", "dev", "--dry-run"]);
    assert_eq!(state(&d.sb), before);

    steps(&mut d, &DISPATCH.replace("A-1", "B-1"));
    let mut open = unsettled(&d.sb);
    open.pop();
    assert_eq!(open, kept);
}

/// 병합에 딸린 정산은 배정마다가 아니라 통틀어 잠깐만 Orca를 기다리고, 넘으면 남겨 둔다.
#[test]
fn a_slow_orca_does_not_hold_the_merge() {
    let d = redispatched_after_a_failure();
    let mut st = state(&d.sb);
    for id in ["ctx_a", "ctx_b"] {
        let mut one = st["dispatches"][0].clone();
        one["id"] = json!(id);
        st["dispatches"].as_array_mut().unwrap().push(one);
    }
    save_state(&d.sb, &st);
    d.sb.orca_rule(json!({"when": ["worker-show"], "sleep_ms": 60_000, "stdout": {}}));
    let from = Instant::now();
    let run =
        d.sb.cli(&d.sb.path("lead"), &["merge", "A-1", "--foreground"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(from.elapsed().as_secs() < 30, "{:?}", from.elapsed());
    assert_eq!(unsettled(&d.sb), ["ctx_1", "ctx_a", "ctx_b"]);
}

#[test]
fn settle_frees_a_stuck_repo() {
    frees_a_stuck_repo(true);
}

#[test]
fn the_next_dispatch_frees_a_stuck_repo() {
    frees_a_stuck_repo(false);
}

/// `take_next`가 건너뛴 까닭은 병합이 끝났다는 메시지에도 있고, 안내대로 `task new`를 하면 미리 쓴 지시서가 인박스가 된다.
#[test]
fn a_skipped_brief_is_told_and_then_used_by_task_new() {
    let mut d = Driver::new(&Setup::default());
    let lead = d.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = format!("{}\n[integration]\ntake_next = true\n", read(&config));
    d.sb.write(&config, &text);
    let save = |sb: &Sandbox| {
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-qm", "지시서"]);
        sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    };
    save(&d.sb);
    let route = "[[step]]\nact = \"lead_routes\"\nkey = \"C-1\"\nrole = \"dev\"\n";
    steps(&mut d, &format!("{DISPATCH}{route}"));
    let new = |sb: &Sandbox, goal: &str| {
        let args = ["task", "new", "--role", "dev", "--key", "C-1", "--goal"];
        sb.cli(&lead, &[&args[..], &[goal]].concat())
    };
    assert_eq!(new(&d.sb, "다음 일").code, Some(0));
    let add = "plan add C-1 --goal 다음 --source 시험 --role dev";
    let add: Vec<&str> = add.split(' ').collect();
    assert_eq!(d.sb.cli(&lead, &add).code, Some(0));
    let file = lead.join(".fullops/tasks/C-1/dev.next.md");
    let brief = read(&file).replace("구체적 작업과 수정할 파일", "새 판을 운영에 배포한다");
    d.sb.write(&file, &brief);
    save(&d.sb);
    // 역할이 바쁜 동안 다시 만들어도 쓴 글을 덮지 않는다
    assert_eq!(new(&d.sb, "딴 목표").code, Some(2));
    assert_eq!(read(&file), brief);

    steps(&mut d, REPORTS);
    d.sb.orca_rule(
        json!({"when": ["orchestration", "send"], "stdout": {"ok": true, "result": {}}}),
    );
    let env = [("ORCA_TERMINAL_HANDLE", "term_lead")];
    let run =
        d.sb.fullops(&lead, &["merge", "A-1", "--background"], &env, b"");
    assert_eq!(run.code, Some(0), "{}", said(&run));
    let from = Instant::now();
    let told = loop {
        if let Some(call) = calls(&d.sb, "merge_ready").last() {
            break call.to_string();
        }
        assert!(from.elapsed().as_secs() < 60, "알림이 오지 않는다");
        std::thread::sleep(Duration::from_millis(200));
    };
    let why = "이어 배정하지 않은 다음 일: C-1: `배포`가 들어 있어";
    assert!(told.contains(why), "{told}");

    // 옵션이 요구하는 절이 미리 쓴 글에 없으면 아무것도 바꾸지 않고 거절한다
    let at = |sb: &Sandbox| (head(sb, "lead"), state(sb), read(&file));
    let before = at(&d.sb);
    for (option, heading) in [
        ("--deploy", "### 운영 배포 작업"),
        ("--ui", "### UI 작업의 디자인 기준과 검증"),
    ] {
        let args = "task new --role dev --key C-1 --goal 딴".split(' ');
        let args: Vec<&str> = args.chain([option]).collect();
        let run = d.sb.cli(&lead, &args);
        assert_eq!(run.code, Some(2), "{}", said(&run));
        assert!(run.stderr.contains(heading), "{}", said(&run));
        assert!(run.stderr.contains("dev.next.md`에 더해"), "{}", said(&run));
        assert_eq!(at(&d.sb), before);
        assert_eq!(d.sb.git_ok(&lead, &["status", "--porcelain"]), "");
    }
    // 절이 있으면 그대로 옮긴다
    let brief = brief.replace("## 갱신할 산출물", "### 운영 배포 작업\n\n## 갱신할 산출물");
    d.sb.write(&file, &brief);
    let args = "task new --role dev --key C-1 --goal 딴 --deploy --json";
    let args: Vec<&str> = args.split(' ').collect();
    let run = d.sb.cli(&lead, &args);
    let made = out(&run);
    assert_eq!(
        (&made["goal"], &made["ignored_goal"]),
        (&json!("다음 일"), &json!("딴"))
    );
    // 기준 커밋 줄만 새로 바뀐다
    let body = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|l| !l.starts_with("base:"));
        lines.map(str::to_string).collect()
    };
    let inbox = read(&lead.join(".fullops/inbox/to_dev.md"));
    assert_eq!(body(&inbox), body(&brief));
    assert!(!file.exists());
    let left = ["status", "--porcelain", "--", ".fullops"];
    assert_eq!(d.sb.git_ok(&lead, &left), "");

    // 배정은 한 번뿐이다
    let before = calls(&d.sb, "worker-start").len();
    let started = orca_shapes::worker_started("run_1", "ctx_c", "task_c", Some("term_c"));
    d.sb.orca_rule(json!({"when": ["orchestration", "worker-start"], "stdout": started}));
    let run = d.sb.cli(&lead, &["dispatch", "C-1", "--role", "dev"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    let next = d.sb.cli(&lead, &["dispatch", "--next"]);
    assert!(
        next.stdout.contains("받을 다음 일이 없다"),
        "{}",
        said(&next)
    );
    assert_eq!(calls(&d.sb, "worker-start").len(), before + 1);
}

/// Orca가 보낸 알림(escalation). `why`는 payload의 `(칸, 값)`이다.
fn notice(sb: &Sandbox, id: &str, why: (&str, &str)) {
    let mut message = orca_shapes::message(
        id,
        "escalation",
        "ctx_1",
        "task_1",
        "알림",
        "알림 본문",
        None,
    );
    message["payload"][why.0] = json!(why.1);
    sb.orca_mail("run_1", message);
}

/// 배정이 아직 열려 있다는 Orca의 알림은 배정을 끝내지 않고 lead에게 보인다. 같은 과제를 겹쳐 배정하면 D-10이다.
#[test]
fn a_notice_that_the_dispatch_is_still_open_does_not_settle_it() {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, DISPATCH);
    let lead = d.sb.path("lead");
    for (id, why) in [
        ("msg_1", ("stopReason", "needs-input")),
        ("msg_2", ("stopReason", "start-unconfirmed")),
        ("msg_3", ("kind", "held")),
    ] {
        notice(&d.sb, id, why);
        let waited = d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
        assert!(
            waited.stdout.contains(id) && waited.stdout.contains("알림 본문"),
            "{why:?}: {}{}",
            waited.stdout,
            waited.stderr
        );
        let st = state(&d.sb);
        assert!(st["dispatches"][0]["settled"].is_null(), "{why:?}: {st}");
    }
    let again = d.sb.cli(&lead, &["dispatch", "A-1", "--role", "dev"]);
    assert!(
        again.code == Some(2) && again.stderr.contains("FullOps[D-10]"),
        "{}{}",
        again.stdout,
        again.stderr
    );
    // worker가 죽었다는 알림은 전처럼 끝냄으로 적는다
    notice(&d.sb, "msg_4", ("stopReason", "exited"));
    d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    let st = state(&d.sb);
    assert_eq!(st["dispatches"][0]["settled"]["how"], "escalated", "{st}");
}

/// 끝난 것으로 적힌 배정의 worker가 질문하면 살아 있는 것이다: 배정을 다시 열어 D-10이 듣고, 뒤의 보고는 전처럼 받는다.
/// 그 사이 다시 배정했으면 앞 배정은 열지 않는다.
#[test]
fn a_question_reopens_a_dispatch_settled_by_an_escalation() {
    let settle_then_ask = |redispatch: bool| {
        let mut d = Driver::new(&Setup::default());
        steps(&mut d, DISPATCH);
        let lead = d.sb.path("lead");
        notice(&d.sb, "msg_1", ("stopReason", "finished"));
        d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
        assert_eq!(state(&d.sb)["dispatches"][0]["settled"]["how"], "escalated");
        if redispatch {
            steps(&mut d, &DISPATCH.replace("expect", "bare = true\nexpect"));
        }
        let ask = orca_shapes::message(
            "msg_2",
            "question",
            "ctx_1",
            "task_1",
            "질문",
            "어느 쪽?",
            None,
        );
        d.sb.orca_mail("run_1", ask);
        d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
        d
    };
    let d = settle_then_ask(false);
    let lead = d.sb.path("lead");
    let st = state(&d.sb);
    assert!(st["dispatches"][0]["settled"].is_null(), "{st}");
    let again = d.sb.cli(&lead, &["dispatch", "A-1", "--role", "dev"]);
    assert!(
        again.code == Some(2) && again.stderr.contains("FullOps[D-10]"),
        "{}{}",
        again.stdout,
        again.stderr
    );
    let done = orca_shapes::message(
        "msg_3",
        "worker_done",
        "ctx_1",
        "task_1",
        "끝",
        "[완료] A-1",
        Some("succeeded"),
    );
    d.sb.orca_mail("run_1", done);
    d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    let st = state(&d.sb);
    assert_eq!(st["dispatches"][0]["settled"]["how"], "done", "{st}");
    assert_eq!(st["completions"][0]["key"], "A-1", "{st}");

    let d = settle_then_ask(true);
    let st = state(&d.sb);
    assert_eq!(st["dispatches"][0]["settled"]["how"], "escalated", "{st}");
    assert!(st["dispatches"][1]["settled"].is_null(), "{st}");
}

/// A-1을 `task new`까지 만들고, `rounds`번 재오픈해 끝낸 자리. 돌려준 함수는 다음 재오픈을 부른다.
fn reworked(d: &mut Driver, rounds: u32) -> impl Fn(&Driver) -> Run + use<> {
    steps(
        d,
        "[[step]]\nact = \"lead_routes\"\nkey = \"A-1\"\nrole = \"dev\"\n\
         [[step]]\nact = \"lead_writes_task\"\nkey = \"A-1\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n",
    );
    // 끝난 차수의 인박스는 완료 기록이 된다
    let reopen = |d: &Driver| {
        let lead = d.sb.path("lead");
        let logs = lead.join(".fullops/tasks/A-1");
        std::fs::create_dir_all(&logs).unwrap();
        let inbox = lead.join(".fullops/inbox/to_dev.md");
        if inbox.exists() {
            let round = std::fs::read_dir(&logs).unwrap().flatten();
            let round = round.filter(|e| e.file_name().to_string_lossy().starts_with("dev.r"));
            std::fs::rename(&inbox, logs.join(format!("dev.r{}.md", round.count()))).unwrap();
        }
        let args = [
            "task", "reopen", "--role", "dev", "--key", "A-1", "--goal", "수정",
        ];
        d.sb.cli(&lead, &args)
    };
    for _ in 0..rounds {
        let run = reopen(d);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    }
    reopen
}

fn edit_state(sb: &Sandbox, edit: impl Fn(&mut Value)) {
    let mut st = state(sb);
    edit(&mut st);
    let path = sb.path("lead").join(".git/fullops/state.json");
    std::fs::write(path, st.to_string()).unwrap();
}

fn ask(sb: &Sandbox, key: &str) {
    let args = [
        "decision",
        "add",
        "--key",
        key,
        "--question",
        "거절이 되풀이된다. 어떻게 할까?",
    ];
    let run = sb.cli(&sb.path("lead"), &args);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

/// 예산(2번) 안의 재작업은 그대로 열린다. 넘으면 재작업이 시작된 뒤에 연 그 과제의 결정이 있어야 하고, 거절은 아무것도 바꾸지 않는다.
#[test]
fn reopen_over_the_budget_is_refused_without_a_decision() {
    let mut d = Driver::new(&Setup::default());
    // 재작업 전에 연 결정과 다른 과제의 결정은 세지 않는다
    ask(&d.sb, "A-1");
    edit_state(&d.sb, |st| st["decisions"][0]["asked_at"] = json!(10));
    let reopen = reworked(&mut d, 2);
    ask(&d.sb, "B-1");
    let (before, tip) = (state(&d.sb)["tasks"].clone(), head(&d.sb, "lead"));
    let run = reopen(&d);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stderr.contains("FullOps[reopen]")
            && run.stderr.contains("`fullops decision add --key A-1 "),
        "{}",
        run.stderr
    );
    assert_eq!(state(&d.sb)["tasks"], before);
    assert_eq!(head(&d.sb, "lead"), tip);
    assert!(!d.sb.path("lead").join(".fullops/inbox/to_dev.md").exists());
}

/// 결정을 열면 답이 없어도 재오픈과 배정이 되고, 과제마다 한 번이면 된다. 답을 받아 보관된 결정과,
/// 재작업의 시작 시각이 없는 옛 기록(2.17.2까지)의 결정도 센다.
#[test]
fn a_decision_reopens_the_task_for_good() {
    let mut d = Driver::new(&Setup::default());
    let reopen = reworked(&mut d, 2);
    assert_eq!(reopen(&d).code, Some(2));
    ask(&d.sb, "A-1");
    for rounds in 3..=4 {
        let run = reopen(&d);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        assert_eq!(state(&d.sb)["tasks"]["A-1"]["rounds"], rounds);
    }
    assert_eq!(state(&d.sb)["decisions"][0]["status"], "open");
    steps(
        &mut d,
        "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"fix\"\nbare = true\nexpect = { verdict = \"pass\" }\n",
    );
    // 옛 기록: 시작 시각이 없고, 결정은 이미 답을 받았다
    edit_state(&d.sb, |st| {
        st["tasks"]["A-1"]
            .as_object_mut()
            .unwrap()
            .remove("reworked_at");
        st["decisions"][0]["status"] = json!("answered");
        st["decisions"][0]["asked_at"] = json!(10);
    });
    let run = reopen(&d);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    // 오래된 결정은 보관 파일로 옮겨진다
    let kept = state(&d.sb)["decisions"][0].clone();
    let archive = d.sb.path("lead").join(".git/fullops/archive.jsonl");
    std::fs::write(archive, format!("{}\n", json!({ "decision": kept }))).unwrap();
    edit_state(&d.sb, |st| st["decisions"] = json!([]));
    let run = reopen(&d);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

/// A-1을 구현해 보고했고 그 리뷰(`ctx_3`)를 `dev`에 배정한 상태. Orca가 그 리뷰를 `says`(state, liveness)로 답한다.
fn review_after_the_report(says: (&str, &str)) -> Driver {
    let mut d = Driver::new(&Setup::default());
    steps(&mut d, &format!("{DISPATCH}{REPORTS}"));
    let (sha, lead) = (head(&d.sb, "dev"), d.sb.path("lead"));
    let copy = path_slashes(&d.sb.root.join("review-1"));
    d.sb.git_ok(&lead, &["worktree", "add", "-q", "--detach", &copy, &sha]);
    let base = head(&d.sb, "lead");
    edit_state(&d.sb, |st| {
        st["snapshots"] = json!([{"review": format!("A-1@{}", &sha[..12]), "path": copy, "head": sha, "base": base,
            "state": "active", "implementer_session": "sid-dev", "reviewer_dispatch": null, "owner": "lead", "created_at": 1, "hold": null}]);
    });
    steps(
        &mut d,
        &format!(
            "[[step]]\nact = \"lead_dispatches\"\nkey = \"A-1\"\nrole = \"dev\"\npurpose = \"review\"\nsha = \"{sha}\"\nagent = \"codex\"\nmodel = \"rm\"\neffort = \"high\"\nbare = true\nexpect = {{ verdict = \"pass\" }}\n"
        ),
    );
    orca_says(&d.sb, "ctx_3", says.0, says.1);
    orca_mailbox(&d.sb, json!([]));
    d
}

/// `ctx_3`에 대한 메일 하나를 `wait`로 받는다.
fn hears(sb: &Sandbox, id: &str, kind: &str, why: Option<(&str, &str)>) {
    let mut mail = orca_shapes::message(id, kind, "ctx_3", "task_3", "알림", "본문", None);
    if let Some((name, value)) = why {
        mail["payload"][name] = json!(value);
    }
    sb.orca_mail("run_1", mail);
    let lead = sb.path("lead");
    sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
}

/// 앞서 `orca_says`로 적은 답을 바꾼다.
fn orca_now_says(sb: &Sandbox, state: &str, liveness: &str) {
    let path = sb.orca_dir.join("script.json");
    let mut script: Value = serde_json::from_str(&read(&path)).unwrap();
    let rules = script["rules"].as_array_mut().unwrap().iter_mut();
    for rule in rules.filter(|r| r["when"][0] == "worker-show") {
        let view = &mut rule["stdout"]["result"];
        (view["state"], view["liveness"]) = (json!(state), json!(liveness));
    }
    std::fs::write(path, script.to_string()).unwrap();
}

fn merged(d: &Driver) {
    let lead = d.sb.path("lead");
    let run = d.sb.cli(&lead, &["merge", "A-1", "--foreground"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
}

/// 승인 창에서 멈춘 리뷰를 `worker-stop`으로 멈추면, 그 과제를 병합할 때 배정이 닫혀 같은 역할이 다음 과제를 받는다.
#[test]
fn a_stopped_review_does_not_lock_the_role() {
    let needs_input = Some(("stopReason", "needs-input"));
    let mut d = review_after_the_report(("stopped", "exited"));
    hears(&d.sb, "msg_r1", "escalation", needs_input);
    assert_eq!(unsettled(&d.sb), ["ctx_3"]);
    merged(&d);
    assert!(unsettled(&d.sb).is_empty());
    steps(&mut d, &DISPATCH.replace("A-1", "B-1"));

    // 질문으로 다시 열린 리뷰도 같다
    let mut d = review_after_the_report(("stopped", "exited"));
    hears(
        &d.sb,
        "msg_r1",
        "escalation",
        Some(("stopReason", "finished")),
    );
    assert!(unsettled(&d.sb).is_empty());
    hears(&d.sb, "msg_r2", "question", None);
    assert_eq!(unsettled(&d.sb), ["ctx_3"]);
    merged(&d);
    steps(&mut d, &DISPATCH.replace("A-1", "B-1"));
}

/// 살아 있거나 멈췄는지 확인되지 않은 리뷰는 닫지 않고, D-10이 칠 명령을 알린다. 멈춘 것이 확인되면 다음 배정이 푼다.
#[test]
fn a_review_that_may_be_alive_keeps_the_role() {
    let mut d = review_after_the_report(("ready", "live"));
    let (lead, dev) = (d.sb.path("lead"), d.sb.path("dev"));
    hears(
        &d.sb,
        "msg_r1",
        "escalation",
        Some(("stopReason", "needs-input")),
    );
    merged(&d);
    let refused = |d: &mut Driver| {
        steps(
            d,
            &DISPATCH.replace("A-1", "B-1").replace(
                "\"pass\"",
                "\"deny\", rule = \"D-10\", escape = \"fullops task recover --role dev --key A-1\"",
            ),
        );
        let run =
            d.sb.cli(&dev, &["task", "recover", "--role", "dev", "--key", "A-1"]);
        assert_eq!(run.code, Some(0), "{}", said(&run));
        assert!(run.stderr.contains("`ctx_3`은 남겼다"), "{}", said(&run));
        assert_eq!(unsettled(&d.sb), ["ctx_3"]);
    };
    refused(&mut d);
    // `worker-stop`이 멈췄는지 확인하지 못했다
    orca_now_says(&d.sb, "stop_unknown", "unverifiable (stop)");
    hears(&d.sb, "msg_r2", "escalation", Some(("kind", "held")));
    refused(&mut d);
    orca_now_says(&d.sb, "stopped", "exited");
    let run = d.sb.cli(&lead, &["settle"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    steps(&mut d, &DISPATCH.replace("A-1", "B-1"));
}

/// 조사 배정은 병합이 없다. 멈춘 조사 배정은 D-10이 알리는 `task recover`가 닫는다.
#[test]
fn recover_closes_a_stopped_research_dispatch() {
    let mut d = Driver::new(&Setup::default());
    let research = DISPATCH.replace("A-1", "R-1");
    let research = research.replace("expect", "purpose = \"research\"\nexpect");
    steps(&mut d, &research);
    notice(&d.sb, "msg_1", ("stopReason", "needs-input"));
    let (lead, dev) = (d.sb.path("lead"), d.sb.path("dev"));
    d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    orca_says(&d.sb, "ctx_1", "stopped", "exited");
    orca_mailbox(&d.sb, json!([]));
    let next = DISPATCH.replace("A-1", "B-1");
    let refused =
        "\"deny\", rule = \"D-10\", escape = \"fullops task recover --role dev --key R-1\"";
    steps(&mut d, &next.replace("\"pass\"", refused));
    let args = ["task", "recover", "--role", "dev", "--key", "R-1"];
    let run = d.sb.cli(&dev, &args);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(unsettled(&d.sb).is_empty(), "{}", said(&run));
    steps(&mut d, &next);
}

/// 묶음 리뷰의 배정은 역할의 워크트리가 없어 `recover`를 쓸 수 없다. 멈춘 것이 확인되면 정산이 닫는다.
#[test]
fn a_stopped_batch_review_is_settled() {
    let d = review_after_the_report(("stop_unknown", "unverifiable (stop)"));
    edit_state(&d.sb, as_batch);
    let lead = d.sb.path("lead");
    let next = "dispatch REVIEW-BATCH-2 --role reviewer --purpose review";
    let run = d.sb.cli(&lead, &next.split(' ').collect::<Vec<_>>());
    let again = "`orca orchestration worker-stop --dispatch ctx_3`를 다시";
    assert!(
        run.stderr.contains("FullOps[D-10]") && run.stderr.contains(again),
        "{}",
        said(&run)
    );
    assert_eq!(unsettled(&d.sb), ["ctx_3"]);
    orca_now_says(&d.sb, "stopped", "exited");
    let run = d.sb.cli(&lead, &["settle"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(unsettled(&d.sb).is_empty(), "{}", said(&run));
}

/// 리뷰어가 보고하고 끝났는데 lead가 아직 `wait`로 받지 않았다. 그 사이의 정산은 배정을 닫지도, 보고를 처리한 것으로 적지도 않는다.
fn an_unread_review_report_survives(edit: impl Fn(&mut Value), outcome: &str, args: &[&str]) {
    let d = review_after_the_report((outcome, "exited"));
    edit_state(&d.sb, edit);
    let done = ["worker_done", "ctx_3", "task_3", "리뷰 끝", "리뷰 본문"];
    let [kind, id, task, subject, body] = done;
    let mail = orca_shapes::message("msg_r", kind, id, task, subject, body, Some(outcome));
    orca_now_mails(&d.sb, json!([mail]));
    d.sb.orca_mail("run_1", mail);
    let lead = d.sb.path("lead");
    let ran = d.sb.cli(&lead, args);
    let (after, open) = (state(&d.sb), unsettled(&d.sb));
    let run = d.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    assert!(
        run.stdout.contains("msg_r") && run.stdout.contains("리뷰 본문"),
        "{args:?}: {}{}",
        said(&ran),
        said(&run)
    );
    // 정산은 그 보고를 적지도 않았다: 받는 것은 `wait`가 한다
    assert_eq!(open, ["ctx_3"], "{args:?}: {}", said(&ran));
    let mut mail = after["messages"].as_array().unwrap().iter();
    assert!(mail.all(|m| m["id"] != "msg_r"), "{args:?}: {after}");
    let st = state(&d.sb);
    let mut all = st["dispatches"].as_array().unwrap().iter();
    let review = all.find(|d| d["id"] == "ctx_3").unwrap();
    assert_eq!(review["settled"]["how"], "done", "{args:?}: {st}");
}

/// 앞서 `orca_mailbox`로 적은 답을 바꾼다.
fn orca_now_mails(sb: &Sandbox, messages: Value) {
    let path = sb.orca_dir.join("script.json");
    let mut script: Value = serde_json::from_str(&read(&path)).unwrap();
    let mut rules = script["rules"].as_array_mut().unwrap().iter_mut();
    let inbox = rules.find(|r| r["when"][0] == "inbox").unwrap();
    inbox["stdout"]["result"]["messages"] = messages;
    std::fs::write(path, script.to_string()).unwrap();
}

fn as_batch(st: &mut Value) {
    let review = &mut st["dispatches"][1];
    (review["key"], review["role"]) = (json!("REVIEW-BATCH-1"), json!("reviewer"));
}

/// 묶음 리뷰의 보고를 받기 전에 다른 배정(거절되는 것)이나 병합이 돌았다.
#[test]
fn an_unread_batch_review_report_survives_a_dispatch_or_a_merge() {
    let refused = ["dispatch", "Z-9", "--role", "dev"];
    an_unread_review_report_survives(as_batch, "succeeded", &refused);
    an_unread_review_report_survives(as_batch, "failed", &refused);
    let merge = ["merge", "A-1", "--foreground"];
    an_unread_review_report_survives(as_batch, "succeeded", &merge);
}

/// 같은 과제의 한 역할만 병합된 뒤에도, 병합하는 중에도 그 과제의 다른 리뷰 보고는 남는다.
#[test]
fn an_unread_review_report_survives_when_the_task_is_partly_merged() {
    let landed = |st: &mut Value| {
        let mut other = st["completions"][0].clone();
        (other["id"], other["role"]) = (json!("msg_app"), json!("app"));
        other["landed_at"] = json!(1);
        st["completions"].as_array_mut().unwrap().push(other);
    };
    let refused = ["dispatch", "Z-9", "--role", "dev"];
    an_unread_review_report_survives(landed, "succeeded", &refused);
    let merge = ["merge", "A-1", "--foreground"];
    an_unread_review_report_survives(|_| {}, "succeeded", &merge);
}

/// fullops가 스스로 연 결정(리뷰를 받을지, 한도 재배정)은 길어진 재작업을 물은 것이 아니다.
#[test]
fn a_decision_fullops_opened_itself_does_not_reopen_the_task() {
    let mut d = Driver::new(&Setup::default());
    let reopen = reworked(&mut d, 2);
    ask(&d.sb, "A-1");
    let own = |st: &mut Value, question: &str, options: Value, sha: Value| {
        let one = &mut st["decisions"][0];
        (one["question"], one["options"], one["sha"]) = (json!(question), options, sha);
    };
    let sha = json!(head(&d.sb, "lead"));
    let review = "A-1 1234567: 독립 리뷰를 진행할까요? 판정 사유: 큰 변경";
    let answers = json!(["진행", "생략"]);
    edit_state(&d.sb, |st| own(st, review, answers.clone(), sha.clone()));
    assert_eq!(reopen(&d).code, Some(2));
    edit_state(&d.sb, |st| {
        own(st, "A-1 한도 재배정 2회 초과", json!([]), Value::Null)
    });
    assert_eq!(reopen(&d).code, Some(2));
    // lead가 연 것은 취소했어도 센다
    ask(&d.sb, "A-1");
    edit_state(&d.sb, |st| st["decisions"][1]["status"] = json!("dropped"));
    let run = reopen(&d);
    assert_eq!(run.code, Some(0), "{}", said(&run));
}

/// `done`은 그 통과가 `paths`를 어디부터 견줬는지(`paths_from`)를 보고에 남긴다. 병합의 M-05가 본다.
#[test]
fn done_reports_where_the_paths_scope_began() {
    let mut d = Driver::new(&Setup::default());
    steps(
        &mut d,
        &format!(
            "{DISPATCH}[[step]]\nact = \"worker_works\"\nrole = \"dev\"\nkey = \"A-1\"\n{}\
             [[step]]\nact = \"worker_lints\"\nrole = \"dev\"\nexpect = {{ verdict = \"pass\" }}\n",
            report("dev"),
        ),
    );
    let dev = fullops_store::discover(&d.sb.path("dev")).unwrap().unwrap();
    let path = dev.lint_dir().join("pass.json");
    let mut pass: Value = serde_json::from_str(&read(&path)).unwrap();
    pass["paths_from"] = json!(head(&d.sb, "lead"));
    pass["whole"] = json!(false);
    fullops_store::write_json(&path, &pass).unwrap();
    steps(
        &mut d,
        "[[step]]\nact = \"worker_finishes\"\nrole = \"dev\"\nexpect = { verdict = \"pass\" }\n",
    );
    let reported = &state(&d.sb)["dispatches"][0]["reported"];
    assert!(reported["lint_head"].is_string(), "{reported}");
    assert_eq!(reported["paths_from"], pass["paths_from"], "{reported}");
    assert_eq!(reported["recheck_from"], pass["base"], "{reported}");
    // 통과 기록이 사라진 뒤 다시 보고해도 앞서 적은 것이 남는다
    std::fs::remove_file(&path).unwrap();
    let run = d.sb.cli(&d.sb.path("dev"), &["done"]);
    let reported = &state(&d.sb)["dispatches"][0]["reported"];
    assert_eq!(reported["paths_from"], pass["paths_from"], "{}", said(&run));
    assert_eq!(reported["recheck_from"], pass["base"], "{}", said(&run));
}
