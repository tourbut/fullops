//! 배포·공개 승인을 묶어 묻기(설계 8.10절). 묶음은 승인받은 명령만, 적힌 차례대로 `&&`로 이은 호출 하나로 한 번 돈다.
//! 그래서 앞 명령이 실패하면 셸이 뒤 명령을 돌리지 않고, 쓴 승인은 남지 않아 다시 묻게 된다.

use super::super::runs::{SSH_VALUED, runs};
use super::{Act, Gated};
use crate::model::{Dialect, sha256_hex};
use crate::shell::{MOVES, Token, actual, after_options, command_name, inner, parse};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 묶음 하나에 담는 명령의 수.
pub const MOST: usize = 5;

/// 묶음의 명령 하나.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub acts: Vec<Act>,
    /// [`Gated::key`]와 같은 글.
    pub command: String,
}

/// 지우지 않는 것을 글만으로 아는 명령. 낱말이 이 차례로 나와야 한다. 여기에 없으면 분명하지 않은 것이다.
const CLEAR: &[&str] = &[
    "gh release create",
    "gh release edit",
    "gh repo create",
    "gh repo edit",
    "npm publish",
    "pnpm publish",
    "yarn publish",
    "changeset publish",
    "bun publish",
    "cargo publish",
    "twine upload",
    "uv publish",
    "poetry publish",
    "gem push",
    "dotnet nuget push",
    "vsce publish",
    "vercel --prod",
    "netlify deploy",
    "netlify-cli deploy",
    "fly deploy",
    "flyctl deploy",
    "docker push",
    "docker compose push",
    "docker compose pull",
    "docker compose up",
    "docker compose restart",
    "docker restart",
    "kubectl apply",
    "kubectl rollout restart",
    "kubectl set image",
    "systemctl restart",
    "systemctl reload",
];

/// 지우는 일일 수 있는 낱말의 조각과, 낱말 전체가 맞아야 하는 짧은 것.
const ERASES: [&str; 19] = [
    "delet",
    "destr",
    "truncat",
    "prun",
    "purg",
    "remov",
    "uninstall",
    "unpublish",
    "clean",
    "wipe",
    "drop",
    "flush",
    "unlink",
    "erase",
    "renew",
    "shred",
    "migrat",
    "terraform",
    "pulumi",
];
const ERASES_WHOLE: [&str; 12] = [
    "rm", "rmdir", "rmi", "del", "rd", "ri", "down", "reset", "mkfs", "gc", "dd", "tofu",
];

/// 다른 글을 돌리는 낱말. 무엇을 돌리는지는 이 글에 없다.
const OPAQUE: [&str; 22] = [
    "exec",
    "run",
    "eval",
    "xargs",
    "ssh",
    "make",
    "just",
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "pwsh",
    "powershell",
    "python",
    "python3",
    "node",
    "perl",
    "ruby",
    "php",
    "npx",
    "bunx",
];

/// 스크립트 안에서 화면에 찍거나 셸을 맞추기만 하는 명령.
const QUIET: [&str; 10] = [
    "echo", "printf", "set", "true", "false", ":", "test", "[", "exit", "sleep",
];

/// 실패를 가리거나 뒤에서 도는 낱말. `&&`가 앞 명령의 결과를 알 수 없다.
const DETACHED: [&str; 12] = [
    "!",
    "coproc",
    "setsid",
    "nohup",
    "xargs",
    "disown",
    "start",
    "start-process",
    "saps",
    "start-job",
    "screen",
    "tmux",
];

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "\"'`();|&<>=,".contains(c))
        .filter(|w| !w.is_empty())
}

