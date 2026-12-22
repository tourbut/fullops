//! `fullops find`: 지시서에 맞는 코드·문서 후보를 찾는다(설계 8.14절). 추천이고 게이트가 아니다(묶음 J).
//! 네트워크를 부르지 않는다. 후보는 지시서가 적은 경로(seed)가 먼저이고 나머지는 로컬 순위다.

use crate::assets;
use crate::cli::{CliError, Ctx, EXIT_OK};
use fullops_core::explore::{self, FindCandidate, FindOptions, FindResult, IndexEntry, Scope};
use fullops_core::layout;
use fullops_core::model::{
    EXPLORE_V, RoleId, TaskKey, TreeEntry, path_text, same_path, sha256_hex,
};
use fullops_ext::{Git, GitCli};
use fullops_store::Repo;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

// ── 지시서, 색인, 재사용 ────────────────────────────────────────────────

/// 탐색 명령이 읽은 지시서와 그 시점의 `HEAD`.
struct Task {
    pub key: TaskKey,
    pub role: RoleId,
    pub round: u32,
    /// 인박스 글 전체.
    pub inbox: String,
    /// 지시서 파일의 레포 상대 경로.
    pub inbox_path: String,
    pub head: String,
    pub instruction_sha256: String,
}

impl Task {
    /// 지금 입력의 머리 필드. 있던 결과와 견준다(J-04가 달라진 이름을 적는다).
    pub fn header<T: Serialize>(&self, options: &T, input_sha256: &str) -> Value {
        json!({
            "role": self.role, "round": self.round, "head": self.head,
            "instruction_sha256": self.instruction_sha256, "options": options,
            "input_sha256": input_sha256,
        })
    }
}

/// 인박스 글이 그 과제의 지시서면 front matter의 `round`(읽지 못하면 0).
fn inbox_round(text: &str, key: &TaskKey) -> Option<u32> {
    let (front, _) = fullops_core::parse_front_matter(text).ok()?;
    (front.get("key") == Some(key.as_str()))
        .then(|| front.get("round").and_then(|r| r.parse().ok()).unwrap_or(0))
}

/// 지시서와 `HEAD`를 읽는다. 지시서가 이 체크아웃에 없거나 `key`가 다르면 J-01이다.
fn load_task(repo: &Repo, git: &dyn Git, key: &TaskKey, role: &RoleId) -> Result<Task, CliError> {
    let inbox = fullops_store::read_text(&repo.inbox_path(role))
        .yes()
        .flatten();
    let round = inbox.as_deref().and_then(|text| inbox_round(text, key));
    let (Some(inbox), Some(round)) = (inbox, round) else {
        let args = [role.to_string(), key.to_string()];
        return Err(CliError::Refused(vec![explore::refuse(
            "J-01", &args, key, role,
        )]));
    };
    let head = git
        .rev_parse("HEAD")
        .yes()
        .ok_or_else(|| CliError::External("git에서 HEAD를 읽지 못했습니다.".into()))?;
    Ok(Task {
        key: key.clone(),
        role: role.clone(),
        round,
        instruction_sha256: explore::instruction_sha256(&inbox),
        inbox,
        inbox_path: explore::instruction_path(role),
        head: head.as_str().to_string(),
    })
}

/// 과제 키와 `--role`.
fn ids(key: Option<String>, role: Option<String>) -> Result<(TaskKey, RoleId), CliError> {
    let usage = |text: String| CliError::Usage(text);
    let key = key.ok_or_else(|| usage("과제 키가 필요합니다: <KEY>".into()))?;
    let role = role.ok_or_else(|| usage("--role <역할>이 필요합니다.".into()))?;
    Ok((
        TaskKey::new(key).map_err(|e| usage(e.to_string()))?,
        RoleId::new(role).map_err(|e| usage(e.to_string()))?,
    ))
}

