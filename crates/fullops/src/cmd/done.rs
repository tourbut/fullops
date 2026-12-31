//! `fullops done`: 완료 기록 보존, 검사, push, 보낼 본문 출력(설계 8.7절). 보내지는 않는다: 전송은 preamble의 `worker_done`이다.

use super::brief;
use super::dispatch::{usage, value};
use crate::assets::{HANDOVER_TEMPLATE, LEGACY_REPORT_LINES};
use crate::cli::{CliError, Ctx, EXIT_OK};
use crate::hook::changes::{self, GitGate};
use fullops_core::deliverables;
use fullops_core::flow::refusal;
use fullops_core::layout;
use fullops_core::lint_rules::is_test;
use fullops_core::messages;
use fullops_core::model::{
    Completion, Config, Dispatch, Extra, Followup, HeadRef, Known, LintResult, MessageId, Refusal,
    Reported, RoleId, RoleKind, Seat, Sha, ShaSource, State, TaskKey, TestLevel, WorkOutcome,
    path_text, same_path,
};
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde_json::json;
use std::time::Duration;

/// `## 완료 보고` 절의 줄들.
fn report_lines(text: &str) -> Vec<&str> {
    text.lines()
        .skip_while(|line| line.trim_end() != "## 완료 보고")
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// `## 해야 할 일` 절의 `- [ ]` 항목 가운데 `못 함: <까닭>`이 없는 것(R-13). 코드 블록 안의 글은 뺀다.
/// 여러 줄로 쓴 항목은 빈 줄까지 한 항목이라 까닭이 이어진 줄에 있어도 된다.
fn open_items(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let (mut inside, mut open) = (false, false);
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let bare = line.trim();
        if let Some(mark) = fence {
            // 여는 표시와 같은 글자가 그만큼 이어져야 닫힌다
            if bare.starts_with(mark) && bare.trim_start_matches(&mark[..1]).is_empty() {
                fence = None;
            }
            continue;
        }
        fence = ['`', '~']
            .map(|c| bare.split_at(bare.len() - bare.trim_start_matches(c).len()))
            .into_iter()
            .find(|(mark, info)| mark.len() >= 3 && !info.contains('`'))
            .map(|(mark, _)| mark);
        if fence.is_some() {
            continue;
        }
        if line.starts_with("# ") || line.starts_with("## ") {
            (inside, open) = (line.starts_with("## 해야 할 일"), false);
        } else if let Some(item) = bare.strip_prefix("- [ ]").filter(|_| inside) {
            items.push(item.trim().to_string());
            open = true;
        } else if bare.is_empty() || line.starts_with("- ") {
            open = false;
        } else if let Some(item) = items.last_mut().filter(|_| open) {
            item.push(' ');
            item.push_str(bare);
        }
    }
    let excused = |item: &str| {
        item.split_once("못 함:")
            .map(|(_, why)| why.trim())
            .is_some_and(|why| !why.is_empty() && !why.starts_with("<까닭>"))
    };
    items.retain(|item| !item.is_empty() && !excused(item));
    items
}

/// 양식의 자리표시가 아닌 할 일이 있는가.
pub(super) fn has_todo(text: &str) -> bool {
    let stock = open_items(HANDOVER_TEMPLATE);
    open_items(text).iter().any(|item| !stock.contains(item))
}

/// R-12가 디자인 스킬 사용 기록을 요구하는 UI 파일 확장자. 코드 확장자(`[code]`)를 거친 변경 파일에만 댄다.
const UI_EXTENSIONS: [&str; 8] = [
    ".tsx", ".jsx", ".vue", ".svelte", ".css", ".scss", ".less", ".html",
];

/// 화면을 크게 바꾼 것으로 보는 줄 수: 시험을 뺀 UI 파일의 더한 줄과 지운 줄의 합. `fullops-frontend`의 기준과 같다.
const BIG_UI_LINES: u32 = 30;

/// 화면을 크게 바꾼 과제의 완료 보고에서 전후 견주기에 빠진 것. 다 있으면 `None`. `recorded`는 `qa/ui.json`이 있는가다.
fn compare_gap(report: &[&str], template: &[&str], recorded: bool) -> Option<&'static str> {
    let line = report
        .iter()
        .find(|line| line.contains("화면 견주기:") && !template.contains(line));
    let Some(line) = line else {
        return Some("완료 보고에 `화면 견주기:` 줄이 없다");
    };
    if line.contains("<까닭>") {
        Some("`화면 견주기:` 줄의 `<까닭>`을 채우지 않았다")
    } else if !recorded && !["못 잼(", "없음("].iter().any(|why| line.contains(why)) {
        Some("`화면 견주기:` 줄은 있는데 기록 `qa/ui.json`이 없다")
    } else {
        None
    }
}