/// 글에서 지우는 일일 수 있는 낱말. `docker run --rm`의 `--rm`은 아니다.
fn erasing(text: &str) -> Option<String> {
    let hit = |raw: &str| {
        let word = raw.to_lowercase();
        let mut parts = word.split(|c: char| !c.is_ascii_alphanumeric());
        // `docker compose up -V`는 이름 없는 볼륨을 새로 만든다
        let volumes = raw.starts_with('-') && !raw.starts_with("--") && raw.contains('V');
        word != "--rm"
            && (volumes
                || ERASES.iter().any(|part| word.contains(part))
                || parts.any(|part| ERASES_WHOLE.contains(&part)))
    };
    words(text).find(|word| hit(word)).map(String::from)
}

/// 이 명령을 묶지 못하는 까닭. 삭제인지 분명하지 않으면 묶지 않는다.
/// `scripts`는 이 명령을 읽으며 열어 본 스크립트(적힌 경로, 내용)다.
pub fn apart(gated: &Gated, scripts: &[(String, Option<String>)]) -> Option<String> {
    if gated.acts.contains(&Act::Delete) {
        return Some("삭제는 하나씩 묻는다".into());
    }
    // 주석은 도는 글이 아니다(`#!/bin/sh`)
    let body = |text: &String| {
        let lines = text.lines().filter(|l| !l.trim_start().starts_with('#'));
        lines.collect::<Vec<_>>().join("\n")
    };
    let bodies: Vec<String> = scripts
        .iter()
        .filter_map(|(_, t)| Some(body(t.as_ref()?)))
        .collect();
    let mut texts = std::iter::once(gated.key.as_str()).chain(bodies.iter().map(String::as_str));
    if let Some(word) = texts.find_map(erasing) {
        return Some(format!("지우는 일일 수 있다(`{word}`)"));
    }
    let unseen = |word: &str| {
        Some(format!(
            "안을 볼 수 없는 스크립트나 도구를 부른다(`{word}`)"
        ))
    };
    // `cd <폴더> &&`, `ssh <호스트>`, 환경 변수를 뗀 명령
    let mut found = runs(&gated.key, Dialect::Bash, &mut |_, _| None);
    let (Some(run), true) = (found.pop(), found.is_empty()) else {
        return Some("명령 하나로 읽히지 않는다".into());
    };
    let own = run.words.get(if run.remote { 2 } else { 0 }..);
    let own = own.unwrap_or_default();
    let program = own.first().map(String::as_str).unwrap_or_default();
    if clear(own) {
        return None;
    }
    // 이 PC의 스크립트 하나이고, 그 안의 명령이 모두 아는 것이다. 다른 스크립트를 부르거나 변수로 부르면 모른다
    let ([body], false) = (bodies.as_slice(), run.remote || scripts.len() != 1) else {
        return unseen(program);
    };
    let inside = runs(body, Dialect::Bash, &mut |_, _| None);
    let known = |words: &[String]| {
        words.first().is_some_and(|w| QUIET.contains(&w.as_str())) || clear(words)
    };
    match inside.iter().find(|run| run.remote || !known(&run.words)) {
        Some(run) => unseen(run.words.first().map_or("?", String::as_str)),
        // 읽지 못한 글(닫히지 않은 따옴표)은 빈 목록이다
        None if inside.is_empty() => unseen(program),
        None => None,
    }
}

/// `CLEAR`에 있고 다른 글을 돌리지 않는 명령인가.
fn clear(run: &[String]) -> bool {
    let Some((program, args)) = run.split_first() else {
        return false;
    };
    let opaque = |word: &String| OPAQUE.contains(&command_name(word).as_str());
    let known = CLEAR.iter().any(|known| {
        let mut left = args.iter();
        let mut known = known.split(' ');
        known.next() == Some(program) && known.all(|want| left.any(|word| word == want))
    });
    known && !args.iter().any(opaque)
}

/// 읽은 스크립트들의 지문. 승인한 뒤 속이 바뀌면 다른 명령이다.
pub fn digest(scripts: &[(String, Option<String>)]) -> String {
    let texts: BTreeSet<&str> = scripts.iter().filter_map(|(_, t)| t.as_deref()).collect();
    let hashes: Vec<String> = texts.iter().map(|t| sha256_hex(t.as_bytes())).collect();
    sha256_hex(hashes.join("\n").as_bytes())
}

