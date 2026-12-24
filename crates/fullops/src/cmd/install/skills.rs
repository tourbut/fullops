//! 설치가 덮어쓸 스킬의 백업과 되돌리기. `cmd/install.rs`에서 옮겼다.

use super::*;

pub(super) fn files_under(
    dir: &Path,
    base: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            files_under(&path, base, out)?;
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push((path_text(rel), path));
        }
    }
    Ok(())
}

/// 폴더 내용의 sha256(상대 경로와 파일 바이트를 경로 순으로 이은 것).
pub(super) fn folder_sha256(dir: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    files_under(dir, dir, &mut files)?;
    files.sort();
    let mut all = Vec::new();
    for (rel, path) in files {
        all.extend(rel.as_bytes());
        all.push(0);
        all.extend(std::fs::read(path)?);
        all.push(0);
    }
    Ok(sha256_hex(&all))
}

/// 스킬 명령의 `--skill` 뒤 이름들. `*`도 그대로 돌려준다.
pub(super) fn skill_names(step: &Step) -> Vec<&str> {
    step.argv
        .iter()
        .skip_while(|a| *a != "--skill")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .map(String::as_str)
        .collect()
}

/// 스킬 폴더 `root` 아래에서 이 명령이 덮어쓸 수 있는 폴더들.
pub(super) fn skills_at_risk(root: &Path, names: &[&str]) -> Vec<PathBuf> {
    if !names.contains(&"*") {
        return names.iter().map(|name| root.join(name)).collect();
    }
    // `*` 묶음은 어떤 스킬을 덮어쓸지 알 수 없어 있는 스킬을 모두 남긴다(1.24.0과 같다)
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dir.join("SKILL.md").is_file())
        .collect()
}

/// 스킬 백업 폴더 안에 원래 자리를 적는 파일. 되살릴 때는 복사하지 않는다.
pub(super) const ORIGIN_FILE: &str = ".fullops-origin.json";

pub(super) fn hash12(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

/// 스킬 폴더 하나를 `<backups>/<호스트>/<이름>/<앞 12자>/`에 한 번만 복사하고 원래 자리를 `ORIGIN_FILE`에 더한다.
pub(super) fn backup_skill(backups: &Path, host: &str, dir: &Path) -> io::Result<()> {
    let Some(name) = dir.file_name() else {
        return Ok(());
    };
    let hash = folder_sha256(dir)?;
    let target = backups.join(host).join(name).join(hash12(&hash));
    let origin = path_text(dir);
    if target.exists() {
        let meta = target.join(ORIGIN_FILE);
        // 원래 자리 기록이 없는 옛 백업에는 덧붙이지 않는다(그때의 자리를 모른다)
        let Some(mut record) = fullops_store::read_json::<Value>(&meta).yes().flatten() else {
            return Ok(());
        };
        if let Some(list) = record["origins"].as_array_mut()
            && !list.iter().any(|o| o.as_str() == Some(origin.as_str()))
        {
            list.push(json!(origin));
            fullops_store::write_json(&meta, &record)?;
        }
        return Ok(());
    }
    // 반쯤 복사된 폴더가 온전한 백업으로 보이지 않게 새 폴더에 복사한 뒤 이름을 바꾼다
    let staging = target.with_extension(format!("new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    copy_tree(dir, &staging)
        .and_then(|()| {
            fullops_store::write_json(
                &staging.join(ORIGIN_FILE),
                &json!({"origins": [origin], "at": fullops_store::now()}),
            )
        })
        .and_then(|()| std::fs::rename(&staging, &target))
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&staging);
        })
}

/// 다시 설치하기 전에 있던 스킬 폴더를 `~/.fullops/skill-backups/<호스트>/<이름>/<앞 12자>/`에 한 번만 복사한다.
pub(super) fn backup_skills(step: &Step) -> io::Result<()> {
    let backups = fullops_home()?.join("skill-backups");
    let names = skill_names(step);
    for &host in &step.hosts {
        for root in hosts::skill_roots(host) {
            for dir in skills_at_risk(&root, &names)
                .into_iter()
                .filter(|d| d.is_dir())
            {
                backup_skill(&backups, host.as_str(), &dir)?;
            }
        }
    }
    Ok(())
}

