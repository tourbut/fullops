//! hook 규칙(S·P·T·X·F)의 문구. 묶음 B가 맡는다. 다른 묶음은 이 파일을 고치지 않는다(설계 18.2절).

use crate::model::{RoleKind, SkillText, TestLevel};

/// SessionStart의 `Context` 전체 한도(글자 수, 설계 7.7절).
pub const CONTEXT_LIMIT: usize = 9000;

/// `context_at_start`가 거짓인 호스트(grok)에서 S-01이 사용자에게 내는 한 줄.
pub const NO_CONTEXT_AT_START: &str = "이 호스트는 세션 시작 안내를 모델에게 전하지 못한다. 에이전트가 `fullops status`를 먼저 실행하게 한다(`AGENTS.md`의 FullOps 블록이 그렇게 지시한다)";

const SKILL_HEAD: &str = "설치된 caveman 스킬을 이 새 세션에 full 강도로 적용한다. 사용자가 바꾸거나 끄라고 하면 따른다. 안전과 소통에 관한 상위 지시가 우선한다.";

fn arg(args: &[String], i: usize) -> &str {
    args.get(i).map_or("", String::as_str)
}

/// 막을 명령으로 읽었지만 기한 안에 확인을 끝내지 못했을 때(T-20, T-21).
pub fn late(what: &str) -> String {
    format!(
        "`{what}`: 확인할 시간이 모자라 막았다. 명령은 실행되지 않았다. 다음: 같은 명령을 다시 실행한다"
    )
}

/// T-21: 기본 브랜치의 승인 설정을 읽지 못했을 때의 까닭. `why`는 승인 기록을 본 결과다.
pub fn unread(why: &str) -> String {
    format!(
        "기본 브랜치의 승인 설정을 읽지 못했다. 같은 명령을 먼저 다시 실행하고, 그래도 막히면 사람의 승인 기록으로 통과한다({why})"
    )
}

