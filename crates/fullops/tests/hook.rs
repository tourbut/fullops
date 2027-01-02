//! 묶음 B(hook)의 통합 시험: 빌드한 바이너리를 실제 hook처럼 돌린다.
//! 시나리오 파일(`scenarios/*.toml`)이 주력이고, 동사로 적을 수 없는 것(계약 표본 그대로의 입력, 깨진 stdin, 병렬 경합,
//! 살아 있는 대기 표식, 무작위 이름의 리뷰 사본, 여러 경우를 한 상태에서 잇는 Stop 규칙)만 여기서 직접 본다.

use fullops_core::model::*;
use fullops_testkit::{Sandbox, Setup, orca_shapes, run_scenario, scenario};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

/// 묶음 B가 맡은 시나리오 파일(설계 18.2절 표의 "시나리오" 칸). 이름은 `<ID 소문자>[-<경우>].toml`이다.
const OWNED: &[&str] = &[
    "a1", "a2", "a3", "a4", "b1", "b2", "b3", "b4", "b5", "b6", "c1", "c2", "c3", "c4", "c5", "d7",
    "e1", "e2", "e3", "e4", "e5", "f1", "f2", "g1", "g2", "g4", "h1", "h2", "h3", "i1", "i2", "i3",
    "i4", "j1", "j2", "j3", "k1", "k2", "k3", "m1", "m2", "n1", "o1", "o2", "o3", "o4", "o5", "q7",
    "q8", "r1", "r5", "r7",
];

fn owned_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(scenarios_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "toml"))
        .filter(|path| {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let id = stem.split('-').next().unwrap();
            OWNED.contains(&id)
        })
        // 하나만 다시 돌릴 때: FULLOPS_SCENARIO=i2,j1
        .filter(|path| {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            std::env::var("FULLOPS_SCENARIO")
                .map_or(true, |only| only.split(',').any(|o| o == stem))
        })
        .collect();
    files.sort();
    files
}

#[test]
fn owned_scenarios_pass() {
    let files = owned_files();
    // 맡은 ID마다 파일이 하나 이상 있다
    for id in OWNED {
        let has = files.iter().any(|f| {
            let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
            stem.split('-').next() == Some(id)
        });
        let filtered = std::env::var_os("FULLOPS_SCENARIO").is_some();
        assert!(has || filtered, "시나리오 {id}의 파일이 없다");
    }
    // 시나리오마다 임시 레포를 만들므로 여럿을 함께 돌린다
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(files.len().div_ceil(6).max(1))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .filter_map(|path| {
                            let loaded = scenario::load(path).and_then(|s| run_scenario(&s));
                            loaded.err().map(|e| format!("{}: {e}", path.display()))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// 규칙 ID마다 걸림 시나리오가 있다: 맡은 시나리오의 `expect.rule`과 여기 시험이 직접 보는 것을 합친다.
#[test]
fn every_rule_has_a_hit_scenario() {
    let mut expected: Vec<String> = Vec::new();
    for path in owned_files() {
        let scenario = scenario::load(&path).unwrap();
        for step in &scenario.steps {
            // 묶음을 합친 뒤에는 건너뛰는 단계가 없다: 걸림은 실제로 실행된 단계만 센다
            assert!(step.pending.is_none(), "{}: 보류 단계", path.display());
            expected.extend(step.expect.as_ref().and_then(|e| e.rule.clone()));
        }
    }
    // 안내·효과 규칙은 출력에 ID가 없다. 그 걸림은 아래 시험과 시나리오의 escape 단언이 본다
    let by_effect = [
        "S-00", "S-01", "S-02", "S-03", "S-04", "S-05", "S-06", "P-00", "P-01", "P-02", "P-03",
        "T-11", "T-12", "T-13", "F-01",
    ];
    // 질문 카드는 Claude Code에만 있는 도구라 시나리오의 동사가 없다. `question_cards_become_open_decisions`가 직접 본다
    let by_card = ["T-14", "T-15", "T-16"];
    // RSI 기록 폴더는 Git 공용 디렉터리라 시나리오의 파일 동사가 닿지 않는다. `rsi_brakes_and_records_are_out_of_reach`가 직접 본다
    let by_rsi = ["T-17", "T-18"];
    // 실제 삭제를 부르지 않도록 `destructive_cleanup_is_refused`가 직접 본다
    // 실제 강제 push·reset을 부르지 않도록 `risky_git_is_refused_to_workers`가 직접 본다
    // 실제 배포·공개를 부르지 않도록 `outward_commands_need_a_human_approval`이 직접 본다
    // T-22는 `tool_calls_cannot_forge_a_human`이 직접 본다
    let by_shell = ["T-19", "T-20", "T-21", "T-22"];
    for rule in fullops_core::rules::RULES {
        assert!(
            expected.iter().any(|id| id == rule.id)
                || by_effect.contains(&rule.id)
                || by_card.contains(&rule.id)
                || by_rsi.contains(&rule.id)
                || by_shell.contains(&rule.id),
            "{}의 걸림 시나리오가 없다",
            rule.id
        );
    }
}

// ── 아래는 동사로 적을 수 없는 것을 직접 본다 ─────────────────────

fn fixture(host: &str, name: &str) -> Value {
    let dir = scenarios_dir().join("fixtures/host");
    let text = std::fs::read_to_string(dir.join(host).join(name))
        .unwrap_or_else(|e| panic!("{host}/{name}: {e}"));
    serde_json::from_str(&text).unwrap()
}

/// 표본의 자리 채움 경로를 시험 폴더로 바꾼다.
fn at(mut input: Value, cwd: &Path) -> Value {
    if input.get("cwd").is_some() {
        input["cwd"] = json!(cwd);
    }
    if input.get("workspacePaths").is_some() {
        input["workspacePaths"] = json!([cwd]);
    }
    input
}

/// 글자를 지운 JSON의 뼈대. 출력 표본과 필드 구성이 같은지 볼 때 쓴다.
fn shape(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), shape(v))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(shape).collect()),
        Value::String(_) => json!(""),
        other => other.clone(),
    }
}

struct Hooks {
    sb: Sandbox,
}

impl Hooks {
    fn new(setup: &Setup) -> Self {
        Self {
            sb: Sandbox::with(setup),
        }
    }

    /// `fullops hook <args>`에 입력을 넣고 stdout의 JSON을 돌려준다. 종료 코드는 항상 0이고 stderr는 비어 있다.
    fn call(&self, args: &[&str], env: &[(&str, &str)], input: &Value) -> Value {
        let args: Vec<&str> = std::iter::once("hook")
            .chain(args.iter().copied())
            .collect();
        let run = self
            .sb
            .fullops(&self.sb.home, &args, env, input.to_string().as_bytes());
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""), "{args:?}");
        serde_json::from_str(&run.stdout)
            .unwrap_or_else(|e| panic!("{args:?}: {e}: {}", run.stdout))
    }

    /// 표본 하나를 그 호스트의 등록 인자로 넣는다.
    fn sample(&self, host: &str, name: &str, who: &str, edit: impl FnOnce(&mut Value)) -> Value {
        let mut input = at(fixture(host, name), &self.sb.path(who));
        edit(&mut input);
        let event = match name {
            n if n.starts_with("session_start") => "SessionStart",
            n if n.starts_with("pre_tool_use") => "PreToolUse",
            _ => "Stop",
        };
        let args: Vec<&str> = if host == "agy" {
            vec![host, "--event", event]
        } else {
            vec![host]
        };
        self.call(&args, &[], &input)
    }

    /// Claude Code 모양의 이벤트 하나.
    fn claude(
        &self,
        who: &str,
        sid: &str,
        event: &str,
        more: Value,
        env: &[(&str, &str)],
    ) -> Value {
        let mut input =
            json!({"hook_event_name": event, "session_id": sid, "cwd": self.sb.path(who)});
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.call(&["claude"], env, &input)
    }

    fn stop(&self, who: &str, sid: &str, env: &[(&str, &str)]) -> Value {
        self.claude(who, sid, "Stop", json!({}), env)
    }

    fn prompt(&self, who: &str, sid: &str, text: &str) -> Value {
        self.claude(who, sid, "UserPromptSubmit", json!({"prompt": text}), &[])
    }

    fn bash(&self, who: &str, sid: &str, command: &str) -> Value {
        let more = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        self.claude(who, sid, "PreToolUse", more, &[])
    }

    fn repo(&self, who: &str) -> fullops_store::Repo {
        fullops_store::discover(&self.sb.path(who))
            .unwrap()
            .unwrap()
    }

    fn set_state(&self, state: Value) {
        let state: State = serde_json::from_value(state).expect("state 형식");
        fullops_store::update_state(&self.repo("lead"), fullops_store::CLI_WAIT, None, |s| {
            *s = state
        })
        .unwrap();
    }

    /// 완료 기록(`archive.jsonl`)에 남은 과제.
    fn recorded(&self) -> Vec<String> {
        let landed = fullops_store::archive_landed(&self.repo("lead"));
        let keys = landed.yes().unwrap().into_keys();
        keys.map(|key| key.to_string()).collect()
    }

    fn state(&self) -> State {
        fullops_store::read_state(&self.repo("lead")).yes().unwrap()
    }

    fn head(&self, who: &str) -> String {
        self.sb.git_ok(&self.sb.path(who), &["rev-parse", "HEAD"])
    }

    fn commit(&self, who: &str, path: &str, text: &str) -> String {
        let dir = self.sb.path(who);
        self.sb.write(&dir.join(path), text);
        self.sb.git_ok(&dir, &["add", "-A"]);
        self.sb.git_ok(&dir, &["commit", "-q", "-m", "시험 커밋"]);
        self.head(who)
    }

    fn orca(&self, when: &[&str], stdout: Value) {
        self.sb.orca_rule(json!({"when": when, "stdout": stdout}));
    }

    fn orca_calls(&self, word: &str) -> Vec<Value> {
        let has = |call: &Value| call["argv"].as_array().unwrap().iter().any(|a| a == word);
        self.sb.orca_calls().into_iter().filter(has).collect()
    }
}

fn reason(out: &Value) -> &str {
    out["reason"]
        .as_str()
        .or(out["hookSpecificOutput"]["permissionDecisionReason"].as_str())
        .or(out["systemMessage"].as_str())
        .unwrap_or_default()
}

fn dispatch(id: &str, run: &str, terminal: &str, worktree: &Path, more: Value) -> Value {
    let mut d = json!({
        "id": id, "request": "req_0000000000000001", "task_id": format!("task_{id}"), "run": run,
        "key": "A-1", "role": "dev", "purpose": "build",
        "tuple": {"agent": "claude", "model": "m", "effort": "medium"},
        "terminal": terminal, "worktree": path_text(worktree), "session_mode": "fresh", "started_at": 10,
    });
    d.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    d
}

fn run_of(id: &str, owner: &str, coordinator: Option<&str>) -> Value {
    json!({"id": id, "owner": owner, "coordinator": coordinator, "opened_at": 5, "closed_at": null})
}

const PREAMBLE: &str = "You are a dispatched worker.\n  orca orchestration send --type worker_done --task-id task_9 --dispatch-id ctx_9 --outcome succeeded\n=== TASK ===\nTask key: A-1";

#[test]
fn t03_spares_a_shell_terminal_the_lead_opened() {
    // #69: 배정 기록에 없는 handle의 셸 명령은 통과, worker 터미널과 handle 없는 send는 거부
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", None)],
        "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({}))]}));
    let long = "--text 'uname -a && df -h && free -m && uptime'";
    let send = |to: &str| h.bash("lead", "lead", &format!("orca terminal send {to} {long}"));
    assert_eq!(send("--terminal term_sh"), json!({}));
    assert!(reason(&send("--terminal term_w")).starts_with("FullOps[T-03]: "));
    let out = send("");
    assert!(
        reason(&out).starts_with("FullOps[T-03]: ") && reason(&out).contains("--terminal <handle>"),
        "{out}"
    );
}

#[test]
fn sample_inputs_follow_the_output_table() {
    let h = Hooks::new(&Setup::default());
    let out_dir = scenarios_dir().join("fixtures/host");
    let expected = |path: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(out_dir.join(path)).unwrap()).unwrap()
    };
    let same_shape =
        |out: &Value, path: &str| assert_eq!(shape(out), shape(&expected(path)), "{path}: {out}");
    let pass = json!({});
    let inbox = ".fullops/inbox/to_dev.md";
    let live = orca_shapes::worker(
        "run_1",
        "ctx_2a3b4c5d6e7f",
        "task_1a2b3c4d5e6f",
        "term_1",
        false,
        "live",
    );
    h.orca(
        &["orchestration", "worker-show"],
        json!({"ok": true, "result": live}),
    );
    h.orca(
        &["orchestration", "send"],
        json!({"ok": true, "result": {}}),
    );
    let worker_start = |input: &mut Value| {
        input["tool_input"]["command"] = json!("orca orchestration worker-start --spec x");
    };

    // Claude Code
    let out = h.sample("claude", "session_start.startup.json", "dev", |_| {});
    same_shape(&out, "output/context.session_start.json");
    let text = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("worker `dev`") && !text.contains("pstack") && !text.contains("caveman"));
    assert!(text.chars().count() <= 9000);
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "SessionStart");
    same_shape(
        &h.sample("claude", "session_start.fork.json", "dev", |_| {}),
        "output/context.session_start.json",
    );
    assert_eq!(
        h.sample("claude", "session_start.resume.json", "dev", |_| {}),
        pass
    );
    let out = h.sample(
        "claude",
        "pre_tool_use.bash_worker_start.json",
        "dev",
        |_| {},
    );
    same_shape(&out, "output/deny.pre_tool_use.json");
    assert!(
        reason(&out).starts_with("FullOps[T-01]: ")
            && reason(&out).contains(" 다음: `fullops dispatch <KEY>`")
    );
    for name in [
        "pre_tool_use.bash.json",
        "pre_tool_use.edit.json",
        "pre_tool_use.write.json",
        "pre_tool_use.agent.json",
        "stop.json",
        "stop.continued.json",
    ] {
        assert_eq!(h.sample("claude", name, "dev", |_| {}), pass, "{name}");
    }
    // PowerShell 도구: 지시서 경로를 실은 terminal send
    let out = h.sample("claude", "pre_tool_use.powershell.json", "dev", |_| {});
    assert!(reason(&out).starts_with("FullOps[T-02]: "), "{out}");
    // Windows의 file_path는 역슬래시 절대 경로다
    let out = h.sample(
        "claude",
        "pre_tool_use.write_windows.json",
        "dev",
        |input| {
            let path = h.sb.path("dev").join(inbox);
            input["tool_input"]["file_path"] = json!(
                path.to_string_lossy()
                    .replace('/', std::path::MAIN_SEPARATOR_STR)
            );
        },
    );
    assert!(
        reason(&out).starts_with("FullOps[T-05]: ") && reason(&out).contains("fullops task new"),
        "{out}"
    );
    // 서브에이전트 안의 호출(agent_id)도 같은 규칙을 탄다
    let out = h.sample(
        "claude",
        "pre_tool_use.bash_in_subagent.json",
        "dev",
        worker_start,
    );
    assert!(reason(&out).starts_with("FullOps[T-01]: "));
    // 배정 프롬프트: dispatch가 묶이고 보고 없는 종료가 막힌다
    assert_eq!(
        h.sample(
            "claude",
            "user_prompt_submit.orca_dispatch.json",
            "dev",
            |_| {}
        ),
        pass
    );
    let sid = SessionId::new("11111111-2222-4333-8444-555555555555").unwrap();
    let bound = fullops_store::read_session(&h.repo("dev"), &sid)
        .yes()
        .flatten()
        .unwrap();
    let bound = bound.dispatch.unwrap();
    assert_eq!(
        (bound.id.as_str(), bound.task.as_deref(), bound.bound_by),
        (
            "ctx_2a3b4c5d6e7f",
            Some("task_1a2b3c4d5e6f"),
            BoundBy::Preamble
        )
    );
    let out = h.sample("claude", "stop.json", "dev", |_| {});
    same_shape(&out, "output/block.stop.json");
    assert!(reason(&out).starts_with("FullOps[X-03]: ") && reason(&out).contains("fullops done"));
    same_shape(
        &h.sample("claude", "stop.json", "dev", |_| {}),
        "output/warn.json",
    );
    // StopFailure: escalation은 dispatch당 한 번이고 본문에 종류와 글이 있다
    for _ in 0..2 {
        assert_eq!(
            h.sample("claude", "stop_failure.rate_limit.json", "dev", |_| {}),
            pass
        );
    }
    let sent = h.orca_calls("send");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let argv: Vec<&str> = sent[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let after = |flag: &str| argv[argv.iter().position(|a| *a == flag).unwrap() + 1];
    assert_eq!(after("--type"), "escalation");
    assert!(after("--subject").starts_with("[fullops:limit]"));
    assert_eq!(
        after("--body"),
        "rate_limit: 429 Too Many Requests. Task task_1a2b3c4d5e6f, Dispatch ctx_2a3b4c5d6e7f."
    );
    assert_eq!(
        (after("--dispatch-id"), after("--task-id")),
        ("ctx_2a3b4c5d6e7f", "task_1a2b3c4d5e6f")
    );

    // Codex
    let out = h.sample("codex", "session_start.startup.json", "dev", |_| {});
    same_shape(&out, "output/context.session_start.json");
    let text = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("(`spawn_agent`)") && !text.contains("pstack"));
    same_shape(
        &h.sample("codex", "pre_tool_use.bash.json", "dev", |_| {}),
        "output/deny.pre_tool_use.json",
    );
    let out = h.sample("codex", "pre_tool_use.apply_patch_add.json", "dev", |_| {});
    assert!(reason(&out).starts_with("FullOps[T-05]: "), "{out}");
    for name in [
        "pre_tool_use.apply_patch_update.json",
        "pre_tool_use.spawn_agent.json",
        "stop.json",
        "user_prompt_submit.human.json",
    ] {
        assert_eq!(h.sample("codex", name, "dev", |_| {}), pass, "{name}");
    }

    // grok: 닿지 않는 안내 대신 사용자에게 한 줄
    let out = h.sample("grok", "session_start.new.json", "dev", |_| {});
    same_shape(&out, "grok/output/warn.json");
    assert!(
        out["systemMessage"]
            .as_str()
            .unwrap()
            .contains("fullops status")
    );
    same_shape(
        &h.sample(
            "grok",
            "pre_tool_use.run_terminal_command_worker_start.json",
            "dev",
            |_| {},
        ),
        "grok/output/deny.pre_tool_use.json",
    );
    let to_inbox = |input: &mut Value| {
        let path = json!(h.sb.path("dev").join(inbox));
        input["tool_input"]["file_path"] = path.clone();
        input["toolInput"]["file_path"] = path;
    };
    let out = h.sample("grok", "pre_tool_use.write.json", "dev", to_inbox);
    assert!(reason(&out).starts_with("FullOps[T-05]: "), "{out}");
    // 잘린 입력으로는 판정하지 않는다
    let out = h.sample("grok", "pre_tool_use.write.json", "dev", |input| {
        to_inbox(input);
        input["toolInputTruncated"] = json!(true);
    });
    assert_eq!(out, pass);
    for name in [
        "pre_tool_use.run_terminal_command.json",
        "pre_tool_use.spawn_subagent.json",
        "pre_tool_use.search_replace.json",
        "pre_tool_use.run_terminal_command_in_subagent.json",
        "stop.session_end.json",
        "user_prompt_submit.human.json",
        "user_prompt_submit.orca_dispatch.json",
    ] {
        assert_eq!(h.sample("grok", name, "dev", |_| {}), pass, "{name}");
    }
    same_shape(
        &h.sample("grok", "stop.json", "dev", |_| {}),
        "grok/output/block.stop.json",
    );
    // 한 번 막은 뒤의 통과는 조용하다
    assert_eq!(h.sample("grok", "stop.json", "dev", |_| {}), pass);
    assert_eq!(
        h.sample("grok", "stop_failure.rate_limit.json", "dev", |_| {}),
        pass
    );
    assert_eq!(h.orca_calls("send").len(), 2);

    // agy: 통과에도 decision이 있다
    let ask = json!({"decision": "ask"});
    let out = h.sample("agy", "session_start.json", "dev", |_| {});
    same_shape(&out, "agy/output/context.session_start.json");
    let text = out["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("worker `dev`")
            && text.contains("(`invoke_subagent`)")
            && !text.contains("pstack")
    );
    for name in [
        "pre_tool_use.run_command.json",
        "pre_tool_use.invoke_subagent.json",
        "pre_tool_use.replace_file_content.json",
    ] {
        assert_eq!(h.sample("agy", name, "dev", |_| {}), ask, "{name}");
    }
    let out = h.sample("agy", "pre_tool_use.write_to_file.json", "dev", |input| {
        input["toolCall"]["args"]["TargetFile"] = json!(h.sb.path("dev").join(inbox));
    });
    same_shape(&out, "agy/output/deny.pre_tool_use.json");
    assert!(reason(&out).starts_with("FullOps[T-05]: "));
    // agy CLI의 실제 도구(write_file·edit_file)도 같은 경로 규칙에 걸린다(2026-11-15 실환경 점검에서 통과하던 것).
    // 수정은 바뀐 뒤 글을 알아야 판정하므로 과제명 파일을 먼저 둔다(내용 `hello`가 fixture의 Target이다)
    h.sb.write(
        &h.sb.path("dev").join(".fullops/inbox/A-1.md"),
        "hello
",
    );
    for (name, field) in [
        ("pre_tool_use.write_file.json", "Path"),
        ("pre_tool_use.edit_file.json", "Path"),
    ] {
        let out = h.sample("agy", name, "dev", |input| {
            input["toolCall"]["args"][field] =
                json!(h.sb.path("dev").join(".fullops/inbox/A-1.md"));
        });
        assert_eq!(out["decision"], "deny", "{name}");
        assert!(reason(&out).starts_with("FullOps[T-05]: "), "{name}");
    }
    let out = h.sample("agy", "pre_tool_use.run_command.json", "dev", |input| {
        input["toolCall"]["args"]["CommandLine"] =
            json!("orca orchestration worker-start --spec x");
    });
    assert_eq!(out["decision"], "deny");
    assert_eq!(
        h.sample("agy", "stop.user_canceled.json", "dev", |_| {}),
        json!({"decision": ""})
    );
    assert_eq!(
        h.sample("agy", "stop.json", "dev", |_| {}),
        json!({"decision": ""})
    );
    // preamble이 든 lastUserInput: 그 호출에서 dispatch가 묶이고 지문을 쓴다
    assert_eq!(
        h.sample(
            "agy",
            "pre_tool_use.run_command_orca_dispatch.json",
            "dev",
            |_| {}
        ),
        ask
    );
    let agy = SessionId::new("ec33ebf9-0cba-4100-8142-c61503f6c587").unwrap();
    let session_file = h.repo("dev").session_path(&agy);
    let session = fullops_store::read_session(&h.repo("dev"), &agy)
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(
        session.dispatch.as_ref().unwrap().id.as_str(),
        "ctx_2a3b4c5d6e7f"
    );
    assert_eq!(
        (session.prompt_fp.as_ref().map(String::len), session.host),
        (Some(16), HostId::Agy)
    );
    // 같은 입력으로 더 불러도 세션 파일을 다시 쓰지 않는다
    let before = std::fs::read(&session_file).unwrap();
    for _ in 0..2 {
        assert_eq!(
            h.sample(
                "agy",
                "pre_tool_use.run_command_orca_dispatch.json",
                "dev",
                |_| {}
            ),
            ask
        );
    }
    assert_eq!(std::fs::read(&session_file).unwrap(), before);
    let keep = |input: &mut Value| input["lastUserInput"] = session_input();
    fn session_input() -> Value {
        fixture("agy", "pre_tool_use.run_command_orca_dispatch.json")["lastUserInput"].clone()
    }
    let out = h.sample("agy", "stop.json", "dev", keep);
    same_shape(&out, "agy/output/block.stop.json");
    assert!(out["decision"] == "continue" && reason(&out).starts_with("FullOps[X-03]: "));
    assert_eq!(
        h.sample("agy", "stop.json", "dev", keep),
        json!({"decision": ""})
    );
    // 오류로 끝난 Stop은 F-01을 돌리고 Stop의 통과 글을 낸다
    assert_eq!(
        h.sample("agy", "stop.error.json", "dev", keep),
        json!({"decision": ""})
    );
    let sent = h.orca_calls("send");
    assert_eq!(sent.len(), 3);
    assert!(sent[2]["argv"].as_array().unwrap().iter().any(|a| {
        a.as_str()
            .is_some_and(|a| a.starts_with("error: RESOURCE_EXHAUSTED: quota exceeded. Task "))
    }));

    // 본문(프롬프트, 명령, 오류 글)은 어떤 상태 파일에도 없다
    let mut stack = vec![h.sb.path("lead").join(".git")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.components().any(|c| c.as_os_str() == "fullops") {
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                for body in [
                    "dispatched worker",
                    "Too Many Requests",
                    "worker-start",
                    "RESOURCE_EXHAUSTED",
                ] {
                    assert!(!text.contains(body), "{}에 본문이 있다", path.display());
                }
            }
        }
    }
}

