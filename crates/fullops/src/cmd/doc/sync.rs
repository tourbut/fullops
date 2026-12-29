//! `fullops doc check --changed`·`--stale`: 영향받는 산출물과 정리 후보에 쓸 자료를 git에서 모은다(설계 8.12절).
//! 판정은 `fullops_core::deliverables`가 한다. 파일을 고치거나 지우지 않는다.

use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::deliverables::{self as core, Delta, Doc, Hit, Traces};
use fullops_core::layout;
use fullops_core::lint_rules::parse_deliverable_index;
use fullops_core::model::{DeliverableRow, Known};
use fullops_ext::{Git, GitCli};
use serde_json::json;
use std::collections::BTreeSet;
use std::time::Duration;

const INDEX: &str = layout::deliverables_index();
/// 사람에게 한 번에 보일 줄 수. 전체는 `--json`이다.
const SHOWN: usize = 20;

fn known<T>(value: Known<T>) -> Result<T, CliError> {
    match value {
        Known::Yes(value) => Ok(value),
        Known::Unknown(why) => Err(CliError::External(format!("git을 읽지 못했다({why})."))),
    }
}

/// 글들을 한 번에 읽는다. 없는 파일은 `None`이다.
fn texts(git: &GitCli, items: &[(String, String)]) -> Result<Vec<Option<String>>, CliError> {
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    let blobs = known(git.show_blobs(items))?;
    Ok(blobs.into_iter().map(|b| b.map(text)).collect())
}

/// `rev`의 경로 전부와 `.fullops/docs/` 아래 Markdown 경로.
fn tree(git: &GitCli, rev: &str) -> Result<(BTreeSet<String>, Vec<String>), CliError> {
    let entries = known(git.ls_tree(rev))?;
    let tracked: BTreeSet<String> = entries.into_iter().map(|e| e.path).collect();
    let docs = layout::at("docs/");
    let docs = tracked
        .iter()
        .filter(|p| p.starts_with(&docs) && p.ends_with(".md") && *p != INDEX);
    let docs = docs.cloned().collect();
    Ok((tracked, docs))
}

fn rows(text: Option<&Option<String>>) -> Vec<DeliverableRow> {
    let text = text.and_then(|t| t.as_deref());
    text.map(parse_deliverable_index).unwrap_or_default()
}

/// `from..to`에서 영향받는 산출물과, 인덱스의 원천 전부. 산출물이 없는 레포에서는 빈 목록이다.
fn impact(git: &GitCli, from: &str, to: &str) -> Result<(Vec<Hit>, Vec<Hit>), CliError> {
    let (tracked, paths) = tree(git, to)?;
    if paths.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let items = known(git.name_status(from, to))?;
    let mut delta = Delta::default();
    for item in &items {
        match item.status {
            'D' => delta.gone.push(item.path.clone()),
            _ => delta.changed.push(item.path.clone()),
        }
        if item.status == 'R' {
            delta.gone.extend(item.old_path.clone());
        }
    }
    let old_of = |path: &str| {
        let renamed = items.iter().find(|i| i.path == path && i.status == 'R');
        renamed
            .and_then(|i| i.old_path.clone())
            .unwrap_or_else(|| path.to_string())
    };
    let new = paths.iter().map(|p| (to.to_string(), p.clone()));
    let old = paths.iter().map(|p| (from.to_string(), old_of(p)));
    let index = [from, to].map(|rev| (rev.to_string(), INDEX.to_string()));
    let wanted: Vec<_> = index.into_iter().chain(new).chain(old).collect();
    let mut got = texts(git, &wanted)?;
    let mut old = got.split_off(2 + paths.len()).into_iter();
    let new = got.split_off(2);
    delta.old_rows = rows(got.first());
    let rows = rows(got.get(1));
    let docs: Vec<Doc> = paths
        .into_iter()
        .zip(new)
        .map(|(path, new)| Doc {
            path,
            old: old.next().flatten(),
            new: new.unwrap_or_default(),
        })
        .collect();
    delta.diff = known(git.diff_u0(from, to))?;
    let hits = core::impact(&rows, &docs, &delta, &tracked);
    Ok((hits, core::sources(&rows, &docs)))
}

