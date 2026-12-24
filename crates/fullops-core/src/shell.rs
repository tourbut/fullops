//! 셸 명령 분류(설계 7.4절). 정규식을 쓰지 않는다. 명령 해석은 보안 경계가 아니다.

use crate::model::{Dialect, Intent, Known};
use std::collections::BTreeMap;

/// 토큰 하나. `var`는 작은따옴표 밖에 `$`가 있었다는 뜻이다(리터럴이 아니다).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) text: String,
    pub(crate) var: bool,
}

/// 큰따옴표 안 `$(`의 짝 `)` 자리. here-doc 본문의 괄호는 세지 않는다(`git commit -m "$(cat <<'EOF' … EOF)"`의 본문은 글이다).
fn closing(chars: &[char], from: usize, dialect: Dialect) -> Option<usize> {
    let line_end = |from: usize| (from..chars.len()).find(|k| chars.get(*k) == Some(&'\n'));
    let (mut depth, mut j) = (1, from);
    loop {
        match *chars.get(j)? {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(j),
            ')' => depth -= 1,
            '<' if dialect == Dialect::Bash && chars.get(j + 1) == Some(&'<') => {
                // 줄바꿈이 없거나(`$((1<<2))`) `<<<`면 here-doc이 아니다
                let here_string = chars.get(j + 2) == Some(&'<');
                if let Some(first) = line_end(j).filter(|_| !here_string) {
                    let head: String = chars.get(j + 2..first)?.iter().collect();
                    let word: String = head
                        .trim_start_matches(['-', ' ', '\t'])
                        .chars()
                        .take_while(|c| !c.is_whitespace())
                        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
                        .collect();
                    let mut start = first + 1;
                    j = loop {
                        let end = line_end(start).unwrap_or(chars.len());
                        let line: String = chars.get(start..end)?.iter().collect();
                        if line.trim_end_matches('\r').trim_start_matches('\t') == word {
                            break end;
                        }
                        if end >= chars.len() {
                            return None;
                        }
                        start = end + 1;
                    };
                    continue;
                }
                // 남은 `<`를 다시 보지 않는다
                j += 1 + usize::from(here_string);
            }
            _ => {}
        }
        j += 1;
    }
}

/// 명령 문자열을 명령(토큰 목록)들로 나눈다. 따옴표나 here-string이 닫히지 않으면 `None`이다.
/// 둘째 값은 큰따옴표 안의 명령 치환(`$(…)`, Bash의 백틱) 본문이다: 따옴표 안에서도 실행된다.
/// 괄호, 명령을 여닫는 중괄호, 따옴표 밖의 백틱은 명령 구분자로 본다(서브셸·묶음·치환의 안쪽이 명령으로 나뉜다).
pub(crate) fn split(command: &str, dialect: Dialect) -> Option<(Vec<Vec<Token>>, Vec<String>)> {
    let line = parse(command, dialect)?;
    let subs = line.subs.into_iter().map(|(_, sub)| sub).collect();
    Some((line.commands, subs))
}

/// 나눈 명령 글.
pub(crate) struct Line {
    pub(crate) commands: Vec<Vec<Token>>,
    /// 명령 치환이 든 명령의 자리와 치환의 본문.
    pub(crate) subs: Vec<(usize, String)>,
    /// here-doc 본문과 그것을 받는 명령의 자리(`commands`의 순번).
    pub(crate) docs: Vec<(usize, String)>,
    /// 괄호로 묶은 명령들의 자리(첫 순번, 다음 순번). Bash의 괄호 안에서 옮긴 폴더는 밖에 남지 않는다.
    pub(crate) groups: Vec<(usize, usize)>,
    /// 앞 명령의 출력을 파이프로 받는 명령의 자리.
    pub(crate) piped: Vec<usize>,
}

/// 앞의 fd 번호를 뗀 글(`2>x`는 `>x`). 방향 바꾸기면 `<`나 `>`로 시작한다.
pub(crate) fn arrow(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_ascii_digit() || "&*".contains(c))
}

/// 대상 없이 방향 바꾸기의 머리(`>`, `2>`, `&>>`, `<`)뿐인 글인가.
fn bare_arrow(text: &str) -> bool {
    arrow(text).chars().all(|c| matches!(c, '<' | '>'))
}

/// 명령 앞에 적은 방향 바꾸기(`< x.json tool`, `2>/dev/null tool`)를 뒤로 옮긴다. 셸에서는 같은 뜻이고, 첫 낱말이 명령 이름이 된다.
fn arrows_last(tokens: &mut Vec<Token>) {
    if !tokens
        .first()
        .is_some_and(|t| arrow(&t.text).starts_with(['<', '>']) || is_assignment(t))
    {
        return;
    }
    let mut rest = std::mem::take(tokens).into_iter().peekable();
    let mut moved = Vec::new();
    while let Some(token) =
        rest.next_if(|t| arrow(&t.text).starts_with(['<', '>']) || is_assignment(t))
    {
        if is_assignment(&token) {
            tokens.push(token);
            continue;
        }
        let target = if bare_arrow(&token.text) {
            rest.next()
        } else {
            None
        };
        moved.push(token);
        moved.extend(target);
    }
    tokens.extend(rest);
    tokens.append(&mut moved);
}

