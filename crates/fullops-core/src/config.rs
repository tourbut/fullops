//! `fullops.toml`의 형태와 검증(설계 6.1.1절). TOML 해석은 `fullops-store`가 한다.

use crate::model::{
    Baseline, Browser, CodeDef, Config, Mode, ModeTuple, ModelCandidate, Parallel, REVIEWER_SLOT,
    ReviewPolicy, Role, RoleId, RoleKind, Routing, TestLevel, WaitConfig, host_of_agent,
};
use crate::rules::approval::Policy;
pub use crate::wiki::WikiConfig;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 이 바이너리가 받는 `schema` 값.
pub const SCHEMA: u32 = 2;

/// 내장 코드 확장자 목록(설계 8.11절 5번).
pub const CODE_EXTENSIONS: &[&str] = &[
    ".py",
    ".sh",
    ".bash",
    ".rb",
    ".gd",
    ".pl",
    ".r",
    ".js",
    ".jsx",
    ".ts",
    ".tsx",
    ".mjs",
    ".cjs",
    ".svelte",
    ".vue",
    ".go",
    ".rs",
    ".java",
    ".kt",
    ".kts",
    ".scala",
    ".c",
    ".h",
    ".cc",
    ".cpp",
    ".hpp",
    ".cs",
    ".swift",
    ".php",
    ".dart",
    ".css",
    ".scss",
    ".less",
    ".html",
    ".gdshader",
    ".shader",
];

impl Default for CodeDef {
    fn default() -> Self {
        Self {
            extensions: CODE_EXTENSIONS.iter().map(|e| e.to_string()).collect(),
        }
    }
}

/// 파일에 적힌 그대로의 형태. 모르는 키는 무시한다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawConfig {
    pub schema: u32,
    pub applied_version: String,
    /// 증거 규칙(R-15)을 이 레포에 적용한 날(`YYYY-MM-DD`). `init`과 `upgrade --verify`가 한 번 적는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_since: Option<String>,
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_role: Option<RoleId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_branch: Option<String>,
    pub routing: Routing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tech_plan_role: Option<RoleId>,
    pub test_level: TestLevel,
    pub parallel: Parallel,
    #[serde(default, skip_serializing_if = "RawTest::is_default")]
    pub test: RawTest,
    pub git: RawGit,
    #[serde(default)]
    pub roles: BTreeMap<RoleId, Role>,
    #[serde(default)]
    pub review: ReviewPolicy,
    #[serde(default)]
    pub code: CodeDef,
    #[serde(default)]
    pub wait: WaitConfig,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, Vec<ModelCandidate>>,
    #[serde(default)]
    pub decision: RawDecision,
    #[serde(default)]
    pub integration: RawIntegration,
    #[serde(default)]
    pub rsi: RsiConfig,
    #[serde(default, skip_serializing_if = "WikiConfig::is_off")]
    pub wiki: WikiConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Policy>,
    #[serde(default, skip_serializing_if = "RawDeliverables::is_default")]
    pub deliverables: RawDeliverables,
}

/// `[test]`. 생략할 수 있다.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<Browser>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint_slots: Option<u32>,
}

impl RawTest {
    fn is_default(&self) -> bool {
        self.browser.is_none() && self.lint_slots.is_none()
    }
}

/// `[deliverables]`. 생략하면 `done`이 알리기만 한다.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawDeliverables {
    /// 참이면 `done`이 처리하지 않은 산출물이 있는 과제를 거절한다(R-14).
    #[serde(default)]
    pub require: bool,
}

impl RawDeliverables {
    fn is_default(&self) -> bool {
        !self.require
    }
}

/// `[rsi] autonomy`: RSI 과제를 고르고 배정하고 버리는 판단을 누가 하는가(설계 8.16절 "과제 선택 권한").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RsiAutonomy {
    /// 기존 흐름. 사람 확인이 필요한 과제는 lead가 묻는다.
    #[default]
    Off,
    /// 에이전트(RSI 회차와 lead)가 사람 승인 없이 판단한다. 브레이크·범위 검사·되돌릴 수 없는 일의 사람 승인은 그대로다.
    Agent,
}

