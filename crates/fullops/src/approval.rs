//! T-21의 설정 읽기(hook과 `fullops decision`이 함께 쓴다)와 `doctor`·`upgrade`의 안내. 판정은 `fullops_core::rules::approval`에 있다.

use fullops_core::layout;
use fullops_core::model::{Config, Known, Sha};
use fullops_core::rules::approval::Policy;
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// 기본 브랜치 끝 커밋의 `[approval]`. 끝 커밋이 그대로면 git을 부르지 않는다(`<git-common-dir>/fullops/approval.json`).
#[derive(Serialize, Deserialize)]
struct Cached {
    sha: Sha,
    policy: Option<Policy>,
}

/// 브랜치 ref의 SHA를 파일에서 읽는다(느슨한 ref, 없으면 packed-refs). git 프로세스를 띄우지 않는다.
pub fn ref_sha(repo: &Repo, name: &str) -> Option<Sha> {
    let read = |file: &str| std::fs::read_to_string(repo.common_dir.join(file)).ok();
    let loose = read(name).and_then(|text| Sha::new(text.trim()).ok());
    loose.or_else(|| {
        read("packed-refs")?.lines().find_map(|line| {
            let (sha, packed) = line.split_once(' ')?;
            (packed == name).then(|| Sha::new(sha).ok()).flatten()
        })
    })
}

fn cached(repo: &Repo) -> Option<Cached> {
    let path = repo.shared().join("approval.json");
    fullops_store::read_json(&path).yes().flatten()
}

/// `policy`가 git을 부르지 않는가: 기억해 둔 것이 기본 브랜치의 끝 커밋과 맞거나, 읽을 기본 브랜치가 없다.
pub fn settled(repo: &Repo, config: &Config) -> bool {
    let tip = ref_sha(repo, &config.base_ref());
    tip.is_none_or(|tip| cached(repo).is_some_and(|c| c.sha == tip))
}

pub struct Merged {
    pub policy: Option<Policy>,
    /// git이 기본 브랜치의 설정을 답하지 못했고 기억해 둔 것도 없다.
    pub unread: bool,
    /// 기본 브랜치의 설정을 읽었거나, 기억해 둔 것이 있거나, 읽을 기본 브랜치가 없다.
    pub certain: bool,
}

/// 작업 트리와 기본 브랜치의 `[approval]`을 합친 것. 기본 브랜치를 읽지 못하면 마지막으로 읽은 것을 쓰고, 그것도 없으면 `pass`를 듣지 않는다.
/// git이 답하지 못해 절이 있는지조차 모르면 빈 절이 있는 것으로 본다: 뻔한 명령은 막는다.
pub fn policy(
    repo: &Repo,
    config: &Config,
    show: impl FnOnce(&Sha) -> Known<Option<String>>,
) -> Merged {
    let (mut unread, mut certain) = (false, true);
    let cached = cached(repo);
    let tip = ref_sha(repo, &config.base_ref());
    let mut own = config.approval.clone();
    let base = match (cached, tip) {
        (Some(cached), Some(tip)) if cached.sha == tip => cached.policy,
        (cached, Some(tip)) => {
            let read = match show(&tip) {
                Known::Yes(Some(text)) => {
                    fullops_store::parse_config(&text).ok().map(|c| c.approval)
                }
                Known::Yes(None) => Some(None),
                Known::Unknown(_) => {
                    unread = cached.is_none();
                    None
                }
            };
            match (read, cached) {
                (Some(policy), _) => {
                    let now = Cached { sha: tip, policy };
                    let _ = fullops_store::write_json(&repo.shared().join("approval.json"), &now);
                    now.policy
                }
                (None, Some(cached)) => cached.policy,
                (None, None) => {
                    certain = false;
                    own.iter_mut().for_each(|p| p.pass.clear());
                    None
                }
            }
        }
        (cached, None) => cached.and_then(|c| c.policy),
    };
    if unread {
        own.get_or_insert_default();
    }
    Merged {
        policy: Policy::with_base(own, base),
        unread,
        certain,
    }
}

/// 그 커밋의 `fullops.toml` 글.
pub fn show(git: &GitCli, sha: &Sha) -> Known<Option<String>> {
    git.show_blobs(&[(sha.to_string(), layout::config_toml().to_string())])
        .map(|found| {
            let bytes = found.into_iter().next().flatten()?;
            String::from_utf8(bytes).ok()
        })
}

