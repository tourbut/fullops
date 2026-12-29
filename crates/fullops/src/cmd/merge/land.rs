//! 검사한 커밋으로 기본 브랜치를 한 번에 옮긴다(설계 8.8절): 과제마다의 병합 기록 커밋을 `git fast-import` 한 번으로 만들어 기본 워크트리를 옮기고 push한다.
//! 어디서 끊겨도 이어진다: 옮기기 전이면 달라진 것이 없고, 옮긴 뒤면 기본 브랜치에 있는 과제라 다시 실행할 때 push부터 한다.
//! 커밋 후크나 서명을 쓰는 레포, 기본 워크트리의 `PLANS.md`를 고치던 때처럼 그대로 만들 수 없으면 `Unfit`이고, 과제마다 `git merge`와 `git commit`을 하는 길(`group.rs`)이 맡는다.

use super::group::Item;
use super::*;
use fullops_core::model::{Config, Known};
use fullops_ext::StatusEntry;

/// 있으면 커밋을 `git`으로만 만들어야 하는 후크.
const HOOKS: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "reference-transaction",
];
/// 만든 커밋을 가리키는 ref. 기본 브랜치를 옮기면 지운다. 그 앞에서 끊겨 남은 것은 다음 병합이 덮는다.
const REF: &str = "refs/fullops/landing";

/// 병합을 시작할 때 기본 워크트리의 사실. 서로 기대지 않는 git 호출이라 함께 부른다.
pub(super) struct Facts {
    pub merging: bool,
    pub head: Sha,
    pub upstream: Option<Sha>,
    pub status: Vec<StatusEntry>,
    /// 커밋을 직접 만들어도 `git commit`과 같으면 (지은이, 커밋한 이).
    idents: Option<(String, String)>,
    /// 등록된 원격의 이름.
    remotes: Vec<String>,
    /// `tip`의 `PLANS.md`.
    plans: Option<String>,
    worktrees: Vec<Worktree>,
}

impl Facts {
    pub fn read(git: &GitCli, base: &GitCli, config: &Config, tip: &Sha) -> Result<Self, CliError> {
        std::thread::scope(|s| {
            let merging = s.spawn(|| base.rev_parse("MERGE_HEAD").yes().is_some());
            let head = s.spawn(|| known(base.rev_parse("HEAD"), "기본 브랜치 tip"));
            let upstream = s.spawn(|| ahead::upstream(git, config));
            let vars = s.spawn(|| vars(base));
            let plans = s.spawn(|| {
                let item = (tip.to_string(), layout::plans().to_string());
                let blob = git.show_blobs(&[item]).yes()?.pop()??;
                String::from_utf8(blob).ok()
            });
            let worktrees = s.spawn(|| known(git.worktrees(), "워크트리 목록"));
            let status = known(base.status(None), "기본 워크트리 상태")?;
            let gone = |_| CliError::Internal("git 호출이 끝나지 못했습니다".into());
            let vars = vars.join().map_err(gone)?;
            Ok(Self {
                merging: merging.join().map_err(gone)?,
                head: head.join().map_err(gone)??,
                upstream: upstream.join().map_err(gone)?,
                status,
                idents: idents(base, &vars),
                remotes: vars
                    .iter()
                    .filter_map(|(k, _)| k.strip_prefix("remote.")?.strip_suffix(".url"))
                    .map(str::to_string)
                    .collect(),
                plans: plans.join().map_err(gone)?,
                worktrees: worktrees.join().map_err(gone)??,
            })
        })
    }
}

/// git 설정과 신원(`git var -l`). 읽지 못하면 비어 있다.
fn vars(base: &GitCli) -> Vec<(String, String)> {
    let out = git_in(&base.repo_root, &["var", "-l"], Duration::from_secs(30));
    let text = if out.ok() {
        out.stdout_text()
    } else {
        String::new()
    };
    let pairs = text.lines().filter_map(|l| l.split_once('='));
    pairs.map(|(k, v)| (k.into(), v.into())).collect()
}

