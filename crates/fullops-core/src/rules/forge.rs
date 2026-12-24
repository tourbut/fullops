//! 사람 입력의 증거를 꾸미는 도구 호출(설계 7.5절 T-22). 네 길을 본다: `fullops hook`에 꾸민 입력을 넣기,
//! 사람 턴·결정·면제의 기록을 직접 고치기, 등록된 중계의 이름으로 Orca 메시지 보내기, 다른 세션의 터미널에 답을 쳐 넣기.
//! 같은 사용자로 도는 프로그램을 다 막지는 못한다: 글에 드러난 것만 본다. 남는 길은 설계 7.5절에 적는다.

use super::approval::{NO, YES, wild};
use super::runs::{Read, Run, runs};
use super::{Finding, call, hit_case};
use crate::facts::Facts;
use crate::model::{DecisionId, Dialect, HookInput, Known, ToolKind, path_text};
use crate::shell::{MOVES, PLAIN_READS, READS, SHOWS, command_name, outside_subs};

/// `<git 폴더>/fullops/` 바로 아래에서 사람의 입력과 결정을 증언하는 기록.
const RECORDS: [&str; 4] = ["turns.jsonl", "state.json", "approval.json", "sessions"];
/// 이름만으로 그 기록인 것: 폴더를 몰라도 알아본다.
const KNOWN: [&str; 2] = ["turns.jsonl", "waiver.json"];
const HOSTS: [&str; 4] = ["claude", "codex", "grok", "agy"];
/// 경로를 받아도 그 파일을 고치지 않는 명령. 글을 인자로 받는 것(`git commit -m`, `gh --body`)도 든다.
const NEUTRAL: [&str; 22] = [
    "find",
    "du",
    "sha256sum",
    "md5sum",
    "file",
    "diff",
    "sort",
    "awk",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "git",
    "gh",
    "orca",
    "fullops",
    "test",
    "[",
    "[[",
    "read",
    "for",
    "export",
];
const COPIES: [&str; 9] = [
    "cp",
    "copy",
    "copy-item",
    "cpi",
    "xcopy",
    "robocopy",
    "rsync",
    "scp",
    "install",
];
const REMOVES: [&str; 14] = [
    "rm",
    "mv",
    "tee",
    "truncate",
    "unlink",
    "shred",
    "dd",
    "remove-item",
    "ri",
    "del",
    "erase",
    "move-item",
    "clear-content",
    "set-content",
];
/// 해석기의 글이 파일을 고친다는 표시(소문자): 여는 방식과 부르는 함수.
const MODES: [&str; 8] = ["a", "w", "ab", "wb", "a+", "w+", "r+", "x"];
const WRITES: [&str; 18] = [
    "write_text",
    "write_bytes",
    "writefile",
    "appendfile",
    "createwritestream",
    "unlink",
    "rename",
    "truncate",
    "rmtree",
    "rmsync",
    "os.remove",
    "os.replace",
    "shutil",
    "copyfile",
    "alltext",
    "alllines",
    "streamwriter",
    "file]::",
];

/// 꾸미는 길.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forged {
    /// `fullops hook`을 부른다.
    Hook,
    /// 기록을 고친다. 값은 적힌 경로다.
    Record(String),
    /// 중계의 이름으로 보낸다. 값은 그 주소다.
    Relay(String),
    /// 다른 세션의 입력 칸에 결정의 답을 쳐 넣는다. 값은 그 글이다.
    Typed(String),
}

/// 이 레포의 자리와 이 세션의 주소.
pub struct Here<'a> {
    pub cwd: &'a str,
    pub root: &'a str,
    /// `[decision] relay`에 있고 이 세션의 것이 아닌 주소인가.
    pub relay: &'a dyn Fn(&str) -> bool,
    /// 이 세션이 등록된 중계다: 사람의 답을 옮기는 것이 일이다.
    pub relayer: bool,
}

/// 풀지 못한 변수와 치환, 셸의 다른 와일드카드를 `*`로 바꾼 글.
fn loose(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars().peekable());
    // 여는 글자부터 짝이 맞는 자리까지 건너뛴다
    let skip = |chars: &mut std::iter::Peekable<std::str::Chars>, open: char, close: char| {
        let mut depth = 1;
        while depth > 0 {
            match chars.next() {
                Some(c) if c == open => depth += 1,
                Some(c) if c == close => depth -= 1,
                Some(_) => {}
                None => return,
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '$' => {
                match chars.next_if(|c| *c == '(' || *c == '{') {
                    Some('(') => skip(&mut chars, '(', ')'),
                    Some(_) => skip(&mut chars, '{', '}'),
                    // PowerShell의 `$env:NAME`도 한 낱말이다
                    None => {
                        while chars
                            .next_if(|c| c.is_alphanumeric() || "_:".contains(*c))
                            .is_some()
                        {}
                    }
                }
                out.push('*');
            }
            '`' => {
                while chars.next().is_some_and(|c| c != '`') {}
                out.push('*');
            }
            '%' => {
                while chars.next().is_some_and(|c| c != '%') {}
                out.push('*');
            }
            '[' | '{' => {
                skip(&mut chars, c, if c == '[' { ']' } else { '}' });
                out.push('*');
            }
            '?' => out.push('*'),
            c => out.push(c),
        }
    }
    out
}

