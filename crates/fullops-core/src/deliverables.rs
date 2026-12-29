//! 바뀐 코드·설계에서 영향받는 산출물 찾기와 정리 후보(설계 8.12절). 글과 경로 목록만 받는 순수 판정이다.
//! 근거는 문서에 이미 있는 것뿐이다: 머리글(`describes`·`upstream`·`downstream`), 백틱 안의 경로와 이름, 문서 링크, ID.

use crate::frontmatter::{FrontMatter, parse_front_matter};
use crate::layout;
use crate::lint_rules::{globs, hunk, is_test, owns, unquote};
use crate::model::DeliverableRow;
use std::collections::{BTreeMap, BTreeSet};

/// `.fullops/docs/` 아래 Markdown 하나. `old`는 기준 시점의 글이고 새 문서면 없다.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub path: String,
    pub old: Option<String>,
    pub new: String,
}

/// 기준부터 지금까지 바뀐 것.
#[derive(Debug, Clone, Default)]
pub struct Delta {
    /// 더하거나 고친 경로.
    pub changed: Vec<String>,
    /// 지웠거나 이름을 바꾼 옛 경로.
    pub gone: Vec<String>,
    /// `git diff -U0`의 글.
    pub diff: String,
    /// 기준 시점의 산출물 인덱스.
    pub old_rows: Vec<DeliverableRow>,
}

/// 영향받는 산출물 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub ids: Vec<String>,
    /// 본문이 바뀌었다. 머리글·날짜·개정이력만 바뀐 것은 아니다.
    pub fixed: bool,
    /// 참이면 고치거나 까닭을 적어야 하고, 거짓이면 참고다.
    pub sure: bool,
    pub why: String,
}

impl Hit {
    fn file(&self) -> &str {
        name_of(&self.path)
    }

    /// 사람에게 보일 이름: `D05(interface-design.md)`.
    pub fn label(&self) -> String {
        match self.ids.is_empty() {
            true => self.file().to_string(),
            false => format!("{}({})", self.ids.join("·"), self.file()),
        }
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn split(text: &str) -> (FrontMatter, &str) {
    match parse_front_matter(text) {
        Ok((fm, at)) => (fm, text.get(at..).unwrap_or("")),
        Err(_) => (FrontMatter::default(), text),
    }
}

/// 목록 필드의 값. 글 하나로 적은 것도 받는다.
fn list(fm: &FrontMatter, name: &str) -> Vec<String> {
    match fm.list(name) {
        Some(items) => items.to_vec(),
        None => fm.get(name).map(str::to_string).into_iter().collect(),
    }
}

/// 견줄 본문: 머리글·개정이력 절·날짜·공백을 뺀 글.
fn substance(text: &str) -> String {
    let (_, body) = split(text);
    let mut history = false;
    let mut out = String::new();
    for line in body.lines() {
        if line.starts_with('#') {
            let title = line.replace(' ', "");
            history = title.contains("개정이력") || title.contains("변경이력");
        }
        if history {
            continue;
        }
        for word in line.split_whitespace() {
            let bare = word.trim_matches(|c: char| !c.is_ascii_digit());
            let date = bare.len() == 10
                && bare.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => matches!(b, b'-' | b'.' | b'/'),
                    _ => b.is_ascii_digit(),
                });
            out.push_str(&if date {
                word.replace(bare, "")
            } else {
                word.to_string()
            });
        }
    }
    out
}

/// 본문이 바뀌었는가.
pub fn body_changed(old: Option<&str>, new: &str) -> bool {
    old.is_none_or(|old| substance(old) != substance(new))
}

/// 요구사항·화면·API 같은 ID(`API-12`, `FR-PAY-3`). 문자 집합 이름은 ID가 아니다.
fn is_id(token: &str) -> bool {
    let Some((head, number)) = token.rsplit_once('-') else {
        return false;
    };
    (1..=3).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
        && !["UTF", "SHA", "ISO", "RFC"].contains(&head)
        && head
            .split('-')
            .all(|p| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_uppercase()))
}

/// 코드 이름으로 볼 낱말: 다섯 글자 이상이고 안쪽에 `_`나 소문자 뒤 대문자가 있다. 보통 영어 낱말은 뺀다.
fn is_name(token: &str) -> bool {
    let camel = token
        .as_bytes()
        .windows(2)
        .any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase());
    token.len() >= 5
        && !token.starts_with(|c: char| c.is_ascii_digit())
        && (camel || token.trim_matches('_').contains('_'))
}

fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|t| is_name(t))
}

fn ids(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|t| is_id(t))
}