impl RsiAutonomy {
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// `[rsi]`: RSI 모드(설계 8.16절)의 브레이크. 생략하면 꺼짐이다. 값을 하나만 적어도 나머지는 기본값이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RsiConfig {
    pub enabled: bool,
    /// UTC 하루에 여는 회차(`fullops rsi tick`) 수의 상한.
    pub max_cycles_per_day: u32,
    /// RSI 적극성 레벨(1 유지, 2 개선, 3 성장). 범위 밖 값은 가까운 끝으로 본다. 기본 2(레벨 도입 전 동작).
    pub level: u8,
    /// UTC 하루에 lead에게 넘기는(시작하는) 과제 수의 상한. 0이면 레벨의 기본값(1·2·6)이다.
    pub max_tasks_per_day: u32,
    /// 넘겼고 아직 병합되지 않은 RSI 과제 수의 상한.
    pub max_in_flight: u32,
    /// 끝에서부터 연속으로 실패(rejected·no_effect·regressed·refuted)한 과제가 이 수에 닿으면 `fullops rsi resume`까지 멈춘다.
    pub max_consecutive_failures: u32,
    /// 지난 드리밍 뒤 회차가 이만큼 쌓이고 정리할 것이 있으면 `rsi tick`이 `next = dream`을 낸다. 0이면 끈다.
    pub dream_every_cycles: u32,
    /// 목표 점수(0~100). 확정된 총점이 여기에 닿으면 새 과제를 내지 않고 멈춰 알린다. 없으면 목표로는 멈추지 않는다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_score: Option<u32>,
    /// 릴리스가 없어도 점수를 다시 재는 간격(일). 0이면 릴리스 뒤에만 잰다.
    pub score_every_days: u32,
    /// lead 세션의 고정 Orca 주소. 열린 lead Run이 없으면 `rsi handoff`가 이 주소로 넘긴다. 둘 다 없으면 넘기지 않는다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    /// 과제 선택 권한. 기본 브랜치에 커밋된 값만 듣고, 사람이 터미널에서 `fullops rsi resume --autonomy agent`로 승인해야 켜진다.
    #[serde(skip_serializing_if = "RsiAutonomy::is_off")]
    pub autonomy: RsiAutonomy,
    /// 이 레포의 릴리스 절차(명령이나 절차를 적은 문서의 자리). 과제 선택 권한이 켜져 있고 이 값이 커밋돼 있으면 lead가 RSI 과제를 병합한 뒤 릴리스까지 한다. 없으면 병합까지다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

impl Default for RsiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_cycles_per_day: 6,
            level: 2,
            max_tasks_per_day: 0,
            max_in_flight: 1,
            max_consecutive_failures: 2,
            dream_every_cycles: 12,
            target_score: None,
            score_every_days: 14,
            lead: None,
            autonomy: RsiAutonomy::Off,
            release: None,
        }
    }
}

impl RsiConfig {
    pub fn level(&self) -> u8 {
        self.level.clamp(1, 3)
    }

    /// 하루 과제 상한. 적은 값이 없으면(0) 레벨의 기본값이다.
    pub fn tasks_per_day(&self) -> u32 {
        match self.max_tasks_per_day {
            0 => [1, 2, 6][usize::from(self.level()) - 1],
            n => n,
        }
    }

    /// 레벨이 허용하는 과제 갈래(`rsi add --kind`). `upstream`은 레벨과 무관하다.
    pub fn kinds(&self) -> &'static [&'static str] {
        match self.level() {
            1 => &["improve", "prune"],
            _ => &["improve", "feature", "prune"],
        }
    }

    /// 회차가 고를 후보의 범위. 범위 검사·보호 경로·사람 승인은 레벨과 무관하다.
    pub fn level_guide(&self) -> &'static str {
        match self.level() {
            1 => "레벨 1 유지: 버그·시험·문서·내부 흐름만. 새 기능(feature)은 내지 않는다",
            2 => "레벨 2 개선: 레벨 1에 더해 사용자 흐름·UX·성능과 작은 기능",
            _ => {
                "레벨 3 성장: 레벨 2에 더해 디자인 개편·참여 요소·큰 새 기능을 단계 과제로 나눠 낸다. 웹 검색·사이트 탐색 벤치마킹을 쓰고 출처를 회차 기록에 남긴다"
            }
        }
    }

    /// 웹 검색·사이트 탐색을 쓰는가(토큰 비용이 커 레벨 3만).
    pub fn web_research(&self) -> bool {
        self.level() == 3
    }
}

