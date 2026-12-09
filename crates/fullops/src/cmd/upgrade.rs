//! `fullops upgrade [--verify]`: `applied_version` 이후의 릴리스 노트와 필수 적용 검사(설계 10.6절).
//! `--verify`가 없으면 레포를 고치지 않는다. 검사가 전부 통과한 `--verify`만 `applied_version`을 올린다. 낮추지 않는다.

use super::init;
use crate::assets;
use crate::cli::{CliError, Ctx, EXIT_OK, EXIT_REFUSED};
use fullops_core::config::version_triple as triple;
use fullops_core::layout;
use serde_json::json;
use std::path::Path;

/// 릴리스가 요구하는 레포 적용 하나. `since`보다 낮은 `applied_version`의 레포에서 검사한다.
struct RequiredApply {
    since: &'static str,
    id: &'static str,
    check: fn(&Path) -> bool,
    hint: &'static str,
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
}

const REQUIRED: &[RequiredApply] = &[
    RequiredApply {
        since: "2.0.0",
        id: "managed-block",
        check: |root| {
            let text = read(root, "AGENTS.md");
            matches!(
                init::block_span(&text, assets::BLOCK_START, assets::BLOCK_END),
                Ok(Some(_))
            )
        },
        hint: "`AGENTS.md`·`CLAUDE.md`·`GEMINI.md`에 관리 블록이 없거나 시작·끝 표식이 한 쌍이 아니다. 표식이 깨졌으면 한 쌍으로 고친 뒤 `fullops init`을 다시 실행한다.",
    },
    RequiredApply {
        since: "2.0.0",
        id: "delegation-rule",
        check: |root| {
            let text = read(root, &layout::guide("rules/delegation.md"));
            !text.is_empty() && !assets::is_stock_1_24("rules/delegation.md", &text)
        },
        hint: "`.fullops/guide/rules/delegation.md`가 없거나 1.24.0의 글이다. 병렬 방침에 맞게 고친다(없으면 `fullops init`이 새 템플릿을 둔다).",
    },
    RequiredApply {
        since: "2.2.0",
        id: "models",
        check: |root| !super::models::has_section(&read(root, &layout::guide("orca-agents.md"))),
        hint: "모델 후보가 아직 `.fullops/guide/orca-agents.md`에 있다. lead 체크아웃에서 `fullops migrate --models --dry-run`으로 본 뒤 `fullops migrate --models`로 `fullops.toml`의 `[models]`에 옮긴다.",
    },
    RequiredApply {
        since: "2.2.2",
        id: "question-card",
        check: |root| read(root, "AGENTS.md").contains("질문 카드"),
        hint: "`AGENTS.md`·`CLAUDE.md`·`GEMINI.md`의 관리 블록에 질문 카드 규칙이 없다. `fullops init`을 다시 실행해 블록을 새 글로 바꾸고 커밋한다.",
    },
];

pub fn run(ctx: &Ctx, mut parser: lexopt::Parser) -> Result<u8, CliError> {
    use lexopt::prelude::*;
    let mut verify = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Long("verify") => verify = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let repo = ctx.repo()?;
    let path = repo.config_path();
    let text = std::fs::read_to_string(&path)?;
    // 정책 오류인 레포에서도 돌아야 하므로 버전은 글에서 직접 읽는다
    let applied = toml::from_str::<toml::Table>(&text)
        .ok()
        .and_then(|t| t.get("applied_version")?.as_str().map(str::to_string))
        .unwrap_or_else(|| "0.0.0".into());
    let current = env!("CARGO_PKG_VERSION");
    let mut lines = vec![format!("레포 적용 버전 {applied}, 설치 버전 {current}")];

    let notes: Vec<&(&str, &str)> = assets::RELEASES
        .iter()
        .filter(|(version, _)| triple(version) > triple(&applied))
        .collect();
    for (version, body) in &notes {
        lines.push(format!("\n--- 릴리스 {version} ---\n{}", body.trim_end()));
    }
    let failed: Vec<&RequiredApply> = REQUIRED
        .iter()
        .filter(|r| triple(r.since) > triple(&applied) && !(r.check)(&repo.root))
        .collect();
    if failed.is_empty() {
        lines.push("\n필수 적용: 남은 것이 없다.".into());
    } else {
        lines.push("\n필수 적용(모두 적용한다):".into());
        lines.extend(failed.iter().map(|r| format!("- [{}] {}", r.id, r.hint)));
    }

    let mut raised = false;
    if verify && failed.is_empty() && triple(current) > triple(&applied) {
        let next = init::set_top_key(&text, "applied_version", current);
        fullops_store::write_atomic(&path, next.as_bytes())?;
        lines.push(format!(
            "applied_version을 {current}로 올렸다. 변경을 커밋한다."
        ));
        raised = true;
    }
    let ok = failed.is_empty();
    ctx.print(
        &lines.join("\n"),
        json!({
            "ok": ok || !verify,
            "applied_version": if raised { current } else { applied.as_str() },
            "installed_version": current,
            "releases": notes.iter().map(|(v, _)| *v).collect::<Vec<_>>(),
            "required": failed.iter().map(|r| json!({"id": r.id, "hint": r.hint})).collect::<Vec<_>>(),
            "raised": raised,
        }),
    );
    if verify && !ok {
        crate::usage::set_reason("verify".into());
        return Ok(EXIT_REFUSED);
    }
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_required_apply_matches_table() {
        let last = REQUIRED.iter().map(|r| r.since).max_by_key(|v| triple(v));
        assert_eq!(last, Some(fullops_core::config::LAST_REQUIRED_APPLY));
    }
}
