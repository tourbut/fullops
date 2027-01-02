//! 진행 중인 백그라운드 명령이 끝이 있는 결과(시험, 빌드, 검사, CI, 폴링)를 기다리는 것인가. X-01과 X-03이 헛막지 않는 근거다.
//! 모르는 것이 하나라도 있으면 아니라고 답한다: 개발 서버, `tail -f`, 모르는 스크립트는 끝나지 않을 수 있다.
//! 글만 보고는 끝나는지 다 가릴 수 없다(영영 생기지 않을 파일을 기다리는 반복). 그래서 `WAIT_LIMIT`이 모든 명령에 함께 걸린다.

use crate::model::Dialect;
use crate::shell::{
    KEYWORDS, PREFIXES, Token, after_options, command_name, is_assignment, script, split, var_name,
};

/// 명령 하나를 결과 대기로 봐주는 시간(초). fullops가 그 작업을 처음 본 Stop부터 센다(호스트는 시작 시각을 주지 않는다).
/// 2026-11~12의 세션 기록에서 끝까지 돈 백그라운드 명령 가운데 결과 대기는 p99 38분, 가장 긴 것이 55분(CI 폴링)이다.
pub const WAIT_LIMIT: i64 = 60 * 60;

/// 결과를 내지 않지만 스스로 끝나는 조각.
const SMALL: &[&str] = &[
    "cd",
    "pushd",
    "popd",
    "set-location",
    "echo",
    "printf",
    "write-output",
    "write-host",
    "cat",
    "head",
    "tail",
    "grep",
    "rg",
    "sed",
    "awk",
    "cut",
    "tr",
    "sort",
    "uniq",
    "wc",
    "tee",
    "ls",
    "test",
    "[",
    "[[",
    "]",
    "]]",
    "date",
    "sleep",
    "start-sleep",
    "mkdir",
    "rm",
    "cp",
    "mv",
    "export",
    "set",
    "for",
    "foreach",
    "done",
    "fi",
    "case",
    "esac",
    "seq",
    "wait",
    "unset",
    "continue",
    "break",
    "exit",
    "true",
    "false",
    ":",
    "git",
    "gh",
    "jq",
    "curl",
    "pgrep",
    "tasklist",
    "ps",
    "cygpath",
    "basename",
    "dirname",
    "gofmt",
    "select-string",
    "select-object",
    "out-string",
    "out-file",
    "out-null",
    "tee-object",
    "get-content",
    "get-date",
    "new-item",
    "test-path",
    "where-object",
    "foreach-object",
    "fullops",
];

/// 도는 동안 바깥을 확인하는 조각. 이것 없이 자기만 하는 반복은 결과를 기다리는 것이 아니다.
const PROBES: &[&str] = &[
    "gh",
    "git",
    "curl",
    "grep",
    "rg",
    "test",
    "[",
    "[[",
    "pgrep",
    "tasklist",
    "test-path",
    "select-string",
];

/// `script`(`npm run <이름>`, `make <대상>`)가 끝이 있는 일인가. `test:unit`처럼 콜론 앞을 본다.
fn finite(script: &str) -> bool {
    let known = [
        "test",
        "tests",
        "build",
        "lint",
        "check",
        "typecheck",
        "e2e",
        "format",
        "fmt",
    ];
    let mut parts = script.split([':', '-']);
    parts.next().is_some_and(|first| known.contains(&first)) && !parts.any(opens)
}

/// 패키지 스크립트 이름의 마디가 화면이나 서버를 띄운다는 뜻인가.
fn opens(part: &str) -> bool {
    let part = part.to_lowercase();
    ["ui", "start", "open", "debug", "headed"].contains(&part.as_str())
        || ["watch", "serve", "dev"].iter().any(|w| part.contains(w))
}

/// 패키지 관리자의 하위 명령부터. 값을 받는지 모르는 옵션이 앞에 있으면 `None`이다.
fn after_flags<'a>(mut args: &'a [Token], valued: &[&str], plain: &[&str]) -> Option<&'a [Token]> {
    while let Some((first, rest)) = args.split_first() {
        let flag = first.text.as_str();
        if !flag.starts_with('-') {
            break;
        }
        args = if valued.contains(&flag) {
            rest.get(1..)?
        } else if plain.contains(&flag) || flag.contains('=') {
            rest
        } else {
            return None;
        };
    }
    Some(args)
}

/// Go의 기간 표기(`90s`, `1h30m`)를 초로. 읽지 못하면 `None`이다.
fn go_seconds(text: &str) -> Option<f64> {
    let (mut total, mut rest) = (0.0, text);
    while !rest.is_empty() {
        let unit = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let (number, tail) = rest.split_at(unit);
        let end = tail
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(end);
        let scale = match unit {
            "h" => 3600.0,
            "m" => 60.0,
            "s" => 1.0,
            "ms" => 0.001,
            _ => return None,
        };
        total += number.parse::<f64>().ok()? * scale;
        rest = tail;
    }
    Some(total)
}

/// `go test -timeout`이 대기 한계 안인가. 없으면 Go의 기본값 10분이다. 0은 한계 없음이고, 긴 값은 띄워 두는 서버다.
fn go_ends(args: &[Token]) -> bool {
    let mut args = args.iter();
    while let Some(t) = args.next() {
        let flag = t.text.trim_start_matches('-');
        // 뒤는 시험 실행본의 인자다
        if flag == "args" && t.text != flag {
            break;
        }
        let (name, value) = flag.split_once('=').unwrap_or((flag, ""));
        if !t.text.starts_with('-') || !["timeout", "test.timeout"].contains(&name) {
            continue;
        }
        let value = match value {
            "" => args.next().map_or("", |v| v.text.as_str()),
            _ => value,
        };
        if !go_seconds(value).is_some_and(|s| s > 0.0 && s <= WAIT_LIMIT as f64) {
            return false;
        }
    }
    true
}

