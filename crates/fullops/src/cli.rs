//! CLI 공통 규약(설계 8.1절): 종료 코드, 출력 자리, `--repo`·`--json`, 거절 출력, 호출자 판정.
//! 결과는 stdout에, 거절·오류·알림 문구는 stderr에 쓴다. `--json`이면 stdout에는 JSON 객체 하나만 쓴다.

use crate::cmd;
use fullops_core::config::PolicyError;
use fullops_core::facts::{ActorInput, resolve_actor};
use fullops_core::messages;
use fullops_core::model::{
    Actor, Config, DecisionId, Derived, Refusal, Session, SessionId, State, path_text,
};
use fullops_store::{Repo, StoreError};
use serde_json::json;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

pub const EXIT_OK: u8 = 0;
/// 내부 오류·사용법 오류.
pub const EXIT_ERROR: u8 = 1;
/// 규칙에 의한 거절. 상태를 바꾸지 않는다. 정책 오류와 활성 표식 없음도 이 값이다.
pub const EXIT_REFUSED: u8 = 2;
/// 사람 손이 필요함(결정을 열었거나 병합 충돌).
pub const EXIT_HUMAN: u8 = 3;
/// 바깥 도구 실패. 다시 실행해도 안전하다.
pub const EXIT_EXTERNAL: u8 = 4;

/// `current.json`을 믿는 시간(초).
const CURRENT_TTL: i64 = 600;

#[derive(Debug)]
pub enum CliError {
    Usage(String),
    Internal(String),
    /// 활성 표식이 없다.
    Inactive,
    /// 정책 오류. 복구 명령만 받는다(설계 7.8절).
    Policy(PolicyError),
    /// 규칙에 의한 거절. 종료 코드는 걸린 `Refusal.exit`의 최댓값이다.
    Refused(Vec<Refusal>),
    /// 사람 손이 필요한 종료(코드 3). `decision`은 이 명령이 연 결정의 ID다.
    Human {
        decision: Option<DecisionId>,
        message: String,
    },
    External(String),
}

impl CliError {
    pub fn unimplemented(command: &str) -> Self {
        CliError::Internal(format!(
            "`fullops {command}`는 {}.",
            messages::UNIMPLEMENTED
        ))
    }

    pub fn exit(&self) -> u8 {
        match self {
            CliError::Usage(_) | CliError::Internal(_) => EXIT_ERROR,
            CliError::Inactive | CliError::Policy(_) => EXIT_REFUSED,
            CliError::Refused(list) => list.iter().map(|r| r.exit).max().unwrap_or(EXIT_REFUSED),
            CliError::Human { .. } => EXIT_HUMAN,
            CliError::External(_) => EXIT_EXTERNAL,
        }
    }

    /// 사용량 기록의 고정 사유 코드. 거절은 규칙 ID 묶음이다(규칙 ID는 코드 상수라 문구·경로가 없다).
    fn reason(&self) -> String {
        match self {
            CliError::Refused(list) => crate::usage::bundle(list.iter().map(|r| r.rule)),
            CliError::Human { .. } => "human".into(),
            other => other.kind().into(),
        }
    }

