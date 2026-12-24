//! RSI 점수(설계 8.16절 "점수")의 통합 시험: 임시 레포에서 기준표 없음 → 초안 → 사람 승인 → 측정 → 확정 → 과제 → 다시 측정 → 목표에 닿아 멈춤.
//! 실제 Orca·네트워크·사용자 홈은 건드리지 않는다.

use fullops_testkit::{Run, Sandbox, Setup};
use serde_json::{Value, json};
use std::path::PathBuf;

const WORDS: [&str; 6] = ["--summary", "s", "--next", "n", "--end", "e"];
const RUBRIC: &str = r#"
schema = 1
purpose = "작은 도구"
anchor = "75%는 비슷한 도구가 보통 닿는 자리다"
rules = ["정해진 단계만 준다"]
[[item]]
id = "1"
title = "쓸모"
why = "첫째 이유"
[[metric]]
id = "1a"
item = "1"
title = "사람 입력"
points = 60
by = "count"
how = "세는 명령"
steps = ["10 초과", "10 이하", "5 이하", "2 이하", "0.5 이하"]
bounds = [10, 5, 2, 0.5]
days = 30
[[metric]]
id = "1b"
item = "1"
title = "문서"
points = 40
by = "judge"
how = "20문장을 읽는다"
steps = ["가", "나", "다", "라", "마"]
"#;

struct World {
    sb: Sandbox,
    lead: PathBuf,
}

fn said(run: &Run) -> String {
    format!("{}{}", run.stdout, run.stderr)
}

