//! 사용량 기록 `<git-common-dir>/fullops/usage/<UTC 날짜>.jsonl`(설계 6.2절). hook·CLI·lint가 호출마다 한 줄을 더한다.
//! 원문(명령 문자열, 경로, 프롬프트, 인자 값, lint 메시지)은 쓰지 않는다. 규칙 ID, 판정, 명령 이름, 종료 코드, 개수만 쓴다.
//! 실패는 버린다(hook 판정과 명령 결과에 영향을 주지 않는다). gc·snapshot 정리는 이 폴더를 지우지 않는다.

use fullops_core::model::{HostId, RuleTrace, Verdict};
use fullops_store::Repo;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 하루 파일의 한도. 넘으면 그날 남은 줄은 버린다.
const DAY_LIMIT: u64 = 1024 * 1024;
/// 남기는 날 수. 새 날 파일을 만들 때 오래된 것부터 지운다.
const KEEP_DAYS: usize = 60;

/// 하위 명령으로 남기는 낱말. 이 밖의 첫 인자(과제 키, 경로 등)는 남기지 않는다.
const SUBS: &[&str] = &[
    "handover",
    "new",
    "reopen",
    "recover",
    "list",
    "ready",
    "check",
    "add",
    "set",
    "compact",
    "need",
    "snapshot",
    "batch",
    "waive",
    "cleanup",
    "supersede",
    "prune",
    "note",
    "land",
    "answer",
    "notify",
    "drop",
    "stamp",
    "link",
    "set-sha",
    "gate",
    "tick",
    "observe",
    "handoff",
    "pause",
    "resume",
    "dream",
    "lesson",
];

fn append(repo: &Repo, mut line: Map<String, Value>) {
    let now = fullops_store::now();
    line.insert("t".into(), now.into());
    let dir = repo.shared().join("usage");
    let path = dir.join(format!("{}.jsonl", crate::cmd::date_of(now)));
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() > DAY_LIMIT => return,
        Ok(_) => {}
        Err(_) => prune(&dir),
    }
    let _ = fullops_store::append_line(&path, &line);
}

/// 날 파일을 `KEEP_DAYS`개 미만으로 줄인다(이제 하나를 새로 만든다).
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut days: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    if days.len() < KEEP_DAYS {
        return;
    }
    days.sort();
    for old in &days[..=days.len() - KEEP_DAYS] {
        let _ = std::fs::remove_file(old);
    }
}

fn verdict_name(v: &Verdict) -> &'static str {
    match v {
        Verdict::Pass => "pass",
        Verdict::Context(_) => "context",
        Verdict::Warn(_) => "warn",
        Verdict::Deny { .. } => "deny",
        Verdict::Block { .. } => "block",
    }
}

/// hook 호출 한 번. `rules`는 평가한 규칙마다 `<ID>:<판정>`이다(판정은 추적의 것에 `pass`를 더한 것).
pub fn hook(
    repo: &Repo,
    host: HostId,
    event: &str,
    verdict: Option<&Verdict>,
    rules: &[RuleTrace],
    err: Option<&str>,
) {
    let mut line = Map::new();
    line.insert("hook".into(), event.into());
    line.insert("host".into(), json!(host));
    if let Some(v) = verdict {
        line.insert("v".into(), verdict_name(v).into());
    }
    if !rules.is_empty() {
        let rules: Vec<String> = rules
            .iter()
            .map(|r| format!("{}:{}", r.id, r.verdict))
            .collect();
        line.insert("rules".into(), rules.into());
    }
    if let Some(err) = err {
        line.insert("err".into(), err.into());
    }
    append(repo, line);
}

/// 하위 명령 낱말. `SUBS`에 없으면 `None`이다.
pub fn sub_of(first: Option<&str>) -> Option<&'static str> {
    let first = first?;
    SUBS.iter().copied().find(|s| *s == first)
}

thread_local! {
    static REASON: RefCell<Option<String>> = const { RefCell::new(None) };
    static CASE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// 이번 CLI 줄의 거절 하위 갈래(같은 규칙 안의 문구 종류, 예: M-02의 `none`·`many`). 고정 낱말만 넘긴다.
pub fn set_case(case: &str) {
    CASE.with(|c| *c.borrow_mut() = Some(case.to_string()));
}

/// 정한 하위 갈래를 꺼낸다(한 번 꺼내면 비운다).
pub fn take_case() -> Option<String> {
    CASE.with(|c| c.borrow_mut().take())
}

/// 이번 CLI 줄의 사유 코드를 정한다. 고정 낱말이나 규칙 ID만 넘긴다(문구·경로 금지).
pub fn set_reason(reason: String) {
    REASON.with(|r| *r.borrow_mut() = Some(reason));
}

/// 명령이 정한 사유 코드를 꺼낸다(한 번 꺼내면 비운다).
pub fn take_reason() -> Option<String> {
    REASON.with(|r| r.borrow_mut().take())
}

/// 사유 코드 묶음: 정렬·중복 제거 뒤 모두 `+`로 잇는다.
pub fn bundle<'a>(parts: impl Iterator<Item = &'a str>) -> String {
    let parts: BTreeSet<&str> = parts.collect();
    parts.into_iter().collect::<Vec<_>>().join("+")
}

