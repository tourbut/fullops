//! `cargo xtask bump <판>`: 판 올림이 고칠 곳(Cargo.toml·Cargo.lock·package.json·`applied_version`·릴리스 노트 목록)을 한 번에 맞추고 노트 뼈대를 만든다.

use crate::compare::workspace;
use std::path::Path;
use std::process::Command;

pub fn run(args: &[String]) -> Result<(), String> {
    let [new] = args else {
        return Err("사용법: cargo xtask bump <판(예: 2.9.17)>".to_string());
    };
    if !is_version(new) {
        return Err(format!("판은 숫자.숫자.숫자다: {new}"));
    }
    let root = workspace();
    let read =
        |rel: &str| std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"));
    let cargo = read("Cargo.toml")?;
    let old = current(&cargo).ok_or("Cargo.toml [workspace.package]에서 판을 찾지 못했다")?;
    if old == *new {
        return Err(format!("이미 {new}이다"));
    }
    let edits = [
        (
            "Cargo.toml",
            edit(
                &cargo,
                &format!("\nversion = \"{old}\"\n"),
                &format!("\nversion = \"{new}\"\n"),
            )?,
        ),
        (
            "package.json",
            edit(
                &read("package.json")?,
                &format!("\"version\": \"{old}\""),
                &format!("\"version\": \"{new}\""),
            )?,
        ),
        (
            ".fullops/fullops.toml",
            edit(
                &read(".fullops/fullops.toml")?,
                &format!("applied_version = \"{old}\""),
                &format!("applied_version = \"{new}\""),
            )?,
        ),
        (
            "crates/fullops/src/assets.rs",
            edit(
                &read("crates/fullops/src/assets.rs")?,
                &note_entry(&old),
                &format!("{}{}", note_entry(&old), note_entry(new)),
            )?,
        ),
    ];
    // 모두 맞춰 본 뒤에 쓴다: 하나라도 못 찾으면 아무 파일도 바꾸지 않는다
    for (rel, text) in &edits {
        std::fs::write(root.join(rel), text).map_err(|e| format!("{rel}: {e}"))?;
    }
    let note = root.join(format!("crates/fullops/assets/releases/{new}.md"));
    if !note.exists() {
        std::fs::write(&note, format!("# fullops {new}\n\n## 바뀐 것\n\n- \n\n## 적용\n\n1. `npx --yes github:tourbut/fullops install`을 실행하고 플러그인을 다시 읽는다.\n"))
            .map_err(|e| format!("{}: {e}", note.display()))?;
    }
    lock(&root)?;
    println!(
        "{old} → {new}: Cargo.toml, Cargo.lock, package.json, .fullops/fullops.toml, assets.rs. 노트 본문을 채운다: {}",
        note.display()
    );
    Ok(())
}

fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// `[workspace.package]` 표의 `version`.
fn current(cargo: &str) -> Option<String> {
    let table = cargo.split("[workspace.package]").nth(1)?;
    let line = table
        .lines()
        .take_while(|l| !l.starts_with('['))
        .find(|l| l.starts_with("version = "))?;
    Some(
        line.trim_start_matches("version = ")
            .trim_matches('"')
            .to_string(),
    )
}

fn note_entry(version: &str) -> String {
    format!("    (\"{version}\", include_str!(\"../assets/releases/{version}.md\")),\n")
}

/// `from`이 꼭 한 번 있어야 바꾼다.
fn edit(text: &str, from: &str, to: &str) -> Result<String, String> {
    match text.matches(from).count() {
        1 => Ok(text.replacen(from, to, 1)),
        n => Err(format!("`{}`가 {n}번 있다(1번이어야 한다)", from.trim())),
    }
}

/// 워크스페이스 구성원의 판만 Cargo.lock에 다시 적는다(의존성은 그대로).
fn lock(root: &Path) -> Result<(), String> {
    let status = Command::new("cargo")
        .args(["update", "--workspace", "--offline"])
        .current_dir(root)
        .status()
        .map_err(|e| format!("cargo update: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "cargo update --workspace가 실패했다".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_need_exactly_one_match_and_read_the_workspace_version() {
        let cargo = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"2.9.16\"\nedition = \"2024\"\n\n[workspace.dependencies]\nx = { version = \"1\" }\n";
        assert_eq!(current(cargo).as_deref(), Some("2.9.16"));
        let bumped = edit(
            cargo,
            "\nversion = \"2.9.16\"\n",
            "\nversion = \"2.9.17\"\n",
        )
        .unwrap();
        assert_eq!(current(&bumped).as_deref(), Some("2.9.17"));
        assert!(edit("a a", "a", "b").is_err() && edit("c", "a", "b").is_err());
        let list = format!("[\n{}];\n", note_entry("2.9.16"));
        let added = edit(
            &list,
            &note_entry("2.9.16"),
            &format!("{}{}", note_entry("2.9.16"), note_entry("2.9.17")),
        )
        .unwrap();
        assert!(added.ends_with(&format!("{}];\n", note_entry("2.9.17"))));
        assert!(is_version("2.9.17") && !is_version("2.9") && !is_version("2.9.x"));
    }
}
