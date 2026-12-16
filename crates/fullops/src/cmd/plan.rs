//! `fullops plan list|ready|check|add|set|compact`: 대기 목록 읽기와 편집(설계 8.13절). 표의 다른 부분은 건드리지 않고 커밋하지 않는다.

use super::dispatch::{usage, value};
use crate::assets::PLANS_MD;
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::model::{PlanStatus, RoleId, TaskKey};
use lexopt::prelude::*;
use serde_json::json;

/// 표 줄의 칸들(바이트 범위). `\|`는 구분자가 아니다. `|`로 시작하지 않으면 표 줄이 아니다.
fn cell_ranges(line: &str) -> Option<Vec<(usize, usize)>> {
    // 파일 머리의 BOM은 공백처럼 넘긴다
    let blank = |c: char| c.is_whitespace() || c == '\u{feff}';
    let lead = line.len() - line.trim_start_matches(blank).len();
    if !line[lead..].starts_with('|') {
        return None;
    }
    let (mut out, mut start, mut escaped) = (Vec::new(), lead + 1, false);
    for (at, c) in line.char_indices().skip_while(|(at, _)| *at <= lead) {
        match c {
            '|' if !escaped => {
                out.push((start, at));
                start = at + 1;
            }
            _ => {}
        }
        escaped = c == '\\' && !escaped;
    }
    if !line[start..].trim().is_empty() {
        // 줄 끝 표기는 칸에 넣지 않는다
        out.push((start, line.trim_end_matches(['\r', '\n']).len()));
    }
    Some(out)
}

fn is_separator(line: &str) -> bool {
    cell_ranges(line).is_some_and(|cells| {
        !cells.is_empty()
            && cells.iter().all(|(a, b)| {
                let cell = &line[*a..*b];
                cell.contains('-') && cell.chars().all(|c| matches!(c, '-' | ':' | ' ' | '\t'))
            })
    })
}

/// 과제 표의 열 자리(설계 6.1.2절): 키, 상태, 목표, 담당, 원천 순으로 처음 맞는 칸이다.
struct Columns {
    count: usize,
    key: usize,
    status: usize,
    goal: Option<usize>,
    role: Option<usize>,
    source: Option<usize>,
}

fn columns(header: &str, separator: &str) -> Option<Columns> {
    if !is_separator(separator) {
        return None;
    }
    let heads: Vec<&str> = cell_ranges(header)?
        .iter()
        .map(|(a, b)| &header[*a..*b])
        .collect();
    let mut taken = Vec::new();
    let mut find = |words: &[&str]| {
        let at = (0..heads.len())
            .find(|i| !taken.contains(i) && words.iter().any(|w| heads[*i].contains(w)))?;
        taken.push(at);
        Some(at)
    };
    let key = find(&["과제", "키"])?;
    let status = find(&["상태"])?;
    Some(Columns {
        count: heads.len(),
        key,
        status,
        goal: find(&["목표", "결과", "다음", "내용"]),
        role: find(&["담당", "책임"]),
        source: find(&["지시서", "원천"]),
    })
}

/// 과제 표들: (열 자리, 마지막 표 줄의 번호). 코드 펜스 안은 읽지 않는다.
fn tables(lines: &[&str]) -> Vec<(Columns, usize)> {
    let mut fenced = false;
    let visible: Vec<&str> = lines
        .iter()
        .map(|line| {
            let fence = line.trim_start().starts_with("```");
            let skip = fenced || fence;
            fenced ^= fence;
            if skip { "" } else { line }
        })
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < visible.len() {
        let Some(cols) = columns(visible[i], visible[i + 1]) else {
            i += 1;
            continue;
        };
        i += 2;
        while visible
            .get(i)
            .is_some_and(|line| cell_ranges(line).is_some())
        {
            i += 1;
        }
        out.push((cols, i - 1));
    }
    out
}

