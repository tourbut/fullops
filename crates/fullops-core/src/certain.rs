//! 한 명령 안에서 앞 조각이 한 일을 글만으로 확실히 아는가. T-09와 T-20이 실행 전 상태로 헛막지 않는 근거다.
//! 아는 조각만 받는다. 모르는 조각이 앞에 하나라도 있으면 `None`이고, 부르는 쪽은 전처럼 막는다.

use crate::model::Dialect;
use crate::shell::{MOVES, Token, command_name, split, writes_after_move};

/// 글자 그대로인 낱말. 변수, 치환, glob, 홈(`~`)이 있으면 무엇을 가리키는지 모른다.
fn literal(t: &Token) -> Option<&str> {
    let plain = !t.var && !t.text.is_empty() && !t.text.contains(['*', '?', '[', '{', '`', '~']);
    plain.then_some(t.text.as_str())
}

/// 오류 출력만 버리거나 합치는 토큰.
fn quiet(t: &&Token) -> bool {
    ["2>/dev/null", "2>&1", "2>$null"].contains(&t.text.as_str())
}

/// `cd <폴더>`의 폴더. 옮기는 명령이 아니면 바깥이 `None`, 어디인지 모르면 안쪽이 `None`이다.
fn moves(name: &str, args: &[Token]) -> Option<Option<String>> {
    MOVES.contains(&name).then(|| match args {
        [dir] if !dir.text.starts_with('-') => literal(dir).map(str::to_string),
        _ => None,
    })
}

/// 어느 브랜치에도 새 커밋을 더하지 않는 git 명령인가.
fn keeps_branches(args: &[Token]) -> bool {
    let Some((sub, rest)) = args.split_first() else {
        return false;
    };
    let only = |flags: &[&str], most: usize| {
        let (options, words): (Vec<&Token>, Vec<&Token>) = rest
            .iter()
            .filter(|t| !quiet(t))
            .partition(|t| t.text.starts_with('-'));
        options.iter().all(|t| flags.contains(&t.text.as_str()))
            && words.len() <= most
            && words
                .iter()
                .all(|t| literal(t).is_some_and(|w| !w.contains([':', '+', '>'])))
    };
    match sub.text.as_str() {
        "status" | "log" | "show" | "diff" | "rev-parse" | "ls-remote" => {
            !rest.iter().any(|t| t.text.contains('>') && !quiet(&t))
                && !rest.iter().any(|t| t.text.starts_with("--output"))
        }
        // refspec(`a:b`)은 브랜치를 옮길 수 있다
        "fetch" => only(&["-q", "--quiet", "-p", "--prune"], 2),
        "switch" | "checkout" => only(&["-q", "--quiet", "--detach"], 1),
        // 앞으로 감기는 이미 있는 커밋으로만 옮긴다
        "merge" | "pull" => {
            rest.iter().any(|t| t.text == "--ff-only") && only(&["-q", "--quiet", "--ff-only"], 2)
        }
        _ => false,
    }
}

/// `git branch -D`들: 부른 횟수, 그때까지 옮겨 간 폴더, 지울 브랜치.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct BranchDeletes {
    pub calls: usize,
    pub dirs: Vec<String>,
    pub names: Vec<String>,
}

/// 명령이 강제로 지우는 브랜치들. 앞 조각이 그 브랜치에 커밋을 더할 수 있거나 이름을 모르면 `None`이다.
pub(crate) fn branch_deletes(command: &str, dialect: Dialect) -> Option<BranchDeletes> {
    let (commands, subs) = split(command, dialect)?;
    if !subs.is_empty() {
        return None;
    }
    let mut out = BranchDeletes::default();
    let (mut dirs, mut known) = (Vec::new(), true);
    for tokens in &commands {
        let (first, args) = tokens.split_first()?;
        let name = command_name(&first.text);
        if name == "git" && args.first().is_some_and(|t| t.text == "branch") {
            let args: Vec<&Token> = args.iter().skip(1).filter(|t| !quiet(t)).collect();
            let (flags, names): (Vec<&Token>, Vec<&Token>) =
                args.into_iter().partition(|t| t.text.starts_with('-'));
            let allowed = ["-D", "-d", "--delete", "-f", "--force", "-q", "--quiet"];
            let deletes = ["-D", "-d", "--delete"];
            if flags.iter().any(|t| deletes.contains(&t.text.as_str())) {
                if !known
                    || names.is_empty()
                    || !flags.iter().all(|t| allowed.contains(&t.text.as_str()))
                {
                    return None;
                }
                for name in names {
                    out.names.push(literal(name)?.to_string());
                }
                out.calls += 1;
                out.dirs.clone_from(&dirs);
                continue;
            }
        }
        match moves(&name, args) {
            Some(Some(dir)) => dirs.push(dir),
            Some(None) => known = false,
            None => {
                known &= !first.var
                    && if name == "git" {
                        keeps_branches(args)
                    } else {
                        !writes_after_move(tokens)
                    };
            }
        }
    }
    (out.calls > 0).then_some(out)
}