/// 시각은 초 단위다: 다음 초가 될 때까지 기다린다.
fn next_second() {
    let now = fullops_store::now();
    while fullops_store::now() <= now {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

impl World {
    fn new() -> World {
        let sb = Sandbox::with(&Setup::default());
        sb.orca_rule(json!({ "when": ["orchestration", "send"], "stdout": "{}" }));
        let lead = sb.path("lead");
        let toml = lead.join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&toml).unwrap()
            + "\n[rsi]\nenabled = true\nlead = \"term_lead\"\nmax_cycles_per_day = 99\nmax_tasks_per_day = 9\nmax_in_flight = 9\ntarget_score = 90\n";
        sb.write(&toml, &text);
        sb.git_ok(&lead, &["commit", "-qam", "rsi 켜기"]);
        sb.git_ok(&lead, &["push", "-q", "origin", "HEAD"]);
        World { sb, lead }
    }

    fn cli(&self, session: &str, args: &[&str]) -> Run {
        // 회차는 시작한 초로 가린다: 같은 초에 두 번 열지 않는다
        if args.starts_with(&["rsi", "tick"]) {
            next_second();
        }
        let env = [("ORCA_AGENT_SESSION_ID", session)];
        self.sb.fullops(&self.lead, args, &env, b"")
    }

    fn ok(&self, session: &str, args: &[&str]) -> Run {
        let run = self.cli(session, args);
        assert_eq!(run.code, Some(0), "{args:?}: {}", said(&run));
        run
    }

    fn refused(&self, session: &str, args: &[&str], code: i32, why: &str) {
        let run = self.cli(session, args);
        assert_eq!(run.code, Some(code), "{args:?}: {}", said(&run));
        assert!(said(&run).contains(why), "{args:?}: {}", said(&run));
    }

    fn json(&self, session: &str, args: &[&str]) -> Value {
        let run = self.ok(session, &[args, &["--json"]].concat());
        serde_json::from_str(&run.stdout).unwrap_or_else(|_| panic!("{}", said(&run)))
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.sb.path(name);
        self.sb.write(&path, text);
        path.to_string_lossy().into_owned()
    }

    /// 측정 파일을 `record --score`로 낸다.
    fn score(&self, session: &str, metrics: Value) -> Run {
        let sheet = json!({ "version": "1.0", "window": "최근 30일", "metrics": metrics });
        let path = self.file("score.json", &sheet.to_string());
        let record = [&["rsi", "record", "--score", &path][..], &WORDS].concat();
        self.cli(session, &record)
    }

    fn hook(&self, event: &str, more: (&str, &str)) {
        let input = json!({ "hook_event_name": event, "session_id": "s", "cwd": self.lead, more.0: more.1 });
        assert_eq!(self.sb.hook(&["claude"], &self.lead, &input).code, Some(0));
    }

    /// 기준표의 해시에 묶은 결정을 열고, `human`이면 사용자가 직접 입력한 뒤 답을 적는다.
    fn decide(&self, sha: &str, answer: &str) -> String {
        let id = format!("D{:03}", self.decisions() + 1);
        let pin = &sha[..40];
        self.hook("SessionStart", ("source", "startup"));
        self.hook("UserPromptSubmit", ("prompt", "RSI를 돌려 줘"));
        next_second();
        self.ok(
            "lead",
            &["decision", "add", "--sha", pin, "--question", "승인할까요?"],
        );
        // 묻기 전의 입력은 답이 아니다: 세션이 스스로 승인하지 못한다
        let reply = ["decision", "answer", &id, "--answer", answer, "--sha", pin];
        self.refused("lead", &reply, 2, "DC-04");
        next_second();
        self.hook("UserPromptSubmit", ("prompt", answer));
        self.ok("lead", &reply);
        id
    }

    fn decisions(&self) -> usize {
        let text = std::fs::read_to_string(self.lead.join(".git/fullops/state.json"));
        let state: Value = serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default();
        state["decisions"].as_array().map_or(0, Vec::len)
    }

    /// 자동화의 사전 검사: 세션을 띄우기 전이라 세션 값이 없다.
    fn precheck(&self) -> Run {
        self.sb.fullops(&self.lead, &["rsi", "gate"], &[], b"")
    }

    fn approve(&self) {
        let sha = self.json("lead", &["rsi", "observe", "rubric"])["waiting"].clone();
        let id = self.decide(sha.as_str().unwrap(), "승인");
        self.ok("lead", &["rsi", "check", "rubric", "--decision", &id]);
    }

    fn draft(&self, text: &str) {
        let path = self.file("rubric.toml", text);
        self.ok("A", &["rsi", "tick"]);
        self.ok(
            "A",
            &[&["rsi", "record", "--rubric", &path][..], &WORDS].concat(),
        );
    }
}

fn count(value: f64) -> Value {
    json!({ "value": value, "n": 50, "text": format!("{value}번"), "evidence": "세는 명령" })
}

fn judged(step: u32) -> Value {
    json!({ "step": step, "evidence": "README.md:1" })
}

fn because(mut mark: Value, cause: &str) -> Value {
    mark["cause"] = json!(cause);
    mark["why"] = json!("까닭");
    mark
}

/// 기준표는 사람이 승인한 글만 듣는다. 승인 전에는 전처럼 돌고, 승인 뒤 파일을 고쳐도 승인된 글로 잰다.
#[test]
fn a_rubric_works_only_after_a_human_approves_that_text() {
    let w = World::new();
    let seen = w.json("A", &["rsi", "tick"]);
    assert_eq!(seen["score"]["state"], "no_rubric");
    let template = w.json("A", &["rsi", "observe", "rubric"]);
    assert_eq!(template["state"], "template");

    // 채우지 않은 양식과 합이 100이 아닌 기준표는 받지 않는다
    for (text, why) in [
        (template["text"].as_str().unwrap().to_string(), "채운다"),
        (RUBRIC.replace("points = 60", "points = 50"), "100이 아니다"),
    ] {
        let path = w.file("bad.toml", &text);
        let record = [&["rsi", "record", "--rubric", &path][..], &WORDS].concat();
        let run = w.cli("A", &record);
        assert_eq!(run.code, Some(1), "{}", said(&run));
        assert!(said(&run).contains(why), "{}", said(&run));
    }
    w.draft(RUBRIC);
    let seen = w.json("A", &["rsi", "observe"]);
    assert_eq!(seen["score"]["state"], "needs_approval");
    assert_eq!(seen["next"], "stop");
    w.refused("A", &["rsi", "check", "rubric"], 2, "unapproved");
    w.refused(
        "A",
        &["rsi", "check", "rubric", "--decision", "D001"],
        2,
        "답이 난 결정이 아닙니다",
    );
    let first = seen["score"]["sha"].as_str().unwrap().to_string();

    // 거절한 답은 승인이 아니다
    let no = w.decide(&first, "승인하지 않음");
    let check = ["rsi", "check", "rubric", "--decision", &no];
    w.refused("lead", &check, 2, "답이 `승인`이 아닙니다");
    w.approve();
    w.ok("A", &["rsi", "check", "rubric"]);

    // 승인된 초안은 기록과 함께 레포에 들어간다
    w.ok("lead", &["rsi", "land"]);
    let file = w.lead.join(".fullops/rsi/rubric.toml");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), RUBRIC);

    // 쉽게 고친 기준표를 커밋해도 승인 전에는 듣지 않고, 옛 승인으로 통과시키지 못한다
    w.sb.write(&file, &RUBRIC.replace("10, 5, 2, 0.5", "90, 80, 70, 60"));
    w.sb.git_ok(&w.lead, &["commit", "-qam", "기준표를 쉽게"]);
    let seen = w.json("A", &["rsi", "observe"]);
    assert_eq!(seen["score"]["rubric"], first.as_str());
    w.refused("A", &["rsi", "check", "rubric"], 2, "unapproved");
    w.refused(
        "lead",
        &["rsi", "check", "rubric", "--decision", "D002"],
        2,
        "해시에 묶이지 않았습니다",
    );
    w.ok("lead", &["rsi", "land"]);
    assert!(std::fs::read_to_string(&file).unwrap().contains("90, 80"));
    // 새 기준표를 승인하기 전에 옛 글에 대한 답을 하나 더 받아 둔다
    let spare = w.decide(&first, "승인");
    w.approve();
    let seen = w.json("A", &["rsi", "observe"]);
    assert_ne!(seen["score"]["rubric"], first.as_str());

    // 옛 승인본을 파일에 되돌려 놓아도 물을 것으로 치지 않고, 초안으로 다시 내도 옛 답으로는 되살리지 못한다
    w.sb.write(&file, RUBRIC);
    w.ok("A", &["rsi", "check", "rubric"]);
    w.draft(RUBRIC);
    for (id, why) in [("D002", "이미 승인에 쓴"), (spare.as_str(), "먼저 난 답")] {
        let check = ["rsi", "check", "rubric", "--decision", id];
        w.refused("lead", &check, 2, why);
    }

    // 고친 파일을 그대로 승인했고 커밋만 없으면 `land`가 커밋한다
    w.sb.write(&file, &RUBRIC.replace("작은 도구", "큰 도구"));
    let path = w.file("rubric.toml", &RUBRIC.replace("작은 도구", "큰 도구"));
    w.ok("A", &["rsi", "tick"]);
    w.ok(
        "A",
        &[&["rsi", "record", "--rubric", &path][..], &WORDS].concat(),
    );
    w.approve();
    w.ok("lead", &["rsi", "land"]);
    let head =
        w.sb.git_ok(&w.lead, &["show", "HEAD:.fullops/rsi/rubric.toml"]);
    assert!(head.contains("큰 도구"));

    // 승인하지 않은 글이 커밋돼 있어도, 초안으로 승인받은 글이 그것을 밀어내고 다시 묻지 않는다
    w.sb.write(&file, &RUBRIC.replace("작은 도구", "승인 없는 도구"));
    w.sb.git_ok(&w.lead, &["commit", "-qam", "승인 없이"]);
    w.sb.git_ok(&w.lead, &["push", "-q", "origin", "HEAD"]);
    w.draft(&RUBRIC.replace("작은 도구", "새 도구"));
    w.approve();
    w.ok("A", &["rsi", "check", "rubric"]);
    w.ok("lead", &["rsi", "land"]);
    let head =
        w.sb.git_ok(&w.lead, &["show", "HEAD:.fullops/rsi/rubric.toml"]);
    assert!(head.contains("새 도구"));
}