fn cell_text(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// 줄 끝 표기(`\r\n`·`\n`)를 그대로 둔 줄들. 고치지 않는 줄은 바이트가 바뀌지 않는다.
fn split_lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

/// 마지막 과제 표 끝에 행 하나를 더한 줄들. 과제 표가 없으면 `None`이다. `merge`의 정리 과제 행도 이것으로 더한다.
pub(super) fn add_row(
    text: &str,
    key: &TaskKey,
    role: &str,
    goal: &str,
    source: &str,
    status: &str,
) -> Option<Vec<String>> {
    let mut lines = split_lines(text);
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (cols, last) = tables(&refs).pop()?;
    let mut cells = vec![String::new(); cols.count];
    let mut put = |at: Option<usize>, text: &str| {
        if let Some(cell) = at.and_then(|at| cells.get_mut(at)) {
            *cell = cell_text(text);
        }
    };
    put(Some(cols.key), key.as_str());
    put(Some(cols.status), status);
    put(cols.goal, goal);
    put(cols.role, role);
    put(cols.source, source);
    // 새 행은 파일의 줄 끝 표기를 따른다. 표 마지막 줄이 줄바꿈 없이 끝나면 줄바꿈을 그 줄에 붙인다
    let row = format!("| {} |", cells.join(" | "));
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    match lines.get_mut(last) {
        Some(line) if !line.ends_with('\n') => {
            line.push_str(eol);
            lines.insert(last + 1, row);
        }
        _ => lines.insert(last + 1, format!("{row}{eol}")),
    }
    Some(lines)
}

fn write_plan(ctx: &Ctx, lines: &[String]) -> Result<(), CliError> {
    Ok(fullops_store::write_atomic(
        &ctx.repo()?.plan_path(),
        lines.concat().as_bytes(),
    )?)
}

fn status_text(status: &PlanStatus) -> String {
    match status {
        PlanStatus::Ready => "대기".into(),
        PlanStatus::WaitHuman(what) => format!("대기({what})"),
        PlanStatus::Held(why) => format!("보류({why})"),
        PlanStatus::Other(text) => text.clone(),
    }
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let repo = ctx.repo()?;
    let sub = match args.next()? {
        Some(Value(v)) => v.string()?,
        _ => {
            return Err(usage(
                "사용법: fullops plan list|ready|check|add|set|compact",
            ));
        }
    };
    let text = fullops_store::read_text(&repo.plan_path())
        .yes()
        .flatten()
        .unwrap_or_default();
    let plan = fullops_core::parse_plan(&text, PLANS_MD);
    match sub.as_str() {
        "list" => {
            let rows: Vec<_> = plan
                .rows
                .iter()
                .map(|r| json!({"key": r.key, "goal": r.goal, "role": r.role, "status": status_text(&r.status),
                                "after": r.after, "source": r.source, "line": r.line}))
                .collect();
            let human: Vec<String> = plan
                .rows
                .iter()
                .map(|r| {
                    format!(
                        "{} | {} | {} | {}",
                        r.key,
                        r.role.as_ref().map_or("-", RoleId::as_str),
                        status_text(&r.status),
                        r.goal
                    )
                })
                .collect();
            ctx.print(&human.join("\n"), json!({ "rows": rows }));
        }
        "ready" => {
            let state = fullops_store::read_state(repo).yes().unwrap_or_default();
            let archive = fullops_store::archive_keys(repo).yes().unwrap_or_default();
            let ready = fullops_core::ready(&plan, &state, &archive, &|role| {
                repo.inbox_path(role).exists()
            });
            let human: Vec<&str> = ready.iter().map(TaskKey::as_str).collect();
            ctx.print(&human.join("\n"), json!({ "ready": ready }));
        }
        "check" => {
            let human: Vec<String> = plan
                .parse_errors
                .iter()
                .map(|line| format!("PLANS.md {line}번 줄: 과제 키가 문법에 맞지 않는다"))
                .collect();
            ctx.print(&human.join("\n"), json!({ "errors": plan.parse_errors }));
        }
        "add" => {
            let (mut key, mut role, mut goal, mut source, mut after, mut status) =
                (None, None, None, None, None, None);
            while let Some(arg) = args.next()? {
                match arg {
                    Value(v) if key.is_none() => key = Some(v.string()?),
                    Long("role") => role = Some(value(&mut args)?),
                    Long("goal") => goal = Some(value(&mut args)?),
                    Long("source") => source = Some(value(&mut args)?),
                    Long("after") => after = Some(value(&mut args)?),
                    Long("status") => status = Some(value(&mut args)?),
                    other => return Err(other.unexpected().into()),
                }
            }
            let form = "사용법: fullops plan add <KEY> --role <R> --goal \"…\" --source \"…\" [--after K,…] [--status \"…\"]";
            let (Some(key), Some(role), Some(goal), Some(source)) = (key, role, goal, source)
            else {
                return Err(usage(form));
            };
            let key = TaskKey::new(key).map_err(|e| usage(e.to_string()))?;
            if plan.rows.iter().any(|r| r.key == key) {
                return Err(usage(format!(
                    "PLANS.md에 이미 `{key}` 행이 있다. 상태는 `fullops plan set {key} --status \"<상태 칸 글>\"`로 바꾼다."
                )));
            }
            let mut status = status.unwrap_or_else(|| "대기".into());
            if let Some(after) = after {
                status.push_str(&format!(
                    " 선행: {}",
                    after
                        .replace(',', ", ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
            }
            let lines = add_row(&text, &key, &role, &goal, &source, &status).ok_or_else(|| {
                usage("PLANS.md에 과제 표가 없다. `과제 키`와 `상태` 열이 있는 표를 먼저 둔다.")
            })?;
            write_plan(ctx, &lines)?;
            ctx.print(
                &format!("PLANS.md에 `{key}` 행을 더했다."),
                json!({ "key": key }),
            );
        }
        "set" => {
            let form = "사용법: fullops plan set <KEY> \"<상태 칸 글>\" (또는 --status \"<상태 칸 글>\") [--role <역할>]";
            // 상태는 위치 인자나 `plan add`와 같은 `--status`로 받는다. 담당은 `--role`이다
            let (mut key, mut status, mut role) = (None, None, None);
            while let Some(arg) = args.next()? {
                match arg {
                    Long("status") if status.is_none() => status = Some(args.value()?.string()?),
                    Long("role") if role.is_none() => role = Some(args.value()?.string()?),
                    Value(v) if key.is_none() => key = Some(v.string()?),
                    Value(v) if status.is_none() => status = Some(v.string()?),
                    _ => return Err(usage(form)),
                }
            }
            let Some(key) = key.filter(|_| status.is_some() || role.is_some()) else {
                return Err(usage(form));
            };
            let Some(row) = plan.rows.iter().find(|r| r.key.as_str() == key) else {
                return Err(usage(format!("PLANS.md에 `{key}` 행이 없다.")));
            };
            let mut lines = split_lines(&text);
            let at = (row.line as usize).saturating_sub(1);
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            let cols = tables(&refs)
                .into_iter()
                .find(|(_, last)| at <= *last)
                .map(|(cols, _)| cols);
            let ranges = cols
                .zip(lines.get(at))
                .and_then(|(cols, line)| Some((cols, cell_ranges(line)?)));
            let (Some((cols, ranges)), Some(line)) = (ranges, lines.get_mut(at)) else {
                return Err(CliError::Internal(format!(
                    "`{key}` 행의 칸을 찾지 못했다."
                )));
            };
            let mut edits = Vec::new();
            if let Some(status) = &status {
                edits.push((cols.status, status.as_str(), "상태"));
            }
            if let Some(role) = &role {
                let Some(at) = cols.role else {
                    return Err(usage("PLANS.md 표에 담당 칸이 없다."));
                };
                edits.push((at, role.as_str(), "담당"));
            }
            // 뒤 칸부터 바꿔야 앞 칸의 자리가 그대로다
            edits.sort_by_key(|(at, _, _)| std::cmp::Reverse(*at));
            for (at, text, what) in &edits {
                let Some(&(a, b)) = ranges.get(*at) else {
                    return Err(CliError::Internal(format!(
                        "`{key}` 행의 {what} 칸을 찾지 못했다."
                    )));
                };
                line.replace_range(a..b, &format!(" {} ", cell_text(text)));
            }
            write_plan(ctx, &lines)?;
            let said: Vec<String> = edits
                .iter()
                .rev()
                .map(|(_, t, w)| format!("{w} {t}"))
                .collect();
            ctx.print(
                &format!("`{key}`의 {}로 바꿨다", said.join(", ")),
                json!({"key": key, "status": status, "role": role}),
            );
        }
        "compact" => return compact(ctx, args, &text, &plan),
        other => return Err(usage(format!("모르는 하위 명령이다: plan {other}"))),
    }
    Ok(EXIT_OK)
}

/// compact 전후로 같아야 하는 것: 준비된 행, 과제별 자리(`status --summary`), 글 출력에서 접는 과제, 위임 범위.
fn view(
    repo: &fullops_store::Repo,
    plan: &fullops_core::model::Plan,
    state: &fullops_core::model::State,
    tasks: &[fullops_core::model::StatusTask],
) -> (
    Vec<TaskKey>,
    Vec<super::board::Row>,
    Vec<TaskKey>,
    Vec<String>,
) {
    let archive = fullops_store::archive_keys(repo).yes().unwrap_or_default();
    let ready = fullops_core::ready(plan, state, &archive, &|role| {
        repo.inbox_path(role).exists()
    });
    let accepted = |c: &fullops_core::model::Completion| match (&c.key, &c.sha) {
        (Some(key), Some(sha)) => {
            super::review::accepted(&repo.review_dir(key, sha)).is_some_and(|a| &a.head == sha)
        }
        _ => false,
    };
    let board = super::board::rows(state, plan, &accepted);
    let folded = tasks
        .iter()
        .filter(|t| super::status::folded(plan, state, t))
        .map(|t| t.key.clone())
        .collect();
    (ready, board, folded, plan.delegation.clone())
}

/// `fullops plan compact [--days N] [--dry-run]`(#162): 끝난 기록을 `.fullops/archive/plans/<날짜>.md`로 옮긴다. 커밋하지 않는다.
fn compact(
    ctx: &Ctx,
    mut args: lexopt::Parser,
    text: &str,
    plan: &fullops_core::model::Plan,
) -> Result<u8, CliError> {
    let (mut days, mut dry) = (14_i64, false);
    while let Some(arg) = args.next()? {
        match arg {
            Long("dry-run") => dry = true,
            Long("days") => {
                days = value(&mut args)?
                    .parse()
                    .ok()
                    .filter(|d| *d >= 0)
                    .ok_or_else(|| usage("--days는 0 이상의 정수다."))?
            }
            _ => return Err(usage("사용법: fullops plan compact [--days N] [--dry-run]")),
        }
    }
    let repo = ctx.repo()?;
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let tasks = fullops_store::read_json::<fullops_core::model::Status>(&repo.status_path())
        .yes()
        .flatten()
        .map(|s| s.tasks)
        .unwrap_or_default();
    let landed = fullops_store::archive_keys(repo).yes().unwrap_or_default();
    let before = view(repo, plan, &state, &tasks);
    // 지금 자리(준비·진행·리뷰·병합·배포·결정)가 있거나 접히는 과제의 행은 남긴다
    let mut keep: std::collections::BTreeSet<TaskKey> = before.0.iter().cloned().collect();
    keep.extend(before.1.iter().map(|r| r.key.clone()));
    keep.extend(before.2.iter().cloned());
    let offset = super::task::local_offset(&repo.root);
    let now = fullops_store::now() + offset;
    let cutoff = super::task::date_of(now - days * 86_400);
    let picked = fullops_core::plan::compact(
        text,
        plan,
        &|k| keep.contains(k),
        &|k| landed.contains(k),
        &cutoff,
    );
    let lines = split_lines(text);
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let moved: std::collections::BTreeSet<usize> = picked
        .rows
        .iter()
        .chain(&picked.assigned)
        .chain(&picked.followups)
        .copied()
        .collect();
    let rest: Vec<String> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !moved.contains(i))
        .map(|(_, l)| l.clone())
        .collect();
    let after_text = rest.concat();
    let after = view(
        repo,
        &fullops_core::parse_plan(&after_text, PLANS_MD),
        &state,
        &tasks,
    );
    if after != before {
        return Err(CliError::Internal(
            "옮기기 전후로 준비된 행·status 결과가 달라 아무것도 쓰지 않았다.".into(),
        ));
    }
    let keys: Vec<String> = plan
        .rows
        .iter()
        .filter(|r| picked.rows.contains(&(r.line as usize - 1)))
        .map(|r| r.key.to_string())
        .collect();
    let date = super::task::date_of(now);
    let target = repo
        .root
        .join(fullops_core::layout::archive_dir())
        .join("plans")
        .join(format!("{date}.md"));
    let summary = format!(
        "과제 행 {}개, 배정 기록 {}줄, 후속 요청 {}줄. PLANS.md {}줄 → {}줄",
        picked.rows.len(),
        picked.assigned.len(),
        picked.followups.len(),
        lines.len(),
        rest.len()
    );
    let data = json!({"rows": keys, "assigned": picked.assigned.len(), "followups": picked.followups.len(),
                      "lines_before": lines.len(), "lines_after": rest.len(), "dry_run": dry,
                      "archive": fullops_core::layout::archive_dir().to_string() + "/plans/" + &date + ".md"});
    if dry || moved.is_empty() {
        let head = if moved.is_empty() {
            "옮길 기록이 없다"
        } else {
            "옮길 것(--dry-run)"
        };
        let rows = if keys.is_empty() {
            String::new()
        } else {
            format!("\n행: {}", keys.join(", "))
        };
        ctx.print(&format!("{head}: {summary}{rows}"), data);
        return Ok(EXIT_OK);
    }
    // 보관 글: 과제 행은 자기 표의 머리·구분선 아래에 둔다
    let eol = |l: &str| format!("{}\n", l.trim_end_matches(['\r', '\n']));
    let mut out = format!("\n## {} plan compact\n", super::merge::stamp(now));
    let mut header = None;
    for &i in &picked.rows {
        let top = (0..i)
            .rev()
            .take_while(|&j| cell_ranges(refs[j]).is_some())
            .last()
            .unwrap_or(i);
        if header != Some(top) {
            out.push_str(&format!("\n{}{}", eol(refs[top]), eol(refs[top + 1])));
            header = Some(top);
        }
        out.push_str(&eol(refs[i]));
    }
    for (title, list) in [
        (fullops_core::plan::ASSIGNED, &picked.assigned),
        (fullops_core::plan::FOLLOWUPS, &picked.followups),
    ] {
        if !list.is_empty() {
            out.push_str(&format!("\n#{title}\n\n"));
            out.extend(list.iter().map(|&i| eol(refs[i])));
        }
    }
    let old = std::fs::read_to_string(&target).unwrap_or_else(|_| "# PLANS.md 보관\n".into());
    std::fs::create_dir_all(target.parent().unwrap_or(&repo.root))?;
    fullops_store::write_atomic(&target, format!("{old}{out}").as_bytes())?;
    write_plan(ctx, &rest)?;
    ctx.print(
        &format!(
            "옮겼다: {summary}. 보관: {}. 커밋은 하지 않았다.",
            data["archive"].as_str().unwrap_or_default()
        ),
        data,
    );
    Ok(EXIT_OK)
}
