//! `fullops doctor`: 설치와 레포 상태 점검(설계 10.6절의 표). 네트워크 없이 본다. 활성 레포가 아니어도 설치 항목은 본다.
//! 호스트 CLI에는 `--version`과 목록 조회만 부르고 호스트의 설정 파일은 읽기만 한다.

use super::{board, install, rsi};
use crate::assets;
use crate::cli::{self, CliError, Ctx, EXIT_OK};
use fullops_core::deps::ALL_HOSTS;
use fullops_core::layout;
use fullops_core::memo::{self, Issue};
use fullops_core::model::{
    ArchiveLine, Browser, Config, HostId, Known, Parallel, PlanRow, PlanStatus, RoleId, TaskKey,
    TraceLine, WorkOutcome, path_text, same_path,
};
use fullops_ext::{Git, GitCli, hosts};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const DAY: i64 = 24 * 60 * 60;
/// 한 번에 보이는 낡은 `PLANS.md` 행의 수.
const PLAN_SHOW: usize = 10;

/// 글에서 처음 나오는 `a.b.c` 버전.
fn version_of(text: &str) -> Option<(u64, u64, u64)> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find_map(|word| {
            let mut parts = word.split('.').filter(|p| !p.is_empty());
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            Some((
                major,
                minor,
                parts.next().and_then(|p| p.parse().ok()).unwrap_or(0),
            ))
        })
}

/// 버전이 `min`보다 낮은가. 읽지 못한 버전은 낮다고 하지 않는다.
fn below(text: &str, min: (u64, u64, u64)) -> bool {
    version_of(text).is_some_and(|v| v < min)
}

struct Report {
    items: Vec<Value>,
    lines: Vec<String>,
}

impl Report {
    /// 항목 하나. `notes`는 알릴 것이고 비어 있으면 문제없음이다.
    fn item(&mut self, name: &str, detail: String, notes: Vec<String>) {
        let mark = if notes.is_empty() { "정상" } else { "알림" };
        self.lines.push(format!("[{mark}] {name}: {detail}"));
        self.lines.extend(notes.iter().map(|n| format!("    {n}")));
        self.items.push(
            json!({ "item": name, "ok": notes.is_empty(), "detail": detail, "notes": notes }),
        );
    }
}

fn runtime(report: &mut Report, root: Option<&Path>) {
    let mut notes = Vec::new();
    let fixed = fullops_store::fixed_bin();
    let record: Option<Value> = fullops_store::fullops_home().and_then(|home| {
        fullops_store::read_json(&home.join("install.json"))
            .yes()
            .flatten()
    });
    let installed = record.as_ref().and_then(|r| r["version"].as_str());
    match &fixed {
        Some(path) if path.is_file() => {}
        _ => notes.push("고정 위치 실행본이 없다. `fullops install --only runtime`".to_string()),
    }
    if record.as_ref().is_some_and(|r| r["pinned"] == true) {
        notes.push(
            "`install --rollback`으로 되돌린 버전에 고정돼 있다(세션 시작이 올리지 않는다). 풀려면 `fullops install`"
                .to_string(),
        );
    }
    if let (Some(root), Some(installed)) = (root, installed) {
        let package = install::package_version(Some(root));
        if version_of(installed) < version_of(&package) {
            notes.push(format!(
                "고정 위치 실행본({installed})이 플러그인({package})보다 낮다. `fullops install --only runtime`"
            ));
        }
    }
    if let Some((fixed, installed)) = cli::stale_against_fixed() {
        notes.push(format!(
            "이 실행본({})이 고정 위치 실행본({installed})보다 낮다. 세션 PATH가 이전 플러그인 bin을 가리킨다. `/reload-plugins`나 세션 재시작, 그 전까지는 `{}`로 부른다",
            env!("CARGO_PKG_VERSION"),
            fixed.display()
        ));
    }
    let detail = format!(
        "이 실행본 {} / 고정 위치 {} / 플러그인 루트 {}",
        env!("CARGO_PKG_VERSION"),
        installed.unwrap_or("없음"),
        root.map_or("없음".to_string(), |r| r.display().to_string()),
    );
    report.item("실행본", detail, notes);
}