/// `start` 뒤에 있고 `head`가 담고 있는, 아직 병합되지 않은 다른 과제의 가장 늦은 보고 커밋.
/// 묶음 리뷰를 기다리는 동안 같은 역할이 다음 과제를 하면 생긴다.
fn stacked_on(git: &GitCli, state: &State, key: &TaskKey, start: &Sha, head: &Sha) -> Option<Sha> {
    let other = |c: &&Completion| {
        !c.direct
            && c.key.as_ref() != Some(key)
            && c.outcome == WorkOutcome::Succeeded
            && c.landed_at.is_none()
    };
    let has = |old: &Sha, new: &Sha| git.is_ancestor(old.as_str(), new.as_str()).yes();
    let mut open: Vec<&Completion> = state.completions.iter().filter(other).collect();
    open.sort_by_key(|c| std::cmp::Reverse(c.received_at));
    open.into_iter()
        .filter_map(|c| c.sha.as_ref())
        .find(|sha| has(sha, head) == Some(true) && has(sha, start) == Some(false))
        .cloned()
}

/// 화면설계서(D04)나 `DESIGN.md`에 레포 전체의 `쓰는 기기` 값이 있는가. 읽는 꼴은 `measure.mjs`와 같다.
fn device_written(repo: &Repo) -> bool {
    let rows = super::doc::index_rows(repo).unwrap_or_default();
    let mut sources: Vec<String> = rows
        .into_iter()
        .filter(|row| row.id == "D04")
        .flat_map(|row| row.sources)
        .collect();
    sources.push("DESIGN.md".into());
    let files = sources
        .iter()
        .flat_map(|source| super::doc::source_files(repo, source));
    files
        .filter_map(|file| super::doc::read_lossy(&file).ok())
        .any(|text| text.lines().any(is_device_default))
}

/// `| 전체 | <값> | … |` 줄인가.
fn is_device_default(line: &str) -> bool {
    let mut cells = line
        .trim()
        .trim_start_matches('|')
        .split('|')
        .map(str::trim);
    cells.next() == Some("전체")
        && ["PC 전용", "PC와 모바일", "모바일 전용"].contains(&cells.next().unwrap_or_default())
}

/// `HEAD` 커밋의 제목이 `fullops: 완료 기록 <KEY> (<R>)`이면 그 키와 역할.
/// 최근 `depth`개 커밋 가운데 가장 새 완료 기록 커밋의 과제와 역할.
fn logged(repo: &Repo, depth: u32) -> Option<(TaskKey, RoleId)> {
    let argv = ["git", "log", &format!("-{depth}"), "--format=%s"].map(String::from);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    out.stdout_text().lines().find_map(|subject| {
        let rest = subject.trim().strip_prefix("fullops: 완료 기록 ")?;
        let (key, role) = rest.split_once(" (")?;
        Some((
            TaskKey::new(key).ok()?,
            RoleId::new(role.strip_suffix(')')?).ok()?,
        ))
    })
}

