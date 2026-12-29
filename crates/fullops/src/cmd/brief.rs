//! 지시서의 완료 기준 네 칸과 검증 보고의 증거를 읽는다(설계 8.4·8.7절).

use fullops_core::model::{LintCommandResult, LintStatus};

/// `## 완료 기준과 검증`의 네 칸. 이 이름이 하나도 없으면 네 칸이 생기기 전의 지시서다.
pub(super) const BOXES: [&str; 4] = ["목표 숫자", "확인 명령", "낮추지 않을 조건", "멈출 때"];

/// 네 칸의 글(`BOXES` 순서). 칸의 글은 이름 뒤와, 빈 줄 전까지 이어진 줄이다. 없는 칸은 빈 글이다. 옛 지시서면 `None`.
pub(super) fn boxes(text: &str) -> Option<[String; 4]> {
    let mut out: [String; 4] = Default::default();
    let (mut found, mut current) = (false, None);
    let section = text
        .lines()
        .skip_while(|line| line.trim_end() != "## 완료 기준과 검증")
        .skip(1)
        .take_while(|line| !line.starts_with("## "));
    for line in section {
        let bare = line.trim();
        let label = |name: &str| {
            let rest = bare.strip_prefix("- ")?.strip_prefix(name)?;
            rest.strip_prefix(':').map(str::to_string)
        };
        let hit = (0..BOXES.len()).find_map(|i| Some((i, label(BOXES[i])?)));
        let more = match hit {
            Some((i, rest)) => {
                (found, current) = (true, Some(i));
                rest
            }
            None if bare.is_empty() => {
                current = None;
                continue;
            }
            None => bare.to_string(),
        };
        if let Some(i) = current {
            out[i].push(' ');
            out[i].push_str(more.trim());
        }
    }
    found.then(|| out.map(|text| text.trim().to_string()))
}

/// 비어 있는 칸의 이름.
pub(super) fn empty_boxes(text: &str) -> Vec<&'static str> {
    let boxes = boxes(text).into_iter().flatten().zip(BOXES);
    boxes
        .filter(|(text, _)| text.is_empty())
        .map(|(_, name)| name)
        .collect()
}

/// 글에서 백틱으로 싼 명령들. 자리표시(`<명령>`)는 뺀다.
pub(super) fn commands(text: &str) -> Vec<&str> {
    let quoted = text.split('`').skip(1).step_by(2).map(str::trim);
    quoted
        .filter(|c| !c.is_empty() && !(c.starts_with('<') && c.ends_with('>')))
        .collect()
}

/// 검증 보고에 "명령 → 결과" 한 쌍이 있는가. 세 꼴을 받는다: `` `명령` → 결과 `` 한 줄, 첫 칸들에 명령이 있고 그 뒤 칸이 찬 표의 행,
/// `$ 명령` 줄 뒤에 출력이 있는 코드 블록. 출력이 참인지는 보지 않는다.
pub(super) fn has_evidence(report: &str) -> bool {
    let mut ran = false;
    let mut fenced = false;
    for line in report.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            (fenced, ran) = (!fenced, false);
            continue;
        }
        if fenced {
            let command = line
                .strip_prefix("$ ")
                .is_some_and(|c| !c.trim().is_empty());
            if ran && !command && !line.is_empty() {
                return true;
            }
            ran |= command;
            continue;
        }
        let result = |text: &str| {
            let text = text.trim_matches(|c: char| c.is_whitespace() || c == '|' || c == '`');
            !text.is_empty() && !text.starts_with('<')
        };
        let arrow = line.split_once('→').or_else(|| line.split_once("->"));
        if arrow.is_some_and(|(left, right)| !commands(left).is_empty() && result(right)) {
            return true;
        }
        if line.starts_with('|') {
            let mut cells = line.trim_matches('|').split('|');
            if cells.any(|cell| !commands(cell).is_empty()) && cells.any(result) {
                return true;
            }
        }
    }
    false
}

/// 지시서의 확인 명령을 lint가 모두 돌려 통과했는가. 그러면 lint 기록이 증거다. `passed`는 이 HEAD를 덮는 lint 통과가 있다는 뜻이다.
pub(super) fn lint_proves(checks: &str, passed: bool, ran: &[LintCommandResult]) -> bool {
    let words = |c: &str| c.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = |c: &str| {
        words(c).starts_with("fullops lint")
            || ran
                .iter()
                .any(|r| r.status == LintStatus::Passed && r.run.join(" ") == words(c))
    };
    let checks = commands(checks);
    passed && !checks.is_empty() && checks.into_iter().all(ok)
}

