use super::*;

#[test]
fn superseded_reviews_are_not_counted() {
    let review = |head: &str| ReviewResult {
        head: head.into(),
        ..Default::default()
    };
    // a(reject) → b(accept)로 대체, c는 갈래가 달라 남는다
    let older = |x: &str, y: &str| x == "a" && y == "b";
    let kept = current_reviews(
        vec![(review("a"), 1), (review("b"), 2), (review("c"), 3)],
        older,
    );
    let heads: Vec<&str> = kept.iter().map(|(r, _)| r.head.as_str()).collect();
    assert_eq!(heads, ["b", "c"]);
    // 조상 관계를 모르면 모두 센다
    assert_eq!(
        current_reviews(vec![(review("a"), 1), (review("b"), 2)], |_, _| false).len(),
        2
    );
}

fn line(t: i64, ev: &str, id: &str, status: &str) -> Line {
    Line {
        t,
        ev: ev.into(),
        id: (!id.is_empty()).then(|| id.into()),
        status: (!status.is_empty()).then(|| status.into()),
        signal: Some(format!("lint:{id}")),
        component: Some("lint".into()),
        hypothesis: Some(format!("가설 {id}")),
        ..Line::default()
    }
}

#[test]
fn streak_counts_trailing_failures_after_resume() {
    let lines = vec![
        line(1, "add", "RSI-1", ""),
        line(2, "add", "RSI-2", ""),
        line(3, "add", "RSI-3", ""),
        line(4, "set", "RSI-1", "adopted"),
        line(5, "set", "RSI-2", "rejected"),
        line(6, "set", "RSI-3", "no_effect"),
    ];
    let ledger = Ledger::fold(&lines);
    assert_eq!(ledger.streak(), 2);
    let cfg = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    assert_eq!(gate(&cfg, &ledger, 10).unwrap_err().0, "failures");
    let mut resumed = lines.clone();
    resumed.push(line(7, "resume", "", ""));
    assert!(gate(&cfg, &Ledger::fold(&resumed), 10).is_ok());
    assert_eq!(
        gate(&RsiConfig::default(), &ledger, 10).unwrap_err().0,
        "disabled"
    );
}

#[test]
fn gate_stops_on_pause_and_daily_cycles() {
    let cfg = RsiConfig {
        enabled: true,
        max_cycles_per_day: 2,
        ..RsiConfig::default()
    };
    let day = 100 * DAY;
    let pause = Line {
        t: day,
        ev: "pause".into(),
        until: Some(day + 600),
        ..Line::default()
    };
    assert_eq!(
        gate(&cfg, &Ledger::fold(&[pause]), day + 60).unwrap_err().0,
        "paused"
    );
    let cycles = vec![
        line(day - 10, "cycle", "", ""),
        line(day + 1, "cycle", "", ""),
        line(day + 2, "cycle", "", ""),
    ];
    let (stop, _, resume) = gate(&cfg, &Ledger::fold(&cycles), day + 3).unwrap_err();
    assert_eq!((stop, resume), ("daily_cycles", Some(day + DAY)));
    assert!(gate(&cfg, &Ledger::fold(&cycles[..2]), day + 3).is_ok());
}

