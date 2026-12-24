//! CLI가 보는 사실(`Facts`). 배정·과제·완료 명령이 함께 쓴다. `cmd/dispatch.rs`에서 옮겼다.

use super::*;

/// CLI 검사가 쓰는 `Facts`(설계 10.2절). 호출자는 `Ctx::caller`의 결과이고 경로는 이 체크아웃의 루트 기준이다.
/// git이 필요한 사실(`changed`·`landing` 등)은 `Unknown`이다: 그것을 쓰는 검사는 명령이 직접 한다.
pub(in crate::cmd) struct CliFacts<'a> {
    repo: &'a Repo,
    config: &'a Config,
    actor: Actor,
    session: Option<Session>,
    state: Known<State>,
    archive: Known<BTreeSet<TaskKey>>,
    landed: Known<BTreeMap<TaskKey, i64>>,
    plan: Known<Plan>,
}

impl<'a> CliFacts<'a> {
    pub(in crate::cmd) fn new(ctx: &'a Ctx, caller: &Caller) -> Result<Self, CliError> {
        let repo = ctx.repo()?;
        Ok(Self {
            repo,
            config: ctx.config()?,
            actor: caller.actor.clone(),
            session: caller.session.clone(),
            state: fullops_store::read_state(repo),
            archive: fullops_store::archive_keys(repo),
            landed: fullops_store::archive_landed(repo),
            plan: fullops_store::read_plan(repo, crate::assets::PLANS_MD),
        })
    }
}

pub(super) const CLI_ONLY: &str = "cli";

impl Facts for CliFacts<'_> {
    fn now(&self) -> i64 {
        fullops_store::now()
    }
    fn host(&self) -> HostId {
        self.session.as_ref().map_or(HostId::Claude, |s| s.host)
    }
    fn caps(&self) -> Caps {
        caps_of(self.host())
    }
    fn config(&mut self) -> Result<&Config, PolicyError> {
        Ok(self.config)
    }
    fn policy_error(&mut self) -> Option<PolicyError> {
        None
    }
    fn actor(&mut self) -> Known<Actor> {
        Known::Yes(self.actor.clone())
    }
    fn session(&mut self) -> Known<&Session> {
        self.session
            .as_ref()
            .map_or(Known::Unknown("no_session"), Known::Yes)
    }
    fn state(&mut self) -> Known<&State> {
        self.state.as_ref()
    }
    fn archive_keys(&mut self) -> Known<&BTreeSet<TaskKey>> {
        self.archive.as_ref()
    }
    fn archive_landed(&mut self) -> Known<&BTreeMap<TaskKey, i64>> {
        self.landed.as_ref()
    }
    fn plan(&mut self) -> Known<&Plan> {
        self.plan.as_ref()
    }
    fn inbox(&mut self, role: &RoleId) -> Known<Option<Inbox>> {
        fullops_store::read_inbox(self.repo, role)
    }
    fn route(&mut self, key: &TaskKey) -> Known<Option<Route>> {
        fullops_store::read_route(self.repo, key)
    }
    fn file_text(&mut self, path: &Path) -> Known<Option<String>> {
        fullops_store::read_text(&self.repo.root.join(path))
    }
    fn path_exists(&mut self, path: &Path) -> Known<bool> {
        Known::Yes(self.repo.root.join(path).exists())
    }
    fn changed(&mut self) -> Known<ChangeSet> {
        Known::Unknown(CLI_ONLY)
    }
    fn pass_covers(&mut self, _head: &Sha, _start: &Sha) -> Known<bool> {
        Known::Unknown(CLI_ONLY)
    }
    fn head(&mut self) -> Known<Sha> {
        GitCli::cli(self.repo.root.clone()).rev_parse("HEAD")
    }
    fn landing(&mut self, _sha: &Sha) -> Known<Landing> {
        Known::Unknown(CLI_ONLY)
    }
    fn qa_commit_candidates(&mut self, _scope: &CommitScope) -> Known<Vec<String>> {
        Known::Unknown(CLI_ONLY)
    }
    fn orca_settled(&mut self, _id: &DispatchId) -> Known<bool> {
        Known::Unknown(CLI_ONLY)
    }
    fn waiter_alive(&mut self, _run: &RunId) -> Known<bool> {
        Known::Unknown(CLI_ONLY)
    }
    fn session_handle(&self) -> Option<String> {
        session_handle()
    }
    fn user_skill(&mut self, _name: &str) -> Known<Option<SkillText>> {
        Known::Unknown(CLI_ONLY)
    }
}