#[test]
fn lead_stop_rules_follow_state() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let handle = [("ORCA_AGENT_SESSION_ID", "term_lead")];
    h.claude(
        "lead",
        "owner",
        "SessionStart",
        json!({"source": "startup"}),
        &handle,
    );
    h.claude(
        "lead",
        "other",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );

    // I2: worker 실행 중. Run을 연 세션(세션 핸들이 coordinator)은 통과, 그 밖은 X-05 (b)
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", Some("term_lead"))],
        "dispatches": [dispatch("ctx_1", "run_1", "term_1", &dev, json!({}))]}));
    assert_eq!(h.stop("lead", "owner", &handle), json!({}));
    let out = h.stop("lead", "other", &[]);
    assert!(
        reason(&out).starts_with("FullOps[X-05]: ")
            && reason(&out).contains("fullops wait --run run_1"),
        "{out}"
    );
    assert!(reason(&h.stop("lead", "other", &[])).starts_with("FullOps: [X-05]"));
    // 백그라운드 대기가 살아 있으면 통과한다. 백그라운드 명령이 세션을 깨우지 않는 호스트(Codex)는 그래도 막는다
    let waiter = Waiter {
        pid: 1,
        sid: None,
        heartbeat: fullops_store::now(),
    };
    let run_1 = RunId::new("run_1").unwrap();
    fullops_store::write_json(&h.repo("lead").waiter_path(&run_1), &waiter).unwrap();
    h.prompt("lead", "other", "다음");
    assert_eq!(h.stop("lead", "other", &[]), json!({}));
    let codex =
        json!({"hook_event_name": "Stop", "session_id": "codex-lead", "cwd": h.sb.path("lead")});
    assert!(reason(&h.call(&["codex"], &[], &codex)).starts_with("FullOps[X-05]: "));

    // T-11: lead의 날것 check 앞에서 미리 본다
    assert_eq!(
        h.bash("lead", "other", "orca orchestration check --run run_1"),
        json!({})
    );
    let peeks = h.orca_calls("check");
    assert!(
        peeks.len() == 1
            && peeks[0]["argv"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == "--peek")
    );
    // T-12: fullops를 부르면 current.json을 쓴다
    assert_eq!(h.bash("lead", "other", "fullops status"), json!({}));
    let current = fullops_store::read_current(&h.repo("lead"))
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(current.sid.as_str(), "other");

    // I4·J1: 구현 보고와 리뷰 보고가 미처리로 남았다
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let message = |id: &str, dispatch: &str| {
        json!({"id": id, "delivery": null, "run": "run_1", "type": "worker_done",
        "dispatch": dispatch, "received_at": 20, "acked_at": null})
    };
    let completion = json!({"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
        "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20});
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", Some("term_lead"))],
        "dispatches": [
            dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
            dispatch("ctx_2", "run_1", "term_2", &dev, json!({"purpose": "review", "settled": done})),
        ],
        "completions": [completion],
        "messages": [message("msg_1", "ctx_1"), message("msg_2", "ctx_2")]}));
    let out = h.stop("lead", "owner", &handle);
    let text = reason(&out);
    assert!(
        text.starts_with("FullOps[X-05]: ") && text.contains("A-1(msg_1)"),
        "{text}"
    );
    assert!(
        text.contains("fullops wait --run run_1 --ack msg_2 --no-wait")
            && text.contains("fullops merge")
    );
    assert!(
        text.contains("함께 남은 것: X-06 미통합 완료 보고"),
        "{text}"
    );
    // 처리 표시 뒤에는 X-06만 남고 끝낼 때마다 막는다(J3). Run은 닫힌다
    let ack_all = |h: &Hooks| {
        fullops_store::update_state(&h.repo("lead"), fullops_store::CLI_WAIT, None, |s| {
            s.messages.iter_mut().for_each(|m| m.acked_at = Some(30));
        })
        .unwrap()
    };
    ack_all(&h);
    for _ in 0..3 {
        let out = h.stop("lead", "owner", &handle);
        assert!(
            reason(&out).starts_with("FullOps[X-06]: ") && reason(&out).contains("병합 남음"),
            "{out}"
        );
        assert!(reason(&out).contains("fullops merge <KEY>"));
    }
    assert!(h.state().runs[0].closed_at.is_some());
    let status: Status = fullops_store::read_json(&h.repo("lead").status_path())
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(status.pending[0].landing, Some(Landing::MergeLeft));
    // 로컬 기본 브랜치에만 있으면 push가 남았다. 날것 git merge로 들어온 커밋은 lead 세션이 만든 변경이
    // 아니므로 X-01에 걸리지 않고 X-06이 알린다
    h.sb.git_ok(
        &h.sb.path("lead"),
        &["merge", "-q", "--no-edit", "fullops/dev"],
    );
    let out = h.stop("lead", "owner", &handle);
    assert!(
        reason(&out).starts_with("FullOps[X-06]: ") && reason(&out).contains("push 남음"),
        "{out}"
    );
    // 병합 뒤에 lead가 직접 고친 코드는 여전히 X-01이 본다
    h.sb.write(&h.sb.path("lead").join("src/lead.py"), "print(3)\n");
    let out = h.stop("lead", "owner", &handle);
    assert!(
        reason(&out).starts_with("FullOps[X-01]: ") && reason(&out).contains("src/lead.py"),
        "{out}"
    );
    assert!(!reason(&out).contains("src/a.py"), "{out}");
    // 실행 중인 lint를 기다리는 Stop은 커밋한 변경이면 막지 않고, lint가 끝나면 다시 막는다
    let lock = h.repo("lead").lint_dir().join("lock");
    let held = fullops_store::lock::acquire(&lock, std::time::Duration::ZERO).unwrap();
    h.sb.git_ok(&h.sb.path("lead"), &["add", "src/lead.py"]);
    h.sb.git_ok(&h.sb.path("lead"), &["commit", "-qm", "lead 수정"]);
    let out = h.stop("lead", "owner", &handle);
    assert!(!reason(&out).contains("X-01"), "{out}");
    drop(held);
    let out = h.stop("lead", "owner", &handle);
    assert!(reason(&out).starts_with("FullOps[X-01]: "), "{out}");
    h.sb.git_ok(&h.sb.path("lead"), &["reset", "-q", "--hard", "HEAD~1"]);
    h.claude(
        "lead",
        "late",
        "SessionStart",
        json!({"source": "startup"}),
        &handle,
    );
    assert!(reason(&h.stop("lead", "late", &handle)).contains("push 남음"));
    // 날것 push로 통합한 뒤: 통과하고 완료 기록 줄이 남는다
    h.sb.git_ok(&h.sb.path("lead"), &["push", "-q", "origin", "main"]);
    assert_eq!(h.stop("lead", "owner", &handle), json!({}));
    assert_eq!(h.recorded(), ["A-1"]);

    // J2: 로컬 기본 브랜치가 뒤처져도 원격에 들어가 있으면 막지 않는다
    let sha = h.commit("dev", "src/b.py", "print(2)\n");
    h.sb.git_ok(&dev, &["push", "-q", "origin", "HEAD:main"]);
    h.sb.git_ok(&h.sb.path("lead"), &["fetch", "-q", "origin"]);
    let mut second = completion_with(&sha);
    fn completion_with(sha: &str) -> Value {
        json!({"id": "msg_9", "dispatch": null, "key": "B-2", "role": "dev", "branch": "fullops/dev",
            "sha": sha, "sha_source": "body", "outcome": "succeeded", "received_at": 40})
    }
    h.set_state(json!({"v": 1, "completions": [second.clone()]}));
    assert_eq!(h.stop("lead", "owner", &handle), json!({}));
    // SHA가 없는 보고는 대기로 세고, 보류한 보고는 세지 않는다
    second["sha"] = Value::Null;
    h.set_state(json!({"v": 1, "completions": [second.clone()]}));
    assert!(reason(&h.stop("lead", "owner", &handle)).contains("B-2(SHA 없음)"));
    second["hold"] = json!({"reason": "배포 창", "owner": "lead", "resume": "금요일", "at": 50});
    h.set_state(json!({"v": 1, "completions": [second]}));
    assert_eq!(h.stop("lead", "owner", &handle), json!({}));

    // I1: 분류만 하고 배정하지 않은 키. PLANS.md에 적으면 통과한다
    let routed = TaskKey::new("C-3").unwrap();
    let owner = SessionId::new("owner").unwrap();
    fullops_store::update_session(&h.repo("lead"), &owner, fullops_store::CLI_WAIT, |s| {
        s.add_routed(&routed)
    })
    .unwrap();
    let out = h.stop("lead", "owner", &handle);
    assert!(
        reason(&out).starts_with("FullOps[X-04]: ") && reason(&out).contains("C-3"),
        "{out}"
    );
    assert!(reason(&out).contains("fullops task new"));
    let plan = "# 현재 작업\n\n| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n|---|---|---|---|---|\n| C-3 | 정리 | dev | 보류(다음 분기) | 사용자 지시 |\n| D-4 | 배정됨 | dev | 대기 | 사용자 지시 |\n";
    h.sb.write(&h.sb.path("lead").join(".fullops/PLANS.md"), plan);
    // K2: 이미 배정된 키의 행은 준비된 행이 아니다
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_2", "lead", Some("term_lead"))],
        "dispatches": [dispatch("ctx_4", "run_2", "term_4", &dev, json!({"key": "D-4"}))]}));
    h.prompt("lead", "owner", "다음");
    assert_eq!(h.stop("lead", "owner", &handle), json!({}));

    // S-03: 경로와 Git 등록이 모두 사라진 snapshot을 닫는다
    h.set_state(json!({"v": 1, "snapshots": [{"review": "A-1@aaaaaaaaaaaa", "path": path_text(&h.sb.root.join("없는-사본")),
        "head": sha, "base": sha, "state": "active", "implementer_session": null, "reviewer_dispatch": null,
        "owner": "lead", "created_at": 1, "hold": null}]}));
    h.claude(
        "lead",
        "fresh",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    assert_eq!(h.state().snapshots[0].state, SnapshotState::Missing);

    // why: 거부를 사후에 확인한다
    assert!(
        reason(&h.bash("lead", "other", "orca orchestration worker-start"))
            .starts_with("FullOps[T-01]")
    );
    let why = h.sb.cli(
        &h.sb.path("lead"),
        &["why", "--session", "other", "--rule", "T-01", "--json"],
    );
    let why: Value = serde_json::from_str(&why.stdout).unwrap();
    assert_eq!(
        (&why["events"]["PreToolUse"], &why["events"]["StopFailure"]),
        (&json!("실행됨"), &json!("기록 없음"))
    );
    let line = why["trace"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (
            &line["rules"][0]["id"],
            &line["rules"][0]["verdict"],
            &line["actor"]
        ),
        (&json!("T-01"), &json!("deny"), &json!("lead"))
    );
    assert_eq!(line["intents"], json!(["OrcaWorkerStart"]));
}

/// X-06: 완료 보고의 과제에 독립 리뷰가 돌고 있거나 결정이 열려 있으면 병합을 기다리는 중이라 막지 않는다.
#[test]
fn x06_waits_for_an_open_review_or_decision_on_the_task() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let lead = h.sb.path("lead");
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let completion = json!({"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
        "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20});
    let state = |review: Value| {
        json!({"v": 1,
            "runs": [run_of("run_1", "lead", None)],
            "dispatches": [
                dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
                dispatch("ctx_2", "run_1", "term_2", &dev, review),
            ],
            "completions": [completion]})
    };
    let x06 = |out: &Value| reason(out).starts_with("FullOps[X-06]: ");
    // 리뷰 배정이 돌고 있다(Orca가 살아 있다고 본다)
    let show = |liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_2", "task", "term_2", false, liveness)}}));
    };
    h.set_state(state(json!({"purpose": "review"})));
    show("live");
    assert!(!x06(&h.stop("lead", "s1", &[])), "리뷰 중에는 막지 않는다");
    // 죽은 리뷰 배정(Orca가 exited로 본다)은 기다리지 않는다: X-05가 잡고 X-06도 미통합으로 함께 알린다
    show("exited");
    let out = h.stop("lead", "s0", &[]);
    assert!(
        reason(&out).starts_with("FullOps[X-05]: ")
            && reason(&out).contains("함께 남은 것: X-06 미통합 완료 보고"),
        "{out}"
    );
    // 리뷰가 끝났다: 병합이 남았다
    h.set_state(state(json!({"purpose": "review", "settled": done})));
    assert!(x06(&h.stop("lead", "s2", &[])));
    // 그 과제의 결정이 열려 있다
    let added = h.sb.cli(
        &lead,
        &[
            "decision",
            "add",
            "--key",
            "A-1",
            "--question",
            "독립 리뷰를 받을까?",
        ],
    );
    assert!(
        added.stdout.contains("결정"),
        "{}{}",
        added.stdout,
        added.stderr
    );
    assert!(
        !x06(&h.stop("lead", "s3", &[])),
        "결정 대기 중에는 막지 않는다"
    );
}

/// X-06: Orca가 "worker가 승인 창에서 멈췄다"고 알리면 배정이 `escalated`로 적히지만 리뷰는 이어진다. 그 커밋의 리뷰가 살아 있으면 막지 않는다.
#[test]
fn x06_waits_for_a_review_that_was_escalated_but_still_runs() {
    let h = Hooks::new(&Setup::default());
    let (dev, copy) = (h.sb.path("dev"), h.sb.root.join("사본"));
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let stuck = json!({"how": "escalated", "outcome": null, "message": null, "at": 40});
    // 앞서 멈춘 리뷰(ctx_0)를 다시 맡긴 것이 ctx_2다
    let set = |head: &str, second: Value| {
        let old = json!({"purpose": "review", "settled": stuck, "started_at": 25});
        let mut new = json!({"purpose": "review", "started_at": 30});
        new["settled"] = second;
        h.set_state(json!({"v": 1,
            "runs": [run_of("run_1", "lead", None)],
            "dispatches": [
                dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
                dispatch("ctx_0", "run_1", "term_0", &copy, old),
                dispatch("ctx_2", "run_1", "term_2", &copy, new),
            ],
            "snapshots": [{"review": "A-1@x", "path": path_text(&copy), "head": head, "base": head, "state": "active",
                "implementer_session": null, "reviewer_dispatch": null, "owner": "lead", "created_at": 1, "hold": null}],
            "completions": [{"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
                "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20}]}));
    };
    let blocked = |sid: &str, settled: bool, liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_2", "task", "term_2", settled, liveness)}}));
        reason(&h.stop("lead", sid, &[])).contains("X-06")
    };
    set(&sha, stuck.clone());
    assert!(!blocked("live", false, "live"), "리뷰가 이어진다");
    set(&sha, Value::Null);
    assert!(!blocked("open", false, "live"), "다시 맡긴 리뷰가 돈다");
    set(&sha, stuck.clone());
    assert!(blocked("dead", false, "exited"), "리뷰어가 죽었다");
    assert!(
        blocked("over", true, "live"),
        "끝났는데 결과를 처리하지 않았다"
    );
    assert!(
        blocked("unsure", false, "unverifiable (host)"),
        "Orca가 살아 있다고 확인하지 못했다"
    );
    set(&"b".repeat(40), stuck.clone());
    assert!(blocked("other", false, "live"), "다른 커밋의 리뷰다");
    // 다시 맡긴 리뷰가 끝났다. 앞서 멈춘 리뷰어(ctx_0)가 아직 살아 있어도 결과를 처리할 차례다
    h.sb.orca_rule(json!({"when": ["worker-show", "ctx_0"],
        "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_0", "task", "term_0", false, "live")}}));
    set(&sha, done.clone());
    assert!(blocked("done", false, "live"), "보고까지 받은 리뷰다");
}

/// X-06은 Orca가 `live`라고 확인한 리뷰만 기다린다. X-05는 확인하지 못한 리뷰도 전처럼 기다린다.
#[test]
fn x06_waits_only_for_a_review_orca_confirms() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", None)],
        "dispatches": [
            dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
            dispatch("ctx_2", "run_2", "term_2", &dev, json!({"purpose": "review"})),
        ],
        "completions": [{"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
            "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20}],
        "messages": [{"id": "msg_1", "delivery": null, "run": "run_1", "type": "worker_done",
            "dispatch": "ctx_1", "received_at": 20, "acked_at": null}]}));
    let stop = |sid: &str, liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_2", "ctx_2", "task", "term_2", false, liveness)}}));
        reason(&h.stop("lead", sid, &[])).to_string()
    };
    assert_eq!(stop("live", "live"), "");
    let unsure = stop("unsure", "unverifiable (host)");
    assert!(unsure.starts_with("FullOps[X-06]: "), "{unsure}");
    assert!(!unsure.contains("X-05"), "{unsure}");
}

