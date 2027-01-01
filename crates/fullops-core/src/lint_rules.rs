//! lint 내장 검사와 레포 정규식 규칙(설계 8.11절), 문서 front matter 검사(설계 8.12절). 순수 로직이다.
//! `header_summary`·`lint_excludes`·`parse_deliverable_index`는 다른 묶음이 부르는 공개 함수다(설계 10.2절 끝의 표).

mod docs;
mod tally;

pub use docs::{
    DOC_STATUSES, doc_findings, doc_problems, document_status, identities, ordered, owns,
    parse_deliverable_index,
};
pub use tally::tests_run;

use crate::config::{CODE_EXTENSIONS, is_code};
use crate::frontmatter::{FmValue, FrontMatter, parse_front_matter};
use crate::layout;
use crate::messages::lint as msg;
use crate::model::{
    CodeDef, DeliverableRow, LintFinding, LintShard, LintStatus, Severity, TestLevel,
};
use fancy_regex::Regex;
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

const HASH_EXT: [&str; 6] = [".sh", ".bash", ".rb", ".gd", ".pl", ".r"];
const EVAL_EXT: [&str; 9] = [
    ".py", ".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs", ".svelte", ".vue",
];
const DEPENDENCY_FILES: [&str; 5] = [
    "package.json",
    "pyproject.toml",
    "requirements*.txt",
    "go.mod",
    "build.gradle*",
];
/// 범위 없이 매번 도는 명령이 이 초를 넘으면 LINT-002다.
pub const SLOW_SECONDS: f64 = 120.0;

// ---- glob ----

/// 1.24.0의 fnmatch처럼 `*`가 `/`도 넘는 glob 묶음. 읽지 못하는 무늬는 버린다.
pub fn globs(patterns: &[String]) -> GlobSet {
    let mut set = GlobSetBuilder::new();
    for glob in patterns.iter().filter_map(|p| Glob::new(p).ok()) {
        set.add(glob);
    }
    set.build().unwrap_or_else(|_| GlobSet::empty())
}

/// `lint.json`의 `exclude`. 글이 `None`이거나 `exclude`가 없으면 내장 템플릿 `lint.json`(`assets::LINT_JSON`)의 `exclude`다.
pub fn lint_excludes(lint_json: Option<&str>, template_lint_json: &str) -> GlobSet {
    globs(
        &lint_json
            .and_then(exclude_list)
            .or_else(|| exclude_list(template_lint_json))
            .unwrap_or_default(),
    )
}

fn exclude_list(text: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = value.get("exclude")?.as_array()?;
    Some(
        list.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    )
}

/// DOC-002·DOC-003을 끄는 `exclude`: `lint.json`의 `exclude`에서 템플릿 기본값을 뺀 것.
/// 기본값(`.fullops/tasks/**` 같은)은 코드 검사를 끄려는 것이라 문서 검사에는 쓰지 않는다.
pub fn doc_excludes(lint_json: Option<&str>, template_lint_json: &str) -> GlobSet {
    let stock = exclude_list(template_lint_json).unwrap_or_default();
    let own = lint_json.and_then(exclude_list).unwrap_or_default();
    globs(
        &own.into_iter()
            .filter(|p| !stock.contains(p))
            .collect::<Vec<_>>(),
    )
}

// ---- lint.json ----

fn yes() -> bool {
    true
}
fn timeout_default() -> u64 {
    600
}
fn warning() -> Severity {
    Severity::Warning
}

/// `config/lint.json`(1.24.0 형식 그대로. 설계 6.1절).
#[derive(Debug, Clone, Deserialize)]
pub struct LintConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub commands: Vec<LintCommand>,
    #[serde(default = "timeout_default")]
    pub timeout_seconds: u64,
    #[serde(default = "yes")]
    pub parallel_tests: bool,
    pub size: SizeLimits,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub rules: Vec<RegexRule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SizeLimits {
    pub severity: Severity,
    /// 0이면 끈다.
    pub max_code_lines: u32,
    pub max_doc_lines: u32,
    pub max_diff_added: u32,
}