pub(crate) fn parse(command: &str, dialect: Dialect) -> Option<Line> {
    let escape = match dialect {
        Dialect::Bash => '\\',
        Dialect::PowerShell => '`',
    };
    let chars: Vec<char> = command.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut commands: Vec<Vec<Token>> = vec![Vec::new()];
    let mut current: Option<Token> = None;
    let mut subs: Vec<(usize, String)> = Vec::new();
    // 이 줄이 끝난 뒤 건너뛸 here-doc의 끝 표식(`<<-`면 앞 탭을 봐준다)
    let mut heredocs: Vec<(usize, String, bool)> = Vec::new();
    let mut docs: Vec<(usize, String)> = Vec::new();
    let (mut opened, mut groups) = (Vec::new(), Vec::new());
    let mut piped: Vec<usize> = Vec::new();
    let mut i = 0;

    macro_rules! flush {
        () => {
            if let Some(token) = current.take()
                && let Some(last) = commands.last_mut()
            {
                last.push(token);
            }
        };
    }
    macro_rules! next_command {
        () => {
            flush!();
            if commands.last().is_some_and(|c| !c.is_empty()) {
                commands.push(Vec::new());
            }
        };
    }
    macro_rules! push {
        ($c:expr) => {
            current
                .get_or_insert(Token {
                    text: String::new(),
                    var: false,
                })
                .text
                .push($c)
        };
    }

    macro_rules! sub {
        ($from:expr, $end:expr) => {
            subs.push((commands.len() - 1, chars.get($from..$end)?.iter().collect()))
        };
    }

    while let Some(c) = at(i) {
        match c {
            '\n' => {
                next_command!();
                i += 1;
                // here-doc 본문은 한 덩어리의 데이터다: 끝 표식 줄까지 건너뛴다
                for (owner, word, tabs) in heredocs.drain(..) {
                    let mut body = String::new();
                    loop {
                        let end = (i..chars.len())
                            .find(|j| chars[*j] == '\n')
                            .unwrap_or(chars.len());
                        let line: String = chars[i..end].iter().collect();
                        let line = line.trim_end_matches('\r');
                        let line = if tabs {
                            line.trim_start_matches('\t')
                        } else {
                            line
                        };
                        let last = end >= chars.len();
                        i = (end + 1).min(chars.len());
                        if line == word {
                            break;
                        }
                        body.push_str(line);
                        body.push('\n');
                        if last {
                            break;
                        }
                    }
                    docs.push((owner, body));
                }
                continue;
            }
            ' ' | '\t' | '\r' => flush!(),
            ';' => {
                next_command!();
            }
            // `>|`는 덮어쓰기를 허락하는 `>`다
            '|' if current
                .as_ref()
                .is_some_and(|t| t.text.ends_with('>') && bare_arrow(&t.text)) => {}
            '|' => {
                next_command!();
                if at(i + 1) == Some('|') {
                    i += 1;
                } else {
                    piped.push(commands.len() - 1);
                }
            }
            '&' => {
                if at(i + 1) == Some('&') {
                    next_command!();
                    i += 1;
                } else if at(i + 1) == Some('>') {
                    // `&>`의 `&`는 구분자가 아니다
                    flush!();
                    push!(c);
                } else if i > 0 && at(i - 1) == Some('>') {
                    // fd 복제(`2>&1`, `>&2`)도 같다
                    push!(c);
                } else if current.is_none() && commands.last().is_some_and(|c| c.is_empty()) {
                    // PowerShell의 호출 연산자
                } else {
                    next_command!();
                }
            }
            // 따옴표 밖의 `$(…)`도 따옴표 안처럼 한 낱말의 값으로 두고 안쪽만 따로 본다:
            // `d=$(…)/fullops/rsi`의 뒷부분이 명령 이름으로 떨어지지 않고, `> $(…)/x`의 대상이 그대로 남는다
            '(' if current.as_ref().is_some_and(|t| t.text.ends_with('$')) => {
                let end = closing(&chars, i + 1, dialect)?;
                sub!(i + 1, end);
                let token = current.as_mut()?;
                token.var = true;
                token.text.extend(chars.get(i..=end)?);
                i = end;
            }
            // PowerShell 인자 자리의 괄호 하위 식(`Get-ChildItem (Join-Path (git …) 'x')`)도 한 낱말의 값으로 두고 안쪽만 따로 본다.
            // 끊으면 닫는 괄호 뒤의 인자가 이름 없는 명령으로 떨어진다
            '(' if dialect == Dialect::PowerShell
                && current.is_none()
                && commands.last().is_some_and(|c| !c.is_empty()) =>
            {
                let end = closing(&chars, i + 1, dialect)?;
                sub!(i + 1, end);
                current = Some(Token {
                    text: chars.get(i..=end)?.iter().collect(),
                    var: true,
                });
                i = end;
            }
            '(' | ')' => {
                // `@(`의 머리 글자는 명령의 일부가 아니다
                if let Some(token) = &mut current
                    && token.text.ends_with(['$', '@'])
                {
                    token.text.pop();
                }
                current = current.filter(|t| !t.text.is_empty());
                next_command!();
                if c == '(' {
                    opened.push(commands.len() - 1);
                } else if let Some(from) = opened.pop() {
                    groups.push((from, commands.len() - 1));
                }
            }
            // `xargs -I{}`와 `find -exec … {}`의 `{}`는 낱말이다
            '{' if current.is_none() && !(dialect == Dialect::Bash && at(i + 1) == Some('}')) => {
                next_command!();
            }
            // `${이름}`과 `{a,b}`의 닫는 중괄호는 토큰의 일부다
            '}' if current.as_ref().is_none_or(|t| !t.text.contains('{')) => {
                next_command!();
            }
            '`' if dialect == Dialect::Bash => {
                next_command!();
            }
            '#' if current.is_none() => {
                while at(i).is_some_and(|c| c != '\n') {
                    i += 1;
                }
                continue;
            }
            '\'' => {
                // `$'it\'s'`는 안에서 `\`로 벗어난다
                let ansi = dialect == Dialect::Bash
                    && current.as_ref().is_some_and(|t| t.text.ends_with('$'))
                    && i > 0
                    && at(i - 1) == Some('$')
                    && !(i > 1 && at(i - 2) == Some('\\'));
                if ansi && let Some(token) = &mut current {
                    token.text.pop();
                    token.var = token.text.contains('$');
                }
                let token = current.get_or_insert(Token {
                    text: String::new(),
                    var: false,
                });
                i += 1;
                loop {
                    if ansi && at(i) == Some('\\') {
                        token.text.push(match at(i + 1)? {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            other => other,
                        });
                        i += 2;
                        continue;
                    }
                    match at(i)? {
                        '\'' if dialect == Dialect::PowerShell && at(i + 1) == Some('\'') => {
                            token.text.push('\'');
                            i += 1;
                        }
                        '\'' => break,
                        other => token.text.push(other),
                    }
                    i += 1;
                }
            }
            '"' => {
                let token = current.get_or_insert(Token {
                    text: String::new(),
                    var: false,
                });
                i += 1;
                loop {
                    match at(i)? {
                        '"' if dialect == Dialect::PowerShell && at(i + 1) == Some('"') => {
                            token.text.push('"');
                            i += 1;
                        }
                        '"' => break,
                        e if e == escape => {
                            i += 1;
                            token.text.push(at(i)?);
                        }
                        '$' if at(i + 1) == Some('(') => {
                            let end = closing(&chars, i + 2, dialect)?;
                            sub!(i + 2, end);
                            token.var = true;
                            token.text.extend(chars.get(i..=end)?);
                            i = end;
                        }
                        '`' if dialect == Dialect::Bash => {
                            let end = (i + 1..chars.len()).find(|j| at(*j) == Some('`'))?;
                            sub!(i + 1, end);
                            token.var = true;
                            token.text.extend(chars.get(i..=end)?);
                            i = end;
                        }
                        other => {
                            token.var |= other == '$';
                            token.text.push(other);
                        }
                    }
                    i += 1;
                }
            }
            '@' if dialect == Dialect::PowerShell
                && current.is_none()
                && matches!(at(i + 1), Some('\'' | '"')) =>
            {
                // here-string: `@'` 줄바꿈 … 줄바꿈 `'@`
                let quote = at(i + 1)?;
                let mut j = i + 2;
                while matches!(at(j), Some(' ' | '\t' | '\r')) {
                    j += 1;
                }
                if at(j) != Some('\n') {
                    push!(c);
                    i += 1;
                    continue;
                }
                let mut text = String::new();
                j += 1;
                loop {
                    if at(j)? == quote && at(j + 1) == Some('@') {
                        break;
                    }
                    let end = (j..chars.len()).find(|k| chars[*k] == '\n')?;
                    text.extend(&chars[j..=end]);
                    j = end + 1;
                }
                if let Some(last) = commands.last_mut() {
                    last.push(Token { text, var: false });
                }
                i = j + 2;
                continue;
            }
            // `<<<`의 둘째 글자부터가 here-doc으로 보이지 않게 앞 글자도 본다
            '<' if dialect == Dialect::Bash
                && at(i + 1) == Some('<')
                && at(i + 2) != Some('<')
                && (i == 0 || at(i - 1) != Some('<')) =>
            {
                flush!();
                let mut j = i + 2;
                let tabs = at(j) == Some('-');
                if tabs {
                    j += 1;
                }
                while matches!(at(j), Some(' ' | '\t')) {
                    j += 1;
                }
                let mut word = String::new();
                while let Some(w) = at(j) {
                    if w.is_whitespace() || matches!(w, ';' | '|' | '&' | '<' | '>') {
                        break;
                    }
                    if !matches!(w, '\'' | '"' | '\\') {
                        word.push(w);
                    }
                    j += 1;
                }
                if !word.is_empty() {
                    heredocs.push((commands.len() - 1, word, tabs));
                }
                i = j;
                continue;
            }
            // 앞 낱말에 붙은 방향 바꾸기(`echo x>>log`)를 뗀다. `2>`, `>>`의 앞 글자는 그 일부다
            // 길이를 묶지 않으면 `>`가 수만 자 이어진 글이 hook의 기한을 넘긴다
            '<' | '>'
                if current
                    .as_ref()
                    .is_some_and(|t| t.text.len() > 16 || !bare_arrow(&t.text)) =>
            {
                flush!();
                push!(c);
            }
            e if e == escape => {
                i += 1;
                match at(i) {
                    Some('\n') | None => {}
                    Some(other) => push!(other),
                }
            }
            other => {
                let token = current.get_or_insert(Token {
                    text: String::new(),
                    var: false,
                });
                token.var |= other == '$';
                token.text.push(other);
            }
        }
        i += 1;
    }
    flush!();
    // 빈 명령은 끝에만 남는다: `subs`와 `docs`의 순번은 그대로다
    commands.retain(|c| !c.is_empty());
    commands.iter_mut().for_each(arrows_last);
    Some(Line {
        commands,
        subs,
        docs,
        groups,
        piped,
    })
}

/// 명령 이름: 마지막 경로 부분에서 `.exe`·`.cmd`·`.bat`·`.ps1`을 떼고 소문자로 바꾼 것.
pub fn command_name(token: &str) -> String {
    let base = token.rsplit(['/', '\\']).next().unwrap_or(token);
    let lower = base.to_lowercase();
    [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|ext| lower.strip_suffix(ext))
        .unwrap_or(&lower)
        .to_string()
}

pub(crate) fn var_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix('$')?;
    let name = name
        .strip_prefix('{')
        .and_then(|n| n.strip_suffix('}'))
        .unwrap_or(name);
    let ok = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    ok.then_some(name)
}