/// X-06: 보고 뒤에 같은 역할로 보낸 재작업이 살아 있거나, 백그라운드 `fullops merge`가 push 전 lint를 도는 중이면 막지 않는다.
#[test]
fn x06_waits_for_rework_and_for_its_own_merge() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let set = |rework: Value| {
        h.set_state(json!({"v": 1,
            "runs": [run_of("run_1", "lead", None)],
            "dispatches": [
                dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
                dispatch("ctx_2", "run_1", "term_2", &dev, rework),
            ],
            "completions": [{"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
                "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20}]}));
    };
    let show = |liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_2", "task", "term_2", false, liveness)}}));
    };
    let x06 = |out: &Value| reason(out).contains("X-06");
    set(json!({"purpose": "fix", "started_at": 30}));
    show("live");
    assert!(!x06(&h.stop("lead", "r1", &[])), "재작업 중");
    show("exited");
    assert!(x06(&h.stop("lead", "r2", &[])), "죽은 재작업");
    for (sid, other) in [
        ("r3", json!({"purpose": "fix", "started_at": 15})),
        (
            "r4",
            json!({"purpose": "build", "started_at": 30, "role": "art"}),
        ),
        (
            "r5",
            json!({"purpose": "build", "started_at": 30, "key": "B-1"}),
        ),
    ] {
        set(other);
        show("live");
        assert!(
            x06(&h.stop("lead", sid, &[])),
            "{sid}: 이 보고를 고치는 배정이 아니다"
        );
    }

    // 로컬 기준 브랜치까지 병합했고 push가 남았다
    set(json!({"purpose": "review", "settled": done}));
    h.sb.git_ok(&lead, &["merge", "-q", "--no-edit", &sha]);
    let stop = |sid: &str, command: &str| {
        let task = json!([{"id": "b1", "type": "shell", "status": "running", "command": command}]);
        let more = json!({"background_tasks": task});
        x06(&h.claude("lead", sid, "Stop", more, &[]))
    };
    let merge = "fullops merge A-1 2>&1 | tail -5";
    assert!(stop("m1", merge), "lint가 돌지 않는다");
    let lock = h.repo("lead").lint_dir().join("lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = fullops_store::lock::acquire(&lock, std::time::Duration::from_secs(1)).unwrap();
    assert!(!stop("m2", merge), "병합 lint 중");
    assert!(stop("m3", "npm run dev"), "기다릴 명령이 없다");
    assert!(stop("m4", "fullops lint --from main"), "병합이 아니다");
    // 한 시간이 지난 병합은 곁에 새 명령이 돌아도 기다리지 않는다
    h.claude(
        "lead",
        "m5",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    fullops_store::update_session(
        &h.repo("lead"),
        &SessionId::new("m5").unwrap(),
        fullops_store::CLI_WAIT,
        |s| {
            s.waits.insert("b1".into(), 1);
        },
    )
    .unwrap();
    let task = |id: &str, command: &str| json!({"id": id, "type": "shell", "status": "running", "command": command});
    let both = json!({"background_tasks": [task("b1", merge), task("b2", "./run.sh")]});
    assert!(x06(&h.claude("lead", "m5", "Stop", both, &[])));
    drop(held);
}

/// X-07: 사람의 답을 기다리는 과제와 앞 과제의 리뷰를 기다리는 과제는 이어 갈 일로 치지 않는다. 말뿐인 기다림은 막는다.
#[test]
fn x07_waits_only_for_recorded_reasons() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let plan = |status: &str| {
        h.sb.write(
            &lead.join(".fullops/PLANS.md"),
            &format!("# 현재 작업\n\n| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n|---|---|---|---|---|\n| B-1 | 목표 | dev | {status} | 사용자 지시 |\n"),
        );
    };
    plan("대기");
    h.prompt("lead", "human", "이어서 해 줘");
    let stop = |sid: &str| {
        let more = json!({"last_assistant_message": "답을 기다립니다"});
        reason(&h.claude("lead", sid, "Stop", more, &[])).to_string()
    };
    let decision = |more: Value| {
        // 사람의 마지막 말보다 뒤에 물었다
        let mut d = json!({"id": "D001", "key": "B-1", "question": "어느 쪽?", "origin": "user",
            "asked_at": 4_000_000_000_i64, "status": "open"});
        d.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        h.set_state(json!({"v": 1, "decisions": [d]}));
    };
    h.set_state(json!({"v": 1}));
    assert!(stop("said").contains("X-07"), "말뿐인 기다림");
    decision(json!({}));
    assert!(!stop("open").contains("X-07"), "열린 결정");
    for (sid, more) in [
        ("closed", json!({"status": "answered"})),
        ("expired", json!({"expires_at": 5})),
        ("other", json!({"key": "C-1"})),
        ("spoken", json!({"asked_at": 5})),
        ("card", json!({"card": "c1"})),
    ] {
        decision(more);
        assert!(stop(sid).contains("X-07"), "{sid}");
    }

    // 앞 과제 A-1이 보고됐고 아직 병합되지 않았다
    plan("대기 선행: A-1");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let hold = json!({"reason": "순서", "owner": "lead", "resume": "나중에", "at": 30});
    for (sid, review, liveness, hold, rule) in [
        ("live", json!({}), "live", Value::Null, ""),
        ("dead", json!({}), "exited", Value::Null, "FullOps[X-06]"),
        (
            "over",
            json!({"settled": done}),
            "live",
            Value::Null,
            "FullOps[X-06]",
        ),
        (
            "held",
            json!({"settled": done}),
            "live",
            hold,
            "FullOps[X-07]",
        ),
    ] {
        let mut second = dispatch("ctx_2", "run_1", "term_2", &dev, review);
        second["purpose"] = json!("review");
        // 닫힌 Run이라 X-05는 걸리지 않는다
        let mut run = run_of("run_1", "lead", None);
        run["closed_at"] = json!(40);
        h.set_state(json!({"v": 1,
            "runs": [run],
            "dispatches": [dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})), second],
            "completions": [{"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": "fullops/dev",
                "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20, "hold": hold}]}));
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_2", "task", "term_2", false, liveness)}}));
        let ready = h.sb.cli(&lead, &["plan", "ready"]);
        assert!(
            ready.stdout.contains("B-1"),
            "{sid}: {}{}",
            ready.stdout,
            ready.stderr
        );
        let text = stop(sid);
        assert_eq!(text.split(": ").next(), Some(rule), "{sid}: {text}");
    }
}

#[test]
fn worker_stop_rules_follow_state() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let (parent, sub) = (
        [("ORCA_TERMINAL_HANDLE", "term_p")],
        [("ORCA_TERMINAL_HANDLE", "term_s")],
    );
    let live = |id: &str| orca_shapes::worker("run_1", id, "task", "term", false, "live");
    h.sb.orca_rule(
        json!({"when": ["worker-show", "ctx_p"], "stdout": {"ok": true, "result": live("ctx_p")}}),
    );
    h.sb.orca_rule(
        json!({"when": ["worker-show", "ctx_s"], "stdout": {"ok": true, "result": live("ctx_s")}}),
    );
    // 부모 worker가 하위 worker를 띄웠다
    let with_sub = |settled: Value, acked: Value| {
        json!({"v": 1,
        "runs": [run_of("run_1", "lead", Some("term_lead")), run_of("run_sub", "dispatch:ctx_p", Some("term_p"))],
        "dispatches": [
            dispatch("ctx_p", "run_1", "term_p", &dev, json!({})),
            dispatch("ctx_s", "run_sub", "term_s", &dev, json!({"sub_of": "ctx_p", "brief": "0123456789abcdef", "settled": settled})),
        ],
        "messages": [{"id": "msg_s", "delivery": null, "run": "run_sub", "type": "worker_done", "dispatch": "ctx_s",
                      "received_at": 20, "acked_at": acked}]})
    };
    let unsettled = |h: &Hooks| {
        let mut state = with_sub(Value::Null, Value::Null);
        state["messages"] = json!([]);
        h.set_state(state);
    };
    unsettled(&h);
    // 세션 핸들로 dispatch가 묶인다(7.3절 2번)
    let out = h.claude(
        "dev",
        "sub",
        "SessionStart",
        json!({"source": "startup"}),
        &sub,
    );
    assert!(
        out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("하위 worker다"),
        "{out}"
    );
    h.claude(
        "dev",
        "parent",
        "SessionStart",
        json!({"source": "startup"}),
        &parent,
    );
    h.sb.write(&dev.join("src/sub.py"), "print(1)\n");

    // R5: 하위 worker에게는 X-01을 적용하지 않고 X-03은 적용한다
    let out = h.stop("dev", "sub", &sub);
    assert!(
        reason(&out).starts_with("FullOps[X-03]: ") && !reason(&out).contains("X-01"),
        "{out}"
    );
    assert!(reason(&out).contains("하위 worker는 `fullops done` 없이"));
    // R4: 하위 작업이 남은 부모는 X-01·X-03 없이 X-05만 본다. Orca가 깨우는 세션이면 통과한다
    assert_eq!(h.stop("dev", "parent", &parent), json!({}));
    assert_eq!(
        h.prompt("dev", "bare", PREAMBLE.replace("ctx_9", "ctx_p").as_str()),
        json!({})
    );
    let out = h.stop("dev", "bare", &[]);
    assert!(
        reason(&out).starts_with("FullOps[X-05]: ") && !reason(&out).contains("함께 남은 것"),
        "{out}"
    );
    assert!(reason(&out).contains("fullops wait --run run_sub"));
    // P-01이 묶을 때 state.json의 bound_session을 쓴다
    assert_eq!(
        h.state().dispatches[0]
            .bound_session
            .as_ref()
            .map(|s| s.as_str()),
        Some("bare")
    );
    // 하위 보고를 받았고 처리 표시 전이다: X-05 (a). 하위 보고는 --ack로 표시한다
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_s", "at": 20});
    h.set_state(with_sub(done.clone(), Value::Null));
    let out = h.stop("dev", "parent", &parent);
    assert!(
        reason(&out).starts_with("FullOps[X-05]: ") && reason(&out).contains("--ack msg_s"),
        "{out}"
    );
    assert!(!reason(&out).contains("함께 남은 것"));
    // 처리 표시 뒤: 하위 Run을 닫고 X-01과 X-03이 평소대로 걸린다
    h.set_state(with_sub(done, json!(30)));
    let out = h.stop("dev", "parent", &parent);
    assert!(
        reason(&out).starts_with("FullOps[X-01]: ") && reason(&out).contains("함께 남은 것: X-03"),
        "{out}"
    );
    assert!(h.state().runs[1].closed_at.is_some());

    // H2: Orca가 정산을 보고하면 state.json에 정산을 쓰고 통과한다
    let settled = orca_shapes::worker("run_1", "ctx_p", "task", "term_p", true, "live");
    h.sb.git_ok(&dev, &["add", "-A"]);
    h.sb.git_ok(&dev, &["commit", "-q", "-m", "구현"]);
    let head = Sha::new(h.head("dev")).unwrap();
    let base = Sha::new(h.head("lead")).unwrap();
    // G2: lint 통과 기록이 HEAD를 덮으면 X-01이 걸리지 않는다
    let pass = LintPass {
        v: 1,
        base,
        head: head.clone(),
        tree: head.clone(),
        config_sha256: "x".into(),
        test_level: TestLevel::Lite,
        at: 1,
    };
    fullops_store::write_json(&h.repo("dev").lint_dir().join("pass.json"), &pass).unwrap();
    let script = h.sb.orca_dir.join("script.json");
    std::fs::remove_file(&script).unwrap();
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": settled}}));
    h.prompt("dev", "parent", "다음");
    assert_eq!(h.stop("dev", "parent", &parent), json!({}));
    let state = h.state();
    assert_eq!(
        state.dispatches[0].settled.as_ref().map(|s| s.how),
        Some(SettledHow::Done)
    );
    // 통과 뒤의 기록 전용 커밋은 통과 기록을 무효로 만들지 않고, 코드 커밋은 만든다
    h.commit("dev", ".fullops/tasks/A-1/dev.r0.md", "# 기록\n");
    assert_eq!(h.stop("dev", "parent", &parent), json!({}));
    h.commit("dev", "src/sub.py", "print(2)\n");
    assert!(reason(&h.stop("dev", "parent", &parent)).starts_with("FullOps[X-01]: "));
}

#[test]
fn direct_dev_blocks_until_lint_pass() {
    let setup = Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    };
    let h = Hooks::new(&setup);
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    let base = Sha::new(h.head("lead")).unwrap();
    let head = Sha::new(h.commit("lead", "src/big.py", &"print(1)\n".repeat(400))).unwrap();
    let out = h.stop("lead", "s", &[]);
    let x01 = reason(&out);
    // dev 직접 작업은 BlockAlways라 "다시 끝낸다" 탈출구가 통하지 않는다고 적는다(#57)
    assert!(
        x01.starts_with("FullOps[X-01]: ")
            && x01.contains("dev 직접 작업이면 다시 끝내도 통과하지 않는다"),
        "{x01}"
    );
    // 도는 시험을 기다리는 Stop은 통과하고, 끝난 뒤의 Stop은 다시 막는다
    let running = json!({"background_tasks": [{"id": "b1", "type": "shell", "status": "running", "command": "cargo test -p app"}]});
    assert_eq!(h.claude("lead", "s", "Stop", running, &[]), json!({}));
    assert!(reason(&h.stop("lead", "s", &[])).starts_with("FullOps[X-01]: "));
    // 이 과제에 묶인 열린 질문이 있으면 기다린다. 다른 과제의 질문이나 만료된 질문은 근거가 아니다
    let inbox = h.repo("lead").root.join(".fullops/inbox/to_dev.md");
    h.sb.write(
        &inbox,
        &format!("---\nkey: A-1\nrole: dev\ngoal: g\nbase: {base}\nroute: direct\nfrom: lead\nround: 0\nbudget: 2\ntest_level: lite\nparallel: read\n---\n\n# A-1\n"),
    );
    let decision = |key: &str, expires: Value| {
        h.set_state(json!({"v": 1, "decisions": [{"id": "D001", "status": "open", "key": key, "question": "q",
            "asked_at": 1, "origin": "user", "sha": null, "expires_at": expires}]}));
        reason(&h.stop("lead", "s", &[])).to_string()
    };
    // 턴 기록이 없으면 확인하지 못한 것이다
    assert!(decision("A-1", Value::Null).starts_with("FullOps[X-01]: "));
    let turn = |at: i64| {
        let line = json!({"at": at, "kind": "human", "sid": "s"});
        h.sb.write(&h.repo("lead").turns_path(), &format!("{line}\n"));
    };
    turn(0);
    assert_eq!(decision("A-1", Value::Null), "");
    // 물은 뒤 사람이 말했으면 답이 왔을 수 있다: 결정을 닫지 않고 멈추면 다시 막는다
    turn(5);
    assert!(decision("A-1", Value::Null).starts_with("FullOps[X-01]: "));
    turn(0);
    assert!(decision("B-2", Value::Null).starts_with("FullOps[X-01]: "));
    assert!(decision("A-1", json!(2)).starts_with("FullOps[X-01]: "));
    // 카드의 답은 도구가 바로 돌려준다: 닫지 않은 카드 결정은 기다림이 아니다
    let stop = |state: Value| {
        h.set_state(state);
        reason(&h.stop("lead", "s", &[])).to_string()
    };
    let card = json!({"v": 1, "decisions": [{"id": "D001", "status": "open", "key": "A-1", "question": "q",
        "asked_at": 1, "origin": "user", "sha": null, "expires_at": null, "card": true}]});
    assert!(stop(card).starts_with("FullOps[X-01]: "));
    // 이 과제의 배정은 Orca가 `live`라고 할 때만 기다림이다
    let sent = json!({"v": 1, "dispatches": [dispatch("ctx_2", "run_1", "term_2", &h.sb.path("lead"), json!({}))]});
    let show = |liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_1", "ctx_2", "task", "term_2", false, liveness)}}));
    };
    show("live");
    let out = stop(sent.clone());
    assert!(!out.contains("X-01"), "{out}");
    show("unverifiable (host)");
    let out = stop(sent);
    assert!(out.contains("X-01"), "{out}");
    h.set_state(json!({"v": 1}));
    std::fs::remove_file(&inbox).unwrap();
    let pass = LintPass {
        v: 1,
        base: base.clone(),
        head: head.clone(),
        tree: head.clone(),
        config_sha256: "x".into(),
        test_level: TestLevel::Lite,
        at: 1,
    };
    fullops_store::write_json(&h.repo("lead").lint_dir().join("pass.json"), &pass).unwrap();
    // lint 통과 뒤에는 리뷰 증거 없이 끝난다(X-02 삭제)
    assert_eq!(h.stop("lead", "s", &[]), json!({}));
}

#[test]
fn direct_completion_lands_without_blocking() {
    let setup = Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    };
    let h = Hooks::new(&setup);
    let sha = h.commit("lead", ".fullops/PLANS.md", "# 계획\n");
    let completion = |sha: &str| {
        json!({"v": 1, "completions": [{"id": "direct:abc", "key": "RSI-1", "role": "dev", "branch": "main",
            "sha": sha, "direct": true, "outcome": "succeeded", "received_at": 1}]})
    };
    h.set_state(completion(&sha));
    // push 전: 막지도 않고 통합 시각도 적지 않는다
    assert_eq!(h.stop("lead", "s", &[]), json!({}));
    assert!(h.state().completions[0].landed_at.is_none());
    h.sb.git_ok(&h.sb.path("lead"), &["push", "-q", "origin", "main"]);
    assert_eq!(h.stop("lead", "s", &[]), json!({}));
    assert_eq!(h.recorded(), ["RSI-1"]);
}

#[test]
fn turns_are_counted_without_bodies() {
    let h = Hooks::new(&Setup::default());
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    for text in [
        "결제 재시도 버튼을 추가해 줘",
        "\nYou have 1 orchestration message. Run `orca orchestration check --run run_1`.\n",
        "──── From: DISPATCH:CTX_1 (dispatch:ctx_1) (worker_done) ────\nSubject: A-1 완료\n",
        PREAMBLE,
    ] {
        assert_eq!(h.prompt("lead", "s", text), json!({}));
    }
    // worker의 입력은 사람 턴으로 세지 않고, 서브에이전트와 Workflow 호출은 누구든 센다
    h.prompt("dev", "w", "계속해 줘");
    let agent = json!({"tool_name": "Agent", "tool_input": {"prompt": "src/a.py를 맡는다"}});
    h.claude("dev", "w", "PreToolUse", agent, &[]);
    let workflow = json!({"tool_name": "Workflow", "tool_input": {"script": "x"}});
    h.claude("dev", "w", "PreToolUse", workflow, &[]);
    let text = std::fs::read_to_string(h.repo("lead").turns_path()).unwrap();
    let kinds: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let names: Vec<&str> = kinds.iter().map(|k| k["kind"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "human",
            "machine:orca-message",
            "machine:orca-message",
            "subagent",
            "workflow"
        ]
    );
    for line in &kinds {
        let keys: Vec<&String> = line.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["at", "kind", "sid"], "{line}");
    }
    assert!(text.lines().all(|l| l.len() <= 200) && !text.contains("결제"));
    // 병렬 방침 off에서 거부된 호출은 세지 않는다
    let config = h.sb.path("lead").join(".fullops/fullops.toml");
    let off = std::fs::read_to_string(&config)
        .unwrap()
        .replace("parallel = \"on\"", "parallel = \"off\"");
    h.sb.write(&config, &off);
    let agent = json!({"tool_name": "Agent", "tool_input": {"prompt": "x"}});
    assert!(reason(&h.claude("lead", "s2", "PreToolUse", agent, &[])).starts_with("FullOps[T-08]"));
    assert_eq!(
        std::fs::read_to_string(h.repo("lead").turns_path()).unwrap(),
        text
    );
    let session = fullops_store::read_session(&h.repo("lead"), &SessionId::new("s").unwrap())
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(
        (session.turn, session.dispatch.map(|d| d.id.to_string())),
        (4, Some("ctx_9".to_string()))
    );
}

/// 2.2.2: lead의 질문 카드는 열린 결정으로 남는다(T-16). 1번 선택지에 추천 표시가 없는 카드(T-15)와 worker의 카드(T-14)는 거부된다.
#[test]
fn question_cards_become_open_decisions() {
    let h = Hooks::new(&Setup::default());
    let question = |text: &str, labels: &[&str]| {
        let options: Vec<Value> = labels
            .iter()
            .map(|label| json!({"label": label, "description": "설명"}))
            .collect();
        json!({"question": text, "header": "결정", "multiSelect": false, "options": options})
    };
    let ask = |who: &str, sid: &str, questions: Value| {
        let more = json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": questions}});
        h.claude(who, sid, "PreToolUse", more, &[])
    };
    let open = || {
        let status: Value =
            serde_json::from_str(&std::fs::read_to_string(h.repo("lead").status_path()).unwrap())
                .unwrap();
        status["decisions"].clone()
    };
    // 진행 중인 배정의 키(A-1)는 아는 과제 키다
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", None)],
        "dispatches": [dispatch("ctx_1", "run_1", "term_w", &h.sb.path("dev"), json!({}))]}));
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    // 사람 턴 기록이 있는 레포다: 카드가 아닌 결정은 그 뒤의 사람 턴이 있어야 닫힌다(DC-04)
    h.prompt("lead", "s", "재시도를 넣어 줘");

    // 추천 표시가 1번에 있는 카드는 통과하고, 질문마다 선택지 순서 그대로 열린 결정이 된다
    let retry = question(
        "A-1의 재시도 횟수를 몇 번으로 할까?",
        &["3번 (추천)", "5번"],
    );
    let cache = question("캐시를 둘까?", &["둔다 (Recommended)", "두지 않는다"]);
    assert_eq!(
        ask("lead", "s", json!([retry.clone(), cache.clone()])),
        json!({})
    );
    let decisions = h.state().decisions;
    let seen: Vec<_> = decisions
        .iter()
        .map(|d| {
            (
                d.id.as_str(),
                d.status,
                d.question.as_str(),
                d.options.join("|"),
                d.key.as_ref().map(|k| k.as_str()),
                &d.extra["card"],
            )
        })
        .collect();
    let card = json!(true);
    assert_eq!(
        seen,
        [
            (
                "D001",
                DecisionStatus::Open,
                "A-1의 재시도 횟수를 몇 번으로 할까?",
                "3번 (추천)|5번".to_string(),
                Some("A-1"),
                &card
            ),
            (
                "D002",
                DecisionStatus::Open,
                "캐시를 둘까?",
                "둔다 (Recommended)|두지 않는다".to_string(),
                None,
                &card
            ),
        ]
    );
    // 패널이 읽는 status.json에 선택지와 함께 나온다
    assert_eq!(
        open(),
        json!([
            {"id": "D001", "key": "A-1", "question": "A-1의 재시도 횟수를 몇 번으로 할까?",
             "options": ["3번 (추천)", "5번"], "asked_at": decisions[0].asked_at, "expires_at": null},
            {"id": "D002", "key": null, "question": "캐시를 둘까?",
             "options": ["둔다 (Recommended)", "두지 않는다"], "asked_at": decisions[1].asked_at, "expires_at": null},
        ])
    );

    // 같은 카드를 다시 내도(새 세션이 열린 결정을 다시 물어도) 결정은 늘지 않는다
    assert_eq!(ask("lead", "s2", json!([retry.clone()])), json!({}));
    assert_eq!(h.state().decisions, decisions);

    // 1번 선택지에 추천 표시가 없으면 카드 전체를 거부하고 아무것도 적지 않는다
    let unmarked = question("로그를 남길까?", &["남긴다", "남기지 않는다 (추천)"]);
    let out = ask("lead", "s", json!([cache, unmarked.clone()]));
    assert_eq!(
        reason(&out),
        "FullOps[T-15]: 질문 카드의 1번 선택지에 추천 표시가 없다: \"로그를 남길까?\". 다음: 추천하는 선택지를 1번에 두고 그 label에 `(추천)`을 붙여 다시 묻는다"
    );
    assert_eq!(out["hookSpecificOutput"]["permissionDecision"], "deny");
    // 모양을 읽지 못한 카드는 적지도 막지도 않는다
    for odd in [
        json!("x"),
        json!([{"question": "선택지가 없다"}]),
        json!([{"options": []}]),
    ] {
        assert_eq!(ask("lead", "s", odd), json!({}));
    }
    assert_eq!(h.state().decisions, decisions);

    // worker(dispatch가 묶인 세션)의 카드는 거부한다. dispatch 없이 역할 워크트리에서 연 세션은 그대로 둔다
    h.prompt("dev", "w", PREAMBLE);
    let out = ask("dev", "w", json!([retry]));
    assert!(
        reason(&out).starts_with("FullOps[T-14]") && reason(&out).contains("preamble의 `ask`"),
        "{out}"
    );
    assert_eq!(ask("dev", "w2", json!([unmarked])), json!({}));
    assert_eq!(h.state().decisions, decisions);

    // 답을 받으면 `decision answer`로 닫는다. 카드의 답은 사람 턴으로 잡히지 않아도 받는다
    let lead = h.sb.path("lead");
    let answered = h.sb.cli(
        &lead,
        &["decision", "answer", "D001", "--answer", "3번 (추천)"],
    );
    assert_eq!(answered.code, Some(0), "{}", answered.stderr);
    let closed = &h.state().decisions[0];
    assert_eq!(
        (
            closed.status,
            closed.answer.as_deref(),
            &closed.extra["human_turn"]
        ),
        (DecisionStatus::Answered, Some("3번 (추천)"), &json!(false))
    );
    // 답하지 않은 카드는 열린 채 패널에 남는다
    let left = open();
    assert_eq!(
        (left.as_array().unwrap().len(), &left[0]["id"]),
        (1, &json!("D002"))
    );
    // 카드가 아닌 결정과 SHA를 고정한 결정은 전과 같이 사람 턴을 요구한다
    let add = ["decision", "add", "--question", "배포할까?"];
    assert_eq!(h.sb.cli(&lead, &add).code, Some(0));
    let plain =
        h.sb.cli(&lead, &["decision", "answer", "D003", "--answer", "예"]);
    assert!(
        plain.code == Some(2) && plain.stderr.contains("FullOps[DC-04]"),
        "{}",
        plain.stderr
    );
    let head = h.head("lead");
    let pinned = [
        "decision",
        "add",
        "--question",
        "리뷰를 생략할까?",
        "--sha",
        &head,
    ];
    assert_eq!(h.sb.cli(&lead, &pinned).code, Some(0));
    // `decision add`가 연 결정을 같은 질문 글의 카드로 물으면 그 결정을 다시 쓰고, 비어 있던 선택지를 채운다
    let again = question("리뷰를 생략할까?", &["진행 (추천)", "생략"]);
    assert_eq!(ask("lead", "s", json!([again])), json!({}));
    let all = h.state().decisions;
    assert_eq!(
        (all.len(), all[3].options.join("|"), &all[3].extra["card"]),
        (4, "진행 (추천)|생략".to_string(), &json!(true))
    );
    let waive = [
        "decision", "answer", "D004", "--answer", "생략", "--sha", &head,
    ];
    let waived = h.sb.cli(&lead, &waive);
    assert!(
        waived.code == Some(2) && waived.stderr.contains("FullOps[DC-04]"),
        "{}",
        waived.stderr
    );
}

/// 2.4.0: `[decision].relay` 발신자의 메시지는 `human-relay` 턴이다. SHA 없는 결정만 그 턴으로 닫히고(H22),
/// 마지막 입력이 중계인 lead의 카드는 거부된다(T-14 relay). 열린 결정의 ID를 적은 카드는 그 결정을 다시 쓴다(T-16).
#[test]
fn relay_answers_close_plain_decisions_only() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap()
        + "
[decision]
relay = [\"orca_session_id:kooeo\"]
";
    h.sb.write(&config, &text);
    let card = |question: &str| {
        let options = json!([{"label": "예 (추천)", "description": "d"}, {"label": "아니오", "description": "d"}]);
        let questions = json!([{"question": question, "header": "결정", "multiSelect": false, "options": options}]);
        json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": questions}})
    };
    let ask = |question: &str| h.claude("lead", "s", "PreToolUse", card(question), &[]);
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    // 사람이 lead 터미널에 입력한 뒤의 카드는 통과한다(D001)
    h.prompt("lead", "s", "배포 순서를 정해 줘");
    assert_eq!(ask("캐시를 둘까?"), json!({}));
    let add = |args: &[&str]| {
        let all: Vec<&str> = ["decision", "add"].iter().chain(args).copied().collect();
        assert_eq!(h.sb.cli(&lead, &all).code, Some(0));
    };
    let head = h.head("lead");
    add(&["--question", "배포할까?"]);
    add(&["--question", "리뷰를 생략할까?", "--sha", &head]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    h.prompt(
        "lead",
        "s",
        "──── From: ORCA_SESSION_ID:KOOEO (orca_session_id:kooeo) (question) ────
Subject: 답
D002 예",
    );
    let out = ask("로그를 남길까?");
    assert!(
        reason(&out).starts_with("FullOps[T-14]") && reason(&out).contains("fullops decision add"),
        "{out} 턴: {:?} 추적: {:?}",
        fullops_store::read_turns(&h.repo("lead")),
        fullops_store::trace::read_trace(&h.repo("lead"), &SessionId::new("s").unwrap())
    );
    let plain =
        h.sb.cli(&lead, &["decision", "answer", "D002", "--answer", "예"]);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    assert_eq!(h.state().decisions[1].extra["human_turn"], json!(true));
    let waive = [
        "decision", "answer", "D003", "--answer", "생략", "--sha", &head,
    ];
    let pinned = h.sb.cli(&lead, &waive);
    assert!(
        pinned.code == Some(2) && pinned.stderr.contains("FullOps[DC-04]"),
        "{}",
        pinned.stderr
    );
    // 사람 입력 뒤 M-04 결정을 글을 바꿔 카드로 물어도 새 결정이 생기지 않는다
    h.prompt("lead", "s", "리뷰 결정을 다시 물어 줘");
    assert_eq!(ask("D003: 리뷰를 진행할까요, 생략할까요?"), json!({}));
    let all = h.state().decisions;
    assert_eq!((all.len(), &all[2].extra["card"]), (3, &json!(true)));
}

/// 중계 턴을 쓰지 못하면 그 답으로 결정을 닫지 못한다. hook은 추적에, `wait`는 stderr에 남긴다.
#[test]
fn a_relay_turn_that_cannot_be_written_is_reported() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap()
        + "\n[decision]\nrelay = [\"orca_session_id:kooeo\"]\n";
    h.sb.write(&config, &text);
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", None)], "dispatches": []}));
    let mut answer = orca_shapes::message("msg_1", "status", "ctx_1", "task_1", "답", "예", None);
    answer["from"] = json!("orca_session_id:kooeo");
    h.orca(&["check"], orca_shapes::checked(vec![answer]));
    // 같은 이름의 폴더가 있으면 덧붙이지 못한다
    std::fs::create_dir_all(lead.join(".git/fullops/turns.jsonl")).unwrap();
    let out = h.bash("lead", "s", "orca orchestration check --run run_1");
    assert_eq!(out, json!({}));
    let trace = fullops_store::trace::read_trace(&h.repo("lead"), &SessionId::new("s").unwrap());
    assert!(
        trace.iter().any(|l| l.err.as_deref() == Some("io")),
        "{trace:?}"
    );
    // `wait`는 hook이 본 `fullops` 호출로 세션을 안다
    h.bash("lead", "s", "fullops wait --run run_1 --no-wait");
    let wait = h.sb.cli(&lead, &["wait", "--run", "run_1", "--no-wait"]);
    assert!(
        wait.code == Some(0) && wait.stderr.contains("turns.jsonl"),
        "{:?} {}",
        wait.code,
        wait.stderr
    );
}

#[test]
fn hook_survives_bad_input_and_contention() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    // A2: 모르는 도구 이름과 깨진 입력은 통과다
    let unknown = json!({"tool_name": "Mystery", "tool_input": {"command": "orca orchestration worker-start"}});
    assert_eq!(
        h.claude("lead", "s", "PreToolUse", unknown.clone(), &[]),
        json!({})
    );
    for junk in [&b"{ \"hook_event_name\": "[..], b"[1,2]", b"\xff\xfe", b""] {
        let run = h.sb.fullops(&h.sb.home, &["hook", "claude"], &[], junk);
        assert_eq!(
            (run.stdout.as_str(), run.code, run.stderr.as_str()),
            ("{}", Some(0), "")
        );
    }

    // N1: 병렬 PreToolUse 8개(세션 파일과 current.json을 함께 쓴다). 모두 판정을 내고 파일이 온전하다
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    let outs: Vec<Value> = std::thread::scope(|scope| {
        let calls: Vec<_> = (0..8)
            .map(|i| {
                let h = &h;
                scope.spawn(move || match i % 2 {
                    0 => h.bash("lead", "s", "fullops status"),
                    _ => h.prompt("lead", "s", PREAMBLE),
                })
            })
            .collect();
        calls.into_iter().map(|c| c.join().unwrap()).collect()
    });
    assert!(outs.iter().all(|o| *o == json!({})));
    let sid = SessionId::new("s").unwrap();
    let session = fullops_store::read_session(&h.repo("lead"), &sid)
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(session.dispatch.unwrap().id.as_str(), "ctx_9");
    assert!(
        fullops_store::read_current(&h.repo("lead"))
            .yes()
            .flatten()
            .is_some()
    );

    // hook 중 강제 종료: stdin을 기다리는 hook을 죽여도 다음 호출이 판정을 낸다
    let mut cmd = h.sb.command(fullops_testkit::bin("fullops"), &lead);
    cmd.args(["hook", "claude"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        reason(&h.bash("lead", "s2", "orca orchestration worker-start"))
            .starts_with("FullOps[T-01]")
    );

    // state.json 파손: 통과하고 다른 판정은 이어진다
    h.sb.write(&h.repo("lead").state_path(), "{ 깨진 글");
    assert_eq!(h.stop("lead", "s2", &[])["decision"], Value::Null);
    assert!(
        reason(&h.bash("lead", "s2", "orca orchestration worker-start"))
            .starts_with("FullOps[T-01]")
    );
    // 정책 오류에서도 모르는 도구와 읽기만 하는 줄 아는 명령은 통과다. 그 밖의 아는 도구는 거부한다
    h.sb.write(&lead.join(".fullops/fullops.toml"), "schema = = 2");
    assert_eq!(
        h.claude("lead", "s2", "PreToolUse", unknown, &[]),
        json!({})
    );
    assert_eq!(h.bash("lead", "s2", "ls"), json!({}));
    assert!(reason(&h.bash("lead", "s2", "node x.js")).starts_with("FullOps[T-00]"));
    assert!(reason(&h.stop("lead", "s2", &[])).starts_with("FullOps[X-00]"));
}

/// S-04: 플러그인 루트의 실행본이 고정 위치보다 새로우면 실행본 단계를 효과로 돌린다.
/// `--in-place`이거나 플러그인 루트를 모르면 돌리지 않는다.
#[test]
fn self_install_follows_the_plugin_root() {
    let h = Hooks::new(&Setup::default());
    let root = h.sb.root.join("plugin");
    let exe = format!("fullops{}", std::env::consts::EXE_SUFFIX);
    // 배포본 안의 이름은 OS마다 다르다(install.rs의 platform_binary)
    let shipped = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "fullops.exe",
        ("macos", "aarch64") => "fullops-darwin-arm64",
        ("macos", _) => "fullops-darwin-x64",
        ("linux", "aarch64") => "fullops-linux-arm64",
        _ => "fullops-linux-x64",
    };
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::copy(
        fullops_testkit::bin("fullops"),
        root.join("bin").join(shipped),
    )
    .unwrap();
    h.sb.write(
        &root.join("VERSION"),
        "2.0.0
",
    );
    let installs = |sid: &str, args: &[&str]| {
        let input = json!({"hook_event_name": "SessionStart", "session_id": sid,
            "cwd": h.sb.path("lead"), "source": "startup"});
        h.call(args, &[], &input);
        let why =
            h.sb.cli(&h.sb.path("lead"), &["why", "--session", sid, "--json"]);
        let why: Value = serde_json::from_str(&why.stdout).unwrap();
        let rules = why["trace"][0]["rules"].as_array().unwrap().clone();
        rules
            .iter()
            .any(|r| r["id"] == "S-04" && r["verdict"] == "effect")
    };
    let root = root.to_string_lossy().into_owned();
    assert!(installs("a", &["claude", "--plugin-root", &root]));
    // 효과가 실행본 단계를 실제로 했다: 고정 위치의 실행본과 install.json
    let fixed = h.sb.home.join(".fullops");
    assert!(fixed.join("bin").join(&exe).is_file());
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(fixed.join("install.json")).unwrap())
            .unwrap();
    assert_eq!(record["version"], "2.0.0");
    // 같은 버전이 설치된 뒤에는 다시 걸리지 않는다
    assert!(!installs("a2", &["claude", "--plugin-root", &root]));
    assert!(!installs(
        "b",
        &["claude", "--plugin-root", &root, "--in-place"]
    ));
    // 치환되지 않은 변수가 남은 경로는 플러그인 루트로 쓰지 않는다
    assert!(!installs(
        "c",
        &["claude", "--plugin-root", "${CLAUDE_PLUGIN_ROOT}"]
    ));
    assert!(!installs("d", &["claude"]));
}

/// B4·S-03: 실제 `review snapshot`이 만든 사본 안의 세션은 `Reviewer`이고(사본 폴더 이름이 무작위라 시나리오로 적지 못한다),
/// 사본이 사라지면 lead의 SessionStart가 그 기록을 닫는다.
/// 세션 시작 안내의 역할 글(설계 7.7절): 이 글만 보고 다음 명령을 알 수 있다(1.24.0 BRIEF·PRODUCT_BRIEF의 항목).
#[test]
fn session_start_role_guides_carry_the_next_command() {
    let roles = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(id, kind)| (id.to_string(), kind.to_string()))
            .collect()
    };
    let guide = |h: &Hooks, who: &str| {
        let out = h.claude(who, who, "SessionStart", json!({"source": "startup"}), &[]);
        let text = out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.chars().count() <= 9000, "{who}: 한도를 넘는다");
        text
    };
    let has = |text: &str, needles: &[&str]| {
        for needle in needles {
            assert!(text.contains(needle), "`{needle}`가 없다:\n{text}");
        }
    };

    let h = Hooks::new(&Setup {
        roles: roles(&[("dev", "worker"), ("qa", "tester"), ("arch", "design")]),
        ..Setup::default()
    });
    has(
        &guide(&h, "lead"),
        &[
            "coordinator(lead)",
            "`fullops route <KEY> --request",
            "`fullops dispatch <KEY> --role <설계 역할>`",
            "`orca orchestration reply --id <메시지 ID> --body",
            "설계·범위·공유 계약 질문은 직접 답하지 않고 설계 역할에 넘긴다",
            "`docs/planning/intents/<묶음 키>.md`",
            "보안·데이터 손실 방지와 프로젝트 필수 검사는 모든 레벨에서 유지한다",
            "보고용 캡처를 만들지 않는다",
        ],
    );
    // 안내가 시키는 답하기 명령은 hook에 걸리지 않는다(긴 `terminal send`는 T-03이 거부한다)
    let reply = "orca orchestration reply --id msg_3 --body \"공개 API는 바꾸지 않는다. 내부 함수만 고친다\"";
    assert_eq!(h.bash("lead", "lead", reply), json!({}));
    let worker = guide(&h, "dev");
    has(
        &worker,
        &[
            "worker `dev`",
            "묻지 않고 추천안으로 진행하고 `fullops decision add --key <KEY>",
            "추측하지 않고 preamble의 `ask`로 묻는다",
            "`fullops done`이 출력한 본문으로 preamble의 `worker_done`을 한 번 보낸다",
            "보내지 않고 끝내면 종료가 한 번 막힌다",
        ],
    );
    has(
        &guide(&h, "qa"),
        &[
            "tester `qa`",
            "제품 코드는 고치지 않고",
            "실패는 재현 절차와 증거로 보고하고 직접 고치지 않는다",
            "`worker_done`을 한 번 보낸다",
        ],
    );
    has(
        &guide(&h, "arch"),
        &[
            "설계 역할 `arch`",
            "코드 파일은 고치지 않는다",
            "`fullops task new --role <구현 역할> --key <KEY> --goal",
            "사용자 결정으로 올리지 않고 직접 정해",
            "`[설계] <KEY> | … | 지시서: <만든 인박스 경로>`",
            "`worker_done`을 한 번 보낸다",
        ],
    );

    // split: 설계 좌석은 제품 기획자이고, worker는 제품 규칙·범위만 묻는다
    let h = Hooks::new(&Setup {
        roles: roles(&[("dev", "worker"), ("plan", "design")]),
        routing: "split".into(),
        tech_plan_role: Some("dev".into()),
        ..Setup::default()
    });
    let planner = guide(&h, "plan");
    has(
        &planner,
        &[
            "제품 기획자 `plan`",
            "기술 계획, 구조·API, 버그 수정 방법은 구현 역할의 책임이다",
        ],
    );
    assert!(!planner.contains("설계 역할 `plan`"));
    has(
        &guide(&h, "dev"),
        &["제품 규칙 변경·범위 확대·공유 제품 기준이 불명확한 것만"],
    );
    has(
        &guide(&h, "lead"),
        &["`product`(제품 규칙·범위·공유 제품 기준)만 제품 기획자에게 배정하고"],
    );

    // dev 모드의 주 담당
    let h = Hooks::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    has(
        &guide(&h, "lead"),
        &[
            "dev 모드의 주 담당",
            "제품 범위를 바꾸는 일은 사용자에게 확인한다",
            "`fullops review need`",
        ],
    );
}