fn tools(report: &mut Report) {
    let mut notes = Vec::new();
    let mut parts = Vec::new();
    match hosts::program_version("git") {
        Known::Yes(version) => {
            if below(&version, (2, 41, 0)) {
                notes.push(format!("git이 낮다({version}). 2.41 이상이 필요하다."));
            }
            parts.push(version);
        }
        Known::Unknown(_) => notes.push("git을 찾지 못했다(2.41 이상이 필요하다).".to_string()),
    }
    let orca = fullops_ext::orca_program();
    let out = hosts::find_program(&orca).map(|found| {
        fullops_ext::run(
            &[found.to_string_lossy().into_owned(), "--version".into()],
            &std::env::temp_dir(),
            Duration::from_secs(30),
            &[],
            None,
        )
    });
    let version = out.as_ref().map(|o| o.stdout_text()).unwrap_or_default();
    if out.is_some_and(|o| o.ok()) && version_of(&version).is_some() {
        if below(&version, (1, 4, 256)) {
            notes.push(format!(
                "orca가 낮다({}). 1.4.256 이상이 필요하다.",
                version.trim()
            ));
        }
        parts.push(format!("orca {}", version.trim()));
    } else {
        notes.push(format!(
            "orca(`{orca}`)의 버전을 읽지 못했다(1.4.256 이상이 필요하다)."
        ));
    }
    report.item("바깥 도구", parts.join(", "), notes);
}

/// PATH에 있는 호스트를 돌려준다.
fn host_row(report: &mut Report) -> Vec<HostId> {
    let mut notes = Vec::new();
    let mut parts = Vec::new();
    let mut present = Vec::new();
    for host in ALL_HOSTS {
        if !hosts::host_available(host) {
            parts.push(format!("{host} 없음"));
            continue;
        }
        present.push(host);
        // 폐쇄망에서는 호스트 CLI를 부르지 않고 PATH에 있는지만 본다
        let version = (!install::offline())
            .then(|| hosts::host_version(host).yes())
            .flatten()
            .unwrap_or_else(|| "버전 모름".into());
        if host == HostId::Claude && below(&version, (2, 1, 295)) {
            notes.push(format!(
                "Claude Code가 낮다({version}). hook 등록의 onFailure 때문에 2.1.295 이상이 필요하다."
            ));
        }
        parts.push(format!("{host} {version}"));
    }
    report.item("호스트", parts.join(", "), notes);
    present
}

/// 돌려주는 것은 플러그인 목록에서 본 Python판 플러그인이다.
fn deps_row(report: &mut Report, root: Option<&Path>, present: &[HostId]) -> Vec<String> {
    match install::load_deps(root) {
        Ok((deps, sha)) => {
            let found = install::check(&deps, &sha, present);
            let mut detail = format!("확인한 호스트 {}개", present.len());
            if !found.optional.is_empty() {
                detail.push_str(&format!("\n    {}", found.optional.join("\n    ")));
            }
            report.item("의존", detail, [found.missing, found.unread].concat());
            return found.python;
        }
        Err(CliError::Internal(why)) => report.item("의존", "deps.toml".into(), vec![why]),
        Err(_) => report.item("의존", "deps.toml".into(), vec!["읽지 못했다.".to_string()]),
    }
    Vec::new()
}

/// 환경 변수가 가리키는 설정 폴더, 없으면 홈 아래의 기본 폴더.
pub(super) fn config_dir(var: &str, dir: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| fullops_store::home().map(|h| h.join(dir)))
}

/// Orca의 사용자 데이터 폴더(Electron userData).
/// shortcut: macOS·Linux는 Electron 기본 경로로 미룬 것이다, 실환경에서 다르면 고친다
fn orca_data() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|d| PathBuf::from(d).join("orca"));
    }
    let home = fullops_store::home()?;
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/orca")
    } else {
        home.join(".config/orca")
    })
}

/// 이 PC의 Claude Code 홈 전부: 지금 환경이 보는 것 먼저.
pub(super) fn claude_homes() -> Vec<PathBuf> {
    let others = other_homes().into_iter();
    let others = others.filter(|(_, host, _)| *host == HostId::Claude);
    config_dir("CLAUDE_CONFIG_DIR", ".claude")
        .into_iter()
        .chain(others.map(|(_, _, path)| path))
        .collect()
}

/// 지금 환경이 보지 않는 Claude Code·Codex 홈 `(환경 변수, 호스트, 폴더)`. 있는지만 본다(안에 인증 정보가 있어 읽지 않는다).
fn other_homes() -> Vec<(&'static str, HostId, PathBuf)> {
    let home = fullops_store::home();
    let orca = orca_data();
    let (now_claude, now_codex) = (
        config_dir("CLAUDE_CONFIG_DIR", ".claude"),
        config_dir("CODEX_HOME", ".codex"),
    );
    let profiles = orca
        .as_ref()
        .map(|o| o.join("claude-profiles"))
        .into_iter()
        .flat_map(std::fs::read_dir)
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("home"));
    let claude = home.as_ref().map(|h| h.join(".claude")).into_iter();
    let codex = [
        home.as_ref().map(|h| h.join(".codex")),
        orca.map(|o| o.join("codex-runtime-home").join("home")),
    ];
    let mut out: Vec<_> = claude
        .chain(profiles)
        .map(|p| ("CLAUDE_CONFIG_DIR", HostId::Claude, p))
        .chain(
            codex
                .into_iter()
                .flatten()
                .map(|p| ("CODEX_HOME", HostId::Codex, p)),
        )
        .filter(|(_, host, path)| {
            let now = if *host == HostId::Codex {
                &now_codex
            } else {
                &now_claude
            };
            path.is_dir()
                && !now
                    .as_ref()
                    .is_some_and(|n| same_path(&n.to_string_lossy(), &path.to_string_lossy()))
        })
        .collect();
    out.sort();
    out
}

