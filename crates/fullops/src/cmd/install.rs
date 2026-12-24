//! `fullops install`: 실행본 복사, 네 호스트의 플러그인 등록, 의존 플러그인·스킬 설치와 확인(설계 10.3절, 9.5절).
//! 호스트 CLI에는 계약에서 확인된 설치·목록 명령만 넘긴다. `--trust` 같은 신뢰 인자와 `--help`는 넘기지 않는다.
//! 호스트 쪽 폴더에 직접 쓰는 파일은 grok의 hook 등록 파일 하나뿐이다.

mod runtime;
mod skills;

use runtime::{KEEP_OLD_BINS, downgrade, kept_source, prune, rollback, swap_in};
#[cfg(test)]
use runtime::{binary_name, old_bin_name, old_bins, starts, trim_old_bins};
pub use runtime::{platform_binary, runtime_stage};
use skills::{backup_skills, folder_sha256, restore_skills};

use crate::assets;
use crate::cli::{self, CliError, Ctx, EXIT_OK, EXIT_REFUSED};
use fullops_core::deps::{self, ALL_HOSTS, InstallStage, Step, StepKind, host_commands};
use fullops_core::messages::install as msg;
use fullops_core::model::{Deps, HostId, HostInstall, Known, path_text, sha256_hex};
use fullops_ext::hosts;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 설치 명령의 제한 시간(설계 9.5절).
const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
/// 스킬 설치 도구(`npx skills add`) 한 번의 제한. 내려받기와 복사뿐이라 짧게 둔다: 매달려도 설치 전체를 오래 붙잡지 않는다.
const SKILL_TIMEOUT: Duration = Duration::from_secs(180);

/// 이 스킬 묶음이 이미 깔려 있는가: 의존 목록이 그대로이고(설치 기록의 지문이 같다), 이름을 아는 스킬이 대상 호스트마다 있다.
/// 이름이 `*`인 묶음은 무엇이 깔렸는지 알 수 없어 늘 다시 부른다.
fn skills_present(step: &Step, fresh: bool) -> bool {
    let names: Vec<&String> = step
        .argv
        .iter()
        .skip_while(|a| *a != "--skill")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .collect();
    fresh
        && !names.is_empty()
        && names.iter().all(|n| *n != "*")
        && step.hosts.iter().all(|&host| {
            let roots = hosts::skill_roots(host);
            names
                .iter()
                .all(|n| roots.iter().any(|r| r.join(n).join("SKILL.md").is_file()))
        })
}

/// 이름을 모르는 묶음(`*`): 의존 목록 지문이 같고 지난 설치가 그 호스트들에서 모두 끝났으면 이미 깔린 것으로 본다.
/// shortcut: 묶음 원천에 새 스킬이 생겨도 의존 목록이 바뀔 때까지 받지 않는다, 필요해지면 묶음별 설치 기록을 남긴다
fn star_bundle_done(step: &Step, done: &[HostId]) -> bool {
    skill_names_of(&step.argv).contains(&"*") && step.hosts.iter().all(|h| done.contains(h))
}

/// `*` 묶음을 다시 받지 않아도 되는 호스트: 지난 설치가 끝났고(complete) 그것이 이레 안이다.
/// 이레가 지나면 묶음 원천에 새로 생긴 스킬을 받으려고 다시 부른다(D019 조건).
fn recently_done(state: Option<&fullops_store::DepsState>, now: i64) -> Vec<HostId> {
    const STAR_REFRESH_SECS: i64 = 7 * 24 * 3600;
    state
        .iter()
        .flat_map(|s| s.hosts.iter())
        .filter(|(_, h)| h.complete && now - h.at <= STAR_REFRESH_SECS)
        .map(|(&host, _)| host)
        .collect()
}

fn skill_names_of(argv: &[String]) -> Vec<&str> {
    argv.iter()
        .skip_while(|a| *a != "--skill")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .map(String::as_str)
        .collect()
}

fn fullops_home() -> io::Result<PathBuf> {
    fullops_store::fullops_home()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "사용자 홈을 찾지 못했습니다"))
}

fn fixed_bin() -> io::Result<PathBuf> {
    fullops_store::fixed_bin()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "사용자 홈을 찾지 못했습니다"))
}