/// `[approval]`에 적을 만한 것: 손으로 돌리는 워크플로, 패키지 스크립트, 배포 스크립트의 이름에서 찾는다.
/// 배포·공개에 쓰는 이름인가(`deploy`·`release`·`publish`·`rollback`이 낱말로 있다).
pub fn outward(name: &str) -> bool {
    let name = name.to_lowercase();
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| ["deploy", "release", "publish", "rollback"].contains(&w))
}

fn candidates(root: &Path) -> Vec<String> {
    let names = |dir: &str| -> Vec<String> {
        let entries = std::fs::read_dir(root.join(dir)).into_iter().flatten();
        entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    };
    let mut out: Vec<String> = Vec::new();
    for file in names(".github/workflows").iter().filter(|n| outward(n)) {
        let text = std::fs::read_to_string(root.join(".github/workflows").join(file));
        if text.is_ok_and(|t| t.contains("workflow_dispatch")) {
            out.push(format!("gh workflow run {file}"));
        }
    }
    let package = std::fs::read_to_string(root.join("package.json")).unwrap_or_default();
    let package: serde_json::Value = serde_json::from_str(&package).unwrap_or_default();
    let scripts = package["scripts"].as_object().into_iter().flatten();
    out.extend(
        scripts
            .filter(|(name, _)| outward(name))
            .map(|(name, _)| format!("npm run {name}")),
    );
    for dir in ["scripts", "deploy", "ops", "bin"] {
        let mut found = names(dir);
        found.retain(|n| outward(n) && [".sh", ".ps1", ".py"].iter().any(|ext| n.ends_with(ext)));
        out.extend(found.iter().map(|n| format!("{dir}/{n}")));
    }
    out.sort();
    out
}

/// 지금 듣는 `[approval]`: 작업 트리와 기본 브랜치의 것을 합친 것이다.
pub fn current(repo: &Repo, config: &Config) -> Option<Policy> {
    let git = GitCli::cli(repo.root.clone());
    policy(repo, config, |sha| show(&git, sha)).policy
}

/// [`current`]와 같되 절이 없으면 빈 정책이고, 기본 브랜치의 설정을 읽지 못했으면 `None`이다: 사람 없이 정하는 일은 그때 멈춘다.
pub fn certain(repo: &Repo, config: &Config) -> Option<Policy> {
    let git = GitCli::cli(repo.root.clone());
    let merged = policy(repo, config, |sha| show(&git, sha));
    merged.certain.then(|| merged.policy.unwrap_or_default())
}

/// `[approval]`이 없는 레포에 무엇을 적을지 알린다. 있으면 `None`이다.
pub fn hint(root: &Path, policy: Option<&Policy>) -> Option<String> {
    if policy.is_some() {
        return None;
    }
    let mut found = candidates(root);
    let more = found.len().saturating_sub(5);
    found.truncate(5);
    let seen = if found.is_empty() {
        String::new()
    } else {
        let more = if more > 0 {
            format!(" 밖 {more}개")
        } else {
            String::new()
        };
        format!(" 이 레포에서 살펴볼 것: `{}`{more}.", found.join("`, `"))
    };
    Some(format!(
        "`fullops.toml`에 `[approval]`이 없어 운영 배포·외부 공개·데이터 삭제를 사람 승인 없이도 막지 않는다. 절을 두면 `gh release create`나 `npm publish`처럼 뻔한 것은 적지 않아도 막고, 이 레포의 명령은 `deploy = [\"ssh prod.example.com bash deploy.sh\"]`, `publish = [...]`, `delete = [...]`에 적는다.{seen}"
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hint_names_what_to_list() {
        let root = std::env::temp_dir().join(format!("fullops-approval-{}", std::process::id()));
        let flows = root.join(".github/workflows");
        std::fs::create_dir_all(&flows).unwrap();
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::write(flows.join("release.yml"), "on:\n  workflow_dispatch:\n").unwrap();
        // 손으로 돌리지 않는 워크플로와 상관없는 이름은 들지 않는다
        std::fs::write(flows.join("deploy-docs.yml"), "on: push\n").unwrap();
        std::fs::write(root.join("scripts/deploy.sh"), "").unwrap();
        std::fs::write(root.join("scripts/redeployed.sh"), "").unwrap();
        let package = r#"{"scripts": {"test": "x", "deploy:prod": "y"}}"#;
        std::fs::write(root.join("package.json"), package).unwrap();
        let hint = super::hint(&root, None).unwrap();
        let want = "`gh workflow run release.yml`, `npm run deploy:prod`, `scripts/deploy.sh`.";
        assert!(hint.ends_with(want), "{hint}");
        assert_eq!(super::hint(&root, Some(&Default::default())), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
