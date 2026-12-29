//! 배포·공개·삭제의 사람 승인(설계 7.5절 T-21, 8.10절). 레포가 `[approval]`에 적은 명령은 승인 결정이 있을 때만 돈다.
//! 막는 꼴은 넓게(적은 낱말이 순서대로 나오면), 통과와 승인은 좁게(명령 전체가 맞아야) 견준다.

pub mod bundle;

use super::runs::{Read, Run, options, runs};
use super::{Effect, Finding, call, hit_case};
use crate::facts::Facts;
use crate::messages::hook::{late, unread};
use crate::model::{
    Decision, DecisionId, DecisionStatus, Dialect, HookInput, Known, SessionId, Sha, State,
    ToolKind, path_text, words,
};
use crate::patch::repo_relative;
use crate::shell::command_name;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

words!(
    /// 승인을 받아야 하는 일의 갈래.
    Act { Deploy = "deploy", Publish = "publish", Delete = "delete" }
);

impl Act {
    fn label(self) -> &'static str {
        match self {
            Act::Deploy => "운영 배포",
            Act::Publish => "외부 공개",
            Act::Delete => "데이터 삭제",
        }
    }

    pub fn labels(acts: &[Act]) -> String {
        let labels: Vec<&str> = acts.iter().map(|a| a.label()).collect();
        labels.join("·")
    }
}

/// `fullops.toml`의 `[approval]`. 절이 없으면 이 규칙은 꺼져 있다. 절이 있으면 `OBVIOUS`는 적지 않아도 막는다.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub deploy: Vec<String>,
    pub publish: Vec<String>,
    pub delete: Vec<String>,
    /// 위 꼴에 걸려도 승인 없이 도는 명령. 명령 전체를 적는다(`*`는 낱말 안, `**`는 남은 낱말 전부).
    pub pass: Vec<String>,
}

/// 어느 레포에서나 바깥에 내거나 지우는 명령. 하위 명령은 제자리에 있어야 맞는다([`obvious`]).
const OBVIOUS: &[(Act, &str)] = &[
    (Act::Publish, "gh release create"),
    (Act::Publish, "gh release edit --draft=false"),
    (Act::Publish, "gh repo create --public"),
    (Act::Publish, "gh repo edit --visibility public"),
    (Act::Publish, "gh repo edit --visibility=public"),
    (Act::Publish, "npm publish"),
    (Act::Publish, "pnpm publish"),
    (Act::Publish, "yarn publish"),
    (Act::Publish, "yarn npm publish"),
    (Act::Publish, "yarn workspace * npm publish"),
    (Act::Publish, "yarn workspaces foreach npm publish"),
    (Act::Publish, "changeset publish"),
    (Act::Publish, "bun publish"),
    (Act::Publish, "cargo publish"),
    (Act::Publish, "twine upload"),
    (Act::Publish, "uv publish"),
    (Act::Publish, "poetry publish"),
    (Act::Publish, "gem push"),
    (Act::Publish, "dotnet nuget push"),
    (Act::Publish, "vsce publish"),
    (Act::Deploy, "vercel --prod"),
    (Act::Deploy, "vercel deploy --prod"),
    (Act::Deploy, "netlify deploy --prod"),
    (Act::Deploy, "netlify-cli deploy --prod"),
    (Act::Delete, "gh repo delete"),
    (Act::Delete, "gh release delete"),
    (Act::Delete, "npm unpublish"),
];

/// 바깥에 내지 않는 하위 명령. 앞에 값 없는 옵션이 와도(`pnpm -r test publish`) 알아본다.
const LOCAL: [&str; 17] = [
    "test", "run", "build", "check", "clippy", "doc", "bench", "exec", "install", "add", "lint",
    "dev", "start", "pull", "logs", "ls", "env",
];

/// 승인 글에서 줄이는 자유 글 옵션. 값은 무엇에 대한 일인지를 바꾸지 않는다. 뒤 묶음(짧은 옵션)은 `gh release`에서 값이 글일 때만이다.
const NOTES: [&str; 7] = [
    "--notes",
    "--notes-file",
    "--title",
    "--body",
    "--body-file",
    "--message",
    "--description",
];
const SHORT_NOTES: [&str; 5] = ["-n", "-t", "-b", "-m", "-F"];
/// 비밀 값을 받는 옵션과 환경 변수 이름의 조각. 승인 글은 기록과 질문에 남으므로 값을 적지 않는다.
const SECRETS: [&str; 6] = ["TOKEN", "SECRET", "PASS", "AUTH", "API_KEY", "OTP"];

fn secret(name: &str) -> bool {
    let name = name.to_uppercase().replace('-', "_");
    SECRETS.iter().any(|s| name.contains(s))
}

/// 한 번 쓰는 승인이 살아 있는 시간(초). 물은 때부터 답까지, 답한 때부터 쓸 때까지 각각이다.
pub const TTL: i64 = 24 * 60 * 60;
/// 상시 승인의 기본 기한(일).
pub const STANDING_DAYS: u32 = 90;
/// 쓴 승인으로 같은 세션이 같은 명령을 다시 부를 수 있는 시간(초). 실패한 명령의 재시도와 겹쳐 등록된 hook이 헛막히지 않게 한다.
const RETRY: i64 = 10 * 60;

/// 승인 결정이 `extra.approval`에 담는 내용. 커밋과 기한은 결정의 `sha`·`expires_at`이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub acts: Vec<Act>,
    /// 승인할 명령([`Gated::key`]). 상시 승인이면 `*`·`**`를 쓸 수 있다.
    pub command: String,
    /// 상시 승인의 기한(일). 없으면 한 번 쓰는 승인이다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<SessionId>,
    /// 묶어 물은 승인이면 그 내용이다. `command`는 명령들을 줄바꿈으로 이은 것이라 어느 명령 하나와도 맞지 않는다:
    /// 묶음을 모르는 옛 판은 통과시키지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<Bundle>,
}

/// 묶어 물은 승인(설계 8.10절).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    /// 적힌 차례대로 도는 명령들.
    pub steps: Vec<bundle::Step>,
    /// 명령이 부르는 스크립트들의 지문([`bundle::digest`]).
    pub scripts: String,
    /// 승인을 쓴 도구 호출의 ID. 같은 호출을 두 번 본 hook(두 번 등록)만 다시 통과시킨다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_call: Option<String>,
}

/// 승인 결정의 답. 다른 글은 받지 않는다: 글로 적은 답은 기계가 승인인지 가릴 수 없다.
pub const YES: &str = "승인";
pub const NO: &str = "거절";

impl Decision {
    pub fn approval(&self) -> Option<Approval> {
        serde_json::from_value(self.extra.get("approval")?.clone()).ok()
    }

    pub fn set_approval(&mut self, approval: &Approval) {
        if let Ok(value) = serde_json::to_value(approval) {
            self.extra.insert("approval".into(), value);
        }
    }

    /// 승인을 쓴다. 같은 세션의 재시도가 아닌데 이미 썼으면 거짓이다. `update_state`의 잠금 안에서 부른다.
    /// `call`은 도구 호출의 ID다.
    pub fn use_approval(&mut self, sid: &SessionId, call: Option<&str>, now: i64) -> bool {
        let Some(mut approval) = self.approval() else {
            return false;
        };
        if approval.used_at.is_some() {
            return approval.retried(sid, call, now);
        }
        if let Some(bundle) = &mut approval.bundle {
            bundle.used_call = call.map(String::from);
        }
        approval.used_at = Some(now);
        approval.used_by = Some(sid.clone());
        self.set_approval(&approval);
        true
    }
}

impl Approval {
    fn retried(&self, sid: &SessionId, call: Option<&str>, now: i64) -> bool {
        // 묶음은 실패한 뒤 다시 돌지 않는다: 이미 돈 앞 명령이 두 번 돈다
        let same = match &self.bundle {
            Some(bundle) => call.is_some() && bundle.used_call.as_deref() == call,
            None => true,
        };
        same && self.used_by.as_ref() == Some(sid)
            && self.used_at.is_some_and(|at| now - at <= RETRY)
    }