    /// `--json` 오류 형태의 `error.kind`. 거절과 사람 손이 필요한 종료는 자기 형태가 따로 있다.
    fn kind(&self) -> &'static str {
        match self {
            CliError::Usage(_) => "usage",
            CliError::Internal(_) | CliError::Refused(_) | CliError::Human { .. } => "internal",
            CliError::Inactive => "inactive",
            CliError::Policy(_) => "policy",
            CliError::External(_) => "external",
        }
    }

    pub fn message(&self) -> String {
        match self {
            CliError::Usage(m) | CliError::Internal(m) | CliError::External(m) => m.clone(),
            CliError::Human { message, .. } => message.clone(),
            CliError::Inactive => format!(
                "{}. `fullops init`으로 시작합니다.",
                messages::INACTIVE_REPO
            ),
            CliError::Policy(e) => format!("정책 오류: {e} 다음: 설정을 고치거나 `fullops doctor`"),
            CliError::Refused(list) => list
                .iter()
                .map(|r| messages::refusal(r.rule, &r.reason, &r.escape))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

impl From<lexopt::Error> for CliError {
    fn from(e: lexopt::Error) -> Self {
        CliError::Usage(format!("인자를 읽을 수 없습니다: {e}"))
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        CliError::Internal(format!("입출력 오류: {e}"))
    }
}

impl From<StoreError> for CliError {
    fn from(e: StoreError) -> Self {
        CliError::Internal(e.to_string())
    }
}

impl From<fullops_ext::ExtError> for CliError {
    fn from(e: fullops_ext::ExtError) -> Self {
        CliError::External(e.to_string())
    }
}

/// 세션 핸들(설계 4절): `ORCA_AGENT_SESSION_ID`, 없으면 `ORCA_TERMINAL_HANDLE`. hook과 CLI가 함께 쓴다.
/// 인자가 fullops 실행 파일의 경로인가(지금 도는 것이든 고정 위치의 것이든). 명령 이름은 경로가 아니므로 섞이지 않는다.
pub fn is_own_exe(arg: &std::ffi::OsStr) -> bool {
    let arg = std::path::Path::new(arg);
    arg.is_absolute()
        && arg
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("fullops"))
        && arg.is_file()
}

pub fn session_handle() -> Option<String> {
    ["ORCA_AGENT_SESSION_ID", "ORCA_TERMINAL_HANDLE"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
}

/// 자기 실행 파일이 `<X>/bin/` 아래에 있고 `<X>/VERSION`이 있으면 X다(설계 7.1절). hook의 플러그인 루트 추론이 쓴다.
pub fn plugin_root_of_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    let root = bin.parent()?;
    (bin.file_name()? == "bin" && root.join("VERSION").is_file()).then(|| root.to_path_buf())
}

/// 이 실행본이 고정 위치 실행본이 아니고 `install.json`의 버전보다 낮으면 (고정 위치 실행본, 그 버전).
/// 업데이트 뒤에도 세션 PATH가 이전 플러그인 bin을 가리키는 경우다(이슈 #84).
pub fn stale_against_fixed() -> Option<(PathBuf, String)> {
    let fixed = fullops_store::fixed_bin().filter(|p| p.is_file())?;
    let exe = std::env::current_exe().ok()?;
    if fullops_core::model::same_path(&path_text(&exe), &path_text(&fixed)) {
        return None;
    }
    let install = fullops_store::fullops_home()?.join("install.json");
    let record: serde_json::Value = fullops_store::read_json(&install).yes().flatten()?;
    let installed = record["version"].as_str()?.to_string();
    let this = crate::hook::version(env!("CARGO_PKG_VERSION"))?;
    (crate::hook::version(&installed)? > this).then_some((fixed, installed))
}

/// 낡은 실행본이면 경고하고 같은 인자로 고정 위치 실행본을 부른다. 부르지 못하면 `None`(이 실행본이 그대로 돈다).
fn forward_to_fixed(name: &str, rest: &[OsString]) -> Option<ExitCode> {
    let (fixed, installed) = stale_against_fixed()?;
    if !stale_noticed(&installed) {
        eprintln!(
            "fullops: 이 실행본({})이 설치본({installed})보다 낮아 {}로 넘긴다. 세션 PATH가 이전 플러그인 bin을 가리킨다. `/reload-plugins`나 세션 재시작으로 고친다.",
            env!("CARGO_PKG_VERSION"),
            fixed.display()
        );
    }
    let status = std::process::Command::new(&fixed)
        .arg(name)
        .args(rest)
        .status()
        .ok()?;
    Some(ExitCode::from(status.code().map_or(1, |c| c as u8)))
}

/// 이 세션에 이 설치 판의 넘김 알림을 이미 냈는가. 처음이면 표시를 남기고 `false`다.
/// 세션 핸들이 없거나 표시를 쓰지 못하면 늘 `false`(매번 알린다).
fn stale_noticed(installed: &str) -> bool {
    let (Some(handle), Some(home)) = (session_handle(), fullops_store::fullops_home()) else {
        return false;
    };
    let name: String = handle
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mark = home.join("seen").join(format!("stale-{name}"));
    if std::fs::read_to_string(&mark).is_ok_and(|v| v == installed) {
        return true;
    }
    let _ =
        std::fs::create_dir_all(home.join("seen")).and_then(|()| std::fs::write(&mark, installed));
    false
}

/// CLI의 플러그인 루트(설계 8.1절). `install`·`doctor`·`upgrade`가 쓴다.
/// (1) 자기 실행 파일의 `<X>/bin/` 규칙 (2) `install.json`의 `source` 폴더에 `VERSION`이 있으면 그 폴더 (3) 없음.
pub fn plugin_root() -> Option<PathBuf> {
    plugin_root_of_exe().or_else(|| {
        let install = fullops_store::fullops_home()?.join("install.json");
        let record: serde_json::Value = fullops_store::read_json(&install).yes().flatten()?;
        let source = PathBuf::from(record["source"].as_str()?);
        source.join("VERSION").is_file().then_some(source)
    })
}

/// CLI를 부른 쪽(설계 8.1절). 세션은 `current.json`(10분 이내)의 `sid`로 찾는다.
pub struct Caller {
    pub actor: Actor,
    pub sid: Option<SessionId>,
    pub session: Option<Session>,
}

/// 명령 하나의 실행 문맥.
pub struct Ctx {
    /// 실행한 명령 이름. 한 파일이 여러 명령을 맡을 때 가른다.
    pub command: &'static str,
    pub json: bool,
    /// `--repo` 값. 기본은 cwd다.
    pub start: PathBuf,
    repo: Option<Repo>,
    config: Option<Result<Config, PolicyError>>,
    /// 한 명령이 이어 부른 앞뒤 단계의 출력을 stderr로 돌리는 중인가(stdout에는 결과 하나만 쓴다).
    aside: std::cell::Cell<bool>,
}

impl Ctx {
    /// 이어 부르는 단계 하나를 돌린다. 그 단계의 결과 글은 stderr로 간다.
    pub fn aside<T>(&self, step: impl FnOnce(&Self) -> T) -> T {
        let before = self.aside.replace(true);
        let out = step(self);
        self.aside.set(before);
        out
    }

    pub fn repo(&self) -> Result<&Repo, CliError> {
        self.repo.as_ref().ok_or(CliError::Inactive)
    }

    pub fn config(&self) -> Result<&Config, CliError> {
        match &self.config {
            Some(Ok(config)) => Ok(config),
            Some(Err(e)) => Err(CliError::Policy(e.clone())),
            None => Err(CliError::Inactive),
        }
    }

    /// 호출자 판정(설계 7.3절과 같다). 세션을 못 찾으면 브랜치만으로 좌석을 정하고 dispatch는 세션 핸들로만 묶는다.
    /// hook이 돌지 않은 세션은 항상 이 뒤쪽 길을 탄다.
    pub fn caller(&self) -> Result<Caller, CliError> {
        let (repo, config) = (self.repo()?, self.config()?);
        let current = fullops_store::read_current(repo)
            .yes()
            .flatten()
            .filter(|c| fullops_store::now() - c.at <= CURRENT_TTL);
        let session = current
            .as_ref()
            .and_then(|c| fullops_store::read_session(repo, &c.sid).yes().flatten());
        let head = fullops_store::head(repo)?;
        let state = fullops_store::read_state(repo).yes();
        let handle = session_handle();
        let resolved = resolve_actor(&ActorInput {
            config,
            head: &head,
            worktree: &path_text(&repo.root),
            session_dispatch: session
                .as_ref()
                .and_then(|s| s.dispatch.as_ref())
                .map(|d| &d.id),
            terminal: handle.as_deref(),
            state: state.as_ref(),
        });
        Ok(Caller {
            actor: resolved.actor,
            sid: current.map(|c| c.sid),
            session,
        })
    }

    /// CLI의 `state.json` 쓰기. `derived`는 이 명령이 잠금 밖에서 계산한 유도값이다(설계 6.2.3절).
    /// 파손이면 옮겨 두고 빈 상태로 시작한 뒤 종료 코드 1로 알린다(설계 6.5절).
    pub fn update_state<T>(
        &self,
        derived: Option<&Derived>,
        f: impl FnOnce(&mut State) -> T,
    ) -> Result<T, CliError> {
        let repo = self.repo()?;
        match fullops_store::update_state(repo, fullops_store::CLI_WAIT, derived, f) {
            Err(StoreError::Corrupt("state_broken")) => {
                let moved = fullops_store::quarantine_state(repo, fullops_store::CLI_WAIT)?;
                Err(CliError::Internal(format!(
                    "state.json을 읽을 수 없어 {}로 옮기고 빈 상태로 시작했습니다. 열린 결정과 보류는 status.json의 마지막 값을 보고 다시 넣습니다.",
                    moved.display()
                )))
            }
            Err(StoreError::Corrupt("state_newer")) => Err(CliError::Internal(
                "state.json이 이 실행본보다 새 형식입니다. 설치본이 낡았습니다. `fullops install`로 갱신합니다.".into(),
            )),
            other => Ok(other?),
        }
    }

    /// 성공 출력(stdout). `--json`이면 `{"ok":true, …fields}` 한 줄, 아니면 사람용 글이다. `fields`는 JSON 객체다.
    pub fn print(&self, human: &str, fields: serde_json::Value) {
        if self.aside.get() {
            return self.note(human);
        }
        if !self.json {
            println!("{human}");
            return;
        }
        let mut out = json!({ "ok": true });
        if let (Some(out), Some(fields)) = (out.as_object_mut(), fields.as_object()) {
            out.extend(fields.clone());
        }
        println!("{out}");
    }

    /// 알림 한 줄(stderr). 결과가 아닌 문구는 모두 여기로 낸다.
    pub fn note(&self, text: &str) {
        eprintln!("{text}");
    }
}

/// 오류를 낸다. 사람용 글은 항상 stderr에, `--json`이면 stdout에 JSON 객체 하나를 더 쓴다.
fn report(e: &CliError, as_json: bool) {
    eprintln!("{}", e.message());
    if !as_json {
        return;
    }
    let out = match e {
        CliError::Refused(list) => {
            let refused: Vec<_> = list
                .iter()
                .map(|r| json!({"rule": r.rule, "reason": r.reason, "escape": r.escape}))
                .collect();
            json!({"ok": false, "refused": refused})
        }
        CliError::Human { decision, message } => {
            json!({"ok": false, "human": {"decision": decision, "message": message}})
        }
        other => json!({"ok": false, "error": {"kind": other.kind(), "message": other.message()}}),
    };
    println!("{out}");
}

/// 모든 명령이 받는 `--repo <경로>`와 `--json`을 떼어 낸다. 두 옵션은 하위 명령 이름 뒤 어디에나 올 수 있다.
/// 다른 옵션의 값이 `--json`·`--repo`와 같은 글이면 `--옵션=값` 꼴로 준다(설계 8.1절).
fn split_globals(args: Vec<OsString>) -> Result<(Vec<OsString>, bool, Option<PathBuf>), CliError> {
    let (mut rest, mut as_json, mut repo) = (Vec::new(), false, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") => {
                rest.push(arg);
                rest.extend(args.by_ref());
            }
            Some("--json") => as_json = true,
            Some("--repo") => {
                repo = Some(PathBuf::from(args.next().ok_or_else(|| {
                    CliError::Usage("--repo에 경로가 없습니다.".into())
                })?));
            }
            Some(text) if text.starts_with("--repo=") => {
                repo = Some(PathBuf::from(&text["--repo=".len()..]))
            }
            _ => rest.push(arg),
        }
    }
    Ok((rest, as_json, repo))
}

