//! 지도 원천(`.fullops/docs/design-docs/code-map.toml`)과 바뀐 부분 한 줄.
//! 원천은 개념·기능·구성 요소마다 경로 glob과 외부 서비스를 적는다. 여기서는 `git diff --numstat`을 glob에 대기만 한다(LLM 0).
//! TOML 해석은 `fullops`가 한다(core는 `toml`을 쓰지 않는다).

use crate::model::FileStat;
use serde::Deserialize;

/// 지도 원천 한 장.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CodeMap {
    pub part: Vec<Part>,
}

/// 지도의 상자 하나. `kind`는 concept·feature·component 가운데 하나다.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Part {
    pub name: String,
    pub kind: String,
    pub summary: String,
    pub paths: Vec<String>,
    pub uses: Vec<String>,
    pub services: Vec<String>,
}

/// 바뀐 상자(원천 순서)와 어느 상자에도 안 맞는 파일.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    pub parts: Vec<(String, u32, u32)>,
    pub unmapped: Vec<String>,
}

/// 파일 하나가 여러 상자(기능과 구성 요소)에 걸리면 각 상자에 센다.
pub fn changed(map: &CodeMap, stats: &[FileStat]) -> Changed {
    let sets: Vec<_> = map
        .part
        .iter()
        .map(|p| crate::review::globs(&p.paths))
        .collect();
    let mut sums = vec![None::<(u32, u32)>; map.part.len()];
    let mut unmapped = Vec::new();
    for stat in stats {
        let mut hit = false;
        for (sum, set) in sums.iter_mut().zip(&sets) {
            if set.is_match(&stat.path) {
                let (a, d) = sum.get_or_insert((0, 0));
                *a += stat.added;
                *d += stat.deleted;
                hit = true;
            }
        }
        if !hit {
            unmapped.push(stat.path.clone());
        }
    }
    let parts = map
        .part
        .iter()
        .zip(sums)
        .filter_map(|(p, sum)| sum.map(|(a, d)| (p.name.clone(), a, d)))
        .collect();
    Changed { parts, unmapped }
}

/// 출력에 붙일 줄. 바뀐 파일이 없으면 빈 목록이다. 안 맞는 파일이 있으면 WARNING 한 줄을 더한다.
pub fn lines(changed: &Changed) -> Vec<String> {
    let mut out = Vec::new();
    if !changed.parts.is_empty() {
        let parts: Vec<String> = changed
            .parts
            .iter()
            .map(|(n, a, d)| format!("{n}(+{a} −{d})"))
            .collect();
        out.push(format!("바뀐 기능/구성 요소: {}", parts.join(", ")));
    }
    if let [first, ..] = changed.unmapped.as_slice() {
        let more = match changed.unmapped.len() - 1 {
            0 => String::new(),
            n => format!(" 외 {n}개"),
        };
        out.push(format!(
            "WARNING MAP-001: 지도 원천의 어느 glob에도 안 맞는 파일: {first}{more} (`.fullops/docs/design-docs/code-map.toml`에 더한다)"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(path: &str, added: u32, deleted: u32) -> FileStat {
        FileStat {
            path: path.into(),
            added,
            deleted,
            binary: false,
        }
    }

    fn part(name: &str, paths: &[&str]) -> Part {
        Part {
            name: name.into(),
            paths: paths.iter().map(|p| p.to_string()).collect(),
            ..Part::default()
        }
    }

    #[test]
    fn sums_per_part_and_warns_once_for_unmapped() {
        let map = CodeMap {
            part: vec![
                part("hook", &["crates/fullops/src/hook/**"]),
                part("store", &["crates/fullops-store/**"]),
                part(
                    "리뷰",
                    &[
                        "crates/fullops/src/cmd/review.rs",
                        "crates/fullops/src/hook/**",
                    ],
                ),
            ],
        };
        let got = changed(
            &map,
            &[
                stat("crates/fullops/src/hook/a.rs", 100, 20),
                stat("crates/fullops/src/hook/b.rs", 20, 10),
                stat("README.md", 1, 0),
                stat("x/y.txt", 1, 0),
            ],
        );
        assert_eq!(
            got.parts,
            vec![("hook".into(), 120, 30), ("리뷰".into(), 120, 30)]
        );
        assert_eq!(
            lines(&got),
            vec![
                "바뀐 기능/구성 요소: hook(+120 −30), 리뷰(+120 −30)".to_string(),
                "WARNING MAP-001: 지도 원천의 어느 glob에도 안 맞는 파일: README.md 외 1개 (`.fullops/docs/design-docs/code-map.toml`에 더한다)".to_string(),
            ]
        );
        assert!(lines(&changed(&map, &[])).is_empty());
    }
}