/// CLI 명령 한 번. `reason`은 종료 코드가 0이 아닐 때의 고정 사유 코드다.
pub fn cli(repo: &Repo, command: &str, sub: Option<&str>, exit: u8, reason: Option<&str>) {
    cli_shaped(repo, command, sub, exit, reason, &[], (None, 0));
}

/// 인자의 모양: 플래그 이름(값과 `=` 뒤는 버린다, 이름 꼴만)과 하위 명령 뒤 위치 인자 수. 값은 남기지 않는다.
pub fn shape(rest: &[std::ffi::OsString], sub: Option<&str>) -> (Vec<String>, usize) {
    let mut flags = Vec::new();
    let mut positional = 0;
    for arg in rest.iter().map(|a| a.to_string_lossy()) {
        if arg == "--" {
            break;
        }
        let name = arg.split('=').next().unwrap_or("");
        let flag = name.len() <= 24
            && name.starts_with('-')
            && name
                .trim_start_matches('-')
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase())
            && name
                .trim_start_matches('-')
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if flag {
            if !flags.iter().any(|f| f == name) {
                flags.push(name.to_string());
            }
        } else if !arg.starts_with('-') {
            positional += 1;
        }
    }
    // 하위 명령 낱말은 위치 인자로 세지 않는다
    (
        flags,
        positional - usize::from(sub.is_some() && positional > 0),
    )
}

/// `cli`에 플래그 이름을 붙인 줄. 오류·거절 줄에는 (하위 갈래, 위치 인자 수)도 붙인다.
pub fn cli_shaped(
    repo: &Repo,
    command: &str,
    sub: Option<&str>,
    exit: u8,
    reason: Option<&str>,
    flags: &[String],
    (case, positional): (Option<&str>, usize),
) {
    let mut line = Map::new();
    line.insert("cli".into(), command.into());
    if let Some(sub) = sub {
        line.insert("sub".into(), sub.into());
    }
    line.insert("exit".into(), exit.into());
    if let Some(reason) = reason.filter(|_| exit != 0) {
        line.insert("reason".into(), reason.into());
        // 오류·거절 줄은 하위 갈래와 위치 인자 수(값 없이)를 함께 남긴다: 같은 사유 안의 원인을 가른다
        if let Some(case) = case.filter(|c| !c.is_empty()) {
            line.insert("case".into(), case.into());
        }
        line.insert("args".into(), positional.into());
    }
    if !flags.is_empty() {
        line.insert("flags".into(), flags.into());
    }
    append(repo, line);
}

/// 레포 규칙 코드도 `[A-Z]+-숫자` 꼴만 그대로 남긴다. 그 밖은 `OTHER`로 센다.
pub fn code_name(code: &str) -> &str {
    let ok = code.split_once('-').is_some_and(|(a, n)| {
        !a.is_empty()
            && a.bytes().all(|b| b.is_ascii_uppercase())
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
    });
    if ok && code.len() <= 16 {
        code
    } else {
        "OTHER"
    }
}

fn tally<'a>(items: impl Iterator<Item = &'a str>) -> Value {
    let mut map = BTreeMap::<&str, u32>::new();
    for item in items {
        *map.entry(item).or_default() += 1;
    }
    json!(map)
}

