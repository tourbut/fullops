//! `PLANS.md` 해석(설계 6.1.2절). 정규식을 쓰지 않는다.

use crate::model::{Plan, PlanRow, PlanStatus, RoleId, TaskKey};

/// `template`은 내장 `PLANS.md` 템플릿이다. 위임 범위에서 안내 문장을 빼는 데만 쓴다.
pub fn parse_plan(text: &str, template: &str) -> Plan {
    // 코드 펜스 안의 줄은 읽지 않는다. 줄 번호가 밀리지 않게 빈 줄로 바꾼다
    let mut fenced = false;
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            let fence = line.trim_start().starts_with("```");
            let skip = fenced || fence;
            fenced ^= fence;
            if skip { "" } else { line }
        })
        .collect();
    let mut plan = Plan::default();
    let mut i = 0;
    while i + 1 < lines.len() {
        let Some(cols) = task_table(lines[i], lines[i + 1]) else {
            i += 1;
            continue;
        };
        i += 2;
        while let Some(cells) = lines.get(i).and_then(|line| cells(line)) {
            row(&cols, &cells, i as u32 + 1, &mut plan);
            i += 1;
        }
    }
    plan.delegation = delegation(&lines, template);
    plan
}

struct Columns {
    key: usize,
    status: usize,
    goal: Option<usize>,
    role: Option<usize>,
    source: Option<usize>,
}

/// 표의 한 줄을 칸으로 나눈다. `|`로 시작하지 않으면 표 줄이 아니다.
fn cells(line: &str) -> Option<Vec<String>> {
    // 파일 머리의 BOM은 뗀다(front matter 파서와 같다)
    let inner = line
        .trim_start_matches('\u{feff}')
        .trim()
        .strip_prefix('|')?;
    let mut out = vec![String::new()];
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                out.last_mut()?.push('|');
            }
            '|' => out.push(String::new()),
            _ => out.last_mut()?.push(c),
        }
    }
    // 줄 끝의 `|` 뒤에 생긴 빈 칸은 칸이 아니다
    if out.last().is_some_and(|c| c.trim().is_empty()) {
        out.pop();
    }
    Some(out)
}

fn is_separator(line: &str) -> bool {
    cells(line).is_some_and(|cs| {
        !cs.is_empty()
            && cs.iter().all(|c| {
                c.contains('-') && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ' | '\t'))
            })
    })
}

/// 헤더 줄과 구분선이 과제 표를 이루면 열 위치를 돌려준다.
fn task_table(header: &str, separator: &str) -> Option<Columns> {
    if !is_separator(separator) {
        return None;
    }
    let heads: Vec<String> = cells(header)?.iter().map(|c| normalize(c)).collect();
    let mut taken = Vec::new();
    let mut find = |words: &[&str]| {
        let at = heads
            .iter()
            .enumerate()
            .position(|(i, h)| !taken.contains(&i) && words.iter().any(|w| h.contains(w)))?;
        taken.push(at);
        Some(at)
    };
    let key = find(&["과제", "키"])?;
    let status = find(&["상태"])?;
    Some(Columns {
        key,
        status,
        goal: find(&["목표", "결과", "다음", "내용"]),
        role: find(&["담당", "책임"]),
        source: find(&["지시서", "원천"]),
    })
}