/// 규칙 ID의 사유 문구. 이 파일이 맡지 않는 ID면 `None`이다. `args`는 그 검사가 넘긴 값이다.
pub fn reason(id: &str, args: &[String]) -> Option<String> {
    let a = |i| arg(args, i);
    Some(match id {
        "S-00" | "P-03" => format!(
            "FullOps 정책 오류: {} 이 상태에서는 도구 호출이 거부되고 종료가 한 번 막힌다. `.fullops/fullops.toml`을 고치거나 새 세션을 연다. 확인은 `fullops doctor`.",
            a(0)
        ),
        "S-05" | "P-01" => args.join("\n"),
        "T-00" => format!("정책 오류라 이 호출을 받지 않는다: {}", a(0)),
        // 인자를 준 T-01은 맡지 않는다: 뼈대 시험(messages/mod.rs)이 그 꼴로 기본 조립을 본다
        "T-01" if args.is_empty() => "날것 `orca orchestration worker-start`·`dispatch`는 선행 조건 검사와 상태 기록을 거치지 않는다.".into(),
        "T-02" => "터미널 주입(`dispatch --inject`, 지시서 경로를 실은 `terminal send`)으로 배정하지 않는다.".into(),
        "T-03" => format!("`terminal send`의 글이 {}자다. 20자를 넘는 지시는 터미널에 직접 넣지 않는다.", a(0)),
        "T-04" => format!("날것 `task-create`를 받지 않는다: {}.", a(0)),
        "T-05" => {
            let why = match a(1) {
                "a" => "과제명 지시서를 만들지 않는다. 역할당 인박스는 `to_<역할>.md` 하나다",
                "b" => "인박스는 직접 만들지 않는다",
                "c" => "인박스를 직접 지우거나 비우지 않는다",
                _ => "인박스의 front matter를 없애거나 `key`를 바꾸지 않는다",
            };
            format!("`{}`: {why}.", a(0))
        }
        "T-06" => format!(
            "`{}`: route가 {}인 과제의 지시서(작성자 `{}`)는 lead가 직접 고치지 않는다.",
            a(0),
            a(1),
            a(2)
        ),
        "T-07" => format!("`{}`: 설계 역할은 코드 파일을 고치지 않는다.", a(0)),
        "T-08" => match a(0) {
            "e" => "병렬 방침이 off라 하위 에이전트를 쓰지 않는다.".into(),
            "f" => "병렬 방침이 read인데 하위 에이전트 지시에 `Purpose:`가 없다.".into(),
            _ => "병렬 방침이 read라 읽기 전용 조사·리뷰만 하위 에이전트에 맡길 수 있다.".into(),
        },
        "T-09" => format!("보고서가 링크하지 않은 QA 미디어가 커밋 대상에 있다: {}.", a(0)),
        "T-10" => format!(
            "`tasks/{}/qa/`: 차수 폴더를 새로 만들지 않는다. 같은 과제의 `tasks/{}/`가 이미 있다.",
            a(0),
            a(1)
        ),
        "T-14" if a(0) == "relay" => "중계로 도는 lead 세션이다(마지막 입력이 사람 입력이 아니다). 질문 카드는 터미널 앞의 사람을 기다리며 lead와 Orca 메시지를 멈춘다.".into(),
        "T-14" => "dispatch를 받은 세션은 질문 카드로 사용자에게 직접 묻지 않는다.".into(),
        "T-15" => format!("질문 카드의 1번 선택지에 추천 표시가 없다: \"{}\".", a(0)),
        "T-17" => "RSI 브레이크를 푸는 명령(`fullops rsi resume`)은 세션이 부르지 않는다.".into(),
        "T-18" => format!(
            "{}: RSI 레저와 교훈 파일(`<git-common-dir>/fullops/rsi/`)은 직접 고치지 않는다.",
            a(0)
        ),
        "T-19" => format!(
            "{}: 범위 없는 파괴적 정리나 작업 폴더 밖의 삭제는 다른 프로젝트의 데이터까지 지운다.",
            a(0)
        ),
        "T-20" => format!(
            "{}: worker는 되돌리기 어려운 git 명령(강제 push, `reset --hard`, 강제 브랜치 삭제)을 부르지 않는다.",
            a(0)
        ),
        "T-22" => match a(0) {
            "hook" => "`fullops hook`은 호스트만 부른다. 도구로 부르면 사람의 입력을 꾸밀 수 있다.".into(),
            "record" => format!("`{}`: 사람의 입력과 결정·면제의 기록은 fullops만 쓴다.", a(1)),
            "typed" => format!("`{}`: 다른 세션의 터미널에 결정의 답을 쳐 넣지 않는다. 받는 쪽은 사람의 입력으로 적는다. 알릴 것은 `orca orchestration send`로 보낸다.", a(1)),
            _ => format!("`{}`: 사람의 답을 옮기는 중계의 주소다. 그 이름으로 메시지를 보내지 않는다.", a(1)),
        },
        "T-21" => format!("`{}`: {}에는 사람의 승인이 있어야 한다. {}.", a(0), a(1), a(2)),
        "X-00" => format!("정책 오류: {}", a(0)),
        "X-01" => format!(
            "lint 통과 기록이 덮지 못하는 변경이 있다(시작점 {}): {}.",
            a(0),
            a(1)
        ),
        "X-03" => format!("dispatch {}의 완료 보고가 없다.", a(0)),
        "X-04" => format!("분류만 하고 배정하지 않은 과제가 있다: {}.", a(0)),
        "X-05" => args.join(" "),
        "X-06" => format!("통합되지 않은 완료 보고가 있다: {}.", a(0)),
        "X-07" => format!("이어 갈 과제가 있다: {}.", a(0)),
        _ => return None,
    })
}

/// 함께 걸린 Stop 규칙을 `also`에 붙일 때의 한 줄(ID와 요약).
pub fn also_line(id: &str) -> &'static str {
    match id {
        "X-00" => "X-00 정책 오류",
        "X-01" => "X-01 lint 통과 없는 변경",
        "X-03" => "X-03 완료 보고 없음",
        "X-04" => "X-04 분류 뒤 미배정",
        "X-05" => "X-05 Run 대기",
        "X-06" => "X-06 미통합 완료 보고",
        "X-07" => "X-07 준비된 과제",
        _ => "",
    }
}