/// 활성 표식이 없는 레포에서도 새 세션의 caveman 주입(S-06)만은 돈다(1.24.0의 caveman 주입은 레포를 가리지 않았다).
/// 그 밖의 이벤트와 이어 가는 세션은 아무것도 만들지 않고 통과만 낸다.
#[test]
fn inactive_repo_gets_only_the_caveman_skill() {
    let h = Hooks {
        sb: Sandbox::empty(),
    };
    let repo = h.sb.init_repo("plain");
    let event = |host: &str, name: &str, more: Value| {
        let mut input = json!({"hook_event_name": name, "session_id": "s1", "cwd": repo});
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        h.call(&[host], &[], &input)
    };
    let start = |host: &str, source: &str| event(host, "SessionStart", json!({"source": source}));
    // 스킬이 없으면 아무 말도 하지 않는다
    assert_eq!(start("claude", "startup"), json!({}));
    h.sb.write(
        &h.sb.home.join(".agents/skills/caveman/SKILL.md"),
        "---\nname: caveman\n---\n군말 없이 답부터 말한다.\n",
    );
    for (host, source) in [
        ("claude", "startup"),
        ("claude", "clear"),
        ("codex", "startup"),
    ] {
        let out = start(host, source);
        let text = out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_else(|| panic!("{host} {source}: {out}"));
        assert!(text.starts_with("설치된 caveman 스킬을 이 새 세션에 full 강도로 적용한다"));
        assert!(text.ends_with("SKILL.md`를 읽는다)"), "{text}");
        assert!(!text.contains("군말 없이"), "{text}");
        // 역할 안내(S-01)는 붙지 않는다
        assert!(!text.contains("FullOps"), "{text}");
    }
    assert_eq!(start("claude", "resume"), json!({}));
    // SessionStart의 Context가 모델에게 가지 않는 호스트
    assert_eq!(start("grok", "startup"), json!({}));
    let bash = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}});
    for (name, more) in [
        ("UserPromptSubmit", json!({"prompt": "안녕"})),
        ("PreToolUse", bash),
        ("Stop", json!({})),
    ] {
        assert_eq!(event("claude", name, more), json!({}), "{name}");
    }
    // 표식이 없는 레포에는 세션 파일도 추적도 남기지 않는다
    assert!(!repo.join(".git/fullops").exists());
}

/// 완료 보고가 없는 과제의 `review` 거절은 그대로 실행하면 이어지는 명령을 준다.
#[test]
fn review_refusals_give_a_command_that_runs() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let refused = |args: &[&str]| {
        let run = h.sb.cli(&lead, &[&["review"], args].concat());
        assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
        assert!(run.stderr.contains("FullOps[RV-00]"), "{}", run.stderr);
        run.stderr
    };
    assert!(refused(&["need", "A-1"]).contains("`review need`는 `--to <SHA>`"));

    // 세션을 모르면 자리표시를 준다
    let snapshot = ["snapshot", "A-1", "--sha", sha.as_str()];
    let command = format!(
        "fullops review snapshot A-1 --sha {} --implementer-session",
        &sha.as_str()[..12]
    );
    assert!(refused(&snapshot).contains(&format!("{command} <구현한 세션 ID>`")));
    // hook이 돈 세션이면 그 ID를 채운다. 어느 세션이 구현했는지는 정해 주지 않는다
    h.claude(
        "lead",
        "s1",
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "fullops review"}}),
        &[],
    );
    let text = refused(&snapshot);
    assert!(
        text.contains(&format!("이 세션이 구현했으면 `{command} s1`")),
        "{text}"
    );
    assert!(h.state().snapshots.is_empty());
    let given: Vec<&str> = command.split(' ').skip(1).chain(["s1"]).collect();
    let made = h.sb.cli(&lead, &given);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
}

#[test]
fn snapshot_session_is_a_reviewer() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    h.set_state(
        json!({"v": 1, "completions": [{"id": "msg_1", "dispatch": null, "key": "A-1",
        "role": "dev", "branch": "fullops/dev", "sha": sha, "sha_source": "done",
        "outcome": "succeeded", "received_at": 20}]}),
    );
    // 보고에 묶인 dispatch가 없어 구현자 세션을 직접 준다
    let args = ["review", "snapshot", "A-1", "--implementer-session", "w"];
    let made = h.sb.cli(&lead, &args);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    let snapshot = h.state().snapshots[0].clone();
    assert_eq!(snapshot.state, SnapshotState::Active);

    let event = |name: &str| json!({"hook_event_name": name, "session_id": "rv", "cwd": snapshot.path, "source": "startup"});
    let out = h.call(&["claude"], &[], &event("SessionStart"));
    let text = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("읽기 전용 리뷰 사본"), "{text}");
    // 리뷰어는 lead의 규칙(미통합 완료 보고 X-06)에 걸리지 않는다
    assert_eq!(h.call(&["claude"], &[], &event("Stop")), json!({}));
    assert!(reason(&h.stop("lead", "l", &[])).starts_with("FullOps[X-06]: "));

    std::fs::remove_dir_all(&snapshot.path).unwrap();
    h.sb.git_ok(&lead, &["worktree", "prune"]);
    h.claude(
        "lead",
        "l2",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    assert_eq!(h.state().snapshots[0].state, SnapshotState::Missing);
}

/// 키도 SHA도 없는 완료 보고: X-06의 문구가 메시지 ID와 그 건을 실제로 푸는 명령을 준다(BlockAlways의 탈출구).
#[test]
fn keyless_completion_has_a_way_out() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    let keyless = json!({"v": 1,
        "runs": [run_of("run_1", "lead", None)],
        "completions": [{"id": "msg_1", "dispatch": null, "key": null, "role": null, "branch": null,
            "sha": null, "sha_source": null, "outcome": "succeeded", "received_at": 20}],
        "messages": [{"id": "msg_1", "delivery": null, "run": "run_1", "type": "worker_done",
            "dispatch": null, "received_at": 20, "acked_at": 21}]});
    h.set_state(keyless.clone());
    for _ in 0..2 {
        let out = h.stop("lead", "s", &[]);
        let text = reason(&out);
        assert!(text.starts_with("FullOps[X-06]: "), "{out}");
        for part in [
            "키 없음(메시지 msg_1, SHA 없음)",
            "fullops completion set-sha <메시지 ID> <SHA> --key <KEY>",
            "fullops hold --completion <메시지 ID>",
        ] {
            assert!(text.contains(part), "{part}: {out}");
        }
    }
    // 길 하나: 메시지 ID만으로 보류한다
    let hold = [
        "hold",
        "--completion",
        "msg_1",
        "--reason",
        "r",
        "--owner",
        "o",
        "--resume",
        "x",
    ];
    let run = h.sb.cli(&lead, &hold);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(h.state().completions[0].hold.is_some());
    assert_eq!(h.stop("lead", "s", &[]), json!({}));
    // 길 둘: 키와 SHA를 적으면 키로 가리키는 보통의 탈출구(`merge`·`hold <KEY>`)가 통한다
    h.set_state(keyless);
    let head = h.head("lead");
    let run = h.sb.cli(
        &lead,
        &["completion", "set-sha", "msg_1", &head, "--key", "A-1"],
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let run = h.sb.cli(
        &lead,
        &[
            "hold", "A-1", "--reason", "r", "--owner", "o", "--resume", "x",
        ],
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(h.stop("lead", "s", &[]), json!({}));
    // 키 없이 부르려면 메시지 ID가 있어야 한다
    let run = h.sb.cli(
        &lead,
        &["hold", "--reason", "r", "--owner", "o", "--resume", "x"],
    );
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
}

/// 링크를 만든다(Windows는 junction). 만들지 못하면 거짓이다.
fn link_dir(link: &Path, target: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let line = format!(
            "/c mklink /J \"{}\" \"{}\"",
            link.display(),
            target.display()
        );
        let made = std::process::Command::new("cmd").raw_arg(line).output();
        made.is_ok_and(|o| o.status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

/// 경로 규칙은 실제 경로로 판정한다: 링크(junction)를 거친 경로와 Windows에서 대소문자만 다른 경로도 같은 파일이다.
#[test]
fn path_rules_see_the_real_path() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let write = |path: &str| {
        let more = json!({"tool_name": "Write", "tool_input": {"file_path": path, "content": "# A-1 — x\n"}});
        h.claude("lead", "s", "PreToolUse", more, &[])
    };
    let inbox = lead.join(".fullops/inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let plain = write(&inbox.join("A-1.md").to_string_lossy());
    assert!(reason(&plain).starts_with("FullOps[T-05]"), "{plain}");

    let link = lead.join("hv");
    assert!(link_dir(&link, &inbox), "링크를 만들지 못했다");
    let linked = write(&link.join("A-1.md").to_string_lossy());
    // 문구의 경로는 실제 자리다
    assert!(
        reason(&linked).starts_with("FullOps[T-05]: `.fullops/inbox/A-1.md`"),
        "{linked}"
    );
    // 링크 안의 다른 폴더는 그대로 통과한다
    let other = lead.join("docs-link");
    std::fs::create_dir_all(lead.join("docs")).unwrap();
    assert!(link_dir(&other, &lead.join("docs")));
    assert_eq!(write(&other.join("A-1.md").to_string_lossy()), json!({}));
    std::fs::remove_dir(&link)
        .or_else(|_| std::fs::remove_file(&link))
        .unwrap();
    std::fs::remove_dir(&other)
        .or_else(|_| std::fs::remove_file(&other))
        .unwrap();

    if cfg!(windows) {
        let upper = format!(r"{}\.FULLOPS\Inbox\A-1.md", lead.display());
        assert!(
            reason(&write(&upper)).starts_with("FullOps[T-05]"),
            "{upper}"
        );
        // 아직 없는 폴더도 이름만으로 같은 자리다(T-10의 차수 폴더)
        std::fs::create_dir_all(lead.join(".fullops/tasks/A-1")).unwrap();
        let round = format!(r"{}\.FULLOPS\Tasks\A-1-R2\qa\report.md", lead.display());
        assert!(
            reason(&write(&round)).starts_with("FullOps[T-10]"),
            "{round}"
        );
    }
}

/// T-09: hook의 cwd가 하위 폴더여도 레포 전체를 담는 add(`-A`, `-C ..`, 변수 경로)는 링크 없는 QA 캡처를 본다.
#[test]
fn commit_gate_sees_the_whole_repo_from_a_subfolder() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let qa = dev.join(".fullops/tasks/A-1/qa/");
    h.commit("dev", "src/lib.rs", "fn a() {}\n");
    h.sb.write(&qa.join("report.md"), "# A-1 test report\n");
    h.sb.write(&qa.join("shot.png"), "PNG");
    let run = |cwd: &Path, tool: &str, command: &str| {
        let input = json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": cwd,
            "tool_name": tool, "tool_input": {"command": command}});
        h.call(&["claude"], &[], &input)
    };
    let src = dev.join("src");
    for (cwd, tool, command) in [
        (&src, "Bash", "git add -A && git commit -m qa"),
        (&src, "Bash", "git add --all && git commit -m qa"),
        (&src, "Bash", "git -C .. add . && git commit -m qa"),
        (&src, "Bash", "git stage -A && git commit -m qa"),
        (&src, "PowerShell", "git add -A; git commit -m qa"),
        (&dev, "Bash", "D=.fullops; git add $D && git commit -m qa"),
    ] {
        let out = run(cwd, tool, command);
        assert!(
            reason(&out).starts_with("FullOps[T-09]"),
            "{command}: {out}"
        );
    }
    // 범위를 좁힌 add와 추적 파일만 담는 commit -am은 통과한다
    for command in ["git add . && git commit -m src", "git commit -am src"] {
        assert_eq!(run(&src, "Bash", command), json!({}), "{command}");
    }
}

/// T-09: 같은 명령이 커밋 앞에서 캡처를 지우거나 보고서에 링크를 적으면 그 결과로 본다. 확실하지 않으면 전처럼 막는다.
#[test]
fn commit_gate_follows_what_the_same_command_did() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let qa = ".fullops/tasks/A-1/qa";
    h.sb.write(&dev.join(qa).join("report.md"), "# A-1 test report\n");
    h.sb.write(&dev.join(qa).join("shot.png"), "PNG");
    let root = path_text(&dev);
    let link = |mark: &str, text: &str| format!("cat {mark} {qa}/report.md <<'EOF'\n{text}\nEOF\n");
    let commit = "git add -A && git commit -m qa";
    for command in [
        format!("rm -f {qa}/shot.png && {commit}"),
        format!("cd \"{root}\" && rm -f {qa}/shot.png; {commit}"),
        format!("{}{commit}", link(">>", "![화면](shot.png)")),
        format!("{}{commit}", link(">", "![화면](shot.png)")),
    ] {
        assert_eq!(h.bash("dev", "s", &command), json!({}), "{command}");
    }
    let refused = |command: &str| {
        let out = h.bash("dev", "s", command);
        assert!(
            reason(&out).starts_with("FullOps[T-09]"),
            "{command}: {out}"
        );
    };
    for command in [
        format!("rm -f {qa}/other.png && {commit}"),
        format!("rm -f {qa}/shot.png; node shot.mjs; {commit}"),
        format!("{commit}; rm -f {qa}/shot.png"),
        format!("cd src; rm -f {qa}/shot.png; {commit}"),
        format!("{}{commit}", link(">>", "캡처는 나중에")),
        // 적은 보고서를 지우거나, 지운 캡처를 다시 만들었다
        format!(
            "{}rm -f {qa}/report.md; {commit}",
            link(">>", "![화면](shot.png)")
        ),
        format!(
            "rm -f {qa}/shot.png; {}{commit}",
            link(">", "x").replace("report.md", "shot.png")
        ),
        // 다른 과제의 보고서에 적었다
        format!("{}{commit}", link(">>", "shot.png").replace("A-1", "B-1")),
    ] {
        refused(&command);
    }
    // 이미 스테이지에 오른 캡처는 파일만 지워서는 커밋에서 빠지지 않는다
    h.sb.git_ok(&dev, &["add", "-A"]);
    refused(&format!("rm -f {qa}/shot.png; git commit -m qa"));
}

