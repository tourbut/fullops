//! 고정 위치 실행본의 설치·교체·정리. `cmd/install.rs`에서 옮겼다.

use super::*;

/// 플러그인 루트에서 이 OS·CPU에 맞는 바이너리(설계 10.4절의 배치).
pub fn platform_binary(root: &Path) -> Option<PathBuf> {
    let name = binary_name(std::env::consts::OS, std::env::consts::ARCH)?;
    Some(root.join("bin").join(name)).filter(|p| p.is_file())
}

/// `bin/` 안의 실행본 이름. 규칙은 `npx/fullops.cjs`의 `binaryName`, `plugin/bin/fullops` 런처와 같다.
pub(super) fn binary_name(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("windows", _) => "fullops.exe",
        ("macos", "aarch64") => "fullops-darwin-arm64",
        ("macos", "x86_64") => "fullops-darwin-x64",
        ("linux", "x86_64") => "fullops-linux-x64",
        ("linux", "aarch64") => "fullops-linux-arm64",
        _ => return None,
    })
}

/// 옛 실행본의 이름 `fullops.old-<시각>[.exe]`.
pub(super) fn old_bin_name(at: i64) -> String {
    format!("fullops.old-{at}{}", std::env::consts::EXE_SUFFIX)
}

/// 옛 실행본을 옮겨 둘 빈 자리. 같은 초에 두 번 바꿔도 실행 중일 수 있는 옛 파일을 덮지 않게 시각을 올려 찾는다.
pub(super) fn old_bin_path(bin_dir: &Path) -> PathBuf {
    let now = fullops_store::now();
    (now..now + 60)
        .map(|at| bin_dir.join(old_bin_name(at)))
        .find(|path| !path.exists())
        .unwrap_or_else(|| bin_dir.join(old_bin_name(now)))
}

pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// 새 파일(또는 폴더)을 제자리로 바꿔 넣는다. 있던 것은 `old`로 옮기고, 실패하면 이름을 되돌린다.
pub(super) fn swap_in(new: &Path, place: &Path, old: &Path) -> io::Result<()> {
    let had = place.exists();
    if had {
        std::fs::rename(place, old)?;
    }
    std::fs::rename(new, place).inspect_err(|_| {
        if had {
            let _ = std::fs::rename(old, place);
        }
    })
}

/// 바꿔 넣은 실행본이 `--version`에 답해야 하는 시간.
pub(super) const START_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `command`가 `limit` 안에 성공으로 끝나는가. 끝나지 않으면 끝내 보되 기다리지 않는다(시작 전에 붙잡힌 프로세스는 끝나지도 않는다).
pub(super) fn starts(command: &mut std::process::Command, limit: std::time::Duration) -> bool {
    use std::process::Stdio;
    let Ok(mut child) = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let end = std::time::Instant::now() + limit;
    while std::time::Instant::now() < end {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(_) => return false,
        }
    }
    let _ = child.kill();
    false
}

pub struct Runtime {
    pub bin: PathBuf,
    pub version: String,
    /// 실행본을 바꿔 넣었다(이미 고정 위치의 실행본으로 실행했으면 거짓).
    pub copied: bool,
    /// 이번에 지운 옛 실행본 (개수, 바이트).
    pub trimmed: (usize, u64),
}

/// 실행본을 바꿀 때 남겨 두는 옛 실행본 수(`--rollback`은 가장 최근 것을 쓴다).
pub(super) const KEEP_OLD_BINS: usize = 2;

/// 가장 최근 `keep`개만 남기고 옛 실행본을 지운다. 실행 중이라 지울 수 없는 것은 건너뛰고 다음 교체 때 다시 시도한다.
pub(super) fn trim_old_bins(bin_dir: &Path, keep: usize) -> (usize, u64) {
    let olds = old_bins(bin_dir);
    let doomed = olds.len().saturating_sub(keep);
    olds.into_iter()
        .take(doomed)
        .filter_map(|(_, path)| {
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            std::fs::remove_file(&path).ok().map(|()| size)
        })
        .fold((0, 0), |(n, bytes), size| (n + 1, bytes + size))
}

/// 통합 패키지(`hosts/`가 있는 플러그인 루트)를 보관할 자리 `~/.fullops/package/<버전>/source`. 디렉터리판이면 `None`.
pub(super) fn kept_source(root: &Path) -> io::Result<Option<PathBuf>> {
    if !root.join("hosts").is_dir() {
        return Ok(None);
    }
    let version = package_version(Some(root));
    Ok(Some(
        fullops_home()?.join("package").join(version).join("source"),
    ))
}