/// 한 번 막은 뒤 같은 턴에 같은 상태로 다시 끝낼 때의 경고.
/// 세션이 시작할 때의 플러그인 판으로 돌고 있는데 더 새 판이 깔렸다.
pub fn stale_plugin(this: &str, newer: &str) -> String {
    format!(
        "FullOps 알림: 이 세션은 플러그인 {this}로 돈다. {newer}가 깔려 있다. 새 판의 hook·스킬은 세션을 다시 열거나 플러그인을 다시 읽어야 적용된다"
    )
}

pub fn passed_once(rule: &str, reason: &str) -> String {
    format!("[{rule}] 이미 한 번 막았으므로 이번에는 통과시킨다: {reason}")
}

/// 세션당 한 번 내는 알림(설계 7.8절).
pub fn notice(key: &str) -> &'static str {
    match key {
        "state-newer" => {
            "`state.json`이 이 실행본보다 새 형식이다. 설치본이 낡았다. `fullops install`로 갱신한다."
        }
        "state-broken" => {
            "`state.json`을 읽지 못했다. 상태에 기대는 검사를 건너뛴다. `fullops doctor`로 복구한다."
        }
        "plan-parse" => {
            "`PLANS.md`의 과제 표에 읽지 못한 행이 있다. `fullops plan check`로 줄 번호를 본다."
        }
        _ => "",
    }
}

/// 역할 규칙이 없는 체크아웃(rsi 워크트리 같은 분리 HEAD)의 안내. 완료 보고가 없다는 것까지 적는다.
pub const OTHER_SEAT: &str = "이 체크아웃에는 역할 규칙이 적용되지 않는다. 완료 보고(`fullops done`·`worker_done`)는 없고, RSI 회차는 `fullops rsi record`로 끝낸다";

/// 같은 체크아웃이라도 배정이 묶인 세션의 안내: `fullops done`은 R-01로 거절되고 보고는 preamble의 `worker_done`이다.
pub const OTHER_SEAT_DISPATCHED: &str = "이 체크아웃에는 역할 규칙이 적용되지 않는다. 배정(dispatch)을 받은 세션이라 끝나면 `fullops done` 없이 preamble의 `worker_done`을 바로 보낸다. RSI 회차는 그 전에 `fullops rsi record`로 적는다";

/// 세션 시작 때의 안내. 배정은 첫 프롬프트에서 묶이기도 해서 이때는 배정이 없다고 단정하지 않는다.
const OTHER_SEAT_START: &str = "이 체크아웃에는 역할 규칙이 적용되지 않는다. 배정(preamble)을 받았으면 `fullops done` 없이 preamble의 `worker_done`을 바로 보낸다. 배정이 없으면 완료 보고(`fullops done`·`worker_done`)는 없고, RSI 회차는 `fullops rsi record`로 끝낸다";

/// 역할 안내(설계 7.7절의 5종과 좌석 `Other`·`Reviewer`의 한 줄).
pub enum RoleGuide<'a> {
    DevPrimary,
    Coordinator,
    Role {
        id: &'a str,
        kind: RoleKind,
    },
    Reviewer,
    /// 역할 없는 자리. 배정이 묶였는지 아직 모른다.
    Other,
    /// 역할 없는 자리에 배정이 묶였다.
    OtherDispatched,
}

/// 묻는 기준(1.24.0 BRIEF). 설계 역할·worker가 함께 쓴다.
const OWN_CHOICE: &str = "추천안이 있고 되돌릴 수 있는 선택과 버그 수정 여부는";
/// 완료 보고를 보내는 법. 하위 worker에게는 내지 않는다(`fullops done`은 부모가 한다).
const SEND_DONE: &str = " 끝나면 커밋하고 `--lint`를 준 `fullops done`이 출력한 본문으로 preamble의 `worker_done`을 한 번 보낸다. 보내지 않고 끝내면 종료가 한 번 막힌다.";

