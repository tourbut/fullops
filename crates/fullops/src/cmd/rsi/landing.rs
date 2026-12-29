//! 게이트 밖에서 병합된 RSI 과제의 병합 기록.

use super::*;

/// 완료 보고 없이 PR이나 git으로 병합된 과제의 병합을 레저에 적는다. 이미 원격 기본 브랜치의 첫 부모 줄기에 있는 커밋만 받는다.
/// 병합을 하거나 게이트를 대신하지 않는다: `UNGATED`로 표시하고, 범위 검사 위반이 있으면 `set adopted`가 전처럼 거절한다.
pub(super) fn land_sha_cmd(ctx: &Ctx, now: i64, id: String, sha: &str) -> Result<u8, CliError> {
    let (repo, config) = (ctx.repo()?, ctx.config()?);
    let lead = ctx.caller()?.actor.is_lead();
    if !lead && !stand_in(ctx, Some(&id), "rsi land --sha")? {
        return halt(
            ctx,
            (
                "not_lead",
                "병합 기록은 lead 자리에서 적습니다. 과제 선택 권한(`autonomy = agent`)이 켜져 있으면 worker도 레저의 RSI 과제에 적습니다.".into(),
                None,
            ),
        );
    }
    let _lock = lock(repo)?;
    let v = see(ctx, now)?;
    if let Some(stop) = tampered(&v.ledger) {
        return halt(ctx, stop);
    }
    let item = v
        .ledger
        .item(&id)
        .ok_or_else(|| CliError::Usage(format!("레저에 {id}가 없습니다.")))?;
    let refuse = |code: &'static str, why: String| halt(ctx, (code, why, None));
    let Some(started) = item.started_at.filter(|_| item.status == "started") else {
        return refuse(
            "status",
            format!(
                "{id}는 {}입니다. 시작한 과제의 병합만 적습니다.",
                item.status
            ),
        );
    };
    // 완료 보고가 있으면 게이트를 거치는 길이 있다
    if reported(&v.state, &id) {
        return refuse(
            "reported",
            format!("{id}에는 완료 보고가 있습니다. `fullops merge {id}`로 통합을 기록합니다."),
        );
    }
    let Some(remote) = &config.remote else {
        return refuse(
            "no_remote",
            "원격 기본 브랜치가 없어 병합을 확인하지 못합니다(`[git] remote`).".into(),
        );
    };
    let target = format!("refs/remotes/{remote}/{}", config.base);
    // 작업 트리의 설정으로 다른 원격이나 브랜치를 기본 브랜치라고 하지 못하게, 그 브랜치에 커밋된 설정과 맞춘다.
    // shortcut: 다른 브랜치에 바꾼 설정까지 커밋해 push한 것은 못 가른다, 그런 일이 보이면 원격의 HEAD 브랜치와도 맞춘다
    let same = GitCli::cli(repo.root.clone())
        .show_blobs(&[(
            target.clone(),
            fullops_core::layout::config_toml().to_string(),
        )])
        .yes()
        .and_then(|mut blobs| blobs.pop()?)
        .and_then(|text| fullops_store::parse_config(&String::from_utf8_lossy(&text)).ok())
        .is_some_and(|c| c.base == config.base && c.remote == config.remote);
    if !same {
        return refuse(
            "base_differs",
            format!(
                "작업 트리의 `[git]` base·remote가 {remote}/{}에 커밋된 설정과 다르거나 그 설정을 읽지 못했습니다.",
                config.base
            ),
        );
    }
    let absent = || {
        format!(
            "{sha}가 {remote}/{}의 첫 부모 줄기에 없습니다. `git fetch` 뒤 PR의 병합 커밋(squash 커밋이나 merge 커밋)을 줍니다.",
            config.base
        )
    };
    // 커밋 ID 꼴만 git에 넘긴다
    let hex = sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit());
    let full = hex
        .then(|| {
            GitCli::cli(repo.root.clone())
                .rev_parse(&format!("{sha}^{{commit}}"))
                .yes()
        })
        .flatten();
    let trunk = trunk(repo, &target);
    let (Some(full), Some(trunk)) = (full, trunk) else {
        return refuse("not_on_base", absent());
    };
    let Some(at) = trunk.iter().position(|c| c.sha == full.as_str()) else {
        return refuse("not_on_base", absent());
    };
    if item.landed.as_ref().is_some_and(|l| l.sha == full.as_str()) {
        return refuse("landed", format!("{id}의 병합은 이미 {sha}로 적었습니다."));
    }
    let landed_at = trunk[at].time;
    if landed_at < started {
        return refuse(
            "before_start",
            format!("{sha}는 {id}를 시작하기 전의 커밋입니다. 이 과제의 병합이 아닙니다."),
        );
    }
    if !names(&trunk[at].message, &id) {
        return refuse(
            "no_key",
            format!(
                "{sha}의 커밋 메시지에 과제 키 {id}가 없어 이 과제의 병합인지 확인하지 못합니다. PR 제목이나 병합 커밋 메시지에 과제 키를 넣어야 적을 수 있습니다."
            ),
        );
    }
    // 뒤에 올린 같은 과제의 커밋을 빼고 적지 못한다
    if let Some(newer) = trunk[..at].iter().find(|c| c.titled(&id)) {
        return refuse(
            "newer",
            format!(
                "{id}의 더 새 커밋이 있습니다: {}. 그 커밋으로 적으면 앞 커밋까지 함께 검사합니다.",
                &newer.sha[..12]
            ),
        );
    }
    let Some((first, base)) = task_base(&trunk[at..], &id, started) else {
        return refuse(
            "not_checked",
            format!("{sha}의 부모 커밋이 없어 범위를 검사하지 못했습니다."),
        );
    };
    // 과제를 시작한 뒤 들어왔지만 키가 없어 검사하지 않은 커밋
    let outside: Vec<&str> = trunk[..at]
        .iter()
        .chain(&trunk[at + first + 1..])
        .filter(|c| c.time >= started)
        .map(|c| &c.sha[..12])
        .collect();
    let checked = check_range(repo, &v.state, &v.plan_keys, item, base, full.as_str());
    let Some(c) = checked.map(|c| carry_waiver(repo, item, c)) else {
        return refuse(
            "not_checked",
            format!("{id}의 범위 검사를 하지 못했습니다(git diff 실패). 적지 않습니다."),
        );
    };
    let lint = lint_pass(repo, &v.state, full.as_str());
    let note = match &lint {
        Some(head) => with_lint(head),
        None => UNGATED.into(),
    };
    let mut metrics = json!({
        "sha": c.sha, "base": c.base, "at": landed_at, "violations": c.violations, "ungated": true, "outside": outside,
    });
    if let Some(head) = &lint {
        metrics["lint"] = json!(head);
    }
    append(
        repo,
        &Line {
            t: now,
            ev: "landed".into(),
            id: Some(id.clone()),
            note: Some(note.clone()),
            metrics: Some(metrics),
            autonomy: (!lead).then(|| "agent".into()),
            ..Line::default()
        },
    )?;
    if let (Ok(key), Ok(sha)) = (TaskKey::new(&*id), fullops_core::model::Sha::new(&*c.sha)) {
        super::super::hold::outside::record(ctx, &key, &sha, None)?;
    }
    let mut human = vec![format!(
        "{id}의 병합을 레저에 적었습니다: {}..{} ({note}: {} 게이트를 거쳤는지 하네스가 모릅니다). 범위 검사 위반 {}건.",
        &c.base[..c.base.len().min(12)],
        &c.sha[..12],
        if lint.is_some() {
            "리뷰"
        } else {
            "리뷰·lint"
        },
        c.violations.len()
    )];
    human.extend(c.violations.iter().map(|x| format!("- {x}")));
    if !outside.is_empty() {
        human.push(format!(
            "과제를 시작한 뒤 들어왔지만 제목에 {id}가 없어 검사하지 않은 커밋 {}건: {}. 이 과제의 커밋이 있으면 직접 확인합니다.",
            outside.len(),
            outside.join(", ")
        ));
    }
    if c.blocking() > 0 {
        human.push(format!(
            "위반이 있어 `adopted`로 닫지 못합니다. 사람이 승인한 결정이 있으면 `fullops rsi check {id} --decision <결정 ID>`로 면제를 적습니다."
        ));
    }
    ctx.print(
        &human.join("\n"),
        json!({ "id": id, "sha": c.sha, "ungated": true, "lint": lint, "outside": outside, "check": c }),
    );
    Ok(EXIT_OK)
}