/// 커밋된 옛 측정은 사람이 답할 때의 글만 공식이 된다. 답과 승인 기록 사이에 바꾸면 그 답을 쓰지 못한다.
#[test]
fn old_measurements_are_bound_to_the_human_answer() {
    let w = World::new();
    w.draft(RUBRIC);
    let sha = w.json("A", &["rsi", "observe"])["score"]["sha"].clone();
    let sha = sha.as_str().unwrap();
    let seed = |step: u32, at: i64| {
        let text = json!([{ "at": at, "rubric": sha, "version": "0", "window": "w", "note": "n", "range": null,
            "metrics": { "1a": count(4.0), "1b": judged(step) } }]);
        w.sb.write(&w.lead.join(".fullops/rsi/scores.json"), &text.to_string());
        w.sb.git_ok(&w.lead, &["add", "-A"]);
        w.sb.git_ok(&w.lead, &["commit", "-qm", "옛 측정"]);
        w.sb.git_ok(&w.lead, &["push", "-q", "origin", "HEAD"]);
        let run = w.cli("lead", &["rsi", "check", "rubric"]);
        let text = said(&run);
        let pin = text.split("--sha ").nth(1).expect("명령").get(..40);
        (pin.expect("40자").to_string(), text)
    };
    // 옛 측정이 생기기 전의 답
    let bare = w.decide(sha, "승인");
    let (pin, text) = seed(50, 1);
    assert!(text.contains("옛 측정 1건(마지막 50.0점)"), "{text}");
    let no = "해시에 묶이지 않았습니다";
    w.refused(
        "lead",
        &["rsi", "check", "rubric", "--decision", &bare],
        2,
        no,
    );
    let id = w.decide(&pin, "승인");
    // 때가 미래인 측정은 질문에 보이고, 승인되지 않는다
    let (pin, text) = seed(75, fullops_store::now() + 3600);
    assert!(text.contains("옛 측정 1건(마지막 60.0점)"), "{text}");
    let late = w.decide(&pin, "승인");
    let check = ["rsi", "check", "rubric", "--decision", &late];
    w.refused("lead", &check, 2, "미래인 측정");
    let (pin, _) = seed(100, 1);
    w.refused(
        "lead",
        &["rsi", "check", "rubric", "--decision", &id],
        2,
        no,
    );
    let id = w.decide(&pin, "승인");
    w.ok("lead", &["rsi", "check", "rubric", "--decision", &id]);
    assert_eq!(w.json("A", &["rsi", "observe"])["score"]["total"], 70.0);
}

