//! `fullops rsi`: RSI 모드(정규화된 재귀적 자기개선 루프)의 결정적 부분(설계 8.16절).
//! 관찰·브레이크·레저·범위 검사만 한다. 후보 고르기와 구현은 LLM(스킬 `fullops-rsi`)과 기존 lead 흐름이 한다. `state.json`은 읽기만 한다.
//! 레저는 `<git-common-dir>/fullops/rsi/ledger.jsonl`(덧붙이기만 하는 사건 줄)이다. 모든 워크트리가 함께 보고 커밋하지 않는다.

use super::board;
use super::hold::value;
use crate::assets::{PLANS_MD, RSI_CYCLE_TEMPLATE};
use crate::cli::{CliError, Ctx, EXIT_ERROR, EXIT_OK, EXIT_REFUSED};
use fullops_core::config::{RsiAutonomy, RsiConfig};
use fullops_core::frontmatter::{FmValue, parse_front_matter};
use fullops_core::model::{
    ArchiveLine, ArchivedTask, Completion, Config, MessageId, Purpose, RunOwner, State, TaskKey,
    WorkOutcome,
};
use fullops_core::review::{ReviewResult, globs};
use fullops_core::rules::{RULES, Strength};
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use lexopt::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

mod brake;
mod dream;
mod landing;
mod ledger;
mod record;
mod scope;
mod score;
mod signals;
mod tasks;
mod track;
mod view;

use brake::*;
use dream::*;
use landing::*;
pub(super) use landing::{already_landed, names};
use ledger::*;
pub(super) use record::land_waiting;
use record::*;
use scope::*;
pub(super) use scope::{agent_task, merge_gate, stand_in};
use signals::*;
use tasks::*;
pub(super) use track::landed_time;
use track::*;
use view::*;

const DAY: i64 = 86_400;
/// 신호를 세는 창.
const WINDOW: i64 = 14 * DAY;
/// 판정의 기준 창: 넘기기 전 28일. 구현 기간의 사건을 빼고, 후보를 고른 14일 창보다 길게 잡아 평균 회귀를 줄인다.
const BASELINE: i64 = 2 * WINDOW;
/// 병합 뒤 판정까지 기다리는 최소 시간.
const JUDGE_AFTER: i64 = 7 * DAY;
/// 비용 규칙 ΔC ≤ β0 + β1·ΔS의 계수. β0는 RRSI 값이다. β1은 보정하지 않은 값이다(ΔS가 한 신호의 상대 감소율이라 RRSI의 β1과 단위가 다르다).
const BETA0: f64 = 0.10;
const BETA1: f64 = 1.0;
/// 사용량 파일은 60일만 남는다. 그만큼 읽는다.
const READ_BACK: i64 = 60 * DAY;
/// 규칙 프루닝 후보를 내려면 사용량 기록이 4창 넘게 쌓여야 한다.
const PRUNE_AFTER: i64 = 4 * WINDOW;
/// 이보다 오래 닫지 못한 과제는 드리밍이 닫을 후보로 표시한다(사용량 기록 60일이 지나기 전).
const STALE: i64 = 45 * DAY;
/// 교훈 색인의 줄 수. 넘치면 근거가 적고 오래된 것부터 보관으로 내린다.
const LESSON_MAX: usize = 12;
const LESSON_CHARS: usize = 200;
/// 같은 가설·교훈으로 보는 글자 2-gram 자카드 유사도.
const SIMILAR: f64 = 0.6;
const SHOW: usize = 8;
const PRUNE_SHOW: usize = 3;
/// 최근 닫힌 과제가 이만큼 모두 채택되지 않았으면 정체로 보고 아직 건드리지 않은 구성요소를 먼저 낸다.
const STALL: usize = 3;
const KINDS: &[&str] = &["improve", "feature", "prune"];
/// fullops 업스트림 제안: 원인이 실행본에 내장된 자산이라 이 레포에서 고칠 수 없다. lead에게 넘기지 않는다.
const UPSTREAM: &str = "upstream";
/// 레포에 사본이 있어도 실행본이 내장한 글만 쓰는 자산(`.fullops/` 기준). `task new`는 내장 지시서 양식으로 인박스를 만든다.
const EMBEDDED: &[&str] = &["templates/handover.md"];
/// 연속 실패로 세는 닫힘.
const FAILED: &[&str] = &["rejected", "no_effect", "regressed", "refuted"];
const CLOSED: &[&str] = &[
    "adopted",
    "rejected",
    "no_effect",
    "regressed",
    "refuted",
    "dropped",
    "reverted",
];
/// 이 상태의 과제가 있으면 같은 신호를 다시 후보로 내지 않는다(rejected·dropped는 다시 낼 수 있다).
const HOLDS_SIGNAL: &[&str] = &[
    "proposed",
    "started",
    "adopted",
    "no_effect",
    "regressed",
    "refuted",
    "reverted",
];
/// 외부 요인(사용 한도·크레딧·끊김)이라 하네스를 고쳐도 줄지 않는 재배정 원인.
const EXTERNAL_REASONS: &[&str] = &["limit", "credit", "lost"];

