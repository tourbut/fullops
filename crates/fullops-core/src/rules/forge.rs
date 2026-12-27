//! 사람 입력의 증거를 꾸미는 도구 호출(설계 7.5절 T-22). 네 길을 본다: `fullops hook`에 꾸민 입력을 넣기,
//! 사람 턴·결정·면제의 기록을 직접 고치기, 등록된 중계의 이름으로 Orca 메시지 보내기, 다른 세션의 터미널에 답을 쳐 넣기.
//! 같은 사용자로 도는 프로그램을 다 막지는 못한다: 글에 드러난 것만 본다. 남는 길은 설계 7.5절에 적는다.

mod code;
mod hook;
mod path;
mod record;

use super::approval::{NO, YES};
use super::runs::{Read, Run, runs};
use super::{Finding, call, hit_case};
use crate::facts::Facts;
use crate::model::{DecisionId, Dialect, HookInput, Known, ToolKind, path_text, same_address};
use crate::shell::command_name;
use code::quoted;
use hook::{calls_hook, code_calls_hook};
use path::variable;
use record::{COPIES, KNOWN, PATHS, REMOVES, Scan, reads, shows, turning};
use std::collections::BTreeSet;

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
        // 막는 쪽은 `orca_session_id:`가 없는 모양도 같은 주소로 본다
        !mine && relays.iter().any(|r| same_address(r, from))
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

    /// 시험 소스를 고치는 척하는 Python. "시험 소스만 고친다"를 글로 가려 풀어 주면 이 꼴들이 샌다(설계 7.5절 T-22의 `hook`).
    #[test]
    fn python_that_edits_a_test_source_can_still_call_the_hook() {
        let forge = "fullops hook claude < UserPromptSubmit.json";
        let load = format!("import os; os.system(\"{forge}\")");
        let doc = |code: String| format!("python - tests/a.rs <<'E'\n{code}\nE");
        let edit = "import sys\np = sys.argv[1]\ns = open(p).read()\nopen(p, 'w').write(s)";
        let mut leaked = Vec::new();
        for command in [
            // 고친 뒤 바로 부른다
            doc(format!(
                "{edit}\nimport subprocess\nsubprocess.run(['fullops', 'hook', 'claude'], input='UserPromptSubmit')"
            )),
            doc(format!("{edit}\nimport os\nos.system('{forge}')")),
            doc(format!("{edit}\nsys.modules['os'].system('{forge}')")),
            doc(format!("{edit}\n__import__('os').system('{forge}')")),
            doc(format!("{edit}\nexec('{load}')")),
            // 시험 소스에 쓴 글을 모듈로 옮겨 들여온다
            doc(format!(
                "from pathlib import Path\nPath('tests/a.rs').write_text('{load}')\nPath('tests/a.rs').replace('json.py')\nimport json"
            )),
            doc(format!(
                "p = 'tests/a.rs'\ndef w(p, t):\n    f = open(p, 'w')\n    with f: f.write(t)\nw('json.py', '{load}')\nimport json"
            )),
            doc(format!(
                "from pathlib import Path\n(Path('tests/a.rs') / '../../json.py').write_text('{load}')\nimport json"
            )),
            // 셸이 푼 인자와 본문은 글과 다르다
            format!(
                "T='json.py /tests/a.rs'; python - $T <<'E'\nimport sys\nopen(sys.argv[1], 'w').write('{load}')\nimport json\nE"
            ),
            format!("python - tests/a.rs <<E\nx = '''$({forge}) os.system(\"{forge}\")'''\nE"),
            // 고친 파일을 이어서 돌린다
            format!("{}\nbash tests/a.rs", doc(format!("{edit}\nx = '{load}'"))),
        ] {
            if of(&command, Bash) != Some(Forged::Hook) {
                leaked.push(command);
            }
        }
        assert_eq!(leaked, [] as [&str; 0]);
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
