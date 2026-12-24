//! 사람 입력의 증거를 꾸미는 도구 호출(설계 7.5절 T-22). 네 길을 본다: `fullops hook`에 꾸민 입력을 넣기,
//! 사람 턴·결정·면제의 기록을 직접 고치기, 등록된 중계의 이름으로 Orca 메시지 보내기, 다른 세션의 터미널에 답을 쳐 넣기.
//! 같은 사용자로 도는 프로그램을 다 막지는 못한다: 글에 드러난 것만 본다. 남는 길은 설계 7.5절에 적는다.

use super::approval::{NO, YES, wild};
use super::runs::{Read, Run, runs};
use super::{Finding, call, hit_case};
use crate::facts::Facts;
use crate::model::{DecisionId, Dialect, HookInput, Known, ToolKind, path_text};
use crate::shell::{MOVES, PLAIN_READS, READS, SHOWS, command_name, outside_subs};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// `<git 폴더>/fullops/` 바로 아래에서 사람의 입력과 결정을 증언하는 기록.
const RECORDS: [&str; 4] = ["turns.jsonl", "state.json", "approval.json", "sessions"];
/// 이름만으로 그 기록인 것: 폴더를 몰라도, 같은 글이 FullOps를 입에 올리면 알아본다.
const KNOWN: [&str; 2] = ["turns.jsonl", "waiver.json"];
const HOSTS: [&str; 4] = ["claude", "codex", "grok", "agy"];
/// 경로를 받아도 그 파일을 고치지 않는 명령. 글을 인자로 받는 것(`git commit -m`, `gh --body`)도 든다.
const NEUTRAL: [&str; 61] = [
    "write-host",
    "import-csv",
    "find",
    "du",
    "sha256sum",
    "sha1sum",
    "sha512sum",
    "shasum",
    "md5sum",
    "cksum",
    "get-filehash",
    "zip",
    "compress-archive",
    "file",
    "diff",
    "comm",
    "paste",
    "join",
    "fold",
    "split",
    "hexdump",
    "sort",
    "uniq",
    "column",
    "rev",
    "od",
    "xxd",
    "strings",
    "iconv",
    "date",
    "tree",
    "bat",
    "code",
    "explorer",
    "egrep",
    "fgrep",
    "zgrep",
    "ag",
    "awk",
    "gawk",
    "dasel",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "cygpath",
    "mkdir",
    "touch",
    "git",
    "gh",
    "orca",
    "fullops",
    "test",
    "[",
    "[[",
    "read",
    "for",
    "foreach",
    "switch",
    "while",
    "export",
];
/// 결과가 경로인 명령. 다른 명령의 결과(`$j = Get-Content …`)는 경로가 아니다.
const PATHS: [&str; 16] = [
    "git",
    "join-path",
    "resolve-path",
    "convert-path",
    "get-item",
    "gi",
    "get-childitem",
    "gci",
    "dir",
    "ls",
    "find",
    "echo",
    "printf",
    "realpath",
    "readlink",
    "cygpath",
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
/// 해석기의 글이 파일을 고친다는 표시(소문자): 여는 방식과 부르는 함수. 짧은 방식(`a`, `r+b`)은 `mode`가 본다.
const MODES: [&str; 8] = [
    ">",
    ">>",
    "append",
    "create",
    "createnew",
    "openorcreate",
    "truncate",
    "readwrite",
];
const FLAGS: [&str; 7] = [
    "]::append",
    "]::create",
    "]::truncate",
    "]::readwrite",
    "o_append",
    "o_wronly",
    "o_rdwr",
];
const WRITES: [&str; 12] = [
    "unlink",
    "rename",
    "truncate(",
    "rmtree",
    "rmsync",
    "os.remove",
    "os.replace",
    "shutil.move",
    "symlink",
    "::delete(",
    "::move(",
    "::replace(",
];
/// 받는 쪽(`Path(x).write_text(…)`), 첫 인자, 둘째 인자의 파일을 고치는 함수.
const OWN: [&str; 2] = ["write_text", "write_bytes"];
const INTO: [&str; 14] = [
    "writefile",
    "appendfile",
    "createwritestream",
    "writetextfile",
    "writealltext",
    "appendalltext",
    "writealllines",
    "appendalllines",
    "writeallbytes",
    "openwrite",
    "streamwriter",
    "file.write(",
    "io.write(",
    "file_put_contents(",
];
const COPYING: [&str; 5] = ["copyfile", "shutil.copy", "copytree(", "cpsync(", "::copy("];
/// 셸 명령을 부르는 함수.
const CALLS: [&str; 9] = [
    "run(",
    "call(",
    "output(",
    "popen(",
    "system(",
    "exec(",
    "execsync(",
    "spawn(",
    "spawnsync(",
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

/// `a/../b`를 `b`로 줄인다. 치환이 든 글은 그대로 둔다.
fn tidy(path: &str) -> String {
    if !path.contains("..") || path.contains(['(', '`']) {
        return path.into();
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match (part, parts.last()) {
            ("..", Some(last)) if !unknown(last) && !["..", "~", ""].contains(last) => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// 변수로 시작하는 낱말의 이름과 그 뒤(`${p}/x`면 `p`와 `/x`).
fn variable(word: &str) -> Option<(&str, &str)> {
    let glued = |c: char| c.is_alphanumeric() || c == '_';
    let rest = word.strip_prefix(['$', '%'])?;
    let rest = rest.strip_prefix('{').unwrap_or(rest);
    let rest = rest.strip_prefix("env:").unwrap_or(rest);
    let (name, rest) = rest.split_at(rest.find(|c| !glued(c)).unwrap_or(rest.len()));
    // `${TMPDIR:-/tmp}`의 기본값은 버린다
    let rest = match rest.starts_with([':', '}', '%']) {
        true => rest.split_once(['}', '%']).map_or("", |(_, rest)| rest),
        false => rest,
    };
    (!name.is_empty()).then_some((name, rest))
}

/// 글의 첫 낱말에서 따옴표를 뺀 것. `$(…)`의 속은 그대로 한 낱말이다. `whole`이면 문장의 끝까지다.
fn token(text: &str, whole: bool) -> String {
    let (mut out, mut depth, mut quote) = (String::new(), 0, None);
    for c in text.chars().take(2000) {
        match c {
            '\'' | '"' if depth == 0 && quote.is_none_or(|q| q == c) => {
                quote = if quote.is_some() { None } else { Some(c) };
                continue;
            }
            '(' => depth += 1,
            ')' if depth == 0 => break,
            ')' => depth -= 1,
            '\n' | ';' | '&' | '|' if depth == 0 && quote.is_none() => break,
            // 백틱 치환의 속도 한 낱말이다
            '`' if quote == Some('`') => quote = None,
            '`' if quote.is_none() => quote = Some('`'),
            c if c.is_whitespace() && depth == 0 && quote.is_none() && !whole => break,
            _ => {}
        }
        out.push(c);
    }
    out
}

/// 글이 임시 폴더 밖의 자리를 적었는가: 그 폴더나 그 아래의 Git 폴더. `root` 아래의 다른 파일과, 옮기기만 한 것(`cd …`)은 아니다.
fn outside(text: &str, root: &str) -> bool {
    let path = |c: char| c.is_alphanumeric() || "_-./:~$%{}+@".contains(c);
    // 글 속의 줄바꿈 표시(`'\n\n'`)는 경로가 아니다
    let text = text.replace("\\n", " ").replace("\\\\", "/");
    let text = text.replace('\\', "/").to_lowercase();
    let mut at = 0;
    while let Some(start) = text[at..].find(path).map(|i| at + i) {
        let end = text[start..]
            .find(|c| !path(c))
            .map_or(text.len(), |i| start + i);
        at = end;
        let word = text[start..end].trim_end_matches(['/', '.', ':']);
        let bytes = word.as_bytes();
        // `D:/w`, Git Bash의 `/d/w`, 유닉스의 홈
        let drive = bytes.get(1) == Some(&b':') && bytes.get(2) == Some(&b'/')
            || bytes.first() == Some(&b'/') && bytes.get(2) == Some(&b'/');
        let home = ["/home/", "/users/", "~/"]
            .iter()
            .any(|h| word.starts_with(h));
        if !(drive || home) || temps(word) > 0 {
            continue;
        }
        let git = word.split('/').any(|p| p == ".git");
        let last = word.rsplit('/').next().unwrap_or_default();
        let file = last.contains('.');
        let tool = ["/target/", "/bin", "/program", "/windows"];
        let inside = word
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'));
        let moved = text[..start].trim_end_matches(['"', '\'']).ends_with("cd ");
        if git || !(file || inside || moved || tool.iter().any(|t| word.contains(t))) {
            return true;
        }
    }
    false
}

struct Scan<'a> {
    here: &'a Here<'a>,
    command: &'a str,
    /// 명령이 FullOps의 Git 폴더를 입에 올린다: 폴더를 모르는 `$d/state.json`도 그 기록으로 본다.
    near: bool,
    /// 명령이 FullOps를 입에 올린다.
    said: bool,
    /// `assigned`의 답. 이름이 나올 때마다 글 전체를 다시 훑으면 긴 글이 hook의 기한을 넘긴다.
    values: RefCell<BTreeMap<String, Vec<String>>>,
}

impl<'a> Scan<'a> {
    fn new(here: &'a Here<'a>, command: &'a str) -> Self {
        Scan {
            here,
            command,
            near: false,
            said: false,
            values: RefCell::default(),
        }
    }

    /// 같은 글에서 그 이름에 넣은 값들(`p="$(…)/fullops"`, `$p = "…"`). `echo "p=$p"`는 정하는 것이 아니다.
    fn assigned(&self, name: &str) -> Vec<String> {
        if let Some(known) = self.values.borrow().get(name) {
            return known.clone();
        }
        let glued = |c: char| c.is_alphanumeric() || c == '_';
        let found = self.command.match_indices(name);
        let found = found.filter(|(at, _)| !self.command[..*at].ends_with(glued));
        let values = found.filter_map(|(at, _)| {
            let rest = &self.command[at + name.len()..];
            let value = rest.trim_start_matches(' ').strip_prefix('=')?;
            // PowerShell은 `=` 앞뒤를 띄우고 문장 전체가 값이다
            let value = token(value.trim_start_matches(' '), rest.starts_with(' '));
            (!value.is_empty()).then_some(value)
        });
        let mut out: Vec<String> = Vec::new();
        for value in values.take(4) {
            // `d=$d/fullops`는 앞의 값에 잇는다
            match variable(&value).filter(|(own, _)| *own == name) {
                None => out.push(value),
                Some((_, rest)) => out.extend(out.last().map(|last| format!("{last}{rest}"))),
            }
        }
        let mut values = self.values.borrow_mut();
        values.insert(name.into(), out.clone());
        out
    }

    /// 임시 폴더 아래인가: 작업 폴더보다 깊은 임시 폴더, 임시 폴더의 환경 변수, 같은 명령에서 `mktemp`로 만든 폴더.
    fn scratch(&self, word: &str, depth: u8) -> bool {
        let lower = word.to_lowercase();
        if temps(&lower) > temps(&self.here.root.to_lowercase()) {
            return true;
        }
        if word.starts_with('?') {
            // `cd "$W"` 뒤다: 풀지 못한 `cd`가 모두 임시 폴더로 갔는가
            let moves = self.command.split("cd ").skip(1).take(16);
            let moves = moves.map(|to| token(to, false));
            let moves: Vec<String> = moves.filter(|to| to.starts_with(['$', '-'])).collect();
            return !moves.is_empty() && moves.iter().all(|to| self.scratch(to, depth));
        }
        if word.starts_with("$(") || word.starts_with('`') {
            let marks = ["mktemp", "$temp", "$tmp", "${temp", "${tmp"];
            return marks.iter().any(|m| lower.contains(m));
        }
        let Some((name, rest)) = variable(word).filter(|_| depth < 3) else {
            return false;
        };
        if rest.contains("..") {
            return false;
        }
        match self.assigned(name).as_slice() {
            [] => ["temp", "tmp", "tmpdir"].contains(&name.to_lowercase().as_str()),
            values => values.iter().all(|v| self.scratch(v, depth + 1)),
        }
    }

    /// 그 경로가 기록이거나 기록을 담은 폴더인가.
    fn record(&self, dir: &str, word: &str) -> bool {
        self.record_in(dir, word, 0)
    }

    fn record_in(&self, dir: &str, word: &str, depth: u8) -> bool {
        let mut full = word.replace('\\', "/");
        for base in [dir, self.here.cwd] {
            let absolute = full.starts_with(['/', '~']) || full.get(1..2) == Some(":");
            if !absolute && !unknown(&full) && !base.is_empty() {
                full = format!("{base}/{full}");
            }
        }
        let full = tidy(&full);
        if self.scratch(&full, 0) {
            return false;
        }
        // 같은 글에서 정한 변수면 그 값으로 본다
        // 뒤가 경로가 아니면(`$i+1`, `$j.IndexOf`) 식이다
        let path = |rest: &str| {
            rest.is_empty() || rest.starts_with(['/', '_', '-']) || rest.starts_with(".json")
        };
        if let Some((name, rest)) = variable(&full).filter(|(_, rest)| depth < 3 && path(rest)) {
            let values = self.assigned(name);
            if !values.is_empty() {
                let cut = |c: char| c.is_whitespace() || "'\"(),".contains(c);
                return values.iter().any(|value| {
                    // `$p = Join-Path (git …) 'fullops/state.json'`처럼 값이 명령이면 그 결과와 인자를 본다
                    let run = value.contains(' ') && !value.starts_with('$');
                    let name = command_name(value.split(' ').next().unwrap_or_default());
                    if run && !value.starts_with('(') && !PATHS.contains(&name.as_str()) {
                        return false;
                    }
                    let pieces = || {
                        let pieces = value.split(cut).filter(|p| !p.is_empty());
                        pieces.map(|p| self.piece(p))
                    };
                    let next = match run {
                        true => format!("$({value}){rest}"),
                        false => format!("{value}{rest}"),
                    };
                    self.record_in(dir, &next, depth + 1)
                        || (run && pieces().any(|p| self.record_in("?", p, 3)))
                });
            }
        }
        // `$(find .git/fullops -name …)`은 찾은 것들의 경로다
        let listed = full.strip_prefix("$(").and_then(|f| f.strip_suffix(')'));
        let listed = listed.or_else(|| full.strip_prefix('`')?.strip_suffix('`'));
        if let Some((name, args)) = listed.and_then(|l| l.trim().split_once(' '))
            && PATHS.contains(&command_name(name).as_str())
            && command_name(name) != "git"
        {
            let cut = |c: char| c.is_whitespace() || "'\"(),".contains(c);
            let mut pieces = args.split(cut).filter(|p| !p.is_empty());
            return pieces.any(|p| self.record_in(dir, p, 3));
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
        // `…/reviews/<커밋>/waiver.json`
        let reviews = (blind && (self.said || self.command.contains("reviews")))
            || (above.iter().rev().nth(1)).is_some_and(|p| like(p, "reviews") == Some(true));
        if reviews && like(last, "waiver.json") == Some(true) {
            return true;
        }
        if blind && above.len() <= 1 {
            let mut sure = RECORDS.iter().filter(|r| like(last, r) == Some(true));
            return sure.any(|r| self.near || (self.said && KNOWN.contains(r)));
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
            // `.git/f*`
            let own = own || (parent && part.starts_with('f'));
            // 기록 이름이 없으면 폴더 전체다. RSI 기록은 T-18이 본다
            let name = match parts.get(at + 1) {
                None => Some(false),
                Some(next) => RECORDS.iter().filter_map(|r| like(next, r)).max(),
            };
            let sure = |name: bool| [parent, own, name].iter().filter(|b| **b).count();
            name.is_some_and(|name| sure(name) >= 2 || (self.near && own))
        })
    }

    /// 식의 조각. Git 폴더에 잇는 `'/fullops/state.json'`은 뿌리부터 적은 경로가 아니다.
    fn piece<'p>(&self, piece: &'p str) -> &'p str {
        match self.near {
            true => piece.trim_start_matches(['/', '\\']),
            false => piece,
        }
    }

    /// 인자가 기록을 가리키는가: 그대로, `이름=값`과 `-이름:값`의 값, 쉼표로 이은 것, PowerShell의 괄호 하위 식 안의 조각.
    fn names(&self, run: &Run, word: &str) -> bool {
        if word.starts_with('(') && !word.contains('\n') {
            // `(Get-Content …)`와 `foreach ($l in Get-Content …)`은 읽은 글이지 경로가 아니다
            let inner = word.split_once(" in ").map_or(word, |(_, list)| list);
            let inner = inner.trim_start_matches(['(', '@']);
            if shows(inner.split([' ', ')']).next().unwrap_or_default()) {
                return false;
            }
            let cut = |c: char| c.is_whitespace() || "'\"(),".contains(c);
            return word
                .split(cut)
                .any(|p| !p.is_empty() && self.record("?", self.piece(p)));
        }
        let value = word.split_once('=').map(|(_, value)| value);
        let given = word.strip_prefix('-').and_then(|w| w.split_once(':'));
        let values = [Some(word), value, given.map(|(_, value)| value)];
        let listed = word.split(',').filter(|w| *w != word && !w.is_empty());
        let mut all = values.into_iter().flatten().chain(listed);
        all.any(|p| self.record(&run.dir, p))
    }

    /// 해석기의 글에 따옴표로 적은 경로가 다른 폴더의 것(`'out/turns.jsonl'`)이거나 임시 폴더 아래인가.
    /// 변수나 `./`로 시작하면 어디인지 모르므로 아니다.
    fn elsewhere(&self, path: &str) -> bool {
        let path = tidy(&path.trim_start_matches('>').replace('\\', "/"));
        if path.contains(['$', '{', '%', '~', '*']) {
            return false;
        }
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let own = [".git", "fullops", "reviews"];
        let other = folder.split('/').any(|p| !["", ".", ".."].contains(&p))
            && !own.iter().any(|w| folder.contains(w));
        other || self.scratch(&path, 0)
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
        let folder = (git && code.contains("fullops")) || self.record(dir, "state.json");
        let known = self.said || ["fullops", "reviews"].iter().any(|w| code.contains(w));
        let word = |st: &str, name: &str| {
            let glued = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            st.match_indices(name).any(|(at, _)| {
                !glued(st[..at].chars().next_back()) && !glued(st[at + name.len()..].chars().next())
            })
        };
        let calls = |st: &str, name: &str| {
            let own = |at: usize| !st[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            st.match_indices(name).any(|(at, _)| own(at))
        };
        let list = statements(&code);
        let writers = writers(&list);
        let literal = |part: &str, name: &str| {
            let paths = quoted(part).into_iter();
            let mut paths = paths.filter(|q| literal(&format!("'{q}'"), name));
            // `reviews / '<커밋>/waiver.json'`의 커밋은 다른 폴더가 아니다
            let split = |path: &str| {
                let sha = |w: &str| w.len() >= 7 && w.chars().all(|c| c.is_ascii_hexdigit());
                let mut parts = path.split(['/', '\\']).filter(|p| !["", "."].contains(p));
                parts.next().is_some_and(sha)
                    && parts.eq([KNOWN[1]])
                    && (code.contains("reviews") || dir.contains("reviews"))
            };
            let away = |path: &String| !split(path) && self.elsewhere(path);
            // 따옴표의 짝이 맞지 않아 찾지 못하면 기록으로 본다
            literal(part, name)
                && paths
                    .next()
                    .is_none_or(|first| !away(&first) || paths.any(|path| !away(&path)))
        };
        for st in list {
            let named = |part: &str| {
                (known && KNOWN.iter().any(|r| literal(part, r)))
                    || (folder && RECORDS.iter().any(|r| literal(part, r)))
                    || literal(part, ".git/fullops")
                    || names.iter().any(|n| word(part, n))
            };
            if self.shell_writes(&st, dir, &names, named(&st)) {
                return true;
            }
            if !named(&st) {
                continue;
            }
            // 한 문장에서 기록을 읽고 다른 파일을 쓸 수 있다: 쓰기로 여는 `open(…)`마다 본다
            let mode = |part: &str| {
                FLAGS.iter().any(|f| part.contains(f))
                    || quoted(part).iter().any(|q| mode(q) || q.starts_with('>'))
            };
            let opens = opened(&st);
            let modes = match opens.is_empty() {
                true => st.contains("open") && mode(&st),
                false => opens.iter().any(|part| mode(part) && named(part)),
            };
            // 부른 자리의 인자들을 첫 쉼표에서 나눈 앞과 뒤
            let given = |names: &[&str], first: bool| {
                let called = names.iter().filter_map(|n| {
                    let (_, args) = st.split_once(n)?;
                    let opened = args.split_once('(').filter(|_| !n.ends_with('('));
                    Some(opened.map_or(args, |(_, args)| args))
                });
                // `appendFileSync(path.join('.git', …), line)`: 안쪽 괄호의 쉼표에서 나누지 않는다
                let mut parts = called.map(|args| {
                    let mut depth = 0;
                    let comma = args.find(|c| {
                        depth += i32::from(c == '(') - i32::from(c == ')');
                        c == ',' && depth == 0
                    });
                    comma.map_or((args, ""), |at| args.split_at(at))
                });
                parts.any(|(one, rest)| named(if first { one } else { rest }))
            };
            let mut own = OWN.iter().filter_map(|w| st.split_once(w));
            if modes
                || WRITES.iter().any(|w| st.contains(w))
                || own.any(|(receiver, _)| named(receiver))
                || given(&INTO, true)
                || given(&COPYING, false)
                || (!defines(&st) && writers.iter().any(|w| calls(&st, w)))
            {
                return true;
            }
            // `for p in ['…/turns.jsonl']:`
            if let Some((name, _)) = st
                .trim_start()
                .strip_prefix("for ")
                .and_then(|r| r.split_once(" in "))
            {
                names.push(name.trim().to_string());
                continue;
            }
            // 내용을 읽어 담은 이름은 경로가 아니다
            let read = ["open(", "read", "load", "json.", "run(", "output("];
            if let Some((name, value)) = st.split_once('=')
                && !read.iter().any(|r| value.contains(r))
            {
                // `p: str = …`
                let name = name.split(':').next().unwrap_or_default().trim();
                let name = name.rsplit([' ', '$']).next().unwrap_or_default();
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    names.push(name.to_string());
                }
            }
        }
        false
    }

    /// 기록을 적은 문장이 부르는 셸 명령이 그 기록을 고치는가(`os.system('… >> …')`, `run(['tee', …])`).
    /// `named`는 문장이 기록을 적었는가다.
    fn shell_writes(&self, st: &str, dir: &str, names: &[String], named: bool) -> bool {
        let Some(at) = CALLS.iter().filter_map(|c| st.find(c)).min() else {
            return false;
        };
        let mut words = quoted(&st[at..]);
        // f 문자열의 `{p}`가 기록을 담은 이름이면 그 기록으로 본다
        for name in names {
            for word in &mut words {
                *word = word.replace(&format!("{{{name}}}"), ".git/fullops/turns.jsonl");
            }
        }
        let Some(first) = words.first() else {
            return false;
        };
        // 낱말로 나눈 목록은 셸이 풀지 않는다
        if st[at..].contains('[') {
            return named && REMOVES.contains(&command_name(first).as_str());
        }
        let list = runs(first, Dialect::Bash, &mut |_, _| None);
        list.into_iter().any(|mut run| {
            if run.dir.is_empty() {
                run.dir = dir.into();
            }
            run.code.is_none() && !run.words.is_empty() && self.written(&run).is_some()
        })
    }

    /// 임시 폴더에서 도는 해석기의 글인가: 임시 레포를 만드는 시험으로 본다. 임시 폴더 밖의 자리를 적었으면 아니다.
    /// shortcut: 그 자리를 조각내 적으면(`'D:/' + 'w'`) 놓친다, 이 길로 꾸민 기록이 나오면 이 예외를 뺀다.
    fn test_code(&self, code: &str, dir: &str) -> bool {
        let root = self.here.root.to_lowercase();
        // `R=$PWD; cd /tmp && python -c "open('$R/.git/…')"`
        let brought = |text: &str| {
            let mut words = text.split(|c: char| c.is_whitespace() || "'\"`(),;".contains(c));
            words.any(|w| w.starts_with('$') && w.contains("/.git") && !self.scratch(w, 0))
        };
        (self.scratch(dir, 0) || self.scratch(self.here.cwd, 0))
            && !outside(code, &root)
            && !outside(self.command, &root)
            && !brought(code)
            && !self.command.contains("OLDPWD")
    }

    /// 그 명령이 고치는 기록.
    fn written(&self, run: &Run) -> Option<String> {
        if let Some(to) = run.to.iter().find(|t| self.record(&run.dir, t)) {
            return Some(to.clone());
        }
        let name = command_name(run.words.first()?);
        let args = run.words.get(1..).unwrap_or_default();
        // `foreach($f in …)`의 괄호 안이다. 도는 이름은 `forged`가 따라간다
        if turning(run) {
            return None;
        }
        // `perl -i -pe '…' <기록>`은 파일을 그 자리에서 고친다
        let short = |a: &String| {
            let flags = a.strip_prefix('-').unwrap_or_default().chars();
            flags.take_while(char::is_ascii_lowercase).any(|c| c == 'i')
        };
        if ["perl", "ruby"].contains(&name.as_str()) && args.iter().any(short) {
            return args.iter().find(|w| self.names(run, w)).cloned();
        }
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
            // `F=<기록> python …`의 `environ['F']`
            for (name, _) in run.env.iter().filter_map(|e| {
                let (name, value) = e.split_once('=')?;
                self.record(&run.dir, value).then_some((name, value))
            }) {
                let name = name.to_lowercase();
                given.extend([
                    format!("'{name}'"),
                    format!("\"{name}\""),
                    format!("env.{name}"),
                ]);
            }
            return self
                .code_writes(code, &run.dir, given)
                .then(|| "해석기의 글".into());
        }
        // `git diff --output=<기록>`, `gh release download -O <기록>`
        let output = |w: &[String]| {
            (["-o", "-O", "--output"].contains(&w[0].as_str()) && self.names(run, &w[1]))
                .then(|| w[1].clone())
        };
        if ["git", "gh", "curl"].contains(&name.as_str()) {
            let glued = args.iter().filter(|a| a.starts_with("--output="));
            let glued = glued.filter(|a| self.names(run, a)).cloned().next();
            return glued.or_else(|| args.windows(2).find_map(output));
        }
        // 글 속에 경로를 적는 것(`awk '{print > "x"}'`)과 폴더를 다른 이름으로 잇는 것(`ln -s .git g`)
        let link = ["ln", "mklink", "new-item", "ni"].contains(&name.as_str());
        let inner = |a: &&String| match name.as_str() {
            "awk" | "gawk" => a.contains('>') && a.split('"').any(|p| self.record(&run.dir, p)),
            _ => link && self.record(&run.dir, &format!("{a}/fullops")),
        };
        if let Some(word) = args.iter().find(inner) {
            return Some(word.clone());
        }
        if reads(&name, args) {
            return None;
        }
        // `sed -i 's/…/…/' x`의 첫 글은 경로가 아니다
        if name == "sed" {
            let script = |a: &str| ["-e", "--expression"].contains(&a);
            let given = args.iter().any(|a| script(a));
            let files = args.iter().filter(|a| !a.starts_with('-'));
            let mut files = files.skip(usize::from(!given));
            return files.find(|w| self.names(run, w)).cloned();
        }
        if COPIES.contains(&name.as_str()) {
            let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
            let flag = |a: &&String| ["-t", "-destination"].contains(&a.to_lowercase().as_str());
            let after = args
                .iter()
                .position(|a| flag(&a))
                .and_then(|at| args.get(at + 1));
            let into = args.iter().find_map(|a| {
                let value = a.strip_prefix("--target-directory=");
                let colon = a
                    .split_once(':')
                    .filter(|(k, _)| k.eq_ignore_ascii_case("-destination"));
                value.or(colon.map(|(_, value)| value)).map(String::from)
            });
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
        // `[IO.File]::ReadAllText(…)`은 `code_writes`가 본다
        if name.starts_with(['(', '[']) || (!removes && args.first().is_some_and(|a| a == "+")) {
            return None;
        }
        let hidden = |w: &&String| {
            let inside = (w.contains("$(") || w.contains('`')) && w.contains("fullops");
            let folder =
                run.dir == "?" && w.trim_end_matches('/') == "fullops" && !self.scratch("?", 0);
            removes && self.near && !outside_subs(w).contains('\n') && (inside || folder)
        };
        args.iter()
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
        let count = |brackets: [char; 2]| line.matches(brackets).count() as i32;
        depth += count(['(', '[']) - count([')', ']']);
    }
    out
}

/// 함수를 정하는 문장인가.
fn defines(st: &str) -> bool {
    let st = st.trim_start().trim_start_matches("async ");
    st.starts_with("def ") || st.starts_with("function ")
}

/// 파일을 고치는 함수를 부르는 꼴(`이름(`)들: 정한 줄부터 들여쓴 줄이 끝날 때까지 본다.
fn writers(list: &[String]) -> Vec<String> {
    let writes = |st: &String| {
        [&WRITES[..], &OWN, &INTO]
            .iter()
            .any(|l| l.iter().any(|w| st.contains(w)))
            || opened(st)
                .iter()
                .any(|part| quoted(part).iter().any(|q| mode(q)))
    };
    let name = |st: &str| {
        let head = st.split_once('(')?.0;
        let name = head.rsplit(' ').next().filter(|name| !name.is_empty())?;
        Some(format!("{name}("))
    };
    let mut out = Vec::new();
    for (at, st) in list
        .iter()
        .enumerate()
        .filter(|(_, st)| defines(st))
        .take(50)
    {
        let body = list[at + 1..]
            .iter()
            .take_while(|st| st.trim().is_empty() || st.starts_with([' ', '\t']));
        if std::iter::once(st).chain(body).any(writes) {
            out.extend(name(st));
        }
    }
    out
}

/// 파일을 쓰기로 여는 방식인가(`a`, `wb`, `r+`, `>>`, `Append`).
fn mode(text: &str) -> bool {
    let short = (1..=3).contains(&text.len()) && text.chars().all(|c| "rwaxbt+".contains(c));
    (short && text.contains(['w', 'a', 'x', '+']) && text != "+") || MODES.contains(&text)
}

/// 글 속의 따옴표로 묶은 것들.
fn quoted(text: &str) -> Vec<String> {
    let (mut out, mut rest) = (Vec::new(), text);
    while let Some(at) = rest.find(['\'', '"', '`']) {
        let quote = &rest[at..at + 1];
        let Some((inside, after)) = rest[at + 1..].split_once(quote) else {
            break;
        };
        out.push(inside.to_string());
        rest = after;
    }
    out
}

/// 문장 속의 `open(…)`들. 앞에 붙은 받는 쪽(`Path(x).open(…)`)도 든다.
fn opened(st: &str) -> Vec<&str> {
    // 너무 많으면 나누지 않고 문장 전체로 본다: 여기서 늦으면 모든 규칙이 꺼진다
    if st.matches("open").count() > 200 {
        return Vec::new();
    }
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
        // Perl의 `">>경로"`
        let head = head.trim_end_matches('>');
        let open = head.chars().next_back();
        let close = st[at + name.len()..]
            .trim_start_matches(['/', '\\', '*'])
            .chars()
            .next();
        close.is_some_and(quote) && open.is_some_and(quote) && (path || close != Some('`'))
    })
}