fn dot() -> String {
    ".".into()
}
fn lint_kind() -> String {
    "lint".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LintCommand {
    pub name: String,
    /// 셸을 거치지 않는 인자 배열.
    pub run: Vec<String>,
    /// 레포 루트 기준. 레포 안이어야 한다.
    #[serde(default = "dot")]
    pub cwd: String,
    /// `test`면 시험 명령이다. 그 밖(`lint`·`build` 등)은 앞 단계 명령이다.
    #[serde(default = "lint_kind")]
    pub kind: String,
    /// 시험 명령이 도는 최소 레벨.
    #[serde(default)]
    pub level: Option<TestLevel>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub paths: Option<Vec<String>>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    /// 시험을 나눠 동시에 돌릴 묶음의 수. 적지 않으면 나누지 않는다.
    #[serde(default)]
    pub shards: Option<u32>,
}

/// `shards`의 상한. 잘못 적은 값이 PC를 멈추게 하지 않는다.
const SHARDS_MAX: u32 = 64;

impl LintCommand {
    /// `shard`번째(1부터) 묶음의 인자. `shards`를 적은 명령만 `{shard}`와 `{shards}`를 채운다.
    pub fn shard_args(&self, shard: u32) -> Vec<String> {
        let Some(shards) = self.shards else {
            return self.run.clone();
        };
        let fill = |arg: &String| {
            arg.replace("{shard}", &shard.to_string())
                .replace("{shards}", &shards.to_string())
        };
        self.run.iter().map(fill).collect()
    }

    pub fn is_test(&self) -> bool {
        self.kind == "test"
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RegexRule {
    pub code: String,
    #[serde(default)]
    pub description: String,
    pub pattern: String,
    #[serde(default)]
    pub file_extensions: Vec<String>,
    #[serde(default = "warning")]
    pub severity: Severity,
    #[serde(default)]
    pub suggestion: String,
    /// 줄 내용(여러 줄 규칙은 일치 구간)의 정규식.
    #[serde(default)]
    pub exclude_patterns: Vec<String>,
    /// 레포 상대 경로 glob.
    #[serde(default)]
    pub exclude_paths: Vec<String>,
    #[serde(default)]
    pub multiline: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// `cwd`가 글자만 봐서 레포 밖으로 나가지 않는가.
fn inside_repo(cwd: &str) -> bool {
    let mut depth = 0i32;
    for part in cwd.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => depth -= 1,
            _ => depth += 1,
        }
        if depth < 0 {
            return false;
        }
    }
    !cwd.starts_with(['/', '\\']) && !cwd.contains(':')
}

/// 결과 파일의 `config_sha256`(설계 8.11절 10번): 기준 시점 `lint.json` blob 바이트의 sha256이고, 없으면 내장 템플릿 글의 sha256이다.
/// `fullops lint`와 리뷰 check 9번이 같은 값을 쓴다.
pub fn config_sha256(lint_json: Option<&[u8]>, template_lint_json: &str) -> String {
    crate::model::sha256_hex(lint_json.unwrap_or(template_lint_json.as_bytes()))
}

/// 기준 시점의 `lint.json` 글을 읽는다. 없으면(`None`) 내장 템플릿이고, 있으면 템플릿 위에 최상위 키를 덮는다(1.24.0과 같다).
/// 오류 글은 사람에게 보여 줄 사유다.
pub fn parse_lint_config(lint_json: Option<&str>, template: &str) -> Result<LintConfig, String> {
    type Object = serde_json::Map<String, serde_json::Value>;
    let mut merged: Object = serde_json::from_str(template).map_err(|e| e.to_string())?;
    if let Some(text) = lint_json {
        let over: Object =
            serde_json::from_str(text).map_err(|e| format!("JSON 객체가 아닙니다({e})"))?;
        for (key, value) in over {
            match (merged.get_mut(&key), value) {
                // size는 일부 키만 적어도 나머지가 템플릿 값으로 남게 한 단계 더 합친다
                (Some(serde_json::Value::Object(base)), serde_json::Value::Object(over))
                    if key == "size" =>
                {
                    base.extend(over)
                }
                (_, value) => {
                    merged.insert(key, value);
                }
            }
        }
    }
    let config: LintConfig = serde_json::from_value(serde_json::Value::Object(merged))
        .map_err(|e| format!("형식이 맞지 않습니다({e})"))?;
    if config.schema_version != 1 {
        return Err(format!(
            "지원하지 않는 schema_version입니다: {}",
            config.schema_version
        ));
    }
    for command in &config.commands {
        let name = &command.name;
        if name.is_empty() || command.run.is_empty() {
            return Err("명령에는 name과 비어 있지 않은 문자열 배열 run이 필요합니다".into());
        }
        if command.level.is_some() && !command.is_test() {
            return Err(format!("level은 kind가 test인 명령만 씁니다: {name}"));
        }
        if command
            .paths
            .as_ref()
            .is_some_and(|p| p.is_empty() || p.iter().any(String::is_empty))
        {
            return Err(format!(
                "paths는 비어 있지 않은 glob 문자열 배열입니다: {name}"
            ));
        }
        if !inside_repo(&command.cwd) {
            return Err(format!("cwd가 레포 밖입니다: {name}"));
        }
        if let Some(shards) = command.shards {
            if !command.is_test() {
                return Err(format!("shards는 kind가 test인 명령만 씁니다: {name}"));
            }
            if !(1..=SHARDS_MAX).contains(&shards) {
                return Err(format!("shards는 1부터 {SHARDS_MAX}까지입니다: {name}"));
            }
            // 묶음마다 같은 시험을 되풀이하고 나눈 것으로 알지 않게 한다
            if shards > 1 && !command.run.iter().any(|arg| arg.contains("{shard}")) {
                return Err(format!(
                    "shards를 쓰는 명령의 run에는 묶음 번호가 들어갈 {{shard}}가 있어야 합니다: {name}"
                ));
            }
        }
    }
    Ok(config)
}

/// 명령을 건너뛰는 사유(설계 8.11절 6번). 실행할 명령이면 `None`이다.
/// `changed`는 바뀐 파일의 경로(이름 변경은 앞뒤 모두), `code_changed`는 그 가운데 코드 파일이 있는가다.
pub fn skip_reason(
    command: &LintCommand,
    level: TestLevel,
    changed: &[String],
    code_changed: bool,
) -> Option<String> {
    if let Some(paths) = &command.paths {
        let set = globs(paths);
        if !changed.iter().any(|p| set.is_match(p)) {
            return Some(msg::SKIP_PATHS.into());
        }
    }
    if !command.is_test() || command.required {
        return None;
    }
    match command.level {
        Some(min) if min > level => Some(format!("적용 레벨 {level}, 명령의 최소 레벨 {min}")),
        // `paths`가 맞았으면 그 파일이 코드 확장자 밖(Makefile, 잠금 파일, .sql)이어도 돈다
        _ if !code_changed && command.paths.is_none() => Some(msg::SKIP_NO_CODE.into()),
        _ => None,
    }
}

/// LINT-002: 범위 없이 매번 도는 명령(`required`인 시험 명령, `paths`·`level`이 없는 명령)이 120초를 넘었다.
pub fn slow_finding(command: &LintCommand, seconds: f64, config_path: &str) -> Option<LintFinding> {
    let always = (command.required && command.is_test())
        || (command.paths.is_none() && command.level.is_none());
    (always && seconds > SLOW_SECONDS).then(|| {
        finding(
            "LINT-002",
            Severity::Warning,
            config_path,
            None,
            &[command.name.clone(), format!("{seconds:.0}")],
        )
    })
}

/// LINT-003: 끝난 명령이 제한 시간(`limit`초)의 80%를 넘게 썼다. 조금만 느려져도 시간 초과로 실패한다.
pub fn limit_finding(
    command: &LintCommand,
    seconds: f64,
    limit: u64,
    config_path: &str,
) -> Option<LintFinding> {
    (seconds > limit as f64 * 0.8).then(|| {
        finding(
            "LINT-003",
            Severity::Warning,
            config_path,
            None,
            &[
                command.name.clone(),
                format!("{seconds:.0}"),
                limit.to_string(),
            ],
        )
    })
}

/// LINT-004: 통과한 묶음(`shards`)이 시험을 하나도 돌리지 않았다. 나누기 옵션이 틀려도 도구는 통과로 끝날 수 있다.
pub fn empty_shard_finding(
    command: &LintCommand,
    shards: &[LintShard],
    config_path: &str,
) -> Option<LintFinding> {
    let empty: Vec<String> = shards
        .iter()
        .filter(|s| s.status == LintStatus::Passed && s.tests == Some(0))
        .map(|s| s.shard.to_string())
        .collect();
    (!empty.is_empty()).then(|| {
        finding(
            "LINT-004",
            Severity::Warning,
            config_path,
            None,
            &[command.name.clone(), empty.join(", ")],
        )
    })
}

// ---- 파일 종류 ----

/// 점을 포함한 소문자 확장자. 없으면 빈 글이다.
pub fn ext_of(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot..].to_lowercase(),
        _ => String::new(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Py,
    Hash,
    C,
}

fn style(ext: &str) -> Option<Style> {
    if ext == ".py" {
        Some(Style::Py)
    } else if HASH_EXT.contains(&ext) {
        Some(Style::Hash)
    } else if CODE_EXTENSIONS.contains(&ext) {
        Some(Style::C)
    } else {
        None
    }
}

/// 테스트 파일인가(이름과 폴더로 본다).
pub fn is_test(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or(path);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    name.starts_with("test_")
        || (!ext.is_empty()
            && [".test", "_test", ".spec", "_spec"]
                .iter()
                .any(|s| stem.ends_with(s)))
        || (["swift", "kt", "java", "cs"].contains(&ext)
            && (stem.ends_with("Test") || stem.ends_with("Tests")))
        || parts
            .iter()
            .any(|p| ["test", "tests", "spec", "specs", "__tests__"].contains(p))
}

/// 파일 머리 설명(주석·docstring 1~3줄)의 첫 줄. 없으면 빈 글이다. DOC-001이 쓴다.
/// `ext`는 점을 포함한 확장자다.
pub fn header_summary(text: &str, ext: &str) -> String {
    let ext = ext.to_lowercase();
    let lines: Vec<&str> = text
        .lines()
        .take(40)
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !["#!", "# -*-", "// @ts-", "'use ", "\"use "]
                    .iter()
                    .any(|skip| l.starts_with(skip))
        })
        .collect();
    let Some((first, rest)) = lines.split_first() else {
        return String::new();
    };
    if ext == ".md" {
        return match first.strip_prefix('#') {
            Some(title) => title.trim_start_matches('#').trim().to_string(),
            None => String::new(),
        };
    }
    let kind = style(&ext);
    if kind == Some(Style::Py) {
        for quote in ["\"\"\"", "'''"] {
            if let Some(body) = first.strip_prefix(quote) {
                let body = body.split(quote).next().unwrap_or("").trim();
                return match body {
                    "" => rest.iter().find(|l| !l.starts_with(quote)).unwrap_or(&""),
                    body => body,
                }
                .to_string();
            }
        }
    }
    if matches!(kind, Some(Style::Py | Style::Hash)) && first.starts_with('#') {
        return first.trim_start_matches('#').trim().to_string();
    }
    if kind == Some(Style::C) && ["//", "/*", "<!--"].iter().any(|m| first.starts_with(m)) {
        let strip = |line: &str| {
            line.trim_start_matches("<!--")
                .replace("*/", "")
                .replace("-->", "")
                .trim_start_matches(['/', '*', '!', ' '])
                .trim_end_matches(['*', ' '])
                .to_string()
        };
        return std::iter::once(first)
            .chain(rest)
            .map(|l| strip(l))
            .find(|l| !l.is_empty())
            .unwrap_or_default();
    }
    String::new()
}