/// grok의 hook 등록 파일 `<GROK_HOME 또는 ~/.grok>/hooks/fullops.json`.
pub(super) fn grok_hook_file() -> Option<PathBuf> {
    std::env::var_os("GROK_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| fullops_store::home().map(|h| h.join(".grok")))
        .map(|dir| dir.join("hooks").join("fullops.json"))
}

/// 플러그인 루트의 `VERSION`, 없으면 이 실행본의 버전.
pub(super) fn package_version(root: Option<&Path>) -> String {
    root.and_then(|r| std::fs::read_to_string(r.join("VERSION")).ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", from.display())))
}

/// grok·agy 패키지를 통합 패키지의 재료로 조립한다. 새 폴더에 복사한 뒤 제자리로 이름을 바꾼다.
fn assemble(root: &Path, host: HostId, target: &Path) -> io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("조립할 자리가 없습니다"))?;
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!("{host}.new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let built = deps::package_items(host)
        .iter()
        .try_for_each(|(from, to)| copy_tree(&root.join(from), &staging.join(to)))
        .and_then(|()| {
            let old = parent.join(format!("{host}.old-{}", fullops_store::now()));
            swap_in(&staging, target, &old)
        });
    if built.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    built
}

#[derive(Default)]
struct Args {
    hosts: Option<Vec<HostId>>,
    only: Vec<String>,
    dry_run: bool,
    check: bool,
    prune: bool,
    rollback: bool,
    remove_hooks: bool,
    allow_downgrade: bool,
    restore_skills: bool,
    /// `--restore-skills`·`--retire-python`의 실행. 없으면 계획만 낸다.
    apply: bool,
    retire: super::retire::Args,
}

fn parse_args(mut parser: lexopt::Parser) -> Result<Args, CliError> {
    use lexopt::prelude::*;
    let mut args = Args::default();
    while let Some(arg) = parser.next()? {
        match arg {
            Long("hosts") => {
                let value = parser.value()?.string()?;
                let mut list = Vec::new();
                for name in value.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    if name == "all" {
                        list.extend(ALL_HOSTS);
                    } else {
                        list.push(HostId::parse(name).ok_or_else(|| {
                            CliError::Usage(format!(
                                "모르는 호스트입니다: {name}. claude, codex, grok, agy, all 가운데 고릅니다."
                            ))
                        })?);
                    }
                }
                list.sort();
                list.dedup();
                args.hosts = Some(list);
            }
            Long("only") => {
                let value = parser.value()?.string()?;
                if !matches!(value.as_str(), "runtime" | "plugin" | "deps") {
                    return Err(CliError::Usage(format!(
                        "--only의 값은 runtime, plugin, deps 가운데 하나입니다: {value}"
                    )));
                }
                args.only.push(value);
            }
            Long("dry-run") => args.dry_run = true,
            Long("check") => args.check = true,
            Long("prune") => args.prune = true,
            Long("rollback") => args.rollback = true,
            Long("remove-hooks") => args.remove_hooks = true,
            Long("allow-downgrade") => args.allow_downgrade = true,
            Long("restore-skills") => args.restore_skills = true,
            Long("apply") => args.apply = true,
            Long("retire-python") => args.retire.on = true,
            Long("remove-meter") => args.retire.remove_meter = true,
            Long("restore") => args.retire.restore = Some(parser.value()?.string()?),
            Long("repos") => {
                let value = parser.value()?.string()?;
                args.retire.repos.extend(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from),
                );
            }
            other => return Err(other.unexpected().into()),
        }
    }
    Ok(args)
}

/// 폐쇄망 설정(`FULLOPS_OFFLINE=1`)인가. `install`은 네트워크 단계를, `--check`와 `doctor`는 호스트 CLI 조회를 건너뛴다.
pub(super) fn offline() -> bool {
    std::env::var("FULLOPS_OFFLINE").is_ok_and(|v| v == "1")
}

/// `deps.toml`과 그 글의 sha256. 형식이 맞지 않으면 내장 사본으로 넘어가지 않고 종료 코드 1이다.
pub(super) fn load_deps(root: Option<&Path>) -> Result<(Deps, String), CliError> {
    let (deps, path) = fullops_store::load_deps(root, assets::DEPS_TOML)
        .map_err(|e| CliError::Internal(e.to_string()))?;
    let text = if path.as_os_str().is_empty() {
        assets::DEPS_TOML.to_string()
    } else {
        std::fs::read_to_string(&path)?
    };
    Ok((deps, sha256_hex(text.as_bytes())))
}

/// 고른 호스트 가운데 PATH에 실행 파일이 있는 것. 고르지 않았으면 넷 가운데 있는 것 전부다.
/// 고른 호스트가 없으면 건너뛴다고 알린다(실패가 아니다).
fn targets(ctx: &Ctx, chosen: Option<&[HostId]>) -> Vec<HostId> {
    let mut out = Vec::new();
    for &host in chosen.unwrap_or(&ALL_HOSTS) {
        if hosts::host_available(host) {
            out.push(host);
        } else if chosen.is_some() {
            ctx.note(&msg::host_missing(host_commands(host).program));
        }
    }
    out
}

