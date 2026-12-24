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
    // 뒤에 붙은 말이 화면이나 서버를 띄운다는 뜻이면 끝나지 않는다
    let stays = [
        "watch", "watchall", "serve", "server", "dev", "ui", "start", "open", "debug", "headed",
    ];
    let mut parts = script.split([':', '-']);
    parts.next().is_some_and(|first| known.contains(&first))
        && !parts.any(|part| {
            let part = part.to_lowercase();
            stays.contains(&part.as_str())
                || ["watch", "serve", "dev"].iter().any(|w| part.contains(w))
        })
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
    Unknown,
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
    let result = match name {
        "fullops" => {
            ["lint", "review", "merge", "wait"].contains(&first)
                || (first == "done" && has("--lint"))
        }
        "gh" => matches!((first, second), ("pr", "checks") | ("run", "watch")),
        _ if watching => return Kind::Unknown,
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
                return Kind::Unknown;
            };
            let rest = match rest.split_first() {
                Some((run, more)) if run.text == "run" => {
                    match after_flags(more, &valued, &plain) {
                        Some(more) => more,
                        None => return Kind::Unknown,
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
        "get-content" => args.iter().any(|t| t.text.eq_ignore_ascii_case("-wait")),
        // `sleep infinity`
        "sleep" => !args.iter().all(|t| {
            t.text
                .starts_with(|c: char| c.is_ascii_digit() || matches!(c, '$' | '.' | '>'))
                || t.text.starts_with("2>")
        }),
        _ => false,
    };
    match (result, SMALL.contains(&name) && !follows) {
        (true, _) => Kind::Result,
        (_, true) => Kind::Small,
        _ => Kind::Unknown,
    }
}

/// 모든 조각을 알면 결과를 기다리는 것인지를, 모르는 조각이 있으면 `None`을 준다.
fn look(text: &str, dialect: Dialect, depth: u8) -> Option<bool> {
    // 따옴표 밖 백틱에서는 조각이 끊겨 조건이 비어 보인다: 상수로 치지 않고 시간 한계에 맡긴다
    let ticks = text.contains('`');
    let (commands, subs) = split(text, dialect)?;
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
                    return None;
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
                Some(name) => value(name)?,
                None => first.text.clone(),
            };
            let name = command_name(&path);
            if name.contains('$') {
                return None;
            }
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
                "bash" | "sh" => Some((script(args, dash_c, false)?, Dialect::Bash)),
                "pwsh" | "powershell" => {
                    let flag = |t: &str| ["-c", "-command"].contains(&t.to_lowercase().as_str());
                    Some((script(args, flag, true)?, Dialect::PowerShell))
                }
                _ => None,
            };
            if let Some((text, dialect)) = inner {
                result |= look(&text, dialect, depth.checked_sub(1)?)?;
                break;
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
            endless |= matches!(last, "while" | "until") && !settles;
            endless |= name == "for" && args.get(1).is_none_or(|t| t.text != "in");
            inside &= name != "done";
            looping |= name == "for";
            probing |= PROBES.contains(&name.as_str());
            leaves |= inside && matches!(name.as_str(), "break" | "exit");
            sleeping |= matches!(name.as_str(), "sleep" | "start-sleep");
            match kind(&name, args) {
                Kind::Result => result = true,
                Kind::Small => {}
                Kind::Unknown => return None,
            }
            break;
        }
    }
    for sub in &subs {
        look(sub, dialect, depth.checked_sub(1)?)?;
        // `s=$(gh run view …)`도 확인이다
        probing |= sub.trim_start().starts_with("gh ");
    }
    endless |= !carried.is_empty();
    if endless && !leaves {
        return None;
    }
    Some(result || (looping && sleeping && probing))
}

/// 백그라운드 명령 하나가 결과를 기다리는 것인가. 호스트가 길이를 잘라 준 명령은 뒤를 모르므로 아니다.
pub fn awaits_result(command: &str) -> bool {
    let cut = command.trim_end().ends_with(" chars]") && command.contains("… [+");
    // 호스트가 셸의 종류를 알려 주지 않는다. 둘 가운데 하나로 온전히 읽히면 된다
    !cut && [Dialect::Bash, Dialect::PowerShell]
        .into_iter()
        .any(|dialect| look(command, dialect, 3) == Some(true))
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
        }
    }
}