/// `git commit`이 후크를 부르거나 서명하는 레포면 `None`이다.
fn idents(base: &GitCli, vars: &[(String, String)]) -> Option<(String, String)> {
    // 뒤에 적힌 값이 이긴다
    let get = |name: &str| {
        let found = vars.iter().rev().find(|(k, _)| k == name);
        found.map(|(_, v)| v.clone())
    };
    let off = ["false", "no", "off", "0", ""];
    // 설정 파일에 적는 후크(`hook.<이름>.command`)도 후크다
    if vars.iter().any(|(k, _)| k.starts_with("hook."))
        || get("commit.gpgsign").is_some_and(|v| !off.contains(&v.to_lowercase().as_str()))
        || get("i18n.commitencoding").is_some_and(|v| !v.eq_ignore_ascii_case("utf-8"))
    {
        return None;
    }
    let folder = match get("core.hookspath") {
        Some(path) => base.repo_root.join(path),
        None => {
            let repo = fullops_store::discover(&base.repo_root).ok().flatten()?;
            repo.common_dir.join("hooks")
        }
    };
    let hooked =
        |name: &&str| folder.join(name).exists() || folder.join(format!("{name}.exe")).exists();
    // `~`로 시작하는 경로는 풀지 않는다: 모르면 `git`에 맡긴다
    if get("core.hookspath").is_some_and(|p| p.starts_with('~')) || HOOKS.iter().any(|h| hooked(h))
    {
        return None;
    }
    Some((get("GIT_AUTHOR_IDENT")?, get("GIT_COMMITTER_IDENT")?))
}

pub(super) enum Landed {
    Done(Done),
    /// 여기서는 만들 수 없다. 아무것도 바꾸지 않았다.
    Unfit,
    /// 기본 워크트리는 옮겼는데 push하지 못했다.
    Unpushed {
        moved: Move,
        why: String,
    },
}

/// push한 뒤 함께 끝낸 일.
#[derive(Default)]
pub(super) struct Done {
    /// 과제가 모두 통합 기준 ref에 들어간 것을 보았다.
    pub landed: bool,
    /// 역할 워크트리를 이 커밋으로 동기화한 결과(M-11).
    pub synced: Option<(SyncReport, Sha)>,
}

/// 기본 워크트리를 옮긴 일. 되돌릴 수 있게 앞의 커밋과 담은 리뷰 기록의 글을 갖고 있다.
pub(super) struct Move {
    before: Sha,
    last: Sha,
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Move {
    /// 기본 워크트리를 만든 커밋으로 옮긴다. `own`은 그 워크트리에, `moved`는 lead 체크아웃에 커밋하지 않은 채 있던 리뷰 기록이다.
    fn go(l: &Request, last: Sha, lead: &Path, records: &Records) -> Result<Self, CliError> {
        let root = &l.base.repo_root;
        let names = |list: &[(String, String)]| -> Vec<String> {
            list.iter().map(|(path, _)| path.clone()).collect()
        };
        let (own, moved) = (names(&records.own), names(&records.moved));
        let at = |root: &Path, names: &[String]| -> Vec<PathBuf> {
            names.iter().map(|n| root.join(n)).collect()
        };
        let paths = [at(root, &own), at(lead, &moved)].concat();
        let read = |path: PathBuf| Ok((path.clone(), std::fs::read(path)?));
        let files = paths.into_iter().map(read);
        let files: Vec<_> = files.collect::<std::io::Result<_>>()?;
        if !own.is_empty() {
            // 커밋과 같은 글을 인덱스에 올려 두면 fast-forward가 그 파일을 덮어쓰지 않고 지나간다
            let mut argv = vec!["add", "-A", "--"];
            argv.extend(own.iter().map(String::as_str));
            git_in(root, &argv, Duration::from_secs(60));
        }
        l.base
            .merge(root, last.as_str(), MergeMode::FfOnly)
            .map_err(|e| CliError::External(format!("기본 워크트리를 옮기지 못했습니다({e}).")))?;
        // 커밋에 담겼으니 lead 쪽 사본을 치운다. 미추적으로 남으면 M-11이 lead 체크아웃에 기본 브랜치를 반영하지 못한다
        if !moved.is_empty() {
            for path in &moved {
                let _ = std::fs::remove_file(lead.join(path));
            }
            let mut argv = vec!["checkout", "--quiet", "--"];
            argv.extend(moved.iter().map(String::as_str));
            let _ = git_in(lead, &argv, Duration::from_secs(30));
        }
        Ok(Self {
            before: l.facts.head.clone(),
            last,
            files,
        })
    }

    /// 옮기기 전으로 되돌린다. 기본 브랜치가 그사이 또 움직였으면 손대지 않는다.
    pub fn undo(self, base: &GitCli) -> Result<(), CliError> {
        if known(base.rev_parse("HEAD"), "기본 브랜치 tip")? != self.last {
            return Err(CliError::External(
                "push하지 못한 사이 기본 브랜치가 움직여 되돌리지 않았습니다. 다시 실행하면 push부터 이어서 합니다.".into(),
            ));
        }
        base.reset_keep(&base.repo_root, self.before.as_str())?;
        for (path, text) in self.files {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, text)?;
        }
        Ok(())
    }
}