pub(crate) fn is_name(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// 같은 명령 문자열 안의 리터럴 대입. 두 번 대입된 이름은 `None`이다(단일 대입만 푼다).
pub(crate) fn assignments(commands: &[Vec<Token>]) -> BTreeMap<String, Option<String>> {
    let mut found: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut put = |name: &str, value: &Token| {
        let value = (!value.var).then(|| value.text.clone());
        found
            .entry(name.to_string())
            .and_modify(|v| *v = None)
            .or_insert(value);
    };
    for tokens in commands {
        // PowerShell: `$이름 = '값'`
        if let [name, eq, value] = tokens.as_slice()
            && eq.text == "="
            && let Some(name) = var_name(&name.text)
        {
            put(name, value);
            continue;
        }
        for token in tokens {
            let Some((name, value)) = token.text.split_once('=') else {
                break;
            };
            let name = name.strip_prefix('$').unwrap_or(name);
            if !is_name(name) {
                break;
            }
            let value = Token {
                text: value.to_string(),
                var: value.contains('$') && token.var,
            };
            put(name, &value);
        }
    }
    found
}

pub(crate) fn resolve(token: &Token, vars: &BTreeMap<String, Option<String>>) -> Option<String> {
    if !token.var {
        return Some(token.text.clone());
    }
    vars.get(var_name(&token.text)?)?.clone()
}

/// `--이름 값` 또는 `--이름=값`의 값 토큰.
fn option(args: &[Token], name: &str) -> Option<Token> {
    let prefix = format!("{name}=");
    args.iter().enumerate().find_map(|(i, arg)| {
        if arg.text == name {
            args.get(i + 1).cloned()
        } else {
            arg.text.strip_prefix(&prefix).map(|value| Token {
                text: value.to_string(),
                var: arg.var,
            })
        }
    })
}

fn orca(args: &[Token], vars: &BTreeMap<String, Option<String>>) -> Vec<Intent> {
    let has = |flag: &str| args.iter().any(|a| a.text == flag);
    if has("--help") || has("-h") {
        return vec![Intent::Other];
    }
    // Orca는 전역 플래그(`--json` 등)를 명령 경로 앞·가운데에도 받는다: 플래그를 건너뛰고 무리와 하위 명령을 찾는다
    let words: Vec<&str> = args
        .iter()
        .map(|t| t.text.as_str())
        .filter(|w| !w.starts_with('-'))
        .collect();
    let path = words
        .iter()
        .position(|w| *w == "orchestration" || *w == "terminal")
        .map_or(("", ""), |i| {
            let subs: &[&str] = if words[i] == "terminal" {
                &["send"]
            } else {
                &["worker-start", "task-create", "dispatch", "check"]
            };
            let sub = words[i + 1..].iter().find(|w| subs.contains(w));
            (words[i], sub.copied().unwrap_or(""))
        });
    match path {
        ("orchestration", "worker-start") => vec![Intent::OrcaWorkerStart],
        ("orchestration", "task-create") => {
            let spec = match option(args, "--spec") {
                Some(token) => resolve(&token, vars).map_or(Known::Unknown("spec_var"), Known::Yes),
                None => Known::Unknown("spec_file"),
            };
            vec![Intent::OrcaTaskCreate { spec }]
        }
        ("orchestration", "dispatch") if has("--inject") => vec![Intent::OrcaInject],
        // 날것 배정은 worker-start와 같다(DF-1): 배정은 `fullops dispatch`로만 한다. 미리보기만 통과
        ("orchestration", "dispatch") if !has("--dry-run") => vec![Intent::OrcaWorkerStart],
        ("orchestration", "check") => vec![Intent::OrcaCheck {
            peek: has("--peek"),
            run: option(args, "--run").map(|t| t.text),
        }],
        ("terminal", "send") => {
            let text = option(args, "--text").map(|t| t.text).unwrap_or_default();
            let mut out = vec![Intent::OrcaTerminalSend {
                chars: text.chars().count(),
                terminal: option(args, "--terminal").and_then(|t| resolve(&t, vars)),
            }];
            // 인박스 경로를 터미널에 보내는 것은 지시서 붙여 넣기와 같다
            if text.contains("inbox/to_") || text.contains("inbox\\to_") {
                out.push(Intent::OrcaInject);
            }
            out
        }
        _ => vec![Intent::Other],
    }
}

/// 작업 위치와 무관하게 레포 전체를 뜻하는 pathspec(`:/`). `.`은 hook의 cwd로 풀려 하위 폴더가 된다.
const WHOLE_REPO: &str = ":/";

fn git(args: &[Token]) -> Intent {
    let mut args = args.iter();
    let mut dir: Option<String> = None;
    let sub = loop {
        match args.next() {
            // `-C <경로>`와 `-c <설정>`은 값을 하나 먹는다
            Some(t) if t.text == "-C" || t.text == "-c" => {
                let value = args.next().map(|v| v.text.clone()).unwrap_or_default();
                if t.text == "-C" {
                    dir = Some(value);
                }
            }
            Some(t) if t.text.starts_with('-') => {}
            Some(t) => break t.text.as_str(),
            None => return Intent::Other,
        }
    };
    match sub {
        "commit" => Intent::GitCommit {
            all: args.any(|t| {
                let short = t.text.strip_prefix('-').filter(|s| !s.starts_with('-'));
                // 값을 받는 옵션(`-m<글>` 등) 뒤는 그 값이다: 그 앞의 `a`만 센다
                let before_value = |s: &str| {
                    s.chars()
                        .take_while(|c| !"mFCctuS".contains(*c))
                        .any(|c| c == 'a')
                };
                t.text == "--all" || short.is_some_and(before_value)
            }),
        },
        // `stage`는 `add`의 별칭이다
        "add" | "stage" => {
            let (mut paths, mut update, mut options) = (Vec::new(), false, true);
            for t in args {
                let text = t.text.as_str();
                let short = text.strip_prefix('-').filter(|s| !s.starts_with('-'));
                match text {
                    "--" if options => options = false,
                    _ if options && (text == "--all" || short.is_some_and(|s| s.contains('A'))) => {
                        paths.push(WHOLE_REPO.to_string())
                    }
                    _ if options
                        && (text == "--update" || short.is_some_and(|s| s.contains('u'))) =>
                    {
                        update = true
                    }
                    // 작업 위치를 따라가지 않고 레포 전체로 본다(넓게 보는 쪽이 안전하다)
                    _ if options && text.starts_with("--pathspec-from-file") => {
                        paths.push(WHOLE_REPO.to_string())
                    }
                    _ if options && text.starts_with('-') => {}
                    // 풀리지 않은 확장(변수·명령 치환)은 어디를 가리킬지 모른다
                    _ if t.var || text.contains(['$', '`', '%']) => {
                        paths.push(WHOLE_REPO.to_string())
                    }
                    _ => paths.push(text.to_string()),
                }
            }
            // `-C`로 옮겼거나 경로가 따로 오면(`$(…)`·xargs) 어디인지 모른다
            if (dir.is_some() && !paths.is_empty()) || (paths.is_empty() && !update) {
                paths = vec![WHOLE_REPO.to_string()];
            }
            Intent::GitAdd { paths, update }
        }
        // 작업 폴더의 레포를 비우는 것은 그대로 둔다. `-C`로 옮긴 폴더나 적은 경로가 밖이면 T-19가 막는다
        "clean" => {
            let (mut paths, mut skip) = (Vec::new(), false);
            for t in args {
                let text = t.text.as_str();
                if std::mem::take(&mut skip) {
                    continue;
                }
                match text {
                    "-n" | "--dry-run" => return Intent::Other,
                    "-e" | "--exclude" => skip = true,
                    _ if text.starts_with('-') => {}
                    _ => paths.push(text.to_string()),
                }
            }
            match dir {
                Some(dir) => Intent::Cleanup {
                    what: "git clean".into(),
                    paths: vec![dir],
                },
                None if !paths.is_empty() => Intent::Cleanup {
                    what: "git clean".into(),
                    paths,
                },
                None => Intent::Other,
            }
        }
        "push" | "reset" | "branch" => git_risk(sub, args.map(|t| t.text.as_str()).collect()),
        _ => Intent::Other,
    }
}

/// T-20이 worker에게 막는 git 명령. 강제 push는 `--force-with-lease`도 센다: worker는 push하지 않고 lead의 `merge`가 한다.
fn git_risk(sub: &str, args: Vec<&str>) -> Intent {
    let short = |c: char| {
        args.iter().any(|a| {
            a.strip_prefix('-')
                .is_some_and(|s| !s.starts_with('-') && s.contains(c))
        })
    };
    let long = |name: &str| {
        args.iter()
            .any(|a| *a == name || a.starts_with(&format!("{name}=")))
    };
    let what = match sub {
        "push" if short('f') || long("--force") || long("--force-with-lease") => "git push --force",
        // `+<ref>`는 그 ref만 강제로 올린다
        "push" if args.iter().any(|a| a.starts_with('+')) => "git push +<ref>",
        "reset" if long("--hard") => "git reset --hard",
        "branch"
            if short('D')
                || ((short('d') || long("--delete")) && (short('f') || long("--force"))) =>
        {
            "git branch -D"
        }
        _ => return Intent::Other,
    };
    Intent::GitRisk { what: what.into() }
}

/// `docker`·`podman`의 범위 없는 정리. `--filter`가 있으면 범위가 있다고 본다.
fn container_prune(name: &str, args: &[Token]) -> Option<Intent> {
    if args
        .iter()
        .any(|t| t.text == "--filter" || t.text.starts_with("--filter="))
    {
        return None;
    }
    let all = args.iter().any(|t| {
        let short = t.text.strip_prefix('-').filter(|s| !s.starts_with('-'));
        t.text == "--all" || short.is_some_and(|s| s.contains('a'))
    });
    let words: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
    let pair = words.windows(2).find_map(|w| match (w[0], w[1]) {
        ("volume" | "system", "prune") => Some(w[0]),
        ("image", "prune") if all => Some("image"),
        _ => None,
    })?;
    let what = format!(
        "{name} {pair} prune{}",
        if pair == "image" { " -a" } else { "" }
    );
    Some(Intent::Cleanup {
        what,
        paths: Vec::new(),
    })
}

/// 재귀 삭제(`rm -r`, `Remove-Item -Recurse`)의 대상 경로. 재귀가 아니면 `None`이다.
fn recursive_remove(args: &[Token]) -> Option<Intent> {
    let recursive = args.iter().any(|t| {
        let lower = t.text.to_lowercase();
        let short = t.text.strip_prefix('-').filter(|s| !s.is_empty());
        lower == "--recursive"
            || lower.starts_with("-rec")
            || short
                .is_some_and(|s| s.chars().all(|c| "fiIrRdv".contains(c)) && s.contains(['r', 'R']))
    });
    let paths: Vec<String> = args
        .iter()
        .filter(|t| !t.text.starts_with('-'))
        .map(|t| t.text.clone())
        .collect();
    (recursive && !paths.is_empty()).then(|| Intent::Cleanup {
        what: "재귀 삭제".into(),
        paths,
    })
}

/// 명령 앞에 붙는 제어 키워드. 뒤따르는 것이 실제 명령이다.
pub(crate) const KEYWORDS: [&str; 8] = ["then", "do", "else", "elif", "!", "if", "while", "until"];
/// 앞붙이 명령과, 값을 따로 받는 그 짧은 옵션 글자. 옵션을 건너뛴 다음 토큰이 실제 명령이다.
pub(crate) const PREFIXES: [(&str, &str); 16] = [
    ("env", "uCS"),
    ("command", ""),
    ("exec", "a"),
    ("nohup", ""),
    ("time", "fo"),
    ("sudo", "ughpCDRTU"),
    ("xargs", "nILPsdEa"),
    ("timeout", "ks"),
    ("nice", "n"),
    ("setsid", ""),
    ("winpty", ""),
    ("corepack", ""),
    ("stdbuf", "ioe"),
    ("busybox", ""),
    ("coproc", ""),
    ("rtk", ""),
];
/// 셸 안의 셸과 명령 치환을 따라 들어가는 깊이.
pub(crate) const DEPTH: u8 = 3;

pub(crate) fn is_assignment(token: &Token) -> bool {
    token.text.split_once('=').is_some_and(|(n, _)| is_name(n))
}

/// 앞붙이 명령의 옵션과 `NAME=value`를 건너뛴 나머지.
pub(crate) fn after_options<'a>(mut args: &'a [Token], valued: &str) -> &'a [Token] {
    while let Some((first, rest)) = args.split_first() {
        if is_assignment(first) {
            args = rest;
        } else if first.text == "--" {
            return rest;
        } else if let Some(flag) = first.text.strip_prefix('-').filter(|f| !f.is_empty()) {
            let takes_value = flag.len() == 1 && valued.contains(flag);
            args = rest.get(usize::from(takes_value)..).unwrap_or_default();
        } else {
            break;
        }
    }
    args
}