/// 통합 패키지를 보관 자리로 복사한다. npx 캐시처럼 지워질 수 있는 폴더를 `install.json`의 `source`로 남기지 않게 한다.
/// 이미 같은 내용이면 건너뛴다. 디렉터리판은 사람이 둔 폴더에서 그대로 돌므로 복사하지 않고 그 자리를 적는다.
pub(super) fn keep_source(root: &Path) -> io::Result<PathBuf> {
    let Some(target) = kept_source(root)? else {
        return std::path::absolute(root);
    };
    if same_file(root, &target)
        || (target.is_dir() && folder_sha256(&target)? == folder_sha256(root)?)
    {
        return Ok(target);
    }
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("보관할 자리가 없습니다"))?;
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!("source.new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let old = parent.join(format!("source.old-{}", fullops_store::now()));
    copy_tree(root, &staging)
        .and_then(|()| swap_in(&staging, &target, &old))
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&staging);
        })?;
    Ok(target)
}

/// 낮은 버전으로 바꾸려는 실행본 단계의 거절(설계 10.3절). 고정 위치 실행본이 없거나 버전을 읽지 못하면 거절하지 않는다.
pub(super) fn downgrade(root: Option<&Path>) -> io::Result<Option<fullops_core::model::Refusal>> {
    let fixed = fixed_bin()?;
    // 플러그인 루트 없이 고정 위치 실행본으로 돌리면 기록의 버전을 잇는다(바꾸지 않는다)
    if !fixed.exists() || (root.is_none() && same_file(&std::env::current_exe()?, &fixed)) {
        return Ok(None);
    }
    let record: Value = fullops_store::read_json(&fullops_home()?.join("install.json"))
        .yes()
        .flatten()
        .unwrap_or(Value::Null);
    let Some(installed) = record["version"].as_str() else {
        return Ok(None);
    };
    let incoming = package_version(root);
    let lower = matches!(
        (crate::hook::version(&incoming), crate::hook::version(installed)),
        (Some(new), Some(old)) if new < old
    );
    Ok(lower.then(|| fullops_core::model::Refusal {
        rule: "install",
        reason: format!(
            "설치된 실행본({installed})보다 낮은 버전({incoming})으로 바꾸지 않는다."
        ),
        escape: "새 버전의 배포본으로 다시 설치한다. 일부러 낮추려면 `fullops install --allow-downgrade`, 바로 앞 실행본으로 되돌리려면 `fullops install --rollback`".into(),
        exit: EXIT_REFUSED,
    }))
}

/// 실행본 단계(설계 10.3절): 실행본과 `deps.toml`을 고정 위치에 두고 `install.json`을 쓴다.
/// `install --only runtime`과 S-04의 자동 설치가 함께 쓴다. 실행 중인 hook은 이름이 바뀐 옛 파일로 끝까지 돈다.
pub fn runtime_stage(plugin_root: Option<&Path>) -> io::Result<Runtime> {
    let home = fullops_home()?;
    let fixed = fixed_bin()?;
    let source = match plugin_root.and_then(platform_binary) {
        Some(binary) => binary,
        None => std::env::current_exe()?,
    };
    let record_path = home.join("install.json");
    let before: Value = fullops_store::read_json(&record_path)
        .yes()
        .flatten()
        .unwrap_or(Value::Null);
    // 실행본을 바꾸기 전에 보관한다: 보관에 실패하면 실행본과 기록이 어긋나지 않게 아무것도 바꾸지 않는다
    let source_text = match plugin_root {
        Some(root) => json!(path_text(&keep_source(root)?)),
        None => before["source"].clone(),
    };
    let copied = !same_file(&source, &fixed);
    if copied {
        let bin_dir = fixed.parent().unwrap_or(&home);
        std::fs::create_dir_all(bin_dir)?;
        let new = bin_dir.join(format!("fullops.new-{}", std::process::id()));
        std::fs::copy(&source, &new)?;
        let old = old_bin_path(bin_dir);
        swap_in(&new, &fixed, &old).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })?;
        // 바꿔 넣은 실행본이 시작하지 못하면(이 PC의 백신이 새 미서명 실행본을 붙잡는 등) 모든 세션이 그것으로 넘겨져 멈춘다
        let mut probe = std::process::Command::new(&fixed);
        probe.arg("--version");
        if !starts(&mut probe, START_LIMIT) {
            let hung = bin_dir.join(format!("fullops.hang-{}.exe", fullops_store::now()));
            std::fs::rename(&fixed, &hung)?;
            if old.exists() {
                std::fs::rename(&old, &fixed)?;
            }
            return Err(io::Error::other(format!(
                "새 실행본이 {}초 안에 `--version`에 답하지 못해 앞 실행본으로 되돌렸다. 멈춘 파일: {}",
                START_LIMIT.as_secs(),
                hung.display()
            )));
        }
    }
    let trimmed = match copied {
        true => trim_old_bins(fixed.parent().unwrap_or(&home), KEEP_OLD_BINS),
        false => (0, 0),
    };
    if let Some(deps) = plugin_root
        .map(|r| r.join("deps.toml"))
        .filter(|p| p.is_file())
    {
        fullops_store::write_atomic(&home.join("deps.toml"), &std::fs::read(deps)?)?;
    }
    let version = match plugin_root {
        Some(root) => package_version(Some(root)),
        // 플러그인 루트 없이 고정 위치의 실행본으로 실행했으면 기록의 버전을 잇는다
        None if !copied => before["version"]
            .as_str()
            .map_or_else(|| package_version(None), str::to_string),
        None => package_version(None),
    };
    let previous = if copied {
        before["version"].clone()
    } else {
        before["previous"].clone()
    };
    fullops_store::write_json(
        &record_path,
        &json!({
            "version": version,
            "sha256": sha256_hex(&std::fs::read(&fixed)?),
            "source": source_text,
            "at": fullops_store::now(),
            "previous": previous,
        }),
    )?;
    Ok(Runtime {
        bin: fixed,
        version,
        copied,
        trimmed,
    })
}