/// `[integration]`(이슈 #89). 생략하면 모두 꺼짐이다.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawIntegration {
    /// 참이면 `wait`가 받은 단순한 완료 보고와 `review check`가 수락한 과제를 백그라운드로 병합한다.
    #[serde(default)]
    pub auto_merge_on_accept: bool,
    /// 병합 검사를 돌리는 통합 워크트리에 의존성을 까는 명령(셸 없이 실행한다). 만들 때와 의존성 파일이 바뀐 때 돈다.
    #[serde(default)]
    pub setup: Vec<String>,
    /// 참이면 미리 써 둔 다음 지시서를 `merge`가 끝에 이어 배정한다(`dispatch --next`).
    #[serde(default)]
    pub take_next: bool,
    /// 여러 과제가 함께 고치는 문서(경로나 glob). worker는 `tasks/<KEY>/notes.md`에 적고 lead가 옮긴다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_docs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawGit {
    pub base: String,
    /// 없으면 로컬 전용.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// 참이면 `done`이 역할 브랜치를 원격에 올린다(R-07. 다른 PC의 worker를 쓰는 레포). 기본은 로컬에만 둔다.
    #[serde(default)]
    pub push_role_branch: bool,
}

/// `[decision]`. `relay`는 사람의 답을 중계하는 Orca 발신자 주소다(P-02의 `human-relay`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawDecision {
    #[serde(default)]
    pub relay: Vec<String>,
    /// 10분 넘게 열린 결정을 알리는 명령(argv). 끝에 과제 키와 결정 번호가 붙는다. 비면 알리지 않는다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notify: Vec<String>,
}

/// 정책 오류의 종류. X-00의 지문과 `noticed` 키에 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyKind {
    /// 파일을 읽지 못했거나 TOML로 읽히지 않는다.
    Unreadable,
    /// 6.1.1절의 검증 규칙을 어겼다.
    Invalid,
    /// 세션의 `mode_at_start`가 현재 값과 다르다.
    ModeChanged,
}

impl PolicyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PolicyKind::Unreadable => "config_unreadable",
            PolicyKind::Invalid => "config_invalid",
            PolicyKind::ModeChanged => "mode_changed",
        }
    }
}

/// 정책 오류(설계 7.8절). hook이 막는 유일한 예외다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError {
    pub kind: PolicyKind,
    /// 사람에게 보여 줄 사유.
    pub detail: String,
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for PolicyError {}

fn invalid(detail: String) -> PolicyError {
    PolicyError {
        kind: PolicyKind::Invalid,
        detail,
    }
}

/// git 원격 이름으로만 읽히는 값인가. 영문·숫자로 시작하고 영문·숫자·`._-/`만 쓴다.
/// `-`로 시작하면 git이 옵션으로, `:`·`.`·`/`로 시작하거나 `..`이 있으면 URL·경로·`ext::`로 읽는다.
pub fn valid_remote(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
        && !name.contains("..")
        && !name.contains("//")
        && !name.ends_with('/')
}

/// `git check-ref-format --branch`가 받는 브랜치 이름인가. `-`로 시작하면 git이 옵션으로 읽는다.
pub fn valid_branch(name: &str) -> bool {
    let piece = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    !name.starts_with('-')
        && name != "@"
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .chars()
            .any(|c| c.is_control() || " ~^:?*[\\".contains(c))
        && name.split('/').all(piece)
}