/// 옮길 것 전부.
pub(super) struct Request<'a> {
    pub git: &'a GitCli,
    pub base: &'a GitCli,
    pub state: &'a State,
    pub facts: &'a Facts,
    /// 검사한 커밋. 지금 기본 브랜치의 자손이다.
    pub tip: &'a Sha,
    pub items: &'a [&'a Item],
    /// 병합 기록에 적을 검사의 글.
    pub lint: &'a str,
    /// push할 (원격, 브랜치).
    pub push: Option<(&'a str, &'a str)>,
}

/// 커밋 하나의 글과 담을 파일(경로, 새 blob의 글이나 이미 넣은 blob).
struct Step {
    message: String,
    plans: Option<String>,
    blobs: Vec<(String, String)>,
}

/// 병합 기록 커밋을 만들어 기본 워크트리를 옮기고 push한다.
pub(super) fn land(ctx: &Ctx, l: &Request) -> Result<Landed, CliError> {
    let (Some((author, committer)), Some(plans)) = (&l.facts.idents, &l.facts.plans) else {
        return Ok(Landed::Unfit);
    };
    let Some(own) = Records::find(ctx, l)? else {
        return Ok(Landed::Unfit);
    };
    let offset = super::super::task::offset_of(committer);
    let notes = PlanNotes::read(ctx, &l.base.repo_root, offset)?;
    let batches = review::batch::all(ctx.repo()?);
    let (mut text, mut steps) = (plans.clone(), Vec::new());
    for item in l.items {
        let (key, sha) = (&item.key, &item.sha);
        let next = notes.apply(ctx, l.state, &item.completion, key, sha, text.clone())?;
        let mut body = item.body.clone();
        body.push(l.lint.to_string());
        let mut folders = vec![layout::reviews_dir(key)];
        if let Some((folder, line)) =
            review::batch::landed_line(&batches, l.git, key, sha, l.tip.as_str())
        {
            body.push(line);
            folders.push(folder);
        }
        let step = Step {
            message: format!("fullops: 병합 기록 {key}\n\n{}\n", body.join("\n")),
            plans: (next != text).then(|| next.clone()),
            blobs: own.under(&folders),
        };
        text = next;
        if step.plans.is_some() || !step.blobs.is_empty() {
            steps.push(step);
        }
    }
    let size = text.lines().count();
    if size > fullops_core::plan::COMPACT_AT {
        ctx.note(&format!(
            "PLANS.md가 {size}줄이다. `fullops plan compact --dry-run`으로 옮길 끝난 기록을 본다."
        ));
    }
    let last = match steps.is_empty() {
        true => l.tip.clone(),
        false => match import(l.base, l.tip, &steps, author, committer) {
            Some(last) => last,
            None => return Ok(Landed::Unfit),
        },
    };
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let moved = Move::go(l, last, &repo.root, &own)?;
    // 이제 기본 브랜치가 커밋을 붙들고 있다
    let forget = || {
        let argv = ["update-ref", "-d", REF];
        git_in(&l.base.repo_root, &argv, Duration::from_secs(30))
    };
    let Some((remote, branch)) = l.push else {
        forget();
        // 원격이 없으면 방금 옮긴 로컬 브랜치가 기준이다
        let shas: Vec<&Sha> = l.items.iter().map(|i| &i.sha).collect();
        return Ok(Landed::Done(Done {
            landed: config.remote.is_none() && all_landed(l.git, config, &shas),
            synced: None,
        }));
    };
    // push를 기다리는 동안 역할 워크트리를 미리 본다. 반영은 push한 뒤에만 한다
    let last = &moved.last;
    let refspec = format!("{last}:refs/heads/{branch}");
    let (sent, targets) = std::thread::scope(|s| {
        s.spawn(forget);
        let trees = &l.facts.worktrees;
        let looked = s.spawn(|| sync::look_all(config, l.state, trees, last, None));
        let sent = match l.facts.remotes.iter().any(|r| r == remote) {
            true => l.git.send(remote, &refspec),
            false => l.git.push(remote, &refspec),
        };
        (sent, looked.join().ok())
    });
    if let Err(e) = sent {
        let why = e.to_string();
        return Ok(Landed::Unpushed { moved, why });
    }
    let main = super::super::dispatch::main_checkout(repo);
    let shas: Vec<&Sha> = l.items.iter().map(|i| &i.sha).collect();
    let (landed, report) = std::thread::scope(|s| {
        let landed = s.spawn(|| all_landed(l.git, config, &shas));
        let report = targets.map(|t| sync::apply_all(t, &main));
        (landed.join().unwrap_or(false), report)
    });
    Ok(Landed::Done(Done {
        landed,
        synced: report.map(|report| (report, last.clone())),
    }))
}