fn homes_row(report: &mut Report, others: &[(&'static str, HostId, PathBuf)]) {
    if others.is_empty() {
        return;
    }
    let mut notes = vec![
        "이 홈들은 지금 환경의 설치·확인 대상이 아니다. fullops가 들어 있는지는 보지 않았다(안의 파일을 읽지 않는다). 설치는 사람이 정한다. 에이전트는 아래 명령을 대신 실행하지 않는다."
            .to_string(),
    ];
    notes.extend(others.iter().map(|(var, host, path)| {
        format!(
            "사람이 설치하기로 하면: 환경 변수 `{var}`를 `{}`로 두고 `fullops install --hosts {host}`를 실행한다(끝나면 `{var}`를 되돌린다).",
            path.display()
        )
    }));
    let shown: Vec<String> = others
        .iter()
        .map(|(_, host, path)| format!("{host} {}", path.display()))
        .collect();
    report.item("다른 홈", shown.join(", "), notes);
}

/// Python판(1.24.0)이 남긴 것. 있는지만 보고 지우지 않는다.
fn python_row(
    report: &mut Report,
    mut found: Vec<String>,
    others: &[(&'static str, HostId, PathBuf)],
) {
    let runtime = fullops_store::home().map(|h| h.join(layout::LEGACY_DIR).join("runtime"));
    found.extend(
        runtime
            .filter(|r| r.exists())
            .map(|r| r.display().to_string()),
    );
    let homes = [
        config_dir("CLAUDE_CONFIG_DIR", ".claude"),
        config_dir("CODEX_HOME", ".codex"),
        config_dir("GROK_HOME", ".grok"),
    ];
    found.extend(
        homes
            .into_iter()
            .flatten()
            .chain(others.iter().map(|(_, _, path)| path.clone()))
            .map(|home| home.join("fullops-deps.json"))
            .filter(|file| file.is_file())
            .map(|file| file.display().to_string()),
    );
    if found.is_empty() {
        return;
    }
    report.item(
        "Python판 잔재",
        found.join(", "),
        vec![
            "Python판(fullops-squad 1.24.0)이 남아 있다. 지우지 않았다. 모든 레포와 워크트리를 옮기고 2주가 지난 뒤 `fullops install --retire-python`으로 정리 계획을 본다(계획만 낸다)."
                .to_string(),
        ],
    );
}

/// 이 레포의 모든 워크트리의 세션 폴더.
fn session_dirs(ctx: &Ctx) -> Vec<PathBuf> {
    let Ok(repo) = ctx.repo() else {
        return Vec::new();
    };
    let mut dirs = vec![repo.local().join("sessions")];
    for tree in GitCli::cli(repo.root.clone())
        .worktrees()
        .yes()
        .unwrap_or_default()
    {
        if let Ok(Some(other)) = fullops_store::discover(&tree.path) {
            dirs.push(other.local().join("sessions"));
        }
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

fn session_files(dirs: &[PathBuf]) -> Vec<(PathBuf, Value)> {
    dirs.iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let value = fullops_store::read_json(&path).yes().flatten()?;
            Some((path, value))
        })
        .collect()
}

fn codex_trust(report: &mut Report, sessions: &[(PathBuf, Value)]) {
    let installed = fullops_store::read_deps_state()
        .yes()
        .is_some_and(|s| s.hosts.contains_key(&HostId::Codex));
    if !installed {
        return;
    }
    let ran = sessions.iter().any(|(_, s)| s["host"] == "codex");
    let notes = if ran {
        Vec::new()
    } else {
        vec![
            "Codex에서 fullops hook이 돈 기록이 없다. Codex를 이 레포에서 쓴다면 `/hooks`에서 fullops hook을 신뢰했는지 확인한다."
                .to_string(),
        ]
    };
    report.item(
        "Codex hook 신뢰",
        format!("세션 기록 {}개", sessions.len()),
        notes,
    );
}

fn grok_home() -> Option<PathBuf> {
    install::grok_hook_file()?
        .parent()?
        .parent()
        .map(Path::to_path_buf)
}

/// `trusted_folders.toml`에서 `trusted = true`인 폴더. 읽기만 한다.
/// 파일이 TOML로 읽히지 않으면 그 오류를 돌려준다(grok도 그때는 신뢰를 저장하지 못한다).
fn grok_trusted() -> Result<Vec<String>, String> {
    let file = grok_home().map(|home| home.join("trusted_folders.toml"));
    let text = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .unwrap_or_default();
    let table: toml::Table = toml::from_str(&text).map_err(|e| {
        let at = file.as_ref().map_or(String::new(), |f| f.display().to_string());
        format!("{at}을 TOML로 읽지 못한다({}). grok도 폴더 신뢰를 저장하지 못한다. 중복 항목을 지우는 등 파일을 고친다.", e.message())
    })?;
    Ok(table
        .get("folders")
        .and_then(|f| f.as_table())
        .map(|folders| {
            folders
                .iter()
                .filter(|(_, v)| v.get("trusted").and_then(|t| t.as_bool()) == Some(true))
                .map(|(path, _)| path.clone())
                .collect()
        })
        .unwrap_or_default())
}

fn grok_rows(report: &mut Report, ctx: &Ctx) {
    // 폴더 신뢰: 워크트리는 원본 체크아웃 경로로 본다
    if let Ok(repo) = ctx.repo() {
        let origin = repo.common_dir.parent().unwrap_or(&repo.root).to_path_buf();
        let notes = match grok_trusted() {
            Err(broken) => vec![broken],
            Ok(trusted)
                if origin
                    .ancestors()
                    .any(|dir| trusted.iter().any(|t| same_path(t, &dir.to_string_lossy()))) =>
            {
                Vec::new()
            }
            Ok(_) => {
                vec!["grok worker는 폴더 신뢰가 필요하다. 사용자가 grok에서 승인한다.".to_string()]
            }
        };
        report.item("grok 폴더 신뢰", origin.display().to_string(), notes);
    }
    let file = install::grok_hook_file();
    let shown = file
        .as_ref()
        .map_or("없음".to_string(), |f| f.display().to_string());
    let notes = match install::grok_hook_command() {
        None => vec!["grok의 hook 등록 파일이 없다. `fullops install --hosts grok`".to_string()],
        Some(bin) if !bin.is_file() => vec![format!(
            "hook 등록 파일이 가리키는 실행본({})이 없다. grok에서 hook이 돌지 않는다. `fullops install --hosts grok`",
            bin.display()
        )],
        Some(_) => Vec::new(),
    };
    report.item("grok hook 등록", shown, notes);
}

fn agy_row(report: &mut Report, active: bool) {
    let Some(record) = fullops_store::read_deps_state()
        .yes()
        .and_then(|s| s.hosts.get(&HostId::Agy).cloned())
    else {
        return;
    };
    let mut notes = Vec::new();
    if version_of(&record.self_version) < version_of(env!("CARGO_PKG_VERSION")) {
        notes.push(
            "agy의 fullops 플러그인과 그 hook 실행본이 낡았다. `fullops install --hosts agy`"
                .to_string(),
        );
    }
    let mut detail = format!("설치한 버전 {}", record.self_version);
    if active {
        detail.push_str(". agy의 hook은 CLI에서만 돈다");
    }
    report.item("agy 패키지", detail, notes);
}

/// 설치된 Chrome. Linux의 Chromium도 같은 옵션으로 돌아 함께 본다.
fn chrome_installed() -> bool {
    let windows = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("Google/Chrome/Application/chrome.exe"));
    let mac = [Some(PathBuf::from("/")), fullops_store::home()]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
    windows.chain(mac).any(|p| p.is_file())
        || [
            "google-chrome",
            "google-chrome-stable",
            "chrome",
            "chromium",
            "chromium-browser",
        ]
        .into_iter()
        .any(|name| hosts::find_program(name).is_some())
}

/// 화면을 직접 열어 볼 브라우저(`[test] browser`)와 지금 쓸 수 있는지. 실행 파일과 세션만 보고 띄우지 않는다.
/// 고르는 조건은 `fullops-test` 스킬의 `browser.md`와 같아야 한다.
fn browser_row(report: &mut Report, config: &Config) {
    let program = fullops_ext::orca_program();
    let orca = cli::session_handle().is_some() && hosts::find_program(&program).is_some();
    let browser = config.browser(orca);
    let (usable, need) = match browser {
        Browser::Orca => (
            orca,
            format!("Orca 안의 세션과 Orca 실행 파일(`{program}`)이 있어야 한다"),
        ),
        Browser::Ego => (
            hosts::find_program("ego-browser").is_some(),
            "`ego-browser` 명령이 있어야 한다".into(),
        ),
        Browser::Chrome => (chrome_installed(), "Chrome이 설치돼 있어야 한다".into()),
    };
    let from = match config.test_browser {
        Some(_) => "`[test] browser`에 적은 값".to_string(),
        None if orca => "기본값".to_string(),
        None => format!(
            "기본값은 orca인데 Orca 밖이거나 Orca 실행 파일(`{program}`)이 없어 chrome으로 넘어갔다"
        ),
    };
    let kept = match config.test_browser {
        Some(_) => " 적은 값이라 다른 브라우저로 바꾸지 않았다.",
        None => "",
    };
    let notes = if usable {
        Vec::new()
    } else {
        vec![format!(
            "지금 {browser} 브라우저를 쓸 수 없다. {need}.{kept} 준비하거나 `.fullops/fullops.toml`의 `[test] browser`를 `orca`·`ego`·`chrome` 가운데 쓸 수 있는 것으로 고친다."
        )]
    };
    report.item("화면 확인 브라우저", format!("{browser}({from})"), notes);
}

fn repo_rows(report: &mut Report, ctx: &Ctx) {
    let Ok(repo) = ctx.repo() else {
        // 옛 자리 레포는 비활성이다. 옮기라고 알린다(설계 13.6절)
        match fullops_store::legacy_root(&ctx.start) {
            Some(root) => report.item(
                "레포",
                format!("{}: 옛 자리(`.fullops-squad/`)", root.display()),
                vec![fullops_core::messages::LEGACY_REPO.to_string()],
            ),
            None => report.item(
                "레포",
                "활성 레포가 아니다(설치 항목만 봤다)".into(),
                Vec::new(),
            ),
        }
        return;
    };
    let mut notes = Vec::new();
    // 무시 목록에 있으면서 추적되는 파일: 한 번 커밋된 캡처·임시 파일이 계속 따라다닌다
    let ignored = super::init::git(
        &repo.root,
        &[
            "ls-files",
            "-c",
            "-i",
            "--exclude-standard",
            "-z",
            "--",
            layout::DIR,
        ],
    )
    .unwrap_or_default();
    let ignored: Vec<&str> = ignored.split('\0').filter(|p| !p.is_empty()).collect();
    if !ignored.is_empty() {
        let shown: Vec<&str> = ignored.iter().take(5).copied().collect();
        notes.push(format!(
            "`.fullops/` 아래에 무시 목록에 있으면서 추적되는 파일이 {}개 있다: {}{}. `git rm --cached <경로>`로 추적을 풀고 커밋한다.",
            ignored.len(),
            shown.join(", "),
            if ignored.len() > shown.len() { " …" } else { "" }
        ));
    }
    // `init`이 까는 블록이 없으면 그 문서를 읽는 세션은 막힐 때에야 규칙을 안다
    let (mut missing, mut broken) = (Vec::new(), Vec::new());
    for name in assets::ENTRY_DOCS {
        let text = std::fs::read_to_string(repo.root.join(name)).unwrap_or_default();
        match super::init::block_span(&text, assets::BLOCK_START, assets::BLOCK_END) {
            Ok(Some(_)) => {}
            Ok(None) => missing.push(name),
            Err(_) => broken.push(name),
        }
    }
    if !missing.is_empty() {
        notes.push(format!(
            "관리 블록이 없다: {}. `fullops init`을 다시 실행하면 넣는다.",
            missing.join(", ")
        ));
    }
    if !broken.is_empty() {
        notes.push(format!(
            "관리 블록의 시작·끝 표식이 한 쌍이 아니다: {}. 한 쌍으로 고친 뒤 `fullops init`을 다시 실행한다.",
            broken.join(", ")
        ));
    }
    match ctx.config() {
        Ok(config) => {
            let parallel = config.parallel;
            let hint = if parallel == Parallel::Ultra {
                fullops_core::messages::install::ULTRA_NOTES
                    .map(String::from)
                    .to_vec()
            } else {
                Vec::new()
            };
            report.item("병렬 방침", format!("parallel = \"{parallel}\""), hint);
            browser_row(report, config);
            let policy = crate::approval::current(&repo, &config);
            let detail = policy.as_ref().map(|p| {
                format!(
                    "뻔한 것과 deploy {}개, publish {}개, delete {}개",
                    p.deploy.len(),
                    p.publish.len(),
                    p.delete.len()
                )
            });
            let hint = crate::approval::hint(&repo.root, policy.as_ref());
            report.item(
                "배포·공개·삭제의 승인",
                detail.unwrap_or_else(|| "꺼짐".into()),
                hint.into_iter().collect(),
            );
        }
        Err(CliError::Policy(e)) => notes.push(format!("fullops.toml: {e}")),
        Err(_) => notes.push("fullops.toml을 읽지 못했다.".to_string()),
    }
    if let Known::Unknown(why) = fullops_store::read_state(repo) {
        notes.push(format!("state.json을 읽지 못했다({why})."));
    }
    let shared = repo.common_dir.to_string_lossy().to_lowercase();
    let synced = [
        "onedrive",
        "dropbox",
        "google drive",
        "googledrive",
        "icloud",
    ]
    .iter()
    .any(|name| shared.contains(name));
    if synced || shared.starts_with("\\\\") || shared.starts_with("//") {
        notes.push(
            "Git 공용 디렉터리가 네트워크·동기화 폴더에 있다. 잠금과 원자 교체가 깨질 수 있다."
                .to_string(),
        );
    }
    report.item("레포", repo.root.display().to_string(), notes);
}

/// 등록한 lint 명령의 실행 파일이 이 PC에 있는가(LINT-ENV를 병합 전에 미리 본다). 경로로 준 이름은 그 명령의 cwd 기준이다.
fn lint_row(report: &mut Report, root: &Path) {
    let text = std::fs::read_to_string(root.join(layout::lint_json())).ok();
    let config = match fullops_core::lint_rules::parse_lint_config(
        text.as_deref(),
        crate::assets::LINT_JSON,
    ) {
        Ok(config) => config,
        Err(why) => return report.item("lint 명령", "lint.json을 읽지 못했다".into(), vec![why]),
    };
    let (mut missing, mut scripts) = (Vec::new(), Vec::new());
    for c in &config.commands {
        let Some(program) = c.run.first() else {
            continue;
        };
        let path = Path::new(program);
        let by_path = path.components().count() > 1;
        let found = if by_path {
            root.join(&c.cwd).join(program).is_file()
        } else {
            fullops_ext::proc::find_program(program).is_some()
        };
        let name = format!("{}: `{program}`", c.name);
        // PATHEXT를 쓰지 않는다: 거기 든 `.js`·`.vbs`도 바로 띄우면 같은 오류(193)다
        let starts = path.extension().is_some_and(|e| {
            ["exe", "com", "bat", "cmd"]
                .iter()
                .any(|s| e.eq_ignore_ascii_case(s))
        });
        if !found {
            missing.push(name);
        } else if cfg!(windows) && by_path && !starts {
            scripts.push(name);
        }
    }
    let mut notes = Vec::new();
    if !scripts.is_empty() {
        notes.push(format!(
            "{}: {}. 이대로면 lint가 LINT-ENV(실행 불가)로 끝난다.",
            scripts.join(", "),
            super::lint::NOT_PROGRAM
        ));
    }
    if !missing.is_empty() {
        notes.push(format!(
            "실행 파일이 없는 등록 명령: {}. 이대로면 lint가 LINT-ENV(실행 불가)로 끝난다. 설치하거나 `.fullops/config/lint.json`의 `run`을 이 PC에서 도는 명령으로 고친다.",
            missing.join(", ")
        ));
    }
    report.item(
        "lint 명령",
        format!("등록 {}개", config.commands.len()),
        notes,
    );
}

/// Claude Code의 auto mode 분류기 규칙(`autoMode`)은 사용자 설정에서만 읽힌다. 읽기만 하고 쓰지 않는다(호스트 설정 불간섭).
fn automode_row(report: &mut Report, root: Option<&Path>) {
    let has = |path: PathBuf| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v.get("autoMode").is_some())
    };
    let user =
        config_dir("CLAUDE_CONFIG_DIR", ".claude").is_some_and(|d| has(d.join("settings.json")));
    let project: Vec<&str> = ["settings.json", "settings.local.json"]
        .into_iter()
        .filter(|name| root.is_some_and(|r| has(r.join(".claude").join(name))))
        .collect();
    let mut notes = Vec::new();
    if !project.is_empty() {
        notes.push(format!(
            "프로젝트 `.claude/{}`의 autoMode는 읽히지 않는다. 운영 ssh 같은 명령은 프로젝트 허용 규칙으로 분류기를 넘지 못한다. 운영 배포는 worker가 쓴 스크립트를 sha256 대조 뒤 사람이 실행한다(fullops-orca 스킬의 `운영 배포`).",
            project.join("`·`.claude/")
        ));
    }
    report.item(
        "auto mode 규칙",
        format!(
            "Claude Code의 `autoMode`는 사용자 설정 `~/.claude/settings.json`에서만 읽힌다(지금 {}). fullops는 이 설정을 쓰지 않는다",
            if user { "있음" } else { "없음" }
        ),
        notes,
    );
}

/// 메모 위생(설계 6.1.6절): 역할 교훈 파일의 크기·이름, `guide/`·`templates/` 글의 깨진 경로. `merge`도 쓴다.
/// 파일 순서는 경로 순으로 정한다(정리 과제의 담당이 파일 시스템의 나열 순서에 따라 바뀌지 않게).
pub(super) fn memo_issues(root: &Path, config: &Config) -> Vec<Issue> {
    fn sorted(dir: &Path) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        paths.sort();
        paths
    }
    fn markdown(dir: &Path, out: &mut Vec<PathBuf>) {
        for path in sorted(dir) {
            if path.is_dir() {
                markdown(&path, out);
            } else if path.extension().is_some_and(|e| e == "md") {
                out.push(path);
            }
        }
    }
    let is_role = |stem: &str| RoleId::new(stem).is_ok_and(|id| config.roles.contains_key(&id));
    let mut issues = Vec::new();
    for path in sorted(&root.join(layout::roles_dir())) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !name.starts_with('.') && path.is_file() {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            issues.extend(memo::note_issues(&name, &text, &is_role));
        }
    }
    let mut files = Vec::new();
    markdown(&root.join(layout::guide("")), &mut files);
    markdown(&root.join(layout::template("")), &mut files);
    let exists = |rel: &str| root.join(rel).exists();
    for path in files {
        let rel = path_text(path.strip_prefix(root).unwrap_or(&path));
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        issues.extend(memo::broken_refs(&rel, &text, &exists, &is_role));
    }
    issues
}