#[test]
fn refusals_split_by_reason_and_old_lines_stay_whole() {
    let dir = std::env::temp_dir().join(format!("fullops-rsi-reason-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = Repo {
        root: dir.clone(),
        git_dir: dir.join(".git"),
        common_dir: dir.join(".git"),
    };
    let usage = repo.shared().join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let now = 400 * DAY;
    let t = now - 60;
    let text = [
        json!({"cli": "lint", "exit": 2, "t": t}),
        json!({"cli": "lint", "exit": 2, "reason": "DOC-003", "t": t}),
        json!({"cli": "lint", "exit": 2, "reason": "DOC-003", "t": t}),
        json!({"cli": "lint", "exit": 2, "reason": "dirty-tree", "t": t}),
    ]
    .map(|v| v.to_string())
    .join("\n");
    std::fs::write(
        usage.join(format!("{}.jsonl", super::super::date_of(t))),
        text,
    )
    .unwrap();
    let mut s = Signals::default();
    from_usage(&repo, now, &mut s);
    assert_eq!(s.count("refuse:lint", 0, now), 1);
    assert_eq!(s.count("refuse:lint:DOC-003", 0, now), 2);
    assert_eq!(s.count("refuse:lint:dirty-tree", 0, now), 1);
    // 판정은 옛 신호에 사유별 하위 신호를 이어 센다(`refuse:lint-x` 같은 이웃은 빼고)
    s.push("refuse:lint-x".into(), t, 5, String::new);
    assert_eq!(s.count_family("refuse:lint", 0, now), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_level_sets_kinds_default_task_cap_and_web_research() {
    let at = |level: u8, max: u32| RsiConfig {
        level,
        max_tasks_per_day: max,
        ..RsiConfig::default()
    };
    // 기본은 레벨 2: 레벨 도입 전과 같은 갈래·상한
    let base = RsiConfig::default();
    assert_eq!((base.level(), base.tasks_per_day()), (2, 2));
    assert!(base.kinds().contains(&"feature") && !base.web_research());
    assert_eq!((at(1, 0).tasks_per_day(), at(3, 0).tasks_per_day()), (1, 6));
    assert!(!at(1, 0).kinds().contains(&"feature") && at(3, 0).web_research());
    // 적은 상한이 레벨 기본값보다 먼저, 범위 밖 레벨은 끝으로
    assert_eq!(
        (at(3, 4).tasks_per_day(), at(9, 0).level(), at(0, 0).level()),
        (4, 3, 1)
    );
    // 작업 트리에서 레벨을 올려도 커밋된 쪽이 남는다
    let kept = tighter(Some(at(2, 0)), &at(3, 0));
    assert_eq!((kept.level, kept.tasks_per_day()), (2, 2));
}

#[test]
fn a_scope_violation_stop_is_not_a_refusal_candidate() {
    assert!(designed_stop("rsi", Some("check"), Some("violation")));
    // 사유 없이 적힌 옛 줄(other)은 그대로 거절로 센다
    assert!(!designed_stop("rsi", Some("check"), Some("other")));
}

#[test]
fn designed_stops_are_not_refusals() {
    let dir = std::env::temp_dir().join(format!("fullops-rsi-stop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = Repo {
        root: dir.clone(),
        git_dir: dir.join(".git"),
        common_dir: dir.join(".git"),
    };
    let usage = repo.shared().join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let now = 400 * DAY;
    let t = now - 60;
    let lines = [
        json!({"cli": "rsi", "sub": "gate", "exit": 2, "reason": "idle", "t": t}),
        json!({"cli": "rsi", "sub": "tick", "exit": 2, "reason": "paused", "t": t}),
        json!({"cli": "rsi", "sub": "check", "exit": 2, "reason": "not_checked", "t": t}),
        json!({"cli": "rsi", "sub": "tick", "exit": 2, "reason": "busy", "t": t}),
        json!({"cli": "merge", "exit": 2, "reason": "M-04:auto", "t": t}),
        json!({"cli": "merge", "exit": 2, "reason": "M-04:proceed", "t": t}),
        json!({"cli": "merge", "exit": 2, "reason": "M-04", "t": t}),
    ];
    let text = lines
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(
        usage.join(format!("{}.jsonl", super::super::date_of(t))),
        text,
    )
    .unwrap();
    let mut s = Signals::default();
    from_usage(&repo, now, &mut s);
    assert_eq!(s.count("refuse:rsi:idle", 0, now), 0);
    assert_eq!(s.count("refuse:rsi:paused", 0, now), 1);
    assert_eq!(s.count("refuse:rsi:not_checked", 0, now), 0);
    assert_eq!(s.count("refuse:rsi:busy", 0, now), 0);
    assert_eq!(s.count("refuse:merge:M-04:auto", 0, now), 0);
    assert_eq!(s.count("refuse:merge:M-04:proceed", 0, now), 0);
    // 실제 반려는 그대로 센다
    assert_eq!(s.count("refuse:merge:M-04", 0, now), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn candidates_count_only_failing_lint_codes_and_reasoned_cli_errors() {
    let dir = std::env::temp_dir().join(format!("fullops-rsi-warn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = Repo {
        root: dir.clone(),
        git_dir: dir.join(".git"),
        common_dir: dir.join(".git"),
    };
    let usage = repo.shared().join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let now = 400 * DAY;
    let t = now - 60;
    let fail = json!({"lint": {"DOC-003": 1, "SIZE-002": 1}, "errors": {"DOC-003": 1}, "passed": false, "t": t});
    let old = json!({"lint": {"OLD-1": 1}, "passed": false, "t": t});
    let mut lines = vec![fail.clone(), fail, old.clone(), old];
    for reason in ["usage", "usage", "usage", "R-02"] {
        lines.push(json!({"cli": "done", "exit": 1, "reason": reason, "t": t}));
    }
    for _ in 0..3 {
        lines.push(json!({"cli": "merge", "exit": 1, "t": t}));
        lines.push(json!({"cli": "merge", "exit": 2, "t": t}));
    }
    let text = lines
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(
        usage.join(format!("{}.jsonl", super::super::date_of(t))),
        text,
    )
    .unwrap();
    let mut s = Signals::default();
    from_usage(&repo, now, &mut s);
    let found = candidates(&s, Vec::new(), &Ledger::default(), now);
    let names: Vec<&str> = found.iter().map(|c| c.signal.as_str()).collect();
    // WARNING 코드는 빠지고, `errors`가 없는 옛 줄은 함께 찍힌 코드를 센다
    assert!(
        names.contains(&"lint:DOC-003") && names.contains(&"lint:OLD-1"),
        "{names:?}"
    );
    assert!(!names.contains(&"lint:SIZE-002"), "{names:?}");
    // 사유 없는 CLI 오류·거절은 후보가 아니고, 남은 후보에는 사유별 건수가 붙는다
    assert!(!names.iter().any(|n| n.contains("merge")), "{names:?}");
    let done = found.iter().find(|c| c.signal == "cli:done").unwrap();
    assert!(
        done.title.ends_with("(사유: R-02 1, usage 3)"),
        "{}",
        done.title
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refusal_candidates_break_down_by_case_and_positional_count() {
    let dir = std::env::temp_dir().join(format!("fullops-rsi-case-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = Repo {
        root: dir.clone(),
        git_dir: dir.join(".git"),
        common_dir: dir.join(".git"),
    };
    let usage = repo.shared().join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let now = 400 * DAY;
    let t = now - 60;
    let mut lines = Vec::new();
    for (case, args) in [("none", 1), ("none", 1), ("many", 1), ("none", 0)] {
        lines.push(json!({"cli": "merge", "exit": 2, "reason": "M-02", "case": case, "args": args, "t": t}));
    }
    // 갈래가 적히기 전의 옛 줄도 건수에는 든다
    lines.push(json!({"cli": "merge", "exit": 2, "reason": "M-02", "t": t}));
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(
        usage.join(format!("{}.jsonl", super::super::date_of(t))),
        text.join("\n"),
    )
    .unwrap();
    let mut s = Signals::default();
    from_usage(&repo, now, &mut s);
    let found = candidates(&s, Vec::new(), &Ledger::default(), now);
    let merge = found
        .iter()
        .find(|c| c.signal == "refuse:merge:M-02")
        .unwrap();
    assert_eq!(merge.count, Some(5));
    assert!(
        merge
            .title
            .ends_with("(갈래: many/인자1 1, none/인자0 1, none/인자1 2)"),
        "{}",
        merge.title
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unrecorded_recent_cycle_keeps_the_gate_busy() {
    let mut ledger = Ledger::default();
    assert_eq!(busy(&ledger, 1000), None);
    ledger.cycles.push(1000);
    assert_eq!(busy(&ledger, 1000 + 60), Some(1000));
    assert_eq!(
        busy(&ledger, 1000 + BUSY_WINDOW),
        None,
        "오래된 회차는 끝난 것으로 본다"
    );
    ledger.recorded.insert(1000);
    assert_eq!(busy(&ledger, 1000 + 60), None, "기록한 회차");
}

#[test]
fn dropped_items_with_a_note_count_as_lesson_evidence() {
    let mut i = item();
    assert!(!lesson_evidence(&i), "열린 항목");
    i.closed_at = Some(1);
    i.status = "dropped".into();
    i.note = None;
    assert!(!lesson_evidence(&i), "note 없는 dropped");
    i.note = Some("--help 탐색이라 고칠 것 없음".into());
    assert!(lesson_evidence(&i));
    i.status = "no_effect".into();
    i.note = None;
    assert!(lesson_evidence(&i));
}

fn signals(times: &[i64]) -> Signals {
    let mut s = Signals::default();
    for t in times {
        s.push("lint:E1".into(), *t, 2, || "lint E1 실패".into());
    }
    s
}

fn item() -> Item {
    Item {
        id: "RSI-1".into(),
        kind: "improve".into(),
        component: "lint".into(),
        title: String::new(),
        hypothesis: String::new(),
        done_when: String::new(),
        signal: Some("lint:E1".into()),
        status: "started".into(),
        added_at: 0,
        started_at: Some(0),
        closed_at: None,
        note: None,
        metrics: None,
        checked: None,
        waived: None,
        waiver: None,
        why: None,
        autonomous: false,
        released: None,
        released_at: None,
        landed: None,
    }
}

/// 하루에 활동 한 번, `from`일 전부터 `to`일 뒤까지(넘긴 날 = 병합한 날 = `landed`).
fn active(mut s: Signals, landed: i64, from: i64, to: i64) -> Signals {
    s.activity = (-from..to).map(|d| landed + d * DAY + 1).collect();
    s
}

/// RSI-40: 릴리스 기록이 있으면 '뒤' 창과 판정 대기가 릴리스 시각에서 시작한다. 병합과 릴리스 사이 사건·활동은 세지 않는다.
#[test]
fn the_after_window_starts_at_the_release() {
    let landed = 100 * DAY;
    let release = landed + 3 * DAY;
    let mut it = item();
    it.started_at = Some(landed);
    let before: Vec<i64> = (0..20).map(|i| landed - DAY * (i + 1)).collect();
    // 병합과 릴리스 사이 10건(옛 실행본이 낸 사건)과 릴리스 뒤 1건
    let mut events = before.clone();
    events.extend((0..10).map(|i| landed + 1 + i * 6 * 3600));
    events.push(release + DAY);
    let s = active(signals(&events), landed, 28, 15);
    let now = landed + 14 * DAY;
    let merged_only = verdict(&s, &it, landed, now);
    assert_eq!(merged_only.after, Some(11));
    assert_eq!(merged_only.since, Some(landed));
    it.released_at = Some(release);
    let j = verdict(&s, &it, landed, now);
    assert_eq!((j.after, j.since), (Some(1), Some(release)), "{j:?}");
    // 활동량도 릴리스 뒤 11일치만 센다: 기대 20·11/28
    assert!(
        (j.expected.unwrap() - 20.0 * 11.0 / 28.0).abs() < 0.5,
        "{j:?}"
    );
    // 판정 대기 7일도 릴리스부터 센다
    assert_eq!(
        verdict(&s, &it, landed, release + 6 * DAY).verdict,
        "pending"
    );
}

#[test]
fn verdict_compares_rates_per_activity_with_two_sided_noise_floor() {
    let landed = 100 * DAY;
    let now = landed + 14 * DAY;
    let mut it = item();
    it.started_at = Some(landed);
    // 기준 28일 20건, 뒤 14일 0건: 기대 10, δ = 2·√(10·1.5) ≈ 7.7
    let before: Vec<i64> = (0..20).map(|i| landed - DAY * (i + 1)).collect();
    let quiet = active(signals(&before), landed, 28, 15);
    let j = verdict(&quiet, &it, landed, now);
    assert_eq!(j.verdict, "improved", "{j:?}");
    assert!((j.expected.unwrap() - 10.0).abs() < 0.5 && j.delta.unwrap() > 7.0);
    // 뒤에도 8건: 노이즈 안
    let mut same = before.clone();
    same.extend((0..8).map(|i| landed + DAY * (i + 1)));
    assert_eq!(
        verdict(&active(signals(&same), landed, 28, 15), &it, landed, now).verdict,
        "within_noise"
    );
    // 한쪽 분산만 세던 옛 바닥(2·√10 ≈ 6.3)으로는 개선이던 차이(기대 10, 실제 3)가 이제 노이즈다
    let mut seven = before.clone();
    seven.extend((0..3).map(|i| landed + DAY * (i + 1)));
    assert_eq!(
        verdict(&active(signals(&seven), landed, 28, 15), &it, landed, now).verdict,
        "within_noise"
    );
    // 기준 8건: 0건이 되어도 바닥을 못 넘는다. 효과 없음이 아니라 기다린다
    assert_eq!(
        verdict(
            &active(signals(&before[..8]), landed, 28, 15),
            &it,
            landed,
            now
        )
        .verdict,
        "pending"
    );
    // 7일이 안 됐다
    assert_eq!(
        verdict(&quiet, &it, landed, landed + DAY).verdict,
        "pending"
    );
    // 병합 뒤 일을 쉬었다(활동 1회): 0건이어도 개선이 아니다
    let idle = active(signals(&before), landed, 28, 1);
    assert_eq!(verdict(&idle, &it, landed, now).verdict, "pending");
    // 활동 기록이 없으면 비율을 못 잡는다
    assert_eq!(
        verdict(&signals(&before), &it, landed, now).verdict,
        "pending"
    );
    // 기준 2건이던 신호가 뒤에 12건: 표본이 작아도 악화는 잡는다
    let mut worse = before[..2].to_vec();
    worse.extend((0..12).map(|i| landed + DAY * (i + 1)));
    assert_eq!(
        verdict(&active(signals(&worse), landed, 28, 15), &it, landed, now).verdict,
        "worse"
    );
    // 구현 기간(넘긴 뒤 병합 전)의 사건은 기준에 넣지 않는다
    let mut late = item();
    late.started_at = Some(landed - 5 * DAY);
    let j = verdict(&quiet, &late, landed, now);
    assert_eq!(j.before, Some(15), "{j:?}");
    // 과제당 배정이 1에서 3으로 늘면 비용 규칙에 걸린다
    let mut costly = quiet;
    costly.dispatches = vec![
        ("A".into(), landed - DAY),
        ("B".into(), landed + DAY),
        ("B".into(), landed + DAY),
        ("B".into(), landed + DAY),
    ];
    assert_eq!(verdict(&costly, &it, landed, now).verdict, "costly");
    let mut issue = item();
    issue.signal = Some("issue:7".into());
    assert_eq!(
        verdict(&signals(&before), &issue, landed, now).verdict,
        "manual"
    );
}

#[test]
fn note_lines_keep_status_and_replace_note() {
    let note = Line {
        note: Some("lead에게 넘김".into()),
        ..line(2, "note", "E1", "")
    };
    let l = Ledger::fold(&[line(1, "add", "E1", ""), note]);
    let item = l.item("E1").unwrap();
    assert_eq!(
        (item.status.as_str(), item.note.as_deref()),
        ("proposed", Some("lead에게 넘김"))
    );
    assert!(item.closed_at.is_none() && item.started_at.is_none());
}

#[test]
fn dropped_signals_count_only_events_after_closing() {
    let now = 100 * DAY;
    let mut s = signals(&[now - 3 * DAY, now - 2 * DAY]);
    let closed = now - DAY;
    let dropped = Ledger::fold(&[
        line(1, "add", "E1", ""),
        line(closed, "set", "E1", "dropped"),
    ]);
    assert!(candidates(&s, Vec::new(), &dropped, now).is_empty());
    // 닫은 뒤 새 사건이 생기면 그 사건 수로 다시 나온다
    s.push("lint:E1".into(), now - 2, 2, || "lint E1 실패".into());
    s.push("lint:E1".into(), now - 1, 2, || "lint E1 실패".into());
    let found = candidates(&s, Vec::new(), &dropped, now);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].count, Some(2));
    // 사건 수가 없는 후보(이슈)도 dropped면 빠진다
    let issue = Candidate {
        signal: "lint:E1".into(),
        kind: "fix",
        title: "이슈".into(),
        count: None,
    };
    let none = signals(&[]);
    assert!(candidates(&none, vec![issue], &dropped, now).is_empty());
}

#[test]
fn candidates_skip_held_signals_noise_and_tried_areas_when_stalled() {
    let now = 100 * DAY;
    let mut s = signals(&[now - DAY, now - 2 * DAY]);
    s.push("cli:merge".into(), now - DAY, 3, || "x".into());
    let found = candidates(&s, Vec::new(), &Ledger::default(), now);
    // cli:merge는 1건이라 바닥(3) 아래다
    assert_eq!(
        found.iter().map(|c| c.signal.as_str()).collect::<Vec<_>>(),
        ["lint:E1"]
    );
    let held = Ledger::fold(&[line(1, "add", "E1", "")]);
    assert!(candidates(&s, Vec::new(), &held, now).is_empty());
    let rejected = Ledger::fold(&[line(1, "add", "E1", ""), line(2, "set", "E1", "rejected")]);
    assert_eq!(candidates(&s, Vec::new(), &rejected, now).len(), 1);
    // 정체: lint 영역에서 세 번 실패했으면 아직 안 건드린 영역(review)만 낸다
    let mut stalled = Vec::new();
    for (n, id) in ["X1", "X2", "X3"].iter().enumerate() {
        stalled.push(line(n as i64 * 2 + 1, "add", id, ""));
        stalled.push(line(n as i64 * 2 + 2, "set", id, "rejected"));
    }
    s.push("review:src".into(), now - DAY, 2, || "r".into());
    s.push("review:src".into(), now - DAY, 2, || "r".into());
    let found = candidates(&s, Vec::new(), &Ledger::fold(&stalled), now);
    assert_eq!(
        found.iter().map(|c| c.signal.as_str()).collect::<Vec<_>>(),
        ["review:src"]
    );
}

#[test]
fn new_top_level_tests_in_an_existing_file_are_not_violations() {
    let keys = BTreeSet::new();
    let m = [('M', "crates/fullops/tests/flow.rs".to_string())];
    let head = "--- a/crates/fullops/tests/flow.rs\n+++ b/crates/fullops/tests/flow.rs\n";
    let added = format!(
        "{head}@@ -10,0 +11,6 @@\n+#[test]\n+fn new_one() {{\n+    let x = f(1);\n+    assert_eq!(x, 2);\n+}}\n+\n"
    );
    assert_eq!(violations(&m, &added, &keys).0, Vec::<String>::new());
    // 기존 함수 본문에 줄을 넣거나 지우면 계속 위반이다
    let inside = format!("{head}@@ -12,0 +13,1 @@\n+    if skip {{ return; }}\n");
    assert_eq!(violations(&m, &inside, &keys).0.len(), 1);
    let cut = format!("{head}@@ -12,1 +12,1 @@\n-    assert_eq!(x, 2);\n+    assert!(x > 0);\n");
    assert_eq!(violations(&m, &cut, &keys).0.len(), 1);
    // 닫는 괄호로 시작하거나 짝이 안 맞는 덩어리(함수 경계를 넘나든다)도 위반이다
    let shifted = format!("{head}@@ -12,0 +13,3 @@\n+}}\n+\n+fn other() {{\n");
    assert_eq!(violations(&m, &shifted, &keys).0.len(), 1);
}

#[test]
fn violations_cover_scope_tests_leak_and_complexity() {
    let changes = vec![
        ('M', ".fullops/fullops.toml".to_string()),
        ('M', "crates/x/tests/a.rs".to_string()),
        ('A', "crates/x/tests/b.rs".to_string()),
        ('M', "src/lib.rs".to_string()),
    ];
    let diff = "--- a/plugin/skills/fullops-work/SKILL.md\n+++ b/plugin/skills/fullops-work/SKILL.md\n@@ -1,0 +2,2 @@\n+KL-12 과제처럼 하면 된다.\n+이슈 #42를 따른다.\n";
    let keys: BTreeSet<String> = ["KL-12".to_string()].into();
    let (found, net) = violations(&changes, diff, &keys);
    assert_eq!(net, 2);
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found[0].contains("fullops.toml"));
    assert!(found[1].contains("tests/a.rs"));
    for path in [
        "crates/fullops/src/hook/facts_real.rs",
        "crates/fullops/src/cmd/decision.rs",
        "crates/fullops/src/approval.rs",
        "crates/fullops-store/src/turns.rs",
        "crates/fullops/src/cmd/review.rs",
        "xtask/src/dist.rs",
    ] {
        let (found, _) = violations(&[('M', path.into())], "", &keys);
        assert!(found[0].contains("보호 경로"), "{path}: {found:?}");
    }
    let clean = "+++ b/plugin/skills/x/SKILL.md\n@@ -1 +1 @@\n-옛 줄\n+새 줄\n";
    assert_eq!(
        violations(&[('M', "src/lib.rs".into())], clean, &keys),
        (Vec::new(), 0)
    );
    // 문장 끝 과제 키, 이슈 URL, 커밋 SHA, 지운 인라인 시험. 줄 수는 그대로라 복잡도 위반은 없다
    let sly = "+++ b/AGENTS.md\n@@ -1,3 +1,3 @@\n-a\n-b\n-c\n+전례는 KL-12.\n+github.com/o/r/issues/42 참고\n+커밋 3e714423abcd 처럼\n+++ b/src/lib.rs\n@@ -9 +8,0 @@\n-    #[test]\n";
    let (found, net) = violations(&[('M', "src/lib.rs".into())], sly, &keys);
    assert_eq!(net, 0);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found[3].contains("src/lib.rs"));
    // 시험을 옮기기만 했거나 색 코드·목차 링크는 걸리지 않는다
    let fine = "+++ b/AGENTS.md\n@@ -1,2 +1,2 @@\n-a\n-b\n+색은 #003D94, [목차](#3-규칙)\n+expr/2\n+++ b/src/lib.rs\n@@ -9 +9 @@\n-    #[test]\n+    #[tokio::test]\n";
    assert_eq!(violations(&[], fine, &keys), (Vec::new(), 0));
}

#[test]
fn working_tree_config_can_tighten_brakes_but_not_loosen_them() {
    let committed = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    let loose = RsiConfig {
        enabled: true,
        max_cycles_per_day: 99,
        max_consecutive_failures: 99,
        ..RsiConfig::default()
    };
    assert_eq!(tighter(Some(committed.clone()), &loose), committed);
    assert!(!tighter(Some(committed.clone()), &RsiConfig::default()).enabled);
    assert_eq!(tighter(None, &loose), loose);
}

fn agent() -> RsiConfig {
    RsiConfig {
        enabled: true,
        autonomy: RsiAutonomy::Agent,
        ..RsiConfig::default()
    }
}

/// `rsi resume --autonomy agent`가 적는 줄(`append`가 `prev`를 잇는다).
fn grant(t: i64, base: &str, sha: &str) -> Line {
    Line {
        prev: Some(GENESIS.into()),
        ..grant_line(t, base, sha)
    }
}

#[test]
fn autonomy_listens_only_to_the_committed_key() {
    let off = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    // 커밋된 값과 작업 트리 값이 모두 agent일 때만 켜진다
    assert_eq!(
        tighter(Some(agent()), &agent()).autonomy,
        RsiAutonomy::Agent
    );
    // 작업 트리에서만 켠 값(커밋 전)은 듣지 않는다
    assert_eq!(
        tighter(Some(off.clone()), &agent()).autonomy,
        RsiAutonomy::Off
    );
    // 커밋된 값을 못 읽으면 브레이크와 달리 꺼짐이다
    assert_eq!(tighter(None, &agent()).autonomy, RsiAutonomy::Off);
    // 끄는 것은 커밋 없이도 바로 듣는다
    assert_eq!(tighter(Some(agent()), &off).autonomy, RsiAutonomy::Off);
    // 기본은 꺼짐이고, 모르는 값은 설정 오류다
    assert_eq!(RsiConfig::default().autonomy, RsiAutonomy::Off);
    let parse = |v: &str| serde_json::from_value::<RsiConfig>(json!({ "autonomy": v }));
    assert_eq!(parse("agent").unwrap().autonomy, RsiAutonomy::Agent);
    assert!(parse("yolo").is_err());
}

#[test]
fn autonomy_needs_a_human_grant_bound_to_the_commit() {
    let clean = |_: &Grant| Some(false);
    let granted = Ledger::fold(&[grant(5, "main", "abc123")]);
    assert_eq!(autonomy(&agent(), &granted, "main", clean).unwrap().t, 5);
    // 설정이 꺼져 있으면 승인이 있어도 꺼짐이고 알릴 것도 없다
    let off = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    assert_eq!(autonomy(&off, &granted, "main", clean), Err(None));
    // 커밋만 있고 사람의 승인이 없다(에이전트가 스스로 커밋해 켠 경우)
    let why = |r: Result<&Grant, Option<String>>| r.unwrap_err().unwrap();
    assert!(
        why(autonomy(&agent(), &Ledger::default(), "main", clean)).contains("승인 기록이 없다")
    );
    // 승인 뒤 키 줄을 건드린 커밋(껐다가 다시 켠 경우), 다른 기본 브랜치, git 실패, 끊긴 레저는 모두 꺼짐이다
    assert!(why(autonomy(&agent(), &granted, "main", |_| Some(true))).contains("건드린 커밋"));
    assert!(why(autonomy(&agent(), &granted, "other", clean)).contains("기본 브랜치"));
    assert!(why(autonomy(&agent(), &granted, "main", |_| None)).contains("확인하지 못했다"));
    let broken = Ledger {
        broken: Some("3번째 줄".into()),
        ..Ledger::fold(&[grant(5, "main", "abc123")])
    };
    assert!(why(autonomy(&agent(), &broken, "main", clean)).contains("사슬"));
    // 승인 줄은 `resume`이 아니다: 브레이크를 풀지 않는다
    assert_eq!(granted.resumed_at, 0);
    // 브레이크만 푼 `resume`은 승인을 건드리지 않고, 끊긴 사슬을 확인한 `resume`은 그 앞의 승인을 거둔다
    let resumed = |status: &str| {
        Ledger::fold(&[grant(5, "main", "abc123"), line(6, "resume", "", status)]).grant
    };
    assert!(resumed("").is_some());
    assert_eq!(resumed("tampered"), None);
    // 사슬에 이어지지 않은 줄(사슬 앞에 끼운 줄)은 승인이 아니다
    let loose = Ledger::fold(&[grant_line(5, "main", "abc123")]);
    assert_eq!(loose.grant, None);
}

#[test]
fn autonomy_keeps_brakes_and_scope_check() {
    let cfg = agent();
    let mut lines = vec![
        grant(1, "main", "abc123"),
        line(2, "add", "RSI-1", ""),
        line(3, "add", "RSI-2", ""),
        line(4, "set", "RSI-1", "no_effect"),
        line(5, "set", "RSI-2", "regressed"),
    ];
    // 연속 실패 브레이크
    assert_eq!(
        gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
        "failures"
    );
    lines.push(line(6, "resume", "", ""));
    // 한도 대기
    lines.push(Line {
        until: Some(5000),
        ..line(7, "pause", "", "")
    });
    assert_eq!(
        gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
        "paused"
    );
    // 하루 회차 상한
    let cycles: Vec<Line> = (0..cfg.max_cycles_per_day as i64)
        .map(|t| line(t, "cycle", "", ""))
        .collect();
    assert_eq!(
        gate(&cfg, &Ledger::fold(&cycles), 10).unwrap_err().0,
        "daily_cycles"
    );
    // 작업 트리에서 상한을 풀어도 커밋된 쪽이 남는다(권한이 켜져 있어도)
    let loose = RsiConfig {
        max_tasks_per_day: 99,
        max_in_flight: 99,
        ..agent()
    };
    let kept = tighter(Some(agent()), &loose);
    assert_eq!((kept.max_tasks_per_day, kept.max_in_flight), (2, 1));
    // RSI 과제가 자기 권한 설정을 바꾸면 범위 검사 위반이다(사람 승인 필요)
    let (found, _) = violations(
        &[('M', ".fullops/fullops.toml".into())],
        "",
        &BTreeSet::new(),
    );
    assert!(found[0].contains("보호 경로"), "{found:?}");
}

#[test]
fn agent_choices_leave_their_reason_in_the_ledger() {
    let lines = [
        line(1, "add", "RSI-1", ""),
        Line {
            why: Some("사건 수가 가장 많다".into()),
            autonomy: Some("agent".into()),
            ..line(2, "set", "RSI-1", "started")
        },
        line(3, "add", "RSI-2", ""),
        Line {
            note: Some("RSI-1과 같은 원인".into()),
            autonomy: Some("agent".into()),
            ..line(4, "set", "RSI-2", "dropped")
        },
        line(5, "add", "RSI-3", ""),
        line(6, "set", "RSI-3", "started"),
        line(7, "set", "RSI-1", "adopted"),
    ];
    let l = Ledger::fold(&lines);
    let (picked, dropped, plain) = (&l.items[0], &l.items[1], &l.items[2]);
    // 닫은 뒤에도 선택 근거가 남는다
    assert_eq!(picked.why.as_deref(), Some("사건 수가 가장 많다"));
    assert!(picked.autonomous && dropped.autonomous && !plain.autonomous);
    assert!(judged(picked).contains("선택 근거: 사건 수가 가장 많다"));
    assert!(judged(dropped).contains("닫은 사유: RSI-1과 같은 원인"));
    assert_eq!(judged(plain), "");
    // 넘기는 본문: 권한이 켜졌을 때만 lead에게 묻지 말라고 적는다. 사람 승인 항목은 어느 쪽에도 남는다
    let g = Grant {
        t: 9,
        base: "main".into(),
        sha: "abc123".into(),
    };
    let (on, off) = (
        handoff_body(plain, Some(&g), None),
        handoff_body(plain, None, None),
    );
    assert!(on.contains("과제 선택 권한") && on.contains("묻지 않고"));
    assert!(!off.contains("과제 선택 권한"));
    assert!(on.contains("사람 승인: 운영 배포") && off.contains("사람 승인: 운영 배포"));
    // 권한이 켜졌을 때만 사람을 기다리지 않는다. 안전 근거 한 줄은 어느 쪽에도 있다
    assert!(on.contains("사람을 기다리지 않기") && !off.contains("사람을 기다리지 않기"));
    assert!(on.contains("--status rejected") && on.contains("리뷰 면제는 그때도 사람만"));
    assert!(on.contains("증명함/못 함") && off.contains("증명함/못 함"));
}

#[test]
fn a_worker_stands_in_for_lead_records_only_with_autonomy() {
    let clean = |_: &Grant| Some(false);
    let ledger = Ledger::fold(&[grant(5, "main", "abc123"), line(6, "add", "RSI-1", "")]);
    // 허용: 권한이 듣고, 키가 레저의 RSI 과제다(키 없는 `rsi land`도)
    assert!(may_stand_in(
        &agent(),
        &ledger,
        "main",
        Some("RSI-1"),
        clean
    ));
    assert!(may_stand_in(&agent(), &ledger, "main", None, clean));
    // 거절: 권한 꺼짐, 승인 없음, 레저에 없는 키, 끊긴 레저
    let off = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    assert!(!may_stand_in(&off, &ledger, "main", Some("RSI-1"), clean));
    let unapproved = Ledger::fold(&[line(6, "add", "RSI-1", "")]);
    assert!(!may_stand_in(&agent(), &unapproved, "main", None, clean));
    assert!(!may_stand_in(
        &agent(),
        &ledger,
        "main",
        Some("OTHER-1"),
        clean
    ));
    let broken = Ledger {
        broken: Some("3번째 줄".into()),
        ..Ledger::fold(&[grant(5, "main", "abc123"), line(6, "add", "RSI-1", "")])
    };
    assert!(!may_stand_in(&agent(), &broken, "main", None, clean));
}

#[test]
fn merge_and_release_are_delegated_only_with_autonomy() {
    let g = Grant {
        t: 9,
        base: "main".into(),
        sha: "abc123".into(),
    };
    let how = "docs/build.md의 릴리스 워크플로";
    // 권한이 꺼져 있으면 릴리스 절차가 적혀 있어도 맡기지 않는다
    let off = handoff_body(&item(), None, Some(how));
    assert!(!off.contains("병합과 릴리스") && off.contains("기본 동작 변경, 외부 공개, 시험"));
    // 켜져 있고 절차가 있으면 병합·push와 릴리스까지, 절차가 없으면 병합까지다
    let on = handoff_body(&item(), Some(&g), Some(how));
    assert!(on.contains("묻지 않고 `fullops merge RSI-1`") && on.contains(how));
    assert!(on.contains("`fullops rsi release RSI-1 --version <판> --tag <태그>`"));
    // 레포의 태그·GitHub 릴리스는 배포본이라 릴리스에 든다
    assert!(on.contains("GitHub 릴리스와 그 자산은 배포본"));
    let merge_only = handoff_body(&item(), Some(&g), None);
    assert!(merge_only.contains("병합까지만") && !merge_only.contains("rsi release"));
    // 운영 배포, 외부 공개 채널 게시, 범위 검사 위반의 면제는 그대로 사람 승인이다
    for body in [&on, &merge_only] {
        assert!(body.contains("사람 승인: 운영 배포") && body.contains("외부 공개 채널 게시"));
        assert!(body.contains("채널 게시(마켓플레이스·공지·다른 채널)"));
        assert!(body.contains("`fullops rsi check RSI-1 --decision <결정 ID>`"));
    }
    // 릴리스 절차는 커밋된 값만 듣는다: 작업 트리에서 고치거나 지운 값, 못 읽은 커밋은 없음이다
    let with = |release: Option<&str>| RsiConfig {
        release: release.map(str::to_string),
        ..agent()
    };
    let heard = |c: Option<&str>, t: Option<&str>| tighter(Some(with(c)), &with(t)).release;
    assert_eq!(heard(Some(how), Some(how)).as_deref(), Some(how));
    assert_eq!(heard(Some(how), Some("다른 절차")), None);
    assert_eq!(heard(Some(how), None), None);
    assert_eq!(heard(None, Some(how)), None);
    assert_eq!(tighter(None, &with(Some(how))).release, None);
    // 릴리스는 레저 줄로 남아 과제와 회차 기록에 나온다(판, 태그)
    let release = Line {
        t: 3,
        ev: "release".into(),
        id: Some("RSI-1".into()),
        metrics: Some(json!({ "version": "1.2.3", "tag": "v1.2.3" })),
        autonomy: Some("agent".into()),
        ..Line::default()
    };
    let l = Ledger::fold(&[line(1, "add", "RSI-1", ""), release.clone()]);
    assert_eq!(
        l.items[0].released.as_deref(),
        Some("판 1.2.3, 태그 v1.2.3")
    );
    assert_eq!(
        action(&release).unwrap(),
        "- 릴리스 RSI-1(에이전트 판단): 판 1.2.3, 태그 v1.2.3"
    );
}

#[test]
fn prune_deletion_needs_no_decision_card_only_with_autonomy() {
    let g = Grant {
        t: 9,
        base: "main".into(),
        sha: "abc123".into(),
    };
    let prune = Item {
        kind: "prune".into(),
        ..item()
    };
    let card = "지우기 전에 결정 카드로 사람 승인";
    // 권한이 꺼져 있으면 전처럼 삭제 전에 사람 승인이다
    let off = handoff_body(&prune, None, None);
    assert!(off.contains(card) && off.contains("운영 배포, 파일 삭제, 기본 동작 변경"));
    // 켜져 있으면 프루닝의 삭제만 맡긴다: 되돌릴 수 있는 레포 안 파일로 좁히고 나머지 사람 승인은 남는다
    let on = handoff_body(&prune, Some(&g), None);
    assert!(!on.contains(card) && on.contains("결정 카드 없이 지웁니다"));
    assert!(on.contains("git이 추적하는 레포 안 파일뿐") && on.contains("범위 검사가 막습니다"));
    assert!(on.contains("사람 승인: 운영 배포, 기본 동작 변경, 외부 공개 채널 게시"));
    // 프루닝이 아닌 과제의 파일 삭제는 권한이 켜져도 사람 승인이다
    let other = handoff_body(&item(), Some(&g), None);
    assert!(other.contains("운영 배포, 파일 삭제, 기본 동작 변경"));
    // 보호 경로와 기존 시험의 삭제는 어느 쪽이든 범위 검사 위반이다
    let gone = [
        ('D', "crates/fullops-core/src/rules/tool.rs".to_string()),
        ('D', "crates/fullops/tests/flow.rs".to_string()),
    ];
    assert_eq!(violations(&gone, "", &BTreeSet::new()).0.len(), 2);
}

#[test]
fn archived_tasks_still_count_as_dispatches_and_rework() {
    let task: ArchivedTask = serde_json::from_value(json!({
        "key": "KL-1", "role": "dev", "sha": null, "received_at": 50, "landed_at": 60,
        "dispatches": [
            {"purpose": "build", "started_at": 10, "reason": null},
            {"purpose": "fix", "started_at": 20, "reason": "conflict"},
            {"purpose": "fix", "started_at": 30, "reason": "limit"},
            {"purpose": "build", "started_at": 40, "reason": null, "sub": true},
        ],
        "failed": [15, 25],
    }))
    .unwrap();
    let mut s = Signals::default();
    from_archive(&[task], &mut s);
    // 하위 배정은 세지 않고, 외부 요인(limit)은 신호로 내지 않는다
    assert_eq!(s.exposure(0, 100), 3);
    assert_eq!(s.cost(0, 100), Some(3.0));
    assert_eq!(s.count("rework:dev", 0, 100), 2);
    assert_eq!(s.count("reassign:conflict", 0, 100), 1);
    assert_eq!(s.count("reassign:limit", 0, 100), 0);
    // 병합 전에 받은 실패 보고도 병합 뒤에 센다
    assert_eq!(s.count("failed:dev", 0, 100), 2);
}

#[test]
fn repeated_check_is_not_recorded_twice_and_waiver_names_who_answered() {
    let mut lines = vec![line(1, "add", "RSI-1", "")];
    let c = Check {
        sha: "abc".into(),
        base: "def".into(),
        violations: vec!["보호 경로 변경: x".into()],
        guide_net: 0,
        waived: false,
        carried: None,
    };
    assert!(!c.recorded(Ledger::fold(&lines).item("RSI-1").unwrap()));
    lines.push(Line {
        t: 2,
        ev: "check".into(),
        id: Some("RSI-1".into()),
        metrics: Some(json!({"sha": "abc", "base": "def"})),
        ..Line::default()
    });
    let ledger = Ledger::fold(&lines);
    let item = ledger.item("RSI-1").unwrap();
    assert!(c.recorded(item));
    // 수정본(다른 SHA)은 새 줄이다
    let fixed = Check {
        sha: "fff".into(),
        ..c.clone()
    };
    assert!(!fixed.recorded(item));

    let decision = |by: Value, via: Value| -> fullops_core::model::Decision {
        serde_json::from_value(json!({
            "id": "D001", "status": "answered", "key": "RSI-1", "question": "q",
            "asked_at": 1, "origin": "user", "sha": null, "expires_at": null,
            "answer": "진행", "decided_by": by, "via": via, "closed_at": 2,
        }))
        .unwrap()
    };
    assert_eq!(
        approver(&decision(json!("kim"), json!("user"))).as_deref(),
        Some("kim")
    );
    // `--by` 없이 답했으면 답이 들어온 길을 적는다. 그것도 없으면 면제하지 않는다
    assert_eq!(
        approver(&decision(Value::Null, json!("user"))).as_deref(),
        Some("user")
    );
    assert_eq!(approver(&decision(json!(" "), Value::Null)), None);
}

#[test]
fn similar_catches_reworded_hypotheses_only() {
    let a = "lint E1 실패는 스킬 문서가 형식을 안 알려 줘서 생긴다";
    assert!(similar(
        a,
        "lint E1 실패는 스킬문서가 형식을 안 알려줘서 생긴다."
    ));
    assert!(!similar(
        a,
        "리뷰 지적은 handover에 완료 조건이 없어서 생긴다"
    ));
    assert!(!similar("", ""));
}

#[test]
fn ledger_folds_lessons_checks_and_dreams() {
    let lesson = |t: i64, id: &str, text: Option<&str>, ev: &[&str], status: Option<&str>| Line {
        t,
        ev: "lesson".into(),
        id: Some(id.into()),
        title: text.map(str::to_string),
        evidence: (!ev.is_empty()).then(|| ev.iter().map(|e| e.to_string()).collect()),
        status: status.map(str::to_string),
        ..Line::default()
    };
    let mut lines = vec![
        line(1, "add", "RSI-1", ""),
        line(2, "cycle", "", ""),
        lesson(3, "L-1", Some("하나"), &["RSI-1", "RSI-2"], None),
        lesson(4, "L-2", Some("둘"), &["RSI-1", "RSI-2", "RSI-3"], None),
        line(5, "dream", "", ""),
        line(6, "cycle", "", ""),
        lesson(7, "L-1", None, &[], Some("archived")),
    ];
    lines.push(Line {
        t: 8,
        ev: "check".into(),
        id: Some("RSI-1".into()),
        metrics: Some(json!({"sha": "abc", "base": "def"})),
        ..Line::default()
    });
    lines.push(Line {
        t: 9,
        ev: "waive".into(),
        id: Some("RSI-1".into()),
        metrics: Some(json!({"sha": "abc"})),
        ..Line::default()
    });
    let l = Ledger::fold(&lines);
    assert_eq!(l.last_dream, 5);
    assert_eq!(l.cycles_since(l.last_dream + 1), 1);
    // 보관으로 내린 교훈은 글과 근거를 지킨 채 색인에서 빠진다
    let active: Vec<&str> = l.active_lessons().iter().map(|x| x.id.as_str()).collect();
    assert_eq!(active, ["L-2"]);
    assert_eq!(l.lessons[0].text, "하나");
    assert!(l.cited("RSI-2") && !l.cited("RSI-9"));
    let item = l.item("RSI-1").unwrap();
    assert_eq!(item.checked, Some(("abc".into(), "def".into())));
    assert_eq!(item.waived.as_deref(), Some("abc"));
    // 근거가 많은 교훈이 색인 앞이다. 넘친 뒤쪽이 보관 후보다
    let many: Vec<Line> = (0..LESSON_MAX + 2)
        .map(|n| {
            let ev: Vec<&str> = ["RSI-1", "RSI-2", "RSI-3"][..2 + usize::from(n == 5)].to_vec();
            lesson(n as i64, &format!("L-{n}"), Some("글"), &ev, None)
        })
        .collect();
    let l = Ledger::fold(&many);
    let order = l.active_lessons();
    assert_eq!(order[0].id, "L-5");
    let overflow: Vec<&str> = order
        .iter()
        .skip(LESSON_MAX)
        .map(|x| x.id.as_str())
        .collect();
    assert_eq!(overflow, ["L-1", "L-0"]);
}

fn seen(lines: &[Line]) -> Seen {
    let text = "schema = 2\napplied_version = \"2.6.0\"\nmode = \"coor\"\nrouting = \"legacy\"\ntest_level = \"lite\"\nparallel = \"on\"\n\n[git]\nbase = \"main\"\n\n[roles.dev]\nbranch = \"fullops/dev\"\nkind = \"worker\"\n";
    let nowhere = PathBuf::from("fullops-rsi-test-nowhere");
    Seen {
        repo: Repo {
            root: nowhere.clone(),
            git_dir: nowhere.clone(),
            common_dir: nowhere,
        },
        config: fullops_store::parse_config(text).expect("valid"),
        state: State::default(),
        rows: Vec::new(),
        plan_keys: ["RSI-1".to_string(), "RSI-2".to_string()].into(),
        ledger: Ledger::fold(lines),
        signals: Signals::default(),
    }
}

#[test]
fn dream_marks_duplicates_stale_candidates_and_unfounded_lessons() {
    let now = 100 * DAY;
    let closed = |t: i64, id: &str, status: &str| Line {
        note: Some("왜".into()),
        metrics: Some(json!({"verdict": "within_noise", "before": 9})),
        ..line(t, "set", id, status)
    };
    let mut lines = vec![
        // RSI-1·RSI-2: 넘겼고 판정이 끝났고 PLANS.md에 있다. 같은 구성요소·같은 결과
        line(1, "add", "RSI-1", ""),
        line(2, "set", "RSI-1", "started"),
        closed(3, "RSI-1", "no_effect"),
        line(4, "add", "RSI-2", ""),
        line(5, "set", "RSI-2", "started"),
        closed(6, "RSI-2", "no_effect"),
        // RSI-3: 넘겼다고 적혔지만 원본 기록 어디에도 없다
        line(7, "add", "RSI-3", ""),
        line(8, "set", "RSI-3", "started"),
        closed(9, "RSI-3", "no_effect"),
        // RSI-4: 46일째 열린 제안. RSI-5: RSI-1과 가설이 같은 열린 제안
        line(now - 46 * DAY, "add", "RSI-4", ""),
        line(now - DAY, "add", "RSI-5", ""),
    ];
    lines.last_mut().unwrap().hypothesis = Some("가설 RSI-1".into());
    lines[9].hypothesis = Some("전혀 다른 이야기".into());
    let v = seen(&lines);
    let (work, overflow) = dream_work(&v, &[], now);
    assert!(overflow.is_empty());
    assert_eq!(work["duplicates"][0]["id"], "RSI-5");
    assert_eq!(work["duplicates"][0]["of"], "RSI-1");
    assert_eq!(work["stale"][0]["id"], "RSI-4");
    assert_eq!(work["promote"].as_array().unwrap().len(), 1, "{work}");
    assert_eq!(work["promote"][0]["evidence"], json!(["RSI-1", "RSI-2"]));
    assert_eq!(work_count(&work, &overflow), 3);
    // 교훈: 근거가 확인된 것은 조용하고, 원본 기록에 없는 과제를 든 것은 표시된다
    let lesson = |id: &str, ev: [&str; 2]| Line {
        t: 50,
        ev: "lesson".into(),
        id: Some(id.into()),
        title: Some("글".into()),
        evidence: Some(ev.iter().map(|e| e.to_string()).collect()),
        ..Line::default()
    };
    lines.push(lesson("L-1", ["RSI-1", "RSI-2"]));
    lines.push(lesson("L-2", ["RSI-1", "RSI-3"]));
    let (work, _) = dream_work(&seen(&lines), &[], now);
    let unfounded = work["unfounded"].as_array().unwrap();
    assert_eq!(unfounded.len(), 1, "{work}");
    assert_eq!(unfounded[0]["id"], "L-2");
    assert!(
        unfounded[0]["problems"][0]
            .as_str()
            .unwrap()
            .contains("RSI-3")
    );
    // 교훈이 근거로 든 과제는 다시 후보로 내지 않는다
    assert!(work["promote"].as_array().unwrap().is_empty());
    assert!(work["premises"].as_array().unwrap().is_empty());
}

#[test]
fn dream_names_premises_of_repeated_failures_on_one_signal() {
    let same = |t: i64, ev: &str, id: &str, status: &str| Line {
        signal: Some("lint:E1".into()),
        ..line(t, ev, id, status)
    };
    let lines = vec![
        same(1, "add", "RSI-1", ""),
        same(2, "set", "RSI-1", "rejected"),
        same(3, "add", "RSI-2", ""),
        same(4, "set", "RSI-2", "no_effect"),
        // 다른 신호의 실패와 같은 신호의 채택은 묶지 않는다
        line(5, "add", "RSI-3", ""),
        line(6, "set", "RSI-3", "rejected"),
        same(7, "add", "RSI-4", ""),
        same(8, "set", "RSI-4", "adopted"),
    ];
    let (work, _) = dream_work(&seen(&lines), &[], 100 * DAY);
    let premises = work["premises"].as_array().unwrap();
    assert_eq!(premises.len(), 1, "{work}");
    assert_eq!(premises[0]["signal"], "lint:E1");
    assert_eq!(premises[0]["evidence"], json!(["RSI-1", "RSI-2"]));
}

/// `append`가 쓰는 대로 사슬을 이은 레저 글.
fn chained(lines: &[Line]) -> String {
    let mut text = String::new();
    for line in lines {
        let line = Line {
            prev: Some(tip(&text)),
            ..line.clone()
        };
        text.push_str(&serde_json::to_string(&line).unwrap());
        text.push('\n');
    }
    text
}

#[test]
fn chain_break_finds_edited_removed_inserted_and_cut_lines() {
    let lines = [
        line(1, "add", "RSI-1", ""),
        line(2, "cycle", "", ""),
        Line {
            until: Some(999),
            ..line(3, "pause", "", "")
        },
    ];
    let text = chained(&lines);
    let head = tip(&text);
    assert_eq!(chain_break(&text, Some(&head)), None);
    assert_eq!(chain_break(&text, Some(&format!("{head}\n"))), None);
    assert_eq!(chain_break("", None), None);
    let rows: Vec<&str> = text.lines().collect();
    let join = |rows: &[&str]| rows.iter().map(|r| format!("{r}\n")).collect::<String>();
    // 가운데 줄을 고치거나 지우면 그 다음 줄에서, 손으로 쓴 줄을 끼우면 그 줄에서 끊긴다
    let edited = text.replace("\"ev\":\"cycle\"", "\"ev\":\"resume\"");
    assert_eq!(
        chain_break(&edited, Some(&head)).as_deref(),
        Some("3번째 줄")
    );
    let removed = join(&[rows[0], rows[2]]);
    assert_eq!(
        chain_break(&removed, Some(&head)).as_deref(),
        Some("2번째 줄")
    );
    let forged = join(&[rows[0], rows[1], "{\"t\":9,\"ev\":\"resume\"}", rows[2]]);
    assert_eq!(
        chain_break(&forged, Some(&head)).as_deref(),
        Some("3번째 줄")
    );
    // 끝 줄(대기)을 잘라 내면 사슬은 맞아도 `ledger.head`와 어긋난다. head를 지워도 같다
    let cut = join(&rows[..2]);
    assert!(chain_break(&cut, Some(&head)).is_some_and(|at| at.contains("ledger.head")));
    assert!(chain_break(&text, None).is_some());
    // 사람이 `resume`하면 그 앞의 끊김은 확인한 것으로 본다. 그 뒤에 또 끊기면 다시 잡는다
    let mut fixed = removed.clone();
    let resume = Line {
        prev: Some(tip(&fixed)),
        ..line(4, "resume", "", "")
    };
    fixed.push_str(&format!("{}\n", serde_json::to_string(&resume).unwrap()));
    assert_eq!(chain_break(&fixed, Some(&tip(&fixed))), None);
    let again = format!("{fixed}{{\"t\":5,\"ev\":\"cycle\"}}\n");
    assert_eq!(
        chain_break(&again, Some(&tip(&again))).as_deref(),
        Some("4번째 줄")
    );

    // 2.6.0의 사슬 없는 레저는 그대로 받고, 2.7.0이 처음 이은 줄부터 본다
    let old = "{\"t\":1,\"ev\":\"add\",\"id\":\"RSI-1\"}\n{\"t\":2,\"ev\":\"cycle\"}\n";
    assert_eq!(chain_break(old, None), None);
    let first = Line {
        prev: Some(tip(old)),
        ..line(3, "cycle", "", "")
    };
    let mixed = format!("{old}{}\n", serde_json::to_string(&first).unwrap());
    assert_eq!(chain_break(&mixed, Some(&tip(&mixed))), None);
    let legacy_after = format!("{mixed}{{\"t\":4,\"ev\":\"cycle\"}}\n");
    assert!(chain_break(&legacy_after, Some(&tip(&legacy_after))).is_some());
    // 사슬 줄을 모두 잘라 내 2.6.0 레저처럼 보이게 하거나 레저를 통째로 지워도 남은 head와 어긋난다
    assert!(chain_break(old, Some(&tip(&mixed))).is_some());
    assert!(chain_break("", Some(&tip(&mixed))).is_some());

    // 끊긴 레저는 브레이크다
    let cfg = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    let broken = Ledger {
        broken: Some("2번째 줄".into()),
        ..Ledger::default()
    };
    assert_eq!(gate(&cfg, &broken, 10).unwrap_err().0, "tampered");
}

/// 풀린 Run은 `coordinator`가 비어 있다. 그 Run이 더 늦게 열렸어도 lead가 맡은 Run의 주소를 쓴다.
#[test]
fn lead_address_skips_runs_nobody_holds() {
    let state = |held: &str| {
        let runs = json!([
            {"id": "run_1", "owner": "lead", "coordinator": held,
                "opened_at": 1, "closed_at": null},
            {"id": "run_2", "owner": "lead", "coordinator": null, "released": 5,
                "opened_at": 2, "closed_at": null},
        ]);
        State {
            runs: serde_json::from_value(runs).expect("runs"),
            ..State::default()
        }
    };
    let fixed = RsiConfig {
        lead: Some("term_fixed".into()),
        ..RsiConfig::default()
    };
    for (held, want) in [("term_lead", "term_lead"), ("", "term_fixed")] {
        let to = lead_address(&state(held), &fixed);
        assert_eq!(to.as_deref(), Some(want));
    }
}

#[test]
fn handoff_goes_to_open_lead_run_then_fixed_address_and_idles_without_either() {
    let fixed = RsiConfig {
        lead: Some("term_fixed".into()),
        ..RsiConfig::default()
    };
    let run = |closed: Option<i64>| State {
        runs: vec![
            serde_json::from_value(json!({
                "id": "run_1", "owner": "lead", "coordinator": "abc",
                "opened_at": 1, "closed_at": closed,
            }))
            .expect("run"),
        ],
        ..State::default()
    };
    // 열린 lead Run이 먼저, 닫혔으면 `[rsi] lead`, 둘 다 없으면 모른다
    assert_eq!(
        lead_address(&run(None), &fixed).as_deref(),
        Some("orca_session_id:abc")
    );
    assert_eq!(
        lead_address(&run(Some(2)), &fixed).as_deref(),
        Some("term_fixed")
    );
    assert_eq!(lead_address(&run(Some(2)), &RsiConfig::default()), None);
    // 커밋된 주소가 작업 트리 값보다 먼저다
    let tree = RsiConfig {
        lead: Some("term_tree".into()),
        ..RsiConfig::default()
    };
    assert_eq!(tighter(Some(fixed.clone()), &tree).lead, fixed.lead);
    assert_eq!(tighter(Some(RsiConfig::default()), &tree).lead, tree.lead);
    // 넘길 곳이 없어도 판정할 진행 중 과제가 있으면 회차를 연다
    let proposed = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
    assert!(idle(false, &proposed));
    assert!(!idle(true, &proposed));
    let started = Ledger::fold(&[
        line(1, "add", "RSI-1", ""),
        line(2, "set", "RSI-1", "started"),
    ]);
    assert!(!idle(false, &started));
}

#[test]
fn embedded_asset_copies_are_upstream_and_held_signals_show_their_count() {
    let repo = seen(&[]).repo;
    assert!(embedded(&repo, "templates/handover.md"));
    assert!(embedded(&repo, ".fullops\\templates\\handover.md"));
    assert!(!embedded(&repo, "lint"));
    assert!(!embedded(&repo, ".fullops/guide/project.md"));
    let now = 20 * DAY;
    let s = signals(&[now - DAY, now - 2 * DAY, now - 15 * DAY]);
    assert_eq!(
        held(Some("lint:E1"), &s, now),
        " (신호 lint:E1 최근 14일 2회)"
    );
    assert_eq!(held(None, &s, now), "");
}

#[test]
fn session_commands_cannot_release_brakes() {
    let cfg = RsiConfig {
        enabled: true,
        ..RsiConfig::default()
    };
    let pause = |t, until| Line {
        until: Some(until),
        ..line(t, "pause", "", "")
    };
    // 짧은 대기로 덮어써도 긴 대기가 남는다. 푸는 것은 `resume`뿐이다
    let mut lines = vec![pause(1, 5000), pause(2, 100)];
    assert_eq!(Ledger::fold(&lines).paused_until, Some(5000));
    assert_eq!(
        gate(&cfg, &Ledger::fold(&lines), 200).unwrap_err().0,
        "paused"
    );
    lines.push(line(3, "resume", "", ""));
    assert!(gate(&cfg, &Ledger::fold(&lines), 200).is_ok());

    // 실패로 닫은 과제를 `reverted`로 고쳐 적어도 연속 실패 수는 줄지 않는다
    let mut lines = vec![
        line(1, "add", "RSI-1", ""),
        line(2, "add", "RSI-2", ""),
        line(3, "set", "RSI-1", "no_effect"),
        line(4, "set", "RSI-2", "regressed"),
    ];
    assert_eq!(Ledger::fold(&lines).streak(), 2);
    lines.push(line(5, "set", "RSI-2", "reverted"));
    assert_eq!(Ledger::fold(&lines).streak(), 2);
    assert_eq!(
        gate(&cfg, &Ledger::fold(&lines), 10).unwrap_err().0,
        "failures"
    );
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// 커밋 하나가 있는 임시 git 레포(기본 브랜치 `main`).
fn git_repo(name: &str) -> Repo {
    let dir = std::env::temp_dir().join(format!("fullops-rsi-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".fullops")).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    for pair in ["user.name=t", "user.email=t@t", "commit.gpgsign=false"] {
        let (k, v) = pair.split_once('=').unwrap();
        git(&dir, &["config", k, v]);
    }
    commit(&dir, ".fullops/fullops.toml", CONFIG);
    Repo {
        root: dir.clone(),
        git_dir: dir.join(".git"),
        common_dir: dir.join(".git"),
    }
}

const CONFIG: &str = "schema = 2\napplied_version = \"2.8.0\"\nmode = \"coor\"\nrouting = \"legacy\"\ntest_level = \"lite\"\nparallel = \"on\"\n\n[git]\nbase = \"main\"\nremote = \"origin\"\n\n[roles.dev]\nbranch = \"fullops/dev\"\nkind = \"worker\"\n";

fn commit(dir: &std::path::Path, path: &str, text: &str) -> String {
    std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
    std::fs::write(dir.join(path), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", path]);
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn a_waiver_carries_to_a_fix_round_that_leaves_the_waived_path_alone() {
    let repo = git_repo("carry");
    let a = commit(
        &repo.root,
        "tests/test_a.py",
        "def test_a():\n    assert 1\n",
    );
    let b = commit(&repo.root, "src/b.py", "x = 1\n");
    let v = "기존 시험 변경(M): tests/test_a.py(시험은 더하기만 한다)".to_string();
    let mut item = item();
    item.waived = Some(a.clone());
    item.waiver = Some(("D001".into(), vec![v.clone()]));
    let check = |sha: &str, violations: Vec<String>| Check {
        sha: sha.into(),
        base: a.clone(),
        violations,
        guide_net: 0,
        waived: false,
        carried: None,
    };
    // 위반 경로가 면제한 SHA 그대로면 이어 받는다
    let got = carry_waiver(&repo, &item, check(&b, vec![v.clone()]));
    assert_eq!(
        (got.waived, got.carried),
        (
            true,
            Some(Carried {
                decision: "D001".into(),
                sha: a.clone()
            })
        )
    );
    // 그 경로를 다시 바꿨거나 면제하지 않은 위반이 있으면 다시 막는다
    let c = commit(&repo.root, "tests/test_a.py", "def test_a():\n    pass\n");
    let got = carry_waiver(&repo, &item, check(&c, vec![v.clone()]));
    assert_eq!((got.waived, got.carried), (false, None));
    let other = "보호 경로 변경: .github/ci.yml(사람 승인 필요)".to_string();
    let got = carry_waiver(&repo, &item, check(&b, vec![v, other]));
    assert!(!got.waived);
    let _ = std::fs::remove_dir_all(&repo.root);
}

#[test]
fn a_direct_check_skips_commits_of_another_task_finished_in_between() {
    let repo = git_repo("others");
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    let at = |msg: &str, path: &str, text: &str| {
        commit(&repo.root, path, text);
        git(&repo.root, &["commit", "-q", "--amend", "-m", msg]);
        git(&repo.root, &["rev-parse", "HEAD"])
    };
    // 그 사이 다른 과제가 시작부터 완료 기록까지 끝났다
    let other = at(
        "install: 옛 실행본 정리 (UP-X)",
        "tests/test_b.py",
        "def test_b():\n    pass\n",
    );
    let log = format!("---\nkey: UP-X\nbase: {base}\n---\n# UP-X\n");
    let record = at(
        "fullops: 완료 기록 UP-X (dev)",
        ".fullops/tasks/UP-X/dev.r0.md",
        &log,
    );
    // 완료 기록 뒤 rebase로 SHA만 바뀌었다(같은 패치)
    git(
        &repo.root,
        &[
            "commit",
            "-q",
            "--amend",
            "--no-edit",
            "--date=2001-01-01T00:00:00",
        ],
    );
    let (before, record) = (record, git(&repo.root, &["rev-parse", "HEAD"]));
    assert_ne!(before, record);
    let mine = at("wait: 알림 (RSI-1)", "src/w.py", "x = 1\n");
    let git_cli = GitCli::cli(repo.root.clone());
    let state = recorded("UP-X", &before);
    let others = other_tasks(&repo, &git_cli, &state, "RSI-1", &base, &mine).unwrap();
    assert_eq!(others, BTreeSet::from([other, record]));
    // 자기 완료 기록은 빼지 않는다
    assert!(
        other_tasks(&repo, &git_cli, &state, "UP-X", &base, &mine)
            .unwrap()
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&repo.root);
}

/// `key`의 dev 직접 작업 완료 기록이 `sha`에 있는 상태.
fn recorded(key: &str, sha: &str) -> State {
    let mut state = State::default();
    state.completions.push(Completion {
        id: MessageId::new(format!("direct:{}", &sha[..12])).unwrap(),
        dispatch: None,
        key: Some(TaskKey::new(key).unwrap()),
        role: Some(fullops_core::model::RoleId::new("dev").unwrap()),
        branch: None,
        sha: Some(fullops_core::model::Sha::new(sha).unwrap()),
        sha_source: None,
        direct: true,
        outcome: WorkOutcome::Succeeded,
        received_at: 0,
        hold: None,
        released_hold: None,
        landed_at: None,
        drift: None,
        extra: Default::default(),
    });
    state
}

#[test]
fn a_forged_completion_record_commit_still_counts_as_this_task() {
    let repo = git_repo("forged");
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    let at = |msg: &str, path: &str, text: &str| {
        commit(&repo.root, path, text);
        git(&repo.root, &["commit", "-q", "--amend", "-m", msg]);
        git(&repo.root, &["rev-parse", "HEAD"])
    };
    let log = |key: &str| format!("---\nkey: {key}\nbase: {base}\n---\n# {key}\n");
    at(
        "tests 고침",
        "tests/test_b.py",
        "def test_b():\n    assert True\n",
    );
    // 없는 키의 완료 기록, 기록과 다른 SHA의 완료 기록
    let ghost = at(
        "fullops: 완료 기록 UP-GHOST (dev)",
        ".fullops/tasks/UP-GHOST/dev.r0.md",
        &log("UP-GHOST"),
    );
    let fake = at(
        "fullops: 완료 기록 UP-X (dev)",
        ".fullops/tasks/UP-X/dev.r0.md",
        &log("UP-X"),
    );
    let mine = at("wait: 알림 (RSI-1)", "src/w.py", "x = 1\n");
    let git_cli = GitCli::cli(repo.root.clone());
    // UP-X의 기록은 다른 SHA(ghost)를 가리킨다
    let state = recorded("UP-X", &ghost);
    assert_ne!(ghost, fake);
    assert!(
        other_tasks(&repo, &git_cli, &state, "RSI-1", &base, &mine)
            .unwrap()
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&repo.root);
}

#[test]
fn item_text_shows_a_closed_item_and_its_events() {
    let item = Ledger::fold(&[
        Line {
            t: 1,
            ev: "add".into(),
            id: Some("RSI-9".into()),
            kind: Some("improve".into()),
            component: Some("rsi".into()),
            title: Some("제목".into()),
            hypothesis: Some("가설".into()),
            done_when: Some("조건".into()),
            ..Line::default()
        },
        Line {
            t: 2,
            ev: "set".into(),
            id: Some("RSI-9".into()),
            status: Some("dropped".into()),
            note: Some("이유".into()),
            ..Line::default()
        },
    ])
    .item("RSI-9")
    .cloned()
    .unwrap();
    let events = [Line {
        t: 2,
        ev: "set".into(),
        status: Some("dropped".into()),
        note: Some("이유".into()),
        ..Line::default()
    }];
    let text = item_text(&item, &events);
    assert!(
        text.starts_with("RSI-9 [dropped] 제목 (improve, rsi)"),
        "{text}"
    );
    assert!(
        text.contains("메모: 이유") && text.ends_with("- 2 set | dropped | 이유"),
        "{text}"
    );
}

#[test]
fn direct_dev_check_compares_against_the_handover_base() {
    // dev 직접 작업의 완료 SHA는 기본 브랜치 위에 있다: merge-base로는 범위가 비어 보호 경로 변경을 놓친다
    let repo = git_repo("direct");
    let base = git(&repo.root, &["rev-parse", "HEAD"]);
    // 그 사이 당겨 온 다른 PR의 병합은 이 과제의 변경이 아니다
    git(&repo.root, &["checkout", "-q", "-b", "other"]);
    commit(&repo.root, ".github/ci.yml", "on: push\n");
    git(&repo.root, &["checkout", "-q", "main"]);
    git(
        &repo.root,
        &["merge", "-q", "--no-ff", "-m", "merge", "other"],
    );
    commit(
        &repo.root,
        ".fullops/fullops.toml",
        &format!("{CONFIG}\n[rsi]\nenabled = true\n"),
    );
    let log = format!("---\nkey: RSI-1\nbase: {base}\n---\n# RSI-1\n");
    let sha = commit(&repo.root, ".fullops/tasks/RSI-1/dev.r0.md", &log);
    let mut state = State::default();
    state.completions.push(
        serde_json::from_value(json!({
            "id": "direct:abc", "key": "RSI-1", "role": "dev", "sha": sha, "direct": true,
            "outcome": "succeeded", "received_at": 1,
        }))
        .expect("완료 기록"),
    );
    let config = fullops_store::parse_config(CONFIG).expect("valid");
    let ledger = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
    let item = ledger.item("RSI-1").unwrap();
    let c = check(&repo, &config, &state, &BTreeSet::new(), item).expect("검사");
    assert_eq!(c.base, base);
    assert_eq!(c.violations.len(), 1, "{c:?}");
    assert!(c.violations[0].contains("fullops.toml"), "{c:?}");
    let _ = std::fs::remove_dir_all(&repo.root);
}

#[test]
fn committed_rsi_follows_the_tracking_ref_when_local_base_is_behind() {
    let repo = git_repo("behind");
    let config = fullops_store::parse_config(CONFIG).expect("valid");
    let old = git(&repo.root, &["rev-parse", "HEAD"]);
    let new = commit(
        &repo.root,
        ".fullops/fullops.toml",
        &format!("{CONFIG}\n[rsi]\nenabled = true\n"),
    );
    // 원격에는 새 커밋이 있고 로컬 main은 그 앞에 머문다(fetch만 하고 당기지 않은 체크아웃)
    git(
        &repo.root,
        &["update-ref", "refs/remotes/origin/main", &new],
    );
    git(&repo.root, &["reset", "-q", "--hard", &old]);
    assert_eq!(base_ref(&repo, &config), "refs/remotes/origin/main");
    assert!(committed(&repo, &config).expect("커밋된 값").enabled);
    // 로컬이 앞서거나 갈라지면 로컬을 읽는다
    commit(&repo.root, "x.txt", "x");
    assert_eq!(base_ref(&repo, &config), "refs/heads/main");
    assert!(!committed(&repo, &config).expect("커밋된 값").enabled);
    let _ = std::fs::remove_dir_all(&repo.root);
}

/// 뒤처진 로컬 때문에 섞인 남의 변경만 빠지고, 이 과제의 위반은 어느 경우에도 남는다.
#[test]
fn pending_check_skips_only_trunk_commits_from_before_the_task() {
    const TRACKING: &str = "refs/remotes/origin/main";
    let repo = git_repo("fork-point");
    let root = repo.root.clone();
    let config = fullops_store::parse_config(CONFIG).expect("valid");
    let ledger = Ledger::fold(&[line(1, "add", "RSI-1", "")]);
    let mut item = ledger.item("RSI-1").unwrap().clone();
    let found = |item: &Item, sha: &str| {
        let mut state = State::default();
        state.completions.push(
            serde_json::from_value(json!({
                "id": "m1", "key": "RSI-1", "role": "dev", "sha": sha,
                "outcome": "succeeded", "received_at": 1,
            }))
            .expect("완료 기록"),
        );
        let c = check(&repo, &config, &state, &BTreeSet::new(), item).expect("검사");
        let has = |name: &str| c.violations.iter().any(|v| v.contains(name));
        (has("others.yml"), has("RSI-1.yml"))
    };
    let at = |name: &str, sha: &str| git(&root, &["update-ref", name, sha]);
    let old = git(&root, &["rev-parse", "HEAD"]);
    // 과제를 시작하기 전에 남의 변경이 원격 main에 들어갔고, 과제는 그 위에서 갈라졌다
    git(&root, &["checkout", "-q", "-b", "task"]);
    commit(&root, ".github/workflows/others.yml", "a: 1\n");
    let amend = std::process::Command::new("git")
        .current_dir(&root)
        .env("GIT_COMMITTER_DATE", "1500000000 +0000")
        .args(["commit", "-q", "--amend", "--no-edit"])
        .status();
    assert!(amend.unwrap().success());
    let others = git(&root, &["rev-parse", "HEAD"]);
    let clean = commit(&root, "src/a.rs", "fn a() {}\n");
    let bad = commit(&root, ".github/workflows/RSI-1.yml", "b: 1\n");
    let more = commit(&root, "src/b.rs", "fn b() {}\n");

    item.started_at = Some(1_600_000_000);
    // 원격 ref가 없다: 로컬과 견준다
    assert_eq!(found(&item, &clean), (true, false));
    // 로컬이 뒤처졌다: 남의 변경은 빠지고 이 과제의 위반은 남는다
    at(TRACKING, &others);
    assert_eq!(found(&item, &clean), (false, false));
    assert_eq!(found(&item, &bad), (false, true));
    // 시작하지 않은 과제는 전처럼 로컬과 견준다
    let mut proposed = item.clone();
    proposed.started_at = None;
    assert_eq!(found(&proposed, &clean), (true, false));
    // 이미 원격에 들어간 과제: 전부(fast-forward)이든 일부만이든 위반이 남는다
    at(TRACKING, &bad);
    assert_eq!(found(&item, &bad), (false, true));
    assert_eq!(found(&item, &more), (false, true));
    // 시작 시각보다 앞선 커밋이라도 과제 키가 있으면 건너뛰지 않는다
    let mut late = item.clone();
    late.started_at = Some(i64::MAX);
    assert_eq!(found(&late, &more), (false, true));
    // 병합 커밋으로 들어갔고, 그 원격을 당긴 뒤 이어서 커밋했다
    git(&root, &["checkout", "-q", "--detach", &others]);
    git(&root, &["merge", "-q", "--no-ff", "-m", "Merge", &bad]);
    at(TRACKING, "HEAD");
    assert!(found(&item, &bad).1);
    assert!(found(&item, &more).1);
    let pulled = commit(&root, "src/c.rs", "fn c() {}\n");
    assert_eq!(found(&item, &pulled), (false, true));
    git(&root, &["checkout", "-q", "task"]);
    git(&root, &["merge", "-q", "--no-ff", "-m", "Pull", TRACKING]);
    let pulled = commit(&root, "src/c.rs", "fn c() {}\n");
    assert_eq!(found(&item, &pulled), (false, true));
    // 로컬이 앞섰거나 갈라졌다: 로컬과의 갈림점이다
    at("refs/heads/main", &others);
    at(TRACKING, &old);
    assert_eq!(found(&item, &bad), (false, true));
    git(&root, &["checkout", "-q", "--detach", &old]);
    let apart = commit(&root, "y.txt", "y");
    at(TRACKING, &apart);
    assert_eq!(found(&item, &bad), (false, true));
    let _ = std::fs::remove_dir_all(&repo.root);
}

#[test]
fn cycle_record_fills_the_built_in_form_and_passes_doc_lint() {
    let fields = [
        ("이름", "2026-12-09-02".to_string()),
        ("날짜", "2026-12-09".into()),
        ("회차", "7".into()),
        ("시각", "2026-12-09T03:00:00Z".into()),
        ("판", "2.8.0".into()),
        ("gate", "go".into()),
        ("autonomy", "off".into()),
        ("권한", "off".into()),
        ("관찰", "- 신호 후보 1개".into()),
        ("한 일", "- 넘기기 RSI-3 — 근거: 가장 잦다".into()),
        ("요약", "제안 하나: \"lint\" 줄이기 #1".into()),
        ("끝난 이유", "stop: 넘긴 뒤 끝".into()),
        ("다음", "RSI-3 병합 여부".into()),
    ];
    let text = render_record(&fields);
    let path = format!("{CYCLES}/2026-12-09-02.md");
    let found = fullops_core::lint_rules::doc_findings(&path, &text, &[]);
    assert!(found.is_empty(), "{found:?}");
    let (fm, _) = parse_front_matter(&text).expect("front matter");
    assert_eq!(fm.get("summary"), Some("제안 하나: \"lint\" 줄이기 #1"));
    assert_eq!(fm.get("cycle"), Some("7"));
    for (key, value) in &fields {
        assert!(!text.contains(&format!("<{key}>")), "{key}");
        assert!(text.contains(value.as_str()), "{key}");
    }
    // 기록 폴더는 레저 자리가 아니다: T-18이 막지 않는다
    assert!(!fullops_core::shell::rsi_record(&path));
}

#[test]
fn a_cycle_without_a_record_is_reported_and_records_land_as_one_commit() {
    let day = 20_000 * DAY;
    let mut lines = vec![
        line(day + 10, "cycle", "", ""),
        line(day + 20, "cycle", "", ""),
    ];
    let ledger = Ledger::fold(&lines);
    assert_eq!(
        cycle_name(&ledger.cycles, day + 20),
        ("2024-10-04-02".into(), 2)
    );
    // 방금 연 회차는 건너뛰고 그 앞 회차의 빠진 기록을 알린다
    assert_eq!(unrecorded(&ledger, true).as_deref(), Some("2024-10-04-01"));
    assert_eq!(unrecorded(&ledger, false).as_deref(), Some("2024-10-04-02"));
    lines.push(Line {
        t: day + 15,
        ev: "record".into(),
        metrics: Some(json!({ "cycle": day + 10 })),
        ..Line::default()
    });
    assert_eq!(unrecorded(&Ledger::fold(&lines), true), None);
    assert_eq!(unrecorded(&Ledger::default(), false), None);
    // 한 일: 레저 사건마다 ID와 근거
    let handed = Line {
        why: Some("가장 잦다".into()),
        autonomy: Some("agent".into()),
        ..line(1, "set", "RSI-1", "started")
    };
    assert_eq!(
        action(&handed).as_deref(),
        Some("- 넘기기 RSI-1(에이전트 판단) — 근거: 가장 잦다")
    );
    assert_eq!(action(&line(1, "cycle", "", "")), None);

    // 기다리는 기록은 기본 브랜치의 기록 폴더로 옮겨져 커밋 하나가 된다
    let repo = git_repo("land");
    std::fs::create_dir_all(waiting_dir(&repo)).unwrap();
    for name in ["2024-10-04-01.md", "2024-10-04-02.md"] {
        std::fs::write(waiting_dir(&repo).join(name), "---\ntitle: t\n---\n").unwrap();
    }
    let before = git(&repo.root, &["rev-list", "--count", "HEAD"]);
    assert_eq!(land(&repo).expect("land"), 2);
    assert_eq!(
        git(&repo.root, &["rev-list", "--count", "HEAD"]),
        "2",
        "{before}"
    );
    assert_eq!(
        git(&repo.root, &["show", "--name-only", "--format=", "HEAD"])
            .lines()
            .count(),
        2
    );
    assert!(waiting(&repo).is_empty());
    assert_eq!(land(&repo).expect("land"), 0);
    let _ = std::fs::remove_dir_all(&repo.root);
}

#[test]
fn an_ungated_range_only_widens_to_keyed_commits_after_the_start() {
    let commit = |sha: &str, time: i64, message: &str| TrunkCommit {
        sha: sha.into(),
        time,
        message: message.into(),
    };
    // 새것부터. RSI-1은 10에 시작했다. 시각이 뒤섞인 커밋(d)이 끼어도 그 앞을 본다
    let log = [
        commit("f", 14, "뒤 커밋 (RSI-1)"),
        commit("e", 13, "RSI-11: 다른 과제"),
        commit("d", 3, "시계가 어긋난 커밋"),
        commit("c", 12, "Merge pull request #1 from x\n\nRSI-1: 앞 커밋"),
        commit("b", 9, "RSI-1: 시작 전 제안 문서"),
        commit("a", 1, "처음"),
    ];
    assert_eq!(task_base(&log, "RSI-1", 10), Some((3, "b")));
    assert_eq!(task_base(&log[1..], "RSI-11", 10), Some((0, "d")));
    // 제목에 키가 있는 앞 커밋이 없으면 첫 부모다. 본문의 언급으로는 넓히지 않는다
    let release = [
        commit("h", 15, "RSI-1: 병합"),
        commit("g", 14, "릴리스\n\nRSI-1을 담았다"),
        commit("f", 13, "앞"),
    ];
    assert_eq!(task_base(&release, "RSI-1", 10), Some((0, "g")));
    // 부모가 없으면 범위를 정하지 못한다
    assert_eq!(task_base(&[commit("a", 11, "RSI-1")], "RSI-1", 10), None);
}

#[test]
fn a_landed_line_folds_into_the_item() {
    let line = |ev: &str, metrics: Option<Value>| Line {
        t: 5,
        ev: ev.into(),
        id: Some("RSI-1".into()),
        metrics,
        ..Line::default()
    };
    let landed = json!({"sha": "a", "base": "b", "at": 4, "violations": [], "ungated": true});
    let lines = [line("add", None), line("landed", Some(landed))];
    let folded = Ledger::fold(&lines);
    let want = Landed {
        sha: "a".into(),
        base: "b".into(),
        at: 4,
    };
    assert_eq!(folded.items[0].landed, Some(want));
    assert!(action(&lines[1]).unwrap().contains(UNGATED));
}