/// 주석과 빈 줄을 뺀 줄 수. `.md`는 front matter를 뺀 전체 줄 수다(`doc stamp`가 붙이는 줄이 상한을 넘기지 않게. #58).
pub fn code_lines(text: &str, ext: &str) -> u32 {
    let count = |keep: &dyn Fn(&str) -> bool| text.lines().filter(|l| keep(l.trim())).count();
    (match style(ext) {
        _ if ext == ".md" => crate::frontmatter::parse_front_matter(text)
            .map_or(text, |(_, at)| &text[at..])
            .lines()
            .count(),
        Some(Style::Py) => python_lines(text),
        Some(Style::Hash) => count(&|l| !l.is_empty() && !l.starts_with('#')),
        _ => {
            // shortcut: 문자열 안의 주석 표식을 가리지 않는다, 상한 검사라 적게 세는 쪽이 안전하다
            let (mut n, mut closer) = (0, None::<&str>);
            for raw in text.lines() {
                let mut s = raw.trim();
                while !s.is_empty() {
                    if let Some(end) = closer {
                        match s.split_once(end) {
                            Some((_, after)) => (s, closer) = (after.trim(), None),
                            None => s = "",
                        }
                        continue;
                    }
                    let Some((open, close)) = [("/*", "*/"), ("<!--", "-->")]
                        .into_iter()
                        .find(|(open, _)| s.starts_with(open))
                    else {
                        break;
                    };
                    (s, closer) = (&s[open.len()..], Some(close));
                }
                if !s.is_empty() && !s.starts_with("//") {
                    n += 1;
                }
            }
            n
        }
    }) as u32
}

// shortcut: 토큰을 풀지 않고 줄 머리의 삼중 따옴표로 docstring을 가린다, 코드 줄 끝 주석 안의 따옴표에 속으면 줄 훑기를 토큰 단위로 바꾼다
fn python_lines(text: &str) -> usize {
    let quote_in = |s: &str| ["\"\"\"", "'''"].into_iter().find(|q| s.contains(q));
    // 열린 여러 줄 문자열: (닫는 따옴표, 코드로 세는가)
    let (mut n, mut open) = (0, None::<(&str, bool)>);
    for raw in text.lines() {
        let s = raw.trim();
        if let Some((quote, counted)) = open {
            n += usize::from(counted);
            if s.contains(quote) {
                open = None;
            }
            continue;
        }
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let body = s.trim_start_matches(['r', 'R', 'u', 'U', 'b', 'B', 'f', 'F']);
        if let Some(quote) = ["\"\"\"", "'''"].into_iter().find(|q| body.starts_with(q)) {
            // 줄 머리의 삼중 따옴표는 docstring이다
            if !body[quote.len()..].contains(quote) {
                open = Some((quote, false));
            }
            continue;
        }
        n += 1;
        if let Some(quote) = quote_in(s)
            && s.matches(quote).count() % 2 == 1
        {
            open = Some((quote, true));
        }
    }
    n
}

// ---- 추가된 줄 ----

/// git이 따옴표로 감싼 경로를 푼다.
pub(crate) fn unquote(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) else {
        return text.to_string();
    };
    let mut out = Vec::new();
    let mut bytes = inner.bytes().peekable();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    match bytes.peek() {
                        Some(next @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(*next - b'0');
                            bytes.next();
                        }
                        _ => break,
                    }
                }
                out.push(value as u8);
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `@@ -a,b +c,d @@`에서 (옛 줄 수, 새 시작 줄, 새 줄 수).
pub(crate) fn hunk(line: &str) -> Option<(u32, u32, u32)> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let count = |range: &str| match range.split_once(',') {
        Some((_, n)) => n.parse().ok(),
        None => Some(1),
    };
    let old = count(parts.next()?)?;
    let new = parts.next()?.strip_prefix('+')?;
    let start = new.split(',').next()?.parse().ok()?;
    Some((old, start, count(new)?))
}

/// `git diff -U0`의 글에서 새 경로마다 추가된 줄 번호(1부터)를 뽑는다. 바뀐 파일은 추가 줄이 없어도 항목이 있다.
pub fn added_lines(diff: &str) -> BTreeMap<String, Vec<u32>> {
    let mut out: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut current = None;
    let mut lines = diff.split('\n');
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("+++ ") {
            let rest = rest.trim_end_matches('\r');
            let path = unquote(rest.strip_suffix('\t').unwrap_or(rest));
            current = path.strip_prefix("b/").map(str::to_string);
            if let Some(path) = &current {
                out.entry(path.clone()).or_default();
            }
        } else if let Some((old, start, new)) = hunk(line) {
            if let Some(numbers) = current.as_ref().and_then(|p| out.get_mut(p)) {
                numbers.extend(start..start + new);
            }
            // 본문 줄이 `+++ `나 `@@ `로 시작해도 머리로 읽지 않게 줄 수만큼 건너뛴다
            let mut left = old + new;
            while left > 0 {
                match lines.next() {
                    Some(body) if body.starts_with('\\') => {}
                    Some(_) => left -= 1,
                    None => break,
                }
            }
        }
    }
    out
}