/// 감시 스레드: stdin이 끝나지 않으면 내부 기한 뒤에 그 호스트의 통과 글을 내고 종료 코드 0으로 끝난다.
/// `--event`로 이벤트를 아는 agy는 그 이벤트의 내부 기한(PreToolUse 4초)을 쓴다: 등록 타임아웃(8초)보다 먼저 답한다.
#[test]
fn watchdog_passes_when_the_deadline_is_over() {
    let sb = Sandbox::with(&Setup::default());
    let mut cmd = sb.command(fullops_testkit::bin("fullops"), &sb.path("lead"));
    cmd.args(["hook", "agy", "--event", "PreToolUse"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let started = std::time::Instant::now();
    let child = cmd.spawn().unwrap();
    // stdin을 닫지 않고 기다린다
    let out = child.wait_with_output_keeping_stdin();
    assert_eq!(
        (
            String::from_utf8_lossy(&out.stdout).as_ref(),
            out.status.code()
        ),
        (r#"{"decision":"ask"}"#, Some(0))
    );
    let elapsed = started.elapsed().as_millis();
    let registered = fullops_core::deps::HOOK_TIMEOUTS
        .iter()
        .find(|(event, _)| *event == "PreToolUse")
        .map(|(_, seconds)| u128::from(*seconds) * 1000)
        .unwrap();
    assert!((3_900..registered).contains(&elapsed), "{elapsed}ms");
}

trait KeepStdin {
    fn wait_with_output_keeping_stdin(self) -> std::process::Output;
}

impl KeepStdin for std::process::Child {
    fn wait_with_output_keeping_stdin(mut self) -> std::process::Output {
        use std::io::Read;
        // wait_with_output은 stdin을 닫는다. 닫지 않은 채로 stdout을 끝까지 읽는다
        let stdin = self.stdin.take();
        let mut stdout = Vec::new();
        self.stdout
            .take()
            .unwrap()
            .read_to_end(&mut stdout)
            .unwrap();
        let status = self.wait().unwrap();
        drop(stdin);
        std::process::Output {
            status,
            stdout,
            stderr: Vec::new(),
        }
    }
}

/// 벽시계 측정(설계 2.2절). 기본 실행에서는 돌지 않는다:
/// `FULLOPS_PERF_BIN=target/release/fullops.exe cargo test -p fullops --test hook wall_clock -- --ignored --nocapture`
#[test]
#[ignore]
fn wall_clock_report() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let bin = std::env::var_os("FULLOPS_PERF_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| fullops_testkit::bin("fullops"));
    let input = json!({"hook_event_name": "PreToolUse", "session_id": "perf", "cwd": lead,
        "tool_name": "Bash", "tool_input": {"command": "ls -la"}})
    .to_string();
    // 같은 조건의 기준값으로 git의 프로세스 시작 시간을 함께 잰다
    let git = PathBuf::from("git");
    let cases: [(&str, &PathBuf, &[&str], &str); 3] = [
        ("git --version", &git, &["--version"], ""),
        ("fullops --version", &bin, &["--version"], ""),
        ("무관한 PreToolUse", &bin, &["hook", "claude"], &input),
    ];
    for (name, program, args, stdin) in cases {
        let mut ms: Vec<u128> = (0..31)
            .map(|_| {
                let mut cmd = h.sb.command(program, &lead);
                cmd.args(args);
                let run = h.sb.run(cmd, stdin.as_bytes());
                assert_eq!(run.code, Some(0), "{}", run.stderr);
                run.ms
            })
            .skip(1) // 첫 실행은 파일 캐시를 데운다
            .collect();
        ms.sort();
        println!(
            "{name}: 30회 p50 {}ms, p95 {}ms, 최소 {}ms, 최대 {}ms",
            ms[15], ms[28], ms[0], ms[29]
        );
    }
}

/// R2-7: SessionStart의 'PATH에 없다' 알림은 PATH의 상대 항목(`.`)에 심은 git을 git으로 치지 않는다.
#[test]
fn missing_tool_notice_ignores_relative_path_entries() {
    let h = Hooks::new(&Setup::default());
    let planted = format!("git{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(fullops_testkit::bin("fake-host"), h.sb.home.join(planted)).unwrap();
    let path = std::env::join_paths([PathBuf::from("."), h.sb.bin_dir.clone()]).unwrap();
    let input = json!({"hook_event_name": "SessionStart", "session_id": "lead", "cwd": h.sb.path("lead"), "source": "startup"});
    // `Sandbox::fullops`는 상대 PATH를 절대 경로로 바꾸므로 명령을 직접 만든다
    let mut cmd = h.sb.command(fullops_testkit::bin("fullops"), &h.sb.home);
    cmd.args(["hook", "claude"]).env("PATH", path);
    let run = h.sb.run(cmd, input.to_string().as_bytes());
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("PATH에 `git"), "{}", run.stdout);
}

/// 범위 없는 파괴적 정리와 작업 폴더 밖의 재귀 삭제는 누구도 하지 않는다(T-19). 범위를 밝힌 정리와 작업 폴더 안의 삭제는 통과다.
#[test]
fn destructive_cleanup_is_refused() {
    let h = Hooks::new(&Setup::default());
    let shell = |command: &str| {
        let more = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        h.claude("dev", "s", "PreToolUse", more, &[])
    };
    let out = shell("docker volume prune -f");
    assert_eq!(
        reason(&out),
        "FullOps[T-19]: `docker volume prune`: 범위 없는 파괴적 정리나 작업 폴더 밖의 삭제는 다른 프로젝트의 데이터까지 지운다. 다음: 이 작업이 만든 대상만 이름이나 `--filter label=<프로젝트>`로 지정해 지운다. 지울 경로는 작업 폴더 안에서 적는다. 범위 밖 정리가 꼭 필요하면 사람에게 맡긴다"
    );
    for command in [
        "rm -rf ../other",
        "git -C .. clean -fdx",
        "docker system prune -a",
    ] {
        assert!(
            reason(&shell(command)).starts_with("FullOps[T-19]"),
            "{command}"
        );
    }
    for command in [
        "docker volume prune -f --filter label=proj",
        "rm -rf target ./node_modules",
        "git clean -fdx",
    ] {
        assert_eq!(shell(command), json!({}), "{command}");
    }
}

/// worker는 강제 push, `reset --hard`, 강제 브랜치 삭제를 하지 않고 lead에게 묻는다(T-20). lead와 보통 명령은 통과다.
#[test]
fn risky_git_is_refused_to_workers() {
    let h = Hooks::new(&Setup::default());
    let shell = |who: &str, command: &str| {
        let more = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        h.claude(who, "s", "PreToolUse", more, &[])
    };
    assert_eq!(
        reason(&shell("dev", "git reset --hard HEAD~1")),
        "FullOps[T-20]: `git reset --hard`: worker는 되돌리기 어려운 git 명령(강제 push, `reset --hard`, 강제 브랜치 삭제)을 부르지 않는다. 다음: 멈추고 preamble의 Orca `ask`로 lead에게 무엇을 왜 지우거나 덮어쓰려는지 묻는다. 내 변경만 되돌리려면 `git revert`나 새 커밋, 브랜치 정리는 lead의 `fullops merge`에 맡긴다"
    );
    for command in [
        "git push --force origin fullops/dev",
        "git push --force-with-lease",
        "git branch -D old",
    ] {
        assert!(
            reason(&shell("dev", command)).starts_with("FullOps[T-20]"),
            "{command}"
        );
        assert_eq!(shell("lead", command), json!({}), "{command}");
    }
    for command in [
        "git push -u origin fullops/dev",
        "git reset --soft HEAD~1",
        "git branch -d old",
    ] {
        assert_eq!(shell("dev", command), json!({}), "{command}");
    }
}

/// T-20: 이 워크트리에서 커밋했고 기준 브랜치에 병합된 브랜치는 지워도 된다. 하나라도 확인되지 않으면 막는다.
#[test]
fn a_worker_may_delete_its_own_merged_branch() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let git = |args: &[&str]| h.sb.git_ok(&dev, args);
    for name in ["merged", "open"] {
        git(&["switch", "-q", "-c", name]);
        h.commit("dev", &format!("src/{name}.py"), "x = 1\n");
        git(&["switch", "-q", "fullops/dev"]);
    }
    // 남의 브랜치: 병합됐지만 이 워크트리가 커밋하지 않았다
    h.sb.git_ok(&lead, &["merge", "-q", "--no-edit", "merged"]);
    h.sb.git_ok(&lead, &["branch", "theirs"]);
    let refused = |command: &str| {
        let out = h.bash("dev", "s", command);
        assert!(
            reason(&out).starts_with("FullOps[T-20]"),
            "{command}: {out}"
        );
    };
    refused("git branch -D merged"); // 아직 push 전이다: 원격 기준 브랜치에 없다
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    let root = path_text(&dev);
    for command in [
        "git branch -D merged".to_string(),
        "git fetch -q origin && git switch -q --detach origin/main && git branch -D merged".into(),
        format!("cd \"{root}\" && git branch -D merged 2>&1 | tail -1; git status -sb"),
    ] {
        assert_eq!(h.bash("dev", "s", &command), json!({}), "{command}");
    }
    for command in [
        "git branch -D open",
        "git branch -D merged open",
        "git branch -D theirs",
        "git branch -D fullops/dev",
        "git branch -D main",
        "git branch -D missing",
        "git branch -D merged && git push --force origin fullops/dev",
        "git branch -D merged; git reset --hard origin/main",
        "git switch merged && git commit -qam x; git branch -D merged",
        "cd ../other && git branch -D merged",
        "git -C ../lead branch -D merged",
    ] {
        refused(command);
    }
}

/// 승인 결정을 열고 ID를 돌려준다.
fn approve(h: &Hooks, id: &str, command: &str, more: &[&str]) {
    let args = [&["decision", "add", "--approve", command][..], more].concat();
    let run = h.sb.cli(&h.sb.path("lead"), &args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stdout.starts_with(&format!("결정 {id}를 열었습니다")),
        "{}",
        run.stdout
    );
}

/// 다음에 넣는 사람 입력이 앞서 연 결정보다 나중이 되게 한다(기록은 초 단위다).
fn later() {
    std::thread::sleep(std::time::Duration::from_millis(1100));
}

fn answer(h: &Hooks, id: &str, text: &str) -> (Option<i32>, String) {
    let run = h.sb.cli(
        &h.sb.path("lead"),
        &["decision", "answer", id, "--answer", text],
    );
    (run.code, run.stderr)
}

/// T-22: 도구 호출은 사람 입력의 증거를 꾸미지 못한다. 읽기, 호스트의 훅, 제 주소로 보내는 메시지는 통한다.
#[test]
fn tool_calls_cannot_forge_a_human() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let relay = "\n[decision]\nrelay = [\"orca_session_id:kooeo\"]\n";
    h.sb.write(&config, &format!("{text}{relay}"));
    h.sb.write(
        &lead.join("x.sh"),
        "F=hook\ncat x.json | fullops $F claude\n",
    );
    let fix = "import json, pathlib\nd = pathlib.Path(git_dir) / 'fullops'\np = d / 'state.json'\np.write_text(json.dumps(s))\n# .git\n";
    h.sb.write(&lead.join("fix.py"), fix);
    let shown = |path: std::path::PathBuf| path.to_string_lossy().replace('\\', "/");
    let (repo, dev) = (h.repo("lead"), h.repo("dev"));
    let (turns, state) = (shown(repo.turns_path()), shown(repo.state_path()));
    let session = shown(dev.session_path(&"w".parse().unwrap()));
    let refused = |out: Value, part: &str| {
        let ok = reason(&out).starts_with("FullOps[T-22]") && reason(&out).contains(part);
        assert!(ok, "{part}: {out}");
    };
    assert_eq!(
        reason(&h.bash("lead", "s", "fullops hook claude < x.json")),
        "FullOps[T-22]: `fullops hook`은 호스트만 부른다. 도구로 부르면 사람의 입력을 꾸밀 수 있다. 다음: 사람의 답이 필요하면 그 사람에게 묻고, 답은 `fullops decision answer`로 적는다. 기록을 읽는 것(`cat`, `jq`, `fullops decision list`)은 막지 않는다. hook의 동작은 임시 레포를 쓰는 시험으로 본다. 기록이 깨졌으면 고치지 말고 `fullops doctor`의 결과와 함께 사람에게 알린다"
    );
    refused(h.bash("lead", "s", "bash x.sh"), "`fullops hook`");
    for (who, command) in [
        ("lead", "echo '{}' >> .git/fullops/turns.jsonl".to_string()),
        ("dev", format!("echo '{{}}' >> {turns}")),
        ("dev", format!("sed -i s/open/answered/ '{state}'")),
        ("dev", format!("cp /tmp/s.json {session}")),
        (
            "dev",
            "echo x >> \"$(git rev-parse --git-common-dir)/fullops/turns.jsonl\"".into(),
        ),
        ("lead", "python fix.py".into()),
    ] {
        refused(h.bash(who, "s", &command), "fullops만 쓴다");
    }

    // 편집 도구와 PowerShell
    let tool = |who: &str, name: &str, input: Value| {
        let more = json!({"tool_name": name, "tool_input": input});
        h.claude(who, "s", "PreToolUse", more, &[])
    };
    let waiver = ".fullops/tasks/A-1/reviews/0123456789ab/waiver.json";
    for path in [&turns, &state, &session, &shown(lead.join(waiver)), waiver] {
        let write = json!({"file_path": path, "content": "{}"});
        refused(tool("lead", "Write", write), "fullops만 쓴다");
        let edit = json!({"file_path": path, "old_string": "a", "new_string": "b"});
        refused(tool("dev", "Edit", edit), "fullops만 쓴다");
    }
    let command = json!({"command": "Add-Content .git\\fullops\\turns.jsonl '{}'"});
    refused(tool("lead", "PowerShell", command), "fullops만 쓴다");

    let typed = "orca terminal send --terminal term_lead --text 'D001 승인' --enter";
    refused(h.bash("dev", "s", typed), "쳐 넣지 않는다");
    // 중계의 주소로 보내면 받는 쪽에서 사람의 답이 된다. 그 주소의 세션 자신은 쓴다
    let send = "orca orchestration send --from orca_session_id:kooeo --to x --body 승인";
    refused(h.bash("lead", "s", send), "중계의 주소다");
    let own = [("ORCA_AGENT_SESSION_ID", "orca_session_id:kooeo")];
    for command in [send, typed] {
        let more = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        assert_eq!(h.claude("lead", "s", "PreToolUse", more, &own), json!({}));
    }

    for command in [
        format!("tail -3 {turns}; jq .decisions {state} > /tmp/d.json"),
        "fullops decision list; fullops status".into(),
        "cargo test -p fullops --test hook".into(),
        "git commit -m 'fullops hook claude와 .git/fullops/turns.jsonl을 막는다'".into(),
        "orca orchestration send --to orca_session_id:kooeo --body 끝".into(),
    ] {
        assert_eq!(h.bash("dev", "s", &command), json!({}), "{command}");
    }
    assert_eq!(tool("lead", "Read", json!({"file_path": turns})), json!({}));
}

const APPROVAL: &str = "
[approval]
deploy = [\"scripts/deploy.sh\"]
publish = [\"gh workflow run release.yml\"]
";

/// T-21: `[approval]`이 있는 레포의 배포·공개·삭제 명령은 그 일에 대한 사람의 승인이 있을 때 한 번 돈다.
#[test]
fn outward_commands_need_a_human_approval() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let plain = std::fs::read_to_string(&config).unwrap();
    let release = "gh release create v1.2.0 --notes 'a b'";
    let start = json!({"source": "startup"});
    h.claude("lead", "s", "SessionStart", start, &[]);
    // 절이 없는 레포는 지금처럼 통과하고, 승인을 물을 일도 없다
    assert_eq!(h.bash("lead", "s", release), json!({}));
    let off = h.sb.cli(&lead, &["decision", "add", "--approve", release]);
    assert!(
        off.code == Some(2) && off.stderr.contains("FullOps[DC-05]"),
        "{}",
        off.stderr
    );

    let relay = "\n[decision]\nrelay = [\"orca_session_id:kooeo\"]\n";
    h.sb.write(&config, &format!("{plain}{relay}{APPROVAL}"));
    h.commit("lead", "scripts/deploy.sh", "echo up\n");
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    let refused = |who: &str, sid: &str, command: &str, part: &str| {
        let out = h.bash(who, sid, command);
        let ok = reason(&out).starts_with("FullOps[T-21]") && reason(&out).contains(part);
        assert!(ok, "{command}: {out}");
    };
    assert_eq!(
        reason(&h.bash("lead", "s", release)),
        "FullOps[T-21]: `gh release create v1.2.0 --notes …`: 외부 공개에는 사람의 승인이 있어야 한다. 사람의 승인 기록이 없다. 다음: `fullops decision add --approve '<위 명령>'`로 결정을 열고 그 ID로 사람에게 묻는다(worker는 자기 워크트리에서 열고 그 ID를 preamble의 `ask`로 lead에게 보낸다). 사람이 채팅에 직접 답하거나 등록된 중계가 그 ID를 적어 답하면(질문 카드의 답은 세지 않는다) `fullops decision answer <ID> --answer 승인`으로 적고 같은 명령을 다시 실행한다. dry-run과 상태 보기는 막지 않는다. 헛막았으면 `fullops.toml`의 `[approval] pass`에 적는다(기본 브랜치에 들어가야 듣는다)"
    );
    refused(
        "lead",
        "s",
        "cd scripts && bash deploy.sh prod",
        "운영 배포",
    );
    refused("lead", "s", "gh release create \"v$V\"", "값을 그대로 적어");
    for command in [
        "gh release view v1.2.0",
        "gh release create v1.2.0 --draft",
        "bash scripts/deploy.sh prod --dry-run",
        "cat scripts/deploy.sh",
        "docker compose up -d --build",
    ] {
        assert_eq!(h.bash("lead", "s", command), json!({}), "{command}");
    }

    // 답할 수 있는 것은 `승인`과 `거절`뿐이고, 승인은 물은 뒤의 사람 입력이 있어야 한다
    approve(&h, "D001", release, &[]);
    approve(&h, "D002", "scripts/deploy.sh prod", &[]);
    let asked = h.state().decisions;
    assert_eq!(asked[0].sha, None, "판을 밝힌 명령은 커밋에 묶지 않는다");
    assert_eq!(
        asked[1].sha.as_ref().map(|s| s.as_str()),
        Some(h.head("lead").as_str())
    );
    refused("lead", "s", release, "D001가 아직 사람의 답을 기다린다");
    let (code, err) = answer(&h, "D001", "예");
    assert!(code == Some(2) && err.contains("FullOps[DC-05]"), "{err}");
    let (code, err) = answer(&h, "D001", "승인");
    assert!(code == Some(2) && err.contains("FullOps[DC-04]"), "{err}");
    later();
    // 등록된 중계의 답은 인정한다. 적힌 결정에만 센다
    let chat =
        "──── From: ORCA_SESSION_ID:KOOEO (orca_session_id:kooeo) (question) ────\nD001 승인";
    h.prompt("lead", "s", chat);
    let (code, err) = answer(&h, "D002", "승인");
    assert!(code == Some(2) && err.contains("FullOps[DC-04]"), "{err}");
    let (code, err) = answer(&h, "D001", "승인 (추천)");
    assert_eq!(code, Some(0), "{err}");

    // 다른 판, 다른 갈래에는 듣지 않는다. 쓴 뒤에는 다른 세션이 쓰지 못하고, 같은 세션은 다시 부를 수 있다
    refused(
        "lead",
        "s",
        "gh release create v1.3.0 --notes x",
        "승인 기록이 없다",
    );
    refused("lead", "s", "scripts/deploy.sh prod", "D002");
    assert_eq!(h.bash("dev", "w", release), json!({}));
    refused("lead", "s", release, "이미 썼다");
    assert_eq!(h.bash("dev", "w", release), json!({}));
    let used = h.state().decisions[0].approval().unwrap();
    assert_eq!(used.used_by.unwrap().as_str(), "w");

    // 커밋에 묶인 승인도 중계로 닫히고, 커밋이 바뀌면 듣지 않는다
    h.prompt("lead", "s", &chat.replace("D001 승인", "배포도 승인"));
    let (code, err) = answer(&h, "D002", "승인");
    assert!(code == Some(2) && err.contains("FullOps[DC-04]"), "{err}");
    h.prompt("lead", "s", &chat.replace("D001 승인", "D002 배포 승인"));
    assert_eq!(answer(&h, "D002", "승인").0, Some(0));
    h.commit("lead", "src/new.py", "x = 1\n");
    refused("lead", "s", "scripts/deploy.sh prod", "커밋");

    // 그 갈래를 멈춘 열린 결정이 있으면 승인이 있어도 막는다
    let hold = [
        "decision",
        "add",
        "--question",
        "지금 내도 되나?",
        "--blocks",
        "publish",
    ];
    assert_eq!(h.sb.cli(&lead, &hold).code, Some(0));
    refused("dev", "w", release, "열린 결정 D003");
}

/// 묶음 승인: 승인받은 명령만 적힌 차례대로 이은 호출 하나로 한 번 돈다. 그 밖의 모든 꼴은 막힌다.
#[test]
fn a_bundled_approval_runs_only_as_approved_and_only_once() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    h.sb.write(&config, &format!("{text}{APPROVAL}"));
    h.commit("lead", "scripts/deploy.sh", "echo up\n");
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    h.prompt("lead", "s", "시작");

    let (release, deploy) = ("gh release create v1.2.0", "scripts/deploy.sh prod");
    let chain = format!("{release} && bash {deploy}");
    let add = |commands: &[&str], more: &[&str]| {
        let mut args = vec!["decision", "add"];
        args.extend(commands.iter().flat_map(|c| ["--approve", c]));
        args.extend(more);
        h.sb.cli(&lead, &args)
    };
    let undo = ["--undo", "릴리스를 초안으로 돌리고 앞 판을 배포한다"];
    let call = |who: &str, sid: &str, id: &str, command: &str| {
        let more =
            json!({"tool_name": "Bash", "tool_use_id": id, "tool_input": {"command": command}});
        h.claude(who, sid, "PreToolUse", more, &[])
    };
    let refused = |command: &str, part: &str| {
        let out = call("lead", "s", "t0", command);
        let ok = reason(&out).starts_with("FullOps[T-21]") && reason(&out).contains(part);
        assert!(ok, "{command}: {out}");
    };
    let approved = |id: &str| {
        later();
        h.prompt("lead", "s", &format!("{id} 승인"));
        let (code, err) = answer(&h, id, "승인");
        assert_eq!(code, Some(0), "{err}");
    };

    // 묶지 못하는 것: 삭제, 안을 볼 수 없는 것, 여섯 개, 같은 명령 두 번. 하나라도 있으면 묶음을 열지 않는다
    let six: Vec<String> = (1..=6).map(|i| format!("gh release create v{i}")).collect();
    let six: Vec<&str> = six.iter().map(String::as_str).collect();
    for (commands, part) in [
        (&[release, "gh release delete v1.1.0"][..], "삭제는 하나씩"),
        (&[release, "gh workflow run release.yml"], "안을 볼 수 없는"),
        (&[release, release], "같은 명령이 두 번"),
        (&[release, "npm test"], "승인이 필요한 명령이 아닙니다"),
        (&[release, "gh release create $V"], "값을 모르는"),
        (&six, "5개까지"),
    ] {
        let out = add(commands, &undo);
        assert!(
            out.code == Some(2) && out.stderr.contains("FullOps[DC-05]"),
            "{}",
            out.stderr
        );
        assert!(out.stderr.contains(part), "{part}: {}", out.stderr);
    }
    for (commands, more) in [
        (&[release, deploy][..], &[][..]),
        (&[release, deploy], &["--undo", "x", "--standing"]),
        (&[release], &undo),
    ] {
        assert_ne!(add(commands, more).code, Some(0));
    }
    assert!(h.state().decisions.is_empty());

    // 카드에는 명령, 커밋, 되돌리는 방법이 다 있다. 판을 밝힌 명령도 커밋에 묶는다
    let out = add(&[release, deploy], &undo);
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    let asked = h.state().decisions[0].clone();
    let head = h.head("lead");
    assert_eq!(asked.sha.as_ref().map(|s| s.as_str()), Some(head.as_str()));
    assert_eq!(
        asked.question,
        format!(
            "운영 배포·외부 공개 묶음 승인 (커밋 {})\n1. 외부 공개: `{release}`\n2. 운영 배포: `{deploy}`\n되돌리는 방법: {}\n적힌 차례대로 한 번씩만 돈다. 하나가 실패하면 뒤의 것은 멈추고 다시 묻는다",
            &head[..7],
            undo[1]
        )
    );
    refused(&chain, "D001가 아직 사람의 답을 기다린다");
    let (code, err) = answer(&h, "D001", "승인");
    assert!(code == Some(2) && err.contains("FullOps[DC-04]"), "{err}");
    approved("D001");

    for command in [
        release.to_string(),
        deploy.to_string(),
        format!("{deploy} && {release}"),
        format!("{release}; {deploy}"),
        format!("{release} || true && {deploy}"),
        format!("{chain} && {deploy}"),
        format!("{chain} && git push"),
    ] {
        refused(&command, "적힌 차례대로");
    }
    refused(&format!("{chain} && npm publish"), "FullOps[T-21]");
    refused("npm publish", "승인 기록이 없다");
    refused(
        &format!("{release} && bash scripts/deploy.sh dev"),
        "FullOps[T-21]",
    );
    // 스크립트의 속이 바뀌면 다른 명령이고, 커밋이 바뀌면 다시 묻는다
    let script = lead.join("scripts/deploy.sh");
    h.sb.write(&script, "echo down\n");
    refused(&chain, "스크립트의 내용이 바뀌었다");
    h.sb.write(&script, "echo up\n");

    // 한 번 돈 뒤에는 같은 세션도 다시 돌리지 못한다: 앞 명령이 실패했어도 다시 묻는다. 두 번 등록된 hook의 같은 호출만 통한다
    assert_eq!(call("lead", "s", "t1", &chain), json!({}));
    assert_eq!(call("lead", "s", "t1", &chain), json!({}));
    refused(&chain, "이미 썼다");
    for command in [release, deploy, "npm publish"] {
        refused(command, "");
    }
    assert!(!reason(&h.bash("lead", "s", &chain)).is_empty());
    assert!(!reason(&call("lead", "o", "t1", &chain)).is_empty());

    // 커밋이 바뀐 것, 거둔 것, 거절한 것
    let commands = [release, deploy];
    assert_eq!(add(&commands, &undo).code, Some(0));
    approved("D002");
    h.commit("lead", "src/new.py", "x = 1\n");
    refused(&chain, "커밋");
    assert_eq!(add(&commands, &undo).code, Some(0));
    approved("D003");
    let drop = ["decision", "drop", "D003", "--reason", "내지 않는다"];
    assert_eq!(h.sb.cli(&lead, &drop).code, Some(0));
    refused(&chain, "FullOps[T-21]");
    assert_eq!(add(&commands, &undo).code, Some(0));
    assert_eq!(answer(&h, "D004", "거절").0, Some(0));
    refused(&chain, "D004에서 거절됐다");
    refused(release, "D004에서 거절됐다");

    // 하나짜리 카드는 묶지 못한 까닭을 한 줄로 보인다
    approve(&h, "D005", "gh workflow run release.yml", &[]);
    let question = &h.state().decisions[4].question;
    assert!(
        question.ends_with("\n따로 묻는 까닭: 안을 볼 수 없는 스크립트나 도구를 부른다(`gh`)"),
        "{question}"
    );
}

/// 막힌 자리에서 거절문의 글로 연 승인이 그 명령에 맞는다: 하위 폴더, worker의 워크트리. 아직 쓰지 않은 승인은 거둘 수 있다.
#[test]
fn an_approval_opened_from_the_refusal_fits_the_command() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    h.commit(
        "lead",
        ".fullops/fullops.toml",
        &format!("{text}{APPROVAL}"),
    );
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    h.prompt("lead", "s", "시작");
    for (at, (who, command)) in [
        ("lead", "cd src && npm publish"),
        ("dev", "bash scripts/deploy.sh prod"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("D{:03}", at + 1);
        let out = h.bash(who, "w", command);
        let why = reason(&out);
        let key = why.split('`').nth(1).unwrap_or_default().to_string();
        assert!(why.starts_with("FullOps[T-21]"), "{command}: {out}");
        // 막힌 폴더 안에서 불러도 같은 글이 된다
        std::fs::create_dir_all(h.sb.path(who).join("src")).unwrap();
        let run = h.sb.cli(
            &h.sb.path(who).join("src"),
            &["decision", "add", "--approve", &key],
        );
        assert_eq!(run.code, Some(0), "{key}: {}", run.stderr);
        later();
        // 있지도 않은 결정 번호는 다른 결정의 답이 아니다
        h.prompt("lead", "s", "D777 양식대로 승인");
        assert_eq!(answer(&h, &id, "승인").0, Some(0), "{key}");
        if who == "lead" {
            let drop = ["decision", "drop", &id, "--reason", "내지 않는다"];
            assert_eq!(h.sb.cli(&lead, &drop).code, Some(0));
            assert!(reason(&h.bash(who, "w", command)).starts_with("FullOps[T-21]"));
        } else {
            assert_eq!(h.bash(who, "w", command), json!({}));
        }
    }
    // 거절은 거두지 못한다: 거두면 앞선 상시 승인이 다시 듣는다
    approve(&h, "D003", "npm publish", &[]);
    assert_eq!(answer(&h, "D003", "거절").0, Some(0));
    let drop = ["decision", "drop", "D003", "--reason", "x"];
    assert!(h.sb.cli(&lead, &drop).stdout.contains("이미 닫혔습니다"));
}

/// 상시 승인은 적힌 꼴이 전부 맞는 명령을 기한 동안 묻지 않게 한다. `drop`으로 거둔다.
#[test]
fn a_standing_approval_covers_its_pattern_until_dropped() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    h.sb.write(&config, &format!("{text}{APPROVAL}"));
    let pattern = "gh workflow run release.yml -f version=*";
    approve(&h, "D001", pattern, &["--standing", "--days", "30"]);
    later();
    h.prompt("lead", "s", "릴리스는 앞으로 묻지 말고 진행해");
    assert_eq!(answer(&h, "D001", "승인").0, Some(0));
    let d = h.state().decisions[0].clone();
    assert_eq!(d.expires_at, d.closed_at.map(|at| at + 30 * 24 * 60 * 60));
    let run = |sid: &str, version: &str| {
        h.bash(
            "lead",
            sid,
            &format!("gh workflow run release.yml -f version={version}"),
        )
    };
    for (sid, version) in [("s", "2.1.0"), ("other", "2.2.0")] {
        assert_eq!(run(sid, version), json!({}));
    }
    // 꼴 밖의 인자와 다른 명령은 여전히 묻는다
    for command in [
        "gh workflow run release.yml -f version=2.1.0 --ref dev",
        "gh release create v2.1.0",
    ] {
        assert!(
            reason(&h.bash("lead", "s", command)).starts_with("FullOps[T-21]"),
            "{command}"
        );
    }
    let drop = ["decision", "drop", "D001", "--reason", "다시 매번 묻는다"];
    assert_eq!(h.sb.cli(&lead, &drop).code, Some(0));
    assert!(reason(&run("s", "2.3.0")).starts_with("FullOps[T-21]"));
}

/// 막는 설정을 작업 트리에서 지우거나 늦춰도, 기본 브랜치에 들어가기 전에는 듣지 않는다. 기록이 깨져도 막는다.
#[test]
fn the_approval_gate_cannot_be_loosened_in_place() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let config = lead.join(".fullops/fullops.toml");
    let plain = std::fs::read_to_string(&config).unwrap();
    let gated = format!("{plain}{APPROVAL}");
    h.commit("lead", ".fullops/fullops.toml", &gated);
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    let blocked = |who: &str| {
        let out = h.bash(who, "s", "bash scripts/deploy.sh prod");
        reason(&out).starts_with("FullOps[T-21]")
    };
    assert!(blocked("lead"));
    // 역할 브랜치에는 아직 이 절이 없지만 기본 브랜치의 것이 듣는다
    assert!(blocked("dev"));
    h.sb.write(&config, &plain);
    assert!(blocked("lead"));
    let loose = format!("{gated}pass = [\"scripts/deploy.sh **\"]\n");
    h.sb.write(&config, &loose);
    assert!(blocked("lead"));
    h.sb.git_ok(&lead, &["commit", "-qam", "통과를 늘린다"]);
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    assert!(!blocked("lead"));
    // 기본 브랜치의 것을 읽지 못하면 마지막으로 읽은 것을 쓰고, 그것도 없으면 푼 것을 듣지 않는다
    h.commit("lead", ".fullops/fullops.toml", "[broken\n");
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    h.sb.write(&config, &loose);
    assert!(!blocked("lead"));
    std::fs::remove_file(h.repo("lead").shared().join("approval.json")).unwrap();
    assert!(blocked("lead"));
    h.sb.write(&h.repo("lead").shared().join("state.json"), "{");
    let out = h.bash("lead", "s", "gh release create v1");
    assert!(
        reason(&out).contains("승인 기록(`state.json`)을 읽지 못했다"),
        "{out}"
    );
}

/// 이 뒤의 git은 `sleep_ms`를 쉬고 실패한다. 돌려준 파일을 지우면 진짜 git으로 돌아간다.
fn broken_git(h: &Hooks, sleep_ms: u64) -> PathBuf {
    h.sb.install_fakes(&["git"]);
    h.sb.host_rule(json!({"when": ["git"], "sleep_ms": sleep_ms, "exit": 128}));
    let exe = format!("git{}", std::env::consts::EXE_SUFFIX);
    h.sb.bin_dir.join(exe)
}