/// 과제 하나가 처리할 산출물: 바뀐 파일에서 찾은 것과 지시서에 고치기로 적은 것.
/// `under`는 이 과제가 올라탄, 아직 병합되지 않은 앞 과제의 커밋이다. 앞 과제에만 걸린 산출물은 뺀다.
pub fn for_task(
    git: &GitCli,
    from: &str,
    under: Option<&str>,
    handover: &str,
    template: &str,
) -> Result<Vec<Hit>, CliError> {
    let (mut hits, all) = impact(git, under.unwrap_or(from), "HEAD")?;
    if under.is_some() {
        // 앞 과제 뒤에 합친 기본 브랜치의 변경도 이 과제의 것이 아니다
        let (task, _) = impact(git, from, "HEAD")?;
        hits.retain(|h| task.iter().any(|t| t.path == h.path));
    }
    for id in core::planned(handover, template) {
        // 원천이 여럿이면 하나만 고쳐도 그 산출물을 고친 것이다
        let sources = || all.iter().filter(|h| h.ids.contains(&id));
        if sources().any(|h| h.fixed) || hits.iter().any(|h| h.sure && h.ids.contains(&id)) {
            continue;
        }
        hits.extend(sources().take(1).cloned());
    }
    Ok(hits)
}

/// 답이 필요한 산출물의 사람용 줄.
pub fn lines(hits: &[Hit]) -> Vec<String> {
    let (sure, maybe): (Vec<&Hit>, Vec<&Hit>) = hits.iter().partition(|h| h.sure);
    let mut out: Vec<String> = sure
        .iter()
        .map(|h| {
            let state = if h.fixed { "고침" } else { "안 고침" };
            format!("- [{state}] {}: {}", h.label(), h.why)
        })
        .collect();
    if !maybe.is_empty() {
        let names: Vec<String> = maybe.iter().map(|h| h.label()).collect();
        out.push(format!(
            "참고(경로나 앞뒤 관계만 이어짐. 답하지 않아도 된다): {}",
            names.join(", ")
        ));
    }
    out
}

pub fn changed(ctx: &Ctx, from: &str, to: &str) -> Result<u8, CliError> {
    let git = GitCli::cli(ctx.repo()?.root.clone());
    let (hits, _) = impact(&git, from, to)?;
    let list: Vec<_> = hits
        .iter()
        .map(|h| json!({"path": h.path, "ids": h.ids, "fixed": h.fixed, "sure": h.sure, "why": h.why}))
        .collect();
    let left = hits.iter().filter(|h| h.sure && !h.fixed).count();
    let mut out = lines(&hits);
    out.push(match (hits.is_empty(), left) {
        (true, _) => "영향받는 산출물: 없음".into(),
        (_, 0) => "더 고칠 산출물: 없음".into(),
        _ => format!(
            "남은 산출물 {left}개: 본문을 고치거나, 인박스의 `## 완료 보고`에 `산출물: <ID나 파일 이름> 고칠 필요 없음 — <까닭>`을 적는다"
        ),
    });
    ctx.print(
        &out.join("\n"),
        json!({"ok": true, "from": from, "hits": list}),
    );
    Ok(EXIT_OK)
}

fn git_text(ctx: &Ctx, args: &[&str]) -> Result<String, CliError> {
    let argv: Vec<String> = ["git", "-c", "core.quotepath=off"]
        .iter()
        .chain(args)
        .map(|a| a.to_string())
        .collect();
    let limit = Duration::from_secs(60);
    let out = fullops_ext::run(&argv, &ctx.repo()?.root, limit, &[], None);
    // `git grep`은 찾은 것이 없으면 1로 끝난다
    match out.status {
        fullops_ext::ProcStatus::Exited(0 | 1) => Ok(out.stdout_text()),
        fullops_ext::ProcStatus::TimedOut => Err(CliError::External(format!(
            "git이 {}초 안에 끝나지 않았다.",
            limit.as_secs()
        ))),
        _ => Err(CliError::External(format!(
            "git을 읽지 못했다: {}",
            out.stderr_text().trim()
        ))),
    }
}