// ---- 내장 검사 ----

/// 내장 정규식. 컴파일이나 일치 검사가 실패하면 안 맞은 것으로 본다.
struct Pat(Option<Regex>);

impl Pat {
    fn new(pattern: &str) -> Self {
        Pat(Regex::new(pattern).ok())
    }
    fn hit(&self, text: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|re| re.is_match(text).unwrap_or(false))
    }
    fn count(&self, text: &str) -> usize {
        self.0
            .as_ref()
            .map_or(0, |re| re.find_iter(text).filter(|m| m.is_ok()).count())
    }
}

/// 범위 없는 억제 무늬와 좁힌 표기.
static SUPPRESSIONS: LazyLock<Vec<(Pat, &'static str)>> = LazyLock::new(|| {
    vec![
        (
            Pat::new(r"#\s*type:\s*ignore(?!\s*\[)"),
            "# type: ignore[<code>]",
        ),
        (
            Pat::new(r"#\s*pyright:\s*ignore(?!\s*\[)"),
            "# pyright: ignore[<rule>]",
        ),
        (Pat::new(r"(?i)#\s*noqa(?!\s*:)"), "# noqa: <code>"),
        (
            Pat::new(r"@ts-ignore|@ts-nocheck"),
            "정확한 타입 또는 @ts-expect-error <사유>",
        ),
        (
            Pat::new(r"eslint-disable(?:-next-line|-line)?\s*(?:\*/|-->)?\s*$"),
            "eslint-disable-next-line <rule>",
        ),
    ]
});
static CASE: LazyLock<Pat> = LazyLock::new(|| {
    Pat::new(concat!(
        r"\b[xf]?(?:it|test|describe)(?:\.\w+)?\s*\(|\bdef test_\w+|\bfunc Test\w+|#\[test\]|@Test\b|",
        r#"\bfunc test\w+\s*\(|\b(?:it|test)\s+"[^"]*"\s+do\b"#
    ))
});
static SKIP: LazyLock<Pat> = LazyLock::new(|| {
    Pat::new(concat!(
        // skip·todo·only는 시험 API 뒤에 붙은 것만 본다(반복자 `.skip(n)` 같은 평범한 호출은 아니다)
        r"\b(?:it|test|describe|context|suite|this)(?:\.\w+)*\.(?:skip|todo|only)\s*\(|",
        r"\b(?:x(?:it|test|describe)|f(?:test|describe))\s*\(|@pytest\.mark\.(?:skip|xfail)|",
        // fit은 흔한 낱말이라 문장이 시작하는 자리에 온 것만 본다(글 `to fit (…)`, 값을 받는 `= fit(…)`은 아니다)
        r"(?:^|(?<!\$)\{|[;})]|=>)\s*fit\s*\(|",
        r"\bpytest\.(?:skip|xfail)\(|@unittest\.skip|\bt\.Skip(?:f|Now)?\(|#\[ignore\]|@Ignore\b|",
        r"@Disabled\b|XCTSkip|(?<![\w.$])pending\s*\("
    ))
});
static EVAL: LazyLock<Pat> = LazyLock::new(|| Pat::new(r"(?<![\w.$])(?:eval|exec)\s*\("));
static SECRET: LazyLock<Pat> = LazyLock::new(|| {
    Pat::new(concat!(
        r"(?i)(?:password|passwd|pwd|api[_-]?key|apikey|secret(?:_key)?|(?:access_|auth_)?token|",
        r"db_password|database_password)\s*[:=]\s*",
        // 따옴표 안이 환경 변수(대문자 이름) 하나뿐이고 뒤에 이어 붙인 글이 없으면 넘겨주기만 하는 줄이다.
        // 소문자가 든 이름은 셸이 아닌 언어의 진짜 값(`"$ecret123"`)일 수 있어 잡는다
        r#"(?!"\$(?-i:[A-Z_][A-Z0-9_]*|\{[A-Z_][A-Z0-9_]*\})"(?:[\s;,)}\]&|`]|$))"#,
        r#"["'][^"']+["']"#
    ))
});
static SECRET_OK: LazyLock<Pat> = LazyLock::new(|| {
    Pat::new(concat!(
        r#"(?i)[:=]\s*["'](?:test|example|dummy|placeholder|changeme|xxx|your_|<)|"#,
        r"os\.environ|process\.env|import\.meta\.env|settings\."
    ))
});

fn finding(
    code: &str,
    severity: Severity,
    path: &str,
    line: Option<u32>,
    args: &[String],
) -> LintFinding {
    LintFinding {
        code: code.into(),
        severity,
        path: path.into(),
        line,
        message: msg::reason(code, args).unwrap_or_default(),
        suggestion: msg::suggestion(code, args),
    }
}

/// 컴파일한 레포 정규식 규칙.
pub struct Rule {
    code: String,
    severity: Severity,
    description: String,
    suggestion: String,
    extensions: Vec<String>,
    exclude_paths: GlobSet,
    pattern: Regex,
    exclude: Vec<Regex>,
    multiline: bool,
}

/// 켜진 규칙을 컴파일한다. 뒤의 목록은 컴파일하지 못한 규칙의 (코드, 오류)다.
pub fn compile_rules(rules: &[RegexRule]) -> (Vec<Rule>, Vec<(String, String)>) {
    let (mut ok, mut broken) = (Vec::new(), Vec::new());
    for rule in rules.iter().filter(|r| r.enabled) {
        let exclude: Result<Vec<Regex>, _> = rule
            .exclude_patterns
            .iter()
            .map(|p| Regex::new(p))
            .collect();
        match (Regex::new(&rule.pattern), exclude) {
            (Ok(pattern), Ok(exclude)) => ok.push(Rule {
                code: rule.code.clone(),
                severity: rule.severity,
                description: rule.description.clone(),
                suggestion: rule.suggestion.clone(),
                extensions: rule.file_extensions.clone(),
                exclude_paths: globs(&rule.exclude_paths),
                pattern,
                exclude,
                multiline: rule.multiline,
            }),
            (Err(e), _) | (_, Err(e)) => broken.push((rule.code.clone(), e.to_string())),
        }
    }
    (ok, broken)
}

impl Rule {
    fn excluded(&self, text: &str) -> bool {
        self.exclude
            .iter()
            .any(|re| re.is_match(text).unwrap_or(false))
    }
    fn hit(&self, path: &str, line: u32) -> LintFinding {
        LintFinding {
            code: self.code.clone(),
            severity: self.severity,
            path: path.into(),
            line: Some(line),
            message: self.description.clone(),
            suggestion: self.suggestion.clone(),
        }
    }
}