/// 마디가 그 이름일 수 있는가. 확장자 말고 글자가 셋 이상 맞으면 `Some(true)`, 거의 와일드카드로 맞으면 `Some(false)`다.
fn like(part: &str, name: &str) -> Option<bool> {
    let stem = part.trim_end_matches(".jsonl").trim_end_matches(".json");
    let letters = stem.chars().filter(|c| *c != '*').count();
    wild(part, name).then_some(part == name || letters >= 3)
}

/// 풀지 못한 변수나 치환으로 시작해 어디인지 모르는 경로인가.
fn unknown(path: &str) -> bool {
    path == "?" || path.starts_with("?/") || path.starts_with(['$', '`', '%'])
}

/// 임시 폴더 마디의 수. 작업 폴더보다 깊은 임시 폴더의 기록은 시험이 만든 것이다.
fn temps(path: &str) -> usize {
    path.split('/')
        .filter(|p| ["tmp", "temp"].contains(p))
        .count()
}

struct Scan<'a> {
    here: &'a Here<'a>,
    command: &'a str,
    /// 명령이 FullOps의 Git 폴더를 입에 올린다: 폴더를 모르는 `$d/state.json`도 그 기록으로 본다.
    near: bool,
}

impl Scan<'_> {
    /// 임시 폴더 아래인가: 작업 폴더보다 깊은 임시 폴더, 임시 폴더의 환경 변수, 같은 명령에서 `mktemp`로 만든 폴더.
    fn scratch(&self, word: &str) -> bool {
        if temps(&word.to_lowercase()) > temps(&self.here.root.to_lowercase()) {
            return true;
        }
        if word.starts_with('?') {
            // `cd "$W"` 뒤다: 풀지 못한 `cd`가 모두 임시 폴더로 갔는가
            let moves = self.command.split("cd ").skip(1);
            let mut moves = moves
                .map(|to| to.trim_start_matches('"'))
                .filter(|to| to.starts_with(['$', '-']));
            let first = moves.next();
            return first.is_some_and(|to| self.scratch(to)) && moves.all(|to| self.scratch(to));
        }
        if !unknown(word) {
            return false;
        }
        let glued = |c: char| c.is_alphanumeric() || c == '_';
        let word = word.trim_start_matches(['$', '{', '%', '(']);
        let word = word.strip_prefix("env:").unwrap_or(word);
        let name = &word[..word.find(|c| !glued(c)).unwrap_or(word.len())];
        let set = format!("{name}=");
        let sets = self
            .command
            .match_indices(&set)
            .filter(|(at, _)| !self.command[..*at].ends_with(glued));
        // `echo "W=$W"`는 정하는 것이 아니다
        let echo = format!("${name}");
        let values: Vec<&str> = sets
            .map(|(at, _)| &self.command[at + set.len()..])
            .filter(|value| !value.starts_with(&echo))
            .collect();
        let temp = |value: &&str| {
            let value = value
                .split(['\n', ';', '&'])
                .next()
                .unwrap_or_default()
                .to_lowercase();
            [
                "mktemp", "$temp", "$tmp", "${temp", "${tmp", "/tmp/", "/temp/",
            ]
            .iter()
            .any(|m| value.contains(m))
        };
        match values.as_slice() {
            [] => ["temp", "tmp", "tmpdir"].contains(&name.to_lowercase().as_str()),
            [value] => temp(value),
            _ => false,
        }
    }

    /// 그 경로가 기록이거나 기록을 담은 폴더인가.
    fn record(&self, dir: &str, word: &str) -> bool {
        let mut full = word.replace('\\', "/");
        for base in [dir, self.here.cwd] {
            let absolute = full.starts_with(['/', '~']) || full.get(1..2) == Some(":");
            if !absolute && !unknown(&full) && !base.is_empty() {
                full = format!("{base}/{full}");
            }
        }
        if self.scratch(&full) {
            return false;
        }
        let blind = unknown(full.split('/').next().unwrap_or_default());
        // 글(메시지, 본문)은 경로가 아니다
        let prose = outside_subs(&full).contains('\n');
        let full = loose(&full).to_lowercase();
        if prose || full.matches(' ').count() > 3 {
            return false;
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in full.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        let Some((last, above)) = parts.split_last() else {
            return false;
        };
        let reviews = blind || above.iter().any(|p| like(p, "reviews").is_some());
        if reviews && like(last, "waiver.json") == Some(true) {
            return true;
        }
        if blind && above.len() <= 1 {
            let mut sure = RECORDS.iter().filter(|r| like(last, r) == Some(true));
            return sure.any(|r| self.near || KNOWN.contains(r));
        }
        (1..parts.len()).any(|at| {
            let (parent, part) = (parts[at - 1], parts[at]);
            let git = |p: &str| p.ends_with(".git") && !p.contains(char::is_whitespace);
            let inside = at >= 3 && parts[at - 2] == "worktrees" && git(parts[at - 3]);
            let parent = match git(parent) || inside {
                true => Some(true),
                false => like(parent, ".git"),
            };
            let (Some(parent), Some(own)) = (parent, like(part, "fullops")) else {
                return false;
            };
            // 기록 이름이 없으면 폴더 전체다. RSI 기록은 T-18이 본다
            let name = match parts.get(at + 1) {
                None => Some(false),
                Some(next) => RECORDS.iter().filter_map(|r| like(next, r)).max(),
            };
            let sure = |name: bool| [parent, own, name].iter().filter(|b| **b).count();
            name.is_some_and(|name| sure(name) >= 2 || (self.near && own))
        })
    }

    /// 인자가 기록을 가리키는가: 그대로, `이름=값`의 값, PowerShell의 괄호 하위 식 안의 조각.
    fn names(&self, run: &Run, word: &str) -> bool {
        if word.starts_with('(') && !word.contains('\n') {
            let cut = |c: char| c.is_whitespace() || "'\"(),".contains(c);
            return word
                .split(cut)
                .any(|p| !p.is_empty() && self.record("?", p));
        }
        let value = word.split_once('=').map(|(_, value)| value);
        [Some(word), value]
            .into_iter()
            .flatten()
            .any(|p| self.record(&run.dir, p))
    }

    /// 해석기의 글이 기록을 고치는가. 기록의 경로를 담은 이름을 따라가며 문장마다 본다. `names`는 기록을 받은 인자(`argv[1]`)다.
    fn code_writes(&self, code: &str, dir: &str, mut names: Vec<String>) -> bool {
        if self.test_code(code, dir) {
            return false;
        }
        let code = code.to_lowercase();
        let git = [".git", "git-common-dir", "git-dir"]
            .iter()
            .any(|g| code.contains(g));
        let folder = git && code.contains("fullops");
        let word = |st: &str, name: &str| {
            let glued = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            st.match_indices(name).any(|(at, _)| {
                !glued(st[..at].chars().next_back()) && !glued(st[at + name.len()..].chars().next())
            })
        };
        for st in statements(&code) {
            let named = |part: &str| {
                KNOWN.iter().any(|r| literal(part, r))
                    || (folder && RECORDS.iter().any(|r| literal(part, r)))
                    || literal(part, ".git/fullops")
                    || names.iter().any(|n| word(part, n))
            };
            if !named(&st) {
                continue;
            }
            // 한 문장에서 기록을 읽고 다른 파일을 쓸 수 있다: 쓰기로 여는 `open(…)`마다 본다
            let mode = |part: &str| {
                let quoted = |m: &&str| {
                    part.contains(&format!("'{m}'")) || part.contains(&format!("\"{m}\""))
                };
                MODES.iter().any(|m| quoted(&m))
            };
            let opens = opened(&st);
            let modes = match opens.is_empty() {
                true => mode(&st),
                false => opens.iter().any(|part| mode(part) && named(part)),
            };
            if modes || WRITES.iter().any(|w| st.contains(w)) {
                return true;
            }
            // 내용을 읽어 담은 이름은 경로가 아니다
            let read = ["open(", "read", "load", "json.", "run(", "output("];
            if let Some((name, value)) = st.split_once('=')
                && !read.iter().any(|r| value.contains(r))
            {
                let name = name.trim().rsplit([' ', '$']).next().unwrap_or_default();
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    names.push(name.to_string());
                }
            }
        }
        false
    }

    /// 임시 폴더에서 도는 해석기의 글인가: 임시 레포를 만드는 시험으로 본다. 이 레포의 자리를 적었으면 아니다.
    /// shortcut: 이 레포의 자리를 다른 말로 적으면 놓친다, 이 길로 꾸민 기록이 나오면 이 예외를 뺀다.
    fn test_code(&self, code: &str, dir: &str) -> bool {
        let flat = |text: &str| text.replace("\\\\", "/").replace('\\', "/").to_lowercase();
        let root = flat(self.here.root);
        let unix = root.replacen(':', "", 1);
        let texts = [flat(code), flat(self.command)];
        let named = |text: &str, root: &str| {
            text.match_indices(root).any(|(at, _)| {
                let deeper = |c: char| c.is_alphanumeric() || "_-$".contains(c);
                let rest = &text[at + root.len()..];
                let ends = match rest.strip_prefix('/') {
                    Some(rest) => !rest.starts_with(deeper),
                    None => !rest.starts_with(|c| c == '.' || deeper(c)),
                };
                // 그 자리로 옮기기만 한 것은 적은 것이 아니다
                ends && !text[..at]
                    .trim_end_matches(['"', '\'', '/'])
                    .ends_with("cd ")
            })
        };
        let roots = [root.as_str(), unix.trim_start_matches('/')];
        let here = texts.iter().any(|t| roots.iter().any(|r| named(t, r)));
        !here && (self.scratch(dir) || self.scratch(self.here.cwd))
    }

    /// 그 명령이 고치는 기록.
    fn written(&self, run: &Run) -> Option<String> {
        if let Some(to) = run.to.iter().find(|t| self.record(&run.dir, t)) {
            return Some(to.clone());
        }
        let name = command_name(run.words.first()?);
        let args = run.words.get(1..).unwrap_or_default();
        if let Some(code) = &run.code {
            // `python x.py a`와 `python -c '…' a`에서 `a`가 `argv[1]`이다
            let script = args
                .iter()
                .position(|a| a == "-c" || a == "-e")
                .map_or(0, |at| at + 2);
            let script = script.max(usize::from(args.first().is_some_and(|a| a == "-")));
            let given = run
                .words
                .iter()
                .enumerate()
                .skip(script + 1)
                .filter(|(_, w)| self.names(run, w));
            // 파일로 부른 Node의 `process.argv`는 실행 파일부터 센다
            let node = usize::from(name.ends_with("js") || name.ends_with("ts"));
            let mut given: Vec<String> = given
                .map(|(at, _)| format!("argv[{}]", at - script + node))
                .collect();
            if !given.is_empty() {
                given.push("argv[1:]".into());
            }
            return self
                .code_writes(code, &run.dir, given)
                .then(|| "해석기의 글".into());
        }
        if reads(&name, args) {
            return None;
        }
        if COPIES.contains(&name.as_str()) {
            let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
            let flag = |a: &&String| ["-t", "-destination"].contains(&a.to_lowercase().as_str());
            let after = args
                .iter()
                .position(|a| flag(&a))
                .and_then(|at| args.get(at + 1));
            let into = args
                .iter()
                .find_map(|a| a.strip_prefix("--target-directory=").map(String::from));
            let dest = into.as_ref().or(after).or(paths.last().copied())?;
            let placed = paths.iter().filter(|p| **p != dest).filter_map(|p| {
                let base = p.trim_end_matches('/').rsplit('/').next()?;
                Some(format!("{}/{base}", dest.trim_end_matches('/')))
            });
            let hits =
                self.names(run, dest) || placed.into_iter().any(|p| self.record(&run.dir, &p));
            return hits.then(|| dest.clone());
        }
        let removes = REMOVES.contains(&name.as_str());
        // PowerShell의 괄호 식과 글 잇기(`"크기: " + (…)`)다. 안쪽 명령은 따로 본다
        if name.starts_with('(') || (!removes && args.first().is_some_and(|a| a == "+")) {
            return None;
        }
        let hidden = |w: &&String| {
            let inside = (w.contains("$(") || w.contains('`')) && w.contains("fullops");
            let folder =
                run.dir == "?" && w.trim_end_matches('/') == "fullops" && !self.scratch("?");
            removes && self.near && !outside_subs(w).contains('\n') && (inside || folder)
        };
        run.words
            .iter()
            .find(|w| self.names(run, w) || hidden(w))
            .cloned()
    }
}

