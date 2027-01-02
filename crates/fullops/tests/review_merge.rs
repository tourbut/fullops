//! 묶음 E(리뷰·통합)의 통합 시험. 빌드한 `fullops`를 임시 레포와 임시 bare 원격에서 CLI로 돌린다.
//! 완료 보고는 묶음 C의 `dispatch`·`done`·`wait`가 `state.json`에 남기는 모양(docs/formats.md 4.1절)을
//! `fullops_store::update_state`로 적어 준비한다. C의 명령으로 시작하는 전체 흐름은 `scenarios/`의 파일에 있다.

use fullops_core::model::{
    Completion, DecisionId, DecisionStatus, Dispatch, DispatchId, DispatchReason, Followup,
    LintPass, LintResult, Message, MessageId, ModelTuple, Purpose, Reported, RoleId, Run, RunId,
    RunOwner, SessionId, SessionMode, Settled, SettledHow, Sha, ShaSource, SnapshotState, State,
    TaskKey, TestLevel, WorkOutcome, path_text,
};
use fullops_core::rules::approval::{Act, Approval, NO};
use fullops_store::{CLI_WAIT, Repo};
use fullops_testkit::{Sandbox, Setup, orca_shapes, run_scenario, scenario};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// macOS와 Linux에는 `python3`만 있을 수 있다.
const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// `tools/check.py`를 돌리는 lint 설정. `paths`가 없으면 적지 않는다.
fn python_check(paths: Option<&str>) -> String {
    let mut check = json!({ "name": "check", "run": [PYTHON, "tools/check.py"] });
    if let Some(paths) = paths {
        check["paths"] = json!([paths]);
    }
    json!({ "schema_version": 1, "commands": [check], "exclude": [], "rules": [] }).to_string()
}

struct World {
    sb: Sandbox,
    seq: u32,
    /// lead가 명령을 실행하는 체크아웃의 이름. `lead`는 기본 브랜치 체크아웃이다.
    lead: &'static str,
}

fn out(run: &fullops_testkit::Run) -> Value {
    serde_json::from_str(run.stdout.trim())
        .unwrap_or_else(|e| panic!("JSON이 아닙니다({e}): {} / {}", run.stdout, run.stderr))
}

/// 종료 코드와 출력에 있어야 할 글을 본다.
#[track_caller]
fn expect(run: &fullops_testkit::Run, code: i32, words: &[&str]) {
    let all = format!("{}{}", run.stdout, run.stderr);
    assert_eq!(run.code, Some(code), "{all}");
    for word in words {
        assert!(all.contains(word), "출력에 `{word}`가 없습니다: {all}");
    }
}

impl World {
    fn new() -> Self {
        Self {
            sb: Sandbox::with(&Setup::default()),
            seq: 0,
            lead: "lead",
        }
    }

    /// lead가 기본 브랜치 체크아웃이 아니라 coordinator 역할 워크트리 `coor`(브랜치 `fullops/coor`)에서 일한다.
    fn under_coordinator() -> Self {
        let roles = [("dev", "worker"), ("coor", "coordinator")];
        let setup = Setup {
            roles: roles.map(|(a, b)| (a.to_string(), b.to_string())).into(),
            ..Setup::default()
        };
        Self {
            sb: Sandbox::with(&setup),
            seq: 0,
            lead: "coor",
        }
    }

    fn lead(&self) -> PathBuf {
        self.sb.path(self.lead)
    }

    fn dev(&self) -> PathBuf {
        self.sb.path("dev")
    }

    fn repo(&self) -> Repo {
        fullops_store::discover(&self.lead()).unwrap().unwrap()
    }

    fn state(&self) -> State {
        fullops_store::read_state(&self.repo()).yes().unwrap()
    }

    fn edit(&self, f: impl FnOnce(&mut State)) {
        fullops_store::update_state(&self.repo(), CLI_WAIT, None, f).unwrap();
    }

    /// lead가 `fullops <args>`를 실행한다.
    fn cli(&self, args: &[&str]) -> fullops_testkit::Run {
        self.sb.cli(&self.lead(), args)
    }

    fn git(&self, who: &str, args: &[&str]) -> String {
        self.sb.git_ok(&self.sb.path(who), args)
    }

    fn commit(&self, who: &str, path: &str, text: &str) -> Sha {
        self.sb.write(&self.sb.path(who).join(path), text);
        self.git(who, &["add", "-A"]);
        self.git(who, &["commit", "-q", "-m", &format!("{path} 변경")]);
        Sha::new(self.git(who, &["rev-parse", "HEAD"])).unwrap()
    }

    /// worker가 코드 파일 하나를 `lines`줄로 쓰고 커밋한다.
    fn work(&self, path: &str, lines: usize) -> Sha {
        let body: String = (0..lines).map(|i| format!("print({i})\n")).collect();
        self.commit("dev", path, &body)
    }

    fn contains(&self, older: &str, newer: &str) -> bool {
        let lead = self.lead();
        self.sb
            .git(&lead, &["merge-base", "--is-ancestor", older, newer])
            .code
            == Some(0)
    }

    /// 묶음 C가 남기는 기록: 정산된 dispatch와 그 보고 메시지. Build면 `done`의 기록과 통합 대기 completion도 둔다.
    fn dispatched(&mut self, key: &str, purpose: Purpose, sha: &Sha, settled: bool) -> String {
        self.seq += 1;
        let n = self.seq;
        let (key, role) = (TaskKey::new(key).unwrap(), RoleId::new("dev").unwrap());
        let run = RunId::new("run_1").unwrap();
        let dispatch = DispatchId::new(format!("ctx_{n}")).unwrap();
        let message = MessageId::new(format!("msg_{n}")).unwrap();
        let (now, worktree) = (fullops_store::now(), path_text(&self.dev()));
        let work = purpose == Purpose::Build;
        let id = message.to_string();
        self.edit(|state| {
            if state.runs.is_empty() {
                state.runs.push(Run {
                    id: run.clone(),
                    owner: RunOwner::Lead,
                    coordinator: None,
                    opened_at: now - 200,
                    closed_at: None,
                    extra: Default::default(),
                });
            }
            state.dispatches.push(Dispatch {
                id: dispatch.clone(),
                request: format!("req_{n:016x}"),
                task_id: Some(format!("task_{n}")),
                run: run.clone(),
                key: key.clone(),
                role: role.clone(),
                purpose,
                tuple: ModelTuple {
                    agent: "claude".into(),
                    model: "test-model".into(),
                    effort: "medium".into(),
                },
                terminal: Some(format!("term_{n}")),
                worktree,
                session_mode: SessionMode::Fresh,
                reason: None,
                started_at: now - 100,
                bound_session: Some(SessionId::new("sid-dev").unwrap()),
                sub_of: None,
                brief: None,
                reported: work.then(|| Reported {
                    branch: "fullops/dev".into(),
                    sha: sha.clone(),
                    lint_head: Some(sha.clone()),
                    followups: vec![Followup {
                        role: RoleId::new("tester").unwrap(),
                        text: "독립 QA".into(),
                        extra: Default::default(),
                    }],
                    at: now - 60,
                    extra: Default::default(),
                }),
                settled: settled.then(|| Settled {
                    how: SettledHow::Done,
                    outcome: Some(WorkOutcome::Succeeded),
                    message: Some(message.clone()),
                    at: now - 50,
                    extra: Default::default(),
                }),
                limit_escalated: false,
                round: None,
                extra: Default::default(),
            });
            if !settled {
                return;
            }
            if work {
                state.completions.push(Completion {
                    id: message.clone(),
                    dispatch: Some(dispatch.clone()),
                    key: Some(key),
                    role: Some(role),
                    branch: Some("fullops/dev".into()),
                    sha: Some(sha.clone()),
                    sha_source: Some(ShaSource::Done),
                    direct: false,
                    outcome: WorkOutcome::Succeeded,
                    received_at: now - 50,
                    hold: None,
                    released_hold: None,
                    landed_at: None,
                    drift: None,
                    extra: Default::default(),
                });
            }
            state.messages.push(Message {
                id: message,
                delivery: None,
                run,
                kind: "worker_done".into(),
                dispatch: Some(dispatch),
                received_at: now - 50,
                acked_at: None,
                extra: Default::default(),
            });
        });
        id
    }

    /// worker의 완료 보고 하나(통합 대기).
    fn report(&mut self, key: &str, sha: &Sha) -> String {
        self.dispatched(key, Purpose::Build, sha, true)
    }

    fn archive(&self) -> Vec<Value> {
        std::fs::read_to_string(self.repo().archive_path())
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn review_dir(&self, key: &str, sha: &Sha) -> PathBuf {
        self.repo().review_dir(&TaskKey::new(key).unwrap(), sha)
    }

    /// worker 워크트리에 그 head의 lint 결과(묶음 D의 `lint/result.json`)를 둔다.
    fn lint_result(&self, sha: &Sha) {
        let base = Sha::new(self.git("lead", &["merge-base", "main", sha.as_str()])).unwrap();
        let result = LintResult {
            v: 1,
            base: base.clone(),
            merge_base: base,
            head: sha.clone(),
            // 기준 시점에 lint.json이 없는 레포다: 내장 템플릿의 해시
            config_sha256: fullops_core::lint_rules::config_sha256(
                None,
                include_str!("../assets/repo/config/lint.json"),
            ),
            test_level: TestLevel::Lite,
            started_at: fullops_store::now(),
            seconds: 0.1,
            commands: Vec::new(),
            findings: Vec::new(),
            errors: 0,
            warnings: 0,
            unrunnable: 0,
            passed: true,
            rechecked: Vec::new(),
        };
        let dev = fullops_store::discover(&self.dev()).unwrap().unwrap();
        fullops_store::write_json(&dev.lint_dir().join("result.json"), &result).unwrap();
    }

    /// 리뷰어가 `result.json`을 채운다.
    fn review(&self, key: &str, sha: &Sha, reviewer: &str, high_resolved: Option<bool>) {
        let path = self.review_dir(key, sha).join("result.json");
        let mut result: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        result["reviewer_session"] = json!(reviewer);
        result["conclusion"] = json!("accept");
        for file in result["files"].as_array_mut().unwrap() {
            file["review_status"] = json!("reviewed");
        }
        result["findings"] = match high_resolved {
            Some(resolved) => json!([{ "path": "src/big.py", "content": "경계 검사 없음",
                "severity": "high", "resolved": resolved, "start_line": 1, "end_line": 2 }]),
            None => json!([]),
        };
        fullops_store::write_json(&path, &result).unwrap();
    }

    /// 세션 `s`의 hook 이벤트 하나(Claude Code의 입력 모양)를 넣고 출력을 돌려준다.
    fn hook(&self, who: &str, event: &str, more: Value) -> Value {
        let cwd = self.sb.path(who);
        let mut input = json!({ "hook_event_name": event, "session_id": "s", "cwd": cwd });
        let fields = more.as_object().unwrap().clone();
        input.as_object_mut().unwrap().extend(fields);
        let stdin = input.to_string();
        let run = self
            .sb
            .fullops(&self.sb.home, &["hook", "claude"], &[], stdin.as_bytes());
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        serde_json::from_str(&run.stdout).unwrap_or(Value::Null)
    }

    /// 지금 열린 결정 뒤에 사용자가 lead 세션에 직접 입력한다.
    fn human(&self, text: &str) {
        let state = fullops_store::read_state(&self.repo()).yes().unwrap();
        let asked = state.decisions.iter().map(|d| d.asked_at).max();
        after(asked.unwrap_or_default());
        self.hook("lead", "SessionStart", json!({ "source": "startup" }));
        self.hook("lead", "UserPromptSubmit", json!({ "prompt": text }));
    }

    /// `review cleanup`이 묻는 터미널 목록에 "없음"으로 답한다.
    fn no_terminals(&self) {
        self.sb.orca_rule(
            json!({ "when": ["terminal", "list"], "stdout": orca_shapes::terminals(&[]) }),
        );
    }
}

fn subjects(w: &World, who: &str) -> Vec<String> {
    let log = w.git(who, &["log", "--format=%s"]);
    log.lines().map(str::to_string).collect()
}

/// L5 fast-forward: lint를 재사용하고, 병합 기록 커밋·push·처리 표시·archive·동기화까지 한다.
/// B의 I4 가운데 "`merge` 뒤"와 "구현 보고와 리뷰 보고가 함께 있을 때 `merge` 뒤"의 처리 표시를 본다.
#[test]
fn merge_fast_forwards_records_and_acks() {
    let mut w = World::new();
    let plans = format!(
        "{}| A-1 | 결제 재시도 | dev | 대기 | 사용자 지시 |\n| B-2 | 다음 일 | dev | 대기 | 사용자 지시 |\n",
        fullops_testkit::sandbox::PLANS.replace("\n\n## 위임 범위\n\n", "\n")
    );
    w.commit("lead", ".fullops/PLANS.md", &plans);
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["merge", "-q", "main"]);
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    // 같은 과제의 리뷰 보고(completion이 없다)도 미처리로 남아 있다
    w.dispatched("A-1", Purpose::Review, &sha, true);
    // 건드리지 않을 것: 같은 과제의 질문과 다른 과제의 보고
    w.dispatched("B-9", Purpose::Review, &sha, true);
    w.edit(|state| {
        let mut question = state.messages[0].clone();
        question.id = MessageId::new("msg_q").unwrap();
        question.kind = "question".into();
        state.messages.push(question);
        // 리뷰 배정은 구현 뒤에 왔고, 끊김으로 다시 배정한 구현이 하나 있다(그것만 재배정으로 센다)
        let a1 = |d: &Dispatch| d.key.as_str() == "A-1";
        let build = state
            .dispatches
            .iter()
            .position(|d| a1(d) && d.purpose == Purpose::Build)
            .unwrap();
        let mut again = state.dispatches[build].clone();
        again.id = DispatchId::new("ctx_again").unwrap();
        again.reason = Some(DispatchReason::Lost);
        again.started_at += 30;
        state.dispatches.push(again);
        for d in state
            .dispatches
            .iter_mut()
            .filter(|d| a1(d) && d.purpose == Purpose::Review)
        {
            d.started_at += 60;
        }
    });
    assert_eq!(w.state().messages.len(), 4);

    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let result = out(&run);
    assert_eq!(
        (
            &result["merge"],
            &result["lint"],
            &result["landing"],
            &result["pushed"]
        ),
        (
            &json!("ff"),
            &json!("reused"),
            &json!("landed"),
            &json!(true)
        )
    );
    // 원격에 들어갔고 병합 기록 커밋이 하나 있다
    assert!(w.contains(sha.as_str(), "origin/main"));
    assert_eq!(subjects(&w, "lead")[0], "fullops: 병합 기록 A-1");
    let plans = std::fs::read_to_string(w.repo().plan_path()).unwrap();
    for text in [
        format!(
            "| A-1 | 결제 재시도 | dev | 완료({}) | 사용자 지시 |",
            sha.short(7)
        ),
        "## 배정 기록".into(),
        "A-1 → dev | build | claude/test-model/medium | fresh | run run_1 | 재배정 0 | -".into(),
        "A-1 → dev | build | claude/test-model/medium | fresh | run run_1 | 재배정 1 | lost".into(),
        "A-1 → dev | review | claude/test-model/medium | fresh | run run_1 | 재배정 1 | -".into(),
        "## 완료 보고 후속 요청".into(),
        "- [ ] tester: 독립 QA (A-1)".into(),
    ] {
        assert!(
            plans.contains(&text),
            "PLANS.md에 `{text}`가 없습니다:\n{plans}"
        );
    }
    let body = w.git("lead", &["log", "-1", "--format=%b"]);
    assert!(
        body.contains("리뷰 판정: 소규모 변경") && body.contains("재사용"),
        "{body}"
    );
    // M-10: 그 과제의 두 보고는 처리 표시가 돼 과제와 함께 archive로 갔다(처리 표시가 없는 메시지는 state에 남는다).
    // 질문과 다른 과제의 보고는 그대로 미처리다
    let state = w.state();
    assert!(state.completions.is_empty() && state.dispatches.len() == 1);
    let left: Vec<(&str, bool)> = state
        .messages
        .iter()
        .map(|m| (m.id.as_str(), m.acked_at.is_some()))
        .collect();
    assert_eq!(left, [("msg_3", false), ("msg_q", false)]);
    assert_eq!(result["unacked"], json!(["msg_3", "msg_q"]));
    let next = result["next"].as_str().unwrap();
    assert!(
        next.contains("fullops wait --run run_1 --ack msg_3 --ack msg_q --no-wait"),
        "{next}"
    );
    let archived = w.archive();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0]["key"], "A-1");
    assert!(
        archived[0]["landed_at"].is_i64()
            && archived[0]["dispatches"].as_array().unwrap().len() == 3,
        "구현·끊김 뒤 다시 배정한 구현·리뷰"
    );
    // M-11: 깨끗한 역할 워크트리는 기본 브랜치를 받았다. M-13: 준비된 행과 지표가 status.json에 있다
    assert_eq!(
        w.git("dev", &["rev-parse", "HEAD"]),
        w.git("lead", &["rev-parse", "HEAD"])
    );
    assert_eq!(result["ready"], json!(["B-2"]));
    let status: Value = fullops_store::read_json(&w.repo().status_path())
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(status["ready"], json!(["B-2"]));
    assert!(status["metrics"]["at"].as_i64().unwrap() > 0 && status["pending"] == json!([]));
    // 다시 실행하면 통합 대기가 없다
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-02]"]);
}

/// M-01과 M-05: lead만 병합하고, lint 증거(`reported.lint_head`, 없으면 worker 워크트리의 `lint/pass.json`)가 SHA를 덮어야 한다.
#[test]
fn merge_requires_lead_and_lint_evidence() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    let id = w.report("A-1", &sha);
    expect(
        &w.sb.cli(&w.dev(), &["merge", "A-1"]),
        2,
        &["FullOps[M-01]"],
    );
    let no_lint =
        |state: &mut State| state.dispatches[0].reported.as_mut().unwrap().lint_head = None;
    w.edit(no_lint);
    let words = ["FullOps[M-05]", "fullops lint", "--accept-missing-lint"];
    expect(&w.cli(&["merge", "A-1"]), 2, &words);

    // head만 맞고 병합할 변경을 검사하지 않은 통과 기록(`lint --from HEAD`의 모양)은 증거가 아니다
    let narrow = LintPass {
        v: 1,
        base: sha.clone(),
        head: sha.clone(),
        tree: sha.clone(),
        config_sha256: "0".repeat(64),
        test_level: TestLevel::Lite,
        at: fullops_store::now(),
    };
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    fullops_store::write_json(&dev.lint_dir().join("pass.json"), &narrow).unwrap();
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    // worker 워크트리의 pass.json이 merge-base부터 덮으면 통과한다. 그 뒤에 기록 경로만 바꾼 커밋이 있어도 덮는다
    let pass = LintPass {
        base: Sha::new(w.git("lead", &["merge-base", "main", sha.as_str()])).unwrap(),
        ..narrow
    };
    fullops_store::write_json(&dev.lint_dir().join("pass.json"), &pass).unwrap();
    let log = ".fullops/tasks/A-1/dev.r0.md";
    let recorded = w.commit(
        "dev",
        log,
        "완료 보고
",
    );
    expect(
        &w.cli(&["completion", "set-sha", &id, recorded.as_str()]),
        0,
        &[],
    );
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);

    // 코드가 더 바뀌면 옛 통과 기록은 덮지 못한다. 사유를 적으면 증거 없이 병합한다
    let next = w.work("src/b.py", 3);
    w.report("B-2", &next);
    w.edit(no_lint);
    expect(&w.cli(&["merge", "B-2"]), 2, &["FullOps[M-05]"]);
    let accept = ["merge", "B-2", "--accept-missing-lint", "검사가 없는 레포"];
    expect(&w.cli(&accept), 0, &[]);
    let body = w.git("lead", &["log", "-1", "--format=%b"]);
    assert!(
        body.contains("lint 증거 없이 병합: 검사가 없는 레포"),
        "{body}"
    );

    // 문서만 바꾼 과제는 lint 증거가 필요 없다
    let doc = w.commit(
        "dev",
        "docs/a.md",
        "# 문서
",
    );
    w.report("C-3", &doc);
    w.edit(no_lint);
    expect(&w.cli(&["merge", "C-3"]), 0, &[]);
    assert_eq!(w.archive().len(), 3);
}

/// L5 lint 실패: 병합 결과의 트리가 다르면 lint를 한 번 돌리고, 실패하면 병합 전으로 되돌린다.
#[test]
fn merge_reverts_when_lint_fails_after_merge() {
    let mut w = World::new();
    // 기준 시점 설정에 실패하는 검사를 둔다(lint가 어느 쪽에서 실패하든 M-07은 같다)
    let lint = r#"{"schema_version":1,"commands":[{"name":"fail","run":["git","no-such-subcommand"]}],"exclude":[],"rules":[]}"#;
    w.commit("lead", ".fullops/config/lint.json", lint);
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["merge", "-q", "main"]);
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    // 기본 브랜치가 따로 나아가 병합 커밋이 생긴다
    w.commit("lead", "src/other.py", "print('lead')\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    let tip = w.git("lead", &["rev-parse", "HEAD"]);

    let run = w.cli(&["merge", "A-1"]);
    expect(
        &run,
        2,
        &["FullOps[M-07]", "fullops task reopen", "fullops hold"],
    );
    assert_eq!(w.git("lead", &["rev-parse", "HEAD"]), tip);
    assert!(!w.contains(sha.as_str(), "origin/main"));
    assert_eq!(w.state().pending().count(), 1);
}

/// L5 충돌: 종료 코드 3으로 멈추고 `--abort`와 `--continue`로 이어 간다.
#[test]
fn merge_conflict_stops_then_continues() {
    let mut w = World::new();
    w.commit("lead", "src/c.py", "v0\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["merge", "-q", "main"]);
    w.commit("lead", "src/c.py", "lead\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    let sha = w.commit("dev", "src/c.py", "dev\n");
    w.report("A-1", &sha);

    expect(
        &w.cli(&["merge", "A-1"]),
        3,
        &["FullOps[M-06]", "--continue", "--abort", "src/c.py"],
    );
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-03]", "--continue"],
    );
    expect(&w.cli(&["merge", "A-1", "--abort"]), 0, &[]);
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
    expect(&w.cli(&["merge", "A-1"]), 3, &["FullOps[M-06]"]);
    // 해결하지 않고 이어 가면 다시 멈춘다
    expect(
        &w.cli(&["merge", "A-1", "--continue"]),
        3,
        &["FullOps[M-06]"],
    );
    w.git("lead", &["checkout", "--theirs", "src/c.py"]);
    w.git("lead", &["add", "src/c.py"]);
    let run = w.cli(&["merge", "A-1", "--continue", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["landing"], "landed");
    assert!(w.contains(sha.as_str(), "origin/main") && w.state().completions.is_empty());
}

/// L5 push 실패(M-09): 종료 코드 4, 완료 보고는 통합 대기로 남고, 다시 실행하면 push만 한다.
#[test]
fn merge_push_failure_then_rerun_pushes_only() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    let origin = w.git("lead", &["remote", "get-url", "origin"]);
    let missing = w.sb.root.join("missing.git");
    w.git(
        "lead",
        &["remote", "set-url", "origin", &missing.to_string_lossy()],
    );

    expect(&w.cli(&["merge", "A-1"]), 4, &["push", "다시 실행"]);
    assert_eq!(w.state().pending().count(), 1);
    let records = |w: &World| {
        let all = subjects(w, "lead");
        all.iter()
            .filter(|s| *s == "fullops: 병합 기록 A-1")
            .count()
    };
    assert_eq!(records(&w), 1);

    w.git("lead", &["remote", "set-url", "origin", &origin]);
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["merge"], "already");
    assert_eq!(records(&w), 1);
    assert!(w.contains(sha.as_str(), "origin/main") && w.state().completions.is_empty());
}

/// `merge`가 M-06 뒤나 M-09 앞뒤에서 죽은 자리를 그대로 만들고 다시 실행한다.
/// 프로세스를 시각에 맞춰 죽이는 대신, 그 단계까지만 끝난 저장소 상태(날것 git으로 만든다)에서 이어 가는지를 본다.
#[test]
fn merge_resumes_from_where_it_died() {
    let mut w = World::new();
    // M-06 직후: 기본 브랜치에 병합만 돼 있고 기록 커밋·push·상태 기록이 없다
    let first = w.work("src/a.py", 3);
    w.report("A-1", &first);
    w.git("lead", &["merge", "-q", "--no-edit", first.as_str()]);
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (&out(&run)["merge"], &out(&run)["landing"]),
        (&json!("already"), &json!("landed"))
    );
    assert_eq!(subjects(&w, "lead")[0], "fullops: 병합 기록 A-1");
    assert!(w.contains(first.as_str(), "origin/main"));

    // M-09 앞: 병합과 기록 커밋까지 끝났고 push가 남았다(`--no-push`가 같은 자리에서 멈춘다)
    let second = w.work("src/b.py", 3);
    let id = w.report("B-2", &second);
    let run = w.cli(&["merge", "B-2", "--no-push", "--json"]);
    expect(&run, 0, &["fullops merge B-2"]);
    assert_eq!(out(&run)["landing"], "push_left");
    assert_eq!(w.state().pending().count(), 1);
    let status: Value = fullops_store::read_json(&w.repo().status_path())
        .yes()
        .flatten()
        .unwrap();
    assert_eq!(
        status["pending"][0],
        json!({ "id": id, "key": "B-2", "sha": second.short(7),
        "landing": "push_left", "hold_reason": null })
    );
    // M-09 뒤: push는 됐는데 상태를 쓰기 전에 죽었다
    w.git("lead", &["push", "-q", "origin", "main"]);
    let run = w.cli(&["merge", "B-2", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["landing"], "landed");
    let all = subjects(&w, "lead");
    assert_eq!(
        all.iter()
            .filter(|s| *s == "fullops: 병합 기록 B-2")
            .count(),
        1
    );
    assert!(w.state().completions.is_empty() && w.archive().len() == 2);
}

/// L2: 대규모 변경은 결정을 한 번 열고(종료 코드 3), 답이 생략이면 면제 기록 뒤에 병합한다.
#[test]
fn large_change_asks_once_then_waives() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    w.report("A-1", &sha);

    let need = out(&w.cli(&["review", "need", "A-1", "--json"]));
    assert_eq!(
        (&need["required"], &need["action"], &need["code_lines"]),
        (&json!(true), &json!("ask"), &json!(400))
    );
    // 키 없이 부르면 기준 브랜치와 HEAD의 갈림점부터 HEAD까지다(이슈 #60)
    let here = out(&w.sb.cli(&w.sb.path("dev"), &["review", "need", "--json"]));
    assert_eq!(here["code_lines"], json!(400));
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 3, &["FullOps[M-04]", "fullops decision answer D001"]);
    assert_eq!(out(&run)["human"]["decision"], "D001");
    let asked = w.state().decisions[0].clone();
    assert_eq!(
        (asked.sha.as_ref(), asked.blocks.as_slice()),
        (Some(&sha), &["A-1".to_string()][..])
    );
    assert_eq!(asked.options, ["진행", "생략"]);
    assert_eq!(asked.expires_at, Some(asked.asked_at + 86_400));
    // 다시 실행해도 같은 결정이다
    expect(&w.cli(&["merge", "A-1"]), 3, &["D001"]);
    assert_eq!(w.state().decisions.len(), 1);
    // 답이 없는 결정으로는 면제하지 못한다
    let waive = [
        "review",
        "waive",
        "A-1",
        "--decision",
        "D001",
        "--reason",
        "사용자가 생략을 지시했다",
    ];
    expect(&w.cli(&waive), 2, &["FullOps[RV-00]"]);

    expect(
        &w.cli(&[
            "decision",
            "answer",
            "D001",
            "--answer",
            "생략",
            "--sha",
            sha.as_str(),
        ]),
        0,
        &[],
    );
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-04]", "fullops review waive A-1 --decision D001"],
    );
    // hook이 돌지 않는 환경의 답은 사람의 답인지 확인하지 못했다(`human_turn: false`): 면제에 쓰지 못한다
    assert_eq!(w.state().decisions[0].extra["human_turn"], json!(false));
    expect(
        &w.cli(&waive),
        2,
        &["FullOps[RV-00]", "사람 입력", "decision add --key A-1"],
    );
    assert!(!w.review_dir("A-1", &sha).join("waiver.json").exists());
    // 다시 묻고 lead 세션의 사람이 답하면 면제된다
    let ask = [
        "decision",
        "add",
        "--key",
        "A-1",
        "--question",
        "리뷰를 생략할까?",
        "--sha",
        sha.as_str(),
    ];
    expect(&w.cli(&ask), 0, &["D002"]);
    w.human("생략해");
    let again = [
        "decision",
        "answer",
        "D002",
        "--answer",
        "생략",
        "--sha",
        sha.as_str(),
    ];
    expect(&w.cli(&again), 0, &[]);
    // 같은 커밋에 묶인 배포 승인은 리뷰를 생략하라는 답이 아니다
    w.edit(|state| {
        let mut deploy = state.decisions[1].clone();
        deploy.id = DecisionId::from_number(3);
        deploy.set_approval(&Approval {
            acts: vec![Act::Deploy],
            command: "npm publish".into(),
            days: None,
            used_at: None,
            used_by: None,
            bundle: None,
        });
        state.decisions.push(deploy);
    });
    let deploy = waive.map(|a| if a == "D001" { "D003" } else { a });
    expect(&w.cli(&deploy), 2, &["FullOps[RV-00]"]);
    let waive = waive.map(|a| if a == "D001" { "D002" } else { a });
    expect(&w.cli(&waive), 0, &[]);
    expect(&w.cli(&waive), 2, &["FullOps[RV-00]"]);
    let waiver: Value = serde_json::from_str(
        &std::fs::read_to_string(w.review_dir("A-1", &sha).join("waiver.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (
            &waiver["decision"],
            &waiver["decided_by"],
            &waiver["need"]["code_lines"]
        ),
        (&json!("D002"), &json!("user"), &json!(400))
    );
    assert_eq!(
        (&waiver["via"], &waiver["human_turn"]),
        (&json!("user"), &json!(true))
    );

    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.contains(sha.as_str(), "origin/main"));
    // 면제 기록은 병합 기록 커밋에 들어갔다
    let files = w.git("lead", &["show", "--name-only", "--format=", "HEAD"]);
    assert!(files.contains("waiver.json"), "{files}");
}