/// 바뀐 파일 하나.
pub struct FileChange<'a> {
    pub path: &'a str,
    /// 기준 시점의 글. 새 파일이면 `None`이다.
    pub old: Option<&'a str>,
    pub new: &'a str,
    /// 추가된 줄 번호(1부터).
    pub added: &'a [u32],
}

/// 바뀐 파일 하나의 내장 검사와 정규식 규칙(설계 8.11절 9번). 내용 검사는 추가된 줄에만 적용한다.
pub fn check_file(
    change: &FileChange,
    config: &LintConfig,
    rules: &[Rule],
    code: &CodeDef,
) -> Vec<LintFinding> {
    let FileChange {
        path,
        old,
        new,
        added,
    } = *change;
    let ext = ext_of(path);
    let is_md = ext == ".md";
    let is_code = is_code(path, code, &GlobSet::empty());
    let old = old.filter(|o| !o.is_empty());
    let mut out = Vec::new();

    let limit = if is_md {
        config.size.max_doc_lines
    } else {
        config.size.max_code_lines
    };
    if limit > 0 && (is_md || is_code) {
        let after = code_lines(new, &ext);
        let before = old.map_or(0, |o| code_lines(o, &ext));
        if after > limit && after > before {
            let args = [after, before, limit].map(|n| n.to_string());
            out.push(finding("SIZE-001", config.size.severity, path, None, &args));
        }
    }
    let test = is_test(path);
    if old.is_none() && is_code && style(&ext).is_some() && header_summary(new, &ext).is_empty() {
        out.push(finding("DOC-001", Severity::Warning, path, None, &[]));
    }
    if let (true, Some(old)) = (test, old) {
        let (before, after) = (CASE.count(old), CASE.count(new));
        if after < before {
            let args = [(before - after).to_string()];
            out.push(finding("ANTI-005", Severity::Warning, path, None, &args));
        }
    }

    let rules: Vec<&Rule> = rules
        .iter()
        .filter(|r| {
            (r.extensions.is_empty() || r.extensions.contains(&ext))
                && !r.exclude_paths.is_match(path)
        })
        .collect();
    for rule in rules.iter().filter(|r| r.multiline) {
        for found in rule.pattern.find_iter(new).filter_map(Result::ok) {
            let line_at = |at: usize| new[..at].matches('\n').count() as u32 + 1;
            let (start, end) = (line_at(found.start()), line_at(found.end()));
            if added.iter().any(|n| (start..=end).contains(n)) && !rule.excluded(found.as_str()) {
                out.push(rule.hit(path, start));
            }
        }
    }
    let lines: Vec<&str> = new.lines().collect();
    for &number in added {
        let Some(line) = (number as usize).checked_sub(1).and_then(|i| lines.get(i)) else {
            continue;
        };
        if is_code {
            for (_, hint) in SUPPRESSIONS.iter().filter(|(p, _)| p.hit(line)) {
                let args = [hint.to_string()];
                out.push(finding(
                    "ANTI-003",
                    Severity::Error,
                    path,
                    Some(number),
                    &args,
                ));
            }
        }
        if test && SKIP.hit(line) {
            out.push(finding(
                "ANTI-004",
                Severity::Error,
                path,
                Some(number),
                &[],
            ));
        }
        if EVAL_EXT.contains(&ext.as_str()) && EVAL.hit(line) {
            out.push(finding(
                "ANTI-002",
                Severity::Error,
                path,
                Some(number),
                &[],
            ));
        }
        if SECRET.hit(line) && !SECRET_OK.hit(line) {
            let severity = if test || is_md {
                Severity::Warning
            } else {
                Severity::Error
            };
            out.push(finding("SEC-001", severity, path, Some(number), &[]));
        }
        for rule in rules.iter().filter(|r| !r.multiline) {
            if rule.pattern.is_match(line).unwrap_or(false) && !rule.excluded(line) {
                out.push(rule.hit(path, number));
            }
        }
    }
    out
}

/// DEP-001: 의존성 선언 파일의 변경·삭제·이름 변경. `paths`는 그 변경의 앞뒤 경로다.
pub fn dependency_finding(target: &str, paths: &[&str]) -> Option<LintFinding> {
    let names = globs(&DEPENDENCY_FILES.map(String::from));
    paths
        .iter()
        .any(|p| names.is_match(p.rsplit('/').next().unwrap_or(p)))
        .then(|| finding("DEP-001", Severity::Warning, target, None, &[]))
}

/// ANTI-005: 테스트 파일 삭제.
pub fn deleted_test_finding(path: &str) -> Option<LintFinding> {
    is_test(path).then(|| finding("ANTI-005", Severity::Warning, path, None, &[]))
}

/// SIZE-002: 추가 줄 합이 상한을 넘었다(상한 0은 끈다).
pub fn diff_size_finding(added: u32, limit: u32) -> Option<LintFinding> {
    (limit > 0 && added > limit).then(|| {
        let args = [added.to_string(), limit.to_string()];
        finding("SIZE-002", Severity::Warning, "", None, &args)
    })
}

/// 커밋하지 않는 QA 원본의 확장자(QA-001). 압축, 영상, trace다.
const QA_HEAVY: [&str; 5] = [".zip", ".webm", ".mp4", ".mov", ".trace"];
const QA_IMAGES: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
/// 한 `qa/` 폴더에 커밋하는 이미지의 장 수와 한 장의 크기(QA-002).
pub const QA_MAX_IMAGES: usize = 12;
pub const QA_MAX_IMAGE_BYTES: u64 = 1024 * 1024;

fn ends_with_any(path: &str, exts: &[&str]) -> bool {
    let lower = path.to_ascii_lowercase();
    exts.iter().any(|ext| lower.ends_with(ext))
}

/// 커밋되는 QA 증거면 그 과제 키: `tasks/<KEY>/qa/` 아래이고 `raw/` 밖이다.
pub fn qa_evidence(path: &str) -> Option<&str> {
    let (key, inner) = layout::qa_parts(path)?;
    (!inner.starts_with("raw/") && !inner.contains("/raw/")).then_some(key)
}

/// 커밋되는 QA 증거 가운데 이미지인가.
pub fn qa_image(path: &str) -> bool {
    qa_evidence(path).is_some() && ends_with_any(path, &QA_IMAGES)
}

