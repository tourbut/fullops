//! hook 진입(설계 7.1절). 종료 코드는 항상 0이고 판정은 stdout JSON으로만 낸다. 죽거나 시간이 넘으면 통과가 된다(예외는 `HELD`).
//! `fullops hook`은 프로세스의 작업 디렉터리를 쓰지 않는다. 레포를 찾는 기준은 입력의 `cwd`다.

pub mod changes;
mod effects;
mod facts_real;
mod host_agy;
mod host_claude;
mod host_codex;
mod host_grok;

use crate::cmd::merge_jobs;
use fullops_core::messages;
use fullops_core::model::{
    Caps, Dialect, EditOp, EventKind, HookInput, HostId, Intent, RuleTrace, SessionId, ToolCall,
    ToolKind, TraceLine, Verdict, caps_of,
};
use fullops_core::rules::{Outcome, Scene, decide_in, start_skill};
use fullops_store::Repo;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// stdin을 읽는 한도.
const STDIN_LIMIT: u64 = 8 * 1024 * 1024;

/// 모르는 호스트 인자와 grok 겹침 막기에서 내는 글. Claude Code·Codex·grok의 통과 글이기도 하다.
pub const EMPTY: &str = "{}";

/// 입력을 해석하지 못한 사유. 추적에만 남는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);

/// 호스트 어댑터(설계 7.2절). 구현은 넷이다: `host_claude`, `host_codex`, `host_grok`, `host_agy`.
/// 호스트 계약(미정-M2·M10·M11)이 바뀌면 그 호스트의 구현 파일만 고친다.
pub trait Host {
    fn id(&self) -> HostId;
    /// stdin의 JSON을 `HookInput`으로 옮긴다(7.2절의 입력 대응·도구 대응 표). `event_arg`는 `--event`의 값이다.
    fn decode(&self, raw: &[u8], event_arg: Option<&str>) -> Result<HookInput, DecodeError>;
    /// 판정을 그 호스트의 출력 글로 옮긴다(7.2절의 판정 출력 표).
    fn encode(&self, event: EventKind, v: &Verdict) -> String;
    /// 통과의 글(7.1절). 호스트 인자와 `--event`만으로 정해지고 stdin과 무관하다.
    fn pass(&self, event_arg: Option<&str>) -> &'static str;
    fn caps(&self) -> Caps {
        caps_of(self.id())
    }
}

/// 호스트 인자로 어댑터를 고른다. 인자만 본다(입력 모양으로 가리지 않는다). 그 밖의 값은 `None`이다.
pub fn host_for(arg: &str) -> Option<Box<dyn Host>> {
    HostId::parse(arg).map(host_of)
}

fn host_of(id: HostId) -> Box<dyn Host> {
    match id {
        HostId::Claude => Box::new(host_claude::Claude),
        HostId::Codex => Box::new(host_codex::Codex),
        HostId::Grok => Box::new(host_grok::Grok),
        HostId::Agy => Box::new(host_agy::Agy),
    }
}

// ── 어댑터가 함께 쓰는 것 ─────────────────────────────────────

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_string)
}

/// 오류 글의 앞 300자.
fn clip(text: String) -> String {
    text.chars().take(300).collect()
}

/// 방언을 도구 이름으로 알 수 없는 호스트는 OS로 정한다(Windows는 PowerShell. 미정-M2·M10·M11).
fn os_dialect() -> Dialect {
    if cfg!(windows) {
        Dialect::PowerShell
    } else {
        Dialect::Bash
    }
}

fn tool(name: &str, kind: ToolKind) -> ToolCall {
    ToolCall {
        id: None,
        name: name.to_string(),
        kind,
        command: None,
        file_path: None,
        content: None,
        edits: Vec::new(),
        text: None,
        agent: None,
        truncated: false,
        cards: Vec::new(),
    }
}

/// 편집 한 곳. 두 글 가운데 하나라도 없으면 `None`이다(바뀐 뒤 글은 모름이 된다).
fn edit_op(args: &Value, old: &str, new: &str) -> Option<EditOp> {
    Some(EditOp {
        old: text(args, old)?,
        new: text(args, new)?,
        replace_all: args.get("replace_all").and_then(Value::as_bool) == Some(true),
    })
}