/// 파일마다 이름이 더해진 횟수에서 빠진 횟수를 뺀 값. 자리만 옮긴 이름은 상쇄된다.
/// ID는 상쇄하지 않는다: 그 ID의 내용만 고친 줄은 양쪽에 같은 ID가 있다.
fn net(diff: &str) -> BTreeMap<String, BTreeMap<String, i64>> {
    let mut out: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    let (mut old, mut current) = (String::new(), String::new());
    let mut lines = diff.split('\n');
    while let Some(line) = lines.next() {
        let path = |rest: &str, side: &str| {
            let rest = rest.trim_end_matches('\r');
            let path = unquote(rest.strip_suffix('\t').unwrap_or(rest));
            path.strip_prefix(side).map(str::to_string)
        };
        if let Some(rest) = line.strip_prefix("--- ") {
            old = path(rest, "a/").unwrap_or_default();
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            current = path(rest, "b/").unwrap_or_else(|| old.clone());
        } else if let Some((removed, _, added)) = hunk(line) {
            let counts = out.entry(current.clone()).or_default();
            let mut left = removed + added;
            while left > 0 {
                let Some(body) = lines.next() else { break };
                if body.starts_with('\\') {
                    continue;
                }
                left -= 1;
                let step = if body.starts_with('+') { 1 } else { -1 };
                let text = body.get(1..).unwrap_or("");
                for name in names(text) {
                    *counts.entry(name.to_string()).or_default() += step;
                }
                for id in ids(text) {
                    *counts.entry(id.to_string()).or_default() += 1;
                }
            }
        }
    }
    out
}

/// 백틱 안의 글들. 코드 블록의 울타리 줄은 뺀다.
fn spans(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .flat_map(|l| l.split('`').skip(1).step_by(2))
}

/// 문서가 가리키는 경로: 백틱 안의 한 낱말(`경로:줄`이면 경로)과, 문서 위치에서 푼 링크 대상.
fn refs(path: &str, text: &str) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = spans(text)
        .filter(|s| !s.contains(char::is_whitespace) && s.contains(['.', '/']))
        .map(|s| {
            let (head, line) = s.split_once(':').unwrap_or((s, ""));
            match line.starts_with(|c: char| c.is_ascii_digit()) {
                true => head.to_string(),
                false => s.to_string(),
            }
        })
        .collect();
    let targets = text.split("](").skip(1);
    for target in targets.filter_map(|rest| Some(rest.split_once(')')?.0)) {
        let target = target.split('#').next().unwrap_or("");
        if target.is_empty() || target.contains("://") {
            continue;
        }
        let mut parts: Vec<&str> = path.split('/').collect();
        parts.pop();
        for part in target.split('/') {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        out.insert(parts.join("/"));
    }
    out
}

/// 레포의 경로 목록. 이름만 적은 글이 어느 파일인지 정할 때 쓴다.
struct Tree<'a> {
    paths: &'a BTreeSet<String>,
    names: BTreeMap<&'a str, usize>,
}

impl<'a> Tree<'a> {
    fn new(paths: &'a BTreeSet<String>) -> Self {
        let mut names = BTreeMap::new();
        for path in paths.iter().filter(|p| layout::inside(p).is_none()) {
            *names.entry(name_of(path)).or_default() += 1;
        }
        Self { paths, names }
    }

    /// `written`이 `path`를 가리키는가. 이름만 적었으면 그 이름의 파일이 레포에 하나뿐일 때만이다.
    fn points(&self, written: &str, path: &str) -> bool {
        if written.contains('/') {
            return written == path;
        }
        let others = self.names.get(written).copied().unwrap_or(0);
        written == name_of(path) && others <= usize::from(self.paths.contains(path))
    }

    /// 파일이거나 폴더로 있는가.
    fn has(&self, path: &str) -> bool {
        let path = path.trim_end_matches('/');
        let folder = format!("{path}/");
        self.paths.contains(path)
            || self
                .paths
                .range(folder.clone()..)
                .next()
                .is_some_and(|p| p.starts_with(&folder))
    }
}

/// 문서 머리에서 그 문서가 대체됐다고 표시한 줄. 본문에 "…로 대체했다"고 적은 것은 표시가 아니다.
pub fn superseded(text: &str) -> bool {
    let (_, body) = split(text);
    body.lines()
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .any(|l| {
            let l = l.trim_start_matches(|c: char| " \t>#*-_[(".contains(c));
            let done = ["대체됨", "대체됐", "대체되었"];
            l.starts_with("대체됨")
                || l.to_lowercase().starts_with("superseded by")
                || (l.starts_with("상태") || l.starts_with("이 문서는"))
                    && done.iter().any(|w| l.contains(w))
        })
}

