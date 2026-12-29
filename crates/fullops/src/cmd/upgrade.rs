//! `fullops upgrade [--verify | --templates [--apply]]`: `applied_version` 이후의 릴리스 노트와 필수 적용 검사(설계 10.6절).
//! `--verify`가 없으면 레포를 고치지 않는다. 검사가 전부 통과한 `--verify`만 `applied_version`을 올린다. 낮추지 않는다.
//! `--templates`는 새 판이 있는 템플릿 파일과 새 판까지의 diff를 보이고, `--apply`는 이전 판 그대로인 파일만 새 글로 바꾼다(#68).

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

/// 내장 템플릿과 글이 다른 레포 템플릿 파일 `(.fullops/ 기준 경로, 새 글, 이전 판 그대로인가)`.
/// 이전 판 그대로가 아니면 사람이 고친 파일이고, `applied` 뒤에 템플릿이 바뀐 것만 든다. 없는 파일은 `init`이 더한다.
/// `old`는 `assets::TEMPLATE_SHA256` 꼴의 표다.
fn stale_templates(
    root: &Path,
    applied: &str,
    old: &[(&str, &str, &str)],
) -> Vec<(&'static str, &'static str, bool)> {
    assets::REPO_FILES
        .iter()
        .filter_map(|&(rel, new)| {
            let text = std::fs::read_to_string(root.join(layout::at(rel))).ok()?;
            let text = text.replace("\r\n", "\n");
            if text == new {
                return None;
            }
            let sha = fullops_core::model::sha256_hex(text.as_bytes());
            let old = old
                .iter()
                .filter(|(path, _, last)| *path == rel && !last.is_empty());
            let stock = old.clone().any(|(_, s, _)| *s == sha);
            let changed = old
                .clone()
                .any(|(_, _, last)| triple(last) >= triple(applied));
            (stock || changed).then_some((rel, new, stock))
        })
        .collect()
}

fn template_line(rel: &str, stock: bool) -> String {
    let what = if stock {
        "이전 판 그대로다. `fullops upgrade --templates --apply`가 새 글로 바꾼다."
    } else {
        "고친 파일이다. `fullops upgrade --templates`의 diff에서 새 판의 변경을 골라 옮겨 적는다."
    };
    format!("- `{}`: {what}", layout::at(rel))
}

/// 레포 파일에서 새 템플릿까지의 diff. git이 없거나 실패하면 빈 글이다.
fn diff_to_new(root: &Path, rel: &str, new: &str) -> String {
    let argv = [
        "git",
        "diff",
        "--no-index",
        "--no-color",
        "--",
        &layout::at(rel),
        "-",
    ]
    .map(String::from);
    let out = fullops_ext::run(
        &argv,
        root,
        std::time::Duration::from_secs(60),
        &[],
        Some(new.as_bytes()),
    );
    out.stdout_text()
}

fn run_templates(ctx: &Ctx, root: &Path, applied: &str, apply: bool) -> Result<u8, CliError> {
    let stale = stale_templates(root, applied, assets::TEMPLATE_SHA256);
    let mut lines = vec![if stale.is_empty() {
        "템플릿: 새 판이 있는 파일이 없다.".to_string()
    } else {
        "템플릿: 새 판이 있다.".to_string()
    }];
    let mut replaced = Vec::new();
    for &(rel, new, stock) in &stale {
        if stock && apply {
            fullops_store::write_atomic(&root.join(layout::at(rel)), new.as_bytes())?;
            lines.push(format!("- `{}`: 새 글로 바꿨다.", layout::at(rel)));
            replaced.push(rel);
            continue;
        }
        lines.push(template_line(rel, stock));
        if !stock {
            lines.push(diff_to_new(root, rel, new).trim_end().to_string());
        }
    }
    if !replaced.is_empty() {
        lines.push("바꾼 파일을 커밋한다.".into());
    }
    ctx.print(
        &lines.join("\n"),
        json!({
            "ok": true,
            "templates": stale.iter().map(|(rel, _, stock)| json!({"path": layout::at(rel), "stock": stock})).collect::<Vec<_>>(),
            "replaced": replaced.iter().map(layout::at).collect::<Vec<_>>(),
        }),
    );
    Ok(EXIT_OK)
}