/// QA-001(ERROR): 바뀐 QA 증거에 압축·영상·trace가 있다. QA-002(WARNING): 바뀐 QA 폴더의 이미지가 `QA_MAX_IMAGES`장을 넘거나
/// 바뀐 이미지 한 장이 `QA_MAX_IMAGE_BYTES`를 넘는다. 코드 lint의 `exclude`와 별도로 적용한다.
/// `changed`는 바뀐 파일(삭제 제외), `images`는 검사 대상 커밋의 QA 이미지 `(경로, 바이트 수)`다.
pub fn qa_findings(changed: &[&str], images: &[(String, u64)]) -> Vec<LintFinding> {
    let mut found = Vec::new();
    let mut keys: Vec<&str> = Vec::new();
    for path in changed {
        let Some(key) = qa_evidence(path) else {
            continue;
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
        if ends_with_any(path, &QA_HEAVY) {
            found.push(finding("QA-001", Severity::Error, path, None, &[]));
        }
    }
    for key in keys {
        let count = images
            .iter()
            .filter(|(path, _)| qa_evidence(path) == Some(key))
            .count();
        if count > QA_MAX_IMAGES {
            let args = ["count".into(), count.to_string(), QA_MAX_IMAGES.to_string()];
            let folder = format!("{}/", layout::qa_dir(key));
            found.push(finding("QA-002", Severity::Warning, &folder, None, &args));
        }
    }
    for (path, bytes) in images {
        if *bytes > QA_MAX_IMAGE_BYTES && changed.contains(&path.as_str()) {
            let kb = |n: u64| n.div_ceil(1024).to_string();
            let args = ["size".into(), kb(*bytes), kb(QA_MAX_IMAGE_BYTES)];
            found.push(finding("QA-002", Severity::Warning, path, None, &args));
        }
    }
    found
}

/// LINT-ENV: 등록 명령이 시작조차 못 했다(실행 파일 없음, 셸의 '명령 없음' 종료). 코드 실패가 아니다.
pub fn env_finding(names: &str, config_path: &str) -> LintFinding {
    finding(
        "LINT-ENV",
        Severity::Warning,
        config_path,
        None,
        &[names.to_string()],
    )
}

/// LINT-000(`commands`가 비었다)과 LINT-001(브랜치가 `lint.json`을 바꿨다).
pub fn config_finding(code: &str, config_path: &str) -> LintFinding {
    finding(code, Severity::Warning, config_path, None, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str = include_str!("../../fullops/assets/repo/config/lint.json");
    const INDEX: &str = include_str!("../../fullops/assets/repo/docs/deliverables/README.md");

    #[test]
    fn template_refuses_left_debug_tags() {
        let config = parse_lint_config(None, TEMPLATE).unwrap();
        let (rules, broken) = compile_rules(&config.rules);
        assert!(broken.is_empty(), "{broken:?}");
        let rule = rules.iter().find(|r| r.code == "SLOP-005").unwrap();
        assert_eq!(rule.severity, Severity::Error);
        // 이 파일도 검사 대상이라 태그를 이어 붙여 만든다
        let tagged = format!("eprintln!(\"[{}-3fa1] x\");", "DEBUG");
        assert!(rule.pattern.is_match(&tagged).unwrap());
        assert!(!rule.pattern.is_match("[DEBUG-xyz1] [DEBUG]").unwrap());
    }

    #[test]
    fn doc_checks_follow_own_excludes_only() {
        // #77: 사용자가 exclude에 넣은 문서는 DOC 검사도 건너뛴다. 템플릿 기본값(tasks/** 등)은 문서 검사를 끄지 않는다
        let own = r#"{"exclude":[".fullops/tasks/**",".fullops/docs/design-docs/design.md"]}"#;
        let docs = doc_excludes(Some(own), TEMPLATE);
        assert!(docs.is_match(".fullops/docs/design-docs/design.md"));
        assert!(!docs.is_match(".fullops/tasks/K/plan.md"));
        assert!(doc_excludes(None, TEMPLATE).is_empty());
    }

    #[test]
    fn init_project_md_needs_no_front_matter() {
        let stock = include_str!("../../fullops/assets/repo/guide/project.md");
        let index = parse_deliverable_index(INDEX);
        assert!(doc_findings(".fullops/guide/project.md", stock, &index).is_empty());
    }

    #[test]
    fn init_guide_docs_need_no_front_matter() {
        // #56: init이 깐 안내 문서는 front matter 없이도 DOC-003이 아니다
        let index = parse_deliverable_index(INDEX);
        for path in [
            ".fullops/docs/deliverables/README.md",
            ".fullops/guide/agents/domain.md",
            ".fullops/guide/lint.md",
        ] {
            assert!(
                doc_findings(
                    path,
                    "# 안내
",
                    &index
                )
                .is_empty(),
                "{path}"
            );
        }
        assert!(
            !doc_findings(
                ".fullops/docs/notes/a.md",
                "# 메모
",
                &index
            )
            .is_empty()
        );
    }

    #[test]
    fn template_lint_json_and_index_are_read() {
        let config = parse_lint_config(None, TEMPLATE).expect("템플릿");
        let (rules, broken) = compile_rules(&config.rules);
        assert_eq!((rules.len(), broken.len()), (8, 0), "{broken:?}");
        let exclude = lint_excludes(None, TEMPLATE);
        assert!(exclude.is_match("web/node_modules/a.js") && exclude.is_match("node_modules/a.js"));
        assert!(exclude.is_match("Cargo.lock") && !exclude.is_match("src/a.js"));
        // exclude가 있으면 그것만 쓰고, 없거나 읽히지 않으면 템플릿이다
        let own = lint_excludes(Some(r#"{"exclude":["gen/**"]}"#), TEMPLATE);
        assert!(own.is_match("gen/a.py") && !own.is_match("node_modules/a.js"));
        assert!(lint_excludes(Some("{}"), TEMPLATE).is_match("node_modules/a.js"));
        assert!(lint_excludes(Some("깨짐"), TEMPLATE).is_match("node_modules/a.js"));
        // 일부 키만 적은 size는 템플릿 값과 합친다
        let partial = r#"{"schema_version":1,"size":{"max_code_lines":10}}"#;
        let size = parse_lint_config(Some(partial), TEMPLATE)
            .expect("부분 설정")
            .size;
        assert_eq!((size.max_code_lines, size.max_doc_lines), (10, 500));
        for bad in [
            r#"{"schema_version":2}"#,
            r#"{"commands":[{"name":"a","run":[]}]}"#,
            r#"{"commands":[{"name":"a","run":["x"],"cwd":"../out"}]}"#,
            r#"{"commands":[{"name":"a","run":["x"],"level":"full"}]}"#,
            r#"{"commands":[{"name":"a","run":["x"],"paths":[]}]}"#,
        ] {
            assert!(parse_lint_config(Some(bad), TEMPLATE).is_err(), "{bad}");
        }

        let rows = parse_deliverable_index(INDEX);
        assert_eq!(rows.len(), 13);
        let d06 = &rows[5];
        assert_eq!(
            (d06.id.as_str(), d06.title.as_str(), d06.summary.as_str()),
            ("D06", "엔티티정의서", "분석")
        );
        assert_eq!(d06.status, "미작성");
        assert_eq!(d06.sources, [".fullops/docs/design-docs/data-model.md"]);
        assert_eq!(rows[2].sources.len(), 2);
        assert!(owns(
            &rows[1],
            ".fullops/docs/planning/product-specs/a/login.md"
        ));
        assert!(!owns(
            &rows[1],
            ".fullops/docs/planning/product-specs/a.png"
        ));
    }

    #[test]
    fn qa_rules_see_committed_evidence_only() {
        let qa = |name: &str| format!(".fullops/tasks/A-1/qa/{name}");
        let changed = [
            qa("report.md"),
            qa("flow.WEBM"),
            qa("trace.zip"),
            qa("raw/trace.zip"),
            qa("shots/raw/a.mp4"),
            qa("big.png"),
            ".fullops/tasks/A-1/reviews/0123456789ab/a.zip".to_string(),
            "src/demo.mp4".to_string(),
        ];
        let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
        let mut images: Vec<(String, u64)> =
            (0..12).map(|n| (qa(&format!("s{n}.png")), 10)).collect();
        // 12장까지는 받고, 1MB는 넘어야 걸린다. raw/의 이미지는 세지 않는다
        images.push((qa("raw/extra.png"), 10));
        let shown = |found: &[LintFinding]| -> Vec<String> {
            found
                .iter()
                .map(|f| format!("{} {} {}", f.code, f.path, f.message))
                .collect()
        };
        assert_eq!(
            shown(&qa_findings(&changed, &images)),
            [
                format!(
                    "QA-001 {} 커밋하는 QA 증거에 압축·영상·trace 파일이 있다.",
                    qa("flow.WEBM")
                ),
                format!(
                    "QA-001 {} 커밋하는 QA 증거에 압축·영상·trace 파일이 있다.",
                    qa("trace.zip")
                ),
            ]
        );
        images.push((qa("big.png"), QA_MAX_IMAGE_BYTES + 1));
        images.push((qa("old-big.png"), QA_MAX_IMAGE_BYTES * 3));
        let found = qa_findings(&[changed[5]], &images);
        assert_eq!(
            shown(&found),
            [
                "QA-002 .fullops/tasks/A-1/qa/ QA 폴더의 이미지가 14장이다(상한 12장).".to_string(),
                format!(
                    "QA-002 {} QA 이미지가 1025KB다(상한 1024KB).",
                    qa("big.png")
                ),
            ]
        );
        assert!(found.iter().all(|f| f.severity == Severity::Warning));
        // QA 폴더를 건드리지 않은 변경은 폴더의 장 수를 보지 않는다
        assert!(qa_findings(&["src/a.py"], &images).is_empty());
        assert_eq!(qa_evidence(&qa("raw/a.png")), None);
        assert!(qa_image(&qa("a.JPG")) && !qa_image(&qa("report.md")));
    }

    #[test]
    fn diff_hunks_give_added_line_numbers() {
        let diff = "diff --git a/a.py b/a.py\n--- a/a.py\n+++ b/a.py\n@@ -2 +2,2 @@ def f():\n-old\n+++ b/fake.py\n+@@ -1 +9 @@\n\
                    @@ -10,0 +12 @@\n+tail\n\\ No newline at end of file\n\
                    diff --git a/gone.py b/gone.py\n--- a/gone.py\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n\
                    diff --git a/sp ace.py b/sp ace.py\n--- a/sp ace.py\t\n+++ b/sp ace.py\t\n@@ -0,0 +1 @@\n+x\n\
                    diff --git \"a/q\\\"\\355\\225\\234.py\" \"b/q\\\"\\355\\225\\234.py\"\n--- /dev/null\n+++ \"b/q\\\"\\355\\225\\234.py\"\n@@ -0,0 +1,3 @@\n+1\n+2\n+3\n\
                    diff --git a/mode.sh b/mode.sh\nold mode 100644\nnew mode 100755\n";
        let added = added_lines(diff);
        assert_eq!(added["a.py"], [2, 3, 12]);
        assert_eq!(added["sp ace.py"], [1]);
        assert_eq!(added["q\"한.py"], [1, 2, 3]);
        assert_eq!(added.len(), 3);
    }

    #[test]
    fn code_lines_skip_comments_and_docstrings() {
        let py = "\"\"\"모듈 설명.\n둘째 줄.\n\"\"\"\nimport os  # 주석\n\n# 주석\ndef f():\n    '''한 줄 docstring'''\n    text = \"\"\"\n    본문\n    \"\"\"\n    return text\n";
        assert_eq!(code_lines(py, ".py"), 6);
        let ts = "// 머리\n/* 여러\n줄 */ const a = 1;\n\nconst b = 2; // 끝\n<!-- x -->\n";
        assert_eq!(code_lines(ts, ".ts"), 2);
        assert_eq!(code_lines("#!/bin/sh\n\necho 1\n", ".sh"), 1);
        assert_eq!(code_lines("# 제목\n\n글\n", ".md"), 3);
        assert_eq!(code_lines("---\nid: D1\n---\n# 제목\n\n글\n", ".md"), 3);
    }

    #[test]
    fn header_summary_reads_the_first_comment() {
        assert_eq!(
            header_summary("#!/usr/bin/env python3\n\"\"\"결제 재시도.\"\"\"\n", ".py"),
            "결제 재시도."
        );
        assert_eq!(
            header_summary("\"\"\"\n결제 재시도.\n\"\"\"\n", ".py"),
            "결제 재시도."
        );
        assert_eq!(header_summary("# 배포 도구\necho\n", ".sh"), "배포 도구");
        assert_eq!(
            header_summary("//! 색인 만들기.\nfn f() {}\n", ".rs"),
            "색인 만들기."
        );
        assert_eq!(header_summary("/**\n * 버튼.\n */\n", ".TSX"), "버튼.");
        assert_eq!(header_summary("# 제목\n", ".md"), "제목");
        assert_eq!(header_summary("import os\n", ".py"), "");
        assert_eq!(header_summary("", ".py"), "");
    }

    #[test]
    fn test_files_are_recognised_by_name_and_folder() {
        for path in [
            "test_a.py",
            "src/a.test.ts",
            "a_spec.rb",
            "app/FooTests.swift",
            "pkg/tests/util.py",
            "a_test.go",
        ] {
            assert!(is_test(path), "{path}");
        }
        for path in ["src/a.py", "contest/a.py", "latest.py", "testing.md"] {
            assert!(!is_test(path), "{path}");
        }
    }

    #[test]
    fn slow_unscoped_command_is_lint_002() {
        let command = |json: &str| -> LintCommand { serde_json::from_str(json).expect("명령") };
        let plain = command(r#"{"name":"build","run":["make"]}"#);
        assert!(slow_finding(&plain, 121.0, "lint.json").is_some_and(|f| f.code == "LINT-002"));
        assert!(slow_finding(&plain, 120.0, "lint.json").is_none());
        let scoped = command(r#"{"name":"t","kind":"test","run":["x"],"level":"full"}"#);
        assert!(slow_finding(&scoped, 500.0, "lint.json").is_none());
        let required =
            command(r#"{"name":"t","kind":"test","run":["x"],"paths":["a/**"],"required":true}"#);
        assert!(slow_finding(&required, 500.0, "lint.json").is_some());
    }

    /// RSI-44: ANTI-004는 시험 API의 skip·only·todo와 앞에 단어·점이 없는 pending(만 잡는다.
    #[test]
    fn skip_marks_only_test_apis() {
        for line in [
            "    assert!(state.pending().next().is_none());",
            "    for l in text.lines().skip(1) {",
            "    let rest = items.iter().skip(2);",
        ] {
            assert!(!SKIP.hit(line), "{line}");
        }
        for line in [
            "it.skip('a', () => {})",
            "test.describe.only('a', () => {})",
            "    this.skip();",
            "describe.skip('a')",
            "it.todo('later')",
            "pending('not yet')",
            "xit('a')",
            "#[ignore]",
        ] {
            assert!(SKIP.hit(line), "{line}");
        }
    }

    /// `fit`은 문장이 시작하는 자리에 온 것만 표식이다. 다른 `x`·`f` 표식은 어디에 있어도 잡는다.
    #[test]
    fn fit_is_a_mark_only_where_a_statement_starts() {
        for line in [
            "  // 긴 이름은 cut to fit (\"세 줄까지\")",
            "  const short = fit('긴 글', 3);",
            "  expect(fit('긴 글', 3)).toBe('긴 글');",
            "  const label = `${fit('긴 글', 3)}`;",
            "    model.fit(rows)",
        ] {
            assert!(!SKIP.hit(line), "{line}");
        }
        for line in [
            "fit('a', () => {})",
            "  fit (name, () => {})",
            "  fit(",
            "describe('a', () => { fit('b', run) })",
            "describe('a', () => fit('b', run))",
            "setup(); fit(`b`, run)",
            "if (only) fit('b', run)",
            "only && fdescribe('a', run)",
            "only && ftest('a', run)",
            "only && xit('a', run)",
            "it.only('a', run)",
            "describe.skip('a', run)",
        ] {
            assert!(SKIP.hit(line), "{line}");
        }
    }

    /// SEC-001: 큰따옴표 안이 대문자 이름의 환경 변수 하나뿐인 줄만 넘긴다.
    #[test]
    fn a_lone_shell_variable_is_not_a_secret() {
        // 예시가 이 레포의 lint에 걸리지 않게 이름과 값을 나눠 적는다
        let line = |value: &str| format!("API_KEY={value}");
        let flagged = |line: &str| SECRET.hit(line) && !SECRET_OK.hit(line);
        for value in [
            r#""$API_KEY" run"#,
            r#""${API_KEY}""#,
            r#""$OTHER_KEY"; run)"#,
        ] {
            assert!(!flagged(&line(value)), "{value}");
        }
        let real = r#""k3y-9f21""#;
        for value in [
            real,
            r#""${API_KEY:-k3y-9f21}""#,
            r#""$PREFIX-9f21""#,
            r#""k3y$SUFFIX""#,
            r#""$A$B""#,
            r#""$A"k3y-9f21"#,
            r#""$A""k3y-9f21""#,
            r#"'$API_KEY'"#,
            r#""$ecret123""#,
            r#""$Ecret123""#,
            r#""${api_key}""#,
            &format!(r#""$API_KEY" {}"#, line(real)),
        ] {
            assert!(flagged(&line(value)), "{value}");
        }
    }

    /// KnowsLink RSI-96: `paths`가 맞은 시험 명령은 코드 확장자 밖 파일만 바뀌어도 돈다. `paths`가 없으면 지금처럼 건너뛴다.
    #[test]
    fn matched_paths_run_a_test_without_code_changes() {
        let command: LintCommand = serde_json::from_str(
            r#"{"name":"product-test","kind":"test","run":["make","test"],"paths":["Makefile","db/**"]}"#,
        )
        .unwrap();
        let changed = |p: &str| vec![p.to_string()];
        assert_eq!(
            skip_reason(&command, TestLevel::Standard, &changed("Makefile"), false),
            None
        );
        assert_eq!(
            skip_reason(&command, TestLevel::Standard, &changed("db/a.sql"), false),
            None
        );
        assert_eq!(
            skip_reason(&command, TestLevel::Standard, &changed("README.md"), false).as_deref(),
            Some(msg::SKIP_PATHS)
        );
        let plain: LintCommand =
            serde_json::from_str(r#"{"name":"test","kind":"test","run":["make","test"]}"#).unwrap();
        assert_eq!(
            skip_reason(&plain, TestLevel::Standard, &changed("Makefile"), false).as_deref(),
            Some(msg::SKIP_NO_CODE)
        );
    }

    /// 제한 시간의 80%를 넘으면 알린다. 80%까지는 조용하다.
    #[test]
    fn a_command_close_to_its_limit_is_warned() {
        let command: LintCommand =
            serde_json::from_str(r#"{"name":"test","kind":"test","run":["make"]}"#).unwrap();
        assert_eq!(limit_finding(&command, 80.0, 100, "lint.json"), None);
        let found = limit_finding(&command, 80.1, 100, "lint.json").unwrap();
        assert_eq!(
            (found.code.as_str(), found.severity),
            ("LINT-003", Severity::Warning)
        );
        assert!(found.message.contains("100초"), "{}", found.message);
    }

    /// 적지 않은 레포는 `run`의 글자를 그대로 쓴다. 나누면 1부터 세는 번호를 채운다. 잘못 적은 설정은 시작 전에 막는다.
    #[test]
    fn shards_fill_the_command_and_reject_bad_settings() {
        let base = r#"{"schema_version":1,"size":{"severity":"WARNING","max_code_lines":0,"max_doc_lines":0,"max_diff_added":0}}"#;
        let parse = |more: &str| {
            let text = format!(
                r#"{{"commands":[{{"name":"t","kind":"test","run":["x","{{shard}}/{{shards}}"]{more}}}]}}"#
            );
            parse_lint_config(Some(&text), base)
        };
        let args =
            |more: &str, shard| parse(more).unwrap().commands[0].shard_args(shard)[1].clone();
        assert_eq!(args("", 1), "{shard}/{shards}");
        assert_eq!(args(r#","shards":4"#, 1), "1/4");
        assert_eq!(args(r#","shards":4"#, 4), "4/4");
        assert_eq!(args(r#","shards":1"#, 1), "1/1");
        for bad in [r#","shards":0"#, r#","shards":65"#] {
            assert!(parse(bad).is_err_and(|e| e.contains("shards")), "{bad}");
        }
        for (kind, run) in [("lint", "{shard}"), ("test", "all")] {
            let text = format!(
                r#"{{"commands":[{{"name":"t","kind":"{kind}","shards":2,"run":["x","{run}"]}}]}}"#
            );
            assert!(parse_lint_config(Some(&text), base).is_err_and(|e| e.contains("shards")));
        }
    }
}