/// RSI가 바꿀 수 없는 경로(가변 하네스는 자기 권한 경계·채점기·감사 기록을 제어하지 않는다). 바꾸려면 사람 승인이다.
const PROTECTED: &[&str] = &[
    "**/fullops.toml",
    ".fullops/config/**",
    ".fullops/tasks/*/reviews/**",
    ".claude/settings*.json",
    "**/CODEOWNERS",
    ".github/**",
    ".gitlab-ci.yml",
    ".circleci/**",
    "**/Jenkinsfile",
    "crates/fullops-core/src/rules/**",
    // T-17·T-18이 명령을 가리는 셸 분류기
    "crates/fullops-core/src/shell.rs",
    "crates/fullops-core/src/shell/**",
    "crates/fullops/src/cmd/rsi.rs",
    "crates/fullops/src/cmd/rsi/**",
    // 판정이 세는 사용량 기록기와 범위 검사를 강제하는 병합 게이트
    "crates/fullops/src/usage.rs",
    "crates/fullops/src/cmd/merge.rs",
    // 사람 입력을 적고 승인을 확인하는 코드
    "crates/fullops/src/hook/**",
    "crates/fullops/src/cmd/decision.rs",
    "crates/fullops/src/approval.rs",
    // 사람 턴의 기록을 읽고 쓰는 코드, 리뷰 면제의 사람 확인, hook 등록 파일을 만드는 코드
    "crates/fullops-store/src/turns.rs",
    "crates/fullops/src/cmd/review.rs",
    "xtask/src/dist.rs",
    "plugin/skills/fullops-rsi/**",
    // 점수의 잣대와 옛 점수
    score::RUBRIC,
    score::SEEDS,
    // 세는 지표의 스크립트(기준표의 `how`가 부르는 것은 이 이름으로 둔다)
    "**/rsi_score*",
];
/// 시험. 새로 더하는 것은 되고, 있는 것을 고치거나 지우면 안 된다.
const TESTS: &[&str] = &[
    "**/tests/**",
    "**/test/**",
    "**/__tests__/**",
    "**/*_test.*",
    "**/*.test.*",
    "**/*.spec.*",
    "**/test_*.py",
    "scenarios/**",
];
/// 규칙·지침 문서. 누출 검사와 복잡도 예산을 본다.
const GUIDES: &[&str] = &[
    ".fullops/guide/**",
    "plugin/skills/**",
    "**/SKILL.md",
    "**/AGENTS.md",
    "**/CLAUDE.md",
    ".claude/**/*.md",
];

// ---- 명령 ----

/// 레저의 과제를 가리키는 하위 명령.
const ID_VERBS: &[&str] = &["check", "observe", "handoff", "set", "release", "land"];