/// 이 호출이 묶음의 명령만, 적힌 차례대로 한 번씩, `&&`로만 이어 부르는가. `found`는 이 호출에서 승인이 필요한 명령들이다.
/// 셸을 다 해석하지 않는다. 조금이라도 다른 꼴이면 아니라고 본다(따옴표 안의 글자도 가리지 않는다).
pub fn chained(command: &str, dialect: Dialect, found: &[Gated], steps: &[Step]) -> bool {
    let listed = found.len() == steps.len()
        && found.iter().zip(steps).all(|(g, s)| {
            !g.open && g.key == s.command && g.acts.iter().all(|act| s.acts.contains(act))
        });
    let rest = command.trim().replace("2>&1", " ").replace("&&", " ");
    let escaped = dialect == Dialect::Bash && rest.contains('\\');
    if !listed || escaped || rest.contains(|c: char| ";|&`(){}<>\n\r".contains(c)) {
        return false;
    }
    if words(command).any(|word| DETACHED.contains(&command_name(word).as_str())) {
        return false;
    }
    let Some(line) = parse(command, dialect) else {
        return false;
    };
    let (vars, mut ssh, mut own) = (BTreeMap::new(), 0, 0);
    for tokens in line.commands.iter().filter(|t| !t.is_empty()) {
        let Some((Some(name), args)) = actual(tokens, &vars) else {
            return false;
        };
        let name = command_name(&name);
        if MOVES.contains(&name.as_str()) {
            continue;
        }
        own += 1;
        ssh += usize::from(name == "ssh");
        let option = |t: &Token| t.text.starts_with('-');
        // `ssh -f`와 `sudo -b`는 명령이 끝나기 전에 0으로 끝난다
        let given = &args[..args.len() - after_options(args, SSH_VALUED).len()];
        let forks = |t: &Token| {
            (option(t) && t.text.contains('f')) || t.text.to_lowercase().contains("forkafter")
        };
        if (name == "ssh" && given.iter().any(forks))
            || tokens[..tokens.len() - args.len()].iter().any(option)
            || inner(&name, args, dialect).is_some()
        {
            return false;
        }
    }
    // `ssh`로 넘긴 글에 다른 명령이 끼어 있으면 수가 다르다
    let inside = runs(command, dialect, &mut |_, _| None);
    let named = words(command).filter(|word| command_name(word) == "ssh");
    own == steps.len() && inside.len() == own && named.count() == ssh
}

#[cfg(test)]
mod tests {
    use super::super::Policy;
    use super::*;
    use Dialect::{Bash, PowerShell};

    type Files = Vec<(String, Option<String>)>;

    fn gated(command: &str, dialect: Dialect) -> (Vec<Gated>, Files) {
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
        let policy = Policy {
            deploy: list(&[
                "scripts/deploy.sh",
                "scripts/*.sh",
                "ssh * bash *deploy-*.sh",
                "ssh * docker compose up",
                "make deploy",
                "python deploy.py",
                "terraform apply",
                "pubtool",
            ]),
            publish: list(&["gh workflow run release.yml"]),
            delete: list(&["dropdb"]),
            pass: Vec::new(),
        };
        let mut files = Files::new();
        let found = policy.gated(command, dialect, &|dir| dir.into(), &mut |_, path| {
            let text = match path {
                "scripts/deploy.sh" => {
                    "#!/bin/sh\n# clean deploy\nset -eu\ncd /srv\necho up\ndocker compose up -d\n"
                }
                "scripts/up.sh" => "docker compose down -v\n",
                "scripts/tool.sh" => "echo a\npubtool x\n",
                "scripts/var.sh" => "$TOOL x\n",
                "scripts/sub.sh" => "echo $(pubtool x)\n",
                "scripts/nest.sh" => "bash scripts/deploy.sh\n",
                "scripts/open.sh" => "echo 'x\n",
                "scripts/hop-deploy.sh" => "ssh h ./go\n",
                _ => {
                    files.push((path.into(), None));
                    return None;
                }
            };
            files.push((path.into(), Some(text.into())));
            Some(text.into())
        });
        (found, files)
    }