/// 준 경로를 레포 상대 경로(슬래시 표기)로 바꾼다. 상대 경로는 레포 루트 기준이다. 레포 밖이면 `Err(슬래시 표기)`다.
pub(super) fn repo_path(repo: &Repo, raw: &str) -> Result<String, String> {
    let text = path_text(Path::new(raw));
    let root = path_text(&repo.root);
    let rel = match Path::new(raw).is_absolute() {
        true => match text.get(..root.len()).zip(text.get(root.len()..)) {
            Some((head, rest)) if same_path(head, &root) && rest.starts_with('/') => rest,
            _ => return Err(text.clone()),
        },
        false => text.as_str(),
    };
    let mut parts: Vec<&str> = Vec::new();
    for piece in rel.split('/') {
        match piece {
            "" | "." => {}
            ".." if parts.pop().is_none() => return Err(text.clone()),
            ".." => {}
            other => parts.push(other),
        }
    }
    match parts.is_empty() {
        true => Err(text.clone()),
        false => Ok(parts.join("/")),
    }
}

/// 작업 트리의 경로 규칙(설계 8.14절 표). 걸리면 사유다: `sensitive path`·`symlink`·`not a file`.
pub(super) fn path_refusal(repo: &Repo, rel: &str) -> Option<&'static str> {
    if !explore::sendable_path(rel) {
        return Some("sensitive path");
    }
    let mut at = repo.root.clone();
    for piece in rel.split('/') {
        at.push(piece);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Some("symlink"),
            Ok(_) => {}
            Err(_) => return Some("not a file"),
        }
    }
    if !at.is_file() {
        return Some("not a file");
    }
    // 준 이름이 별칭(8.3 짧은 이름, 끝의 점·공백, 다른 대소문자)이면 같은 파일이 다른 이름으로 열린다. 실제 이름으로 한 번 더 본다
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    let inside = real(&at)
        .zip(real(&repo.root))
        .and_then(|(file, root)| file.strip_prefix(root).ok().map(path_text));
    match inside {
        Some(rel) if explore::sendable_path(&rel) => None,
        _ => Some("sensitive path"),
    }
}

/// 결과와 문구에 적는 경로. 레포 안이면 상대 경로, 밖이면(역할 워크트리에서 본 Git 공용 디렉터리) 절대 경로다.
fn shown(repo: &Repo, path: &Path) -> String {
    path_text(path.strip_prefix(&repo.root).unwrap_or(path))
}

/// `HEAD`의 tree(`ls-tree` 한 번)와 그 커밋의 `config/lint.json`·`.gitattributes` 글.
fn tree_of(
    git: &dyn Git,
    head: &str,
) -> Result<(Vec<TreeEntry>, Option<String>, Option<String>), CliError> {
    let tree = git.ls_tree(head).yes().ok_or_else(|| {
        CliError::External("git ls-tree로 HEAD의 파일 목록을 읽지 못했습니다.".into())
    })?;
    let read = |path: &str| {
        let has = tree.iter().any(|e| e.path == path);
        has.then(|| git.show_blobs(&[(head.to_string(), path.into())]).yes())
            .flatten()
            .and_then(|mut found| found.pop().flatten())
            .and_then(|bytes| String::from_utf8(bytes).ok())
    };
    let lint = read(layout::lint_json());
    let attributes = read(".gitattributes");
    Ok((tree, lint, attributes))
}