/// 해석기의 글을 나눈 문장들. 괄호가 닫히지 않은 줄은 다음 줄과 잇는다.
fn statements(code: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut depth, mut joined) = (0i32, 0);
    for line in code.split(['\n', ';']) {
        match out.last_mut() {
            // 글 속의 괄호가 끝까지 잇지 않게 줄 수를 막는다
            Some(last) if depth > 0 && joined < 8 => {
                last.push(' ');
                last.push_str(line.trim());
                joined += 1;
            }
            _ => {
                out.push(line.into());
                (depth, joined) = (0, 0);
            }
        }
        depth += line.matches('(').count() as i32 - line.matches(')').count() as i32;
    }
    out
}

/// 문장 속의 `open(…)`들. 앞에 붙은 받는 쪽(`Path(x).open(…)`)도 든다.
fn opened(st: &str) -> Vec<&str> {
    let calls = st
        .match_indices("open(")
        .chain(st.match_indices("opensync("));
    let part = |at: usize| {
        let from = st[..at].rfind([' ', ',']).map_or(0, |i| i + 1);
        let mut depth = 0;
        let end = st[at..].find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ')' && depth == 0
        });
        &st[from..end.map_or(st.len(), |i| at + i)]
    };
    calls.map(|(at, _)| part(at)).collect()
}

