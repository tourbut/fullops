//! `cargo xtask verify-release <태그>`: 태그의 배포본(`dist/native/fullops`)에서 VERSION과 SHA256SUMS를 git 객체로 바로 확인한다.
//! 실행본은 돌리지 않는다(이 PC의 백신이 새 미서명 실행본을 한동안 붙잡을 수 있다).

use crate::compare::workspace;
use std::path::Path;
use std::process::Command;

const DIST: &str = "dist/native/fullops";

pub fn run(args: &[String]) -> Result<(), String> {
    let [tag] = args else {
        return Err("사용법: cargo xtask verify-release <태그(예: v2.9.16)>".to_string());
    };
    let root = workspace();
    // 원격에만 있는 태그도 볼 수 있게 받아 둔다(실패해도 로컬 태그로 본다)
    let _ = Command::new("git")
        .args(["fetch", "-q", "origin", "--tags"])
        .current_dir(&root)
        .status();
    let version = String::from_utf8_lossy(&show(&root, tag, "VERSION")?)
        .trim()
        .to_string();
    let sums = String::from_utf8_lossy(&show(&root, tag, "SHA256SUMS")?).into_owned();
    let bad = mismatches(&sums, |path| show(&root, tag, path).ok())?;
    println!(
        "{tag}: VERSION {version}, SHA256SUMS {}개 중 불일치 {}",
        sums.lines().count(),
        bad.len()
    );
    for path in &bad {
        println!("  불일치: {path}");
    }
    let expected = tag.trim_start_matches('v');
    if version != expected {
        return Err(format!("VERSION({version})이 태그 판({expected})과 다르다"));
    }
    if !bad.is_empty() {
        return Err("SHA256SUMS와 다른 파일이 있다".to_string());
    }
    Ok(())
}

/// 태그의 배포본 안 파일 바이트.
fn show(root: &Path, tag: &str, path: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .args(["show", &format!("{tag}:{DIST}/{path}")])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git show: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tag}에 {DIST}/{path}가 없다: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// `<sha256>  <경로>` 줄마다 내용을 대 보고 다르거나 없는 경로를 돌려준다.
fn mismatches(sums: &str, read: impl Fn(&str) -> Option<Vec<u8>>) -> Result<Vec<String>, String> {
    let mut bad = Vec::new();
    for line in sums.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, path) = line
            .split_once("  ")
            .ok_or_else(|| format!("SHA256SUMS 줄을 읽지 못했다: {line}"))?;
        let path = path.trim_start_matches('*');
        if read(path)
            .map(|bytes| fullops_core::model::sha256_hex(&bytes))
            .as_deref()
            != Some(hash)
        {
            bad.push(path.to_string());
        }
    }
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatches_name_changed_and_missing_files() {
        let hash = fullops_core::model::sha256_hex(b"a");
        let sums = format!("{hash}  ok.txt\n{hash}  changed.txt\n{hash}  gone.txt\n");
        let read = |path: &str| match path {
            "ok.txt" => Some(b"a".to_vec()),
            "changed.txt" => Some(b"b".to_vec()),
            _ => None,
        };
        assert_eq!(
            mismatches(&sums, read).unwrap(),
            ["changed.txt", "gone.txt"]
        );
        assert!(mismatches("no-separator", read).is_err());
    }
}