fn stage_name(stage: InstallStage) -> &'static str {
    match stage {
        InstallStage::Plugin => "plugin",
        InstallStage::Deps => "deps",
    }
}

fn tail3(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

/// 호스트 하나의 진행 기록.
#[derive(Default)]
struct HostRun {
    failed: Vec<String>,
    /// 실패한 명령의 stderr 끝 3줄.
    detail: Vec<String>,
    /// 건너뛴 것(실패가 아니다). 있으면 `complete`가 아니다.
    skipped: Vec<String>,
    stopped: bool,
    /// 이 호스트에 fullops 플러그인이나 hook 등록 파일을 넣었다(끝의 알림을 정한다).
    self_installed: bool,
}

struct Runner<'a> {
    ctx: &'a Ctx,
    root: Option<&'a Path>,
    runs: BTreeMap<HostId, HostRun>,
    notices: BTreeSet<&'static str>,
    deps: &'a Deps,
}

impl Runner<'_> {
    fn run_mut(&mut self, host: HostId) -> &mut HostRun {
        self.runs.entry(host).or_default()
    }

    fn fail(&mut self, host: HostId, what: &str, detail: &str) {
        let run = self.run_mut(host);
        run.failed.push(what.to_string());
        if !detail.is_empty() {
            run.detail.push(format!("{what}\n{detail}"));
        }
        run.stopped = true;
    }

    /// 호스트별 명령 하나. 실패하면 그 호스트의 남은 호스트별 명령을 건너뛴다.
    fn host_step(&mut self, host: HostId, step: &Step) {
        if self.run_mut(host).stopped {
            return;
        }
        self.ctx.note(&format!("[{host}] {}", step.what));
        match step.kind {
            StepKind::Assemble => {
                let (Some(root), Some(target)) = (self.root, step.argv.get(1)) else {
                    return;
                };
                if !root.join("hosts").join(host.as_str()).is_dir() {
                    self.skip_package(host);
                    return;
                }
                if let Err(e) = assemble(root, host, Path::new(target)) {
                    self.fail(host, &step.what, &e.to_string());
                }
            }
            StepKind::HookFile => {
                let (Some(file), Some(bin)) = (step.argv.first(), step.argv.get(1)) else {
                    return;
                };
                if !Path::new(bin).is_file() {
                    self.ctx.note(msg::HOOK_NEEDS_RUNTIME);
                    self.run_mut(host).skipped.push(step.what.clone());
                    return;
                }
                let text = deps::grok_hook_json(Path::new(bin));
                match fullops_store::write_atomic(Path::new(file), text.as_bytes()) {
                    Ok(()) => self.run_mut(host).self_installed = true,
                    Err(e) => self.fail(host, &step.what, &e.to_string()),
                }
            }
            _ => {
                // 조립을 건너뛴 호스트는 그 패키지의 설치 명령도 건너뛴다
                if step.kind == StepKind::SelfInstall
                    && host_commands(host).local_package
                    && !step.argv.last().is_some_and(|p| Path::new(p).is_dir())
                {
                    return;
                }
                let grok_self = host == HostId::Grok && step.kind == StepKind::SelfInstall;
                if grok_self
                    && step
                        .argv
                        .last()
                        .is_some_and(|p| hosts::grok_installed_from(p))
                {
                    self.ctx.note(msg::GROK_ALREADY_INSTALLED);
                    self.run_mut(host).self_installed = true;
                    return;
                }
                let out = hosts::run_step(step, INSTALL_TIMEOUT);
                if !out.ok() {
                    let mut detail = tail3(&out.stderr_text());
                    if grok_self && detail.contains("--trust") {
                        detail = format!("{detail}\n→ {}", msg::GROK_PLUGIN_TRUST);
                    }
                    self.fail(host, &step.what, &detail);
                    return;
                }
                if step.kind == StepKind::SelfInstall {
                    self.run_mut(host).self_installed = true;
                }
            }
        }
    }

    fn skip_package(&mut self, host: HostId) {
        self.ctx.note(&msg::package_missing(host));
        self.run_mut(host).skipped.push(format!("{host} 플러그인"));
    }
}

fn step_json(host: Option<HostId>, step: &Step) -> Value {
    json!({
        "host": host,
        "stage": stage_name(step.stage),
        "kind": format!("{:?}", step.kind),
        "what": step.what,
        "argv": step.argv,
        "hosts": step.hosts,
    })
}