/// 넘길 곳이 없어 회차를 열지 않는 자리에서는 재라고 하지 않는다. 남은 점수가 모두 기다려도 제안이 있으면 `record`와 `gate`가 함께 진행이라 한다.
#[test]
fn a_cycle_is_told_to_measure_or_stop_only_when_that_is_true() {
    let w = World::new();
    w.draft(RUBRIC);
    w.approve();
    let toml = w.lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let commit = |text: &str| {
        w.sb.write(&toml, text);
        w.sb.git_ok(&w.lead, &["commit", "-qam", "설정"]);
        w.sb.git_ok(&w.lead, &["push", "-q", "origin", "HEAD"]);
    };
    commit(&text.replace("lead = \"term_lead\"\n", ""));
    // lead 자리가 아닌 rsi 워크트리(분리된 HEAD)
    let rsi = w.sb.path("rsi");
    let path = rsi.to_string_lossy();
    w.sb.git_ok(&w.lead, &["worktree", "add", "-q", "--detach", &path]);
    let env = [("ORCA_AGENT_SESSION_ID", "A")];
    let run = w.sb.fullops(&rsi, &["rsi", "tick", "--json"], &env, b"");
    let seen: Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(seen["records"]["cycle"], Value::Null, "{seen}");
    assert_eq!(seen["next"], "stop", "{seen}");
    assert_eq!(seen["score"]["todo"], Value::Null, "{seen}");
    commit(&text);

    let waits = |mut mark: Value| {
        mark["wait"] = json!("사람: 결정");
        mark
    };
    let sheet = || json!({ "1a": waits(count(4.0)), "1b": waits(judged(50)) });
    w.ok("A", &["rsi", "tick"]);
    assert_eq!(w.score("A", sheet()).code, Some(0));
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
    w.ok("A", &add);
    w.ok("B", &["rsi", "tick"]);
    let run = w.score("B", sheet());
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(said(&run).contains("다음 회차: go"), "{}", said(&run));
    assert!(!said(&run).contains("RSI 멈춤"), "{}", said(&run));
    w.ok("B", &["rsi", "gate"]);
    w.ok(
        "A",
        &["rsi", "set", "RSI-1", "--status", "dropped", "--note", "n"],
    );
    w.refused("B", &["rsi", "gate"], 2, "waiting");
    w.ok("B", &["rsi", "tick"]);
    let run = w.ok("B", &[&["rsi", "record"][..], &WORDS].concat());
    assert!(said(&run).contains("다음 회차: waiting"), "{}", said(&run));
}