fn memo_row(report: &mut Report, ctx: &Ctx) {
    let (Ok(repo), Ok(config)) = (ctx.repo(), ctx.config()) else {
        return;
    };
    let issues = memo_issues(&repo.root, config);
    let mut notes: Vec<String> = issues
        .iter()
        .take(10)
        .map(|i| format!("{}: {}", i.path, i.text))
        .collect();
    if issues.len() > notes.len() {
        notes.push(format!("외 {}건", issues.len() - notes.len()));
    }
    if !notes.is_empty() {
        notes.push(
            "`fullops merge`가 정리 과제 행(`MEMO-TIDY-<날짜>`)을 `PLANS.md`에 한 번 더한다."
                .to_string(),
        );
    }
    report.item("메모", format!("경고 {}건", issues.len()), notes);
}

/// 이미 기준 브랜치에 들어갔는데 `PLANS.md`에 대기·진행으로 남은 행. 기록과 git만 보고 표는 고치지 않는다.
/// 결정·배포를 기다리거나 일하고 있는 과제(`board::rows`에 자리가 있는 키)와 보류한 행은 뺀다.
fn plan_row(report: &mut Report, ctx: &Ctx) {
    let (Ok(repo), Ok(config)) = (ctx.repo(), ctx.config()) else {
        return;
    };
    let plan = fullops_store::read_plan(repo, assets::PLANS_MD)
        .yes()
        .unwrap_or_default();
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let archive = fullops_store::read_archive(repo).yes().unwrap_or_default();
    let busy = board::rows(&state, &plan, &|_| false);
    let open: Vec<&PlanRow> = plan
        .rows
        .iter()
        .filter(|r| match &r.status {
            PlanStatus::Ready => true,
            PlanStatus::Other(_) => !fullops_core::plan::closed(&r.status),
            _ => false,
        })
        .filter(|r| !busy.iter().any(|b| b.key == r.key))
        .collect();
    let keys: Vec<(String, i64)> = open.iter().map(|r| (r.key.to_string(), 0)).collect();
    let commits = rsi::already_landed(repo, config, &keys);
    let reported = |key: &TaskKey| {
        let last = state
            .completions
            .iter()
            .filter(|c| c.key.as_ref() == Some(key))
            .max_by_key(|c| c.received_at);
        match last {
            Some(c) => {
                c.outcome == WorkOutcome::Succeeded
                    && rsi::landed_time(repo, &config.base, c).is_some()
            }
            None => archive.iter().any(
                |l| matches!(l, ArchiveLine::Task(t) if &t.key == key && t.landed_at.is_some()),
            ),
        }
    };
    // 옮겨 적은 커밋을 찾는 확인은 느리다: 보일 만큼 찾으면 멈춘다
    let mut notes: Vec<String> = open
        .iter()
        .filter_map(|r| {
            let commit = commits.get(r.key.as_str()).map(|c| format!("커밋 {c}"));
            let why = commit.or_else(|| reported(&r.key).then(|| "완료 보고 기록".into()))?;
            Some(format!("{}({}번째 줄): {why}", r.key, r.line))
        })
        .take(PLAN_SHOW)
        .collect();
    let detail = format!(
        "열린 행 {}개, 이미 들어간 것으로 보이는 행 {}개{}",
        open.len(),
        notes.len(),
        if notes.len() == PLAN_SHOW {
            " 이상"
        } else {
            ""
        }
    );
    if !notes.is_empty() {
        notes.push(
            "기준 브랜치에 이미 들어간 과제로 보인다. 확인하고 끝났으면 `fullops plan set <KEY> --status 완료`로 고친다(자동으로 고치지 않는다)."
                .to_string(),
        );
    }
    report.item("PLANS 행", detail, notes);
}