/// lint 실행 한 번. `codes`는 finding의 코드, `errors`는 그 가운데 ERROR(실패를 만든) 코드,
/// `statuses`는 레포 명령의 결과(`passed`·`failed` 등)다.
pub fn lint<'a>(
    repo: &Repo,
    codes: impl Iterator<Item = &'a str>,
    errors: impl Iterator<Item = &'a str>,
    statuses: impl Iterator<Item = &'a str>,
    passed: bool,
) {
    let mut line = Map::new();
    line.insert("lint".into(), tally(codes.map(code_name)));
    line.insert("errors".into(), tally(errors.map(code_name)));
    line.insert("cmds".into(), tally(statuses));
    line.insert("passed".into(), passed.into());
    append(repo, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> Repo {
        let dir = std::env::temp_dir().join(format!("fullops-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Repo {
            root: dir.clone(),
            git_dir: dir.join(".git"),
            common_dir: dir.join(".git"),
        }
    }

    fn lines(repo: &Repo) -> Vec<Value> {
        let dir = repo.shared().join("usage");
        let path = std::fs::read_dir(dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn writes_counts_without_raw_text() {
        let repo = repo("counts");
        let rule = |id: &str, verdict: &str| RuleTrace {
            id: id.into(),
            verdict: verdict.into(),
            fp: Some("secret-fingerprint".into()),
        };
        let block = Verdict::Block {
            rule: "X-01",
            reason: "reason text".into(),
            also: vec![],
        };
        hook(
            &repo,
            HostId::Claude,
            "Stop",
            Some(&block),
            &[rule("X-00", "pass"), rule("X-01", "block")],
            None,
        );
        cli(&repo, "review", sub_of(Some("check")), 0, Some("ignored"));
        cli(&repo, "route", sub_of(Some("TASK-1")), 3, Some("human"));
        lint(
            &repo,
            ["SIZE-001", "SIZE-001", "my rule!"].into_iter(),
            ["my rule!"].into_iter(),
            ["passed", "failed"].into_iter(),
            false,
        );
        let got = lines(&repo);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0]["hook"], "Stop");
        assert_eq!(got[0]["v"], "block");
        assert_eq!(got[0]["rules"], json!(["X-00:pass", "X-01:block"]));
        assert_eq!(got[1]["sub"], "check");
        assert!(got[2].get("sub").is_none());
        assert_eq!(got[2]["exit"], 3);
        assert!(got[1].get("reason").is_none());
        assert_eq!(got[2]["reason"], "human");
        assert_eq!(got[3]["lint"], json!({"SIZE-001": 2, "OTHER": 1}));
        assert_eq!(got[3]["cmds"], json!({"passed": 1, "failed": 1}));
        assert_eq!(got[3]["errors"], json!({"OTHER": 1}));
        let text = serde_json::to_string(&got).unwrap();
        for raw in ["secret-fingerprint", "reason text", "TASK-1", "my rule"] {
            assert!(!text.contains(raw), "{raw}");
        }
    }

    #[test]
    fn refusals_keep_their_case_and_positional_count() {
        let repo = repo("case");
        set_case("many");
        cli_shaped(
            &repo,
            "merge",
            None,
            2,
            Some("M-02"),
            &[],
            (take_case().as_deref(), 1),
        );
        assert_eq!(take_case(), None);
        cli_shaped(
            &repo,
            "merge",
            None,
            0,
            Some("ignored"),
            &[],
            (Some("many"), 1),
        );
        let got = lines(&repo);
        assert_eq!(
            (&got[0]["case"], &got[0]["args"]),
            (&json!("many"), &json!(1))
        );
        assert!(got[1].get("case").is_none() && got[1].get("args").is_none());
    }

    #[test]
    fn bundles_and_takes_reason_once() {
        assert_eq!(
            bundle(["SIZE-001", "DOC-003", "SIZE-001", "failed", "A-1"].into_iter()),
            "A-1+DOC-003+SIZE-001+failed"
        );
        set_reason("dirty-tree".into());
        assert_eq!(take_reason().as_deref(), Some("dirty-tree"));
        assert_eq!(take_reason(), None);
    }

    #[test]
    fn stops_at_the_day_limit_and_prunes_old_days() {
        let repo = repo("limit");
        let dir = repo.shared().join("usage");
        std::fs::create_dir_all(&dir).unwrap();
        for day in 0..KEEP_DAYS {
            std::fs::write(dir.join(format!("2000-01-{day:02}.jsonl")), "").unwrap();
        }
        cli(&repo, "status", None, 0, None);
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names.len(), KEEP_DAYS);
        assert_eq!(names[0], "2000-01-01.jsonl");

        let today = dir.join(format!(
            "{}.jsonl",
            crate::cmd::date_of(fullops_store::now())
        ));
        std::fs::write(&today, vec![b'x'; DAY_LIMIT as usize + 1]).unwrap();
        cli(&repo, "status", None, 0, None);
        assert_eq!(std::fs::metadata(&today).unwrap().len(), DAY_LIMIT + 1);
    }

    #[test]
    fn shape_keeps_flag_names_and_counts_positionals_without_values() {
        let args = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let (flags, n) = shape(
            &args(&["set", "RSI-41", "--role", "tester", "--status=대기"]),
            Some("set"),
        );
        assert_eq!(flags, ["--role", "--status"]);
        // 값(RSI-41·tester)도 위치 인자로 세지만 글은 남지 않는다
        assert_eq!(n, 2);
        assert_eq!(
            shape(&args(&["set"]), Some("set")),
            (Vec::<String>::new(), 0)
        );
        assert_eq!(shape(&args(&[]), None), (Vec::<String>::new(), 0));
        // 이름 꼴이 아닌 것은 버린다
        assert!(shape(&args(&["--Secret=x", "-"]), None).0.is_empty());
    }
}