/// 커밋 앞에서 명령이 확실히 한 일. 적힌 순서다.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// 작업 폴더를 옮겼다.
    Move(String),
    Remove(String),
    /// here-doc으로 파일을 썼다.
    Write {
        path: String,
        append: bool,
        body: String,
    },
}

#[derive(Default)]
struct Walk {
    steps: Vec<Step>,
    /// 앞에 실패할 수 있는 조각이 있었다: `&&` 뒤의 삭제와 쓰기가 돌았는지 모른다.
    unsure: bool,
    added: bool,
}

/// 보고서의 `status:` 줄만 바꾸는 sed 식(`s/^status: draft/status: done/`)인가. 링크를 지우지 못한다.
fn sets_status(script: &str) -> bool {
    let parts: Vec<&str> = script.split('/').collect();
    let word = |text: &str, head: &str| {
        text.strip_prefix(head)
            .is_some_and(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic()))
    };
    matches!(parts[..], ["s", from, to, ""] if word(from, "^status: ") && word(to, "status: "))
}

/// 파일을 만들지 않고 도는 조각인가.
fn idle(tokens: &[Token]) -> bool {
    // 값만 담는 줄(`pid=$(…)`). 치환 안은 따로 본다
    if tokens.len() == 1 && tokens.iter().all(crate::shell::is_assignment) {
        return true;
    }
    let Some(first) = tokens.first().filter(|t| !t.var) else {
        return false;
    };
    let writes = |t: &Token| t.text.contains('>') && !quiet(&t);
    match command_name(&first.text).as_str() {
        "[" | "test" | "netstat" | "kill" | "taskkill" => {
            !tokens.iter().any(|t| writes(t) && t.text != ">/dev/null")
        }
        "awk" => !tokens
            .iter()
            // 스크립트 파일(`-f`, `-E`)은 읽지 못하고 `-i inplace`는 파일을 고친다
            .any(|t| {
                writes(t)
                    || t.text.contains("system")
                    || t.text.contains('|')
                    || (t.text.starts_with('-')
                        && !t.text.starts_with("-F")
                        && !t.text.starts_with("-v"))
            }),
        name => {
            !crate::shell::KEYWORDS.contains(&name) && name != "for" && !writes_after_move(tokens)
        }
    }
}

impl Walk {
    /// 조각 하나. 커밋에 닿으면 `Some(true)`, 모르는 조각이면 `None`이다.
    fn step(&mut self, tokens: &[Token], body: Option<&str>) -> Option<bool> {
        let (first, args) = tokens.split_first()?;
        if first.var && !idle(tokens) {
            return None;
        }
        let name = command_name(&first.text);
        let words: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
        if let Some(dir) = moves(&name, args) {
            self.steps.push(Step::Move(dir?));
            return Some(false);
        }
        // 스테이지에 올린 뒤의 삭제와 쓰기는 커밋에 들어가지 않는다
        let settled = !self.unsure && !self.added;
        match (name.as_str(), words.first().copied().unwrap_or("")) {
            ("rm", _) => {
                let (flags, paths): (Vec<&Token>, Vec<&Token>) =
                    args.iter().partition(|t| t.text.starts_with('-'));
                if !settled || !flags.iter().all(|t| t.text == "-f") {
                    return None;
                }
                for path in paths {
                    self.steps.push(Step::Remove(literal(path)?.to_string()));
                }
                // `-f`가 없으면 파일이 없을 때 실패한다
                self.unsure |= flags.is_empty();
            }
            ("cat", _) if body.is_some() => {
                let (mark, path) = match args {
                    [one] => one.text.split_at(one.text.rfind('>')? + 1),
                    [mark, path] => (mark.text.as_str(), path.text.as_str()),
                    _ => return None,
                };
                if !settled || !args.iter().all(|t| literal(t).is_some()) {
                    return None;
                }
                self.steps.push(Step::Write {
                    path: path.to_string(),
                    append: match mark {
                        ">" => false,
                        ">>" => true,
                        _ => return None,
                    },
                    body: body?.to_string(),
                });
            }
            ("git", "commit") => return Some(true),
            ("git", "add" | "stage") => self.added = true,
            // `git checkout r.md`는 방금 쓴 것을 되돌린다. 다른 셋도 작업 트리를 바꾼다
            ("git", sub)
                if !["switch", "checkout", "merge", "pull"].contains(&sub)
                    && keeps_branches(args) =>
            {
                self.unsure = true;
            }
            ("fullops", "doc") if words.get(1) == Some(&"stamp") => self.unsure = true,
            ("sed", "-i") if words.len() == 3 && sets_status(words[1]) => self.unsure = true,
            _ if body.is_none() && idle(tokens) => self.unsure = true,
            _ => return None,
        }
        Some(false)
    }