fn hook_row(report: &mut Report, dirs: &[PathBuf], sessions: &[(PathBuf, Value)]) {
    let since = fullops_store::now() - DAY;
    let mut errors = 0;
    for dir in dirs {
        let trace = dir.parent().map(|local| local.join("trace"));
        for entry in trace
            .into_iter()
            .flat_map(std::fs::read_dir)
            .flatten()
            .flatten()
        {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            errors += text
                .lines()
                .filter_map(|line| serde_json::from_str::<TraceLine>(line).ok())
                .filter(|line| line.t >= since && line.err.is_some())
                .count();
        }
    }
    // 세션 파일은 있는데 실행 표식도 추적도 없는 최근 세션
    let silent = sessions
        .iter()
        .filter(|(_, s)| s["last_seen"].as_i64().is_some_and(|t| t >= since))
        .filter(|(path, _)| {
            let seen = path.with_extension("seen");
            let trace = path
                .parent()
                .and_then(Path::parent)
                .zip(path.file_stem())
                .map(|(local, sid)| local.join("trace").join(sid).with_extension("jsonl"));
            !seen.exists() && !trace.is_some_and(|t| t.exists())
        })
        .count();
    let mut notes = Vec::new();
    if errors > 0 {
        notes.push(format!(
            "최근 24시간 hook 추적에 오류·시간 초과가 {errors}건 있다. `fullops why`로 본다."
        ));
    }
    if silent > 0 {
        notes.push(format!(
            "추적과 실행 표식이 없는 최근 세션이 {silent}개 있다."
        ));
    }
    report.item(
        "hook 실행",
        format!("오류 {errors}건, 표식 없는 세션 {silent}개"),
        notes,
    );
}