/// 하위 에이전트의 지시 글: 있는 인자를 줄바꿈으로 잇는다.
fn joined(args: &Value, keys: &[&str]) -> Option<String> {
    let parts: Vec<String> = keys.iter().filter_map(|key| text(args, key)).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// `claude`·`codex`·`grok`이 함께 쓰는 snake_case 입력 읽기. 도구 대응은 호스트마다 준다.
fn decode_snake(
    raw: &[u8],
    event_arg: Option<&str>,
    tool_of: fn(&str, &Value) -> ToolCall,
) -> Result<(HookInput, Value), DecodeError> {
    let v: Value = serde_json::from_slice(raw).map_err(|_| DecodeError("json"))?;
    let event = text(&v, "hook_event_name")
        .as_deref()
        .or(event_arg)
        .and_then(EventKind::parse)
        .ok_or(DecodeError("event"))?;
    let sid = text(&v, "session_id")
        .and_then(|s| SessionId::from_host(&s))
        .ok_or(DecodeError("session"))?;
    let cwd = text(&v, "cwd")
        .filter(|c| !c.is_empty())
        .ok_or(DecodeError("cwd"))?;
    let is = |kind: EventKind| event == kind;
    let call = text(&v, "tool_name")
        .filter(|_| is(EventKind::PreToolUse))
        .map(|name| ToolCall {
            id: text(&v, "tool_use_id").filter(|id| !id.is_empty()),
            ..tool_of(&name, v.get("tool_input").unwrap_or(&Value::Null))
        });
    let failure = |key: &str| text(&v, key).filter(|_| is(EventKind::StopFailure));
    let input = HookInput {
        event,
        sid,
        cwd: PathBuf::from(cwd),
        source: text(&v, "source").filter(|_| is(EventKind::SessionStart)),
        prompt: text(&v, "prompt"),
        tool: call,
        stop_reason: None,
        error: failure("error"),
        error_details: failure("error_details")
            .or_else(|| failure("last_assistant_message"))
            .map(clip),
        agent_id: text(&v, "agent_id"),
        awaiting: false,
        waits: Vec::new(),
        merging: Vec::new(),
    };
    Ok((input, v))
}

/// Claude Code 형식의 출력(`claude`·`codex`·`grok`). `quiet`는 사용자 경고와 문맥이 SessionStart 밖에서 닿지 않는 호스트(grok)다.
fn encode_claude(event: EventKind, v: &Verdict, quiet: bool) -> String {
    let start = event == EventKind::SessionStart;
    let out = match v {
        // additionalContext는 SessionStart와 UserPromptSubmit에서만 쓴다(Stop에서는 대화를 이어 가게 만든다)
        Verdict::Context(t) if !quiet && (start || event == EventKind::UserPromptSubmit) => {
            json!({"hookSpecificOutput": {"hookEventName": event.as_str(), "additionalContext": t}})
        }
        Verdict::Warn(t) if !quiet || start => json!({"systemMessage": messages::warn(t)}),
        Verdict::Deny { rule, reason } => json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": messages::refusal(rule, reason, ""),
        }}),
        Verdict::Block { rule, reason, also } => {
            json!({"decision": "block", "reason": messages::block(rule, reason, "", also)})
        }
        _ => return EMPTY.to_string(),
    };
    out.to_string()
}

// ── 진입 ─────────────────────────────────────────────────────

/// `fullops hook <claude|codex|grok|agy> [--event <이름>] [--plugin-root <경로>] [--in-place]`의 인자.
pub struct HookArgs {
    pub host: Box<dyn Host>,
    /// agy의 등록 문자열만 준다. stdin에 `hook_event_name`이 없을 때 쓴다.
    pub event: Option<String>,
    pub plugin_root: Option<PathBuf>,
    pub in_place: bool,
}

fn parse_args(args: &[OsString]) -> Option<HookArgs> {
    let mut args = args.iter();
    let host = host_for(args.next()?.to_str()?)?;
    let (mut event, mut plugin_root, mut in_place) = (None, None, false);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--event") => event = args.next().and_then(|v| v.to_str()).map(str::to_string),
            Some("--plugin-root") => plugin_root = args.next().map(PathBuf::from),
            Some("--in-place") => in_place = true,
            _ => {}
        }
    }
    Some(HookArgs {
        host,
        event,
        plugin_root,
        in_place,
    })
}

