//! 실제 파일과 프로세스에서 사실을 읽는 `Facts`(설계 10.2절). 모든 사실은 지연 계산이고 한 번 읽은 것은 다시 읽지 않는다.
//! git·Orca 호출은 이벤트별 상한(설계 7.1절)을 넘으면 `Unknown`을 돌려준다.

use super::changes::{self, GitGate};
use crate::assets;
use fullops_core::config::{PolicyError, mode_changed};
use fullops_core::derive::landing_of;
use fullops_core::facts::{ActorInput, CommitScope, Facts, resolve_actor};
use fullops_core::layout;
use fullops_core::model::{
    Actor, Caps, ChangeSet, Config, Derived, DispatchId, EventKind, HeadRef, HookInput, HostId,
    Inbox, Known, Landing, Plan, RoleId, Route, RunId, Session, SessionId, Sha, SkillText, State,
    TaskKey, Waiter, WorkOutcome, caps_of, path_text,
};
use fullops_core::rules::NO_SESSION;
use fullops_core::rules::approval::Policy;
use fullops_ext::{Git, GitCli, Orca, OrcaCli};
use fullops_store::Repo;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 대기 프로세스의 heartbeat를 살아 있다고 보는 시간(초).
const WAITER_FRESH: i64 = 90;
/// S-06이 읽는 스킬 파일의 한도.
const SKILL_LIMIT: u64 = 256 * 1024;

/// T-20이 squash 병합을 찾는 데 쓰는 시간과, 훅이 시작한 뒤 그 일을 끝내는 때. PreToolUse의 내부 기한(4초) 안에
/// 판정을 내도록 프로세스를 끝내는 시간까지 남긴다.
const SQUASH_BUDGET: Duration = Duration::from_millis(1_500);
const SQUASH_LATEST: Duration = Duration::from_millis(2_500);
/// T-21이 기본 브랜치의 설정을 읽는 시간. 앞 규칙이 git을 썼으면 `SQUASH_LATEST`까지만 기다린다.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(1);
/// T-08이 읽는 에이전트 정의 파일 수의 한도. 넘으면 모른다.
const AGENT_FILES: usize = 500;

/// `Unknown`이면 그 사유로 돌려준다.
macro_rules! know {
    ($e:expr) => {
        match $e {
            Known::Yes(value) => value,
            Known::Unknown(why) => return Known::Unknown(why),
        }
    };
}

/// 폴더 아래의 에이전트 정의에 그 이름이 있는가. 읽지 못한 것이 하나라도 있으면 모른다.
fn defines_agent(dir: &Path, name: &str, depth: usize, left: &mut usize) -> Known<bool> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Known::Yes(false),
        Err(_) => return Known::Unknown("agents"),
    };
    for entry in entries {
        let Ok(path) = entry.map(|e| e.path()) else {
            return Known::Unknown("agents");
        };
        if path.is_dir() {
            if depth >= 8 {
                return Known::Unknown("agents");
            }
            if know!(defines_agent(&path, name, depth + 1, left)) {
                return Known::Yes(true);
            }
            continue;
        }
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            continue;
        }
        let Some(rest) = left.checked_sub(1) else {
            return Known::Unknown("agents");
        };
        *left = rest;
        let Ok(text) = std::fs::read(&path) else {
            return Known::Unknown("agents");
        };
        let text = String::from_utf8_lossy(&text);
        // 정의의 이름은 머리글의 `name:`이다. 파일 이름이 같은 것도 정의로 본다
        let bare = |s: &str| s.trim().trim_matches(['"', '\'']).trim().to_lowercase();
        let wanted = bare(name);
        let named = text.lines().any(|line| {
            line.split_once(':').is_some_and(|(key, value)| {
                bare(key) == "name" && bare(value.split(" #").next().unwrap_or(value)) == wanted
            })
        });
        let stem = path.file_stem().map(|s| s.to_string_lossy());
        if named || stem.is_some_and(|s| s.eq_ignore_ascii_case(name)) {
            return Known::Yes(true);
        }
    }
    Known::Yes(false)
}