/// 6.1.1절의 검증 규칙을 적용해 `Config`로 바꾼다.
pub fn validate(raw: RawConfig) -> Result<Config, PolicyError> {
    if raw.schema != SCHEMA {
        return Err(invalid(format!(
            "schema가 {}입니다. {SCHEMA}여야 합니다.",
            raw.schema
        )));
    }
    if let Some(text) = raw.approval.as_ref().and_then(Policy::broken) {
        return Err(invalid(format!(
            "[approval]의 `{text}`를 명령 하나로 읽지 못했습니다."
        )));
    }
    let mut branches = BTreeSet::new();
    for (id, role) in &raw.roles {
        if !valid_branch(&role.branch) {
            return Err(invalid(format!(
                "역할 {id}의 브랜치 `{}`는 git 브랜치 이름이 아닙니다.",
                role.branch
            )));
        }
        if !branches.insert(role.branch.as_str()) {
            return Err(invalid(format!(
                "역할 {id}의 브랜치 {}가 다른 역할과 겹칩니다.",
                role.branch
            )));
        }
    }
    for kind in [RoleKind::Design, RoleKind::Coordinator, RoleKind::Tester] {
        if raw.roles.values().filter(|r| r.kind == kind).count() > 1 {
            return Err(invalid(format!(
                "kind = \"{kind}\"인 역할이 둘 이상입니다."
            )));
        }
    }
    if raw.mode == Mode::Dev {
        match &raw.primary_role {
            None => return Err(invalid("dev 모드에는 primary_role이 필요합니다.".into())),
            Some(role) if !raw.roles.contains_key(role) => {
                return Err(invalid(format!(
                    "primary_role {role}은 등록된 역할이 아닙니다."
                )));
            }
            Some(_) => {}
        }
        if raw.primary_branch.as_deref().is_none_or(str::is_empty) {
            return Err(invalid("dev 모드에는 primary_branch가 필요합니다.".into()));
        }
    }
    // 이 값들은 git의 인자로 간다. 커밋되는 파일이라 worker가 고칠 수 있다
    for (name, branch) in [
        ("[git].base", Some(&raw.git.base)),
        ("primary_branch", raw.primary_branch.as_ref()),
    ] {
        if let Some(branch) = branch.filter(|b| !valid_branch(b)) {
            return Err(invalid(format!(
                "{name} `{branch}`는 git 브랜치 이름이 아닙니다."
            )));
        }
    }
    if raw.routing == Routing::Split {
        let design = raw
            .roles
            .iter()
            .find(|(_, r)| r.kind == RoleKind::Design)
            .map(|(id, _)| id);
        match &raw.tech_plan_role {
            None => {
                return Err(invalid(
                    "routing = \"split\"에는 tech_plan_role이 필요합니다.".into(),
                ));
            }
            Some(role) if !raw.roles.contains_key(role) => {
                return Err(invalid(format!(
                    "tech_plan_role {role}은 등록된 역할이 아닙니다."
                )));
            }
            Some(role) if Some(role) == design => {
                return Err(invalid(format!(
                    "tech_plan_role {role}은 design 역할과 달라야 합니다."
                )));
            }
            Some(_) => {}
        }
    }
    if raw.git.remote.as_deref() == Some("") {
        return Err(invalid(
            "[git].remote가 빈 문자열입니다. 로컬 전용이면 키를 지웁니다.".into(),
        ));
    }
    if let Some(remote) = raw.git.remote.as_ref().filter(|r| !valid_remote(r)) {
        return Err(invalid(format!(
            "[git].remote `{remote}`는 원격 이름이 아닙니다. 영문·숫자로 시작하고 영문·숫자·`._-/`만 씁니다(URL과 경로는 쓸 수 없습니다)."
        )));
    }
    for (slot, list) in &raw.models {
        let known =
            slot == REVIEWER_SLOT || RoleId::new(slot).is_ok_and(|id| raw.roles.contains_key(&id));
        if !known {
            return Err(invalid(format!(
                "[models].{slot}는 등록된 역할도 `{REVIEWER_SLOT}`도 아닙니다."
            )));
        }
        for c in list {
            if host_of_agent(&c.agent).is_none() {
                return Err(invalid(format!(
                    "[models].{slot}의 agent `{}`를 모릅니다. claude·codex·grok·antigravity 중 하나입니다.",
                    c.agent
                )));
            }
            if c.model.trim().is_empty() || c.effort.trim().is_empty() {
                return Err(invalid(format!(
                    "[models].{slot}의 후보에 model이나 effort가 비었습니다."
                )));
            }
        }
    }
    raw.wiki.check().map_err(invalid)?;
    Ok(Config {
        schema: raw.schema,
        applied_version: raw.applied_version,
        evidence_since: raw.evidence_since,
        mode: raw.mode,
        primary_role: raw.primary_role,
        primary_branch: raw.primary_branch,
        routing: raw.routing,
        tech_plan_role: raw.tech_plan_role,
        test_level: raw.test_level,
        test_browser: raw.test.browser,
        lint_slots: raw.test.lint_slots.unwrap_or(1).max(1),
        parallel: raw.parallel,
        base: raw.git.base,
        remote: raw.git.remote,
        push_role_branch: raw.git.push_role_branch,
        relay: raw.decision.relay,
        notify: raw.decision.notify,
        auto_merge_on_accept: raw.integration.auto_merge_on_accept,
        integration_setup: raw.integration.setup,
        take_next: raw.integration.take_next,
        shared_docs: raw.integration.shared_docs,
        rsi: raw.rsi,
        wiki: raw.wiki,
        approval: raw.approval,
        require_deliverables: raw.deliverables.require,
        roles: raw.roles,
        review: raw.review,
        code: raw.code,
        wait: raw.wait,
        models: raw.models,
    })
}