/// 병합된 커밋의 lint 통과 기록(`state.json`의 `lint_passes`)이 검사한 커밋: 그 커밋 자신이거나, 그것이 들인 PR 머리.
/// PR 머리는 병합 결과와 내용(tree)이 같을 때만 인정한다. 병합하면서 달라진 내용은 검사한 적이 없다.
fn lint_pass(repo: &Repo, state: &State, sha: &str) -> Option<String> {
    let git = GitCli::cli(repo.root.clone());
    let passed = |sha: &str| state.lint_passes.iter().any(|p| p.head.as_str() == sha);
    if passed(sha) {
        return Some(sha.into());
    }
    let resolve = |rev: String| git.rev_parse(&rev).yes().map(|s| s.to_string());
    let head = resolve(format!("{sha}^2")).filter(|h| passed(h))?;
    let same = resolve(format!("{sha}^{{tree}}"))? == resolve(format!("{head}^{{tree}}"))?;
    same.then_some(head)
}

/// 기본 브랜치에 이미 들어간 과제: 키마다 제목에 그 키가 있는 가장 새 커밋(`<SHA 앞 12자> <제목>`). git 기록만 읽는다.
/// 가장 새 커밋이 배정·재오픈 준비나 되돌림이면 아직 들어가지 않은 것이다. `since`(유닉스 초)보다 앞선 커밋은 보지 않는다.
/// shortcut: 제목만 본다(PR 하나만 들어간 과제도 나온다), 그래서 알리기만 하고 상태는 사람이 확인해 고친다
pub(in crate::cmd) fn already_landed(
    repo: &Repo,
    config: &Config,
    keys: &[(String, i64)],
) -> BTreeMap<String, String> {
    if keys.is_empty() {
        return BTreeMap::new();
    }
    let commits = trunk(repo, &base_ref(repo, config)).unwrap_or_default();
    let find = |(id, since): &(String, i64)| {
        let commit = commits.iter().find(|c| c.time >= *since && c.titled(id))?;
        let title = commit.title(id);
        let open = ["fullops: 배정 준비", "fullops: 재오픈 준비", "Revert "];
        let landed = !open.iter().any(|p| title.starts_with(p));
        landed.then(|| (id.clone(), format!("{} {title}", &commit.sha[..12])))
    };
    keys.iter().filter_map(find).collect()
}