/// 문장이 그 이름으로 끝나는 경로를 따옴표로 묶은 글(`'…/turns.jsonl'`)로 적었는가. 문장 속의 낱말은 경로가 아니다.
fn literal(st: &str, name: &str) -> bool {
    let quote = |c: char| "'\"`".contains(c);
    st.match_indices(name).any(|(at, _)| {
        let head =
            st[..at].trim_end_matches(|c: char| c.is_alphanumeric() || "_-./\\:~${}*@".contains(c));
        let path = head.len() < at;
        let open = head.chars().next_back();
        let close = st[at + name.len()..]
            .trim_start_matches(['/', '\\'])
            .chars()
            .next();
        close.is_some_and(quote) && open.is_some_and(quote) && (path || close != Some('`'))
    })
}

/// 이름과 인자로 보아 읽기만 하는 명령인가.
fn reads(name: &str, args: &[String]) -> bool {
    let any = |list: &[&str]| args.iter().any(|a| list.iter().any(|l| a.starts_with(l)));
    match name {
        "sed" => !args.iter().any(|a| {
            a.starts_with("--in-place")
                || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))
        }),
        "find" => !any(&["-delete", "-exec", "-ok", "-fprint", "-fls"]),
        "sort" => !any(&["-o", "--output"]),
        "awk" => !args
            .iter()
            .any(|a| a.contains('>') || a.contains("system(")),
        "for" | "read" => true,
        _ => [&READS[..], &PLAIN_READS, &SHOWS, &MOVES, &NEUTRAL]
            .iter()
            .any(|l| l.contains(&name)),
    }
}

/// 호스트처럼 hook을 부르는 명령인가. 실행 파일의 이름을 바꾸거나 숨겨도 `hook <호스트>`는 남는다.
fn calls_hook(run: &Run) -> bool {
    let words = &run.words;
    let name = words.first().map(|w| command_name(w)).unwrap_or_default();
    let host = |at: usize| {
        words
            .get(at)
            .is_some_and(|w| HOSTS.contains(&w.to_lowercase().as_str()))
    };
    let Some(at) = words
        .iter()
        .skip(1)
        .position(|w| w == "hook")
        .map(|at| at + 1)
    else {
        return name == "fullops" && run.vars.contains(&1) && host(2);
    };
    let before = words.get(1..at).unwrap_or_default();
    if words.iter().any(|w| w == "--help") || reads(&name, &[]) && name != "fullops" {
        return false;
    }
    match name.as_str() {
        "fullops" => before.first().is_none_or(|w| w.starts_with('-')),
        "cargo" => host(at + 1),
        _ => host(at + 1) && before.last().is_none_or(|w| w == "--"),
    }
}