fn install(ctx: &Ctx, args: &Args) -> Result<u8, CliError> {
    let root = cli::plugin_root();
    let root = root.as_deref();
    let (deps, manifest_sha) = load_deps(root)?;
    let wants = |stage: &str| args.only.is_empty() || args.only.iter().any(|o| o == stage);
    let offline = offline();
    let network = !offline && (wants("plugin") || wants("deps"));
    let version = package_version(root);
    let mut lines = Vec::new();
    let mut plan_json = Vec::new();

    // 1. 실행본 단계
    let mut runtime_json = Value::Null;
    if wants("runtime")
        && !args.allow_downgrade
        && let Some(refusal) = downgrade(root)?
    {
        return Err(CliError::Refused(vec![refusal]));
    }
    if wants("runtime") {
        let fixed = fixed_bin()?;
        if args.dry_run {
            let home = fullops_home()?;
            lines.push(format!(
                "[runtime] 실행본과 deps.toml 복사 → {}, {}",
                fixed.display(),
                home.join("deps.toml").display()
            ));
            if let Some(kept) = root.map(kept_source).transpose()?.flatten() {
                lines.push(format!("[runtime] 배포본 보관 → {}", kept.display()));
            }
            lines.push(format!(
                "[runtime] 쓰기: {}",
                home.join("install.json").display()
            ));
        } else {
            let done = runtime_stage(root)
                .map_err(|e| CliError::Internal(format!("실행본을 설치하지 못했습니다: {e}")))?;
            lines.push(format!("실행본: {} ({})", done.bin.display(), done.version));
            if done.trimmed.0 > 0 {
                lines.push(format!(
                    "옛 실행본 {}개({:.1}MB)를 지웠다(최근 {KEEP_OLD_BINS}개는 남긴다)",
                    done.trimmed.0,
                    done.trimmed.1 as f64 / 1_048_576.0
                ));
            }
            runtime_json = json!({"bin": path_text(&done.bin), "version": done.version, "copied": done.copied});
        }
    }
    if offline && (wants("plugin") || wants("deps")) {
        ctx.note(msg::OFFLINE);
    }

    // 2. 계획. --dry-run은 조회 명령도 부르지 않는다(등록 여부는 "모른다"로 계획한다)
    let hosts = if network {
        targets(ctx, args.hosts.as_deref())
    } else {
        Vec::new()
    };
    if network && hosts.is_empty() {
        ctx.note("PATH에서 호스트 CLI(claude, codex, grok, agy)를 찾지 못해 플러그인 등록과 의존 설치를 하지 않았다.");
    }
    let registered: BTreeMap<HostId, Known<BTreeMap<String, String>>> = if args.dry_run {
        BTreeMap::new()
    } else {
        hosts
            .iter()
            .map(|&h| (h, hosts::host_marketplaces(h)))
            .collect()
    };
    let package_dir = root
        .filter(|r| r.join("hosts").is_dir())
        .map(|_| fullops_home().map(|h| h.join("package").join(&version)))
        .transpose()?;
    let mut plan = deps::install_plan(&deps, &hosts, &registered, package_dir.as_deref());
    if let Some(hook_file) = grok_hook_file() {
        plan.bind(root, &hook_file, &fixed_bin()?);
    }
    let keep = |step: &Step| wants(stage_name(step.stage));
    let skill_cli = deps.skill_cli.first().map(String::as_str).unwrap_or("npx");
    let skills: Vec<&Step> = plan.skills.iter().filter(|s| keep(s)).collect();
    let have_skill_cli = hosts::find_program(skill_cli).is_some();

    let mut runner = Runner {
        ctx,
        root,
        runs: hosts.iter().map(|&h| (h, HostRun::default())).collect(),
        notices: BTreeSet::new(),
        deps: &deps,
    };

    if args.dry_run {
        for (&host, steps) in &plan.per_host {
            match steps {
                Ok(steps) => {
                    if package_dir.is_none() && host_commands(host).local_package && wants("plugin")
                    {
                        runner.skip_package(host);
                    }
                    for step in steps.iter().filter(|s| keep(s)) {
                        lines.push(format!("[{host}] {}", step.what));
                        plan_json.push(step_json(Some(host), step));
                    }
                }
                Err(refusal) => lines.push(format!("[{host}] 멈춤: {}", refusal.reason)),
            }
        }
        for step in &skills {
            lines.push(format!("[skills] {}", step.what));
            plan_json.push(step_json(None, step));
        }
        if !skills.is_empty() && !have_skill_cli {
            ctx.note(&msg::skill_cli_missing(skill_cli));
        }
        // 사용자 홈에 쓰는 나머지 자리도 계획에 낸다(있던 스킬의 백업과 설치 기록)
        if network {
            let home = fullops_home()?;
            if !skills.is_empty() && have_skill_cli {
                lines.push(format!(
                    "[skills] 있던 스킬 폴더의 백업 → {}",
                    home.join("skill-backups").display()
                ));
            }
            lines.push(format!(
                "[기록] 쓰기: {}",
                home.join("deps-state.json").display()
            ));
        }
        ctx.print(
            &format!("계획(실행하지 않는다):\n{}", lines.join("\n")),
            json!({ "dry_run": true, "plan": plan_json }),
        );
        return Ok(EXIT_OK);
    }

    // 3. 호스트마다 plugin 단계, 이어서 호스트마다 deps 단계의 플러그인
    for stage in [InstallStage::Plugin, InstallStage::Deps] {
        if !wants(stage_name(stage)) {
            continue;
        }
        for (&host, steps) in &plan.per_host {
            match steps {
                Ok(steps) => {
                    if stage == InstallStage::Plugin
                        && package_dir.is_none()
                        && host_commands(host).local_package
                    {
                        runner.skip_package(host);
                    }
                    for step in steps.iter().filter(|s| s.stage == stage) {
                        runner.host_step(host, step);
                    }
                }
                // 출처 충돌로 멈춘 호스트는 명령을 하나도 부르지 않고 실패로 적는다
                Err(refusal) if stage == InstallStage::Plugin || !wants("plugin") => {
                    ctx.note(&format!("[{host}] {}", refusal.reason));
                    runner.fail(host, &refusal.reason, &refusal.escape);
                }
                Err(_) => {}
            }
        }
    }

    // 4. 스킬 묶음마다 스킬 설치 도구 한 번. 호스트별 명령의 실패와 무관하게 계획대로 부른다
    if !skills.is_empty() && !have_skill_cli {
        ctx.note(&msg::skill_cli_missing(skill_cli));
        for step in &skills {
            for &host in &step.hosts {
                runner.run_mut(host).skipped.push(step.what.clone());
            }
        }
    } else {
        let previous = fullops_store::read_deps_state()
            .yes()
            .filter(|s| s.manifest_sha256 == manifest_sha);
        let fresh = previous.is_some();
        let done = recently_done(previous.as_ref(), fullops_store::now());
        for step in &skills {
            if skills_present(step, fresh) || star_bundle_done(step, &done) {
                ctx.note(&format!("[skills] 이미 있어 건너뜀: {}", step.what));
                continue;
            }
            ctx.note(&format!("[skills] {}", step.what));
            // 백업하지 못한 스킬은 덮어쓰지 않는다(사용자가 고친 스킬을 잃지 않게 한다)
            let detail = match backup_skills(step).map(|()| hosts::run_step(step, SKILL_TIMEOUT)) {
                Ok(out) if out.ok() => continue,
                Ok(out) => tail3(&out.stderr_text()),
                Err(e) => format!("있던 스킬을 백업하지 못해 설치하지 않았다: {e}"),
            };
            for &host in &step.hosts {
                let run = runner.run_mut(host);
                run.failed.push(step.what.clone());
                if !detail.is_empty() {
                    run.detail.push(format!("{}\n{detail}", step.what));
                }
            }
        }
    }

    // 5. 설치 기록과 결과
    let both = wants("plugin") && wants("deps");
    let mut hosts_json = serde_json::Map::new();
    let mut any_failed = false;
    if network {
        let mut state = fullops_store::read_deps_state()
            .yes()
            .ok_or_else(|| CliError::Internal("설치 기록을 읽지 못했습니다".into()))?;
        if state.manifest_sha256 != manifest_sha {
            // 목록이 바뀌었으면 이번에 설치하지 않은 호스트의 기록은 낡은 것이다
            state.hosts.values_mut().for_each(|h| h.complete = false);
            state.manifest_sha256 = manifest_sha;
        }
        for (&host, run) in &runner.runs {
            let was_complete = state.hosts.get(&host).is_some_and(|h| h.complete);
            let complete =
                run.failed.is_empty() && run.skipped.is_empty() && (both || was_complete);
            state.hosts.insert(
                host,
                HostInstall {
                    at: fullops_store::now(),
                    self_version: version.clone(),
                    complete,
                    failed: run.failed.clone(),
                },
            );
            let summary = if !run.failed.is_empty() {
                any_failed = true;
                format!("실패\n  {}", run.detail.join("\n").replace('\n', "\n  "))
            } else if !run.skipped.is_empty() {
                format!("일부 건너뜀({})", run.skipped.join(", "))
            } else {
                "성공".to_string()
            };
            lines.push(format!("{host}: {summary}"));
            hosts_json.insert(
                host.to_string(),
                json!({"complete": complete, "failed": run.failed, "skipped": run.skipped}),
            );
            if run.self_installed
                && let Some(notice) = msg::after_install(host)
            {
                runner.notices.insert(notice);
            }
        }
        fullops_store::write_deps_state(&state)?;
    }
    for notice in &runner.notices {
        ctx.note(notice);
    }
    if any_failed {
        ctx.note(&lines.join("\n"));
        return Err(CliError::External(
            "설치 명령 일부가 실패했습니다. 원인을 고친 뒤 `fullops install`을 다시 실행합니다(다시 실행해도 안전합니다).".into(),
        ));
    }
    ctx.print(
        &lines.join("\n"),
        json!({ "runtime": runtime_json, "hosts": hosts_json, "offline": offline }),
    );
    Ok(EXIT_OK)
}

