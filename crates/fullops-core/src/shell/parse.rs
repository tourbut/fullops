//! 셸 명령 글을 명령과 토큰으로 나눈다: 따옴표, here-doc, 명령 치환, 묶음, 파이프.

use super::is_assignment;
use crate::model::Dialect;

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
