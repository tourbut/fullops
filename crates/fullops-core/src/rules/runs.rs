//! 셸 명령 글에서 실제로 도는 명령들을 뽑는다. 승인 규칙(T-21)이 레포가 적은 명령 꼴과 견주고, 꾸민 입력을 막는 규칙(T-22)이 쓰는 자리를 본다.
//! 앞붙이 명령, 셸 안의 셸, `ssh`로 넘긴 명령, 셸에 먹인 here-doc, 바로 부른 셸 스크립트의 속까지 본다.
//! 다른 언어의 스크립트, 별칭, `docker exec` 안쪽은 보지 않는다. 명령 해석은 보안 경계가 아니다(설계 7.4절).

use crate::model::Dialect;
use crate::shell::{
    DEPTH, INTERPRETERS, MOVES, Token, actual, after_options, arrow, assignments, command_name,
    inner, is_assignment, is_name, outside_subs, parse, resolve, var_name,
};
use std::collections::BTreeMap;
use std::rc::Rc;

/// 실제로 도는 명령 하나.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Run {
    /// 그 명령 앞에서 `cd`로 옮긴 폴더. 옮기지 않았으면 빈 글, 어디인지 모르면 `?`다.
    pub dir: String,
    /// 그 명령에 준 환경 변수(`NAME=값`).
    pub env: Vec<String>,
    /// 대신 부른 도구나 해석기의 앞부분(`uv run --env-file=prod.env`). 무엇에 대한 일인지 바꿀 수 있는 옵션이 있을 때만이다.
    pub via: Vec<String>,
    /// `env`와 `via`에서 값을 모르는 것.
    pub loose: Vec<String>,
    /// 명령과 인자. 경로 구분자는 `/`다. 셸이나 해석기로 부른 스크립트는 스크립트 경로부터다.
    pub words: Vec<String>,
    /// `ssh`로 넘긴 명령이다. `words`는 `ssh <호스트>`부터이고 `dir`은 그쪽의 폴더다.
    pub remote: bool,
    /// `words`에서 풀지 못한 변수나 치환이 든 자리.
    pub vars: Vec<usize>,
    /// 스크립트 파일 속의 명령이면 그 스크립트를 부른 명령이다. 승인은 부른 명령에 받는다.
    pub outer: Option<Rc<Run>>,
    /// 출력 방향 바꾸기(`> x`)가 쓰는 자리.
    pub to: Vec<String>,
    /// 해석기가 돌리는 글(`python -c`, `node - <<EOF`, `python fix.py`의 파일).
    pub code: Option<String>,
    /// `xargs`로 인자를 받는다: 무엇을 받는지는 앞 명령에 있다.
    pub fed: bool,
    /// 앞 명령의 출력을 파이프로 받는다.
    pub piped: bool,
}

/// 스크립트 파일을 읽는 함수. 인자는 (옮긴 폴더, 적힌 경로)다.
pub(crate) type Read<'a> = &'a mut dyn FnMut(&str, &str) -> Option<String>;

const SHELLS: [&str; 7] = ["bash", "sh", "zsh", "dash", "ksh", "pwsh", "powershell"];
/// 다른 명령을 대신 부르는 도구와 그 하위 명령(빈 글이면 하위 명령이 없다).
const RUNNERS: [(&str, &str); 11] = [
    ("npx", ""),
    ("bunx", ""),
    ("pnpx", ""),
    ("uvx", ""),
    ("npm", "exec"),
    ("pnpm", "exec"),
    ("pnpm", "dlx"),
    ("yarn", "dlx"),
    ("uv", "run"),
    ("poetry", "run"),
    ("pipx", "run"),
];
/// 값을 따로 받는 `ssh`의 짧은 옵션.
pub(super) const SSH_VALUED: &str = "bcDEeFIiJLlmOopQRSWw";
/// 값을 따로 받는 `RUNNERS`와 해석기의 옵션.
const VALUED: [&str; 26] = [
    "--with",
    "--with-requirements",
    "--from",
    "--package",
    "-p",
    "--python",
    "--extra",
    "--group",
    "--env-file",
    "--directory",
    "--project",
    "--workspace",
    "-w",
    "--filter",
    "-F",
    "--prefix",
    "--dir",
    "--cwd",
    "-C",
    "-W",
    "-X",
    "-r",
    "--require",
    "--import",
    "--loader",
    "--conditions",
];
/// PowerShell 식의 둘째 낱말. 앞의 글은 명령이 아니라 값이다(`$ok = 'x.ps1' -in $files`).
const OPERATORS: [&str; 17] = [
    "+",
    "-in",
    "-notin",
    "-contains",
    "-notcontains",
    "-replace",
    "-creplace",
    "-ireplace",
    "-match",
    "-notmatch",
    "-eq",
    "-ne",
    "-like",
    "-split",
    "-join",
    "-as",
    "-is",
];
/// 한 호출에서 읽는 스크립트의 총 바이트.
/// shortcut: 넘치면 더 읽지 않고 통과한다(기한을 넘기면 모든 규칙이 꺼진다), 이보다 큰 배포 스크립트가 나오면 늘린다.
const SCRIPTS: usize = 1 << 18;
/// 스크립트 하나를 읽는 값의 최소. 없는 파일과 폴더는 다시 읽어 보느라 오래 걸린다.
const OPENING: usize = 1 << 12;
/// 명령마다 옮겨 적는 환경 변수와 앞부분 낱말의 수. 넘치면 모르는 값이 있는 것으로 본다.
const EXPORTS: usize = 64;
/// 값을 아는 것으로 보는 변수의 길이. 긴 값을 여러 명령에 옮겨 적으면 hook의 기한을 넘긴다. 환경 변수는 모두 합쳐 이것의 네 배까지다.
const VALUE: usize = 4000;