enum Kind {
    /// 결과를 내고 끝난다.
    Result,
    /// 스스로 끝난다.
    Small,
    /// 끝나지 않는 줄 안다(개발 서버, 지켜보기).
    Stays,
    Unknown,
}

/// 띄워 두는 프로그램. `vite build`처럼 만들기만 하는 꼴은 뺀다.
const SERVERS: &[&str] = &[
    "vite",
    "nodemon",
    "webpack-dev-server",
    "http-server",
    "http.server",
    "live-server",
    "json-server",
    "browser-sync",
    "serve",
    "uvicorn",
    "gunicorn",
    "hypercorn",
    "daphne",
    "ngrok",
    "cloudflared",
    "caddy",
    "nginx",
    "httpd",
    "redis-server",
    "postgres",
    "mongod",
    "mysqld",
    "watch",
    "watchexec",
    "watchman",
    "chokidar",
    "storybook",
    "streamlit",
    "jupyter",
    "top",
    "htop",
    "yes",
];

/// `start`나 `run`으로 서버를 띄우는 프로그램.
const APPS: &[&str] = &[
    "next",
    "nuxt",
    "astro",
    "ng",
    "expo",
    "gatsby",
    "flask",
    "react-scripts",
    "remix-serve",
];

/// 이름이 `dev`인 스크립트(`dev.mjs`, `./dev`)인가. 마디가 더 있는 이름(`start-dev.sh`)은 서버를 띄우는 것일 수 있다.
fn named_dev(path: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let code = [
        "js", "mjs", "cjs", "ts", "mts", "cts", "py", "rb", "php", "sh", "bash", "ps1", "cmd",
        "bat", "exe",
    ];
    file == "dev"
        || file
            .strip_prefix("dev.")
            .is_some_and(|ext| code.contains(&ext))
}

/// 이름이 `dev`인 스크립트가 끝나는 일을 맡았는가: `node dev.mjs app check units`.
/// 옵션이나 방향 바꾸기(`>`, `<`) 바로 뒤의 낱말은 일이 아니다. 지켜보거나 띄우거나 머무는 말이 하나라도 있으면 아니다.
fn runs_task(path: &str, args: &[Token]) -> bool {
    let lower: Vec<String> = args.iter().map(|t| t.text.to_lowercase()).collect();
    let task = |at: usize, word: &String| {
        let first = word.split([':', '-']).next().unwrap_or_default();
        finite(word)
            && ["check", "test", "build", "lint"].contains(&first)
            && (at == 0 || !(lower[at - 1].starts_with('-') || lower[at - 1].ends_with(['>', '<'])))
    };
    let lasting = |part: &str| {
        opens(part) || STAYING.contains(&part) || ["up", "listen", "live", "follow"].contains(&part)
    };
    named_dev(path)
        && lower.iter().enumerate().any(|(at, word)| task(at, word))
        && !lower.iter().any(|word| {
            word == "-w"
                || word.split([':', '-', '=']).any(lasting)
                || SERVERS.contains(&word.as_str())
        })
}

/// 띄워 두는 것을 뜻하는 이름의 마디.
const STAYING: &[&str] = &["serve", "server", "watch", "dev", "devserver", "daemon"];

/// 파일 이름의 마디(`dev-server.mjs`, `./serve.sh`). 폴더 이름은 보지 않는다.
fn parts(path: &str) -> impl Iterator<Item = &str> {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.split(['-', '_', '.', ':'])
}