/// 정리 대상에서 빼는 기록: 결정, 운영·배포, 승인, 라이선스, 회의록, 보관.
fn protected(path: &str) -> bool {
    let lower = path.to_lowercase();
    let folder = [
        "adr",
        "decisions",
        "operations",
        "releases",
        "archive",
        "meeting-logs",
        "deliverables",
    ];
    let word = [
        "adr-", "decision", "deploy", "runbook", "release", "approv", "consent", "licen", "notice",
        "결정", "배포", "승인",
    ];
    lower.split('/').any(|part| folder.contains(&part)) || word.iter().any(|w| lower.contains(w))
}

/// 견줄 문서 하나의 읽은 값.
struct Read<'a> {
    doc: &'a Doc,
    ids: Vec<String>,
    describes: Vec<String>,
    upstream: Vec<String>,
    downstream: Vec<String>,
    refs: BTreeSet<String>,
    names: BTreeSet<&'a str>,
    marks: BTreeSet<&'a str>,
}

impl<'a> Read<'a> {
    fn new(doc: &'a Doc, rows: &[DeliverableRow]) -> Self {
        let (fm, _) = split(&doc.new);
        // 고치면서 지운 이름도 근거라 기준 시점의 글에서 찾는다
        let text = doc.old.as_deref().unwrap_or(&doc.new);
        let owners = rows
            .iter()
            .filter(|r| r.status != "범위 밖" && owns(r, &doc.path));
        let (links, describes) = list(&fm, "describes")
            .into_iter()
            .partition(|d| rows.iter().any(|r| &r.id == d));
        Self {
            doc,
            ids: owners.map(|r| r.id.clone()).collect(),
            describes,
            upstream: [list(&fm, "upstream"), links].concat(),
            downstream: list(&fm, "downstream"),
            refs: refs(&doc.path, text),
            names: spans(text).flat_map(names).collect(),
            marks: ids(text).collect(),
        }
    }

    /// 이 문서가 `other` 뒤에 이어지는가.
    fn follows(&self, other: &Read) -> bool {
        self.upstream.iter().any(|id| other.ids.contains(id))
            || other.downstream.iter().any(|id| self.ids.contains(id))
    }
}

fn few<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let all: Vec<&str> = items.into_iter().collect();
    let shown: Vec<String> = all.iter().take(3).map(|i| format!("`{i}`")).collect();
    match all.len() - shown.len() {
        0 => shown.join(", "),
        n => format!("{} 외 {n}개", shown.join(", ")),
    }
}