/// 옛 실행본들 `(시각, 경로)`. 최근 것이 뒤에 온다.
pub(super) fn old_bins(bin_dir: &Path) -> Vec<(i64, PathBuf)> {
    let mut out: Vec<(i64, PathBuf)> = std::fs::read_dir(bin_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let at = name
                .strip_prefix("fullops.old-")?
                .trim_end_matches(std::env::consts::EXE_SUFFIX)
                .parse()
                .ok()?;
            Some((at, entry.path()))
        })
        .collect();
    out.sort();
    out
}

pub(super) fn prune(ctx: &Ctx) -> Result<u8, CliError> {
    let home = fullops_home()?;
    let record: Value = fullops_store::read_json(&home.join("install.json"))
        .yes()
        .flatten()
        .unwrap_or(Value::Null);
    let current = record["version"].as_str();
    // 되돌린(--rollback) 뒤에는 기록의 source가 다른 버전 폴더에 있을 수 있다. 플러그인 루트를 잃지 않게 남긴다
    let source = record["source"].as_str().map(PathBuf::from);
    let mut doomed: Vec<PathBuf> = old_bins(&home.join("bin"))
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    for version in std::fs::read_dir(home.join("package"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let holds_source = source
            .as_ref()
            .is_some_and(|s| s.starts_with(version.path()));
        if Some(version.file_name().to_string_lossy().as_ref()) != current && !holds_source {
            doomed.push(version.path());
            continue;
        }
        for entry in std::fs::read_dir(version.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_string_lossy().contains(".old-") {
                doomed.push(entry.path());
            }
        }
    }
    let mut removed = Vec::new();
    for path in doomed.into_iter().filter(|p| p.exists()) {
        // 잠긴 것(실행 중인 옛 실행본)은 건너뛴다
        let gone = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if gone.is_ok() {
            removed.push(path_text(&path));
        }
    }
    ctx.print(
        &format!("지운 것 {}개\n{}", removed.len(), removed.join("\n")),
        json!({ "removed": removed }),
    );
    Ok(EXIT_OK)
}

pub(super) fn rollback(ctx: &Ctx) -> Result<u8, CliError> {
    let home = fullops_home()?;
    let fixed = fixed_bin()?;
    let bin_dir = home.join("bin");
    let Some((_, old)) = old_bins(&bin_dir).pop() else {
        return Err(CliError::Internal("되돌릴 옛 실행본이 없습니다.".into()));
    };
    // 지금 실행본을 옛 파일 자리로 옮기고 가장 최근 옛 파일을 제자리에 둔다
    swap_in(&old, &fixed, &old_bin_path(&bin_dir))?;
    let record_path = home.join("install.json");
    let mut record: Value = fullops_store::read_json(&record_path)
        .yes()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let (version, previous) = (record["version"].clone(), record["previous"].clone());
    record["version"] = previous;
    record["previous"] = version;
    record["sha256"] = json!(sha256_hex(&std::fs::read(&fixed)?));
    record["at"] = json!(fullops_store::now());
    // 고정: S-04가 플러그인의 새 버전으로 다시 올리지 않게 한다. 실행본 단계가 기록을 새로 쓰면서 풀린다
    record["pinned"] = json!(true);
    fullops_store::write_json(&record_path, &record)?;
    ctx.print(
        &format!(
            "실행본을 되돌렸다: {}\n{}",
            fixed.display(),
            msg::ROLLBACK_PINNED
        ),
        json!({ "bin": path_text(&fixed), "version": record["version"], "pinned": true }),
    );
    Ok(EXIT_OK)
}