/// `install --check`의 결과. `doctor`의 의존 항목이 같은 확인을 쓴다.
pub(super) struct Check {
    /// `<호스트>: plugin <id>`·`<호스트>: skill <이름>`·`<호스트>: 설치 기록이 낡았다`·`grok: hook 등록`. 줄마다 고칠 명령이 붙는다.
    pub missing: Vec<String>,
    /// 플러그인 목록을 읽지 못한 호스트. 빠졌는지 모르는 것이라 `missing`과 나눈다. 폐쇄망에서는 부르지 않으므로 비어 있다.
    pub unread: Vec<String>,
    /// 선택형 항목. 안내만 한다.
    pub optional: Vec<String>,
    /// 목록에서 본 Python판 플러그인(`<호스트>: <id>`). `doctor`의 잔재 행이 쓴다.
    pub python: Vec<String>,
}

/// 아무것도 설치하지 않고 빠진 것을 찾는다(설계 10.3절 `--check`). 호스트 CLI에는 목록 조회만 부른다.
pub(super) fn check(deps: &Deps, manifest_sha: &str, hosts: &[HostId]) -> Check {
    let (mut missing, mut unread, mut python) = (Vec::new(), Vec::new(), Vec::new());
    let state = fullops_store::read_deps_state().yes();
    for &host in hosts {
        // 폐쇄망에서는 호스트 CLI를 부르지 않는다(호스트 CLI가 실행될 때 네트워크를 쓸 수 있다)
        let installed = if offline() {
            None
        } else {
            let list = hosts::host_plugins(host).yes();
            if list.is_none() {
                let cmds = host_commands(host);
                unread.push(format!(
                    "{host}: 플러그인 목록을 읽지 못해 플러그인이 빠졌는지 모른다. `{} {}`이 답하는지 본다",
                    cmds.program,
                    cmds.plugin_list.join(" ")
                ));
            }
            list
        };
        python.extend(
            installed
                .iter()
                .flatten()
                .filter(|(id, _)| id.split('@').next() == Some("fullops-squad"))
                .map(|(id, _)| format!("{host}: {id}")),
        );
        // 목록을 읽지 못했으면 모른다(빠졌다고 하지 않는다). 꺼진 플러그인은 없는 것으로 본다
        let has = |id: &str| {
            installed.as_ref().is_none_or(|list| {
                let name = id.split('@').next().unwrap_or(id);
                list.iter().filter(|(_, on)| *on).any(|(have, _)| {
                    have == id || (host_commands(host).local_package && have == name)
                })
            })
        };
        let fix = format!(". `fullops install --hosts {host}`");
        let own = format!("{}@{}", deps.own.plugin, deps.own.marketplace);
        if deps.own.hosts.contains(&host) && !has(&own) {
            missing.push(format!("{host}: plugin {own}{fix}"));
        }
        for plugin in deps.plugins.iter().filter(|p| p.hosts.contains(&host)) {
            if !has(&plugin.id) {
                missing.push(format!("{host}: plugin {}{fix}", plugin.id));
            }
        }
        let roots = hosts::skill_roots(host);
        for bundle in &deps.skills {
            if !bundle
                .hosts
                .as_deref()
                .unwrap_or(&ALL_HOSTS)
                .contains(&host)
            {
                continue;
            }
            // 이름이 `*`인 묶음은 개별 이름을 알 수 없어 설치 기록으로만 확인한다
            for name in bundle.names.iter().filter(|n| *n != "*") {
                if !roots
                    .iter()
                    .any(|r| r.join(name).join("SKILL.md").is_file())
                {
                    missing.push(format!("{host}: skill {name}{fix}"));
                }
            }
        }
        let fresh = state.as_ref().is_some_and(|s| {
            s.manifest_sha256 == manifest_sha && s.hosts.get(&host).is_some_and(|h| h.complete)
        });
        if !fresh {
            missing.push(format!("{host}: 설치 기록이 낡았다{fix}"));
        }
        if host == HostId::Grok && !grok_hook_ok() {
            missing.push(format!("grok: hook 등록{fix}"));
        }
    }
    let optional = deps
        .optional
        .iter()
        .map(|o| {
            format!(
                "선택(설치하지 않음): {} {} — {} ({})",
                o.kind, o.name, o.note, o.source
            )
        })
        .collect();
    Check {
        missing,
        unread,
        optional,
        python,
    }
}