/// `split`은 `routing = "split"`(제품 기획과 기술 계획을 나눈 구조)이다.
pub fn role_guide(guide: &RoleGuide, sub: bool, split: bool) -> String {
    let mut out = match guide {
        RoleGuide::DevPrimary => "FullOps 역할: dev 모드의 주 담당이다. 사용자와 직접 기술 계획·구현·검증을 한다. 다른 역할에 맡길 일은 `fullops route` → `fullops task new` → `fullops dispatch`로 배정하고 완료 보고를 통합한다. 제품 범위를 바꾸는 일은 사용자에게 확인한다. 직접 작업은 dispatch나 `worker_done` 없이 커밋하고 `fullops done --lint`로 완료를 기록한다. 변경이 리뷰 기준을 넘으면(`fullops review need`) 다른 세션의 독립 리뷰를 받는다.".to_string(),
        RoleGuide::Coordinator => format!(
            "FullOps 역할: coordinator(lead)다. 직접 구현하지 않는다. 새 개발 요청은 과제 키를 정해 `fullops route <KEY> --request \"<요청>\"`으로 먼저 분류한다. {} 운영 작업(설치·설정 갱신, 워크트리 동기화, 병합)은 분류하지 않고 직접 처리한다. worker의 질문 가운데 경로·순서·재시도 같은 운영 문제는 `orca orchestration reply --id <메시지 ID> --body \"<답>\"`으로 직접 답하고, {} 과제나 역할이 둘 이상인 묶음은 `docs/planning/intents/<묶음 키>.md`를 쓰고 사용자 승인을 받은 뒤 배정한다.",
            if split {
                "`direct`면 `fullops task new`로 그 역할의 인박스를 만들어 목표·규칙·범위·완료 조건·정본 링크를 짧게 적고 `fullops dispatch <KEY>`로 배정한다. 기술 계획·분석·구현·테스트는 담당 worker의 같은 과제다. `product`(제품 규칙·범위·공유 제품 기준)만 제품 기획자에게 배정하고(`fullops dispatch <KEY> --role <기획 역할>`), `unresolved`는 근거를 확인해 `--force --class`로 정한다."
            } else {
                "`direct`면 `fullops task new`로 그 역할의 인박스를 만들어 `fullops dispatch <KEY>`로 배정하고, `design`이면 설계 역할에 배정한다(`fullops dispatch <KEY> --role <설계 역할>`)."
            },
            if split {
                "제품 규칙·범위 질문은 직접 답하지 않고 제품 기획자에게 넘긴다(기술 질문은 구현 담당에게 돌려준다)."
            } else {
                "설계·범위·공유 계약 질문은 직접 답하지 않고 설계 역할에 넘긴다."
            }
        ),
        RoleGuide::Role { id, kind: RoleKind::Design } => format!(
            "FullOps 역할: {} 코드 파일은 고치지 않는다. 구현은 `fullops task new --role <구현 역할> --key <KEY> --goal \"<목표>\"`로 만든 지시서에 적어 넘긴다. {OWN_CHOICE} 사용자 결정으로 올리지 않고 직접 정해 산출물에 선택과 되돌리는 방법을 적는다. 완료 보고의 본문은 `[설계] <KEY> | … | 지시서: <만든 인박스 경로>` 꼴이다.",
            if split {
                format!("제품 기획자 `{id}`다. 제품 목표, 규칙·수치, 화면·아트 방향, 우선순위, 사용자 완료 조건과 모호한 공유 제품 기준을 정한다. 기술 계획, 구조·API, 버그 수정 방법은 구현 역할의 책임이다.")
            } else {
                format!("설계 역할 `{id}`다. 설계 문서와 역할별 지시서만 쓴다.")
            }
        ),
        RoleGuide::Role { id, kind: RoleKind::Tester } => format!("FullOps 역할: tester `{id}`다. 인박스의 검증 범위를 테스트 레벨에 맞춰 확인한다. 제품 코드는 고치지 않고 테스트 코드·시나리오·검증 증거만 만든다. 도구와 순서는 `fullops-test` 스킬을 따르고 결과는 `.fullops/tasks/<KEY>/qa/report.md`에 남긴다. 실패는 재현 절차와 증거로 보고하고 직접 고치지 않는다."),
        RoleGuide::Role { id, .. } => format!(
            "FullOps 역할: worker `{id}`다. 인박스의 과제 하나를 완료 기준까지 구현한다. {} {OWN_CHOICE} 묻지 않고 추천안으로 진행하고 `fullops decision add --key <KEY> --question \"<주제>\" --chose \"<선택>\" --why \"<까닭>\" --undo \"<되돌리기>\"`로 적는다.",
            if split {
                "코드 파악, 짧은 기술 계획, 구현, 테스트와 기술 문서 갱신을 같은 과제에서 한다. 기술 판단은 직접 해결하고, 제품 규칙 변경·범위 확대·공유 제품 기준이 불명확한 것만 추측하지 않고 preamble의 `ask`로 묻는다."
            } else {
                "설계·범위·공유 계약·되돌릴 수 없는 일은 추측하지 않고 preamble의 `ask`로 묻는다."
            }
        ),
        RoleGuide::Reviewer => "FullOps: 읽기 전용 리뷰 사본이다. 파일을 고치지 않고 리뷰 결과만 남긴다.".to_string(),
        RoleGuide::Other => format!("FullOps: {OTHER_SEAT_START}."),
        RoleGuide::OtherDispatched => format!("FullOps: {OTHER_SEAT_DISPATCHED}."),
    };
    if sub {
        out.push_str(" 하위 worker다. 커밋·lint·`fullops done`은 부모가 한다. 맡은 범위를 끝내면 preamble의 `worker_done`을 보낸다.");
    } else if matches!(guide, RoleGuide::Role { .. }) {
        out.push_str(SEND_DONE);
    }
    out
}

