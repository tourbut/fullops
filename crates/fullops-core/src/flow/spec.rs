//! 배정문(spec)의 조립. `flow.rs`에서 옮겼다.

use super::*;

/// Orca `worker-start`에 넘길 `--effort` 값(설계 8.5절 8단계). 기록에는 항상 tuple의 값을 쓴다.
/// 방침이 `ultra`이고 새 터미널의 Claude Code worker면 `ultracode`다. 미정-M13이 바꾸는 곳은 이 함수 하나다.
pub fn orca_effort(tuple: &ModelTuple, parallel: Parallel, new_terminal: bool) -> String {
    if parallel == Parallel::Ultra && tuple.agent == "claude" && new_terminal {
        "ultracode".into()
    } else {
        tuple.effort.clone()
    }
}

/// spec의 리뷰 조각(설계 8.5절).
#[derive(Debug, Clone, Copy)]
pub struct ReviewSpec<'a> {
    pub sha: &'a str,
    pub implementer: &'a str,
    /// lead 체크아웃의 `tasks/<KEY>/reviews/<head 12자>` 절대 경로.
    pub folder: &'a str,
}

/// spec 문자열의 재료(설계 8.5절). 경로는 `path_text` 표기다.
#[derive(Debug, Clone, Copy)]
pub struct SpecInput<'a> {
    pub key: &'a TaskKey,
    pub purpose: Purpose,
    pub role: &'a RoleId,
    /// 대상 워크트리의 인박스 절대 경로. 인박스 없이 배정하면 `None`.
    pub handover: Option<&'a str>,
    pub base: &'a str,
    pub test_level: TestLevel,
    pub parallel: Parallel,
    /// 설계 역할 배정의 요청 파일 경로.
    pub request: Option<&'a str>,
    pub review: Option<ReviewSpec<'a>>,
    pub read_only: bool,
    /// dev 주 담당 브랜치로 가는 배정이다. 거기서 `fullops done`은 늘 R-01로 거절된다.
    pub primary: bool,
    /// 하위 배정이면 부모 dispatch ID와 `--brief`의 글.
    pub sub: Option<(&'a DispatchId, &'a str)>,
    /// tuple의 `agent`(Orca 에이전트 ID).
    pub agent: &'a str,
    /// 고정 위치 실행본의 절대 경로. 홈을 모르면 `fullops`.
    pub fixed_bin: &'a str,
}

/// worker에게 가는 spec 한 문단(설계 8.5절). 사고 지시는 넣지 않는다.
pub fn spec(input: &SpecInput) -> String {
    let host = host_of_agent(input.agent);
    let command = messages::spec_command(host, input.fixed_bin);
    let purpose = match input.purpose {
        Purpose::Build => "implementation",
        other => other.as_str(),
    };
    let mut out = format!(
        "Task key: {}; Purpose: {purpose}; Role: {}",
        input.key, input.role
    );
    let mut field = |name: &str, value: &str| out.push_str(&format!("; {name}: {value}"));
    if let Some(handover) = input.handover {
        field("Handover", handover);
    }
    field("Base", input.base);
    field("Test level", input.test_level.as_str());
    field("Parallel", input.parallel.as_str());
    if let Some(request) = input.request {
        field("Request", request);
    }
    if let Some(review) = input.review {
        field("Review SHA", review.sha);
        field("Implementer session", review.implementer);
        field("Reviewer session", "separate");
        field("Review folder", review.folder);
    }
    if input.read_only {
        field("Read only", "true");
    }
    if let Some((parent, brief)) = input.sub {
        field("Sub of", parent.as_str());
        field("Scope", brief);
    }
    let at = BriefAt::Spec {
        command: &command,
        key: input.key,
        sub: input.sub.is_some(),
    };
    let end = if input.sub.is_some() {
        "커밋·lint·fullops done은 하지 않는다(부모가 한다). 맡은 범위를 끝내면 바꾼 파일 목록과 확인한 것을 본문에 적어 preamble의 worker_done을 한 번 보낸다".to_string()
    } else if input.review.is_some() {
        // 리뷰어는 좌석이 Reviewer라 `done`을 하지 못한다(R-01). 설계 8.9절의 끝맺음을 적는다
        format!(
            "끝나면 Review folder의 `result.json`(모든 파일의 `review_status`, `conclusion`, `findings`)과 `report.md`를 채우고, snapshot 안에서 `{command} review check {key}`가 통과한 뒤 본문 `[리뷰] {key} | SHA <head> | 결론 accept|reject | high <n>`으로 preamble의 worker_done을 한 번 보낸다",
            key = input.key
        )
    } else if input.primary {
        "끝나면 커밋하고 lint를 통과시킨 뒤 fullops done 없이 preamble의 worker_done을 한 번 보낸다(이 체크아웃에서 done은 거절된다)".to_string()
    } else {
        format!(
            "done에는 --lint를 붙인다. 끝나면 {command} done을 실행하고 출력된 본문으로 preamble의 worker_done을 한 번 보낸다"
        )
    };
    format!(
        "{out}. {} {end}",
        messages::parallel_brief(input.parallel, host, at)
    )
}