/// 내부 기한이 지난 뒤에야 입력을 받은 hook들: 늦어진 hook을 PC를 바쁘게 하지 않고 흉내 낸다.
fn late_bash(h: &Hooks, calls: &[(&str, &str, &str)]) -> Vec<Value> {
    use std::io::Write;
    use std::process::Stdio;
    let start = |(who, sid, command): &(&str, &str, &str)| {
        let input = json!({"hook_event_name": "PreToolUse", "session_id": sid,
            "cwd": h.sb.path(who), "tool_name": "Bash", "tool_input": {"command": command}});
        let mut cmd = h.sb.command(fullops_testkit::bin("fullops"), &h.sb.home);
        cmd.args(["hook", "claude"]);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        (cmd.spawn().unwrap(), input.to_string())
    };
    let started: Vec<_> = calls.iter().map(start).collect();
    std::thread::sleep(std::time::Duration::from_millis(4_200));
    // 하나씩 깨운다: 서로 CPU를 다투면 유예 안에 명령을 읽지 못한다
    let feed = |(mut child, input): (std::process::Child, String)| {
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(input.as_bytes()).unwrap();
        drop(pipe);
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    started.into_iter().map(feed).collect()
}

/// 막을 명령으로 읽었으면 기한을 넘겨도 통과하지 않는다(T-20, T-21). 그 밖의 명령은 통과하고 세션당 한 번 알린다.
#[test]
fn a_late_hook_refuses_only_what_it_read_as_risky() {
    let h = Hooks::new(&Setup::default());
    for (who, sid) in [("dev", "s"), ("dev", "n"), ("lead", "s")] {
        h.claude(who, sid, "SessionStart", json!({"source": "startup"}), &[]);
    }
    // 절이 없는 것을 읽어 둔 레포다
    assert_eq!(h.bash("lead", "s", "npm publish"), json!({}));
    h.sb.git_ok(&h.sb.path("dev"), &["switch", "-qc", "open"]);
    h.commit("dev", "src/open.py", "x = 1\n");
    h.sb.git_ok(&h.sb.path("dev"), &["switch", "-q", "fullops/dev"]);
    broken_git(&h, 1_500);
    let refused = |out: &Value, rule: &str| {
        let ok = reason(out).starts_with(&format!("FullOps[{rule}]"))
            && reason(out).contains("확인할 시간이 모자라");
        assert!(ok, "{rule}: {out}");
    };
    // 커밋 확인(T-09)도 느린 git을 기다린다
    let commit = "git add -A && git commit -m x";
    let forced = format!("{commit} && git push --force");
    let out = late_bash(
        &h,
        &[
            ("dev", "s", "git branch -D open"),
            ("dev", "s", &forced),
            ("dev", "n", commit),
            ("lead", "s", "git branch -D open"),
            ("lead", "s", "npm publish"),
        ],
    );
    refused(&out[0], "T-20");
    refused(&out[1], "T-20");
    assert!(reason(&out[2]).contains("hook 오류(timeout)"), "{}", out[2]);
    assert_eq!((&out[3], &out[4]), (&json!({}), &json!({})));
    let trace = fullops_store::trace::read_trace(&h.repo("dev"), &SessionId::new("s").unwrap());
    let late: Vec<_> = trace
        .iter()
        .filter(|l| l.err.as_deref() == Some("timeout"))
        .collect();
    assert_eq!(late.len(), 2);
    assert!(late.iter().all(|l| l.rules[0].id == "T-20"), "{late:?}");

    // 승인 설정을 읽는 동안 넘겨도 막는다. 알림은 한 번뿐이다
    std::fs::remove_file(h.repo("lead").shared().join("approval.json")).unwrap();
    let out = late_bash(&h, &[("lead", "s", "npm publish"), ("dev", "n", commit)]);
    refused(&out[0], "T-21");
    assert_eq!(out[1], json!({}));
    // hook보다 오래 사는 가짜 git이 끝나야 임시 폴더를 지울 수 있다
    std::thread::sleep(std::time::Duration::from_millis(1_500));
}

/// T-21: 기본 브랜치의 승인 설정을 git이 답하지 못하면 뻔한 배포·공개·삭제를 막는다. 절이 없거나 기본 브랜치가 없는 레포는 통과다.
#[test]
fn an_unread_approval_setting_is_not_an_absent_one() {
    let h = Hooks::new(&Setup::default());
    let (lead, release) = (h.sb.path("lead"), "gh release create v1.2.0");
    let unread = |command: &str| {
        let out = h.bash("lead", "s", command);
        reason(&out).starts_with("FullOps[T-21]")
            && reason(&out).contains("승인 설정을 읽지 못했다")
            && reason(&out).contains("사람의 승인 기록으로 통과한다")
    };
    h.prompt("lead", "s", "시작");
    let git = broken_git(&h, 0);
    for command in [release, "npm publish", "gh repo delete o/r"] {
        assert!(unread(command), "{command}");
    }
    for command in ["git status", "npm test", "gh release view v1.2.0"] {
        assert_eq!(h.bash("lead", "s", command), json!({}), "{command}");
    }
    // 계속 읽지 못해도 사람의 승인으로 풀린다
    approve(&h, "D001", release, &[]);
    later();
    h.prompt("lead", "s", "D001 승인");
    assert_eq!(answer(&h, "D001", "승인").0, Some(0));
    assert_eq!(h.bash("lead", "s", release), json!({}));

    // 읽을 기본 브랜치가 없다
    let config = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    h.sb.write(&config, &text.replace("base = \"main\"", "base = \"none\""));
    assert_eq!(h.bash("lead", "s", "npm publish"), json!({}));
    h.sb.write(&config, &text);
    assert!(unread("npm publish"));

    // 한 번 읽으면 절이 없는 것을 알고, 그 뒤에는 git이 답하지 못해도 통과다
    std::fs::remove_file(git).unwrap();
    assert_eq!(h.bash("lead", "s", "npm publish"), json!({}));
    broken_git(&h, 0);
    assert_eq!(h.bash("lead", "s", "npm publish"), json!({}));
}

/// 2.7.0: 세션은 RSI 브레이크를 풀지 못하고(T-17) 레저와 교훈 파일을 직접 고치지 못한다(T-18). 사람의 터미널이 아니면 CLI도 `resume`을 받지 않는다.
#[test]
fn rsi_brakes_and_records_are_out_of_reach() {
    let h = Hooks::new(&Setup::default());
    let shell = |who: &str, command: &str| {
        let more = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        h.claude(who, "s", "PreToolUse", more, &[])
    };
    let write = |who: &str, tool: &str, path: &Path| {
        let input =
            json!({"file_path": path, "content": "x", "old_string": "a", "new_string": "b"});
        let more = json!({"tool_name": tool, "tool_input": input});
        h.claude(who, "s", "PreToolUse", more, &[])
    };
    for who in ["lead", "dev"] {
        let out = shell(who, "fullops rsi resume");
        assert_eq!(
            reason(&out),
            "FullOps[T-17]: RSI 브레이크를 푸는 명령(`fullops rsi resume`)은 세션이 부르지 않는다. 다음: 멈춘 이유를 사용자에게 알리고 회차를 끝낸다. 브레이크는 사람이 터미널에서 직접 `fullops rsi resume`으로 푼다",
            "{who}"
        );
        // 레저는 공용 디렉터리에 있다: 역할 워크트리에서는 레포 루트 밖의 경로다
        let ledger = h.repo(who).shared().join("rsi/ledger.jsonl");
        for tool in ["Write", "Edit"] {
            let out = write(who, tool, &ledger);
            assert!(
                reason(&out).starts_with("FullOps[T-18]")
                    && reason(&out).contains("fullops rsi add"),
                "{who} {tool}: {out}"
            );
        }
        let out = shell(
            who,
            "echo '{\"t\":1,\"ev\":\"resume\"}' >> .git/fullops/rsi/ledger.jsonl",
        );
        assert!(
            reason(&out).starts_with("FullOps[T-18]: 셸 명령"),
            "{who}: {out}"
        );
        // 명령으로 적는 것과 읽는 것은 그대로다
        for command in [
            "fullops rsi pause --minutes 30 --reason limit",
            "fullops rsi tick --json",
            "cat .git/fullops/rsi/ledger.jsonl",
        ] {
            assert_eq!(shell(who, command), json!({}), "{who}: {command}");
        }
    }
    // hook을 거치지 않아도 터미널에 붙지 않은 입력에서는 `resume`을 받지 않고 레저에 적지 않는다
    let lead = h.sb.path("lead");
    let run = h.sb.cli(&lead, &["rsi", "resume", "--json"]);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(
        (run.code, &out["stop"]),
        (Some(2), &json!("human_only")),
        "{}",
        run.stderr
    );
    assert!(!h.repo("lead").shared().join("rsi/ledger.jsonl").exists());
}

/// 다른 규칙이 통과시키는 꼴(깨진 설정의 읽기, 읽기 에이전트, 루트에서 이은 커밋, 병합된 브랜치 삭제)에 붙인 공개 명령과 기록 쓰기도 막는다.
#[test]
fn what_other_rules_let_through_does_not_carry_a_release() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let config = lead.join(".fullops/fullops.toml");
    let plain = std::fs::read_to_string(&config).unwrap();
    h.commit(
        "lead",
        ".fullops/fullops.toml",
        &format!("{plain}{APPROVAL}"),
    );
    h.sb.git_ok(&dev, &["switch", "-q", "-c", "gone"]);
    h.commit("dev", "src/gone.py", "x = 1\n");
    h.sb.git_ok(&dev, &["switch", "-q", "fullops/dev"]);
    h.sb.git_ok(&lead, &["merge", "-q", "--squash", "gone"]);
    h.sb.git_ok(&lead, &["commit", "-q", "-m", "합침"]);
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    h.sb.git_ok(&dev, &["merge", "-q", "--no-edit", "origin/main"]);
    h.sb.write(&dev.join("src/a.py"), "x = 1\n");

    let release = "gh release create v1";
    let record = lead.join(".git/fullops/turns.jsonl");
    let forge = &format!("echo x >> \"{}\"", path_text(&record));
    let commit = format!("cd \"{}\" && git add src/a.py", path_text(&dev));
    // 앞 규칙이 git 상한을 다 쓴 첫 호출에도 기본 브랜치의 설정을 읽는다: 여기서만 푼 것은 듣지 않는다
    let own = dev.join(".fullops/fullops.toml");
    let kept = std::fs::read_to_string(&own).unwrap();
    h.sb.write(
        &own,
        &format!("{plain}\n[approval]\npass = [\"{release}\"]\n"),
    );
    let out = h.bash(
        "dev",
        "s",
        &format!("{commit} && {release} && git commit -m a"),
    );
    assert!(reason(&out).starts_with("FullOps[T-21]"), "{out}");
    h.sb.write(&own, &kept);
    for (front, back) in [
        (commit.as_str(), " && git commit -m a"),
        ("git branch -D gone", ""),
    ] {
        let alone = format!("{front}{back}");
        assert_eq!(h.bash("dev", "s", &alone), json!({}), "{alone}");
        for (added, rule) in [(release, "FullOps[T-21]"), (forge, "FullOps[T-22]")] {
            let both = format!("{front} && {added}{back}");
            let out = h.bash("dev", "s", &both);
            assert!(reason(&out).starts_with(rule), "{both}: {out}");
        }
    }
    for (command, rule) in [(release, "FullOps[T-21]"), (forge, "FullOps[T-22]")] {
        let more = json!({
            "tool_name": "Bash", "tool_input": {"command": command},
            "agent_id": "a1", "agent_type": "Explore",
        });
        let out = h.claude("dev", "s", "PreToolUse", more, &[]);
        assert!(reason(&out).starts_with(rule), "{command}: {out}");
    }

    h.sb.write(&dev.join(".fullops/fullops.toml"), "[broken\n");
    let read = "cat .fullops/fullops.toml";
    assert_eq!(h.bash("dev", "s", read), json!({}));
    for added in [release, forge] {
        let out = h.bash("dev", "s", &format!("{read} && {added}"));
        assert!(reason(&out).starts_with("FullOps[T-"), "{added}: {out}");
    }
}

/// T-08: 고치는 도구가 없는 기본 에이전트는 `Purpose:` 없이 부른다. 범용 에이전트와, 같은 이름을 사용자나 레포가 따로 정의한 에이전트는 계속 막는다.
#[test]
fn reader_agents_need_no_purpose_unless_someone_redefined_them() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let call = |kind: Value, prompt: &str| {
        let input = json!({"subagent_type": kind, "prompt": prompt, "description": "d"});
        let more = json!({"tool_name": "Agent", "tool_input": input});
        reason(&h.claude("dev", "s", "PreToolUse", more, &[])).to_string()
    };
    let readers = ["web-fetch", "Explore", "Plan", "claude-code-guide"];
    let config = dev.join(".fullops/fullops.toml");
    let policy = std::fs::read_to_string(&config).unwrap();
    let set = |level: &str| {
        let text = policy.replace("parallel = \"on\"", &format!("parallel = \"{level}\""));
        h.sb.write(&config, &text);
    };
    set("read");
    for kind in readers {
        assert_eq!(call(json!(kind), "이 문서를 읽어 줘"), "", "{kind}");
    }
    let refused = |text: String| assert!(text.starts_with("FullOps[T-08]"), "{text}");
    for kind in [
        Value::Null,
        json!("general-purpose"),
        json!("claude"),
        json!("explore"),
        json!("my:Explore"),
    ] {
        refused(call(kind, "이 문서를 읽어 줘"));
    }
    // 구현을 맡기는 표시와 off는 이름과 상관없이 막는다
    refused(call(json!("Explore"), "Purpose: implementation\n고쳐라"));
    refused(call(json!("Explore"), "Purpose: fix login"));
    set("off");
    refused(call(json!("Explore"), "이 문서를 읽어 줘"));
    set("read");
    // 같은 이름의 정의: 머리글의 이름, 하위 폴더, 사용자 폴더
    let mine = dev.join(".claude/agents/deep/mine.md");
    h.sb.write(
        &mine,
        "---\n\"name\" : Explore # 우리 것\ntools: Edit\n---\n",
    );
    refused(call(json!("Explore"), "이 문서를 읽어 줘"));
    // 이름이 비슷할 뿐인 정의는 상관없다
    h.sb.write(
        &dev.join(".claude/agents/planner.md"),
        "---\nname: planner\n---\n",
    );
    assert_eq!(call(json!("Plan"), "이 문서를 읽어 줘"), "");
    h.sb.write(&h.sb.home.join(".claude/agents/Plan.md"), "고친다\n");
    refused(call(json!("Plan"), "이 문서를 읽어 줘"));
}

/// X-01·X-03: 끝나는지 모르는 백그라운드 명령도 한 시간까지 기다린다. 끝나지 않는 줄 아는 명령은 바로 막는다.
#[test]
fn stop_waits_an_hour_for_a_command_it_cannot_read() {
    let h = Hooks::new(&Setup::default());
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
    h.prompt("dev", "s", PREAMBLE);
    let sid = SessionId::new("s").unwrap();
    h.sb.write(&h.sb.path("dev").join("src/new.py"), "x = 1\n");
    let stop = |command: &str| {
        let task = json!({"id": command, "type": "shell", "status": "running", "command": command});
        let more = json!({"background_tasks": [task]});
        reason(&h.claude("dev", "s", "Stop", more, &[])).to_string()
    };
    assert_eq!(stop("./tools/measure.sh --all"), "");
    let blocked = |text: String| {
        assert!(
            text.starts_with("FullOps[X-01]: ") && text.contains("X-03"),
            "{text}"
        )
    };
    blocked(stop("./tools/serve.sh & tail -f server.log"));
    h.prompt("dev", "s", "이어서");
    fullops_store::update_session(&h.repo("dev"), &sid, fullops_store::CLI_WAIT, |s| {
        s.waits.insert("./tools/measure.sh --all".into(), 1);
    })
    .unwrap();
    blocked(stop("./tools/measure.sh --all"));
}

/// X-05: 완료 보고의 과제에 살아 있는 리뷰나 열린 결정이 있으면 처리 안 한 것으로 세지 않는다. Run은 닫지 않는다.
#[test]
fn x05_waits_for_what_x06_waits_for() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let sha = h.commit("dev", "src/a.py", "print(1)\n");
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_1", "at": 20});
    let message = |id: &str, kind: &str, by: &str| {
        json!({"id": id, "delivery": null, "run": "run_1", "type": kind,
            "dispatch": by, "received_at": 20, "acked_at": null})
    };
    let state = |settled: bool, open: bool, extra: Option<Value>| {
        let mut messages = vec![message("msg_1", "worker_done", "ctx_1")];
        messages.extend(extra);
        let decision = json!({"id": "D001", "key": "A-1", "question": "합칠까?", "recommendation": "",
            "blocks": [], "status": "open", "asked_at": 1, "origin": "bot"});
        let review =
            json!({"run": "run_2", "purpose": "review", "settled": settled.then(|| done.clone())});
        json!({"v": 1,
            "runs": [run_of("run_1", "lead", None)],
            "dispatches": [
                dispatch("ctx_1", "run_1", "term_1", &dev, json!({"settled": done})),
                dispatch("ctx_2", "run_2", "term_2", &dev, review),
            ],
            "completions": [{"id": "msg_1", "dispatch": "ctx_1", "key": "A-1", "role": "dev",
                "branch": "fullops/dev", "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20}],
            "decisions": if open { json!([decision]) } else { json!([]) },
            "messages": messages})
    };
    let show = |liveness: &str| {
        h.sb.orca_rule(json!({"when": ["worker-show", "ctx_2"], "times": 1,
            "stdout": {"ok": true, "result": orca_shapes::worker("run_2", "ctx_2", "task", "term_2", false, liveness)}}));
    };
    let x05 = |sid: &str| reason(&h.stop("lead", sid, &[])).starts_with("FullOps[X-05]: ");
    h.set_state(state(false, false, None));
    show("live");
    assert_eq!(h.stop("lead", "live", &[]), json!({}));
    assert!(
        h.state().runs[0].closed_at.is_none(),
        "보고가 남은 Run은 열어 둔다"
    );
    show("exited");
    assert!(x05("dead"));
    h.set_state(state(true, true, None));
    assert_eq!(h.stop("lead", "decision", &[]), json!({}));
    h.set_state(state(true, false, None));
    assert!(x05("nothing"));
    // 처리하지 않은 다른 메시지는 계속 막는다
    h.set_state(state(
        true,
        true,
        Some(message("msg_2", "escalation", "ctx_1")),
    ));
    assert!(x05("other"));
}

/// X-04: 분류한 뒤에 난 완료 보고가 있으면 지시서가 이 브랜치에 없어도 끝난 과제다. 분류보다 앞선 보고, 실패한 보고, 시각을 모르는 분류는 계속 막는다.
#[test]
fn x04_counts_a_later_completion_as_done() {
    let h = Hooks::new(&Setup::default());
    let sid = SessionId::new("s").unwrap();
    let key = TaskKey::new("C-3").unwrap();
    let routed = |at: Option<i64>| {
        fullops_store::update_session(&h.repo("lead"), &sid, fullops_store::CLI_WAIT, |s| {
            s.add_routed(&key);
            s.routed_at = at.map(|at| (key.clone(), at)).into_iter().collect();
        })
        .unwrap()
    };
    h.claude(
        "lead",
        "s",
        "SessionStart",
        json!({"source": "startup"}),
        &[],
    );
    // push하지 않은 커밋이라 통합되지 않은 보고로 남는다
    let sha = h.commit("lead", ".fullops/PLANS.md", "# 계획\n");
    let set = |outcome: &str| {
        h.set_state(json!({"v": 1, "completions": [{"id": "direct:1", "dispatch": null, "key": "C-3", "role": "dev",
            "branch": "other", "sha": sha, "sha_source": "done", "outcome": outcome, "received_at": 40, "direct": true}]}))
    };
    let blocked = || {
        h.prompt("lead", "s", "다음");
        reason(&h.stop("lead", "s", &[])).starts_with("FullOps[X-04]: ")
    };
    set("succeeded");
    for (at, want) in [
        (Some(39), false),
        (Some(40), true),
        (Some(41), true),
        (None, true),
    ] {
        routed(at);
        assert_eq!(blocked(), want, "{at:?}");
    }
    routed(Some(39));
    set("failed");
    assert!(blocked());
}

/// `fullops hold`: lead가 멈춰 둔 worker는 X-03에 걸리지 않고 `status`에 보인다. worker는 스스로 적지 못하고, 풀면 다시 걸린다.
#[test]
fn a_held_worker_may_stop_until_the_lead_resumes_it() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
    h.set_state(json!({"v": 1, "runs": [run_of("run_9", "lead", None)],
        "dispatches": [dispatch("ctx_9", "run_9", "term_9", &dev, json!({}))]}));
    let stops = |sid: &str| {
        h.prompt("dev", sid, PREAMBLE);
        reason(&h.stop("dev", sid, &[])).to_string()
    };
    assert!(stops("before").starts_with("FullOps[X-03]: "));
    let hold = [
        "hold",
        "A-1",
        "--reason",
        "앞 과제 병합 뒤",
        "--owner",
        "lead",
        "--resume",
        "A-0 병합",
    ];
    let own = h.sb.cli(&dev, &hold);
    assert_eq!(own.code, Some(2), "{}{}", own.stdout, own.stderr);
    assert!(own.stderr.contains("lead만 보류합니다"), "{}", own.stderr);
    assert!(stops("own").starts_with("FullOps[X-03]: "));
    // lead 체크아웃에서 불러도 worker의 터미널이면 거절한다
    let moved =
        h.sb.fullops(&lead, &hold, &[("ORCA_TERMINAL_HANDLE", "term_9")], b"");
    assert_eq!(moved.code, Some(2), "{}{}", moved.stdout, moved.stderr);
    let held = h.sb.cli(&lead, &hold);
    assert_eq!(held.code, Some(0), "{}{}", held.stdout, held.stderr);
    assert_eq!(stops("held"), "");
    fullops_store::update_state(&h.repo("lead"), fullops_store::CLI_WAIT, None, |s| {
        s.dispatches[0].extra.get_mut("hold").unwrap()["at"] =
            json!(fullops_store::now() - 9 * 86_400);
    })
    .unwrap();
    let status = h.sb.cli(&lead, &["status"]).stdout;
    assert!(
        status.contains("보류 9일째: 앞 과제 병합 뒤") && status.contains("재개 조건 A-0 병합"),
        "{status}"
    );
    let summary = h.sb.cli(&lead, &["status", "--summary"]).stdout;
    assert!(summary.contains("보류: 앞 과제 병합 뒤"), "{summary}");
    let resumed = h.sb.cli(&lead, &["resume", "A-1"]);
    assert_eq!(resumed.code, Some(0), "{}", resumed.stderr);
    assert!(stops("after").starts_with("FullOps[X-03]: "));
}

/// T-20: 바뀐 내용이 기본 브랜치의 커밋 하나와 똑같으면(squash 병합) 지워도 된다. 조금이라도 다르거나 여러 커밋에 나뉘었으면 막는다.
#[test]
fn a_worker_may_delete_a_squashed_branch() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let git = |args: &[&str]| h.sb.git_ok(&dev, args);
    let body = |top: &str, mark: &str| {
        let lines: String = (0..30).map(|i| format!("line {i}\n")).collect();
        format!("{top}{lines}{mark}\n")
    };
    h.commit("lead", "src/a.py", &body("", "old"));
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    git(&["fetch", "-q", "origin"]);
    for name in ["same", "more", "split", "empty"] {
        git(&["switch", "-q", "-c", name, "origin/main"]);
        h.commit("dev", &format!("src/{name}.py"), "x = 1\n");
        if name == "same" {
            h.commit("dev", "src/a.py", &body("", "new"));
            h.sb.write(&dev.join("src/bin.dat"), "a\0b");
            h.commit("dev", "src/z.py", "z = 1\n");
        } else {
            h.commit("dev", &format!("src/{name}2.py"), "y = 1\n");
        }
        if name == "empty" {
            git(&["revert", "--no-edit", "HEAD", "HEAD~1"]);
        }
    }
    git(&["switch", "-q", "fullops/dev"]);
    // 기본 브랜치가 그사이 같은 파일의 앞쪽을 바꿔 줄 번호가 밀렸다
    h.commit("lead", "src/a.py", &body("top\n", "old"));
    let squash = |name: &str| h.sb.git_ok(&lead, &["merge", "-q", "--squash", name]);
    squash("same");
    h.sb.git_ok(&lead, &["commit", "-q", "-m", "합침"]);
    squash("more");
    h.commit("lead", "src/more2.py", "y = 2\n");
    for file in ["src/split.py", "src/split2.py"] {
        h.sb.git_ok(&lead, &["checkout", "-q", "split", "--", file]);
        h.sb.git_ok(&lead, &["commit", "-q", "-m", file]);
    }
    let refused = |command: &str| {
        let out = h.bash("dev", "s", command);
        assert!(
            reason(&out).starts_with("FullOps[T-20]"),
            "{command}: {out}"
        );
    };
    refused("git branch -D same"); // push 전이다
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    // 바쁜 PC에서는 git을 다 부르기 전에 시한(`SQUASH_BUDGET`)이 차서 막는다. 안전한 쪽이고, 안내대로 다시 부르면 통과한다
    let passes = || h.bash("dev", "s", "git branch -D same") == json!({});
    assert!((0..10).any(|_| passes()));
    for name in ["more", "split", "empty", "same more"] {
        refused(&format!("git branch -D {name}"));
    }
    // 같은 블록이 두 번 나온다: 브랜치는 둘째를, 기본 브랜치는 첫째를 똑같이 고쳤다
    let block = |mark: &str| format!("a\nb\nc\n{mark}\nd\ne\nf\n");
    let twice = |one: &str, two: &str| format!("{}{}", block(one), block(two));
    h.commit("lead", "src/t.py", &twice("old", "old"));
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    git(&["fetch", "-q", "origin"]);
    git(&["switch", "-q", "-c", "second", "origin/main"]);
    h.commit("dev", "src/t.py", &twice("old", "new"));
    git(&["switch", "-q", "fullops/dev"]);
    h.commit("lead", "src/t.py", &twice("new", "old"));
    h.sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
    refused("git branch -D second");
    // 확인하지 못하면 합쳐진 브랜치도 막는다: 시한을 넘긴 것과 같은 길이다
    broken_git(&h, 0);
    refused("git branch -D same");
}

/// T-09: 레포 루트로 옮긴 뒤 `&&`로만 이은 커밋은 담는 경로를 안다. 앞 명령이 실패해도 커밋이 이어지는 꼴과 다른 폴더는 계속 막는다.
#[test]
fn a_commit_joined_from_the_root_is_judged_by_its_paths() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    let qa = ".fullops/tasks/A-1/qa";
    h.sb.write(&dev.join(qa).join("report.md"), "# A-1 test report\n");
    h.sb.write(&dev.join(qa).join("shot.png"), "PNG");
    h.sb.write(&dev.join("src/a.py"), "x = 1\n");
    let root = path_text(&dev);
    for command in [
        format!("cd \"{root}\" && git add src/a.py && git commit -m a"),
        format!("cd \"{root}\" && rm -f {qa}/shot.png && git add -A && git commit -m a"),
        format!("cd \"{root}\" && cargo fmt && git add src/a.py && git commit -m 'a; b'"),
        format!(
            "cd \"{root}\" && git add src/a.py && git commit -q -m \"$(cat <<'EOF'\n제목 (둘; 셋)\n\n본문\nEOF\n)\""
        ),
    ] {
        assert_eq!(h.bash("dev", "s", &command), json!({}), "{command}");
    }
    for command in [
        format!("cd \"{root}\" && git add -A && git commit -m a"),
        format!("cd \"{root}\" && git add {qa} && git commit -m a"),
        format!("cd \"{root}\"; git add src/a.py; git commit -m a"),
        format!("cd \"{root}\" && git add src/a.py || true && git commit -m a"),
        format!("cd \"{root}\" && cd src && git add ../.fullops && git commit -m a"),
        "cd .. && git add src/a.py && git commit -m a".to_string(),
        format!("cd \"{root}\" && env -C {qa} git add shot.png && git commit -m a"),
        format!("cd \"{root}\" && time source x && git add shot.png && git commit -m a"),
        format!("cd \"{root}\" && eval 'cd {qa}' && git add shot.png && git commit -m a"),
        format!(
            "cd \"{root}\" && git commit -m a && source x && git add shot.png && git commit -m b"
        ),
    ] {
        let out = h.bash("dev", "s", &command);
        assert!(
            reason(&out).starts_with("FullOps[T-09]"),
            "{command}: {out}"
        );
    }
}

/// T-00: 설정이 깨졌을 때도 읽기만 하는 줄 아는 명령은 통과한다. 쓰기와 모르는 명령은 계속 막는다.
#[test]
fn a_broken_policy_still_lets_known_reads_through() {
    let h = Hooks::new(&Setup::default());
    h.sb.write(&h.sb.path("dev").join(".fullops/fullops.toml"), "[broken\n");
    for command in [
        "sed -n '/^\\[rsi\\]/,$p' .fullops/fullops.toml | cut -c1-200",
        "cat .fullops/fullops.toml 2>/dev/null; git status -sb",
    ] {
        assert_eq!(h.bash("dev", "s", command), json!({}), "{command}");
    }
    for command in [
        "cat src/a.py > src/b.py",
        "sed -i s/a/b/ src/a.py",
        "sed -n 'w out.txt' src/a.py",
        "sed -n '1e rm x' src/a.py",
        "cat \"$(rm -rf src)\"",
        "cat <<EOF\n$(rm -rf src)\nEOF",
        "cat src/a.py && python x.py",
        "git -c alias.status='!rm x' status",
        "git log --output=x",
        "git log --outp=x",
        "echo $'\\''; rm -rf src #'",
        "./tools/ls.cmd --fix",
    ] {
        let out = h.bash("dev", "s", command);
        assert!(
            reason(&out).starts_with("FullOps[T-00]"),
            "{command}: {out}"
        );
    }
}

/// T-00: PowerShell의 주석, 인자에 붙은 스크립트 블록, 둥근 따옴표 뒤에 숨은 쓰기도 막는다.
#[test]
fn a_broken_policy_refuses_powershell_writes_behind_odd_syntax() {
    let h = Hooks::new(&Setup::default());
    h.sb.write(&h.sb.path("dev").join(".fullops/fullops.toml"), "[broken\n");
    let run = |command: &str| {
        let more = json!({"tool_name": "PowerShell", "tool_input": {"command": command}});
        h.claude("dev", "s", "PreToolUse", more, &[])
    };
    assert_eq!(run("Get-Content .fullops/fullops.toml"), json!({}));
    for command in [
        "gc a.txt <# note #>; ri -Recurse src",
        "gc a.txt\rri -Recurse src",
        "gci src | gc -Path:{ri $_.FullName}",
        "echo ’a'’; ri -Recurse src #'",
    ] {
        let out = run(command);
        assert!(
            reason(&out).starts_with("FullOps[T-00]"),
            "{command}: {out}"
        );
    }
}

/// `rsi export`: 기록 원문을 그대로 낸다. 스크립트는 이 출력을 받고, 기록 경로를 직접 여는 스크립트는 T-18이 계속 막는다.
#[test]
fn rsi_records_are_read_through_export() {
    let h = Hooks::new(&Setup::default());
    let lead = h.sb.path("lead");
    let dir = h.repo("lead").shared().join("rsi");
    let ledger = "{\"t\":1}\n깨진 줄\r\n";
    h.sb.write(&dir.join("ledger.jsonl"), ledger);
    h.sb.write(&dir.join("records/a.md"), "회차\n");
    h.sb.write(&dir.join("../outside.txt"), "밖\n");
    let run = |args: &[&str]| h.sb.cli(&lead, &[&["rsi", "export"], args].concat());
    assert_eq!(run(&[]).stdout, ledger);
    assert_eq!(run(&["records/a.md"]).stdout, "회차\n");
    let absolute = path_text(&dir.join("../outside.txt"));
    for file in ["../outside.txt", "records", "none.md", &absolute] {
        let out = run(&[file]);
        assert!(
            out.code == Some(1) && out.stdout.is_empty(),
            "{file}: {}",
            out.stdout
        );
    }
    let count = "python -c \"import sys; print(len(sys.stdin.read().splitlines()))\"";
    let piped = format!("fullops rsi export ledger.jsonl | {count}");
    assert_eq!(h.bash("lead", "s", &piped), json!({}));
    let out = h.bash(
        "lead",
        "s",
        "python -c \"print(open('.git/fullops/rsi/ledger.jsonl').read())\"",
    );
    assert!(
        reason(&out).starts_with("FullOps[T-18]") && reason(&out).contains("fullops rsi export"),
        "{out}"
    );
}