    /// 이 승인이 다루는 명령인가.
    fn covers(&self, gated: &Gated) -> bool {
        let all = |acts: &[Act]| gated.acts.iter().all(|a| acts.contains(a));
        match (&self.bundle, self.days) {
            (Some(bundle), _) => {
                let mut steps = bundle.steps.iter();
                steps.any(|step| step.command == gated.key && all(&step.acts))
            }
            (None, None) => all(&self.acts) && self.command == gated.key,
            (None, Some(_)) => all(&self.acts) && whole_text(&self.command, &gated.key),
        }
    }
}

/// 승인을 받아야 하는 명령 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gated {
    /// 그 명령이 하는 일의 갈래. 스크립트 하나가 공개도 하고 삭제도 할 수 있다.
    pub acts: Vec<Act>,
    /// 승인과 견주는 글. 폴더, 환경 변수, 명령과 인자를 담고 자유 글은 `…`로 줄인다.
    pub key: String,
    /// 풀지 못한 변수나 치환이 있어 무엇에 대한 일인지 모른다.
    pub open: bool,
}

impl Gated {
    /// 명령이 판이나 커밋을 스스로 밝히는가. 밝히지 않는 배포·공개의 승인은 HEAD에 묶는다.
    pub fn names_version(&self) -> bool {
        self.key.split_whitespace().any(|word| {
            word.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .any(versioned)
        })
    }
}

/// `1.2`, `v1.2.3`(IP 주소는 아니다)이나 7자 이상의 커밋 해시(숫자뿐이면 날짜나 번호로 본다).
fn versioned(part: &str) -> bool {
    let numbers: Vec<&str> = part.trim_start_matches('v').split('.').collect();
    let digits = |n: &&str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let hex = (7..=40).contains(&part.len())
        && part.bytes().all(|b| b.is_ascii_hexdigit())
        && part.bytes().any(|b| b.is_ascii_digit())
        && part.bytes().any(|b| b.is_ascii_alphabetic());
    hex || ((2..=3).contains(&numbers.len()) && numbers.iter().all(digits))
}

/// `*`만 아는 글자 견주기. `*`는 `/`를 넘지 않는다. 되짚지 않는다: `*`가 많은 글이 hook의 기한을 넘기면 모든 규칙이 꺼진다.
pub(super) fn wild(pattern: &str, text: &str) -> bool {
    let part = |pattern: &str, text: &str| {
        let mut pieces = pattern.split('*');
        let Some(mut rest) = text.strip_prefix(pieces.next().unwrap_or_default()) else {
            return false;
        };
        let Some(last) = pieces.next_back() else {
            return rest.is_empty();
        };
        for piece in pieces {
            match rest.find(piece) {
                Some(at) => rest = &rest[at + piece.len()..],
                None => return false,
            }
        }
        rest.ends_with(last)
    };
    let (pattern, text): (Vec<_>, Vec<_>) =
        (pattern.split('/').collect(), text.split('/').collect());
    pattern.len() == text.len() && pattern.iter().zip(text).all(|(p, t)| part(p, t))
}

/// 낱말 하나. 경로는 뒤쪽 마디만 적어도 맞는다(`deploy-*.sh`와 `/tmp/deploy-1.sh`).
/// 공백이 든 낱말(SQL, 메시지)은 공백이 든 꼴(`'drop table'`)로만, 그 글이 들어 있으면 맞는다.
fn word_hit(pattern: &str, word: &str) -> bool {
    let squeeze = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let (pattern, word) = (squeeze(pattern), squeeze(word));
    if pattern.contains(' ') || word.contains(' ') {
        return pattern.contains(' ') && word.contains(&pattern);
    }
    // 마디 수가 같은 뒤쪽만 맞을 수 있다
    let mut cuts = word.rmatch_indices('/');
    let tail = cuts.nth(pattern.matches('/').count());
    wild(
        &pattern,
        tail.map_or(word.as_str(), |(at, _)| &word[at + 1..]),
    )
}

/// 막는 꼴: 명령(과 원격 호스트)이 그것이고 나머지 낱말이 순서대로 나온다. 사이에 다른 낱말이 있어도 된다.
/// `dir`은 그 명령이 도는 폴더다: `cd scripts && ./deploy.sh`도 `scripts/deploy.sh`다.
fn caught(pattern: &Run, run: &Run, dir: &str) -> bool {
    if pattern.remote != run.remote {
        return false;
    }
    let (mut want, mut have) = (pattern.words.as_slice(), run.words.as_slice());
    if let (true, [_, asked, more @ ..], [_, host, words @ ..]) = (run.remote, want, have) {
        // 호스트를 모르면(`ssh $H …`) 어디든 될 수 있다
        if !run.vars.contains(&1) && !word_hit(asked, host) {
            return false;
        }
        (want, have) = (more, words);
    }
    let Some((head, rest)) = want.split_first() else {
        return true;
    };
    let Some((name, words)) = have.split_first() else {
        return false;
    };
    // 명령 이름을 모르면(`$CLI release create`) 나머지 낱말로만 본다
    let blind = run.vars.contains(&(run.words.len() - have.len())) && !rest.is_empty();
    let named =
        blind || word_hit(head, &format!("{dir}/{name}")) || word_hit(head, &command_name(name));
    // `ssh`는 인자를 이어 보내므로 따옴표로 묶은 자리가 남지 않는다: 낱말로 풀어 견준다
    let cut = |list: &[String]| -> Vec<String> {
        let words = list.iter().flat_map(|w| w.split_whitespace());
        match run.remote {
            true => words.map(String::from).collect(),
            false => list.to_vec(),
        }
    };
    let (rest, words) = (cut(rest), cut(words));
    let mut left = words.iter();
    named
        && pattern.env.iter().all(|e| run.env.contains(e))
        && rest.iter().all(|p| left.any(|w| word_hit(p, w)))
}

/// 뻔한 명령인가. 하위 명령 앞에는 옵션과 그 값만 올 수 있다: `npm test -- src/publish`와 `gh pr create --label release`는 아니다.
fn obvious(pattern: &Run, run: &Run) -> bool {
    let (Some((head, want)), Some((name, words))) =
        (pattern.words.split_first(), run.words.split_first())
    else {
        return false;
    };
    if run.remote || !(run.vars.contains(&0) || command_name(name) == *head) {
        return false;
    }
    let option = |at: usize| words.get(at).is_some_and(|w| w.starts_with('-'));
    let after = |at: usize| at.checked_sub(1).is_some_and(option);
    let local = |at: usize| words.get(at).is_some_and(|w| LOCAL.contains(&w.as_str()));
    // 옵션도 옵션의 값도 아닌 낱말(`cargo +nightly`의 `+nightly`는 옵션이다)
    let plain = |at: usize| !option(at) && !words[at].starts_with('+') && (local(at) || !after(at));
    let subs = want.iter().take_while(|w| !w.starts_with('-')).count();
    let (subs, options) = want.split_at(subs);
    let mut at = 0;
    for sub in subs {
        while words
            .get(at)
            .is_some_and(|w| *sub != "*" && !w.eq_ignore_ascii_case(sub))
        {
            if plain(at) {
                return false;
            }
            at += 1;
        }
        // `pnpm --filter publish test`의 `publish`는 옵션의 값이다
        if at >= words.len() || (after(at) && local(at + 1)) {
            return false;
        }
        at += 1;
    }
    // `vercel --prod`의 자리에는 올릴 폴더만 온다: `vercel build --prod`는 로컬 빌드다
    let other = |at: &usize| plain(*at) && !words[*at].contains(['/', '.']);
    if subs.is_empty() && (0..words.len()).any(|at| other(&at)) {
        return false;
    }
    let mut left = words[at..].iter();
    options
        .iter()
        .all(|p| left.any(|w| w.eq_ignore_ascii_case(p)))
}

/// 명령 전체가 맞는가: `*`는 낱말 안, 홀로 선 `**`는 남은 낱말 몇 개든.
fn whole(pattern: &[&str], words: &[&str]) -> bool {
    let (mut p, mut w, mut star) = (0, 0, None);
    while w < words.len() {
        match (pattern.get(p), star) {
            (Some(&"**"), _) => {
                star = Some((p, w));
                p += 1;
            }
            (Some(want), _) if wild(want, words[w]) => (p, w) = (p + 1, w + 1),
            // 마지막 `**`가 낱말 하나를 더 맡는다
            (_, Some((at, from))) => {
                star = Some((at, from + 1));
                (p, w) = (at + 1, from + 1);
            }
            _ => return false,
        }
    }
    pattern[p..].iter().all(|p| *p == "**")
}