/// 새 레포의 `test_level` 기본값(설계 10.6절). 기준 시점에 설정이 없을 때도 이 값을 쓴다.
pub const DEFAULT_TEST_LEVEL: TestLevel = TestLevel::Lite;

/// 기준 시점(merge-base 커밋)의 검사 기준을 고른다(설계 6.1.1절). `parsed`는 그 커밋의 `fullops.toml`을 해석한 결과이고
/// 파일이 없으면 `None`이다. 없으면 내장 기본값, 읽히지 않거나 검증을 어기면 내장 기본값과 `fell_back = true`다.
/// TOML 글을 받는 `baseline(toml_text)`는 `fullops-store`에 있다(core는 `toml`을 쓰지 않는다).
pub fn baseline(parsed: Option<Result<Config, PolicyError>>) -> Baseline {
    match parsed {
        Some(Ok(config)) => Baseline {
            review: config.review,
            code: config.code,
            test_level: config.test_level,
            require_deliverables: config.require_deliverables,
            fell_back: false,
        },
        other => Baseline {
            review: ReviewPolicy::default(),
            code: CodeDef::default(),
            test_level: DEFAULT_TEST_LEVEL,
            require_deliverables: false,
            fell_back: other.is_some(),
        },
    }
}

/// 세션이 시작한 뒤 모드가 바뀌었으면 정책 오류다(설계 7.8절).
pub fn mode_changed(config: &Config, at_start: &ModeTuple) -> Option<PolicyError> {
    (config.mode_tuple() != *at_start).then(|| PolicyError {
        kind: PolicyKind::ModeChanged,
        detail: "세션이 시작한 뒤 fullops.toml의 mode·primary_role·primary_branch가 바뀌었습니다."
            .into(),
    })
}

/// 버전 글의 (major, minor, patch). 숫자가 아닌 글자에서 끊고 빠진 자리는 0이다.
pub fn version_triple(version: &str) -> (u64, u64, u64) {
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok());
    let mut next = || parts.next().unwrap_or(0);
    (next(), next(), next())
}

/// 마지막 필수 적용이 생긴 판. `fullops upgrade`의 표와 같아야 한다(그쪽 시험이 본다).
pub const LAST_REQUIRED_APPLY: &str = "2.2.2";