/// 모든 레벨에 붙는 문장(1.24.0 `test_brief`).
const TEST_COMMON: &str = "보안·데이터 손실 방지와 프로젝트 필수 검사는 모든 레벨에서 유지한다. 검사가 통과하면 인계하고, 새 변경·실패·근거 결함이 있을 때만 재검증한다. 같은 과제의 수정·재검증은 기존 `tasks/<KEY>/qa/report.md`에 절을 덧붙이고, 커밋하는 캡처는 `report.md`가 링크하는 것만이다.";

pub fn test_level(level: TestLevel) -> String {
    let scope = match level {
        TestLevel::Minimal => {
            "minimal: 기동과 변경 경로의 스모크 검사만 한다. 통합 후보의 주요 흐름은 `guide/rules/common/testing.md`의 `담당과 반복 범위`대로 한 번 돌린다. 별도 tester·designer 검수 차수를 만들지 않는다. 개발 과제는 lint와 변경 동작 테스트로 검증하고 보고용 캡처를 만들지 않는다."
        }
        TestLevel::Lite => {
            "lite: 변경한 핵심 동작과 필요한 실패 경계만 짧게 검증한다. 사소한 문구 변경에는 새 테스트를 만들지 않는다. 개발 과제는 lint와 변경 동작 테스트로 검증하고 보고용 캡처를 만들지 않는다. tester 독립 QA와 designer 시각 검수는 새 화면·새 흐름·통합 후보에서만 배정한다."
        }
        TestLevel::Standard => {
            "standard: 변경 동작·실패 경계와 영향을 받는 연동의 회귀를 검증한다."
        }
        TestLevel::Full => {
            "full: 안정된 통합 후보에서 전체 자동 회귀와 필요한 통합·수락 검사를 담당자별로 한 번 수행한다."
        }
        TestLevel::Exhaustive => {
            "exhaustive: full 범위에 프로젝트에 필요한 E2E·성능·장시간·환경 검수를 더해 안정된 후보에서 한 번 수행한다."
        }
    };
    format!("테스트 레벨 {scope} {TEST_COMMON}")
}