/// 측정은 다른 세션이 따로 채점해야 공식이 된다. 과제는 지표를 겨누고, 목표에 닿으면 멈춰 알린다.
#[test]
fn a_loop_measures_aims_measures_again_and_stops_at_the_target() {
    let w = World::new();
    w.draft(RUBRIC);
    w.approve();

    // 세션을 띄우기 전의 사전 검사도 잴 차례와 확정 차례를 본다
    assert_eq!(w.precheck().code, Some(0), "{}", said(&w.precheck()));
    // 승인 뒤에 커밋한 옛 측정은 점수가 되지 않는다
    let sha = w.json("A", &["rsi", "observe"])["score"]["rubric"].clone();
    let seed = json!([{ "at": 1, "rubric": sha, "version": "0", "window": "w", "note": "n", "range": null,
        "metrics": { "1a": count(0.1), "1b": judged(100) } }]);
    let path = w.lead.join(".fullops/rsi/scores.json");
    w.sb.write(&path, &seed.to_string());
    w.sb.git_ok(&w.lead, &["add", "-A"]);
    w.sb.git_ok(&w.lead, &["commit", "-qm", "만점"]);
    w.sb.git_ok(&w.lead, &["push", "-q", "origin", "HEAD"]);

    // 첫 측정은 전부 잰다
    let seen = w.json("A", &["rsi", "tick"]);
    assert_eq!(seen["next"], "measure", "{seen}");
    assert_eq!(
        seen["score"]["todo"]["metrics"].as_array().unwrap().len(),
        2
    );
    let run = w.score("A", json!({ "1a": count(4.0) }));
    assert_eq!(run.code, Some(1), "{}", said(&run));
    assert!(said(&run).contains("빠진 지표: 1b"), "{}", said(&run));
    // 잰 수보다 높은 단계는 적을 수 없다
    let mut raised = count(4.0);
    raised["step"] = json!(100);
    let run = w.score("A", json!({ "1a": raised, "1b": judged(75) }));
    assert!(said(&run).contains("4는 50%인데 100%"), "{}", said(&run));
    let run = w.score("A", json!({ "1a": count(4.0), "1b": judged(75) }));
    assert_eq!(run.code, Some(0), "{}", said(&run));

    assert_eq!(w.precheck().code, Some(0), "{}", said(&w.precheck()));
    // 잰 세션에는 확정이 주어지지 않고, 다른 세션에는 첫 채점이 보이지 않는다
    assert_ne!(w.json("A", &["rsi", "observe"])["next"], "confirm");
    let seen = w.ok("B", &["rsi", "tick", "--json"]);
    assert!(!seen.stdout.contains("4번"), "{}", seen.stdout);
    let seen: Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(seen["next"], "confirm", "{seen}");
    assert_eq!(seen["score"]["total"], Value::Null);
    // 두 채점이 갈리면 낮은 쪽이다: 60×50% + 40×50%
    let run = w.score("B", json!({ "1a": count(4.0), "1b": judged(50) }));
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(said(&run).contains("점수: 50.0 / 100"), "{}", said(&run));
    let seen = w.json("C", &["rsi", "tick"]);
    assert_eq!(seen["next"], "propose", "{seen}");
    assert_eq!(seen["score"]["losses"][0]["metric"], "1a");

    // 과제는 어느 지표를 얼마로 올리는지 적는다
    let add = |title: &str, metric: &[&str]| {
        let base = [
            "rsi",
            "add",
            "--handoff",
            "--self",
            "--kind",
            "improve",
            "--title",
            title,
            "--hypothesis",
            title,
            "--done-when",
            "d",
        ];
        w.cli("lead", &[&base[..], metric].concat())
    };
    for (metric, why) in [
        (&[][..], "--metric"),
        (&["--metric", "1a:50"], "지금 50%"),
        (&["--metric", "9z:75"], "기준표에 없는"),
        (&["--metric", "none:그냥 하고 싶다"], "결함·보안"),
    ] {
        let run = add("입력 줄이기", metric);
        assert_eq!(run.code, Some(1), "{}", said(&run));
        assert!(said(&run).contains(why), "{}", said(&run));
    }
    let run = add("입력 줄이기", &["--metric", "1a:100,1b:75"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
    assert!(
        said(&run).contains("점수 가설: 1a 50% → 100%, 1b 50% → 75%"),
        "{}",
        said(&run)
    );
    w.ok("C", &[&["rsi", "record"][..], &WORDS].concat());
    // 같은 지표를 두 번 겨누지 않게 진행 중인 과제를 보인다
    let seen = w.json("C", &["rsi", "observe"]);
    assert_eq!(seen["score"]["losses"][0]["wait"], "과제: RSI-1");

    next_second();
    w.sb.write(&w.lead.join("src/a.py"), "x");
    w.sb.git_ok(&w.lead, &["add", "-A"]);
    w.sb.git_ok(&w.lead, &["commit", "-qm", "입력 줄이기 (RSI-1)"]);
    w.sb.git_ok(&w.lead, &["push", "-q", "origin", "HEAD"]);
    let sha = w.sb.git_ok(&w.lead, &["rev-parse", "HEAD"]);
    w.ok("lead", &["rsi", "land", "RSI-1", "--sha", &sha]);
    let set = [
        "rsi",
        "set",
        "RSI-1",
        "--status",
        "adopted",
        "--evidence",
        "ok",
    ];
    w.ok("lead", &set);
    next_second();

    // 단계가 바뀌면 까닭의 갈래가 있어야 하고, 고친 세션은 확정하지 못한다
    let better = || json!({ "1a": because(count(0.4), "real"), "1b": because(judged(75), "real") });
    w.ok("A", &["rsi", "tick"]);
    let run = w.score("A", json!({ "1a": count(0.4), "1b": judged(75) }));
    assert!(said(&run).contains("까닭의 갈래"), "{}", said(&run));
    assert_eq!(w.score("A", better()).code, Some(0));
    assert_eq!(w.json("A", &["rsi", "observe"])["score"]["total"], 50.0);
    next_second();
    w.ok("lead", &["rsi", "tick"]);
    let run = w.score("lead", better());
    assert_eq!(run.code, Some(1), "{}", said(&run));
    assert!(said(&run).contains("고친 세션"), "{}", said(&run));
    w.ok("lead", &[&["rsi", "record"][..], &WORDS].concat());

    next_second();
    w.ok("B", &["rsi", "tick"]);
    let run = w.score("B", better());
    let text = said(&run);
    assert_eq!(run.code, Some(0), "{text}");
    for part in [
        "앞뒤: 50.0 → 90.0(+40.00)",
        "실제로 달라짐: +40.00",
        "가설 RSI-1 1a 50% → 100%: 맞음",
        "RSI 멈춤[target]",
        "다음 회차: target",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!text.contains("알리지 못했습니다"), "{text}");
    let told = w.sb.orca_calls();
    let told = told
        .iter()
        .filter(|c| c.to_string().contains("RSI 멈춤[target]"));
    assert_eq!(told.count(), 1);
    w.refused("B", &["rsi", "gate"], 2, "목표 90에 닿았습니다");
    let records = std::fs::read_dir(w.lead.join(".fullops/rsi/cycles")).unwrap();
    let written = records.flatten().any(|f| {
        std::fs::read_to_string(f.path())
            .is_ok_and(|t| t.contains("### 점수") && t.contains("90.0 / 100"))
    });
    assert!(written);

    next_second();
    // 멈춘 뒤에도 점수 밖의 급한 과제는 넘긴다
    w.ok("C", &["rsi", "tick"]);
    let run = add("문서 고치기", &["--metric", "1b:100"]);
    assert_eq!(run.code, Some(2), "{}", said(&run));
    let run = add("구멍 막기", &["--metric", "none:보안 토큰이 샌다"]);
    assert_eq!(run.code, Some(0), "{}", said(&run));
}

/// rsi 워크트리(분리된 HEAD)에 쌓인 회차 기록은 lead가 그 과제를 `route`할 때 함께 커밋된다. `rsi land`를 따로 부르지 않는다.
#[test]
fn routing_an_rsi_task_commits_the_waiting_records() {
    let w = World::new();
    let rsi = w.sb.path("rsi");
    let path = rsi.to_string_lossy();
    w.sb.git_ok(&w.lead, &["worktree", "add", "-q", "--detach", &path]);
    let run = |args: &[&str]| {
        let env = [("ORCA_AGENT_SESSION_ID", "A")];
        let run = w.sb.fullops(&rsi, args, &env, b"");
        assert_eq!(run.code, Some(0), "{args:?}: {}", said(&run));
        run
    };
    run(&["rsi", "tick"]);
    let add = [
        "rsi",
        "add",
        "--handoff",
        "--kind",
        "improve",
        "--title",
        "t",
        "--hypothesis",
        "h",
        "--done-when",
        "d",
    ];
    let done = run(&[&add[..], &WORDS].concat());
    assert!(said(&done).contains("다음 회차: go"), "{}", said(&done));
    let cycles = w.lead.join(".fullops/rsi/cycles");
    assert!(!cycles.exists());
    // RSI 과제가 아닌 route와, 기능 브랜치에서 부른 route는 건드리지 않는다
    w.cli("lead", &["route", "A-1", "--request", "다른 일"]);
    assert!(!cycles.exists());
    w.sb.git_ok(&rsi, &["switch", "-qc", "feature"]);
    let env = [("ORCA_AGENT_SESSION_ID", "A")];
    w.sb.fullops(&rsi, &["route", "RSI-1", "--request", "일"], &env, b"");
    assert!(!rsi.join(".fullops/rsi/cycles").exists());
    w.sb.git_ok(&rsi, &["switch", "-q", "--detach"]);
    let routed = w.cli("lead", &["route", "RSI-1", "--request", "일"]);
    assert_eq!(
        cycles.read_dir().map_or(0, Iterator::count),
        1,
        "{}",
        said(&routed)
    );
    let log = w.sb.git_ok(&w.lead, &["log", "--format=%s"]);
    assert!(log.contains("fullops: RSI 회차 기록 1건"), "{log}");
}