/// L2 진행 → 수락 리뷰, L3(구현자와 같은 세션·미해결 high), M-12의 snapshot 정리.
#[test]
fn accepted_review_lets_large_change_merge() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    w.lint_result(&sha);
    w.report("A-1", &sha);
    expect(&w.cli(&["merge", "A-1"]), 3, &["D001"]);
    expect(
        &w.cli(&[
            "decision",
            "answer",
            "D001",
            "--answer",
            "진행",
            "--sha",
            sha.as_str(),
        ]),
        0,
        &[],
    );
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-04]", "fullops review snapshot A-1"],
    );

    let run = w.cli(&["review", "snapshot", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let snapshot = PathBuf::from(out(&run)["snapshot"].as_str().unwrap());
    let dir = w.review_dir("A-1", &sha);
    assert!(snapshot.join("src/big.py").is_file());
    for name in ["targets.json", "result.json", "report.md", "lint.json"] {
        assert!(dir.join(name).is_file(), "{name}");
    }
    let state = w.state();
    assert_eq!(state.snapshots[0].state, SnapshotState::Active);
    assert_eq!(
        state.snapshots[0].implementer_session.as_deref(),
        Some("sid-dev")
    );
    assert_eq!(
        fullops_core::stage_of(
            &TaskKey::new("A-1").unwrap(),
            &state,
            &Default::default(),
            true
        ),
        fullops_core::model::Stage::Reviewing
    );
    // 있는 기록은 덮어쓰지 않는다. 끝나지 않은 리뷰로는 병합하지 못한다
    expect(
        &w.cli(&["review", "snapshot", "A-1"]),
        2,
        &["FullOps[RV-00]"],
    );
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-04]", "fullops review check A-1"],
    );
    expect(
        &w.cli(&["review", "check", "A-1"]),
        2,
        &["FullOps[RV-03]", "FullOps[RV-04]", "FullOps[RV-06]"],
    );

    // L3: 구현자와 같은 세션의 리뷰, 미해결 high
    w.review("A-1", &sha, "sid-dev", Some(false));
    let run = w.cli(&["review", "check", "A-1", "--json"]);
    expect(&run, 2, &["FullOps[RV-04]", "FullOps[RV-07]"]);
    assert_eq!(out(&run)["refused"].as_array().unwrap().len(), 2);
    // 과제 하나의 리뷰는 결론이 reject여도 미해결 high로 막힌다
    let path = dir.join("result.json");
    w.review("A-1", &sha, "sid-reviewer", Some(false));
    let text = std::fs::read_to_string(&path).unwrap();
    let reject = text.replace("\"conclusion\": \"accept\"", "\"conclusion\": \"reject\"");
    assert_ne!(text, reject);
    std::fs::write(&path, reject).unwrap();
    expect(&w.cli(&["review", "check", "A-1"]), 2, &["FullOps[RV-07]"]);
    assert!(!dir.join("accepted.json").exists());
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-04]", "fullops task reopen"],
    );

    // snapshot을 건드리면 검사에 걸린다(읽기 전용 리뷰)
    w.sb.write(
        &snapshot.join("scratch.txt"),
        "x
",
    );
    w.review("A-1", &sha, "sid-reviewer", Some(true));
    expect(&w.cli(&["review", "check", "A-1"]), 2, &["FullOps[RV-05]"]);
    std::fs::remove_file(snapshot.join("scratch.txt")).unwrap();

    // 다른 세션이 검토하고 high를 해결했다
    w.review("A-1", &sha, "sid-reviewer", Some(true));
    expect(&w.cli(&["review", "check", "A-1"]), 0, &["accepted.json"]);
    let accepted: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("accepted.json")).unwrap()).unwrap();
    assert_eq!(
        (&accepted["head"], &accepted["reviewer_session"]),
        (&json!(sha.as_str()), &json!("sid-reviewer"))
    );
    // 수락 뒤에 결과를 고치면 수락이 무효다
    let result = std::fs::read_to_string(dir.join("result.json")).unwrap();
    std::fs::write(dir.join("result.json"), format!("{result}\n")).unwrap();
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-04]"]);
    std::fs::write(dir.join("result.json"), result).unwrap();

    w.no_terminals();
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.contains(sha.as_str(), "origin/main"));
    let files = w.git("lead", &["show", "--name-only", "--format=", "HEAD"]);
    assert!(
        files.contains("accepted.json") && files.contains("result.json"),
        "{files}"
    );
    // M-12: 끝난 리뷰의 snapshot을 지웠다
    assert!(!snapshot.exists());
    assert_eq!(w.state().snapshots[0].state, SnapshotState::Removed);
}

/// L4: 수정 커밋 뒤에는 이전 SHA의 리뷰로 병합하지 못한다. 새 SHA를 리뷰하면 옛 리뷰를 대체로 잇는다.
#[test]
fn review_of_old_sha_does_not_cover_fix_commit() {
    let mut w = World::new();
    let old = w.work("src/big.py", 400);
    w.lint_result(&old);
    let id = w.report("A-1", &old);
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    w.review("A-1", &old, "sid-reviewer", None);
    expect(&w.cli(&["review", "check", "A-1"]), 0, &[]);

    // worker가 수정 커밋을 더했고 완료 보고의 SHA가 새 커밋이 됐다. 수정분만으로도 기준(400줄)을 넘는다
    let new = w.work("src/big.py", 800);
    w.lint_result(&new);
    expect(
        &w.cli(&["completion", "set-sha", &id, &new.as_str()[..10]]),
        0,
        &[],
    );
    w.edit(|state| {
        // worker가 수정 뒤 다시 `done`을 했다
        let reported = state.dispatches[0].reported.as_mut().unwrap();
        (reported.sha, reported.lint_head) = (new.clone(), Some(new.clone()));
    });
    let completion = w.state().completions[0].clone();
    assert_eq!(
        (completion.sha.as_ref(), completion.sha_source),
        (Some(&new), Some(ShaSource::Manual))
    );
    let main = w.git("lead", &["rev-parse", "main"]);
    let run = w.cli(&["merge", "A-1"]);
    assert_ne!(run.code, Some(0));
    expect(&run, 3, &["FullOps[M-04]"]);
    assert_eq!(w.git("lead", &["rev-parse", "main"]), main);
    // 옛 head로는 기록 검사도 맞지 않는다
    expect(
        &w.cli(&["review", "check", "A-1", "--sha", old.as_str()]),
        2,
        &["FullOps[RV-01]"],
    );

    // 새 SHA의 리뷰를 수락하고 옛 리뷰를 대체로 잇는다
    w.no_terminals();
    expect(
        &w.cli(&[
            "review",
            "cleanup",
            "A-1",
            "--sha",
            old.as_str(),
            "--finished",
        ]),
        0,
        &[],
    );
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    let supersede = [
        "review",
        "supersede",
        "A-1",
        "--old",
        old.short(12),
        "--new",
        new.short(12),
    ];
    expect(&w.cli(&supersede), 2, &["FullOps[RV-00]"]);
    w.review("A-1", &new, "sid-reviewer", None);
    expect(&w.cli(&["review", "check", "A-1"]), 0, &[]);
    expect(&w.cli(&supersede), 0, &[]);
    let record: Value = serde_json::from_str(
        &std::fs::read_to_string(w.review_dir("A-1", &old).join("superseded.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(record["by"], new.as_str());
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.contains(new.as_str(), "origin/main"));
}

/// 키와 범위를 함께 주면 그 범위를 본다. `--to`가 없으면 보고된 SHA, 보고가 없으면 HEAD다.
#[test]
fn need_takes_a_range_with_a_key() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    let dev = w.sb.path("dev");
    let need = |w: &World, dir: &Path, args: &[&str]| {
        let run =
            w.sb.cli(dir, &[&["review", "need", "--json"], args].concat());
        expect(&run, 0, &[]);
        out(&run)
    };
    let range = ["--from", "origin/main", "--to", sha.as_str()];
    let plain = need(&w, &dev, &range);
    assert_eq!(plain["code_lines"], json!(400));
    // 보고가 없는 키
    assert_eq!(need(&w, &dev, &[&["A-1"][..], &range].concat()), plain);
    let from = ["A-1", "--from", "origin/main"];
    assert_eq!(need(&w, &dev, &from), plain);
    // 보고가 있으면 다른 체크아웃의 HEAD가 아니라 보고된 SHA를 본다
    w.report("A-1", &sha);
    assert_eq!(need(&w, &w.sb.path("lead"), &from), plain);
    expect(
        &w.cli(&["review", "need", "A-1", "--to", "없는-ref"]),
        1,
        &["--to"],
    );
}

/// `status`는 직접 작업 보고의 통합 위치를 git에 묻지 않는다. 쌓인 보고 수만큼 느려지지 않는다.
#[test]
fn status_does_not_ask_git_about_direct_work() {
    let mut w = World::new();
    let waiting = w.work("src/a.py", 3);
    w.report("A-1", &waiting);
    let direct = w.work("src/b.py", 3);
    w.report("B-2", &direct);
    w.edit(|state| {
        let ours = |c: &&mut Completion| c.sha.as_ref() == Some(&direct);
        state.completions.iter_mut().find(ours).unwrap().direct = true;
    });
    let trace = w.lead().parent().unwrap().join("git-trace.json");
    let env = [("GIT_TRACE2_EVENT", trace.to_str().unwrap())];
    let run = w.sb.fullops(&w.lead(), &["status", "--json"], &env, b"");
    expect(&run, 0, &[]);
    let pending = &out(&run)["pending"];
    assert_eq!(pending.as_array().map(Vec::len), Some(1), "{pending}");
    assert_eq!(pending[0]["landing"], "merge_left");
    let asked = std::fs::read_to_string(&trace).unwrap();
    assert!(asked.contains(waiting.as_str()) && !asked.contains(direct.as_str()));
}

/// 2.4.0: 수락된 리뷰 뒤의 작은 수정은 그 수정분 크기로 다시 잰다(증분 판정). 새 리뷰 없이 병합한다.
#[test]
fn small_fix_after_accepted_review_merges_without_new_review() {
    let mut w = World::new();
    let old = w.work("src/big.py", 400);
    w.lint_result(&old);
    let id = w.report("A-1", &old);
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    w.review("A-1", &old, "sid-reviewer", None);
    expect(&w.cli(&["review", "check", "A-1"]), 0, &[]);

    let new = w.work("src/big.py", 403);
    w.lint_result(&new);
    expect(
        &w.cli(&["completion", "set-sha", &id, &new.as_str()[..10]]),
        0,
        &[],
    );
    w.edit(|state| {
        let reported = state.dispatches[0].reported.as_mut().unwrap();
        (reported.sha, reported.lint_head) = (new.clone(), Some(new.clone()));
    });
    let after = format!("incremental after {}", old.short(7));
    expect(&w.cli(&["review", "need", "A-1"]), 0, &["skip", &after]);
    w.no_terminals();
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.contains(new.as_str(), "origin/main"));
}

/// 새 결정 번호는 `PLANS.md`에 이미 적힌 결정 번호(옛 번호 체계의 프로젝트 결정)와 겹치지 않는다.
#[test]
fn decision_add_skips_numbers_already_in_plans() {
    let w = World::new();
    let plans = w.lead().join(".fullops/PLANS.md");
    let text = std::fs::read_to_string(&plans).unwrap_or_default();
    w.sb.write(
        &plans,
        &format!("{text}\n- D059, D160: 옛 결정. 커밋 d904655\n"),
    );
    let add = ["decision", "add", "--question", "배포할까요?", "--json"];
    assert_eq!(out(&w.cli(&add))["id"], "D161");
    assert_eq!(out(&w.cli(&add))["id"], "D162");
}

/// 에이전트가 정한 것은 사람의 결정과 다른 자리에 남고, 답하거나 승인으로 바꿀 수 없다.
#[test]
fn a_choice_is_never_a_human_decision() {
    let w = World::new();
    let chose = |extra: &[&str]| {
        let mut args = vec!["decision", "add", "--key", "A-1", "--question", "정렬"];
        args.extend(["--chose", "최신순", "--undo", "값 하나"]);
        args.extend(extra);
        w.cli(&args)
    };
    // 까닭이 없거나 비었거나, 사람에게 묻는 결정의 옵션과 섞였다
    for bad in [
        &[][..],
        &["--why", " "],
        &["--why", "짧다", "--approve", "git push origin main"],
        &["--why", "짧다", "--standing"],
        &["--why", "짧다", "--option", "승인"],
        &["--why", "짧다", "--blocks", "A-1"],
        &["--why", "짧다", "--allow", "owner"],
    ] {
        expect(&chose(bad), 1, &[]);
    }
    assert!(w.state().choices.is_empty() && w.state().decisions.is_empty());
    expect(&chose(&["--why", "짧다"]), 0, &["사람의 승인이 아닙니다"]);
    let state = w.state();
    assert_eq!((state.choices.len(), state.decisions.len()), (1, 0));
    expect(
        &w.cli(&["decision", "answer", "D001", "--answer", "승인"]),
        2,
        &["FullOps[DC-00]"],
    );
    expect(
        &w.cli(&["decision", "list"]),
        0,
        &["[에이전트가 정함] A-1 정렬 → 최신순"],
    );
    expect(
        &w.cli(&["decision", "list", "--open"]),
        0,
        &["결정이 없습니다"],
    );
}

/// 결정 검증(설계 8.10절): SHA 불일치, 만료, 허용 밖, 늦은 답.
#[test]
fn decision_answer_is_validated() {
    let w = World::new();
    let sha = "a".repeat(40);
    let add = [
        "decision",
        "add",
        "--question",
        "배포할까요?",
        "--key",
        "A-1",
        "--option",
        "진행",
        "--option",
        "생략",
        "--blocks",
        "A-1",
        "--sha",
        &sha,
        "--allow",
        "owner",
        "--json",
    ];
    let run = w.cli(&add);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["id"], "D001");
    let answer = |extra: &[&str]| {
        let mut args = vec!["decision", "answer", "D001", "--answer", "진행"];
        args.extend(extra);
        w.cli(&args)
    };
    // SHA가 없거나 다르다
    expect(&answer(&["--by", "owner"]), 2, &["FullOps[DC-01]"]);
    expect(
        &answer(&["--by", "owner", "--sha", &"b".repeat(40)]),
        2,
        &["FullOps[DC-01]"],
    );
    // 허용 밖의 사람
    expect(
        &answer(&["--by", "stranger", "--sha", &sha]),
        2,
        &["FullOps[DC-03]"],
    );
    expect(&answer(&["--sha", &sha]), 2, &["FullOps[DC-03]"]);
    // 만료
    let expires = w.state().decisions[0].expires_at.unwrap();
    w.edit(|state| state.decisions[0].expires_at = Some(fullops_store::now() - 1));
    expect(
        &answer(&["--by", "owner", "--sha", &sha]),
        2,
        &["FullOps[DC-02]"],
    );
    expect(
        &w.cli(&["decision", "list", "--open"]),
        0,
        &["D001", "만료"],
    );
    // 거절은 기록을 바꾸지 않는다
    let open = w.state().decisions[0].clone();
    assert_eq!(
        (open.status.as_str(), open.answer, open.closed_at),
        ("open", None, None)
    );
    w.edit(|state| state.decisions[0].expires_at = Some(expires));

    expect(
        &answer(&["--by", "owner", "--via", "bot", "--sha", &sha]),
        0,
        &[],
    );
    let closed = w.state().decisions[0].clone();
    assert_eq!(
        (
            closed.status.as_str(),
            closed.answer.as_deref(),
            closed.decided_by.as_deref(),
            closed.via.map(|v| v.as_str())
        ),
        ("answered", Some("진행"), Some("owner"), Some("bot"))
    );
    // 늦은 답은 덮어쓰지 않는다
    let late = w.cli(&[
        "decision", "answer", "D001", "--answer", "생략", "--by", "owner", "--sha", &sha, "--json",
    ]);
    expect(&late, 0, &[]);
    assert_eq!(
        (&out(&late)["already"], &out(&late)["answer"]),
        (&json!(true), &json!("진행"))
    );
    assert_eq!(w.state().decisions[0].answer.as_deref(), Some("진행"));

    // 버린 결정, 목록, 모르는 ID
    expect(
        &w.cli(&[
            "decision",
            "add",
            "--question",
            "둘째",
            "--repository",
            "o/r",
            "--origin",
            "bot",
        ]),
        0,
        &["D002"],
    );
    expect(
        &w.cli(&["decision", "drop", "D002", "--reason", "필요 없어졌다"]),
        0,
        &[],
    );
    assert_eq!(
        out(&w.cli(&["decision", "list", "--open", "--json"]))["decisions"],
        json!([])
    );
    let all = out(&w.cli(&["decision", "list", "--json"]));
    assert_eq!(all["decisions"].as_array().unwrap().len(), 2);
    assert_eq!(
        (
            &all["decisions"][1]["drop_reason"],
            &all["decisions"][1]["repository"]
        ),
        (&json!("필요 없어졌다"), &json!("o/r"))
    );
    expect(
        &w.cli(&["decision", "answer", "D999", "--answer", "진행"]),
        2,
        &["FullOps[DC-00]"],
    );
    expect(&w.cli(&["decision", "add"]), 1, &[]);
}

/// KnowsLink RSI-82: 병합하지 않을 보류 보고는 `completion close`로 닫는다. 통합 대기·보류에서 빠지고 기록은 남는다.
#[test]
fn a_held_completion_is_closed_without_merging() {
    let mut w = World::new();
    let first = w.work("src/a.py", 3);
    let id = w.report("A-1", &first);
    let hold = [
        "hold",
        "A-1",
        "--reason",
        "주인이 중단",
        "--owner",
        "lead",
        "--resume",
        "없음",
    ];
    expect(&w.cli(&hold), 0, &[]);
    // 사유와 갈래가 없으면 닫지 않는다
    expect(
        &w.cli(&["completion", "close", &id, "--as", "abandoned"]),
        1,
        &[],
    );
    expect(
        &w.cli(&[
            "completion",
            "close",
            &id,
            "--as",
            "dropped",
            "--reason",
            "r",
        ]),
        1,
        &[],
    );
    let close = [
        "completion",
        "close",
        &id,
        "--as",
        "abandoned",
        "--reason",
        "주인 결정으로 중단",
        "--decision",
        "D001",
    ];
    expect(&w.cli(&close), 0, &[]);
    let state = w.state();
    let c = &state.completions[0];
    assert!(c.hold.is_none() && c.released_hold.is_some() && c.landed_at.is_some());
    assert_eq!(c.extra["closed"]["how"], "abandoned");
    assert_eq!(c.extra["closed"]["decision"], "D001");
    let status = out(&w.cli(&["status", "--json"]));
    assert_eq!(status["pending"], json!([]), "{status}");
    // 다시 닫거나 병합하지 않는다
    expect(&w.cli(&close), 2, &["FullOps[HD-02]"]);
    expect(&w.cli(&["merge", "A-1"]), 2, &[]);
}