/// 셸에 넘기는 스크립트: `flag`에 맞는 첫 토큰의 뒤. `whole`이면 남은 토큰 전부를 공백으로 잇고 아니면 하나만 본다.
pub(crate) fn script(args: &[Token], flag: impl Fn(&str) -> bool, whole: bool) -> Option<String> {
    let rest = args.get(args.iter().position(|t| flag(&t.text))? + 1..)?;
    let take = if whole { rest.len() } else { 1 };
    let words: Vec<&str> = rest.iter().take(take).map(|t| t.text.as_str()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    dialect: Dialect,
    orca_names: &'a [String],
    vars: &'a BTreeMap<String, Option<String>>,
    depth: u8,
}

/// 읽기만 하는 명령. 출력 방향 바꾸기(`>`)가 없을 때만 그렇게 본다.
pub(crate) const READS: [&str; 23] = [
    "cat",
    "head",
    "tail",
    "less",
    "more",
    "wc",
    "ls",
    "dir",
    "stat",
    "grep",
    "rg",
    "findstr",
    "type",
    "get-content",
    "gc",
    "select-string",
    "get-childitem",
    "gci",
    "get-item",
    "test-path",
    // 경로를 셈하기만 한다(PowerShell 괄호 하위 식 `(Join-Path (git rev-parse …) '…')`)
    "join-path",
    "split-path",
    "resolve-path",
];
/// 파일로 쓰는 옵션이 없는 읽기(`sort -o`, `diff --output`, `uniq <입력> <출력>`은 뺀다). 인자에 명령 치환이 없을 때만 읽기로 본다.
/// 경로를 찍는 `find`, `du`, `sha256sum`은 넣지 않는다: 그것을 `xargs rm`에 넘기면 그쪽에는 기록 폴더 이름이 없어 가릴 수 없다.
pub(crate) const PLAIN_READS: [&str; 5] = ["jq", "cut", "nl", "tac", "cmp"];
/// 작업 폴더를 옮기는 명령. 옮기기만으로는 쓰지 않는다: 옮긴 뒤의 쓰기를 본다(`classify`).
pub(crate) const MOVES: [&str; 5] = ["cd", "pushd", "set-location", "sl", "push-location"];
/// 기록 폴더로 옮겨 간 뒤에도 쓰지 않는 조각: 화면에 찍거나 받은 글을 다듬기만 한다. 명령 치환이 든 인자는 모르는 것으로 본다.
pub(crate) const SHOWS: [&str; 16] = [
    "for",
    "done",
    "if",
    "fi",
    "echo",
    "printf",
    "cut",
    "tr",
    "jq",
    "select-object",
    "measure-object",
    "format-table",
    "format-list",
    "out-string",
    "write-output",
    "convertfrom-json",
];
/// 스크립트를 인자로 받는 해석기. 공백이 든 인자도 경로를 품을 수 있다.
pub(crate) const INTERPRETERS: [&str; 7] =
    ["python", "python3", "py", "node", "perl", "ruby", "php"];

/// RSI 기록 폴더(`<git-common-dir>/fullops/rsi`)나 그 아래를 가리키는 글인가. 경로 구분자와 대소문자는 가리지 않는다.
/// `fullops/rsi` 바로 앞 마디가 Git 디렉터리(`.git`, `*.git`)이거나 풀지 못한 자리(`$(…)`, `$VAR`, `%VAR%`, 없음)일 때만이다.
/// 그래서 `…/workspaces/fullops/rsi/…`처럼 `rsi`라는 워크트리는 통과한다.
/// shortcut: `--separate-git-dir`처럼 이름이 `.git`이 아닌 공용 디렉터리는 못 알아본다, 그런 레포가 생기면 Facts로 공용 디렉터리를 받아 비교한다.
pub fn rsi_record(text: &str) -> bool {
    let text = text.replace('\\', "/").to_lowercase();
    text.match_indices("fullops/rsi").any(|(at, word)| {
        let next = text
            .get(at + word.len()..)
            .and_then(|rest| rest.chars().next());
        let ends = next.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_' || c == '.'));
        let before = &text[..at];
        let parent = match before.strip_suffix('/') {
            Some(dir) => dir
                .rsplit(['/', '"', '\'', '`', '=', ' '])
                .next()
                .unwrap_or(""),
            None if before.ends_with(|c: char| c.is_alphanumeric() || "-_.".contains(c)) => {
                return false;
            }
            None => "",
        };
        let git_dir =
            parent.is_empty() || parent.ends_with(".git") || parent.contains(['$', '%', ')', '}']);
        ends && git_dir
    })
}

/// 명령 치환(`$(…)`)의 본문을 뺀 글. 본문은 따로 명령으로 나뉘고, 그 안의 here-doc(커밋 메시지)은 글이다.
pub(crate) fn outside_subs(text: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0u32);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' && chars.peek() == Some(&'(') {
            chars.next();
            depth += 1;
        } else if depth == 0 {
            out.push(c);
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        }
    }
    out
}

/// 이 명령이 RSI 기록 폴더를 건드릴 수 있는가. 공백이 든 인자(커밋 메시지 같은 글)는 해석기의 스크립트일 때만 본다.
fn touches_rsi(name: &str, tokens: &[Token], vars: &BTreeMap<String, Option<String>>) -> bool {
    let script = INTERPRETERS.contains(&name);
    let named = tokens.iter().any(|t| {
        let text = outside_subs(&t.text);
        // 괄호 하위 식 값(PowerShell)은 공백이 있어도 경로다
        (script || !text.contains(char::is_whitespace) || (t.var && text.starts_with('(')))
            && rsi_record(&text)
    });
    // 쓰기는 대상이 기록 폴더인 방향 바꾸기와, 기록 폴더를 가리킨 읽기·옮기기가 아닌 명령이다
    redirect_targets(tokens)
        .iter()
        .any(|t| rsi_record(&outside_subs(t)))
        // `for`가 도는 목록은 읽기다. 도는 동안의 쓰기는 옮겨 간 뒤처럼 본다(`classify`)
        // (앞붙이 명령을 단 `time for`는 도는 줄로 알아보지 못하므로 봐주지 않는다)
        || (named
            && !(name == "for" && head_name(tokens).as_deref() == Some("for"))
            && !reads(name, tokens)
            && !copies_out(tokens, vars))
}

/// 출력 방향 바꾸기의 대상(`>x`·`> x`·`1>>x`). 오류 출력만 버리거나 합치는 꼴은 뺀다.
fn redirect_targets(tokens: &[Token]) -> Vec<String> {
    let quiet = ["2>/dev/null", "2>&1", "2>$null"];
    let mut out = Vec::new();
    for (at, t) in tokens.iter().enumerate() {
        if !t.text.contains('>') || quiet.contains(&t.text.as_str()) {
            continue;
        }
        let rest = t.text.rsplit('>').next().unwrap_or("");
        match rest {
            "" => out.extend(tokens.get(at + 1).map(|n| n.text.clone())),
            _ => out.push(rest.to_string()),
        }
    }
    out
}

/// `cp <기록 폴더의 파일>… <밖>`: 밖으로 뜬 사본은 읽기다. 대상이 어디인지 모르면(변수, 치환, 모르는 옵션) 쓰기로 본다.
fn copies_out(tokens: &[Token], vars: &BTreeMap<String, Option<String>>) -> bool {
    let quiet = ["2>/dev/null", "2>&1", "2>$null"];
    let mut args = tokens
        .iter()
        .skip_while(|t| is_assignment(t) || KEYWORDS.contains(&t.text.as_str()))
        .filter(|t| !quiet.contains(&t.text.as_str()));
    if args.next().is_none_or(|t| command_name(&t.text) != "cp") {
        return false;
    }
    let (flags, paths): (Vec<&Token>, Vec<&Token>) = args.partition(|t| t.text.starts_with('-'));
    let [_, .., dest] = paths.as_slice() else {
        return false;
    };
    // 같은 명령에서 다시 대입한 이름은 임시 폴더라고 믿지 않는다
    let known = ["TEMP", "TMP", "TMPDIR"]
        .iter()
        .filter(|name| !vars.contains_key(**name))
        .find_map(|name| dest.text.strip_prefix(&format!("${name}/")))
        .unwrap_or(&dest.text);
    flags
        .iter()
        .all(|f| ["-p", "-f", "-v"].contains(&f.text.as_str()))
        && !tokens
            .iter()
            .any(|t| t.text.contains(['>', '<']) && !quiet.contains(&t.text.as_str()))
        && !known.contains(['$', '`', '*', '%', '(', '?', '[', '{'])
        // 상대 경로는 나눠서 옮겨 간 자리(`cd .git/fullops && cd rsi`)일 수 있다
        && (known.len() < dest.text.len()
            || known.starts_with('/')
            || known.get(1..2) == Some(":"))
        // 기록 폴더의 부모에서 상대 경로로 들어가는 꼴(`cd .git/fullops; cp … rsi/x`)
        && !known.split(['/', '\\']).any(|part| part.eq_ignore_ascii_case("rsi"))
        && !known.contains("..")
        && !rsi_record(&dest.text)
}