    const A: &str = "gh release create v1 --notes x";
    const B: &str = "npm publish --tag beta";

    /// `steps`를 승인받았을 때 그 호출이 통과하는가.
    fn runs_as(command: &str, dialect: Dialect, steps: &[&str]) -> bool {
        let step = |text: &&str| {
            let only = gated(text, Bash).0.remove(0);
            let (acts, command) = (only.acts, only.key);
            Step { acts, command }
        };
        let steps: Vec<Step> = steps.iter().map(step).collect();
        chained(command, dialect, &gated(command, dialect).0, &steps)
    }

    #[test]
    fn a_bundle_runs_only_as_one_chain_in_order() {
        let remote = "ssh h 'cd /srv && docker compose -f c.yaml up -d'";
        for command in [
            format!("{A} && {B}"),
            format!("cd D:/x && {A} 2>&1 && cd /y && {B} 2>&1"),
            "gh release create v1 --notes 'a && b' && npm publish --tag beta".into(),
        ] {
            let steps = match command.starts_with("cd") {
                true => [
                    "cd D:/x && gh release create v1 --notes x",
                    "cd /y && npm publish --tag beta",
                ],
                false => [A, B],
            };
            assert!(runs_as(&command, Bash, &steps), "{command}");
            assert!(runs_as(&command, PowerShell, &steps), "{command}");
        }
        assert!(runs_as(&format!("{remote} && {B}"), Bash, &[remote, B]));

        for command in [
            // 빠짐, 차례, 되풀이, 다른 명령, 바뀐 인자
            A.into(),
            B.into(),
            format!("{B} && {A}"),
            format!("{A} && {B} && {A}"),
            format!("{A} && {B} && {B}"),
            format!("{A} && {B} && cargo publish"),
            format!("{A} && git commit -qam x && {B}"),
            format!("git switch other && {A} && {B}"),
            format!("{A} && {B} && echo ok"),
            format!("{A} && npm publish --tag latest"),
            format!("{A} && {B} --access public"),
            format!("{A} && X=1 {B}"),
            format!("X=1 && {A} && {B}"),
            format!("cd a && {A} && {B}"),
            // 실패해도 이어지거나 뒤에서 도는 꼴
            format!("{A}; {B}"),
            format!("{A}\n{B}"),
            format!("{A} \\\n&& {B}"),
            format!("{A} || {B}"),
            format!("{A} || true && {B}"),
            format!("{A} & {B}"),
            format!("{A} && {B} &"),
            format!("{A} | tail -3 && {B}"),
            format!("{A} |& cat && {B}"),
            format!("! {A} && {B}"),
            format!("({A}) && {B}"),
            format!("{{ {A}; true; }} && {B}"),
            format!("echo $({A}) && {B}"),
            format!("echo `{A}` && {B}"),
            format!("cat <({A}) && {B}"),
            format!("nohup {A} && {B}"),
            format!("setsid {A} && {B}"),
            format!("coproc {A} && {B}"),
            format!("sudo -b {A} && {B}"),
            format!("start {A} && {B}"),
            format!("gh release create v1 --notes \\&& {B}"),
            format!("gh release create v1 --notes x & {B} && echo '&&'"),
            // 안쪽 셸과 되풀이
            format!("bash -c '{A}; true' && {B}"),
            format!("bash -c '{A}' && {B}"),
            format!("eval '{A}' && {B}"),
            format!("bash -c '{A} && {B}'"),
            format!("for i in 1 2; do {A} && {B}; done"),
            format!("while {A} && {B}; do :; done"),
            format!("xargs -a list {A} && {B}"),
            format!("xargs {A} && {B}"),
            // 다른 곳으로 보낸 출력과 입력
            format!("{A} > README.md && {B}"),
            format!("{A} && {B} < x"),
            format!("{A} && {B} # && {A}\n{A}"),
        ] {
            assert!(!runs_as(&command, Bash, &[A, B]), "{command}");
        }
        for command in [
            format!("{A}; {B}"),
            format!("Start-Process {A} && {B}"),
            format!("$env:X='1' && {A} && {B}"),
            format!("{A} && {B} && $x"),
        ] {
            assert!(!runs_as(&command, PowerShell, &[A, B]), "{command}");
        }
        let hidden = "ssh h 'rm -rf /srv && docker compose -f c.yaml up -d'";
        for command in [
            // 승인 글에 남지 않는 명령이 끼었다
            format!("{hidden} && {B}"),
            "ssh h 'docker compose -f c.yaml up -d; true' && npm publish --tag beta".into(),
            format!("ssh -f h 'docker compose -f c.yaml up -d' && {B}"),
            format!("ssh -o ForkAfterAuthentication=yes h 'docker compose -f c.yaml up -d' && {B}"),
            format!("ssh h 'setsid docker compose -f c.yaml up -d' && {B}"),
            format!("ssh h 'docker compose -f c.yaml up -d' && ssh h ls && {B}"),
        ] {
            let steps = ["ssh h 'docker compose -f c.yaml up -d'", B];
            assert!(!runs_as(&command, Bash, &steps), "{command}");
        }
    }