pub fn run(ctx: &Ctx, mut parser: lexopt::Parser) -> Result<u8, CliError> {
    use lexopt::prelude::*;
    let (mut verify, mut templates, mut apply) = (false, false, false);
    while let Some(arg) = parser.next()? {
        match arg {
            Long("verify") => verify = true,
            Long("templates") => templates = true,
            Long("apply") => apply = true,
            other => return Err(other.unexpected().into()),
        }
    }
    if (apply && !templates) || (templates && verify) {
        return Err(CliError::Usage(
            "`--apply`는 `--templates`와 함께 쓰고 `--templates`는 `--verify`와 함께 쓰지 않는다."
                .into(),
        ));
    }
    let repo = ctx.repo()?;
    let path = repo.config_path();
    let text = std::fs::read_to_string(&path)?;
    // 정책 오류인 레포에서도 돌아야 하므로 버전은 글에서 직접 읽는다
    let applied = toml::from_str::<toml::Table>(&text)
        .ok()
        .and_then(|t| t.get("applied_version")?.as_str().map(str::to_string))
        .unwrap_or_else(|| "0.0.0".into());
    if templates {
        return run_templates(ctx, &repo.root, &applied, apply);
    }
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
    // 템플릿은 알리기만 한다. 고친 파일은 사람이 옮겨 적어야 해서 검사로 막지 않는다
    let stale = stale_templates(&repo.root, &applied, assets::TEMPLATE_SHA256);
    if !stale.is_empty() {
        lines.push(format!(
            "\n템플릿 {}개에 새 판이 있다(`fullops upgrade --templates`로 diff를 본다):",
            stale.len()
        ));
        lines.extend(
            stale
                .iter()
                .map(|(rel, _, stock)| template_line(rel, *stock)),
        );
    }

    // 켜는 것은 레포가 정한다: 필수 적용이 아니라 알리기만 한다. 설정이 읽히지 않으면 `doctor`가 먼저 알린다
    if let Ok(config) = fullops_store::parse_config(&text)
        && let Some(hint) = crate::approval::hint(
            &repo.root,
            crate::approval::current(&repo, &config).as_ref(),
        )
    {
        lines.push(format!("\n{hint}"));
    }

    let mut raised = false;
    let mut text = text;
    // 증거 규칙(R-15)의 날짜는 처음 적용한 날 한 번만 적는다
    let undated = fullops_store::parse_config(&text).is_ok_and(|c| c.evidence_since.is_none());
    if verify && failed.is_empty() && triple(current) >= triple(&applied) && undated {
        let today = fullops_store::now();
        text = init::set_top_key(&text, "evidence_since", &super::task::date_of(today));
        fullops_store::write_atomic(&path, text.as_bytes())?;
        lines.push(format!(
            "증거 규칙(R-15)을 적용한 날을 적었다. {}부터 검증 보고에 명령과 결과가 없는 완료를 막는다. 변경을 커밋한다.",
            super::task::date_of(today + 14 * 86_400)
        ));
    }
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
            "templates": stale.iter().map(|(rel, _, stock)| json!({"path": layout::at(rel), "stock": stock})).collect::<Vec<_>>(),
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

    #[test]
    fn only_old_stock_and_edited_after_applied_templates_show() {
        let root = std::env::temp_dir().join(format!("fullops-upgrade-tpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (rel, new) = assets::REPO_FILES[0];
        let path = root.join(layout::at(rel));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old_text = "# 이전 판\n";
        let old_sha = fullops_core::model::sha256_hex(old_text.as_bytes());
        let table = [(rel, old_sha.as_str(), "2.4.0"), (rel, "현재", "")];

        // 새 글 그대로(CRLF여도)면 들지 않는다
        std::fs::write(&path, new.replace('\n', "\r\n")).unwrap();
        assert!(stale_templates(&root, "0.0.0", &table).is_empty());

        // 이전 판 그대로면 applied와 상관없이 든다
        std::fs::write(&path, old_text.replace('\n', "\r\n")).unwrap();
        assert_eq!(
            stale_templates(&root, "2.9.0", &table),
            vec![(rel, new, true)]
        );

        // 고친 파일은 applied 뒤에 템플릿이 바뀌었을 때만 든다
        std::fs::write(&path, "# 사람이 고친 글\n").unwrap();
        assert_eq!(
            stale_templates(&root, "2.4.0", &table),
            vec![(rel, new, false)]
        );
        assert!(stale_templates(&root, "2.5.0", &table).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