/// 출력은 한 번만 쓴다. 감시 스레드와 본 흐름 가운데 먼저 쓴 쪽이 이긴다.
static WRITTEN: Mutex<bool> = Mutex::new(false);

/// 이번 글을 썼으면 참이다.
fn emit(text: &str) -> bool {
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if *written {
        return false;
    }
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
    *written = true;
    true
}

fn answered() -> bool {
    *WRITTEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// 내부 기한(밀리초). 이벤트를 알기 전에는 가장 긴 값이다. `--event`가 있으면 stdin을 읽기 전에 그 이벤트의 값으로 낮춘다.
static DEADLINE_MS: AtomicU64 = AtomicU64::new(12_000);

/// PreToolUse인 것을 안다. 레포를 찾기 전에도 감시 스레드가 유예를 줄지 가른다.
static PRE_TOOL_USE: AtomicBool = AtomicBool::new(false);

/// 이벤트의 기한으로 줄인다. 감시 스레드가 새 기한을 보면 이벤트도 보이게 기한을 나중에 쓴다.
fn set_event(event: EventKind) {
    PRE_TOOL_USE.store(event == EventKind::PreToolUse, Ordering::Relaxed);
    DEADLINE_MS.store(deadline_ms(event), Ordering::Release);
}

/// S-04를 싣는 SessionStart의 내부 기한. 등록 타임아웃(`deps::HOOK_TIMEOUTS`의 SessionStart 10초)보다 짧아야 한다.
const SELF_INSTALL_DEADLINE_MS: u64 = 9_000;
const _: () = {
    let (event, seconds) = fullops_core::deps::HOOK_TIMEOUTS[0];
    assert!(
        event.len() == "SessionStart".len() && SELF_INSTALL_DEADLINE_MS < seconds as u64 * 1000
    );
};

fn deadline_ms(event: EventKind) -> u64 {
    match event {
        // UserPromptSubmit이 기한을 넘기면 사람·중계 입력의 기록이 빠져 T-14와 DC-04의 판정이 틀린다
        EventKind::SessionStart | EventKind::PreToolUse | EventKind::UserPromptSubmit => 4_000,
        EventKind::Stop => 12_000,
        EventKind::StopFailure => 8_000,
    }
}

/// 오류와 시간 초과를 추적에 남길 때 필요한 것. 레포를 찾은 뒤에 채운다.
#[derive(Clone)]
struct Running {
    repo: Repo,
    sid: SessionId,
    host: HostId,
    event: EventKind,
    started: Instant,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// 잠금을 쥔 채 파일을 쓰지 않도록 베껴 준다.
fn running() -> Option<Running> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 내부 기한을 넘기면 통과 대신 낼 거부의 사유(규칙별). 막을 명령으로 읽었지만 확인이 끝나지 않은 동안만 있다.
static HELD: Mutex<BTreeMap<&'static str, String>> = Mutex::new(BTreeMap::new());

fn hold(rule: &'static str, reason: Option<String>) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    match reason {
        Some(reason) => held.insert(rule, reason),
        None => held.remove(rule),
    };
}

fn held() -> Option<Verdict> {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let (rule, reason) = held.first_key_value()?;
    Some(Verdict::Deny {
        rule,
        reason: reason.clone(),
    })
}

fn trace_line(host: HostId, event: EventKind, started: Instant, err: Option<&str>) -> TraceLine {
    TraceLine {
        t: fullops_store::now(),
        v: 1,
        bin: env!("CARGO_PKG_VERSION").to_string(),
        host,
        ev: event,
        actor: None,
        intents: Vec::new(),
        rules: Vec::new(),
        git: 0,
        orca: 0,
        ms: started.elapsed().as_millis() as u64,
        err: err.map(str::to_string),
    }
}

fn trace_error(kind: &str, verdict: Option<&Verdict>) {
    if let Some(run) = running() {
        let rules: Vec<RuleTrace> = match verdict {
            Some(Verdict::Deny { rule, .. }) => vec![RuleTrace {
                id: rule.to_string(),
                verdict: "deny".into(),
                fp: None,
            }],
            _ => Vec::new(),
        };
        crate::usage::hook(
            &run.repo,
            run.host,
            run.event.as_str(),
            verdict,
            &rules,
            Some(kind),
        );
        let line = TraceLine {
            rules,
            ..trace_line(run.host, run.event, run.started, Some(kind))
        };
        fullops_store::append_trace(&run.repo, &run.sid, &line);
    }
}

/// 기한을 넘긴 것을 알리는 글을 기다리는 한도. 세션 잠금(`HOOK_WAIT`)보다 길고, 더해도 등록 타임아웃보다 짧다.
const NOTICE_WAIT: Duration = Duration::from_millis(400);

/// PreToolUse가 기한을 넘겼을 때 막을 명령인지 마저 읽게 두는 시간.
const READ_GRACE: Duration = Duration::from_millis(500);

/// 감시 스레드: 내부 기한을 넘으면 아직 출력이 없을 때 걸어 둔 거부를, 없으면 통과를 쓰고 끝낸다.
fn watch(host: HostId, pass: &'static str, started: Instant) {
    std::thread::spawn(move || {
        while (started.elapsed().as_millis() as u64) < DEADLINE_MS.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(25));
        }
        let mut late = held();
        // 멈췄다 깨어난 직후면 명령을 아직 읽지 못했을 수 있다. 등록 타임아웃까지 여유가 있는 이벤트에서만 잠깐 더 본다
        let read_by = Instant::now() + READ_GRACE;
        while late.is_none()
            && !answered()
            && Instant::now() < read_by
            && PRE_TOOL_USE.load(Ordering::Relaxed)
        {
            std::thread::sleep(Duration::from_millis(10));
            late = held();
        }
        let mut notice = None;
        if late.is_none() && !answered() {
            // 파일이 멈춰도 답이 늦지 않게 따로 쓴다
            let (done, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || done.send(notice_once(host, "timeout")));
            notice = wait.recv_timeout(NOTICE_WAIT).ok().flatten();
            late = held();
        }
        let wrote = match (&late, notice) {
            (Some(deny), _) => emit(&host_of(host).encode(EventKind::PreToolUse, deny)),
            (None, Some(text)) => emit(&text),
            (None, None) => emit(pass),
        };
        // 본 흐름이 먼저 답했으면 걸어 둔 거부는 나가지 않았다
        trace_error("timeout", late.as_ref().filter(|_| wrote));
        std::process::exit(0);
    });
}