/// grok의 hook 등록 파일이 가리키는 실행본. 파일이 없거나 읽지 못하면 `None`.
pub(super) fn grok_hook_command() -> Option<PathBuf> {
    let file: Value = fullops_store::read_json(&grok_hook_file()?)
        .yes()
        .flatten()?;
    let command = file["hooks"]
        .as_object()?
        .values()
        .find_map(|entries| entries[0]["hooks"][0]["command"].as_str())?;
    Some(PathBuf::from(command))
}

fn grok_hook_ok() -> bool {
    grok_hook_command().is_some_and(|bin| bin.is_file())
}

fn run_check(ctx: &Ctx, args: &Args) -> Result<u8, CliError> {
    let root = cli::plugin_root();
    let (deps, manifest_sha) = load_deps(root.as_deref())?;
    let hosts = targets(ctx, args.hosts.as_deref());
    let found = check(&deps, &manifest_sha, &hosts);
    let mut lines = found.missing.clone();
    lines.extend(found.unread.iter().cloned());
    lines.extend(found.optional.iter().cloned());
    if found.missing.is_empty() {
        let head = match found.unread.is_empty() {
            true => "빠진 것이 없다.",
            false => "확인한 것 가운데 빠진 것이 없다.",
        };
        lines.insert(0, head.to_string());
    }
    ctx.print(
        &lines.join("\n"),
        json!({ "ok": found.missing.is_empty(), "missing": found.missing, "unread": found.unread, "optional": found.optional }),
    );
    Ok(if found.missing.is_empty() {
        EXIT_OK
    } else {
        EXIT_REFUSED
    })
}