fn whole_text(pattern: &str, key: &str) -> bool {
    let (pattern, key) = (pattern.replace('"', ""), key.replace('"', ""));
    let pattern: Vec<&str> = pattern.split_whitespace().collect();
    let key: Vec<&str> = key.split_whitespace().collect();
    whole(&pattern, &key)
}

/// `gh release …`인가. `-n`·`-t`·`-d` 같은 짧은 옵션은 명령마다 뜻이 다르다.
fn gh_release(words: &[String]) -> bool {
    let mut words = words.iter().take(8).skip_while(|w| command_name(w) != "gh");
    words.next();
    while let Some(word) = words.next() {
        if ["-R", "--repo"].contains(&word.as_str()) {
            words.next();
        } else if !word.starts_with('-') {
            return word == "release";
        }
    }
    false
}

/// 값이 자유 글인 옵션인가.
fn takes_note(words: &[String], option: &str) -> bool {
    NOTES.contains(&option) || (SHORT_NOTES.contains(&option) && gh_release(words))
}

/// 그 옵션이 다른 옵션의 값이 아니라 옵션으로 쓰였는가(`--title --dry-run`은 아니다).
fn flag(words: &[String], names: &[&str]) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let before = at.checked_sub(1).and_then(|i| words.get(i));
        names.iter().any(|n| word.eq_ignore_ascii_case(n))
            && !before.is_some_and(|b| takes_note(words, b))
            && words.get(at + 1).is_none_or(|next| next != "false")
    })
}