/// `a.b.c` 꼴의 버전. 읽지 못하면 `None`이다.
/// 플러그인 루트(`<캐시>/<판>`)의 형제 폴더 가운데 이 판보다 높은 가장 높은 판. 이 판은 루트의 `VERSION`(없으면 이 실행본의 판)이다.
fn newer_plugin(root: &Path) -> Option<(String, String)> {
    let this = fullops_store::read_text(&root.join("VERSION"))
        .yes()
        .flatten()
        .map(|t| t.trim().to_string())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let own = version(&this)?;
    let newest = std::fs::read_dir(root.parent()?)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| Some((version(&name)?, name)))
        .filter(|(v, _)| *v > own)
        .max()?;
    Some((this, newest.1))
}

pub(crate) fn version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// 플러그인 루트(7.1절): `--plugin-root`가 없거나 풀리지 않은 `${`가 남아 있으면 자기 실행 파일의 자리로 추론한다.
fn plugin_root(args: &HookArgs) -> Option<PathBuf> {
    args.plugin_root
        .clone()
        .filter(|p| !p.as_os_str().is_empty() && !p.to_string_lossy().contains("${"))
        .or_else(crate::cli::plugin_root_of_exe)
}

/// S-04의 조건: 고정 위치 실행본이 없거나, 플러그인 루트에 이 OS의 실행본이 있고 그 `VERSION`이 `install.json`의 `version`보다 높다.
fn self_install(args: &HookArgs, root: Option<&Path>) -> bool {
    let (false, Some(root), Some(fixed)) = (args.in_place, root, fullops_store::fixed_bin()) else {
        return false;
    };
    let Some(shipped) = std::fs::read_to_string(root.join("VERSION"))
        .ok()
        .and_then(|v| version(&v))
    else {
        return false;
    };
    if !fixed.exists() {
        return true;
    }
    // 이 OS의 실행본이 없는 배포본으로는 올릴 것이 없다(있으면 실행 중인 자신을 세션마다 다시 깐다)
    if crate::cmd::platform_binary(root).is_none() {
        return false;
    }
    let record = fullops_store::fullops_home().and_then(|home| {
        fullops_store::read_json::<Value>(&home.join("install.json"))
            .yes()
            .flatten()
    });
    // `install --rollback`이 고정한 실행본은 사람이 `fullops install`을 다시 할 때까지 올리지 않는다
    if record.as_ref().is_some_and(|r| r["pinned"] == true) {
        return false;
    }
    let installed = record.and_then(|record| version(record["version"].as_str()?));
    installed.is_none_or(|installed| shipped > installed)
}