    /// here-doc 하나까지(없으면 끝까지)의 글. 커밋에 닿으면 `Some(true)`다.
    fn text(&mut self, text: &str, body: Option<&str>) -> Option<bool> {
        let (commands, subs) = split(text, Dialect::Bash)?;
        let calm = |sub: &String| {
            split(sub, Dialect::Bash)
                .is_some_and(|(inner, more)| more.is_empty() && inner.iter().all(|c| idle(c)))
        };
        if !subs.iter().all(calm) {
            return None;
        }
        for (at, tokens) in commands.iter().enumerate() {
            let body = body.filter(|_| at + 1 == commands.len());
            if self.step(tokens, body)? {
                return Some(true);
            }
        }
        Some(false)
    }
}

/// 갈라 돌리는 것(`||`, 백그라운드 `&`)이 있는가.
fn forks(text: &str) -> bool {
    text.contains("||") || text.replace("&&", "").replace(">&", "").contains('&')
}

/// 첫 `git commit` 앞에서 명령이 옮기고 지우고 쓴 것. 그 앞에 모르는 조각이 하나라도 있으면 `None`이다.
/// 여럿을 갈라 돌리는 것(`||`, 백그라운드 `&`)도 무엇이 돌았는지 모르므로 `None`이다.
pub(crate) fn before_commit(command: &str) -> Option<Vec<Step>> {
    let mut walk = Walk::default();
    let mut rest = command;
    loop {
        let here = rest.find("<<").filter(|at| {
            // 여는 따옴표가 남았으면 here-doc이 아니라 글이다
            let line = rest.get(*at..).and_then(|t| t.find('\n'));
            line.is_some_and(|end| split(&rest[..at + end], Dialect::Bash).is_some())
        });
        let head = here.map_or(rest, |at| &rest[..at]);
        let Some(at) = here else {
            // 커밋 뒤의 갈래는 상관없다. 글에 여러 번 나오면 마지막 것 앞까지 본다
            let before = rest.rsplit_once("git commit").map_or(rest, |(b, _)| b);
            // 주석 속의 글은 커밋이 아니다
            let comment = before.split_whitespace().any(|w| w.starts_with('#'));
            return (!comment && !forks(before) && walk.text(rest, None)?).then_some(walk.steps);
        };
        if forks(head) {
            return None;
        }
        let end = at + rest[at..].find('\n')?;
        let mark = rest[at + 2..end].trim();
        // 표식 뒤에 다른 조각이 있으면(`<<EOF | sh`) 본문이 어디로 가는지 모른다
        let word = mark.trim_matches(['\'', '"']);
        let named = !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !named {
            return walk.text(&rest[..end], None)?.then_some(walk.steps);
        }
        let mut stop = end + 1;
        let close = loop {
            let line = rest.get(stop..)?;
            let len = line.find('\n').unwrap_or(line.len());
            if line[..len].trim_end_matches('\r') == word {
                break stop + len;
            }
            if len == line.len() {
                return None;
            }
            stop += len + 1;
        };
        let body = &rest[end + 1..stop];
        // 따옴표 없는 표식이면 본문의 치환이 실행된다
        if word == mark && body.contains(['$', '`', '\\']) {
            return None;
        }
        if walk.text(&rest[..end], Some(body))? {
            return Some(walk.steps);
        }
        rest = rest.get(close..).unwrap_or("");
    }
}