/// 끝나지 않는 줄 아는 명령인가. 넓게 잡는다: 잘못 잡으면 전처럼 막을 뿐이다.
fn stays(name: &str, args: &[Token]) -> bool {
    let lower: Vec<String> = args.iter().map(|t| t.text.to_lowercase()).collect();
    let words: Vec<&str> = lower
        .iter()
        .map(String::as_str)
        .filter(|w| !w.starts_with(['-', '+']))
        .collect();
    let has = |flag: &str| lower.iter().any(|t| t == flag);
    // 묶은 짧은 옵션(`-ft`, `-NL`)에 그 글자가 있는가
    let short = |c: char| {
        args.iter()
            .filter_map(|t| t.text.strip_prefix('-'))
            .any(|t| t.contains(c) && t.chars().all(|c| c.is_ascii_alphabetic()))
    };
    // 나가는 길이 없는 반복을 담은 한 줄 스크립트
    let spins = lower.iter().any(|t| {
        let t: String = t.split_whitespace().collect();
        ["whiletrue", "while1", "while(true)", "while(1)", "for(;;)"]
            .iter()
            .any(|w| t.contains(w))
            && !["break", "exit", "return", "raise", "throw"]
                .iter()
                .any(|w| t.contains(w))
    });
    let served = |path: &str| parts(path).any(|part| STAYING.contains(&part));
    let manager = ["npm", "pnpm", "yarn", "bun"].contains(&name);
    let runner = manager
        || [
            "npx", "bunx", "uv", "uvx", "poetry", "pipenv", "python", "python3", "py", "",
        ]
        .contains(&name);
    let script = [
        "python", "python3", "py", "node", "deno", "ruby", "php", "bash", "sh", "zsh", "dash",
        "ksh", "tsx", "ts-node", "bun",
    ]
    .contains(&name);
    (SERVERS.contains(&name) && words.first() != Some(&"build"))
        || (served(name) && !runs_task(name, args))
        || (script
            && words.first().is_some_and(|w| {
                let at = lower.iter().position(|t| t == w).map_or(0, |at| at + 1);
                served(w) && !runs_task(w, &args[at..])
            }))
        || words.iter().any(|w| {
            ["dev", "serve", "server", "runserver", "watch", "preview"].contains(w)
                || (runner && SERVERS.contains(w))
                || (manager && w.split([':', '-']).any(opens))
        })
        || lower.iter().any(|t| {
            ["--watch", "--serve", "--follow", "--forever", "--ui"]
                .iter()
                .any(|flag| t.starts_with(flag))
        })
        || ([
            "docker",
            "docker-compose",
            "podman",
            "kubectl",
            "journalctl",
            "gh",
        ]
        .contains(&name)
            && (has("-f") || (name != "gh" && short('f')))
            && (name == "journalctl" || words.contains(&"logs")))
        || (["docker", "docker-compose", "podman"].contains(&name)
            && words.contains(&"up")
            && !has("-d")
            && !has("--detach"))
        || ([
            "tsc", "webpack", "rollup", "esbuild", "sass", "jest", "mocha",
        ]
        .contains(&name)
            && has("-w"))
        || (name == "kubectl" && (has("-w") || words.first() == Some(&"port-forward")))
        || (name == "php" && args.iter().any(|t| t.text == "-S"))
        || (name == "rails" && words.first() == Some(&"s"))
        || (script && spins)
        || (name == "vitest" && words.first() != Some(&"run"))
        || (name == "ssh" && short('N'))
        || ((APPS.contains(&name) || (runner && words.iter().any(|w| APPS.contains(w))))
            && words.iter().any(|w| ["start", "run"].contains(w)))
}

fn kind(name: &str, args: &[Token]) -> Kind {
    let has = |flag: &str| args.iter().any(|t| t.text == flag);
    let words: Vec<&str> = args
        .iter()
        .map(|t| t.text.as_str())
        .filter(|w| !w.starts_with(['-', '+']))
        .collect();
    let first = words.first().copied().unwrap_or("");
    let second = words.get(1).copied().unwrap_or("");
    // `gh pr checks --watch`는 검사가 끝나면 끝난다
    let watching = args
        .iter()
        .any(|t| t.text.starts_with("--watch") || ["--ui", "--debug"].contains(&t.text.as_str()));
    let unknown = || match stays(name, args) {
        true => Kind::Stays,
        false => Kind::Unknown,
    };
    let result = match name {
        "fullops" => {
            ["lint", "review", "merge", "wait"].contains(&first)
                || (first == "done" && has("--lint"))
        }
        "gh" => matches!((first, second), ("pr", "checks") | ("run", "watch")),
        _ if watching => return Kind::Stays,
        "cargo" => ["test", "build", "check", "clippy", "nextest", "fmt"].contains(&first),
        // 퍼징은 시간을 정하지 않으면 끝나지 않는다
        "go" => {
            ["test", "build", "vet"].contains(&first)
                && !args
                    .iter()
                    .any(|t| t.text.trim_start_matches('-').starts_with("fuzz"))
                && go_ends(args)
        }
        "npm" | "pnpm" | "yarn" | "bun" => {
            let valued = [
                "--prefix",
                "--filter",
                "-F",
                "-C",
                "--cwd",
                "--dir",
                "-w",
                "--workspace",
            ];
            let plain = ["-s", "--silent", "--if-present", "-r", "--workspaces"];
            let Some(rest) = after_flags(args, &valued, &plain) else {
                return unknown();
            };
            let rest = match rest.split_first() {
                Some((run, more)) if run.text == "run" => {
                    match after_flags(more, &valued, &plain) {
                        Some(more) => more,
                        None => return unknown(),
                    }
                }
                Some((ci, _)) if ci.text == "ci" => return Kind::Result,
                _ => rest,
            };
            rest.first().is_some_and(|name| finite(&name.text))
        }
        "npx" => return kind(first, args.get(1..).unwrap_or_default()),
        "make" => !words.is_empty() && words.iter().all(|w| finite(w)),
        "pytest" | "jest" | "eslint" => true,
        "tsc" => !has("-w"),
        "vitest" => first == "run",
        "playwright" => first == "test" && !has("--ui"),
        "python" | "python3" | "py" => args
            .iter()
            .position(|t| t.text == "-m")
            .and_then(|at| args.get(at + 1))
            .is_some_and(|m| ["pytest", "unittest"].contains(&m.text.as_str())),
        "docker" => {
            let valued = [
                "-p",
                "-f",
                "--project-name",
                "--file",
                "--profile",
                "--env-file",
            ];
            let compose = match args.split_first() {
                Some((c, rest)) if c.text == "compose" => after_flags(rest, &valued, &[]),
                _ => None,
            };
            let sub = compose
                .and_then(|rest| rest.first())
                .map(|t| t.text.as_str());
            first == "build" || sub == Some("build") || (sub == Some("up") && has("-d"))
        }
        _ => false,
    };
    let follows = match name {
        "tail" => args.iter().any(|t| {
            t.text.starts_with("--follow")
                || t.text.starts_with("--retry")
                || (t.text.starts_with('-') && !t.text.starts_with("--"))
                    && t.text.contains(['f', 'F'])
        }),
        "get-content" | "gc" | "cat" | "type" => {
            args.iter().any(|t| t.text.eq_ignore_ascii_case("-wait"))
        }
        // `sleep infinity`
        "sleep" => !args.iter().all(|t| {
            t.text
                .starts_with(|c: char| c.is_ascii_digit() || matches!(c, '$' | '.' | '>'))
                || t.text.starts_with("2>")
        }),
        _ => false,
    };
    // 시간 한계가 없거나 대기 한계보다 긴 시험은 띄워 두는 서버다
    let unbounded = name == "go"
        && first == "test"
        && (!go_ends(args)
            || args
                .iter()
                .any(|t| t.text.trim_start_matches('-').starts_with("fuzz")));
    match (result, SMALL.contains(&name) && !follows) {
        (true, _) => Kind::Result,
        (_, true) => Kind::Small,
        _ if follows || unbounded => Kind::Stays,
        _ => unknown(),
    }
}

