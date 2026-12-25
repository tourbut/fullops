//! `fullops hook`을 도구로 부르는 명령을 찾는다: 셸로 부르는 꼴과 해석기의 글로 부르는 꼴.

use super::code::{CALLS, statements};
use super::record::reads;
use crate::rules::runs::Run;
use crate::shell::command_name;

const HOSTS: [&str; 4] = ["claude", "codex", "grok", "agy"];

/// 호스트처럼 hook을 부르는 명령인가. 실행 파일의 이름을 바꾸거나 숨겨도 `hook <호스트>`는 남는다.
pub(super) fn calls_hook(run: &Run, said: bool) -> bool {
    let words = &run.words;
    let name = words.first().map(|w| command_name(w)).unwrap_or_default();
    let host = |at: usize| {
        words
            .get(at)
            .is_some_and(|w| HOSTS.contains(&w.to_lowercase().as_str()))
    };
    // `fullops $args`(`args='hook claude'`)
    // `echo hook claude | xargs fullops`, `gc x | fullops @a`
    let hidden = |w: &String| w.starts_with("hook ") || (run.piped && w.starts_with(['$', '@']));
    if name == "fullops" && words.get(1).map_or(run.fed, hidden) {
        return true;
    }
    let Some(at) = words
        .iter()
        .skip(1)
        .position(|w| w == "hook")
        .map(|at| at + 1)
    else {
        return name == "fullops" && run.vars.contains(&1) && host(2);
    };
    let before = words.get(1..at).unwrap_or_default();
    let help = words.get(at + 1).is_some_and(|w| w == "--help");
    if help || reads(&name, &[]) && name != "fullops" {
        return false;
    }
    match name.as_str() {
        "fullops" => {
            let given = words.len() > at + 1 || run.fed;
            given && before.first().is_none_or(|w| w.starts_with('-'))
        }
        // FullOps와 상관없는 글의 `npm test -- hook claude`
        _ if !(said || run.vars.contains(&0) || words[0].contains('/')) => false,
        _ => {
            // 이름도 호스트도 가린 `"$F" hook $h`
            let hidden = run.vars.contains(&(at + 1)) && (name.contains("fullops") || at == 1);
            (host(at + 1) || hidden) && before.last().is_none_or(|w| w == "--")
        }
    }
}

/// 해석기의 글이 사람 입력이나 질문 카드를 hook에 넣는가. 다른 이벤트만 넣는 시험 도구는 통과한다.
pub(super) fn code_calls_hook(code: &str) -> bool {
    if !code.contains("hook") {
        return false;
    }
    let gap = |c: char| " '\",`".contains(c);
    let written = |st: &str| {
        st.match_indices("hook").any(|(at, word)| {
            let rest = st[at + word.len()..].trim_start_matches(gap);
            // 호스트를 변수로 준 `['fullops', 'hook', h]`
            let own = st[..at].trim_end_matches(gap).ends_with("fullops")
                && rest.starts_with(|c: char| c.is_alphabetic());
            rest.len() < st[at + word.len()..].len()
                && (HOSTS.iter().any(|h| rest.starts_with(h))
                    || own && st[..at].ends_with(['\'', '"']))
        })
    };
    let calls = |st: &str| {
        let more = ["exec", "spawn", "system", "popen", "qx", "%x"];
        CALLS.iter().chain(&more).any(|c| st.contains(c)) || st.trim_start().starts_with('`')
    };
    // 나중에 부를 명령을 담는 문장(`cmd = [exe, 'hook', 'claude']`). 글을 고치는 것(`s = s.replace(…)`)은 아니다
    let keeps = |st: &str| {
        let value = st.split_once('=').map_or("", |(_, value)| value.trim());
        let value = value.trim_start_matches(['f', 'r', 'b']);
        value.starts_with(['\'', '"', '`', '[', '(', '{'])
            || [".append(", ".extend(", ".push("]
                .iter()
                .any(|w| st.contains(w))
    };
    // 이어 붙이거나 돌려주어 나중에 부를 명령을 만드는 문장(`return [exe, 'hook', 'claude']`)
    let builds = |st: &str| {
        ["+", "split(", "return ", "dict("]
            .iter()
            .any(|w| st.contains(w))
    };
    // 그 글자가 든 파일이나 커밋 글을 쓰는 문장, 그 글자를 세고 찾는 문장, 글을 그대로 찍는 문장
    let edits = |st: &str| {
        let shown = |rest: &str| rest.trim_start_matches(['f', 'r']).starts_with(['\'', '"']);
        let words = [
            "replace(",
            "sub(",
            "write",
            "'commit'",
            "\"commit\"",
            "' in ",
            "\" in ",
            ".count(",
            ".find(",
            ".findall(",
            ".search(",
            ".index(",
            ".rindex(",
            ".startswith(",
        ];
        words.iter().any(|w| st.contains(w)) || st.split("print(").skip(1).any(shown)
    };
    let any = |events: &[&str]| events.iter().any(|e| code.contains(e));
    // 사람 입력을 적은 글은 따로 정한 함수(`fo('hook', 'claude', input=e)`)까지 넓게 본다
    let human = any(&["userpromptsubmit", "askuserquestion", "lastuserinput"]);
    let list = statements(code);
    let runs = list.iter().any(|st| calls(st));
    let mut told = list.iter().filter(|st| written(st));
    let split = |st: &str| (human || builds(st)) && !edits(st);
    let called = runs && told.any(|st| calls(st) || keeps(st) || split(st));
    // 무엇을 넣는지 글에 없으면(`input=open('x.json')`) 꾸민 입력으로 본다
    called && (human || !any(&["tooluse", "session", "stop"]))
}
