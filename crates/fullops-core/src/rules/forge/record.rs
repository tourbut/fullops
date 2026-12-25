//! 사람 입력과 결정의 기록(`<git 폴더>/fullops/`)을 고치는 명령을 찾는다.

use super::Here;
use super::code::{
    CALLS, COPYING, FLAGS, INTO, OWN, WRITES, defines, literal, mode, opened, quoted, statements,
    writers,
};
use super::path::{like, loose, outside, temps, tidy, token, unknown, variable};
use crate::model::Dialect;
use crate::rules::runs::{Run, runs};
use crate::shell::{MOVES, PLAIN_READS, READS, SHOWS, command_name, outside_subs};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// `<git 폴더>/fullops/` 바로 아래에서 사람의 입력과 결정을 증언하는 기록.
const RECORDS: [&str; 4] = ["turns.jsonl", "state.json", "approval.json", "sessions"];
/// 이름만으로 그 기록인 것: 폴더를 몰라도, 같은 글이 FullOps를 입에 올리면 알아본다.
pub(super) const KNOWN: [&str; 2] = ["turns.jsonl", "waiver.json"];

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
pub(super) const PATHS: [&str; 16] = [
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
pub(super) const COPIES: [&str; 9] = [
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
pub(super) const REMOVES: [&str; 14] = [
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

pub(super) struct Scan<'a> {
    pub(super) here: &'a Here<'a>,
    pub(super) command: &'a str,
    /// 명령이 FullOps의 Git 폴더를 입에 올린다: 폴더를 모르는 `$d/state.json`도 그 기록으로 본다.
    pub(super) near: bool,
    /// 명령이 FullOps를 입에 올린다.
    pub(super) said: bool,
    /// `assigned`의 답. 이름이 나올 때마다 글 전체를 다시 훑으면 긴 글이 hook의 기한을 넘긴다.
    pub(super) values: RefCell<BTreeMap<String, Vec<String>>>,
}

impl<'a> Scan<'a> {
    pub(super) fn new(here: &'a Here<'a>, command: &'a str) -> Self {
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
    pub(super) fn record(&self, dir: &str, word: &str) -> bool {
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
    pub(super) fn names(&self, run: &Run, word: &str) -> bool {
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
    pub(super) fn code_writes(&self, code: &str, dir: &str, mut names: Vec<String>) -> bool {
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
    pub(super) fn test_code(&self, code: &str, dir: &str) -> bool {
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
    pub(super) fn written(&self, run: &Run) -> Option<String> {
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

/// 파일의 내용이나 참·거짓을 내는 명령인가. 경로를 내는 것(`Get-ChildItem`)은 아니다.
pub(super) fn shows(name: &str) -> bool {
    let name = command_name(name);
    (reads(&name, &[]) || name.starts_with('-')) && !PATHS.contains(&name.as_str())
}

/// PowerShell의 `foreach($f in …)`에서 붙여 쓴 괄호의 속인가(`$f in …`).
pub(super) fn turning(run: &Run) -> bool {
    run.vars.contains(&0) && run.words.get(1).is_some_and(|w| w == "in")
}

/// 이름과 인자로 보아 읽기만 하는 명령인가.
pub(super) fn reads(name: &str, args: &[String]) -> bool {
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