fn scene(args: &HookArgs, repo: &Repo, event: EventKind, root: Option<&Path>) -> Scene {
    let start = event == EventKind::SessionStart;
    let orca = fullops_ext::orca_program();
    let mut missing = Vec::new();
    if start {
        for (label, program) in [("git", "git"), ("orca", orca.as_str())] {
            if fullops_ext::hosts::find_program(program).is_none() {
                missing.push(label.to_string());
            }
        }
    }
    Scene {
        root: repo.root.clone(),
        orca_names: std::env::var("ORCA_CLI_COMMAND")
            .ok()
            .filter(|v| !v.is_empty())
            .into_iter()
            .collect(),
        self_install: start && self_install(args, root),
        missing_tools: missing,
    }
}

fn intent_names(input: &HookInput, scene: &Scene) -> Vec<String> {
    let Some((ToolKind::Shell(dialect), Some(command))) =
        input.tool.as_ref().map(|t| (t.kind, &t.command))
    else {
        return Vec::new();
    };
    fullops_core::shell::classify_shell(command, dialect, &scene.orca_names)
        .iter()
        .map(|intent| {
            match intent {
                Intent::OrcaWorkerStart => "OrcaWorkerStart",
                Intent::OrcaTaskCreate { .. } => "OrcaTaskCreate",
                Intent::OrcaInject => "OrcaInject",
                Intent::OrcaTerminalSend { .. } => "OrcaTerminalSend",
                Intent::OrcaCheck { .. } => "OrcaCheck",
                Intent::GitCommit { .. } => "GitCommit",
                Intent::GitAdd { .. } => "GitAdd",
                Intent::Fullops { .. } => "Fullops",
                Intent::RsiResume => "RsiResume",
                Intent::RsiRecord => "RsiRecord",
                Intent::Cleanup { .. } => "Cleanup",
                Intent::GitRisk { .. } => "GitRisk",
                Intent::Other => "Other",
                Intent::Unparsed => "Unparsed",
            }
            .to_string()
        })
        .collect()
}

