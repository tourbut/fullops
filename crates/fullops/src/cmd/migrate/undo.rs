//! 전환의 되돌리기: 전환 기록 읽기, 파일 되돌리기, `--rollback`. `cmd/migrate.rs`에서 옮겼다.

use super::*;

const TOML_ROLLED_BACK: &str = ".fullops-squad/fullops.toml.rolled-back";
const ROLLBACK_RECORD: &str = "migrate.json";

pub(super) fn record_path(common: &Path) -> PathBuf {
    common.join("fullops/py-backup").join(ROLLBACK_RECORD)
}

pub(super) fn read_record(common: &Path) -> Value {
    fullops_store::read_json(&record_path(common))
        .yes()
        .flatten()
        .unwrap_or(Value::Null)
}

pub(super) fn sha_of(text: &Option<String>) -> Option<String> {
    text.as_ref().map(|t| sha256_hex(t.as_bytes()))
}

/// 끝나지 않은 전환이나 되돌리기가 이 체크아웃에 남아 있는가: Python판 표식이 그대로인데 전환이 쓴 글이 있다.
pub(super) fn interrupted(root: &Path, common: &Path) -> bool {
    let record = read_record(common);
    let written = |change: &Value| {
        let now = change["path"]
            .as_str()
            .and_then(|rel| read_opt(&root.join(rel)).ok().flatten());
        now.is_some() && sha_of(&now).as_deref() == change["after_sha"].as_str()
    };
    root.join(PY_MARKER).exists()
        && record["changes"]
            .as_array()
            .is_some_and(|c| c.iter().any(written))
}

/// 전환 뒤 사람이 고친 글에서 전환이 넣은 것만 뺀다(엔트리 문서의 블록, `.gitignore`의 줄). 그 밖의 파일은 `None`이다.
fn patch_back(rel: &str, text: &str, before: &str) -> Option<String> {
    if assets::ENTRY_DOCS.contains(&rel) {
        let new = init::block_span(text, assets::BLOCK_START, assets::BLOCK_END).ok()??;
        let old = init::block_span(before, PY_BLOCK.0, PY_BLOCK.1)
            .ok()
            .flatten()
            .map_or("", |span| &before[span]);
        return Some(format!("{}{old}{}", &text[..new.start], &text[new.end..]));
    }
    if rel == IGNORE_REL {
        let added = |line: &str| {
            assets::GITIGNORE_LINES.contains(&line.trim())
                && !before.lines().any(|b| b.trim() == line.trim())
        };
        let kept = text.lines().filter(|l| !added(l));
        return Some(kept.map(|l| format!("{l}\n")).collect());
    }
    None
}

/// 되돌리기 기록대로 7 → 6 → 2 순으로 되돌린다. 전환 실패, 끝나지 않은 전환, `--rollback`이 함께 쓴다.
/// 전환이 쓴 그대로인 파일은 전환 전 글로 되돌린다. 그 뒤 사람이 고친 파일은 전환이 넣은 것만 빼거나, 뺄 수 없으면 두고 돌려준다.
/// `keep_config`면 `fullops.toml`을 지우지 않고 이름을 바꿔 남긴다(13.3절).
pub(super) fn undo(root: &Path, common: &Path, keep_config: bool) -> Result<Vec<String>, CliError> {
    let record = read_record(common);
    if root.join(PY_MARKER_MOVED).exists() && !root.join(PY_MARKER).exists() {
        GitCli::cli(root.to_path_buf()).mv(PY_MARKER_MOVED, PY_MARKER)?;
    }
    // 새 표식은 이름을 바꿔 남겨 둔다(두 판의 hook이 함께 돌지 않게 한다)
    if keep_config && root.join(TOML_MARKER).exists() {
        std::fs::rename(root.join(TOML_MARKER), root.join(TOML_ROLLED_BACK))?;
    }
    let mut kept = Vec::new();
    for change in record["changes"].as_array().into_iter().flatten().rev() {
        let Some(rel) = change["path"].as_str() else {
            continue;
        };
        let path = root.join(rel);
        let before = change["before"].as_str();
        let now = read_opt(&path)?;
        if now.as_deref() == before {
            continue;
        }
        let restored = if sha_of(&now).as_deref() == change["after_sha"].as_str() {
            before.map(str::to_string)
        } else if let Some(patched) = now
            .as_deref()
            .and_then(|text| patch_back(rel, text, before.unwrap_or("")))
        {
            Some(patched).filter(|text| !text.trim().is_empty())
        } else {
            kept.push(rel.to_string());
            continue;
        };
        match restored {
            Some(text) => fullops_store::write_atomic(&path, text.as_bytes())?,
            None if now.is_some() => std::fs::remove_file(&path)?,
            None => {}
        }
    }
    // 되돌리지 않은 파일이 있으면 전환 전 글이 든 기록을 남긴다
    if kept.is_empty() && record_path(common).exists() {
        std::fs::remove_file(record_path(common))?;
    }
    Ok(kept)
}