pub struct RealFacts {
    pub repo: Repo,
    pub sid: SessionId,
    pub plugin_root: Option<PathBuf>,
    host: HostId,
    event: EventKind,
    /// `orca_settled`가 본 정산 전 배정의 Run과 메일 주소. 열린 질문을 물을 때 쓴다.
    asker: Option<(RunId, Vec<String>)>,
    /// 이 이벤트에서 이미 물은 답. 두 규칙이 같은 배정을 물어도 Orca를 다시 부르지 않는다.
    settled: BTreeMap<String, Known<bool>>,
    asked: BTreeMap<String, Known<bool>>,
    live: BTreeMap<String, Known<String>>,
    gate: GitGate,
    orca_used: u32,
    config: Option<Result<Config, PolicyError>>,
    session: Option<Known<Option<Session>>>,
    state: Option<Known<State>>,
    archive: Option<Known<BTreeSet<TaskKey>>>,
    landed: Option<Known<BTreeMap<TaskKey, i64>>>,
    plan: Option<Known<Plan>>,
    head: Option<Known<Sha>>,
    actor: Option<Known<Actor>>,
    changed: Option<Known<ChangeSet>>,
    /// `tasks/` 아래의 git status. T-09가 커밋 대상과 이미 스테이지에 오른 것을 따로 묻는다.
    qa_status: Option<Known<Vec<fullops_ext::StatusEntry>>>,
    /// 터미널 핸들로 묶인 dispatch(7.3절 2번). 효과 실행이 세션 파일에 쓴다.
    pub bind: Option<(DispatchId, Option<String>)>,
    /// 이 호출이 계산한 통합 위치(SHA → 위치). `status.json`의 유도값으로 넘긴다.
    landings: BTreeMap<String, Landing>,
    squash_until: Option<Instant>,
    approval_unread: bool,
    started: Instant,
    /// X-03의 Orca 조회가 본 결과가 실패였는가.
    pub settled_failed: bool,
}

impl RealFacts {
    pub fn new(repo: Repo, host: HostId, input: &HookInput, plugin_root: Option<PathBuf>) -> Self {
        Self {
            gate: GitGate::hook(repo.root.clone()),
            repo,
            sid: input.sid.clone(),
            plugin_root,
            host,
            event: input.event,
            orca_used: 0,
            asker: None,
            settled: BTreeMap::new(),
            asked: BTreeMap::new(),
            live: BTreeMap::new(),
            config: None,
            session: None,
            state: None,
            archive: None,
            landed: None,
            plan: None,
            head: None,
            actor: None,
            changed: None,
            qa_status: None,
            bind: None,
            landings: BTreeMap::new(),
            squash_until: None,
            approval_unread: false,
            started: Instant::now(),
            settled_failed: false,
        }
    }

    /// 터미널 핸들로 묶인 dispatch가 있어 세션 파일에 써야 한다.
    pub fn must_bind(&self) -> bool {
        self.bind.is_some()
    }

    pub fn actor_label(&self) -> Option<String> {
        match &self.actor {
            Some(Known::Yes(actor)) => Some(actor.label()),
            _ => None,
        }
    }

    /// 띄운 git·Orca 프로세스 수.
    pub fn calls(&self) -> (u32, u32) {
        (self.gate.used, self.orca_used)
    }