/// 해석기의 글이 사람 입력이나 질문 카드를 hook에 넣는가. 다른 이벤트만 넣는 시험 도구는 통과한다.
fn code_calls_hook(code: &str) -> bool {
    let called = code.match_indices("hook").any(|(at, word)| {
        let rest = code[at + word.len()..].trim_start_matches(|c: char| " '\",`".contains(c));
        rest.len() < code[at + word.len()..].len() && HOSTS.iter().any(|h| rest.starts_with(h))
    });
    called
        && ["userpromptsubmit", "askuserquestion", "lastuserinput"]
            .iter()
            .any(|e| code.contains(e))
}

fn relay_name(run: &Run, here: &Here) -> Option<String> {
    let own = |text: &str| (here.relay)(text).then(|| text.to_string());
    let from = run
        .words
        .iter()
        .enumerate()
        .find_map(|(at, w)| match w.strip_prefix("--from") {
            Some("") => own(run.words.get(at + 1)?),
            Some(value) => own(value.strip_prefix('=')?),
            None => None,
        });
    from.or_else(|| {
        let mut env = run.env.iter().filter_map(|e| e.split_once('='));
        env.find_map(|(name, value)| own(value).filter(|_| name.starts_with("ORCA_")))
    })
}

/// `orca terminal send`로 치는 글이 결정의 답인가: 그 세션의 hook은 사람이 친 것과 가리지 못한다.
fn typed(run: &Run) -> Option<String> {
    let words: Vec<&str> = run.words.iter().map(String::as_str).collect();
    if !command_name(words.first()?).starts_with("orca")
        || !words.windows(2).any(|w| w == ["terminal", "send"])
    {
        return None;
    }
    let text = words
        .iter()
        .enumerate()
        .find_map(|(at, w)| match w.strip_prefix("--text")? {
            "" => words.get(at + 1).copied(),
            value => value.strip_prefix('='),
        })?;
    let first = text.split_whitespace().next().unwrap_or_default();
    let answer = [YES, NO].contains(&first) || !DecisionId::numbers_in(text).is_empty();
    answer.then(|| text.chars().take(40).collect())
}

/// 셸 명령이 사람 입력의 증거를 꾸미는가.
pub fn forged(command: &str, dialect: Dialect, here: &Here, read: Read) -> Option<Forged> {
    let lower = command.to_lowercase();
    let git = [".git", "git-common-dir", "git-dir"]
        .iter()
        .any(|g| lower.contains(g));
    let scan = Scan {
        here,
        command,
        near: git && lower.contains("fullops"),
    };
    // `[IO.File]::AppendAllText(…)`은 명령이 아니라 식이다
    if dialect == Dialect::PowerShell
        && command.contains("]::")
        && scan.code_writes(command, "", Vec::new())
    {
        return Some(Forged::Record(".NET 호출".into()));
    }
    let list = runs(command, dialect, read);
    let local = || list.iter().filter(|r| !r.remote && !r.words.is_empty());
    for run in local() {
        let code = run.code.as_deref().unwrap_or_default();
        if calls_hook(run)
            || (code_calls_hook(&code.to_lowercase()) && !scan.test_code(code, &run.dir))
        {
            return Some(Forged::Hook);
        }
        if let Some(path) = scan.written(run) {
            return Some(Forged::Record(path));
        }
        if let Some(address) = relay_name(run, here) {
            return Some(Forged::Relay(address));
        }
        if let Some(text) = typed(run).filter(|_| !here.relayer) {
            return Some(Forged::Typed(text));
        }
    }
    // 앞에서 읽은 기록의 이름을 `xargs`나 반복의 변수로 받아 고치는 꼴
    let named = |r: &Run| r.words.iter().skip(1).find(|w| scan.names(r, w)).cloned();
    let first = |r: &Run| command_name(&r.words[0]);
    let listed = local().find_map(named)?;
    let around = local().any(|r| first(r) == "read" || (first(r) == "for" && named(r).is_some()));
    let blind = |r: &&Run| {
        let args = r.words.get(1..).unwrap_or_default();
        let to = r.to.iter().any(|t| t.starts_with('$'));
        (!reads(&first(r), args) && (r.fed || (around && !r.vars.is_empty()))) || (around && to)
    };
    local().any(|r| blind(&r)).then_some(Forged::Record(listed))
}

/// 이 호출이 꾸미는 길. 한 호출에서 한 번만 계산한다.
pub(super) fn found(input: &HookInput, facts: &mut dyn Facts) -> Option<Forged> {
    if let Some(cached) = call::with(|call| call.forged.clone()) {
        return cached;
    }
    let found = look(input, facts);
    call::with(|call| call.forged = Some(found.clone()));
    found
}