    #[test]
    fn deletion_and_the_unclear_stay_apart() {
        let why = |command: &str| {
            let (mut found, files) = gated(command, Bash);
            assert_eq!(found.len(), 1, "{command}");
            apart(&found.remove(0), &files).unwrap_or_default()
        };
        for command in [
            A,
            B,
            "vercel deploy --prod",
            "scripts/deploy.sh prod",
            "cd web && npm publish",
            "npm exec -w a -- vercel --prod",
            "ssh h 'cd /srv && docker compose -f c.yaml up -d'",
        ] {
            assert_eq!(why(command), "", "{command}");
        }
        for command in ["gh release delete v1", "dropdb x", "npm unpublish x"] {
            assert!(why(command).starts_with("삭제는"), "{command}");
        }
        for command in [
            "scripts/up.sh prod",
            "terraform apply",
            "ssh h docker compose up -d --remove-orphans",
            "ssh h docker compose up reset-db",
            "ssh h docker compose up -dV",
        ] {
            assert!(
                why(command).starts_with("지우는"),
                "{command}: {}",
                why(command)
            );
        }
        for command in [
            "ssh h bash /tmp/deploy-1.sh deploy abc",
            "ssh h bash -s < scripts/hop-deploy-1.sh",
            "bash other/scripts/deploy.sh",
            "scripts/tool.sh",
            "scripts/var.sh",
            "scripts/sub.sh",
            "scripts/nest.sh",
            "scripts/open.sh",
            "scripts/missing.sh",
            "make deploy",
            "python deploy.py",
            "pubtool",
            "gh workflow run release.yml",
        ] {
            assert!(
                why(command).starts_with("안을"),
                "{command}: {}",
                why(command)
            );
        }
    }

    #[test]
    fn a_changed_script_is_another_command() {
        let file = |text: &str| ("a.sh".to_string(), Some(text.to_string()));
        assert_eq!(
            digest(&[file("a"), file("b")]),
            digest(&[file("b"), file("a")])
        );
        assert_ne!(digest(&[file("a")]), digest(&[file("b")]));
        assert_ne!(digest(&[file("a")]), digest(&[("a.sh".into(), None)]));
    }
}