/// 결과를 기다리는 것인지 답하지 못하는 까닭.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Miss {
    /// 모르는 조각이 있다.
    Unknown,
    /// 끝나지 않는 줄 아는 조각이 있다.
    Stays,
}

/// 조각들의 글을 다시 명령으로 읽는 프로그램: 그 안에 끝나지 않는 것이 있는지만 본다.
const CARRIERS: &[&str] = &[
    "cmd",
    "eval",
    "invoke-expression",
    "iex",
    "start-process",
    "saps",
    "start",
    "concurrently",
    "xargs",
    "wsl",
];

/// 셸로 읽지 못한 글(잘린 글)에서 낱말만으로 끝나지 않는 줄 아는 명령을 찾는다.
fn rough(text: &str) -> bool {
    text.split(['\n', ';', '|', '&', '(', ')', '{', '}', '`', '"', '\''])
        .any(|piece| {
            let tokens: Vec<Token> = piece
                .split_whitespace()
                .map(|w| Token {
                    text: w.to_string(),
                    var: false,
                })
                .collect();
            (0..tokens.len().min(4)).any(|at| {
                tokens
                    .split_at(at)
                    .1
                    .split_first()
                    .is_some_and(|(n, args)| {
                        matches!(kind(&command_name(&n.text), args), Kind::Stays)
                    })
            })
        })
}

/// 소문자로 바꾼 글에 `name`이 `cd`나 `Set-Location`의 인자 말고 다시 나오는가.
fn reused(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let moves = ["cd $", "cd \"$", "set-location $", "set-location \"$"];
    text.match_indices(name).any(|(at, _)| {
        let (head, tail) = (&text[..at], &text[at + name.len()..]);
        let piece = head.rsplit([';', '\n', '&', '|', '(', '{']).next();
        let moved = piece.is_some_and(|p| moves.contains(&p.trim_start()));
        !(moved || head.ends_with(word) || tail.starts_with(word))
    })
}

/// 붙여 쓴 PowerShell 대입(`$w='C:/a/dev'`)의 값이 폴더면 `$w = 값`으로 나눈다: 폴더 이름을 실행으로 읽지 않는다.
/// 따옴표로 감싸지 않았거나, 확장자가 있거나, 그 이름을 폴더로 옮겨 가는 데 말고도 쓰면 실행일 수 있어 그대로 둔다.
fn folder_value(tokens: &mut Vec<Token>, text: &str) {
    let [only] = tokens.as_slice() else {
        return;
    };
    let Some((name, value)) = only.text.split_once('=') else {
        return;
    };
    let file = value.rsplit(['/', '\\']).next().unwrap_or(value);
    let Some(bare) = var_name(name).filter(|_| file != value && !file.contains('.')) else {
        return;
    };
    let quoted = ['\'', '"'].map(|q| format!("{name}={q}{value}{q}"));
    let around = quoted.iter().find_map(|q| text.split_once(q.as_str()));
    let again = |side: &str| reused(&side.to_lowercase(), &bare.to_lowercase());
    if around.is_none_or(|(before, after)| again(before) || again(after)) {
        return;
    }
    let token = |text: &str, var| Token {
        text: text.to_string(),
        var,
    };
    *tokens = vec![
        token(name, true),
        token("=", false),
        token(value, value.contains('$')),
    ];
}