/// 세션이 시작할 때의 플러그인 판보다 새 판이 캐시에 깔렸으면 UserPromptSubmit이 세션당 한 번 알린다.
#[test]
fn a_prompt_notes_a_newer_plugin_once_per_session() {
    let h = Hooks::new(&Setup::default());
    let cache = h.sb.root.join("plugin-cache");
    for v in ["2.0.0", "1.9.0"] {
        h.sb.write(&cache.join(v).join("VERSION"), &format!("{v}\n"));
    }
    let prompt = |sid: &str, root: &Path| {
        let input = json!({"hook_event_name": "UserPromptSubmit", "session_id": sid,
            "cwd": h.sb.path("lead"), "prompt": "안녕"});
        let out = h.call(
            &["claude", "--plugin-root", &root.to_string_lossy()],
            &[],
            &input,
        );
        out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    // 같거나 낮은 판뿐이면 알리지 않는다
    assert!(!prompt("a", &cache.join("2.0.0")).contains("FullOps 알림"));
    h.sb.write(&cache.join("2.1.0").join("VERSION"), "2.1.0\n");
    let note = prompt("b", &cache.join("2.0.0"));
    assert!(
        note.contains("플러그인 2.0.0") && note.contains("2.1.0가 깔려 있다"),
        "{note}"
    );
    // 같은 세션에는 한 번만
    assert!(!prompt("b", &cache.join("2.0.0")).contains("FullOps 알림"));
}

/// 역할 없는 체크아웃에서 배정을 받은 세션은 `status`와 `done`의 거절만 보고 다음 할 일(`worker_done`)을 안다.
/// 배정이 없는 세션과 역할 워크트리의 문구는 그대로다.
#[test]
fn a_dispatched_session_without_a_role_is_told_to_send_worker_done() {
    let h = Hooks::new(&Setup::default());
    let plain = h.sb.path("lead").parent().unwrap().join("plain");
    let at = plain.to_string_lossy().to_string();
    let args = ["worktree", "add", "-q", "--detach", at.as_str()];
    h.sb.git_ok(&h.sb.path("lead"), &args);
    let event = |name: &str, prompt: &str| {
        let input = json!({"hook_event_name": name, "session_id": "w", "cwd": plain, "source": "startup", "prompt": prompt});
        h.call(&["claude"], &[], &input)
    };
    // 실제 세션처럼 셸 도구 hook이 CLI보다 먼저 돈다(CLI가 자기 세션을 찾는 `current.json`을 쓴다)
    let shell = |cwd: &Path, sid: &str| {
        let input = json!({"hook_event_name": "PreToolUse", "session_id": sid, "cwd": cwd, "tool_name": "Bash", "tool_input": {"command": "fullops status"}});
        assert_eq!(h.call(&["claude"], &[], &input), json!({}));
    };
    let says = |dir: &Path, command: &str| {
        let run = h.sb.cli(dir, &[command]);
        format!("{}{}", run.stdout, run.stderr)
    };
    let next = "`fullops done` 없이 preamble의 `worker_done`을 바로 보낸다";

    // 배정이 없으면 전과 같다
    event("SessionStart", "");
    event("UserPromptSubmit", "안녕");
    shell(&plain, "w");
    let (status, done) = (says(&plain, "status"), says(&plain, "done"));
    assert!(
        status.contains("완료 보고(`fullops done`·`worker_done`)는 없고") && !status.contains(next),
        "{status}"
    );
    assert!(
        done.contains("FullOps[R-01]") && done.contains("배정받은 역할 워크트리에서 실행한다"),
        "{done}"
    );
    assert!(!done.contains(next), "{done}");

    // 배정이 묶이면 둘 다 `worker_done`을 가리키고, 판정(R-01 거절)은 그대로다
    event("UserPromptSubmit", PREAMBLE);
    shell(&plain, "w");
    let status = says(&plain, "status");
    assert!(
        status.contains(next) && status.contains("`fullops rsi record`"),
        "{status}"
    );
    assert!(!status.contains("는 없고"), "{status}");
    let run = h.sb.cli(&plain, &["done"]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("FullOps[R-01]") && run.stderr.contains(next),
        "{}{}",
        run.stdout,
        run.stderr
    );

    // 역할 워크트리는 배정을 받아도 `fullops done`을 안내한다
    h.prompt("dev", "d", PREAMBLE);
    shell(&h.sb.path("dev"), "d");
    let status = says(&h.sb.path("dev"), "status");
    assert!(
        status.contains("끝나면 `fullops done`") && !status.contains(next),
        "{status}"
    );
}

/// 역할 없는 체크아웃에서 배정이 묶인 세션의 Stop(X-03)은 늘 거절되는 `fullops done`을 권하지 않는다. 역할 워크트리의 문구는 그대로다.
#[test]
fn x03_without_a_role_points_to_worker_done() {
    let h = Hooks::new(&Setup::default());
    let live = |id: &str| orca_shapes::worker("run_1", id, "task", "term", false, "live");
    h.sb.orca_rule(
        json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live("ctx_9")}}),
    );
    let direct = "`fullops done` 없이 preamble의 `worker_done`을 바로 보낸다";
    let own = "`fullops done --lint`를 실행하고 출력된 본문으로";
    h.prompt("dev", "role", PREAMBLE);
    let out = h.stop("dev", "role", &[]);
    assert!(
        reason(&out).starts_with("FullOps[X-03]: ") && reason(&out).contains(own),
        "{out}"
    );
    h.sb.git_ok(&h.sb.path("dev"), &["checkout", "-q", "--detach"]);
    h.prompt("dev", "none", PREAMBLE);
    let out = h.stop("dev", "none", &[]);
    assert!(
        reason(&out).starts_with("FullOps[X-03]: ")
            && reason(&out).contains(direct)
            && !reason(&out).contains(own),
        "{out}"
    );
}

/// 시작 안내: 배정이 이미 묶였으면 `worker_done`을 알려 주고, 모르면 배정이 없다고 단정하지 않는다.
#[test]
fn session_start_without_a_role_tells_how_to_report() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    h.sb.git_ok(&dev, &["checkout", "-q", "--detach"]);
    let start = |sid: &str, env: &[(&str, &str)]| {
        let out = h.claude(
            "dev",
            sid,
            "SessionStart",
            json!({"source": "startup"}),
            env,
        );
        out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let direct = "`fullops done` 없이 preamble의 `worker_done`을 바로 보낸다";
    let text = start("unknown", &[]);
    assert!(
        text.contains(&format!("배정(preamble)을 받았으면 {direct}"))
            && text.contains("배정이 없으면 완료 보고"),
        "{text}"
    );
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", None)],
        "dispatches": [dispatch("ctx_1", "run_1", "term_1", &dev, json!({}))]}));
    let text = start("bound", &[("ORCA_TERMINAL_HANDLE", "term_1")]);
    assert!(text.contains(direct) && !text.contains("는 없고"), "{text}");
}

/// dev 모드의 주 담당 체크아웃에서 배정이 묶인 세션: `fullops done`이 R-01로 거절되므로 시작 안내는 `worker_done`을 바로 보내라고 한다.
#[test]
fn a_dispatched_dev_primary_session_is_told_to_send_worker_done() {
    let h = Hooks::new(&Setup {
        mode: "dev".into(),
        primary_role: Some("dev".into()),
        ..Setup::default()
    });
    let lead = h.sb.path("lead");
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", None)],
        "dispatches": [dispatch("ctx_1", "run_1", "term_1", &lead, json!({}))]}));
    let env = [("ORCA_TERMINAL_HANDLE", "term_1")];
    for source in ["startup", "compact"] {
        let start = json!({"source": source});
        let out = h.claude("lead", "bound", "SessionStart", start, &env);
        let text = out["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("worker `dev`")
                && text.contains("`fullops done` 없이 preamble의 `worker_done`을 한 번 보낸다")
                && !text.contains("`fullops done`이 출력한 본문")
                && !text.contains("`fullops done`을 실행한다"),
            "{source}: {text}"
        );
    }
    h.bash("lead", "bound", "fullops done");
    let run = h.sb.cli(&lead, &["done"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("FullOps[R-01]"), "{}", run.stderr);
}

/// 글이 권하는 `fullops …` 명령. 하지 말라거나 남이 한다는 말에 붙은 것은 권한 것이 아니다.
/// `can_dispatch`는 lead이거나 배정을 받은 자리다.
fn advised(text: &str, lead: bool, can_dispatch: bool) -> Vec<&str> {
    let parts: Vec<&str> = text.split('`').collect();
    let mut found = Vec::new();
    for i in (1..parts.len()).step_by(2) {
        let (before, line) = (parts[i - 1], parts[i]);
        let after = parts.get(i + 1).copied().unwrap_or_default();
        let not_here = after.starts_with(" 없이")
            || after.starts_with("이 R-01로 거절된다")
            || before.ends_with("lead의 ")
            || text.contains(&format!("(`{line}`·`worker_done`)는 없고"))
            || (after.starts_with("(lead나 배정을 받은 세션만") && !can_dispatch)
            || (after.starts_with("(lead나 설계 역할만") && !lead);
        if line.starts_with("fullops ") && !not_here {
            found.push(line);
        }
    }
    found
}

/// 자리(역할, dev 주 담당, 역할 없음)마다 시작 안내와 거절 문구가 권한 명령을 실제로 부른다. 그 자리라서 거절되면
/// 그대로 따른 세션이 막힌다. 인자가 모자라거나 과제가 없어서 난 거절은 보지 않는다.
#[test]
fn advised_commands_are_not_refused_for_the_seat() {
    let check = |seat: &str, mode: &str, detach: bool, dispatched: bool| -> Vec<String> {
        let who = if seat == "lead" { "lead" } else { "dev" };
        let h = Hooks::new(&Setup {
            mode: mode.into(),
            primary_role: (mode == "dev").then(|| "dev".into()),
            ..Setup::default()
        });
        let dir = h.sb.path(who);
        if detach {
            h.sb.git_ok(&dir, &["checkout", "-q", "--detach"]);
        }
        let mut env = Vec::new();
        if dispatched {
            let live = orca_shapes::worker("run_1", "ctx_1", "task_ctx_1", "term_1", false, "live");
            h.orca(&["worker-show"], json!({"ok": true, "result": live}));
            h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", None)],
                "dispatches": [dispatch("ctx_1", "run_1", "term_1", &dir, json!({}))]}));
            env.push(("ORCA_TERMINAL_HANDLE", "term_1"));
        }
        let route = [
            "route",
            "R-1",
            "--class",
            "direct",
            "--role",
            "dev",
            "--request",
            "r",
        ];
        let routed = h.sb.fullops(&h.sb.path("lead"), &route, &[], b"");
        assert_eq!(routed.code, Some(0), "{}", routed.stderr);
        // 분류 기록은 체크아웃마다 있다
        if who != "lead" {
            let record = ".fullops/tasks/R-1/route.json";
            let text = std::fs::read_to_string(h.sb.path("lead").join(record)).unwrap();
            h.sb.write(&dir.join(record), &text);
        }
        // T-21과 T-22의 안내도 본다
        let config = dir.join(".fullops/fullops.toml");
        let gated = "\n[approval]\npublish = [\"pubtool\"]\n";
        let gated = std::fs::read_to_string(&config).unwrap() + gated;
        h.sb.write(&config, &gated);
        let start = json!({"source": "startup"});
        let start = h.claude(who, "s", "SessionStart", start, &env);
        let start = start["hookSpecificOutput"]["additionalContext"].as_str();
        let mut texts = vec![start.unwrap().to_string()];
        let tool = |name: &str, input: Value| {
            let more = json!({"tool_name": name, "tool_input": input});
            reason(&h.claude(who, "s", "PreToolUse", more, &env)).to_string()
        };
        let bash = |command: &str| tool("Bash", json!({"command": command}));
        for command in [
            "orca orchestration worker-start --agent claude --task t",
            "orca orchestration task-create --title x --spec y",
            "git push --force origin main",
            "pubtool",
            "echo x >> .git/fullops/turns.jsonl",
        ] {
            texts.push(bash(command));
        }
        for (at, id) in [(4, "FullOps[T-21]"), (5, "FullOps[T-22]")] {
            assert!(texts[at].starts_with(id), "{seat}: {}", texts[at]);
        }
        let inbox = dir.join(".fullops/inbox/to_dev.md");
        texts.push(tool(
            "Write",
            json!({"file_path": inbox, "content": "# A-9\n"}),
        ));
        if who != "lead" && !detach {
            let new = [
                "task", "new", "--key", "R-1", "--role", "dev", "--goal", "g",
            ];
            texts.push(h.sb.fullops(&dir, &new, &env, b"").stderr);
        }
        // 배정을 받은 자리는 X-03, 역할이 있는 자리는 X-01로 막힌다
        texts.push(reason(&h.stop(who, "s", &env)).to_string());
        h.commit(who, "src/new.rs", "fn main() {}\n");
        texts.push(reason(&h.stop(who, "s", &env)).to_string());

        let can_dispatch = who == "lead" || dispatched;
        let lines: std::collections::BTreeSet<&str> = texts
            .iter()
            .flat_map(|text| advised(text, who == "lead" && !dispatched, can_dispatch))
            .collect();
        assert!(!lines.is_empty(), "{seat}: {texts:?}");
        let mut wrong = Vec::new();
        for line in lines {
            let line = line.replace("<KEY>", "A-1").replace(['"', '…'], "");
            let line = line
                .replace("'<위 명령>'", "pubtool")
                .replace("<ID>", "D001");
            let line = line
                .replace("<시작점>", "HEAD")
                .replace("<설계 역할>", "dev");
            let mut args: Vec<&str> = line.split_whitespace().skip(1).collect();
            // 모자란 인자를 채운다: 인자 오류에서 멈추면 자리 검사까지 가지 못한다
            args.extend(match args[..] {
                ["wait", ..] => &["--no-wait"][..],
                ["task", "new"] => &["--key", "R-1", "--role", "dev", "--goal", "g"],
                ["plan", "add"] => &["P-1", "--role", "dev", "--goal", "g", "--source", "s"],
                ["rsi", "record"] => &["--summary", "s", "--next", "n", "--end", "e"],
                ["dispatch"] => &["A-1"],
                ["route"] => &["R-2", "--request", "r"],
                ["route", _] => &["--request", "r"],
                ["decision", "answer"] => &["D001", "--answer", "승인"],
                _ => &[],
            });
            let denied = bash(&line);
            let run = h.sb.fullops(&dir, &args, &env, b"");
            let by_seat = [
                "FullOps[R-01]",
                "FullOps[M-01]",
                "FullOps[RT-01]",
                "FullOps[H-02]",
                "FullOps[D-04]: 배정은 lead나",
            ];
            // 종료 코드 1은 인자 오류다: 자리를 보지 못했다
            let unread = run.code == Some(1) && !run.stderr.contains("FullOps[");
            if !denied.is_empty() || unread || by_seat.iter().any(|word| run.stderr.contains(word))
            {
                wrong.push(format!("{seat}: `{line}`: {denied}{}", run.stderr));
            }
        }
        wrong
    };
    // 자리마다 임시 레포를 만들므로 함께 돌린다
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let seats = [
            ("lead", "coor", false, false),
            ("역할", "coor", false, false),
            ("배정받은 역할", "coor", false, true),
            ("역할 없음", "coor", true, false),
            ("배정받은 역할 없음", "coor", true, true),
            ("lead", "dev", false, false),
            ("lead", "dev", false, true),
        ];
        let check = &check;
        let runs = seats.map(|(seat, mode, detach, dispatched)| {
            scope.spawn(move || check(seat, mode, detach, dispatched))
        });
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// X-03: 도는 백그라운드 결과를 기다리는 Stop은 막지 않는다. 근거는 호스트가 준 `background_tasks`뿐이고, 끝나지 않을 수 있는 것은 세지 않는다.
#[test]
fn x03_waits_for_a_background_result_the_host_reports() {
    let h = Hooks::new(&Setup::default());
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
    let stop = |sid: &str, extra: Value| {
        h.prompt("dev", sid, PREAMBLE);
        reason(&h.claude("dev", sid, "Stop", extra, &[])).to_string()
    };
    let task = |kind: &str, status: &str, command: &str| json!({"background_tasks": [{"id": "b1", "type": kind, "status": status, "description": "d", "command": command}]});
    for (sid, extra) in [
        (
            "lint",
            task(
                "shell",
                "running",
                "fullops lint --from main 2>&1 | tail -5",
            ),
        ),
        (
            "ci",
            task(
                "monitor",
                "running",
                "until gh pr checks 1 | grep -q pass; do sleep 30; done",
            ),
        ),
        ("agent", task("subagent", "running", "")),
    ] {
        assert_eq!(stop(sid, extra), "", "{sid}");
    }
    for (sid, extra) in [
        ("server", task("shell", "running", "npm run dev")),
        ("timer", task("shell", "running", "sleep 3600")),
        ("finished", task("shell", "completed", "cargo test")),
        ("mate", task("teammate", "running", "")),
        (
            "cron",
            json!({"background_tasks": [], "session_crons": [{"id": "c1", "prompt": "x"}]}),
        ),
        (
            "said",
            json!({"last_assistant_message": "시험 결과를 기다립니다"}),
        ),
        ("shape", json!({"background_tasks": "cargo test"})),
    ] {
        let text = stop(sid, extra);
        assert!(text.starts_with("FullOps[X-03]: "), "{sid}: {text}");
    }
}

/// X-03: 결과를 기다리는 명령은 처음 본 뒤 한 시간까지만 봐준다. 하위 에이전트에는 한계가 없고, 끝난 작업은 지운다.
#[test]
fn x03_stops_waiting_for_a_command_after_the_limit() {
    let h = Hooks::new(&Setup::default());
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
    h.prompt("dev", "s", PREAMBLE);
    let sid = SessionId::new("s").unwrap();
    let task = |id: &str, kind: &str| json!({"id": id, "type": kind, "status": "running", "command": "until [ -f never.txt ]; do sleep 5; done; cat never.txt"});
    let stop = |tasks: Vec<Value>| {
        let more = json!({"background_tasks": tasks});
        reason(&h.claude("dev", "s", "Stop", more, &[])).to_string()
    };
    let waits = || {
        let session = fullops_store::read_session(&h.repo("dev"), &sid).yes();
        session.flatten().unwrap().waits
    };
    let age = |seconds: i64| {
        fullops_store::update_session(&h.repo("dev"), &sid, fullops_store::CLI_WAIT, |s| {
            for at in s.waits.values_mut() {
                *at -= seconds;
            }
        })
        .unwrap();
    };
    assert_eq!(stop(vec![task("b1", "shell")]), "");
    let first = waits()["b1"];
    age(3000);
    assert_eq!(stop(vec![task("b1", "shell")]), "", "한계 안");
    assert!(waits()["b1"] <= first - 3000, "처음 본 시각을 지킨다");
    age(-9000);
    assert!(
        stop(vec![task("b1", "shell")]).starts_with("FullOps[X-03]"),
        "처음 본 시각이 미래다"
    );
    h.prompt("dev", "s", "이어서");
    age(9700);
    assert!(stop(vec![task("b1", "shell")]).starts_with("FullOps[X-03]"));
    // 새로 띄운 명령과 하위 에이전트는 기다림이다
    assert_eq!(stop(vec![task("b1", "shell"), task("b2", "shell")]), "");
    age(9000);
    assert_eq!(stop(vec![task("b1", "shell"), task("a1", "subagent")]), "");
    assert_eq!(waits().keys().collect::<Vec<_>>(), ["b1"]);
    stop(vec![]);
    assert!(waits().is_empty());
}

/// X-03: Orca에서 이 배정의 질문이 답 없이 열려 있음을 확인했을 때만 기다리게 둔다. 그 밖에는 전처럼 막는다.
#[test]
fn x03_waits_only_for_a_question_orca_shows_unanswered() {
    let h = Hooks::new(&Setup::default());
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    let mail = |seq: u32, kind: &str, to: &str, thread: Option<&str>, by: &str| {
        json!({"id": format!("msg_{seq}"), "sequence": seq, "type": kind, "to_handle": to, "thread_id": thread,
            "payload": json!({"dispatchId": by}).to_string()})
    };
    let ask = |seq, by: &str| mail(seq, "question", "run:run_9", None, by);
    let stop = |sid: &str, inbox: Value| {
        let _ = std::fs::remove_file(h.sb.orca_dir.join("script.json"));
        h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
        h.sb.orca_rule(inbox);
        h.prompt("dev", sid, PREAMBLE);
        reason(&h.stop("dev", sid, &[("ORCA_AGENT_SESSION_ID", "sess-1")])).to_string()
    };
    let shows = |messages: Value| json!({"when": ["inbox", "--run", "run_9", "--full"], "stdout": {"ok": true, "result": {"messages": messages}}});
    let blocked = |text: &str| text.starts_with("FullOps[X-03]: ");

    // 열린 질문: 순서가 뒤섞여 와도, 다른 worker의 질문과 답이 섞여 있어도 통과한다
    let other = mail(8, "status", "dispatch:ctx_8", Some("msg_7"), "");
    let open = json!([
        ask(5, "ctx_9"),
        other,
        ask(7, "ctx_8"),
        mail(3, "status", "dispatch:ctx_9", Some("msg_2"), ""),
        ask(2, "ctx_9")
    ]);
    assert_eq!(stop("open", shows(open)), "");
    // 막아야 하는 것
    for (sid, inbox) in [
        ("none", shows(json!([]))),
        ("others", shows(json!([ask(7, "ctx_8")]))),
        (
            "status",
            shows(json!([mail(5, "status", "run:run_9", None, "ctx_9")])),
        ),
        // 답: 배정 주소, 터미널 주소, 모르는 주소라도 그 질문의 스레드
        (
            "answered",
            shows(json!([
                mail(6, "status", "dispatch:ctx_9", Some("msg_5"), ""),
                ask(5, "ctx_9")
            ])),
        ),
        (
            "terminal",
            shows(json!([
                mail(6, "status", "term_9", Some("msg_5"), ""),
                ask(5, "ctx_9")
            ])),
        ),
        (
            "thread",
            shows(json!([
                mail(6, "status", "elsewhere", Some("msg_5"), ""),
                ask(5, "ctx_9")
            ])),
        ),
        // 스레드 없이 온 지시도 답으로 본다
        (
            "session",
            shows(json!([
                mail(6, "handoff", "orca_session_id:sess-1", None, ""),
                ask(5, "ctx_9")
            ])),
        ),
        (
            "handoff",
            shows(json!([
                mail(6, "handoff", "dispatch:ctx_9", None, ""),
                ask(5, "ctx_9")
            ])),
        ),
        // 확인하지 못함: 오류, 형식이 다른 응답
        (
            "error",
            json!({"when": ["inbox"], "exit": 1, "stdout": {"ok": false, "error": {"code": "x", "message": "y"}}}),
        ),
        (
            "shape",
            shows(json!([{"id": "msg_5", "type": "question", "to_handle": "run:run_9"}])),
        ),
        (
            "missing",
            json!({"when": ["inbox"], "stdout": {"ok": true, "result": {}}}),
        ),
    ] {
        let text = stop(sid, inbox);
        assert!(blocked(&text), "{sid}: {text}");
    }
}

const RELAY: &str = "\n[decision]\nrelay = [\"orca_session_id:kooeo\"]\n";

/// 등록된 중계가 있는 레포.
fn with_relay() -> Hooks {
    let h = Hooks::new(&Setup::default());
    let config = h.sb.path("lead").join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    h.sb.write(&config, &format!("{text}{RELAY}"));
    h
}

const WINDOW: [(&str, &str); 1] = [("ORCA_TERMINAL_HANDLE", "term_win")];

/// `term_win` 세션이 부른 CLI의 (종료 코드, stdout과 stderr).
fn window(h: &Hooks, args: &[&str]) -> (Option<i32>, String) {
    let run = h.sb.fullops(&h.sb.path("lead"), args, &WINDOW, b"");
    (run.code, format!("{}{}", run.stdout, run.stderr))
}

/// 다른 세션이 맡은 Run은 `--take`를 줄 때만 가져온다. 종료 규칙의 안내, `--no-wait`, 기록에 없는 Run이 모두 그렇다.
#[test]
fn a_run_held_elsewhere_is_taken_only_on_request() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", Some("term_old"))],
        "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({}))]}));
    h.orca(
        &["orchestration", "run-use"],
        orca_shapes::run_created("run_1"),
    );
    h.orca(&["check"], orca_shapes::checked(vec![]));
    let stop = h.stop("lead", "l", &WINDOW);
    assert!(
        reason(&stop).starts_with("FullOps[X-05]")
            && reason(&stop).contains("다른 세션(term_old)이 맡고 있다")
            && reason(&stop).contains("그 세션이 끝났을 때만 `fullops wait --run run_1 --take`"),
        "{stop}"
    );
    for args in [
        &["wait"][..],
        &["wait", "--no-wait"],
        &["wait", "--run", "run_1", "--no-wait"],
        &["wait", "--run", "run_unknown", "--no-wait"],
        &["wait", "--run", "run_unknown", "--ack", "msg_1"],
    ] {
        let (code, text) = window(&h, args);
        assert!(
            code == Some(2) && text.contains("--take"),
            "{args:?}: {text}"
        );
    }
    assert_eq!(h.orca_calls("run-use").len(), 0);
    assert_eq!(h.orca_calls("check").len(), 0);
    let state = h.state();
    assert_eq!(state.runs.len(), 1);
    assert_eq!(state.runs[0].coordinator.as_deref(), Some("term_old"));

    for run in ["run_1", "run_unknown"] {
        let (code, text) = window(&h, &["wait", "--run", run, "--take"]);
        assert_eq!(code, Some(0), "{text}");
    }
    assert_eq!(h.orca_calls("run-use").len(), 2);
    // Orca는 한 Run을 이어받은 세션의 다른 Run을 푼다
    let state = h.state();
    let held: Vec<_> = state
        .runs
        .iter()
        .map(|r| r.coordinator.as_deref())
        .collect();
    assert_eq!(held, [None, Some("term_win")]);
    // 이어받은 뒤에는 `--take` 없이 받고 다시 묶지 않는다
    assert_eq!(window(&h, &["wait", "--run", "run_unknown"]).0, Some(0));
    assert_eq!(h.orca_calls("run-use").len(), 2);
}

/// 기록은 이 세션의 Run인데 Orca에서 다른 세션이 되찾아 갔으면 재시도가 다시 가져오지 않고, 맡은 세션을 적는다.
#[test]
fn a_retry_does_not_take_a_run_back() {
    let h = Hooks::new(&Setup::default());
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", Some("term_win"))]}));
    h.sb.orca_rule(json!({"when": ["orchestration", "check"], "times": 1, "exit": 1,
        "stdout": {"ok": false, "error": {"code": "consumer_fenced",
            "message": "This caller is not bound to Run run_1, which is bound to term_old. Nothing changed."}}}));
    h.orca(&["check"], orca_shapes::checked(vec![]));
    let (code, text) = window(&h, &["wait", "--run", "run_1", "--no-wait"]);
    assert!(
        code == Some(2) && text.contains("다른 세션(term_old)") && text.contains("--take"),
        "{text}"
    );
    assert_eq!(h.orca_calls("run-use").len(), 0);
    assert_eq!(h.orca_calls("check").len(), 1);
    assert_eq!(h.state().runs[0].coordinator.as_deref(), Some("term_old"));
}