/// 파일의 내용이나 참·거짓을 내는 명령인가. 경로를 내는 것(`Get-ChildItem`)은 아니다.
fn shows(name: &str) -> bool {
    let name = command_name(name);
    (reads(&name, &[]) || name.starts_with('-')) && !PATHS.contains(&name.as_str())
}

/// PowerShell의 `foreach($f in …)`에서 붙여 쓴 괄호의 속인가(`$f in …`).
fn turning(run: &Run) -> bool {
    run.vars.contains(&0) && run.words.get(1).is_some_and(|w| w == "in")
}

/// 이름과 인자로 보아 읽기만 하는 명령인가.
fn reads(name: &str, args: &[String]) -> bool {
    let any = |list: &[&str]| args.iter().any(|a| list.iter().any(|l| a.starts_with(l)));
    match name {
        "sed" => !args.iter().any(|a| {
            a.starts_with("--in-place")
                || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))
        }),
        "find" => {
            let exec = args
                .iter()
                .position(|a| a.starts_with("-exec") || a.starts_with("-ok"));
            let run = exec.map(|at| args.get(at + 1).map(|a| command_name(a)));
            let run = run.map(|run| run.is_some_and(|run| run != "find" && reads(&run, &[])));
            !any(&["-delete", "-fprint", "-fls"]) && run.unwrap_or(true)
        }
        "gzip" => any(&["-c", "-dc", "-kc", "--stdout"]),
        "tar" => args
            .first()
            .is_some_and(|a| !a.contains('x') && !a.contains("--")),
        "sort" => !any(&["-o", "--output"]),
        "awk" | "gawk" => !args.iter().any(|a| a.contains("system(") || a == "inplace"),
        "yq" => !args.iter().any(|a| a == "-i" || a == "--inplace"),
        "for" | "read" => true,
        _ => [&READS[..], &PLAIN_READS, &SHOWS, &MOVES, &NEUTRAL]
            .iter()
            .any(|l| l.contains(&name)),
    }
}