/// `cd <폴더> && … && git commit`: 맨 앞에서 한 번 옮기고 마지막 커밋까지 `&&`로만 이은 명령의 그 폴더.
/// 바깥 프로그램은 셸의 폴더를 옮기지 못하므로 모르는 프로그램이 끼어도 된다. 셸의 상태를 바꾸는 내장 명령은 안 된다.
pub(crate) fn joined_from_root(command: &str) -> Option<String> {
    const SHELL_STATE: [&str; 17] = [
        "eval", "source", ".", "popd", "env", "time", "typeset", "alias", "builtin", "command",
        "exec", "trap", "export", "function", "set", "shopt", "declare",
    ];
    let (before, _) = command.rsplit_once("git commit")?;
    // 따옴표 안의 글도 세므로 넓게 거른다
    let forks = ['&', ';', '|', '\n', '\r', '<', '(', '{', '`', '!', '#'];
    if before.replace("&&", "").contains(forks) {
        return None;
    }
    let moves = command
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| MOVES.iter().any(|m| w.eq_ignore_ascii_case(m)));
    // 커밋 앞의 치환은 위에서 걸렀다. 남은 것은 커밋 메시지의 것이다
    let (commands, _) = split(command, Dialect::Bash)?;
    let ([first, dir], rest) = commands.split_first().and_then(|(first, rest)| {
        let first: &[Token; 2] = first.as_slice().try_into().ok()?;
        Some((first, rest))
    })?;
    let steady = |tokens: &Vec<Token>| {
        tokens.first().is_some_and(|t| {
            !t.var && !t.text.contains('=') && !SHELL_STATE.contains(&t.text.as_str())
        })
    };
    let known = first.text == "cd" && moves.count() == 1;
    (known && !dir.text.starts_with('-') && rest.iter().all(steady))
        .then(|| literal(dir).map(str::to_string))
        .flatten()
}

/// `sed` 주소 하나(`3`, `$`, `/글/`)를 뗀 나머지. 주소가 없으면 그대로다.
fn after_address(rest: &str) -> Option<&str> {
    if let Some(tail) = rest.strip_prefix('/') {
        let mut escaped = false;
        let end = tail.find(|c| {
            let end = c == '/' && !escaped;
            escaped = c == '\\' && !escaped;
            end
        })?;
        return Some(&tail[end + 1..]);
    }
    Some(match rest.strip_prefix('$') {
        Some(tail) => tail,
        None => rest.trim_start_matches(|c: char| c.is_ascii_digit()),
    })
}

/// `sed`가 줄을 찍기만 하는가: `sed -n '<주소>p' 파일…`. `w`·`e`·`s///w`는 쓰거나 실행한다.
fn sed_prints(args: &[Token]) -> bool {
    let [flag, script, files @ ..] = args else {
        return false;
    };
    let rest = after_address(&script.text).and_then(|rest| match rest.strip_prefix(',') {
        Some(rest) => after_address(rest),
        None => Some(rest),
    });
    flag.text == "-n" && rest == Some("p") && files.iter().all(|t| !t.text.starts_with('-'))
}