/// 모든 조각을 알면 결과를 기다리는 것인지를 준다.
fn look(text: &str, dialect: Dialect, depth: u8) -> Result<bool, Miss> {
    // 따옴표 밖 백틱에서는 조각이 끊겨 조건이 비어 보인다: 상수로 치지 않고 시간 한계에 맡긴다
    let ticks = text.contains('`');
    let (mut commands, subs) = split(text, dialect).ok_or(Miss::Unknown)?;
    for tokens in &mut commands {
        folder_value(tokens, text);
    }
    // 모르는 조각이 있어도 끝까지 본다: 뒤에 끝나지 않는 줄 아는 조각이 있을 수 있다
    let mut unsure = false;
    // 같은 명령 안에서 한 번 대입된 이름의 값
    let value = |name: &str| {
        let bash = commands.iter().flatten().filter_map(|t| {
            let (n, v) = t.text.split_once('=')?;
            (n == name).then(|| v.to_string())
        });
        let mut all: Vec<String> = bash.collect();
        // PowerShell의 `$이름 = 값`
        for tokens in &commands {
            if let [n, eq, v] = tokens.as_slice()
                && eq.text == "="
                && var_name(&n.text) == Some(name)
            {
                all.push(v.text.clone());
            }
        }
        (all.len() == 1).then(|| all.remove(0))
    };
    let (mut result, mut looping, mut sleeping, mut probing) = (false, false, false, false);
    // 끝을 모르는 반복, 지금 반복의 몸 안인가, 몸 안의 나가는 길
    let (mut endless, mut inside, mut leaves) = (false, false, false);
    // `while (조건)`: 괄호 안이 다음 조각이라 그 조각의 명령을 조건으로 본다
    let mut carried = "";
    for tokens in &commands {
        let mut rest = tokens.as_slice();
        let mut last = std::mem::take(&mut carried);
        while let Some((first, args)) = rest.split_first() {
            if is_assignment(first) {
                // `while (x=1)`: 대입만 한 조건은 바뀌지 않는다. `until s=$(…)`는 그 명령의 결과다
                endless |= args.is_empty()
                    && matches!(last, "while" | "until")
                    && !first.text.contains("$(")
                    && !ticks;
                rest = args;
                continue;
            }
            // PowerShell 대입: 오른쪽이 한 낱말이면 값이고, 여럿이면 그 결과를 담는 명령이다
            if args.first().is_some_and(|t| t.text == "=") {
                let value = args.get(1..).unwrap_or_default();
                // 한 낱말짜리 실행은 값과 가릴 수 없다. fullops 말고는 실행으로 본다.
                // 그 이름을 명령으로 부르면(`& $py -m pytest`) 부르는 자리에서 값으로 판정한다
                // 이름을 풀 수 없으면(`$env:LOG`) 불렀는지도 모른다
                let name = var_name(&first.text);
                let called = name.is_some()
                    && commands.iter().any(|tokens| {
                        tokens
                            .first()
                            .is_some_and(|t| t.var && var_name(&t.text) == name)
                            && tokens.get(1).is_none_or(|t| t.text != "=")
                    });
                let runs = |t: &Token| {
                    let path = t.text.to_lowercase();
                    [".exe", ".ps1", ".cmd", ".bat"]
                        .iter()
                        .any(|x| path.ends_with(x))
                        && command_name(&t.text) != "fullops"
                };
                if value.len() == 1 && !called && value.iter().any(runs) {
                    if value.iter().any(|t| stays(&command_name(&t.text), &[])) {
                        return Err(Miss::Stays);
                    }
                    unsure = true;
                }
                rest = if value.len() > 1 { value } else { &[] };
                continue;
            }
            // 앞에 온 방향 바꾸기(`> 파일`, `>파일 명령`)
            if first
                .text
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with('>')
            {
                let bare = first.text.ends_with('>');
                rest = args.get(usize::from(bare)..).unwrap_or_default();
                continue;
            }
            // PowerShell에서 글만 찍는 줄(`"exit $LASTEXITCODE"`). 경로면 실행일 수 있다
            if dialect == Dialect::PowerShell
                && args.is_empty()
                && first.text.contains(' ')
                && !first.text.contains(['/', '\\'])
            {
                break;
            }
            let path = match var_name(&first.text).filter(|_| first.var) {
                Some(name) => value(name),
                None => Some(first.text.clone()),
            };
            // PowerShell의 `while ($true)`, `while (1)`
            let fixed = ["$true", "$false"].contains(&first.text.to_lowercase().as_str())
                || first.text.bytes().all(|b| b.is_ascii_digit());
            if fixed && matches!(last, "while" | "until") {
                endless = true;
                break;
            }
            let name = path.map(|p| command_name(&p));
            let Some(name) = name.filter(|n| !n.contains('$')) else {
                unsure = true;
                if stays("", args) {
                    return Err(Miss::Stays);
                }
                break;
            };
            if let Some(word) = KEYWORDS.iter().find(|k| **k == name) {
                looping |= matches!(*word, "while" | "until");
                inside |= *word == "do";
                if *word != "!" {
                    last = word;
                }
                rest = args;
                if rest.is_empty() && matches!(last, "while" | "until") {
                    carried = last;
                }
                continue;
            }
            if let Some((_, valued)) = PREFIXES.iter().find(|(p, _)| *p == name) {
                rest = after_options(args, valued);
                if name == "timeout" {
                    rest = rest.get(1..).unwrap_or_default();
                }
                continue;
            }
            let dash_c = |t: &str| t.starts_with('-') && !t.starts_with("--") && t.ends_with('c');
            let inner = match name.as_str() {
                "bash" | "sh" | "zsh" | "dash" | "ksh" => {
                    script(args, dash_c, false).map(|s| (s, Dialect::Bash))
                }
                "pwsh" | "powershell" => {
                    let flag = |t: &str| ["-c", "-command"].contains(&t.to_lowercase().as_str());
                    script(args, flag, true).map(|s| (s, Dialect::PowerShell))
                }
                _ => None,
            };
            if let Some((text, dialect)) = inner {
                match depth.checked_sub(1).map(|d| look(&text, dialect, d)) {
                    Some(Ok(found)) => result |= found,
                    Some(Err(Miss::Stays)) => return Err(Miss::Stays),
                    _ => unsure = true,
                }
                break;
            }
            if CARRIERS.contains(&name.as_str()) {
                let words: Vec<&str> = args.iter().map(|t| t.text.as_str()).collect();
                if rough(&words.join(" ")) {
                    return Err(Miss::Stays);
                }
            }
            // 끝나지 않는 조건: `while true`, `until false`
            // 끝날 수 있는 조건은 바뀌는 것을 재는 확인뿐이다. `while sleep 30`, `for ((;;))`은 끝을 모른다
            // `[ 1 ]`, `[ 1 = 1 ]`처럼 상수만 재는 조건도 바뀌지 않는다. 파일을 재는 것(`-f`, `-nt`)은 바뀐다
            let operands: Vec<&Token> = args
                .iter()
                .filter(|t| !matches!(t.text.as_str(), "]" | "]]"))
                .collect();
            let changes = |t: &&Token| {
                t.var
                    || ["-nt", "-ot", "-ef"].contains(&t.text.as_str())
                    || (t.text.len() == 2
                        && t.text.starts_with('-')
                        && !["-n", "-z"].contains(&t.text.as_str()))
            };
            let constant = matches!(name.as_str(), "[" | "[[" | "test")
                && (operands.len() < 2 || !(ticks || operands.iter().any(changes)));
            let settles = PROBES.contains(&name.as_str()) && name != "git" && !constant;
            // 모르는 조건(`while read …`)은 끝날 수도 있다: 모르는 조각으로 센다
            endless |= matches!(last, "while" | "until")
                && !settles
                && !matches!(kind(&name, args), Kind::Unknown);
            endless |= name == "for" && args.get(1).is_none_or(|t| t.text != "in");
            inside &= name != "done";
            looping |= name == "for";
            probing |= PROBES.contains(&name.as_str());
            leaves |= inside && matches!(name.as_str(), "break" | "exit");
            sleeping |= matches!(name.as_str(), "sleep" | "start-sleep");
            match kind(&name, args) {
                Kind::Result => result = true,
                Kind::Small => {}
                Kind::Stays => return Err(Miss::Stays),
                Kind::Unknown => unsure = true,
            }
            break;
        }
    }
    for sub in &subs {
        match depth.checked_sub(1).map(|d| look(sub, dialect, d)) {
            Some(Ok(_)) => {}
            Some(Err(Miss::Stays)) => return Err(Miss::Stays),
            _ => unsure = true,
        }
        // `s=$(gh run view …)`도 확인이다
        probing |= sub.trim_start().starts_with("gh ");
    }
    endless |= !carried.is_empty();
    if endless && !leaves {
        return Err(Miss::Stays);
    }
    if unsure {
        return Err(Miss::Unknown);
    }
    Ok(result || (looping && sleeping && probing))
}