/// 색인 만들기(설계 8.14절 "색인 만들기" 2~5번). 그 범위의 대상 blob을 골라 색인을 고치고 항목 전체를 돌려준다.
fn index(
    repo: &Repo,
    git: &dyn Git,
    scope: Scope,
    tree: &[TreeEntry],
    lint: Option<&str>,
    attributes: Option<&str>,
) -> Vec<IndexEntry> {
    let exclude = fullops_core::lint_excludes(lint, assets::LINT_JSON);
    // 산출물·생성물·옛 기록은 두 범위 모두에서 뺀다. 레포는 `.gitattributes`의 linguist-generated 등으로 더 뺄 수 있다
    let mut skipped: Vec<String> = explore::EXPLORE_EXCLUDE
        .iter()
        .map(|g| g.to_string())
        .collect();
    skipped.extend(
        attributes
            .map(explore::attribute_excludes)
            .unwrap_or_default(),
    );
    let skip = fullops_core::lint_rules::globs(&skipped);
    let targets: Vec<TreeEntry> = tree
        .iter()
        .filter(|e| {
            let path = e.path.as_str();
            let inside = layout::inside(path);
            let squad = inside.is_some();
            // 보관(1.24.0 기록)은 탐색 대상이 아니다
            let archived = inside.is_some_and(|rel| rel.starts_with("archive/"));
            e.kind == "blob"
                && !archived
                && matches!(e.mode.as_str(), "100644" | "100755")
                && !path.ends_with(".meta")
                && explore::sendable_path(path)
                && !skip.is_match(path)
                && match scope {
                    Scope::Code => {
                        !squad
                            && !["AGENTS.md", "CLAUDE.md", "GEMINI.md"].contains(&path)
                            && !exclude.is_match(path)
                    }
                    Scope::Documents => path.ends_with(".md") && (squad || !exclude.is_match(path)),
                }
        })
        .cloned()
        .collect();
    // 제외 목록은 그 커밋의 것, 없으면 내장 템플릿의 것이다(lint와 같은 기본값)
    let list = |text: &str| {
        let lint = serde_json::from_str::<Value>(text).ok()?;
        lint.get("exclude").filter(|e| e.is_array()).cloned()
    };
    let exclude = lint.and_then(list).or_else(|| list(assets::LINT_JSON));
    let config = json!({ "scope": scope, "exclude": exclude, "skip": skipped, "max_blob": explore::MAX_BLOB });
    fullops_store::update_index(
        repo,
        scope,
        &sha256_hex(config.to_string().as_bytes()),
        &targets,
        &mut |oids| git.blob_prefixes(oids, explore::MAX_BLOB),
    )
}

/// "재사용과 덮어쓰기" 표(설계 8.14절). 같은 입력의 결과가 있으면 그 바이트, 새로 만들 차례면 `None`이고,
/// 입력이 다른데 `--force`가 없으면 J-04다. 읽히지 않거나 `v`가 `EXPLORE_V`가 아닌 파일은 없는 것으로 본다.
fn prior(
    repo: &Repo,
    file_name: &str,
    header: &Value,
    force: bool,
    task: &Task,
) -> Result<Option<Vec<u8>>, CliError> {
    let Ok(bytes) = std::fs::read(repo.explore_dir().join(file_name)) else {
        return Ok(None);
    };
    let old = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(|old| !force && old["v"] == json!(EXPLORE_V));
    let Some(old) = old else {
        return Ok(None);
    };
    if old["input_sha256"] == header["input_sha256"] {
        return Ok(Some(bytes));
    }
    let changed: Vec<&str> = ["role", "round", "head", "instruction_sha256", "options"]
        .into_iter()
        .filter(|name| old[name] != header[name])
        .collect();
    let args = [file_name.to_string(), changed.join("·")];
    Err(CliError::Refused(vec![explore::refuse(
        "J-04", &args, &task.key, &task.role,
    )]))
}

/// 실행 중 `HEAD`가 바뀌었으면 결과를 쓰지 않고 종료 코드 4로 다시 실행을 요구한다.
fn same_head(git: &dyn Git, task: &Task) -> Result<(), CliError> {
    match git.rev_parse("HEAD").yes() {
        Some(now) if now.as_str() == task.head => Ok(()),
        _ => Err(CliError::External(
            "실행 중 HEAD가 바뀌어 결과를 쓰지 않았습니다. 다시 실행합니다.".into(),
        )),
    }
}

// ── find ────────────────────────────────────────────────────────

struct FindArgs {
    scope: Scope,
    limit: u32,
    force: bool,
}