/// 바뀐 코드와 설계에서 영향받는 산출물. 대상은 인덱스의 원천과 `describes`를 적은 문서다.
/// `tracked`는 지금 레포의 경로 전부다. 확실한 것(`sure`)이 먼저다.
pub fn impact(
    rows: &[DeliverableRow],
    docs: &[Doc],
    delta: &Delta,
    tracked: &BTreeSet<String>,
) -> Vec<Hit> {
    let tree = Tree::new(tracked);
    let outside = |p: &&String| layout::inside(p).is_none();
    let code: Vec<&String> = delta
        .changed
        .iter()
        .filter(outside)
        .filter(|p| !is_test(p) && !p.ends_with(".md"))
        .collect();
    let gone: Vec<&String> = delta
        .gone
        .iter()
        .filter(outside)
        .filter(|p| !tracked.contains(*p))
        .collect();
    let all: Vec<Read> = docs
        .iter()
        .filter(|d| d.path != layout::deliverables_index())
        .map(|d| Read::new(d, rows))
        .collect();
    let (targets, rest): (Vec<Read>, Vec<Read>) = all
        .into_iter()
        .partition(|r| !r.ids.is_empty() || !r.describes.is_empty());

    let per_file = net(&delta.diff);
    // 과제 키는 요구사항 ID와 꼴이 같다: 과제 폴더(`<키>-DEV` 포함), 머리글의 `tasks`, 문서 이름에 있으면 과제 키다
    let logged: Vec<String> = docs
        .iter()
        .flat_map(|d| list(&split(&d.new).0, "tasks"))
        .collect();
    let task = |id: &str| {
        let dir = layout::task_dir(id);
        let folder = tracked.range(dir.clone()..).next();
        folder.is_some_and(|p| p.starts_with(&dir))
            || logged.iter().any(|key| key.starts_with(id))
            || docs.iter().any(|d| d.path.contains(id))
    };
    let sum = |paths: &[&str]| {
        let mut moved: BTreeMap<&str, i64> = BTreeMap::new();
        for (name, count) in paths.iter().filter_map(|p| per_file.get(*p)).flatten() {
            *moved.entry(name).or_default() += count;
        }
        moved.retain(|_, count| *count != 0);
        moved
    };
    let everything: Vec<&str> = code.iter().chain(&gone).map(|p| p.as_str()).collect();
    let everywhere = sum(&everything);
    // 여러 문서가 함께 쓰는 이름은 어느 문서의 것인지 말해 주지 못한다
    let known = |name: &str| targets.iter().filter(|t| t.names.contains(name)).count();

    let mut hits: Vec<Hit> = Vec::new();
    for t in &targets {
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        let set = globs(&t.describes);
        let told: Vec<&str> = delta
            .changed
            .iter()
            .chain(&delta.gone)
            .filter(|p| **p != t.doc.path && set.is_match(p))
            .map(String::as_str)
            .collect();
        if !told.is_empty() {
            sure.push(format!("머리글에 적은 {}", few(told)));
        }
        let dead = gone
            .iter()
            .filter(|p| t.refs.iter().any(|r| tree.points(r, p)));
        let dead: Vec<&str> = dead.map(|p| p.as_str()).collect();
        if !dead.is_empty() {
            sure.push(format!("없어진 {}를 가리킴", few(dead)));
        }
        let paths = code
            .iter()
            .filter(|p| t.refs.iter().any(|r| tree.points(r, p)));
        let paths: Vec<&str> = paths.map(|p| p.as_str()).collect();
        // 가리키는 파일에서 바뀐 이름이면 넷 중 하나까지, 다른 파일이면 두 문서까지만 쓰는 이름을 본다
        let pick = |moved: &BTreeMap<&str, i64>, most: usize| -> Vec<&str> {
            let names = t.names.iter().filter(|n| moved.contains_key(*n));
            names.filter(|n| known(n) <= most).copied().collect()
        };
        let shared = pick(&sum(&paths), (targets.len() / 4).max(2));
        let rare = pick(&everywhere, 2);
        if !paths.is_empty() && !shared.is_empty() {
            sure.push(format!("{}의 {}", few(paths), few(shared)));
        } else if rare.len() >= 3 {
            sure.push(format!("바뀐 이름 {}", few(rare)));
        } else if !paths.is_empty() {
            maybe.push(format!("경로 {}", few(paths)));
        } else if rare.len() == 2 {
            maybe.push(format!("바뀐 이름 {}", few(rare)));
        }
        for source in &targets {
            let changed = body_changed(source.doc.old.as_deref(), &source.doc.new);
            if source.doc.path == t.doc.path || !changed {
                continue;
            }
            let follows = t.follows(source);
            let empty = BTreeMap::new();
            let moved = per_file.get(&source.doc.path).unwrap_or(&empty);
            let moved: Vec<&str> = moved
                .iter()
                .filter(|(_, c)| **c != 0)
                .map(|(token, _)| token.as_str())
                .collect();
            let marks = moved.iter().filter(|m| is_id(m) && !task(m));
            let told = |m: &str| t.marks.contains(m) || t.describes.iter().any(|d| d == m);
            let marks: Vec<&str> = marks.filter(|m| told(m)).copied().collect();
            let words: Vec<&str> = moved
                .iter()
                .filter(|m| t.names.contains(*m))
                .copied()
                .collect();
            let from = name_of(&source.doc.path);
            // 앞 단계 문서는 뒤 문서가 바뀌었다고 고칠 것이 아니다
            if !marks.is_empty() && !source.follows(t) {
                sure.push(format!("{from}의 {}", few(marks)));
            } else if follows && !words.is_empty() {
                sure.push(format!("{from}의 {}", few(words)));
            } else if follows {
                maybe.push(format!("앞 문서 {from}"));
            }
        }
        if sure.is_empty() && maybe.is_empty() {
            continue;
        }
        let is_sure = !sure.is_empty();
        sure.truncate(2);
        maybe.truncate(2);
        hits.push(Hit {
            path: t.doc.path.clone(),
            ids: t.ids.clone(),
            fixed: body_changed(t.doc.old.as_deref(), &t.doc.new),
            sure: is_sure,
            why: if is_sure { sure } else { maybe }.join("; "),
        });
    }

    // 이번에 쓸모를 잃은 문서: 가리키던 코드가 모두 없어졌거나 인덱스의 원천에서 빠졌다
    for r in rest.iter().filter(|r| !protected(&r.doc.path)) {
        let lost = gone.iter().any(|p| r.refs.iter().any(|w| w == *p));
        let alive = r
            .refs
            .iter()
            .any(|w| w.contains('/') && layout::inside(w).is_none() && tree.has(w));
        let dropped = delta.old_rows.iter().any(|row| owns(row, &r.doc.path));
        let why = match (dropped, lost && !alive) {
            (true, _) => "산출물 인덱스에서 빠진 옛 문서",
            (_, true) => "설명하던 코드가 모두 없어진 문서",
            _ => continue,
        };
        hits.push(Hit {
            path: r.doc.path.clone(),
            ids: Vec::new(),
            fixed: superseded(&r.doc.new),
            sure: true,
            why: format!("{why}. 지우거나 맨 위에 `대체됨: <새 문서>`를 적는다"),
        });
    }
    hits.sort_by_key(|h| !h.sure);
    hits
}