/// J4: 보류는 보고를 처리한 것으로 표시하고 통합 대기에서 뺀다. 보류된 SHA가 날것 병합·push로 원격에 들어가면
/// `settle`이 닫는다(B의 I4 가운데 `hold` 뒤와 통합 확인 뒤의 처리 표시).
#[test]
fn hold_resume_and_settle() {
    let mut w = World::new();
    let first = w.work("src/a.py", 3);
    let id = w.report("A-1", &first);
    expect(
        &w.cli(&["hold", "A-1", "--reason", "배포 창을 기다린다"]),
        1,
        &[],
    );
    let hold = [
        "hold",
        "A-1",
        "--reason",
        "배포 창을 기다린다",
        "--owner",
        "lead",
        "--resume",
        "금요일 배포 뒤",
    ];
    expect(&w.cli(&hold), 0, &[]);
    let state = w.state();
    let held = state.completions[0].hold.clone().unwrap();
    assert_eq!(
        (
            held.reason.as_str(),
            held.owner.as_str(),
            held.resume.as_str()
        ),
        ("배포 창을 기다린다", "lead", "금요일 배포 뒤")
    );
    assert!(state.pending().next().is_none() && state.messages[0].acked_at.is_some());
    expect(&w.cli(&hold), 2, &["FullOps[M-02]"]);
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-02]", "fullops resume A-1"],
    );

    // 재개하면 사유를 남긴 채 통합 대기로 돌아간다
    expect(&w.cli(&["resume", "A-1"]), 0, &[]);
    let state = w.state();
    assert!(state.completions[0].hold.is_none() && state.completions[0].released_hold.is_some());
    assert_eq!(state.pending().count(), 1);
    expect(&w.cli(&["resume", "A-1"]), 2, &["FullOps[HD-01]"]);
    expect(&w.cli(&hold), 0, &[]);

    // 통합 전의 settle은 아무것도 닫지 않는다
    let run = w.cli(&["settle", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (&out(&run)["landed"], &out(&run)["pending"][&id]),
        (&json!([]), &json!("merge_left"))
    );

    // 리뷰 worker가 아직 도는 동안, 사람이 역할 브랜치 tip(보고 SHA 뒤의 커밋 포함)을 날것으로 병합해 push했다
    w.dispatched("A-1", Purpose::Review, &first, false);
    w.work("src/a.py", 5);
    w.git("lead", &["merge", "-q", "--no-edit", "fullops/dev"]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let run = w.cli(&["settle", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (&out(&run)["landed"], &out(&run)["archived"]),
        (&json!([id]), &json!([]))
    );
    let done = w.state().completions[0].clone();
    assert!(done.landed_at.is_some() && done.hold.is_none());
    assert_eq!(
        (done.released_hold.map(|h| h.owner), done.drift),
        (Some("lead".to_string()), Some(1))
    );

    // 남은 dispatch가 정산되면 과제가 archive로 간다
    w.edit(|state| state.dispatches.retain(|d| d.settled.is_some()));
    assert_eq!(
        out(&w.cli(&["settle", "--json"]))["archived"],
        json!(["A-1"])
    );
    assert!(w.state().completions.is_empty() && w.archive()[0]["key"] == "A-1");
    expect(
        &w.cli(&["completion", "set-sha", "msg_9", first.as_str()]),
        2,
        &["FullOps[HD-02]"],
    );

    // 보류하지 않은 보고도 날것 병합·push 뒤의 settle이 처리 표시한다
    let third = w.work("src/c.py", 2);
    let id = w.report("C-3", &third);
    w.dispatched("C-3", Purpose::Review, &third, false);
    w.git("lead", &["merge", "-q", "--no-edit", third.as_str()]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    assert_eq!(out(&w.cli(&["settle", "--json"]))["landed"], json!([id]));
    let state = w.state();
    let report = state.messages.iter().find(|m| m.id.as_str() == id).unwrap();
    assert!(report.acked_at.is_some() && state.pending().next().is_none());
}

/// M-11과 `fullops sync`: 더러운 역할 워크트리는 예약으로 남기고, 깨끗해지면 반영한다.
#[test]
fn sync_reserves_dirty_worktree() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    w.sb.write(&w.dev().join("wip.txt"), "작업 중\n");
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let tip = Sha::new(w.git("lead", &["rev-parse", "main"])).unwrap();
    assert_eq!(out(&run)["synced"], json!([]));
    let dev = RoleId::new("dev").unwrap();
    assert_eq!(w.state().sync_pending.get(&dev), Some(&tip));

    expect(&w.cli(&["sync"]), 2, &["FullOps[M-11]", "dev"]);
    assert_ne!(w.git("dev", &["rev-parse", "HEAD"]), tip.as_str());
    std::fs::remove_file(w.dev().join("wip.txt")).unwrap();
    expect(&w.cli(&["sync", "--json"]), 0, &["dev"]);
    assert_eq!(w.git("dev", &["rev-parse", "HEAD"]), tip.as_str());
    assert!(w.state().sync_pending.is_empty());
    expect(&w.cli(&["sync", "--role", "dev"]), 0, &[]);
    expect(&w.cli(&["sync", "--self"]), 0, &[]);
}

/// `review cleanup`·`prune`: 확인하지 못했거나 남은 파일이 있으면 지우지 않고 사유를 적는다.
#[test]
fn snapshot_cleanup_holds_when_unsure() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    let run = w.cli(&["review", "snapshot", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let snapshot = PathBuf::from(out(&run)["snapshot"].as_str().unwrap());
    let finished = ["review", "cleanup", "A-1", "--finished"];
    expect(&w.cli(&["review", "cleanup", "A-1"]), 1, &[]);
    // lint 결과가 없고, snapshot 뒤에 리뷰 규칙이 바뀌었다
    w.sb.write(
        &w.lead().join(".fullops/config/review.json"),
        r#"{"exclude":[],"rules":[]}"#,
    );
    expect(
        &w.cli(&["review", "check", "A-1"]),
        2,
        &["FullOps[RV-08]", "FullOps[RV-09]"],
    );

    // Orca가 답하지 않으면 지우지 않는다
    expect(&w.cli(&finished), 2, &["FullOps[RV-00]", "터미널"]);
    assert!(snapshot.is_dir() && w.state().snapshots[0].hold.is_some());
    // 미추적 파일이 있으면 지우지 않는다
    w.no_terminals();
    w.sb.write(&snapshot.join("note.txt"), "리뷰어의 메모\n");
    expect(&w.cli(&finished), 2, &["FullOps[RV-00]", "미추적"]);
    assert_eq!(w.state().snapshots[0].state, SnapshotState::Active);
    expect(&w.cli(&["review", "prune"]), 0, &["A-1@", "정리 보류"]);
    std::fs::remove_file(snapshot.join("note.txt")).unwrap();
    // git이 무시하는 생성 캐시는 막지 않고 함께 지운다
    w.sb.write(&w.lead().join(".git/info/exclude"), "__pycache__/\n");
    w.sb.write(&snapshot.join("src/__pycache__/a.pyc"), "캐시\n");
    expect(
        &w.cli(&[
            "review",
            "cleanup",
            "A-1",
            "--abandon",
            "--reason",
            "리뷰를 중단했다",
        ]),
        0,
        &[],
    );
    assert!(!snapshot.exists());
    assert_eq!(w.state().snapshots[0].state, SnapshotState::Abandoned);
    assert!(w.review_dir("A-1", &sha).join("abandoned.json").is_file());

    // 경로와 Git 등록이 모두 사라진 snapshot은 prune이 닫는다
    let next = w.work("src/a.py", 4);
    expect(
        &w.cli(&["review", "snapshot", "A-1", "--sha", next.as_str()]),
        0,
        &[],
    );
    let lost = PathBuf::from(&w.state().snapshots[1].path);
    std::fs::remove_dir_all(&lost).unwrap();
    assert_eq!(
        out(&w.cli(&["review", "prune", "--json"]))["active"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.git("lead", &["worktree", "prune"]);
    assert_eq!(
        out(&w.cli(&["review", "prune", "--json"]))["active"],
        json!([])
    );
    assert_eq!(w.state().snapshots[1].state, SnapshotState::Missing);
}

/// `merge`의 자동 정리: 하루 지난 예약 기록, 부모를 잃고 하루 지난 하위 dispatch, 닫힌 지 30일 지난 결정.
#[test]
fn merge_sweeps_old_records() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    w.dispatched("B-1", Purpose::Build, &sha, false);
    for question in ["오래된 결정", "방금 닫은 결정", "열린 결정"] {
        expect(&w.cli(&["decision", "add", "--question", question]), 0, &[]);
    }
    for id in ["D001", "D002"] {
        expect(&w.cli(&["decision", "drop", id, "--reason", "끝"]), 0, &[]);
    }
    let now = fullops_store::now();
    w.edit(|state| {
        // B-1은 앞 차수가 통합됐고 다시 배정돼 돈다(ctx_2)
        let mut landed = state.completions[0].clone();
        landed.id = MessageId::new("msg_b").unwrap();
        landed.key = Some(TaskKey::new("B-1").unwrap());
        landed.landed_at = Some(now - 50);
        state.completions.push(landed.clone());
        // F-1은 앞 차수의 보고가 수정 차수를 배정한 뒤에 통합됐다. O-1은 다른 역할의 보고만 통합됐다
        landed.id = MessageId::new("msg_f").unwrap();
        landed.key = Some(TaskKey::new("F-1").unwrap());
        landed.received_at = now - 100_000;
        state.completions.push(landed.clone());
        landed.id = MessageId::new("msg_o").unwrap();
        landed.key = Some(TaskKey::new("O-1").unwrap());
        landed.received_at = now - 50;
        landed.role = Some(RoleId::new("art").unwrap());
        state.completions.push(landed);
        // (이름, 과제, 부모의 정산, Run의 나이, 하위 배정의 나이)
        use SettledHow::{Done, Escalated};
        for (name, key, parent, opened, started) in [
            ("gone", "G-1", None, 90_000, 90_000),
            ("done", "D-1", Some(Done), 90_000, 90_000),
            ("landed", "A-1", Some(Escalated), 90_000, 90_000),
            ("young", "Y-1", None, 10, 10),
            ("reused", "U-1", None, 90_000, 10),
            ("limited", "E-1", Some(Escalated), 90_000, 90_000),
            ("heir", "B-1", Some(Escalated), 90_000, 90_000),
            ("fix", "F-1", Some(Escalated), 90_000, 90_000),
            ("other", "O-1", Some(Escalated), 90_000, 90_000),
        ] {
            let id = DispatchId::new(format!("ctx_{name}")).unwrap();
            let run = RunId::new(format!("run_{name}")).unwrap();
            let mut d = state.dispatches[1].clone();
            d.key = TaskKey::new(key).unwrap();
            d.started_at = now - 90_000;
            if let Some(how) = parent {
                let mut p = d.clone();
                p.id = id.clone();
                p.settled = Some(Settled {
                    how,
                    outcome: None,
                    message: None,
                    at: now - 80_000,
                    extra: Default::default(),
                });
                state.dispatches.push(p);
            }
            d.id = DispatchId::new(format!("sub_{name}")).unwrap();
            d.started_at = now - started;
            d.sub_of = Some(id.clone());
            d.run = run.clone();
            state.dispatches.push(d);
            state.runs.push(Run {
                id: run,
                owner: RunOwner::Dispatch(id),
                coordinator: None,
                opened_at: now - opened,
                closed_at: None,
                extra: Default::default(),
            });
        }
        let mut reservation = state.dispatches[1].clone();
        reservation.id = DispatchId::new("pending:req_old").unwrap();
        reservation.request = "req_old".into();
        reservation.started_at = now - 90_000;
        state.dispatches.push(reservation);
        state.decisions[0].closed_at = Some(now - 31 * 86_400);
        // 기한이 남은 상시 승인은 닫힌 지 오래돼도 남고, 그동안은 거절도 남는다
        let mut standing = state.decisions[0].clone();
        standing.id = DecisionId::from_number(4);
        standing.status = DecisionStatus::Answered;
        let mut approval = Approval {
            acts: vec![Act::Publish],
            command: "npm publish".into(),
            days: None,
            used_at: None,
            used_by: None,
            bundle: None,
        };
        let mut refused = standing.clone();
        refused.id = DecisionId::from_number(5);
        refused.answer = Some(NO.into());
        refused.set_approval(&approval);
        approval.days = Some(90);
        standing.set_approval(&approval);
        standing.expires_at = Some(now + 86_400);
        state.decisions.extend([standing, refused]);
    });

    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    let state = w.state();
    let left: Vec<_> = state
        .dispatches
        .iter()
        .filter(|d| d.sub_of.is_some() || d.is_reservation())
        .map(|d| (d.id.as_str(), d.settled.as_ref().map(|s| s.how)))
        .collect();
    // 한도로 멈춘 부모(limited)의 하위 배정이 닫히면 R-11이 통과한다. 통합된 A-1은 하위까지 보관됐다
    assert_eq!(
        left,
        [
            ("sub_gone", Some(SettledHow::Lost)),
            ("sub_done", Some(SettledHow::Lost)),
            ("sub_young", None),
            ("sub_reused", None),
            ("sub_limited", None),
            ("sub_heir", None),
            ("sub_fix", None),
            ("sub_other", None),
            ("pending:req_old", None)
        ]
    );
    let closed = |id: &str| {
        let run = state.runs.iter().find(|r| r.id.as_str() == id);
        run.unwrap().closed_at.is_some()
    };
    for (name, want) in [
        ("gone", true),
        ("done", true),
        ("landed", true),
        ("young", false),
        ("reused", false),
        ("limited", false),
        ("heir", false),
        ("fix", false),
        ("other", false),
    ] {
        assert_eq!(closed(&format!("run_{name}")), want, "{name}");
    }
    let decisions: Vec<&str> = state.decisions.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(decisions, ["D002", "D003", "D004", "D005"]);
    let archived = w.archive();
    assert!(
        archived.iter().any(|l| l["decision"]["id"] == "D001"),
        "{archived:?}"
    );
}

/// 맡은 시나리오 파일(J4, L1~L5와 결정 검증·다시 실행)이 `rs` 구동기에서 보류 단계 없이 끝까지 돈다.
fn scenario_file(name: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios");
    let scenario = scenario::load(&dir.join(format!("{name}.toml"))).unwrap();
    let results = run_scenario(&scenario).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(results.len(), scenario.steps.len(), "{name}");
    assert!(results.iter().all(|r| r.verdict != "pending"), "{name}");
}

macro_rules! scenarios {
    ($($name:ident => $id:literal),+ $(,)?) => {
        $(#[test] fn $name() { scenario_file($id) })+
    };
}

scenarios! {
    scenario_j4 => "j4", scenario_l1 => "l1", scenario_l2 => "l2",
    scenario_l2_decision => "l2-decision", scenario_l3 => "l3", scenario_l4 => "l4",
    scenario_l5 => "l5", scenario_l5_merge_commit => "l5-merge-commit",
    scenario_l5_lint_fail => "l5-lint-fail", scenario_l5_conflict => "l5-conflict",
    scenario_l5_push_fail => "l5-push-fail", scenario_l5_rerun => "l5-rerun",
}

/// 리뷰 뒤의 lead 체크아웃에는 기록 경로의 미커밋 파일이 있다. M-03도 M-07이 돌리는 lint도 그것을 더러운 것으로 세지 않고,
/// 병합 기록 커밋이 그 파일을 담는다.
#[test]
fn merge_commit_runs_lint_with_uncommitted_review_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios");
    let scenario = scenario::load(&dir.join("l5-merge-commit.toml")).unwrap();
    let mut driver = fullops_testkit::Driver::new(&scenario.setup);
    let (merge, before) = scenario.steps.split_last().unwrap();
    for step in before {
        driver.step(step).unwrap();
    }
    let lead = driver.sb.path("lead");
    let memo = ".fullops/tasks/A-1/reviews/memo.json";
    driver.sb.write(&lead.join(memo), "{}\n");
    let merged = driver.step(merge).unwrap();
    assert_eq!(merged.exit, Some(0), "{}", merged.output);
    assert!(
        merged.output.contains("merge, lint ran"),
        "{}",
        merged.output
    );
    assert_eq!(driver.sb.git_ok(&lead, &["status", "--porcelain"]), "");
    let tracked = driver.sb.git_ok(&lead, &["ls-files", memo]);
    assert_eq!(tracked, memo);
}

/// 기준 설정에 항상 실패하는 test 명령을 둔다.
const FAILING_LINT: &str = r#"{"schema_version":1,"commands":[{"name":"unit","kind":"test","run":["git","no-such-subcommand"]}],"exclude":[],"rules":[]}"#;

/// 기본 브랜치의 lint 설정을 바꿔 push하고 worker 브랜치에 반영한다.
fn base_lint(w: &World, text: &str) {
    w.commit("lead", ".fullops/config/lint.json", text);
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["merge", "-q", "main"]);
}

/// 검증 R1-1: `lint --from HEAD`는 아무것도 검사하지 않고 통과 기록을 쓴다. merge의 M-05는 그 기록을 받지 않는다.
#[test]
fn lint_narrowed_by_from_is_not_merge_evidence() {
    let mut w = World::new();
    base_lint(&w, FAILING_LINT);
    let sha = w.commit("dev", "src/a.py", "x = eval(input())\n");
    expect(&w.sb.cli(&w.dev(), &["lint"]), 2, &["ANTI-002", "unit"]);
    expect(&w.sb.cli(&w.dev(), &["lint", "--from", "HEAD"]), 0, &[]);
    // `done --no-checks`가 남기는 모양: lint_head가 없어 merge가 worker의 pass.json을 본다
    w.report("A-1", &sha);
    w.edit(|state| state.dispatches[0].reported.as_mut().unwrap().lint_head = None);
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    assert!(!w.contains(sha.as_str(), "origin/main"));
    assert!(!w.contains(sha.as_str(), "main"));
}

/// 검증 R1-1: 리뷰 check 9번도 리뷰 base부터 검사하지 않은 lint 결과를 받지 않는다.
#[test]
fn lint_narrowed_by_from_fails_review_check() {
    let mut w = World::new();
    base_lint(&w, FAILING_LINT);
    let sha = w.work("src/big.py", 400);
    expect(&w.sb.cli(&w.dev(), &["lint", "--from", "HEAD"]), 0, &[]);
    w.report("A-1", &sha);
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    let dir = w.review_dir("A-1", &sha);
    assert!(dir.join("lint.json").is_file());
    w.review("A-1", &sha, "sid-reviewer", None);
    expect(
        &w.cli(&["review", "check", "A-1"]),
        2,
        &["FullOps[RV-09]", "merge_base"],
    );
    assert!(!dir.join("accepted.json").exists());
}

/// 검증 R1-3: 기본 브랜치에 들어간 `.gitattributes`의 `-diff`도, 저장소의 `info/attributes`도
/// 리뷰 필요 판정의 줄 수와 lint의 추가 줄 검사를 끄지 못한다.
#[test]
fn attributes_do_not_hide_large_changes() {
    let mut w = World::new();
    let attr = w.commit("dev", ".gitattributes", "*.py -diff\n");
    w.report("A-1", &attr);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);

    let body: String = (0..500).map(|i| format!("v{i} = eval('{i}')\n")).collect();
    let sha = w.commit("dev", "src/big.py", &body);
    expect(&w.sb.cli(&w.dev(), &["lint"]), 2, &["ANTI-002"]);
    w.report("B-2", &sha);
    let need = out(&w.cli(&["review", "need", "B-2", "--json"]));
    assert_eq!(
        (&need["required"], &need["code_lines"]),
        (&json!(true), &json!(500))
    );
    expect(&w.cli(&["merge", "B-2"]), 3, &["FullOps[M-04]"]);
    assert!(!w.contains(sha.as_str(), "main"));

    // 빈 트리로도 끌 수 없는 속성(`info/attributes`): 줄 수를 세지 못한 코드 파일은 리뷰 대상이고, lint는 모든 줄을 본다
    let info = w.repo().common_dir.join("info");
    std::fs::create_dir_all(&info).unwrap();
    std::fs::write(info.join("attributes"), "*.py -diff\n").unwrap();
    let need = out(&w.cli(&["review", "need", "B-2", "--json"]));
    assert_eq!(need["required"], json!(true));
    let reason = need["reason"].as_str().unwrap();
    assert!(reason.contains("줄 수를 세지 못한"), "{reason}");
    expect(&w.sb.cli(&w.dev(), &["lint"]), 2, &["ANTI-002"]);
}

/// 검증 R1-4: 날것 `git merge`로 먼저 넣은 SHA도 push 전이면 M-04·M-05를 다시 판정한다.
/// 이미 통합 기준 ref에 들어간 SHA는 막을 수 없으므로 게이트를 거치지 않았다는 것을 출력과 병합 기록 커밋에 남긴다.
#[test]
fn raw_merge_does_not_skip_gates() {
    let mut w = World::new();
    base_lint(&w, FAILING_LINT);
    let body: String = (0..500).map(|i| format!("v{i} = eval('{i}')\n")).collect();
    let sha = w.commit("dev", "src/big.py", &body);
    w.report("A-1", &sha);
    w.edit(|state| state.dispatches[0].reported.as_mut().unwrap().lint_head = None);
    expect(&w.cli(&["merge", "A-1"]), 3, &["FullOps[M-04]", "D001"]);

    w.git("lead", &["merge", "-q", "--ff-only", sha.as_str()]);
    expect(
        &w.cli(&["merge", "A-1"]),
        3,
        &["FullOps[M-04]", "D001", "판정을 다시"],
    );
    assert!(!w.contains(sha.as_str(), "origin/main"));
    assert_eq!(w.state().pending().count(), 1);
    // 리뷰를 면제해도 lint 증거(M-05)가 남는다
    w.human("리뷰는 생략해");
    let answer = ["decision", "answer", "D001", "--answer", "생략", "--sha"];
    expect(&w.cli(&[&answer[..], &[sha.as_str()]].concat()), 0, &[]);
    let waive = ["review", "waive", "A-1", "--decision", "D001", "--reason"];
    expect(&w.cli(&[&waive[..], &["사용자 지시"]].concat()), 0, &[]);
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    assert!(!w.contains(sha.as_str(), "origin/main"));

    // 날것 push까지 끝난 SHA
    w.git("lead", &["push", "-q", "origin", "main"]);
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (&out(&run)["ungated"], &out(&run)["landing"]),
        (&json!(true), &json!("landed"))
    );
    let record = w.git("lead", &["log", "-1", "--format=%s%n%b"]);
    assert!(
        record.contains("병합 기록 A-1") && record.contains("병합 기록 커밋 없이 통합된 SHA"),
        "{record}"
    );
    assert!(w.state().completions.is_empty());
}

/// 지금 시각이 `at`을 지날 때까지 기다린다(시각은 초 단위다).
fn after(at: i64) {
    while fullops_store::now() <= at {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// 검증 R1-5: hook이 도는 세션에서는 결정을 연 뒤의 사람 턴이 있어야 답을 받는다. 에이전트가 스스로 답하지 못한다.
#[test]
fn decision_answer_needs_a_human_turn() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    w.report("A-1", &sha);
    w.hook("lead", "SessionStart", json!({ "source": "startup" }));
    w.hook(
        "lead",
        "UserPromptSubmit",
        json!({ "prompt": "A-1을 병합해 줘" }),
    );
    expect(&w.cli(&["merge", "A-1"]), 3, &["D001"]);
    let asked = w.state().decisions[0].asked_at;
    let answer = [
        "decision",
        "answer",
        "D001",
        "--answer",
        "생략",
        "--sha",
        sha.as_str(),
    ];
    expect(&w.cli(&answer), 2, &["FullOps[DC-04]", "사용자에게 물어"]);
    // 사용자의 결정에 봇이라고 적어 답해도, Orca가 깨운 턴이 있어도 사람 턴이 아니다
    after(asked);
    let wake = "\nYou have 1 orchestration message. Run `orca orchestration check --run run_1`.\n";
    w.hook("lead", "UserPromptSubmit", json!({ "prompt": wake }));
    expect(&w.cli(&answer), 2, &["FullOps[DC-04]"]);
    let as_bot = [&answer[..], &["--via", "bot"]].concat();
    expect(&w.cli(&as_bot), 2, &["FullOps[DC-04]"]);
    // 봇이 연 결정에 봇이 답하는 것도 같다: SHA를 고정했든 아니든 사람 턴이 있어야 한다
    let bot = [
        "decision",
        "add",
        "--origin",
        "bot",
        "--question",
        "생략할까?",
    ];
    expect(
        &w.cli(&[&bot[..], &["--key", "A-1", "--sha", sha.as_str()]].concat()),
        0,
        &["D002"],
    );
    expect(&w.cli(&bot), 0, &["D003"]);
    let sham = [
        "decision",
        "answer",
        "D002",
        "--answer",
        "생략",
        "--via",
        "bot",
        "--sha",
        sha.as_str(),
    ];
    expect(
        &w.cli(&sham),
        2,
        &["FullOps[DC-04]", "중계 채팅의 답으로 닫히지 않습니다"],
    );
    expect(
        &w.cli(&[
            "decision", "answer", "D003", "--answer", "예", "--via", "bot",
        ]),
        2,
        &["FullOps[DC-04]"],
    );
    let open = w.state().decisions[0].clone();
    assert_eq!((open.status.as_str(), open.answer), ("open", None));

    w.hook(
        "lead",
        "UserPromptSubmit",
        json!({ "prompt": "리뷰는 생략해" }),
    );
    expect(&w.cli(&answer), 0, &[]);
    assert_eq!(w.state().decisions[0].extra["human_turn"], json!(true));
    let waive = ["review", "waive", "A-1", "--decision", "D001", "--reason"];
    expect(
        &w.cli(&[&waive[..], &["사용자가 생략을 지시했다"]].concat()),
        0,
        &[],
    );
    let waiver: Value = serde_json::from_str(
        &std::fs::read_to_string(w.review_dir("A-1", &sha).join("waiver.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (&waiver["decided_by"], &waiver["via"], &waiver["human_turn"]),
        (&json!("user"), &json!("user"), &json!(true))
    );
}

/// 검증 R1-6: 구현자 세션을 모르면 snapshot을 만들지 않고, check는 리뷰어가 쓰는 result.json이 아니라
/// snapshot을 만들 때 적은 구현자 세션과 견준다.
#[test]
fn review_needs_a_known_implementer() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    w.lint_result(&sha);
    w.report("A-1", &sha);
    w.edit(|state| state.dispatches[0].bound_session = None);
    expect(
        &w.cli(&["review", "snapshot", "A-1"]),
        2,
        &["FullOps[RV-00]", "--implementer-session"],
    );
    assert!(w.state().snapshots.is_empty());
    let snapshot = [
        "review",
        "snapshot",
        "A-1",
        "--implementer-session",
        "sid-dev",
    ];
    expect(&w.cli(&snapshot), 0, &[]);

    // 구현한 세션이 리뷰를 쓰고 result.json의 구현자 칸을 바꿔도 걸린다
    w.review("A-1", &sha, "sid-dev", None);
    let path = w.review_dir("A-1", &sha).join("result.json");
    let mut result: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    result["implementer_session"] = json!(null);
    fullops_store::write_json(&path, &result).unwrap();
    expect(&w.cli(&["review", "check", "A-1"]), 2, &["FullOps[RV-04]"]);
    // 리뷰어가 세션 칸을 비우면 그 snapshot에 배정된 리뷰 worker의 세션을 쓴다
    result["reviewer_session"] = json!(null);
    fullops_store::write_json(&path, &result).unwrap();
    w.edit(|state| {
        let mut review = state.dispatches[0].clone();
        review.id = DispatchId::new("ctx_review").unwrap();
        review.purpose = Purpose::Review;
        review.worktree = state.snapshots[0].path.clone();
        review.bound_session = SessionId::new("sid-rev").ok();
        state.dispatches.push(review);
    });
    expect(&w.cli(&["review", "check", "A-1"]), 0, &["accepted.json"]);
    let accepted_path = w.review_dir("A-1", &sha).join("accepted.json");
    let accepted: Value =
        serde_json::from_str(&std::fs::read_to_string(&accepted_path).unwrap()).unwrap();
    assert_eq!(accepted["reviewer_session"], json!("sid-rev"));
    std::fs::remove_file(&accepted_path).unwrap();
    result["reviewer_session"] = json!("sid-reviewer");
    fullops_store::write_json(&path, &result).unwrap();
    expect(&w.cli(&["review", "check", "A-1"]), 0, &["accepted.json"]);
    let accepted: Value = serde_json::from_str(
        &std::fs::read_to_string(w.review_dir("A-1", &sha).join("accepted.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(accepted["implementer_session"], json!("sid-dev"));
}

/// 검증 R1-7: lead의 X-01은 병합으로 들어온 그대로인 파일만 뺀다. lead가 그 파일을 더 고쳤으면 lead의 변경이다.
#[test]
fn lead_edit_on_merged_file_is_a_lead_change() {
    let mut w = World::new();
    w.hook("lead", "SessionStart", json!({ "source": "startup" }));
    let sha = w.work("src/a.py", 1);
    w.report("A-1", &sha);
    w.edit(|state| {
        state
            .messages
            .iter_mut()
            .for_each(|m| m.acked_at = Some(30))
    });
    w.git("lead", &["merge", "-q", "--no-edit", "fullops/dev"]);
    let reason = |out: Value| out["reason"].as_str().unwrap_or_default().to_string();
    let merged = reason(w.hook("lead", "Stop", json!({})));
    assert!(!merged.contains("X-01"), "{merged}");

    w.commit("lead", "src/a.py", "print(0)\nx = eval(input())\n");
    let edited = reason(w.hook("lead", "Stop", json!({})));
    assert!(
        edited.contains("FullOps[X-01]") && edited.contains("src/a.py"),
        "{edited}"
    );
}

/// 검증 R1-8: push 전에 다른 사람이 원격 기본 브랜치에 먼저 push했으면, 다시 실행한 merge가 통합 기준 ref를 합치고
/// 합친 결과에 lint를 돌린 뒤 push한다. 합치다 충돌하면 종료 코드 3이고 `--continue`로 잇는다.
/// UP-LINTREUSE: 기본 브랜치가 `.fullops/` 기록만 더 가졌으면 worker의 lint를 재사용하고, 코드가 더 있으면 다시 돈다.
#[test]
fn merge_reuses_the_worker_lint_when_only_records_differ() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    w.commit("lead", ".fullops/PLANS.md", "# 계획\n");
    let run = w.cli(&["merge", "A-1", "--no-push", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["lint"], json!("reused"), "{}", run.stdout);

    let next = w.work("src/b.py", 3);
    w.report("B-2", &next);
    w.commit("lead", "src/c.py", "print(1)\n");
    let run = w.cli(&["merge", "B-2", "--no-push", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["lint"], json!("ran"), "{}", run.stdout);
}

#[test]
fn merge_rerun_joins_a_remote_that_moved_first() {
    let mut w = World::new();
    let origin = w.sb.root.join("origin.git");
    w.sb.git_ok(
        &w.sb.root,
        &["clone", "-q", &origin.to_string_lossy(), "other"],
    );
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    expect(&w.cli(&["merge", "A-1", "--no-push"]), 0, &[]);
    let theirs = w.commit("other", "src/other.py", "print(2)\n");
    w.git("other", &["push", "-q", "origin", "main"]);
    // 시험 환경은 오프라인이라 merge가 fetch하지 않는다
    w.git("lead", &["fetch", "-q", "origin", "main"]);
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (
            &out(&run)["lint"],
            &out(&run)["pushed"],
            &out(&run)["landing"]
        ),
        (&json!("ran"), &json!(true), &json!("landed"))
    );
    assert!(w.contains(sha.as_str(), "origin/main") && w.contains(theirs.as_str(), "origin/main"));
    assert!(w.state().completions.is_empty());

    // 같은 파일을 양쪽이 바꿨다
    let next = w.commit("dev", "src/b.py", "print('ours')\n");
    w.report("B-2", &next);
    expect(&w.cli(&["merge", "B-2", "--no-push"]), 0, &[]);
    w.git("other", &["pull", "-q", "--no-rebase", "origin", "main"]);
    w.commit("other", "src/other.py", "print(3)\n");
    w.git("other", &["push", "-q", "origin", "main"]);
    w.commit("lead", "src/other.py", "print(4)\n");
    w.git("lead", &["fetch", "-q", "origin", "main"]);
    expect(
        &w.cli(&["merge", "B-2"]),
        3,
        &["FullOps[M-03]", "src/other.py", "--continue"],
    );
    w.sb.write(&w.lead().join("src/other.py"), "print(34)\n");
    w.git("lead", &["add", "-A"]);
    let run = w.cli(&["merge", "B-2", "--continue", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(
        (&out(&run)["lint"], &out(&run)["landing"]),
        (&json!("ran"), &json!("landed"))
    );
    assert!(w.contains(next.as_str(), "origin/main"));
}

/// lead가 coordinator 워크트리에 있으면 리뷰 기록은 그 체크아웃에 쓰이고 병합 기록 커밋은 기본 워크트리에서 만든다.
/// 기록이 그 커밋에 들어가고 lead 체크아웃에 미커밋으로 남지 않는다(남으면 M-11의 동기화도 막힌다).
#[test]
fn merge_commits_review_records_written_in_coordinator_worktree() {
    let mut w = World::under_coordinator();
    let sha = w.work("src/big.py", 400);
    w.lint_result(&sha);
    w.report("A-1", &sha);
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    let dir = w.review_dir("A-1", &sha);
    assert!(dir.starts_with(w.sb.path("coor")) && dir.join("targets.json").is_file());
    w.review("A-1", &sha, "sid-reviewer", None);
    expect(&w.cli(&["review", "check", "A-1"]), 0, &["accepted.json"]);
    w.no_terminals();
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);

    assert_eq!(subjects(&w, "lead")[0], "fullops: 병합 기록 A-1");
    let files = w.git("lead", &["show", "--name-only", "--format=", "HEAD"]);
    for name in [
        "targets.json",
        "result.json",
        "report.md",
        "lint.json",
        "accepted.json",
    ] {
        assert!(files.contains(name), "{name}: {files}");
    }
    // lead 체크아웃은 깨끗하고 기본 브랜치를 받아 기록을 커밋된 파일로 갖는다
    assert_eq!(w.git("coor", &["status", "--porcelain"]), "");
    assert_eq!(out(&run)["sync_pending"], json!([]));
    assert_eq!(
        w.git("coor", &["rev-parse", "HEAD"]),
        w.git("lead", &["rev-parse", "HEAD"])
    );
    assert!(dir.join("accepted.json").is_file());
}

/// 리뷰어 터미널이 살아 있는 동안에는 snapshot을 지우지 않고 hold만 남긴다(M-12).
/// 터미널이 닫힌 뒤의 다음 `merge`가 그 snapshot을 마저 정리한다.
#[test]
fn held_snapshot_is_removed_by_a_later_merge() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    let run = w.cli(&["review", "snapshot", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let snapshot = PathBuf::from(out(&run)["snapshot"].as_str().unwrap());
    let path = path_text(&snapshot);
    fullops_testkit::sandbox::bin("fake-orca");
    let script = |live: bool| {
        let terminals = orca_shapes::terminals(&[("term_reviewer", live, &path)]);
        let rules = json!({ "rules": [{ "when": ["terminal", "list"], "stdout": terminals }] });
        w.sb.write(&w.sb.orca_dir.join("script.json"), &rules.to_string());
    };
    script(true);
    expect(
        &w.cli(&["merge", "A-1"]),
        0,
        &["살아 있는 터미널", "term_reviewer"],
    );
    let held = w.state().snapshots[0].clone();
    assert!(snapshot.is_dir() && held.state == SnapshotState::Active && held.hold.is_some());

    // 터미널이 아직 살아 있으면 다음 기회에도 지우지 않는다
    expect(&w.cli(&["settle"]), 0, &[]);
    assert!(snapshot.is_dir());

    // Orca가 터미널을 놓은 뒤: 다른 과제의 병합이 남은 snapshot을 정리한다
    script(false);
    let next = w.work("src/b.py", 3);
    w.report("B-2", &next);
    expect(&w.cli(&["merge", "B-2"]), 0, &["A-1@"]);
    assert!(!snapshot.exists());
    let state = w.state();
    assert!(
        state.snapshots[0].state == SnapshotState::Removed && state.snapshots[0].hold.is_none()
    );
}

/// 리뷰 사본 안에서 부른 `review check`는 lead 체크아웃의 리뷰 폴더를 찾아 검사한다.
/// 사본에는 설치된 의존성이 없으므로 `lint`는 돌지 않고 구현자의 `lint.json`을 보라고 알린다. 사본은 깨끗한 채다.
#[test]
fn review_snapshot_finds_lead_records_and_refuses_lint() {
    let mut w = World::new();
    let sha = w.work("src/big.py", 400);
    w.lint_result(&sha);
    w.report("A-1", &sha);
    let run = w.cli(&["review", "snapshot", "A-1", "--json"]);
    expect(&run, 0, &[]);
    let snapshot = PathBuf::from(out(&run)["snapshot"].as_str().unwrap());
    w.review("A-1", &sha, "sid-reviewer", None);

    let lint = w.sb.cli(&snapshot, &["lint", "--from", "main"]);
    expect(&lint, 2, &["FullOps[LINT]", "리뷰 사본", "lint.json"]);
    let snap = fullops_store::discover(&snapshot).unwrap().unwrap();
    assert!(!snap.lint_dir().join("result.json").exists());

    let check = w.sb.cli(&snapshot, &["review", "check", "A-1"]);
    expect(&check, 0, &["accepted.json"]);
    assert!(w.review_dir("A-1", &sha).join("accepted.json").is_file());
    assert!(!snapshot.join(".fullops/tasks").exists());
    let status = ["status", "--porcelain", "--ignored"];
    assert_eq!(w.sb.git_ok(&snapshot, &status), "");
}

/// M-08의 메모 정리 행(설계 6.1.6절). 메모 경고가 있으면 병합 기록 커밋에 `MEMO-TIDY-<날짜>` 행이 한 번 들어간다.
/// 설정에 없는 역할(`arch`)의 메모는 담당이 되지 않고 coordinator가 맡는다. 열린 정리 행이 있으면 다음 병합은 더하지 않는다.
/// doctor의 `메모` 행도 같은 경고를 낸다.
#[test]
fn merge_adds_one_memo_tidy_row_owned_by_a_configured_role() {
    let mut w = World::under_coordinator();
    w.commit(
        "lead",
        ".fullops/guide/roles/arch.md",
        "# arch\n\n- [근거](../docs/gone.md)\n",
    );
    w.git("lead", &["push", "-q", "origin", "main"]);
    for who in ["dev", "coor"] {
        w.git(who, &["merge", "-q", "main"]);
    }

    let doctor = w.sb.fullops(
        &w.lead(),
        &["doctor", "--json"],
        &[("FULLOPS_OFFLINE", "1")],
        b"",
    );
    let items = out(&doctor)["items"].as_array().unwrap().clone();
    let memo = items.iter().find(|i| i["item"] == "메모").unwrap();
    let notes = memo["notes"].to_string();
    assert!(
        memo["ok"] == json!(false)
            && notes.contains("roles/arch.md: 역할 ID의 메모가 아니다")
            && notes.contains("`../docs/gone.md`가 가리키는 파일이 없다"),
        "{memo}"
    );

    let tidy_rows = |w: &World| -> Vec<String> {
        w.git("lead", &["show", "HEAD:.fullops/PLANS.md"])
            .lines()
            .filter(|l| l.starts_with("| MEMO-TIDY-"))
            .map(str::to_string)
            .collect()
    };
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    expect(&w.cli(&["merge", "A-1"]), 0, &["정리 과제 `MEMO-TIDY-"]);
    assert_eq!(subjects(&w, "lead")[0], "fullops: 병합 기록 A-1");
    let rows = tidy_rows(&w);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("| coor | 대기 |") && rows[0].contains("낮은 effort"),
        "{}",
        rows[0]
    );

    // 열린 정리 행이 있으면 다음 병합은 더하지 않는다
    let sha = w.work("src/b.py", 3);
    w.report("B-2", &sha);
    let run = w.cli(&["merge", "B-2"]);
    expect(&run, 0, &[]);
    assert!(!run.stderr.contains("정리 과제"), "{}", run.stderr);
    assert_eq!(subjects(&w, "lead")[0], "fullops: 병합 기록 B-2");
    assert_eq!(tidy_rows(&w), rows);
}

// 묶음 리뷰와 묶음 병합

impl World {
    /// 기본 브랜치에서 갈라져 나온 과제 하나: 파일을 쓰고, lint 결과를 남기고, 완료 보고를 낸다. 브랜치는 과제마다 따로다.
    fn task(&mut self, key: &str, files: &[(&str, usize)]) -> Sha {
        self.git("dev", &["checkout", "-q", "--detach", "main"]);
        self.on(key, files)
    }

    /// 지금 체크아웃된 커밋 위에서 이어 한다.
    fn on(&mut self, key: &str, files: &[(&str, usize)]) -> Sha {
        let mut sha = None;
        for (path, lines) in files {
            sha = Some(self.work(path, *lines));
        }
        let sha = sha.unwrap();
        self.lint_result(&sha);
        self.report(key, &sha);
        sha
    }

    /// 아직 도는 과제의 배정. 끝낼 때는 `finish`.
    fn running(&mut self, key: &str) {
        let sha = Sha::new(self.git("lead", &["rev-parse", "main"])).unwrap();
        self.dispatched(key, Purpose::Build, &sha, false);
    }

    fn finish(&self, key: &str) {
        self.edit(|state| {
            state
                .dispatches
                .retain(|d| d.key.as_str() != key || d.settled.is_some())
        });
    }

    /// 리뷰어가 묶음의 `result.json`을 채운다. `rejects`는 (과제, 파일)의 미해결 high다.
    fn review_batch(&self, key: &str, rejects: &[(&str, &str)]) -> Value {
        let l = self.batch(key);
        let sha = Sha::new(l["head"].as_str().unwrap()).unwrap();
        self.review(key, &sha, "sid-reviewer", None);
        let path = self.review_dir(key, &sha).join("result.json");
        let mut result: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        if !rejects.is_empty() {
            result["conclusion"] = json!("reject");
            result["findings"] = rejects
                .iter()
                .map(|(task, file)| {
                    json!({ "path": file, "content": "경계 검사 없음", "task": task,
                    "severity": "high", "resolved": false, "start_line": 1, "end_line": 2 })
                })
                .collect();
        }
        fullops_store::write_json(&path, &result).unwrap();
        let run = self.cli(&["review", "check", key, "--sha", sha.as_str(), "--json"]);
        expect(&run, 0, &[]);
        out(&run)
    }

    fn batch(&self, key: &str) -> Value {
        let root = self.lead().join(format!(".fullops/tasks/{key}/reviews"));
        let dir = std::fs::read_dir(root).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(dir.path().join("batch.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn targets(&self, key: &str) -> Vec<String> {
        let sha = Sha::new(self.batch(key)["head"].as_str().unwrap()).unwrap();
        let text = std::fs::read_to_string(self.review_dir(key, &sha).join("targets.json"));
        let targets: Value = serde_json::from_str(&text.unwrap()).unwrap();
        let files = targets["files"].as_array().unwrap().iter();
        files
            .map(|f| f["path"].as_str().unwrap().to_string())
            .collect()
    }

    /// 리뷰를 사람에게 묻지 않는 레포로 둔다.
    fn auto_review(&self) {
        let path = self.lead().join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        self.commit(
            "lead",
            ".fullops/fullops.toml",
            &text.replace("auto = false", "auto = true"),
        );
        self.git("lead", &["push", "-q", "origin", "main"]);
    }
}

/// 세 과제를 모아 리뷰 한 번으로 넣는다. 묻는 것도 한 번이고, 도는 과제가 있는 동안은 모으기만 한다.
#[test]
fn three_tasks_are_reviewed_once_and_land_together() {
    let mut w = World::new();
    w.running("C-1");
    let a = w.task("A-1", &[("src/a.py", 400)]);
    let run = w.cli(&["merge", "A-1", "--json"]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["gathered"], json!(true));
    // 모은 보고는 처리한 것으로 적혀 배정(D-03)과 Stop을 막지 않는다
    assert_eq!(w.state().pending().count(), 0);
    let b = w.task("B-1", &[("src/b.py", 450)]);
    expect(
        &w.cli(&["merge", "B-1"]),
        0,
        &["리뷰를 모으는 중: A-1, B-1"],
    );
    expect(&w.cli(&["status"]), 0, &["리뷰를 모으는 중 | A-1, B-1"]);
    // 작은 과제는 기다리지 않고 바로 들어간다
    let small = w.task("S-1", &[("src/s.py", 3)]);
    expect(&w.cli(&["merge", "S-1"]), 0, &[]);
    assert!(w.contains(small.as_str(), "origin/main"));

    w.finish("C-1");
    let c = w.task("C-1", &[("src/c.py", 500)]);
    expect(
        &w.cli(&["merge", "C-1"]),
        3,
        &["FullOps[M-04]", "REVIEW-BATCH-1", "D001"],
    );
    let head = w.batch("REVIEW-BATCH-1")["head"]
        .as_str()
        .unwrap()
        .to_string();
    for sha in [&a, &b, &c] {
        assert!(w.contains(sha.as_str(), &head));
        assert!(!w.contains(sha.as_str(), "main"));
    }
    // 어느 과제로 다시 불러도 같은 결정이다. 새 결정이나 새 묶음을 열지 않는다
    expect(&w.cli(&["merge", "A-1"]), 3, &["D001"]);
    let answer = [
        "decision", "answer", "D001", "--answer", "진행", "--sha", &head,
    ];
    expect(&w.cli(&answer), 0, &[]);
    // 세션이 바뀌어도 기록만으로 다음 할 일을 안다
    let next = format!("fullops dispatch REVIEW-BATCH-1 --purpose review --sha {head}");
    expect(&w.cli(&["review", "batch"]), 0, &[&next]);
    expect(&w.cli(&["status"]), 0, &["묶음 리뷰 REVIEW-BATCH-1", &next]);
    // 묶음 과제만 등록하지 않은 역할로 배정할 수 있다(D-05). 보통 과제의 리뷰는 전처럼 막힌다
    let send = |key: &str| {
        w.cli(&[
            "dispatch",
            key,
            "--purpose",
            "review",
            "--role",
            "reviewer",
            "--sha",
            &head,
        ])
    };
    assert!(!send("REVIEW-BATCH-1").stderr.contains("FullOps[D-05]"));
    expect(&send("A-1"), 2, &["FullOps[D-05]"]);
    assert_eq!(
        w.targets("REVIEW-BATCH-1"),
        ["src/a.py", "src/b.py", "src/c.py"]
    );

    // 리뷰가 도는 동안의 검사는 거절이 아니라 기다림이다
    let head = Sha::new(head).unwrap();
    w.dispatched("REVIEW-BATCH-1", Purpose::Review, &head, false);
    let run = w.cli(&[
        "review",
        "check",
        "REVIEW-BATCH-1",
        "--sha",
        head.as_str(),
        "--json",
    ]);
    expect(&run, 0, &[]);
    assert_eq!(out(&run)["waiting"], json!(true));
    expect(&w.cli(&["review", "batch"]), 0, &["턴을 끝낸다"]);
    w.edit(|state| {
        state.dispatches.last_mut().unwrap().settled = Some(Settled {
            how: SettledHow::Done,
            outcome: Some(WorkOutcome::Succeeded),
            message: None,
            at: 1,
            extra: Default::default(),
        })
    });

    let checked = w.review_batch("REVIEW-BATCH-1", &[]);
    assert_eq!(checked["verdict"]["passed"], json!(["A-1", "B-1", "C-1"]));
    w.no_terminals();
    let run = w.cli(&["merge", "A-1", "B-1", "C-1", "--json"]);
    expect(&run, 0, &[]);
    for sha in [&a, &b, &c] {
        assert!(w.contains(sha.as_str(), "origin/main"));
    }
    let body = w.git("lead", &["log", "-3", "--format=%B"]);
    assert!(
        body.matches("묶음 리뷰: REVIEW-BATCH-1").count() == 3
            && body.contains("A-1, B-1, C-1을 모은 커밋에서 한 번 실행했다"),
        "{body}"
    );
    // 리뷰 사본, 묶음 ref, 묶음 배정 기록이 남지 않는다
    let state = w.state();
    assert!(
        state
            .dispatches
            .iter()
            .all(|d| d.key.as_str() == "C-1" || d.settled.is_some())
    );
    assert!(
        !state
            .dispatches
            .iter()
            .any(|d| d.key.as_str() == "REVIEW-BATCH-1")
    );
    assert_eq!(w.git("lead", &["for-each-ref", "refs/fullops/"]), "");
    assert!(w.git("lead", &["ls-files"]).contains("REVIEW-BATCH-1"));
    assert_eq!(state.decisions.len(), 1);
}

/// 거절된 과제만 빠지고 나머지는 나간다. 고친 뒤에는 달라진 파일만 다시 리뷰하고 다시 묻지 않는다.
#[test]
fn a_rejected_task_leaves_the_batch_and_only_its_fix_is_reviewed_again() {
    let mut w = World::new();
    w.auto_review();
    w.running("X-1");
    let a = w.task("A-1", &[("src/a.py", 400), ("src/a2.py", 300)]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    let b = w.task("B-1", &[("src/b.py", 450)]);
    expect(&w.cli(&["merge", "B-1"]), 0, &[]);
    // 거절된 과제와 같은 파일을 고친 과제는 그 파일만 다시 본다
    w.finish("X-1");
    let c = w.task("C-1", &[("src/c.py", 420), ("src/a2.py", 300)]);
    expect(
        &w.cli(&["merge", "C-1"]),
        0,
        &["REVIEW-BATCH-1", "--purpose review"],
    );
    let run = w.review_batch("REVIEW-BATCH-1", &[("A-1", "src/a.py")]);
    assert_eq!(
        (
            &run["verdict"]["passed"],
            &run["verdict"]["blocked"],
            &run["verdict"]["recheck"]
        ),
        (&json!(["B-1"]), &json!(["A-1"]), &json!(["C-1"]))
    );
    expect(
        &w.cli(&["merge", "A-1"]),
        2,
        &["FullOps[M-04]", "fullops task reopen"],
    );
    w.no_terminals();
    expect(&w.cli(&["merge", "B-1"]), 0, &[]);
    assert!(w.contains(b.as_str(), "origin/main") && !w.contains(a.as_str(), "origin/main"));

    // 고친 차수: a.py만 바꿨다
    w.git("dev", &["checkout", "-q", "--detach", a.as_str()]);
    let fixed = w.on("A-1", &[("src/a.py", 410)]);
    // 보고가 둘이면 스스로 고르지 않는다. 모은 뒤에는 새 커밋에 담긴 앞의 보고가 물러난다
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-02]"]);
    let last = w.state().completions.last().unwrap().id.to_string();
    let run = w.cli(&["merge", "A-1", "--completion", &last]);
    expect(&run, 0, &["REVIEW-BATCH-2", "A-1", "C-1"]);
    assert_eq!(w.state().decisions.len(), 0);
    assert_eq!(w.targets("REVIEW-BATCH-2"), ["src/a.py"]);
    let head = Sha::new(w.batch("REVIEW-BATCH-2")["head"].as_str().unwrap()).unwrap();
    let result = std::fs::read_to_string(w.review_dir("REVIEW-BATCH-2", &head).join("result.json"));
    assert!(
        result.unwrap().contains("경계 검사 없음"),
        "앞선 지적을 이어받는다"
    );
    let run = w.review_batch("REVIEW-BATCH-2", &[]);
    assert_eq!(run["verdict"]["passed"], json!(["C-1", "A-1"]));
    expect(&w.cli(&["merge", "A-1", "C-1"]), 0, &[]);
    assert!(w.contains(fixed.as_str(), "origin/main") && w.contains(c.as_str(), "origin/main"));
}

/// 버린 묶음의 과제는 다시 모인다. 하나만 남으면 묶지 않고 지금처럼 그 과제를 리뷰한다.
#[test]
fn an_abandoned_batch_gathers_again_and_a_lone_task_goes_alone() {
    let mut w = World::new();
    w.auto_review();
    w.running("X-1");
    w.task("A-1", &[("src/a.py", 400)]);
    expect(&w.cli(&["merge", "A-1"]), 0, &["리뷰를 모으는 중"]);
    w.finish("X-1");
    w.task("B-1", &[("src/b.py", 450)]);
    expect(&w.cli(&["merge", "B-1"]), 0, &["REVIEW-BATCH-1"]);
    w.no_terminals();
    let abandon = [
        "review",
        "cleanup",
        "REVIEW-BATCH-1",
        "--abandon",
        "--reason",
        "다시 묶는다",
    ];
    expect(&w.cli(&abandon), 0, &[]);
    expect(&w.cli(&["status"]), 0, &["리뷰를 모으는 중 | A-1, B-1"]);
    let hold = [
        "hold",
        "B-1",
        "--reason",
        "나중에",
        "--owner",
        "lead",
        "--resume",
        "다음 주",
    ];
    expect(&w.cli(&hold), 0, &[]);
    expect(
        &w.cli(&["review", "batch"]),
        2,
        &["FullOps[M-04]", "fullops review snapshot A-1"],
    );
    assert_eq!(w.state().pending().count(), 1);
}

/// 다섯을 한 번에 넣으면 검사는 한 번이다. 하나가 검사에 걸리면 그 과제만 빠진다.
#[test]
fn grouped_merge_lints_once_and_drops_only_the_culprit() {
    let mut w = World::new();
    // 검사가 돈 횟수를 레포 밖에 적고, `src/bad.py`가 있으면 실패한다
    let log = w.sb.path("lint-runs.txt");
    let script = format!(
        "import os,sys\nopen(r'{}','a').write('x')\nsys.exit(os.path.exists('src/bad.py'))\n",
        log.display()
    );
    w.commit("lead", "tools/check.py", &script);
    let lint = &python_check(None);
    w.commit("lead", ".fullops/config/lint.json", lint);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let runs = || std::fs::read_to_string(&log).map_or(0, |t| t.len());
    let keys = ["A-1", "A-2", "A-3", "A-4", "A-5"];
    for key in keys {
        w.task(key, &[(&format!("src/{key}.py"), 3)]);
    }
    let args: Vec<&str> = ["merge"].into_iter().chain(keys).collect();
    expect(&w.cli(&args), 0, &["병합"]);
    assert_eq!(runs(), 1);
    assert_eq!(w.state().pending().count(), 0);

    let good = w.task("B-1", &[("src/good.py", 3)]);
    let bad = w.task("B-2", &[("src/bad.py", 3)]);
    let last = w.task("B-3", &[("src/last.py", 3)]);
    let run = w.cli(&["merge", "B-1", "B-2", "B-3"]);
    expect(&run, 2, &["B-2: 검사 실패(뺌) M-07", "수정 배정"]);
    assert!(
        !format!("{}{}", run.stdout, run.stderr).contains("fullops merge B-2"),
        "실패한 과제를 다시 병합하라고 하지 않는다"
    );
    let on_main = |sha: &Sha| w.contains(sha.as_str(), "origin/main");
    assert!(on_main(&good) && on_main(&last) && !on_main(&bad));
    // 기본 워크트리는 깨끗하고, 막힌 과제만 통합 대기로 남았다
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
    let left: Vec<_> = w.state().pending().map(|c| c.sha.clone()).collect();
    assert_eq!(left, [Some(bad)]);
}

/// 오래 걸리는 검사는 뒤에서 돈다. 그동안 기본 워크트리는 잠기지 않고, 나중에 넣은 병합까지 끝내고 한 번 알린다.
#[test]
fn a_heavy_merge_runs_behind_and_tells_the_lead_once() {
    let mut w = World::new();
    let (log, gate) = (w.sb.path("lint-runs.txt"), w.sb.path("go"));
    let script = format!(
        "import os,time\nopen(r'{}','a').write('x')\nend=time.time()+60\nwhile not os.path.exists(r'{}') and time.time()<end: time.sleep(0.1)\n",
        log.display(),
        gate.display()
    );
    w.commit("lead", "tools/check.py", &script);
    let lint = &python_check(None);
    w.commit("lead", ".fullops/config/lint.json", lint);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let runs = || std::fs::read_to_string(&log).map_or(0, |t| t.len());
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let from = std::time::Instant::now();
        while !done() {
            assert!(from.elapsed().as_secs() < 90, "{what}을 기다리다 끝났다");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    for key in ["A-1", "A-2", "A-3"] {
        w.task(key, &[(&format!("src/{key}.py"), 3)]);
    }
    let lead = [("ORCA_AGENT_SESSION_ID", "lead-session")];
    w.no_terminals();
    let merge = |args: &[&str]| w.sb.fullops(&w.lead(), args, &lead, b"");
    expect(&merge(&["merge", "A-1", "A-2"]), 0, &["merge_"]);
    until("검사 시작", &|| runs() == 1);
    // 도는 보고는 배정(D-03)과 종료(X-06)를 막지 않고, 준비 커밋을 할 수 있다
    let lock = w.repo().shared().join("landing.lock");
    drop(fullops_store::lock::acquire(&lock, std::time::Duration::from_secs(5)).unwrap());
    w.commit("lead", ".fullops/inbox/to_dev.md", "다음 과제\n");
    let state = w.state();
    let now = fullops_store::now();
    let merging: Vec<_> = state.pending().filter(|c| c.merging(now)).collect();
    assert_eq!(merging.len(), 2);
    expect(&merge(&["merge", "A-3", "--background"]), 0, &["merge_"]);
    std::fs::write(&gate, "").unwrap();
    until("병합", &|| w.state().pending().count() == 0);
    let sent = || {
        let calls = w.sb.orca_calls();
        let ready = calls
            .iter()
            .filter(|c| c.to_string().contains("merge_ready"));
        ready.count()
    };
    until("알림", &|| sent() > 0);
    until("작업 끝", &|| {
        !w.cli(&["merge", "--status"]).stdout.contains("진행 중")
    });
    assert!(sent() <= 2 && w.git("lead", &["status", "--porcelain"]).is_empty());
}

// 단순한 완료의 자동 병합과 완료 기록

const BRIEF: &str = "# 과제\n\n## 해야 할 일\n\n- [x] 코드를 고친다\n";

impl World {
    fn auto_merge(&self) {
        let path = self.lead().join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let text = format!("{text}\n[integration]\nauto_merge_on_accept = true\n");
        self.commit("lead", ".fullops/fullops.toml", &text);
        self.git("lead", &["push", "-q", "origin", "main"]);
    }

    /// 지시서까지 커밋한 과제의 완료 보고.
    fn briefed(&mut self, key: &str, brief: &str, files: &[(&str, usize)]) -> Sha {
        self.git("dev", &["checkout", "-q", "--detach", "main"]);
        let path = format!(".fullops/tasks/{key}/dev.r1.md");
        self.commit("dev", &path, &format!("{brief}\n과제 키 {key}\n"));
        self.on(key, files)
    }

    fn wait(&self) -> fullops_testkit::Run {
        let lead = [("ORCA_AGENT_SESSION_ID", "lead-session")];
        let args = ["wait", "--run", "run_1", "--take", "--no-wait"];
        self.sb.fullops(&self.lead(), &args, &lead, b"")
    }

    fn until(&self, what: &str, done: impl Fn(&State) -> bool) {
        let from = std::time::Instant::now();
        while !done(&self.state()) {
            assert!(from.elapsed().as_secs() < 90, "{what}을 기다리다 끝났다");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

/// 조건이 모두 맞는 보고는 받은 순서대로 한 작업에서 병합된다. 실패한 것은 빠지고, lead가 알고, 되풀이하지 않는다.
#[test]
fn simple_reports_merge_in_order_and_a_failure_reaches_the_lead() {
    let mut w = World::new();
    w.no_terminals();
    w.commit(
        "lead",
        "tools/check.py",
        "import os,sys\nsys.exit(os.path.exists('src/bad.py'))\n",
    );
    let lint = &python_check(None);
    w.commit("lead", ".fullops/config/lint.json", lint);
    w.auto_merge();
    let a = w.briefed("A-1", BRIEF, &[("src/a.py", 3)]);
    let bad = w.briefed("A-2", BRIEF, &[("src/bad.py", 3)]);
    let c = w.briefed("A-3", BRIEF, &[("src/c.py", 3)]);
    expect(
        &w.wait(),
        0,
        &["뒤에서 병합한다: A-1, A-2, A-3", "처리할 메시지가 없다"],
    );
    w.until("자동 병합", |s| {
        let left: Vec<_> = s.pending().collect();
        left.len() == 1 && !left[0].merging(fullops_store::now())
    });
    assert!(w.contains(a.as_str(), "origin/main") && w.contains(c.as_str(), "origin/main"));
    assert!(!w.contains(bad.as_str(), "origin/main"));
    let log = subjects(&w, "lead");
    let at = |key: &str| log.iter().position(|s| s.ends_with(key)).unwrap();
    assert!(at("병합 기록 A-3") < at("병합 기록 A-1"), "{log:?}");
    w.until("알림", |_| {
        let sent = w.sb.orca_calls().into_iter().map(|c| c.to_string());
        sent.filter(|c| c.contains("merge_ready"))
            .any(|c| c.contains("A-2: 검사 실패"))
    });
    // 다음 `wait`는 그 보고를 lead에게 주고 다시 병합하지 않는다
    expect(
        &w.wait(),
        0,
        &[
            "A-2: 자동 병합하지 않습니다(앞서 한 자동 병합이",
            "`fullops merge A-2`",
        ],
    );
    assert_eq!(w.archive().len(), 2);
}

/// 조건이 하나라도 빠지면 병합하지 않고 까닭과 함께 lead에게 준다.
#[test]
fn a_report_missing_any_condition_waits_for_the_lead() {
    let mut w = World::new();
    w.auto_review();
    // 켜지 않은 레포에서는 아무것도 하지 않는다. 리뷰가 필요한 것은 병합을 불러 보기 전에 리뷰로 보낸다
    w.briefed("L-1", BRIEF, &[("src/l.py", 500)]);
    expect(&w.wait(), 0, &["`fullops review snapshot L-1`"]);
    let small = w.briefed("S-1", BRIEF, &[("src/s.py", 3)]);
    expect(&w.wait(), 0, &["`fullops merge S-1`"]);
    assert_eq!(w.state().pending().count(), 2);
    w.edit(|s| s.completions.clear());

    w.auto_merge();
    let deploy = format!("{BRIEF}\n### 운영 배포 작업\n\n서버에 올린다\n");
    let publish = format!("{BRIEF}\n끝나면 `gh release create v1`을 부른다\n");
    w.briefed("N-1", &deploy, &[("src/n1.py", 3)]);
    w.briefed("N-2", &publish, &[("src/n2.py", 3)]);
    w.briefed("N-3", BRIEF, &[("scripts/deploy.py", 3)]);
    w.task("N-4", &[("src/n4.py", 3)]);
    w.briefed("N-5", BRIEF, &[("src/n5.py", 3)]);
    w.briefed("N-6", BRIEF, &[("src/n6.py", 3)]);
    w.briefed("N-7", BRIEF, &[("src/n7.py", 3)]);
    w.running("N-7");
    w.briefed("N-8", BRIEF, &[("src/n8.py", 500)]);
    let question = ["decision", "add", "--key", "N-5", "--question", "합칠까?"];
    expect(&w.cli(&question), 0, &[]);
    w.edit(|s| {
        let of = |d: &&mut Dispatch| d.key.as_str() == "N-6";
        let found = s.dispatches.iter_mut().find(of).unwrap();
        found.reported.as_mut().unwrap().lint_head = None;
    });
    let run = w.wait();
    expect(
        &run,
        0,
        &[
            "N-1: 자동 병합하지 않습니다(지시서에 운영 배포",
            "N-2: 자동 병합하지 않습니다(지시서에 승인이 필요한 명령",
            "N-3: 자동 병합하지 않습니다(배포·공개",
            "N-4: 자동 병합하지 않습니다(지시서를 찾지 못해",
            "N-5: 자동 병합하지 않습니다(답을 기다리는 결정",
            "N-6: 자동 병합하지 않습니다(그 SHA를 덮는 lint",
            "N-7: 자동 병합하지 않습니다(그 과제의 배정이",
            "N-8: 리뷰가 필요해 모아 두었습니다",
        ],
    );
    assert!(!run.stdout.contains("뒤에서 병합한다"), "{}", run.stdout);
    assert_eq!(w.state().pending().count(), 7);
    // 보류한 보고와 레포 전체 보류
    let hold = ["--reason", "r", "--owner", "lead", "--resume", "나중"];
    w.edit(|s| s.completions.clear());
    w.briefed("H-1", BRIEF, &[("src/h1.py", 3)]);
    expect(&w.cli(&[&["hold", "--all"][..], &hold].concat()), 0, &[]);
    w.briefed("H-2", BRIEF, &[("src/h2.py", 3)]);
    expect(&w.wait(), 0, &["병합 보류 중(r)"]);
    assert!(!w.contains(small.as_str(), "main"));
    assert_eq!(
        w.git("lead", &["log", "--oneline", "--grep", "병합 기록"]),
        ""
    );
}

/// `fullops merge`를 거치지 않은 병합도 완료 기록에 한 줄이 남는다. 적은 리뷰는 독립 리뷰를 대신하지 않는다.
#[test]
fn merges_outside_the_gate_leave_a_record() {
    let mut w = World::new();
    w.auto_review();
    // 날것 git으로 넣었다: 종료 hook이 남긴다
    let raw = w.task("R-1", &[("src/r.py", 3)]);
    w.git("lead", &["merge", "-q", "--no-edit", raw.as_str()]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.hook("lead", "SessionStart", json!({ "source": "startup" }));
    w.hook("lead", "Stop", json!({ "stop_hook_active": false }));
    assert_eq!(w.archive().len(), 1, "{:?}", w.state().completions);

    // squash로 넣은 PR: 보고한 SHA는 기본 브랜치에 없다
    let big = w.task("P-1", &[("src/p.py", 500)]);
    let note = [
        "review",
        "note",
        "P-1",
        "--by",
        "pr",
        "--text",
        "PR에서 리뷰했고 통과",
    ];
    expect(&w.cli(&note), 0, &["대신하지 않습니다"]);
    expect(&w.cli(&["merge", "P-1"]), 2, &["FullOps[M-04]"]);
    let land = |sha: &str, more: &[&str]| {
        w.cli(&[&["completion", "land", "P-1", "--sha", sha][..], more].concat())
    };
    expect(
        &land(big.as_str(), &[]),
        2,
        &["FullOps[HD-02]", "기본 브랜치"],
    );
    w.git("lead", &["merge", "-q", "--squash", big.as_str()]);
    w.git("lead", &["commit", "-q", "-m", "큰 변경 (#7)"]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let squash = w.git("lead", &["rev-parse", "HEAD"]);
    expect(&land(&squash, &[]), 2, &["P-1가 없어"]);
    expect(
        &land(&squash, &["--reason", "PR #7"]),
        0,
        &["한 줄을 남겼습니다"],
    );
    expect(
        &land(&squash, &["--reason", "PR #7"]),
        0,
        &["이미 적혀 있습니다"],
    );
    // 완료 보고가 없던 과제
    let none = [
        "completion",
        "land",
        "Q-1",
        "--sha",
        &squash,
        "--reason",
        "하위 에이전트가 했다",
    ];
    expect(&w.cli(&none), 0, &[]);
    let lines = w.archive();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        (
            &lines[1]["outside"],
            &lines[1]["sha"],
            &lines[1]["reviews"][0]["by"]
        ),
        (&json!(true), &json!(squash), &json!("pr"))
    );
    assert_eq!(w.state().pending().count(), 0);
}

/// M-02: 같은 과제의 보고가 여럿이면 어느 것도 스스로 고르지 않는다. 다른 커밋의 보고를 덮지 않고, 뒤에 온 실패 보고도 지나치지 않는다.
#[test]
fn several_reports_of_a_task_are_never_picked_silently() {
    let mut w = World::new();
    w.auto_merge();
    // 서로 담지 않는 두 커밋
    let one = w.briefed("A-1", BRIEF, &[("src/one.py", 3)]);
    let two = w.briefed("A-1", BRIEF, &[("src/two.py", 3)]);
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-02]", "여럿"]);
    expect(&w.wait(), 0, &["--completion"]);
    assert!(!w.contains(one.as_str(), "main") && !w.contains(two.as_str(), "main"));
    // 고른 것만 들어가고, 담기지 않은 앞의 보고는 남아 있다
    let last = w.state().completions.last().unwrap().id.to_string();
    expect(&w.cli(&["merge", "A-1", "--completion", &last]), 0, &[]);
    assert!(w.contains(two.as_str(), "main") && !w.contains(one.as_str(), "main"));
    let left: Vec<_> = w.state().pending().filter_map(|c| c.sha.clone()).collect();
    assert_eq!(left, [one]);

    // 성공 보고 뒤의 수정이 실패했다: 앞의 성공 보고를 자동으로 병합하지 않는다
    let good = w.briefed("F-1", BRIEF, &[("src/f.py", 3)]);
    w.report("F-1", &good);
    w.edit(|s| {
        let c = s.completions.last_mut().unwrap();
        c.outcome = WorkOutcome::Failed;
        c.received_at += 1;
    });
    expect(
        &w.wait(),
        0,
        &["F-1: 자동 병합하지 않습니다(가장 늦은 보고가 실패다)"],
    );
    assert!(!w.contains(good.as_str(), "main"));
}

// 미리 하는 검사: 병합은 검사한 커밋만 넣는다

impl World {
    /// 돈 횟수를 레포 밖에 적는 검사. `src/bad.py`가 있으면 실패하고, `src/slow.py`가 있으면 `hold`가 없어질 때까지 끝나지 않는다.
    fn counted(&self) -> (PathBuf, PathBuf) {
        let (log, hold) = (self.sb.path("lint-runs.txt"), self.sb.path("hold"));
        let script = format!(
            "import os,sys,time\nopen(r'{}','a').write('x')\nend=time.time()+60\nwhile os.path.exists('src/slow.py') and os.path.exists(r'{}') and time.time()<end: time.sleep(0.05)\nsys.exit(os.path.exists('src/bad.py'))\n",
            log.display(),
            hold.display()
        );
        self.commit("lead", "tools/check.py", &script);
        let lint = &python_check(None);
        self.commit("lead", ".fullops/config/lint.json", lint);
        self.git("lead", &["push", "-q", "origin", "main"]);
        (log, hold)
    }

    fn ahead(&self) -> Option<Value> {
        let path = self.repo().shared().join("ahead.json");
        fullops_store::read_json(&path).yes().flatten()
    }

    /// 과제들을 만들어 미리 검사한다.
    fn checked(&mut self, keys: &[&str]) -> Vec<Sha> {
        let shas = keys
            .iter()
            .map(|key| self.task(key, &[(&format!("src/{key}.py"), 3)]));
        let shas = shas.collect();
        expect(&self.cli(&["merge", "--ahead"]), 0, &[]);
        assert_eq!(self.ahead().unwrap()["passed"], json!(true));
        shas
    }

    fn records(&self, key: &str) -> usize {
        let title = format!("fullops: 병합 기록 {key}");
        subjects(self, "lead")
            .iter()
            .filter(|s| **s == title)
            .count()
    }

    /// 모두 원격까지 들어갔고 과제마다 기록이 하나씩 있으며 기본 워크트리가 깨끗하다.
    fn all_in(&self, keys: &[&str], shas: &[Sha]) {
        for (key, sha) in keys.iter().zip(shas) {
            assert!(self.contains(sha.as_str(), "origin/main"), "{key}");
            assert_eq!(self.records(key), 1, "{key}");
        }
        assert_eq!(self.state().pending().count(), 0);
        // `route.json`은 커밋하지 않는 기록이다
        let left = self.git("lead", &["status", "--porcelain"]);
        assert!(left.lines().all(|l| l.ends_with("/route.json")), "{left}");
        let tips = ["main", "origin/main"].map(|r| self.git("lead", &["rev-parse", r]));
        assert_eq!(tips[0], tips[1]);
    }
}

fn count(log: &std::path::Path) -> usize {
    std::fs::read_to_string(log).map_or(0, |t| t.len())
}

fn until(what: &str, done: impl Fn() -> bool) {
    let from = std::time::Instant::now();
    while !done() {
        assert!(from.elapsed().as_secs() < 60, "{what}을 기다리다 끝났다");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 검사해 둔 커밋이면 병합은 검사를 되풀이하지 않는다. 과제나 기준, 검사 환경이 하나라도 다르면 다시 검사한다.
#[test]
fn a_check_made_ahead_is_used_only_for_the_same_commit() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let shas = w.checked(&["A-1", "A-2", "A-3"]);
    let tip = w.ahead().unwrap()["tip"].as_str().unwrap().to_string();
    w.git("dev", &["checkout", "-q", "fullops/dev"]);
    expect(&w.cli(&["merge", "A-3", "A-1", "A-2"]), 0, &["병합"]);
    assert_eq!(count(&log), 1);
    w.all_in(&["A-1", "A-2", "A-3"], &shas);
    // 검사한 커밋 그대로이고 그 뒤로는 기록뿐이다
    assert!(w.contains(&tip, "main"));
    let since = w.git("lead", &["diff", "--name-only", &tip, "main"]);
    assert!(since.lines().all(|p| p.starts_with(".fullops/")), "{since}");
    assert_eq!(w.archive().len(), 3);
    assert_eq!(
        w.git("dev", &["rev-parse", "HEAD"]),
        w.git("lead", &["rev-parse", "main"])
    );

    // 과제 하나가 빠졌다
    let shas = w.checked(&["B-1", "B-2", "B-3"]);
    expect(&w.cli(&["merge", "B-1", "B-3"]), 0, &["병합"]);
    assert_eq!(count(&log), 3);
    assert!(!w.contains(shas[1].as_str(), "origin/main"));
    expect(&w.cli(&["merge", "B-2"]), 0, &[]);
    w.all_in(&["B-1", "B-2", "B-3"], &shas);

    // 기본 브랜치의 코드가 움직였다
    let shas = w.checked(&["C-1", "C-2"]);
    let from = count(&log);
    w.commit("lead", "src/moved.py", "print(1)\n");
    expect(&w.cli(&["merge", "C-1", "C-2"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    w.all_in(&["C-1", "C-2"], &shas);

    // 검사가 읽는 환경 파일이 바뀌었다
    let shas = w.checked(&["D-1", "D-2"]);
    let from = count(&log);
    let exclude = w.repo().common_dir.join("info/exclude");
    w.sb.write(&exclude, ".fullops/.env\n");
    w.sb.write(&w.lead().join(".fullops/.env"), "MODE=strict\n");
    expect(&w.cli(&["merge", "D-1", "D-2"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    for sha in &shas {
        assert!(w.contains(sha.as_str(), "origin/main"));
    }
}

/// 미리 한 검사가 실패하면 그 결과로 병합하지 않는다. 병합할 때 막힌 과제를 가려 빼고 나머지만 넣는다.
#[test]
fn a_failed_check_ahead_never_lands() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let shas = w.checked(&["A-1", "A-2"]);
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &[]);
    w.all_in(&["A-1", "A-2"], &shas);
    let good = w.task("B-1", &[("src/good.py", 3)]);
    let bad = w.task("B-2", &[("src/bad.py", 3)]);
    expect(&w.cli(&["merge", "--ahead"]), 0, &[]);
    assert_eq!(w.ahead().unwrap()["passed"], json!(false));
    let from = count(&log);
    expect(
        &w.cli(&["merge", "B-1", "B-2"]),
        2,
        &["B-2: 검사 실패(뺌) M-07"],
    );
    assert!(count(&log) > from);
    assert!(w.contains(good.as_str(), "origin/main") && !w.contains(bad.as_str(), "main"));
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
}

/// 검사가 도는 중에 부른 병합은 검사를 하나 더 띄우지 않고 그 결과를 쓴다. 다른 과제를 부르면 돌던 검사를 끝내고 제 것을 검사한다.
#[test]
fn a_merge_during_the_check_waits_for_it_or_stops_it() {
    let mut w = World::new();
    let (log, hold) = w.counted();
    std::fs::write(&hold, "").unwrap();
    let slow = w.task("A-1", &[("src/slow.py", 3)]);
    let other = w.task("A-2", &[("src/A-2.py", 3)]);
    let before = w.git("lead", &["rev-parse", "main"]);
    std::thread::scope(|s| {
        let ahead = s.spawn(|| w.cli(&["merge", "--ahead"]));
        until("검사 시작", || count(&log) == 1);
        let merge = s.spawn(|| w.cli(&["merge", "A-1", "A-2"]));
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(w.git("lead", &["rev-parse", "main"]), before);
        std::fs::remove_file(&hold).unwrap();
        expect(&ahead.join().unwrap(), 0, &[]);
        expect(&merge.join().unwrap(), 0, &["병합"]);
    });
    assert_eq!(count(&log), 1);
    w.all_in(&["A-1", "A-2"], &[slow, other]);

    w.git("lead", &["rm", "-q", "src/slow.py"]);
    w.git("lead", &["commit", "-q", "-m", "치움"]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    std::fs::write(&hold, "").unwrap();
    let slow = w.task("B-1", &[("src/slow.py", 5)]);
    let quick = w.task("B-2", &[("src/B-2.py", 3)]);
    let third = w.task("B-3", &[("src/B-3.py", 3)]);
    std::thread::scope(|s| {
        let ahead = s.spawn(|| w.cli(&["merge", "--ahead"]));
        until("검사 시작", || count(&log) == 2);
        expect(&w.cli(&["merge", "B-2", "B-3"]), 0, &["병합"]);
        expect(&ahead.join().unwrap(), 0, &[]);
    });
    assert!(hold.exists() && count(&log) == 3 && !w.contains(slow.as_str(), "main"));
    for sha in [&quick, &third] {
        assert!(w.contains(sha.as_str(), "origin/main"));
    }
    assert_ne!(w.ahead().map(|a| a["passed"].clone()), Some(json!(true)));
}

/// 원격이 먼저 나아가 push가 거절되면 기본 브랜치를 되돌리고, 원격의 변경까지 합쳐 다시 검사한 것만 넣는다.
#[test]
fn a_remote_that_moved_undoes_the_landing_and_checks_again() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let origin = w.sb.root.join("origin.git");
    let origin = origin.to_string_lossy();
    w.sb.git_ok(&w.sb.root, &["clone", "-q", &origin, "other"]);
    let shas = w.checked(&["A-1", "A-2"]);
    let theirs = w.commit("other", "src/other.py", "print(2)\n");
    w.git("other", &["push", "-q", "origin", "main"]);
    let online = [("FULLOPS_OFFLINE", "0")];
    let run =
        w.sb.fullops(&w.lead(), &["merge", "A-1", "A-2"], &online, b"");
    expect(&run, 0, &["기본 브랜치를 되돌렸습니다", "병합"]);
    assert_eq!(count(&log), 2);
    assert!(w.contains(theirs.as_str(), "origin/main"));
    w.all_in(&["A-1", "A-2"], &shas);
}

/// 기본 브랜치를 옮긴 뒤 push하다 죽어도, 다시 실행하면 검사나 기록을 되풀이하지 않고 push부터 이어 간다.
#[test]
fn a_landing_cut_off_before_the_push_is_resumed() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let shas = w.checked(&["A-1", "A-2"]);
    // 원격이 답하지 않는다. 풀리면 거절해, 남은 `git push`가 뒤늦게 넣지 못한다
    let (stuck, hook) = (
        w.sb.path("stuck"),
        w.sb.path("origin.git/hooks/pre-receive"),
    );
    std::fs::write(&stuck, "").unwrap();
    let wait = path_slash(&stuck);
    write_hook(
        &hook,
        &format!("#!/bin/sh\nwhile [ -e '{wait}' ]; do sleep 0.1; done\nexit 1\n"),
    );
    let before = w.git("lead", &["rev-parse", "main"]);
    let mut merge = w.sb.command(fullops_testkit::bin("fullops"), &w.lead());
    merge.args(["merge", "A-1", "A-2"]);
    merge
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut merge = merge.spawn().unwrap();
    until("옮김", || w.git("lead", &["rev-parse", "main"]) != before);
    merge.kill().unwrap();
    merge.wait().unwrap();
    std::fs::remove_file(&stuck).unwrap();
    assert!(!w.contains(shas[0].as_str(), "origin/main") && w.state().pending().count() == 2);
    std::thread::sleep(std::time::Duration::from_millis(500));
    std::fs::remove_file(&hook).unwrap();
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &[]);
    assert_eq!(count(&log), 1);
    w.all_in(&["A-1", "A-2"], &shas);
}

/// 커밋 후크를 쓰는 레포에서는 기록 커밋을 `git commit`으로 만들어 후크가 돈다. 미리 한 검사는 그대로 쓴다.
#[test]
fn commit_hooks_still_run_when_the_check_was_made_ahead() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let shas = w.checked(&["A-1", "A-2"]);
    let (seen, folder) = (w.sb.path("hooked.txt"), w.repo().common_dir.join("hooks"));
    let path = path_slash(&seen);
    let hook = format!("#!/bin/sh\nprintf x >> '{path}'\n");
    write_hook(&folder.join("pre-commit"), &hook);
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &["병합"]);
    assert_eq!((count(&log), count(&seen)), (1, 2));
    w.all_in(&["A-1", "A-2"], &shas);
}

/// git 후크를 둔다. Unix의 git은 실행 권한이 없는 후크를 부르지 않는다.
fn write_hook(path: &std::path::Path, text: &str) {
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn path_slash(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// 리뷰가 필요한 묶음은 미리 검사가 통과해도 리뷰 전에는 들어가지 않는다. 검사와 리뷰는 같은 커밋을 보고, 통과하면 바로 들어간다.
#[test]
fn a_check_ahead_does_not_stand_in_for_the_review() {
    let mut w = World::new();
    let (log, _) = w.counted();
    w.auto_review();
    w.running("B-1");
    let a = w.task("A-1", &[("src/a.py", 400)]);
    expect(&w.sb.cli(&w.dev(), &["lint"]), 0, &[]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    w.finish("B-1");
    let b = w.task("B-1", &[("src/b.py", 450)]);
    expect(&w.sb.cli(&w.dev(), &["lint"]), 0, &[]);
    let from = count(&log);
    w.no_terminals();
    // lead가 있는 세션에서는 묶음을 열 때 검사가 뒤에서 시작한다
    let lead = [("ORCA_AGENT_SESSION_ID", "lead-session")];
    w.sb.fullops(&w.lead(), &["merge", "B-1"], &lead, b"");
    let head = w.batch("REVIEW-BATCH-1")["head"].clone();
    until("미리 검사", || {
        w.ahead()
            .is_some_and(|a| a["passed"] == json!(true) && a["tip"] == head)
    });
    assert_eq!(count(&log), from + 1);
    let before = w.git("lead", &["rev-parse", "main"]);
    w.cli(&["merge", "A-1", "B-1"]);
    assert_eq!(w.git("lead", &["rev-parse", "main"]), before);

    w.review_batch("REVIEW-BATCH-1", &[]);
    expect(&w.cli(&["merge", "A-1", "B-1"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    w.all_in(&["A-1", "B-1"], &[a, b]);
    let files = w.git("lead", &["ls-files"]);
    assert!(
        files
            .lines()
            .any(|f| f.contains("REVIEW-BATCH-1") && f.ends_with("verdict.json")),
        "{files}"
    );
}

// 통합 워크트리에서는 돌지 않는 검사, 검사하는 동안의 변경, 끝까지 가지 못한 작업

const LEAD: [(&str, &str); 1] = [("ORCA_AGENT_SESSION_ID", "lead-session")];

impl World {
    /// 기본 워크트리에만 있는 의존성(`deps/`)이 있어야 도는 검사. 돈 횟수를 적고 `hold`가 없어질 때까지 기다린다.
    /// `src/one.py`와 `src/two.py`가 함께 있으면 실패하고, `scribble`이 있으면 그 전에 `src/one.py`를 고친다.
    fn needs_deps(&self) -> (PathBuf, PathBuf) {
        let (log, hold) = (self.sb.path("lint-runs.txt"), self.sb.path("hold"));
        let script = format!(
            "import os,sys,time\nif not os.path.exists('deps'): sys.exit(1)\nopen(r'{}','a').write('x')\nend=time.time()+60\nwhile os.path.exists(r'{}') and time.time()<end: time.sleep(0.05)\nboth=os.path.exists('src/one.py') and os.path.exists('src/two.py')\nif both and os.path.exists(r'{}'): open('src/one.py','a').write('#\\n')\nsys.exit(both)\n",
            log.display(),
            hold.display(),
            self.sb.path("scribble").display()
        );
        self.commit("lead", "tools/check.py", &script);
        let lint = &python_check(Some("src/**"));
        self.commit("lead", ".fullops/config/lint.json", lint);
        self.git("lead", &["push", "-q", "origin", "main"]);
        self.sb
            .write(&self.repo().common_dir.join("info/exclude"), "deps/\n");
        self.sb.write(&self.lead().join("deps/ok"), "");
        (log, hold)
    }

    fn tip(&self) -> String {
        self.git("lead", &["rev-parse", "main"])
    }

    fn online(&self, key: &Sha) -> bool {
        self.contains(key.as_str(), "origin/main")
    }

    /// lead 세션에서 부른다: 검사가 오래 도는 병합은 뒤로 간다.
    fn as_lead(&self, args: &[&str]) -> fullops_testkit::Run {
        self.sb.fullops(&self.lead(), args, &LEAD, b"")
    }

    /// 과제 하나를 미리 검사해 둔다. 보고한 뒤 기본 브랜치의 코드가 움직여야 하나만 있어도 검사할 것이 있다.
    fn one_checked(&mut self, key: &str) -> Sha {
        let sha = self.task(key, &[(&format!("src/{key}.py"), 3)]);
        self.commit("lead", "src/base.py", "print(1)\n");
        self.git("lead", &["push", "-q", "origin", "main"]);
        expect(&self.cli(&["merge", "--ahead"]), 0, &[]);
        assert_eq!(self.ahead().unwrap()["passed"], json!(true));
        sha
    }

    /// 그 과제의 결정을 연다.
    fn ask(&self, key: &str) {
        let ask = ["decision", "add", "--key", key, "--question", "넣을까요?"];
        expect(&self.cli(&ask), 0, &[]);
    }

    fn told(&self, word: &str) -> usize {
        let calls = self.sb.orca_calls().into_iter().map(|c| c.to_string());
        calls
            .filter(|c| c.contains("merge_ready") && c.contains(word))
            .count()
    }
}

/// 기본 워크트리에서 검사하다 끊겨도 기본 브랜치는 검사 전 그대로다. 다시 부르면 다시 검사하고, 함께 넣으면 깨지는 것은 들어가지 않는다.
#[test]
fn a_check_cut_off_in_the_base_worktree_lands_nothing_unchecked() {
    let mut w = World::new();
    let (log, hold) = w.needs_deps();
    let one = w.task("A-1", &[("src/one.py", 3)]);
    let two = w.task("A-2", &[("src/two.py", 3)]);
    std::fs::write(&hold, "").unwrap();
    let before = w.tip();
    let mut merge = w.sb.command(fullops_testkit::bin("fullops"), &w.lead());
    merge.args(["merge", "A-1", "A-2"]);
    merge
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut merge = merge.spawn().unwrap();
    until("검사 시작", || count(&log) == 1);
    let during = w.tip();
    merge.kill().unwrap();
    merge.wait().unwrap();
    std::fs::remove_file(&hold).unwrap();
    assert_eq!(during, before, "검사하는 동안 기본 브랜치가 움직였다");
    // 남은 하위 검사가 끝나기를 기다린다
    std::thread::sleep(std::time::Duration::from_secs(2));
    // 끊긴 채로도 lead의 자리는 그대로다
    expect(&w.cli(&["status"]), 0, &["lead"]);
    let run = w.cli(&["merge", "A-1", "A-2"]);
    expect(&run, 2, &["A-2: 검사 실패(뺌) M-07"]);
    assert!(count(&log) > 1);
    assert!(w.online(&one) && !w.online(&two));
    assert_eq!(w.git("lead", &["branch", "--show-current"]), "main");
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
}

/// 검사가 추적 파일을 고쳐 기본 브랜치로 돌아오지 못하면 멈춰 알린다. 치운 뒤 다시 불러도 실패한 것은 들어가지 않는다.
#[test]
fn a_check_that_edits_files_stops_and_lands_nothing() {
    let mut w = World::new();
    w.needs_deps();
    let scribble = w.sb.path("scribble");
    std::fs::write(&scribble, "").unwrap();
    let one = w.task("A-1", &[("src/one.py", 3)]);
    let two = w.task("A-2", &[("src/two.py", 3)]);
    let before = w.tip();
    expect(&w.cli(&["merge", "A-1", "A-2"]), 4, &["src/one.py"]);
    assert_eq!(w.tip(), before);
    // 고친 파일은 그대로 두었다. 치우기 전에는 다시 불러도 손대지 않는다
    let edited = || {
        std::fs::read_to_string(w.lead().join("src/one.py"))
            .unwrap()
            .contains('#')
    };
    assert!(edited());
    expect(&w.cli(&["merge", "A-1", "A-2"]), 4, &["src/one.py"]);
    assert!(edited() && w.tip() == before);
    w.git("lead", &["checkout", "-q", "--", "src/one.py"]);
    std::fs::remove_file(&scribble).unwrap();
    expect(&w.cli(&["merge", "A-1", "A-2"]), 2, &["A-2: 검사 실패"]);
    assert!(w.online(&one) && !w.online(&two));
}

/// 검사하는 동안 기본 워크트리에서 한 커밋과 쓰던 파일은 건드리지 않는다. 멈춰 알리고, 옮긴 뒤 다시 부르면 함께 검사해 넣는다.
#[test]
fn work_done_during_the_check_is_kept_and_told() {
    let mut w = World::new();
    let (log, hold) = w.needs_deps();
    let shas = [
        w.task("A-1", &[("src/a.py", 3)]),
        w.task("A-2", &[("src/b.py", 3)]),
    ];
    let before = w.tip();
    let during = |act: &dyn Fn()| {
        std::fs::write(&hold, "").unwrap();
        let from = count(&log);
        std::thread::scope(|s| {
            let merge = s.spawn(|| w.cli(&["merge", "A-1", "A-2"]));
            until("검사 시작", || count(&log) == from + 1);
            act();
            std::fs::remove_file(&hold).unwrap();
            merge.join().unwrap()
        })
    };
    let run = during(&|| {
        w.commit("lead", "notes.md", "회의 기록\n");
    });
    let mine = w.git("lead", &["rev-parse", "HEAD"]);
    expect(&run, 4, &["커밋", &mine[..7]]);
    assert_eq!(w.tip(), before);
    assert!(w.lead().join("notes.md").exists());
    // 옮기기 전에는 다시 불러도 그대로 둔다
    expect(&w.cli(&["merge", "A-1", "A-2"]), 4, &[&mine[..7]]);
    assert_eq!(w.git("lead", &["rev-parse", "HEAD"]), mine);
    w.git("lead", &["switch", "-q", "main"]);
    w.git("lead", &["cherry-pick", &mine]);
    // 커밋하지 않은 새 파일은 병합을 막지도, 지워지지도 않는다
    let run = during(&|| w.sb.write(&w.lead().join("draft.txt"), "쓰던 글\n"));
    expect(&run, 0, &["병합"]);
    let draft = std::fs::read_to_string(w.lead().join("draft.txt"));
    assert_eq!(draft.unwrap(), "쓰던 글\n");
    assert!(w.online(&shas[0]) && w.online(&shas[1]));
    assert!(
        w.git("lead", &["ls-tree", "--name-only", "origin/main"])
            .contains("notes.md")
    );
}

/// 검사 명령이 하나도 돌지 않은 통과는 통합 워크트리를 쓸 수 있다는 증거가 아니다. 그 뒤의 코드 과제를 탓하지 않는다.
#[test]
fn a_pass_without_a_check_does_not_prove_the_integration_worktree() {
    let mut w = World::new();
    let (log, _) = w.needs_deps();
    let docs = ["D-1", "D-2"].map(|k| w.task(k, &[(&format!("docs/{k}.md"), 3)]));
    expect(&w.cli(&["merge", "D-1", "D-2"]), 0, &["병합"]);
    assert_eq!(count(&log), 0);
    // 미리 하는 검사도 과제를 탓하지 않는다
    let code = ["A-1", "A-2"].map(|k| w.task(k, &[(&format!("src/{k}.py"), 3)]));
    expect(&w.cli(&["merge", "--ahead"]), 0, &[]);
    assert_ne!(w.ahead().map(|a| a["passed"].clone()), Some(json!(false)));
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &["병합"]);
    assert!(docs.iter().chain(&code).all(|sha| w.online(sha)));
    // 돌지 않는 곳인 것을 알았으니 다음부터는 바로 기본 워크트리에서 한 번만 검사한다
    let from = count(&log);
    let more = ["B-1", "B-2"].map(|k| w.task(k, &[(&format!("src/{k}.py"), 3)]));
    expect(&w.cli(&["merge", "B-1", "B-2"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    assert!(more.iter().all(|sha| w.online(sha)));
}

/// 의존성 잠금 파일이 바뀌면 통합 워크트리를 다시 준비한다.
#[test]
fn a_changed_lock_file_sets_up_the_integration_worktree_again() {
    let mut w = World::new();
    w.counted();
    let log = w.sb.path("setup-runs.txt");
    let script = format!("open(r'{}','a').write('x')\n", log.display());
    w.commit("lead", "tools/setup.py", &script);
    let path = w.lead().join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = format!("{text}\n[integration]\nsetup = [\"{PYTHON}\", \"tools/setup.py\"]\n");
    w.commit("lead", ".fullops/fullops.toml", &text);
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.checked(&["A-1", "A-2"]);
    assert_eq!(count(&log), 1);
    w.task("B-1", &[("src/b.py", 3), ("bun.lock", 2)]);
    expect(&w.cli(&["merge", "--ahead"]), 0, &[]);
    assert_eq!(count(&log), 2);
}

/// 뒤에서 검사하는 동안 건 보류와 새로 연 결정은 듣는다. 그 과제만 빼고 나머지는 다시 검사해 넣는다.
#[test]
fn a_hold_during_the_check_keeps_the_task_out() {
    let mut w = World::new();
    w.no_terminals();
    let (log, hold) = w.counted();
    let slow = w.task("A-1", &[("src/slow.py", 3)]);
    let asked = w.task("A-2", &[("src/A-2.py", 3)]);
    let free = w.task("A-3", &[("src/A-3.py", 3)]);
    std::fs::write(&hold, "").unwrap();
    expect(&w.as_lead(&["merge", "A-1", "A-2", "A-3"]), 0, &["merge_"]);
    until("검사 시작", || count(&log) == 1);
    let why = [
        "--reason",
        "다시 본다",
        "--owner",
        "lead",
        "--resume",
        "내일",
    ];
    let run = w.cli(&[&["hold", "A-1"][..], &why].concat());
    expect(&run, 0, &["뒤에서 도는 병합"]);
    let ask = ["decision", "add", "--key", "A-2", "--question", "넣을까요?"];
    expect(&w.cli(&ask), 0, &[]);
    std::fs::remove_file(&hold).unwrap();
    until("병합", || w.online(&free));
    until("알림", || w.told("A-1") == 1);
    assert!(!w.contains(slow.as_str(), "main") && !w.contains(asked.as_str(), "main"));
    let state = w.state();
    assert!(state.completions.iter().any(|c| c.hold.is_some()));
    assert_eq!(state.pending().count(), 1);
}

/// 병합을 부르기 전에 열린 결정은 새로 연 것으로 보지 않고, 부른 뒤에 연 것은 듣는다. 초 단위인 시각이 같거나 어긋나도 그렇다.
#[test]
fn only_a_decision_opened_after_the_merge_began_stops_it() {
    let mut w = World::new();
    w.no_terminals();
    let (log, hold) = w.counted();
    let known = w.task("A-1", &[("src/slow.py", 3)]);
    let stopped = w.task("A-2", &[("src/A-2.py", 3)]);
    let ask = |key: &str, at: i64| {
        w.ask(key);
        w.edit(|s| s.decisions.last_mut().unwrap().asked_at = at);
    };
    let later = fullops_store::now() + 3600;
    ask("A-1", later);
    std::fs::write(&hold, "").unwrap();
    expect(&w.as_lead(&["merge", "A-1", "A-2"]), 0, &["merge_"]);
    until("검사 시작", || count(&log) == 1);
    ask("A-2", 1);
    std::fs::remove_file(&hold).unwrap();
    until("병합", || w.online(&known));
    until("알림", || w.told("A-1") == 1);
    assert!(!w.contains(stopped.as_str(), "main"));

    // 전체 보류도 같다: 부른 뒤에 바뀐 것은 듣는다
    let gate = |reason: &str| {
        let gate = json!({ "reason": reason, "owner": "lead", "resume": "내일", "at": later });
        w.edit(|s| s.merge_gate = Some(serde_json::from_value(gate).unwrap()));
    };
    gate("앞의 보류");
    std::fs::write(&hold, "").unwrap();
    let from = count(&log);
    let behind = ["merge", "A-2", "--background"];
    expect(&w.as_lead(&behind), 0, &["merge_"]);
    until("검사 시작", || count(&log) == from + 1);
    gate("새 보류");
    std::fs::remove_file(&hold).unwrap();
    until("알림", || w.told("병합 보류가 걸려") == 1);
    assert!(!w.contains(stopped.as_str(), "main"));

    // 하나만 앞에서 병합할 때도 이미 있던 결정과 전체 보류는 막지 않는다
    w.edit(|s| s.decisions.last_mut().unwrap().asked_at = later);
    expect(&w.cli(&["merge", "A-2"]), 0, &["병합"]);
    assert!(w.online(&stopped));
}

/// 과제 하나를 미리 한 검사로 바로 넣으려고 앞의 병합을 기다리는 동안 연 결정도 듣는다.
#[test]
fn a_decision_opened_while_one_task_waits_to_land_stops_it() {
    let mut w = World::new();
    w.counted();
    let sha = w.one_checked("A-1");
    let shared = w.repo().shared();
    let queue = shared.join("merge.lock");
    assert!(!queue.exists());
    let landing = fullops_store::lock::acquire(&shared.join("landing.lock"), CLI_WAIT).unwrap();
    std::thread::scope(|s| {
        let merge = s.spawn(|| w.cli(&["merge", "A-1"]));
        until("병합 시작", || queue.exists());
        w.ask("A-1");
        drop(landing);
        expect(&merge.join().unwrap(), 2, &["FullOps[M-02]", "D001"]);
    });
    assert!(!w.contains(sha.as_str(), "main"));
    expect(&w.cli(&["merge", "A-1"]), 0, &["병합"]);
    assert!(w.online(&sha));
}

/// push가 거절돼 되돌리고 다시 검사하는 길에서도, 부른 뒤에 연 결정을 듣는다.
#[test]
fn a_decision_opened_during_a_rejected_push_stops_the_retry() {
    let mut w = World::new();
    w.counted();
    let sha = w.one_checked("A-1");
    // 처음 push만 붙잡았다가 거절한다
    let stuck = w.sb.path("stuck");
    std::fs::write(&stuck, "").unwrap();
    let wait = path_slash(&stuck);
    write_hook(
        &w.sb.path("origin.git/hooks/pre-receive"),
        &format!(
            "#!/bin/sh\n[ -e '{wait}' ] || exit 0\nwhile [ -e '{wait}' ]; do sleep 0.1; done\nexit 1\n"
        ),
    );
    let before = w.tip();
    std::thread::scope(|s| {
        let merge = s.spawn(|| w.cli(&["merge", "A-1"]));
        until("옮김", || w.tip() != before);
        // 후크가 `stuck`을 본 뒤에 푼다
        std::thread::sleep(std::time::Duration::from_secs(2));
        w.ask("A-1");
        std::fs::remove_file(&stuck).unwrap();
        let said = ["기본 브랜치를 되돌렸습니다", "FullOps[M-02]", "D001"];
        expect(&merge.join().unwrap(), 2, &said);
    });
    assert_eq!(w.tip(), before);
    expect(&w.cli(&["merge", "A-1"]), 0, &["병합"]);
    assert!(w.online(&sha));
}

/// 뒤에서 병합하는 동안 레포 전체를 보류하면 하나도 들어가지 않는다.
#[test]
fn holding_everything_during_the_check_lands_nothing() {
    let mut w = World::new();
    w.no_terminals();
    let (log, hold) = w.counted();
    w.auto_merge();
    w.briefed("A-1", BRIEF, &[("src/slow.py", 3)]);
    w.briefed("A-2", BRIEF, &[("src/A-2.py", 3)]);
    std::fs::write(&hold, "").unwrap();
    let before = w.tip();
    expect(&w.wait(), 0, &["뒤에서 병합한다"]);
    until("검사 시작", || count(&log) == 1);
    let why = ["--reason", "릴리스", "--owner", "lead", "--resume", "내일"];
    let run = w.cli(&[&["hold", "--all"][..], &why].concat());
    expect(&run, 0, &["뒤에서 도는 병합"]);
    std::fs::remove_file(&hold).unwrap();
    until("알림", || w.told("보류") == 1);
    assert_eq!((w.tip(), w.state().pending().count()), (before, 0));
}

/// 뒤에서 도는 병합이 죽으면 다음에 도는 명령이나 종료 hook이 알아보고 lead에게 한 번 알린다. 과제는 다시 넣을 수 있다.
#[test]
fn a_dead_merge_job_is_told_once_and_can_run_again() {
    let mut w = World::new();
    w.no_terminals();
    let sha = w.task("A-1", &[("src/a.py", 3)]);
    // 도는 작업의 기록과 그 작업이 잡은 잠금
    let folder = w.repo().shared().join("merges");
    let job = |id: &str| {
        let now = fullops_store::now();
        fullops_store::write_json(
            &folder.join(format!("{id}.json")),
            &json!({ "id": id, "keys": ["A-1"], "started_at": now, "finished_at": null, "notify": "orca_session_id:lead-session", "plain": true }),
        )
        .unwrap();
        w.edit(|s| {
            for c in &mut s.completions {
                c.extra.insert("merging".into(), json!(now));
            }
        });
        let lock = folder.join(format!("{id}.lock"));
        fullops_store::lock::acquire(&lock, CLI_WAIT).unwrap()
    };
    let alive = job("merge_1");
    expect(&w.cli(&["merge", "--status"]), 0, &["진행 중(남은 1건)"]);
    expect(
        &w.as_lead(&["merge", "A-1", "--background"]),
        1,
        &["이미 진행 중"],
    );
    assert_eq!(w.told("A-1"), 0);
    drop(alive);
    expect(&w.cli(&["status"]), 0, &["merge_1", "A-1"]);
    assert_eq!(w.told("A-1"), 1);
    let run = w.cli(&["merge", "--status"]);
    expect(&run, 0, &["끊겼다"]);
    assert!(!run.stdout.contains("진행 중"), "{}", run.stdout);
    assert_eq!(w.told("A-1"), 1);

    // 아무 명령도 없이 lead가 턴을 끝낼 때
    drop(job("merge_2"));
    w.hook("lead", "SessionStart", json!({ "source": "startup" }));
    let stop = w.hook("lead", "Stop", json!({ "stop_hook_active": false }));
    assert!(stop.to_string().contains("A-1"), "{stop}");
    assert_eq!(w.told("A-1"), 2);

    // 부를 때 있던 것을 적지 않은 옛 작업 기록이면 열린 결정을 모두 듣는다
    drop(job("merge_3"));
    w.ask("A-1");
    let old = ["merge", "A-1", "--job", "merge_3"];
    expect(&w.cli(&old), 2, &["M-02", "D001"]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.online(&sha));
}

/// 원격과 합친 커밋은 검사하기 전에 기본 브랜치에 남지 않는다. 막힌 과제만 있으면 기본 브랜치는 그대로다.
#[test]
fn a_join_with_the_remote_is_not_left_unchecked() {
    let mut w = World::new();
    let (log, hold) = w.counted();
    let origin = w.sb.root.join("origin.git");
    let origin = origin.to_string_lossy();
    w.sb.git_ok(&w.sb.root, &["clone", "-q", &origin, "other"]);
    let slow = w.task("A-1", &[("src/slow.py", 3)]);
    let bad = w.task("A-2", &[("src/bad.py", 3)]);
    // 로컬에 push하지 않은 커밋이 있고 원격이 먼저 나아갔다
    w.commit("lead", "src/local.py", "print(1)\n");
    let theirs = w.commit("other", "src/other.py", "print(2)\n");
    w.git("other", &["push", "-q", "origin", "main"]);
    let before = w.tip();
    let online = [("FULLOPS_OFFLINE", "0")];
    std::fs::write(&hold, "").unwrap();
    let args = ["merge", "A-1", "A-2"];
    std::thread::scope(|s| {
        let merge = s.spawn(|| w.sb.fullops(&w.lead(), &args, &online, b""));
        until("검사 시작", || count(&log) == 1);
        let during = w.tip();
        let why = ["--reason", "다시", "--owner", "lead", "--resume", "내일"];
        let held = w.cli(&[&["hold", "A-1"][..], &why].concat());
        std::fs::remove_file(&hold).unwrap();
        let run = merge.join().unwrap();
        assert_eq!(during, before, "검사하기 전에 기본 브랜치가 움직였다");
        expect(&held, 0, &[]);
        expect(&run, 2, &["A-2: 검사 실패"]);
    });
    assert_eq!(w.tip(), before);
    w.cli(&["resume", "A-1"]);
    let run = w.sb.fullops(&w.lead(), &args, &online, b"");
    expect(&run, 2, &["A-1: 병합", "A-2: 검사 실패"]);
    assert!(w.online(&slow) && w.online(&theirs) && !w.online(&bad));
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
}

/// 기록 없이 기본 브랜치에 들어와 있고 원격에 없는 과제는, 언제 검사했는지 모르면 원격에 없는 커밋을 모두 다시 검사한 뒤에만 push한다.
#[test]
fn unpushed_work_of_unknown_origin_is_checked_before_the_push() {
    let mut w = World::new();
    let (log, _) = w.counted();
    let one = w.task("A-1", &[("src/a.py", 3)]);
    let two = w.task("A-2", &[("src/bad.py", 3)]);
    for sha in [&one, &two] {
        w.git("lead", &["merge", "-q", "--no-edit", sha.as_str()]);
    }
    let mine = w.commit("lead", "notes.md", "회의 기록\n");
    let run = w.cli(&["merge", "A-1", "A-2"]);
    expect(&run, 2, &["A-1: 검사 실패(뺌) M-07", "그대로 두었습니다"]);
    assert!(count(&log) > 0 && !w.online(&one) && !w.online(&two));
    // 남의 커밋은 그대로 있다
    assert_eq!(w.tip(), mine.to_string());
    w.git("lead", &["rm", "-q", "src/bad.py"]);
    w.git("lead", &["commit", "-q", "-m", "고침"]);
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &["병합"]);
    assert!(w.online(&one) && w.online(&mine));
}

/// 병합을 손으로 적을 때는 바로 그 과제의 커밋이어야 한다. 비슷한 키, 담기지 않은 보고, 여러 보고는 스스로 정하지 않는다.
#[test]
fn landing_by_hand_closes_only_the_named_report() {
    let mut w = World::new();
    let one = w.briefed("A-1", BRIEF, &[("src/one.py", 3)]);
    let base = w.tip();
    let on_main = |text: &str| {
        w.git("lead", &["commit", "-q", "--allow-empty", "-m", text]);
        w.git("lead", &["push", "-q", "origin", "main"]);
        w.tip()
    };
    let land = |sha: &str, more: &[&str]| {
        w.cli(&[&["completion", "land", "A-1", "--sha", sha][..], more].concat())
    };
    let other = on_main("A-10 끝");
    expect(&land(&other, &[]), 2, &["FullOps[HD-02]", "A-1"]);
    // 키는 맞지만 보고한 커밋이 담겨 있지 않다
    let squash = on_main("A-1 끝");
    expect(
        &land(&squash, &[]),
        2,
        &["FullOps[HD-02]", &one.as_str()[..7]],
    );
    // lead만 적는다
    let why = ["--reason", "PR #7"];
    let args = [&["completion", "land", "A-1", "--sha", &squash][..], &why].concat();
    w.git("dev", &["checkout", "-q", "-B", "fullops/dev", &base]);
    expect(&w.sb.cli(&w.dev(), &args), 2, &["FullOps[HD-02]", "lead"]);
    assert_eq!(w.state().pending().count(), 1);

    let two = w.briefed("A-1", BRIEF, &[("src/two.py", 3)]);
    let last = w.state().completions.last().unwrap().id.to_string();
    expect(&w.cli(&args), 2, &["--completion", &last]);
    let run = w.cli(&[&args[..], &["--completion", &last]].concat());
    expect(&run, 0, &[]);
    let state = w.state();
    let left: Vec<_> = state.pending().filter_map(|c| c.sha.clone()).collect();
    assert_eq!(left, [one.clone()]);
    let first = state.completions[0].id.to_string();
    let run = w.cli(&[&args[..], &["--completion", &first]].concat());
    expect(&run, 0, &["한 줄을 남겼습니다"]);
    // 보고한 커밋도 기록에 남는다
    let lines = w.archive();
    assert_eq!((lines.len(), &lines[0]["sha"]), (1, &json!(squash)));
    let was = lines[0]["reported"].to_string();
    assert!(
        was.contains(one.as_str()) && was.contains(two.as_str()),
        "{was}"
    );
}

/// 묶음 리뷰도 그 안의 과제를 구현한 세션에는 배정하지 않는다(D-06). 표시하기 전에 끊긴 묶음은 기다리지 않는다.
#[test]
fn a_batch_review_never_goes_to_an_implementer() {
    let mut w = World::new();
    w.auto_review();
    w.running("B-1");
    w.task("A-1", &[("src/a.py", 400)]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    w.finish("B-1");
    w.task("B-1", &[("src/b.py", 450)]);
    expect(&w.cli(&["merge", "B-1"]), 0, &["REVIEW-BATCH-1"]);
    let head = w.batch("REVIEW-BATCH-1")["head"].clone();
    let send = |terminal: &str| {
        let mut args = vec!["dispatch", "REVIEW-BATCH-1", "--purpose", "review"];
        args.extend(["--sha", head.as_str().unwrap(), "--terminal", terminal]);
        w.cli(&args).stderr
    };
    let state = w.state();
    for d in state.dispatches.iter().filter(|d| d.reported.is_some()) {
        let told = send(d.terminal.as_deref().unwrap());
        assert!(told.contains("구현한 세션과 다른 세션"), "{told}");
    }
    assert!(!send("term_other").contains("구현한 세션과 다른 세션"));

    // 묶음을 다 열지 못하고 끊겼다
    w.edit(|s| {
        for c in &mut s.completions {
            if let Some(batch) = c.hold.as_mut().and_then(|h| h.extra.get_mut("batch")) {
                batch.as_object_mut().unwrap().remove("key");
            }
        }
    });
    expect(&w.cli(&["merge", "A-1", "--alone"]), 2, &["FullOps[M-04]"]);
}

/// lead가 기본 워크트리 밖에서 일해도, 병합 기록에 담긴 리뷰 기록의 사본을 치우면 추적되던 파일은 제자리로 돌아온다.
#[test]
fn moved_review_records_leave_the_lead_checkout_clean() {
    let mut w = World::under_coordinator();
    let shas = ["A-1", "A-2"].map(|k| w.task(k, &[(&format!("src/{k}.py"), 3)]));
    let old = ".fullops/tasks/A-1/reviews/old/note.md";
    w.commit("coor", old, "앞선 리뷰\n");
    w.git("lead", &["merge", "-q", "--no-edit", "fullops/coor"]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    // 추적되는 기록을 고쳤고 새 기록이 더해졌다
    w.sb.write(&w.lead().join(old), "앞선 리뷰, 덧붙임\n");
    let new = w.lead().join(".fullops/tasks/A-1/reviews/new/note.md");
    w.sb.write(&new, "새 리뷰\n");
    w.no_terminals();
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &["병합"]);
    assert!(shas.iter().all(|sha| w.online(sha)));
    let left = w.git("coor", &["status", "--porcelain"]);
    assert!(!left.contains("reviews"), "{left}");
    let text = std::fs::read_to_string(w.lead().join(old)).unwrap();
    assert!(text.contains("덧붙임"));
}

/// 승인 정책을 읽지 못하면 스스로 병합하지 않고 lead에게 준다.
#[test]
fn an_unreadable_approval_policy_goes_to_the_lead() {
    let mut w = World::new();
    w.auto_merge();
    let origin = w.sb.root.join("origin.git");
    let origin = origin.to_string_lossy();
    let sha = w.briefed("A-1", BRIEF, &[("src/a.py", 3)]);
    w.sb.git_ok(&w.sb.root, &["clone", "-q", &origin, "other"]);
    w.commit("other", ".fullops/fullops.toml", "[approval\n");
    w.git("other", &["push", "-q", "origin", "main"]);
    w.git("lead", &["fetch", "-q", "origin"]);
    let _ = std::fs::remove_file(w.repo().shared().join("approval.json"));
    expect(&w.wait(), 0, &["A-1: 자동 병합하지 않습니다", "승인"]);
    assert!(!w.contains(sha.as_str(), "main"));
}

/// 기본 워크트리에서 검사하는 동안에는 그곳에 커밋하는 다른 명령이 기다리다 까닭을 말하고 거절한다.
/// 검사가 죽어 브랜치에서 떨어진 채 남으면 `status`가 알리고, 그 명령이 먼저 기본 브랜치로 돌아온 뒤 커밋한다.
#[test]
fn records_never_land_on_a_checkout_left_by_a_check() {
    let mut w = World::new();
    let (log, hold) = w.needs_deps();
    let guide = "# 배정\n\n## 모델 후보\n\n- `dev` `claude` `claude-sonnet-5-5` `medium`: 구현\n";
    w.commit("lead", ".fullops/guide/orca-agents.md", guide);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let shas = [
        w.task("A-1", &[("src/a.py", 3)]),
        w.task("A-2", &[("src/b.py", 3)]),
    ];
    let waiting = w.repo().shared().join("rsi/records/2026-01-01-01.md");
    w.sb.write(&waiting, "# 회차\n");
    let landed = "fullops: RSI 회차 기록 1건";
    let start = |w: &World, keys: &[&str]| {
        std::fs::write(&hold, "").unwrap();
        let from = count(&log);
        let mut merge = w.sb.command(fullops_testkit::bin("fullops"), &w.lead());
        merge.arg("merge").args(keys);
        merge
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let merge = merge.spawn().unwrap();
        until("검사 시작", || count(&log) == from + 1);
        merge
    };
    let left = "떨어져 있습니다";

    let mut merge = start(&w, &["A-1", "A-2"]);
    let quiet = w.cli(&["status", "--summary"]);
    assert!(!quiet.stderr.contains(left), "{}", quiet.stderr);
    std::thread::scope(|s| {
        for args in [&["rsi", "land"][..], &["migrate", "--models"]] {
            let w = &w;
            s.spawn(move || expect(&w.cli(args), 4, &["검사가 도는 중"]));
        }
    });
    assert!(waiting.is_file());
    std::fs::remove_file(&hold).unwrap();
    assert!(merge.wait().unwrap().success());
    assert!(shas.iter().all(|sha| w.online(sha)));

    let more = w.task("B-1", &[("src/c.py", 3)]);
    w.task("B-2", &[("src/d.py", 3)]);
    let mut merge = start(&w, &["B-1", "B-2"]);
    merge.kill().unwrap();
    merge.wait().unwrap();
    std::fs::remove_file(&hold).unwrap();
    // 남은 하위 검사가 끝나기를 기다린다
    std::thread::sleep(std::time::Duration::from_secs(2));
    for args in [&["status"][..], &["status", "--summary"]] {
        let run = w.cli(args);
        assert!(run.stderr.contains(left), "{args:?}: {}", run.stderr);
    }
    expect(&w.cli(&["rsi", "land"]), 0, &["1건"]);
    assert_eq!(subjects(&w, "lead")[0], landed);
    assert_eq!(w.git("lead", &["branch", "--show-current"]), "main");
    assert!(!waiting.exists() && !w.contains(more.as_str(), "main"));
    assert!(!w.cli(&["status"]).stderr.contains(left));
    expect(&w.cli(&["migrate", "--models"]), 0, &["커밋"]);
    w.git("lead", &["push", "-q", "origin", "main"]);
    expect(&w.cli(&["merge", "B-1", "B-2"]), 0, &["병합"]);
    assert!(w.online(&more));
}

/// 검사가 통과하면서 과제의 파일을 다시 쓰면 지우지 않고 멈추고, 안내한 대로 하나씩 하면 들어간다.
#[test]
fn a_check_that_rewrites_files_tells_how_to_go_one_by_one() {
    let mut w = World::new();
    w.needs_deps();
    let script = "import os,sys\nif not os.path.exists('deps'): sys.exit(1)\nif os.path.exists('gen/out.txt'): open('gen/out.txt','a').write('x\\n')\n";
    w.commit("lead", "tools/check.py", script);
    w.git("lead", &["push", "-q", "origin", "main"]);
    let shas = [
        w.task("A-1", &[("gen/out.txt", 3), ("src/a.py", 3)]),
        w.task("A-2", &[("src/b.py", 3)]),
    ];
    let before = w.tip();
    let run = w.cli(&["merge", "A-1", "A-2"]);
    expect(
        &run,
        4,
        &[
            "gen/out.txt",
            "git restore",
            "fullops merge <KEY> --foreground",
        ],
    );
    assert_eq!(w.tip(), before);
    for key in ["A-1", "A-2"] {
        w.git("lead", &["restore", "--", "gen"]);
        expect(&w.cli(&["merge", key, "--foreground"]), 0, &["병합"]);
    }
    assert!(shas.iter().all(|sha| w.online(sha)));
}

/// 검사하는 동안 다른 워크트리가 기본 브랜치를 꺼냈으면 그 자리를 알린다. 치울 파일이 있다고 하지 않는다.
#[test]
fn a_base_branch_taken_by_another_worktree_is_named() {
    let mut w = World::new();
    let (log, hold) = w.needs_deps();
    let sha = w.task("A-1", &[("src/a.py", 3)]);
    w.task("A-2", &[("src/b.py", 3)]);
    let other = w.sb.path("other");
    std::fs::write(&hold, "").unwrap();
    let run = std::thread::scope(|s| {
        let merge = s.spawn(|| w.cli(&["merge", "A-1", "A-2"]));
        until("검사 시작", || count(&log) == 1);
        w.git(
            "lead",
            &["worktree", "add", "-q", &path_slash(&other), "main"],
        );
        std::fs::remove_file(&hold).unwrap();
        merge.join().unwrap()
    });
    expect(&run, 4, &["other", "git switch --detach"]);
    assert!(!run.stderr.contains("파일이 바뀌어"), "{}", run.stderr);
    w.sb.git_ok(&other, &["switch", "-q", "--detach"]);
    expect(&w.cli(&["merge", "A-1", "A-2"]), 0, &["병합"]);
    assert!(w.online(&sha));
}

/// 이번 검사가 결과를 남기지 못했으면 앞선 검사의 결과로 과제를 탓하지 않는다.
#[test]
fn an_older_result_never_blames_a_task() {
    let mut w = World::new();
    w.counted();
    // 통합 워크트리에만 추적하지 않는 파일을 남긴다: 다음 검사는 시작하지 못한다
    let script = "import os\nif 'integration' in os.getcwd(): open('left.txt','w').write('x')\n";
    w.commit("lead", "tools/check.py", script);
    w.git("lead", &["push", "-q", "origin", "main"]);
    for keys in [["A-1", "A-2"], ["B-1", "B-2"]] {
        let shas = keys.map(|k| w.task(k, &[(&format!("src/{k}.py"), 3)]));
        expect(&w.cli(&[&["merge"][..], &keys].concat()), 0, &["병합"]);
        assert!(shas.iter().all(|sha| w.online(sha)));
    }
}

/// 검사한 기록이 없는 커밋이 기본 브랜치에 있고 원격에 없으면, 다른 과제를 병합할 때 함께 검사한 뒤에만 push한다.
#[test]
fn unchecked_commits_are_never_pushed_by_another_task() {
    let mut w = World::new();
    let (log, _) = w.needs_deps();
    for path in ["src/one.py", "src/two.py"] {
        w.commit("lead", path, "x = 1\n");
    }
    let mine = w.tip();
    let docs = ["D-1", "D-2", "D-3"].map(|k| w.task(k, &[(&format!("docs/{k}.md"), 3)]));
    let blamed = ["M-07", "앞선 커밋"];
    expect(&w.cli(&["merge", "D-1"]), 2, &blamed);
    expect(&w.cli(&["merge", "D-2", "D-3"]), 2, &blamed);
    // 되돌린 것은 과제뿐이고 앞선 커밋은 그대로다
    assert_eq!(w.tip(), mine);
    assert!(!w.contains(&mine, "origin/main"));
    w.git("lead", &["rm", "-q", "src/two.py"]);
    w.git("lead", &["commit", "-q", "-m", "고침"]);
    let from = count(&log);
    expect(&w.cli(&["merge", "D-1"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    // 이제 모두 검사했으니 다음 문서 과제는 다시 검사하지 않는다
    expect(&w.cli(&["merge", "D-2", "D-3"]), 0, &["병합"]);
    assert_eq!(count(&log), from + 1);
    assert!(docs.iter().all(|sha| w.online(sha)));
}

// 리뷰 뒤에 고친 코드, 재리뷰 목록, 이미 병합된 커밋의 리뷰, 보류한 과제의 리뷰

impl World {
    /// 그 커밋의 리뷰를 끝낸다: `skip`은 읽지 않은 파일, `open`은 거절의 까닭인 (파일, 심각도)다. 없으면 통과다.
    fn judged(&self, key: &str, sha: &Sha, skip: &[&str], open: &[(&str, &str)]) {
        // 다른 과제가 worker 워크트리의 lint 결과를 덮었을 수 있다
        self.lint_result(sha);
        self.review(key, sha, "sid-reviewer", None);
        let path = self.review_dir(key, sha).join("result.json");
        let mut result: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for file in result["files"].as_array_mut().unwrap() {
            if skip.contains(&file["path"].as_str().unwrap()) {
                file["review_status"] = json!("skipped");
                file["reason"] = json!("시간이 없었다");
            }
        }
        if !open.is_empty() {
            result["conclusion"] = json!("reject");
        }
        let finding = |(file, severity): &(&str, &str)| json!({ "path": file, "content": "지적", "severity": severity, "resolved": false, "start_line": 1, "end_line": 1 });
        result["findings"] = open.iter().map(finding).collect();
        fullops_store::write_json(&path, &result).unwrap();
        // 뒤의 리뷰와 끝난 시각이 갈리게 한다(초 단위)
        after(fullops_store::now());
        let run = self.cli(&["review", "check", key, "--sha", sha.as_str()]);
        match open.is_empty() {
            true => expect(&run, 0, &["결론 accept"]),
            false => expect(&run, 2, &["FullOps[RV-07]"]),
        }
    }

    /// 그 커밋의 리뷰 목록에 든 `src/` 파일.
    fn listed(&self, key: &str, sha: &Sha) -> Vec<String> {
        let text = std::fs::read_to_string(self.review_dir(key, sha).join("targets.json"));
        let targets: Value = serde_json::from_str(&text.unwrap()).unwrap();
        let files = targets["files"].as_array().unwrap().iter();
        let paths = files.map(|f| f["path"].as_str().unwrap().to_string());
        paths.filter(|p| p.starts_with("src/")).collect()
    }

    fn hold(&self, id: &str) {
        let args = ["hold", "--completion", id, "--reason", "리뷰 중"];
        let more = ["--owner", "lead", "--resume", "리뷰 뒤"];
        expect(&self.cli(&[&args[..], &more].concat()), 0, &[]);
    }

    fn last(&self) -> String {
        self.state().completions.last().unwrap().id.to_string()
    }
}

/// 리뷰 뒤에 고친 코드를 본 리뷰가 없으면 스스로 병합하지 않는다. 문서만 고쳤거나 다시 리뷰했으면 병합하고, lead는 그대로 병합할 수 있다.
#[test]
fn code_changed_after_a_review_never_lands_by_itself() {
    let mut w = World::new();
    w.no_terminals();
    w.auto_review();
    w.auto_merge();
    let big = |key: &str| format!("src/{}.py", key.to_lowercase());
    // 통과한 리뷰(A, C, D)와 거절한 리뷰(B). B는 리뷰가 필요 없는 크기인데 lead가 맡겼다
    let mut first = Vec::new();
    for (key, lines) in [("A-1", 400), ("B-1", 5), ("C-1", 400), ("D-1", 400)] {
        let sha = w.briefed(key, BRIEF, &[(&big(key), lines)]);
        w.hold(&w.last());
        let snapshot = ["review", "snapshot", key, "--sha", sha.as_str()];
        expect(&w.cli(&snapshot), 0, &[]);
        let open: &[(&str, &str)] = match key {
            "B-1" => &[("src/b-1.py", "high")],
            _ => &[],
        };
        w.judged(key, &sha, &[], open);
        first.push(sha);
    }
    let fix = |w: &mut World, at: usize, key: &str, files: &[(&str, usize)]| {
        w.git("dev", &["checkout", "-q", "--detach", first[at].as_str()]);
        w.on(key, files)
    };
    let a = fix(&mut w, 0, "A-1", &[("src/a-1.py", 403)]);
    let b = fix(&mut w, 1, "B-1", &[("src/b-1.py", 8)]);
    let c = fix(&mut w, 2, "C-1", &[("NOTES.md", 3)]);
    // 기본 브랜치에서 온 남의 코드는 이 과제가 고친 것이 아니다
    w.commit("lead", "src/other.py", "print(0)\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["checkout", "-q", "--detach", first[3].as_str()]);
    w.git("dev", &["merge", "-q", "--no-edit", "main"]);
    let d = w.on("D-1", &[("NOTES-D.md", 3)]);
    let run = w.wait();
    let old = |at: usize| first[at].short(7);
    let fixed = format!(
        "A-1: 자동 병합하지 않습니다(리뷰 {} 뒤에 고친 것을 본 리뷰가 없다: src/a-1.py",
        old(0)
    );
    let rejected = format!(
        "B-1: 자동 병합하지 않습니다(가장 늦은 리뷰 {}가 통과하지 않았다",
        old(1)
    );
    let next = "`fullops review snapshot A-1`";
    expect(&run, 0, &[&fixed, &rejected, next, "`fullops merge A-1`"]);
    w.until("자동 병합", |s| {
        s.pending().count() == 2 && s.pending().all(|c| !c.merging(fullops_store::now()))
    });
    assert!(w.contains(c.as_str(), "origin/main") && w.contains(d.as_str(), "origin/main"));
    assert!(!w.contains(a.as_str(), "origin/main") && !w.contains(b.as_str(), "origin/main"));
    // 리뷰를 저절로 맡기지 않는다
    assert_eq!(w.state().snapshots.len(), 4);

    // lead가 직접 하는 병합은 전과 같다
    let id = |w: &World, sha: &Sha| {
        let state = w.state();
        let mut found = state.completions.iter();
        let found = found.find(|c| c.sha.as_ref() == Some(sha)).unwrap();
        found.id.to_string()
    };
    let by_hand = ["merge", "A-1", "--completion", &id(&w, &a), "--foreground"];
    expect(&w.cli(&by_hand), 0, &[]);
    assert!(w.contains(a.as_str(), "origin/main"));
    // 고친 것을 다시 리뷰해 통과하면 스스로 병합한다
    let again = ["review", "snapshot", "B-1", "--sha", b.as_str()];
    expect(&w.cli(&again), 0, &[]);
    w.judged("B-1", &b, &[], &[]);
    w.until("다시 리뷰한 과제의 병합", |s| {
        s.pending().count() == 0
    });
    assert!(w.contains(b.as_str(), "origin/main"));
}

/// 재리뷰 목록은 앞선 리뷰 모두를 본다: 읽었고 그대로인 파일은 몇 회차 앞이든 뺀다.
/// 읽지 않은 파일, 거절의 까닭인 파일, 그 뒤 달라진 파일은 남긴다.
#[test]
fn a_re_review_leaves_out_what_any_earlier_review_read() {
    let mut w = World::new();
    let all = ["src/a.py", "src/b.py", "src/c.py", "src/d.py"];
    let first = w.task("A-1", &all.map(|p| (p, 5)));
    let open = |w: &World, sha: &Sha| {
        let run = w.cli(&["review", "snapshot", "A-1", "--sha", sha.as_str()]);
        expect(&run, 0, &[]);
        w.listed("A-1", sha)
    };
    assert_eq!(open(&w, &first), all);
    // b는 읽지 않았고, a의 high와 d의 medium 때문에 거절했다
    let rejects = [("src/a.py", "high"), ("src/d.py", "medium")];
    w.judged("A-1", &first, &["src/b.py"], &rejects);
    let second = w.on("A-1", &[("src/a.py", 6)]);
    assert_eq!(open(&w, &second), ["src/a.py", "src/b.py", "src/d.py"]);
    w.judged("A-1", &second, &[], &[("src/a.py", "high")]);
    // c는 첫 리뷰에서만 읽었다. b와 d는 둘째 리뷰에서 읽었다
    let third = w.on("A-1", &[("src/a.py", 7)]);
    assert_eq!(open(&w, &third), ["src/a.py"]);
    w.judged("A-1", &third, &[], &[]);
    // 첫 리뷰에서 읽은 뒤 달라진 파일은 다시 본다
    let fourth = w.on("A-1", &[("src/c.py", 9)]);
    assert_eq!(open(&w, &fourth), ["src/c.py"]);
}

/// 이미 병합된 커밋은 병합 직전의 기준과 견준다. 부르는 세션이 언제 시작했는지와 상관없다.
#[test]
fn a_merged_commit_is_reviewed_against_the_base_before_its_merge() {
    let mut w = World::new();
    w.no_terminals();
    // 오래전에 시작한 lead 세션
    w.hook("lead", "SessionStart", json!({ "source": "startup" }));
    for n in 1..4 {
        let sha = w.task(&format!("O-{n}"), &[(&format!("src/o{n}.py"), 3)]);
        assert!(!sha.as_str().is_empty());
        expect(&w.cli(&["merge", &format!("O-{n}")]), 0, &[]);
    }
    let sha = w.task("A-1", &[("src/a.py", 3), ("src/a2.py", 3)]);
    w.commit("lead", "src/other.py", "print(0)\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    let base = w.git("lead", &["merge-base", "main", sha.as_str()]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert_eq!(
        w.git("lead", &["merge-base", "main", sha.as_str()]),
        sha.as_str()
    );
    let snapshot = |w: &World, key: &str, sha: &Sha, more: &[&str]| {
        let args = ["review", "snapshot", key, "--sha", sha.as_str()];
        let who = ["--implementer-session", "sid-dev"];
        w.cli(&[&args[..], &who, more].concat())
    };
    // 기준을 아는 커밋에는 다른 기준을 받지 않는다: 리뷰할 것이 빠진다
    let part = w.git("lead", &["rev-parse", &format!("{sha}^")]);
    let narrowed = snapshot(&w, "A-1", &sha, &["--from", &part]);
    expect(&narrowed, 1, &["--from", &base[..12]]);
    assert!(!w.review_dir("A-1", &sha).join("targets.json").exists());
    expect(&snapshot(&w, "A-1", &sha, &[]), 0, &[]);
    assert_eq!(w.listed("A-1", &sha), ["src/a.py", "src/a2.py"]);
    let dir = w.review_dir("A-1", &sha);
    let read = |name: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    assert_eq!(read("targets.json")["base"], json!(base));
    // 검사는 다른 세션에서 부른다
    w.hook("lead", "SessionStart", json!({ "source": "clear" }));
    w.review("A-1", &sha, "sid-reviewer", None);
    let check = ["review", "check", "A-1", "--sha", sha.as_str()];
    expect(&w.cli(&check), 0, &["결론 accept"]);

    // 병합 커밋 없이 들어간 커밋은 기준을 추측하지 않고, 넣을 값을 알린다
    let flat = w.task("B-1", &[("src/b.py", 3), ("src/b2.py", 3)]);
    let before = w.git("lead", &["rev-parse", "main"]);
    expect(&w.cli(&["merge", "B-1"]), 0, &[]);
    expect(
        &snapshot(&w, "B-1", &flat, &[]),
        2,
        &[
            "FullOps[RV-00]",
            "병합 직전의 기준 커밋을 알 수 없습니다",
            "--from",
        ],
    );
    assert!(!w.review_dir("B-1", &flat).join("targets.json").exists());
    expect(
        &snapshot(&w, "B-1", &flat, &["--from", flat.as_str()]),
        1,
        &["--from"],
    );
    expect(&snapshot(&w, "B-1", &flat, &["--from", &before]), 0, &[]);
    assert_eq!(w.listed("B-1", &flat), ["src/b.py", "src/b2.py"]);
    w.review("B-1", &flat, "sid-reviewer", None);
    let check = ["review", "check", "B-1", "--sha", flat.as_str()];
    expect(&w.cli(&check), 0, &["결론 accept"]);
}

/// 보류한 과제도 `review check <KEY>`가 완료 보고의 커밋을 찾는다. 통과해도 보류는 풀리지 않고 병합하지 않는다.
#[test]
fn a_held_task_is_checked_by_its_key_and_stays_held() {
    let mut w = World::new();
    w.auto_merge();
    let first = w.briefed("A-1", BRIEF, &[("src/a.py", 400)]);
    let old = w.last();
    let second = w.on("A-1", &[("src/a.py", 410)]);
    let new = w.last();
    for hold_old in [false, true] {
        // 앞 회차의 보고는 보류하지 않았을 수도 있다
        if hold_old {
            w.hold(&old);
        } else {
            w.hold(&new);
            expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
            assert_eq!(w.listed("A-1", &second), ["src/a.py"]);
            w.review("A-1", &second, "sid-reviewer", None);
        }
        expect(&w.cli(&["review", "check", "A-1"]), 0, &["결론 accept"]);
    }
    assert!(!w.review_dir("A-1", &first).join("targets.json").exists());
    assert!(w.state().completions.iter().all(|c| c.hold.is_some()));
    assert!(!w.contains(second.as_str(), "main"));
}

/// 후속 요청은 그 일을 맡은 과제가 병합될 때만 닫힌다. 후속을 남긴 과제가 병합된 것으로는 닫히지 않는다.
#[test]
fn a_followup_closes_only_when_the_task_that_took_it_lands() {
    let mut w = World::new();
    let line = |w: &World, text: &str| {
        let plans = std::fs::read_to_string(w.repo().plan_path()).unwrap();
        let found = plans.lines().find(|l| l.contains(text)).unwrap();
        found[..5].to_string()
    };
    let land = |w: &mut World, key: &str, asks: &[&str]| {
        let sha = w.task(key, &[(&format!("src/{}.py", key.to_lowercase()), 3)]);
        w.edit(|s| {
            let last = s.dispatches.last_mut().unwrap();
            let ask = |text: &&str| Followup {
                role: RoleId::new("dev").unwrap(),
                text: text.to_string(),
                extra: Default::default(),
            };
            last.reported.as_mut().unwrap().followups = asks.iter().map(ask).collect();
        });
        assert!(!sha.as_str().is_empty());
        expect(&w.cli(&["merge", key]), 0, &[]);
        // 통합 시각이 초 단위라 앞뒤를 가른다
        after(fullops_store::now());
    };
    land(&mut w, "Z-1", &[]);
    let asks = ["맡긴 일", "끝난 과제의 일", "느린 곳을 고친다"];
    land(&mut w, "A-1", &asks);
    // lead가 맡길 과제의 키를 역할 자리에 적는다
    let plans = std::fs::read_to_string(w.repo().plan_path()).unwrap();
    let plans = plans.replace("dev: 맡긴 일", "B-2: 맡긴 일");
    let plans = plans.replace("dev: 끝난 과제의 일", "Z-1: 끝난 과제의 일");
    w.commit("lead", ".fullops/PLANS.md", &plans);
    w.git("lead", &["push", "-q", "origin", "main"]);
    // 상관없는 과제가 병합됐다
    land(&mut w, "C-3", &[]);
    for text in asks {
        assert_eq!(line(&w, text), "- [ ]", "{text}");
    }
    land(&mut w, "B-2", &[]);
    land(&mut w, "D-4", &[]);
    assert_eq!(line(&w, "B-2: 맡긴 일"), "- [x]");
    assert_eq!(line(&w, "Z-1: 끝난 과제의 일"), "- [ ]");
    assert_eq!(line(&w, "느린 곳을 고친다"), "- [ ]");
}

/// 리뷰를 맡긴 적이 있는 과제는 가장 늦은 리뷰가 통과했고, 그 커밋이 그대로 담겨 있고, 그 뒤가 문서와 기록뿐일 때만 스스로 병합한다.
#[test]
fn a_reviewed_task_lands_by_itself_only_on_top_of_a_passed_review() {
    let mut w = World::new();
    w.no_terminals();
    w.auto_review();
    w.auto_merge();
    // 모두 리뷰가 필요 없는 크기인데 lead가 맡겼다. 참이면 통과, 거짓이면 거절이다
    let cases = [
        ("R-1", false), // 거절된 코드에 문서만 얹는다
        ("R-2", false), // rebase만 한다
        ("R-3", false), // 거절을 `review check`로 확인하지 않고 고친다
        ("P-1", true),  // 통과한 커밋을 amend로 고친다
        ("P-2", true),  // 통과한 뒤 코드 확장자가 아닌 파일을 고친다
        ("P-3", true),  // 통과한 뒤 문서와 기록만 고친다
        ("O-1", true),  // 리뷰가 아직 끝나지 않았다
    ];
    let mut first = std::collections::BTreeMap::new();
    for (key, passes) in cases {
        let path = format!("src/{}.py", key.to_lowercase());
        let sha = w.briefed(key, BRIEF, &[(&path, 5)]);
        w.hold(&w.last());
        let snapshot = ["review", "snapshot", key, "--sha", sha.as_str()];
        expect(&w.cli(&snapshot), 0, &[]);
        let open = [(path.as_str(), "high")];
        match key {
            "O-1" => {}
            "R-3" => {
                w.review(key, &sha, "sid-reviewer", Some(false));
                let file = w.review_dir(key, &sha).join("result.json");
                let text = std::fs::read_to_string(&file).unwrap();
                let text = text.replace("\"accept\"", "\"reject\"");
                std::fs::write(&file, text).unwrap();
            }
            _ => w.judged(key, &sha, &[], if passes { &[] } else { &open }),
        }
        first.insert(key, sha);
    }
    w.commit("lead", "src/other.py", "print(0)\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    let at = |w: &World, key: &str| {
        w.git("dev", &["checkout", "-q", "--detach", first[key].as_str()]);
    };
    let head = |w: &mut World, key: &str| {
        let sha = Sha::new(w.git("dev", &["rev-parse", "HEAD"])).unwrap();
        w.lint_result(&sha);
        w.report(key, &sha);
        sha
    };
    let mut stays = Vec::new();
    at(&w, "R-1");
    w.commit("dev", ".fullops/tasks/R-1/dev.md", "# 메모\n");
    stays.push(w.on("R-1", &[("NOTES.md", 3)]));
    at(&w, "R-2");
    w.git("dev", &["rebase", "-q", "main"]);
    stays.push(head(&mut w, "R-2"));
    at(&w, "R-3");
    stays.push(w.on("R-3", &[("src/r-3.py", 6)]));
    at(&w, "P-1");
    std::fs::write(w.dev().join("src/p-1.py"), "print(2)\n").unwrap();
    w.git("dev", &["commit", "-qa", "--amend", "--no-edit"]);
    stays.push(head(&mut w, "P-1"));
    at(&w, "P-2");
    let data = ["sql", "yaml", "toml", "json", "ps1"].map(|e| format!("src/data.{e}"));
    for path in &data {
        w.commit("dev", path, "1\n");
    }
    stays.push(head(&mut w, "P-2"));
    at(&w, "O-1");
    stays.push(w.on("O-1", &[("src/o-1.py", 6)]));
    at(&w, "P-3");
    w.commit("dev", ".fullops/tasks/P-3/dev.md", "# 메모\n");
    let docs = w.on("P-3", &[("NOTES-P.md", 3)]);
    let never = w.briefed("N-1", BRIEF, &[("src/n-1.py", 5)]);

    let run = w.wait();
    let old = |key: &str| first[key].short(7).to_string();
    let failed = |key: &str| {
        format!(
            "{key}: 자동 병합하지 않습니다(가장 늦은 리뷰 {}가 통과하지 않았다",
            old(key)
        )
    };
    expect(
        &run,
        0,
        &[
            "뒤에서 병합한다: P-3, N-1",
            &failed("R-1"),
            &failed("R-2"),
            &failed("R-3"),
            &failed("O-1"),
            &format!(
                "P-1: 자동 병합하지 않습니다(리뷰한 커밋 {}이 이 커밋에 없다",
                old("P-1")
            ),
            &format!(
                "P-2: 자동 병합하지 않습니다(리뷰 {} 뒤에 고친 것을 본 리뷰가 없다: src/data.json",
                old("P-2")
            ),
            "`fullops review snapshot R-1`",
            "`fullops merge R-1`",
        ],
    );
    w.until("자동 병합", |s| {
        s.pending().count() == 6 && s.pending().all(|c| !c.merging(fullops_store::now()))
    });
    assert!(w.contains(docs.as_str(), "origin/main") && w.contains(never.as_str(), "origin/main"));
    for sha in &stays {
        assert!(!w.contains(sha.as_str(), "origin/main"), "{sha}");
    }
}

/// 보류한 새 보고의 리뷰가 통과해도 같은 과제의 옛 보고를 대신 병합하지 않는다.
#[test]
fn a_passed_review_never_lands_another_report_of_the_task() {
    let mut w = World::new();
    w.no_terminals();
    w.auto_merge();
    // 앞 보고는 리뷰가 필요 없는 크기다
    let old = w.briefed("A-1", BRIEF, &[("src/a.py", 5)]);
    let new = w.on("A-1", &[("src/a.py", 400)]);
    w.hold(&w.last());
    expect(&w.cli(&["review", "snapshot", "A-1"]), 0, &[]);
    w.review("A-1", &new, "sid-reviewer", None);
    let run = w.cli(&["review", "check", "A-1"]);
    expect(
        &run,
        0,
        &["결론 accept", "통과한 커밋", "`fullops resume A-1`"],
    );
    assert!(!run.stdout.contains("시작했습니다"), "{}", run.stdout);
    // 뒤의 `wait`도 옛 보고를 고르지 않는다
    expect(&w.wait(), 0, &["A-1: 자동 병합하지 않습니다(더 새 보고가"]);
    let left = w.state();
    assert!(
        left.completions
            .iter()
            .all(|c| c.landed_at.is_none() && !c.extra.contains_key("auto_merge"))
    );
    assert!(!w.contains(old.as_str(), "main"));
}

/// M-05: 보고가 옛 통과를 가리켜도 병합할 그 변경을 검사한 `pass.json`이 있으면 다시 보고하지 않는다. 하나라도 다르면 막는다.
#[test]
fn an_exact_pass_stands_in_for_an_older_reported_lint() {
    let mut w = World::new();
    base_lint(&w, &python_check(None).replace("tools/check.py", "-V"));
    let old = Sha::new(w.git("dev", &["rev-parse", "HEAD"])).unwrap();
    let sha = w.work("src/a.py", 3);
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    let path = dev.lint_dir().join("pass.json");
    w.report("A-1", &sha);
    w.edit(|s| s.dispatches[0].reported.as_mut().unwrap().lint_head = Some(old.clone()));
    // 통과 기록이 없으면 지금처럼 막는다
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    expect(&w.sb.cli(&w.dev(), &["lint"]), 0, &[]);
    let good: Value = fullops_store::read_json(&path).yes().flatten().unwrap();
    assert_eq!(good["clean"], json!(true));
    let wrong = [
        ("head", json!(old)),
        ("base", json!(sha)),
        ("config_sha256", json!("0".repeat(64))),
        ("test_level", json!("exhaustive")),
        ("clean", json!(false)),
        // 2.19.0 전의 기록에는 `clean`이 없다
        ("clean", Value::Null),
    ];
    for (field, value) in wrong {
        let mut bad = good.clone();
        assert_ne!(bad[field], value, "{field}");
        match value {
            Value::Null => drop(bad.as_object_mut().unwrap().remove(field)),
            value => bad[field] = value,
        }
        fullops_store::write_json(&path, &bad).unwrap();
        let run = w.cli(&["merge", "A-1"]);
        assert_eq!(run.code, Some(2), "{field}: {}{}", run.stdout, run.stderr);
        expect(&run, 2, &["FullOps[M-05]"]);
    }
    fullops_store::write_json(&path, &good).unwrap();
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert!(w.contains(sha.as_str(), "origin/main"));
}

/// 검사 명령이 파일을 고치면 통과해도 `clean`이 아니다: 검사한 글이 커밋의 글과 다르다.
#[test]
fn a_check_that_edits_files_leaves_an_unclean_pass() {
    let mut w = World::new();
    let check = json!({ "schema_version": 1, "exclude": [], "rules": [], "commands": [
        { "name": "edit", "run": [PYTHON, "-c", "open('src/a.py', 'a').write('#')"] }] });
    base_lint(&w, &check.to_string());
    let old = Sha::new(w.git("dev", &["rev-parse", "HEAD"])).unwrap();
    let sha = w.work("src/a.py", 3);
    expect(&w.sb.cli(&w.dev(), &["lint"]), 0, &[]);
    w.git("dev", &["checkout", "-q", "--", "src/a.py"]);
    w.report("A-1", &sha);
    w.edit(|s| s.dispatches[0].reported.as_mut().unwrap().lint_head = Some(old));
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
}

/// M-05: 되돌린 병합의 커밋을 합친 과제는 그 변경을 '기본 브랜치에서 온 것'으로 보고 건너뛰었다. 지금 기본 브랜치에 없으면 막는다.
#[test]
fn a_pass_that_skipped_a_withdrawn_base_commit_is_refused() {
    let mut w = World::new();
    base_lint(
        &w,
        &python_check(Some("src/**")).replace("tools/check.py", "-V"),
    );
    let from = w.git("dev", &["rev-parse", "HEAD"]);
    w.work("docs/a.md", 1);
    let gone = w.commit("lead", "src/x.py", "print(1)\n");
    w.git("dev", &["merge", "-q", "--no-edit", "main"]);
    let sha = Sha::new(w.git("dev", &["rev-parse", "HEAD"])).unwrap();
    w.git("lead", &["reset", "-q", "--hard", &from]);
    // 되돌리기 전에 돌린 lint가 남긴 모양
    expect(&w.sb.cli(&w.dev(), &["lint", "--from", &from]), 0, &[]);
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    let path = dev.lint_dir().join("pass.json");
    let mut pass: Value = fullops_store::read_json(&path).yes().flatten().unwrap();
    assert!(pass.get("paths_from").is_none());
    pass["paths_from"] = json!(gone);
    fullops_store::write_json(&path, &pass).unwrap();
    w.report("A-1", &sha);
    w.edit(|s| {
        let reported = s.dispatches[0].reported.as_mut().unwrap();
        reported.extra.insert("paths_from".into(), json!(gone));
    });
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    // 보고에 lint가 없어 `pass.json`만 볼 때도 같다
    w.edit(|s| s.dispatches[0].reported.as_mut().unwrap().lint_head = None);
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    // 좁히지 않고 다시 검사하면 들어간다
    expect(&w.sb.cli(&w.dev(), &["lint"]), 0, &[]);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
}

/// 병합은 차례가 올 때까지 기본 브랜치를 옮기지 않고, 차례가 오면 자기가 쥔 자리를 기다리지 않고 검사한다.
/// 하나씩 하는 병합, 묶음 병합(통합 워크트리), 미리 하는 검사가 모두 같다.
#[test]
fn a_merge_waits_for_its_turn_before_it_moves_the_base_branch() {
    for keys in [vec!["A-1"], vec!["B-1", "B-2"]] {
        let mut w = World::new();
        let (log, _) = w.counted();
        let shas: Vec<Sha> = keys
            .iter()
            .map(|key| w.task(key, &[(&format!("src/{key}.py"), 3)]))
            .collect();
        // 기본 브랜치가 앞서 가 병합 뒤 검사가 돈다
        w.commit("lead", "src/lead.py", "print('lead')\n");
        w.git("lead", &["push", "-q", "origin", "main"]);
        let (ran, tip) = (count(&log), w.git("lead", &["rev-parse", "main"]));
        let line = w.repo().shared().join("lint-queue");
        let held = fullops_store::queue::join(&line, vec!["Z-9".into()], false).unwrap();
        assert!(held.start(1).unwrap().is_none());
        std::thread::scope(|s| {
            let args: Vec<&str> = ["merge"].iter().chain(&keys).copied().collect();
            let w = &w;
            let merge = s.spawn(move || w.cli(&args));
            until("병합이 줄 서기", || {
                let all = fullops_store::queue::list(&line);
                all.iter().any(|t| t.merge && t.who == keys)
            });
            assert_eq!(w.git("lead", &["rev-parse", "main"]), tip);
            assert_eq!(count(&log), ran);
            if keys.len() == 1 {
                // 앞에서 하는 병합은 기본 워크트리를 쥔 채 기다린다: 막힌 쪽에 그 까닭을 알린다
                let words = ["검사가 도는 중", "차례를 기다리는 중", "Z-9", "A-1"];
                expect(&w.cli(&["merge", "A-1", "--foreground"]), 4, &words);
            }
            drop(held);
            expect(&merge.join().unwrap(), 0, &[]);
        });
        assert_eq!(count(&log), ran + 1);
        w.all_in(&keys, &shas);
    }
}

/// 묶음 병합: 모두 실패하면 로컬과 원격의 기본 브랜치가 그대로다. 함께일 때만 실패하는 짝은 검사를 통과한 앞의 과제만 들어간다.
#[test]
fn a_group_that_fails_together_never_lands_together() {
    let mut w = World::new();
    let script = "import glob,os,sys\npair=os.path.exists('src/left.py') and os.path.exists('src/right.py')\nsys.exit(bool(glob.glob('src/bad*.py')) or pair)\n";
    w.commit("lead", "tools/check.py", script);
    w.commit("lead", ".fullops/config/lint.json", &python_check(None));
    w.git("lead", &["push", "-q", "origin", "main"]);
    let tips = |w: &World| ["main", "origin/main"].map(|r| w.git("lead", &["rev-parse", r]));
    let before = tips(&w);
    w.task("A-1", &[("src/bad1.py", 3)]);
    w.task("A-2", &[("src/bad2.py", 3)]);
    let words = ["A-1: 검사 실패(뺌) M-07", "A-2: 검사 실패(뺌) M-07"];
    expect(&w.cli(&["merge", "A-1", "A-2"]), 2, &words);
    assert_eq!(tips(&w), before);
    assert_eq!(w.git("lead", &["status", "--porcelain"]), "");
    assert_eq!(w.state().pending().count(), 2);

    let left = w.task("B-1", &[("src/left.py", 3)]);
    let right = w.task("B-2", &[("src/right.py", 3)]);
    let run = w.cli(&["merge", "B-1", "B-2"]);
    expect(&run, 2, &["B-2: 검사 실패(뺌) M-07"]);
    for base in ["main", "origin/main"] {
        assert!(w.contains(left.as_str(), base) && !w.contains(right.as_str(), base));
    }
}

// 좁힌 `paths`로 얻은 통과: 건너뛴 검사를 합친 결과에서 다시 돌린다

/// 과제가 lint를 부른 모양과 기본 브랜치의 상태.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Row {
    /// 배정 때의 커밋부터 검사했고 기본 브랜치는 그대로다.
    Same,
    /// 같은 검사 뒤에 기본 브랜치에 문서 커밋이 더 생겼다.
    Moved,
    /// `--from` 없이 검사했고, 앞선 병합을 아직 push하지 않았다.
    Unpushed,
}

impl World {
    /// `web/**`를 보는 검사. `api/new.*`가 `web/new.py`를 깨면(`clash`) 실패한다. 돈 횟수를 적는 파일을 돌려준다.
    fn web_check(&self, clash: bool) -> PathBuf {
        let log = self.sb.path("lint-runs.txt");
        let script = format!(
            "import os,sys\nopen(r'{}','a').write('x')\nboth=any(map(os.path.exists,('api/new.py','api/new.json'))) and os.path.exists('web/new.py')\nsys.exit(both and {})\n",
            log.display(),
            if clash { "True" } else { "False" }
        );
        self.commit("lead", "tools/check.py", &script);
        base_lint(self, &python_check(Some("web/**")));
        log
    }

    /// dev의 `pass.json`. `lint`를 돌린 뒤 읽는다.
    fn lint_dev(&self, args: &[&str]) -> Value {
        let args = [&["lint"], args].concat();
        expect(&self.sb.cli(&self.dev(), &args), 0, &[]);
        let dev = fullops_store::discover(&self.dev()).unwrap().unwrap();
        let path = dev.lint_dir().join("pass.json");
        fullops_store::read_json(&path).yes().flatten().unwrap()
    }

    /// `done`이 그 통과로 남기는 보고.
    fn report_pass(&mut self, key: &str, pass: &Value) -> Sha {
        let sha = Sha::new(pass["head"].as_str().unwrap()).unwrap();
        self.report(key, &sha);
        let recheck = match pass["whole"] == json!(true) {
            true => Value::Null,
            false => pass["base"].clone(),
        };
        let from = pass["paths_from"].clone();
        self.edit(|s| {
            let reported = s.dispatches.last_mut().unwrap().reported.as_mut();
            let extra = &mut reported.unwrap().extra;
            extra.insert("paths_from".into(), from);
            extra.insert("recheck_from".into(), recheck);
        });
        sha
    }

    /// 기본 브랜치에 `web/new.py`가 먼저 들어가고, `api/new.py`를 더한 과제 A-1이 그것을 합친 뒤 검사하고 보고한다.
    fn split(&mut self, row: Row) -> Sha {
        self.split_with(row, "api/new.py")
    }

    /// `split`과 같고 과제가 더한 파일이 `file`이다. `api/new.json`이면 코드 파일이 0이라 M-05가 증거를 묻지 않는다.
    fn split_with(&mut self, row: Row, file: &str) -> Sha {
        let from = self.git("dev", &["rev-parse", "HEAD"]);
        self.work(file, 3);
        self.task("W-1", &[("web/new.py", 3)]);
        let push = ["merge", "W-1", "--no-push"];
        let push = &push[..if row == Row::Unpushed { 3 } else { 2 }];
        expect(&self.cli(push), 0, &[]);
        self.git("dev", &["checkout", "-q", "fullops/dev"]);
        self.git("dev", &["merge", "-q", "--no-edit", "main"]);
        let pass = match row {
            Row::Unpushed => self.lint_dev(&[]),
            _ => self.lint_dev(&["--from", &from]),
        };
        assert_eq!(
            (&pass["base"], &pass["whole"]),
            (&json!(from), &json!(false))
        );
        if row == Row::Moved {
            self.commit("lead", "docs/more.md", "글\n");
            self.git("lead", &["push", "-q", "origin", "main"]);
        }
        self.report_pass("A-1", &pass)
    }
}

/// 기본 브랜치에서 온 파일이라 건너뛴 검사가 합친 결과에서 깨지면 들어가지 않는다. 미리 하는 검사, 하나씩, 묶음이 모두 같다.
/// 코드 파일을 바꾸지 않은 과제도 같다.
#[test]
fn a_check_skipped_for_the_base_branch_still_blocks_the_merge() {
    let all = [Row::Same, Row::Moved, Row::Unpushed];
    let files = ["api/new.py", "api/new.json"];
    for (row, file) in all.into_iter().flat_map(|r| files.map(|f| (r, f))) {
        let mut w = World::new();
        let log = w.web_check(true);
        let sha = w.split_with(row, file);
        let (ran, tip) = (count(&log), w.tip());
        expect(&w.cli(&["merge", "--ahead"]), 0, &[]);
        assert_eq!(count(&log), ran + 1, "{row:?} {file}");
        let passed = w.ahead().map(|a| a["passed"].clone());
        assert_ne!(passed, Some(json!(true)), "{row:?} {file}");
        expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-07]"]);
        assert_eq!(w.tip(), tip, "{row:?} {file}");
        // 막힌 과제만 빠지고 함께 부른 과제는 들어간다
        let docs = w.task("D-1", &[("docs/a.md", 3)]);
        let run = w.cli(&["merge", "A-1", "D-1"]);
        expect(&run, 2, &["A-1: 검사 실패(뺌) M-07"]);
        assert!(
            w.online(&docs) && !w.contains(sha.as_str(), "main"),
            "{row:?} {file}"
        );
    }
}

/// 건너뛴 검사를 마치기 전에 끊겨 과제의 커밋이 기본 브랜치에 남아도, 다시 부른 병합은 그 검사부터 한다. 원격을 쓰지 않아도 같다.
#[test]
fn a_merge_cut_off_before_the_skipped_check_checks_again() {
    let files = ["api/new.py", "api/new.json"];
    for (remote, file) in [true, false]
        .into_iter()
        .flat_map(|r| files.map(|f| (r, f)))
    {
        let mut w = World::new();
        if !remote {
            let path = w.lead().join(".fullops/fullops.toml");
            let toml = std::fs::read_to_string(&path).unwrap();
            let toml = toml.replace("remote = \"origin\"\n", "");
            w.commit("lead", ".fullops/fullops.toml", &toml);
        }
        w.web_check(true);
        let sha = w.split_with(Row::Same, file);
        w.git("lead", &["merge", "-q", "--ff-only", sha.as_str()]);
        expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-07]"]);
        assert_eq!(w.records("A-1"), 0);
        assert!(!remote || !w.online(&sha));
    }
}

/// 다시 돌린 검사가 통과하면 들어간다. 미리 해 두었으면 병합은 되풀이하지 않는다.
#[test]
fn a_skipped_check_runs_once_on_the_joined_result() {
    for ahead in [true, false] {
        let mut w = World::new();
        let log = w.web_check(false);
        let sha = w.split(Row::Moved);
        let ran = count(&log);
        if ahead {
            expect(&w.cli(&["merge", "--ahead"]), 0, &[]);
            assert_eq!(w.ahead().unwrap()["passed"], json!(true));
        }
        expect(&w.cli(&["merge", "A-1"]), 0, &[]);
        assert_eq!(count(&log), ran + 1);
        assert!(w.online(&sha));
        let log = w.git("lead", &["log", "--format=%b"]);
        assert!(log.contains("worker의 검사가 건너뛴 명령까지"), "{log}");
    }
}

/// 아직 병합하지 않은 앞 과제를 담은 과제를 먼저 병합하면, 앞 과제의 검사가 건너뛴 명령도 함께 본다.
/// 뒤 과제의 통과가 넓은 것이거나 코드 파일이 없어 아예 없어도 같다.
#[test]
fn a_task_on_top_of_another_carries_its_skipped_checks() {
    for passed in [true, false] {
        let mut w = World::new();
        w.web_check(true);
        w.split_with(
            Row::Same,
            if passed { "api/new.py" } else { "api/new.json" },
        );
        let top = w.commit("dev", "docs/top.md", "글\n");
        w.report("B-1", &top);
        if !passed {
            w.edit(|s| {
                let reported = s.dispatches.last_mut().unwrap().reported.as_mut();
                reported.unwrap().lint_head = None;
            });
            let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
            std::fs::remove_file(dev.lint_dir().join("pass.json")).unwrap();
        }
        let tip = w.tip();
        expect(&w.cli(&["merge", "B-1"]), 2, &["FullOps[M-07]"]);
        assert_eq!(w.tip(), tip, "{passed}");
    }
}

/// 좁힌 통과의 기록이 없으면 코드 파일을 바꾸지 않은 과제는 전처럼 증거 없이 들어간다. 있는데 읽지 못하면 막는다.
#[test]
fn a_task_without_code_is_asked_only_about_a_recorded_narrowing() {
    let mut w = World::new();
    let log = w.web_check(true);
    let sha = w.split_with(Row::Same, "api/new.json");
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    std::fs::remove_file(dev.lint_dir().join("pass.json")).unwrap();
    let extra = |w: &World, scope: &[(&str, Value)]| {
        w.edit(|s| {
            let reported = s.dispatches.last_mut().unwrap().reported.as_mut().unwrap();
            reported.lint_head = None;
            reported.extra = scope
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect();
        });
    };
    extra(&w, &[("paths_from", Value::Null)]);
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    extra(&w, &[]);
    let ran = count(&log);
    expect(&w.cli(&["merge", "A-1"]), 0, &["lint reused"]);
    assert_eq!(count(&log), ran);
    assert!(w.online(&sha));
}

/// 좁혔어도 건너뛴 명령이 없으면 worker의 결과를 그대로 쓴다. 다시 볼 곳이 적히지 않은 보고는 받지 않는다.
#[test]
fn a_narrowed_pass_that_skipped_nothing_is_reused() {
    let mut w = World::new();
    let log = w.web_check(false);
    let from = w.git("dev", &["rev-parse", "HEAD"]);
    w.work("web/mine.py", 3);
    w.commit("lead", "web/new.py", "print(1)\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    w.git("dev", &["merge", "-q", "--no-edit", "main"]);
    let pass = w.lint_dev(&["--from", &from]);
    assert!(pass["paths_from"].is_string() && pass["whole"] == json!(true));
    let (sha, ran) = (w.report_pass("A-1", &pass), count(&log));
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    std::fs::remove_file(dev.lint_dir().join("pass.json")).unwrap();
    let forget = |s: &mut State| {
        let extra = &mut s.dispatches[0].reported.as_mut().unwrap().extra;
        extra.remove("recheck_from").unwrap()
    };
    let mut told = Value::Null;
    w.edit(|s| told = forget(s));
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-05]"]);
    w.edit(|s| {
        let extra = &mut s.dispatches[0].reported.as_mut().unwrap().extra;
        extra.insert("recheck_from".into(), told);
    });
    expect(&w.cli(&["merge", "A-1"]), 0, &["lint reused"]);
    assert_eq!(count(&log), ran);
    assert!(w.online(&sha));
}

/// 통과의 시작점 뒤에 기본 브랜치가 더한 검사도 빠지지 않는다: 설정이 다르면 두 시작점에서 모두 검사한다.
#[test]
fn a_check_added_to_the_base_branch_later_still_runs() {
    let mut w = World::new();
    w.web_check(false);
    let sha = w.split(Row::Same);
    let mut lint: Value = serde_json::from_str(&python_check(Some("web/**"))).unwrap();
    let new = "import os,sys;sys.exit(os.path.exists('api/new.py'))";
    let new = json!({ "name": "new", "run": [PYTHON, "-c", new] });
    lint["commands"].as_array_mut().unwrap().push(new);
    w.commit("lead", ".fullops/config/lint.json", &lint.to_string());
    w.git("lead", &["push", "-q", "origin", "main"]);
    let tip = w.tip();
    expect(&w.cli(&["merge", "A-1"]), 2, &["FullOps[M-07]"]);
    assert_eq!(w.tip(), tip);
    assert!(!w.contains(sha.as_str(), "main"));
}

// 건너뛴 검사는 지금 기본 브랜치의 기준으로 돈다: 과제와 무관하게 들어온 것이 과제를 막지 않는다

/// 병합을 부르는 모양: 하나씩, 묶음, 미리 검사한 뒤.
const WAYS: [&str; 3] = ["one", "group", "ahead"];

impl World {
    /// 묶음이면 문서 과제 `docs`와 함께 병합한다.
    fn merge_by(&mut self, way: &str, docs: &str) -> fullops_testkit::Run {
        match way {
            "group" => {
                self.task(docs, &[(&format!("docs/{docs}.md"), 3)]);
                self.cli(&["merge", "A-1", docs])
            }
            "ahead" => {
                expect(&self.cli(&["merge", "--ahead"]), 0, &[]);
                self.cli(&["merge", "A-1"])
            }
            _ => self.cli(&["merge", "A-1"]),
        }
    }

    /// 기본 브랜치가 검사 명령의 이름과 파일을 함께 바꾼다.
    fn rename_check(&self) {
        self.git("lead", &["mv", "tools/check.py", "tools/check2.py"]);
        let lint = python_check(Some("web/**")).replace("tools/check.py", "tools/check2.py");
        let lint = lint.replace(r#""name":"check""#, r#""name":"web""#);
        assert!(lint.contains(r#""web""#) && lint.contains("check2"));
        self.commit("lead", ".fullops/config/lint.json", &lint);
    }

    fn push_main(&self) {
        self.git("lead", &["push", "-q", "origin", "main"]);
    }
}

/// worker가 검사한 뒤 기본 브랜치에서 검사 명령의 이름이 바뀌었다: 바뀐 명령으로 본다. 멀쩡하면 들어가고 깨졌으면 막힌다.
#[test]
fn a_skipped_check_renamed_on_the_base_branch_runs_under_its_new_name() {
    for way in WAYS {
        for clash in [false, true] {
            let mut w = World::new();
            let log = w.web_check(clash);
            let sha = w.split(Row::Same);
            w.rename_check();
            w.push_main();
            let ran = count(&log);
            let code = if clash { 2 } else { 0 };
            expect(&w.merge_by(way, "D-1"), code, &[]);
            assert!(count(&log) > ran, "{way} {clash}");
            assert_eq!(w.online(&sha), !clash, "{way} {clash}");
            assert_eq!(w.contains(sha.as_str(), "main"), !clash, "{way} {clash}");
        }
    }
}

/// 진짜 검사가 다른 명령으로 옮겨 가도 돈다: 옛 이름을 가벼운 검사가 쓰거나, 있던 명령에 합쳐졌다(이쪽은 코드 파일이 0인 과제다).
#[test]
fn a_skipped_check_moved_into_another_command_still_runs() {
    let one = |name: &str, run: &[&str], paths: &[&str]| json!({ "name": name, "run": run, "paths": paths });
    let (real, light) = ([PYTHON, "tools/check.py"], [PYTHON, "--version"]);
    let lint = |commands: Value| {
        json!({ "schema_version": 1, "commands": commands, "exclude": [], "rules": [] }).to_string()
    };
    let old = lint(json!([
        one("web", &real, &["web/**"]),
        one("src", &light, &["src/**"])
    ]));
    let reused = lint(json!([
        one("web", &light, &["web/**"]),
        one("web-e2e", &real, &["web/**"]),
        one("src", &light, &["src/**"])
    ]));
    let joined = lint(json!([one("src", &real, &["src/**", "web/**"])]));
    for (new, file) in [(&reused, "api/new.py"), (&joined, "api/new.json")] {
        for clash in [true, false] {
            let mut w = World::new();
            let log = w.web_check(clash);
            base_lint(&w, &old);
            let sha = w.split_with(Row::Same, file);
            w.commit("lead", ".fullops/config/lint.json", new);
            w.push_main();
            let ran = count(&log);
            expect(&w.cli(&["merge", "A-1"]), if clash { 2 } else { 0 }, &[]);
            assert_eq!(count(&log), ran + 1, "{file} {clash}");
            assert_eq!(w.online(&sha), !clash, "{file} {clash}");
        }
    }
}

/// 기본 브랜치에 받아들인 규칙 위반이 있어도, 그 뒤의 과제가 그것 때문에 막히지 않는다.
#[test]
fn an_error_accepted_on_the_base_branch_never_blocks_a_skipped_check() {
    for way in WAYS {
        let mut w = World::new();
        let log = w.web_check(false);
        let mut lint: Value = serde_json::from_str(&python_check(Some("web/**"))).unwrap();
        lint["rules"] = json!([{ "code": "X-001", "description": "금지", "pattern": "FORBIDDEN",
            "file_extensions": [".py"], "severity": "ERROR", "suggestion": "지운다", "enabled": true }]);
        base_lint(&w, &lint.to_string());
        let sha = w.split(Row::Same);
        w.commit("lead", "src/old.py", "x = 'FORBIDDEN'\n");
        w.push_main();
        let ran = count(&log);
        expect(&w.merge_by(way, "D-1"), 0, &[]);
        assert!(count(&log) > ran && w.online(&sha), "{way}");
    }
}

/// 앞 회차가 건너뛴 검사는 뒤 회차가 넓게 통과한 뒤에도 본다. 그 때문에 옛 설정으로 막지는 않는다.
#[test]
fn an_earlier_round_is_rechecked_by_the_current_settings() {
    for clash in [false, true] {
        let mut w = World::new();
        let log = w.web_check(clash);
        w.split(Row::Same);
        w.rename_check();
        w.push_main();
        w.git("dev", &["merge", "-q", "--no-edit", "main"]);
        let pass = w.lint_dev(&[]);
        assert!(pass.get("paths_from").is_none(), "{pass}");
        let sha = Sha::new(pass["head"].as_str().unwrap()).unwrap();
        w.report("A-1", &sha);
        // 다시 연 과제의 앞 보고는 통합 대기에서 빠지고, 앞 배정의 기록은 남는다
        w.edit(|s| {
            let last = s.completions.pop().unwrap();
            s.completions.retain(|c| c.key != last.key);
            s.completions.push(last);
        });
        let ran = count(&log);
        expect(&w.cli(&["merge", "A-1"]), if clash { 2 } else { 0 }, &[]);
        assert_eq!(count(&log), ran + 1);
        assert_eq!(w.online(&sha), !clash);
    }
}

/// 건너뛴 검사가 기본 브랜치에서도 깨져 있는 동안은 막고, 어디를 볼지 알린다. 고치면 다시 배정하지 않아도 들어간다.
/// `stale`은 미리 한 검사의 실패 기록이 남은 채 다시 병합하는 것이다.
#[test]
fn a_check_broken_on_the_base_branch_blocks_only_until_it_is_fixed() {
    for way in ["one", "group", "ahead", "stale"] {
        let mut w = World::new();
        w.web_check(false);
        let sha = w.split(Row::Same);
        let good = w.git("lead", &["show", "HEAD:tools/check.py"]);
        w.commit("lead", "tools/check.py", "raise SystemExit(1)\n");
        w.push_main();
        let tip = w.tip();
        let first = if way == "stale" { "ahead" } else { way };
        let run = w.merge_by(first, "D-1");
        let command = format!("`{PYTHON} tools/check.py`");
        let told = ["M-07", "돌린 검사 check가", &command, "다시 배정하지 않고"];
        expect(&run, 2, &told);
        assert!(
            !w.contains(sha.as_str(), "main") && !w.online(&sha),
            "{way}"
        );
        assert!(way == "group" || w.tip() == tip, "{way}");
        w.commit("lead", "tools/check.py", &good);
        w.push_main();
        let again = if way == "stale" { "one" } else { way };
        expect(&w.merge_by(again, "D-2"), 0, &[]);
        assert!(w.online(&sha), "{way}");
    }
}

/// 원격이 없는 레포에서 건너뛴 검사 전에 끊긴 병합도, 들어오기 전의 기본 브랜치를 기준으로 마저 검사한다.
#[test]
fn a_merge_cut_off_without_a_remote_uses_the_settings_before_it() {
    for clash in [false, true] {
        let mut w = World::new();
        let path = w.lead().join(".fullops/fullops.toml");
        let toml = std::fs::read_to_string(&path).unwrap();
        let toml = toml.replace("remote = \"origin\"\n", "");
        w.commit("lead", ".fullops/fullops.toml", &toml);
        let log = w.web_check(clash);
        let sha = w.split(Row::Same);
        w.rename_check();
        w.git("lead", &["merge", "-q", "--no-edit", sha.as_str()]);
        let ran = count(&log);
        expect(&w.cli(&["merge", "A-1"]), if clash { 2 } else { 0 }, &[]);
        assert_eq!(count(&log), ran + 1);
    }
}

/// M-05의 안내대로 하면 풀린다. 로컬 기본 브랜치를 push하지 않았으면 `--from`을 준 lint다.
#[test]
fn the_way_out_of_an_unreadable_record_works() {
    for row in [Row::Same, Row::Unpushed] {
        let mut w = World::new();
        w.web_check(false);
        let sha = w.split(row);
        let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
        std::fs::remove_file(dev.lint_dir().join("pass.json")).unwrap();
        w.edit(|s| {
            let reported = s.dispatches.iter_mut().filter_map(|d| d.reported.as_mut());
            let extra = reported.map(|r| &mut r.extra);
            extra.for_each(|extra| drop(extra.remove("recheck_from")));
        });
        let told = [
            "FullOps[M-05]",
            "`fullops lint`",
            "`fullops lint --from main`",
        ];
        expect(&w.cli(&["merge", "A-1"]), 2, &told);
        match row {
            Row::Unpushed => w.lint_dev(&["--from", "main"]),
            _ => w.lint_dev(&[]),
        };
        expect(&w.cli(&["merge", "A-1"]), 0, &[]);
        assert!(w.online(&sha), "{row:?}");
    }
}

// 같은 체크아웃의 다른 lint와 엇갈려도 과제를 탓하지 않는다

/// 병합이 자리를 얻었는데 lead의 lint가 기본 워크트리에서 줄을 서 있거나 돌고 있어도, 병합은 실패가 아니라 기다렸다 검사한다.
/// 앞에서 하는 병합과 기본 워크트리에서 검사하는 백그라운드 병합이 같다.
#[test]
fn a_lint_in_the_base_worktree_never_fails_a_merge() {
    for background in [false, true] {
        let mut w = World::new();
        let (log, _) = w.needs_deps();
        let from = w.tip();
        let sha = w.task("A-1", &[("src/a.py", 3)]);
        w.commit("lead", "src/lead.py", "print('lead')\n");
        w.git("lead", &["push", "-q", "origin", "main"]);
        let line = w.repo().shared().join("lint-queue");
        let held = fullops_store::queue::join(&line, vec!["Z-9".into()], false).unwrap();
        assert!(held.start(1).unwrap().is_none());
        let waits = |merge: bool| {
            let all = fullops_store::queue::list(&line);
            all.iter()
                .any(|t| t.merge == merge && t.started_at.is_none())
        };
        std::thread::scope(|s| {
            let w = &w;
            let merge = s.spawn(move || match background {
                true => w.as_lead(&["merge", "A-1"]),
                false => w.cli(&["merge", "A-1"]),
            });
            until("병합이 줄 서기", || waits(true));
            let lint = s.spawn(|| w.cli(&["lint", "--from", &from]));
            until("lead의 lint가 줄 서기", || waits(false));
            // 병합이 차례를 얻은 뒤에도 다른 lint가 돌고 있다
            let running = w.repo().lint_dir().join("run.lock");
            let running = fullops_store::lock::acquire(&running, CLI_WAIT).unwrap();
            drop(held);
            until("병합이 차례를 얻기", || !waits(true));
            std::thread::sleep(std::time::Duration::from_secs(3));
            assert!(!w.online(&sha), "검사하지 않고 넣었다");
            assert_eq!(count(&log), 0);
            drop(running);
            expect(&merge.join().unwrap(), 0, &[]);
            until("병합", || w.online(&sha));
            expect(&lint.join().unwrap(), 0, &[]);
        });
        assert_eq!(count(&log), 2, "병합과 lead의 lint가 한 번씩");
        assert_eq!(w.records("A-1"), 1);
        until("완료 기록", || w.state().pending().count() == 0);
    }
}

/// 자리를 얻지 않는 병합(문서만)도 기본 워크트리의 다른 lint를 기다린다. 그것을 한 번 알리고, 기다림을 오류 종료로 남기지 않는다.
/// 사람이 부른 두 번째 lint의 거절은 전처럼 남는다.
#[test]
fn a_waiting_merge_says_so_once_and_records_no_failure() {
    let mut w = World::new();
    w.needs_deps();
    let sha = w.task("D-1", &[("docs/a.md", 3)]);
    w.commit("lead", "docs/lead.md", "글\n");
    w.git("lead", &["push", "-q", "origin", "main"]);
    let refused = || {
        let days = std::fs::read_dir(w.lead().join(".git/fullops/usage")).unwrap();
        let text: String = days
            .map(|day| std::fs::read_to_string(day.unwrap().path()).unwrap())
            .collect();
        let rows = text
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap());
        rows.filter(|r| r["cli"] == "lint" && r["exit"] == 1)
            .count()
    };
    let lock = w.repo().lint_dir().join("lock");
    let held = fullops_store::lock::acquire(&lock, CLI_WAIT).unwrap();
    expect(&w.cli(&["lint"]), 1, &["lint가 실행 중"]);
    assert_eq!(refused(), 1);
    let run = std::thread::scope(|s| {
        let merge = s.spawn(|| w.cli(&["merge", "D-1"]));
        std::thread::sleep(std::time::Duration::from_secs(6));
        assert!(!merge.is_finished() && !w.online(&sha));
        drop(held);
        merge.join().unwrap()
    });
    expect(&run, 0, &["병합의 검사가 기다립니다"]);
    let said = format!("{run:?}")
        .matches("병합의 검사가 기다립니다")
        .count();
    assert_eq!(said, 1, "{run:?}");
    assert_eq!(refused(), 1);
    assert!(w.online(&sha));
}

/// 차례를 기다리는 lint는 앞의 통과를 지우지 않는다. 그동안 같은 체크아웃의 두 번째 lint는 바로 거절한다.
#[test]
fn a_waiting_lint_keeps_the_earlier_pass() {
    let w = World::new();
    base_lint(&w, &python_check(None).replace("tools/check.py", "-V"));
    w.work("src/a.py", 3);
    let good = w.lint_dev(&[]);
    let line = w.repo().shared().join("lint-queue");
    let held = fullops_store::queue::join(&line, vec!["Z-9".into()], false).unwrap();
    assert!(held.start(1).unwrap().is_none());
    let dev = fullops_store::discover(&w.dev()).unwrap().unwrap();
    let path = dev.lint_dir().join("pass.json");
    std::thread::scope(|s| {
        let lint = s.spawn(|| w.sb.cli(&w.dev(), &["lint"]));
        until("lint가 줄 서기", || {
            fullops_store::queue::list(&line).len() == 2
        });
        let kept: Value = fullops_store::read_json(&path).yes().flatten().unwrap();
        assert_eq!(kept, good);
        expect(&w.sb.cli(&w.dev(), &["lint"]), 1, &["lint가 실행 중"]);
        drop(held);
        expect(&lint.join().unwrap(), 0, &[]);
    });
}

/// 보고 전에 `hold <KEY>`를 건 과제는 작은 완료여도 스스로 병합하지 않는다. 리뷰를 맡길 수 있고, 풀면 전처럼 병합한다.
#[test]
fn a_hold_before_the_report_stops_the_auto_merge_until_resumed() {
    let mut w = World::new();
    w.no_terminals();
    w.auto_merge();
    w.git("dev", &["checkout", "-q", "--detach", "main"]);
    let brief = format!("{BRIEF}\n과제 키 A-1\n");
    w.commit("dev", ".fullops/tasks/A-1/dev.r1.md", &brief);
    let sha = w.work("src/a.py", 5);
    w.lint_result(&sha);
    w.dispatched("A-1", Purpose::Build, &sha, false);
    let hold = [
        "hold",
        "A-1",
        "--reason",
        "작아도 리뷰받는다",
        "--owner",
        "lead",
        "--resume",
        "리뷰 수락",
    ];
    expect(&w.cli(&hold), 0, &["자동으로 병합하지 않는다"]);
    let done = orca_shapes::message(
        "msg_9",
        "worker_done",
        "ctx_1",
        "task_1",
        "끝",
        "A-1 끝",
        Some("succeeded"),
    );
    w.sb.orca_mail("run_1", done);
    let other = w.briefed("B-2", BRIEF, &[("src/b.py", 5)]);
    let run = w.wait();
    expect(
        &run,
        0,
        &[
            "뒤에서 병합한다: B-2.",
            "작아도 리뷰받는다",
            "fullops resume A-1",
        ],
    );
    w.until("자동 병합", |s| s.pending().count() == 0);
    assert!(w.contains(other.as_str(), "origin/main"));
    assert!(!w.contains(sha.as_str(), "origin/main"));
    assert!(w.state().completions.iter().any(|c| c.hold.is_some()));
    // 보류한 채 리뷰를 맡길 수 있다
    expect(
        &w.cli(&["review", "snapshot", "A-1", "--sha", sha.as_str()]),
        0,
        &[],
    );
    w.judged("A-1", &sha, &[], &[]);
    assert!(!w.contains(sha.as_str(), "origin/main"));

    expect(&w.cli(&["resume", "A-1"]), 0, &["통합 대기로 돌아갔습니다"]);
    expect(&w.wait(), 0, &["뒤에서 병합한다: A-1."]);
    w.until("풀린 뒤의 자동 병합", |s| s.completions.is_empty());
    assert!(w.contains(sha.as_str(), "origin/main"));
}

/// 병합의 정리는 만료됐고 과제도 보관된 열린 결정만 사유 `만료`로 닫는다.
#[test]
fn a_merge_closes_expired_decisions_of_archived_tasks() {
    let mut w = World::new();
    let sha = w.work("src/a.py", 3);
    w.report("A-1", &sha);
    expect(&w.cli(&["merge", "A-1"]), 0, &[]);
    assert_eq!(w.archive().len(), 1);
    for key in ["A-1", "A-1", "B-2"] {
        let ask = ["decision", "add", "--key", key, "--question", "배포할까요"];
        expect(&w.cli(&ask), 0, &[]);
    }
    w.edit(|s| {
        s.decisions[0].expires_at = Some(5);
        s.decisions[2].expires_at = Some(5);
    });
    let sha = w.work("src/c.py", 3);
    w.report("C-3", &sha);
    let run = w.cli(&["merge", "C-3"]);
    expect(&run, 0, &["만료된 결정을 닫았습니다", ": D001."]);
    let state = w.state();
    let seen: Vec<_> = state
        .decisions
        .iter()
        .map(|d| (d.status, d.drop_reason.as_deref()))
        .collect();
    use fullops_core::model::DecisionStatus::{Dropped, Open};
    // 만료된 것, 만료가 없는 것, 보관되지 않은 과제의 것
    assert_eq!(seen, [(Dropped, Some("만료")), (Open, None), (Open, None)]);
    assert!(state.decisions[0].closed_at.is_some());
    // 뒤에서 도는 병합은 알림으로, `settle`은 출력으로 알린다
    let expire = |at: usize| w.edit(|s| s.decisions[at].expires_at = Some(5));
    expire(1);
    expect(
        &w.cli(&["settle"]),
        0,
        &["만료된 결정을 닫았습니다", ": D002."],
    );
    let ask = [
        "decision",
        "add",
        "--key",
        "A-1",
        "--question",
        "배포할까요",
    ];
    expect(&w.cli(&ask), 0, &[]);
    expire(3);
    let sha = w.work("src/e.py", 3);
    w.report("E-5", &sha);
    w.no_terminals();
    let lead = [("ORCA_AGENT_SESSION_ID", "lead-session")];
    let merge = ["merge", "E-5", "--background"];
    expect(&w.sb.fullops(&w.lead(), &merge, &lead, b""), 0, &[]);
    w.until("알림", |_| {
        let sent = w.sb.orca_calls().into_iter().map(|c| c.to_string());
        sent.filter(|c| c.contains("merge_ready"))
            .any(|c| c.contains("만료된 결정을 닫았습니다") && c.contains("D004"))
    });
}

const HOLD_A1: [&str; 8] = [
    "hold",
    "A-1",
    "--reason",
    "리뷰 전",
    "--owner",
    "lead",
    "--resume",
    "리뷰 수락",
];

impl World {
    /// 지시서와 작은 변경을 커밋한 A-1. 자동 병합을 켠 레포다.
    fn small_a1() -> (Self, Sha) {
        let w = Self::new();
        w.no_terminals();
        w.auto_merge();
        w.git("dev", &["checkout", "-q", "--detach", "main"]);
        let brief = format!("{BRIEF}\n과제 키 A-1\n");
        w.commit("dev", ".fullops/tasks/A-1/dev.r1.md", &brief);
        let sha = w.work("src/a.py", 5);
        w.lint_result(&sha);
        (w, sha)
    }

    /// `n`번째 배정의 완료 보고가 Orca로 온다.
    fn mail(&self, n: u32, outcome: &str) {
        let [id, ctx, task] = ["msg_9", "ctx_", "task_"].map(|p| format!("{p}{n}"));
        let done = orca_shapes::message(&id, "worker_done", &ctx, &task, "끝", "끝", Some(outcome));
        self.sb.orca_mail("run_1", done);
    }

    /// 보류가 남아 병합하지 않고 그 까닭을 알린다.
    fn stays_held(&self, run: &fullops_testkit::Run, shas: &[&Sha]) {
        expect(run, 0, &["보류를 풀지 않았다", "`fullops resume A-1`"]);
        for word in ["뒤에서 병합한다", "`fullops merge A-1"] {
            assert!(!run.stdout.contains(word), "{}", run.stdout);
        }
        let tried = |c: &Completion| c.extra.contains_key("auto_merge");
        assert!(!self.state().completions.iter().any(tried));
        for sha in shas {
            assert!(!self.contains(sha.as_str(), "origin/main"), "{sha}");
        }
    }
}

/// 과제의 보류는 `resume` 전까지 듣는다: 보류한 보고 뒤에 재작업의 성공 보고가 와도 스스로 병합하지 않는다.
#[test]
fn a_held_task_stays_held_when_the_rework_reports() {
    let (mut w, first) = World::small_a1();
    w.dispatched("A-1", Purpose::Build, &first, false);
    expect(&w.cli(&HOLD_A1), 0, &[]);
    w.mail(1, "succeeded");
    w.wait();
    after(fullops_store::now());
    let second = w.work("src/a.py", 6);
    w.lint_result(&second);
    w.dispatched("A-1", Purpose::Build, &second, false);
    w.edit(|s| s.dispatches.last_mut().unwrap().started_at = fullops_store::now());
    after(fullops_store::now());
    w.mail(2, "succeeded");
    let run = w.wait();
    w.stays_held(&run, &[&first, &second]);
    expect(&run, 0, &["다음: A-1는 보류한 과제다."]);

    // 풀면 보고가 둘인 과제가 되어 전처럼 lead가 고른다
    expect(&w.cli(&["resume", "A-1"]), 0, &["통합 대기로 돌아갔습니다"]);
    expect(&w.wait(), 0, &["--completion"]);
    // 보고를 골라 걸면 그 보고만의 보류라고 알린다
    let one = [&HOLD_A1[..], &["--completion", "msg_91"]].concat();
    expect(
        &w.cli(&one),
        0,
        &["이 보고만 보류하고, 뒤에 오는 보고는 막지 않는다"],
    );
    let pick = ["merge", "A-1", "--completion", "msg_92"];
    expect(&w.cli(&pick), 0, &[]);
    assert!(w.contains(second.as_str(), "origin/main"));
}

/// 보류한 과제는 새 보고의 리뷰가 통과해도 `review check`가 병합하지 않는다.
#[test]
fn a_passed_review_does_not_lift_the_hold_of_the_task() {
    let mut w = World::new();
    w.no_terminals();
    w.auto_merge();
    let old = w.briefed("A-1", BRIEF, &[("src/a.py", 5)]);
    let held = w.cli(&HOLD_A1);
    expect(&held, 0, &["A-1 보류"]);
    assert!(!held.stdout.contains("이 보고만"), "{}", held.stdout);
    let new = w.on("A-1", &[("src/a.py", 400)]);
    let snapshot = ["review", "snapshot", "A-1", "--sha", new.as_str()];
    expect(&w.cli(&snapshot), 0, &[]);
    w.review("A-1", &new, "sid-reviewer", None);
    let run = w.cli(&["review", "check", "A-1", "--sha", new.as_str()]);
    expect(&run, 0, &["결론 accept"]);
    w.stays_held(&run, &[&old, &new]);
}

/// 재작업에 건 보류는 그 재작업이 보고 없이 끝나도 남아, 앞의 보고를 스스로 병합하지 않는다. 풀면 전처럼 병합한다.
#[test]
fn a_hold_outlives_a_rework_that_never_reports() {
    let (mut w, sha) = World::small_a1();
    w.report("A-1", &sha);
    w.dispatched("A-1", Purpose::Build, &sha, false);
    w.edit(|s| s.dispatches.last_mut().unwrap().started_at = fullops_store::now() - 5);
    expect(&w.cli(&HOLD_A1), 0, &["도는 배정 1건"]);
    let lost = json!({"how": "lost", "outcome": null, "message": null, "at": 99});
    w.edit(|s| {
        let lost = serde_json::from_value(lost).unwrap();
        s.dispatches.last_mut().unwrap().settled = Some(lost);
    });
    w.stays_held(&w.wait(), &[&sha]);

    // `resume --all`은 배정의 보류를 남기고 그렇다고 알린다
    let all = w.cli(&["resume", "--all"]);
    expect(
        &all,
        0,
        &["배정에 건 보류는 남았습니다", "`fullops resume A-1`"],
    );
    w.stays_held(&w.wait(), &[&sha]);
    // 끝난 배정의 보류도 푼다
    expect(
        &w.cli(&["resume", "A-1"]),
        0,
        &["배정 1건의 보류를 풀었습니다"],
    );
    expect(&w.wait(), 0, &["뒤에서 병합한다: A-1."]);
    w.until("풀린 뒤의 자동 병합", |s| s.completions.is_empty());
    assert!(w.contains(sha.as_str(), "origin/main"));
}
