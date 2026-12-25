//! 해석기의 글(`python -c`, `node -e`)을 문장으로 나누고, 파일을 여는 꼴과 쓰는 꼴을 찾는다.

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
pub(super) const FLAGS: [&str; 7] = [
    "]::append",
    "]::create",
    "]::truncate",
    "]::readwrite",
    "o_append",
    "o_wronly",
    "o_rdwr",
];
pub(super) const WRITES: [&str; 12] = [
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
pub(super) const OWN: [&str; 2] = ["write_text", "write_bytes"];
pub(super) const INTO: [&str; 14] = [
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
pub(super) const COPYING: [&str; 5] =
    ["copyfile", "shutil.copy", "copytree(", "cpsync(", "::copy("];
/// 셸 명령을 부르는 함수.
pub(super) const CALLS: [&str; 9] = [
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

/// 해석기의 글을 나눈 문장들. 괄호가 닫히지 않은 줄은 다음 줄과 잇는다.
pub(super) fn statements(code: &str) -> Vec<String> {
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
pub(super) fn defines(st: &str) -> bool {
    let st = st.trim_start().trim_start_matches("async ");
    st.starts_with("def ") || st.starts_with("function ")
}

/// 파일을 고치는 함수를 부르는 꼴(`이름(`)들: 정한 줄부터 들여쓴 줄이 끝날 때까지 본다.
pub(super) fn writers(list: &[String]) -> Vec<String> {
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
pub(super) fn mode(text: &str) -> bool {
    let short = (1..=3).contains(&text.len()) && text.chars().all(|c| "rwaxbt+".contains(c));
    (short && text.contains(['w', 'a', 'x', '+']) && text != "+") || MODES.contains(&text)
}

/// 글 속의 따옴표로 묶은 것들.
pub(super) fn quoted(text: &str) -> Vec<String> {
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
pub(super) fn opened(st: &str) -> Vec<&str> {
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
pub(super) fn literal(st: &str, name: &str) -> bool {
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