fn usage() -> String {
    let mut out = format!(
        "fullops {}\n\n사용법: fullops <명령> [인자] [--repo <경로>] [--json]\n\n명령:\n",
        env!("CARGO_PKG_VERSION")
    );
    out.push_str(&format!(
        "  {:<12} {}\n",
        "hook", "호스트 hook 진입점: hook <claude|codex|grok|agy> [--event <이름>]"
    ));
    for c in cmd::COMMANDS {
        out.push_str(&format!("  {:<12} {}\n", c.name, c.about));
    }
    out.push_str("\n명령별 옵션: fullops <명령> --help\n");
    out
}

fn dispatch(name: &str, args: Vec<OsString>, as_json: &mut bool) -> Result<u8, CliError> {
    // 명령을 찾기 전에 떼어 내야 모르는 명령의 오류도 --json을 따른다
    let (rest, json_flag, repo_arg) = split_globals(args)?;
    *as_json = json_flag;
    let command = cmd::COMMANDS
        .iter()
        .find(|c| c.name == name)
        .ok_or_else(|| {
            let removed = cmd::REMOVED.iter().find(|(gone, _)| *gone == name);
            CliError::Usage(match removed {
                Some((_, instead)) => format!("`fullops {name}`은 없어진 명령입니다. {instead}"),
                None => format!("모르는 명령입니다: {name}. `fullops help`로 목록을 봅니다."),
            })
        })?;
    // 명령별 도움말은 레포 없이도 낸다(이슈 #60). 옵션 값이 `--help`·`-h`이면 `--옵션=값` 꼴로 준다
    let asks_help = rest
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--help" || a == "-h");
    if asks_help {
        // `fullops review check --help`는 그 하위 명령의 사용법만 낸다
        let sub = rest.first().and_then(|a| a.to_str());
        print!("{}", cmd::help::text_of(command, sub));
        return Ok(EXIT_OK);
    }
    let start = match repo_arg {
        Some(path) => path,
        None => std::env::current_dir()?,
    };
    let repo = match fullops_store::discover(&start) {
        Ok(repo) => repo,
        Err(e) if command.needs_repo => return Err(e.into()),
        Err(_) => None,
    };
    // 옛 자리 레포(설계 13.6절): 옮기는 명령과 설치·점검만 돈다. 요약과 upgrade는 안내만 내고 끝난다
    if repo.is_none() && fullops_store::legacy_root(&start).is_some() {
        match name {
            "migrate" | "doctor" | "install" | "rules" => {}
            "status" | "upgrade" => {
                if json_flag {
                    println!(
                        "{}",
                        json!({"ok": true, "legacy": true, "message": messages::LEGACY_REPO})
                    );
                } else {
                    println!("{}", messages::warn(messages::LEGACY_REPO));
                }
                return Ok(EXIT_OK);
            }
            _ => {
                return Err(CliError::Refused(vec![Refusal {
                    rule: "layout",
                    reason: messages::LEGACY_REPO.to_string(),
                    escape: String::new(),
                    exit: EXIT_REFUSED,
                }]));
            }
        }
    }
    if command.needs_repo && repo.is_none() {
        return Err(CliError::Inactive);
    }
    // 사용량 기록(인자 값은 남기지 않는다). 하위 명령은 알려진 낱말일 때만 남긴다
    let sub = crate::usage::sub_of(rest.first().and_then(|a| a.to_str()));
    let (flags, positional) = crate::usage::shape(&rest, sub);
    let usage_repo = repo.clone();
    let result = run_in(command, json_flag, start, repo, rest);
    let set = crate::usage::take_reason();
    let case = crate::usage::take_case();
    if let Some(repo) = &usage_repo {
        let exit = result.as_ref().map_or_else(CliError::exit, |code| *code);
        // 명령이 정한 사유가 먼저다. 정하지 않은 0 아닌 종료는 `other`다
        let mut reason = set.unwrap_or_else(|| match &result {
            Err(e) => e.reason(),
            Ok(_) => "other".into(),
        });
        // 인자 없이 부른 사용법 오류는 사용법 보기다(RSI 후보로 세지 않는다)
        if reason == "usage" && flags.is_empty() && positional == 0 {
            reason = "usage_bare".into();
        }
        crate::usage::cli_shaped(
            repo,
            command.name,
            sub,
            exit,
            Some(&reason),
            &flags,
            (case.as_deref(), positional),
        );
    }
    result
}