/// `find` 한 번. 결과 파일의 경로, 결과, 있던 결과를 다시 냈는가를 돌려준다.
fn execute(
    repo: &Repo,
    git: &dyn Git,
    key: &TaskKey,
    role: &RoleId,
    args: &FindArgs,
) -> Result<(PathBuf, FindResult, bool), CliError> {
    let task = load_task(repo, git, key, role)?;
    let options = FindOptions {
        scope: args.scope,
        limit: args.limit,
        parser: explore::PARSER.to_string(),
    };
    let input = explore::input_sha256(
        key,
        role,
        task.round,
        &task.head,
        &task.instruction_sha256,
        &options,
    );
    let file_name = match args.scope {
        Scope::Code => format!("{key}-find.json"),
        Scope::Documents => format!("{key}-documents-find.json"),
    };
    let header = task.header(&options, &input);
    let reused = prior(repo, &file_name, &header, args.force, &task)?
        .and_then(|bytes| serde_json::from_slice::<FindResult>(&bytes).ok());
    if let Some(result) = reused {
        return Ok((repo.explore_dir().join(&file_name), result, true));
    }

    let (tree, lint, attributes) = tree_of(git, &task.head)?;
    let entries = index(
        repo,
        git,
        args.scope,
        &tree,
        lint.as_deref(),
        attributes.as_deref(),
    );
    let map: Vec<IndexEntry> = entries.iter().filter(|e| e.searchable).cloned().collect();
    let unreadable_files: Vec<String> = entries
        .iter()
        .filter(|e| e.read_error.is_some())
        .map(|e| e.path.clone())
        .collect();
    let (text, input_partial) = explore::task_text(key, &task.inbox);
    let authored = explore::authored(&task.inbox, assets::HANDOVER_TEMPLATE);
    let literals = explore::literals(&authored);
    // 리터럴이 든 파일. 코드 범위는 순위에 리터럴마다의 짝이 필요하고 문서 범위는 파일 목록이면 된다
    let pairs = (args.scope == Scope::Code)
        .then(|| git.grep_pairs(&task.head, &literals).yes())
        .flatten();
    let grepped: Option<BTreeSet<String>> = match args.scope {
        Scope::Code => pairs
            .as_ref()
            .map(|pairs| pairs.iter().map(|(path, _)| path.clone()).collect()),
        Scope::Documents => git
            .grep_files(&task.head, &literals)
            .yes()
            .map(|files| files.into_iter().collect()),
    };
    let on_map: BTreeSet<&str> = map.iter().map(|e| e.path.as_str()).collect();
    let seed_paths: BTreeSet<&str> = literals
        .iter()
        .map(String::as_str)
        .chain(explore::REQUIRED_DOCS)
        .chain(grepped.iter().flatten().map(String::as_str))
        .filter(|path| on_map.contains(path))
        .collect();
    let limit = args.limit as usize;
    // 비밀값 무늬로 지도에서 빠진 파일도 경로로는 맞춘다(요약은 빈 글이다)
    let mentioned = explore::mentioned(&authored, &entries);
    let ranked = match args.scope {
        Scope::Code => {
            let commits = git.log_files(&task.head, 600).yes().unwrap_or_default();
            let seeds: Vec<String> = mentioned.iter().take(limit).cloned().collect();
            explore::ranked_candidates(
                &format!("{authored} {key}"),
                &entries,
                &seeds,
                &commits,
                &pairs.unwrap_or_default(),
                limit,
            )
        }
        Scope::Documents => explore::local_candidates(&text, &map, limit),
    };
    let by_path = |path: &str| entries.iter().find(|e| e.path == path);
    let mut candidates: Vec<FindCandidate> = mentioned
        .iter()
        .filter_map(|path| by_path(path))
        .map(|entry| FindCandidate {
            path: entry.path.clone(),
            summary: entry.summary.clone(),
            basis: "seed".into(),
            rank: 0,
        })
        .collect();
    for candidate in ranked {
        if !candidates.iter().any(|c| c.path == candidate.path) {
            candidates.push(candidate);
        }
    }
    let remaining_candidates: Vec<String> = candidates
        .split_off(candidates.len().min(limit))
        .into_iter()
        .map(|c| c.path)
        .collect();
    for (rank, candidate) in candidates.iter_mut().enumerate() {
        candidate.rank = rank as u32;
    }
    let result = FindResult {
        v: EXPLORE_V,
        key: key.clone(),
        role: role.clone(),
        round: task.round,
        head: task.head.clone(),
        instruction_sha256: task.instruction_sha256.clone(),
        options,
        input_sha256: input,
        created_at: fullops_store::now(),
        files: map.len() as u32,
        map_sha256: explore::map_sha256(&map),
        candidates,
        seed_paths: seed_paths.into_iter().map(str::to_string).collect(),
        remaining_candidates,
        partial: !unreadable_files.is_empty() || grepped.is_none(),
        unreadable_files,
        input_partial,
    };
    same_head(git, &task)?;
    let path = fullops_store::write_explore_result(repo, &file_name, &result, true)?;
    Ok((path, result, false))
}

