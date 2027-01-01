//! 문서 front matter와 산출물 인덱스의 검사. `lint_rules.rs`에서 옮겼다.

use super::*;

// ---- 문서 front matter ----

/// 문서 상태 어휘(설계 8.12절).
pub const DOC_STATUSES: [&str; 3] = ["draft", "review", "approved"];
const DOC_REQUIRED: [&str; 6] = ["id", "title", "status", "updated", "owner", "summary"];
const DOC_LISTS: [&str; 4] = ["tasks", "upstream", "downstream", "describes"];
/// front matter를 쓰는 순서. 모르는 키는 그 뒤에 이름순이다.
const DOC_ORDER: [&str; 11] = [
    "id",
    "title",
    "status",
    "statuses",
    "updated",
    "owner",
    "tasks",
    "upstream",
    "downstream",
    "describes",
    "summary",
];
fn value<'a>(fm: &'a FrontMatter, name: &str) -> Option<&'a FmValue> {
    fm.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

/// 문서가 가진 산출물 ID들. `id`가 목록이면 그 목록이다.
pub fn identities(fm: &FrontMatter) -> Vec<String> {
    match value(fm, "id") {
        Some(FmValue::List(ids)) => ids.clone(),
        Some(FmValue::Text(id)) if !id.is_empty() => vec![id.clone()],
        _ => Vec::new(),
    }
}

/// 산출물 하나의 상태: `statuses[<ID>]`, 없으면 `status`다.
pub fn document_status<'a>(fm: &'a FrontMatter, doc_id: Option<&str>) -> Option<&'a str> {
    doc_id
        .and_then(|id| fm.map("statuses")?.get(id))
        .map(String::as_str)
        .or_else(|| fm.get("status"))
}

fn is_doc_id(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 3 && b[0] == b'D' && b[1].is_ascii_digit() && b[2].is_ascii_digit()
}

fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// 정해진 순서(설계 8.12절)로 다시 늘어놓는다. 목록 필드에 글이 있으면 원소 하나짜리 목록으로 바꾼다.
pub fn ordered(fm: &FrontMatter) -> FrontMatter {
    let mut fields = fm.fields.clone();
    let rank = |name: &str| DOC_ORDER.iter().position(|k| *k == name);
    fields.sort_by(|(a, _), (b, _)| match (rank(a), rank(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(b),
    });
    for (name, value) in &mut fields {
        if let (true, FmValue::Text(text)) = (DOC_LISTS.contains(&name.as_str()), &*value) {
            *value = FmValue::List(vec![text.clone()]);
        }
    }
    FrontMatter { fields }
}

/// 문서 front matter의 규칙 위반(설계 8.12절. 판정은 1.24.0과 같다). 빈 목록이면 통과다.
/// `doc_id`는 이 문서를 원천으로 가진 산출물 ID, `index_status`는 인덱스 표의 상태다.
pub fn doc_problems(text: &str, doc_id: Option<&str>, index_status: Option<&str>) -> Vec<String> {
    let Ok((fm, body_at)) = parse_front_matter(text) else {
        return vec!["front matter 없음".into()];
    };
    let blank = |name: &str| match value(&fm, name) {
        None => true,
        Some(FmValue::Text(text)) => text.trim().is_empty(),
        Some(_) => false,
    };
    let mut found: Vec<String> = DOC_REQUIRED
        .iter()
        .filter(|k| (**k != "id" || doc_id.is_some()) && blank(k))
        .map(|k| format!("필수 필드 없음: {k}"))
        .collect();
    let ids = identities(&fm);
    if let Some(doc_id) = doc_id {
        if value(&fm, "id").is_some() {
            let mut unique = ids.clone();
            unique.sort();
            unique.dedup();
            if ids.is_empty() || unique.len() != ids.len() || !ids.iter().all(|i| is_doc_id(i)) {
                found.push("id는 산출물 ID 또는 중복 없는 ID 목록이어야 함".into());
            }
        }
        if !ids.is_empty() && !ids.iter().any(|i| i == doc_id) {
            found.push(format!("id가 {doc_id}가 아님: {}", ids.join(", ")));
        }
    }
    match value(&fm, "status") {
        Some(FmValue::Text(s)) if s.is_empty() || DOC_STATUSES.contains(&s.as_str()) => {}
        Some(FmValue::Text(s)) => {
            found.push(format!("status는 draft/review/approved 중 하나: {s}"))
        }
        Some(_) => found.push("status는 draft/review/approved 중 하나".into()),
        None => {}
    }
    match value(&fm, "updated") {
        Some(FmValue::Text(d)) if d.is_empty() || is_date(d) => {}
        Some(FmValue::Text(d)) => found.push(format!("updated는 YYYY-MM-DD: {d}")),
        Some(_) => found.push("updated는 YYYY-MM-DD".into()),
        None => {}
    }
    for name in DOC_LISTS {
        if matches!(value(&fm, name), Some(FmValue::Text(_) | FmValue::Map(_))) {
            found.push(format!("{name}는 [a, b] 목록"));
        }
    }
    let statuses_ok = match value(&fm, "statuses") {
        None => true,
        Some(FmValue::Map(map)) => map
            .iter()
            .all(|(k, v)| ids.contains(k) && DOC_STATUSES.contains(&v.as_str())),
        Some(_) => false,
    };
    if !statuses_ok {
        found.push("statuses는 소유한 산출물 ID와 draft/review/approved 상태의 객체여야 함".into());
    }
    if let (Some(index), Some(effective)) = (index_status, document_status(&fm, doc_id))
        && DOC_STATUSES.contains(&index)
        && DOC_STATUSES.contains(&effective)
        && index != effective
    {
        found.push(format!(
            "인덱스 상태({index})와 문서 상태({effective})가 다름"
        ));
    }
    let bom = text.len() - text.trim_start_matches('\u{feff}').len();
    let block = text.get(bom..body_at).unwrap_or("");
    if found.is_empty() && !ordered(&fm).same_format(&block.replace("\r\n", "\n")) {
        found.push("정해진 형식과 다름(필드 순서·목록 표기·주석)".into());
    }
    found
}

// ---- 산출물 인덱스 ----

/// 산출물 인덱스 `docs/deliverables/README.md`의 표를 읽는다.
/// 행은 칸이 다섯(`ID | 단계 | 산출물 | 원천 | 상태`)이고 첫 칸이 `D` + 숫자 두 자리인 표 줄이다. 그 밖의 줄은 읽지 않는다.
/// `title`은 산출물 칸, `summary`는 단계 칸, `status`는 상태 칸의 글 그대로다.
/// `sources`는 원천 칸의 백틱 안 글마다 첫 공백 앞까지를 `.fullops/` 뒤에 붙인 레포 상대 경로다. `/`로 끝나면 그 폴더 아래의 Markdown 파일들이다.
/// 같은 ID가 두 번 나오면 뒤의 행이 이긴다.
pub fn parse_deliverable_index(text: &str) -> Vec<DeliverableRow> {
    let mut rows: Vec<DeliverableRow> = Vec::new();
    for line in text.lines() {
        let Some(inner) = line.trim().strip_prefix('|') else {
            continue;
        };
        let cells: Vec<&str> = inner
            .strip_suffix('|')
            .unwrap_or(inner)
            .split('|')
            .map(str::trim)
            .collect();
        let [id, stage, title, source, status] = cells[..] else {
            continue;
        };
        if !is_doc_id(id) {
            continue;
        }
        // 백틱으로 나눈 조각 가운데 홀수 번째가 백틱 안이다
        let sources = source
            .split('`')
            .skip(1)
            .step_by(2)
            .filter_map(|code| code.split(' ').next().filter(|p| !p.is_empty()))
            .map(layout::at)
            .collect();
        let row = DeliverableRow {
            id: id.into(),
            title: title.into(),
            summary: stage.into(),
            status: status.into(),
            sources,
        };
        match rows.iter_mut().find(|r| r.id == row.id) {
            Some(same) => *same = row,
            None => rows.push(row),
        }
    }
    rows
}

/// 레포 상대 경로가 그 산출물의 원천인가. 원천이 파일이면 같은 경로, 폴더면 그 안의 Markdown이다.
pub fn owns(row: &DeliverableRow, path: &str) -> bool {
    row.sources.iter().any(|source| {
        path == source
            || (source.ends_with('/') && path.starts_with(source.as_str()) && path.ends_with(".md"))
    })
}

/// DOC-002(산출물 원천 문서)와 DOC-003(그 밖의 `.fullops/**/*.md`). `exclude`는 템플릿 기본값을 뺀 것만 따른다(`doc_excludes`).
/// 보관(`archive/`)과 리뷰 기록(`tasks/*/reviews/`)은 둘 다 대상이 아니다.
pub fn doc_findings(path: &str, text: &str, index: &[DeliverableRow]) -> Vec<LintFinding> {
    let Some(relative) = layout::inside(path) else {
        return Vec::new();
    };
    // 과제 폴더 안의 자리: `reviews/`와 폴더 바로 아래 파일(끝난 지시서, 요청 원문)은 기록이다
    let in_task = relative
        .strip_prefix("tasks/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(_, inner)| inner);
    if relative.starts_with("archive/") || in_task.is_some_and(|i| i.starts_with("reviews/")) {
        return Vec::new();
    }
    let hit = |code: &str, problem: String, id: &str| {
        let args = [problem, relative.to_string(), id.to_string()];
        finding(code, Severity::Error, path, None, &args)
    };
    let owners: Vec<&DeliverableRow> = index.iter().filter(|row| owns(row, path)).collect();
    if !owners.is_empty() {
        return owners
            .iter()
            .filter(|row| row.status != "범위 밖")
            .flat_map(|row| {
                doc_problems(text, Some(&row.id), Some(&row.status))
                    .into_iter()
                    .map(|p| hit("DOC-002", p, &row.id))
            })
            .collect();
    }
    let name = relative.rsplit('/').next().unwrap_or(relative);
    // 인박스·끝난 지시서·템플릿과 init이 깐 안내 문서(guide/rules/·guide/agents/·FULLOPS.md·lint.md·project.md·
    // PLANS.md·산출물 인덱스)는 공통 front matter를 요구하지 않는다
    let exempt = ["inbox/", "templates/", "guide/rules/", "guide/agents/"]
        .iter()
        .any(|dir| relative.starts_with(dir))
        || in_task.is_some_and(|inner| !inner.contains('/'))
        || name.starts_with('_')
        || [
            "guide/FULLOPS.md",
            "guide/lint.md",
            "guide/project.md",
            "PLANS.md",
            "docs/deliverables/README.md",
        ]
        .contains(&relative);
    if exempt || !path.ends_with(".md") || text.trim().is_empty() {
        return Vec::new();
    }
    doc_problems(text, None, None)
        .into_iter()
        .map(|p| hit("DOC-003", p, ""))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 글 값의 따옴표만 다른 것은 통과한다. 그 밖의 모양 차이와 틀린 값은 그대로 막는다.
    #[test]
    fn only_quotes_of_text_values_may_differ() {
        let doc = |title: &str, rest: &str| {
            format!(
                "---\ntitle: {title}\nstatus: draft\nupdated: 2026-12-01\nowner: dev\nsummary: 요약\n{rest}---\n\n# 글\n"
            )
        };
        let problems = |text: &str| doc_problems(text, None, None);
        for title in [
            "설계 (1차)",
            "\"설계 (1차)\"",
            "'설계 (1차)'",
            "설계, 구현",
            "\"설계, 구현\"",
            "설계: 1차",
        ] {
            let text = doc(title, "");
            assert!(problems(&text).is_empty(), "{title}: {:?}", problems(&text));
            let crlf = text.replace('\n', "\r\n");
            assert!(problems(&crlf).is_empty(), "{title}");
        }
        let good = doc("설계", "");
        for bad in [
            doc("설계  # 주석", ""),
            doc("\"설계\"  # 주석", ""),
            doc(" 설계", ""),
            doc("'it''s'", ""),
            doc("설계", "tasks: [\"A-1\"]\n"),
            doc("설계", "tasks: [A-1,A-2]\n"),
            doc("설계", "title: 설계\n"),
            doc("설계", "이름 없는 줄\n"),
            good.replace("owner: dev\nsummary: 요약\n", "summary: 요약\nowner: dev\n"),
        ] {
            assert!(problems(&bad)[0].contains("정해진 형식과 다름"), "{bad}");
        }
        for (from, to) in [
            ("owner: dev\n", ""),
            ("status: draft", "status: \"done\""),
            ("updated: 2026-12-01", "updated: \"2026/12/01\""),
        ] {
            assert!(!problems(&good.replace(from, to)).is_empty(), "{to}");
        }
    }
}