struct Walk<'a, 'b> {
    read: Read<'a>,
    /// `ssh <호스트>` 안쪽이면 그 두 낱말이다. 안쪽에서는 이 PC의 파일을 읽지 않는다.
    prefix: Vec<String>,
    outer: Option<Rc<Run>>,
    /// 바깥 셸이 안쪽 셸(`A=1 bash -c '…'`)에 물려준 환경 변수와, 값을 아는가.
    env: Vec<(String, bool)>,
    /// 같은 글이 만든 파일(`cat > x.py <<EOF`)과 그 내용. 뒤에서 부르면 이것이 돈다.
    made: BTreeMap<String, String>,
    /// 바깥 도구의 앞부분(`uv run --env-file=prod.env bash -c '…'`)과, 값을 아는가.
    via: Vec<(String, bool)>,
    /// 더 읽을 수 있는 스크립트의 바이트.
    left: usize,
    out: &'b mut Vec<Run>,
}

/// 명령 글에서 도는 명령들. 글을 나누지 못하면(따옴표가 닫히지 않음) 빈 목록이다.
pub(crate) fn runs(command: &str, dialect: Dialect, read: Read) -> Vec<Run> {
    let mut out = Vec::new();
    let mut walk = Walk {
        read,
        prefix: Vec::new(),
        outer: None,
        env: Vec::new(),
        made: BTreeMap::new(),
        via: Vec::new(),
        left: SCRIPTS,
        out: &mut out,
    };
    walk.line(command, dialect, String::new(), 0);
    out
}