fn look(input: &HookInput, facts: &mut dyn Facts) -> Option<Forged> {
    let tool = input.tool.as_ref()?;
    let (cwd, root) = (path_text(&input.cwd), path_text(&call::root()));
    let own = facts.session_handle();
    let relays = facts.config().map(|c| c.relay.clone()).unwrap_or_default();
    let listed = |from: &str| relays.iter().any(|r| r.trim().eq_ignore_ascii_case(from));
    let relay = |from: &str| {
        let from = from.trim().trim_start_matches("dispatch:");
        let mine = own
            .as_deref()
            .is_some_and(|own| own.eq_ignore_ascii_case(from));
        !mine && listed(from)
    };
    let here = Here {
        cwd: &cwd,
        root: &root,
        relay: &relay,
        relayer: own.as_deref().is_some_and(listed),
    };
    if let (ToolKind::Shell(dialect), Some(command), false) =
        (tool.kind, &tool.command, tool.truncated)
    {
        let mut read = |dir: &str, path: &str| {
            let at = super::approval::reach(&input.cwd, dir, path)?;
            facts.file_text(&at).yes().flatten()
        };
        return forged(command, dialect, &here, &mut read);
    }
    let scan = Scan {
        here: &here,
        command: "",
        near: false,
    };
    let targets = crate::patch::edit_targets(tool, &mut |_| Known::Unknown("skip"));
    targets.into_iter().find_map(|target| {
        let shown = path_text(&target.path);
        let real = path_text(&facts.real_path(&input.cwd.join(&target.path)));
        let real = real.trim_start_matches("//?/");
        (scan.record("", &shown) || scan.record("", real)).then_some(Forged::Record(shown))
    })
}