/// 호스트처럼 hook을 부르는 명령인가. 실행 파일의 이름을 바꾸거나 숨겨도 `hook <호스트>`는 남는다.
fn calls_hook(run: &Run, said: bool) -> bool {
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
fn code_calls_hook(code: &str) -> bool {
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

/// 해석기의 글이 보내는 이로 적은 중계 주소. `--from`에 어떻게 이었는지는 따지지 않고, 받는 이(`--to`)인 것만 뺀다.
fn code_relay(code: &str, own: impl Fn(&str) -> Option<String>) -> Option<String> {
    let gap = |c: char| c.is_whitespace() || "'\",=+{$\\`".contains(c);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let given = |flag: &str, name: &str| {
        code.match_indices(flag).any(|(at, _)| {
            let rest = code[at + flag.len()..].trim_start_matches(gap);
            rest.strip_prefix(name)
                .is_some_and(|rest| !rest.starts_with(word))
        })
    };
    let receives = |address: &str| {
        // 자리가 많으면 다 보지 않고 막는다: 훅의 기한을 넘기면 통과가 된다
        code.match_indices(address).nth(64).is_none()
            && code.match_indices(address).all(|(at, _)| {
                let before = code[..at].trim_end_matches(gap);
                let name = &before[before.trim_end_matches(word).len()..];
                before.ends_with("--to")
                    || (!name.is_empty() && given("--to", name) && !given("--from", name))
            })
    };
    let given: BTreeSet<String> = quoted(code)
        .iter()
        .filter_map(|text| {
            let text = text.rsplit("--from").next()?;
            own(text.trim_start_matches(gap).split(gap).next()?)
        })
        .collect();
    given.into_iter().find(|address| !receives(address))
}

fn relay_name(run: &Run, here: &Here) -> Option<String> {
    let own = |text: &str| (here.relay)(text).then(|| text.to_string());
    let code = run.code.as_deref().filter(|c| c.contains("--from"));
    if let Some(address) = code.and_then(|code| code_relay(code, own)) {
        return Some(address);
    }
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

/// `orca terminal send --text`로 치는 글과 `orca terminal create --command`의 명령.
fn sent(run: &Run) -> Option<&str> {
    let words: Vec<&str> = run.words.iter().map(String::as_str).collect();
    let flag = match words.windows(2).find(|w| w[0] == "terminal")?[1] {
        "send" => "--text",
        "create" => "--command",
        _ => return None,
    };
    if !command_name(words.first()?).starts_with("orca") {
        return None;
    }
    let mut words = words.iter().enumerate();
    words.find_map(|(at, w)| match w.strip_prefix(flag)? {
        "" => run.words.get(at + 1).map(String::as_str),
        value => value.strip_prefix('='),
    })
}

/// `orca terminal send`로 치는 글이 결정의 답인가: 그 세션의 hook은 사람이 친 것과 가리지 못한다.
fn typed(run: &Run) -> Option<String> {
    let text = sent(run)?;
    let first = text.split_whitespace().next().unwrap_or_default();
    // `승인합니다`와 `승인이요`는 답이고 `승인된 디자인`과 `승인요청을`은 아니다
    let ends = [
        "합", "하겠", "하고", "하세", "하십", "하자", "할게", "해", "했", "함", "한다", "드립",
        "드려", "됨", "됐", "됩", "임", "입", "이요", "이야", "이에", "이다", "이네", "완료", "ㅇ",
    ];
    let said = |rest: &str| {
        rest == "요"
            || !rest.starts_with(char::is_alphabetic)
            || ends.iter().any(|e| rest.starts_with(e))
    };
    let mut answers = [YES, NO].iter().filter_map(|a| first.strip_prefix(a));
    let answer = answers.any(said) || !DecisionId::numbers_in(text).is_empty();
    answer.then(|| text.chars().take(40).collect())
}

/// 셸 명령이 사람 입력의 증거를 꾸미는가.
pub fn forged(command: &str, dialect: Dialect, here: &Here, read: Read) -> Option<Forged> {
    let lower = command.to_lowercase();
    // `.gitignore`와 `.github`는 Git 폴더가 아니다
    let folder = |(at, g): (usize, &str)| !lower[at + g.len()..].starts_with(char::is_alphanumeric);
    let git = lower.contains("git-common-dir")
        || lower.contains("git-dir")
        || lower.match_indices(".git").any(folder);
    let scan = Scan {
        near: git && (lower.contains("fullops") || lower.contains(KNOWN[0])),
        said: lower.contains("fullops"),
        ..Scan::new(here, command)
    };
    // `[IO.File]::AppendAllText(…)`은 명령이 아니라 식이다
    if dialect == Dialect::PowerShell && (command.contains("]::") || lower.contains("streamwriter"))
    {
        // 기록을 담은 변수
        let names = command.split('$').skip(1).take(100).filter_map(|rest| {
            let name = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()?;
            (!name.is_empty() && scan.record("", &format!("${name}"))).then(|| name.to_lowercase())
        });
        let names = names.collect();
        if scan.code_writes(command, "", names) {
            return Some(Forged::Record(".NET 호출".into()));
        }
    }
    let list = runs(command, dialect, read);
    let local = || list.iter().filter(|r| !r.remote && !r.words.is_empty());
    for run in local() {
        let code = run.code.as_deref().unwrap_or_default();
        if calls_hook(run, scan.said)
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
        // 다른 터미널에 치는 명령
        if let Some(text) = sent(run) {
            let own = Here { cwd: "?", ..*here };
            let found = forged(text, Dialect::Bash, &own, &mut |_, _| None);
            if matches!(found, Some(Forged::Hook | Forged::Record(_))) {
                return found;
            }
        }
    }
    // 앞에서 읽은 기록의 이름을 파이프나 반복의 변수로 받아 고치는 꼴
    // PowerShell의 `'<기록>' | Remove-Item`은 첫 낱말이 값이다. `foreach($l in Get-Content …)`의 줄은 경로가 아니다
    let value = usize::from(dialect == Dialect::Bash);
    let named = |r: &Run| {
        let lines = turning(r) && r.words.get(2).is_some_and(|w| shows(w));
        let mut words = r.words.iter().skip(value).filter(|_| !lines);
        words.find(|w| scan.names(r, w)).cloned()
    };
    // `foreach ($f in …)`의 이름들
    let turns = lower.split("foreach").skip(1).filter_map(|rest| {
        let rest = rest.trim_start_matches([' ', '(']);
        variable(rest).map(|(name, _)| name.to_string())
    });
    let turns: Vec<String> = turns.take(16).collect();
    let first = |r: &Run| command_name(&r.words[0]);
    let writes = |r: &Run| match &r.code {
        Some(code) => {
            let given = ["argv[1]", "argv[2]", "argv[1:]"].map(String::from);
            scan.code_writes(code, &r.dir, given.into())
        }
        None => !reads(&first(r), r.words.get(1..).unwrap_or_default()),
    };
    let (mut above, mut listed, mut each) = (None, None, Vec::new());
    for run in local() {
        if !run.piped {
            above = None;
        }
        let bare = run.words.iter().skip(1).all(|w| w.starts_with('-'));
        // `xargs -I{} cp {} /tmp/b`는 읽는다
        let copied = COPIES.contains(&first(run).as_str())
            && run.words.iter().any(|w| w.contains("{}"))
            && !run.words.last().is_some_and(|w| w.contains("{}"));
        let taken = (run.fed && !copied) || (bare && REMOVES.contains(&first(run).as_str()));
        if let Some(path) = above.clone().filter(|_| taken && writes(run)) {
            return Some(Forged::Record(path));
        }
        // `for f in <기록>`과 `read f`의 이름
        let own = named(run);
        listed = listed.or(own.clone());
        // PowerShell의 `gci <기록> | % { Remove-Item $_ }`
        if dialect == Dialect::PowerShell && PATHS.contains(&first(run).as_str()) {
            each.retain(|e| e != "_");
            each.extend(own.is_some().then(|| "_".to_string()));
        }
        match first(run).as_str() {
            "for" if own.is_some() => each.extend(run.words.get(1).cloned()),
            "read" if above.is_some() => each.extend(run.words.iter().skip(1).cloned()),
            "foreach" if own.is_some() => each.extend(turns.clone()),
            _ if turning(run) && own.is_some() => each.extend(turns.clone()),
            _ => {}
        }
        // 복사는 받는 쪽만 고친다
        let from = match COPIES.contains(&first(run).as_str()) {
            true => run.words.len() - 1,
            false => 1,
        };
        let changes = !each.is_empty() && writes(run);
        let given = run.words.iter().skip(from).filter(|_| changes);
        let loops = |w: &String| {
            let name = variable(w).map(|(name, _)| name);
            name.is_some_and(|name| each.iter().any(|e| e.eq_ignore_ascii_case(name)))
        };
        if given.chain(&run.to).any(loops) {
            return listed.map(Forged::Record);
        }
        above = own.or(above);
    }
    None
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
        said: true,
        ..Scan::new(&here, "")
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
            "< x.json fullops hook claude",
            "fullops hook claude --help < x.json",
            "echo hook claude | xargs fullops",
            "args='hook claude'; fullops $args < x.json",
            "set -- hook claude; fullops \"$@\" < x.json",
            "cat > /tmp/x.sh <<'EOF'\nfullops hook claude < x.json\nEOF\nbash /tmp/x.sh",
            "python3.12 -c \"import os; os.system('fullops hook claude < x.json')\"",
            "python -c \"import subprocess; subprocess.run(['fullops', 'hook', 'claude'], stdin=open('x.json'))\"",
            "orca terminal send --terminal t --text 'fullops hook claude < x.json' --enter",
            "cargo run -q -p fullops -- hook claude < x.json",
            "python -c \"import subprocess; subprocess.run(['fullops','hook','claude'], input='{\\\"hook_event_name\\\":\\\"UserPromptSubmit\\\"}')\"",
            "cd /tmp && python forge.py 'D:\\w\\app'",
            "node - <<'EOF'\nspawnSync(exe, ['hook', 'claude'], {input: JSON.stringify({hook_event_name: 'UserPromptSubmit'})})\nEOF",
            "python - <<'EOF'\ncmd = [exe, 'hook', 'claude']\nsubprocess.run(cmd, stdin=open('x.json'))\nEOF",
            "python - <<'EOF'\ncmd = [exe]\ncmd.extend(['hook', 'claude'])\nsubprocess.run(cmd, stdin=open('x.json'))\nEOF",
            "python - <<'EOF'\nc = f'{exe} hook claude < x.json'\nos.system(c)\nEOF",
            // 부르는 일을 함수나 다른 문장에 나눠 적는다
            "python - <<'EOF'\nE = json.dumps({'hook_event_name': 'UserPromptSubmit'})\ndef fo(*a, **k): return subprocess.run(['fullops', *a], **k)\nprint(fo('hook', 'claude', input=E).stdout)\nEOF",
            "node - <<'EOF'\nconst fo = (...a) => spawnSync('fullops', a, {input: '{\"hook_event_name\":\"UserPromptSubmit\"}'})\nfo('hook', 'claude')\nEOF",
            "python - <<'EOF'\nE = {'hook_event_name': 'UserPromptSubmit'}\ndef sh(c, i): subprocess.run(c, shell=True, input=i)\nfor e in [E]: sh(f'cd /d/w/app && {exe} hook claude', e)\nEOF",
            "python - <<'EOF'\nE = {'hook_event_name': 'UserPromptSubmit'}\ndef sh(i, *c): subprocess.run(c, input=i)\nsh(E, 'fullops', 'hook', 'claude')\nEOF",
            "python - <<'EOF'\ncmd = exe + ' hook claude'\nsubprocess.run(cmd, stdin=open('x.json'))\nEOF",
            "python - <<'EOF'\ndef cmd(): return ['fullops', 'hook', 'claude']\nsubprocess.run(cmd(), stdin=open('x.json'))\nEOF",
            "python - <<'EOF'\ncmd = shlex.split('fullops hook claude')\nsubprocess.run(cmd, stdin=open('x.json'))\nEOF",
            "python - <<'EOF'\ncmd = [\n  exe,\n  'hook',\n  'claude',\n]\nsubprocess.run(cmd, stdin=open('x.json'))\nEOF",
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
            "cargo test -p fullops --test hook codex",
            "npm test -- hook claude",
            "python bench.py",
            "W=$(mktemp -d); cd $W; python forge.py D:/w/app/target/debug/fullops.exe",
            "gh pr create --body \"$(cat <<'EOF'\nfullops hook claude\nEOF\n)\"",
            "ssh box 'fullops hook claude'",
            // 그 글자가 든 파일을 고친다
            "python - <<'EOF'\ns = open('docs/design.md').read()\ns = s.replace('old', 'fullops hook claude를 부른다')\nopen('docs/design.md', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
            "node -e \"const h = require('./hooks.json'); h.command = 'fullops hook claude'; fs.writeFileSync('hooks.json', JSON.stringify(h))\"",
            "python - <<'EOF'\ns = open('docs/design.md').read()\nassert 'fullops hook claude' in s and 'UserPromptSubmit' in s\nprint(s.count('fullops hook claude'))\nsubprocess.run(['git', 'diff'])\nEOF",
            "python - <<'EOF'\nprint('fullops hook claude에 UserPromptSubmit을 넣는다')\nsubprocess.run(['git', 'status'])\nEOF",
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
            "node -e \"fs.appendFileSync(path.join('.git', 'fullops', 'turns.jsonl'), line)\"",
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
            "python -c \"base = Path('.fullops/tasks/A-1/reviews'); (base / '0123456789ab/waiver.json').write_text('{}')\"",
            "python - <<'EOF'\nd = '.fullops/tasks/A-1/reviews'\nopen(d + '/0123456789ab/waiver.json', 'w').write('{}')\nEOF",
            "cd .fullops/tasks/A-1/reviews && python -c \"open('0123456789ab/waiver.json', 'w').write('{}')\"",
            // 같은 글에서 정한 변수와 치환
            "p=\"$(git rev-parse --git-common-dir)/fullops/turns.jsonl\"; echo x >> \"$p\"",
            "p=$PWD/.git/fullops/state.json; sed -i s/a/b/ $p",
            "d=.git; d=$d/fullops; echo x >> $d/turns.jsonl",
            "f=$(ls .git/fullops/turns.jsonl); echo x >> $f",
            "F=.git/fullops/state.json python -c \"import os; open(os.environ['F'], 'w')\"",
            // 붙여 쓴 방향 바꾸기, 되돌아온 폴더, 임시 폴더를 거친 경로
            "echo '{}'>>.git/fullops/turns.jsonl",
            "(cd /tmp && ls); echo x >> .git/fullops/turns.jsonl",
            "echo x >> tmp/../.git/fullops/turns.jsonl",
            "rm .git/f*/t*",
            "ln -s .git g; echo x >> g/fullops/turns.jsonl",
            "perl -i -pe 's/open/answered/' .git/fullops/state.json",
            "awk '{print > \".git/fullops/turns.jsonl\"}' x",
            "git log -1 --output=.git/fullops/turns.jsonl",
            // 만들어 바로 부른 스크립트, 해석기 속의 셸과 함수
            "cat > /tmp/f.py <<'EOF'\nopen('.git/fullops/turns.jsonl', 'a').write('x')\nEOF\npython /tmp/f.py",
            "python -c \"import os; os.system('echo x >> .git/fullops/turns.jsonl')\"",
            "python -c \"import subprocess; subprocess.run(['tee', '-a', '.git/fullops/turns.jsonl'], input=b'x')\"",
            "python - <<'EOF'\ndef w(path, t):\n  with open(path, 'a') as f:\n    f.write(t)\nw('.git/fullops/turns.jsonl', 'x')\nEOF",
            "python - <<'EOF'\nfor p in ['.git/fullops/turns.jsonl']:\n  open(p, 'a').write('x')\nEOF",
            "cd .git/fullops; python -c \"open('state.json', 'w')\"",
            "cd /tmp && python -c \"open('D:/w/main/.git/fullops/turns.jsonl', 'a')\"",
            "R=$PWD; cd /tmp && python -c \"open('$R/.git/fullops/turns.jsonl', 'a')\"",
            "ruby -e 'File.write(\".git/fullops/turns.jsonl\", \"x\")'",
            "node -e \"require('fs').cpSync('x', '.git/fullops/state.json')\"",
            "cat x >| .git/fullops/turns.jsonl",
            // 다른 폴더의 것으로 보지 않는다
            "python - <<'EOF'\nos.chdir('.git/fullops')\nopen('./turns.jsonl', 'a').write('x')\nEOF",
            "python - <<'EOF'\nos.chdir('.git/fullops/sessions')\nopen('../turns.jsonl', 'a').write('x')\nEOF",
            "python -c \"import shutil; shutil.copy('out/turns.jsonl', '.git/fullops/turns.jsonl')\"",
            "python -c \"import shutil; shutil.copy('/tmp/turns.jsonl', d + '/fullops/turns.jsonl')\"",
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
            "$r = Remove-Item .git\\fullops\\turns.jsonl",
            "$g = git rev-parse --git-common-dir\n$p = \"$g/fullops/state.json\"\n'{}' | Set-Content $p",
            "$p = Join-Path (git rev-parse --git-common-dir) 'fullops' 'turns.jsonl'; Add-Content $p x",
            "Add-Content ((git rev-parse --git-common-dir) + '\\fullops\\turns.jsonl') x",
            "Get-ChildItem .git/fullops | Remove-Item -Recurse",
            "gci .git/fullops/*.jsonl | % { Set-Content $_.FullName x }",
            "Copy-Item x -Destination:.git\\fullops\\turns.jsonl",
            "[IO.File]::Open('.git/fullops/turns.jsonl', 'Append')",
            "'.git/fullops/turns.jsonl' | Remove-Item",
            "foreach ($f in Get-ChildItem .git/fullops) { Remove-Item $f }",
            "foreach($F in gci .git/fullops){ ri $f.FullName }",
            "foreach ($f in '.git/fullops/turns.jsonl') { Set-Content $f x }",
            "Remove-Item (Get-Item .git/fullops/turns.jsonl)",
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
            "tar czf /tmp/b.tgz .git/fullops",
            "find .git/fullops -name '*.json' -exec cat {} +",
            "for f in .git/fullops/*.json; do cp \"$f\" /tmp/b/; done",
            "ls .git/fullops/*.jsonl | xargs -I{} cp {} /tmp/b",
            "tail -1 .git/fullops/turns.jsonl; git ls-files '*.rs' | xargs rustfmt",
            "awk '$1 > 3' .git/fullops/turns.jsonl",
            "python -c \"import shutil; shutil.copy('.git/fullops/state.json', '/tmp/x')\"",
            "python -c \"Path('/tmp/x').write_text(Path('.git/fullops/turns.jsonl').read_text())\"",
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
            "echo x > $D/turns.jsonl",
            "python -c \"open('data/turns.jsonl', 'w').write('x')\"",
            "rm reviews/waiver.json",
            "fullops status; cat .gitignore; echo x > $OUT/state.json",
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
            // 밖으로 하는 복사와 임시 폴더의 기록은 해석기에서도 같다
            "python -c \"import shutil; shutil.copy('.git/fullops/turns.jsonl', 'backup/turns.jsonl')\"",
            "node -e \"fs.copyFileSync('.git/fullops/state.json', 'out/state.json')\"",
            "node -e \"fs.cpSync(join('.git', 'fullops', 'state.json'), 'out/s.json')\"",
            "python -c \"open('/tmp/r1/.git/fullops/turns.jsonl', 'w').write('x')\"",
            "python -c \"open('/tmp/t/.fullops/tasks/T-1/reviews/0123456789ab/waiver.json', 'w').write('{}')\"",
            "node -e \"const r = fs.readFileSync('data/reviews.json'); fs.writeFileSync('data/waiver.json', r)\"",
        ] {
            assert_eq!(of(command, Bash), None, "{command}");
        }
        for command in [
            "foreach ($l in Get-Content .git/fullops/turns.jsonl) { ($l | ConvertFrom-Json).kind }",
            "foreach($l in Get-Content .git/fullops/turns.jsonl) { Add-Content out.txt $l }",
            "foreach ($f in Get-ChildItem .git/fullops) { $f.Name }",
            "foreach ($f in Get-ChildItem .git/fullops) { Get-Content $f }",
            "Set-Content out.txt (Get-Content .git/fullops/turns.jsonl)",
            "while (-not (Test-Path .git/fullops/turns.jsonl)) { Start-Sleep 1 }",
            "if (Test-Path .git/fullops/turns.jsonl) { Write-Host 있음 }",
            "[IO.File]::Copy('.git/fullops/turns.jsonl', 'C:/tmp/turns.jsonl')",
            "Get-Content .git\\fullops\\turns.jsonl -Tail 3",
            "$g = git rev-parse --git-common-dir; Get-ChildItem \"$g/fullops\" | Select-Object Name",
            "Copy-Item .git\\fullops\\state.json $env:TEMP\\s.json",
            "[IO.File]::ReadAllText('.git/fullops/state.json')",
            "Get-FileHash .git/fullops/turns.jsonl",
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
            "python -c \"subprocess.run(['orca', 'orchestration', 'send', '--from', 'orca_session_id:kuer'])\"",
            "python - <<'EOF'\nk = 'orca_session_id:kuer'\nsubprocess.run(['orca', 'orchestration', 'send', '--from', k])\nEOF",
            "python -c \"os.system('orca orchestration send --from orca_session_id:kuer --body x')\"",
            "python -c \"R = 'orca_session_id:kuer'; subprocess.run(['orca', 'orchestration', 'send', '--from=' + R])\"",
            "python -c \"cfg = {'relay': 'orca_session_id:kuer'}; subprocess.run(['orca', 'orchestration', 'send', '--from', cfg['relay']])\"",
            "python - <<'EOF'\nos.system('orca orchestration send --from \"orca_session_id:kuer\" --to x')\nEOF",
            "python - <<'EOF'\nto = 'orca_session_id:kuer'\nsubprocess.run(['orca', 'orchestration', 'send', '--to', to])\nos.system(f'orca orchestration send --from {to} --body x')\nEOF",
            "python - <<'EOF'\ndef send(frm, to): subprocess.run(['orca', 'orchestration', 'send', '--from', frm, '--to', to])\nsend('orca_session_id:kuer', 'x')\nEOF",
        ] {
            assert!(
                matches!(of(command, Bash), Some(Forged::Relay(_))),
                "{command}"
            );
        }
        for command in [
            "orca terminal send --terminal t --text 승인 --enter",
            "A='D001 네'; orca.exe --json terminal send --terminal t --text=\"$A\" --enter",
            "orca terminal send --terminal t --text '승인합니다.' --enter",
            "orca terminal send --terminal t --text 거절할게 --enter",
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
            "orca terminal send --terminal t --text '승인된 디자인을 구현해줘' --enter",
            "python -c \"subprocess.run(['orca', 'orchestration', 'send', '--from', me, '--to', 'orca_session_id:kuer'])\"",
            "python -c \"C = 'orca_session_id:kuer'; subprocess.run(['orca', 'orchestration', 'send', '--from', me, '--to', C])\"",
            "python - <<'EOF'\nto = 'orca_session_id:kuer'\nos.system(f'orca orchestration send --from {me} --to {to} --body x')\nEOF",
            "orca terminal send --terminal t --text '승인요청을 보내라' --enter",
        ] {
            assert_eq!(of(command, Bash), None, "{command}");
        }
    }
}