/// 아직 커밋하지 않은 리뷰 기록과 그 blob.
struct Records {
    own: Vec<(String, String)>,
    moved: Vec<(String, String)>,
}

impl Records {
    /// 담을 리뷰 기록을 찾는다. 기본 워크트리에 옮기는 데 걸리는 변경이 있으면 `None`이다.
    fn find(ctx: &Ctx, l: &Request) -> Result<Option<Self>, CliError> {
        let batches = review::batch::all(ctx.repo()?);
        let folders: Vec<String> = l
            .items
            .iter()
            .flat_map(|item| {
                let found = review::batch::standing(&batches, &item.key, &item.sha);
                let batch =
                    found.map(|(b, _)| layout::review_dir(&b.batch.key, b.batch.head.short(12)));
                batch.into_iter().chain([layout::reviews_dir(&item.key)])
            })
            .collect();
        let ours = |path: &str| {
            let inside = |f: &String| path.starts_with(&format!("{}/", f.trim_end_matches('/')));
            folders.iter().any(inside)
        };
        // 새 파일과 고친 파일만 담는다. 지움·이름 변경·충돌이 섞이면 `git commit`에 맡긴다
        let simple = |e: &StatusEntry| matches!((e.index, e.worktree), ('?', '?') | (' ', 'M'));
        let (mine, rest): (Vec<_>, Vec<_>) = l.facts.status.iter().partition(|e| ours(&e.path));
        if !mine.iter().all(|e| simple(e)) {
            return Ok(None);
        }
        // 남의 기록 파일은 그대로 둔다. 들어올 커밋이 같은 파일을 바꾸면 옮길 수 없다
        if !rest.is_empty() {
            let incoming = l.git.diff_names(l.facts.head.as_str(), l.tip.as_str());
            let Known::Yes(incoming) = incoming else {
                return Ok(None);
            };
            let clash = |e: &&StatusEntry| e.path == layout::plans() || incoming.contains(&e.path);
            if rest.iter().any(clash) {
                return Ok(None);
            }
        }
        let root = &l.base.repo_root;
        let own: Vec<String> = mine.iter().map(|e| e.path.clone()).collect();
        let lead = &ctx.repo()?.root;
        let mut moved = Vec::new();
        if !same_path(&path_text(lead), &path_text(root)) {
            let tasks = layout::tasks_dir();
            let status = GitCli::cli(lead.clone()).status(Some(tasks));
            for e in known(status, "lead 체크아웃 상태")? {
                if ours(&e.path) {
                    if !simple(&e) || own.contains(&e.path) {
                        return Ok(None);
                    }
                    moved.push(e.path);
                }
            }
        }
        let (Some(own), Some(moved)) = (hash(root, own), hash(lead, moved)) else {
            return Ok(None);
        };
        Ok(Some(Self { own, moved }))
    }