/// 인덱스의 원천 문서 전부. 지시서에 고치기로 적은 산출물을 볼 때 쓴다.
pub fn sources(rows: &[DeliverableRow], docs: &[Doc]) -> Vec<Hit> {
    let hit = |doc: &Doc| Hit {
        path: doc.path.clone(),
        ids: Read::new(doc, rows).ids,
        fixed: body_changed(doc.old.as_deref(), &doc.new),
        sure: true,
        why: "지시서의 `갱신할 산출물`에 적음".into(),
    };
    docs.iter().map(hit).filter(|h| !h.ids.is_empty()).collect()
}

/// 지시서의 `## 갱신할 산출물`에 고치기로 적은 ID. `template`의 줄과 조건을 단 줄("있으면", "후보")은 뺀다.
pub fn planned(handover: &str, template: &str) -> Vec<String> {
    let open = [
        "없음",
        "없으면",
        "있으면",
        "해당",
        "후보",
        "바뀌면",
        "바뀐 것만",
    ];
    let mut out = Vec::new();
    let section = handover
        .lines()
        .skip_while(|l| l.trim_end() != "## 갱신할 산출물")
        .skip(1)
        .take_while(|l| !l.starts_with("## "));
    for line in section.filter(|l| !template.contains(l.trim())) {
        if open.iter().any(|w| line.contains(w)) {
            continue;
        }
        let words = line.split(|c: char| !c.is_ascii_alphanumeric());
        out.extend(words.filter(|w| is_deliverable(w)).map(str::to_string));
    }
    out.sort();
    out.dedup();
    out
}

fn is_deliverable(word: &str) -> bool {
    word.len() == 3 && word.starts_with('D') && word[1..].bytes().all(|b| b.is_ascii_digit())
}

/// 완료 보고의 줄이 이 산출물을 고치지 않는 까닭을 적었는가: ID나 파일 이름, `고칠 필요 없음`, 그 뒤의 까닭.
/// 한 줄에 여러 산출물을 적어도 된다.
pub fn excused(hit: &Hit, report: &[&str]) -> bool {
    report.iter().any(|line| {
        let Some((head, why)) = line.split_once("고칠 필요 없음") else {
            return false;
        };
        let why = why.trim_matches(|c: char| !c.is_alphanumeric() && c != '<');
        let mut words = head.split(|c: char| !c.is_ascii_alphanumeric());
        !why.is_empty()
            && !why.starts_with('<')
            && (head.contains(hit.file()) || words.any(|w| hit.ids.iter().any(|id| id == w)))
    })
}

/// 정리 후보를 정할 때 쓰는 바깥 사실.
#[derive(Debug, Clone, Default)]
pub struct Traces {
    /// 지금 레포의 경로 전부.
    pub tracked: BTreeSet<String>,
    /// 이력에서 한 번이라도 지운 경로.
    pub deleted: BTreeSet<String>,
    /// 가리키는 글(파일 이름, 바로 위 폴더까지의 경로) → 그 글이 나오는 파일들. `mention`이 채운다.
    pub mentions: BTreeMap<String, BTreeSet<String>>,
    /// 지금 하는 과제의 키.
    pub open: BTreeSet<String>,
}

impl Traces {
    /// `needles`로 찾은 줄 하나를 색인에 더한다. `folders`는 `needles`의 폴더들이다.
    pub fn mention(&mut self, path: &str, line: &str, folders: &[String]) {
        let mut add = |to: &str| {
            let from = self.mentions.entry(to.to_string()).or_default();
            from.insert(path.to_string());
        };
        for (end, _) in line.match_indices(".md") {
            let head = &line[..end];
            let stop = |c: char| c.is_whitespace() || "`()[]<>\"'|,:=".contains(c);
            let start = head.rfind(stop).map_or(0, |at| {
                at + head[at..].chars().next().map_or(1, char::len_utf8)
            });
            let token = &line[start..end + 3];
            add(name_of(token));
            add(&tail(token));
        }
        for folder in folders.iter().filter(|f| line.contains(f.as_str())) {
            add(folder);
        }
    }
}

/// 정리 후보와 모르는 것. 둘 다 `(경로, 까닭)`이다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stale {
    pub found: Vec<(String, String)>,
    pub unknown: Vec<(String, String)>,
}