/// 호스트가 길이를 잘라 준 명령인가: 뒤를 모른다.
fn cut(command: &str) -> bool {
    command.trim_end().ends_with(" chars]") && command.contains("… [+")
}

/// 백그라운드 명령 하나를 `WAIT_LIMIT`까지 기다려 볼 것인가(X-01, X-03): 결과를 기다리는 것이거나 모르는 꼴이다.
/// 끝나지 않는 줄 아는 조각이 있거나, 다 알지만 결과를 내지 않는 명령(`sleep 3600`)은 아니다.
pub fn may_wait(command: &str) -> bool {
    if awaits_result(command) {
        return true;
    }
    // 글 안의 서버(`python - <<EOF`의 본문)는 조각으로 나뉘지 않는다
    if command.trim().is_empty()
        || ["serve_forever", "http.server", "run_forever"]
            .iter()
            .any(|word| command.contains(word))
    {
        return false;
    }
    let dialects = [Dialect::Bash, Dialect::PowerShell];
    if dialects.iter().all(|d| split(command, *d).is_none()) {
        return !rough(command);
    }
    // 어느 쪽으로든 끝나지 않는 줄 알면 막는다. 잘린 명령은 보이는 데까지만 안다
    let seen = dialects.map(|dialect| look(command, dialect, 3));
    !seen.contains(&Err(Miss::Stays)) && (cut(command) || !seen.iter().any(Result::is_ok))
}