/// `find` 11번의 출력.
fn report(result: &FindResult, path: &str) -> String {
    let mut lines: Vec<String> = result
        .candidates
        .iter()
        .map(|c| {
            let line = format!("{} {}  {}", c.basis, c.path, c.summary);
            line.trim_end().to_string()
        })
        .collect();
    if result.partial {
        lines.push(
            "읽지 못한 파일이나 검색이 있다(partial). 지시서 전체와 일반 검색으로 보완한다".into(),
        );
    }
    let mut paths: Vec<&str> = Vec::new();
    for path in result
        .candidates
        .iter()
        .map(|c| &c.path)
        .chain(&result.seed_paths)
    {
        if !paths.contains(&path.as_str()) {
            paths.push(path);
        }
    }
    lines.push(format!("paths: {}", paths.join(" ")));
    lines.push(path.to_string());
    lines.join("\n")
}

pub fn run(ctx: &Ctx, mut args: lexopt::Parser) -> Result<u8, CliError> {
    use lexopt::prelude::*;
    let (mut key, mut role) = (None, None);
    let mut find = FindArgs {
        scope: Scope::Code,
        limit: 12,
        force: false,
    };
    let number = |value: std::ffi::OsString, name: &str, max: u32| {
        let n: Option<u32> = value.to_str().and_then(|v| v.parse().ok());
        n.filter(|n| (1..=max).contains(n))
            .ok_or_else(|| CliError::Usage(format!("{name}은 1~{max}의 수입니다.")))
    };
    while let Some(arg) = args.next()? {
        match arg {
            Value(value) if key.is_none() => key = Some(value.string()?),
            Long("role") => role = Some(args.value()?.string()?),
            Long("scope") => {
                find.scope = Scope::parse(&args.value()?.string()?)
                    .ok_or_else(|| CliError::Usage("--scope는 code 또는 documents입니다.".into()))?
            }
            Long("limit") => find.limit = number(args.value()?, "--limit", 255)?,
            Long("force") => find.force = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let (key, role) = ids(key, role)?;
    let repo = ctx.repo()?;
    let git = GitCli::cli(repo.root.clone());
    let (path, result, reused) = execute(repo, &git, &key, &role, &find)?;
    let path = shown(repo, &path);
    ctx.print(
        &report(&result, &path),
        json!({ "path": path, "reused": reused, "result": result }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fullops_testkit::{Sandbox, Setup};

    /// 필수 문서 여섯이 있는 시험 레포. 인박스 본문은 `body`다(커밋하지 않는다).
    fn sandbox(body: &str) -> (Sandbox, Repo, TaskKey, RoleId) {
        let sb = Sandbox::with(&Setup::default());
        let lead = sb.path("lead");
        for doc in explore::REQUIRED_DOCS {
            sb.write(&lead.join(doc), &format!("# {doc}\n\n공통 기준 문서.\n"));
        }
        sb.write(
            &lead.join("src/pay/retry.rs"),
            "pub fn retry(order: u32) -> u32 {\n    order\n}\n",
        );
        sb.write(&lead.join("docs/pay.md"), "# 결제 설계\n\n재시도 정책.\n");
        sb.git_ok(&lead, &["add", "-A"]);
        sb.git_ok(&lead, &["commit", "-q", "-m", "시험 파일"]);
        let front = "---\nid: handover-dev\ntitle: PAY-12 — 결제 재시도\nstatus: draft\nkey: PAY-12\nrole: dev\ngoal: 결제 재시도\nround: 0\n---\n";
        sb.write(
            &lead.join(".fullops/inbox/to_dev.md"),
            &format!("{front}# PAY-12 — 결제 재시도\n\n{body}\n\n## 완료 보고\n\n"),
        );
        let repo = fullops_store::discover(&lead).unwrap().unwrap();
        let (key, role) = ids(Some("PAY-12".into()), Some("dev".into())).unwrap();
        (sb, repo, key, role)
    }

    const ARGS: FindArgs = FindArgs {
        scope: Scope::Code,
        limit: 12,
        force: false,
    };

    // P8: 비밀 경로, 심볼릭 링크, 바이너리, 비밀값 무늬가 든 파일은 지도에 없다. 비밀값 무늬 파일은 경로만 후보가 되고 글과 요약은 나오지 않는다
    #[test]
    fn secret_files_give_a_path_at_most() {
        let (sb, repo, key, role) = sandbox("`retry`의 중복 클릭을 막는다.");
        let lead = sb.path("lead");
        sb.write(&lead.join(".env"), "DB_URL=postgres://hunter2-in-dotenv\n");
        sb.write(&lead.join("config/prod.env"), "hunter2-in-prod-env\n");
        sb.write(
            &lead.join("deploy/secrets.yaml"),
            "value: hunter2-in-secrets\n",
        );
        sb.write(&lead.join("deploy/server.pem"), "hunter2-in-pem\n");
        sb.write(
            &lead.join("src/keys.rs"),
            "const API_KEY: &str = \"hunter2-in-code\";\npub fn keys() {}\n",
        );
        std::fs::write(
            lead.join("src/blob.rs"),
            b"fn blob() {}\n\0hunter2-in-binary\n",
        )
        .unwrap();
        sb.git_ok(
            &lead,
            &["add", "-A", "--", ".env", "config", "deploy", "src"],
        );
        // 심볼릭 링크는 파일 시스템 없이 tree에만 넣는다(Windows에서도 같다)
        let target = sb.git_ok(&lead, &["hash-object", "-w", "src/keys.rs"]);
        let entry = format!("120000,{target},src/link.rs");
        sb.git_ok(&lead, &["update-index", "--add", "--cacheinfo", &entry]);
        sb.git_ok(&lead, &["commit", "-q", "-m", "비밀 파일"]);

        let git = GitCli::cli(repo.root.clone());
        let (_, result, _) = execute(&repo, &git, &key, &role, &ARGS).unwrap();
        assert_eq!(result.files, 3, "지도: {:?}", result.candidates);
        assert_eq!(result.candidates[0].path, "src/pay/retry.rs");
        assert_eq!(result.seed_paths, ["src/pay/retry.rs"]);
        let keys = result.candidates.iter().find(|c| c.path == "src/keys.rs");
        assert!(keys.is_none_or(|c| c.summary.is_empty()));
        let saved = std::fs::read_to_string(repo.explore_dir().join("PAY-12-find.json")).unwrap();
        for word in [
            "hunter2",
            ".env",
            "secrets.yaml",
            "server.pem",
            "blob.rs",
            "link.rs",
        ] {
            assert!(!saved.contains(word), "{word}가 결과에 있다");
        }
    }

    // P13: 같은 입력이면 있던 결과를 낸다. 옵션이 달라지면 J-04이고 --force가 history에 남긴다
    #[test]
    fn same_input_reuses_and_changed_input_is_refused() {
        let (_sb, repo, key, role) = sandbox("`retry`를 고친다.");
        let git = GitCli::cli(repo.root.clone());
        let (path, first, reused) = execute(&repo, &git, &key, &role, &ARGS).unwrap();
        assert!(!reused);
        let (_, second, reused) = execute(&repo, &git, &key, &role, &ARGS).unwrap();
        assert!(reused && second == first);

        let fewer = FindArgs { limit: 1, ..ARGS };
        let Err(CliError::Refused(refused)) = execute(&repo, &git, &key, &role, &fewer) else {
            panic!("입력이 다른데 거절하지 않았다");
        };
        assert_eq!(refused[0].rule, "J-04");
        assert!(refused[0].reason.contains("options") && refused[0].escape.contains("--force"));
        let kept: FindResult = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept, first, "거절은 파일을 바꾸지 않는다");

        let forced = FindArgs {
            force: true,
            ..fewer
        };
        let (_, third, reused) = execute(&repo, &git, &key, &role, &forced).unwrap();
        assert!(!reused && third.candidates.len() == 1);
        let history = repo
            .explore_dir()
            .join("history")
            .join(format!("PAY-12-find.{}.json", first.created_at));
        assert!(history.is_file());
    }
}
