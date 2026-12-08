//! `fullops lead handover`: lead 세션 인수인계 파일(이슈 #89 제안 3). 새 lead 세션은 그 파일을 읽고 `fullops status`로 이어받는다.
//! 파일은 `<git-common-dir>/fullops/handover.md`다. 커밋하지 않고 모든 워크트리가 함께 본다.

use super::board::{self, Lane};
use super::hold::{refused, value};
use crate::assets::PLANS_MD;
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::model::{DecisionStatus, RoleId, RunOwner};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde_json::json;
use std::path::PathBuf;

const PROMISES: &str = "## 외부에 약속한 것";

pub fn path(repo: &Repo) -> PathBuf {
    repo.shared().join("handover.md")
}

/// 앞 파일의 약속 줄. `--promise`를 주지 않으면 그대로 잇는다.
fn previous_promises(text: &str) -> Vec<String> {
    let Some((_, rest)) = text.split_once(PROMISES) else {
        return Vec::new();
    };
    rest.lines()
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| l.strip_prefix("- "))
        .filter(|l| *l != "없음")
        .map(str::to_string)
        .collect()
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    let (mut verb, mut promises) = (None, Vec::new());
    while let Some(arg) = args.next()? {
        match arg {
            Long("promise") => promises.push(value(&mut args)?),
            Value(v) if verb.is_none() => verb = Some(v.string()?),
            other => return Err(other.unexpected().into()),
        }
    }
    if verb.as_deref() != Some("handover") {
        return Err(CliError::Usage(
            "사용법: fullops lead handover [--promise \"<외부에 약속한 것>\"]…".into(),
        ));
    }
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let caller = ctx.caller()?;
    if !caller.actor.is_lead() {
        return Err(refused("M-01", "", &[&caller.actor.label()]));
    }
    let file = path(repo);
    if promises.is_empty() {
        let old = std::fs::read_to_string(&file).unwrap_or_default();
        promises = previous_promises(&old);
    }
    let state = fullops_store::read_state(repo).yes().unwrap_or_default();
    let plan = fullops_store::read_plan(repo, PLANS_MD)
        .yes()
        .unwrap_or_default();
    let accepted = |c: &fullops_core::model::Completion| match (&c.key, &c.sha) {
        (Some(key), Some(sha)) => {
            super::review::accepted(&repo.review_dir(key, sha)).is_some_and(|a| &a.head == sha)
        }
        _ => false,
    };
    let rows = board::rows(&state, &plan, &accepted);
    let line = |r: &board::Row| {
        format!(
            "- {} | {} | {}",
            r.key,
            r.role.as_ref().map_or("-", RoleId::as_str),
            r.detail
        )
    };
    let section = |out: &mut Vec<String>, title: &str, lines: Vec<String>| {
        out.push(String::new());
        out.push(format!("## {title}"));
        if lines.is_empty() {
            out.push("- 없음".into());
        }
        out.extend(lines);
    };
    let lane =
        |lane: Lane| -> Vec<String> { rows.iter().filter(|r| r.lane == lane).map(line).collect() };
    let now = fullops_store::now();
    let mut out = vec![
        "# lead 인수인계".to_string(),
        String::new(),
        format!("쓴 시각(유닉스 초): {now}. `fullops lead handover`가 썼다."),
        "새 lead 세션은 이 파일을 읽고 `fullops status`를 실행한 뒤 아래 열린 Run을 `fullops wait --run <R>`로 이어받는다. 최신 상태는 `fullops status --summary`다.".into(),
    ];
    section(&mut out, "진행 중 과제와 담당", lane(Lane::Working));
    section(&mut out, "리뷰", lane(Lane::Review));
    let mut merge = lane(Lane::Merge);
    if let Some(g) = &state.merge_gate {
        merge.push(format!(
            "- 레포 전체 병합 보류: {} (담당 {}, 재개 조건 {}). 해제는 `fullops resume --all --merge`",
            g.reason, g.owner, g.resume
        ));
    }
    let jobs = super::merge_jobs::jobs(repo);
    merge.extend(
        jobs.iter()
            .filter(|j| j.finished_at.is_none())
            .map(|j| format!("- {}", super::merge_jobs::job_line(j))),
    );
    section(&mut out, "병합 대기", merge);
    section(&mut out, "배포 대기", lane(Lane::Deploy));
    let mut decisions: Vec<String> = state
        .decisions
        .iter()
        .filter(|d| d.status == DecisionStatus::Open)
        .map(|d| {
            let options = match d.options.is_empty() {
                true => String::new(),
                false => format!(" 선택지: {}", d.options.join(" / ")),
            };
            format!("- 결정 {}: {}{options}", d.id, d.question)
        })
        .collect();
    decisions.extend(
        rows.iter()
            .filter(|r| r.lane == Lane::Decision && !r.detail.starts_with('D'))
            .map(line),
    );
    section(&mut out, "사용자 결정 대기", decisions);
    section(
        &mut out,
        PROMISES.trim_start_matches("## "),
        promises.iter().map(|p| format!("- {p}")).collect(),
    );
    let keys = fullops_store::archive_keys(repo).yes().unwrap_or_default();
    let ready = fullops_core::ready(&plan, &state, &keys, &|role| repo.inbox_path(role).exists());
    section(
        &mut out,
        "준비된 행",
        ready.iter().map(|k| format!("- {k}")).collect(),
    );
    let runs: Vec<String> = state
        .runs
        .iter()
        .filter(|r| r.closed_at.is_none() && r.owner == RunOwner::Lead)
        .map(|r| {
            let unacked: Vec<&str> = state
                .messages
                .iter()
                .filter(|m| m.run == r.id && m.acked_at.is_none())
                .map(|m| m.id.as_str())
                .collect();
            match unacked.is_empty() {
                true => format!("- {}", r.id),
                false => format!("- {} | 처리하지 않은 메시지: {}", r.id, unacked.join(", ")),
            }
        })
        .collect();
    section(&mut out, "열린 Run", runs);
    let idle: Vec<String> = board::idle(&state, config)
        .iter()
        .map(|i| format!("- {}", i.role))
        .collect();
    section(&mut out, "놀고 있는 역할", idle);
    out.push(String::new());
    fullops_store::write_atomic(&file, out.join("\n").as_bytes())?;
    ctx.print(
        &format!(
            "인수인계 파일을 썼습니다: {}. 새 lead 세션에 이 파일을 읽고 `fullops status`로 이어받게 합니다.",
            file.display()
        ),
        json!({ "path": file, "promises": promises, "tasks": rows.len() }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    #[test]
    fn promises_carry_over() {
        let text =
            "# x\n\n## 외부에 약속한 것\n- 금요일까지 A-1 배포\n- 없음\n\n## 준비된 행\n- B-1\n";
        assert_eq!(super::previous_promises(text), vec!["금요일까지 A-1 배포"]);
    }
}