/// 읽기만 하는 명령인가: 읽기·옮기기 목록, 또는 제자리 고치기(`-i`·`--in-place`)가 없는 `sed`.
fn reads(name: &str, tokens: &[Token]) -> bool {
    let in_place = |t: &Token| {
        t.text.starts_with("--in-place")
            || (t.text.starts_with('-') && !t.text.starts_with("--") && t.text.contains('i'))
    };
    let runs = |t: &Token| t.text.contains(['`', '(']) && t.var;
    READS.contains(&name)
        || MOVES.contains(&name)
        || (name == "sed" && !tokens.iter().any(in_place))
        || (PLAIN_READS.contains(&name) && !tokens.iter().any(runs))
}

/// 명령의 이름(앞 대입과 제어 키워드를 뗀 첫 낱말).
fn head_name(tokens: &[Token]) -> Option<String> {
    tokens
        .iter()
        .find(|t| !is_assignment(t) && !KEYWORDS.contains(&t.text.as_str()))
        .map(|t| command_name(&t.text))
}

/// RSI 기록 폴더로 옮겨 간 뒤의 명령이 쓰는가: 출력 방향 바꾸기나, 읽기·옮기기가 아닌 명령.
pub(crate) fn writes_after_move(tokens: &[Token]) -> bool {
    let quiet = ["2>/dev/null", "2>&1", "2>$null"];
    let redirects = tokens
        .iter()
        .any(|t| t.text.contains('>') && !quiet.contains(&t.text.as_str()));
    let runs_more = tokens
        .iter()
        .any(|t| (t.text.contains(['`', '(']) && t.var) || t.text.contains("@{"));
    match head_name(tokens) {
        // 키워드나 대입뿐이다
        None => redirects || runs_more,
        Some(name) => {
            redirects || !(reads(&name, tokens) || (SHOWS.contains(&name.as_str()) && !runs_more))
        }
    }
}

/// 앞의 `NAME=value` 대입, 제어 키워드, 앞붙이 명령을 뗀 실제 명령의 이름(적힌 경로 그대로)과 인자.
/// 이름을 풀지 못하면(변수, 치환) 이름이 `None`이다. 대입뿐이면 바깥이 `None`이다.
pub(crate) fn actual<'a>(
    tokens: &'a [Token],
    vars: &BTreeMap<String, Option<String>>,
) -> Option<(Option<String>, &'a [Token])> {
    let mut rest = tokens;
    loop {
        let (first, args) = rest.split_first()?;
        if is_assignment(first) {
            rest = args;
            continue;
        }
        if args.first().is_some_and(|t| t.text == "=") {
            return None;
        }
        let Some(first) = resolve(first, vars) else {
            return Some((None, args));
        };
        let name = command_name(&first);
        if KEYWORDS.contains(&name.as_str()) {
            rest = args;
        } else if let Some((_, valued)) = PREFIXES.iter().find(|(p, _)| *p == name) {
            rest = after_options(args, valued);
            // `timeout <시간> 명령`의 시간
            if name == "timeout" {
                rest = rest.get(1..).unwrap_or_default();
            }
        } else {
            return Some((Some(first), args));
        }
    }
}

/// 셸 안의 셸(`bash -c`, `pwsh -Command`, `cmd /c`, `eval`, `iex`)이 돌리는 글과 그 방언.
pub(crate) fn inner(name: &str, args: &[Token], dialect: Dialect) -> Option<(String, Dialect)> {
    let any = |flags: &'static [&'static str]| {
        move |text: &str| flags.iter().any(|f| text.eq_ignore_ascii_case(f))
    };
    // `-c`, `-lc`, `-ec`처럼 `c`로 끝나는 짧은 옵션 묶음
    let dash_c = |text: &str| {
        text.strip_prefix('-')
            .is_some_and(|f| f.ends_with('c') && f.chars().all(|c| c.is_ascii_lowercase()))
    };
    match name {
        "bash" | "sh" | "zsh" | "dash" | "ksh" => {
            script(args, dash_c, false).map(|s| (s, Dialect::Bash))
        }
        "pwsh" | "powershell" => {
            script(args, any(&["-c", "-command"]), true).map(|s| (s, Dialect::PowerShell))
        }
        // cmd는 `\`가 경로 구분자라 PowerShell 방언으로 나눈다
        // Git Bash에서는 `//c`로 적는다
        "cmd" => {
            script(args, any(&["/c", "/k", "//c", "//k"]), true).map(|s| (s, Dialect::PowerShell))
        }
        "eval" => {
            let words: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
            Some((words.join(" "), dialect))
        }
        "invoke-expression" | "iex" => args
            .iter()
            .find(|t| !t.text.starts_with('-'))
            .map(|t| (t.text.clone(), Dialect::PowerShell)),
        _ => None,
    }
}

/// 명령 하나를 Intent로 옮긴다. 완벽한 셸 해석이 아니다: 놓치는 꼴은 통과한다.
fn command(tokens: &[Token], scope: Scope, out: &mut Vec<Intent>) {
    let Some((name, args)) = actual(tokens, scope.vars) else {
        return;
    };
    let Some(name) = name.map(|n| command_name(&n)) else {
        out.push(Intent::Unparsed);
        return;
    };
    if touches_rsi(&name, tokens, scope.vars) {
        out.push(Intent::RsiRecord);
    }
    if let Some((text, dialect)) = inner(&name, args, scope.dialect) {
        if scope.depth < DEPTH {
            out.extend(classify(&text, dialect, scope.orca_names, scope.depth + 1));
        } else {
            out.push(Intent::Other);
        }
        return;
    }
    match name.as_str() {
        // 매개변수 이름은 버리고 파일과 인자 목록(쉼표나 공백으로 나뉜다)을 한 명령으로 본다
        "start-process" | "saps" | "start" if scope.depth < DEPTH => {
            let words: Vec<Token> = args
                .iter()
                .filter(|t| !t.text.starts_with('-'))
                .flat_map(|t| {
                    let word = |w: &str| Token {
                        text: w.to_string(),
                        var: t.var,
                    };
                    t.text.split([',', ' ']).filter(|w| !w.is_empty()).map(word)
                })
                .collect();
            if words.is_empty() {
                out.push(Intent::Other);
            } else {
                let depth = scope.depth + 1;
                command(&words, Scope { depth, ..scope }, out);
            }
        }
        "orca" | "orca-dev" | "orca-ide" => out.extend(orca(args, scope.vars)),
        n if scope.orca_names.iter().any(|o| command_name(o) == n) => {
            out.extend(orca(args, scope.vars))
        }
        "git" => out.push(git(args)),
        "docker" | "podman" => out.push(container_prune(&name, args).unwrap_or(Intent::Other)),
        "rm" | "remove-item" | "ri" | "rmdir" | "rd" | "del" | "erase" => {
            out.push(recursive_remove(args).unwrap_or(Intent::Other))
        }
        "fullops" => {
            out.push(Intent::Fullops {
                sub: args.first().map(|t| t.text.clone()).unwrap_or_default(),
            });
            // 옵션 값 자리의 낱말까지 넓게 본다(`rsi --minutes 5 resume`도 같은 명령이다)
            let rsi = args.iter().position(|t| t.text == "rsi");
            if rsi.is_some_and(|at| args.iter().skip(at).any(|t| t.text == "resume")) {
                out.push(Intent::RsiResume);
            }
        }
        _ => out.push(Intent::Other),
    }
}

fn classify(line: &str, dialect: Dialect, orca_names: &[String], depth: u8) -> Vec<Intent> {
    let Some((commands, subs)) = split(line, dialect) else {
        return vec![Intent::Unparsed];
    };
    let vars = assignments(&commands);
    let scope = Scope {
        dialect,
        orca_names,
        vars: &vars,
        depth,
    };
    let mut out = Vec::new();
    // RSI 기록 폴더로 옮겨 가거나 그 목록을 도는(`for`) 뒤에는 상대 경로와 변수의 쓰기도 그 자리를 향한다
    let (mut moved, mut around) = (false, false);
    for tokens in &commands {
        command(tokens, scope, &mut out);
        if moved && writes_after_move(tokens) {
            out.push(Intent::RsiRecord);
        }
        // 도는 변수를 받은 치환(`cat "$(rm $f)"`)은 어느 파일을 고치는지 모른다
        if around
            && !subs.is_empty()
            && tokens
                .iter()
                .any(|t| t.text.contains("$(") || t.text.contains('`'))
        {
            out.push(Intent::RsiRecord);
        }
        if head_name(tokens).is_some_and(|n| n == "for" || MOVES.contains(&n.as_str()))
            && tokens.iter().any(|t| rsi_record(&outside_subs(&t.text)))
        {
            moved = true;
            around |= head_name(tokens).as_deref() == Some("for");
        }
    }
    if depth < DEPTH {
        for sub in &subs {
            out.extend(classify(sub, dialect, orca_names, depth + 1));
        }
    }
    out
}