/// 사용량 기록(설계 6.2.4절)이 쌓이는지: 날 파일 수와 처음·마지막 날.
fn usage_row(report: &mut Report, repo: &fullops_store::Repo) {
    let dir = repo.shared().join("usage");
    let mut days: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".jsonl")
                .map(str::to_string)
        })
        .collect();
    days.sort();
    let detail = match (days.first(), days.last()) {
        (Some(first), Some(last)) => {
            format!("{}일({first}~{last}) {}", days.len(), path_text(&dir))
        }
        _ => format!("아직 없음 {}", path_text(&dir)),
    };
    report.item("사용량 기록", detail, Vec::new());
}

pub fn run(ctx: &Ctx, mut parser: lexopt::Parser) -> Result<u8, CliError> {
    if let Some(arg) = parser.next()? {
        return Err(arg.unexpected().into());
    }
    let root = cli::plugin_root();
    let root = root.as_deref();
    let mut report = Report {
        items: Vec::new(),
        lines: Vec::new(),
    };
    runtime(&mut report, root);
    tools(&mut report);
    let present = host_row(&mut report);
    let python = deps_row(&mut report, root, &present);
    let others = other_homes();
    homes_row(&mut report, &others);
    python_row(&mut report, python, &others);
    let active = ctx.repo().is_ok();
    let dirs = session_dirs(ctx);
    let sessions = session_files(&dirs);
    if active {
        codex_trust(&mut report, &sessions);
    }
    if present.contains(&HostId::Grok) {
        grok_rows(&mut report, ctx);
    }
    agy_row(&mut report, active);
    // Git Bash 항목은 Claude Code 등록이 shell form일 때만 본다. 지금 등록은 exec form이라 보지 않는다(설계 10.4절)
    repo_rows(&mut report, ctx);
    if present.contains(&HostId::Claude) {
        automode_row(&mut report, ctx.repo().ok().map(|r| r.root.as_path()));
    }
    if let Ok(repo) = ctx.repo() {
        lint_row(&mut report, &repo.root);
    }
    if active {
        memo_row(&mut report, ctx);
        plan_row(&mut report, ctx);
        hook_row(&mut report, &dirs, &sessions);
    }
    if let Ok(repo) = ctx.repo() {
        usage_row(&mut report, repo);
    }
    let offline = install::offline();
    let note = if offline {
        vec![
            "설치의 네트워크 단계를 건너뛴다. 호스트 CLI의 버전과 플러그인 목록도 조회하지 않았다."
                .to_string(),
        ]
    } else {
        Vec::new()
    };
    report.item(
        "폐쇄망",
        format!("FULLOPS_OFFLINE {}", if offline { "켜짐" } else { "꺼짐" }),
        note,
    );
    ctx.print(&report.lines.join("\n"), json!({ "items": report.items }));
    Ok(EXIT_OK)
}