pub const LEAD_MERGE: &str = "완료 보고마다 `fullops merge <KEY>`로 바로 처리한다. 리뷰가 필요한 과제는 모았다가 `fullops review batch`로 한 번에 리뷰한다.";
pub const LEAD_WAIT: &str = "대기: worker가 실행 중이면 턴을 끝낸다. Orca가 메일이 올 때 깨운다. 깨어나면 `fullops wait --run <R>`(또는 Orca 알림의 `orca orchestration check --run <R>`)로 받는다. Orca가 깨우는 세션에서는 이 명령이 기다리지 않고 받은 것만 돌려준다. Orca가 깨울 수 없는 세션은 턴을 끝내기 전에 이 명령을 백그라운드로 한 번 걸어 둔다(백그라운드 명령이 세션을 깨우지 않는 호스트는 포그라운드로 기다린다).";
pub const LEAD_HUMAN: &str = "항상 사람에게 묻는다: 운영 배포·부하 테스트, backfill, 공개, 삭제, 돈, 회원·고객에게 보내기, 개인정보·약관, 보안·권한, 되돌리기 어려운 데이터 모양, 기존 시험의 기대 값, 보호 경로와 막는 규칙, 사람이 이미 정한 것. 모르면 묻는다. 그 밖에 추천안이 있고 되돌릴 수 있는 선택과 버그 수정 여부는 스스로 정하고 `fullops decision add --key <KEY> --question \"<주제>\" --chose \"<선택>\" --why \"<까닭>\" --undo \"<되돌리기>\"`로 적는다.";