    /// 역할 ID와 그 브랜치. 설정을 읽지 못했으면 비어 있다.
    pub fn branches(&self) -> Vec<(String, String)> {
        match &self.config {
            Some(Ok(config)) => config
                .roles
                .iter()
                .map(|(id, role)| (id.to_string(), role.branch.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn session_missing(&mut self) -> bool {
        matches!(self.session(), Known::Unknown(NO_SESSION))
    }

    fn git_cap(&self) -> u32 {
        match self.event {
            EventKind::SessionStart => 3,
            EventKind::UserPromptSubmit | EventKind::StopFailure => 0,
            EventKind::PreToolUse => 1,
            EventKind::Stop => {
                let waiting = match &self.state {
                    Some(Known::Yes(state)) => state
                        .completions
                        .iter()
                        .filter(|c| {
                            !c.direct
                                && c.outcome == WorkOutcome::Succeeded
                                && c.landed_at.is_none()
                        })
                        .count(),
                    _ => 0,
                };
                6 + 2 * waiting as u32
            }
        }
    }

    /// git 호출 창구. 상한은 `state.json`의 통합 대기 건수에 따라 달라지므로 쓸 때마다 다시 넣는다.
    fn gate(&mut self) -> &mut GitGate {
        self.gate.cap = self.git_cap();
        &mut self.gate
    }

    /// git을 한 번 부른다. 상한을 넘는 요청은 `Unknown`이다.
    pub fn git<T>(&mut self, call: impl FnOnce(&GitCli) -> Known<T>) -> Known<T> {
        self.gate().ask(call)
    }

    /// Orca를 한 번 부를 수 있는가. 이벤트마다 한 번이다(SessionStart와 UserPromptSubmit은 0).
    pub fn orca(&mut self, timeout: Duration) -> Option<OrcaCli> {
        let cap = match self.event {
            EventKind::SessionStart | EventKind::UserPromptSubmit => 0,
            _ => 1,
        };
        if self.orca_used >= cap {
            return None;
        }
        self.orca_used += 1;
        Some(OrcaCli::new(self.repo.root.clone(), timeout))
    }

    /// 브랜치 ref의 SHA를 파일에서 읽는다(느슨한 ref, 없으면 packed-refs). git 프로세스를 띄우지 않는다.
    pub fn ref_sha(&self, name: &str) -> Option<Sha> {
        crate::approval::ref_sha(&self.repo, name)
    }

    fn lint_excludes(&self) -> globset::GlobSet {
        let path = self.repo.root.join(layout::lint_json());
        let text = fullops_store::read_text(&path).yes().flatten();
        fullops_core::lint_excludes(text.as_deref(), assets::LINT_JSON)
    }

    fn compute_changed(&mut self) -> Known<ChangeSet> {
        let actor = know!(self.actor());
        let head = know!(self.head());
        let Ok(config) = self.config().cloned() else {
            return Known::Unknown("policy");
        };
        let anchor = self.session().yes().and_then(|s| s.anchor.clone());
        // 시작점 후보가 없는 세션(세션 파일 없이 온 Stop)은 판정하지 않는다
        let Some(candidate) = changes::start_candidate(&self.repo, &config, &actor, anchor) else {
            return Known::Unknown("no_start");
        };
        // lead: 병합으로 들어온 완료 보고의 변경은 뺀다. 통합 위치는 X-06과 같은 답을 쓴다
        let merged = match self.state().yes().cloned().filter(|_| actor.is_lead()) {
            Some(state) => changes::merged_in(&state, &mut |sha| self.landing(sha)),
            None => Vec::new(),
        };
        let repo = self.repo.clone();
        let found = know!(changes::changed(
            self.gate(),
            &repo,
            &config,
            &actor,
            &head,
            Some(candidate),
            &merged,
        ));
        Known::Yes(found.set)
    }

    /// `status.json`에 넘길 유도값: 이 호출이 계산한 통합 위치와, lead가 계산할 수 있으면 준비된 행.
    pub fn derived(&mut self) -> Derived {
        let mut derived = Derived::default();
        if let Some(Known::Yes(state)) = &self.state {
            for c in &state.completions {
                let landing = c
                    .sha
                    .as_ref()
                    .and_then(|sha| self.landings.get(sha.as_str()));
                if let Some(landing) = landing.filter(|l| **l != Landing::Landed) {
                    derived.landing.insert(c.id.to_string(), *landing);
                }
            }
        }
        let lead = matches!(&self.actor, Some(Known::Yes(actor)) if actor.is_lead());
        if let (true, Some(Known::Yes(plan)), Some(Known::Yes(state)), Some(Known::Yes(archive))) =
            (lead, &self.plan, &self.state, &self.archive)
        {
            let inbox = |role: &RoleId| self.repo.inbox_path(role).exists();
            derived.ready = Some(fullops_core::ready(plan, state, archive, &inbox));
        }
        derived
    }
}

impl Facts for RealFacts {
    fn now(&self) -> i64 {
        fullops_store::now()
    }
    fn host(&self) -> HostId {
        self.host
    }
    fn caps(&self) -> Caps {
        caps_of(self.host)
    }
    fn config(&mut self) -> Result<&Config, PolicyError> {
        self.config
            .get_or_insert_with(|| fullops_store::load_config(&self.repo))
            .as_ref()
            .map_err(Clone::clone)
    }
    fn approval(&mut self) -> Option<Policy> {
        let config = self.config().ok()?.clone();
        // 이벤트의 git 상한 밖이다: 앞 규칙이 상한을 다 쓴 호출에서도 읽어야 작업 트리에서 푼 설정과 견준다
        let left = (self.started + SQUASH_LATEST).saturating_duration_since(Instant::now());
        let git = GitCli {
            timeout: APPROVAL_TIMEOUT.min(left),
            ..GitCli::hook(self.repo.root.clone())
        };
        let read =
            crate::approval::policy(&self.repo, &config, |sha| crate::approval::show(&git, sha));
        self.approval_unread = read.unread;
        read.policy
    }
    fn approval_settled(&mut self) -> bool {
        let config = self.config().cloned();
        config.map_or(true, |c| crate::approval::settled(&self.repo, &c))
    }
    fn approval_unread(&mut self) -> bool {
        self.approval_unread
    }
    fn hold(&mut self, rule: &'static str, reason: Option<String>) {
        super::hold(rule, reason);
    }
    fn policy_error(&mut self) -> Option<PolicyError> {
        let _ = self.session();
        if let Err(e) = self.config() {
            return Some(e);
        }
        match (&self.config, &self.session) {
            (Some(Ok(config)), Some(Known::Yes(Some(session)))) => {
                mode_changed(config, &session.mode_at_start)
            }
            _ => None,
        }
    }
    fn actor(&mut self) -> Known<Actor> {
        if let Some(actor) = &self.actor {
            return actor.clone();
        }
        let resolved = (|| {
            if self.config().is_err() {
                return Known::Unknown("policy");
            }
            let Ok(head) = fullops_store::head(&self.repo) else {
                return Known::Unknown("head");
            };
            let (_, _) = (self.session().yes().is_some(), self.state().yes().is_some());
            let Some(Ok(config)) = &self.config else {
                return Known::Unknown("policy");
            };
            let session_dispatch = match &self.session {
                Some(Known::Yes(Some(session))) => session.dispatch.as_ref().map(|d| &d.id),
                _ => None,
            };
            let handle = crate::cli::session_handle();
            Known::Yes(resolve_actor(&ActorInput {
                config,
                head: &head,
                worktree: &path_text(&self.repo.root),
                session_dispatch,
                terminal: handle.as_deref(),
                state: match &self.state {
                    Some(Known::Yes(state)) => Some(state),
                    _ => None,
                },
            }))
        })();
        let actor = resolved.map(|resolved| {
            self.bind = resolved.bind.map(|(id, task, _)| (id, task));
            resolved.actor
        });
        self.actor = Some(actor.clone());
        actor
    }
    fn session(&mut self) -> Known<&Session> {
        let session = self
            .session
            .get_or_insert_with(|| fullops_store::read_session(&self.repo, &self.sid));
        match session {
            Known::Yes(Some(session)) => Known::Yes(session),
            Known::Yes(None) => Known::Unknown(NO_SESSION),
            Known::Unknown(why) => Known::Unknown(why),
        }
    }
    fn state(&mut self) -> Known<&State> {
        self.state
            .get_or_insert_with(|| fullops_store::read_state(&self.repo))
            .as_ref()
    }
    fn archive_keys(&mut self) -> Known<&BTreeSet<TaskKey>> {
        if self.archive.is_none() {
            let keys = self.archive_landed().map(|m| m.keys().cloned().collect());
            self.archive = Some(keys);
        }
        self.archive
            .get_or_insert(Known::Unknown("archive"))
            .as_ref()
    }
    fn archive_landed(&mut self) -> Known<&BTreeMap<TaskKey, i64>> {
        self.landed
            .get_or_insert_with(|| fullops_store::archive_landed(&self.repo))
            .as_ref()
    }
    fn plan(&mut self) -> Known<&Plan> {
        self.plan
            .get_or_insert_with(|| fullops_store::read_plan(&self.repo, assets::PLANS_MD))
            .as_ref()
    }
    fn inbox(&mut self, role: &RoleId) -> Known<Option<Inbox>> {
        fullops_store::read_inbox(&self.repo, role)
    }
    fn route(&mut self, key: &TaskKey) -> Known<Option<Route>> {
        fullops_store::read_route(&self.repo, key)
    }
    fn file_text(&mut self, path: &Path) -> Known<Option<String>> {
        fullops_store::read_text(&self.repo.root.join(path))
    }
    fn path_exists(&mut self, path: &Path) -> Known<bool> {
        Known::Yes(self.repo.root.join(path).exists())
    }
    fn real_path(&mut self, path: &Path) -> PathBuf {
        // 아직 없는 뒷부분은 그대로 붙인다: 새로 만드는 파일도 실제 폴더 기준으로 본다
        let mut tail = Vec::new();
        let mut head = path;
        loop {
            if let Ok(real) = std::fs::canonicalize(head) {
                return tail.iter().rev().fold(real, |path, name| path.join(name));
            }
            match (head.parent(), head.file_name()) {
                (Some(parent), Some(name)) => {
                    tail.push(name);
                    head = parent;
                }
                _ => return path.to_path_buf(),
            }
        }
    }
    fn changed(&mut self) -> Known<ChangeSet> {
        if self.changed.is_none() {
            self.changed = Some(self.compute_changed());
        }
        self.changed.clone().unwrap_or(Known::Unknown("changed"))
    }
    fn pass_covers(&mut self, head: &Sha, start: &Sha) -> Known<bool> {
        let repo = self.repo.clone();
        changes::pass_covers(self.gate(), &repo, head, Some(start)).map(|pass| pass.is_some())
    }
    fn lint_running(&mut self) -> bool {
        let lock = self.repo.lint_dir().join("lock");
        lock.exists()
            && matches!(
                fullops_store::lock::acquire(&lock, std::time::Duration::ZERO),
                Err(fullops_store::StoreError::LockBusy)
            )
    }
    fn head(&mut self) -> Known<Sha> {
        if self.head.is_none() {
            let head = match fullops_store::head(&self.repo) {
                Ok(HeadRef::Detached(sha)) => Known::Yes(sha),
                Ok(HeadRef::Branch(name)) => match self.ref_sha(&format!("refs/heads/{name}")) {
                    Some(sha) => Known::Yes(sha),
                    None => self.git(|g| g.rev_parse("HEAD")),
                },
                Err(_) => Known::Unknown("head"),
            };
            self.head = Some(head);
        }
        self.head.clone().unwrap_or(Known::Unknown("head"))
    }
    fn last_input_turn(&mut self) -> Known<Option<fullops_core::model::TurnKind>> {
        use fullops_core::model::TurnKind;
        let input = |k: &TurnKind| !matches!(k, TurnKind::Subagent | TurnKind::Workflow);
        fullops_store::read_turns(&self.repo).map(|turns| {
            let mine = turns.into_iter().filter(|t| t.sid == self.sid);
            mine.map(|t| t.kind).filter(input).next_back()
        })
    }
    fn landing(&mut self, sha: &Sha) -> Known<Landing> {
        if let Some(landing) = self.landings.get(sha.as_str()) {
            return Known::Yes(*landing);
        }
        let (base_ref, local) = match self.config() {
            Ok(config) => (
                config.base_ref(),
                config
                    .remote
                    .as_ref()
                    .map(|_| format!("refs/heads/{}", config.base)),
            ),
            Err(_) => return Known::Unknown("policy"),
        };
        let on_base = know!(self.git(|g| g.is_ancestor(sha.as_str(), &base_ref)));
        let on_local = match local.filter(|_| !on_base) {
            Some(local) => Some(know!(self.git(|g| g.is_ancestor(sha.as_str(), &local)))),
            None => None,
        };
        let landing = landing_of(on_base, on_local);
        self.landings.insert(sha.to_string(), landing);
        Known::Yes(landing)
    }
    fn qa_commit_candidates(&mut self, scope: &CommitScope) -> Known<Vec<String>> {
        if self.qa_status.is_none() {
            self.qa_status = Some(self.git(|g| g.status(Some(layout::tasks_dir()))));
        }
        let entries = know!(self.qa_status.as_ref().unwrap_or(&Known::Unknown("status")));
        Known::Yes(
            entries
                .iter()
                .filter(|e| scope.takes(e.index, &e.path))
                .map(|e| e.path.clone())
                .collect(),
        )
    }
    fn own_branch(&mut self, name: &str) -> Known<Sha> {
        let log = std::fs::read(self.repo.git_dir.join("logs/HEAD")).unwrap_or_default();
        let head = match fullops_store::head(&self.repo) {
            Ok(HeadRef::Branch(name)) => Some(name),
            _ => None,
        };
        let log = String::from_utf8_lossy(&log);
        if !fullops_core::committed_here(&log, head.as_deref(), name) {
            return Known::Unknown("branch");
        }
        match self.ref_sha(&format!("refs/heads/{name}")) {
            Some(sha) => Known::Yes(sha),
            None => Known::Unknown("branch"),
        }
    }
    fn squashed(&mut self, tip: &Sha) -> Known<bool> {
        let base = match self.config() {
            Ok(config) => config.base_ref(),
            Err(_) => return Known::Unknown("policy"),
        };
        // 이벤트당 한 번의 상한 밖이다: 막기 직전에만 묻는다. 훅의 기한 안에 답하도록 모든 브랜치를 합쳐 시간을 건다
        let latest = self.started + SQUASH_LATEST;
        let until = *self
            .squash_until
            .get_or_insert_with(|| latest.min(Instant::now() + SQUASH_BUDGET));
        fullops_ext::squashed(&self.repo.root, &base, tip, until)
    }
    fn agent_defined(&mut self, cwd: &Path, name: &str) -> Known<bool> {
        let mut dirs: Vec<PathBuf> = cwd
            .ancestors()
            .chain(self.repo.root.ancestors())
            .chain(self.repo.common_dir.parent())
            .map(|dir| dir.join(".claude"))
            .collect();
        // 사용자 설정 폴더와 관리 설정 폴더
        let config = fullops_ext::skill_roots(HostId::Claude);
        if config.is_empty() {
            return Known::Unknown("agents");
        }
        dirs.extend(
            config
                .iter()
                .filter_map(|d| d.parent())
                .map(Path::to_path_buf),
        );
        dirs.extend(
            [
                "C:/Program Files/ClaudeCode/.claude",
                "C:/ProgramData/ClaudeCode/.claude",
                "/Library/Application Support/ClaudeCode/.claude",
                "/etc/claude-code/.claude",
            ]
            .map(PathBuf::from),
        );
        let mut left = AGENT_FILES;
        for dir in dirs {
            if know!(defines_agent(&dir.join("agents"), name, 0, &mut left)) {
                return Known::Yes(true);
            }
        }
        Known::Yes(false)
    }
    fn orca_settled(&mut self, id: &DispatchId) -> Known<bool> {
        if let Some(known) = self.settled.get(id.as_str()) {
            return known.clone();
        }
        let answer = self.ask_settled(id);
        self.settled.insert(id.to_string(), answer.clone());
        answer
    }
    fn orca_question_open(&mut self, id: &DispatchId) -> Known<bool> {
        if let Some(known) = self.asked.get(id.as_str()) {
            return known.clone();
        }
        let answer = self.ask_question_open(id);
        self.asked.insert(id.to_string(), answer.clone());
        answer
    }
    fn orca_live(&mut self, id: &DispatchId, sure: bool) -> Known<bool> {
        let known = self.live.get(id.as_str()).cloned();
        let answer = known.unwrap_or_else(|| self.ask_live(id));
        self.live.insert(id.to_string(), answer.clone());
        answer.map(|liveness| match sure {
            true => liveness == "live",
            false => liveness != "exited",
        })
    }
    fn orca_running(&mut self, id: &DispatchId) -> Known<bool> {
        // 이벤트당 한 번의 상한 밖이다: X-01이 막기 직전에 한 번만 묻는다. X-06의 조회를 쓰지 않는다
        let view = OrcaCli::new(self.repo.root.clone(), Duration::from_secs(2)).worker_show(id);
        match view {
            Ok(view) => Known::Yes(!view.settled() && view.liveness == "live"),
            Err(_) => Known::Unknown("orca"),
        }
    }
    fn human_since(&mut self, at: i64) -> Known<bool> {
        use fullops_core::model::TurnKind;
        let turns = know!(fullops_store::read_turns(&self.repo));
        if turns.is_empty() {
            return Known::Unknown("turns");
        }
        let human = |k: &TurnKind| matches!(k, TurnKind::Human | TurnKind::HumanRelay);
        Known::Yes(turns.iter().any(|t| human(&t.kind) && t.at > at))
    }
    fn waiter_alive(&mut self, run: &RunId) -> Known<bool> {
        let waiter = know!(fullops_store::read_json::<Waiter>(
            &self.repo.waiter_path(run)
        ));
        Known::Yes(waiter.is_some_and(|w| self.now() - w.heartbeat <= WAITER_FRESH))
    }
    fn session_handle(&self) -> Option<String> {
        crate::cli::session_handle()
    }
    fn user_skill(&mut self, name: &str) -> Known<Option<SkillText>> {
        Self::skill_of(self.host, name)
    }
}

impl RealFacts {
    fn ask_settled(&mut self, id: &DispatchId) -> Known<bool> {
        let Some(orca) = self.orca(Duration::from_secs(3)) else {
            return Known::Unknown("orca_cap");
        };
        match orca.worker_show(id) {
            Ok(view) => {
                self.settled_failed = view.failed();
                let settled = view.settled();
                let session = self.session_handle();
                let mine = [
                    Some(format!("dispatch:{id}")),
                    view.terminal,
                    session.as_ref().map(|s| format!("orca_session_id:{s}")),
                    session,
                ];
                self.asker = view
                    .run
                    .filter(|_| !settled)
                    .map(|run| (run, mine.into_iter().flatten().collect()));
                Known::Yes(settled)
            }
            Err(_) => Known::Unknown("orca"),
        }
    }
    fn ask_question_open(&mut self, id: &DispatchId) -> Known<bool> {
        // 이벤트당 한 번의 상한 밖이다: X-03이 막기 직전에만, 방금 답한 Orca에 한 번 더 묻는다
        let Some((run, mine)) = self.asker.take() else {
            return Known::Unknown("orca_cap");
        };
        self.orca_used += 1;
        match OrcaCli::new(self.repo.root.clone(), Duration::from_secs(2))
            .question_open(&run, id, &mine)
        {
            Ok(open) => Known::Yes(open),
            Err(_) => Known::Unknown("orca"),
        }
    }
    /// Orca가 본 생존. 정산된 worker는 끝난 것(`exited`)으로 본다.
    fn ask_live(&mut self, id: &DispatchId) -> Known<String> {
        let Some(orca) = self.orca(Duration::from_secs(3)) else {
            return Known::Unknown("orca_cap");
        };
        match orca.worker_show(id) {
            Ok(view) if view.settled() => Known::Yes("exited".into()),
            Ok(view) => Known::Yes(view.liveness),
            Err(_) => Known::Unknown("orca"),
        }
    }

    /// 사용자 스킬의 글. 레포가 필요 없어서 비활성 레포의 SessionStart(S-06)도 쓴다.
    pub(super) fn skill_of(host: HostId, name: &str) -> Known<Option<SkillText>> {
        // `~/.agents/skills`를 먼저 보고 그다음 호스트의 스킬 폴더를 본다. 같은 폴더는 한 번만 본다
        let mut dirs: Vec<PathBuf> = Vec::new();
        let agents = fullops_store::home().map(|home| home.join(".agents").join("skills"));
        for dir in agents.into_iter().chain(fullops_ext::skill_roots(host)) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        let found = dirs
            .into_iter()
            .map(|dir| dir.join(name).join("SKILL.md"))
            .find_map(|path| {
                let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
                Some((path, meta.len()))
            });
        let Some((path, size)) = found else {
            return Known::Yes(None);
        };
        // 256KB를 넘는 파일은 없는 것으로 본다
        if size > SKILL_LIMIT {
            return Known::Yes(None);
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Known::Unknown("io");
        };
        // 본문은 파일이 `---` 줄로 시작하면 둘째 `---` 줄 뒤부터, 아니면 전부다
        let mut lines = text.split_inclusive('\n');
        let fenced = lines.next().is_some_and(|line| line.trim() == "---");
        let body = match lines.position(|line| line.trim() == "---") {
            Some(_) if fenced => lines.collect::<String>(),
            _ => text.clone(),
        };
        Known::Yes(Some(SkillText { path, body }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fullops_core::model::Verdict;
    use fullops_core::rules::{Scene, decide_in};
    use fullops_testkit::{Sandbox, Setup};

    /// 기억해 둔 설정으로 건 T-21의 거부는, 끝이 바뀐 기본 브랜치를 git이 답하지 못해도 남는다.
    #[test]
    fn a_hold_from_the_remembered_setting_stays() {
        let sb = Sandbox::with(&Setup::default());
        let lead = sb.path("lead");
        let file = lead.join(".fullops/fullops.toml");
        let plain = std::fs::read_to_string(&file).unwrap();
        let push = |text: &str| {
            sb.write(&file, text);
            sb.git_ok(&lead, &["commit", "-qam", "설정"]);
            sb.git_ok(&lead, &["push", "-q", "origin", "main"]);
        };
        push(&format!(
            "{plain}\n[approval]\ndeploy = [\"scripts/deploy.sh\"]\n"
        ));
        let repo = fullops_store::discover(&lead).unwrap().unwrap();
        let config = fullops_store::load_config(&repo).unwrap();
        assert!(crate::approval::current(&repo, &config).is_some());
        push(&plain);

        let event = serde_json::json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": lead,
            "tool_name": "Bash", "tool_input": {"command": "bash scripts/deploy.sh prod"}});
        let host = super::super::host_of(HostId::Claude);
        let input = host.decode(event.to_string().as_bytes(), None).unwrap();
        let scene = Scene {
            root: repo.root.clone(),
            ..Scene::default()
        };
        let mut facts = RealFacts::new(repo, HostId::Claude, &input, None);
        // git에 줄 시간이 남지 않았다
        facts.started = Instant::now().checked_sub(SQUASH_LATEST).unwrap();
        let verdict = decide_in(&scene, &input, &mut facts).verdict;
        assert!(
            matches!(verdict, Verdict::Deny { rule: "T-21", .. }),
            "{verdict:?}"
        );
        let held = super::super::held();
        assert!(
            matches!(held, Some(Verdict::Deny { rule: "T-21", .. })),
            "{held:?}"
        );
    }
}