/// R-08의 둘째 길: 이 워크트리에서 그 과제를 하는, 정산되지 않은 Build·Fix dispatch가 정확히 하나일 때 그것.
fn dispatch_here<'a>(state: &'a State, repo: &Repo, key: &TaskKey) -> Option<&'a Dispatch> {
    let here = path_text(&repo.root);
    let mut found = state.dispatches.iter().filter(|d| {
        d.counts()
            && d.is_work()
            && d.settled.is_none()
            && &d.key == key
            && same_path(&d.worktree, &here)
    });
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut failed, mut no_checks, mut followups) = (None, None, Vec::new());
    let mut lint = false;
    while let Some(arg) = args.next()? {
        match arg {
            Long("failed") => failed = Some(value(&mut args)?),
            Long("lint") => lint = true,
            Long("no-checks") => no_checks = Some(value(&mut args)?),
            Long("followup") => {
                let text = value(&mut args)?;
                let parsed = text
                    .split_once(':')
                    .and_then(|(role, text)| Some((RoleId::new(role.trim()).ok()?, text.trim())))
                    .filter(|(_, text)| !text.is_empty());
                let Some((role, text)) = parsed else {
                    return Err(usage("`--followup \"<역할>: <글>\"` 꼴로 준다."));
                };
                followups.push(Followup {
                    role,
                    text: text.to_string(),
                    extra: Extra::new(),
                });
            }
            other => return Err(other.unexpected().into()),
        }
    }
    if lint && no_checks.is_some() {
        return Err(usage("`--lint`와 `--no-checks`는 함께 쓰지 않는다."));
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let caller = ctx.caller()?;
    let actor = &caller.actor;
    let git = GitCli::cli(repo.root.clone());
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();

    // R-01
    if actor.sub {
        return Err(CliError::Refused(vec![refusal(
            "R-01",
            &["sub"],
            "`fullops done` 없이 preamble의 `worker_done`을 보낸다",
            2,
        )]));
    }
    let role = match &actor.seat {
        Seat::Role { id, .. } => Some(id.clone()),
        Seat::Lead if actor.direct_dev => config.primary_role.clone(),
        _ => None,
    };
    let Some(role) = role else {
        return Err(CliError::Refused(vec![refusal(
            "R-01",
            &["seat"],
            // 배정이 묶인 세션은 옮겨 갈 역할 워크트리가 없다. 정산은 `worker_done`이 한다
            match actor.dispatch {
                Some(_) => "`fullops done` 없이 preamble의 `worker_done`을 바로 보낸다",
                None => "배정받은 역할 워크트리에서 실행한다",
            },
            2,
        )]));
    };
    // 기본 브랜치에서 직접 한 일이면 검사하느라 떼어 둔 커밋을 자기 것으로 보고하지 않는다
    let _base = super::merge::base_lock(ctx)?;
    let direct = actor.direct_dev;
    let design = config
        .roles
        .get(&role)
        .is_some_and(|r| r.kind == RoleKind::Design);

    // 이 과제의 키: 묶인 dispatch → 자기 인박스 → 이미 남긴 완료 기록 커밋
    // 읽지 못한 인박스를 '없음'으로 내리면 R-04·R-06을 건너뛴다. 실패 보고만 그대로 보낸다
    let inbox = match fullops_store::read_inbox(repo, &role) {
        Known::Yes(inbox) => inbox,
        Known::Unknown(_) if failed.is_some() => None,
        Known::Unknown(_) => {
            return Err(CliError::Refused(vec![refusal(
                "R-04",
                &["syntax", role.as_str()],
                "front matter의 `key`·`role`·`goal`·`base`·`route`·`from`·`round`·`budget`·`test_level`·`parallel`을 `fullops task new`가 쓴 형식으로 되돌리고 커밋한다",
                2,
            )]));
        }
    };
    // dev 직접 작업은 완료 기록 뒤에 커밋을 보탤 수 있다: 아직 병합되지 않은 그 과제의 완료 기록이 있으면 이어 받는다
    let open_direct = |key: &TaskKey| {
        state
            .completions
            .iter()
            .any(|c| c.direct && c.landed_at.is_none() && c.key.as_ref() == Some(key))
    };
    let at_head = logged(repo, 1)
        .filter(|(_, r)| r == &role)
        .map(|(key, _)| key);
    let later = at_head.is_none() && inbox.is_none() && direct;
    let record = at_head.or_else(|| {
        later
            .then(|| logged(repo, 50))
            .flatten()
            .filter(|(key, r)| r == &role && open_direct(key))
            .map(|(key, _)| key)
    });
    let bound = actor.dispatch.as_ref().and_then(|id| state.dispatch(id));
    let key = bound
        .map(|d| d.key.clone())
        .or(inbox.as_ref().map(|i| i.key.clone()))
        .or(record.clone());
    let Some(key) = key else {
        ctx.print("보낼 완료 보고가 없다.", json!({ "body": null }));
        return Ok(EXIT_OK);
    };
    // 대상 dispatch는 한 번 정하고 R-11과 R-08이 같은 값을 쓴다
    let target = bound.or_else(|| dispatch_here(&state, repo, &key)).cloned();
    // 인박스가 이미 옮겨졌으면 R-06까지는 끝난 것이다
    // 완료 기록 뒤에 커밋을 보탰으면 그 변경도 R-03을 다시 본다
    let already = inbox.is_none() && record.as_ref() == Some(&key) && !later;
    let head = |git: &GitCli| {
        git.rev_parse("HEAD")
            .yes()
            .ok_or_else(|| CliError::External("HEAD를 읽지 못했다.".into()))
    };

    let mut refused = Vec::new();
    let mut evidence = None;
    // 이번 변경 가운데 UI 파일 수(R-12)와 시험을 뺀 UI 줄 수
    let (mut ui, mut ui_lines) = (0, 0);
    // 고치지도 까닭을 적지도 않은 산출물(R-14)
    let mut undone: Vec<String> = Vec::new();
    let mut from = None;
    // 아직 병합되지 않은 앞 과제 위에서 했으면 그 커밋. 앞 과제의 화면과 산출물을 이 과제의 것으로 세지 않는다
    let mut under: Option<Sha> = None;
    // 화면을 크게 바꿨는데 전후를 재지 않았다
    let mut unmeasured = false;
    let mut todo: Vec<String> = Vec::new();
    if failed.is_none() {
        // R-02
        let dirty = git.status(None).yes().map_or(1, |entries| entries.len());
        if dirty > 0 {
            refused.push(refusal("R-02", &[&dirty.to_string()], "커밋한다", 2));
        }
        let now_head = head(&git)?;
        // X-01과 같은 함수로 변경 범위와 lint 통과 인정을 본다(설계 6.6절)
        let mut gate = GitGate::cli(repo.root.clone());
        let anchor = caller.session.as_ref().and_then(|s| s.anchor.clone());
        let candidate = changes::start_candidate(repo, config, actor, anchor);
        if already {
            // 인박스를 옮긴 뒤에도 통과 기록이 덮는 범위를 본다(좁힌 `lint --from`을 받지 않는다)
            let base_ref = config.base_ref();
            let start = changes::start_point(&mut gate, &now_head, &base_ref, candidate).yes();
            evidence = start.and_then(|start| {
                changes::pass_covers(&mut gate, repo, &now_head, Some(&start))
                    .yes()
                    .flatten()
            });
        } else {
            // R-03
            let merged = if actor.is_lead() {
                changes::merged_in(&state, &mut |sha| super::hold::landing(&git, config, sha))
            } else {
                Vec::new()
            };
            let found = changes::changed(
                &mut gate, repo, config, actor, &now_head, candidate, &merged,
            );
            match found.yes().map(|found| (found.set.start, found.set.code)) {
                Some((start, code)) => {
                    from = Some(start.clone());
                    under = stacked_on(&git, &state, &key, &start, &now_head);
                    // 읽지 못하면 거르지 않는다
                    let since = under
                        .as_ref()
                        .and_then(|old| git.diff_names(old.as_str(), now_head.as_str()).yes());
                    let is_ui = |path: &String| {
                        let lower = path.to_ascii_lowercase();
                        UI_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
                            && code.contains(path)
                            && since.as_ref().is_none_or(|names| names.contains(path))
                    };
                    ui = code.iter().filter(|path| is_ui(path)).count();
                    if ui > 0 {
                        let own = under.as_ref().unwrap_or(&start);
                        let stats = git.numstat(own.as_str(), now_head.as_str());
                        ui_lines = stats.yes().map_or(0, |stats| {
                            let shown =
                                stats.iter().filter(|f| is_ui(&f.path) && !is_test(&f.path));
                            shown.map(|f| f.added + f.deleted).sum()
                        });
                    }
                    evidence = changes::pass_covers(&mut gate, repo, &now_head, Some(&start))
                        .yes()
                        .flatten();
                    // `--lint`: 통과 기록이 없을 때만 같은 기준으로 돌린다. 코드가 없어도(문서만 바꿔도) 돌린다
                    if lint && dirty == 0 && start != now_head && evidence.is_none() {
                        let from = ["--from", start.as_str()];
                        let args = lexopt::Parser::from_args(from);
                        let code_now = ctx.aside(|ctx| super::lint::run(ctx, args))?;
                        // 이 명령의 거절 사유는 lint의 것이 아니라 아래 규칙이다
                        let _ = (crate::usage::take_reason(), crate::usage::take_case());
                        // R-02를 다시 본다: 검사 명령이 파일을 고쳤으면 통과한 트리와 커밋이 다르다
                        let left = git.status(None).yes().map_or(1, |entries| entries.len());
                        if left > 0 {
                            refused.push(refusal(
                                "R-02",
                                &[&left.to_string()],
                                "lint가 고친 파일을 확인해 커밋하고 다시 실행한다",
                                2,
                            ));
                        }
                        if code_now != EXIT_OK && code.is_empty() {
                            refused.push(Refusal {
                                rule: "R-03",
                                reason: "lint가 통과하지 못했다(위 출력).".into(),
                                escape: "고쳐 커밋하고 다시 실행한다".into(),
                                exit: 2,
                            });
                        }
                        evidence = changes::pass_covers(&mut gate, repo, &now_head, Some(&start))
                            .yes()
                            .flatten();
                    }
                    if !code.is_empty() && evidence.is_none() && no_checks.is_none() {
                        refused.push(refusal(
                            "R-03",
                            &[&code.len().to_string()],
                            &format!("`fullops lint --from {start}`. 적용할 검사가 없으면 `--no-checks \"<사유>\"`"),
                            2,
                        ));
                    }
                }
                None => ctx.note("변경 범위를 계산하지 못해 lint 통과 기록을 확인하지 않았다."),
            }
            // 읽지 못한 본문은 빈 완료 보고로 본다(R-04가 거절한다)
            let inbox_text = inbox.as_ref().map(|_| {
                let text = fullops_store::read_text(&repo.inbox_path(&role));
                text.yes().flatten().unwrap_or_default()
            });
            if let Some(text) = &inbox_text {
                // R-04
                let mut template = report_lines(HANDOVER_TEMPLATE);
                template.extend(LEGACY_REPORT_LINES.lines());
                if !report_lines(text)
                    .iter()
                    .any(|line| !template.contains(line))
                {
                    refused.push(refusal(
                        "R-04",
                        &[],
                        "인박스의 `## 완료 보고`에 증거 링크와 남은 일(없으면 없음)을 적고 커밋한다",
                        2,
                    ));
                }
                // R-13: 할 일을 다 확인했다(체크하거나 못 한 까닭을 적었다). 양식의 자리표시 줄은 할 일이 아니다
                let stock = open_items(HANDOVER_TEMPLATE);
                let items = open_items(text);
                let left: Vec<&str> = items
                    .iter()
                    .filter(|item| !stock.contains(item))
                    .map(String::as_str)
                    .collect();
                if !left.is_empty() {
                    refused.push(refusal(
                        "R-13",
                        &left,
                        "항목마다 원래 요구와 결과를 맞춰 본다. 했으면 `- [x]`로 체크하고, 못 했으면 그 줄 끝에 `못 함: <까닭>`을 적은 뒤 커밋한다",
                        2,
                    ));
                }
                // R-12: UI를 바꾼 과제는 어느 디자인 스킬을 어느 단계에서 불렀는지 남긴다(안 썼으면 없음과 사유)
                if ui > 0
                    && !report_lines(text)
                        .iter()
                        .any(|line| line.contains("디자인 스킬:") && !template.contains(line))
                {
                    refused.push(refusal(
                        "R-12",
                        &[&ui.to_string()],
                        "`## 완료 보고`에 `디자인 스킬: <스킬>(<단계>), …` 한 줄을 적고 커밋한다(`fullops-frontend` 표). 쓰지 않았으면 `디자인 스킬: 없음(<사유>)`",
                        2,
                    ));
                }
                // R-14: 실제 바뀐 파일에서 영향받는 산출물과 지시서에 고치기로 적은 산출물을 처리했다
                let hits = from.as_ref().map(|start| {
                    let under = under.as_ref().map(Sha::as_str);
                    super::doc::sync::for_task(
                        &git,
                        start.as_str(),
                        under,
                        &text,
                        HANDOVER_TEMPLATE,
                    )
                });
                match hits {
                    Some(Ok(hits)) => {
                        let report: Vec<&str> = report_lines(&text)
                            .into_iter()
                            .filter(|line| !template.contains(line))
                            .collect();
                        undone = hits
                            .iter()
                            .filter(|h| h.sure && !h.fixed && !deliverables::excused(h, &report))
                            .map(|h| format!("{}: {}", h.label(), h.why))
                            .collect();
                    }
                    Some(Err(_)) => ctx.note("영향받는 산출물을 계산하지 못했다."),
                    None => {}
                }
                if !undone.is_empty() {
                    let require = from.as_ref().is_some_and(|start| {
                        let item = [(start.to_string(), layout::config_toml().to_string())];
                        let blob = git.show_blobs(&item).yes().and_then(|mut b| b.pop()?);
                        let toml = blob.and_then(|b| String::from_utf8(b).ok());
                        fullops_store::baseline(toml.as_deref()).require_deliverables
                    });
                    let args: Vec<&str> = undone.iter().map(String::as_str).collect();
                    let refusal = refusal(
                        "R-14",
                        &args,
                        "본문을 고친다(머리글·날짜만 바꾼 것은 치지 않는다). 고칠 것이 없으면 `## 완료 보고`에 `산출물: <ID나 파일 이름> 고칠 필요 없음 — <까닭>`을 적는다. 커밋한다",
                        2,
                    );
                    if require {
                        refused.push(refusal);
                    } else {
                        todo.push(format!("{} {}", refusal.reason, refusal.escape));
                    }
                }
                // 화면을 크게 바꾼 과제는 전후를 재어 견준다. 아직 막지 않고 알린다
                if ui_lines >= BIG_UI_LINES {
                    let record = layout::qa_report(&key).replace("report.md", "ui.json");
                    let recorded = repo.root.join(record).is_file();
                    let mut left = Vec::new();
                    if !device_written(repo) {
                        left.push(
                            "화면설계서(D04)에 레포 전체의 `쓰는 기기` 값이 없다. 적는다"
                                .to_string(),
                        );
                    }
                    if let Some(gap) = compare_gap(&report_lines(&text), &template, recorded) {
                        unmeasured = true;
                        left.push(format!(
                            "{gap}. 전후를 재거나 `화면 견주기: 못 잼(<까닭>)`을 적는다"
                        ));
                    }
                    if !left.is_empty() {
                        todo.push(format!(
                            "화면 파일을 {ui_lines}줄 바꿨는데 {}(`fullops-frontend`의 `compare.md`).",
                            left.join(". ")
                        ));
                    }
                }
            }
            // R-15: 네 칸이 있는 지시서는 확인한 명령과 결과를 검증 보고에 남긴다. 옛 양식으로 진행 중인 과제는 보지 않는다
            if let Some([_, checks, ..]) = inbox_text.as_deref().and_then(brief::boxes) {
                let file = layout::qa_report(&key);
                let report = fullops_store::read_text(&repo.root.join(&file)).yes();
                let ran = evidence.as_ref().and_then(|pass| {
                    fullops_store::read_json::<LintResult>(&repo.lint_dir().join("result.json"))
                        .yes()
                        .flatten()
                        .filter(|r| r.head == pass.head)
                });
                let ran = ran.map(|r| r.commands).unwrap_or_default();
                if !brief::has_evidence(&report.flatten().unwrap_or_default())
                    && !brief::lint_proves(&checks, evidence.is_some(), &ran)
                {
                    let now = fullops_store::now();
                    let gate = brief::evidence_gate(config.evidence_since.as_deref(), now);
                    let missing = refusal(
                        "R-15",
                        &[],
                        &format!(
                            "`{file}`에 확인한 명령과 실제 결과를 `` `<명령>` → <결과> `` 한 줄로 적고 커밋한다"
                        ),
                        2,
                    );
                    match gate {
                        Some((_, true)) => refused.push(missing),
                        Some((from, false)) => todo.push(format!(
                            "{} {}. {}부터는 막는다(R-15).",
                            missing.reason,
                            missing.escape,
                            super::task::date_of(from)
                        )),
                        None => todo.push(format!(
                            "{} {}. 이 규칙을 적용한 날(`fullops.toml`의 `evidence_since`)을 읽지 못해 막지 않는다. `fullops upgrade --verify`가 적는다(R-15).",
                            missing.reason, missing.escape
                        )),
                    }
                }
            }
            // R-11
            if let Some(d) = target.as_ref().filter(|d| state.sub_open(&d.id)) {
                let run = state
                    .runs
                    .iter()
                    .find(|r| {
                        r.closed_at.is_none()
                            && state.owns(r, &fullops_core::model::RunOwner::Dispatch(d.id.clone()))
                    })
                    .map_or("<R>".to_string(), |r| r.id.to_string());
                refused.push(refusal(
                    "R-11",
                    &[],
                    &format!("`fullops wait --run {run}`로 하위 worker의 보고를 받고, 결과를 확인해 커밋한 뒤 `fullops wait --run {run} --ack <ID> --no-wait`"),
                    2,
                ));
            }
        }
        // 막지 않는 것은 한 번에 보인다
        match todo.as_slice() {
            [] => {}
            [one] => ctx.note(one),
            all => ctx.note(&format!(
                "막지는 않지만 고칠 것이 {}가지다:\n- {}",
                all.len(),
                all.join("\n- ")
            )),
        }
        if !refused.is_empty() {
            return Err(CliError::Refused(refused));
        }
        // R-05: 알림
        let report = repo.root.join(layout::qa_report(&key));
        if let Some(text) = fullops_store::read_text(&report).yes().flatten() {
            if matches!(config.test_level, TestLevel::Minimal | TestLevel::Lite)
                && text.lines().count() > 40
            {
                ctx.note(&format!(
                    "테스트 레벨 `{}`인데 QA 보고서가 40줄을 넘는다.",
                    config.test_level
                ));
            }
            if text.contains("raw/") {
                ctx.note("QA 보고서가 `raw/`를 링크한다. `raw/`는 커밋되지 않는다.");
            }
        }
        // R-06
        if let Some(inbox) = &inbox {
            let from = layout::inbox(&role);
            let to = layout::handover_log(&key, &role, inbox.round);
            let mut message = format!("fullops: 완료 기록 {key} ({role})");
            if let Some(why) = &no_checks {
                message.push_str(&format!("\n\nlint 생략: {why}"));
            }
            let moved = git
                .mv(&from, &to)
                .and_then(|()| git.commit_only(&[from, to], &message));
            if let Err(e) = moved {
                return Err(CliError::Internal(format!(
                    "완료 기록 커밋을 만들지 못했다: {e}"
                )));
            }
        }
    }
    let sha = head(&git)?;
    let branch = match fullops_store::head(repo)? {
        HeadRef::Branch(branch) if direct => branch,
        _ => config
            .roles
            .get(&role)
            .map(|r| r.branch.clone())
            .unwrap_or_default(),
    };
    // R-07. 역할 브랜치는 로컬에 둔다: lead의 `merge`가 같은 저장소의 로컬 커밋을 병합하고, 원격 반영은 `merge`(M-09)나 사람이 한다.
    // 다른 PC의 worker를 쓰는 레포만 `[git].push_role_branch = true`로 올린다. 기본 브랜치 위의 직접 작업은 승인 전이라 올리지 않는다
    if let (Some(remote), None, true) = (&config.remote, &failed, config.push_role_branch) {
        if branch == config.base {
            ctx.note("기본 브랜치는 push하지 않았다. 승인 뒤 `fullops merge`나 사람이 올린다.");
        } else {
            git.push(remote, &format!("HEAD:refs/heads/{branch}"))?;
        }
    }
    // R-08
    // 병합이 볼 것: 이 통과가 `paths`를 어디부터 견줬는가, 그래서 건너뛴 명령이 있어 어디부터 다시 볼 것인가
    let mut scope = Extra::new();
    if evidence.is_some() {
        let proof = fullops_store::read_lint_proof(repo).yes().flatten();
        match proof.filter(|proof| evidence.as_ref() == Some(&proof.pass)) {
            Some(proof) => {
                if let Some(from) = &proof.paths_from {
                    scope.insert("paths_from".into(), from.as_str().into());
                    let recheck = proof.recheck_from().map(Sha::as_str);
                    scope.insert("recheck_from".into(), recheck.into());
                }
            }
            // 인정한 통과가 그 사이 바뀌었거나 읽히지 않는다: 모른다고 적으면 병합이 막는다
            None => drop(scope.insert("paths_from".into(), serde_json::Value::Null)),
        }
    }
    // 이번에 인정한 통과가 없으면 앞서 적은 것을 남긴다
    let rescope = |extra: &mut Extra, old: &Extra| {
        for name in ["paths_from", "recheck_from"] {
            let kept = if evidence.is_some() { &scope } else { old };
            match kept.get(name).cloned() {
                Some(value) => drop(extra.insert(name.into(), value)),
                None => drop(extra.remove(name)),
            }
        }
    };
    let reported = Reported {
        branch: branch.clone(),
        sha: sha.clone(),
        lint_head: evidence.as_ref().map(|pass| pass.head.clone()),
        followups: followups.clone(),
        at: fullops_store::now(),
        extra: Extra::new(),
    };
    let mut moved = None;
    let wrote = ctx.update_state(None, |s| {
        // 아직 병합되지 않은 같은 과제의 직접 완료 기록은 새 HEAD로 옮긴다(완료 보고는 과제당 하나다)
        let open = s.completions.iter_mut().rev().find(|c| {
            direct
                && failed.is_none()
                && c.direct
                && c.landed_at.is_none()
                && c.key.as_ref() == Some(&key)
        });
        if let Some(c) = open {
            let old = c.extra.clone();
            rescope(&mut c.extra, &old);
            if c.sha.as_ref() != Some(&sha) {
                moved = c.sha.replace(sha.clone());
                c.sha_source = Some(ShaSource::Done);
                c.received_at = fullops_store::now();
            }
        } else if direct && failed.is_none() {
            let id = MessageId::new(format!("direct:{}", sha.short(12)));
            if let Ok(id) = id
                && !s.completions.iter().any(|c| c.id == id)
            {
                s.completions.push(Completion {
                    id,
                    dispatch: None,
                    key: Some(key.clone()),
                    role: Some(role.clone()),
                    branch: Some(branch.clone()),
                    sha: Some(sha.clone()),
                    sha_source: Some(ShaSource::Done),
                    direct: true,
                    outcome: WorkOutcome::Succeeded,
                    received_at: fullops_store::now(),
                    hold: None,
                    released_hold: None,
                    landed_at: None,
                    drift: None,
                    extra: scope.clone(),
                });
            }
        }
        let found = target.as_ref().and_then(|d| s.dispatch_mut(&d.id));
        found
            .map(|d| {
                let mut new = reported;
                let old = d.reported.take().map(|r| r.extra).unwrap_or_default();
                rescope(&mut new.extra, &old);
                d.reported = Some(new);
            })
            .is_some()
    })?;
    if !wrote && !direct {
        ctx.note(messages::flow::DONE_NO_DISPATCH);
    }

    // R-09
    let follow = if followups.is_empty() {
        "없음".to_string()
    } else {
        followups
            .iter()
            .map(|f| format!("{}: {}", f.role, f.text))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let body = match (&failed, &evidence) {
        (Some(why), _) => format!("[실패] {key} | 사유: {why}"),
        (None, pass) => {
            let check = match (pass, &no_checks) {
                (Some(pass), _) => {
                    let result: Option<LintResult> =
                        fullops_store::read_json(&repo.lint_dir().join("result.json"))
                            .yes()
                            .flatten();
                    let warnings = result
                        .filter(|r| r.head == pass.head)
                        .map_or(0, |r| r.warnings);
                    format!("lint {} ERROR 0 WARNING {warnings}", pass.head.short(7))
                }
                (None, Some(why)) => format!("lint 생략({why})"),
                (None, None) => "lint 기록 없음".to_string(),
            };
            let mut body = format!(
                "[{}] {key} | 브랜치 {branch} | SHA {sha} | 검증: {check} | 후속: {follow}",
                if design { "설계" } else { "완료" }
            );
            // lead가 확인할 것은 한 칸에 모은다
            let mut asks = Vec::new();
            if !undone.is_empty() {
                let names = undone.iter().filter_map(|u| Some(u.split_once(": ")?.0));
                let names: Vec<&str> = names.collect();
                asks.push(format!("산출물 {}", names.join(", ")));
            }
            if unmeasured {
                asks.push("화면 견주기".into());
            }
            if !asks.is_empty() {
                body.push_str(&format!(" | 확인 필요: {}", asks.join("; ")));
            }
            if design {
                body.push_str(&format!(
                    " | 지시서: {}",
                    written_inboxes(repo, config, &role)
                ));
            }
            body
        }
    };
    // 이번 배정에서 묻지 않고 정한 것을 모아 한 번 알린다
    let since = target.as_ref().map_or(0, |d| d.started_at);
    let choices = state.choices.iter();
    let choices = choices.filter(|c| c.key == key && c.at >= since);
    let choices: Vec<String> = choices.map(super::decision::chosen).collect();
    let mut body = body;
    // shortcut: 본문에는 앞의 셋만 적는다, 나머지는 `decision list`에 있다
    let more = choices.len().saturating_sub(3);
    let choices = choices[..choices.len() - more].join("; ");
    let choices = match more {
        0 => choices,
        n => format!("{choices} 외 {n}건(`fullops decision list`)"),
    };
    if !choices.is_empty() {
        body.push_str(&format!(" | 묻지 않고 정한 것: {choices}"));
        if direct {
            ctx.note(&format!("묻지 않고 정한 것을 사용자에게 알린다: {choices}"));
        }
    }
    let human = match (&moved, direct) {
        (Some(old), _) => format!("완료 기록 SHA를 옮겼다: {key} ({} → {sha})", old.short(12)),
        (None, true) => format!("완료를 기록했다: {key} ({sha})"),
        (None, false) => body.clone(),
    };
    if failed.is_some() {
        ctx.note("preamble의 `worker_done` 명령에 `--outcome failed`를 쓴다.");
    }
    ctx.print(
        &human,
        json!({"key": key, "role": role, "branch": branch, "sha": sha, "reported": wrote,
               "body": if direct { None } else { Some(body) }}),
    );
    Ok(EXIT_OK)
}

/// 설계 역할이 이번 과제에서 만든 인박스 경로들(이 체크아웃의 인박스 가운데 `from`이 자기 역할인 것).
fn written_inboxes(repo: &Repo, config: &Config, role: &RoleId) -> String {
    let paths: Vec<String> = config
        .roles
        .keys()
        .filter(|other| *other != role)
        .filter(|other| {
            fullops_store::read_inbox(repo, other)
                .yes()
                .flatten()
                .is_some_and(|inbox| inbox.from == role.as_str())
        })
        .map(layout::inbox)
        .collect();
    if paths.is_empty() {
        "없음".into()
    } else {
        paths.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::{HANDOVER_TEMPLATE, compare_gap, is_device_default, open_items};

    #[test]
    fn a_device_default_is_the_whole_repo_row_with_a_known_value() {
        assert!(is_device_default("| 전체 | PC 전용 | 에이전트 | 까닭 |"));
        assert!(!is_device_default("| `/admin` | PC 전용 | 사람 | 까닭 |"));
        assert!(!is_device_default("| 전체 | <PC 전용 또는 모바일 전용> |"));
    }

    #[test]
    fn a_big_screen_change_wants_a_filled_compare_line_and_its_record() {
        // 진행 중인 지시서에 양식의 안내 줄이 남아 있어도 worker의 글로 세지 않는다
        let template = ["화면 견주기: 통과나 남음 한 줄을 적는다."];
        let gap = |line: &str, recorded| compare_gap(&[line], &template, recorded);
        assert!(compare_gap(&template, &template, true).is_some());
        assert_eq!(gap("화면 견주기: 통과, 고친 횟수 1", true), None);
        assert!(gap("화면 견주기: 통과, 고친 횟수 1", false).is_some());
        assert!(gap("화면 견주기: 남음 잘린 글(<까닭>)", true).is_some());
        for line in ["못 잼(Playwright가 없다)", "없음(이름만 바꿨다)"] {
            assert_eq!(gap(&format!("화면 견주기: {line}"), false), None);
        }
    }

    #[test]
    fn open_items_are_only_unchecked_todo_lines_without_a_reason() {
        let todo = |body: &str| open_items(&format!("## 해야 할 일과 파일 소유권\n\n{body}\n"));
        let none = Vec::<String>::new();
        assert_eq!(todo("- [ ] 가\n- [x] 나\n  - [ ] 다"), ["가", "다"]);
        assert_eq!(open_items("## 해야 할 일\r\n- [ ] 가\r\n"), ["가"]);
        // 까닭: 같은 줄이나 이어진 줄. 빈 까닭은 까닭이 아니고, 다음 항목의 까닭은 제 것이 아니다
        assert_eq!(todo("- [ ] 가 — 못 함: 권한이 없다"), none);
        assert_eq!(todo("- [ ] 가\n  이어진 줄 못 함: 권한이 없다"), none);
        assert_eq!(todo("- [ ] 가 못 함:"), ["가 못 함:"]);
        assert_eq!(todo("- [ ] 가 못 함: <까닭>"), ["가 못 함: <까닭>"]);
        assert_eq!(todo("- [ ] 가\n- [ ] 나 못 함: 까닭"), ["가"]);
        assert_eq!(todo("- [ ] 가\n- 나 못 함: 까닭"), ["가"]);
        // 절이나 목록이 없는 옛 지시서, 다른 절의 줄
        assert_eq!(open_items("# A-1\n\n- [ ] 가\n"), none);
        assert_eq!(todo("1. 가를 고친다\n- 나를 고친다\n- [ ]"), none);
        assert_eq!(todo("### 가\n\n## 완료 보고\n\n- [ ] 후속"), none);
        // 코드 블록: 안의 글과 제목은 읽지 않고, 닫힌 뒤는 다시 읽는다
        for (open, close) in [("```md", "```"), ("~~~", "~~~~"), ("  ````", "  ````")] {
            let text = format!("{open}\n- [ ] 보기\n## 제목\n{close}\n- [ ] 가");
            assert_eq!(todo(&text), ["가"], "{open}");
        }
        assert_eq!(todo("````\n```\n- [ ] 보기\n```\n- [ ] 보기\n````"), none);
        assert_eq!(todo("```x``` 한 줄\n- [ ] 가"), ["가"]);
        // 양식의 자리표시 줄 하나를 `done`이 할 일에서 뺀다
        assert_eq!(open_items(HANDOVER_TEMPLATE).len(), 1);
    }
}