/// 모든 조각이 읽기만 하는 줄 아는 명령인가(T-00). 모르는 조각, 치환, 대입, 파일로 가는 출력이 하나라도 있으면 아니다.
pub(crate) fn only_reads(command: &str, dialect: Dialect) -> bool {
    const PLAIN: [&str; 22] = [
        "cat",
        "head",
        "tail",
        "wc",
        "ls",
        "grep",
        "cut",
        "nl",
        "tac",
        "cmp",
        "echo",
        "printf",
        "tr",
        "cd",
        "stat",
        "get-content",
        "gc",
        "select-string",
        "get-childitem",
        "gci",
        "test-path",
        "findstr",
    ];
    // `split`이 두 셸의 문법을 다 읽지는 못한다: here-doc, 주석(`<# #>`), 스크립트 블록, `$'…'`, 치환, 둥근 따옴표가 있으면 모른다
    let odd = [
        '\r', '<', '#', '{', '}', '(', ')', '`', '@', '‘', '’', '‚', '‛', '“', '”', '„',
    ];
    if command.contains(odd) || command.contains("$'") || command.contains("$\"") {
        return false;
    }
    let Some((commands, subs)) = split(command, dialect) else {
        return false;
    };
    let reads = |tokens: &Vec<Token>| {
        let Some((first, args)) = tokens.split_first() else {
            return true;
        };
        let writes = |t: &Token| t.text.contains('>') && !quiet(&t);
        if first.var || tokens.iter().any(writes) {
            return false;
        }
        // 경로가 붙은 이름(`./tools/ls.cmd`)은 그 프로그램이 아닐 수 있다
        match first.text.to_lowercase().as_str() {
            "sed" => sed_prints(args),
            "git" => {
                let reading = ["status", "log", "show", "diff"];
                args.first()
                    .is_some_and(|t| reading.contains(&t.text.as_str()))
                    && keeps_branches(args)
                    // git은 줄인 옵션(`--outp`)도 받는다. 바깥 diff 프로그램은 실행이다
                    && args.iter().all(|t| {
                        t.text == "--oneline"
                            || !["--o", "--ext", "--textc"].iter().any(|p| t.text.starts_with(p))
                    })
            }
            name => PLAIN.contains(&name),
        }
    };
    subs.is_empty() && !commands.is_empty() && commands.iter().all(reads)
}