/// `rsi land --sha`로 적은 뒤 기본 브랜치가 달라져 그 기록으로 채택할 수 없는 이유. 적은 뒤에 올린 같은 과제의 커밋을 놓치지 않는다.
pub(super) fn outdated(v: &Seen, id: &str, l: &Landed) -> Option<String> {
    let again = format!("`fullops rsi land {id} --sha <병합 커밋>`으로 다시 적습니다.");
    let seen = v.config.remote.as_ref().and_then(|remote| {
        let trunk = trunk(&v.repo, &format!("refs/remotes/{remote}/{}", v.config.base))?;
        let at = trunk.iter().position(|c| c.sha == l.sha)?;
        Some(
            trunk[..at]
                .iter()
                .find(|c| c.titled(id))
                .map(|c| c.sha.clone()),
        )
    });
    match seen {
        None => Some(format!(
            "{id}의 병합으로 적은 {}를 원격 기본 브랜치에서 찾지 못했습니다. {again}",
            l.sha
        )),
        Some(Some(newer)) => Some(format!(
            "{id}의 병합을 적은 뒤에 올린 커밋이 있습니다: {newer}. {again}"
        )),
        Some(None) => None,
    }
}

/// 기본 브랜치 첫 부모 줄기의 커밋 하나.
pub(super) struct TrunkCommit {
    pub(super) sha: String,
    pub(super) time: i64,
    pub(super) message: String,
}

/// 글에 과제 키가 낱말로 있는가(`RSI-1`은 `RSI-11`과 다르다).
pub(in crate::cmd) fn names(text: &str, id: &str) -> bool {
    text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
        .any(|w| w == id)
}

impl TrunkCommit {
    /// 제목에 과제 키가 있는가. merge 커밋은 본문 첫 줄(GitHub의 PR 제목)도 제목으로 본다.
    /// 본문에서 언급만 한 커밋(릴리스 노트, 후속 과제)은 세지 않는다.
    pub(super) fn titled(&self, id: &str) -> bool {
        !self.title(id).is_empty()
    }

    /// 과제 키가 있는 그 제목 줄. 없으면 빈 글이다.
    fn title(&self, id: &str) -> &str {
        let mut lines = self.message.lines().filter(|l| !l.trim().is_empty());
        let subject = lines.next().unwrap_or_default();
        let body = lines.next().filter(|_| subject.starts_with("Merge "));
        let mut titles = [Some(subject), body].into_iter().flatten();
        titles.find(|l| names(l, id)).unwrap_or_default().trim()
    }
}

/// 첫 부모 줄기의 커밋(새것부터). 읽지 못하면 `None`.
pub(super) fn trunk(repo: &Repo, target: &str) -> Option<Vec<TrunkCommit>> {
    let argv = [
        "git",
        "log",
        "--no-show-signature",
        "--first-parent",
        "--format=%H %ct %B%x00",
        target,
    ]
    .map(str::to_string);
    let out = fullops_ext::run(&argv, &repo.root, Duration::from_secs(30), &[], None);
    let parse = |entry: &str| {
        let mut parts = entry.trim_start().splitn(3, ' ');
        Some(TrunkCommit {
            sha: parts.next().filter(|s| s.len() >= 12)?.into(),
            time: parts.next()?.parse().ok()?,
            message: parts.next().unwrap_or_default().into(),
        })
    };
    out.ok()
        .then(|| out.stdout_text().split('\0').filter_map(parse).collect())
}

/// 이 과제의 변경이 시작하는 기준과, 거기까지의 커밋 가운데 가장 앞의 자리: 병합 커밋의 첫 부모.
/// 커밋 여럿을 fast-forward로 올렸으면 과제를 시작한 뒤의, 제목에 과제 키가 있는 가장 앞 커밋까지 넓힌다.
/// 그 사이의 다른 커밋도 함께 검사한다(범위는 넓어지기만 한다).
/// shortcut: 키가 없는 앞 커밋은 못 보고 `outside`로 알리기만 한다, 그런 누락이 실제로 보이면 기준을 인자로 받는다
pub(super) fn task_base<'a>(
    commits: &'a [TrunkCommit],
    id: &str,
    started: i64,
) -> Option<(usize, &'a str)> {
    let first = commits
        .iter()
        .rposition(|c| c.time >= started && c.titled(id))
        .unwrap_or(0);
    commits.get(first + 1).map(|c| (first, c.sha.as_str()))
}