/// `--restore-skills`(설계 10.3절): 원래 자리가 적힌 백업 가운데 가장 먼저 남긴 것을 그 자리로 되돌린다.
/// 기본은 계획만 낸다. `--apply`면 지금 있는 폴더를 먼저 백업한 뒤 바꾼다(되돌림도 되돌릴 수 있다).
pub(super) fn restore_skills(ctx: &Ctx, apply: bool) -> Result<u8, CliError> {
    let backups = fullops_home()?.join("skill-backups");
    let dirs = |dir: &Path| -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        out.sort();
        out
    };
    // 원래 자리 → (백업 시각, 호스트, 백업 폴더). 같은 자리에 여럿이면 가장 먼저 남긴 것
    let mut chosen: BTreeMap<String, (i64, String, PathBuf)> = BTreeMap::new();
    let mut unknown = Vec::new();
    for host_dir in dirs(&backups) {
        let host = host_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for copy in dirs(&host_dir).iter().flat_map(|name| dirs(name)) {
            if copy.to_string_lossy().contains(".new-") {
                continue;
            }
            let record = fullops_store::read_json::<Value>(&copy.join(ORIGIN_FILE))
                .yes()
                .flatten();
            let Some(record) = record.filter(|r| r["origins"].is_array()) else {
                unknown.push(path_text(&copy));
                continue;
            };
            let at = record["at"].as_i64().unwrap_or(0);
            for origin in record["origins"].as_array().into_iter().flatten() {
                let Some(origin) = origin.as_str() else {
                    continue;
                };
                if chosen.get(origin).is_none_or(|(old, _, _)| at < *old) {
                    chosen.insert(origin.to_string(), (at, host.clone(), copy.clone()));
                }
            }
        }
    }
    let mut lines = Vec::new();
    let mut planned = Vec::new();
    for (origin, (_, host, copy)) in &chosen {
        let place = Path::new(origin);
        let same = place.is_dir()
            && folder_sha256(place).is_ok_and(|h| copy.file_name() == Some(hash12(&h).as_ref()));
        if same {
            lines.push(format!("이미 같다: {origin}"));
            continue;
        }
        lines.push(format!("되돌림: {} → {origin}", copy.display()));
        planned.push(json!({"from": path_text(copy), "to": origin}));
        if apply {
            put_back(&backups, host, copy, place).map_err(|e| {
                CliError::Internal(format!("스킬을 되돌리지 못했습니다({origin}): {e}"))
            })?;
        }
    }
    for copy in &unknown {
        lines.push(format!("원래 자리 모름(되돌리지 않는다): {copy}"));
    }
    if !apply && !planned.is_empty() {
        lines.push("계획만 냈다. 실행하려면 `fullops install --restore-skills --apply`".into());
    }
    if lines.is_empty() {
        lines.push(format!("되돌릴 스킬 백업이 없다: {}", backups.display()));
    }
    ctx.print(
        &lines.join("\n"),
        json!({"apply": apply, "restore": planned, "unknown": unknown}),
    );
    Ok(EXIT_OK)
}

/// 백업 하나를 원래 자리에 넣는다. 지금 있는 폴더는 백업한 뒤 비운다(내용은 백업에 남는다).
pub(super) fn put_back(backups: &Path, host: &str, copy: &Path, place: &Path) -> io::Result<()> {
    let staging = backups.join(format!(".restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    copy_tree(copy, &staging)?;
    let _ = std::fs::remove_file(staging.join(ORIGIN_FILE));
    let result = (|| {
        if place.is_dir() {
            backup_skill(backups, host, place)?;
        }
        if std::fs::symlink_metadata(place).is_ok() {
            // 링크면 링크만 지운다(가리키던 폴더는 그대로다)
            std::fs::remove_dir_all(place).or_else(|_| std::fs::remove_file(place))?;
        }
        if let Some(parent) = place.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&staging, place)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}
