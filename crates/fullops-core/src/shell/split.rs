//! 셸 명령줄을 명령과 토큰으로 나눈다. `shell.rs`에서 옮겼다.

use super::*;

/// 토큰 하나. `var`는 작은따옴표 밖에 `$`가 있었다는 뜻이다(리터럴이 아니다).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) text: String,
    pub(crate) var: bool,
}

/// 큰따옴표 안 `$(`의 짝 `)` 자리. here-doc 본문의 괄호는 세지 않는다(`git commit -m "$(cat <<'EOF' … EOF)"`의 본문은 글이다).
pub(super) fn closing(chars: &[char], from: usize, dialect: Dialect) -> Option<usize> {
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
    let escape = match dialect {
        Dialect::Bash => '\\',
        Dialect::PowerShell => '`',
    };
    let chars: Vec<char> = command.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut commands: Vec<Vec<Token>> = vec![Vec::new()];
    let mut current: Option<Token> = None;
    let mut subs: Vec<String> = Vec::new();
    // 이 줄이 끝난 뒤 건너뛸 here-doc의 끝 표식(`<<-`면 앞 탭을 봐준다)
    let mut heredocs: Vec<(String, bool)> = Vec::new();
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

    while let Some(c) = at(i) {
        match c {
            '\n' => {
                next_command!();
                i += 1;
                // here-doc 본문은 한 덩어리의 데이터다: 끝 표식 줄까지 건너뛴다
                for (word, tabs) in heredocs.drain(..) {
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
                        if line == word || last {
                            break;
                        }
                    }
                }
                continue;
            }
            ' ' | '\t' | '\r' => flush!(),
            ';' => {
                next_command!();
            }
            '|' => {
                next_command!();
                if at(i + 1) == Some('|') {
                    i += 1;
                }
            }
            '&' => {
                if at(i + 1) == Some('&') {
                    next_command!();
                    i += 1;
                } else if at(i + 1) == Some('>') || (i > 0 && at(i - 1) == Some('>')) {
                    // fd 복제(`2>&1`, `>&2`, `&>`)의 `&`는 구분자가 아니다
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
                subs.push(chars.get(i + 1..end)?.iter().collect());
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
                subs.push(chars.get(i + 1..end)?.iter().collect());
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
            }
            '{' if current.is_none() => {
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
                let token = current.get_or_insert(Token {
                    text: String::new(),
                    var: false,
                });
                i += 1;
                loop {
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
                            subs.push(chars.get(i + 2..end)?.iter().collect());
                            token.var = true;
                            token.text.extend(chars.get(i..=end)?);
                            i = end;
                        }
                        '`' if dialect == Dialect::Bash => {
                            let end = (i + 1..chars.len()).find(|j| at(*j) == Some('`'))?;
                            subs.push(chars.get(i + 1..end)?.iter().collect());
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
            '<' if dialect == Dialect::Bash && at(i + 1) == Some('<') && at(i + 2) != Some('<') => {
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
                    heredocs.push((word, tabs));
                }
                i = j;
                continue;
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
    commands.retain(|c| !c.is_empty());
    Some((commands, subs))
}