/// 이 워크트리의 HEAD reflog에 `branch` 위에서 한 커밋이 있는가: 이 워크트리가 만든 브랜치라는 근거다.
/// `head`는 지금 브랜치다. 끝에서부터 거슬러 가며 그때의 브랜치를 안다. 이름을 바꾼 브랜치는 모른다.
pub fn committed_here(reflog: &str, head: Option<&str>, branch: &str) -> bool {
    let mut on = head;
    for line in reflog.lines().rev() {
        let message = line.split_once('\t').map_or("", |(_, m)| m);
        if let Some((from, _)) = message
            .strip_prefix("checkout: moving from ")
            .and_then(|m| m.split_once(" to "))
        {
            on = Some(from);
        } else if message.starts_with("Branch: renamed") {
            on = None;
        } else if message.starts_with("commit") && on == Some(branch) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_are_known_only_after_known_steps() {
        let bash = |c: &str| branch_deletes(c, Dialect::Bash);
        for (command, dirs, names) in [
            (
                "git fetch origin -q && git switch -q x && git merge --ff-only origin/main -q && git branch -D a -q; git push -q origin x",
                &[][..],
                &["a"][..],
            ),
            ("git branch -D a", &[][..], &["a"][..]),
            (
                "git branch -D a -q; git status -sb | head -1; cd /x && git pull",
                &[],
                &["a"],
            ),
            (
                "git checkout -q main && git branch -D a 2>&1 | tail -1",
                &[],
                &["a"],
            ),
            (
                "cd /w; git fetch -q origin; git switch -q --detach origin/main && git branch --delete --force a b",
                &["/w"],
                &["a", "b"],
            ),
        ] {
            let out = bash(command).unwrap_or_default();
            assert_eq!(
                (out.dirs, out.names),
                (
                    dirs.iter().map(|s| s.to_string()).collect(),
                    names.iter().map(|s| s.to_string()).collect::<Vec<_>>()
                ),
                "{command}"
            );
        }
        for command in [
            "git status",
            "git branch -D $B",
            "git branch -D 'a*'",
            "git branch -D",
            "git branch -Dr origin/a",
            "git -C /other branch -D a",
            "GIT_DIR=/o git branch -D a",
            "git commit -qam x && git branch -D a",
            "git merge b && git branch -D a",
            "git fetch origin x:a; git branch -D a",
            "git checkout -B a other; git branch -D a",
            "git update-ref refs/heads/a HEAD; git branch -D a",
            "echo $(git reset --hard b); git branch -D a",
            "cd \"$D\" && git branch -D a",
            "bash x.sh; git branch -D a",
            "echo 1 > .git/refs/heads/a; git branch -D a",
        ] {
            assert_eq!(bash(command), None, "{command}");
        }
    }

    #[test]
    fn commit_steps_are_known_only_when_every_piece_is() {
        let write = |path: &str, append, body: &str| Step::Write {
            path: path.into(),
            append,
            body: body.into(),
        };
        let remove = |path: &str| Step::Remove(path.into());
        for (command, steps) in [
            (
                "cat >> r.md <<'EOF'\na.png\nEOF\nsed -i 's/^status: draft/status: done/' r.md; git add r.md && git commit -qm x",
                vec![write("r.md", true, "a.png\n")],
            ),
            (
                "cat >> r.md <<'EOF'\n![a](a.png) `$x`\nEOF\ngit add r.md a.png && git commit -qm \"x\n\ny\"",
                vec![write("r.md", true, "![a](a.png) `$x`\n")],
            ),
            (
                "cat >r.md <<EOF\nx\nEOF\nfullops doc stamp --path r.md 2>&1 | tail -2\ngit add -A; git commit -m \"$(cat <<'EOF'\nm\nEOF\n)\"",
                vec![write("r.md", false, "x\n")],
            ),
            (
                "cd /w && rm -f a.png b.png; pid=$(netstat -ano | awk '{print $5}' | head -1); [ -n \"$pid\" ] && taskkill //PID $pid >/dev/null; git add x && git commit -m y",
                vec![Step::Move("/w".into()), remove("a.png"), remove("b.png")],
            ),
            ("git add x && git commit -F - <<'EOF'\nm\nEOF", vec![]),
        ] {
            assert_eq!(before_commit(command), Some(steps), "{command}");
        }
        for command in [
            "git add x",
            // 지운 뒤 다시 만들 수 있다
            "rm -f a.png; node shot.mjs; git add -A; git commit -m x",
            "rm -f a.png; bash -c 'x'; git commit -m x",
            // 돌았는지 모른다
            "[ -f x ] && rm -f a.png; git commit -m x",
            "if false; then rm -f a.png; fi; git commit -m x",
            "true || rm -f a.png; git commit -m x",
            "rm -f a.png & git commit -m x",
            "# git commit 앞\ncd /w || rm -f a.png; git add -A; git commit -m x",
            "echo git commit; true || rm -f a.png; git add -A; git commit -m x",
            "rm -f a.png; awk -f gen.awk x; git add -A; git commit -m x",
            "rm -f a.png; awk -E gen.awk x; git add -A; git commit -m x",
            "rm -f a.png; awk -i inplace '{print 1}' r.md; git add -A; git commit -m x",
            "cd /w || rm -f a.png; git add -A; git  commit -m x # git commit",
            "# git commit\ncd /w || rm -f a.png; git add -A; git  commit -m x",
            "rm -f $A; git commit -m x",
            "rm -f *.png; git commit -m x",
            "rm -rf qa; git commit -m x",
            // 이미 스테이지에 올렸다
            "git add -A; rm -f a.png; git commit -m x",
            "git add -A; cat >> r.md <<'EOF'\na.png\nEOF\ngit commit -m x",
            // 쓴 글을 모른다
            "cat >> r.md <<EOF\n$(x)\nEOF\ngit commit -m x",
            "cat >> r.md <<'EOF' | sh\na.png\nEOF\ngit commit -m x",
            "cat >> r.md <<'EOF'\na.png\nEOF\nsed -i d r.md; git add -A; git commit -m x",
            "cat >> r.md <<'EOF'\na.png\nEOF\nsed -i 's/^status: .*png/status: x/' r.md; git add -A; git commit -m x",
            "cat >> r.md <<'EOF'\na.png",
            "cat >> r.md <<'EOF'\na.png\nEOF\ngit checkout r.md; git add -A; git commit -m x",
        ] {
            assert_eq!(before_commit(command), None, "{command}");
        }
    }

    #[test]
    fn reflog_tells_who_committed() {
        let line = |m: &str| format!("a b n <e> 1 +0900\t{m}\n");
        let log = [
            "checkout: moving from main to mine",
            "commit: x",
            "checkout: moving from mine to other",
            "pull: Fast-forward",
            "checkout: moving from other to main",
        ]
        .map(line)
        .concat();
        let here = |branch| committed_here(&log, Some("main"), branch);
        assert!(here("mine") && !here("other") && !here("main"));
        assert!(committed_here(&line("commit (initial): x"), Some("a"), "a"));
        assert!(!committed_here(&line("commit: x"), None, "a"));
    }
}