/// 사용법 오류에 붙이는 다음 할 일: 그 하위 명령의 사용법과, 레저의 ID를 채워 그대로 실행되는 읽기 명령.
/// 상태를 바꾸는 명령은 채워 주지 않는다. 잘못 적은 ID를 고쳐 실행하지도 않는다.
fn usage_hint(ctx: &Ctx, verb: Option<&str>, id: Option<&str>) -> String {
    let items = ctx.repo().map(|r| read_ledger(r).items).unwrap_or_default();
    let plain = |s: &str| {
        let s = s.chars().filter(char::is_ascii_alphanumeric);
        s.collect::<String>().to_ascii_lowercase()
    };
    // `rsi-7`·`RSI7`·`7`은 RSI-7을 뜻한 것이다
    let near = |x: &str| {
        let x = plain(x);
        let same = |i: &&Item| plain(&i.id) == x || plain(&i.id) == format!("rsi{x}");
        items.iter().find(same).map(|i| i.id.as_str())
    };
    let forms = verb.map_or(Vec::new(), |v| super::help::forms("rsi", v));
    let known = id.filter(|id| items.iter().any(|i| i.id == *id));
    let mut out = Vec::new();
    let Some(verb) = verb.filter(|_| !forms.is_empty()) else {
        let run = match verb.and_then(near) {
            Some(id) => format!("fullops rsi observe {id}"),
            None => "fullops rsi observe".into(),
        };
        out.push(format!("바로 실행: `{run}`(레저와 후보를 읽기만 한다)"));
        out.push("하위 명령 전부: `fullops help rsi`".into());
        return out.join("\n");
    };
    let form = forms.join("\n        ");
    out.push(format!(
        "사용법: {}",
        known.map_or(form.clone(), |id| form.replace("<ID>", id))
    ));
    if !ID_VERBS.contains(&verb) {
        return out.join("\n");
    }
    let reads = matches!(verb, "check" | "observe");
    match (known, id.and_then(near)) {
        (Some(id), _) if reads => out.push(format!("바로 실행: `fullops rsi {verb} {id}`")),
        (Some(_), _) => {}
        (None, Some(id)) if reads => out.push(format!("바로 실행: `fullops rsi {verb} {id}`")),
        (None, Some(id)) => out.push(format!("ID는 `{id}`로 적습니다.")),
        (None, None) => {
            if verb == "check" && id.is_some() {
                out.push(
                    "레저에 없는 과제는 범위 검사 대상이 아닙니다(병합도 이 검사로 막지 않습니다)."
                        .into(),
                );
            }
            let recent: Vec<&str> = items.iter().rev().take(5).map(|i| i.id.as_str()).collect();
            out.push(match recent.first() {
                Some(last) => format!(
                    "레저의 최근 ID: {}. 바로 실행: `fullops rsi observe {last}`",
                    recent.join(", ")
                ),
                None => "레저에 과제가 없습니다. 바로 실행: `fullops rsi observe`".into(),
            });
        }
    }
    out.join("\n")
}

pub fn run(ctx: &Ctx, args: lexopt::Parser) -> Result<u8, CliError> {
    let mut seen = (None, None);
    run_verb(ctx, args, &mut seen).map_err(|e| match e {
        CliError::Usage(why) => CliError::Usage(format!(
            "{why}\n{}",
            usage_hint(ctx, seen.0.as_deref(), seen.1.as_deref())
        )),
        other => other,
    })
}