/// 명령 문자열을 Intent 목록으로 나눈다. `orca_names`는 Orca 실행 파일로 볼 이름(`ORCA_CLI_COMMAND`의 파일 이름)이다.
pub fn classify_shell(command: &str, dialect: Dialect, orca_names: &[String]) -> Vec<Intent> {
    classify(command, dialect, orca_names, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{Bash, PowerShell};

    fn of(command: &str, dialect: Dialect) -> Vec<Intent> {
        classify_shell(command, dialect, &["C:/tools/fake-orca.exe".to_string()])
    }

    #[test]
    fn classifies_the_case_table() {
        let send = |chars| Intent::OrcaTerminalSend {
            chars,
            terminal: None,
        };
        let send_t = |chars| Intent::OrcaTerminalSend {
            chars,
            terminal: Some("t".to_string()),
        };
        let spec = |s: &str| Intent::OrcaTaskCreate {
            spec: Known::Yes(s.to_string()),
        };
        let check = |peek, run: Option<&str>| Intent::OrcaCheck {
            peek,
            run: run.map(str::to_string),
        };
        let fullops = |sub: &str| Intent::Fullops { sub: sub.into() };
        let add = |paths: &[&str], update| Intent::GitAdd {
            paths: paths.iter().map(|p| p.to_string()).collect(),
            update,
        };
        let cases: Vec<(&str, Dialect, Vec<Intent>)> = vec![
            ("ls -la", Bash, vec![Intent::Other]),
            (
                "orca orchestration worker-start --spec x",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "cd a && orca-dev orchestration worker-start --run r 2>&1 | tee log",
                Bash,
                vec![Intent::Other, Intent::OrcaWorkerStart, Intent::Other],
            ),
            (
                "FOO=1 orca orchestration worker-start",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "orca orchestration worker-start --help",
                Bash,
                vec![Intent::Other],
            ),
            (
                "fake-orca orchestration worker-start",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                r#"& "C:\Program Files\Orca\orca.exe" orchestration worker-start --spec x"#,
                PowerShell,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                r#"$o = 'C:\bin\orca.exe'; & $o orchestration worker-start"#,
                PowerShell,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "O=orca; $O orchestration worker-start",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "$UNKNOWN orchestration worker-start",
                Bash,
                vec![Intent::Unparsed],
            ),
            (
                r#"bash -lc "orca orchestration worker-start --spec x""#,
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                r#"pwsh -Command "orca orchestration dispatch --inject""#,
                Bash,
                vec![Intent::OrcaInject],
            ),
            (
                r#"cmd /c "orca orchestration check --run r1""#,
                PowerShell,
                vec![check(false, Some("r1"))],
            ),
            (
                "orca orchestration check --peek",
                Bash,
                vec![check(true, None)],
            ),
            (
                r#"orca orchestration task-create --spec "Task key: A-1""#,
                Bash,
                vec![spec("Task key: A-1")],
            ),
            (
                r#"S='Task key: A-1'; orca orchestration task-create --spec "$S""#,
                Bash,
                vec![spec("Task key: A-1")],
            ),
            (
                "orca orchestration task-create --spec-file s.txt",
                Bash,
                vec![Intent::OrcaTaskCreate {
                    spec: Known::Unknown("spec_file"),
                }],
            ),
            (
                r#"orca orchestration task-create --spec "$S""#,
                Bash,
                vec![Intent::OrcaTaskCreate {
                    spec: Known::Unknown("spec_var"),
                }],
            ),
            (
                "orca terminal send --terminal t --text '12345678901234567890'",
                Bash,
                vec![send_t(20)],
            ),
            (
                "orca terminal send --text=가나다 --enter",
                Bash,
                vec![send(3)],
            ),
            ("orca terminal send --enter", Bash, vec![send(0)]),
            (
                r#"& orca.exe terminal send --text "inbox/to_dev.md 를 읽어 주세요" --enter"#,
                PowerShell,
                vec![send(24), Intent::OrcaInject],
            ),
            (
                "git commit -m msg",
                Bash,
                vec![Intent::GitCommit { all: false }],
            ),
            (
                "git -C sub -c user.name=x commit -am msg",
                Bash,
                vec![Intent::GitCommit { all: true }],
            ),
            (
                "git commit --amend",
                Bash,
                vec![Intent::GitCommit { all: false }],
            ),
            (
                "git add -A; git commit --all",
                Bash,
                vec![add(&[":/"], false), Intent::GitCommit { all: true }],
            ),
            (
                "git add -u src/a.png -- -x.png && git commit -m x",
                Bash,
                vec![
                    add(&["src/a.png", "-x.png"], true),
                    Intent::GitCommit { all: false },
                ],
            ),
            ("git -C sub add a.png", Bash, vec![add(&[":/"], false)]),
            ("git stage --all", Bash, vec![add(&[":/"], false)]),
            (
                "git add --pathspec-from-file=l.txt",
                Bash,
                vec![add(&[":/"], false)],
            ),
            ("D=.fullops; git add $D", Bash, vec![add(&[":/"], false)]),
            (
                r#"git add "$(git rev-parse --show-toplevel)""#,
                Bash,
                vec![add(&[":/"], false), Intent::Other],
            ),
            ("git add %D%", PowerShell, vec![add(&[":/"], false)]),
            ("git add -u", Bash, vec![add(&[], true)]),
            ("git add src", Bash, vec![add(&["src"], false)]),
            (
                "orca orchestration dispatch --task t --to term",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "orca orchestration dispatch --task t --to term --dry-run",
                Bash,
                vec![Intent::Other],
            ),
            (
                "orca --json orchestration dispatch --task t --to term",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "orca orchestration --json worker-start --run r --spec x",
                Bash,
                vec![Intent::OrcaWorkerStart],
            ),
            (
                "orca --json terminal send --terminal t --text 'inbox/to_dev.md'",
                Bash,
                vec![send_t(15), Intent::OrcaInject],
            ),
            (
                "orca worktree create --name orchestration",
                Bash,
                vec![Intent::Other],
            ),
            ("git status", Bash, vec![Intent::Other]),
            (
                "fullops dispatch A-1 --role dev",
                Bash,
                vec![fullops("dispatch")],
            ),
            (
                r#"C:\Users\a\.fullops\bin\fullops.exe doctor"#,
                PowerShell,
                vec![fullops("doctor")],
            ),
            (
                "echo 'orca orchestration worker-start'",
                Bash,
                vec![Intent::Other],
            ),
            (
                "cat <<EOF > a.txt\norca orchestration worker-start\nEOF\nfullops status",
                Bash,
                vec![Intent::Other, fullops("status")],
            ),
            (
                "$t = @'\norca orchestration worker-start\n'@\nfullops why",
                PowerShell,
                vec![fullops("why")],
            ),
            ("echo \"unterminated", Bash, vec![Intent::Unparsed]),
            (
                "# orca orchestration worker-start\nls",
                Bash,
                vec![Intent::Other],
            ),
            (
                "echo a\\ b; orca orchestration worker-start",
                Bash,
                vec![Intent::Other, Intent::OrcaWorkerStart],
            ),
        ];
        for (command, dialect, expected) in cases {
            assert_eq!(of(command, dialect), expected, "{dialect:?}: {command}");
        }
    }

    /// 감싼 꼴(서브셸, 제어 키워드, 앞붙이 명령, 명령 치환, 중첩 셸)도 같은 Intent가 된다.
    #[test]
    fn sees_through_wrappers() {
        let bash = [
            "(orca orchestration worker-start --spec x)",
            "{ orca orchestration worker-start; }",
            "if true; then orca orchestration worker-start; fi",
            "while true; do orca orchestration worker-start; done",
            "true || ! orca orchestration worker-start",
            "f() { orca orchestration worker-start; }; f",
            "env orca orchestration worker-start",
            "env -u HOME ORCA_X=1 orca orchestration worker-start",
            "command orca orchestration worker-start",
            "exec orca orchestration worker-start",
            "nohup orca orchestration worker-start &",
            "time -p orca orchestration worker-start",
            "sudo -u dev -E orca orchestration worker-start",
            "echo x | xargs -n 1 orca orchestration worker-start",
            "timeout -k 5 60 orca orchestration worker-start",
            "echo $(orca orchestration worker-start)",
            "x=`orca orchestration worker-start`",
            "echo \"started: $(orca orchestration worker-start)\"",
            "git commit -m \"run `orca orchestration worker-start`\"",
            "sh -ec 'orca orchestration worker-start'",
            "bash -c \"bash -c 'orca orchestration worker-start'\"",
            "eval \"orca orchestration worker-start\"",
            "/usr/local/bin/orca orchestration worker-start",
        ];
        let powershell = [
            "Start-Process orca -ArgumentList 'orchestration','worker-start'",
            "Start-Process -FilePath orca.exe -ArgumentList \"orchestration worker-start --spec x\" -Wait",
            "Invoke-Expression 'orca orchestration worker-start'",
            "iex \"orca orchestration worker-start\"",
            "& { orca orchestration worker-start }",
            "& {orca orchestration worker-start}",
            "if ($true) { & orca orchestration worker-start }",
            "$out = $(orca orchestration worker-start)",
            "Write-Host \"$(orca orchestration worker-start)\"",
            "orca.ps1 orchestration worker-start",
            "orca.cmd orchestration worker-start",
            r"& 'C:\Program Files\Orca\bin\orca.cmd' orchestration worker-start",
            "cmd /c orca orchestration worker-start",
            "pwsh -NoProfile -Command orca orchestration worker-start",
        ];
        for (commands, dialect) in [(&bash[..], Bash), (&powershell[..], PowerShell)] {
            for command in commands {
                assert!(
                    of(command, dialect).contains(&Intent::OrcaWorkerStart),
                    "{dialect:?}: {command} -> {:?}",
                    of(command, dialect)
                );
            }
        }
        // 터미널 주입도 같다
        assert!(
            of(
                "(orca terminal send --terminal t --text 'read .fullops/inbox/to_dev.md')",
                Bash
            )
            .contains(&Intent::OrcaInject)
        );
    }

    /// 명령이 글로만 들어 있으면 걸리지 않는다(과잉 차단 방지).
    #[test]
    fn leaves_plain_text_alone() {
        let hit = |i: &Intent| {
            matches!(
                i,
                Intent::OrcaWorkerStart | Intent::OrcaInject | Intent::OrcaTerminalSend { .. }
            )
        };
        let bash = [
            "echo 'orca orchestration worker-start'",
            "echo \"orca orchestration worker-start (금지)\"",
            "echo orca orchestration worker-start",
            "grep -rn 'orca orchestration worker-start' docs",
            "rg \"orca terminal send --text inbox/to_\" crates",
            "git commit -m \"fix(hook): orca orchestration worker-start 막기\"",
            "git commit -m 'T-01: `orca orchestration worker-start` 거부'",
            "git commit -m \"T-01: \\`orca orchestration worker-start\\` 거부\"",
            "git log --grep='orca orchestration worker-start' | head -5",
            "cat <<'EOF' > notes.md\n`orca orchestration worker-start`는 쓰지 않는다\n$(orca orchestration worker-start)\nEOF",
            "printf '%s\\n' '(orca orchestration worker-start)' '{ orca orchestration worker-start; }'",
            "command -v orca",
            "env | grep ORCA",
            "sudo echo 'orca orchestration worker-start'",
            "timeout 60 echo orca orchestration worker-start",
            "bash -c \"echo 'orca orchestration worker-start'\"",
            "test -f x && echo \"$(cat x) orca orchestration worker-start\"",
            // 커밋 글을 here-doc으로 넘기는 흔한 꼴: 본문의 괄호·따옴표·백틱은 글이다
            "git commit -m \"$(cat <<'EOF'\n1) 첫째 2) 둘째: `orca orchestration worker-start`를 막는다\n\"따옴표\" $(orca orchestration worker-start)\nEOF\n)\"",
            "echo \"$((1<<2)) orca orchestration worker-start\"",
            "# (orca orchestration worker-start)\nls",
        ];
        let powershell = [
            "Write-Host 'orca orchestration worker-start'",
            "Write-Host \"orca orchestration worker-start (금지)\"",
            "Select-String -Path docs/*.md -Pattern 'orca orchestration worker-start'",
            "git commit -m \"fix(hook): orca orchestration worker-start 막기\"",
            "$t = @'\n(orca orchestration worker-start)\n'@\nSet-Content notes.md $t",
            "Get-Command orca | ForEach-Object { $_.Source }",
            "Start-Process notepad 'orca orchestration worker-start'",
            "if (Test-Path x) { Write-Host 'orca orchestration worker-start' }",
        ];
        for (commands, dialect) in [(&bash[..], Bash), (&powershell[..], PowerShell)] {
            for command in commands {
                let got = of(command, dialect);
                assert!(!got.iter().any(hit), "{dialect:?}: {command} -> {got:?}");
            }
        }
    }

    #[test]
    fn commit_all_reads_only_flags_before_a_value() {
        let all = |command: &str| of(command, Bash) == vec![Intent::GitCommit { all: true }];
        for command in ["git commit -a", "git commit -qam msg", "git commit -m x -a"] {
            assert!(all(command), "{command}");
        }
        for command in [
            "git commit -mall",
            "git commit -mfeat",
            "git commit -m\"add a\"",
            "git commit -uall -m x",
            "git commit -Fa.txt",
        ] {
            assert!(!all(command), "{command}");
        }
    }

    #[test]
    fn marks_rsi_brake_release_and_record_writes() {
        let has = |command: &str, dialect, intent: Intent| of(command, dialect).contains(&intent);
        // 브레이크를 푸는 명령: 경로로 부르거나 옵션을 앞에 두거나 셸에 넘겨도 같다
        for command in [
            "fullops rsi resume",
            "./target/debug/fullops.exe --repo . rsi resume --json",
            "fullops rsi --minutes 5 resume",
            "cd repo && bash -lc 'fullops rsi resume'",
        ] {
            assert!(has(command, Bash, Intent::RsiResume), "{command}");
        }
        for command in [
            "fullops rsi pause --minutes 30 --reason limit",
            "fullops rsi set RSI-1 --status dropped --note \"resume 뒤에 다시 본다\"",
            "fullops resume A-1",
            "echo fullops rsi resume",
        ] {
            assert!(!has(command, Bash, Intent::RsiResume), "{command}");
        }
        // 기록 폴더를 가리키는 쓰기: 방향 바꾸기, 쓰는 명령, 폴더로 옮겨 가기, 해석기의 스크립트
        let bash = [
            "echo '{}' >> .git/fullops/rsi/ledger.jsonl",
            "cat x > \"$(git rev-parse --git-common-dir)/fullops/rsi/ledger.jsonl\"",
            "cat x 1>.git/fullops/rsi/ledger.head",
            "sed -i 's/pause/x/' /repo/.git/fullops/rsi/ledger.jsonl",
            "rm -f ../.git/fullops/rsi/lessons.md",
            "cd .git/fullops/rsi && truncate -s 0 ledger.jsonl",
            "cat a | tee .git/fullops/rsi/lessons-archive.md",
            "python -c \"open('.git/fullops/rsi/ledger.jsonl', 'a').write('x')\"",
            "bash -c 'echo x >> .git/fullops/rsi/ledger.jsonl'",
        ];
        for command in bash {
            assert!(has(command, Bash, Intent::RsiRecord), "{command}");
        }
        for command in [
            "Add-Content -Path .git\\fullops\\rsi\\ledger.jsonl -Value x",
            "Remove-Item C:\\repo\\.git\\FullOps\\RSI\\ledger.jsonl",
        ] {
            assert!(has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
        // 읽기와, 경로를 글로만 적은 명령은 그대로 둔다
        for command in [
            "cat .git/fullops/rsi/ledger.jsonl | tail -3",
            "tail -n 5 .git/fullops/rsi/ledger.jsonl 2>/dev/null",
            "git commit -m \"레저는 .git/fullops/rsi/ledger.jsonl 에 둔다\"",
            // 명령 치환 안 here-doc의 글(커밋 메시지, PR 본문)
            "git commit -m \"$(cat <<'EOF'\n레저 .git/fullops/rsi/ledger.jsonl\nEOF\n)\"",
            "gh pr create --body \"$(cat <<'EOF'\n`.git/fullops/rsi/ledger.head`를 더한다\nEOF\n)\"",
            "grep -rn fullops/rsi docs",
            "cargo test -p fullops --bin fullops rsi",
            "ls plugin/skills/fullops-rsi crates/fullops/src/cmd/rsi.rs",
            // 이름이 rsi인 워크트리(레포 이름 fullops 아래): 레저 자리가 아니다
            "cargo fmt --manifest-path C:/Users/shin/orca/workspaces/fullops/rsi/Cargo.toml",
            "rm -rf C:\\Users\\shin\\orca\\workspaces\\fullops\\rsi\\target",
            // 레포 안 회차 기록 폴더(`.fullops/rsi/cycles`): 레저 자리가 아니다
            "git add .fullops/rsi/cycles/2026-12-09-01.md",
            "rm C:/repo/.fullops/rsi/cycles/2026-12-09-01.md",
            // 읽기만 하는 sed, 기록 폴더 밖으로 가는 방향 바꾸기
            "sed -n '294,298p' .git/fullops/rsi/ledger.jsonl | cut -c1-200",
            "grep x .git/fullops/rsi/ledger.jsonl > /tmp/scratch/out.txt",
            "{ grep x .git/fullops/rsi/ledger.jsonl; head -3 .git/fullops/rsi/lessons.md; } > C:/tmp/out.txt",
            // 기록 폴더로 옮겨 간 뒤의 읽기
            "cd D:/w/jevpet/.git/fullops/rsi/records && cat 2026-12-09-05.md | head -80",
            "cd .git/fullops/rsi && ls records; cat lessons.md | head -20",
            // KnowsLink에서 막힌 읽기
            "cd .git/fullops/rsi && ls; grep -c . ledger.jsonl",
            "d=$(git rev-parse --git-common-dir)/fullops/rsi; ls $d; grep -rl RSI-50 $d",
            "ls .git/fullops/rsi; grep -rl RSI-50 .git/fullops/rsi",
            // 실제로 헛막힌 읽기: 기록을 도는 반복, 글 다듬기, 밖으로 뜬 사본
            "cd D:/w/app/.git/fullops/rsi && ls records; for f in records/*; do echo \"== $f\"; grep -E \"^(- )?(요약|next)|^## \" $f | head -8; done 2>/dev/null | head -60; cat lessons.md | head -20",
            "cd /d/w/app/.git/fullops/rsi && ls; grep -c . ledger.jsonl; grep -i 'idle\\|gate' ledger.jsonl | cut -c1-500 | head",
            "cd D:/w/app/.git/fullops/rsi/records && grep -h '^at:' *.md | tr '\\n' ' '; echo; grep -l done *.md | head",
            "for f in .git/fullops/rsi/records/*; do head -3 $f; done",
            "cp \"$(git rev-parse --git-common-dir)/fullops/rsi/ledger.jsonl\" \"$TEMP/ledger-before.jsonl\"",
            // 파일로 쓰는 옵션이 없는 읽기
            "jq -r .id .git/fullops/rsi/ledger.jsonl | sort | uniq -c",
            "nl .git/fullops/rsi/lessons.md | head; tac .git/fullops/rsi/ledger.jsonl | cut -c1-80",
        ] {
            assert!(!has(command, Bash, Intent::RsiRecord), "{command}");
        }
        for command in [
            "$g = git rev-parse --git-common-dir; Get-ChildItem \"$g/fullops/rsi\" -ErrorAction SilentlyContinue | Select-Object Name, Length",
            "Get-Content .git\\fullops\\rsi\\lessons.md",
        ] {
            assert!(!has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
        for command in [
            "Set-Content .git\\fullops\\rsi\\lessons.md x",
            "Get-Content a | Out-File .git\\fullops\\rsi\\lessons.md",
        ] {
            assert!(has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
        for command in [
            "cd .git/fullops/rsi && echo x > lessons.md",
            // 새로 읽기로 보는 꼴에 숨은 쓰기
            "for f in .git/fullops/rsi/records/*; do rm $f; done",
            "for f in .git/fullops/rsi/records/*; do echo x > $f; done",
            "cd .git/fullops/rsi && for f in *; do sed -i s/a/b/ $f; done",
            "cd .git/fullops/rsi && echo \"$(rm ledger.jsonl)\"",
            "cd .git/fullops/rsi && if true; then rm ledger.jsonl; fi",
            "echo .git/fullops/rsi/ledger.jsonl | xargs rm",
            "find .git/fullops/rsi -name '*.md' -delete",
            "find .git/fullops/rsi -name '*.md' | xargs rm",
            "rm $(find .git/fullops/rsi -type f)",
            "du -a .git/fullops/rsi | cut -f2 | xargs rm",
            "sha256sum .git/fullops/rsi/* | awk '{print $2}' | xargs rm",
            "for f in $(find .git/fullops/rsi -name '*.md'); do rm $f; done",
            "find .git/fullops/rsi -type f | while read f; do sed -i s/a/b/ $f; done",
            "cd .git/fullops/rsi && jq -r \"$(rm ledger.jsonl)\" x",
            "jq . a.json > .git/fullops/rsi/ledger.jsonl",
            "sort -o .git/fullops/rsi/ledger.jsonl a",
            "uniq a .git/fullops/rsi/ledger.jsonl",
            "python read.py .git/fullops/rsi/ledger.jsonl",
            "cp /tmp/x .git/fullops/rsi/ledger.jsonl",
            "cp .git/fullops/rsi/a .git/fullops/rsi/ledger.jsonl > /tmp/o",
            "cp -t .git/fullops/rsi /tmp/a /tmp/b",
            "cp .git/fullops/rsi/ledger.jsonl $d/x",
            "time for f in .git/fullops/rsi/records/*; do rm $f; done",
            "cp .git/fullops/rsi/a /r/.git/fullops/rs?/ledger.jsonl",
            "cd .git/fullops && cd rsi && cp /b/.git/fullops/rsi/ledger.jsonl .",
            "cp -r /tmp/b/.git/fullops/rsi .git/fullops",
            "TEMP=.git/fullops/rsi; cp .git/fullops/rsi/a $TEMP/ledger.jsonl",
            "cp /b/.git/fullops/rsi/ledger.jsonl rsi/ledger.jsonl",
            "for f in .git/fullops/rsi/records/*; do cat \"$(rm $f)\"; done",
            "cp -l .git/fullops/rsi/ledger.jsonl /tmp/x",
            "cd .git/fullops/rsi && cp /tmp/x ledger.jsonl",
            "cd .git/fullops/rsi && python -c \"print(1)\"",
            "cd .git/fullops/rsi && mv lessons.md old.md",
            "cd .git/fullops/rsi && cat a | tee lessons.md",
            "sed -i.bak 's/a/b/' .git/fullops/rsi/ledger.jsonl",
            "sed --in-place 's/a/b/' .git/fullops/rsi/ledger.jsonl",
            "grep x a.txt > .git/fullops/rsi/ledger.jsonl",
            // 명령 치환 뒤에 붙은 기록 경로가 방향 바꾸기의 대상이면 여전히 쓰기다
            "echo x > $(git rev-parse --git-common-dir)/fullops/rsi/lessons.md",
            "echo x >> $(git rev-parse --git-common-dir)/fullops/rsi/ledger.jsonl",
            "d=$(git rev-parse --git-common-dir)/fullops/rsi; echo x > .git/fullops/rsi/lessons.md",
        ] {
            assert!(has(command, Bash, Intent::RsiRecord), "{command}");
        }
        for command in [
            "Get-Content a | Out-File -FilePath \"$(git rev-parse --git-common-dir)/fullops/rsi/lessons.md\"",
            "Get-Content a | Out-File -FilePath .git\\fullops\\rsi\\lessons.md",
            "echo x > $(git rev-parse --git-common-dir)/fullops/rsi/lessons.md",
        ] {
            assert!(has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
        // 편집 대상 경로 판정도 같은 함수다
        assert!(rsi_record("C:\\repo\\.git\\fullops\\rsi\\ledger.jsonl"));
        assert!(rsi_record("/srv/proj.git/fullops/rsi/lessons.md"));
        assert!(!rsi_record(
            "C:/Users/shin/orca/workspaces/fullops/rsi/src/main.rs"
        ));
        assert!(!rsi_record("/home/u/fullops/rsi"));
    }

    #[test]
    fn marks_destructive_cleanup() {
        let scoped = |what: &str| Intent::Cleanup {
            what: what.into(),
            paths: Vec::new(),
        };
        let at = |what: &str, paths: &[&str]| Intent::Cleanup {
            what: what.into(),
            paths: paths.iter().map(|p| p.to_string()).collect(),
        };
        let cases: Vec<(&str, Dialect, Vec<Intent>)> = vec![
            (
                "docker volume prune -f",
                Bash,
                vec![scoped("docker volume prune")],
            ),
            (
                "sudo docker system prune -af --volumes",
                Bash,
                vec![scoped("docker system prune")],
            ),
            (
                "podman image prune -a",
                Bash,
                vec![scoped("podman image prune -a")],
            ),
            ("docker image prune", Bash, vec![Intent::Other]),
            (
                "docker volume prune --filter label=proj",
                Bash,
                vec![Intent::Other],
            ),
            ("docker volume rm proj_data", Bash, vec![Intent::Other]),
            (
                "rm -rf ../other target",
                Bash,
                vec![at("재귀 삭제", &["../other", "target"])],
            ),
            ("rm -f a.txt", Bash, vec![Intent::Other]),
            (
                "Remove-Item -Recurse -Force C:\\x",
                PowerShell,
                vec![at("재귀 삭제", &["C:\\x"])],
            ),
            ("Remove-Item -Force a.txt", PowerShell, vec![Intent::Other]),
            (
                "git -C ../other clean -fdx",
                Bash,
                vec![at("git clean", &["../other"])],
            ),
            ("git clean -fdx", Bash, vec![Intent::Other]),
            ("git clean -n -d /x", Bash, vec![Intent::Other]),
            (
                "git clean -fd -e keep /x",
                Bash,
                vec![at("git clean", &["/x"])],
            ),
        ];
        for (command, dialect, expected) in cases {
            assert_eq!(of(command, dialect), expected, "{command}");
        }
    }

    #[test]
    fn marks_risky_git() {
        let risk = |what: &str| vec![Intent::GitRisk { what: what.into() }];
        for (command, expected) in [
            ("git push --force origin x", risk("git push --force")),
            ("git push -fu origin x", risk("git push --force")),
            ("git push --force-with-lease", risk("git push --force")),
            ("git push origin +main", risk("git push +<ref>")),
            ("git -C .. reset --hard HEAD~1", risk("git reset --hard")),
            ("git branch -D old", risk("git branch -D")),
            ("git branch --delete --force old", risk("git branch -D")),
            ("git push -u origin x", vec![Intent::Other]),
            ("git reset --soft HEAD~1", vec![Intent::Other]),
            ("git branch -d old", vec![Intent::Other]),
        ] {
            assert_eq!(of(command, Bash), expected, "{command}");
        }
    }

    /// KnowsLink RSI-101: PowerShell에서 git으로 계산한 경로(괄호 하위 식)의 회차 기록을 읽는 명령은 쓰기가 아니다. 같은 경로로 쓰면 여전히 쓰기다.
    #[test]
    fn powershell_reads_a_computed_rsi_path() {
        let has = |command: &str, dialect, intent: Intent| of(command, dialect).contains(&intent);
        for command in [
            "Get-ChildItem (Join-Path (git rev-parse --git-common-dir) 'fullops/rsi/records') | Select-Object -Last 2 -ExpandProperty Name",
            "Get-Content (Join-Path (git rev-parse --git-common-dir) 'fullops/rsi/lessons.md') -TotalCount 20",
        ] {
            assert!(!has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
        for command in [
            "Set-Content (Join-Path (git rev-parse --git-common-dir) 'fullops/rsi/lessons.md') x",
            "Get-Content a | Out-File (Join-Path (git rev-parse --git-common-dir) 'fullops/rsi/lessons.md')",
            "Remove-Item (Join-Path (git rev-parse --git-common-dir) 'fullops/rsi/records')",
        ] {
            assert!(has(command, PowerShell, Intent::RsiRecord), "{command}");
        }
    }
}