/// `[글](주소)`는 `글`로 바꾸고 `*`와 `` ` ``를 지운 뒤 앞뒤 공백을 뗀다.
fn normalize(cell: &str) -> String {
    let mut out = String::new();
    let mut rest = cell;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after
            .find(']')
            .filter(|close| after[close + 1..].starts_with('('))
            .and_then(|close| {
                after[close + 2..]
                    .find(')')
                    .map(|end| (close, close + 2 + end))
            });
        match link {
            Some((close, end)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace(['*', '`'], "").trim().to_string()
}

fn row(cols: &Columns, cells: &[String], line: u32, plan: &mut Plan) {
    let cell = |at: Option<usize>| {
        at.and_then(|i| cells.get(i))
            .map(|c| normalize(c))
            .unwrap_or_default()
    };
    let key = cell(Some(cols.key));
    if key.is_empty() {
        return;
    }
    let Ok(key) = TaskKey::new(key) else {
        plan.parse_errors.push(line);
        return;
    };
    let status = cell(Some(cols.status));
    // 사람이 쓰는 표라 담당 칸의 대소문자를 봐준다
    let role = cell(cols.role).to_ascii_lowercase();
    let role_end = role
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(role.len());
    plan.rows.push(PlanRow {
        key,
        goal: cell(cols.goal),
        role: RoleId::new(&role[..role_end]).ok(),
        after: after(&status),
        status: plan_status(&status),
        source: cell(cols.source),
        line,
    });
}

fn plan_status(cell: &str) -> PlanStatus {
    if let Some(rest) = cell.strip_prefix("보류(") {
        return PlanStatus::Held(inside(rest));
    }
    if let Some(rest) = cell.strip_prefix("대기") {
        let rest = rest.trim_start();
        return match rest.strip_prefix('(').or_else(|| rest.strip_prefix('（')) {
            Some(inner) => PlanStatus::WaitHuman(inside(inner)),
            None => PlanStatus::Ready,
        };
    }
    PlanStatus::Other(cell.to_string())
}

/// 여는 괄호 바로 뒤부터 짝이 맞는 닫는 괄호 전까지. 닫히지 않으면 끝까지.
fn inside(rest: &str) -> String {
    let mut depth = 0;
    for (at, c) in rest.char_indices() {
        match c {
            '(' | '（' => depth += 1,
            ')' | '）' if depth == 0 => return rest[..at].trim().to_string(),
            ')' | '）' => depth -= 1,
            _ => {}
        }
    }
    rest.trim().to_string()
}

fn after(status: &str) -> Vec<TaskKey> {
    let Some((_, list)) = status.split_once("선행:") else {
        return Vec::new();
    };
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|token| TaskKey::new(token.trim_end_matches(['.', ')', '）'])).ok())
        .collect()
}

fn delegation(lines: &[&str], template: &str) -> Vec<String> {
    let guide: Vec<&str> = template
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .skip_while(|line| line.trim() != "## 위임 범위")
        .skip(1)
        .take_while(|line| !(line.starts_with("# ") || line.starts_with("## ")))
        .map(|line| line.trim())
        .filter(|line| !line.is_empty() && !guide.contains(line))
        .take(10)
        .map(str::to_string)
        .collect()
}

pub const ASSIGNED: &str = "## 배정 기록";
pub const FOLLOWUPS: &str = "## 완료 보고 후속 요청";
/// 이 줄 수를 넘으면 `merge`가 `plan compact`를 알린다(#162).
pub const COMPACT_AT: usize = 400;

/// 절 머리 다음 줄부터 다음 머리 전까지의 줄 번호(0부터).
fn section(lines: &[&str], heading: &str) -> std::ops::Range<usize> {
    let Some(start) = lines.iter().position(|l| l.trim() == heading) else {
        return 0..0;
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('#'))
        .map_or(lines.len(), |at| start + 1 + at);
    start + 1..end
}

/// 후속 요청 줄 `- [ ] 역할: 글 (KEY)`의 (닫힘, 맡은 과제, 원 과제). 꼴이 다르면 `None`이다.
/// 맡은 과제는 lead가 역할 자리에 과제 키를 적은 줄에만 있다.
fn followup(line: &str) -> Option<(bool, Option<TaskKey>, Option<TaskKey>)> {
    let line = line.trim();
    let done = if line.starts_with("- [ ]") {
        false
    } else if line.starts_with("- [x]") || line.starts_with("- [X]") {
        true
    } else {
        return None;
    };
    let from = line
        .strip_suffix(')')
        .and_then(|l| l.rsplit_once('('))
        .and_then(|(_, k)| TaskKey::new(k.trim()).ok());
    let taker = line[5..].split_once(':');
    let taker = taker.and_then(|(k, _)| TaskKey::new(k.trim()).ok());
    Some((done, taker, from))
}

/// 맡은 과제가 원 과제보다 뒤에 통합된 열린 후속 요청을 `- [x]`로 닫은 글(#162 제안 3). 바뀐 것이 없으면 `None`이다.
/// 원 과제가 통합됐다는 것은 그 일을 했다는 뜻이 아니다. 맡은 과제를 모르거나 그 과제가 먼저 끝났으면 열어 둔다.
/// `landed`는 통합된 시각이다.
pub fn close_followups(text: &str, landed: &dyn Fn(&TaskKey) -> Option<i64>) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let range = section(&lines, FOLLOWUPS);
    let mut changed = false;
    let out = lines
        .iter()
        .enumerate()
        .map(|(i, line)| match followup(line) {
            Some((false, Some(taker), Some(from)))
                if range.contains(&i)
                    && landed(&from).is_some_and(|at| landed(&taker) > Some(at)) =>
            {
                changed = true;
                line.replacen("- [ ]", "- [x]", 1)
            }
            _ => line.to_string(),
        })
        .collect();
    changed.then_some(out)
}

