//! git 호출(설계 9.1절). 얇은 프로세스 호출이고 뼈대(묶음 A)의 완성본이다. 모든 묶음이 이 구현에 기댄다.
//! 읽기는 `Known`, 쓰기는 `Result`다. 쓰기는 CLI만 한다. hook은 fetch하지 않는다.

use crate::ExtError;
use crate::proc::{ProcResult, ProcStatus, run};
use fullops_core::model::{FileStat, Known, Sha, TreeEntry};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `git status --porcelain`의 한 항목.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// 인덱스 칸(X).
    pub index: char,
    /// 작업 트리 칸(Y).
    pub worktree: char,
    /// 레포 기준 상대 경로(`/` 구분).
    pub path: String,
}

/// `git worktree list --porcelain`의 한 항목.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// detached면 `None`. `refs/heads/`를 뗀 이름이다.
    pub branch: Option<String>,
    pub head: Sha,
}

/// `git diff --name-status`의 한 항목.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameStatus {
    /// `A`·`M`·`D`·`R`·`C`·`T` 등 첫 글자.
    pub status: char,
    pub path: String,
    /// 이름 변경·복사의 옛 경로.
    pub old_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMode {
    FfOnly,
    NoEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeOutcome {
    Done,
    Conflict,
}

/// 레포·설정·인자에서 온 값(rev, ref, 원격)이 `-`로 시작하면 git을 부르지 않는다. 읽기는 `Unknown("git_arg")`, 쓰기는 `Err`다.
pub trait Git {
    fn is_ancestor(&self, older: &str, newer: &str) -> Known<bool>;
    fn merge_base(&self, a: &str, b: &str) -> Known<Sha>;
    /// `commit`과 같은 패치가 `upstream`에 있는가(`cherry upstream commit commit^`, rebase·cherry-pick된 커밋을 찾는다).
    fn has_patch(&self, upstream: &str, commit: &str) -> Known<bool>;
    /// `rev-parse --verify`. 커밋으로 풀려면 `<rev>^{commit}`을 준다.
    fn rev_parse(&self, rev: &str) -> Known<Sha>;
    /// `diff --name-only`. 이름 변경은 삭제와 추가로 낸다.
    fn diff_names(&self, from: &str, to: &str) -> Known<Vec<String>>;
    /// `diff --numstat`. 이름 변경은 삭제와 추가로 낸다.
    fn numstat(&self, from: &str, to: &str) -> Known<Vec<FileStat>>;
    /// `status --porcelain --untracked-files=all`.
    fn status(&self, pathspec: Option<&str>) -> Known<Vec<StatusEntry>>;
    /// `(rev, path)` 묶음 조회(`cat-file --batch` 하나). 없는 blob은 `None`.
    fn show_blobs(&self, items: &[(String, String)]) -> Known<Vec<Option<Vec<u8>>>>;
    fn worktrees(&self) -> Known<Vec<Worktree>>;
    /// `ls-tree -r -z` 한 번.
    fn ls_tree(&self, rev: &str) -> Known<Vec<TreeEntry>>;
    /// 크기를 먼저 묻고(`cat-file --batch-check`) `cat-file --batch`로 읽는다. `(크기, 앞 max 바이트)`. blob이 아니거나 없으면 `None`.
    fn blob_prefixes(&self, oids: &[String], max: usize) -> Known<Vec<Option<(u64, Vec<u8>)>>>;
    /// 바뀐 경로만 골라 `git commit --only`. 바뀐 것이 없으면 `None`.
    fn commit_only(&self, paths: &[String], message: &str) -> Result<Option<Sha>, ExtError>;
    /// 폴더 이름 변경 감지 없이 병합한다(`merge.directoryRenames=false`). fullops의 병합은 모두 이것을 쓴다.
    fn merge(&self, cwd: &Path, rev: &str, mode: MergeMode) -> Result<MergeOutcome, ExtError>;
    /// force를 쓰지 않는다(`+`로 시작하는 refspec은 거절한다). `remote`는 이 레포에 등록된 원격 이름이어야 한다.
    /// `refspec`이 `:` 없는 브랜치 이름이면 `refs/heads/<이름>`끼리 올린다.
    fn push(&self, remote: &str, refspec: &str) -> Result<(), ExtError>;
    /// `remote`는 등록된 원격 이름, `branch`는 브랜치 이름이다(`refs/heads/<이름>`으로 받는다).
    fn fetch(&self, remote: &str, branch: &str) -> Result<(), ExtError>;
    /// `diff --name-status -z`.
    fn name_status(&self, from: &str, to: &str) -> Known<Vec<NameStatus>>;
    /// `diff -U0`의 글. lint가 추가된 줄을 뽑는다.
    fn diff_u0(&self, from: &str, to: &str) -> Known<String>;
    fn mv(&self, from: &str, to: &str) -> Result<(), ExtError>;
    fn merge_abort(&self, cwd: &Path) -> Result<(), ExtError>;
    /// `git reset --keep`. M-07만 쓴다.
    fn reset_keep(&self, cwd: &Path, rev: &str) -> Result<(), ExtError>;
    /// 이전 값이 `old`일 때만 바꾼다.
    fn update_ref(&self, name: &str, new: &Sha, old: &Sha) -> Result<(), ExtError>;
    fn worktree_add_detached(&self, path: &Path, rev: &str) -> Result<(), ExtError>;
    /// force를 쓰지 않는다.
    fn worktree_remove(&self, path: &Path) -> Result<(), ExtError>;
}

/// git 실행 파일을 부르는 구현. `timeout`은 호출당 제한 시간이다.
pub struct GitCli {
    pub repo_root: PathBuf,
    pub timeout: Duration,
}

/// `fetch`를 시작하고 이만큼 지나서 끝난 실패는 다시 하지 않는다.
const FETCH_QUICK: Duration = Duration::from_secs(10);
/// `fetch`가 실패로 끝났을 때 다시 하기 전에 쉬는 시간. 이 횟수만 다시 한다.
const FETCH_AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
/// `fetch`·`push`·`merge`의 제한 시간.
const SLOW: Duration = Duration::from_secs(120);
/// 빈 트리를 속성의 출처로 준다: 브랜치가 커밋한 `.gitattributes`(`-diff` 등)가 diff를 가리지 못한다.
const NO_ATTRS: &str = "--attr-source=4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// `blob_prefixes`가 `cat-file --batch` 한 번에 읽는 blob 크기의 합.
const BATCH_BYTES: u64 = 16 * 1024 * 1024;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// NUL로 끝나는 항목들.
fn records(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes.split(|b| *b == 0).filter(|r| !r.is_empty()).map(text)
}

/// 레포·설정·인자에서 온 값(원격, ref, SHA, 브랜치)이 git 옵션으로 읽히지 않는가. `-`로 시작하면 git은 옵션으로 본다.
/// `--`를 넣을 수 있는 명령에는 `--`도 넣는다. 이 검사는 넣을 수 없는 자리까지 막는 두 번째 겹이다.
fn plain(values: &[&str]) -> bool {
    !crate::proc::option_like(values)
}

/// 옵션으로 읽힐 값이라 git을 부르지 않았다.
fn refused(what: &str) -> ExtError {
    ExtError::Failed {
        code: 129,
        stderr: format!("git을 부르지 않았습니다: {what}"),
    }
}

fn fail(out: ProcResult) -> ExtError {
    match out.status {
        ProcStatus::NotFound | ProcStatus::NotProgram => ExtError::NotFound,
        ProcStatus::TimedOut => ExtError::TimedOut,
        ProcStatus::Exited(code) => ExtError::Failed {
            code,
            stderr: out.stderr_text(),
        },
    }
}

impl GitCli {
    /// hook용. 호출당 2초.
    pub fn hook(repo_root: PathBuf) -> Self {
        Self {
            repo_root,
            timeout: Duration::from_secs(2),
        }
    }

    /// CLI용. 호출당 30초(`fetch`·`push`·`merge`는 120초).
    pub fn cli(repo_root: PathBuf) -> Self {
        Self {
            repo_root,
            timeout: Duration::from_secs(30),
        }
    }

    fn call(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        stdin: Option<&[u8]>,
        offline_guard: bool,
    ) -> ProcResult {
        // 오프라인에서는 blob 앞부분을 읽는 git이 Git 프로토콜로 나가지 않게 한다(설계 9.3절)
        let offline = offline_guard && std::env::var("FULLOPS_OFFLINE").is_ok_and(|v| v == "1");
        let more: &[(&str, &str)] = match offline {
            true => &[("GIT_ALLOW_PROTOCOL", "")],
            false => &[],
        };
        self.call_with(cwd, args, timeout, stdin, more)
    }

    fn call_with(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        stdin: Option<&[u8]>,
        more: &[(&str, &str)],
    ) -> ProcResult {
        let argv: Vec<String> = ["git", "-c", "core.quotepath=false"]
            .iter()
            .chain(args)
            .map(|a| a.to_string())
            .collect();
        let mut env = vec![
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("LC_ALL", "C"),
        ];
        env.extend(more);
        run(&argv, cwd, timeout, &env, stdin)
    }

    fn read(&self, args: &[&str]) -> Known<Vec<u8>> {
        let out = self.call(&self.repo_root, args, self.timeout, None, false);
        if out.ok() {
            Known::Yes(out.stdout)
        } else {
            Known::Unknown("git")
        }
    }

    fn write(&self, cwd: &Path, args: &[&str], timeout: Duration) -> Result<ProcResult, ExtError> {
        let out = self.call(cwd, args, timeout, None, false);
        if out.ok() { Ok(out) } else { Err(fail(out)) }
    }

    /// `git diff`. 게이트(lint·리뷰 판정·변경 계산)가 읽으므로 레포·사용자 설정과 속성이 출력을 바꾸지 못하게 고정한다.
    /// `revs`는 레포·설정에서 온 값이라 옵션으로 읽히지 않는지 먼저 본다. 끝의 `--`는 없는 rev가 파일로 읽히는 것도 막는다.
    fn diff(&self, args: &[&str], revs: &[&str]) -> Known<Vec<u8>> {
        if !plain(revs) {
            return Known::Unknown("git_arg");
        }
        let fixed = [
            "-c",
            "core.attributesFile=",
            NO_ATTRS,
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-relative",
        ];
        let args: Vec<&str> = fixed
            .iter()
            .chain(args)
            .chain(revs)
            .chain(&["--"])
            .copied()
            .collect();
        self.read(&args)
    }

    fn slow(&self) -> Duration {
        self.timeout.max(SLOW)
    }

    /// 이 레포에 등록된 원격 이름인가. 등록되지 않은 값을 git은 URL이나 경로로 읽는다
    /// (커밋된 폴더를 원격으로 삼으면 그 안의 hook이 돈다).
    fn remote(&self, remote: &str) -> Result<(), ExtError> {
        let known = fullops_core::config::valid_remote(remote)
            && self
                .read(&["remote", "get-url", "--", remote])
                .yes()
                .is_some();
        match known {
            true => Ok(()),
            false => Err(refused(&format!(
                "`{remote}`은 이 레포에 등록된 원격 이름이 아닙니다."
            ))),
        }
    }

    /// `push`와 같다. 등록된 원격 이름인 것을 부른 쪽이 이미 확인했다.
    pub fn send(&self, remote: &str, refspec: &str) -> Result<(), ExtError> {
        // 브랜치 이름만 받으면 온전한 ref로 넘긴다. `+`로 시작하는 refspec은 강제 push다
        let refspec = match refspec.contains(':') {
            true => refspec.to_string(),
            false => format!("refs/heads/{refspec}:refs/heads/{refspec}"),
        };
        if !plain(&[remote, &refspec]) || refspec.starts_with('+') {
            return Err(refused(&refspec));
        }
        self.write(
            &self.repo_root,
            &["push", "--quiet", "--", remote, &refspec],
            self.slow(),
        )
        .map(drop)
    }

    /// `cat-file --batch`의 출력을 요청 수만큼 읽는다. `(종류, 크기, 내용)`이고 없는 객체는 `None`이다.
    fn batch(
        &self,
        names: &[String],
        offline_guard: bool,
    ) -> Known<Vec<Option<(String, Vec<u8>)>>> {
        if names.is_empty() {
            return Known::Yes(Vec::new());
        }
        if names.iter().any(|n| n.contains('\n')) {
            return Known::Unknown("git_name");
        }
        let stdin = names.join("\n") + "\n";
        let out = self.call(
            &self.repo_root,
            &["cat-file", "--batch"],
            self.timeout,
            Some(stdin.as_bytes()),
            offline_guard,
        );
        if !out.ok() {
            return Known::Unknown("git");
        }
        let mut rest = out.stdout.as_slice();
        let mut items = Vec::with_capacity(names.len());
        for _ in names {
            let Some(end) = rest.iter().position(|b| *b == b'\n') else {
                return Known::Unknown("git_format");
            };
            let header = text(&rest[..end]);
            rest = &rest[end + 1..];
            let mut fields = header.rsplitn(3, ' ');
            let (last, kind) = (fields.next(), fields.next());
            let size = match (last, kind) {
                (Some("missing"), _) | (Some("ambiguous"), _) => {
                    items.push(None);
                    continue;
                }
                (Some(size), Some(_)) => size.parse::<usize>().ok(),
                _ => None,
            };
            let Some(size) = size.filter(|size| rest.len() > *size) else {
                return Known::Unknown("git_format");
            };
            items.push(Some((
                kind.unwrap_or_default().to_string(),
                rest[..size].to_vec(),
            )));
            rest = &rest[size + 1..];
        }
        Known::Yes(items)
    }

    /// `cat-file --batch-check`로 크기만 읽는다. blob이 아니거나 없으면 `None`이다.
    fn blob_sizes(&self, oids: &[String]) -> Known<Vec<Option<u64>>> {
        if oids.is_empty() {
            return Known::Yes(Vec::new());
        }
        if oids.iter().any(|n| n.contains('\n')) {
            return Known::Unknown("git_name");
        }
        let stdin = oids.join("\n") + "\n";
        let out = self.call(
            &self.repo_root,
            &["cat-file", "--batch-check"],
            self.timeout,
            Some(stdin.as_bytes()),
            true,
        );
        if !out.ok() {
            return Known::Unknown("git");
        }
        let sizes: Vec<Option<u64>> = text(&out.stdout)
            .lines()
            .map(|line| {
                let mut fields = line.rsplitn(3, ' ');
                let (size, kind) = (fields.next(), fields.next());
                size.filter(|_| kind == Some("blob"))
                    .and_then(|size| size.parse().ok())
            })
            .collect();
        match sizes.len() == oids.len() {
            true => Known::Yes(sizes),
            false => Known::Unknown("git_format"),
        }
    }
}

/// 견줄 바뀐 경로 수와 글자 수의 한도(Windows의 명령줄 길이 32K).
const SQUASH_PATHS: usize = 300;
const SQUASH_CHARS: usize = 20_000;

/// 패치에서 자리만 나타내는 것을 뗀다: `@@` 줄의 줄 번호와, 바이너리가 아닌 파일의 `index` 줄(앞뒤 파일 전체의 해시).
/// 바뀐 줄과 앞뒤 세 줄, 파일 이름, 모드, 바이너리 내용은 그대로 남는다.
fn unplaced(mut patch: &[u8]) -> Vec<&[u8]> {
    // 커밋 사이의 빈 줄
    while let Some(rest) = patch.strip_prefix(b"\n") {
        patch = rest;
    }
    while let Some(rest) = patch.strip_suffix(b"\n") {
        patch = rest;
    }
    let lines: Vec<&[u8]> = patch.split(|b| *b == b'\n').collect();
    let binary = |i: usize| {
        lines
            .get(i + 1)
            .is_some_and(|l| l.starts_with(b"GIT binary"))
    };
    // 파일 머리글은 `diff --git`부터 첫 `@@`까지다. 바뀐 줄은 ` `·`+`·`-`로 시작해 머리글과 섞이지 않는다
    let placed = |(i, line): (usize, &&[u8])| !line.starts_with(b"index ") || binary(i);
    let lines = lines.iter().enumerate().filter(|l| placed(*l));
    lines
        .map(|(_, line)| {
            if line.starts_with(b"@@ ") {
                b"@@"
            } else {
                *line
            }
        })
        .collect()
}

/// `tip`이 갈라진 뒤 바꾼 내용이 `base`의 커밋 하나와 똑같은가(squash 병합). `until`까지 답하지 못하면 `Unknown`이다.
pub fn squashed(root: &Path, base: &str, tip: &Sha, until: Instant) -> Known<bool> {
    let git = || {
        let timeout = until.saturating_duration_since(Instant::now());
        (!timeout.is_zero()).then(|| GitCli {
            repo_root: root.to_path_buf(),
            timeout,
        })
    };
    macro_rules! ask {
        ($call:expr) => {
            match git().map($call) {
                Some(Known::Yes(value)) => value,
                _ => return Known::Unknown("git"),
            }
        };
    }
    const PATCH: [&str; 8] = [
        "--no-renames",
        "--full-index",
        "--binary",
        "--no-color",
        "--submodule=short",
        "-U3",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    let from = ask!(|g: GitCli| g.merge_base(tip.as_str(), base));
    let revs = [from.as_str(), tip.as_str()];
    let names = ask!(|g: GitCli| g.diff_names(revs[0], revs[1]));
    if names.is_empty() {
        return Known::Yes(false);
    }
    if names.len() > SQUASH_PATHS || names.iter().map(String::len).sum::<usize>() > SQUASH_CHARS {
        return Known::Unknown("git");
    }
    let mine = ask!(|g: GitCli| g.diff(&PATCH, &revs));
    let mine = unplaced(&mine);
    let range = format!("{from}..{base}");
    let mut args = vec![
        "--literal-pathspecs",
        "-c",
        "core.attributesFile=",
        NO_ATTRS,
        "log",
        "-p",
        "--first-parent",
        "--no-merges",
        "--format=%x00%H",
        "--no-show-signature",
        "--no-notes",
        "--full-diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
    ];
    args.extend(PATCH);
    args.extend([range.as_str(), "--"]);
    args.extend(names.iter().map(String::as_str));
    let log = ask!(|g: GitCli| g.read(&args));
    for entry in log.split(|b| *b == 0) {
        let at = entry.iter().position(|b| *b == b'\n');
        let (commit, patch) = entry.split_at(at.unwrap_or(entry.len()));
        if unplaced(patch) != mine {
            continue;
        }
        // 같은 줄이 여러 번 나오는 파일에서는 다른 자리를 고친 커밋도 같아 보인다: 그 커밋에 브랜치를 합쳐도 바뀌는 것이 없어야 한다
        let commit = text(commit);
        let tree = ask!(|g: GitCli| g.rev_parse(&format!("{commit}^{{tree}}")));
        let merged = ask!(|g: GitCli| g.read(&[
            "-c",
            "core.attributesFile=",
            NO_ATTRS,
            "-c",
            "merge.directoryRenames=false",
            "-c",
            "merge.renames=false",
            "merge-tree",
            "--write-tree",
            &commit,
            tip.as_str(),
        ]));
        if text(&merged).trim() == tree.as_str() {
            return Known::Yes(true);
        }
    }
    Known::Yes(false)
}

impl Git for GitCli {
    fn is_ancestor(&self, older: &str, newer: &str) -> Known<bool> {
        if !plain(&[older, newer]) {
            return Known::Unknown("git_arg");
        }
        let args = ["merge-base", "--is-ancestor", "--", older, newer];
        match self
            .call(&self.repo_root, &args, self.timeout, None, false)
            .status
        {
            ProcStatus::Exited(0) => Known::Yes(true),
            ProcStatus::Exited(1) => Known::Yes(false),
            _ => Known::Unknown("git"),
        }
    }

    fn has_patch(&self, upstream: &str, commit: &str) -> Known<bool> {
        if !plain(&[upstream, commit]) {
            return Known::Unknown("git_arg");
        }
        let parent = format!("{commit}^");
        match self.read(&["cherry", upstream, commit, &parent]) {
            Known::Yes(out) => Known::Yes(text(&out).lines().any(|l| l.starts_with("- "))),
            Known::Unknown(why) => Known::Unknown(why),
        }
    }

    fn merge_base(&self, a: &str, b: &str) -> Known<Sha> {
        if !plain(&[a, b]) {
            return Known::Unknown("git_arg");
        }
        match self.read(&["merge-base", "--", a, b]) {
            Known::Yes(out) => {
                Sha::new(text(&out).trim()).map_or(Known::Unknown("git_format"), Known::Yes)
            }
            Known::Unknown(why) => Known::Unknown(why),
        }
    }

    fn rev_parse(&self, rev: &str) -> Known<Sha> {
        if !plain(&[rev]) {
            return Known::Unknown("git_arg");
        }
        match self.read(&["rev-parse", "--verify", "--quiet", "--end-of-options", rev]) {
            Known::Yes(out) => {
                Sha::new(text(&out).trim()).map_or(Known::Unknown("git_format"), Known::Yes)
            }
            Known::Unknown(why) => Known::Unknown(why),
        }
    }

    fn diff_names(&self, from: &str, to: &str) -> Known<Vec<String>> {
        self.diff(&["--name-only", "--no-renames", "-z"], &[from, to])
            .map(|out| records(&out).collect())
    }

    fn numstat(&self, from: &str, to: &str) -> Known<Vec<FileStat>> {
        self.diff(&["--numstat", "--no-renames", "-z"], &[from, to])
            .map(|out| {
                records(&out)
                    .filter_map(|record| {
                        let mut parts = record.splitn(3, '\t');
                        // 바이너리 파일은 줄 수가 `-`다
                        let mut count = || parts.next().map(|n| n.parse::<u32>().ok());
                        let (added, deleted) = (count()?, count()?);
                        Some(FileStat {
                            binary: added.is_none(),
                            added: added.unwrap_or(0),
                            deleted: deleted.unwrap_or(0),
                            path: parts.next()?.to_string(),
                        })
                    })
                    .collect()
            })
    }

    fn status(&self, pathspec: Option<&str>) -> Known<Vec<StatusEntry>> {
        // 읽기만 한다: 색인을 고쳐 쓰느라 같은 체크아웃의 커밋과 잠금을 다투지 않는다
        let mut args = vec![
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
        ];
        if let Some(pathspec) = pathspec {
            args.extend(["--", pathspec]);
        }
        self.read(&args).map(|out| {
            let mut entries = Vec::new();
            let mut items = records(&out);
            while let Some(item) = items.next() {
                let mut chars = item.chars();
                let (Some(index), Some(worktree)) = (chars.next(), chars.next()) else {
                    continue;
                };
                // 이름 변경·복사는 옛 경로가 다음 항목으로 온다
                if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
                    items.next();
                }
                entries.push(StatusEntry {
                    index,
                    worktree,
                    path: item.get(3..).unwrap_or_default().to_string(),
                });
            }
            entries
        })
    }

    fn show_blobs(&self, items: &[(String, String)]) -> Known<Vec<Option<Vec<u8>>>> {
        let names: Vec<String> = items
            .iter()
            .map(|(rev, path)| format!("{rev}:{path}"))
            .collect();
        self.batch(&names, false).map(|found| {
            found
                .into_iter()
                .map(|item| {
                    item.filter(|(kind, _)| kind == "blob")
                        .map(|(_, bytes)| bytes)
                })
                .collect()
        })
    }

    fn worktrees(&self) -> Known<Vec<Worktree>> {
        self.read(&["worktree", "list", "--porcelain", "-z"])
            .map(|out| {
                let mut list = Vec::new();
                let (mut path, mut head, mut branch) = (None, None, None);
                // 항목은 NUL, 워크트리는 빈 항목으로 끝난다
                for field in out.split(|b| *b == 0).map(text).chain([String::new()]) {
                    if let Some(value) = field.strip_prefix("worktree ") {
                        path = Some(PathBuf::from(value));
                    } else if let Some(value) = field.strip_prefix("HEAD ") {
                        head = Sha::new(value).ok();
                    } else if let Some(value) = field.strip_prefix("branch ") {
                        branch = Some(
                            value
                                .strip_prefix("refs/heads/")
                                .unwrap_or(value)
                                .to_string(),
                        );
                    } else if field.is_empty() {
                        // bare 저장소 항목은 HEAD가 없어 건너뛴다
                        if let (Some(path), Some(head)) = (path.take(), head.take()) {
                            list.push(Worktree {
                                path,
                                branch: branch.take(),
                                head,
                            });
                        }
                        branch = None;
                    }
                }
                list
            })
    }

    fn ls_tree(&self, rev: &str) -> Known<Vec<TreeEntry>> {
        if !plain(&[rev]) {
            return Known::Unknown("git_arg");
        }
        let out = self.call(
            &self.repo_root,
            &["ls-tree", "-r", "-z", "--", rev],
            self.timeout,
            None,
            true,
        );
        if !out.ok() {
            return Known::Unknown("git");
        }
        Known::Yes(
            records(&out.stdout)
                .filter_map(|record| {
                    let (meta, path) = record.split_once('\t')?;
                    let mut meta = meta.split(' ');
                    Some(TreeEntry {
                        mode: meta.next()?.to_string(),
                        kind: meta.next()?.to_string(),
                        oid: meta.next()?.to_string(),
                        path: path.to_string(),
                    })
                })
                .collect(),
        )
    }

    fn blob_prefixes(&self, oids: &[String], max: usize) -> Known<Vec<Option<(u64, Vec<u8>)>>> {
        // 크기를 먼저 묻고 합이 BATCH_BYTES를 넘지 않는 묶음으로 나눠 읽는다. 한 번에 읽으면 대상 blob 전체가 메모리에 오른다
        // shortcut: 혼자 BATCH_BYTES를 넘는 blob은 여전히 통째로 읽는다, 그런 파일이 흔해지면 출력을 흘려 읽는 실행기로 바꾼다
        let sizes = match self.blob_sizes(oids) {
            Known::Yes(sizes) => sizes,
            Known::Unknown(why) => return Known::Unknown(why),
        };
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut total = 0;
        for (at, size) in sizes.iter().enumerate() {
            let Some(size) = size else { continue };
            if groups.is_empty() || total + size > BATCH_BYTES {
                groups.push(Vec::new());
                total = 0;
            }
            total += size;
            if let Some(group) = groups.last_mut() {
                group.push(at);
            }
        }
        let mut out: Vec<Option<(u64, Vec<u8>)>> = vec![None; oids.len()];
        for group in groups {
            let names: Vec<String> = group
                .iter()
                .filter_map(|at| oids.get(*at).cloned())
                .collect();
            let found = match self.batch(&names, true) {
                Known::Yes(found) => found,
                Known::Unknown(why) => return Known::Unknown(why),
            };
            for (at, item) in group.into_iter().zip(found) {
                if let (Some(slot), Some((_, mut bytes))) = (out.get_mut(at), item) {
                    let size = bytes.len() as u64;
                    bytes.truncate(max);
                    // 잘라 낸 뒤쪽의 자리도 돌려준다
                    bytes.shrink_to_fit();
                    *slot = Some((size, bytes));
                }
            }
        }
        Known::Yes(out)
    }

    fn commit_only(&self, paths: &[String], message: &str) -> Result<Option<Sha>, ExtError> {
        // 새 파일은 `commit --only`가 받지 않으므로 바뀐 경로만 골라 먼저 인덱스에 넣는다
        if paths.is_empty() {
            return Ok(None);
        }
        let mut args = vec![
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        let out = self.write(&self.repo_root, &args, self.timeout)?;
        let entries: Vec<String> = records(&out.stdout).collect();
        let path = |entry: &'_ String| entry.get(3..).map(str::to_string);
        let changed: Vec<String> = entries.iter().filter_map(path).collect();
        if changed.is_empty() {
            return Ok(None);
        }
        // 이미 인덱스에 넣은 삭제(git mv의 옛 경로)는 add가 받지 않으므로 작업 트리 칸이 빈 항목은 뺀다
        let unstaged: Vec<String> = entries
            .iter()
            .filter(|entry| entry.get(1..2) != Some(" "))
            .filter_map(path)
            .collect();
        let run = |head: &[&str], paths: &[String]| {
            let args: Vec<&str> = head
                .iter()
                .copied()
                .chain(paths.iter().map(String::as_str))
                .collect();
            self.write(&self.repo_root, &args, self.timeout)
        };
        let staged = run(&["ls-files", "--stage", "-z", "--"], &changed)?.stdout;
        let committed = match unstaged.is_empty() {
            true => Ok(()),
            false => run(&["add", "-A", "--"], &unstaged).map(drop),
        }
        .and_then(|()| {
            let head = ["commit", "--quiet", "--only", "-m", message, "--"];
            run(&head, &changed).map(drop)
        });
        if let Err(e) = committed {
            // 이 경로들의 인덱스를 부르기 전으로 돌린다: 비운 뒤 그때의 항목을 다시 넣는다
            let mut before = Vec::new();
            for path in &changed {
                before.extend(format!("0 {}\t{path}\0", "0".repeat(40)).into_bytes());
            }
            before.extend(staged);
            let args = ["update-index", "-z", "--index-info"];
            self.call(&self.repo_root, &args, self.timeout, Some(&before), false);
            return Err(e);
        }
        match self.rev_parse("HEAD") {
            Known::Yes(sha) => Ok(Some(sha)),
            Known::Unknown(why) => Err(ExtError::Parse(why.to_string())),
        }
    }

    fn merge(&self, cwd: &Path, rev: &str, mode: MergeMode) -> Result<MergeOutcome, ExtError> {
        let flag = match mode {
            MergeMode::FfOnly => "--ff-only",
            MergeMode::NoEdit => "--no-edit",
        };
        if !plain(&[rev]) {
            return Err(refused(rev));
        }
        // 폴더 이름 변경 감지를 끈다: `done`이 인박스를 `tasks/<KEY>/`로 옮긴 것을 git이 `inbox/` 폴더의 이름 변경으로 읽어
        // 반대쪽의 새 인박스까지 옮기려다 충돌한다. 파일 이름 변경 감지는 그대로 둔다(코드 병합이 쓴다)
        let out = self.call(
            cwd,
            &[
                "-c",
                "merge.directoryRenames=false",
                "merge",
                "--quiet",
                flag,
                "--",
                rev,
            ],
            self.slow(),
            None,
            false,
        );
        if out.ok() {
            return Ok(MergeOutcome::Done);
        }
        // 충돌이면 병합이 진행 중으로 남는다
        let merging = self.call(
            cwd,
            &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"],
            self.timeout,
            None,
            false,
        );
        if merging.ok() {
            Ok(MergeOutcome::Conflict)
        } else {
            Err(fail(out))
        }
    }

    fn push(&self, remote: &str, refspec: &str) -> Result<(), ExtError> {
        self.remote(remote)?;
        self.send(remote, refspec)
    }

    fn fetch(&self, remote: &str, branch: &str) -> Result<(), ExtError> {
        self.remote(remote)?;
        if !fullops_core::config::valid_branch(branch) {
            return Err(refused(branch));
        }
        let name = format!("refs/heads/{branch}");
        let args = ["fetch", "--quiet", "--", remote, &name];
        // 자격 증명 창이나 ssh의 암호·호스트 확인 질문을 기다리며 서지 않는다.
        // 사람이 정해 둔 ssh 명령과, 토큰을 넘기는 데도 쓰는 `GIT_ASKPASS`는 바꾸지 않는다
        let mut env = vec![("GCM_INTERACTIVE", "never"), ("SSH_ASKPASS", "")];
        let set = |name: &str| std::env::var_os(name).is_some();
        if !set("GIT_SSH_COMMAND")
            && !set("GIT_SSH")
            && matches!(
                self.read(&["config", "--get", "core.sshCommand"]),
                Known::Unknown(_)
            )
        {
            env.push(("GIT_SSH_COMMAND", "ssh -oBatchMode=yes"));
        }
        let mut waits = FETCH_AGAIN.iter();
        // 제한 시간은 되풀이 전체의 것이다
        let started = std::time::Instant::now();
        loop {
            let left = self.slow().saturating_sub(started.elapsed());
            let out = self.call_with(&self.repo_root, &args, left, None, &env);
            let quick = started.elapsed() < FETCH_QUICK;
            // 인증 서버의 잠깐 오류와 진짜 거절은 종료 코드가 같다(128)
            match (out.status, waits.next()) {
                (ProcStatus::Exited(0), _) => return Ok(()),
                (ProcStatus::Exited(_), Some(wait)) if quick => std::thread::sleep(*wait),
                _ => return Err(fail(out)),
            }
        }
    }

    fn name_status(&self, from: &str, to: &str) -> Known<Vec<NameStatus>> {
        self.diff(&["--name-status", "-z"], &[from, to]).map(|out| {
            let mut list = Vec::new();
            let mut items = records(&out);
            while let Some(code) = items.next() {
                let status = code.chars().next().unwrap_or('M');
                let renamed = matches!(status, 'R' | 'C');
                let old_path = if renamed { items.next() } else { None };
                let Some(path) = items.next() else { break };
                list.push(NameStatus {
                    status,
                    path,
                    old_path,
                });
            }
            list
        })
    }

    fn diff_u0(&self, from: &str, to: &str) -> Known<String> {
        // 머리줄의 접두어와 hunk 모양도 설정(`diff.noprefix` 등)을 따르지 않게 한다
        let args = [
            "-U0",
            "--no-color",
            "--inter-hunk-context=0",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        self.diff(&args, &[from, to]).map(|out| text(&out))
    }

    fn mv(&self, from: &str, to: &str) -> Result<(), ExtError> {
        // git mv는 대상 폴더를 만들어 주지 않는다
        if let Some(dir) = self.repo_root.join(to).parent() {
            std::fs::create_dir_all(dir).map_err(|e| ExtError::Failed {
                code: 1,
                stderr: e.to_string(),
            })?;
        }
        self.write(&self.repo_root, &["mv", "--", from, to], self.timeout)
            .map(drop)
    }

    fn merge_abort(&self, cwd: &Path) -> Result<(), ExtError> {
        self.write(cwd, &["merge", "--abort"], self.timeout)
            .map(drop)
    }

    fn reset_keep(&self, cwd: &Path, rev: &str) -> Result<(), ExtError> {
        if !plain(&[rev]) {
            return Err(refused(rev));
        }
        let args = ["reset", "--quiet", "--keep", rev, "--"];
        self.write(cwd, &args, self.timeout).map(drop)
    }

    fn update_ref(&self, name: &str, new: &Sha, old: &Sha) -> Result<(), ExtError> {
        if !plain(&[name]) {
            return Err(refused(name));
        }
        self.write(
            &self.repo_root,
            &["update-ref", "--", name, new.as_str(), old.as_str()],
            self.timeout,
        )
        .map(drop)
    }

    fn worktree_add_detached(&self, path: &Path, rev: &str) -> Result<(), ExtError> {
        if !plain(&[rev]) {
            return Err(refused(rev));
        }
        let path = path.to_string_lossy();
        self.write(
            &self.repo_root,
            &["worktree", "add", "--quiet", "--detach", "--", &path, rev],
            self.timeout,
        )
        .map(drop)
    }

    fn worktree_remove(&self, path: &Path) -> Result<(), ExtError> {
        let path = path.to_string_lossy();
        self.write(
            &self.repo_root,
            &["worktree", "remove", "--", &path],
            self.timeout,
        )
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fullops_testkit::Sandbox;

    // 묶음의 합이 BATCH_BYTES를 넘으면 나눠 읽고, 결과는 요청한 순서와 자리 그대로다
    #[test]
    fn blob_prefixes_reads_in_bounded_groups() {
        let sb = Sandbox::empty();
        let repo = sb.init_repo("repo");
        let mut oids = Vec::new();
        for (name, fill) in [("a.bin", b'a'), ("b.bin", b'b'), ("c.bin", b'c')] {
            std::fs::write(repo.join(name), vec![fill; 6 * 1024 * 1024]).unwrap();
            oids.push(sb.git_ok(&repo, &["hash-object", "-w", name]));
        }
        oids.insert(1, "0".repeat(40));
        let found = GitCli::cli(repo).blob_prefixes(&oids, 3).yes().unwrap();
        let size = 6 * 1024 * 1024;
        assert_eq!(
            found,
            [
                Some((size, b"aaa".to_vec())),
                None,
                Some((size, b"bbb".to_vec())),
                Some((size, b"ccc".to_vec()))
            ]
        );
    }
}