/// fullops가 직접 쓴 hook 등록 파일만 지운다. 호스트 CLI의 `plugin uninstall`은 부르지 않는다.
fn remove_hooks(ctx: &Ctx) -> Result<u8, CliError> {
    let file =
        grok_hook_file().ok_or_else(|| CliError::Internal("사용자 홈을 찾지 못했습니다".into()))?;
    let removed = match std::fs::remove_file(&file) {
        Ok(()) => vec![path_text(&file)],
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let human = match removed.first() {
        Some(path) => format!("지웠다: {path}"),
        None => format!("지울 hook 등록 파일이 없다: {}", file.display()),
    };
    ctx.print(&human, json!({ "removed": removed }));
    Ok(EXIT_OK)
}

pub fn run(ctx: &Ctx, parser: lexopt::Parser) -> Result<u8, CliError> {
    let args = parse_args(parser)?;
    // 지우거나 되돌리는 인자는 --dry-run·--check를 보지 않으므로 함께 주면 거절한다
    if (args.remove_hooks || args.prune || args.rollback || args.restore_skills || args.retire.on)
        && (args.dry_run || args.check)
    {
        return Err(CliError::Usage(
            "--prune·--rollback·--remove-hooks·--restore-skills·--retire-python은 --dry-run·--check와 함께 쓰지 않습니다(--restore-skills·--retire-python은 --apply가 없으면 계획만 냅니다).".into(),
        ));
    }
    let retire_only =
        args.retire.restore.is_some() || !args.retire.repos.is_empty() || args.retire.remove_meter;
    if (retire_only && !args.retire.on) || (args.apply && !args.retire.on && !args.restore_skills) {
        return Err(CliError::Usage(
            "--apply는 --restore-skills·--retire-python과, --repos·--restore·--remove-meter는 --retire-python과 함께 씁니다.".into(),
        ));
    }
    if args.retire.on {
        super::retire::run(ctx, &args.retire, args.apply)
    } else if args.restore_skills {
        restore_skills(ctx, args.apply)
    } else if args.remove_hooks {
        remove_hooks(ctx)
    } else if args.prune {
        prune(ctx)
    } else if args.rollback {
        rollback(ctx)
    } else if args.check {
        run_check(ctx, &args)
    } else {
        install(ctx, &args)
    }
}

#[cfg(test)]
mod tests {
    use super::binary_name;

    #[test]
    fn trimming_keeps_the_newest_old_binaries() {
        let dir = std::env::temp_dir().join(format!("fullops-trim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for at in [30, 10, 20, 40] {
            std::fs::write(dir.join(super::old_bin_name(at)), b"1234").unwrap();
        }
        std::fs::write(dir.join("fullops.exe"), b"x").unwrap();
        assert_eq!(super::trim_old_bins(&dir, 2), (2, 8));
        let left: Vec<i64> = super::old_bins(&dir)
            .into_iter()
            .map(|(at, _)| at)
            .collect();
        assert_eq!(left, vec![30, 40]);
        assert!(dir.join("fullops.exe").is_file());
        assert_eq!(super::trim_old_bins(&dir, 2), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skill_bundles_are_skipped_only_when_known_and_fresh() {
        use fullops_core::deps::{InstallStage, Step, StepKind};
        let step = |names: &[&str]| {
            let mut argv: Vec<String> = ["npx", "--yes", "skills@latest", "add", "o/r", "--skill"]
                .map(String::from)
                .to_vec();
            argv.extend(names.iter().map(|n| n.to_string()));
            argv.extend(["--global", "--agent", "claude-code", "--yes"].map(String::from));
            Step {
                stage: InstallStage::Deps,
                kind: StepKind::SkillInstall,
                what: argv.join(" "),
                argv,
                hosts: vec![fullops_core::model::HostId::Claude],
            }
        };
        // 의존 목록이 바뀌었으면(지문이 다르면) 늘 다시 부른다
        assert!(!super::skills_present(
            &step(&["fullops-nonexistent-skill"]),
            false
        ));
        // 이름을 모르는 묶음(`*`)과 깔리지 않은 스킬은 다시 부른다
        assert!(!super::skills_present(&step(&["*"]), true));
        assert!(!super::skills_present(
            &step(&["fullops-nonexistent-skill"]),
            true
        ));
    }

    #[test]
    fn a_star_bundle_is_skipped_once_its_hosts_finished_installing() {
        use fullops_core::deps::{InstallStage, Step, StepKind};
        use fullops_core::model::HostId;
        let step = |names: &[&str]| Step {
            stage: InstallStage::Deps,
            kind: StepKind::SkillInstall,
            what: String::new(),
            argv: ["npx", "skills@latest", "add", "o/r", "--skill"]
                .iter()
                .chain(names)
                .chain(&["--global"])
                .map(|s| s.to_string())
                .collect(),
            hosts: vec![HostId::Codex, HostId::Grok],
        };
        assert!(super::star_bundle_done(
            &step(&["*"]),
            &[HostId::Codex, HostId::Grok, HostId::Agy]
        ));
        // 한 호스트라도 지난 설치가 끝나지 않았거나 지문이 달라 기록이 없으면 다시 부른다
        assert!(!super::star_bundle_done(&step(&["*"]), &[HostId::Codex]));
        assert!(!super::star_bundle_done(&step(&["*"]), &[]));
        // 이름이 있는 묶음은 이 판정을 쓰지 않는다(스킬 폴더로 본다)
        assert!(!super::star_bundle_done(
            &step(&["a"]),
            &[HostId::Codex, HostId::Grok]
        ));
    }

    #[test]
    fn a_star_bundle_is_fetched_again_after_a_week() {
        use fullops_core::model::HostId;
        let install = |at: i64, complete: bool| fullops_store::HostInstall {
            at,
            self_version: "2.9.15".into(),
            complete,
            failed: vec![],
        };
        let now = 1_000_000_000;
        let day = 24 * 3600;
        let state = fullops_store::DepsState {
            v: 1,
            manifest_sha256: "x".into(),
            hosts: [
                (HostId::Codex, install(now - 6 * day, true)),
                (HostId::Grok, install(now - 8 * day, true)),
                (HostId::Agy, install(now, false)),
            ]
            .into(),
        };
        assert_eq!(super::recently_done(Some(&state), now), vec![HostId::Codex]);
        assert!(super::recently_done(None, now).is_empty());
    }

    #[test]
    fn a_binary_that_does_not_answer_in_time_does_not_start() {
        let git = fullops_ext::proc::find_program("git").expect("git");
        let mut ok = std::process::Command::new(&git);
        ok.arg("--version");
        assert!(super::starts(&mut ok, std::time::Duration::from_secs(20)));
        // 표준 입력을 닫지 않으므로 끝나지 않는다
        let mut stuck = std::process::Command::new(&git);
        stuck.args(["hash-object", "--stdin"]);
        assert!(!super::starts(
            &mut stuck,
            std::time::Duration::from_millis(500)
        ));
        let mut missing = std::process::Command::new("fullops-no-such-program");
        assert!(!super::starts(
            &mut missing,
            std::time::Duration::from_secs(1)
        ));
    }

    #[test]
    fn binary_name_covers_linux_arm64() {
        assert_eq!(binary_name("linux", "aarch64"), Some("fullops-linux-arm64"));
        assert_eq!(binary_name("linux", "x86_64"), Some("fullops-linux-x64"));
        assert_eq!(
            binary_name("macos", "aarch64"),
            Some("fullops-darwin-arm64")
        );
        assert_eq!(binary_name("windows", "aarch64"), Some("fullops.exe"));
        assert_eq!(binary_name("linux", "riscv64"), None);
    }
}