pub(super) fn kept_note(kept: &[String], common: &Path) -> Option<String> {
    (!kept.is_empty()).then(|| {
        format!(
            "전환 뒤 사람이 고친 파일은 되돌리지 않았다: {}. 전환 전 글은 `{}`의 `changes[].before`에 있다.",
            kept.join(", "),
            record_path(common).display()
        )
    })
}

/// 7 → 6 순으로 되돌린다(설계 13.3절). `state.json`은 남겨 둔다.
pub(super) fn rollback(ctx: &Ctx) -> Result<u8, CliError> {
    let root = init::git_root(&ctx.start)?;
    let squad = root.join(".fullops-squad");
    let (git_dir, common) = init::git_dirs(&root)
        .ok_or_else(|| CliError::Internal("Git 디렉터리를 찾지 못했습니다".into()))?;
    // 되돌리기는 옛 자리에서만 한다: 기록의 경로가 `.fullops-squad/` 기준이다(13.3절)
    if root.join(layout::config_toml()).exists() {
        return Err(refuse(
            &["`.fullops/` 자리로 옮긴 레포다. 되돌리기는 옛 자리에서만 한다".into()],
            &format!(
                "자리 옮김 커밋(`{}`)을 `git revert`하고 `.fullops/`에 남은 `.env*`·`local/`을 `.fullops-squad/`로 옮긴 뒤 `fullops migrate --rollback`",
                relocate::COMMIT
            ),
        ));
    }
    if !root.join(PY_MARKER_MOVED).exists() {
        // 중간에 멈춘 전환이나 되돌리기는 여기서 끝까지 되돌린다
        if interrupted(&root, &common) {
            let kept = undo(&root, &common, false)?;
            let mut lines = vec![
                "끝나지 않은 전환을 되돌렸다. Python판 표식이 그대로이고 새 표식은 없다."
                    .to_string(),
            ];
            lines.extend(kept_note(&kept, &common));
            ctx.print(&lines.join("\n"), json!({ "kept": kept }));
            return Ok(EXIT_OK);
        }
        return Err(refuse(
            &[format!("되돌릴 전환이 없다(`{PY_MARKER_MOVED}`이 없다)")],
            "전환한 레포의 루트에서 실행한다",
        ));
    }
    // 옛 자리의 레포는 `discover`가 찾지 않는다. 자리만 지어 `state.json`을 읽는다
    let repo = fullops_store::Repo {
        root: root.clone(),
        git_dir,
        common_dir: common.clone(),
    };
    let state = fullops_store::read_state(&repo).yes().unwrap_or_default();
    let mut stops = Vec::new();
    for entry in std::fs::read_dir(squad.join("handovers"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let busy = std::fs::read_to_string(entry.path()).is_ok_and(|t| !t.trim().is_empty());
        if name.starts_with("to_") && name.ends_with(".md") && busy {
            stops.push(format!("역할 인박스가 비어 있지 않다: handovers/{name}"));
        }
    }
    let waiting = state.pending().count();
    if waiting > 0 {
        stops.push(format!(
            "통합 대기가 {waiting}건 있다. `fullops merge`나 `fullops hold`로 정리한다"
        ));
    }
    if !stops.is_empty() {
        return Err(refuse(
            &stops,
            "남은 것을 정리한 뒤 `fullops migrate --rollback`",
        ));
    }

    let recorded = read_record(&common)["changes"].is_array();
    let kept = undo(&root, &common, true)?;

    // 전환 뒤 생긴 열린 결정과 보류는 사람이 Python판으로 옮긴다
    let mut lines = vec![format!(
        "되돌렸다: `{PY_MARKER}`을 복원하고 `{TOML_MARKER}`을 `{TOML_ROLLED_BACK}`으로 옮겼다. state.json은 남겨 뒀다."
    )];
    if !recorded {
        lines.push(
            "되돌리기 기록(migrate.json)이 이 PC에 없어 표식만 되돌렸다. 엔트리 문서와 템플릿은 전환 커밋을 `git revert`로 되돌린다."
                .into(),
        );
    }
    lines.extend(kept_note(&kept, &common));
    let open: Vec<String> = state
        .decisions
        .iter()
        .filter(|d| d.closed_at.is_none())
        .map(|d| format!("{}: {}", d.id, d.question))
        .collect();
    let held: Vec<String> = state
        .completions
        .iter()
        .filter_map(|c| {
            let hold = c.hold.as_ref()?;
            let key = c.key.as_ref().map_or("?".to_string(), ToString::to_string);
            Some(format!(
                "{key}: {} (담당 {}, 재개 {})",
                hold.reason, hold.owner, hold.resume
            ))
        })
        .collect();
    if !open.is_empty() {
        lines.push(format!(
            "열린 결정(Python판의 `decision.py add`로 옮긴다):\n  {}",
            open.join("\n  ")
        ));
    }
    if !held.is_empty() {
        lines.push(format!(
            "보류(Python판의 `integration.py hold`로 옮긴다):\n  {}",
            held.join("\n  ")
        ));
    }
    lines.push("커밋하지 않았다. 변경을 확인하고 커밋한다.".into());
    ctx.print(
        &lines.join("\n"),
        json!({ "open_decisions": open, "holds": held, "kept": kept }),
    );
    Ok(EXIT_OK)
}