/// 실제로 하지 않는 실행: dry-run과 도움말, 초안으로만 만드는 릴리스. `DRY_RUN=1`은 `obvious`한 도구들이 보지 않는다.
fn harmless(run: &Run, obvious: bool) -> bool {
    let words = &run.words;
    let dry = [
        "--dry-run",
        "--dryrun",
        "--dry-run=client",
        "--dry-run=server",
        "--dry-run=true",
        "dry_run=true",
        "dry-run=true",
        "dryrun=true",
        "--help",
        "-WhatIf",
    ];
    let set = |e: &String| {
        let (name, value) = e.split_once('=').unwrap_or_default();
        let on = ["1", "true", "yes"]
            .iter()
            .any(|v| value.eq_ignore_ascii_case(v));
        on && ["DRY_RUN", "DRYRUN"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
    };
    let own = |tool: &str, option: &str| {
        let host = if run.remote { 2 } else { 0 };
        words.get(host).is_some_and(|w| command_name(w) == tool) && flag(words, &[option])
    };
    flag(words, &dry)
        || words.last().is_some_and(|w| w == "-h")
        || (!obvious && run.env.iter().any(set))
        || (gh_release(words) && flag(words, &["--draft", "--draft=true", "-d"]))
        || own("make", "-n")
        || own("cargo", "-n")
        || own("ansible-playbook", "--check")
}

const SPECIAL: &str = ";|&()<>#{}";

/// 주소 속의 비밀번호(`postgres://u:pw@h/`)를 뺀 글. 계정은 대상을 가르므로 남긴다(호스트가 같은 DB 풀러).
/// `http`의 계정 자리는 토큰일 수 있어 함께 뺀다.
fn masked(word: &str) -> String {
    let hidden = word.split_once("://").and_then(|(scheme, rest)| {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let at = rest[..end].rfind('@')?;
        let user = match rest[..at].split_once(':') {
            _ if scheme.ends_with("http") || scheme.ends_with("https") => "",
            Some((user, _)) => &rest[..=user.len()],
            None => return None,
        };
        Some(format!("{scheme}://{user}…{}", &rest[at..]))
    });
    hidden.unwrap_or_else(|| word.into())
}

/// 승인 글에 남는 자리에 모르는 값이 있는가. 비밀번호 자리의 변수는 무엇에 대한 일인지를 바꾸지 않는다: 값을 적으라고 하지 않는다.
fn unsure(word: &str) -> bool {
    masked(word).contains(['$', '`', '('])
}

/// 한 낱말을 셸에 다시 넣어도 같은 낱말이 되게 적는다. 따옴표와 백틱은 뺀다(거절문을 그대로 붙여 넣을 수 있어야 한다).
fn quoted(word: &str) -> String {
    let word = masked(word).replace(['\'', '"', '`'], "");
    let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
    if word.is_empty() || word.contains(|c: char| c.is_whitespace() || SPECIAL.contains(c)) {
        format!("\"{word}\"")
    } else {
        word
    }
}

/// 승인과 견주는 글과, 풀지 못한 변수가 남았는가. `dir`은 레포 루트 기준 폴더다(`ssh` 안쪽이면 그쪽의 폴더).
/// 이 글을 다시 읽으면 같은 글이 나온다: `decision add --approve`가 거절문의 글을 그대로 받는다.
fn render(run: &Run, dir: &str) -> (String, bool) {
    let mut open = dir == "?";
    let mut parts: Vec<String> = Vec::new();
    if !dir.is_empty() {
        parts.push(format!("cd {} &&", quoted(dir)));
    }
    let env = run.env.iter().filter_map(|e| {
        let (name, _) = e.split_once('=')?;
        match name {
            // 실행 파일을 찾는 자리일 뿐이다
            _ if name.eq_ignore_ascii_case("PATH") => None,
            _ if secret(name) => Some(format!("{name}=…")),
            _ => {
                open |= run.loose.contains(e) && unsure(e);
                Some(quoted(e))
            }
        }
    });
    parts.extend(env);
    parts.extend(run.via.iter().map(|word| match word.split_once('=') {
        Some((name, _)) if name.starts_with("--") && secret(name) => format!("{name}=…"),
        _ => {
            open |= run.loose.contains(word) && unsure(word);
            quoted(word)
        }
    }));
    // 앞에 붙일 `ssh <호스트>`의 낱말 수
    let host = if run.remote { 2 } else { 0 };
    for (at, word) in run.words.iter().enumerate().skip(host) {
        let before = at.checked_sub(1).and_then(|i| run.words.get(i));
        let unknown = run.vars.contains(&at) && (at == host || unsure(word));
        let note = before.is_some_and(|b| {
            let short = SHORT_NOTES.contains(&b.as_str());
            (takes_note(&run.words, b) && (!short || unknown || word.contains(char::is_whitespace)))
                || (b.starts_with("--") && !b.contains('=') && secret(b))
        });
        let inline = word.split_once('=').map(|(name, _)| name);
        let inline = inline.filter(|n| NOTES.contains(n) || (n.starts_with("--") && secret(n)));
        parts.push(match inline {
            _ if note => "…".into(),
            Some(name) => format!("{name}=…"),
            // 설치 자리와 확장자는 같은 명령을 다르게 보이게 할 뿐이다. 스크립트는 경로를 남긴다
            None if at == host && word.to_lowercase().ends_with(".exe") => command_name(word),
            None => quoted(word),
        });
        open |= unknown && !note && inline.is_none();
    }
    if !run.remote {
        return (parts.join(" "), open);
    }
    open |= run.vars.contains(&1);
    // 원격 명령은 따옴표 한 겹에 담는다. 그 안의 낱말은 특수 글자를 빼고 적는다
    let moved = !dir.is_empty();
    let text = parts.split_off(usize::from(moved)).join(" ");
    let text = text.replace(|c: char| c == '"' || SPECIAL.contains(c), " ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = match parts.first() {
        Some(cd) => format!("\"{} {text}\"", cd.replace('"', "")),
        None => text,
    };
    let ssh: Vec<String> = run.words.iter().take(host).map(|w| quoted(w)).collect();
    (format!("{} {text}", ssh.join(" ")), open)
}

/// 꼴 하나를 읽는다. 명령 하나가 아니면 `None`이다.
fn pattern(text: &str) -> Option<Run> {
    let mut found = runs(text, Dialect::Bash, &mut |_, _| None);
    let only = found.pop().filter(|_| found.is_empty())?;
    let broad = only
        .words
        .first()
        .is_none_or(|w| w.trim_matches('*').is_empty());
    (!broad && only.vars.is_empty()).then_some(only)
}

impl Policy {
    fn lists(&self) -> [(Act, &Vec<String>); 3] {
        [
            (Act::Deploy, &self.deploy),
            (Act::Publish, &self.publish),
            (Act::Delete, &self.delete),
        ]
    }

    /// 명령 하나로 읽히지 않는 꼴. 설정 검증이 정책 오류로 알린다: 말없이 버리면 막는 줄 알고 배포한다.
    pub fn broken(&self) -> Option<&str> {
        let all = self.lists().into_iter().flat_map(|(_, list)| list);
        all.chain(&self.pass)
            .find(|text| pattern(text).is_none())
            .map(String::as_str)
    }

    /// 작업 트리의 설정(`self`)과 기본 브랜치에 커밋된 설정을 합친다. 막는 꼴은 어느 쪽에 있어도 막고, 통과는 둘 다에 있어야 한다.
    /// 그래서 막는 꼴을 지우거나 통과를 늘리는 변경은 기본 브랜치에 들어간 뒤에 듣는다.
    pub fn with_base(own: Option<Self>, base: Option<Self>) -> Option<Self> {
        let (Some(mut own), Some(base)) = (own.clone(), base.clone()) else {
            return own.or(base);
        };
        own.pass.retain(|p| base.pass.contains(p));
        for (mine, theirs) in [
            (&mut own.deploy, base.deploy),
            (&mut own.publish, base.publish),
            (&mut own.delete, base.delete),
        ] {
            mine.extend(theirs);
        }
        Some(own)
    }

    /// 명령 글에서 승인을 받아야 하는 명령들. `place`는 옮긴 폴더를 레포 루트 기준으로 바꾼다.
    pub fn gated(
        &self,
        command: &str,
        dialect: Dialect,
        place: &dyn Fn(&str) -> String,
        read: Read,
    ) -> Vec<Gated> {
        let listed = self.lists().into_iter();
        let listed =
            listed.flat_map(|(act, list)| list.iter().map(move |t| (act, t.as_str(), false)));
        let gates: Vec<(Act, Run, bool)> = listed
            .chain(OBVIOUS.iter().map(|(act, text)| (*act, *text, true)))
            .filter_map(|(act, text, known)| Some((act, pattern(text)?, known)))
            .collect();
        // 견주는 글과 같은 꼴로 적는다(`./`, 따옴표)
        let pass: Vec<String> = self
            .pass
            .iter()
            .filter_map(|text| Some(render(&pattern(text)?, "").0))
            .collect();
        let mut out: Vec<Gated> = Vec::new();
        let placed = |run: &Run| match run.remote {
            true => run.dir.clone(),
            false => place(&run.dir),
        };
        for run in runs(command, dialect, read) {
            let dir = placed(&run);
            // `pnpm vercel --prod`와 `yarn vercel --prod`는 그 도구를 바로 부른다
            let tool = run.words.first().map(|w| command_name(w));
            let tool = tool.filter(|tool| ["pnpm", "yarn"].contains(&tool.as_str()));
            let direct = tool.map(|tool| {
                let words: Vec<&str> = run.words.iter().map(String::as_str).collect();
                let skip = 1 + options(&tool, &words[1..]);
                Run {
                    words: run.words[skip..].to_vec(),
                    vars: run
                        .vars
                        .iter()
                        .filter_map(|at| at.checked_sub(skip))
                        .collect(),
                    ..run.clone()
                }
            });
            let hit = |gate: &Run, known: bool, run: &Run| match known {
                true => obvious(gate, run),
                false => caught(gate, run, &dir),
            };
            let hits = gates.iter().filter(|(_, gate, known)| {
                hit(gate, *known, &run) || direct.as_ref().is_some_and(|run| hit(gate, *known, run))
            });
            let hits: Vec<(Act, bool)> = hits.map(|(act, _, known)| (*act, *known)).collect();
            if hits.is_empty() {
                continue;
            }
            let known = hits.iter().all(|(_, known)| *known);
            let asked = run.outer.as_deref().unwrap_or(&run);
            if harmless(&run, known) || harmless(asked, known && run.outer.is_none()) {
                continue;
            }
            let (bare, _) = render(asked, "");
            if pass.iter().any(|p| whole_text(p, &bare)) {
                continue;
            }
            let (key, open) = render(asked, &placed(asked));
            let at = out.iter().position(|g| g.key == key).unwrap_or_else(|| {
                out.push(Gated {
                    acts: Vec::new(),
                    key,
                    open,
                });
                out.len() - 1
            });
            let all = [Act::Deploy, Act::Publish, Act::Delete];
            let had = std::mem::take(&mut out[at].acts);
            let has = |act: &Act| had.contains(act) || hits.iter().any(|(hit, _)| hit == act);
            out[at].acts = all.into_iter().filter(has).collect();
        }
        out
    }
}

/// Git Bash의 `/c/…`를 Windows 경로로 바꾼 것.
fn local(path: &str) -> String {
    let bytes = path.as_bytes();
    let drive = bytes.first() == Some(&b'/')
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
        && matches!(bytes.get(2), None | Some(b'/'));
    // Git Bash의 `/tmp`는 Windows의 임시 폴더다
    if let Some(rest) = path.strip_prefix("/tmp/").filter(|_| cfg!(windows)) {
        return path_text(&std::env::temp_dir().join(rest));
    }
    match path.get(1..2).filter(|_| cfg!(windows) && drive) {
        Some(letter) => format!("{}:/{}", letter.to_uppercase(), path.get(3..).unwrap_or("")),
        None => path.to_string(),
    }
}

/// `cwd`에서 `dir`로 옮긴 뒤 `path`가 가리키는 파일. 어디로 옮겼는지 모르면 없다.
pub fn reach(cwd: &Path, dir: &str, path: &str) -> Option<PathBuf> {
    (dir != "?").then(|| cwd.join(local(dir)).join(local(path)))
}

/// `cwd`에서 `dir`로 옮긴 자리의 레포 루트 기준 경로. 루트면 빈 글, 밖이면 절대 경로다.
pub fn place(cwd: &Path, root: &Path, dir: &str) -> String {
    if dir == "?" {
        return dir.into();
    }
    let at = cwd.join(local(dir));
    // `repo_relative`는 루트 자신도 밖으로 보아 자식 하나를 붙여 견준다
    let child = path_text(&at.join("x"));
    match repo_relative(&child, cwd, root, &mut Path::to_path_buf) {
        Some(rel) => rel.trim_end_matches('x').trim_end_matches('/').to_string(),
        None => path_text(&at),
    }
}

/// 승인 기록이 이 명령을 통과시키는가.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// 통과. ID가 있으면 이번에 쓰는 한 번짜리 승인이다.
    Go(Option<DecisionId>),
    /// 아직 쓰지 않은 묶음 승인의 명령이다. 호출 전체가 그 묶음과 맞아야 통과한다.
    Bundle(DecisionId, Bundle),
    /// 막는 까닭.
    Stop(String),
}

