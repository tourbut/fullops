//! 셸 명령에 적힌 경로와 변수를 읽는다: 치환을 와일드카드로 바꾸고, 어디인지 모르는 경로와 임시 폴더를 가린다.

use crate::rules::approval::wild;

/// 풀지 못한 변수와 치환, 셸의 다른 와일드카드를 `*`로 바꾼 글.
pub(super) fn loose(text: &str) -> String {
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
pub(super) fn like(part: &str, name: &str) -> Option<bool> {
    let stem = part.trim_end_matches(".jsonl").trim_end_matches(".json");
    let letters = stem.chars().filter(|c| *c != '*').count();
    wild(part, name).then_some(part == name || letters >= 3)
}

/// 풀지 못한 변수나 치환으로 시작해 어디인지 모르는 경로인가.
pub(super) fn unknown(path: &str) -> bool {
    path == "?" || path.starts_with("?/") || path.starts_with(['$', '`', '%'])
}

/// 임시 폴더 마디의 수. 작업 폴더보다 깊은 임시 폴더의 기록은 시험이 만든 것이다.
pub(super) fn temps(path: &str) -> usize {
    path.split('/')
        .filter(|p| ["tmp", "temp"].contains(p))
        .count()
}

/// `a/../b`를 `b`로 줄인다. 치환이 든 글은 그대로 둔다.
pub(super) fn tidy(path: &str) -> String {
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
pub(super) fn variable(word: &str) -> Option<(&str, &str)> {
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
pub(super) fn token(text: &str, whole: bool) -> String {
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
pub(super) fn outside(text: &str, root: &str) -> bool {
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