fn run_in(
    command: &'static cmd::Command,
    json_flag: bool,
    start: PathBuf,
    repo: Option<Repo>,
    rest: Vec<OsString>,
) -> Result<u8, CliError> {
    let config = repo.as_ref().map(fullops_store::load_config);
    if let (Some(Err(e)), false) = (&config, command.recovery) {
        return Err(CliError::Policy(e.clone()));
    }
    let ctx = Ctx {
        command: command.name,
        json: json_flag,
        start,
        repo,
        config,
        aside: std::cell::Cell::new(false),
    };
    let out = (command.run)(&ctx, lexopt::Parser::from_args(rest));
    if let (Ok(repo), Ok(config)) = (ctx.repo(), ctx.config()) {
        cmd::announce(repo, config);
    }
    out
}

pub fn run(first: Option<OsString>, rest: Vec<OsString>) -> ExitCode {
    let name = first.as_deref().and_then(|a| a.to_str()).unwrap_or("");
    match name {
        // 등록 파일의 args를 이해하지 못하는 호스트가 실행 파일만 불러도 빈 출력과 종료 코드 0(통과)이 되게 한다
        "" => {
            eprint!("{}", usage());
            return ExitCode::SUCCESS;
        }
        "help" | "--help" | "-h" => {
            // `fullops help <명령>`은 그 명령의 도움말이다
            let named = rest.first().and_then(|a| a.to_str());
            let named = cmd::COMMANDS.iter().find(|c| Some(c.name) == named);
            print!("{}", named.map_or_else(usage, cmd::help::text));
            return ExitCode::SUCCESS;
        }
        "--version" | "-V" => {
            println!("fullops {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        // 설치·점검은 이 실행본 자신이 해야 한다(doctor는 불일치를 보고한다)
        "install" | "upgrade" | "doctor" => {}
        _ => {
            if let Some(code) = forward_to_fixed(name, &rest) {
                return code;
            }
        }
    }
    let mut as_json = false;
    match dispatch(name, rest, &mut as_json) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            report(&e, as_json);
            ExitCode::from(e.exit())
        }
    }
}