/// 새 결정부터 본다: 나중의 거절과 새 질문이 앞선 승인을 이긴다.
pub fn judge(
    state: &State,
    gated: &Gated,
    head: Option<&Sha>,
    (sid, call): (&SessionId, Option<&str>),
    now: i64,
) -> Judged {
    let live = |d: &Decision| d.expires_at.is_none_or(|at| now <= at);
    let open = |d: &&Decision| d.status == DecisionStatus::Open && live(d);
    if let Some(held) = state.decisions.iter().filter(open).find(|d| {
        gated
            .acts
            .iter()
            .any(|a| d.blocks.iter().any(|b| b == a.as_str()))
    }) {
        return Judged::Stop(format!(
            "열린 결정 {}가 이 갈래의 일을 멈춰 두었다",
            held.id
        ));
    }
    let mut why = "사람의 승인 기록이 없다".to_string();
    for d in state.decisions.iter().rev() {
        let Some(approval) = d.approval() else {
            continue;
        };
        if !approval.covers(gated) {
            continue;
        }
        match d.status {
            DecisionStatus::Open if live(d) => {
                return Judged::Stop(format!("결정 {}가 아직 사람의 답을 기다린다", d.id));
            }
            DecisionStatus::Answered => {}
            _ => continue,
        }
        if d.answer.as_deref() != Some(YES) {
            // 상시 승인을 거절한 것은 매번 물으라는 뜻이다
            if approval.days.is_some() {
                continue;
            }
            return Judged::Stop(format!("결정 {}에서 거절됐다", d.id));
        }
        let mut stop = |text: String| why = text;
        if d.extra.get("human_turn") != Some(&serde_json::json!(true)) {
            stop(format!(
                "결정 {}의 답이 사람 입력인지 확인되지 않았다",
                d.id
            ));
        } else if !live(d) {
            stop(format!("결정 {}의 승인이 만료됐다", d.id));
        } else if let Some(sha) = d.sha.as_ref().filter(|s| Some(*s) != head) {
            stop(format!(
                "결정 {}의 승인은 커밋 {}에 대한 것인데 지금 HEAD는 {}다",
                d.id,
                sha.short(7),
                head.map_or("알 수 없음", |h| h.short(7))
            ));
        } else if approval.days.is_some() || approval.retried(sid, call, now) {
            return Judged::Go(None);
        } else if approval.used_at.is_some() {
            stop(match approval.bundle {
                Some(_) => format!(
                    "결정 {}의 묶음 승인은 이미 썼다. 앞 명령이 실패해 돌지 않은 명령도 다시 묻는다",
                    d.id
                ),
                None => format!("결정 {}의 승인은 이미 썼다(한 번 쓴다)", d.id),
            });
        } else if let Some(bundle) = approval.bundle {
            return Judged::Bundle(d.id.clone(), bundle);
        } else {
            return Judged::Go(Some(d.id.clone()));
        }
    }
    Judged::Stop(why)
}

/// 이 호출이 승인을 받아야 하는 명령들. 한 호출에서 한 번만 계산한다.
pub(super) fn found(input: &HookInput, facts: &mut dyn Facts) -> Vec<Gated> {
    if let Some(cached) = call::with(|call| call.gated.clone()) {
        return cached;
    }
    let list = scan(input, facts);
    call::with(|call| call.gated = Some(list.clone()));
    list
}

/// 규칙을 보기 전에 T-21의 거부를 걸어 둔다: 앞 규칙이 훅의 기한을 넘겨도 승인받을 명령이 통과하지 않는다.
pub(super) fn hold(input: &HookInput, facts: &mut dyn Facts) {
    if call::with(|call| call.gated.is_some()) {
        // 이미 판정해 걸었다. 작업 트리의 꼴만 보고 거두지 않는다
        return;
    }
    if facts.approval_settled() {
        found(input, facts);
    } else {
        suspect(input, facts);
    }
}

/// 기본 브랜치의 설정을 git에 묻기 전에, 이미 아는 꼴에 걸리는 명령이면 거부를 걸어 둔다.
fn suspect(input: &HookInput, facts: &mut dyn Facts) {
    let Ok(own) = facts.config().map(|c| c.approval.clone()) else {
        return;
    };
    let own = Policy {
        pass: Vec::new(),
        ..own.unwrap_or_default()
    };
    arm(&gated_by(&own, input, facts), facts);
}

fn arm(list: &[Gated], facts: &mut dyn Facts) {
    facts.hold("T-21", list.first().map(|gated| late(&gated.key)));
}

fn scan(input: &HookInput, facts: &mut dyn Facts) -> Vec<Gated> {
    if !facts.approval_settled() {
        suspect(input, facts);
    }
    let list = match facts.approval() {
        Some(policy) => gated_by(&policy, input, facts),
        None => Vec::new(),
    };
    arm(&list, facts);
    list
}

fn gated_by(policy: &Policy, input: &HookInput, facts: &mut dyn Facts) -> Vec<Gated> {
    gated_with(policy, input, facts, &mut Vec::new())
}

/// `scripts`에는 읽으며 열어 본 스크립트를 담는다.
fn gated_with(
    policy: &Policy,
    input: &HookInput,
    facts: &mut dyn Facts,
    scripts: &mut Vec<(String, Option<String>)>,
) -> Vec<Gated> {
    let Some(tool) = input.tool.as_ref().filter(|t| !t.truncated) else {
        return Vec::new();
    };
    let (ToolKind::Shell(dialect), Some(command)) = (tool.kind, &tool.command) else {
        return Vec::new();
    };
    let root = call::root();
    let mut read = |dir: &str, path: &str| {
        let text = facts.file_text(&reach(&input.cwd, dir, path)?).yes()?;
        scripts.push((path.to_string(), text.clone()));
        text
    };
    policy.gated(
        command,
        dialect,
        &|dir| place(&input.cwd, &root, dir),
        &mut read,
    )
}

/// 호출 전체가 묶음과 맞지 않으면 막는 까닭.
fn unlike(
    (id, bundle): (&DecisionId, &Bundle),
    found: &[Gated],
    input: &HookInput,
    facts: &mut dyn Facts,
) -> Option<String> {
    let tool = input.tool.as_ref()?;
    let mut scripts = Vec::new();
    if let Some(policy) = facts.approval() {
        gated_with(&policy, input, facts, &mut scripts);
    }
    let whole = match (&tool.kind, &tool.command) {
        (ToolKind::Shell(dialect), Some(command)) => {
            bundle::chained(command, *dialect, found, &bundle.steps)
        }
        _ => false,
    };
    if !whole {
        let steps: Vec<&str> = bundle.steps.iter().map(|s| s.command.as_str()).collect();
        return Some(format!(
            "결정 {id}는 묶음 승인이다. 승인받은 명령만, 적힌 차례대로, `&&`로만 이은 한 줄로 한 번에 실행한다(`cd`는 끼워도 된다. 파이프·`;`·파일로 돌리기·다른 명령은 섞지 않는다): `{}`",
            steps.join("` && `")
        ));
    }
    (bundle::digest(&scripts) != bundle.scripts)
        .then(|| format!("결정 {id}를 연 뒤 명령이 부르는 스크립트의 내용이 바뀌었다"))
}