/// 증거가 없는 완료를 막기 시작하는 때: 이 규칙을 적용한 날(`evidence_since`)부터 14일 뒤.
/// `(막기 시작하는 시각, 지금 막는가)`. 적용한 날의 기록이나 시계를 믿을 수 없으면 `None`이고 막지 않는다.
pub(super) fn evidence_gate(since: Option<&str>, now: i64) -> Option<(i64, bool)> {
    let day = serde_json::json!(format!("{}T00:00:00", since?.trim()));
    let start = super::migrate::epoch_of(&day)?;
    // 하루는 시간대 차이로 앞설 수 있다. 그보다 앞서면 어느 쪽의 시계가 틀렸다
    (now + 86_400 >= start).then(|| {
        let from = start + 14 * 86_400;
        (from, now >= from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::HANDOVER_TEMPLATE;

    #[test]
    fn boxes_are_read_only_from_new_briefs() {
        assert_eq!(empty_boxes(HANDOVER_TEMPLATE), BOXES);
        let old = "## 완료 기준과 검증\n\n시험이 통과한다.\n\n## 완료 보고\n";
        assert_eq!((boxes(old), empty_boxes(old).len()), (None, 0));
        let text = "## 완료 기준과 검증\r\n\r\n- 목표 숫자: 숫자 없음. 단추가 보인다\r\n- 확인 명령:\r\n  - `cargo test`\r\n- 멈출 때:\r\n\r\n덧붙인 글\r\n## 다음\r\n- 멈출 때: 다른 절\r\n";
        let [goal, check, floor, stop] = boxes(text).unwrap();
        assert_eq!(goal, "숫자 없음. 단추가 보인다");
        assert_eq!(check, "- `cargo test`");
        assert_eq!((floor.as_str(), stop.as_str()), ("", ""));
        assert_eq!(empty_boxes(text), ["낮추지 않을 조건", "멈출 때"]);
    }

    #[test]
    fn evidence_is_a_command_with_its_result() {
        for yes in [
            "- `cargo test` → 12 passed",
            "`npm test` -> 통과",
            "| `cargo test` | 통과 |",
            "| 1 | `cargo test` | 통과 |",
            "```\n$ cargo test\nok. 12 passed\n```",
        ] {
            assert!(has_evidence(yes), "{yes}");
        }
        for no in [
            "",
            "모든 시험이 통과했다.",
            "시험 → 통과",
            "- `cargo test` →",
            "- `<명령>` → <결과>",
            "- `cargo test`를 돌렸다",
            "| `cargo test` | |",
            "| 항목 | 통과 |",
            "```\n$ cargo test\n```\n\n통과했다",
            "```\ncargo test\nok\n```",
        ] {
            assert!(!has_evidence(no), "{no}");
        }
    }

    #[test]
    fn lint_record_counts_only_for_the_commands_it_ran() {
        let run = |status: &str| -> Vec<LintCommandResult> {
            serde_json::from_value(serde_json::json!([{"name": "test", "kind": "test",
                "run": ["cargo", "test"], "cwd": ".", "status": status, "exit_code": 0, "seconds": 1.0}]))
            .unwrap()
        };
        let ok = run("passed");
        assert!(lint_proves("`cargo  test`", true, &ok));
        assert!(lint_proves("`fullops lint --from main`", true, &[]));
        assert!(!lint_proves("`cargo test`", false, &ok));
        assert!(!lint_proves("`cargo test`", true, &run("failed")));
        assert!(!lint_proves("`cargo test`와 `npm test`", true, &ok));
        assert!(!lint_proves("시험을 돌린다", true, &ok));
    }

    #[test]
    fn evidence_blocks_two_weeks_after_the_day_it_was_applied() {
        let day = 86_400;
        assert_eq!(
            evidence_gate(Some("1970-01-02"), 2 * day),
            Some((15 * day, false))
        );
        assert_eq!(
            evidence_gate(Some("1970-01-02"), 15 * day),
            Some((15 * day, true))
        );
        // 기록이 없거나 읽히지 않거나 시계가 적용한 날보다 뒤처졌으면 막지 않는다
        assert_eq!(evidence_gate(None, 99 * day), None);
        assert_eq!(evidence_gate(Some("언젠가"), 99 * day), None);
        assert_eq!(evidence_gate(Some("2026-01-01"), 0), None);
    }
}
