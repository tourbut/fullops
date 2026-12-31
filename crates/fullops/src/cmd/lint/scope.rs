//! 과제가 바꾼 파일만 고르기(`docs/design-changes.md` 51절). 기본 브랜치를 합친 과제에서 거기서 온 변경은
//! 명령의 `paths` 판정에서 뺀다. 가릴 수 없으면 `None`이고 전처럼 넓은 범위를 본다.

use crate::cmd::merge::git_in;
use fullops_core::model::{Config, HeadRef, Sha};
use fullops_ext::{Git, GitCli};
use std::time::Duration;

/// 과제가 합친 기본 브랜치의 커밋 M. M과 `head`가 다른 파일이 과제의 변경이다(손으로 푼 충돌도 M과 다르다).
/// `mb`는 전체 범위의 시작이다. 병합 커밋으로 합쳤을 때만 값이 있다.
pub fn merged_from(
    repo: &fullops_store::Repo,
    git: &GitCli,
    config: &Config,
    mb: &Sha,
    head: &Sha,
) -> Option<Sha> {
    // 병합 lint는 기본 브랜치나 떼어 낸 HEAD(통합 워크트리)에서 돈다: 좁히지 않는다
    match fullops_store::head(repo) {
        Ok(HeadRef::Branch(name)) if name != config.base => {}
        _ => return None,
    }
    let ask = |args: &[&str]| {
        let out = git_in(&repo.root, args, Duration::from_secs(30));
        out.ok().then(|| out.stdout_text())
    };
    let older = |a: &Sha, b: &Sha| git.is_ancestor(a.as_str(), b.as_str()).yes();
    let mut from: Option<Sha> = None;
    for name in [config.base_ref(), format!("refs/heads/{}", config.base)] {
        if git.rev_parse(&name).yes().is_none() {
            continue;
        }
        let bases = ask(&["merge-base", "--all", head.as_str(), &name])?;
        // 공통 조상이 둘이면 어느 쪽에서 온 변경인지 가릴 수 없다
        let [one] = bases.lines().collect::<Vec<_>>()[..] else {
            return None;
        };
        let one = Sha::new(one.trim()).ok()?;
        from = match from {
            Some(seen) if older(&one, &seen)? => Some(seen),
            Some(seen) if !older(&seen, &one)? => return None,
            _ => Some(one),
        };
    }
    let from = from.filter(|m| m != mb && m != head)?;
    if !older(mb, &from)? {
        return None;
    }
    // M의 자손이 아닌 커밋이 있어야 병합으로 합친 것이다
    let range = format!("{from}..{head}");
    let all = ask(&["rev-list", "--count", &range])?;
    let after = ask(&["rev-list", "--count", "--ancestry-path", &range])?;
    (all.trim() != after.trim()).then_some(from)
}
