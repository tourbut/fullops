//! 시험 도구의 요약 줄에서 돌린 시험의 수를 읽는다(`docs/design-changes.md` 51절). 건너뛴 시험은 세지 않는다.
//! 아는 요약 줄이 없거나 두 도구의 것이 섞였으면 `None`이다: 지어내지 않고 '모름'으로 적는다.

use std::collections::BTreeMap;

pub fn tests_run(output: &str) -> Option<u32> {
    let mut found: BTreeMap<&str, u32> = BTreeMap::new();
    for line in plain(output).lines() {
        if let Some((tool, count)) = summary(line.trim()) {
            *found.entry(tool).or_default() += count;
        }
    }
    match found.len() {
        1 => found.into_values().next(),
        _ => None,
    }
}

/// 색을 입히는 ANSI 시퀀스(`ESC [ … 글자`)를 뗀다.
fn plain(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        out.push_str(end.map_or("", |at| &part[at + 1..]));
    }
    out
}

/// `3 passed`처럼 수 뒤에 온 낱말이 `words`에 있는 것의 합.
fn tally(text: &str, words: &[&str]) -> u32 {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || ",;|".contains(c))
        .filter(|t| !t.is_empty())
        .collect();
    let pairs = tokens.windows(2).filter(|p| words.contains(&p[1]));
    pairs.filter_map(|p| p[0].parse::<u32>().ok()).sum()
}

fn summary(line: &str) -> Option<(&'static str, u32)> {
    const RAN: &[&str] = &["passed", "failed"];
    // cargo test(libtest). 바이너리마다 한 줄이라 더한다
    if let Some(rest) = line.strip_prefix("test result: ") {
        return Some(("cargo", tally(rest, &["passed", "failed", "measured"])));
    }
    // cargo nextest: `Summary [ 0.5s] 10 tests run: 10 passed`, 멈췄으면 `4/10 tests run`
    if line.starts_with("Summary [") {
        let (head, _) = line
            .split_once(" tests run:")
            .or_else(|| line.split_once(" test run:"))?;
        let count = head.rsplit(' ').next()?.split('/').next()?;
        return Some(("nextest", count.parse().ok()?));
    }
    // Jest: `Tests: 1 failed, 3 passed, 4 total`
    if let Some(rest) = line.strip_prefix("Tests:") {
        return rest.ends_with(" total").then(|| ("jest", tally(rest, RAN)));
    }
    // Vitest: `Tests  1 failed | 3 passed (4)`
    if let Some(rest) = line.strip_prefix("Tests ") {
        return rest.ends_with(')').then(|| ("vitest", tally(rest, RAN)));
    }
    // node --test: `ℹ pass 3`, TAP이면 `# pass 3`
    if let Some(rest) = line.strip_prefix("ℹ ").or_else(|| line.strip_prefix("# ")) {
        let (word, count) = rest.split_once(' ')?;
        let count = count.parse().ok()?;
        return matches!(word, "pass" | "fail").then_some(("node", count));
    }
    // pytest: `== 1 failed, 3 passed in 0.12s ==`. `-q`면 `=`가 없다
    let (head, took) = line.trim_matches(['=', ' ']).rsplit_once(" in ")?;
    let took = took.split(' ').next()?.strip_suffix('s')?;
    took.parse::<f64>().ok()?;
    if head == "no tests ran" {
        return Some(("pytest", 0));
    }
    let counted = |part: &str| {
        let word = part
            .split_once(' ')
            .filter(|(n, _)| n.parse::<u32>().is_ok());
        word.is_some_and(|(_, word)| {
            [
                "passed",
                "failed",
                "skipped",
                "deselected",
                "xfailed",
                "xpassed",
                "error",
                "errors",
                "warning",
                "warnings",
                "rerun",
            ]
            .contains(&word)
        })
    };
    head.split(", ").all(counted).then(|| {
        (
            "pytest",
            tally(head, &["passed", "failed", "xfailed", "xpassed"]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::tests_run;

    #[test]
    fn known_summaries_are_counted() {
        for (output, count) in [
            (
                "==== 1 failed, 3 passed, 2 skipped, 1 warning in 0.12s ====",
                4,
            ),
            ("...\n3 passed in 62.03s (0:01:02)\n", 3),
            ("=== no tests ran in 0.01s ===", 0),
            (
                "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 5 filtered out; finished in 0.00s\n\
                 test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s",
                5,
            ),
            (
                "     Summary [   0.512s] 10 tests run: 10 passed, 2 skipped",
                10,
            ),
            ("Tests:       1 failed, 2 skipped, 3 passed, 6 total", 4),
            (
                "\u{1b}[2m      Tests \u{1b}[22m \u{1b}[1m\u{1b}[32m3 passed\u{1b}[39m\u{1b}[22m\u{1b}[90m (3)\u{1b}[39m",
                3,
            ),
            ("ℹ tests 5\nℹ pass 3\nℹ fail 1\nℹ skipped 1", 4),
        ] {
            assert_eq!(tests_run(output), Some(count), "{output}");
        }
    }

    #[test]
    fn anything_else_is_unknown() {
        for output in [
            "",
            "모두 통과했습니다",
            "built 3 files in 1.2s",
            "12 passed the review in 3 days",
            // 시험 안에서 다른 도구를 돌렸다
            "test result: ok. 3 passed; 0 failed; 0 ignored\n2 passed in 0.10s",
        ] {
            assert_eq!(tests_run(output), None, "{output}");
        }
    }
}