/// S-01이 담는 내용(설계 7.7절). 줄이는 순서가 있는 항목만 따로 둔다.
#[derive(Debug, Clone, Default)]
pub struct Brief {
    /// 역할 안내부터 lead의 고정 항목까지. 줄이지 않는다.
    pub head: Vec<String>,
    /// 준비된 행 `(키, 목표)`. lead만.
    pub ready: Vec<(String, String)>,
    /// 병렬 방침이 `off`가 아니다(역할 단위 동시 배정 안내).
    pub parallel_on: bool,
    /// `## 위임 범위`의 사용자 원문.
    pub delegation: Vec<String>,
    /// 열린 결정 한 줄씩.
    pub decisions: Vec<String>,
    /// 건수·예약·버전·도구 누락 같은 끝 항목. 줄이지 않는다.
    pub tail: Vec<String>,
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// 본문은 넣지 않고 읽을 자리만 알린다(세션마다 약 3,000자다).
fn skill_text(skill: &SkillText) -> String {
    format!("{SKILL_HEAD} (본문은 `{}`를 읽는다)", skill.path.display())
}

/// 줄이기 단계 `cut`(0~4)을 적용한 글.
fn render(brief: &Brief, skill: Option<&SkillText>, cut: u8) -> String {
    let mut parts = brief.head.clone();
    if !brief.ready.is_empty() {
        let shown = match cut {
            0 => 10,
            1..=3 => 5,
            _ => 0,
        };
        let mut text = format!("준비된 과제 {}건", brief.ready.len());
        if shown == 0 {
            text.push_str("(`fullops plan ready`)");
        } else {
            text.push(':');
            for (key, goal) in brief.ready.iter().take(shown) {
                text.push_str(&format!("\n- {key}: {}", clip(goal, 60)));
            }
            if brief.ready.len() > shown {
                text.push_str("\n- 나머지는 `fullops plan ready`");
            }
        }
        text.push_str("\n계속할지 묻지 않고 배정한다.");
        if brief.parallel_on {
            text.push_str(" 담당 역할이 서로 다른 행은 한 턴에 함께 배정한다.");
        }
        parts.push(text);
    }
    if !brief.delegation.is_empty() {
        parts.push(if cut >= 2 {
            "위임 범위: `PLANS.md`의 `## 위임 범위`를 읽는다.".into()
        } else {
            format!("위임 범위(사용자 원문):\n{}", brief.delegation.join("\n"))
        });
    }
    if !brief.decisions.is_empty() {
        parts.push(if cut >= 3 {
            format!(
                "열린 결정 {}건(`fullops decision list --open`)",
                brief.decisions.len()
            )
        } else {
            format!("열린 결정:\n{}", brief.decisions.join("\n"))
        });
    }
    parts.extend(brief.tail.iter().cloned());
    if let Some(skill) = skill {
        parts.push(skill_text(skill));
    }
    parts.join("\n\n")
}

/// S-01의 안내와 S-06의 caveman 글을 한 `Context`로 잇는다. 한도를 넘으면 설계 7.7절의 순서로 줄인다.
pub fn session_context(brief: &Brief, skill: Option<&SkillText>) -> String {
    for cut in 0..=4 {
        let text = render(brief, skill, cut);
        if text.chars().count() <= CONTEXT_LIMIT {
            return text;
        }
    }
    const TAIL: &str = "(안내가 잘렸다. `fullops status`)";
    let keep = CONTEXT_LIMIT - TAIL.chars().count();
    format!("{}{TAIL}", clip(&render(brief, skill, 4), keep))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_seat_says_there_is_no_completion_report() {
        let text = role_guide(&RoleGuide::Other, false, false);
        assert!(
            text.contains("완료 보고(`fullops done`·`worker_done`)는 없고"),
            "{text}"
        );
        assert!(text.contains("`fullops rsi record`"), "{text}");
    }

    #[test]
    fn role_guides_fit_the_prompt_limit_and_sub_workers_do_not_run_done() {
        use RoleKind::*;
        let guides = [
            RoleGuide::DevPrimary,
            RoleGuide::Coordinator,
            RoleGuide::Role {
                id: "r",
                kind: Design,
            },
            RoleGuide::Role {
                id: "r",
                kind: Tester,
            },
            RoleGuide::Role {
                id: "r",
                kind: Worker,
            },
        ];
        for guide in &guides {
            for split in [false, true] {
                // P-01과 S-05도 이 글을 쓴다. UserPromptSubmit의 Context는 2,000자 이하다(설계 7.7절)
                assert!(role_guide(guide, true, split).chars().count() < 1500);
            }
        }
        let worker = RoleGuide::Role {
            id: "r",
            kind: Worker,
        };
        assert!(role_guide(&worker, false, false).contains("`fullops done`이 출력한 본문으로"));
        let sub = role_guide(&worker, true, false);
        assert!(sub.contains("`fullops done`은 부모가 한다") && !sub.contains("이 출력한 본문"));
        // lead는 완료 보고를 보내지 않는다
        assert!(!role_guide(&RoleGuide::Coordinator, false, false).contains("worker_done"));
        for level in [TestLevel::Minimal, TestLevel::Exhaustive] {
            assert!(test_level(level).contains("모든 레벨에서 유지한다"));
        }
    }

    #[test]
    fn session_context_shrinks_in_design_order() {
        let skill = SkillText {
            path: "/h/.agents/skills/caveman/SKILL.md".into(),
            body: "가".repeat(5000),
        };
        let mut brief = Brief {
            head: vec!["역할".into()],
            ready: (0..12)
                .map(|i| (format!("K-{i}"), "목표".repeat(40)))
                .collect(),
            delegation: vec!["위임".repeat(10)],
            decisions: vec!["D001 질문".into()],
            ..Brief::default()
        };
        // 한도 안: 스킬은 본문 없이 경로만, 준비된 행 10개와 목표 60자
        let text = session_context(&brief, Some(&skill));
        assert!(text.contains("(본문은 `/h/.agents/skills/caveman/SKILL.md`를 읽는다)"));
        assert!(!text.contains("가가가"));
        assert!(text.contains("- K-9: ") && !text.contains("- K-10: "));
        assert!(text.contains("나머지는 `fullops plan ready`"));
        // 1~3단계: 준비된 행 5개, 위임 범위 한 문장, 결정 건수
        brief.delegation = vec!["다".repeat(1500)];
        brief.head.push("라".repeat(7800));
        let text = session_context(&brief, Some(&skill));
        assert!(text.contains("- K-4: ") && !text.contains("- K-5: "));
        assert!(text.contains("`## 위임 범위`를 읽는다") && text.chars().count() <= CONTEXT_LIMIT);
        // 다 줄여도 넘으면 자른다
        brief.head.push("마".repeat(9000));
        let text = session_context(&brief, Some(&skill));
        assert_eq!(text.chars().count(), CONTEXT_LIMIT);
        assert!(text.ends_with("(안내가 잘렸다. `fullops status`)"));
    }
}