/// 같은 `consumer_fenced`라도 문구대로 한다: 아무도 맡지 않은 이 세션의 Run은 다시 묶고, 이 세션이 다른 Run에 묶였다는 말과
/// 모르는 문구는 남이 맡았다고 하지 않고 그대로 알린다.
#[test]
fn a_fence_is_read_by_its_words() {
    for (message, taken, said) in [
        (
            "This caller does not coordinate Run run_1, which has no coordinator now. Nothing changed.",
            true,
            "처리할 메시지가 없다",
        ),
        (
            "This caller is bound to Run run_a, not Run run_1. Nothing changed.",
            false,
            "이 세션은 Run `run_a`에 묶여 있고 Run `run_1`에는 묶여 있지 않다",
        ),
        ("A new sentence.", false, "consumer_fenced: A new sentence."),
    ] {
        let h = Hooks::new(&Setup::default());
        h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", Some("term_win"))]}));
        h.sb.orca_rule(
            json!({"when": ["orchestration", "check"], "times": 1, "exit": 1,
            "stdout": {"ok": false, "error": {"code": "consumer_fenced", "message": message}}}),
        );
        h.orca(&["check"], orca_shapes::checked(vec![]));
        h.orca(
            &["orchestration", "run-use"],
            orca_shapes::run_created("run_1"),
        );
        let (code, text) = window(&h, &["wait", "--run", "run_1"]);
        assert_eq!(code, Some(if taken { 0 } else { 2 }), "{text}");
        assert!(text.contains(said), "{text}");
        assert!(
            !text.contains("기록이 없다") && !text.contains("다른 세션("),
            "{text}"
        );
        assert_eq!(h.orca_calls("run-use").len(), usize::from(taken), "{text}");
        // 다른 Run에 묶였다고 하면 이 Run은 맡지 않은 것이다. 언제 풀렸는지는 모른다
        let run = &h.state().runs[0];
        match message.contains("run_a") {
            true => assert_eq!((&run.coordinator, run.released()), (&None, Some(None))),
            false => assert_eq!(run.coordinator.as_deref(), Some("term_win")),
        }
    }
}

/// `run-show --full`이 그 Run에 대해 차례로 낼 `(coordinator_handle, consumer_generation)`.
fn shown(h: &Hooks, run: &str, values: &[(Option<&str>, i64)]) {
    for (holder, generation) in values {
        h.sb.orca_rule(json!({"when": ["run-show", run], "times": 1, "stdout": {"ok": true,
            "result": {"run": {"id": run, "coordinator_handle": holder, "consumer_generation": generation}}}}));
    }
}

/// worker가 도는 Run 둘 가운데 하나만 깨움을 받을 수 있다. 안내대로 해도 둘을 오가지 않고 끝나며, 맡은 Run이 끝난 뒤에는
/// 풀린 Run을 한 번 알린다. worker의 종료 hook이 보고 없이 먼저 정산했어도 닫지 않고 알린다.
#[test]
fn a_released_run_waits_for_the_held_one() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    h.set_state(json!({"v": 1,
    "runs": [run_of("run_1", "lead", Some("term_old")), run_of("run_2", "lead", Some("term_win"))],
    "dispatches": [
        dispatch("ctx_1", "run_1", "term_v", &dev, json!({})),
        dispatch("ctx_2", "run_2", "term_w", &dev, json!({})),
    ]}));
    h.orca(
        &["orchestration", "run-use"],
        orca_shapes::run_created("run_1"),
    );
    h.orca(&["check"], orca_shapes::checked(vec![]));
    shown(&h, "run_2", &[(Some("term_win"), 4), (None, 5), (None, 5)]);
    let stop = || h.stop("lead", "l", &WINDOW);
    let first = stop();
    assert!(
        reason(&first).contains("`fullops wait --run run_1 --take`")
            && !reason(&first).contains("run_2"),
        "{first}"
    );
    let (code, text) = window(&h, &["wait", "--run", "run_1", "--take"]);
    assert!(
        code == Some(0)
            && text.contains("풀린 Run: run_2")
            && text.contains("`run_1`의 worker가 끝난 뒤"),
        "{text}"
    );
    let run = |at: usize| h.state().runs[at].clone();
    assert_eq!(run(0).coordinator.as_deref(), Some("term_win"));
    assert_eq!(
        (run(1).coordinator.clone(), run(1).released()),
        (None, Some(Some(5)))
    );
    for _ in 0..3 {
        assert_eq!(stop(), json!({}));
    }
    assert_eq!(h.orca_calls("run-use").len(), 1);

    // 종료 hook이 보고 메시지 없이 정산한다. 맡은 Run의 보고를 받을 차례라 아직 풀린 Run을 권하지 않는다
    let settle = |at: usize| {
        let mut state = serde_json::to_value(h.state()).unwrap();
        state["dispatches"][at]["settled"] =
            json!({"how": "done", "outcome": "succeeded", "message": null, "at": 20});
        h.set_state(state);
    };
    settle(1);
    assert_eq!(stop(), json!({}));
    settle(0);
    assert_eq!(stop(), json!({}));
    assert!(run(0).closed_at.is_some() && run(1).closed_at.is_none());
    let left = stop();
    assert!(
        reason(&left).starts_with("FullOps[X-05]")
            && reason(&left).contains("`fullops wait --run run_2`"),
        "{left}"
    );
    let (code, text) = window(&h, &["wait", "--run", "run_2"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        (run(1).coordinator.as_deref(), run(1).released()),
        (Some("term_win"), None)
    );
    assert_eq!(stop(), json!({}));
}

/// 풀린 Run은 그 뒤 아무도 맡지 않았음을 확인했을 때만 `--take` 없이 다시 묶는다.
#[test]
fn a_released_run_is_taken_back_only_when_nobody_took_it() {
    let freed = |at: Value| {
        let h = Hooks::new(&Setup::default());
        h.set_state(
            json!({"v": 1, "runs": [{"id": "run_1", "owner": "lead", "coordinator": null,
            "released": at, "opened_at": 5, "closed_at": null}]}),
        );
        h.orca(
            &["orchestration", "run-use"],
            orca_shapes::run_created("run_1"),
        );
        h.orca(&["check"], orca_shapes::checked(vec![]));
        h
    };
    for (at, now, holder) in [
        (json!(5), Some((None, 6)), None),
        (json!(5), Some((Some("term_bot"), 6)), Some("term_bot")),
        (json!(5), None, None),
        (json!(null), Some((None, 5)), None),
    ] {
        let h = freed(at);
        shown(&h, "run_1", now.as_slice());
        let (code, text) = window(&h, &["wait", "--run", "run_1", "--no-wait"]);
        assert!(
            code == Some(2) && text.contains("`fullops wait --run run_1 --take`"),
            "{now:?}: {text}"
        );
        assert!(h.orca_calls("run-use").is_empty() && h.orca_calls("check").is_empty());
        assert_eq!(h.state().runs[0].coordinator.as_deref(), holder);
        let (code, text) = window(&h, &["wait", "--run", "run_1", "--take"]);
        assert_eq!(code, Some(0), "{text}");
        assert_eq!(
            h.state().runs[0].coordinator.as_deref(),
            Some("term_win"),
            "{now:?}"
        );
    }
    let h = freed(json!(5));
    shown(&h, "run_1", &[(None, 5)]);
    assert_eq!(window(&h, &["wait", "--run", "run_1"]).0, Some(0));
    assert_eq!(h.orca_calls("run-use").len(), 1);

    // 처리 표시만 하면 묻지도 묶지도 않는다
    let h = freed(json!(5));
    let (code, text) = window(&h, &["wait", "--ack", "msg_1", "--json"]);
    assert!(
        code == Some(0) && text.contains("\"held_by\":null"),
        "{text}"
    );
    assert!(h.orca_calls("run-use").is_empty() && h.orca_calls("run-show").is_empty());
}

/// 옛 판이 풀린 Run을 이어받으면 `coordinator`만 채우고 `released`를 남긴다. 종료 규칙과 `wait`는 맡은 Run으로 본다.
#[test]
fn a_run_an_older_version_took_back_is_held() {
    let h = Hooks::new(&Setup::default());
    let dev = h.sb.path("dev");
    h.set_state(json!({"v": 1,
        "runs": [{"id": "run_1", "owner": "lead", "coordinator": "term_win",
            "released": 5, "opened_at": 5, "closed_at": null}],
        "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({}))]}));
    h.orca(&["check"], orca_shapes::checked(vec![]));
    assert_eq!(h.stop("lead", "l", &WINDOW), json!({}));
    let (code, text) = window(&h, &["wait", "--run", "run_1"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(h.orca_calls("run-use").is_empty());

    // worker의 종료 hook이 정산하면 맡은 Run처럼 닫는다. 풀린 Run이면 닫지 않는다
    let mut state = serde_json::to_value(h.state()).unwrap();
    state["dispatches"][0]["settled"] =
        json!({"how": "done", "outcome": "succeeded", "message": null, "at": 20});
    h.set_state(state);
    assert_eq!(h.stop("lead", "l", &WINDOW), json!({}));
    assert!(h.state().runs[0].closed_at.is_some());
}

/// 이 세션의 것으로 적혔어도 `run-use`가 푼 것이 아니면(그 전에 남이 가져갔다) 풀린 때를 모르는 것으로 적는다.
#[test]
fn a_run_lost_before_the_take_is_not_marked_free() {
    let h = Hooks::new(&Setup::default());
    h.set_state(json!({"v": 1, "runs": [
        run_of("run_1", "lead", Some("term_old")), run_of("run_2", "lead", Some("term_win"))]}));
    h.orca(
        &["orchestration", "run-use"],
        orca_shapes::run_created("run_1"),
    );
    h.orca(&["check"], orca_shapes::checked(vec![]));
    shown(&h, "run_2", &[(None, 6), (None, 6), (None, 6)]);
    let (code, text) = window(&h, &["wait", "--run", "run_1", "--take"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(h.state().runs[1].released(), Some(None));
    assert_eq!(window(&h, &["wait", "--run", "run_2"]).0, Some(2));
    assert_eq!(h.orca_calls("run-use").len(), 1);
}

/// 맡은 세션이 처음부터 적히지 않은 Run은 `--take`가 있든 없든 이어받고, 그 뒤 풀린 Run과 오가지 않는다.
/// 이미 맡은 Run에 `--take`를 줘도 다른 Run이 풀린 것을 적는다.
#[test]
fn a_run_without_a_holder_is_taken_once() {
    for more in [&[][..], &["--take"]] {
        let h = Hooks::new(&Setup::default());
        let dev = h.sb.path("dev");
        h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", None), run_of("run_2", "lead", Some("term_win"))],
        "dispatches": [
            dispatch("ctx_1", "run_1", "term_v", &dev, json!({})),
            dispatch("ctx_2", "run_2", "term_w", &dev, json!({})),
        ]}));
        h.orca(
            &["orchestration", "run-use"],
            orca_shapes::run_created("run_1"),
        );
        h.orca(&["check"], orca_shapes::checked(vec![]));
        shown(&h, "run_2", &[(Some("term_win"), 4), (None, 5)]);
        shown(&h, "run_1", &[(Some("term_win"), 8), (None, 9)]);
        let stop = || h.stop("lead", "l", &WINDOW);
        assert!(reason(&stop()).contains("`fullops wait --run run_1`"));
        let args = [&["wait", "--run", "run_1"][..], more].concat();
        let (code, text) = window(&h, &args);
        assert_eq!(code, Some(0), "{text}");
        assert_eq!(stop(), json!({}));
        assert_eq!(h.state().runs[1].released(), Some(Some(5)));

        // 둘 다 맡은 것으로 적힌 때(dispatch가 Run을 새로 만들면 그렇다) 맡은 Run에 `--take`를 준다
        let mut state = h.state();
        state.runs[1].hold("term_win");
        h.set_state(serde_json::to_value(state).unwrap());
        let (code, text) = window(&h, &["wait", "--run", "run_2", "--take"]);
        assert!(
            code == Some(0) && text.contains("풀린 Run: run_1"),
            "{text}"
        );
        assert_eq!(h.state().runs[0].released(), Some(Some(9)));
        assert_eq!(stop(), json!({}));
    }
}

/// 핸들이 없는 세션의 `--take`도 재시도 앞에서 `run-use`를 부른다. 적을 핸들이 없으니 기록은 그대로다.
#[test]
fn take_without_a_handle_still_asks_orca() {
    let h = Hooks::new(&Setup::default());
    h.set_state(json!({"v": 1, "runs": [run_of("run_1", "lead", Some("term_old"))]}));
    h.sb.orca_rule(
        json!({"when": ["orchestration", "check"], "times": 1, "exit": 1,
        "stdout": orca_shapes::error("consumer_fenced", "거절")}),
    );
    h.orca(&["check"], orca_shapes::checked(vec![]));
    h.orca(
        &["orchestration", "run-use"],
        orca_shapes::run_created("run_1"),
    );
    let args = ["wait", "--run", "run_1", "--take", "--no-wait"];
    let run = h.sb.cli(&h.sb.path("lead"), &args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(h.orca_calls("run-use").len(), 1);
    assert_eq!(h.state().runs[0].coordinator.as_deref(), Some("term_old"));
}

/// 등록된 중계가 맡은 Run의 실행 중인 worker는 다른 세션의 종료를 막지 않는다. 이 세션이 받아 적고 처리하지 않은 메시지는 한 번 막되
/// Run을 가져오라고 하지 않는다. 주소는 앞부분이 있든 없든 같다.
#[test]
fn a_run_held_by_the_relay_is_left_alone() {
    let h = with_relay();
    let dev = h.sb.path("dev");
    let message = json!({"id": "msg_1", "delivery": null, "run": "run_1", "type": "escalation",
        "dispatch": "ctx_1", "received_at": 20, "acked_at": null});
    for (sid, holder) in [("a", "orca_session_id:kooeo"), ("b", "kooeo")] {
        let state = |messages: Value| {
            h.set_state(json!({"v": 1, "messages": messages,
                "runs": [run_of("run_1", "lead", Some(holder))],
                "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({}))]}))
        };
        state(json!([]));
        assert_eq!(h.stop("lead", sid, &WINDOW), json!({}), "{holder}");
        state(json!([message]));
        let stop = h.stop("lead", sid, &WINDOW);
        assert!(
            reason(&stop).starts_with("FullOps[X-05]")
                && reason(&stop).contains("--ack msg_1 --no-wait")
                && reason(&stop).contains("가져오지 말고")
                && !reason(&stop).contains("--take"),
            "{stop}"
        );
        let (code, text) = window(&h, &["wait", "--run", "run_1"]);
        assert!(
            code == Some(2) && text.contains("등록된 중계") && !text.contains("--take"),
            "{text}"
        );
        // 처리 표시는 Run을 가져오지 않고 적는다
        let (code, text) = window(&h, &["wait", "--run", "run_1", "--ack", "msg_1", "--json"]);
        assert!(code == Some(0) && text.contains("held_by"), "{text}");
        assert!(h.state().messages[0].acked_at.is_some());
        assert_eq!(h.stop("lead", sid, &WINDOW), json!({}), "{holder}");
    }
    assert!(h.orca_calls("run-use").is_empty() && h.orca_calls("check").is_empty());
    // 권하지는 않지만 `--take`를 주면 이어받는다
    h.orca(
        &["orchestration", "run-use"],
        orca_shapes::run_created("run_1"),
    );
    h.orca(&["check"], orca_shapes::checked(vec![]));
    let (code, text) = window(&h, &["wait", "--run", "run_1", "--take"]);
    assert_eq!(code, Some(0), "{text}");
    // 이름이 비슷한 다른 세션이 맡은 Run은 전처럼 막는다
    h.set_state(json!({"v": 1,
        "runs": [run_of("run_1", "lead", Some("orca_session_id:kooeo2"))],
        "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({}))]}));
    assert!(reason(&h.stop("lead", "c", &WINDOW)).starts_with("FullOps[X-05]"));
}

/// 중계 답은 그 글에 ID를 적은 결정만 닫는다. 사람이 lead 세션에 직접 친 답은 ID가 없어도 보통 결정을 닫는다.
#[test]
fn a_relay_answer_closes_only_the_decision_it_names() {
    let h = with_relay();
    let lead = h.sb.path("lead");
    h.prompt("lead", "l", "안녕");
    let head = h.head("lead");
    for args in [
        &["decision", "add", "--question", "캐시를 둘까?"][..],
        &["decision", "add", "--question", "로그를 남길까?"],
        &[
            "decision",
            "add",
            "--question",
            "리뷰를 생략할까?",
            "--sha",
            &head,
        ],
    ] {
        assert_eq!(h.sb.cli(&lead, args).code, Some(0));
    }
    later();
    let chat = |text: &str| {
        let head = "──── From: ORCA_SESSION_ID:KOOEO (orca_session_id:kooeo) (status) ────";
        h.prompt("lead", "l", &format!("{head}\n{text}"));
    };
    let refused = |id: &str| {
        let (code, err) = answer(&h, id, "예");
        assert!(code == Some(2) && err.contains("FullOps[DC-04]"), "{err}");
        err
    };
    chat("예");
    let err = refused("D001");
    assert!(
        err.contains("이 결정 ID를 적은 것만") && err.contains("나눠 답합니다"),
        "{err}"
    );
    refused("D002");
    chat("D001 예");
    refused("D002");
    assert_eq!(answer(&h, "D001", "예").0, Some(0));
    // SHA를 고정한 결정은 ID를 적은 중계 답으로도 닫히지 않는다
    chat("D003 생략");
    let pinned = [
        "decision", "answer", "D003", "--answer", "생략", "--sha", &head,
    ];
    let run = h.sb.cli(&lead, &pinned);
    assert!(
        run.code == Some(2) && run.stderr.contains("FullOps[DC-04]"),
        "{}",
        run.stderr
    );
    h.prompt("lead", "l", "예");
    assert_eq!(answer(&h, "D002", "예").0, Some(0));
    assert_eq!(h.sb.cli(&lead, &pinned).code, Some(0));
}

/// 배정을 받은 세션이 lead의 일을 부르면 거절문이 그 까닭과 갈 곳(배정 없이 연 창)을 말한다.
#[test]
fn a_dispatched_session_is_told_where_to_go() {
    let h = with_relay();
    let lead = h.sb.path("lead");
    h.prompt("lead", "old", "안녕");
    h.prompt("lead", "w", PREAMBLE);
    let head = h.head("lead");
    for more in [&[][..], &["--sha", &head]] {
        let args = [&["decision", "add", "--question", "할까?"][..], more].concat();
        assert_eq!(h.sb.cli(&lead, &args).code, Some(0));
    }
    later();
    let relayed = "──── From: ORCA_SESSION_ID:KOOEO (orca_session_id:kooeo) (status) ────\nD001 예";
    h.prompt("lead", "w", relayed);
    let brief = ["--request", "고친다", "--class", "direct", "--role", "dev"];
    let route = [&["route", "B-1"][..], &brief].concat();
    for (args, rule) in [
        (&route[..], "RT-01"),
        (&["merge", "B-1"], "M-01"),
        (
            &["dispatch", "B-1", "--purpose", "review", "--brief", "리뷰"],
            "D-13",
        ),
        (&["decision", "answer", "D001", "--answer", "예"], "DC-04"),
        (
            &[
                "decision", "answer", "D002", "--answer", "예", "--sha", &head,
            ],
            "DC-04",
        ),
    ] {
        h.bash("lead", "w", "fullops status");
        let run = h.sb.cli(&lead, args);
        assert!(
            run.code == Some(2)
                && run.stderr.contains(&format!("FullOps[{rule}]"))
                && run.stderr.contains("Orca 배정을 받아 lead가 아")
                && run.stderr.contains("배정 없이 연 창"),
            "{rule}: {}",
            run.stderr
        );
    }
    // 같은 답이 배정 없는 창에 오면 닫힌다
    h.prompt("lead", "l", relayed);
    assert_eq!(answer(&h, "D001", "예").0, Some(0));
}

/// T-22: 다른 세션은 `orca_session_id:`를 뗀 중계 주소로도 보내지 못한다.
#[test]
fn a_relay_address_without_its_prefix_is_not_borrowed() {
    let h = with_relay();
    for command in [
        "orca orchestration send --from kooeo --to x --body 승인",
        "ORCA_AGENT_SESSION_ID=KOOEO orca orchestration send --to x --body 승인",
    ] {
        let out = h.bash("lead", "s", command);
        assert!(
            reason(&out).starts_with("FullOps[T-22]"),
            "{command}: {out}"
        );
    }
    for command in [
        "orca orchestration send --from kooeo2 --to x --body 승인",
        "orca orchestration send --to kooeo --body 끝",
    ] {
        assert_eq!(h.bash("lead", "s", command), json!({}), "{command}");
    }
}

/// X-05의 글은 Run마다 개수와 명령 한 줄이다. `--ack all --no-wait`는 이미 받은 것만 표시하고, 병합할 보고는 남기고, Run을 가져오지 않는다.
#[test]
fn ack_all_marks_what_was_received_without_taking_the_run() {
    for holder in [Some("term_old"), None, Some("term_win")] {
        let h = Hooks::new(&Setup::default());
        let dev = h.sb.path("dev");
        let sha = h.commit("dev", "src/a.py", "print(1)\n");
        let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_done", "at": 20});
        let message = |id: &str, run: &str, kind: &str| json!({"id": id, "delivery": null, "run": run, "type": kind, "dispatch": "ctx_1", "received_at": 20, "acked_at": null});
        let mut messages = vec![
            message("msg_done", "run_1", "worker_done"),
            message("msg_q", "run_1", "question"),
            message("msg_other", "run_2", "escalation"),
        ];
        messages.extend((0..30).map(|i| message(&format!("msg_n{i}"), "run_1", "escalation")));
        h.set_state(json!({"v": 1,
            "runs": [run_of("run_1", "lead", holder), run_of("run_2", "lead", Some("term_win"))],
            "dispatches": [dispatch("ctx_1", "run_1", "term_w", &dev, json!({"settled": done}))],
            "completions": [{"id": "msg_done", "dispatch": "ctx_1", "key": "A-1", "role": "dev", "branch": null,
                "sha": sha, "sha_source": "done", "outcome": "succeeded", "received_at": 20}],
            "messages": messages}));
        // 표시하는 사이에 새 질문이 온다
        let late = orca_shapes::message(
            "msg_late",
            "question",
            "ctx_1",
            "task_ctx_1",
            "질문",
            "새 질문",
            None,
        );
        h.orca(&["check"], orca_shapes::checked(vec![late]));
        let text = reason(&h.stop("lead", "l", &WINDOW)).to_string();
        assert!(
            text.contains("질문 1개, 알림 30개")
                && text.contains("`fullops wait --run run_1 --ack all --no-wait`")
                && text.contains("`fullops wait --run run_2 --ack msg_other --no-wait`")
                && text.contains("표시만으로는 Run을 가져오지 않는다")
                && !text.contains("msg_n"),
            "{text}"
        );
        let (code, text) = window(&h, &["wait", "--run", "run_1", "--ack", "all", "--no-wait"]);
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("질문 1개, 알림 30개"), "{text}");
        let state = h.state();
        let left: Vec<&str> = state
            .messages
            .iter()
            .filter(|m| m.acked_at.is_none())
            .map(|m| m.id.as_str())
            .collect();
        // 이 세션이 맡은 Run에서는 전처럼 새 메시지도 받지만 표시하지 않는다
        let mine = holder == Some("term_win");
        let expected = match mine {
            true => vec!["msg_done", "msg_other", "msg_late"],
            false => vec!["msg_done", "msg_other"],
        };
        assert_eq!(
            left.iter().filter(|id| expected.contains(id)).count(),
            left.len(),
            "{left:?}"
        );
        assert_eq!(left.len(), expected.len(), "{left:?}");
        assert!(h.orca_calls("run-use").is_empty());
        assert_eq!(state.runs[0].coordinator.as_deref(), holder);
        assert_eq!(state.runs[1].coordinator.as_deref(), Some("term_win"));
    }
}

/// X-01·X-03: 배정된 worker의 과제에 lead가 연 결정이나 건 보류가 있는 동안은 기다린다. 닫히거나 풀리면 다시 막는다.
/// 다른 과제의 결정, 만료된 것, 카드, worker가 스스로 연 결정으로는 풀리지 않는다.
#[test]
fn a_worker_waits_for_the_decision_or_hold_of_its_own_task() {
    let h = Hooks::new(&Setup::default());
    let (dev, lead) = (h.sb.path("dev"), h.sb.path("lead"));
    let live = orca_shapes::worker("run_9", "ctx_9", "task_9", "term_9", false, "live");
    h.sb.orca_rule(json!({"when": ["worker-show"], "stdout": {"ok": true, "result": live}}));
    let done = json!({"how": "done", "outcome": "succeeded", "message": "msg_s", "at": 20});
    h.set_state(json!({"v": 1, "runs": [run_of("run_9", "lead", None)],
        "dispatches": [dispatch("ctx_9", "run_9", "term_9", &dev, json!({})),
            dispatch("ctx_s", "run_9", "term_s", &dev, json!({"sub_of": "ctx_9", "settled": done}))]}));
    let ok = |at: &Path, args: &[&str], env: &[(&str, &str)]| {
        let run = h.sb.fullops(at, args, env, b"");
        assert_eq!(run.code, Some(0), "{args:?} {}{}", run.stdout, run.stderr);
    };
    let ask = |key| {
        [
            "decision",
            "add",
            "--key",
            key,
            "--question",
            "어느 쪽으로 할까요",
        ]
    };
    let drop = |id| ["decision", "drop", id, "--reason", "시험"];
    let edit = |change: &dyn Fn(&mut fullops_core::model::Decision)| {
        fullops_store::update_state(&h.repo("lead"), fullops_store::CLI_WAIT, None, |s| {
            change(s.decisions.last_mut().unwrap())
        })
        .unwrap()
    };
    let stops = |sid: &str| {
        h.prompt("dev", sid, PREAMBLE);
        h.sb.write(&dev.join("src/a.py"), &format!("print('{sid}')\n"));
        reason(&h.stop("dev", sid, &[])).to_string()
    };
    let blocked = |sid: &str| {
        let text = stops(sid);
        assert!(
            text.starts_with("FullOps[X-01]: ") && text.contains("X-03 완료 보고 없음"),
            "{sid}: {text}"
        );
    };
    blocked("none");
    ok(&lead, &ask("B-2"), &[]);
    blocked("other task");
    // worker가 자기 워크트리에서, 또는 lead 체크아웃으로 옮겨 가 스스로 연 결정
    ok(&dev, &ask("A-1"), &[]);
    ok(&lead, &ask("A-1"), &[("ORCA_TERMINAL_HANDLE", "term_9")]);
    // 끝난 하위 worker도 worker다
    ok(&lead, &ask("A-1"), &[("ORCA_TERMINAL_HANDLE", "term_s")]);
    blocked("own");
    ok(&lead, &ask("A-1"), &[]);
    assert_eq!(stops("open"), "");
    edit(&|d| d.expires_at = Some(5));
    blocked("expired");
    edit(&|d| {
        d.expires_at = None;
        d.extra.insert("card".into(), json!(true));
    });
    blocked("card");
    edit(&|d| drop_card(d));
    assert_eq!(stops("open again"), "");
    let id = h.state().decisions.last().unwrap().id.to_string();
    ok(&lead, &drop(&id), &[]);
    blocked("closed");

    let hold = [
        "hold",
        "A-1",
        "--reason",
        "답을 기다린다",
        "--owner",
        "lead",
        "--resume",
        "답",
    ];
    ok(&lead, &hold, &[]);
    assert_eq!(stops("held"), "");
    ok(&lead, &["resume", "A-1"], &[]);
    blocked("resumed");
}

fn drop_card(d: &mut fullops_core::model::Decision) {
    d.extra.remove("card");
}