/// 백그라운드 명령 하나가 결과를 기다리는 것인가. 호스트가 길이를 잘라 준 명령은 뒤를 모르므로 아니다.
pub fn awaits_result(command: &str) -> bool {
    // 호스트가 셸의 종류를 알려 주지 않는다. 둘 가운데 하나로 온전히 읽히면 된다
    !cut(command)
        && [Dialect::Bash, Dialect::PowerShell]
            .into_iter()
            .any(|dialect| look(command, dialect, 3) == Ok(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_finite_results_count() {
        for command in [
            "fullops lint --from main 2>&1 | tail -20",
            "\"$HOME/.fullops/bin/fullops\" lint --from abc; echo EXIT=$?",
            "F=\"$HOME/.fullops/bin/fullops.exe\"; $F review --key A-1 --sha abc",
            "$f = \"$env:USERPROFILE\\.fullops\\bin\\fullops.exe\"; & $f lint 2>&1 | Select-Object -Last 5",
            "cd web && TEST_DB=1 npm run test:unit > out.txt 2>&1; tail -5 out.txt",
            "npm test 2>&1 | Select-String \"PASS|FAIL\" | Select-Object -Last 20; \"test=$LASTEXITCODE\"",
            "timeout 600 cargo test -p a",
            "fullops done --lint",
            "go build ./... && go test ./...",
            "bash -lc 'npx playwright test'",
            "sleep 240; gh pr checks 12",
            "gh pr checks 12 --watch",
            "until grep -qE '통과|미통과' out.txt; do sleep 5; done; tail -3 out.txt",
            "while true; do s=$(gh run view 1 --json status); echo $s | grep -q completed && break; sleep 30; done",
            "docker compose -p x build web",
            "for i in $(seq 1 90); do s=$(gh run view 1 --json status); case \"$s\" in completed*) break;; esac; sleep 30; done; echo \"$s\"",
            "npm --prefix web run test:unit",
            "(npm run check; npm test) > out.log 2>&1; echo EXIT=$? >> out.log",
            "while (!(Test-Path out.txt)) { Start-Sleep 5 }",
            "do { Start-Sleep 5 } until (Test-Path out.txt)",
            "do { Start-Sleep -Seconds 5 } until (Select-String -Quiet PASS out.txt)",
            "$py = \"C:\\Python\\python.exe\"; & $py -m pytest",
            "$npm = \"C:\\nodejs\\npm.cmd\"; & $npm test",
            "$cargo = \"$env:USERPROFILE\\.cargo\\bin\\cargo.exe\"; & $cargo test",
            "$env:PATH = \"C:\\x;$env:PATH\"; fullops lint *> C:\\t\\l.log; \"exit $LASTEXITCODE\"",
            "go test -timeout 20m ./...",
            "go test ./... -args -timeout 0",
            "until s=`gh pr checks 1`; do sleep 30; done",
            "while [ `gh run list | wc -l` -gt 0 ]; do sleep 5; done",
            "go test -timeout=1h ./... && go test -race ./...",
            "until s=$(gh pr checks 1 --json bucket) && [ -n \"$s\" ]; do sleep 60; done",
            "while [ ! -s out.txt ]; do sleep 5; done; tail -3 out.txt",
            "while [ \"$(date -u +%H%M)\" -lt 0850 ]; do sleep 20; done; gh run rerun 1 --failed",
        ] {
            assert!(awaits_result(command), "{command}");
        }
        for command in [
            "",
            "npm run dev",
            "npx vite --port 5173",
            "npm run test:watch",
            "npx vitest",
            "cargo test & npm run dev",
            "docker compose up web",
            "tail -f server.log",
            "tail -f server.log | grep -m1 PASS",
            "python serve.py",
            "./run.sh",
            "sleep 3600",
            "echo waiting",
            "while true; do sleep 60; done",
            "until false; do sleep 60; done",
            "for i in $(seq 1 90); do echo $i; sleep 60; done",
            "$(cat cmd) test",
            "npm test $(node server.js)",
            "npm test && a long thing… [+200 chars]",
            "while sleep 30; do git status -s; done",
            "for ((;;)); do git fetch; sleep 60; done",
            "while true; do cargo test; sleep 60; done; exit 0",
            "npm test; sleep infinity",
            "npm --prefix test run dev",
            "pnpm --filter e2e dev",
            "npm --loglevel test run dev",
            "npm run test:ui",
            "npm run test:devserver",
            "npm test -- --ui",
            "npx vitest run --ui",
            "while [ 1 ]; do cargo test; sleep 60; done",
            "while ! false; do git fetch; sleep 60; done",
            "while (true); do git fetch; sleep 60; done",
            "while ($true) { git fetch; Start-Sleep 60 }",
            "while (!($false)) { Test-Path a; Start-Sleep 60 }",
            "do { Test-Path a; Start-Sleep 60 } while (1)",
            "do { Test-Path a; Start-Sleep 60 } until (false)",
            "$log = .\\server.exe; npm test",
            "$log = .\\server.exe; echo $log; npm test",
            "$app = .\\server.exe; & $app; npm test",
            "docker compose logs -f build",
            "go test -fuzz=FuzzX ./...",
            "npm test; & \"C:\\Program Files\\app\\server.exe\"",
            "$log = npm run dev; npm test",
            ">dev.log npm run dev; npm test",
            // 띄워 두는 시험 서버: 스스로 적은 시간 제한이 한계보다 길거나 없다
            "FIXTURE='m.json' go test -tags integration -run '^TestFixtureServer$' -count=1 -timeout 13h -v ./internal/web > f.log 2>&1",
            "go test -timeout=0 ./...",
            "go test -timeout $T ./...",
            "while (x=1); do cargo test; sleep 60; done",
            "while x=1; do git fetch; sleep 60; done",
            "while [ 1 = 1 ]; do cargo test; sleep 60; done",
            "while [[ a == a ]]; do git fetch; sleep 60; done",
            "until [ -z x ]; do git fetch; sleep 60; done",
            "$env:LOG = .\\server.exe; \"exit $LASTEXITCODE\"; npm test",
        ] {
            assert!(!awaits_result(command), "{command}");
            // 모르는 꼴만 한 시간까지 기다려 본다
            let unknown = [
                "./run.sh",
                "$(cat cmd) test",
                "npm test && a long thing… [+200 chars]",
            ];
            assert_eq!(may_wait(command), unknown.contains(&command), "{command}");
        }
    }

    #[test]
    fn unknown_commands_may_wait_but_known_endless_ones_do_not() {
        for command in [
            "npm test",
            "python -c 'while True: break'",
            "gc app.log",
            "ssh host ./build.sh",
            "bash /t/shards.sh /t/web /t/r1; node /t/fails.mjs /t/r1 5 > /t/r1.txt",
            "for i in 1 2 3; do s=$(date +%s); python3 scripts/make.py test > r$i.log 2>&1; done",
            "sleep 3000 && ssh -o BatchMode=yes u@host 'bash /tmp/state.sh </dev/null' > out.txt",
            "cd /c/w/fullops/dev && python collect.py a 0/3 > log 2>&1 & wait",
            "while :; do s=$(gh run view 1 | paste -sd' '); case \"$s\" in *completed*) break;; esac; sleep 45; done",
            "python - <<'EOF'\nwhile True:\n    dev = 1\n    break\nEOF",
            "while read -r x; do ./one.sh $x; done < list.txt",
            "python - <<'EOF'\nt = 길다… [+900 chars]",
            // 이름이 dev여도 끝나는 일을 맡았다
            "node scripts/dev.mjs one-app check units",
            "node --no-warnings scripts/dev.mjs test",
            "bash scripts/dev.sh test",
            "sh scripts/dev.sh build",
            "./dev.sh lint 2>&1 | tail -5",
            "node scripts/dev.mjs check:units --port 3000",
            // 붙여 쓴 PowerShell 대입의 폴더 이름
            "$w='C:/w/app/dev'; cargo test",
            "$w='C:\\w\\app\\dev'; cd $w; npm test",
            "$w=\"C:/w/app/dev\"; Set-Location $W\nnpm test",
            "$w='C:/w/app/dev'; cd \"$w\"; cargo test",
        ] {
            assert!(may_wait(command), "{command}");
        }
        for command in [
            "./dev.sh",
            "node scripts/dev-server.mjs",
            "python -m http.server 8000",
            "python - <<'EOF'\nhttpd.serve_forever()\nEOF",
            "./setup.sh && npm run dev",
            "npm run dev && ./setup.sh",
            "./setup.sh; tail -f out.log",
            "./setup.sh; while true; do ./poll.sh; sleep 5; done",
            "bash -c './setup.sh; npm run dev'",
            "cmd /c \"npm run dev\"",
            "Start-Process npm -ArgumentList 'run dev'",
            "$X run dev",
            "echo $(./serve.sh)",
            "pnpm dlx vite preview --port 5311 > p.log 2>&1",
            "uv run uvicorn app:api",
            "kubectl logs -f pod/x",
            "yarn start",
            "ssh -N -L 1:2:3 host",
            "gc app.log -Wait",
            "docker logs -ft x",
            "journalctl -fu x",
            "kubectl get pods -w",
            "zsh -c 'npm run dev'",
            "dash -c './a.sh; tail -f x'",
            "php -S 0.0.0.0:80",
            "rails s",
            "python -m flask run",
            "npx react-scripts start",
            "tsx server.ts",
            "kubectl port-forward svc/x 80:80",
            "ssh -NL 1:2:3 host",
            "webpack -w",
            "python -c 'while True: pass'",
            "npm run dev \"열린 따옴표… [+900 chars]",
            "docker compose up web… [+20 chars]",
            // dev 실행기가 계속 도는 꼴
            "node scripts/dev.mjs",
            "node scripts/dev.mjs serve",
            "node scripts/dev.mjs test --watch",
            "node scripts/dev.mjs test -w",
            "node scripts/dev.mjs test:watch",
            "node scripts/dev.mjs test --ui",
            "node scripts/dev.mjs build start",
            "node scripts/dev.mjs --mode test",
            "node scripts/dev.mjs > build",
            "node scripts/dev-server.mjs test",
            "bash scripts/watch.sh test",
            "./serve.sh build",
            "npm run dev test",
            "$w='C:/w/app/dev'; npm run dev",
            "$s='C:/w/app/serve.sh'; cargo test",
            "$s='C:/w/bin/serve'; & $s",
            "$w=npm run dev",
            // 이름에 다른 마디가 있으면 `dev` 스크립트가 아니다
            "bash scripts/start-dev.sh test",
            "./start-dev.sh build",
            "node start-dev.mjs test",
            "npx start-dev test",
            "bash scripts/run-dev.sh test",
            "./run-dev.sh build",
            "sh dev-up.sh test",
            "sh dev-up test",
            "bash scripts/dev_up.sh build",
            "bash scripts/dev-all.sh build",
            "bash scripts/dev-stack.sh up build",
            "node next-dev.js build",
            "node scripts/start-dev.mjs --port 3000 build",
            "node scripts/dev.server.mjs test",
            "./dev.server test",
            // 머무는 말이나 입력 파일
            "node scripts/dev.mjs daemon test",
            "node scripts/dev.mjs --daemon test",
            "node scripts/dev.mjs up test",
            "node scripts/dev.mjs server test",
            "node scripts/dev.mjs < test",
            "node scripts/dev.mjs < build",
            // 따옴표가 없거나, 그 이름을 폴더로 옮겨 가는 데 말고도 쓰는 대입
            "$out=./node_modules/.bin/vite; npm test",
            "$log=C:/w/bin/serve; gh pr checks 3",
            "$log=C:/w/bin/nginx; cargo build",
            "$w=C:/w/app/dev; cargo test",
            "$s='C:/w/bin/dev-server'; node $s",
            "$s='C:/w/bin/dev-server'; . $s",
            "$s='C:/w/bin/dev-server'; Start-Process $s",
            "$s='C:/w/bin/dev-server'; cmd /c $s",
            "$s='C:/w/bin/dev-server'; Invoke-Expression $s",
            "$s='C:/w/bin/dev-server'; $t=$s; & $t",
            "$s='C:/w/bin/dev-server'; cd $s; & $s",
            "$s='C:/w/bin/serve'; & \"$s/run\"",
            "$S='C:/w/bin/serve'; & $s",
            "$s='C:/w/a'; $s='C:/w/bin/dev-server'; & $s",
            "$s='C:/w/bin/dev-server'; & (Get-Variable s).Value",
        ] {
            assert!(!may_wait(command), "{command}");
        }
    }
}