/// `python3.12`처럼 판을 붙여 부르는 것도 해석기다.
fn interprets(bare: &str) -> bool {
    INTERPRETERS.contains(&bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'))
}

fn slashed(text: &str) -> String {
    text.replace('\\', "/")
}

/// 앞에 `./`가 없는 경로.
fn plain(text: &str) -> String {
    let text = slashed(text);
    text.strip_prefix("./").unwrap_or(&text).to_string()
}

fn join(dir: &str, next: &str) -> String {
    let next = plain(next);
    let absolute = next.starts_with(['/', '~']) || next.get(1..2) == Some(":");
    if absolute || dir.is_empty() {
        next
    } else {
        format!("{dir}/{next}")
    }
}

/// PowerShell의 `$env:NAME='값'`과 `$env:NAME = 값`, 그리고 값을 아는가. 값이 낱말 하나가 아니면(식, 명령, `+=`) 모른다.
/// `command`는 전체 글이다: 뒤에 낱말이 없는 `$env:NAME=`이 빈 글(`''`)인지, 괄호나 `&`로 이어지는지는 여기서만 보인다.
fn power_env(
    tokens: &[Token],
    vars: &BTreeMap<String, Option<String>>,
    command: &str,
) -> Option<(String, bool)> {
    let first = tokens.first()?.text.get(..5)?;
    let at = tokens.iter().position(|t| t.text.contains('='))?;
    if !first.eq_ignore_ascii_case("$env:") || at > 1 {
        return None;
    }
    let (head, value) = tokens[at].text.split_once('=')?;
    let head = if at == 0 { head } else { &tokens[0].text };
    let name = head[5..].trim_end_matches('+');
    let given = Token {
        text: value.into(),
        var: value.contains('$'),
    };
    let mut values = tokens[at + 1..]
        .iter()
        .chain((!value.is_empty()).then_some(&given));
    let sum = head.ends_with('+') || tokens[at].text == "+=";
    // `'v'+(git describe)`은 괄호에서 끊겨 연산자로 끝나는 값이 남는다. 닫는 따옴표가 뒤따르는 `'c++'`은 값이다
    let cut = |t: &Token| {
        (t.text.ends_with('+') || t.text.ends_with("-f"))
            && !["'", "\""]
                .iter()
                .any(|q| command.contains(&format!("{}{q}", t.text)))
    };
    match (values.next(), values.next()) {
        (Some(value), None) if !sum && !cut(value) => {
            let (value, open) = match value.text.to_lowercase().as_str() {
                "$null" => (String::new(), false),
                "$true" => ("True".into(), false),
                "$false" => ("False".into(), false),
                _ => expand(value, vars),
            };
            Some((format!("{name}={value}"), !open))
        }
        (None, _)
            if !sum
                && ["''", "\"\""]
                    .iter()
                    .any(|empty| command.contains(&format!("{}{empty}", tokens[0].text))) =>
        {
            Some((format!("{name}="), true))
        }
        _ => Some((format!("{name}=${name}"), false)),
    }
}

/// 토큰 속의 `$이름`·`${이름}`을 아는 값으로 바꾼 글과, 모르는 것이 남았는가.
fn expand(token: &Token, vars: &BTreeMap<String, Option<String>>) -> (String, bool) {
    if !token.var {
        return (token.text.clone(), false);
    }
    if let Some(value) = resolve(token, vars) {
        return (value, false);
    }
    let (mut out, mut rest, mut open) = (String::new(), token.text.as_str(), false);
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = if rest.starts_with("${") {
            rest.find('}').map_or(rest.len(), |i| i + 1)
        } else {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            rest[1..].find(|c| !word(c)).map_or(rest.len(), |i| i + 1)
        };
        let (name, tail) = rest.split_at(end.max(1));
        match var_name(name).and_then(|n| vars.get(n)).cloned().flatten() {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str(name);
                open = true;
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    // 백틱과 PowerShell 인자 자리의 괄호는 명령의 출력이다. Bash의 `"(v$A)"`는 글이다
    let text = &token.text;
    let ran = text.starts_with('(') && (text.contains(' ') || !text.contains('$'));
    (out, open || ran || text.contains('`'))
}

/// 방향 바꾸기를 뺀 인자, 표준 입력으로 받은 파일(`< x.sh`), 출력을 쓰는 파일들(`> x`).
fn redirects(args: &[Token]) -> (Vec<&Token>, Option<String>, Vec<Token>) {
    let (mut kept, mut input, mut to) = (Vec::new(), None, Vec::new());
    let mut args = args.iter();
    while let Some(t) = args.next() {
        let body = arrow(&t.text);
        // 따옴표로 묶은 글 속의 `<`는 방향 바꾸기가 아니다
        let here = t.text.starts_with("<<<");
        let spaced = outside_subs(&t.text).contains(char::is_whitespace);
        if !body.starts_with(['<', '>']) || (spaced && !here) {
            kept.push(t);
            continue;
        }
        let target = body.trim_start_matches(['<', '>', '&']);
        let target = match target {
            "" if !body.ends_with('&') => args.next().cloned(),
            _ => Some(Token {
                text: target.to_string(),
                var: t.var,
            }),
        };
        if body.starts_with('>') {
            to.extend(target);
        } else if !body.starts_with("<<") {
            input = target.map(|t| t.text);
        }
    }
    (kept, input, to)
}

impl Walk<'_, '_> {
    fn line(&mut self, command: &str, dialect: Dialect, mut dir: String, depth: u8) {
        let Some(line) = parse(command, dialect) else {
            return;
        };
        let mut vars = assignments(&line.commands);
        for value in vars.values_mut() {
            value.take_if(|v| v.len() > VALUE);
        }
        let mut exported = self.env.clone();
        let mut subs = line.subs.iter().peekable();
        // 괄호 안에서 옮긴 폴더는 닫을 때 되돌린다
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (from, end) in line.groups.iter().filter(|_| dialect == Dialect::Bash) {
            groups.entry(*from).or_default().push(*end);
        }
        let mut back: BTreeMap<usize, String> = BTreeMap::new();
        for (at, tokens) in line.commands.iter().enumerate() {
            if let Some(before) = back.remove(&at) {
                dir = before;
            }
            for end in groups.remove(&at).unwrap_or_default() {
                back.entry(end).or_insert_with(|| dir.clone());
            }
            let mut room = 4 * VALUE;
            let fits = exported.iter().take(EXPORTS).take_while(|(text, _)| {
                let fits = text.len() <= room;
                room = room.saturating_sub(text.len());
                fits
            });
            let fits = fits.count();
            let full = fits < exported.len();
            if full {
                exported.truncate(fits);
                exported.push(("…=$?".into(), false));
            }
            // 치환은 그 명령보다 먼저, 그때까지의 환경 변수와 폴더로 돈다
            while let Some((_, sub)) = subs.next_if(|(owner, _)| *owner == at) {
                if depth < DEPTH {
                    let before = std::mem::replace(&mut self.env, exported.clone());
                    self.line(sub, dialect, dir.clone(), depth + 1);
                    self.env = before;
                }
            }
            // 이미 넘친 목록에는 값이 무엇이든 같다: 대입마다 글 전체를 훑지 않는다
            let set = power_env(tokens, &vars, if full { "" } else { command });
            let value_only = set.is_some();
            exported.extend(set);
            // PowerShell: `$r = npm publish`는 명령이다. 값 하나(`$p = 'x'`)와 식은 아니다
            let named = |t: &Token| {
                t.text
                    .starts_with(|c: char| c.is_alphabetic() || "./\\~".contains(c))
                    && !t.text.ends_with(',')
            };
            let tokens = match tokens.as_slice() {
                [to, eq, rest @ ..]
                    if to.text.starts_with('$')
                        && eq.text == "="
                        && rest.len() > 1
                        && named(&rest[0])
                        && !OPERATORS.contains(&rest[1].text.to_lowercase().as_str()) =>
                {
                    rest
                }
                all => all,
            };
            if value_only && tokens[0].text.starts_with('$') {
                continue;
            }
            let Some((name, args)) = actual(tokens, &vars) else {
                continue;
            };
            let bare = name.as_deref().map(command_name).unwrap_or_default();
            if matches!(bare.as_str(), "export" | "declare")
                || (bare == "set" && dialect == Dialect::PowerShell)
            {
                // `export A=1`과, 앞에서 정한 것을 내보내는 `export A`. cmd의 `set A=1`도 같다
                exported.extend(args.iter().filter_map(|t| match is_assignment(t) {
                    true => Some(expand(t, &vars)).map(|(text, open)| (text, !open)),
                    false => Some(match vars.get(&t.text)? {
                        Some(value) => (format!("{}={value}", t.text), true),
                        None => (format!("{0}=${0}", t.text), false),
                    }),
                }));
                continue;
            }
            if MOVES.contains(&bare.as_str()) {
                dir = match args {
                    [to] if !to.text.starts_with('-') => match expand(to, &vars) {
                        // `cd a`를 끝없이 이은 글이 hook의 기한을 넘기지 않게 한다
                        (to, false) if dir.len() < 400 => join(&dir, &to),
                        _ => "?".into(),
                    },
                    _ => "?".into(),
                };
                continue;
            }
            if bare == "popd" || bare == "pop-location" {
                dir = "?".into();
                continue;
            }
            let head = tokens.len() - args.len();
            let given = tokens.iter().take(head).filter(|t| is_assignment(t));
            let given = given.map(|t| expand(t, &vars));
            let mut env = exported.clone();
            env.extend(given.map(|(text, open)| (text, !open)));
            if let Some((text, inside)) = inner(&bare, args, dialect) {
                if depth < DEPTH {
                    let before = std::mem::replace(&mut self.env, env);
                    self.line(&text, inside, dir.clone(), depth + 1);
                    self.env = before;
                }
                continue;
            }
            let loose = env.iter().chain(&self.via).filter(|(_, known)| !known);
            let run = Run {
                dir: dir.clone(),
                loose: loose.map(|(text, _)| text.clone()).collect(),
                env: env.into_iter().map(|(text, _)| text).collect(),
                fed: tokens.iter().take(head).any(|t| t.text == "xargs"),
                piped: line.piped.binary_search(&at).is_ok(),
                via: self.via.iter().map(|(text, _)| text.clone()).collect(),
                ..Run::default()
            };
            let doc = || {
                let mine = line.docs.iter().find(|(owner, _)| *owner == at);
                mine.map(|(_, body)| body.clone())
            };
            // `echo '…' | bash`, `cat x.sh | bash`: 앞 명령이 셸에 먹이는 글
            let fed = || {
                let before = line.commands.get(at.checked_sub(1)?)?;
                let (name, args) = actual(before, &vars)?;
                let words: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
                match command_name(&name?).as_str() {
                    "echo" | "printf" | "write-output" => Some((words.join(" "), false)),
                    "cat" | "get-content" | "type" => {
                        let doc = line.docs.iter().find(|(owner, _)| *owner + 1 == at);
                        match doc {
                            Some((_, body)) => Some((body.clone(), false)),
                            None => Some((words.first()?.to_string(), true)),
                        }
                    }
                    _ => None,
                }
            };
            self.command(name, args, &vars, run, &doc, &fed, depth);
        }
    }

    /// 그 명령의 환경 변수와 앞부분을 물려주고 안쪽 셸의 글을 본다.
    fn within(&mut self, run: &Run, text: &str, dialect: Dialect, depth: u8) {
        let known = |list: &[String]| {
            let list = list.iter();
            list.map(|t| (t.clone(), !run.loose.contains(t))).collect()
        };
        let env = std::mem::replace(&mut self.env, known(&run.env));
        let via = std::mem::replace(&mut self.via, known(&run.via));
        self.line(text, dialect, run.dir.clone(), depth + 1);
        (self.env, self.via) = (env, via);
    }

    #[allow(clippy::too_many_arguments)]
    fn command(
        &mut self,
        name: Option<String>,
        args: &[Token],
        vars: &BTreeMap<String, Option<String>>,
        mut run: Run,
        doc: &dyn Fn() -> Option<String>,
        fed: &dyn Fn() -> Option<(String, bool)>,
        depth: u8,
    ) {
        let bare = name.as_deref().map(command_name).unwrap_or_default();
        // `bash <<< '…'`
        let mut texts = args.iter().map(|t| t.text.as_str());
        let said = texts.find_map(|t| t.strip_prefix("<<<"));
        let said = said.and_then(|t| if t.is_empty() { texts.next() } else { Some(t) });
        let (args, input, to) = redirects(args);
        let args: Vec<Token> = args.into_iter().cloned().collect();
        run.to = to.iter().map(|t| slashed(&expand(t, vars).0)).collect();
        if matches!(bare.as_str(), "start-process" | "saps" | "start") && depth < DEPTH {
            // 매개변수 이름은 버리고 파일과 인자 목록(쉼표나 공백으로 나뉜다)을 한 명령으로 본다
            let words = args.iter().filter(|t| !t.text.starts_with('-'));
            let words = words.map(|t| t.text.replace(',', " "));
            let text = words.collect::<Vec<_>>().join(" ");
            return self.within(&run, &text, Dialect::PowerShell, depth);
        }
        if bare == "ssh" {
            return self.remote(&args, vars, run, input, doc, depth);
        }
        // 대신 부르는 도구(`npx vercel@latest --prod`, `uv run python x.py`)는 부른 명령으로 바꿔 본다
        let texts: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
        let skipped = options(&bare, &texts);
        let tool = RUNNERS.iter().find(|(tool, sub)| {
            *tool == bare && (sub.is_empty() || args.get(skipped).is_some_and(|t| t.text == *sub))
        });
        let at = tool.map(|(_, sub)| match sub.is_empty() {
            true => skipped,
            false => skipped + 1 + options(&bare, &texts[skipped + 1..]),
        });
        if let Some(at) = at.filter(|at| *at < args.len() && depth < DEPTH) {
            // `npx -c 'vercel --prod'`
            let call = |t: &Token| ["-c", "--call"].contains(&t.text.as_str());
            let call = args[..at].iter().position(call);
            if let Some((i, text)) = call.and_then(|i| Some((i, args.get(i + 1)?))) {
                via(&mut run, &bare, &args[..i], vars);
                return self.within(&run, &text.text, Dialect::Bash, depth);
            }
            via(&mut run, &bare, &args[..at], vars);
            let (first, rest) = (&args[at], &args[at + 1..]);
            let (name, open) = expand(first, vars);
            let name = match name.rsplit_once('@') {
                Some((name, _)) if !name.is_empty() => name.to_string(),
                _ => name,
            };
            // `uv run bash -c '…'`
            if let Some((text, inside)) = inner(&command_name(&name), rest, Dialect::Bash) {
                return self.within(&run, &text, inside, depth);
            }
            return self.command(
                (!open).then_some(name),
                rest,
                vars,
                run,
                doc,
                fed,
                depth + 1,
            );
        }
        let shell = SHELLS.contains(&bare.as_str()) || matches!(bare.as_str(), "source" | ".");
        // `bash -n x.sh`는 문법만 본다
        let mut options = args.iter().take_while(|t| t.text.starts_with('-'));
        let dry = shell && options.any(|t| t.text == "-n");
        // 실제로 도는 것이 시작하는 자리: 셸·해석기는 스크립트부터, 대신 부르는 도구는 부른 도구부터다
        let start = if dry {
            None
        } else if shell {
            script_at(&args, matches!(bare.as_str(), "pwsh" | "powershell"))
        } else if interprets(&bare) {
            program_at(&args)
        } else {
            None
        };
        if let Some(at) = start.filter(|_| !shell) {
            via(&mut run, &bare, &args[..at], vars);
        }
        if start.is_none() {
            match name {
                Some(name) => run.words.push(plain(&name)),
                None => {
                    run.vars.push(0);
                    run.words.push("$?".into());
                }
            }
        }
        for token in args.iter().skip(start.unwrap_or(0)) {
            let (text, open) = expand(token, vars);
            if open {
                run.vars.push(run.words.len());
            }
            run.words.push(if run.words.is_empty() {
                plain(&text)
            } else {
                slashed(&text)
            });
        }
        run.remote = !self.prefix.is_empty();
        run.words.splice(0..0, self.prefix.iter().cloned());
        run.vars.iter_mut().for_each(|at| *at += self.prefix.len());
        run.outer = self.outer.clone();

        // 셸이 돌릴 글: 스크립트 파일, here-doc, 표준 입력, 앞 명령이 넘긴 글
        let file = run
            .words
            .get(self.prefix.len())
            .cloned()
            .unwrap_or_default();
        let ends = |list: &[&str]| list.iter().any(|ext| file.to_lowercase().ends_with(ext));
        let windows = ends(&[".ps1", ".cmd", ".bat"]) || bare == "pwsh" || bare == "powershell";
        let dialect = if windows {
            Dialect::PowerShell
        } else {
            Dialect::Bash
        };
        let dir = run.dir.clone();
        let script = (shell && start.is_some()) || ends(&[".sh", ".bash", ".ps1", ".cmd", ".bat"]);
        let nested = self.prefix.is_empty() && depth < DEPTH;
        // `bun -e`, `tsx -e`, `deno eval`과 `uv run -`도 글을 돌린다
        if (interprets(&bare) || ["bun", "tsx", "deno", "-"].contains(&bare.as_str())) && nested {
            // `-c 글` 뒤의 인자는 글이 아니다
            let eval = |t: &Token| {
                let short = t.text.starts_with('-') && !t.text.starts_with("--");
                short && t.text.ends_with(['c', 'e', 'E', 'p']) || t.text == "--eval"
            };
            let own = args.iter().position(eval).map_or(args.len(), |at| at + 2);
            let inline = args.iter().take(own).filter(|_| start.is_none());
            let mut code: Vec<String> = inline.map(|t| expand(t, vars).0).collect();
            code.extend(doc());
            match (&input, fed()) {
                _ if start == Some(0) => code.extend(self.load(&dir, &file)),
                (Some(path), _) => code.extend(self.load(&dir, path)),
                (_, Some((path, true))) => code.extend(self.load(&dir, &path)),
                (_, Some((text, false))) => code.push(text),
                _ => {}
            }
            run.code = Some(code.join("\n"));
        }
        let text = if script && nested {
            self.load(&dir, &file)
        } else {
            None
        };
        self.out.push(run.clone());
        let written = match bare.as_str() {
            "cat" | "tee" => doc(),
            "echo" | "printf" => Some(run.words[1..].join(" ").replace("\\n", "\n")),
            _ => None,
        };
        if let Some(body) = written.filter(|_| nested) {
            let tee = run.words[1..].iter().filter(|_| bare == "tee");
            for path in run.to.iter().chain(tee) {
                self.made.insert(join(&dir, path), body.clone());
            }
        }
        if let Some(text) = text {
            let outer = run.outer.clone().unwrap_or_else(|| Rc::new(run.clone()));
            let before = self.outer.replace(outer);
            self.within(&run, &text, dialect, depth);
            self.outer = before;
        } else if shell && start.is_none() && !dry && depth < DEPTH {
            let text = doc().or(said.map(String::from));
            let text = text.or_else(|| match (input, fed()) {
                (Some(path), _) => self.file(&dir, &path),
                (_, Some((path, true))) => self.file(&dir, &path),
                (_, Some((text, false))) => Some(text),
                _ => None,
            });
            if let Some(text) = text {
                self.within(&run, &text, dialect, depth);
            }
        }
    }

    fn file(&mut self, dir: &str, path: &str) -> Option<String> {
        self.prefix.is_empty().then(|| self.load(dir, path))?
    }

    fn load(&mut self, dir: &str, path: &str) -> Option<String> {
        if self.left == 0 {
            return None;
        }
        let made = self.made.get(&join(dir, path)).cloned();
        let text = made.or_else(|| (self.read)(dir, path));
        let size = text.as_ref().map_or(0, String::len);
        let fits = size <= self.left;
        self.left = self.left.saturating_sub(size.max(OPENING));
        text.filter(|_| fits)
    }

    /// `ssh <호스트> <명령>`: 안쪽 명령마다 `ssh <호스트>`를 앞에 붙인다. 이 PC의 환경 변수는 건너가지 않는다.
    fn remote(
        &mut self,
        args: &[Token],
        vars: &BTreeMap<String, Option<String>>,
        mut run: Run,
        input: Option<String>,
        doc: &dyn Fn() -> Option<String>,
        depth: u8,
    ) {
        let rest = after_options(args, SSH_VALUED);
        let Some((host, rest)) = rest.split_first() else {
            return;
        };
        let (host, open) = expand(host, vars);
        let host = host.rsplit('@').next().unwrap_or(&host).to_string();
        let text: Vec<String> = rest.iter().map(|t| expand(t, vars).0).collect();
        let text = text.join(" ");
        let before = self.prefix.clone();
        let (env, via) = (std::mem::take(&mut self.env), std::mem::take(&mut self.via));
        self.prefix.extend(["ssh".to_string(), host]);
        let first = self.out.len();
        if text.is_empty() {
            self.out.push(Run {
                remote: true,
                words: self.prefix.clone(),
                ..Run::default()
            });
        }
        if depth < DEPTH && !text.is_empty() {
            self.line(&text, Dialect::Bash, String::new(), depth + 1);
        }
        // 원격 셸에 먹인 글(`ssh h 'bash -s' < deploy.sh`, `ssh h <<EOF`)
        let body = doc().or_else(|| {
            let path = input.as_deref()?;
            before.is_empty().then(|| self.load(&run.dir, path))?
        });
        if let Some(body) = body.filter(|_| depth < DEPTH) {
            self.line(&body, Dialect::Bash, String::new(), depth + 1);
        }
        if let Some(path) = input {
            // 먹인 파일의 이름으로도 견준다
            run = Run {
                remote: true,
                words: self.prefix.clone(),
                ..Run::default()
            };
            run.words.push(plain(&path));
            self.out.push(run);
        }
        if open {
            for run in self.out.iter_mut().skip(first) {
                run.vars.push(1);
            }
        }
        (self.prefix, self.env, self.via) = (before, env, via);
    }
}

/// 앞의 옵션과 그 값, `--`의 수.
pub(crate) fn options(tool: &str, args: &[&str]) -> usize {
    let mut at = 0;
    while let Some(text) = args.get(at) {
        match *text {
            "--" => return at + 1,
            // pnpm의 `-r`(모든 패키지)과 `-w`(뿌리)는 값을 받지 않는다
            "-r" | "-w" if tool == "pnpm" => at += 1,
            valued if VALUED.contains(&valued) => at += 2,
            // `uv run -`의 `-`는 표준 입력이다
            option if option.starts_with('-') && option != "-" => at += 1,
            _ if text.split_once('=').is_some_and(|(name, _)| is_name(name)) => at += 1,
            _ => break,
        }
    }
    at.min(args.len())
}

/// 떼어 낸 앞부분을 남긴다. 값이 있는 옵션은 대상이나 설정을 바꾼다: 빼면 다른 대상까지 같은 승인으로 통과한다.
fn via(run: &mut Run, tool: &str, skipped: &[Token], vars: &BTreeMap<String, Option<String>>) {
    if !skipped
        .iter()
        .any(|t| t.text.contains('=') || VALUED.contains(&t.text.as_str()))
    {
        return;
    }
    run.via.push(tool.to_string());
    for token in skipped.iter().take(EXPORTS) {
        let (text, open) = expand(token, vars);
        if open {
            run.loose.push(text.clone());
        }
        run.via.push(text);
    }
    if skipped.len() > EXPORTS {
        run.loose.push("…".into());
        run.via.push("…".into());
    }
}

/// 해석기 인자에서 스크립트 파일이나 모듈(`-m`)의 자리. 글을 바로 돌리면(`-c`, `-e`, `-`) 없다.
fn program_at(args: &[Token]) -> Option<usize> {
    let mut at = 0;
    while let Some(t) = args.get(at) {
        match t.text.as_str() {
            // 뒤의 둘은 문법만 본다(`node --check`, `php -l`)
            "-" | "--eval" | "--print" | "-p" | "--check" | "-l" => return None,
            "-m" => return (at + 1 < args.len()).then_some(at + 1),
            // perl의 `-w`는 값을 받지 않는다
            valued if VALUED.contains(&valued) && valued != "-w" => at += 2,
            short if !short.starts_with('-') => return Some(at),
            short if !short.starts_with("--") && short.ends_with(['c', 'e']) => return None,
            _ => at += 1,
        }
    }
    None
}

/// 셸 인자에서 스크립트 파일의 자리. `-s`면 표준 입력이라 없다. `windows`는 PowerShell이다.
fn script_at(args: &[Token], windows: bool) -> Option<usize> {
    // PowerShell은 옵션 이름을 줄여 쓸 수 있다(`-ex Bypass`). Bash의 `-ex`는 값을 받지 않는다
    let valued = |lower: &str| match windows {
        true => ["-ex", "-ep", "-w", "-o", "-i", "-v", "-c"]
            .iter()
            .any(|o| lower.starts_with(o)),
        // `-euo pipefail`
        false => !lower.starts_with("--") && lower.ends_with('o'),
    };
    let mut at = 0;
    while let Some(t) = args.get(at) {
        let lower = t.text.to_lowercase();
        match lower.as_str() {
            "-s" => return None,
            "-file" | "-f" => return (at + 1 < args.len()).then_some(at + 1),
            _ if lower.starts_with('-') && valued(&lower) => at += 2,
            _ if lower.starts_with('-') => at += 1,
            _ => return Some(at),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{Bash, PowerShell};

    fn of(command: &str, dialect: Dialect) -> Vec<String> {
        let mut read = |_: &str, path: &str| {
            (path == "scripts/ship.sh").then(|| "set -e\ngh release create \"$1\"\n".to_string())
        };
        runs(command, dialect, &mut read)
            .iter()
            .map(|r| {
                let open = if r.vars.is_empty() { "" } else { " (열림)" };
                let outer = r
                    .outer
                    .as_ref()
                    .map(|o| format!("{} > ", o.words.join(" ")));
                let dir = (!r.dir.is_empty()).then(|| format!("{}: ", r.dir));
                format!(
                    "{}{}{}{open}",
                    dir.unwrap_or_default(),
                    outer.unwrap_or_default(),
                    r.words.join(" ")
                )
            })
            .collect()
    }

    #[test]
    fn finds_the_commands_that_really_run() {
        for (command, want) in [
            ("npm publish", vec!["npm publish"]),
            (
                "cd packages/a && npm publish",
                vec!["packages/a: npm publish"],
            ),
            ("V=v1; gh release create $V", vec!["gh release create v1"]),
            (
                "gh release create \"v$V\"",
                vec!["gh release create v$V (열림)"],
            ),
            ("bash -lc 'npm publish'", vec!["npm publish"]),
            (
                "env A=1 npx vercel --prod > log 2>&1",
                vec!["vercel --prod"],
            ),
            ("python -m twine upload dist/x", vec!["twine upload dist/x"]),
            ("python -u -X dev ops/up.py x", vec!["ops/up.py x"]),
            ("uv run python -m twine upload x", vec!["twine upload x"]),
            ("npx vercel@latest --prod", vec!["vercel --prod"]),
            ("npx @a/cli@2 up", vec!["@a/cli up"]),
            ("npx -c 'vercel --prod'", vec!["vercel --prod"]),
            ("uv run bash -c 'twine upload x'", vec!["twine upload x"]),
            ("uv run --with twine twine upload x", vec!["twine upload x"]),
            (
                "pnpm --filter a exec wrangler deploy",
                vec!["wrangler deploy"],
            ),
            ("node --check ops/up.js", vec!["node --check ops/up.js"]),
            ("bash -euo pipefail ops/up.sh x", vec!["ops/up.sh x"]),
            ("bash -n scripts/ship.sh", vec!["bash -n scripts/ship.sh"]),
            ("npm publish>log 2>&1", vec!["npm publish"]),
            ("A=1 >log 2>&1 npm publish x&>y", vec!["npm publish x"]),
            (
                "< in npm publish && ((cd a && ls); cd b); (cd c); npm pack",
                vec!["npm publish", "a: ls", "npm pack"],
            ),
            (
                "echo $'it\\'s' && npm publish",
                vec!["echo it's", "npm publish"],
            ),
            (
                "bash ./scripts/ship.sh v1",
                vec![
                    "scripts/ship.sh v1",
                    "scripts/ship.sh v1 > set -e",
                    "scripts/ship.sh v1 > gh release create $1 (열림)",
                ],
            ),
            (
                "ssh -i key root@prod 'cd /srv && bash deploy.sh up; docker ps'",
                vec!["/srv: ssh prod deploy.sh up", "/srv: ssh prod docker ps"],
            ),
            (
                "ssh prod <<'EOF'\nmake up\nEOF",
                vec!["ssh prod", "ssh prod make up"],
            ),
            (
                "ssh prod bash -s < up.sh",
                vec!["ssh prod bash -s", "ssh prod up.sh"],
            ),
            (
                "bash <<'EOF'\nnpm publish\nEOF",
                vec!["bash", "npm publish"],
            ),
            (
                "cat <<'EOF' | bash\nnpm publish\nEOF",
                vec!["cat", "bash", "npm publish"],
            ),
            (
                "echo 'npm publish' | sh",
                vec!["echo npm publish", "sh", "npm publish"],
            ),
            // 글은 돌지 않는다
            ("cat > x.sh <<'EOF'\nnpm publish\nEOF", vec!["cat"]),
            (
                "git commit -m \"$(cat <<'EOF'\nnpm publish\nEOF\n)\"",
                vec![
                    "cat",
                    "git commit -m $(cat <<'EOF'\nnpm publish\nEOF\n) (열림)",
                ],
            ),
        ] {
            assert_eq!(of(command, Bash), want, "{command}");
        }
        for (command, want) in [
            (
                "$v = 'v1'; gh release create $v",
                vec!["gh release create v1"],
            ),
            (
                r"powershell -ExecutionPolicy Bypass -File .\ops\up.ps1 prod",
                vec!["ops/up.ps1 prod"],
            ),
            ("cmd /c npm publish *> out.txt", vec!["npm publish"]),
            (
                "pwsh -NoProfile -NoLogo -ex Bypass -File ops/up.ps1 prod",
                vec!["ops/up.ps1 prod"],
            ),
            (r"powershell -NoLogo .\ops\up.ps1", vec!["ops/up.ps1"]),
            (
                "$r = npm publish; $p = 'x'; $n = $a + 'b'",
                vec!["npm publish"],
            ),
        ] {
            assert_eq!(of(command, PowerShell), want, "{command}");
        }
    }
}