    fn under(&self, folders: &[String]) -> Vec<(String, String)> {
        let inside = |path: &str| {
            let of = |f: &String| path.starts_with(&format!("{}/", f.trim_end_matches('/')));
            folders.iter().any(of)
        };
        let all = self.own.iter().chain(&self.moved);
        all.filter(|(path, _)| inside(path)).cloned().collect()
    }
}

/// 파일들을 blob으로 넣는다. 줄바꿈 변환 같은 필터는 `git add`와 같게 걸린다.
fn hash(root: &Path, paths: Vec<String>) -> Option<Vec<(String, String)>> {
    if paths.is_empty() {
        return Some(Vec::new());
    }
    if paths.iter().any(|p| p.contains(['\n', '"', '\\'])) {
        return None;
    }
    let argv = ["git", "hash-object", "-w", "--stdin-paths"].map(String::from);
    let stdin = paths.join("\n") + "\n";
    let timeout = Duration::from_secs(60);
    let out = fullops_ext::run(&argv, root, timeout, &[], Some(stdin.as_bytes()));
    let text = out.ok().then(|| out.stdout_text())?;
    let blobs: Vec<String> = text.lines().map(str::to_string).collect();
    (blobs.len() == paths.len()).then(|| paths.into_iter().zip(blobs).collect())
}

/// `tip` 위에 커밋들을 차례로 만든다. 마지막 커밋을 돌려준다. 실패하면 `None`이고 기본 브랜치는 그대로다.
fn import(base: &GitCli, tip: &Sha, steps: &[Step], author: &str, committer: &str) -> Option<Sha> {
    let data = |text: &str| format!("data {}\n{text}\n", text.len());
    let mut stream = String::from("feature done\n");
    for (i, step) in steps.iter().enumerate() {
        stream.push_str(&format!(
            "commit {REF}\nmark :{}\nauthor {author}\ncommitter {committer}\n{}",
            i + 1,
            data(&step.message)
        ));
        if i == 0 {
            stream.push_str(&format!("from {tip}\n"));
        }
        if let Some(plans) = &step.plans {
            stream.push_str(&format!(
                "M 100644 inline {}\n{}",
                layout::plans(),
                data(plans)
            ));
        }
        for (path, blob) in &step.blobs {
            stream.push_str(&format!("M 100644 {blob} {path}\n"));
        }
        stream.push('\n');
    }
    stream.push_str(&format!("get-mark :{}\ndone\n", steps.len()));
    // 묶음 그대로 둔다: 객체마다 파일로 풀면 Windows에서 다섯 배쯤 걸린다. 쌓인 묶음은 `git gc`가 합친다
    let argv = [
        "git",
        "-c",
        "fastimport.unpackLimit=1",
        "fast-import",
        "--quiet",
        "--force",
        "--done",
        "--date-format=raw",
    ]
    .map(String::from);
    let timeout = Duration::from_secs(60);
    let out = fullops_ext::run(
        &argv,
        &base.repo_root,
        timeout,
        &[],
        Some(stream.as_bytes()),
    );
    let text = out.ok().then(|| out.stdout_text())?;
    Sha::new(text.trim()).ok()
}