/// 문서를 가리키는 글: 파일 이름. 같은 이름이 여럿이면 바로 위 폴더까지다.
fn needle(path: &str, docs: &[Doc]) -> String {
    let name = name_of(path);
    match docs.iter().filter(|d| name_of(&d.path) == name).count() {
        0 | 1 => name.to_string(),
        _ => tail(path),
    }
}

fn tail(path: &str) -> String {
    let parts: Vec<&str> = path.rsplit('/').take(2).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// 과제 키가 이름인 폴더들(`docs/…/<KEY>`)과, 그 키와 끝난 기록이 있는지. 지금 하는 과제는 뺀다.
fn task_folders(traces: &Traces) -> BTreeMap<String, (String, bool)> {
    let done = |key: &str| {
        let dir = format!("{}/", layout::task_dir(key));
        let mut files = traces
            .tracked
            .range(dir.clone()..)
            .take_while(|p| p.starts_with(&dir));
        files.any(|p| p.ends_with(".md") && p[dir.len()..].contains(".r"))
    };
    let mut out = BTreeMap::new();
    let docs = layout::at("docs/");
    for path in traces.tracked.iter().filter(|p| p.starts_with(&docs)) {
        let mut at = docs.len();
        while let Some(end) = path[at..].find('/') {
            let key = &path[at..at + end];
            let letter = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-';
            // 한 낱말 폴더(`planning` 등)는 과제 키가 아니다
            if key.contains('-') && key.bytes().all(letter) && !traces.open.contains(key) {
                let folder = &path[..at + end];
                if !out.contains_key(folder) {
                    out.insert(folder.to_string(), (key.to_string(), done(key)));
                }
                break;
            }
            at += end + 1;
        }
    }
    out
}

/// 문서를 가리키는 줄을 레포에서 찾을 정규식 하나(ERE)와, 그 줄에서 볼 끝난 과제의 폴더들.
/// git은 낱말마다 레포를 다시 훑으므로 폴더는 위 폴더 이름으로만 찾는다.
pub fn needles(traces: &Traces) -> (String, Vec<String>) {
    let folders: Vec<String> = task_folders(traces).keys().map(|f| tail(f)).collect();
    let above = folders.iter().filter_map(|f| f.split_once('/'));
    let plain = |c: char| if c.is_ascii_punctuation() { '.' } else { c };
    let above: BTreeSet<String> = above.map(|(a, _)| a.chars().map(plain).collect()).collect();
    let found = above.iter().map(|a| format!("|{a}/"));
    (format!(r"\.md{}", found.collect::<String>()), folders)
}

/// 가리키는 곳: 없음, 과제 기록뿐, 다른 문서나 코드.
#[derive(PartialEq, Eq)]
enum Used {
    No,
    Records,
    Yes,
}

fn used(traces: &Traces, needle: &str, within: &str) -> Used {
    let from: Vec<&String> = traces
        .mentions
        .get(needle)
        .into_iter()
        .flatten()
        .filter(|p| !p.starts_with(within))
        .collect();
    let record = |p: &&String| {
        layout::is_record(p) || p.starts_with(&layout::at("archive/")) || p.contains("/rsi/")
    };
    match (from.is_empty(), from.iter().all(record)) {
        (true, _) => Used::No,
        (_, true) => Used::Records,
        _ => Used::Yes,
    }
}

/// 제목·표의 머리와 테두리·주석·자리표시만 남은 본문인가.
fn hollow(text: &str) -> bool {
    let (_, body) = split(text);
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let border = |l: &str| l.starts_with('|') && l.chars().all(|c| "|-: ".contains(c));
    lines.iter().enumerate().all(|(i, l)| {
        let bare = l.trim_matches(|c: char| "-*|:<>[]() .…".contains(c));
        l.starts_with('#')
            || l.starts_with("<!--")
            || lines.get(i + 1).is_some_and(|next| border(next))
            || ["", "미작성", "미확정", "작성 예정", "TBD", "TODO"].contains(&bare)
    })
}

/// 정리 후보. 인덱스의 원천, 결정·운영·승인 기록, 지금 하는 과제의 문서는 보지 않는다.
pub fn stale(rows: &[DeliverableRow], docs: &[Doc], traces: &Traces) -> Stale {
    let tree = Tree::new(&traces.tracked);
    let owned = |path: &str| rows.iter().any(|r| owns(r, path));
    let folders = task_folders(traces);
    let mut out = Stale::default();
    for (folder, (key, finished)) in &folders {
        let inside = format!("{folder}/");
        if protected(folder)
            || docs
                .iter()
                .any(|d| d.path.starts_with(&inside) && owned(&d.path))
        {
            continue;
        }
        let count = traces.tracked.range(inside.clone()..);
        let count = count.take_while(|p| p.starts_with(&inside)).count();
        let why = match finished {
            true => format!("끝난 과제 {key}의 폴더(파일 {count}개)"),
            false => format!("과제 {key}의 폴더(파일 {count}개)인데 끝난 기록이 없음"),
        };
        match used(traces, &tail(folder), &inside) {
            Used::No if !finished => out
                .unknown
                .push((inside, format!("{why}. 가리키는 곳이 없음"))),
            Used::No => out
                .found
                .push((inside, format!("{why}. 가리키는 곳이 없음"))),
            Used::Records => out
                .unknown
                .push((inside, format!("{why}. 과제 기록만 가리킴"))),
            Used::Yes => {}
        }
    }
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    let mut ordered: Vec<&Doc> = docs.iter().collect();
    ordered.sort_by_key(|d| !owned(&d.path));
    for doc in ordered {
        let path = doc.path.as_str();
        let same = Some(substance(&doc.new)).filter(|s| s.chars().count() > 100);
        let twin = same.and_then(|s| match seen.get(&s) {
            Some(first) => Some(*first),
            None => {
                seen.insert(s, path);
                None
            }
        });
        let (fm, _) = split(&doc.new);
        let busy = list(&fm, "tasks").iter().any(|k| traces.open.contains(k));
        let grouped = folders.keys().any(|f| path.starts_with(&format!("{f}/")));
        if owned(path) || protected(path) || busy || grouped {
            continue;
        }
        let refs = refs(path, &doc.new);
        let code: Vec<&String> = refs
            .iter()
            .filter(|r| r.contains('/') && !r.starts_with(".fullops"))
            .collect();
        let lost: Vec<&str> = code
            .iter()
            .filter(|r| traces.deleted.contains(**r) && !tree.has(r))
            .map(|r| r.as_str())
            .collect();
        // 이름만 적은 파일도 지금 있으면 설명할 코드가 남은 것이다
        let alive = code.iter().any(|r| tree.has(r))
            || refs.iter().any(|r| tree.names.contains_key(r.as_str()));
        let heir = refs.iter().any(|r| {
            let named = |d: &Doc| d.path != path && (d.path == *r || name_of(&d.path) == r);
            docs.iter().any(named)
        });
        let (sure, why) = if superseded(&doc.new) {
            match heir {
                true => (true, "새 문서로 대체됨".to_string()),
                false => (false, "대체됐다고 적혔지만 새 문서를 못 찾음".to_string()),
            }
        } else if hollow(&doc.new) {
            (true, "내용 없이 양식만 남음".to_string())
        } else if let Some(first) = twin {
            (true, format!("`{first}`와 내용이 같음"))
        } else if !lost.is_empty() && !alive {
            (true, format!("설명하던 코드가 없어짐: {}", few(lost)))
        } else {
            let needle = needle(path, docs);
            match used(traces, &needle, path) {
                Used::No
                    if needle.contains('/') && used(traces, name_of(path), path) != Used::No =>
                {
                    (
                        false,
                        "같은 이름의 문서가 여럿이라 어느 것을 가리키는지 모름".to_string(),
                    )
                }
                Used::No => (true, "아무 데서도 가리키지 않음".to_string()),
                Used::Records => (false, "과제 기록만 가리킴".to_string()),
                Used::Yes => continue,
            }
        };
        let approved = fm.get("status") == Some("approved");
        let why = match approved {
            true => format!("{why}. 승인된 문서라 사람이 정한다"),
            false => why,
        };
        let side = if sure && !approved {
            &mut out.found
        } else {
            &mut out.unknown
        };
        side.push((path.to_string(), why));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: &str, old: &str, new: &str) -> Doc {
        Doc {
            path: layout::at(path),
            old: Some(old.into()),
            new: new.into(),
        }
    }

    #[test]
    fn only_the_body_counts_as_a_fix() {
        let old = "---\nupdated: 2026-01-01\n---\n\n# 문서\n\n확인 2026-01-01.\n\n## 개정이력\n\n- 가\n\n## 뒤\n\n글\n";
        let touched = old
            .replace("2026-01-01", "2026-12-29")
            .replace("- 가", "- 가\n- 나");
        assert!(!body_changed(Some(old), &touched));
        assert!(!body_changed(Some(old), &old.replace('\n', "\r\n")));
        assert!(body_changed(Some(old), &old.replace("글\n", "새 글\n")));
        assert!(body_changed(None, old));
    }

    #[test]
    fn a_moved_name_cancels_out_and_a_new_one_stays() {
        let diff = "diff --git a/a.py b/a.py\n--- a/a.py\n+++ b/a.py\n@@ -1 +1,2 @@\n-    pet_seed(1)\n+pet_seed(2)\n+--- owner_id API-12 UTF-8 plain\n";
        let got = net(diff);
        let left: Vec<_> = got["a.py"].iter().filter(|(_, c)| **c != 0).collect();
        assert_eq!(
            left,
            [(&"API-12".to_string(), &1), (&"owner_id".to_string(), &1)]
        );
    }

    #[test]
    fn a_bare_file_name_points_only_when_it_is_unique() {
        let paths = ["a/README.md", "b/README.md", "a/store.go"];
        let paths = paths.map(str::to_string).into();
        let tree = Tree::new(&paths);
        assert!(tree.points("store.go", "a/store.go"));
        assert!(tree.points("a/README.md", "a/README.md"));
        assert!(!tree.points("README.md", "a/README.md"));
        assert!(!tree.points("a/", "a/store.go"));
        assert!(tree.has("a/") && !tree.has("c"));
    }

    #[test]
    fn answers_need_a_name_and_a_reason() {
        let hit = Hit {
            path: layout::at("docs/design-docs/interface-design.md"),
            ids: vec!["D05".into()],
            fixed: false,
            sure: true,
            why: String::new(),
        };
        let yes = |line: &str| excused(&hit, &[line]);
        assert!(yes(
            "산출물: D05, D10 고칠 필요 없음 — 응답 모양이 그대로다"
        ));
        assert!(yes("- interface-design.md: 고칠 필요 없음(문구만 바뀜)"));
        assert!(!yes("산출물: D05 고칠 필요 없음"));
        assert!(!yes("산출물: D05 고칠 필요 없음 — <까닭>"));
        assert!(!yes("산출물: D10 고칠 필요 없음 — 까닭"));

        let stock = "## 갱신할 산출물\n\n고른 ID(D01–D13)를 적는다.\n";
        let text =
            format!("{stock}- D05, D07\n- D08(해당 시)\n없음. D11은 그대로다.\n\n## 뒤\n\nD12\n");
        assert_eq!(planned(&text, stock), ["D05", "D07"]);
    }

    #[test]
    fn cleanup_shows_grounds_and_keeps_records() {
        let long = "같은 글이 길게 이어진다. ".repeat(12);
        let texts = [
            ("docs/planning/gone.md", "`src/old.py`를 설명한다."),
            (
                "docs/planning/live.md",
                "`src/old.py`와 `src/new.py`를 설명한다.",
            ),
            ("docs/planning/before.md", "> 대체됨: [새 문서](after.md)"),
            (
                "docs/planning/after.md",
                "before.md를 대체한다. 이전 조건은 이 선택으로 대체했다.",
            ),
            (
                "docs/planning/blank.md",
                "# 제목\n\n| 칸 | |\n|---|---|\n- 미작성\n",
            ),
            ("docs/planning/one.md", long.as_str()),
            ("docs/planning/two.md", long.as_str()),
            ("docs/planning/alone.md", "혼자 있다."),
            ("docs/planning/noted.md", "기록만 가리킨다."),
            ("docs/design-docs/adr/ADR-1.md", "> 대체됨: after.md"),
            ("docs/operations/deploy-1.md", "`src/old.py`"),
        ];
        let docs: Vec<Doc> = texts.iter().map(|(p, t)| doc(p, "", t)).collect();
        let mut traces = Traces {
            tracked: docs.iter().map(|d| d.path.clone()).collect(),
            deleted: ["src/old.py".to_string()].into(),
            ..Traces::default()
        };
        for path in [
            "src/new.py",
            ".fullops/tasks/A-1/dev.r0.md",
            ".fullops/docs/evaluations/A-1/shot.png",
            ".fullops/docs/evaluations/B-2/shot.png",
        ] {
            traces.tracked.insert(path.into());
        }
        for name in ["gone", "live", "before", "after", "blank", "one", "two"] {
            traces.mention("README.md", &format!("[글](docs/planning/{name}.md)"), &[]);
        }
        traces.mention(
            ".fullops/tasks/A-1/dev.r0.md",
            "`docs/planning/noted.md`",
            &[],
        );
        let got = stale(&[], &docs, &traces);
        let short = |items: &[(String, String)]| -> Vec<String> {
            let name = |p: &str| p.trim_start_matches(".fullops/docs/").to_string();
            items.iter().map(|(p, _)| name(p)).collect()
        };
        assert_eq!(
            short(&got.found),
            [
                "evaluations/A-1/",
                "planning/gone.md",
                "planning/before.md",
                "planning/blank.md",
                "planning/two.md",
                "planning/alone.md"
            ]
        );
        assert_eq!(
            short(&got.unknown),
            ["evaluations/B-2/", "planning/noted.md"]
        );
    }
}