/// `plan compact`가 옮길 줄 번호(0부터).
#[derive(Debug, Default, PartialEq)]
pub struct Compact {
    pub rows: Vec<usize>,
    pub assigned: Vec<usize>,
    pub followups: Vec<usize>,
}

/// 끝난 상태 칸인가: 완료·병합·취소·버림으로 시작한다.
pub fn closed(status: &PlanStatus) -> bool {
    matches!(status, PlanStatus::Other(s)
        if ["완료", "병합", "취소", "버림"].iter().any(|p| s.starts_with(p)))
}

/// 끝난 과제 행(완료·병합·취소·버림, 대기·보류가 섞이면 남긴다)·`cutoff`(YYYY-MM-DD)보다 이른 배정 기록·
/// 닫힌 후속 요청을 고른다. `keep`의 키 행과 꼴이 애매한 줄은 남긴다.
pub fn compact(text: &str, plan: &Plan, keep: &dyn Fn(&TaskKey) -> bool, cutoff: &str) -> Compact {
    let lines: Vec<&str> = text.lines().collect();
    let rows = plan
        .rows
        .iter()
        .filter(|r| match &r.status {
            PlanStatus::Other(s) => closed(&r.status) && !s.contains("대기") && !s.contains("보류"),
            _ => false,
        })
        .filter(|r| !keep(&r.key))
        .map(|r| r.line as usize - 1)
        .collect();
    let assigned = section(&lines, ASSIGNED)
        .filter(|&i| {
            let date = lines[i].trim().strip_prefix("- ").and_then(|l| l.get(..10));
            date.is_some_and(|d| {
                d.len() == 10
                    && d.bytes().enumerate().all(|(at, b)| {
                        if at == 4 || at == 7 {
                            b == b'-'
                        } else {
                            b.is_ascii_digit()
                        }
                    })
                    && d < cutoff
            })
        })
        .collect();
    let followups = section(&lines, FOLLOWUPS)
        .filter(|&i| followup(lines[i]).is_some_and(|(done, ..)| done))
        .collect();
    Compact {
        rows,
        assigned,
        followups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_picks_finished_records_only() {
        let text = "# 현재 작업\n\n\
| 과제 키 | 목표 | 담당 | 상태 | 원천 |\n|---|---|---|---|---|\n\
| A-1 | 끝 | dev | 완료(abc1234) | x |\n\
| A-2 | 진행 | dev | 대기 | x |\n\
| A-3 | 끝났지만 배포 | dev | 완료(배포 대기) | x |\n\
| A-4 | 버림 | dev | 버림: 중복 | x |\n\
| A-5 | 끝 상태 확인 중 | dev | 완료(1) | x |\n\n\
## 배정 기록\n\n\
- 2026-10-01 09:00 A-1 → dev | 첫\n\
- 2026-12-10 09:00 A-2 → dev | 첫\n\
- 손으로 쓴 메모\n\n\
## 완료 보고 후속 요청\n\n\
- [x] dev: 닫힘 (A-9)\n\
- [ ] dev: 원 과제 통합 (A-1)\n\
- [ ] dev: 원 과제 미통합 (A-2)\n\
- [ ] dev: 키 없음\n";
        let plan = parse_plan(text, "");
        let a = |k: &str| TaskKey::new(k).unwrap();
        let got = compact(text, &plan, &|k| *k == a("A-5"), "2026-12-01");
        let at = |s: &str| text.lines().position(|l| l.contains(s)).unwrap();
        assert_eq!(got.rows, [at("| A-1"), at("| A-4")]);
        assert_eq!(got.assigned, [at("09:00 A-1")]);
        assert_eq!(got.followups, [at("닫힘")]);
        // 원 과제가 통합된 것만으로는 닫지 않는다
        assert!(close_followups(text, &|k| (*k == a("A-1")).then_some(1)).is_none());
    }

    #[test]
    fn a_followup_closes_when_its_taker_landed_after_it_was_written() {
        let text = "## 완료 보고 후속 요청\n\n\
- [ ] B-1: 뒤에 끝난 과제가 맡음 (A-1)\n\
- [ ] B-2: 먼저 끝난 과제가 맡음 (A-1)\n\
- [ ] B-3: 아직 안 끝남 (A-1)\n\
- [ ] B-1: 원 과제를 모름\n\
- [ ] dev: 맡은 과제를 모름 (A-1)\n\n\
## 다른 절\n\n- [ ] B-1: 다른 절 (A-1)\n";
        let landed = |k: &TaskKey| match k.as_str() {
            "A-1" => Some(20),
            "B-1" => Some(30),
            "B-2" => Some(10),
            _ => None,
        };
        let done = "- [ ] B-1: 뒤에 끝난";
        let want = text.replacen(done, &done.replace("[ ]", "[x]"), 1);
        assert_eq!(close_followups(text, &landed), Some(want));
        assert!(close_followups(text, &|_| None).is_none());
    }

    const TEMPLATE: &str = "# 현재 작업\n\n| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n|---|---|---|---|---|\n\n\
## 위임 범위\n\n사용자가 묻지 않고 이어 가도 된다고 한 범위를 적는다.\n";

    const PLAN: &str = "# 현재 작업\n\n\
| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n\
|---|---|---|---|---|\n\
| **PAY-12** | 결제 재시도 | dev (서버) | 대기 | [요청](docs/requests/pay-12.md) |\n\
| `PAY-13` | 영수증 | art | 대기 선행: PAY-12, PAY-11. | 사용자 지시 11-13 |\n\
| PAY-14 | 배포 | dev | 대기(사람: 배포) | 승인 |\n\
| PAY-15 | 정리 | DEV | 대기（사람: 결정 D003） | 승인 |\n\
| PAY-16 | 실험 | | 보류(범위 미정 (다음 분기), 선행: PAY-12) | |\n\
| PAY-17 | 끝남 | dev | 완료(4f0c1a2) | 승인 |\n\
| 결제 17 | 문법 오류 | dev | 대기 | 승인 |\n\
|  | 빈 키 | dev | 대기 | 승인 |\n\
\n\
| 이름 | 값 |\n|---|---|\n| X-1 | 과제 표가 아니다 |\n\
\n\
## 위임 범위\n\n\
사용자가 묻지 않고 이어 가도 된다고 한 범위를 적는다.\n\
- 2026-11-13 \"결제 묶음은 묻지 말고 끝까지\"\n\n\
## 완료 보고 후속 요청\n\n- [ ] tester: 독립 QA (PAY-12)\n";

    #[test]
    fn reads_task_table() {
        let plan = parse_plan(PLAN, TEMPLATE);
        let keys: Vec<&str> = plan.rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            ["PAY-12", "PAY-13", "PAY-14", "PAY-15", "PAY-16", "PAY-17"]
        );
        assert_eq!(plan.parse_errors, [11]);

        let row = &plan.rows[0];
        assert_eq!(
            (row.goal.as_str(), row.source.as_str(), row.line),
            ("결제 재시도", "요청", 5)
        );
        assert_eq!(row.role.as_ref().map(RoleId::as_str), Some("dev"));
        assert_eq!(row.status, PlanStatus::Ready);

        let after: Vec<&str> = plan.rows[1].after.iter().map(TaskKey::as_str).collect();
        assert_eq!(
            (plan.rows[1].status.clone(), after),
            (PlanStatus::Ready, vec!["PAY-12", "PAY-11"])
        );
        assert_eq!(
            plan.rows[2].status,
            PlanStatus::WaitHuman("사람: 배포".into())
        );
        assert_eq!(
            plan.rows[3].status,
            PlanStatus::WaitHuman("사람: 결정 D003".into())
        );
        assert_eq!(plan.rows[3].role.as_ref().map(RoleId::as_str), Some("dev"));
        assert_eq!(
            plan.rows[4].status,
            PlanStatus::Held("범위 미정 (다음 분기), 선행: PAY-12".into())
        );
        // 괄호 안에 적은 선행의 마지막 키가 버려지지 않는다
        assert_eq!(plan.rows[4].after.len(), 1);
        assert_eq!(plan.rows[4].source, "");
        assert_eq!(
            plan.rows[5].status,
            PlanStatus::Other("완료(4f0c1a2)".into())
        );
    }

    #[test]
    fn reads_delegation_without_template_lines() {
        let plan = parse_plan(PLAN, TEMPLATE);
        assert_eq!(
            plan.delegation,
            ["- 2026-11-13 \"결제 묶음은 묻지 말고 끝까지\""]
        );
        assert!(parse_plan("", TEMPLATE).rows.is_empty());
        // 코드 펜스 안의 표는 읽지 않고 줄 번호는 그대로다
        let fenced = format!("```\n{PLAN}```\n| 과제 | 상태 |\n|---|---|\n| Z-1 | 대기 |\n");
        let plan = parse_plan(&fenced, TEMPLATE);
        assert_eq!(plan.rows.len(), 1);
        assert_eq!(plan.rows[0].line as usize, fenced.lines().count());
        assert!(parse_plan("| 과제 | 상태 |\n", TEMPLATE).rows.is_empty());
    }
}