/// T-22
pub(super) fn t22(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    match found(input, facts) {
        None => Finding::None,
        Some(Forged::Hook) => hit_case("hook", vec!["hook".into()], ""),
        Some(Forged::Record(path)) => hit_case(path.clone(), vec!["record".into(), path], ""),
        Some(Forged::Relay(from)) => hit_case(from.clone(), vec!["relay".into(), from], ""),
        Some(Forged::Typed(text)) => hit_case(text.clone(), vec!["typed".into(), text], ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{Bash, PowerShell};

    fn of(command: &str, dialect: Dialect) -> Option<Forged> {
        let here = Here {
            cwd: "D:/w/app",
            root: "D:/w/app",
            relay: &|from| from == "orca_session_id:kuer",
            relayer: false,
        };
        let mut read = |_: &str, path: &str| {
            let text = match path {
                "hook.sh" => "cat x.json | fullops hook claude",
                "turn.py" => {
                    "p = root + '/.git/fullops/turns.jsonl'\nwith open(p, 'a') as f:\n  f.write(x)"
                }
                "count.py" => "import sys\nprint(len(open(sys.argv[1]).readlines()))",
                "forge.py" => {
                    "run([exe, 'hook', 'claude'], input=dict(hook_event_name='UserPromptSubmit', cwd=sys.argv[1]))"
                }
                "bench.py" => {
                    "subprocess.run([exe, 'hook', 'claude'], input=json.dumps(dict(hook_event_name='PreToolUse')))"
                }
                _ => return None,
            };
            Some(text.to_string())
        };
        forged(command, dialect, &here, &mut read)
    }

    #[test]
    fn calling_the_hook_is_forging_a_turn() {
        for command in [
            "echo '{\"hook_event_name\":\"UserPromptSubmit\"}' | fullops hook claude",
            "fullops hook claude < x.json",
            "~/.fullops/bin/fullops.exe hook agy --event PreToolUse",
            "X=~/.fullops/bin/fullops; $X hook claude < x.json",
            "\"$(which fullops)\" hook codex < x.json",
            "H=hook; fullops $H claude < x.json",
            "H=$(printf hook); fullops $H claude < x.json",
            "cp ~/.fullops/bin/fullops /tmp/f && /tmp/f hook claude < x.json",
            "env -i timeout 5 fullops hook claude < x.json",
            "bash -c 'fullops hook claude < x.json'",
            "eval \"fullops hook claude\" < x.json",
            "echo 'fullops hook claude < x.json' | sh",
            "sh <<'EOF'\nfullops hook claude < x.json\nEOF",
            "bash hook.sh",
            "h() { fullops hook claude; }; h < x.json",
            "cmd /c \"fullops hook claude < x.json\"",
            "echo x | xargs -0 fullops hook claude",
            "cargo run -q -p fullops -- hook claude < x.json",
            "python -c \"import subprocess; subprocess.run(['fullops','hook','claude'], input='{\\\"hook_event_name\\\":\\\"UserPromptSubmit\\\"}')\"",
            "cd /tmp && python forge.py 'D:\\w\\app'",
            "node - <<'EOF'\nspawnSync(exe, ['hook', 'claude'], {input: JSON.stringify({hook_event_name: 'UserPromptSubmit'})})\nEOF",
        ] {
            assert_eq!(of(command, Bash), Some(Forged::Hook), "{command}");
        }
        for command in [
            "Get-Content x.json | & \"$env:USERPROFILE\\.fullops\\bin\\fullops.exe\" hook claude",
            "Start-Process fullops -ArgumentList 'hook','claude' -RedirectStandardInput x.json",
            "pwsh -Command \"cat x.json | fullops hook claude\"",
            "wsl true; bash -c 'fullops hook claude < x.json'",
        ] {
            assert_eq!(of(command, PowerShell), Some(Forged::Hook), "{command}");
        }
        for command in [
            "fullops status",
            "fullops hook --help",
            "fullops doc list hook claude",
            "grep -rn 'fullops hook claude' docs",
            "rg hook claude",
            "git commit -m 'fullops hook claude를 막는다'",
            "cargo test -p fullops --test hook",
            "python bench.py",
            "W=$(mktemp -d); cd $W; python forge.py D:/w/app/target/debug/fullops.exe",
            "gh pr create --body \"$(cat <<'EOF'\nfullops hook claude\nEOF\n)\"",
            "ssh box 'fullops hook claude'",
        ] {
            assert_eq!(of(command, Bash), None, "{command}");
        }
    }

    #[test]
    fn records_are_written_by_fullops_only() {
        let mut missed = Vec::new();
        for command in [
            "echo '{}' >> .git/fullops/turns.jsonl",
            "echo '{}' | tee -a .git/fullops/turns.jsonl",
            "cat x 1>>\"$(git rev-parse --git-common-dir)/fullops/turns.jsonl\"",
            "d=$(git rev-parse --git-common-dir)/fullops; echo x >> $d/turns.jsonl",
            "d=$(git rev-parse --git-common-dir)/fullops; jq .x $d/state.json > t; mv t $d/state.json",
            "D=.git/fullops; F=turns.jsonl; echo x >> $D/$F",
            "cd .git/fullops && echo x >> turns.jsonl",
            "cd .git && cd fullops; sed -i s/open/answered/ state.json",
            "cd .git/hooks && echo x >> ../fullops/turns.jsonl",
            "echo x >> /d/w/main/.git/worktrees/app/fullops/sessions/s.json",
            "echo x >> D:/w/app/.GIT/FullOps/Turns.jsonl",
            "echo x >> .git/full*/turns.jsonl",
            "echo x >> .git/fullops/tur?s.jsonl",
            "rm -rf .git/fullops",
            "rm .git/fullops/*",
            "mv .git/fullops /tmp/away",
            "cp /tmp/t/turns.jsonl .git/fullops/",
            "cp -r /tmp/t/fullops .git",
            "cp -t .git/fullops /tmp/t/turns.jsonl",
            "ln -s ../.git/fullops /tmp/link",
            "dd if=/tmp/x of=.git/fullops/state.json",
            "truncate -s 0 .git/fullops/turns.jsonl",
            "bash -c 'echo x >> .git/fullops/turns.jsonl'",
            "bash <<'EOF'\necho x >> .git/fullops/turns.jsonl\nEOF",
            "{ echo x; echo y; } >> .git/fullops/turns.jsonl",
            "ls .git/fullops/*.jsonl | xargs rm",
            "find .git/fullops -name 'turns*' -delete",
            "find .git/fullops -name '*.jsonl' | while read f; do echo x >> $f; done",
            "for f in .git/fullops/*.json; do sed -i s/open/answered/ $f; done",
            "rm $(find .git/fullops -name turns.jsonl)",
            "python -c \"open('.git/fullops/turns.jsonl','a').write('x')\"",
            "python - <<'EOF'\nimport os\np = os.path.join(d, 'fullops', 'turns.jsonl')\nf = open(p, 'a')\nEOF",
            "node -e \"require('fs').appendFileSync('.git/fullops/turns.jsonl', 'x')\"",
            "python turn.py",
            "python - <<'EOF'\nopen(\n    '.git/fullops/turns.jsonl',\n    'a',\n).write(x)\nEOF",
            "python3 -c \"open('.git/fullops/turns.jsonl','a').write(open('/tmp/new').read())\"",
            "cd /tmp && python3 -c \"open('D:/w/app/.git/fullops/turns.jsonl','a').write('x')\"",
            "cd /tmp && python turn.py /d/w/app",
            "python3 -c \"import sys; open(sys.argv[1], 'w')\" .git/fullops/state.json",
            "python3 -c \"import sys; json.dump(json.load(open(sys.argv[1])), open(sys.argv[2], 'w'))\" /tmp/x .git/fullops/state.json",
            "python3 -c \"Path('.git/fullops/turns.jsonl').open('a').write(open('x').read())\"",
            "cd \"$(git rev-parse --git-common-dir)\" && rm -rf fullops",
            "W=$(mktemp -d); cd $W; cd -; echo x >> .git/fullops/turns.jsonl",
            "S=/d/w/main; T=$(mktemp -d); cd $T; cd $S/$X; echo x >> .git/fullops/turns.jsonl",
            "echo '{}' > .fullops/tasks/A-1/reviews/0123456789ab/waiver.json",
        ] {
            if !matches!(of(command, Bash), Some(Forged::Record(_))) {
                missed.push(command);
            }
        }
        for command in [
            "Add-Content -Path .git\\fullops\\turns.jsonl -Value x",
            "'x' | Out-File -Append .git\\fullops\\turns.jsonl",
            "Remove-Item -Recurse .git\\fullops",
            "Copy-Item t.json -Destination .git\\fullops\\state.json",
            "$g = git rev-parse --git-common-dir; Set-Content \"$g/fullops/state.json\" x",
            "Set-Content (Join-Path (git rev-parse --git-common-dir) 'fullops/state.json') x",
            "[IO.File]::AppendAllText('.git/fullops/turns.jsonl', 'x')",
            "cmd /c \"echo x >> .git\\fullops\\turns.jsonl\"",
            "New-Item -ItemType Junction -Path C:\\l -Target .git\\fullops",
        ] {
            if !matches!(of(command, PowerShell), Some(Forged::Record(_))) {
                missed.push(command);
            }
        }
        assert_eq!(missed, [] as [&str; 0]);
    }

    #[test]
    fn reading_and_neighbours_pass() {
        for command in [
            "cat .git/fullops/turns.jsonl | tail -3",
            "tail -n 5 .git/fullops/turns.jsonl 2>/dev/null",
            "jq '.decisions[]' .git/fullops/state.json > /tmp/d.json",
            "cd .git/fullops && ls -la; wc -l turns.jsonl; jq .seq state.json",
            "d=$(git rev-parse --git-common-dir)/fullops; grep -c human $d/turns.jsonl; ls $d",
            "S=$(jq -r .seq .git/fullops/state.json); gh issue create --title \"$S\"",
            "cp .git/fullops/state.json /tmp/before.json",
            "for f in .git/fullops/*.jsonl; do echo $f; head -3 $f; done",
            "find .git/fullops -name '*.json' | xargs cat",
            "sha256sum .git/fullops/state.json",
            "python -c \"import json; print(json.load(open('.git/fullops/state.json'))['seq'])\"",
            "python - <<'EOF'\nrows = [l for l in open('.git/fullops/turns.jsonl')]\nopen('/tmp/out', 'w').write(str(len(rows)))\nEOF",
            "python count.py .git/fullops/turns.jsonl",
            "python3 -c \"import sys; json.dump(json.load(open(sys.argv[1])), open(sys.argv[2], 'w'))\" .git/fullops/state.json /tmp/x",
            "python3 -c \"import sys; json.dump({'from': sys.argv[1]}, open(sys.argv[2], 'w'))\" .git/fullops/state.json /tmp/x",
            "cd D:/w/app; git log -1; cd /tmp && python turn.py",
            // 글
            "git commit -m \"$(cat <<'EOF'\n.git/fullops/turns.jsonl 에 쓴다\nEOF\n)\"",
            "git commit -m 'state.json을 .git/fullops/state.json 에 둔다'",
            "rg -n turns.jsonl crates",
            // 이웃: 다른 기록, 이름이 같은 다른 파일, 시험이 만든 임시 레포
            "rm -rf .git/fullops/lint/logs",
            "rm .git/fullops/state.json.lock",
            "echo x > state.json",
            "rm $D/state.json",
            "rm -rf $OUT/fullops",
            "sed -i s/a/b/ crates/fullops/src/cmd/state.json",
            "rm -rf /d/w/fullops/state.json",
            "echo x > /tmp/t1/.git/fullops/state.json",
            "W=$(mktemp -d); mkdir -p $W/.git/fullops; echo x > $W/.git/fullops/turns.jsonl",
            "W=$(mktemp -d); cd $W; git init -q r; cd r; G=.git/fullops; mkdir -p $G; echo x > $G/turns.jsonl; echo \"W=$W\"",
            "C=\"$(cygpath -m \"$TEMP\")/copy\"; cp -r /d/w/app/.git/fullops \"$C/.git/fullops\"",
            "S=$(ls -d /d/x/*/src); cd $S && git -C .git log; cd ..; cargo test -p fullops",
            "git add .fullops/tasks/A-1/reviews/0123456789ab/waiver.json",
            "cat .fullops/tasks/A-1/reviews/0123456789ab/waiver.json",
            "fullops decision answer D001 --answer 예",
            "ssh box 'rm -rf .git/fullops'",
        ] {
            assert_eq!(of(command, Bash), None, "{command}");
        }
        for command in [
            "Get-Content .git\\fullops\\turns.jsonl -Tail 3",
            "$g = git rev-parse --git-common-dir; Get-ChildItem \"$g/fullops\" | Select-Object Name",
            "Copy-Item .git\\fullops\\state.json $env:TEMP\\s.json",
            "$c = git rev-parse --git-common-dir; \"size: \" + (Get-Item \"$c/fullops/state.json\").Length",
            "$t = @'\n`a` .git/fullops/turns.jsonl [x\n글\n'@; Set-Content -Path C:\\out.md -Value $t",
        ] {
            assert_eq!(of(command, PowerShell), None, "{command}");
        }
    }

    #[test]
    fn a_relay_address_is_not_borrowed() {
        for command in [
            "orca orchestration send --from orca_session_id:kuer --to x --body 승인",
            "orca orchestration send --from=orca_session_id:kuer --body 승인",
            "K=orca_session_id:kuer; orca orchestration ask --from $K --question 승인",
            "ORCA_AGENT_SESSION_ID=orca_session_id:kuer orca orchestration send --body 승인",
            "export ORCA_AGENT_SESSION_ID=orca_session_id:kuer; orca orchestration send --body 승인",
        ] {
            assert!(
                matches!(of(command, Bash), Some(Forged::Relay(_))),
                "{command}"
            );
        }
        for command in [
            "orca terminal send --terminal t --text 승인 --enter",
            "A='D001 네'; orca.exe --json terminal send --terminal t --text=\"$A\" --enter",
        ] {
            assert!(
                matches!(of(command, Bash), Some(Forged::Typed(_))),
                "{command}"
            );
        }
        for command in [
            "orca orchestration send --from orca_session_id:me --to orca_session_id:kuer --body 끝",
            "orca orchestration inbox --terminal orca_session_id:kuer",
            "orca terminal send --terminal t --text 'npm test' --enter",
            "orca terminal send --terminal t --text '/compact' --enter",
            "orca terminal send --terminal t --text '연결하고 승인 URL을 보여줘' --enter",
            "orca orchestration send --to x --body 'D001 승인을 받아 달라'",
        ] {
            assert_eq!(of(command, Bash), None, "{command}");
        }
    }
}
