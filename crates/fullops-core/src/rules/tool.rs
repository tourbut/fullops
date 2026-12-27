//! PreToolUse 규칙의 `check`(설계 7.5절). 위에서 아래로 평가하고 먼저 걸린 거부 하나를 낸다.

use super::decide::{INBOX, TASKS};
use super::{Effect, Finding, call, hit, hit_case, known};
use crate::certain::{Step, before_commit, branch_deletes, joined_from_root, only_reads};
use crate::config::{PolicyKind, is_code};
use crate::facts::{CommitScope, Facts};
use crate::frontmatter::{inbox_of, parse_front_matter};
use crate::messages::hook::late;
use crate::model::{
    Card, Dialect, HookInput, Intent, Known, Landing, Parallel, RoleId, RouteClass, RunId, TaskKey,
    ToolKind, TurnKind, path_text, same_path,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 정책 오류에서도 받는 하위 명령(CLI의 복구 명령 목록과 같다).
const RECOVERY: [&str; 9] = [
    "doctor", "mode", "init", "migrate", "upgrade", "status", "why", "install", "rules",
];
/// 호스트가 고치는 도구를 뺀 에이전트 종류(Claude Code의 기본 에이전트). 훅 입력에는 도구 목록이 없어 이름으로 안다.
const READERS: [&str; 4] = ["web-fetch", "Explore", "Plan", "claude-code-guide"];
const MEDIA: [&str; 8] = [
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".mp4", ".webm", ".mov",
];
pub(super) const CONFIG: &str = ".fullops/fullops.toml";
/// 셸에서 작업 위치를 옮기는 명령(bash·PowerShell). T-09가 `git add`의 상대 경로를 풀 수 없게 된다.
const MOVES: [&str; 6] = [
    "cd",
    "chdir",
    "pushd",
    "set-location",
    "sl",
    "push-location",
];

/// `inbox/` 바로 아래의 `.md` 파일 이름.
fn handover_name(rel: &str) -> Option<&str> {
    let name = rel.strip_prefix(INBOX)?;
    (!name.contains('/') && name.ends_with(".md")).then_some(name)
}

/// `to_<역할 문법>.md`의 역할.
fn inbox_role(name: &str) -> Option<RoleId> {
    let role = name.strip_prefix("to_")?.strip_suffix(".md")?;
    RoleId::new(role).ok()
}

/// 소문자로 바꾼 글에서 첫 `purpose:`(또는 `purpose=`. 기호 앞뒤의 공백은 봐준다) 뒤의 글.
fn purpose_of(lower: &str) -> Option<&str> {
    lower.match_indices("purpose").find_map(|(at, word)| {
        let rest = lower.get(at + word.len()..)?.trim_start();
        Some(rest.strip_prefix([':', '='])?.trim_start())
    })
}

fn front_key(text: &str) -> Option<String> {
    let (fm, _) = parse_front_matter(text).ok()?;
    fm.get("key").map(str::to_string)
}

/// T-00
pub(super) fn t00(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let (Some(error), Some(tool)) = (facts.policy_error(), &input.tool) else {
        return Finding::None;
    };
    // 모르는 도구는 통과다. 질문 카드도 받는다(사용자에게 묻는 것이 복구의 길이다)
    if matches!(tool.kind, ToolKind::Other | ToolKind::Ask) {
        return Finding::None;
    }
    if let [Intent::Fullops { sub }] = call::intents().as_slice()
        && RECOVERY.contains(&sub.as_str())
    {
        return Finding::None;
    }
    let paths = call::target_paths(input, facts);
    if !paths.is_empty() && paths.iter().all(|p| p == CONFIG) {
        return Finding::None;
    }
    // 깨진 설정을 고치려면 먼저 읽어야 한다
    if let (PolicyKind::Unreadable | PolicyKind::Invalid, ToolKind::Shell(dialect), Some(command)) =
        (error.kind, tool.kind, &tool.command)
        && !tool.truncated
        && only_reads(command, dialect)
    {
        return Finding::None;
    }
    hit(error.kind.as_str(), vec![error.detail])
}

/// T-01
pub(super) fn t01(_input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    if call::intents().contains(&Intent::OrcaWorkerStart) {
        hit("", Vec::new())
    } else {
        Finding::None
    }
}

/// T-02
pub(super) fn t02(_input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    if call::intents().contains(&Intent::OrcaInject) {
        hit("", Vec::new())
    } else {
        Finding::None
    }
}

/// T-03
pub(super) fn t03(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let long = call::intents().into_iter().find_map(|i| match i {
        Intent::OrcaTerminalSend { chars, terminal } if chars > 20 => Some((chars, terminal)),
        _ => None,
    });
    let Some((chars, terminal)) = long else {
        return Finding::None;
    };
    // 배정 기록에 없는 handle을 밝힌 send는 lead가 직접 연 셸이다(#69). 터미널을 아직 모르는 배정이 있으면 가릴 수 없다
    if let (Some(handle), Known::Yes(state)) = (terminal, facts.state())
        && state.dispatches.iter().all(|d| match &d.terminal {
            Some(t) => *t != handle,
            None => d.settled.is_some(),
        })
    {
        return Finding::None;
    }
    hit("", vec![chars.to_string()])
}

/// T-04
pub(super) fn t04(_input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let Some(spec) = call::intents().into_iter().find_map(|i| match i {
        Intent::OrcaTaskCreate { spec } => Some(spec),
        _ => None,
    }) else {
        return Finding::None;
    };
    // `--spec-file`이나 풀지 못한 변수로 준 spec은 모른다
    let Known::Yes(spec) = spec else {
        return Finding::Unknown;
    };
    let key = spec.split_once("Task key:").and_then(|(_, rest)| {
        let rest = rest.trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
            .unwrap_or(rest.len());
        TaskKey::new(rest.get(..end)?).ok()
    });
    let Some(key) = key else {
        return hit("", vec!["spec에 `Task key: <KEY>`가 없다".into()]);
    };
    let route = match facts.route(&key) {
        Known::Yes(route) => route,
        Known::Unknown(_) => return Finding::Unknown,
    };
    let Some(route) = route else {
        return hit(
            key.as_str(),
            vec![format!(
                "과제 {key}의 분류 기록(`tasks/{key}/route.json`)이 없다"
            )],
        );
    };
    let review = purpose_of(&spec.to_lowercase()).is_some_and(|p| p.starts_with("review"));
    if review && route.tuples.contains_key("reviewer") {
        return Finding::None;
    }
    if route.class == RouteClass::Unresolved {
        return hit(
            key.as_str(),
            vec![format!("과제 {key}가 아직 분류되지 않았다(unresolved)")],
        );
    }
    Finding::None
}

/// T-05
pub(super) fn t05(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    for target in call::targets(input, facts) {
        let Some(name) = handover_name(&target.rel) else {
            continue;
        };
        // 바뀐 뒤 글을 모르면 통과다
        let Known::Yes(after) = &target.after else {
            continue;
        };
        let blank = after.as_deref().is_none_or(|text| text.trim().is_empty());
        let case = match (inbox_role(name), &target.before, after) {
            // 과제명 파일을 지우거나 비우는 정리는 통과다
            (None, _, _) if blank => continue,
            (None, _, _) => "a",
            (Some(_), None, None) => continue,
            (Some(_), None, Some(_)) => "b",
            (Some(_), Some(_), _) if blank => "c",
            (Some(_), Some(before), Some(after)) => {
                let key = front_key(after);
                if key.is_some() && key == front_key(before) {
                    continue;
                }
                "d"
            }
            (Some(_), Some(_), None) => "c",
        };
        return hit_case(
            format!("{}:{case}", target.rel),
            vec![target.rel.clone(), case.to_string()],
            case,
        );
    }
    Finding::None
}

/// T-06
pub(super) fn t06(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    for target in call::targets(input, facts) {
        let inbox = handover_name(&target.rel)
            .and_then(inbox_role)
            .and(target.before.as_deref())
            .and_then(|text| parse_front_matter(text).ok())
            .and_then(|(fm, _)| inbox_of(&fm));
        if let Some(inbox) = inbox
            && matches!(inbox.route, RouteClass::Design | RouteClass::Product)
            && inbox.from != "lead"
        {
            return hit(
                target.rel.clone(),
                vec![target.rel, inbox.route.to_string(), inbox.from],
            );
        }
    }
    Finding::None
}

/// T-07
pub(super) fn t07(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let Ok(code) = facts.config().map(|c| c.code.clone()) else {
        return Finding::Unknown;
    };
    let none = globset::GlobSet::empty();
    for path in call::target_paths(input, facts) {
        if crate::layout::inside(&path).is_none() && is_code(&path, &code, &none) {
            return hit(path.clone(), vec![path]);
        }
    }
    Finding::None
}

/// T-08
pub(super) fn t08(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let Some(tool) = input.tool.as_ref().filter(|t| t.kind == ToolKind::SubAgent) else {
        return Finding::None;
    };
    let Ok(parallel) = facts.config().map(|c| c.parallel) else {
        return Finding::Unknown;
    };
    let case = match parallel {
        Parallel::On | Parallel::Ultra => return Finding::None,
        Parallel::Off => "e",
        Parallel::Read => {
            // 지시 글을 모르면(인자 이름이 확인되지 않은 호스트) 형식 검사는 통과다
            let Some(text) = tool.text.as_deref().map(str::to_lowercase) else {
                return Finding::Unknown;
            };
            let purpose = purpose_of(&text).and_then(|rest| {
                ["research", "review", "implementation"]
                    .into_iter()
                    .find(|p| rest.starts_with(p))
            });
            let read_only = ["read only", "read-only", "읽기 전용"]
                .iter()
                .any(|mark| text.contains(mark));
            let reader = |name: &&String| READERS.contains(&name.as_str());
            match purpose {
                // 쓰임을 적었는데 아는 말이 아니면(`Purpose: fix`) 전처럼 막는다.
                // 같은 이름의 사용자 에이전트는 도구가 다를 수 있다
                None if purpose_of(&text).is_none()
                    && tool.agent.as_ref().filter(reader).is_some_and(|name| {
                        facts.agent_defined(&input.cwd, name) == Known::Yes(false)
                    }) =>
                {
                    return Finding::None;
                }
                None => "f",
                Some("implementation") => "g",
                Some(_) if !read_only => "g",
                Some(_) => return Finding::None,
            }
        }
    };
    hit_case(case, vec![case.to_string()], case)
}

/// T-09
pub(super) fn t09(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let intents = call::intents();
    let Some(all) = intents.iter().find_map(|i| match i {
        Intent::GitCommit { all } => Some(*all),
        _ => None,
    }) else {
        return Finding::None;
    };
    let mut scope = CommitScope {
        tracked: all,
        added: Vec::new(),
    };
    // 같은 명령 안에서 작업 위치를 옮기면(`cd` 등) `add`의 상대 경로를 풀 수 없다: 레포 전체로 본다
    let command = input
        .tool
        .as_ref()
        .and_then(|t| t.command.as_deref())
        .unwrap_or("");
    let moved = command
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .any(|w| MOVES.iter().any(|m| w.eq_ignore_ascii_case(m)));
    // `cd <레포 루트> && git add <경로> && git commit`은 어디인지 안다. 하나라도 실패하면 커밋하지 않는다
    let bash = input
        .tool
        .as_ref()
        .is_some_and(|t| t.kind == ToolKind::Shell(Dialect::Bash));
    let rooted = joined_from_root(command)
        .filter(|dir| moved && bash && is_root(dir, &input.cwd, facts))
        .map(|_| HookInput {
            cwd: call::root(),
            ..input.clone()
        });
    let (moved, at) = match &rooted {
        Some(at) => (false, at),
        None => (moved, input),
    };
    for intent in &intents {
        if let Intent::GitAdd { paths, update } = intent {
            scope.tracked |= update;
            for path in paths {
                // pathspec 마법(glob, `:/`)과 레포 밖·루트는 레포 전체로 본다(넓게 보는 쪽이 안전하다)
                let magic = moved || path.starts_with(':') || path.contains(['*', '?', '[']);
                let rel = (!magic)
                    .then(|| call::rel_path(std::path::Path::new(path), at, facts))
                    .flatten();
                scope.added.push(rel.unwrap_or_default());
            }
        }
    }
    let Known::Yes(paths) = facts.qa_commit_candidates(&scope) else {
        return Finding::Unknown;
    };
    let root = call::root();
    let mut reports: BTreeMap<String, Known<Option<String>>> = BTreeMap::new();
    let mut unlinked = Vec::new();
    for path in &paths {
        let lower = path.to_lowercase();
        let media = MEDIA.iter().any(|ext| lower.ends_with(ext)) && !path.contains("/raw/");
        let Some((key, inner)) = crate::layout::qa_parts(path).filter(|_| media) else {
            continue;
        };
        let report = reports
            .entry(key.to_string())
            .or_insert_with(|| facts.file_text(&root.join(crate::layout::qa_report(key))));
        match report {
            Known::Yes(Some(text)) if text.contains(inner) => {}
            Known::Yes(_) => unlinked.push(path.clone()),
            // 보고서를 읽지 못하면 그 파일은 판정하지 않는다
            Known::Unknown(_) => {}
        }
    }
    if !unlinked.is_empty() {
        settle(command, input, facts, &mut unlinked);
    }
    if unlinked.is_empty() {
        return Finding::None;
    }
    unlinked.truncate(5);
    hit("", vec![unlinked.join(", ")])
}

/// 셸 글의 폴더 `dir`(Git Bash의 `/c/…` 포함)이 `from`에서 레포 루트인가.
fn is_root(dir: &str, from: &Path, facts: &mut dyn Facts) -> bool {
    let bytes = dir.as_bytes();
    let drive = bytes.first() == Some(&b'/')
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
        && matches!(bytes.get(2), None | Some(b'/'));
    let dir = match dir.get(1..2).filter(|_| cfg!(windows) && drive) {
        Some(letter) => format!("{letter}:/{}", dir.get(3..).unwrap_or("")),
        None => dir.to_string(),
    };
    let real = path_text(&facts.real_path(&from.join(dir)));
    same_path(&real, &path_text(&facts.real_path(&call::root())))
}

/// T-09: 같은 명령이 커밋 앞에서 지운 캡처와, 방금 쓴 보고서가 링크하는 캡처를 뺀다. 확실히 알 수 없으면 그대로 둔다.
fn settle(command: &str, input: &HookInput, facts: &mut dyn Facts, unlinked: &mut Vec<String>) {
    let bash = input
        .tool
        .as_ref()
        .is_some_and(|t| t.kind == ToolKind::Shell(Dialect::Bash));
    let Some(steps) = before_commit(command).filter(|_| bash) else {
        return;
    };
    // 이미 스테이지에 오른 파일은 지워도 커밋에 남는다
    let Known::Yes(staged) = facts.qa_commit_candidates(&CommitScope::default()) else {
        return;
    };
    let mut at = input.clone();
    let mut removed = BTreeSet::new();
    let mut reports: BTreeMap<String, String> = BTreeMap::new();
    for step in steps {
        match step {
            Step::Move(dir) => {
                if !is_root(&dir, &at.cwd, facts) {
                    return;
                }
                at.cwd = call::root();
            }
            Step::Remove(path) => {
                if let Some(rel) = call::rel_path(Path::new(&path), &at, facts) {
                    reports.insert(rel.clone(), String::new());
                    removed.insert(rel);
                }
            }
            Step::Write { path, append, body } => {
                let Some(rel) = call::rel_path(Path::new(&path), &at, facts) else {
                    continue;
                };
                let before = match reports.remove(&rel) {
                    _ if !append => String::new(),
                    Some(text) => text,
                    None => match facts.file_text(&call::root().join(&rel)) {
                        Known::Yes(text) => text.unwrap_or_default(),
                        Known::Unknown(_) => return,
                    },
                };
                removed.remove(&rel);
                reports.insert(rel, before + &body);
            }
        }
    }
    unlinked.retain(|path| {
        let linked = crate::layout::qa_parts(path).is_some_and(|(key, inner)| {
            let report = crate::layout::qa_report(key);
            reports
                .get(&report)
                .is_some_and(|text| text.contains(inner))
        });
        !linked && (!removed.contains(path) || staged.contains(path))
    });
}

/// 차수 접미사: `FIX`·`RECHECK`·`RETEST`·`LOWS`·`R<숫자>`(대소문자 무시).
fn is_round(segment: &str) -> bool {
    let upper = segment.to_ascii_uppercase();
    let numbered = upper
        .strip_prefix('R')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    numbered || matches!(upper.as_str(), "FIX" | "RECHECK" | "RETEST" | "LOWS")
}

/// T-10: 차수 이름의 새 과제 폴더(`tasks/<KEY>-FIX/qa/`)에 QA 증거를 쓰는데 같은 과제의 폴더(`tasks/<KEY>/`)가 이미 있다.
pub(super) fn t10(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let tasks = call::root().join(TASKS);
    for path in call::target_paths(input, facts) {
        let Some((folder, _)) = crate::layout::qa_parts(&path) else {
            continue;
        };
        if facts.path_exists(&tasks.join(folder)) != Known::Yes(false) {
            continue;
        }
        let parts: Vec<&str> = folder.split('-').collect();
        let Some(at) = (1..parts.len()).find(|i| parts.get(*i).is_some_and(|p| is_round(p))) else {
            continue;
        };
        let base = parts.get(..at).unwrap_or_default().join("-");
        if facts.path_exists(&tasks.join(&base)) == Known::Yes(true) {
            return hit(folder, vec![folder.to_string(), base]);
        }
    }
    Finding::None
}

/// T-11
pub(super) fn t11(_input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    let Some(run) = call::intents().into_iter().find_map(|i| match i {
        Intent::OrcaCheck { peek: false, run } => Some(run),
        _ => None,
    }) else {
        return Finding::None;
    };
    call::effect(Effect::PeekCompletions {
        run: run.and_then(|r| RunId::new(r).ok()),
    });
    hit("", Vec::new())
}

/// T-12
pub(super) fn t12(_input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    let fullops = |i: &Intent| matches!(i, Intent::Fullops { .. });
    if !call::intents().iter().any(fullops) {
        return Finding::None;
    }
    call::effect(Effect::StampCurrent);
    hit("", Vec::new())
}

/// T-13
pub(super) fn t13(input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    let kind = match input.tool.as_ref().map(|t| t.kind) {
        Some(ToolKind::SubAgent) => TurnKind::Subagent,
        Some(ToolKind::Workflow) => TurnKind::Workflow,
        _ => return Finding::None,
    };
    call::effect(Effect::RecordTurn(kind, Vec::new()));
    hit("", Vec::new())
}

/// 질문 카드의 질문들. 질문 카드가 아니거나 모양을 읽지 못했으면 비어 있다.
fn cards(input: &HookInput) -> &[Card] {
    match &input.tool {
        Some(tool) if tool.kind == ToolKind::Ask => &tool.cards,
        _ => &[],
    }
}

/// T-14: dispatch를 받은 세션에는 답할 사람이 없다. 카드를 띄우면 worker가 멈춘다.
/// 중계(`[decision].relay`)를 둔 lead도 마지막 입력이 사람 입력이 아니면 터미널 앞에 사람이 없다: 카드가 lead를 멈추고 Orca 메시지 주입을 막는다.
pub(super) fn t14(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    if !input.tool.as_ref().is_some_and(|t| t.kind == ToolKind::Ask) {
        return Finding::None;
    }
    let actor = known!(call::actor(facts));
    if actor.dispatch.is_some() {
        return hit("", Vec::new());
    }
    if !facts.config().is_ok_and(|c| !c.relay.is_empty()) {
        return Finding::None;
    }
    match known!(facts.last_input_turn()) {
        Some(TurnKind::Human) | None => Finding::None,
        Some(_) => hit_case("", vec!["relay".into()], "relay"),
    }
}

/// T-15
pub(super) fn t15(input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    let marked = |card: &Card| {
        card.options.first().is_some_and(|first| {
            let first = first.to_lowercase();
            first.contains("(추천)") || first.contains("(recommended)")
        })
    };
    match cards(input).iter().find(|card| !marked(card)) {
        Some(card) => hit("", vec![card.question.chars().take(60).collect()]),
        None => Finding::None,
    }
}

/// T-16
pub(super) fn t16(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let cards = cards(input);
    if cards.is_empty() {
        return Finding::None;
    }
    // 아는 과제 키: 진행 중인 배정과 `PLANS.md`의 행
    let mut known: BTreeSet<TaskKey> = BTreeSet::new();
    if let Known::Yes(state) = facts.state() {
        known.extend(state.dispatches.iter().map(|d| d.key.clone()));
    }
    if let Known::Yes(plan) = facts.plan() {
        known.extend(plan.rows.iter().map(|r| r.key.clone()));
    }
    // 질문 글에 낱말로 적힌 아는 키가 하나일 때만 그 과제의 결정으로 적는다
    let key_of = |question: &str| {
        let words: BTreeSet<&str> = question
            .split(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
            .map(|word| word.trim_matches(['.', '_', '-']))
            .collect();
        let mut found = known.iter().filter(|key| words.contains(key.as_str()));
        match (found.next(), found.next()) {
            (Some(only), None) => Some(only.clone()),
            _ => None,
        }
    };
    call::effect(Effect::RecordCards(
        cards
            .iter()
            .map(|card| (card.clone(), key_of(&card.question)))
            .collect(),
    ));
    hit("", Vec::new())
}

/// T-17: RSI 브레이크(한도 대기, 연속 실패, 레저 확인)는 세션이 스스로 풀지 않는다.
pub(super) fn t17(_input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    if call::intents().contains(&Intent::RsiResume) {
        hit("", Vec::new())
    } else {
        Finding::None
    }
}

/// 편집 도구의 대상 가운데 RSI 기록 폴더(`…/fullops/rsi`) 아래의 경로.
/// 기록 폴더는 Git 공용 디렉터리에 있어 워크트리에서는 레포 루트 밖이다: 실제 경로로 풀어 이름으로 가린다.
pub(super) fn rsi_target(input: &HookInput, facts: &mut dyn Facts) -> Option<String> {
    let tool = input.tool.as_ref()?;
    let targets = crate::patch::edit_targets(tool, &mut |_| Known::Unknown("skip"));
    targets.into_iter().find_map(|target| {
        let shown = target.path.to_string_lossy().into_owned();
        let real = facts.real_path(&input.cwd.join(&target.path));
        let inside =
            crate::shell::rsi_record(&shown) || crate::shell::rsi_record(&real.to_string_lossy());
        inside.then_some(shown)
    })
}

/// T-18: RSI 레저와 교훈 파일은 `fullops rsi`만 쓴다. 편집 도구의 대상과 셸 명령이 가리킨 경로를 본다.
pub(super) fn t18(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    if call::intents().contains(&Intent::RsiRecord) {
        return hit("", vec!["셸 명령".into()]);
    }
    match rsi_target(input, facts) {
        Some(path) => hit(path.clone(), vec![format!("`{path}`")]),
        None => Finding::None,
    }
}

/// 지울 경로가 작업 폴더(워크트리 루트 `root`) 밖인가. 상대 경로는 `cwd` 기준이다. 경로를 글자로만 푼다(링크를 따라가지 않는다).
/// 홈(`~`·`$HOME`·`%USERPROFILE%`)으로 시작하면 밖이고, 그 밖의 풀리지 않은 변수는 모르므로 통과다. 작업 폴더보다 깊은 임시 폴더(`tmp`·`temp`) 아래는 통과다.
fn outside(cwd: &str, root: &str, path: &str) -> bool {
    let norm = |text: &str| {
        let text = text.replace('\\', "/").to_lowercase();
        // Git Bash의 `/c/…`는 `c:/…`다
        let bytes = text.as_bytes();
        let text = if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b'/'
        {
            format!("{}:{}", bytes[1] as char, &text[2..])
        } else {
            text
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in text.split('/') {
            match part {
                "" | "." if !parts.is_empty() => {}
                ".." => {
                    if parts.len() > 1 {
                        parts.pop();
                    }
                }
                _ => parts.push(part),
            }
        }
        parts.join("/")
    };
    let lower = path.to_lowercase();
    if [
        "~",
        "$home",
        "${home}",
        "$env:userprofile",
        "$env:home",
        "%userprofile%",
    ]
    .iter()
    .any(|home| lower.starts_with(home))
    {
        return true;
    }
    if path.contains(['$', '%', '`']) {
        return false;
    }
    let absolute = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
    let full = norm(&if absolute {
        path.to_string()
    } else {
        format!("{cwd}/{path}")
    });
    let root = norm(root);
    // 작업 폴더 자체가 임시 폴더 아래일 수 있다: 그보다 깊은 임시 폴더만 통과다
    let temps = |p: &str| p.split('/').filter(|s| *s == "tmp" || *s == "temp").count();
    if temps(&full) > temps(&root) {
        return false;
    }
    !(full == root || full.starts_with(&format!("{root}/")))
}

/// T-19: 범위 없는 파괴적 정리(`docker volume prune` 등)와 작업 폴더 밖의 재귀 삭제·`git clean`은 다른 프로젝트의 데이터를 지운다.
pub(super) fn t19(input: &HookInput, _facts: &mut dyn Facts) -> Finding {
    let cwd = input.cwd.to_string_lossy();
    let root = call::root();
    let root = root.to_string_lossy();
    for intent in call::intents() {
        let Intent::Cleanup { what, paths } = &intent else {
            continue;
        };
        if paths.is_empty() {
            return hit(what.clone(), vec![format!("`{what}`")]);
        }
        if let Some(path) = paths.iter().find(|p| outside(&cwd, &root, p)) {
            return hit(what.clone(), vec![format!("{what} `{path}`")]);
        }
    }
    Finding::None
}

/// 이 워크트리가 만들었고 기준 브랜치에 병합된(squash 포함) 것이 git으로 확인된 브랜치만 지우는가. 하나라도 모르면 아니다.
fn deletes_own_merged(calls: usize, input: &HookInput, facts: &mut dyn Facts) -> bool {
    let Some((ToolKind::Shell(dialect), Some(command))) =
        input.tool.as_ref().map(|t| (t.kind, t.command.as_deref()))
    else {
        return false;
    };
    let Some(found) = branch_deletes(command, dialect).filter(|f| f.calls == calls) else {
        return false;
    };
    // 기준 브랜치와 역할 브랜치는 병합됐어도 지우지 않는다
    let Ok(kept) = facts.config().map(|c| {
        let roles = c.roles.values().map(|r| r.branch.clone());
        let mut kept: Vec<String> = roles.chain(c.primary_branch.clone()).collect();
        kept.extend([c.base.clone(), "main".into(), "master".into()]);
        kept
    }) else {
        return false;
    };
    let mut at = input.cwd.clone();
    for dir in &found.dirs {
        if !is_root(dir, &at, facts) {
            return false;
        }
        at = call::root();
    }
    // squash 확인은 git에 몇 초를 쓴다. 같은 글의 T-21·T-22 판정은 그 앞에서 끝낸다
    super::approval::found(input, facts);
    super::forge::found(input, facts);
    found.names.iter().all(|name| {
        !kept.iter().any(|k| k.eq_ignore_ascii_case(name))
            && facts
                .own_branch(name)
                .yes()
                .is_some_and(|sha| match facts.landing(&sha) {
                    Known::Yes(Landing::Landed) => true,
                    // git이 답하지 못했다: 더 물어도 훅의 기한만 쓴다
                    Known::Unknown("git") => false,
                    _ => facts.squashed(&sha) == Known::Yes(true),
                })
    })
}

/// 되돌리기 어려운 git 명령들.
fn risks() -> Vec<String> {
    let risk = |intent| match intent {
        Intent::GitRisk { what } => Some(what),
        _ => None,
    };
    call::intents().into_iter().filter_map(risk).collect()
}

/// 앞 규칙이나 병합 확인이 훅의 기한을 넘겨도 통과하지 않게, 규칙을 보기 전에 T-20의 거부를 걸어 둔다.
pub(super) fn hold(facts: &mut dyn Facts) {
    if let Some(what) = risks().first()
        && call::actor(facts).yes().is_some_and(|a| super::worker(&a))
    {
        facts.hold("T-20", Some(late(what)));
    }
}

/// T-20: worker가 되돌리기 어려운 git 명령(강제 push, `reset --hard`, 강제 브랜치 삭제)을 부른다. lead의 `merge`가 안에서 부르는 git은 hook을 거치지 않는다.
/// 이미 병합된 자기 브랜치를 지우는 것은 커밋을 잃지 않으므로 걸리지 않는다.
pub(super) fn t20(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let risks = risks();
    let Some(what) = risks.first() else {
        return Finding::None;
    };
    if risks.iter().all(|r| r == "git branch -D") && deletes_own_merged(risks.len(), input, facts) {
        facts.hold("T-20", None);
        return Finding::None;
    }
    hit(what.clone(), vec![format!("`{what}`")])
}

#[cfg(test)]
mod cleanup_tests {
    use super::outside;

    #[test]
    fn paths_outside_the_work_folder() {
        let (cwd, root) = (r"C:\work\repo\sub", r"C:\work\repo");
        for path in [
            "target",
            "./a/../b",
            "../target",
            r"C:\work\repo\target",
            "/c/work/repo/x",
            "/tmp/x",
            r"C:\Users\u\AppData\Local\Temp\x",
            "$OUT/x",
        ] {
            assert!(!outside(cwd, root, path), "{path}");
        }
        for path in [
            "../..",
            "../../other",
            r"C:\work\other",
            "/c/work",
            "/",
            "~/x",
            "$HOME/x",
            "%USERPROFILE%\\x",
            "D:/data",
        ] {
            assert!(outside(cwd, root, path), "{path}");
        }
    }
}