/// T-21
pub(super) fn t21(input: &HookInput, facts: &mut dyn Facts) -> Finding {
    let list = found(input, facts);
    if list.is_empty() {
        return Finding::None;
    }
    let (now, head) = (facts.now(), facts.head().yes());
    let call = input.tool.as_ref().and_then(|t| t.id.clone());
    let mut used = Vec::new();
    for gated in &list {
        let judged = if gated.open {
            Judged::Stop("값을 모르는 변수나 치환이 있어 무엇에 대한 일인지 알 수 없다. 값을 그대로 적어 다시 실행한다".into())
        } else {
            // 걸린 명령은 기록을 읽지 못해도 막는다: 기록을 망가뜨리는 것이 통과의 길이 되지 않게 한다
            match facts.state() {
                Known::Yes(state) => judge(
                    state,
                    gated,
                    head.as_ref(),
                    (&input.sid, call.as_deref()),
                    now,
                ),
                Known::Unknown(_) => Judged::Stop(
                    "승인 기록(`state.json`)을 읽지 못했다. `fullops doctor`로 본다".into(),
                ),
            }
        };
        let why = match judged {
            Judged::Go(id) => {
                used.extend(id);
                continue;
            }
            Judged::Bundle(id, bundle) => match unlike((&id, &bundle), &list, input, facts) {
                Some(why) => why,
                None => {
                    if !used.contains(&id) {
                        used.push(id);
                    }
                    continue;
                }
            },
            Judged::Stop(why) => why,
        };
        let why = if facts.approval_unread() {
            unread(&why)
        } else {
            why
        };
        let args = vec![gated.key.clone(), Act::labels(&gated.acts), why];
        return hit_case(gated.key.clone(), args, "");
    }
    for id in used {
        call::effect(Effect::UseApproval(id, call.clone()));
    }
    Finding::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{Bash, PowerShell};

    fn policy() -> Policy {
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
        Policy {
            deploy: list(&[
                "ssh prod bash deploy-*.sh deploy",
                "scripts/deploy.sh",
                "kubectl apply",
                "TARGET=prod make up",
            ]),
            publish: list(&["gh workflow run release.yml"]),
            delete: list(&[
                "psql 'drop database'",
                "dropdb",
                "ssh prod psql",
                "ssh db psql 'drop table'",
            ]),
            pass: list(&["./scripts/deploy.sh staging **"]),
        }
    }

    fn keys(command: &str, dialect: Dialect) -> Vec<String> {
        let root = Path::new(if cfg!(windows) { "C:/repo" } else { "/repo" });
        let mut read = |_: &str, path: &str| {
            let text = match path {
                "r.sh" => "gh release create \"$1\"",
                "t.sh" => "cargo test",
                "both.sh" => "gh release create v1\ngh repo delete o/r",
                _ => return None,
            };
            Some(text.to_string())
        };
        policy()
            .gated(command, dialect, &|dir| place(root, root, dir), &mut read)
            .into_iter()
            .map(|g| {
                let acts: Vec<&str> = g.acts.iter().map(|a| a.as_str()).collect();
                format!(
                    "{}: {}{}",
                    acts.join("+"),
                    g.key,
                    if g.open { " ?" } else { "" }
                )
            })
            .collect()
    }

    #[test]
    fn blocks_what_goes_out_and_lets_the_rest_run() {
        for (command, want) in [
            (
                "gh release create v1 --title \"새 판\" --notes-file /tmp/n.md",
                "publish: gh release create v1 --title … --notes-file …",
            ),
            (
                "cd /repo && gh release create v1",
                "publish: gh release create v1",
            ),
            (
                "cd packages/a && npm publish",
                "publish: cd packages/a && npm publish",
            ),
            (
                "cd ../other && npm publish 2>&1 | tail -3",
                "publish: cd OTHER && npm publish",
            ),
            (
                "PATH=/x NPM_TOKEN=x npx --yes twine upload dist/a",
                "publish: NPM_TOKEN=… twine upload dist/a",
            ),
            (
                "npm publish --otp 123456 --tag beta",
                "publish: npm publish --otp … --tag beta",
            ),
            (
                "ssh \"root@$IP\" 'bash /tmp/deploy-ab12.sh deploy'",
                "deploy: ssh $IP /tmp/deploy-ab12.sh deploy ?",
            ),
            (
                "gh release create \"v$V\"",
                "publish: gh release create v$V ?",
            ),
            (
                "G=gh; $G release create v1",
                "publish: gh release create v1",
            ),
            (
                "$(which gh) release create v1",
                "publish: $? release create v1 ?",
            ),
            (
                "bash -c 'gh release create v1'",
                "publish: gh release create v1",
            ),
            ("bash r.sh v1", "publish: r.sh v1"),
            ("bash <<'EOF'\ncargo publish\nEOF", "publish: cargo publish"),
            (
                "gh release edit v1 --draft=false",
                "publish: gh release edit v1 --draft=false",
            ),
            // 값 자리의 글은 옵션이 아니다
            (
                "gh release create v1 --title --draft",
                "publish: gh release create v1 --title …",
            ),
            (
                "gh workflow run release.yml -f version=1",
                "publish: gh workflow run release.yml -f version=1",
            ),
            (
                "ssh -p 22 root@prod 'bash /tmp/deploy-ab12.sh deploy ab12'",
                "deploy: ssh prod /tmp/deploy-ab12.sh deploy ab12",
            ),
            ("./scripts/deploy.sh prod", "deploy: scripts/deploy.sh prod"),
            (
                "cd scripts; ./deploy.sh prod",
                "deploy: cd scripts && deploy.sh prod",
            ),
            ("export TARGET=prod; make up", "deploy: TARGET=prod make up"),
            (
                "psql -c \"DROP  DATABASE x;\"",
                "delete: psql -c \"DROP DATABASE x;\"",
            ),
            ("vercel deploy --prod", "deploy: vercel deploy --prod"),
            (
                "npx vercel@latest ./out --prod",
                "deploy: vercel ./out --prod",
            ),
            ("pnpm -r publish", "publish: pnpm -r publish"),
            (
                "gh -R o/r release create v1",
                "publish: gh -R o/r release create v1",
            ),
            // 스크립트 하나가 두 갈래의 일을 한다
            ("bash both.sh", "publish+delete: both.sh"),
            // 값을 모르면 환경 변수와 짧은 옵션도 연다
            ("T=prod; TARGET=$T make up", "deploy: TARGET=prod make up"),
            (
                "TARGET=prod; export TARGET; make up",
                "deploy: TARGET=prod make up",
            ),
            (
                "TARGET=$T scripts/deploy.sh",
                "deploy: TARGET=$T scripts/deploy.sh ?",
            ),
            ("kubectl apply -n $NS", "deploy: kubectl apply -n $NS ?"),
            (
                "gh workflow run release.yml -F version=$V",
                "publish: gh workflow run release.yml -F version=$V ?",
            ),
            (
                "bash -euo pipefail scripts/deploy.sh",
                "deploy: scripts/deploy.sh",
            ),
            (
                "ssh db \"psql -c 'drop table x'\"",
                "delete: ssh db psql -c drop table x",
            ),
            // 떼어 낸 앞부분의 설정도 남는다
            (
                "node --env-file=.env.prod scripts/deploy.sh",
                "deploy: node --env-file=.env.prod scripts/deploy.sh",
            ),
            (
                "npm exec --workspace=prod -- vercel --prod",
                "deploy: npm exec --workspace=prod -- vercel --prod",
            ),
            (
                "uv run --env-file $E python -u scripts/deploy.sh",
                "deploy: uv run --env-file $E scripts/deploy.sh ?",
            ),
            (
                "TARGET=$(cat x); export TARGET; scripts/deploy.sh",
                "deploy: TARGET=$TARGET scripts/deploy.sh ?",
            ),
            (
                "SPEC='$.a' scripts/deploy.sh",
                "deploy: SPEC=$.a scripts/deploy.sh",
            ),
            (
                "TARGET=prod bash -c 'make up'",
                "deploy: TARGET=prod make up",
            ),
            ("pnpm vercel --prod", "deploy: pnpm vercel --prod"),
            (
                "yarn workspace @o/a npm publish",
                "publish: yarn workspace @o/a npm publish",
            ),
            ("cargo +nightly publish", "publish: cargo +nightly publish"),
            // npm은 이 변수를 보지 않는다
            ("DRY_RUN=1 npm publish", "publish: DRY_RUN=1 npm publish"),
            (
                "npm publish --dry-run false",
                "publish: npm publish --dry-run false",
            ),
            ("nice -n 5 corepack pnpm publish", "publish: pnpm publish"),
            // 안쪽 셸과 치환도 바깥의 환경 변수와 앞부분을 물려받는다
            (
                "npm exec --workspace=prod -c 'vercel --prod'",
                "deploy: npm exec --workspace=prod vercel --prod",
            ),
            (
                "uv run --env-file=prod.env bash -c 'scripts/deploy.sh'",
                "deploy: uv run --env-file=prod.env scripts/deploy.sh",
            ),
            (
                "export TARGET=prod; out=$(scripts/deploy.sh)",
                "deploy: TARGET=prod scripts/deploy.sh",
            ),
            (
                "TARGET=prod bash <<E\nmake up\nE",
                "deploy: TARGET=prod make up",
            ),
            (
                "npx --auth-token=abc vercel --prod",
                "deploy: npx --auth-token=… vercel --prod",
            ),
            // pnpm의 옵션
            (
                "pnpm -r exec npm publish",
                "publish: pnpm -r exec npm publish",
            ),
            (
                "pnpm --filter a vercel --prod",
                "deploy: pnpm --filter a vercel --prod",
            ),
            (
                "yarn --cwd a vercel --prod",
                "deploy: yarn --cwd a vercel --prod",
            ),
            // `<<<`의 다음 줄
            (
                "IFS=. read -r a b <<< \"$V\"\nnpm publish",
                "publish: npm publish",
            ),
            ("bash <<< 'npm publish'", "publish: npm publish"),
            // 같은 글이 만들어 부른 스크립트
            (
                "cat > d.sh <<'EOF'\nnpm publish\nEOF\nbash d.sh v1",
                "publish: d.sh v1",
            ),
            ("bash <<<'npm publish'", "publish: npm publish"),
            // 치환은 그때까지의 환경 변수와 폴더로 돈다
            ("export URL=$(vercel --prod)", "deploy: vercel --prod"),
            ("out=$(npm publish); cd b", "publish: npm publish"),
            (
                "cd a; TARGET=x; export TARGET; echo \"$(npm publish)\"; export TARGET=y",
                "publish: cd a && TARGET=x npm publish",
            ),
            // 이 PC의 환경 변수는 `ssh`를 건너가지 않는다
            (
                "export A=$B; ssh prod 'bash /tmp/deploy-1.sh deploy'",
                "deploy: ssh prod /tmp/deploy-1.sh deploy",
            ),
            // 주소 속의 비밀번호는 적지 않고, 값을 적으라고도 하지 않는다
            (
                "uv run --index-url=https://u:pw@h/ twine upload x",
                "publish: uv run --index-url=https://…@h/ twine upload x",
            ),
            (
                "uv run --token=$T --index-url=https://u:$T@h/ twine upload x",
                "publish: uv run --token=… --index-url=https://…@h/ twine upload x",
            ),
            (
                "psql \"postgres://u:$P@h/db\" -c 'drop database x'",
                "delete: psql postgres://u:…@h/db -c \"drop database x\"",
            ),
            (
                "psql \"postgres://$U:$P@h/db\" -c 'drop database x'",
                "delete: psql postgres://$U:…@h/db -c \"drop database x\" ?",
            ),
            (
                "DB=\"postgres://u:$P@h/db\" scripts/deploy.sh https://a?m=b@c d://e@f:g",
                "deploy: DB=postgres://u:…@h/db scripts/deploy.sh https://a?m=b@c d://e@f:g",
            ),
            (
                "A=1; scripts/deploy.sh \"(v$A)\"",
                "deploy: scripts/deploy.sh \"(v1)\"",
            ),
            (
                "yarn workspace a npm publish",
                "publish: yarn workspace a npm publish",
            ),
        ] {
            // 레포 밖 폴더는 절대 경로로 남는다
            let other = if cfg!(windows) { "C:/other" } else { "/other" };
            let repo = if cfg!(windows) { "/c/repo" } else { "/repo" };
            let command = command.replace("cd /repo", &format!("cd {repo}"));
            let want = want.replace("OTHER", other);
            let got = keys(&command, Bash);
            let got: Vec<String> = got
                .iter()
                .map(|k| k.replace("/repo/../other", "/other"))
                .collect();
            assert_eq!(got, [want], "{command}");
        }
        for (set, want) in [
            ("$env:TARGET = 'prod'", "TARGET=prod"),
            ("$Env:TARGET='prod'", "TARGET=prod"),
            ("$env:TARGET= 'prod'", "TARGET=prod"),
            ("cmd /c \"set TARGET=prod\"; $env:TARGET=$x", "TARGET=$x ?"),
            ("$env:TARGET = 'a' + 'b'", "TARGET=$TARGET ?"),
            ("$env:TARGET='v'+(git describe)", "TARGET=$TARGET ?"),
            ("$env:TARGET = 'v{0}'-f(git describe)", "TARGET=$TARGET ?"),
            ("$env:TARGET='c++'", "TARGET=c++"),
            ("$env:TARGET += 'b'", "TARGET=$TARGET ?"),
            ("$env:TARGET = Get-Content x", "TARGET=$TARGET ?"),
            ("$env:TARGET=(Get-X)", "TARGET=$TARGET ?"),
            ("$env:TARGET = (Get-X)", "\"TARGET=(Get-X)\" ?"),
            ("$env:TARGET=''", "TARGET="),
            ("$env:TARGET = ''; (Get-X)", "TARGET="),
            ("$env:TARGET = & ./x.ps1", "TARGET=$TARGET ?"),
            ("$env:TARGET=& ./x.ps1", "TARGET=$TARGET ?"),
            ("$env:TARGET+=''", "TARGET=$TARGET ?"),
            ("$env:Path += ';C:/x'; $env:TARGET = $null", "TARGET="),
            ("$env:TARGET = $true", "TARGET=True"),
        ] {
            let command = format!("{set}; & .\\scripts\\deploy.sh prod");
            let (env, open) = want.split_at(want.find(" ?").unwrap_or(want.len()));
            let want = format!("deploy: {env} scripts/deploy.sh prod{open}");
            assert_eq!(keys(&command, PowerShell), [want], "{command}");
        }
        assert_eq!(
            keys(
                "cmd /c \"set TARGET=prod&& scripts\\deploy.sh\"",
                PowerShell
            ),
            ["deploy: TARGET=prod scripts/deploy.sh"]
        );
        for command in [
            "$ok = 'scripts/deploy.sh' -in $files",
            "$p = 'scripts/deploy.sh' + '.bak'",
        ] {
            assert_eq!(keys(command, PowerShell), [] as [String; 0], "{command}");
        }
        for command in [
            // 보기, dry-run, 도움말, 초안
            "gh release list -L 1",
            "gh release view v1",
            "npm publish --dry-run",
            "cargo publish --dry-run --allow-dirty",
            "kubectl apply -f x.yml --dry-run=server",
            "gh workflow run release.yml -f dry_run=true",
            "DRY_RUN=1 ./scripts/deploy.sh prod",
            "gh release create v1 --draft",
            "gh release create --help",
            "ssh prod 'docker ps'",
            "ssh $IP 'docker ps'",
            "ssh dev 'bash /tmp/deploy-ab12.sh deploy'",
            "ssh prod 'sha256sum /tmp/deploy-ab12.sh deploy; cat /tmp/deploy-ab12.sh deploy'",
            "ssh prod 'bash /srv/deploy-1.sh.d/state.sh deploy'",
            "ssh prod 'bash /tmp/deploy-ab12.sh status'",
            // 레포가 통과로 적은 것
            "bash scripts/deploy.sh staging --fast",
            // 시험용 서버와 로컬 정리, 빌드
            "docker compose -p t up -d --build",
            "docker compose -p t down -v",
            "rm -rf target /tmp/x",
            "npm run build",
            "TARGET=dev make up",
            "bash t.sh",
            // 하위 명령의 자리가 아닌 낱말
            "cargo test publish",
            "cargo clippy -p publish",
            "npm test -- src/publish",
            "npm install publish",
            "gh pr create --label release --title create",
            "vercel build --prod",
            "vercel logs --prod",
            "cargo +nightly test publish",
            "pnpm -r test publish",
            "pnpm --filter publish test",
            "vercel --yes build --prod",
            "ssh db \"psql -c 'select 1'\"",
            // 하지 않는 실행
            "node --check scripts/deploy.sh",
            "bash -n scripts/deploy.sh",
            "gh workflow run release.yml -F dry_run=true",
            "cargo publish -n",
            // 글에 적힌 명령은 돌지 않는다
            "git commit -m 'gh release create v1'",
            "echo \"npm publish\"",
            "grep -rn 'npm publish' docs",
            "rg \"gh release create\" .",
            "cat > r2.sh <<'EOF'\ngh release create v1\nEOF",
            "gh pr create --title 'gh release create' --body \"$(cat <<'EOF'\nnpm publish\nEOF\n)\"",
        ] {
            assert_eq!(keys(command, Bash), [] as [String; 0], "{command}");
        }
    }

    #[test]
    fn a_key_reads_back_as_itself() {
        for command in [
            "gh release create v1 --notes 'a b' > log 2>&1",
            "ssh u@prod 'cd /srv && bash /tmp/deploy-1.sh deploy \"a b\"'",
            "psql -h h -c \"DROP DATABASE x;\"",
            "ssh prod 'psql -c \"DROP DATABASE x;\"' ",
            "cd packages/a && npm publish",
            "A=1 uv run --env-file=p.env python -u scripts/deploy.sh x",
            "npm exec --workspace=prod -- vercel --prod",
            "npx --auth-token=abc vercel --prod",
            "uv run --env-file=prod.env bash -c 'scripts/deploy.sh'",
        ] {
            let first = keys(command, Bash);
            let key = first[0].split_once(": ").unwrap().1;
            assert_eq!(keys(key, Bash), first, "{command}");
            assert_eq!(keys(key, PowerShell), first, "{command}");
        }
    }

    /// 여기서 늦으면 hook이 기한을 넘기고 모든 규칙이 꺼진다. 시간이 아니라 읽은 양으로 본다.
    #[test]
    fn repeated_scripts_are_read_up_to_a_limit() {
        let mut read = 0;
        let mut script = |_: &str, path: &str| {
            read += usize::from(path == "big.sh");
            (path == "big.sh").then(|| "echo x\n".repeat(10_000))
        };
        let command = "bash big.sh; ".repeat(50) + "npm publish";
        let found = policy().gated(&command, Bash, &|dir| dir.into(), &mut script);
        assert_eq!((found.len(), read), (1, 4));
        // 없는 파일도 여는 만큼 센다
        let mut opened = 0;
        let mut missing = |_: &str, _: &str| {
            opened += 1;
            None
        };
        let command = "./x.sh; ".repeat(1000) + "npm publish";
        let found = policy().gated(&command, Bash, &|dir| dir.into(), &mut missing);
        assert_eq!((found.len(), opened), (1, 64));
        // 긴 글이 hook의 기한을 넘기면 통과가 된다
        let arrows = format!("npm publish\necho {}", ">".repeat(99_000));
        let sets: String = (0..6_000).map(|i| format!("$env:A{i}=$(a)\n")).collect();
        for (text, dialect) in [(arrows, Bash), (sets + "npm publish", PowerShell)] {
            let started = std::time::Instant::now();
            let found = policy().gated(&text, dialect, &|dir| dir.into(), &mut |_, _| None);
            assert_eq!(found.len(), 1);
            assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
        }
    }

    #[test]
    fn broken_patterns_are_named() {
        for bad in ["", "*", "a; b", "'x", "$X y"] {
            let policy = Policy {
                delete: vec!["dropdb".into(), bad.into()],
                ..Policy::default()
            };
            assert_eq!(policy.broken(), Some(bad));
        }
        assert_eq!(policy().broken(), None);
    }

    #[test]
    fn loosening_waits_for_the_base_branch() {
        let with = |deploy: &[&str], pass: &[&str]| {
            let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
            Some(Policy {
                deploy: list(deploy),
                pass: list(pass),
                ..Policy::default()
            })
        };
        let merged = Policy::with_base(with(&["b"], &["p", "q"]), with(&["a"], &["q"]));
        assert_eq!(merged, with(&["b", "a"], &["q"]));
        assert_eq!(
            Policy::with_base(None, with(&["a"], &[])),
            with(&["a"], &[])
        );
        assert_eq!(
            Policy::with_base(with(&["a"], &["p"]), None),
            with(&["a"], &["p"])
        );
        assert_eq!(Policy::with_base(None, None), None);
    }

    #[test]
    fn versions_and_commits_are_recognized() {
        let names = |key: &str| {
            let gated = Gated {
                acts: vec![Act::Deploy],
                key: key.into(),
                open: false,
            };
            gated.names_version()
        };
        assert!(names("gh release create v2.14.0") && names("deploy.sh deploy 3f9c1e2b"));
        assert!(names("gh workflow run release.yml -f version=1.2"));
        assert!(!names("ssh 10.0.0.5 deploy.sh") && !names("npm publish --tag beta"));
        assert!(!names("deploy.sh --project app-1234567 --day 20261224"));
    }

    #[test]
    fn wildcards_do_not_backtrack() {
        assert!(wild("a*c*e", "abcde") && wild("*", "") && wild("a/*/c", "a/b/c"));
        assert!(!wild("a*c", "ab/c") && !wild("ab*ba", "aba") && !wild("a", "ab"));
        let (stars, text) = ("*a".repeat(5000), "a".repeat(9000));
        assert!(wild(&stars, &text) && !wild(&format!("{stars}x"), &text));
        let (stars, text) = ("** a ".repeat(200), "a ".repeat(900));
        assert!(whole_text(&stars, &text) && !whole_text(&format!("{stars} x"), &text));
        assert!(whole_text("a ** c **", "a b c") && !whole_text("a ** c", "a c b"));
    }

    #[test]
    fn one_approval_covers_one_thing_once() {
        let sha = |c: &str| Sha::new(c.repeat(40)).unwrap();
        let sid = |s: &str| SessionId::new(s).unwrap();
        let gated = |key: &str| Gated {
            acts: vec![Act::Publish],
            key: key.into(),
            open: false,
        };
        let decision = |id: u32, command: &str, days, more: serde_json::Value| {
            let mut d: Decision = serde_json::from_value(serde_json::json!({
                "id": format!("D{id:03}"), "status": "answered", "question": "q", "asked_at": 1,
                "origin": "user", "answer": YES, "expires_at": 100, "human_turn": true,
            }))
            .unwrap();
            d.set_approval(&Approval {
                acts: vec![Act::Publish],
                command: command.into(),
                days,
                used_at: None,
                used_by: None,
                bundle: None,
            });
            let mut value = serde_json::to_value(&d).unwrap();
            for (k, v) in more.as_object().unwrap() {
                value[k] = v.clone();
            }
            serde_json::from_value::<Decision>(value).unwrap()
        };
        let none = serde_json::json!({});
        let state = |list: &[Decision]| State {
            decisions: list.to_vec(),
            ..State::default()
        };
        let ask = |list: &[Decision], key: &str, now| {
            judge(
                &state(list),
                &gated(key),
                Some(&sha("a")),
                (&sid("s"), None),
                now,
            )
        };
        let stopped = |judged: Judged, part: &str| match judged {
            Judged::Stop(why) => assert!(why.contains(part), "{why}"),
            go => panic!("{go:?}"),
        };
        let one = decision(1, "npm publish", None, none.clone());
        assert_eq!(
            ask(std::slice::from_ref(&one), "npm publish", 50),
            Judged::Go(Some(one.id.clone()))
        );
        // 다른 일, 다른 갈래, 만료, 다른 커밋, 확인되지 않은 답, 거절
        stopped(
            ask(std::slice::from_ref(&one), "cd a && npm publish", 50),
            "승인 기록이 없다",
        );
        let mut deploy = gated("npm publish");
        deploy.acts = vec![Act::Publish, Act::Deploy];
        let judged = judge(
            &state(std::slice::from_ref(&one)),
            &deploy,
            None,
            (&sid("s"), None),
            50,
        );
        stopped(judged, "승인 기록이 없다");
        stopped(ask(std::slice::from_ref(&one), "npm publish", 101), "만료");
        let pinned = decision(2, "npm publish", None, serde_json::json!({"sha": sha("b")}));
        stopped(ask(&[pinned], "npm publish", 50), "커밋 bbbbbbb");
        let blind = decision(
            3,
            "npm publish",
            None,
            serde_json::json!({"human_turn": false}),
        );
        stopped(ask(&[blind], "npm publish", 50), "확인되지");
        let refused = decision(4, "npm publish", None, serde_json::json!({"answer": NO}));
        stopped(
            ask(&[one.clone(), refused.clone()], "npm publish", 50),
            "거절",
        );
        // 열린 결정은 앞선 승인보다 먼저다. 갈래를 멈춘 결정도 같다
        let open = decision(
            5,
            "npm publish",
            None,
            serde_json::json!({"status": "open"}),
        );
        stopped(ask(&[one.clone(), open.clone()], "npm publish", 50), "D005");
        let mut held = open;
        held.extra.remove("approval");
        held.blocks = vec!["publish".into()];
        stopped(ask(&[one.clone(), held], "npm publish", 50), "멈춰");
        // 한 번 쓰면 다른 세션은 못 쓰고, 같은 세션은 잠깐 다시 부를 수 있다
        let mut used = one.clone();
        assert!(used.use_approval(&sid("s"), None, 50));
        assert!(!used.use_approval(&sid("other"), None, 51));
        assert_eq!(ask(&[used.clone()], "npm publish", 60), Judged::Go(None));
        let other = judge(
            &state(&[used.clone()]),
            &gated("npm publish"),
            None,
            (&sid("o"), None),
            60,
        );
        stopped(other, "이미 썼다");
        used.expires_at = None;
        stopped(ask(&[used], "npm publish", 50 + RETRY + 1), "이미 썼다");
        // 상시 승인은 적힌 꼴 전체가 맞아야 한다
        let standing = decision(6, "gh release create v* --title …", Some(30), none);
        let list = [standing];
        assert_eq!(
            ask(&list, "gh release create v2 --title …", 50),
            Judged::Go(None)
        );
        stopped(
            ask(&list, "gh release create v2 --title … -R o/r", 50),
            "승인 기록이 없다",
        );
    }
}