/// 레포의 `applied_version`이 설치 판과 달라 `fullops upgrade`를 알릴지.
/// 같은 minor 안의 패치 차이는 남은 필수 적용이 없으면 알리지 않는다. 패치 릴리스마다 적용 커밋을 만들지 않게 한다.
pub fn applied_lags(applied: &str, installed: &str) -> bool {
    let (a, i) = (version_triple(applied), version_triple(installed));
    (a.0, a.1) != (i.0, i.1) || a < version_triple(LAST_REQUIRED_APPLY)
}

/// 코드 파일인가(설계 8.11절 5번). 확장자가 목록에 있고 `exclude`에 안 맞는다.
pub fn is_code(path: &str, code: &CodeDef, exclude: &globset::GlobSet) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let Some(dot) = name.rfind('.') else {
        return false;
    };
    let ext = &name[dot..];
    code.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) && !exclude.is_match(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiki_config_is_checked() {
        let with = |wiki: serde_json::Value| {
            let raw = serde_json::json!({
                "schema": SCHEMA, "applied_version": "2.9.0", "mode": "coor", "routing": "legacy",
                "test_level": "lite", "parallel": "read", "git": { "base": "main" }, "wiki": wiki,
            });
            validate(serde_json::from_value(raw).unwrap())
        };
        let ok =
            with(serde_json::json!({ "servers": ["myknows"], "search": "wiki_search" })).unwrap();
        assert_eq!(ok.wiki.servers, ["myknows"]);
        assert!(with(serde_json::json!({})).unwrap().wiki.is_off());
        // search가 없거나, servers 없이 도구만 적었거나, 안내에 찍힐 이름에 다른 글자가 섞이면 거절한다
        assert!(with(serde_json::json!({ "servers": ["myknows"] })).is_err());
        assert!(with(serde_json::json!({ "search": "wiki_search" })).is_err());
        assert!(with(serde_json::json!({ "servers": ["my wiki"], "search": "s" })).is_err());
    }

    #[test]
    fn patch_difference_within_minor_is_not_lag() {
        assert!(!applied_lags("2.9.0", "2.9.2"));
        assert!(!applied_lags("2.9.3", "2.9.2"));
        assert!(!applied_lags("2.9.1", "2.9.1"));
        assert!(applied_lags("2.8.4", "2.9.0"));
        assert!(applied_lags("2.10.0", "2.9.9"));
        assert!(applied_lags("3.9.0", "2.9.0"));
        // 필수 적용이 남은 판은 같은 minor여도 알린다
        assert!(applied_lags("2.2.1", "2.2.5"));
    }

    // R2-1: fullops.toml의 원격과 브랜치는 git의 인자로 간다. 옵션·URL·경로로 읽힐 값은 받지 않는다
    #[test]
    fn remote_and_branch_names_cannot_be_options_urls_or_paths() {
        for name in ["origin", "up-stream", "team/fork", "a.b_c"] {
            assert!(valid_remote(name), "{name}");
        }
        for name in [
            "",
            "-u",
            "--upload-pack=touch x",
            "ext::sh -c touch% x",
            "https://example.com/a.git",
            "git@example.com:a.git",
            "../planted.git",
            "./planted.git",
            "/abs/planted.git",
            "a//b",
            "a/",
            "C:\\planted.git",
            "원격",
        ] {
            assert!(!valid_remote(name), "{name}");
        }
        for name in ["main", "fullops/dev", "release-1.2", "기능/결제", "+main"] {
            assert!(valid_branch(name), "{name}");
        }
        for name in [
            "",
            "-main",
            "--upload-pack=touch x",
            "a..b",
            "a b",
            "a:b",
            "a~1",
            "a^",
            "a?",
            "a*",
            "a[b",
            "a\\b",
            "/main",
            "main/",
            "a//b",
            ".hidden",
            "a/.b",
            "a.lock",
            "main.",
            "@",
            "a@{1}",
            "a\nb",
        ] {
            assert!(!valid_branch(name), "{name:?}");
        }
    }
}