/// 판정을 내고 효과를 실행한다. `Ok`인데 아무것도 쓰지 않았으면 부르는 쪽이 통과를 쓴다.
fn handle(args: &HookArgs, started: Instant) -> Result<(), &'static str> {
    let mut raw = Vec::new();
    std::io::stdin()
        .lock()
        .take(STDIN_LIMIT + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "stdin")?;
    if raw.len() as u64 > STDIN_LIMIT {
        return Err("stdin_limit");
    }
    let input = args
        .host
        .decode(&raw, args.event.as_deref())
        .map_err(|e| e.0)?;
    // agy의 오류로 끝난 Stop은 StopFailure로 옮겨지지만 내부 기한은 등록한 이벤트(Stop)의 것이다
    let registered = args.event.as_deref().and_then(EventKind::parse);
    let timed = registered.unwrap_or(input.event);
    set_event(timed);
    let host = args.host.id();
    // 활성 표식이 없으면 통과하고 끝낸다(추적도 쓰지 않는다). 새 세션의 caveman 주입(S-06)만은 레포를 가리지 않는다
    let Some(repo) = fullops_store::discover(&input.cwd).map_err(|_| "io")? else {
        if input.event == EventKind::SessionStart {
            let caps = args.host.caps();
            let read = |name: &str| facts_real::RealFacts::skill_of(host, name);
            let skill = start_skill(&input, caps, read);
            // 옛 자리 레포(설계 13.6절): 막지 않고 옮기라는 안내만 낸다. 모델에게 갈 수 있으면 문맥으로, 아니면 사용자 경고로
            let legacy = fullops_store::legacy_root(&input.cwd)
                .map(|_| messages::warn(messages::LEGACY_REPO));
            let context = || messages::hook::session_context(&Default::default(), skill.as_ref());
            let verdict = match legacy {
                Some(notice) if caps.context_at_start && skill.is_some() => {
                    Some(Verdict::Context(format!("{notice}\n\n{}", context())))
                }
                Some(notice) if caps.context_at_start => Some(Verdict::Context(notice)),
                Some(_) => Some(Verdict::Warn(messages::LEGACY_REPO.to_string())),
                None => skill.is_some().then(|| Verdict::Context(context())),
            };
            if let Some(verdict) = verdict {
                emit(&args.host.encode(input.event, &verdict));
            }
        }
        return Ok(());
    };
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running {
        repo: repo.clone(),
        sid: input.sid.clone(),
        host,
        event: input.event,
        started,
    });
    // 실행 근거: 그 세션에서 이 이벤트가 처음 돌았다는 표식
    let seen = repo.seen_path(&input.sid, input.event.as_str());
    if !seen.exists() {
        if let Some(dir) = seen.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::File::create(&seen);
    }

    let root = plugin_root(args);
    let scene = scene(args, &repo, input.event, root.as_deref());
    // 세션은 시작할 때의 플러그인 폴더를 끝까지 쓴다: 더 새 판이 깔렸으면 세션당 한 번 다시 열라고 알린다
    let newer = (input.event == EventKind::UserPromptSubmit)
        .then(|| newer_plugin(root.as_deref()?))
        .flatten()
        .filter(|_| {
            let mark = repo.seen_path(&input.sid, "StalePlugin");
            !mark.exists() && std::fs::File::create(&mark).is_ok()
        });
    // S-04는 배포본·실행본을 복사하고 해시를 잰다. 등록 타임아웃(SessionStart 10초) 안에서 기한을 늘린다
    if scene.self_install {
        DEADLINE_MS.store(SELF_INSTALL_DEADLINE_MS, Ordering::Relaxed);
    }
    // 뒤에서 도는 병합이 죽었으면 그 보고를 통합 대기로 돌려놓고 lead에게 알린다: 다른 명령이 없어도 턴 끝에서 안다
    if input.event == EventKind::Stop && merge_jobs::marks(&repo, |_| true) {
        merge_jobs::reap(&repo, Duration::from_secs(5));
    }
    let mut facts = facts_real::RealFacts::new(repo, host, &input, root);
    let Outcome {
        verdict,
        effects,
        trace,
    } = decide_in(&scene, &input, &mut facts);
    let verdict = match (newer, verdict) {
        (Some((this, new)), Verdict::Pass) => {
            Verdict::Context(messages::hook::stale_plugin(&this, &new))
        }
        (Some((this, new)), Verdict::Context(t)) => Verdict::Context(format!(
            "{t}\n\n{}",
            messages::hook::stale_plugin(&this, &new)
        )),
        (_, other) => other,
    };
    let trace_all = std::env::var("FULLOPS_TRACE").is_ok_and(|v| v == "1");
    if verdict == Verdict::Pass && effects.is_empty() && !facts.must_bind() && !trace_all {
        // 통과를 먼저 내고 사용량만 남긴다
        emit(args.host.pass(args.event.as_deref()));
        crate::usage::hook(
            &facts.repo,
            host,
            input.event.as_str(),
            Some(&verdict),
            &trace,
            None,
        );
        return Ok(());
    }

    // 판정이 기대는 효과(세션 파일의 blocks 기록)는 출력 전에 쓴다
    let mut errors: Vec<&'static str> = Vec::new();
    let unrecorded = effects::before_output(&mut facts, &effects, &mut errors);
    let verdict = match verdict {
        // blocks를 쓰지 못하면 그 호출의 한 번 막기는 경고로 낸다
        Verdict::Block { rule, reason, .. } if unrecorded.contains(&rule) => {
            Verdict::Warn(messages::refusal(rule, &reason, ""))
        }
        other => other,
    };
    let verdict = if effects::use_approvals(&facts, &effects, &mut errors) {
        verdict
    } else {
        Verdict::Deny {
            rule: "T-21",
            reason: "승인을 쓴 것으로 적지 못했다(다른 명령이 기록을 쓰고 있거나 방금 다른 곳에서 썼다). 잠시 뒤 같은 명령을 다시 실행한다.".into(),
        }
    };
    emit(&args.host.encode(input.event, &verdict));
    effects::after_output(&mut facts, &effects, &mut errors);
    let err = errors.first().copied();
    crate::usage::hook(
        &facts.repo,
        host,
        input.event.as_str(),
        Some(&verdict),
        &trace,
        err,
    );

    if verdict != Verdict::Pass || !errors.is_empty() || trace_all {
        let (git, orca) = facts.calls();
        let line = TraceLine {
            actor: facts.actor_label(),
            intents: intent_names(&input, &scene),
            rules: trace.into_iter().filter(|r| r.verdict != "pass").collect(),
            git,
            orca,
            err: errors.first().map(|e| e.to_string()),
            ..trace_line(host, input.event, started, None)
        };
        fullops_store::append_trace(&facts.repo, &input.sid, &line);
    }
    Ok(())
}

