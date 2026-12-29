//! 명령 표(설계 8.2절). 활성 레포와 정책 오류 검사는 `cli::run`이 이 표를 보고 한 곳에서 한다.

use crate::cli::{CliError, Ctx};

mod board;
mod brief;
mod decision;
mod dispatch;
mod doc;
mod doctor;
mod done;
mod env;
pub mod help;
mod hold;
pub(crate) use hold::archive_done;
mod init;
mod install;
mod light;
mod lint;
mod merge;
pub(crate) mod merge_jobs;
mod migrate;
mod mode;
mod models;
mod next;
mod notify;
mod plan;
mod relocate;
mod retire;
mod review;
mod route;
mod rsi;
mod rules;
mod spent;
pub(crate) use spent::closing;
mod status;
mod sync;
mod task;
mod upgrade;
mod wait;
mod why;

pub struct Command {
    pub name: &'static str,
    pub about: &'static str,
    pub run: fn(&Ctx, lexopt::Parser) -> Result<u8, CliError>,
    /// 활성 표식이 없으면 종료 코드 2로 끝낸다(설계 7.8절).
    pub needs_repo: bool,
    /// 정책 오류에서도 받는 복구 명령이다(설계 7.5절 T-00의 통과 목록과 같다).
    pub recovery: bool,
}

const fn command(
    name: &'static str,
    about: &'static str,
    run: fn(&Ctx, lexopt::Parser) -> Result<u8, CliError>,
) -> Command {
    Command {
        name,
        about,
        run,
        needs_repo: true,
        recovery: false,
    }
}

const fn recovery(mut c: Command) -> Command {
    c.recovery = true;
    c
}

/// 활성 레포가 아니어도 도는 명령. 설정을 읽지 않으므로 정책 오류와도 무관하다.
const fn anywhere(mut c: Command) -> Command {
    c.needs_repo = false;
    c.recovery = true;
    c
}

pub static COMMANDS: &[Command] = &[
    command("route", "분류와 tuple 기록", route::run),
    command(
        "task",
        "인박스 생성(new), 재오픈(reopen), 끊긴 worker 복구(recover)",
        task::run,
    ),
    command(
        "plan",
        "대기 목록 읽기와 편집(list, ready, check, add, set)",
        plan::run,
    ),
    command(
        "dispatch",
        "선행 조건 검사, 준비 커밋, 동기화, Orca 배정. worker가 부르면 하위 배정(--brief)",
        dispatch::run,
    ),
    command(
        "wait",
        "메시지 받기, 완료 보고 기록, 처리 표시(--ack), Orca가 깨울 수 없는 세션의 기다림",
        wait::run,
    ),
    command(
        "done",
        "완료 기록 보존, 검사, push, 보낼 본문 출력",
        done::run,
    ),
    command(
        "merge",
        "리뷰 판정, 병합, lint, push, 기록, 동기화. 여러 과제는 한 번에 검사해, 긴 검사는 뒤에서, --status는 작업 조회",
        merge::run,
    ),
    command("hold", "통합 보류", hold::run),
    command("resume", "보류 재개", hold::run),
    command("settle", "통합 일괄 확인", hold::run),
    command("completion", "완료 보고의 SHA 지정(set-sha)", hold::run),
    command("sync", "예약된 워크트리 동기화", sync::run),
    command(
        "review",
        "리뷰(need, batch, snapshot, check, waive, cleanup, supersede, prune)",
        review::run,
    ),
    command(
        "decision",
        "사용자 결정 기록(add, answer, drop, list)",
        decision::run,
    ),
    command("lint", "lint 실행과 통과 기록", lint::run),
    command(
        "doc",
        "산출물 문서 검사(check)와 front matter 갱신(stamp)",
        doc::run,
    ),
    command(
        "rsi",
        "RSI 모드: 브레이크(gate), 회차 관찰(tick·observe), 레저(add·set·pause·resume), lead에게 넘기기(handoff), 범위 검사(check), 드리밍(dream·lesson)",
        rsi::run,
    ),
    recovery(command(
        "status",
        "요약. --summary는 과제별 자리와 놀고 있는 역할만 읽기 전용으로",
        status::run,
    )),
    recovery(command("why", "hook 추적과 이벤트별 실행 표식", why::run)),
    recovery(command("mode", "dev 모드 전환", mode::run)),
    command(
        "light",
        "최근 Claude Code 세션이 쓴 적 없는 스킬·플러그인·연결을 레포 설정에서 빼기(--write 전에는 보여 주기만)",
        light::run,
    ),
    recovery(command(
        "upgrade",
        "릴리스 노트와 필수 적용 검사",
        upgrade::run,
    )),
    anywhere(command("rules", "규칙 표", rules::run)),
    anywhere(command("init", "레포 초기화", init::run)),
    anywhere(command(
        "migrate",
        "Python판에서 전환과 되돌리기, 옛 자리 `.fullops-squad/`를 `.fullops/`로 옮기기(--layout)",
        migrate::run,
    )),
    anywhere(command(
        "install",
        "실행본 복사, 네 호스트의 플러그인 등록, 의존 플러그인·스킬 설치와 확인",
        install::run,
    )),
    anywhere(command("doctor", "설치와 레포 상태 점검", doctor::run)),
];

/// 없어진 명령과 대신 할 일. `cli`가 모르는 명령 대신 이 글을 낸다.
pub const REMOVED: &[(&str, &str)] = &[
    (
        "find",
        "코드와 문서는 에이전트의 검색 도구(`rg`, `git grep` 등)로 찾습니다.",
    ),
    (
        "lead",
        "새 lead 세션은 `fullops status`와 `fullops status --summary`로 이어받고, 외부에 약속한 것은 `.fullops/PLANS.md`에 적습니다.",
    ),
    (
        "env",
        "환경 파일은 `fullops dispatch`가 잇습니다. 배정 전에 필요하면 `fullops sync --role <역할>`을 실행합니다(그 워크트리에서 worker가 도는 동안에는 미뤄집니다).",
    ),
    (
        "gc",
        "닫힌 기록은 `fullops merge`가 정리합니다. 끝난 부모가 남긴 하위 배정은 하루가 지난 뒤의 병합에서 닫히고, 끊긴 부모가 남긴 것은 `fullops task recover`가 닫습니다.",
    ),
];

/// 실행본 단계(설계 10.3절). hook의 `SelfInstall` 효과(S-04의 자동 설치)가 `install --only runtime`과 같은 함수를 부른다.
pub(crate) use decision::{
    Ask, floor as decision_floor, mentions as mentions_decision, note_relay, open as open_decision,
};
pub use install::{platform_binary, runtime_stage};
pub(crate) use notify::announce;
pub(crate) use task::date_of;