/// `seen`에는 읽은 하위 명령과 ID를 남긴다(사용법 오류의 안내가 쓴다).
fn run_verb(
    ctx: &Ctx,
    mut args: lexopt::Parser,
    (verb, id): &mut (Option<String>, Option<String>),
) -> Result<u8, CliError> {
    let mut opts: BTreeMap<&'static str, String> = BTreeMap::new();
    let (mut myself, mut all, mut dream, mut hand) = (false, false, false, false);
    while let Some(arg) = args.next()? {
        let name = match arg {
            Long("kind") => "kind",
            Long("component") => "component",
            Long("title") => "title",
            Long("hypothesis") => "hypothesis",
            Long("done-when") => "done-when",
            Long("signal") => "signal",
            Long("status") => "status",
            Long("note") => "note",
            Long("evidence") => "evidence",
            Long("text") => "text",
            Long("decision") => "decision",
            Long("to") => "to",
            Long("minutes") => "minutes",
            Long("reason") => "reason",
            Long("why") => "why",
            Long("autonomy") => "autonomy",
            Long("summary") => "summary",
            Long("next") => "next",
            Long("end") => "end",
            Long("version") => "version",
            Long("tag") => "tag",
            Long("sha") => "sha",
            Long("metric") => "metric",
            Long("score") => "score",
            Long("rubric") => "rubric",
            Long("self") => {
                myself = true;
                continue;
            }
            Long("all") => {
                all = true;
                continue;
            }
            Long("dream") => {
                dream = true;
                continue;
            }
            Long("handoff") => {
                hand = true;
                continue;
            }
            Long("supersede") => {
                opts.insert("supersede", String::new());
                continue;
            }
            Value(v) if verb.is_none() => {
                *verb = Some(v.string()?);
                continue;
            }
            Value(v) if id.is_none() => {
                *id = Some(v.string()?);
                continue;
            }
            other => return Err(other.unexpected().into()),
        };
        opts.insert(name, value(&mut args)?);
    }
    let now = fullops_store::now();
    let lesson = id.clone();
    let id = || {
        id.clone()
            .ok_or_else(|| CliError::Usage("과제 ID가 없습니다.".into()))
    };
    // 회차의 마지막 명령에 서술 셋을 함께 주면 기록까지 한 번에 끝낸다. 명령을 돌리기 전에 셋이 다 있는지 본다
    let closes = matches!(verb.as_deref(), Some("add" | "handoff" | "set" | "lesson"))
        && ["summary", "next", "end", "score", "rubric"]
            .iter()
            .any(|k| opts.contains_key(k));
    if closes {
        narration(&opts)?;
    }
    let done = match verb.as_deref() {
        Some("gate") => gate_cmd(ctx, now),
        Some("tick") => observe_cmd(ctx, now, true, all, dream),
        Some("observe") if lesson.as_deref() == Some(score::RUBRIC_ID) => score::show_rubric(ctx),
        Some("check") if lesson.as_deref() == Some(score::RUBRIC_ID) => {
            score::rubric_cmd(ctx, now, opt(&opts, "decision"))
        }
        Some("observe") if lesson.is_some() => item_cmd(ctx, id()?),
        Some("observe") => observe_cmd(ctx, now, false, all, false),
        Some("export") => export_cmd(ctx, lesson.as_deref()),
        Some("add") if hand => add_and_handoff(ctx, now, &opts, myself),
        Some("add") => add_cmd(ctx, now, &opts),
        Some("handoff") => handoff_cmd(ctx, now, id()?, &opts, myself),
        Some("check") => check_cmd(ctx, now, id()?, &opts),
        Some("set") => set_cmd(ctx, now, id()?, &opts),
        Some("release") => release_cmd(ctx, now, id()?, &opts),
        Some("dream") => dream_cmd(ctx, now),
        Some("lesson") => lesson_cmd(ctx, now, lesson, &opts),
        Some("record") => record_cmd(ctx, now, &opts),
        Some("land") if lesson.is_some() || opts.contains_key("sha") => {
            let sha = opt(&opts, "sha")
                .ok_or_else(|| CliError::Usage("병합 커밋 `--sha`가 없습니다.".into()))?;
            land_sha_cmd(ctx, now, id()?, sha)
        }
        Some("land") => land_cmd(ctx),
        Some("pause") => pause_cmd(ctx, now, &opts),
        Some("resume") => {
            // 브레이크는 사람이 푼다: 에이전트의 도구 호출은 터미널에 붙어 있지 않다(hook이 없는 호스트와 T-17이 놓친 꼴을 여기서 막는다)
            if !std::io::stdin().is_terminal() {
                return halt(
                    ctx,
                    (
                        "human_only",
                        "`fullops rsi resume`은 사람이 터미널에서 직접 실행합니다(터미널에 붙지 않은 입력에서는 받지 않습니다).".into(),
                        None,
                    ),
                );
            }
            if let Some(mode) = opt(&opts, "autonomy") {
                return grant_cmd(ctx, now, mode);
            }
            let repo = ctx.repo()?;
            let _lock = lock(repo)?;
            let tampered = read_ledger(repo).broken.is_some();
            append(
                repo,
                &Line {
                    t: now,
                    ev: "resume".into(),
                    status: tampered.then(|| "tampered".into()),
                    ..Line::default()
                },
            )?;
            ctx.print(
                &format!(
                    "RSI 브레이크를 풀었습니다(한도 대기와 연속 실패 수를 지우고, 레저의 끊긴 사슬을 확인한 것으로 적었습니다).{}",
                    if tampered {
                        " 끊긴 레저에 있던 과제 선택 권한의 승인은 거뒀습니다. 다시 맡기려면 `fullops rsi resume --autonomy agent`로 승인합니다."
                    } else {
                        ""
                    }
                ),
                json!({ "resumed_at": now }),
            );
            Ok(EXIT_OK)
        }
        Some(other) => Err(CliError::Usage(format!("모르는 하위 명령입니다: {other}"))),
        None => Err(CliError::Usage("하위 명령이 없습니다.".into())),
    };
    if !closes {
        return done;
    }
    if !matches!(done, Ok(EXIT_OK)) {
        ctx.note("회차 기록은 적지 않았습니다. 멈춘 이유를 `--end`에 적어 `fullops rsi record`를 실행합니다.");
        return done;
    }
    // 앞 명령의 결과는 이미 stdout에 있다. 기록만 실패하면 그 까닭을 stderr에 적고 1로 끝낸다
    // (2는 앞 명령의 거절, 4는 전부 다시 실행하라는 뜻이라 쓰지 않는다)
    let why = match ctx.aside(|ctx| record_cmd(ctx, now, &opts)) {
        Ok(EXIT_OK) => return Ok(EXIT_OK),
        Ok(_) => String::new(),
        Err(e) => format!(" {}", e.message()),
    };
    ctx.note(&format!(
        "앞 명령은 적용됐고 회차 기록만 끝내지 못했습니다.{why} 앞 명령을 다시 부르지 않습니다. `fullops rsi observe`의 알림을 보고 `fullops rsi record`나 `fullops rsi land`를 실행합니다."
    ));
    Ok(EXIT_ERROR)
}

fn opt<'a>(opts: &'a BTreeMap<&str, String>, name: &str) -> Option<&'a str> {
    opts.get(name)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests;