/// 정리 후보. 보여 주기만 한다.
pub fn stale(ctx: &Ctx) -> Result<u8, CliError> {
    let git = GitCli::cli(ctx.repo()?.root.clone());
    let (tracked, paths) = tree(&git, "HEAD")?;
    let at = |path: &str| ("HEAD".to_string(), path.to_string());
    let inboxes: Vec<_> = tracked
        .iter()
        .filter(|p| p.starts_with(&format!("{}/", layout::inbox_dir())))
        .map(|p| at(p))
        .collect();
    let count = inboxes.len();
    let docs = paths.iter().map(|p| at(p));
    let wanted: Vec<_> = inboxes.into_iter().chain([at(INDEX)]).chain(docs).collect();
    let mut got = texts(&git, &wanted)?;
    let mut rest = got.split_off(count);
    let news = rest.split_off(1);
    let rows = rows(rest.first());
    let docs: Vec<Doc> = paths
        .into_iter()
        .zip(news)
        .map(|(path, new)| Doc {
            path,
            old: None,
            new: new.unwrap_or_default(),
        })
        .collect();
    let mut traces = Traces {
        tracked,
        ..Traces::default()
    };
    let keys = got.iter().flatten().filter_map(|text| {
        let (fm, _) = fullops_core::parse_front_matter(text).ok()?;
        fm.get("key").map(str::to_string)
    });
    traces.open = keys.collect();
    let log = [
        "log",
        "--no-renames",
        "--diff-filter=D",
        "--name-only",
        "--format=",
        "HEAD",
    ];
    traces.deleted = git_text(ctx, &log)?.lines().map(str::to_string).collect();
    let (pattern, folders) = core::needles(&traces);
    let grep = ["grep", "-z", "-I", "-E", "-e", &pattern, "HEAD", "--"];
    let found = git_text(ctx, &grep)?;
    // 한 줄이 `HEAD:<경로>\0<그 줄의 글>`이다
    for (path, line) in found.lines().filter_map(|l| l.split_once('\0')) {
        traces.mention(path.trim_start_matches("HEAD:"), line, &folders);
    }
    let stale = core::stale(&rows, &docs, &traces);
    let status = known(git.status(Some(&layout::at("docs"))))?;
    let untracked: Vec<String> = status
        .into_iter()
        .filter(|e| e.index == '?')
        .map(|e| e.path)
        .collect();

    let mut out = vec![format!(
        "정리 후보 {}개(보여 주기만 한다. 고른 것만 `git rm`으로 커밋 하나에 지운다)",
        stale.found.len()
    )];
    let show = |out: &mut Vec<String>, items: &[(String, String)]| {
        out.extend(
            items
                .iter()
                .take(SHOWN)
                .map(|(p, why)| format!("- {p}: {why}")),
        );
        if items.len() > SHOWN {
            out.push(format!("- 외 {}개(`--json`)", items.len() - SHOWN));
        }
    };
    show(&mut out, &stale.found);
    if !stale.unknown.is_empty() {
        out.push(format!("모름 {}개(후보가 아니다)", stale.unknown.len()));
        show(&mut out, &stale.unknown);
    }
    if !untracked.is_empty() {
        out.push(format!(
            "git에 없는 파일 {}개(지우면 되살릴 수 없어 건드리지 않는다)",
            untracked.len()
        ));
        out.extend(untracked.iter().take(SHOWN).map(|p| format!("- {p}")));
    }
    let list = |items: &[(String, String)]| -> Vec<_> {
        let item = |(path, why): &(String, String)| json!({"path": path, "why": why});
        items.iter().map(item).collect()
    };
    ctx.print(
        &out.join("\n"),
        json!({"ok": true, "found": list(&stale.found), "unknown": list(&stale.unknown),
               "untracked": untracked}),
    );
    Ok(EXIT_OK)
}