/// 같은 오류 종류는 세션당 한 번 사용자에게 알린다(낼 수 있는 호스트와 이벤트에서만. 설계 7.8절). 이미 알렸으면 `None`이다.
fn notice_once(host: HostId, kind: &str) -> Option<String> {
    let run = running()?;
    let key = format!("hook-error:{kind}");
    let fresh = fullops_store::update_session(&run.repo, &run.sid, fullops_store::HOOK_WAIT, |s| {
        s.notice(&key)
    });
    fresh.is_ok_and(|fresh| fresh).then(|| {
        let text = format!("hook 오류({kind})로 이번 판정을 건너뛰었다. `fullops why`로 확인한다");
        host_of(host).encode(run.event, &Verdict::Warn(text))
    })
}

fn answer(args: &[OsString], started: Instant) {
    let Some(args) = parse_args(args) else {
        emit(EMPTY);
        return;
    };
    // grok이 다른 호스트의 등록 파일을 읽어 실행한 경우다. grok의 판정은 `hook grok` 등록 하나만 낸다
    let other_host = matches!(args.host.id(), HostId::Claude | HostId::Codex);
    if other_host && std::env::var_os("GROK_HOOK_EVENT").is_some() {
        emit(EMPTY);
        return;
    }
    // stdin을 읽기 전에 정해지므로 감시 스레드, 해석 실패, panic 처리가 같은 글을 쓴다
    let pass = args.host.pass(args.event.as_deref());
    // 등록 문자열이 이벤트를 알려 주면(agy) stdin이 멈춰도 등록 타임아웃보다 먼저 통과를 낸다
    if let Some(event) = args.event.as_deref().and_then(EventKind::parse) {
        set_event(event);
    }
    let host = args.host.id();
    watch(host, pass, started);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle(&args, started)));
    let failed = match result {
        Ok(Ok(())) => None,
        Ok(Err(kind)) => Some(kind),
        Err(_) => Some("panic"),
    };
    if let Some(kind) = failed {
        trace_error(kind, None);
        if let Ok(Some(text)) = std::panic::catch_unwind(|| notice_once(host, kind)) {
            emit(&text);
        }
    }
    emit(pass);
}

pub fn run(args: Vec<OsString>) -> ExitCode {
    // panic 글이 호스트 화면에 나가지 않게 한다. 오류는 추적으로만 남긴다
    std::panic::set_hook(Box::new(|_| {}));
    answer(&args, Instant::now());
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기한 값의 범위: 3초쯤 멈추는 것(2026-12-12 CI)보다 길고 등록 타임아웃보다 1초 이상 짧다.
    #[test]
    fn deadlines_survive_a_short_stall_and_beat_the_registered_timeout() {
        for (name, seconds) in fullops_core::deps::HOOK_TIMEOUTS {
            let ms = deadline_ms(EventKind::parse(name).unwrap());
            assert!(
                ms >= 4_000 && ms + 1_000 <= u64::from(seconds) * 1000,
                "{name}"
            );
        }
    }
}
