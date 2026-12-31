//! 과제가 바꾼 파일만 고르기(`docs/design-changes.md` 51절). 기본 브랜치를 합친 과제에서 거기서 온 변경은
//! 명령의 `paths` 판정에서 뺀다. 가릴 수 없으면 `None`이고 전처럼 넓은 범위를 본다.
//! 그렇게 건너뛴 명령은 병합이 합친 결과에서 돌린다([`recheck`]).

use crate::assets;
use crate::cmd::merge::git_in;
use fullops_core::layout;
use fullops_core::lint_rules::{self as rules, LintCommand};
use fullops_core::model::{Config, HeadRef, Sha};
use fullops_ext::{Git, GitCli};
use serde::{Deserialize, Serialize};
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

/// 두 커밋 사이에 바뀐 파일. 이름 변경은 앞뒤 모두다.
pub fn changed(git: &GitCli, from: &Sha, to: &Sha) -> Option<Vec<String>> {
    let items = git.name_status(from.as_str(), to.as_str()).yes()?;
    let both = |i: fullops_ext::NameStatus| i.old_path.into_iter().chain([i.path]);
    Some(items.into_iter().flat_map(both).collect())
}

/// 좁혀서 건너뛴 명령이 있는 통과: worker가 `base`의 설정으로 `head`를 검사하면서 `paths`는 기본 브랜치의 커밋 `main` 뒤의 변경에만 견줬다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Narrowed {
    pub base: Sha,
    pub main: Sha,
    pub head: Sha,
}

impl std::fmt::Display for Narrowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}..{}..{}", self.base, self.main, self.head)
    }
}

impl Narrowed {
    pub fn parse(text: &str) -> Option<Self> {
        let [base, main, head] = text.split("..").collect::<Vec<_>>()[..] else {
            return None;
        };
        let sha = |text: &str| Sha::new(text).ok();
        Some(Self {
            base: sha(base)?,
            main: sha(main)?,
            head: sha(head)?,
        })
    }

    /// 그때의 명령과, 그 가운데 건너뛴 것의 이름, 견주지 않은 것까지 모두 바뀐 파일.
    fn read(&self, git: &GitCli) -> Option<(Vec<LintCommand>, Vec<String>, Vec<String>)> {
        let at = |path: &str| (self.base.to_string(), path.to_string());
        let blobs = git.show_blobs(&[at(layout::lint_json()), at(layout::config_toml())]);
        let mut texts = blobs.yes()?.into_iter();
        let mut text = || {
            Some(
                texts
                    .next()?
                    .map(|b| String::from_utf8_lossy(&b).into_owned()),
            )
        };
        let (lint, toml) = (text()?, text()?);
        let commands = rules::parse_lint_config(lint.as_deref(), assets::LINT_JSON).ok()?;
        let commands = commands.commands;
        let level = fullops_store::baseline(toml.as_deref()).test_level;
        let wide = changed(git, &self.base, &self.head)?;
        let own = changed(git, &self.main, &self.head)?;
        let runs = |c: &LintCommand, names| rules::skip_reason(c, level, names, true).is_none();
        let missed = commands.iter().filter(|c| runs(c, &wide) && !runs(c, &own));
        let missed = missed.map(|c| c.name.clone()).collect();
        Some((commands, missed, wide))
    }
}

/// 지금 기준의 명령 `now`마다, worker가 건너뛴 것이라 바뀐 파일과 상관없이 돌려야 하는가.
/// 옛 커밋은 여기서 이름을 고를 때만 쓴다. 명령, 규칙, 시간 제한은 모두 지금 기준의 것이다.
/// 이름이 사라졌으면 그 뒤에 생긴 명령이 대신한다고 본다: 같은 파일을 보는 것, 없으면 새로 생긴 것 모두.
/// 옛 커밋을 읽지 못하면 모두 돌린다.
pub fn recheck(git: &GitCli, passes: &[Narrowed], now: &[LintCommand]) -> Vec<bool> {
    let mut on = vec![false; now.len()];
    for pass in passes {
        let Some((old, missed, files)) = pass.read(git) else {
            return vec![true; now.len()];
        };
        let fresh = |c: &LintCommand| old.iter().all(|o| o.name != c.name);
        let sees = |c: &LintCommand| {
            let set = c.paths.as_ref().map(|paths| rules::globs(paths));
            set.is_some_and(|set| files.iter().any(|f| set.is_match(f)))
        };
        let heir = now.iter().any(|c| fresh(c) && sees(c));
        let gone = missed
            .iter()
            .any(|name| now.iter().all(|c| &c.name != name));
        for (on, c) in on.iter_mut().zip(now) {
            *on |= missed.contains(&c.name) || (gone && fresh(c) && (sees(c) || !heir));
        }
    }
    on
}
