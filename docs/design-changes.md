# 설계 개정 기록 (2026-11-14)

- 대상: `docs/design.md`.
- 반영한 것: (1) 계약 확인 결과 `docs/contracts/design-delta.md`(Claude Code 2.1.323, Codex 0.163.0, Orca 1.4.256). (2) 레포 주인의 결정(2026-11-13~14): 이름과 버전 확정, 이슈 자동 모드 미룸 확정, Jev 탐색을 v1에, 의존 플러그인·스킬 설치를 v1에, 네 호스트(Claude Code·Codex·grok·agy) 모두에 설치, 그 밖의 버리는 기능 확정. (3) 마무리 개정(같은 날): grok·agy 계약 확인 결과 `docs/contracts/hosts-delta.md`, 뼈대 담당이 보고한 설계 빈틈 48건, 모션그래픽 스킬 `fullops-motion`의 포함, 병렬 진행 방침(레포 주인의 새 요구). (4) 동결 전 점검(같은 날): 다른 모델이 동결 직전의 설계와 뼈대를 함께 점검해 낸 지적 16건과, 뼈대 담당이 `docs/formats.md`에 †로 남긴 두 번째 빈틈 20건. 설계와 뼈대를 함께 고쳤다(6절).
- 읽는 순서: 뼈대(묶음 A) 담당은 0절과 `docs/design.md`만 보고 고치면 된다. 0절은 앞 개정과 마무리 개정을 합친 완전한 목록이다. 1절은 앞 개정의 절 번호 순 목록, 2절은 계약 확인(`design-delta.md`)이 "결정 필요"로 남긴 것을 어떻게 정했는지, 4절은 개정본을 다른 모델이 점검해 낸 지적 19건의 처리다. 5절이 마무리 개정이고 6절이 동결 전 점검 반영이다. 6절이 바꾼 타입·시그니처·형식은 0절의 표에도 넣었다(0절은 여전히 완전한 목록이다). 1~4절의 서술 가운데 마무리 개정이 뒤집은 것(agy에 hook이 없다, `host_for(arg, raw)`, `subagent_level`, `status.json`은 그대로다, `~/.fullops/package/<버전>`이 통합 패키지의 사본이다)은 0절과 5절이 정본이다.
- 표기: "절"은 `docs/design.md`의 절 번호다.
- 7절은 여덟 구현 묶음이 설계의 빈 곳을 정한 것을, 한 브랜치에 합친 뒤의 코드와 대조해 옮겨 적은 기록이다(문서 담당). 0~6절은 뼈대 동결 전의 개정이고 7절은 그 뒤의 것이다.

## 0. 뼈대가 따라 바꿔야 하는 것

뼈대(커밋 `1b87273`)는 개정 전 설계로 만들어졌다. 그 뒤의 개정 전부(앞 개정 + 마무리 개정)에서 타입·trait·상태 형식·규칙 표·CLI 표면·파일 자리 가운데 바뀐 것을 모두 적는다. 여기에 없는 것은 그대로다. "절"은 `docs/design.md`의 절 번호다. 뼈대가 임시로 정했고 설계가 그대로 받아들인 것은 0.8절에 모았다(고칠 것이 없다).

### 0.1 타입 (5절, 6절, 7.2절, 7.4절, 7.5절, 10.2절)

| 타입 | 바뀐 내용 | 절 |
|---|---|---|
| `HostId` (새로) | `enum HostId { Claude, Codex, Grok, Agy }`. 문자열 `claude`·`codex`·`grok`·`agy`. 뼈대의 `HostKind`를 이 타입으로 바꾼다 | 5 |
| `SubagentLevel` → `Parallel` | `enum Parallel { Off, Read, On, Ultra }`. 문자열 `off`·`read`·`on`·`ultra`. `SubagentLevel`은 지운다 | 5, 8.15 |
| `Config` | `subagent_level: SubagentLevel` → `parallel: Parallel` | 5, 6.1.1 |
| `Actor` | 필드 `sub: bool` 추가(묶인 dispatch가 하위 배정이다). `resolve_actor`가 `state.json`의 `sub_of`로 채운다 | 5, 7.3 |
| `Caps` | 필드 아홉: `stop_failure`, `background_wake`, `prompt_event`, `context_at_start`, `context_at_prompt`, `user_warn`, `subagent_tool: &'static str`, `workflow`, `orca_agent: &'static str`. 자리는 `model/hook.rs`. 값은 7.2절의 능력 표 | 5, 7.2 |
| `Route` | 필드 `requires_packet: bool` 추가. serde 기본값 `false` | 5, 6.1.4 |
| `PacketCategory`, `PacketCheck`, `Packet`, `PacketOutcomes` (새로) | 6.1.5절의 필드 그대로. `PacketCheck`는 `Delivery`·`Completion` | 5, 6.1.5, 8.14 |
| `Deps` (새로) | 10.7절의 `deps.toml` 필드 그대로. 자리는 `model` | 5, 10.7 |
| `PlanRow.role` | 담당 칸의 토큰을 소문자로 바꾼 뒤 `RoleId` 문법을 본다(뼈대는 바꾸지 않고 `None`으로 뒀다) | 5, 6.1.2 |
| `FmValue`, `FrontMatter` (새로) | `enum FmValue { Text(String), List(Vec<String>), Map(BTreeMap<String, String>) }`, `struct FrontMatter { fields: Vec<(String, FmValue)> }` | 6.1.3 |
| `HookInput.source` | 어휘는 `startup`·`clear`·`resume`·`compact`·`fork`. 어댑터가 호스트의 값을 이 어휘로 옮긴다(grok의 `new` → `startup`, `load` → `resume`. agy는 항상 `startup`) | 7.2 |
| `HookInput.prompt` | agy는 모든 이벤트의 `lastUserInput`을 넣는다 | 7.2 |
| `HookInput.stop_reason` | 유지한다. 정상 종료는 `None` 또는 `"end_turn"`. agy의 `NO_TOOL_CALL`은 어댑터가 `end_turn`으로 옮긴다 | 7.2 |
| `HookInput.error` | 뜻이 바뀐다: 오류 **종류 이름**(`rate_limit` 등. agy는 `"error"`) | 7.2 |
| `HookInput.error_details`, `agent_id` (새로) | 둘 다 `Option<String>`. `error_details`는 오류 글의 앞 300자. `agent_id`는 읽기만 한다 | 7.2 |
| `ToolCall` | 필드를 설계가 정했다: `name`, `kind`, `command`, `file_path`, `content`, `edits: Vec<EditOp>`, `text`, `truncated: bool`. `EditOp { old, new, replace_all }`. 뼈대의 구조체에 `truncated`를 더하고 `edits`의 원소 타입을 맞춘다 | 7.2 |
| `ToolKind` | `Shell(Dialect)`·`Write`·`Edit`·`Patch`·`SubAgent`·`Workflow`·`Other`. `Workflow`가 새로 생겼다 | 7.2 |
| `Intent::OrcaTaskCreate { spec }` | 타입은 그대로. `--spec-file`이면 `Known::Unknown` | 7.4 |
| `Rule` | `message: MsgId`(뼈대의 `messages::MsgId` 그대로). `escape: &'static str` → `escapes: &'static [(&'static str, &'static str)]`(경우, 탈출구). `origin` 유지 | 7.5 |
| `Finding::Hit` | 필드 `case: &'static str`와 `always: bool` 추가 | 7.5 |
| `Strength` | `Context`·`Effect`·`Deny`·`BlockOnce`·`BlockAlways`. 뼈대가 더한 `Warn`은 지운다(P-03이 `Context`가 됐다) | 7.5 |
| `Effect` | 변형 `SetPromptFp(String)` 추가 | 7.5, 10.2 |
| `TurnKind` | 변형 `Subagent`·`Workflow` 추가. 문자열 `subagent`·`workflow` | 6.2.2 |
| 모르는 필드 보존용 타입 | 뼈대의 `Json` enum과 `Extra`를 `serde_json::Value`의 맵(`BTreeMap<String, Value>`)으로 바꾼다. core가 `serde_json`을 쓰게 됐다 | 5, 10.1 |
| `Derived` (새로) | `struct Derived { ready: Option<Vec<TaskKey>>, landing: BTreeMap<String, Landing>, metrics: Option<Metrics> }`. `update_state`의 인자 | 6.2.3, 10.2 |
| `Metrics` | 필드 `at`, `subagent_calls`, `workflow_runs`, `sub_dispatches` 추가 | 6.2.3, 6.7 |
| `Baseline` (새로) | `{ review, code, test_level, fell_back: bool }`. `baseline`의 반환 | 6.1.1 |
| `BriefAt` (새로) | `enum BriefAt<'a> { Session, Spec { command: &'a str, key: &'a TaskKey, sub: bool } }`. `parallel_brief`의 인자. `Spec`의 값은 spec에 적는 실행 명령, 과제 키, 하위 배정인가다(6절) | 8.5, 8.15 |
| `StatusPending` | 필드 `id: MessageId` 추가(그 completion의 ID. 유도값 `landing`을 잇는 키다. 6절) | 6.2.3 |
| `StartRequest` | `{ run, spec, worktree, target: StartTarget, ready_timeout, request }`. `task` 필드 없음 | 10.2 |
| `StartTarget`, `StartOutcome`, `StartFailure` (새로), `Started` | 10.2절 그대로. `Started.terminal`이 `Option<String>` | 10.2 |
| `CheckMode`, `CheckResult` (새로) | `Peek`·`Consume`·`PeekWait { types, timeout }`·`AckLegacy(String)`. `{ messages, delivery_id, timed_out }` | 10.2 |
| `OrcaMessage` | `{ id, kind, from, subject, body, task_id, dispatch_id, outcome }`. `run_id`와 전달 ID 필드 없음 | 10.2 |
| `WorkerView` | `{ dispatch, state, stage: Option, outcome: Option, liveness(첫 낱말), terminal: Option }`와 `settled()` | 10.2 |
| `Question`, `QuestionKind`, `Answer`, `Judged`, `Usage`, `JudgeError` (새로) | 10.2절 그대로 | 10.2 |
| `Plan`, `Step`, `InstallStage` (새로) | 10.2절 그대로. 설치 계획 | 10.2, 10.3 |
| `StepKind` (새로) | `MarketAdd`·`MarketUpdate`·`PluginInstall`·`SelfInstall`·`SkillInstall`·`Assemble`·`HookFile` | 10.2 |
| `DepsState`, `HostInstall`, `DepsError` (새로) | 10.2절 그대로 | 10.2, 10.3 |
| `TreeEntry`, `NameStatus` (새로) | `TreeEntry { mode, kind, oid, path }`. `NameStatus { status: char, path, old_path: Option<String> }` | 10.2 |
| `DeliverableRow`, `AckBy`, `MessageNote`, `SkillText` (새로) | 10.2절 그대로 | 8.6, 10.2 |
| `Scope`, `IndexEntry`, `Signal`, `Decision`, `FindResult`, `ContextResult`, `PacketInput`, `PacketDecision`, `Source`, `SourceBasis` (새로) | 10.2절 그대로. 탐색 | 6.1.5, 6.3, 10.2 |

### 0.2 trait과 함수 시그니처 (7.2절, 10.2절)

| 대상 | 뼈대에 있는 것 | 바뀐 뒤 |
|---|---|---|
| `Host` trait | `decode`, `encode`, `caps`, `tool_kind`, `kind` | `fn id(&self) -> HostId`, `fn decode(&self, raw: &[u8], event_arg: Option<&str>) -> Result<HookInput, DecodeError>`, `fn encode(&self, event: EventKind, v: &Verdict) -> String`, `fn pass(&self, event_arg: Option<&str>) -> &'static str`, `fn caps(&self) -> Caps`. `tool_kind`와 `kind`는 지운다(도구 대응은 `decode`가 `ToolCall`로 옮긴다). 구현이 넷: `host_claude`, `host_codex`, `host_grok`, `host_agy`. 뼈대는 네 어댑터의 `pass`를 완성본으로 둔다(agy: `PreToolUse` → `{"decision":"ask"}`, `Stop` → `{"decision":""}`, 그 밖과 다른 호스트는 `{}`) |
| `host_for` (새로) | - | `fn host_for(arg: &str) -> Option<Box<dyn Host>>`. 인자만 본다(앞 개정의 `host_for(arg, raw)`와 입력 모양 판별은 없앴다) |
| `caps_of`, `host_of_agent` (새로) | - | `fn caps_of(host: HostId) -> Caps`, `fn host_of_agent(orca_agent: &str) -> Option<HostId>`. `model/hook.rs`. 완성본 |
| `parallel_brief` (새로) | - | `fn parallel_brief(parallel: Parallel, host: Option<HostId>, at: BriefAt) -> String`. `messages/mod.rs`. 8.15절의 고정 문구. 완성본. `Spec`이고 `sub`가 거짓이면 `on`·`ultra`의 문장 끝에 하위 배정 문장을 붙이고 `command`와 `key`를 채운다(6절) |
| `spec_command` (새로) | - | `fn spec_command(host: Option<HostId>, fixed_bin: &str) -> String`. `messages/mod.rs`. spec에 적는 실행 명령. `claude`면 `fullops`, 그 밖이면 `fixed_bin`(공백이 있으면 큰따옴표). 완성본(6절) |
| `State::sub_open` (새로) | - | `fn sub_open(&self, parent: &DispatchId) -> bool`. `model/state.rs`. 6.6절 "하위 작업 남음". X-01·X-03과 R-11이 함께 쓴다. 완성본(6절) |
| `fullops-store::fixed_bin` (새로) | - | `fn fixed_bin() -> Option<PathBuf>`. 고정 위치 실행본 `~/.fullops/bin/fullops[.exe]`. 완성본(6절) |
| `Facts` | - | `fn host(&self) -> HostId`, `fn caps(&self) -> Caps`, `fn session_handle(&self) -> Option<String>`, `fn user_skill(&mut self, name: &str) -> Known<Option<SkillText>>` 추가 |
| `resolve_actor` | 7.3절 1·2번 뒤 4~6번으로 좌석을 정한다 | 1·2번 뒤 **3~6번**으로 정한다(dispatch가 묶인 리뷰어가 `Reviewer`가 된다). `Actor.sub`를 채운다 |
| `baseline` (새로) | `parse_config`만 있다 | 함수 둘이다. `fullops-store::baseline(toml_text: Option<&str>) -> Baseline`이 글을 `parse_config`로 해석해 `fullops-core::config::baseline(parsed: Option<Result<Config, PolicyError>>) -> Baseline`에 넘긴다(core는 `toml`을 쓰지 않는다). 글이 없으면 내장 기본값과 `fell_back = false`, 읽히지 않거나 검증을 어기면 내장 기본값과 `fell_back = true`. 완성본(6절) |
| `update_state` | `update_state(repo, wait, lead_plan: Option<&Plan>, f)` | `update_state(repo, wait, derived: Option<&Derived>, f)`. `status.json`은 6.2.3절의 두 갈래로 만든다: state에서 나오는 부분은 매번, 유도값(`ready`·`landing`·`metrics`)은 넘겨받은 것만 바꾸고 나머지는 이전 값을 잇는다. 잠금 안에서 `turns.jsonl`·`archive.jsonl`을 읽지 않는다 |
| `read_plan` | `read_plan(repo, template)` | 그대로(설계가 뼈대를 따랐다) |
| `archive_keys` | 줄 전체를 타입으로 푼다 | 줄마다 `key`와 `landed_at`만 뽑는 줄 훑기 |
| `Orca::run_create` | `fn run_create(&self)` | `fn run_create(&self, objective: &str)` |
| `Orca::worker_start` | `-> Result<Started, ExtError>` | `-> Result<StartOutcome, ExtError>` |
| `Orca::check` | `check(&self, run: &RunId, peek: bool, wait: Option<Duration>) -> Result<Vec<OrcaMessage>, ExtError>` | `check(&self, run: Option<&RunId>, mode: CheckMode) -> Result<CheckResult, ExtError>` |
| `Orca::ack` | 있음 | **삭제** |
| `OrcaCli` | 빈 골격 | **메서드 전부를 완성본으로**(9.2절의 응답 해석. `scenarios/fixtures/orca/`로 시험한다) |
| `Judge::ask` | `-> Result<Vec<Answer>, JudgeError>` | `-> Result<Judged, JudgeError>`. `JevCurl`의 임시 구현은 `Err(JudgeError::Offline)` |
| `Git` | 읽기 8개, 쓰기 10개 | `ls_tree(rev)`, `blob_prefixes(oids, max)`, `grep_files(rev, literals)`, `name_status(from, to)`, `diff_u0(from, to)` 추가 |
| `GitCli` | 빈 골격 | **메서드 전부를 완성본으로**(9.1절의 환경 변수·제한 시간. 임시 레포로 시험한다) |
| `record_completion` | `record_completion(state, msg, resolve, branch_tip) -> CompletionNote` | 이름과 시그니처 변경: `record_message(state, run: &RunId, msg, resolve, branch_tip) -> MessageNote`. 모든 종류의 메시지를 받는다. 자리는 `flow.rs`(C가 채운다) |
| `orca_effort` (새로) | - | `fn orca_effort(tuple: &ModelTuple, parallel: Parallel, new_terminal: bool) -> String`. `flow.rs`. 임시 구현은 tuple의 `effort`(C가 채운다) |
| `metrics` | `flow.rs`의 빈 골격 | 그대로 두되 10.2절 끝의 표에 올랐다(C 구현, E의 `merge`가 부른다). 임시 구현은 모든 값 0 |
| `fullops-core::explore` (새로) | - | `instruction_sha256`, `source_sha256(text, is_instruction)`, `sendable_path`, `sendable_text`, `index_entry`, `batches`, `triage`, `packet_source_paths`, `build_packet`, `check_packet`. `check_packet`의 임시 구현은 "항상 빈 목록" |
| `rebuild_packet` (새로) | - | `fullops::cmd::packet`의 `fn rebuild_packet(repo, key, role, extra_seeds: &[String]) -> Result<Option<PathBuf>, Refusal>`. 임시 구현은 "항상 `Ok(None)`" |
| `parse_packet`, `parse_packet_outcomes`, `orca_wakes`, `ack_by` (새로) | - | `fullops-core::model`. 10.2절의 시그니처. 완성본 |
| `header_summary`, `lint_excludes`, `parse_deliverable_index` (새로 드러냄) | - | `fullops-core::lint_rules`. 10.2절의 시그니처. 임시 구현은 각각 빈 글, 빈 `GlobSet`, 빈 목록 |
| `fullops-core::deps` (새로) | - | `install_plan(deps, hosts, registered, package_dir) -> Plan`(임시 구현은 빈 `Plan`), `grok_hook_json(fullops_bin: &Path) -> String`, 데이터 `HOST_COMMANDS`. F가 채운다 |
| `fullops-store` | - | `read_packet`, `read_packet_outcomes`, `write_explore_result`, `update_index`, `load_deps(plugin_root, builtin)`(오류는 `DepsError`. `builtin`은 내장 사본의 글이다. 6절), `read_deps_state`, `write_deps_state` 추가. 세션 파일은 모르는 필드를 보존한다 |
| `fullops-ext::hosts` (새로) | - | `host_available`, `host_version`, `host_marketplaces`, `host_plugins`, `skill_roots`, `run_step`. `skill_roots`는 9.5절 표대로 완성본(agy의 세 폴더 포함) |
| `fullops::assets` (새로) | - | `crates/fullops/src/assets.rs`. 상수 `PLANS_MD`, `HANDOVER_TEMPLATE`, `LINT_JSON`, `DELIVERABLES_README`와 그 원본 파일 넷(`crates/fullops/assets/repo/` 아래. 10.1절의 표) |
| `fullops-testkit::ScriptJudge` (새로) | - | 각본 파일의 답을 돌려주는 `Judge` 구현. J가 C의 `JevCurl` 전에 쓴다 |

### 0.3 상태와 파일 형식 (6절)

| 파일 | 바뀐 내용 | 절 |
|---|---|---|
| `fullops.toml` | `subagent_level` → `parallel`(`off`·`read`·`on`·`ultra`). 필수 키 목록을 설계가 정했다(뼈대의 목록에서 `subagent_level`을 `parallel`로 바꾼 것과 같다). 검증 추가: `tech_plan_role`이 등록 역할이고 design 역할과 다르다, `remote`가 빈 문자열이 아니다 | 6.1.1 |
| `PLANS.md` 해석 | 담당 칸을 소문자로 바꿔 읽는다. `선행:` 토큰 끝의 `.`·`)`·`）`를 뗀다(뼈대는 마침표만). 코드 펜스 안의 줄은 읽지 않는다(뼈대는 읽는다). 열 우선순위(키·상태·목표·담당·원천), `\|`는 글자, 짝이 맞는 닫는 괄호는 뼈대 그대로다 | 6.1.2 |
| front matter | 읽는 문법을 1.24.0의 `deliverables.py`와 같게 바꾼다: 이름 문법, 공백 뒤 `#` 주석, 양끝 따옴표 떼기, `"…"`는 JSON 문자열, `[…]`는 목록(JSON 배열 또는 쉼표 나눔), `{…}`는 JSON 객체, BOM 떼기. 쓰는 규칙(JSON으로 감싸는 조건)도 같다. 뼈대의 "값은 줄 끝까지" 파서를 고친다 | 6.1.3 |
| 인박스 front matter | `subagent_level` → `parallel`. 인박스 전용 필드 열 개가 문법 오류의 기준이다(뼈대 그대로, 이름만 바뀐다) | 6.1.3 |
| `routes/<KEY>.json` | `"requires_packet": false` 추가 | 6.1.4 |
| `docs/evaluations/jev/<KEY>-find.json`, `-documents-find.json`, `-context.json`, `-packet.json`, `-packet-outcomes.json`, `history/` (새로) | 6.1.5절의 필드 단위 형식. `history/`는 커밋하지 않는다(템플릿 `.gitignore`에 줄 추가) | 6.1, 6.1.5 |
| `state.json` `runs[]` | `"coordinator": "<세션 핸들>\|null"` 추가 | 6.2.1 |
| `state.json` `dispatches[]` | `"request": "req_<16진수 16자>"`, `"sub_of": "<부모 dispatch ID>\|null"`, `"brief": "<sha256 앞 16자>\|null"` 추가. 예약 기록의 `id`는 `"pending:<request>"`. `terminal`이 `null`일 수 있다 | 6.2.1 |
| `state.json` `messages[]` | `delivery`가 보통 `null`. 넣는 종류가 "heartbeat·status가 아닌 모든 종류". `acked_at`을 쓰는 곳이 넷(M-10, `hold`, `landed_at`을 쓰는 곳, `wait --ack`) | 6.2.1 |
| `archive.jsonl` | `dispatches[]`의 원소에 `"sub": bool` 추가 | 6.2.1 |
| `turns.jsonl` | `kind`에 `subagent`·`workflow` 추가. 쓰는 주체에 T-13 | 6.2.2 |
| `status.json` | 두 갈래로 만든다(0.2절의 `update_state`). `dispatches[]`에 `"sub": bool`, `metrics`에 `at`·`subagent_calls`·`workflow_runs`·`sub_dispatches`. `tasks`는 state에 하위 배정이 아닌 dispatch나 completion이 있는 키이고 `stage`는 `stage_of(key, state, 빈 집합, true)`. `pending[].landing`은 `null`일 수 있다. `pending[]`에 `id`(completion ID)를 더하고 `landing`을 그 값으로 잇는다(6절) | 6.2.3 |
| 세션 파일 | `host` 값에 `grok`·`agy`. `terminal`은 세션 핸들(`ORCA_AGENT_SESSION_ID` → `ORCA_TERMINAL_HANDLE`). `"prompt_fp": "<sha256 앞 16자>\|null"` 추가. 모르는 필드를 보존한다(뼈대는 보존하지 않는다) | 6.3 |
| 추적 줄 | `actor`에 `+sub` 접미사. `host`에 `grok`·`agy` | 6.3 |
| `<git-dir>/fullops/search/{code,documents}.json`, `search/lock` (새로) | 탐색 색인 | 6.3 |
| `~/.fullops/deps.toml`, `deps-state.json`, `skill-backups/` (새로) | 의존 목록 사본, 설치 기록, 스킬 백업 | 6.4, 10.3 |
| `~/.fullops/package/<버전>/grok/`, `~/.fullops/package/<버전>/agy/` (새로) | `install`이 조립한 grok 패키지와 agy 패키지(앞 개정의 "통합 패키지의 사본"을 대신한다) | 6.4, 10.3 |
| `<GROK_HOME 또는 ~/.grok>/hooks/fullops.json` (새로, 호스트 쪽) | grok의 hook 등록 파일. `install`이 쓰고 `install --remove-hooks`가 지운다 | 6.4, 10.4 |
| `~/.fullops/install.json` | 필드는 그대로. `source`는 통합 패키지 폴더의 절대 경로 | 6.4 |
| `deps.toml` (새로, 패키지) | 10.7절의 형식. 파서는 `fullops-store::load_deps` | 10.7 |
| `scenarios/fixtures/host/agy/output/pass.pre_tool_use.json` | `{"decision":"allow"}` → `{"decision":"ask"}` | 7.2 |

### 0.4 규칙 ID (7.5절, 8절)

| ID | 바뀐 내용 | 절 |
|---|---|---|
| S-00, S-01 | `context_at_start`가 거짓인 호스트(grok)에서는 `Context` 대신 `Warn` 한 줄. S-01의 대상 `source`에 `fork` | 7.5 |
| S-02 | 세션 파일에 `host`를 쓴다 | 7.5 |
| S-04 | 조건의 비교 대상이 `install.json`의 `version`. 효과는 실행본 단계만 | 7.5, 10.3 |
| **S-06 (새로)** | SessionStart, 강도 `Context`. caveman 스킬 적용 안내 | 7.5 |
| P-01, P-03 | `Context`는 `context_at_prompt`가 참일 때만. P-03의 강도는 `Context`(뼈대의 `Warn`을 고친다) | 7.5 |
| P-02 | 분류 패턴 셋(앞 공백을 뗀 뒤 비교, `──── From:` 추가) | 7.5 |
| 프롬프트 이벤트가 없는 호스트 | 규칙 ID는 늘지 않는다. `decide`가 `prompt`의 지문이 바뀐 호출에서 P-00·P-01·P-02를 먼저 평가하고 `SetPromptFp`를 낸다 | 7.5 |
| T-00 | 통과하는 하위 명령에 `install`·`rules` 추가 | 7.5 |
| T-03, T-04 | 탈출구 문구. T-04의 "모름"에 `--spec-file` | 7.5 |
| T-08 | 조건을 병렬 방침으로 다시 정했다: (e) `off`, (f)·(g)는 `read`에서만. `on`·`ultra`에서는 걸리지 않는다. `escapes`가 경우 셋 | 7.5 |
| **T-13 (새로)** | PreToolUse, 강도 `Effect`. 대상 전부. `SubAgent`·`Workflow` 도구 호출을 `turns.jsonl`에 센다 | 7.5 |
| X-01 | 대상에서 하위 worker(`sub`)를 뺀다. `RULES`에는 `BlockOnce`로 넣고 dev 직접 작업은 `Finding::Hit.always`로 올린다(뼈대의 처리와 같다). 하위 작업 남음(`State::sub_open`)이 참이면 걸리지 않는다(6절) | 6.6, 7.5 |
| X-03 | 탈출구에 하위 worker의 길을 더했다. 하위 작업 남음이 참이면 Orca 조회 없이 걸리지 않는다(6절) | 6.6, 7.5 |
| X-05 | (b)의 조건이 "깨움 보장"(`orca_wakes`). 탈출구는 `ack_by`로 두 갈래. `background_wake`로 백그라운드·포그라운드를 가른다 | 7.5 |
| X-06 | 통합을 확인한 효과가 그 completion의 메시지에 `acked_at`도 쓴다 | 7.5 |
| F-01 | 본문이 `error`(종류)와 `error_details`의 조합. agy는 오류로 끝난 Stop에서 돈다 | 7.5 |
| **`route`의 R-01~R-05 → RT-01~RT-05** | `done`의 `R-`과 겹치지 않게 접두어를 바꿨다. `messages`의 구역 이름도 바꾼다 | 8.3 |
| D-06 | 예외: 구현 dispatch의 `terminal`이 `null`이면 터미널 비교를 하지 않는다 | 8.5 |
| D-08 | 조건의 "레벨"이 병렬 방침으로: `off` 거절, `read`는 Review·Research만, `on`·`ultra` 통과 | 8.5 |
| **D-12 (새로)** | `dispatch`의 패킷 검사. 패킷 조건이 참일 때만 | 8.5 |
| **D-13 (새로)** | 하위 배정의 조건 (a)~(d) | 8.5 |
| R-01 | 하위 worker를 거절한다 | 8.7 |
| R-08, R-09 | 묶인 dispatch가 없을 때의 둘째 길(후보에서 하위 배정을 뺀다. 6절). 좌석이 `Role`이면 본문을 낸다 | 8.7 |
| **R-10 (새로, `done`)** | `done`의 패킷 검사 | 8.7 |
| **R-11 (새로, `done`)** | 대상 dispatch(묶인 것, 없으면 R-08의 둘째 길)의 하위 작업 남음이 참이면 거절 | 8.7 |
| M-10, M-13 | 처리 표시의 범위, 출력 문구 | 8.8 |
| 리뷰 `check` 10번 (새로) | 패킷 검사 | 8.9 |
| **J-01~J-04, J-10~J-17 (새로)** | 탐색 명령의 거절과 `check_packet`의 항목 | 8.14 |

hook 규칙 표(`RULES`)는 34개가 된다: 뼈대의 32개에 S-06과 T-13을 더한다. `fullops rules --json`의 ID·이벤트·강도를 7.5절의 표와 대조하는 시험을 맞춘다. D·H·RT·R·M·J는 CLI의 거절 ID다.

### 0.5 CLI 표면 (7.1절, 8절, 10절)

| 명령 | 바뀐 내용 | 절 |
|---|---|---|
| `fullops hook` | `fullops hook <claude\|codex\|grok\|agy> [--event <이름>] [--plugin-root <경로>] [--in-place]`. 이벤트는 stdin의 `hook_event_name`, 없으면 `--event`. 통과의 글은 `Host::pass`(agy는 `decision`이 든 객체). 감시 스레드·해석 실패·panic 처리가 모두 그 글을 쓴다. 호스트 인자가 `claude`·`codex`인데 환경 변수 `GROK_HOOK_EVENT`가 있으면 `{}`만 낸다. 모르는 호스트 인자는 `{}`. 프로세스의 작업 디렉터리를 쓰지 않는다 | 7.1 |
| `fullops`(인자 없음) | stdout 빈 채로 종료 코드 0 | 7.1, 8.1 |
| 공통 규약 | 결과는 stdout, 거절·오류·알림은 stderr. `--json`의 네 형태(성공 `ok:true`, `refused`, `human`, `error{kind,message}`). 뼈대의 `{"ok":false,"error":"<글>"}`를 `error` 객체로 고친다. 거절이 여럿이면 `Refusal.exit`의 최댓값, 정책 오류는 2(뼈대 그대로). 활성 표식 예외와 정책 오류 예외 목록(뼈대 그대로) | 8.1 |
| `fullops dispatch` | `--task` **삭제**. `--brief "<글>"` 추가(하위 배정에서 필수, lead가 주면 사용법 오류). `DispatchRequest`에 `brief`와 호출자의 하위 여부가 들어간다 | 8.5, 8.15 |
| `fullops wait` | `--ack`의 값이 **메시지 ID**. `--no-wait` 추가. 반환 JSON에 `orca_wakes`, `actionable[].ack_by`·`from`·`subject` | 8.6 |
| `fullops done` | 인자는 그대로. R-01·R-08·R-09·R-10·R-11 | 8.7 |
| `fullops task recover` | 패킷 재생성과 `패킷 갱신` 커밋 | 8.4 |
| `fullops sync` | 표면은 그대로. 파일 `cmd/sync.rs`, 소유 묶음 **E**(뼈대는 C로 뒀다) | 8.8, 18.2 |
| `fullops status` | `--fetch`. 사람용 출력의 첫머리(역할, 인박스, 병렬 문구, lead 항목). `metrics`를 계산해 `status.json`에 넣는다 | 8.13 |
| `fullops find`, `context`, `packet build\|check` (새로) | 8.14절의 인자 | 8.14 |
| `fullops install` | `[--hosts …\|all] [--only runtime\|plugin\|deps]... [--dry-run] [--json]`, `--check`, `--prune`, `--rollback`, `--remove-hooks`. grok·agy는 패키지를 조립해 로컬 경로로 설치하고 grok은 hook 등록 파일을 쓴다 | 8.1, 10.3 |
| `fullops doctor` | 보는 항목에 호스트, 의존, Codex hook 신뢰, grok 폴더 신뢰, grok hook 등록, agy 패키지, 병렬 방침 | 10.6 |
| `fullops init` | `--subagent-level` → `--parallel off\|read\|on\|ultra`(기본 `on`). 관리 블록 대상에 `GEMINI.md` | 10.6 |
| `fullops migrate` | `subagent_level`을 `parallel`로 옮긴다. 관리 블록 대상에 `GEMINI.md` | 8.15, 13.2 |
| `cmd/mod.rs`의 명령 표 | `find`, `context`, `packet`을 더한다 | 8.2 |

### 0.6 워크스페이스, 파일 자리, 시험 도구 (10.1절, 12.1절, 18절)

| 대상 | 바뀐 내용 |
|---|---|
| `fullops-core` | 파일 `explore.rs`, `deps.rs` 추가. `messages.rs`를 `messages/` 폴더로 나눈다: `mod.rs`(공통 조립 함수, `MsgId`, `parallel_brief`. A)와 묶음별 빈 파일 `hook.rs`(B)·`flow.rs`(C)·`merge.rs`(E)·`lint.rs`(D)·`explore.rs`(J)·`install.rs`(F). `flow.rs`(core)는 뼈대 그대로 두고 `record_message`·`orca_effort`를 맞춘다. 쓸 수 있는 크레이트에 `serde_json`, `sha2` 추가 |
| `fullops-store` | 파일 `search.rs` 추가 |
| `fullops-ext` | 파일 `hosts.rs` 추가. `git.rs`와 `orca.rs`는 완성본이 되고 A의 파일로 남는다 |
| `fullops` | `hook/host_grok.rs`·`host_agy.rs`, `cmd/{find,context,packet}.rs`, `assets.rs`와 `assets/repo/`의 네 파일 추가. `assets/`에 `deps.toml` 내장 사본(F) |
| `plugin/` | `deps.toml`, `hosts/grok/`, `hosts/agy/` 추가(F). 배포 폴더는 통합 패키지와 디렉터리판 둘. `plugin/skills/fullops-motion/`은 K가 끝냈다 |
| `fullops-testkit` | `fake-host`(`claude`·`codex`·`grok`·`agy`·`npx` 이름), `fake-curl`, `ScriptJudge`, 임시 홈 빌더 추가. `fake-orca`는 소비형 `check`와 `--peek`의 차이, `--retry-request`를 흉내 낸다. `Setup.subagent_level` → `Setup.parallel`(기본 `on`). `Setup.host`가 `claude`·`codex`·`grok`·`agy`: 구동기가 `scenarios/fixtures/host/<호스트>/`의 입력 모양과 등록 인자(agy는 `--event`)로 hook을 부르고, 호스트마다 다른 출력 글을 `verdict` 어휘로 옮긴다. `[[step]]`의 `pending` 키(그 단계를 건너뛰고 "보류"로 적는다). 시나리오 파일의 자리는 `scenarios/<ID 소문자>.toml` |
| `docs/formats.md` | 이 절의 형식 변경을 옮겨 적고 † 표시와 10절 "열린 문제"를 0건으로 만든다 |
| `crates/fullops/src/main.rs` | `#![allow(dead_code)]`는 묶음이 합쳐진 뒤 지운다(지금은 둔다) |

### 0.7 바뀌지 않은 것

`Verdict`, `Intent`의 변형 목록, `Known`, `Refusal`, `Seat`, `Stage`·`Landing`, `TaskKey`·`RoleId`·`Sha`·`SessionId`의 문법, lint의 `result.json`·`pass.json`, 리뷰 폴더의 파일 형식, 종료 코드의 값(0~4), 잠금과 원자 교체의 방법, `discover`, `stage_of`·`ready`의 규칙(하위 배정을 건너뛰는 것만 더한다).

### 0.8 뼈대가 임시로 정했고 설계가 받아들인 것 (고칠 것 없음)

`messages::MsgId`. `WorkOutcome`. 파일 형식 타입을 `fullops_core::model`에 둔 것. `Rule.origin`의 값. `applies`로 못 나타내는 조건을 `check`가 보는 것. `Host` trait과 `DecodeError`를 `fullops/src/hook/mod.rs`에 둔 것. `seq`의 뜻. `state.json`의 `null` 허용 필드. hold의 필드 `{reason, owner, resume, at}`. 결정의 `dropped`·`repository`·`drop_reason`. 직접 작업 completion의 `id`(`direct:<sha 12자>`). Orca ID의 문법. `path_text`·`same_path`. `waiters` 파일 이름의 글자 바꾸기. `fullops.toml`의 필수 키와 오류 분류. 인박스 문법 오류의 기준. `anchor`의 `null`, 빈 세션 ID의 처리. CLI의 stderr·stdout 자리와 종료 코드 규칙, 활성 표식·정책 오류의 예외 목록, `--repo`·`--json`의 자리. `status.json` 교체 실패를 무시하는 것. `status.json`의 `version`·`mode`·`pending` 뜻. `read_plan(repo, template)`. store에 더한 함수들. ext의 타입 정의. `OrcaMessage`의 `subject`·`outcome`. 추적 줄의 어휘. `stage_of`의 시각 비교와 `key` 없는 completion. 시나리오의 키별 줄 형식, 동사 목록, `verdict` 어휘. `proc::run`의 기본 구현.


## 1. 절 번호 순 변경 목록

| 절 | 바뀌기 전 | 바뀐 뒤 | 이유 |
|---|---|---|---|
| 머리말 | 2026-11-13 작성 | 개정 일자와 근거(계약 문서, 더 읽은 원본 스크립트)를 더했다 | 개정 |
| 1 요지 2·3번 | 대기에 관한 말이 없다. hook 실행 방식에 관한 말이 없다. "도구 호출당 프로세스는 최대 1개" | 조율자를 깨우는 일은 Orca에 맡긴다. Claude Code hook은 셸 없이 직접 실행한다. 세는 것은 `fullops` 프로세스이고 호스트가 끼우는 셸은 세지 않는다 | Z1, M1 |
| 1 요지 7번 | 빼는 것에 탐색, caveman 주입, grok·agy가 있다 | 셋을 뺐다. `lint_tune`, OCR delegate 스킬, `session_cache`를 적었다 | 레포 주인의 결정 |
| 1 요지 8~10번 | 없음 | 네 호스트, 의존 목록 `deps.toml`, Jev 탐색 | 레포 주인의 결정 |
| 2.1 G4 | 실행 중 Python·Node가 필요 없다 | hook과 흐름 명령은 쓰지 않는다. `install`의 스킬 단계가 부르는 `npx`만 예외 | 의존 스킬 설치 |
| 2.3 | - | 호스트 설정(폴더 신뢰, hook 신뢰, PATH)을 대신 바꾸지 않는다 | 원본의 원칙 유지 |
| 3 (패킷 행) | v1에는 패킷이 없다 | 패킷 조건이 참일 때만 D-12·R-10·리뷰 check 10번. 옮겨 온 `requires_packet`만 예외 | 탐색을 v1에 |
| 4 | - | 호스트, 세션 핸들, 통합 패키지, 의존 목록, 탐색 결과, 탐색 패킷, 패킷 조건 | 새 개념 |
| 5 | - | `HostId`, `Route.requires_packet`, `PacketCategory`, `PacketCheck`, `Packet`, `PacketOutcomes`, `Deps`. 불변식 3번(ack 대신 소비형 check 전에 저장), 6번 보강, 7번(탐색은 추천) | Z1, 탐색, 설치 |
| 6.1 | - | 탐색 결과·패킷·처리 기록·history 행 | 탐색 |
| 6.1.4 | `requires_packet` 없음 | 필드와 옮기는 규칙 | 유지할 결정 |
| 6.1.5 | 없음 | 탐색 결과와 패킷의 형식, 지시서 지문 | 탐색 |
| 6.2.1 | `runs[]`에 `coordinator` 없음. `dispatches[]`에 `request` 없음. `delivery`는 항상 값 | 세 가지를 고쳤다. 예약 기록의 뜻. `acked_at`의 뜻 | Z1, Z3, X-05 |
| 6.3 | - | 탐색 색인. 세션 파일의 `host`·`terminal` 정의 | 탐색, 네 호스트 |
| 6.4 | - | `deps.toml`, `deps-state.json`, `skill-backups/`. Windows에서 `$HOME`을 쓰는 문자열을 두지 않는다 | 설치, M1 |
| 6.5 | - | 탐색 색인의 잠금 | 탐색 |
| 6.7 | - | 사람 턴이 부풀 수 있는 경우 | M5 |
| 7.1 | `fullops hook <claude\|codex>` | `<claude\|codex\|grok>`. 모르는 호스트·인자 없는 실행은 통과. 플러그인 루트 추론 | 네 호스트, G2 |
| 7.2 | 두 호스트 표. `stop_reason`·`error` 주석. snake_case만 | 네 호스트 표, `host_for`, grok의 camelCase, hook 없는 호스트의 한계 표, 출력을 누가 읽는가 표 | Z4, Z5, 네 호스트 |
| 7.3 2번 | `ORCA_TERMINAL_HANDLE` | 세션 핸들. 없거나 worker에 터미널이 없으면 건너뛴다 | M3 |
| 7.4 | `apply_patch` 문법(미정-M2) | 봉투·`Environment ID`·`End of File`·`@@ <문맥>`. 경로 맞추기. `--spec-file`. grok `search_replace` | M2, 네 호스트 |
| 7.5 | 0.4절 참고 | 0.4절 참고 | - |
| 7.6 | `stop_hook_active`를 Codex가 주는지 모른다 | 둘 다 준다. 그래도 턴 기준. `Warn`은 사용자만 본다. Claude Code의 여덟 번 상한 | M2 |
| 7.7 | 분량 한도 없음 | 9,000자와 줄이는 순서. lead의 대기 안내. pstack 우선 문장 | M2, 의존 설치 |
| 7.8 | - | 모르는 호스트 인자, hook 프로세스를 띄우지 못한 경우, 알림이 누구에게 가는가, 탐색 파일 파손 | G2 |
| 8.1 | - | 인자 없는 실행, hook 없는 호스트의 호출자 판정, CLI의 플러그인 루트 규칙 | 네 호스트 |
| 8.2 | - | `find`·`context`·`packet` 행. `install`·`doctor` 행을 갈랐다 | 탐색, 설치 |
| 8.3 | 9단계 | `requires_packet`을 정하는 9단계를 넣고 쓰기는 10단계 | 유지할 결정 |
| 8.4 | `task recover`가 패킷을 다시 만들지 않는다 | 다시 만든다(`rebuild_packet`). WIP 경로를 seed에 더하고 패킷 갱신 커밋을 만든다 | 탐색 |
| 8.5 | `--task`, `--spec "<글>"`, `--worktree <경로>`, 인자를 한 줄에 다 붙임, `pending:<run>:<started_at>` | `--task` 삭제. `--spec-file -`, `--worktree path:<경로>`, 새 터미널과 있는 터미널의 인자 조합, 예약 기록과 `--retry-request`, 결과 처리 표, `run-create --objective`, D-12, grok 신뢰 알림, 준비 커밋에 탐색 파일 | Z2, Z3, 탐색 |
| 8.6 | "ack하지 않고 반환 → `--ack <delivery>`" | 미리 보기 → 기록 → 소비형 check. `--ack <메시지 ID>`는 `state.json`만 쓴다. `--no-wait`. `run-use`로 다시 묶기와 깨움 판정(Orca가 깨우는 세션에서는 기다리지 않는다). 종류별 처리에 그 밖의 종류. 반환 JSON(`ack_by`, `next`) | Z1 |
| 8.7 | R-08·R-09가 묶인 dispatch를 요구한다 | R-10. 과제 키를 정하는 순서. R-08의 둘째 길과 R-09의 본문 출력(hook 없는 호스트의 worker) | 탐색, 네 호스트 |
| 8.8 | M-13 "다음: `fullops wait … --ack <delivery>`" | M-10이 처리 표시를 한다(같은 과제의 `worker_done` 전부). `hold`와 `settle`도 한다. M-13 문구 | Z1 |
| 8.9 | check 9번까지 | 10번(패킷). cleanup의 터미널 없는 worker | 탐색, M3 |
| 8.11 | `lint.json`이 없을 때의 기본값이 적혀 있지 않다 | 내장 템플릿의 `lint.json`. 제외 목록은 `lint_excludes` 하나가 만든다 | 탐색 색인과 함께 쓴다 |
| 8.14 | 없음 | 탐색 명령 전체 | 탐색 |
| 9.1 | - | 탐색이 쓰는 `ls-tree`, `grep` | 탐색 |
| 9.2 | 최소 1.4.246. 한 가지 형태. ack. `stage == "settled"` | 최소 1.4.256. 세 형태. 명령 표. 응답 해석 표. 터미널 없는 worker. `orca.exe` | M3 |
| 9.3 | `route`만 부른다 | `route`·`find`·`context`. 호출 수 상한, 검증 규칙, 오프라인 동작 | 탐색 |
| 9.5 | 없음 | 호스트 CLI와 스킬 설치 도구의 명령 표 | 설치 |
| 10.1 | - | 0.6절 참고 | - |
| 10.2 | - | 0.2절 참고 | - |
| 10.3 | Claude Code와 Codex가 고정 위치를 실행한다. `install [--prune] [--rollback]` | 호스트별 실행본 표. `install`의 세 단계와 네 호스트, `--check`, 오프라인, 설치 기록, 스킬 백업 | M1, 설치 |
| 10.4 | 패키지 셋, POSIX 셸 문자열 셋 | 통합 패키지와 디렉터리판. Claude Code는 exec form과 `onFailure: "continue"`. Codex는 `command`와 `commandWindows`. grok의 세 갈래. agy | M1, 네 호스트 |
| 10.5 | `dist/claude-marketplace`·`claude-directory`·`codex` | `dist/native`·`dist/directory`. 매니페스트와 MCP 파일을 `deps.toml`에서 만든다. 호스트 CLI의 `plugin validate` | 네 호스트 |
| 10.6 | `init`이 AGENTS·CLAUDE에 블록. `doctor` 한 문장 | `GEMINI.md` 추가. `doctor` 항목 표 | 네 호스트, 설치 |
| 10.7 | 없음 | `deps.toml`의 형식과 확정 목록 | 설치 |
| 11.1 | caveman 주입 버림 | S-06. 패킷 검사 행, grok 입력 행 | 레포 주인의 결정 |
| 11.2 | `caveman_start` 버림. `grok_trust` 버림. 탐색 스크립트 나중. `deps` 대체(설치하지 않는다) | S-06. `--check`는 v1, `--add`는 버림. 탐색은 v1. `deps`는 v1. 통합 설치기·`adapters/` 행 | 레포 주인의 결정 |
| 11.3 | GEMINI.md 제외 | 포함. 설치 대상 호스트 행, pstack 주의 행 | 네 호스트 |
| 11.4 | "v1에 패킷이 없다". grok camelCase는 잔재 | 패킷은 선택. 실험 기능 행. 신뢰 자동 변경 금지 행. grok camelCase는 살아 있는 계약 | 탐색, 네 호스트 |
| 12.1 | - | `fake-host`, `fake-curl`, 임시 홈 | 설치, 탐색 |
| 12.2 | I2~I5 | I2~I5를 고치고 H5, I6·I7, M2, O1~O3, P1~P13, Q1~Q9를 더했다 | 전부 |
| 12.3 | DF-12(caveman 없음) | DF-12를 고치고 DF-14~DF-21을 더했다 | 전부 |
| 12.4 | 실환경 점검 한 문단 | 13개 항목의 표 | 미확인 항목 |
| 12.5 | - | 탐색과 설치는 시나리오로 본다 | 검증 방식 |
| 13.2 | 옛 `requires_packet`은 사라진다. 블록은 AGENTS·CLAUDE | 옮겨진다. 탐색 기록의 처리. `GEMINI.md`. 호스트별 `fullops install` | 유지할 결정 |
| 13.4 5번 | 새 플러그인을 설치 | `fullops install`. grok·agy로 역할을 돌리는 레포는 0b 뒤에 전환 | 네 호스트 |
| 14 | - | 패널의 Node worker, 런처의 쓰임, 스킬 설치의 `npx`, 호스트 CLI | M4, 설치 |
| 15 | C3·C4의 미정 문구 | 계약 확인 결과로 고쳤다 | M1, M2 |
| 16 | M1~M9 | M1~M5를 "남은 것"으로 줄였다. M10(grok), M11(agy), M12(호스트 CLI 출력)를 더했다. 확정돼 내린 것을 적었다 | 계약 확인 |
| 17 | H2·H4·H6·H7이 기본안 | H2·H4·H6·H7 확정. H6에서 grok·agy·caveman을, H7에서 탐색을 뺐다. H3에 마켓플레이스 출처. H10(의존 목록, 확정), H11(grok·agy의 hook 범위, 열림) | 레포 주인의 결정 |
| 18.1 | - | 뼈대 산출에 새 타입·시그니처·가짜 실행 파일. 묶음 0은 끝남 | 전부 |
| 18.2 | 0, A~H | 0b(grok·agy 계약 확인)와 J(탐색)를 더했다. B·C·D·E·F·G·H의 범위와 끝났다는 확인을 고쳤다. `sync`는 C에서 E로 옮겼다. 묶음 사이에 부르는 함수는 10.2절 끝의 표가 전부다 | 전부 |
| 18.3 | 탐색이 나중 묶음 | 뺐다. 0b의 순서를 넣었다 | 레포 주인의 결정 |

## 2. "결정 필요"를 정한 것

`docs/contracts/design-delta.md`가 "결정 필요"로 남긴 것과 이 개정이 정한 답이다.

| 결정 필요 | 정한 것 | 이유 |
|---|---|---|
| Claude Code hook 문자열: shell form 유지(가)와 exec form(나) | exec form. `onFailure: "continue"`. Claude Code는 고정 위치가 아니라 플러그인 폴더의 실행본을 직접 실행한다 | Git Bash가 없는 Windows에서도 돌고 도구 호출을 막지 않는다. 셸 프로세스가 하나 줄어든다. 고정 위치의 이유는 Claude Code가 이전 버전 폴더를 14일 남겨서 없어졌다 |
| Codex 등록 파일 이름과 문자열 | `hooks/codex.json`을 두고 `.codex-plugin/plugin.json`에 `hooks`를 적는다. `command`(sh로 감싼 폴백)와 `commandWindows` | 통합 패키지에서 Claude Code의 `hooks/hooks.json`과 함께 둔다 |
| S-01을 `fork`에도 낼지 | 낸다 | 갈라진 새 세션이다 |
| Orca 최소 버전 | 1.4.256 | 계약을 확인한 버전이다 |
| `dispatch --task` | 뺀다 | Orca가 Task와 spec을 함께 받지 않는다 |
| 후속 지시를 `send --to dispatch:<id>`로 바꿀지 | T-03의 탈출구를 그 명령으로 안내한다. fullops가 감싸지 않는다. `dispatch --terminal`은 2분 창 안의 재사용용으로 남긴다 | Orca가 이미 하는 일을 겹치지 않는다 |
| `wait`와 Orca 자체 알림 가운데 무엇을 쓸지 | Orca가 깨울 수 있는 세션(Run의 `coordinator`)은 Orca에 맡기고 X-05 (b)를 통과시킨다. 그 밖의 세션만 `fullops wait`를 건다 | 폴링을 겹치면 스크립트의 소비형 check가 조율자의 메일을 가져간다 |
| ack가 없는 Orca에서 `wait --ack` | 값은 메시지 ID, 쓰는 곳은 `state.json`뿐. Orca의 읽음 표시는 미리 보기를 기록한 뒤의 소비형 check가 한다 | Orca에 없는 명령에 기대지 않는다. 기록이 먼저다 |
| `HookInput.stop_reason`을 지울지 | 남긴다 | grok이 세션 종료 Stop에 `reason: "shutdown"`을 준다(1.24.0의 사실) |
| "no longer bound" 오류 | 문구와 코드에 기대지 않는다. 실패하면 `run-use` 뒤 한 번 다시 | 코드 값이 미확인이다 |
| Orca 패널 | `trusted-worker` 플러그인. Node worker가 `status.json`을 읽는다 | 패널만으로는 파일을 읽지 못한다 |

## 3. 남은 미정과 사람 결정

- 미정(16절): M1~M5의 남은 것은 실환경 점검(12.4절의 표)으로 간다. M6·M7·M9는 그대로다. M8에 claude.ai·Cowork 제약을 더했다. M10(grok 계약), M11(agy 계약), M12(호스트 CLI의 출력과 스킬 설치 도구의 인자)는 새 항목이다. M10·M11은 묶음 0b가 맡는다.
- 사람 결정(17절): 확정은 H2, H4, H6, H7, H10이다. 열린 것은 H1, H3, H5, H8, H9, H11이다. H11(grok·agy에서 hook이 어디까지 도는가)은 0b의 결과를 보고 확정한다.

## 4. 점검 지적 반영 (2026-11-14)

개정본을 다른 모델이 점검해 낸 지적 19건이다. 문서와 근거(1.24.0의 `jev_packet.py`·`work.py`·`deps.py`·`caveman_start.py`·`lint.py`·`bin/fullops-squad.cjs`·`docs/development.md`, `docs/contracts/orca.md`)로 확인했다. 19건 모두 맞는 지적이어서 고쳤다. 두 건은 지적의 일부 서술이 사실과 달라 그 부분을 적었다.

| # | 지적 | 판정 | 고친 것 | 절 |
|---|---|---|---|---|
| 1 | 지시서가 패킷 항목이 될 때의 1.24.0 특례(필수, 지시서 지문)가 빠져 `--write-inbox` 뒤 배정이 J-12로 거절된다 | 맞다. 다만 "context를 돌린 과제는 모두"는 아니다: 개정본에서 지시서가 항목이 되는 것은 지시서가 `HEAD`에 커밋돼 지도에 든 경우(`task recover`의 재생성 등)였다. 어느 쪽이든 거절이 생긴다 | 지시서 파일을 항상 필수 항목으로 둔다. `source_sha256`은 지시서만 지시서 지문이고 만들 때와 J-12가 같은 함수(`explore::source_sha256`)를 쓴다. `check_packet`의 마지막 인자를 글을 돌려주는 `read_text`로 바꿨다. P2·P3에 `--write-inbox` 뒤 배정 통과를 더했다 | 6.1.5, 8.14, 10.2, 12.2 |
| 2 | 리뷰·조사 보고와 실패 보고의 메시지를 `merge`·`hold`가 처리 표시하지 못하는데 문구는 `merge`를 안내한다 | 맞다 | 메시지마다 `ack_by`(`merge`·`ack`)를 계산해 X-05 (a)의 문구와 `wait`의 `next`를 두 갈래로 낸다. M-10이 같은 과제의 `worker_done` 메시지 전부를 표시한다. 통합 확인(`landed_at` 기록)도 표시한다(날것 `git merge`로 통합한 보고가 같은 구멍에 빠지는 것을 함께 막았다). I4에 리뷰 보고·실패 보고·날것 병합을 더했다 | 6.2.1, 7.5, 8.6, 8.8, 12.2 |
| 3 | 패킷의 `input_sha256`에 원문과 producer의 해시가 없고, 입력이 다를 때의 동작이 없다 | 맞다 | 패킷 `options`에 `sources_sha256`·`producer_sha256`, find·context `options`에 `provider`·`cache_bypass`. "재사용과 덮어쓰기" 표와 J-04(입력이 다르고 `--force`가 없으면 거절). P13 | 6.1.5, 8.14, 12.2 |
| 4 | 지시서 지문 (4)단계가 두 갈래로 읽힌다 | 맞다 | "줄 앞 공백 0개 이상 + `-`·`*` + 공백 1개 이상 뒤의 `[x]`·`[X]`만 `[ ]`로 바꾸고 앞부분은 그대로"로 적었다 | 6.1.5 |
| 5 | 규칙이 호스트를 알 길이 없다 | 맞다 | `Facts::host() -> HostId`. Q8에 `hook claude`로 들어온 grok 입력을 더했다 | 7.7, 10.2, 12.2 |
| 6 | `wait`가 Run을 다시 묶은 뒤에도 기다려 Orca의 깨움과 겹친다 | 맞다 | 2단계에 깨움 판정을 넣었다: `orca_wakes`가 참이면 `--no-wait`와 같게 동작한다. X-05·`wait`·`dispatch`가 `orca_wakes` 하나를 쓴다. X-05 (b)의 문구, I5, DF-21 | 7.5, 8.6, 10.2, 12.2, 12.3, 16 |
| 7 | `install_plan`이 호스트 하나의 계획만 돌려줘 호스트를 가로지르는 스킬 명령을 만들 수 없다 | 맞다 | `install_plan(deps, hosts, registered, package_dir) -> Plan`. 스킬 묶음의 대상 호스트 규칙과 실패 처리 네 가지. Q2 | 10.2, 10.3, 12.2 |
| 8 | agy에 넘길 폴더와 CLI의 플러그인 루트가 정해지지 않았다 | 맞다 | `plugin` 단계가 통합 패키지를 `~/.fullops/package/<버전>/`에 복사해 그 경로를 넘긴다. CLI의 플러그인 루트 규칙(실행 파일 위치 → `install.json`의 `source` → 없음). 미정-M11에 "복사하는가 참조하는가"를 더했다 | 6.4, 8.1, 9.5, 10.3, 16 |
| 9 | hook이 없는 호스트의 worker는 `done`이 본문을 내지 않아 완료 경로가 끊긴다 | 맞다 | R-09를 "좌석이 `Role`이면 출력"으로, R-08에 "이 워크트리의 그 과제 dispatch가 하나면 그것에 `reported`"를 더했다. 인자는 늘리지 않았다. H5 | 7.2, 8.7, 12.2 |
| 10 | `task recover`의 패킷 재생성이 J의 코드에 기대는데 선언이 없고, `sync`의 파일과 소유가 흐리다 | 맞다 | `rebuild_packet`(J 구현, C 호출, 뼈대 임시 구현). `sync`는 E가 맡고 파일은 `cmd/sync.rs`다. 묶음 사이에 부르는 함수를 10.2절 끝의 표 하나로 모았다 | 8.4, 10.1, 10.2, 18.2 |
| 11 | J가 기대는 산출물 인덱스 파서, lint 제외 읽기, 바이트에서 패킷을 푸는 함수의 시그니처가 없다 | 맞다 | `parse_deliverable_index`, `lint_excludes`(D), `parse_packet`·`parse_packet_outcomes`(A). `lint.json`이 없을 때의 기본값을 "내장 템플릿의 `lint.json`"으로 적었다(1.24.0과 같다) | 8.9, 8.11, 8.14, 10.2, 18.2 |
| 12 | 이 문서 0.1·0.3에 새 타입과 새 자리가 빠졌다 | 맞다 | 0.1에 `Plan`·`DepsState`·`DepsError`·`TreeEntry`·`IndexEntry`·`Scope`·`Signal`·`Decision`·`PacketInput` 등, 0.2에 `Facts::host`, 0.3에 `history/`와 `.gitignore` 줄 | 이 문서 0절 |
| 13 | find·context·packet 파일에 뜻이 없는 필드가 있다 | 맞다 | `map_sha256`, `found_probability`, `unreadable_files`·`remaining_candidates`의 원소, `candidates[].id`, `options.sources`, `worktree_dirty`, `optional_context_paths`, `unknown[]`의 필드와 `reason` 값에 한 줄씩 | 6.1.5 |
| 14 | `task recover`가 WIP 경로를 seed에 더하지 않고, 다시 만든 파일을 누가 커밋하는지 없다 | 맞다 | WIP 커밋이 바꾼 경로를 seed에 더한다. `recover`가 `fullops: 패킷 갱신 <KEY> (<R>)` 커밋을 만든다. P12 | 8.4, 12.2 |
| 15 | `grok plugin marketplace update`에 이름이 없다 | 맞다(통합 설치기 174행) | `grok plugin marketplace update <이름>` | 9.5 |
| 16 | `Deps` 타입과 `deps.toml` 파서의 자리가 둘이다 | 맞다 | `Deps`는 `model`(A), `deps.rs`는 `HOST_COMMANDS`·`install_plan`(F), 파서는 `fullops-store::load_deps`(A) | 10.1, 18.1 |
| 17 | S-06과 9.5절이 스킬 폴더를 다르게 정의한다 | 맞다 | 목록의 정의는 `skill_roots` 하나다. S-06은 `~/.agents/skills`를 먼저 보고 그다음 `skill_roots(host)`를 본다. `claude`에서 `~/.agents/skills`를 보는 이유(본문을 가져오는 것이고 1.24.0이 그렇게 찾았다)를 적었다 | 7.5, 10.2 |
| 18 | "도구 호출당 프로세스 최대 1개"가 Codex의 `cmd.exe`와 어긋난다 | 맞다 | 세는 것은 `fullops` 프로세스이고 호스트가 끼우는 셸은 세지 않는다고 요지와 bench에 적었다 | 1, 12.4 |
| 19 | `doctor`의 Codex hook 신뢰 조건을 계산할 수 없다 | 맞다 | "`deps-state.json`에 `hosts.codex`가 있는데 `host`가 `codex`인 세션 파일이 하나도 없다" | 10.6 |

이 반영으로 뼈대가 더 바꿔야 하는 것은 0절에 합쳐 적었다. 추린 목록: `Facts::host`, `check_packet`의 마지막 인자(`read_text`), `install_plan`의 시그니처와 `Plan`·`Step`, 새 함수 `source_sha256`·`packet_source_paths`·`parse_packet`·`parse_packet_outcomes`·`orca_wakes`·`ack_by`·`rebuild_packet`·`lint_excludes`·`parse_deliverable_index`, 10.2절이 필드까지 적은 새 타입, 탐색 결과 `options`의 새 필드, `wait` 반환의 `ack_by`, 규칙 ID J-04, R-08·R-09·M-10·X-05·X-06의 문구와 효과, `cmd/sync.rs`, `~/.fullops/package/`.

## 5. 마무리 개정 (2026-11-14)

입력은 넷이다. (가) grok·agy 계약 확인 결과 `docs/contracts/hosts-delta.md`(근거 `grok.md`·`agy.md`와 fixture). (나) 뼈대 담당이 보고한 설계 빈틈 48건. (다) 모션그래픽 스킬 `fullops-motion`의 포함(이미 `plugin/skills/fullops-motion/`에 있다). (라) 병렬 진행: 레포 주인의 새 요구(2026-11-14) "rust 버전에서는 서브에이전트를 적극 활용해서 병렬작업으로 개발을 빠르게 진행하는 것도 포인트다". 뼈대가 따라 바꿀 것은 0절에 합쳐 적었다.

### 5.1 절 번호 순 변경 목록

| 절 | 바뀌기 전 | 바뀐 뒤 | 입력 |
|---|---|---|---|
| 머리말 | 계약 근거가 Claude Code·Codex·Orca | Grok Build 1.0.70, agy 1.4.8, 울트라코드의 공식 문서를 더했다 | 가, 라 |
| 1 요지 1·3·8번 | 통과는 `{}`. StopFailure는 Claude Code만. agy는 스킬과 안내 문서만 | 통과의 글은 호스트와 이벤트가 정한다. StopFailure는 Claude Code와 grok. 네 호스트 모두 hook이 돈다 | 가 |
| 1 요지 7번, 11·12번 | 빼는 것에 모션 도구 | 모션을 뺐다. 11번 병렬 진행, 12번 모션그래픽 스킬 | 다, 라 |
| 2.1 G3·G4 | 쓰기 예외 하나. 배포본 `.mjs` 0개 | agy의 세션 파일 쓰기 예외. `render.mjs` 하나는 예외 | 가, 다 |
| 2.3 | 호스트 설정을 바꾸지 않는다 | grok의 fullops 전용 hook 등록 파일 하나를 쓰고 보여 준다 | 가 |
| 3 | 리뷰·테스트 최소·표적 | 그 결정은 리뷰와 테스트에 관한 것이고 병렬 서브에이전트는 별개로 권장한다고 적었다 | 라 |
| 4 | - | 통합 패키지의 뜻, 병렬 방침, 호스트 서브에이전트, 울트라코드, 하위 배정 | 가, 라 |
| 5 | `SubagentLevel`. `Actor` 셋. `Caps` 없음 | `Parallel`, `Actor.sub`, `Caps`·`caps_of`·`host_of_agent`, Orca ID 문법, 이름과 자리(`WorkOutcome`, `MsgId`, 형식 타입은 `model`), 불변식 8번 | 나, 라 |
| 6.1.1 | `subagent_level`. 필수 키 미정 | `parallel`. 필수 키와 검증 규칙, 오류 분류, 기준 시점 설정을 못 읽을 때(`baseline`) | 나, 라 |
| 6.1.2 | 담당 칸 대소문자 그대로 | 소문자로 읽는다. 열 우선순위, 코드 펜스, `\|`, 괄호, 토큰 끝 글자 | 나 |
| 6.1.3 | "값은 줄 끝까지" | 1.24.0의 `deliverables.py`와 같은 읽기·쓰기 문법(`FmValue`). 인박스 문법 오류의 기준. `parallel` 필드 | 나, 라 |
| 6.2.1 | - | `sub_of`·`brief`, `seq`, `null` 허용 필드, hold의 형태, 결정의 값, 직접 작업 `id`, 경로 표기, archive의 `sub`와 `landed_at` | 나, 라 |
| 6.2.2 | `human`과 `machine:*` | `subagent`·`workflow` | 라 |
| 6.2.3 | 쓸 때마다 전부 다시 만든다 | 두 갈래: state에서 나오는 것은 매번, 유도값은 넘겨받은 것만. 잠금 안에서 자라는 파일을 읽지 않는다 | 나 |
| 6.3 | `host` 셋 | `agy`, `prompt_fp`, 모르는 필드 보존, `anchor`의 `null`, 추적 줄의 어휘 | 가, 나 |
| 6.4 | 통합 패키지의 사본 | 조립한 grok·agy 패키지. grok의 hook 등록 파일 | 가 |
| 6.6, 6.7, 6.8 | - | `stage_of`의 하위 배정·시각 비교, `ready`는 lead 문맥, 병렬 사용 지표, 하위 dispatch의 뒷정리 | 나, 라 |
| 7.1 | `hook <claude\|codex\|grok>`. 통과는 `{}` | `hook <claude\|codex\|grok\|agy> [--event]`. 통과의 글. `GROK_HOOK_EVENT` 겹침 막기. 작업 디렉터리를 쓰지 않는다 | 가 |
| 7.2 | 어댑터 셋, `host_for(arg, raw)`, agy는 hook 없음 | 어댑터 넷, `host_for(arg)`, `Host::pass`, `ToolCall` 필드, 입력 대응·도구 대응·능력·출력 표, 닿지 않는 곳과 대신하는 것 | 가, 나 |
| 7.3 | dispatch가 묶이면 좌석은 4~6 | 3~6(리뷰어가 `Reviewer`). `sub` | 나, 라 |
| 7.4 | 호스트별 도구 이름으로 계산 | `ToolCall`만 본다. `truncated`. 규칙 후보에 `Workflow`와 agy의 입력 변화 | 가 |
| 7.5 | `Rule.escape`, `Finding::Hit { fp, args }` | `escapes`·`case`·`always`. S·P 규칙의 능력 조건. 프롬프트 이벤트가 없는 호스트. T-08 재정의, T-13. X-01의 하위 worker 제외. StopFailure의 대상 | 가, 나, 라 |
| 7.6, 7.7, 7.8 | - | `user_warn`이 없는 호스트의 처리, agy의 턴, 병렬 문구와 하위 worker 문장, 통과의 글, CLI 예외 목록 | 가, 나, 라 |
| 8.1 | 종료 코드와 거절 출력 | 출력 자리, `--json`의 네 형태, 여러 거절의 종료 코드, 예외 목록, 옵션의 자리 | 나 |
| 8.3 | R-01~R-05 | RT-01~RT-05 | 나 |
| 8.5 | D-08은 레벨. spec에 `Subagent level` | `--brief`, D-08은 병렬 방침, D-13, 하위 배정의 단계, `orca_effort`, spec의 `Parallel`과 병렬 문장·끝 문장 | 라 |
| 8.6, 8.7 | - | 하위 배정은 completion을 만들지 않는다. R-01의 하위 worker, R-11 | 라 |
| 8.13 | `status`는 요약 | 첫머리에 역할·인박스·병렬 문구·lead 항목. `metrics` 계산. `--fetch` | 가, 나, 라 |
| 8.15 | 없음 | 병렬 진행: 방침, 수단과 기준, 안내가 닿는 자리와 문구, 울트라코드, 하위 배정, 게이트와의 관계, 한계 | 라 |
| 9.2, 9.5 | - | 쓰지 않는 Orca 인자. 호스트 CLI에 `--help`를 붙이지 않는다. grok·agy의 설치 명령, hook 등록 행 | 가, 라 |
| 10.1 | - | `model/` 하위 모듈, `flow.rs`, `messages/` 폴더, `host_agy.rs`, `cli.rs`, `assets.rs`와 네 자산 파일, `plugin/hosts/` | 가, 나 |
| 10.2 | - | `update_state(…, derived, …)`, `read_plan(repo, template)`, `Git`의 `name_status`·`diff_u0`와 그 밖의 시그니처, `parallel_brief`·`orca_effort`·`baseline`·`resolve_actor`, `StepKind`의 `Assemble`·`HookFile`, 묶음 사이 함수 표에 `GitCli`·`OrcaCli`·`proc::run`·`assets`·`JevCurl`·`metrics` | 가, 나, 라 |
| 10.3 | grok은 미정. agy에 통합 패키지의 사본을 넘긴다 | 호스트별 실행본 표에 grok·agy. 조립하는 패키지. grok의 hook 등록 파일과 `--remove-hooks`. `--check` (5) | 가 |
| 10.4 | 통합 패키지를 네 호스트가 읽는다. grok은 세 갈래 가정, agy는 hook 없음 | 통합 패키지는 Claude Code·Codex용이고 `hosts/`에 grok·agy의 재료를 싣는다. grok과 agy의 등록 행. 스킬 폴더를 통째로 복사. `plugin/skills` 자산의 lint·리뷰 취급 | 가, 다 |
| 10.5, 10.6, 10.7 | - | 네 매니페스트, hook 등록 파일 셋, MCP 파일 셋, G4 검사, 조립 패키지의 `validate`. `init --parallel`, 관리 블록의 내용, `doctor`의 세 행. `[self]`의 주석 | 가, 다, 라 |
| 11.1~11.4 | grok 입력(camelCase) 행. 모션 버림. 하위 위임 레벨 | grok·agy의 기준선과 새 처리. `render.mjs`와 `fullops-motion`은 v1. 병렬 방침으로의 컨셉 변경. 과제명 파일 병렬 배정을 되살리지 않았다는 확인 | 가, 다, 라 |
| 12.1 | TOML이 아닌 예시 | 유효한 TOML, 형식(`host`·`parallel`·`pending`), 파일 자리와 주인 | 나 |
| 12.2 | D7, O2·O3, Q1·Q2·Q8·Q9 | 고쳤다. O4·O5(agy), Q10, R1~R8(병렬)을 더했다 | 가, 다, 라 |
| 12.3 | DF-21까지 | DF-22(권장으로), DF-23(하위 배정과 R-11), DF-24(grok·agy) | 가, 라 |
| 12.4, 12.5 | 실환경 점검 13개 | 15개(12 grok, 13 agy, 14 울트라코드와 하위 배정). bench의 자라는 파일. front matter 사례 | 가, 나, 라 |
| 13.2, 13.4 | 누락 값은 `off` | `subagent_level`을 `parallel`로 옮긴다. archive의 `landed_at`. `rules/delegation.md`. grok·agy 레포의 전환 조건 | 나, 라 |
| 14 | 모션 렌더는 싣지 않는다 | `render.mjs` 행, 호스트 서브에이전트 행 | 다, 라 |
| 16 | M10·M11은 계약 전체 | 남은 것만으로 좁혔다. M13(울트라코드와 하위 배정). 0b로 확정돼 내린 것 | 가, 라 |
| 17 | H11 열림 | H11 확정. H12(병렬의 기본값과 이행), H13(grok의 hook 등록 파일). H3·H5·H6을 맞췄다 | 가, 다, 라 |
| 18 | A 뒤에 B~J, F는 스킬과 grok·agy 부분을 미룬다 | 동결 뒤 여덟 묶음이 동시에 시작한다. 파일 주인, 시나리오 주인, `pending`, A가 완성본으로 두는 것, 병렬 진행의 구현 몫 | 나, 라 |

### 5.2 `hosts-delta.md`의 N1~N8과 D1~D10

| # | 내용 | 정한 것 | 절 |
|---|---|---|---|
| N1 | agy의 입력에 이벤트 이름이 없다 | `--event` 인자. `Host::decode(raw, event_arg)` | 7.1, 7.2 |
| N2 | 통과 출력이 늘 `{}`는 아니다 | `Host::pass(event_arg)`. 인자만으로 정해져 감시 스레드와 panic 처리도 쓴다 | 7.1 |
| N3 | grok은 세션 시작·프롬프트 때 모델에게 글을 못 준다. agy에는 프롬프트 이벤트가 없다 | `Caps`의 `context_at_start`·`context_at_prompt`·`prompt_event`·`user_warn`. 규칙은 닿지 않는 안내를 만들지 않는다 | 5, 7.2, 7.5 |
| N4 | Stop의 종료 이유 | `stop_reason`을 유지한다. agy의 `NO_TOOL_CALL`은 `end_turn`으로 옮긴다 | 7.2, 7.5 |
| N5 | agy는 `workspacePaths`를 주고 작업 디렉터리가 플러그인 폴더다 | `cwd = workspacePaths[0]`. hook은 프로세스의 작업 디렉터리를 쓰지 않는다 | 7.1, 7.2 |
| N6 | agy는 `lastUserInput`을 모든 이벤트에 준다 | `HookInput.prompt`에 넣고, 지문이 바뀐 호출에서 P-00·P-01·P-02를 평가한다 | 7.5 |
| N7 | 도구 이름과 인자 이름이 다르다 | 어댑터가 `ToolCall`로 옮긴다. 7.4·7.5절은 호스트를 모른다 | 7.2, 7.4 |
| N8 | 패키지와 등록 파일이 둘 더 생긴다 | 배포 폴더는 둘 그대로이고 grok·agy의 패키지는 설치할 때 조립한다 | 10.3, 10.4 |
| D1 | grok의 hook 등록 방식 | G-나(전역 파일, exec form, 고정 위치 실행본의 절대 경로). 이유: PowerShell에서 확실히 도는 것이 exec form뿐이다 | 10.4 |
| D2 | grok의 세션 시작 안내 | `AGENTS.md` 관리 블록과 스킬이 `fullops status`를 먼저 실행하게 하고, SessionStart는 사용자에게 한 줄만 낸다 | 7.2, 7.5, 8.13 |
| D3 | agy의 PreToolUse 통과 출력 | `ask`. 권하는 쪽(`allow`)과 다르게 정했다. 이유: 확인 전에는 권한을 넓히지 않는 값을 쓰고, Orca의 agy hook이 이미 같은 값을 낸다. 확인되면 상수 하나를 바꾼다 | 7.2, 16 M11 |
| D4 | agy의 턴과 preamble 묶기 | `PreInvocation`을 등록하지 않는다(권하는 쪽과 같다). 턴은 `executionNum`이 아니라 `lastUserInput`의 지문으로 센다(권하는 쪽과 다르다). 이유: 막아 이어 갈 때 `executionNum`이 늘면 한 번 막기가 계속 막기가 된다 | 7.5, 7.6 |
| D5 | agy의 F-01 | 어댑터가 `ERROR`로 끝난 Stop을 StopFailure로 옮긴다 | 7.2, 7.5 |
| D6 | grok의 `background_wake` | 거짓으로 시작한다 | 7.2 |
| D7 | grok 폴더 신뢰 | 읽기 전용 검사와 안내만 한다 | 8.5, 10.6 |
| D8 | `--event`를 모든 호스트에 줄 것인가 | agy의 등록에만 준다. 다른 호스트는 stdin을 믿는다 | 7.1 |
| D9 | agy의 배포 경로 | 조립한 로컬 폴더로 설치한다 | 10.3 |
| D10 | 패키지 수 | 권하는 쪽(다섯)과 다르게 정했다: 배포 폴더는 통합 패키지와 디렉터리판 둘, grok·agy 패키지는 설치할 때 조립한다. 이유: 저장소의 바이너리를 한 벌로 둔다 | 10.3, 10.4 |

### 5.3 뼈대 담당이 보고한 빈틈 48건

"받음"은 뼈대가 임시로 정한 것을 설계가 그대로 적었다는 뜻이고(뼈대는 고칠 것이 없다), "고침"은 0절대로 뼈대가 바꿔야 한다는 뜻이다.

| # | 빈틈 | 정한 것 | 뼈대 | 절 |
|---|---|---|---|---|
| 1 | core가 JSON 값 타입을 못 쓴다 | core가 `serde_json`을 쓴다. 보존 자리는 `serde_json::Value`의 맵 | 고침(`Json` enum을 지운다) | 5, 10.1 |
| 2 | State·Session 타입의 자리 | 파일 형식 타입은 모두 `fullops-core::model` | 받음 | 5, 18.1 |
| 3 | `MessageId` 이름 충돌 | 규칙의 문구 키는 `messages::MsgId` | 받음 | 5, 7.5 |
| 4 | `Outcome` 이름 충돌 | 상태 값의 타입은 `WorkOutcome` | 받음 | 5 |
| 5 | `route`와 `done`의 R-xx 충돌 | `route`의 것을 RT-01~RT-05로 | 고침 | 8.3 |
| 6 | `Strength`에 `Warn`이 없다 | 필요 없다(P-03이 `Context`가 됐다) | 고침(`Warn`을 지운다) | 7.5 |
| 7 | X-01의 강도가 둘 | 표에는 `BlockOnce`, `Finding::Hit.always`로 올린다 | 고침(필드 추가) | 7.5 |
| 8 | `Rule.origin`의 값 | 11.1절의 1.24.0 기능 이름 | 받음 | 7.5 |
| 9 | `applies`가 못 나타내는 대상 | `check`가 본다 | 받음 | 7.5 |
| 10 | 경우별 탈출구 | `Rule.escapes`와 `Finding::Hit.case` | 고침 | 7.5 |
| 11 | `ToolCall`의 필드 | 설계가 정했다(뼈대의 구조체에 `truncated`와 `EditOp`) | 고침(작다) | 7.2 |
| 12 | `Host`에 호스트 종류 메서드 | `id() -> HostId`. `pass`와 `decode`의 `event_arg`도 더한다 | 고침 | 7.2 |
| 13 | `update_state`로 `landing`을 채울 수 없다 | `derived` 인자. 넘겨받은 유도값만 바꾼다 | 고침 | 6.2.3, 10.2 |
| 14 | `status.json`의 비용 | 잠금 안에서 자라는 파일을 읽지 않는다. `metrics`는 `status`와 `merge`가 계산해 넘긴다. `archive_keys`는 줄 훑기 | 고침 | 6.2.3 |
| 15 | `status.json`의 뜻 | `version`은 실행본 버전, `mode`는 이전 값 또는 `null`, `tasks`는 state에 흔적이 있는 키, `pending`은 보류 포함 | 받음(`tasks`에서 하위 배정을 빼는 것만 더한다) | 6.2.3 |
| 16 | `status.json` 쓰기 실패 | 무시하고 성공 | 받음 | 6.2.3 |
| 17 | `ready`와 체크아웃 | lead 문맥이 lead 체크아웃에서 계산해 `derived.ready`로 넘긴다 | 고침(13번과 함께) | 6.2.3, 6.6 |
| 18 | `read_plan`의 템플릿 | `read_plan(repo, template)`. 상수는 `assets::PLANS_MD` | 받음(`assets.rs`를 더한다) | 10.1, 10.2 |
| 19 | `seq` | 쓸 때마다 1 올린다 | 받음 | 6.2.1 |
| 20 | `state.json`의 `null` 허용 | 목록을 적었다 | 받음 | 6.2.1 |
| 21 | hold의 필드 | `{reason, owner, resume, at}` | 받음 | 6.2.1 |
| 22 | 결정의 값 | `dropped`, `repository`, `drop_reason` | 받음 | 6.2.1 |
| 23 | 직접 작업 completion의 `id` | `direct:<sha 12자>` | 받음 | 6.2.1 |
| 24 | Orca ID의 문법 | 비어 있지 않고 200바이트 이하, 공백·제어 문자 없음 | 받음 | 5 |
| 25 | 경로 표기 | `path_text`·`same_path` | 받음 | 6.2.1 |
| 26 | waiters 파일 이름 | `[A-Za-z0-9_.-]` 밖 글자를 `_`로 | 받음 | 6.2 |
| 27 | `fullops.toml`의 필수 키 | 목록을 적었다(`subagent_level`은 `parallel`이 됐다) | 받음(이름만) | 6.1.1 |
| 28 | `fullops.toml`의 검증 | `tech_plan_role`은 등록 역할이고 design 역할과 달라야 한다. 빈 `remote`는 오류. 오류 분류 둘 | 고침(검증 둘 추가) | 6.1.1 |
| 29 | 기준 시점 설정을 못 읽을 때 | 내장 기본값. CLI는 한 줄 알린다. `config::baseline` | 고침(함수 추가) | 6.1.1 |
| 30 | 담당 칸의 대문자 | 소문자로 바꿔 읽는다 | 고침 | 6.1.2 |
| 31 | `PLANS.md` 세부 | 열 우선순위·`\|`·괄호는 받음. 토큰 끝의 `)`·`）`도 떼고 코드 펜스 안은 읽지 않는다 | 고침(둘) | 6.1.2 |
| 32 | front matter와 1.24.0 문서 | 1.24.0의 문법으로 읽고 쓴다 | 고침 | 6.1.3 |
| 33 | 인박스 문법 오류의 기준 | 인박스 전용 필드 열 개 | 받음 | 6.1.3 |
| 34 | 세션 파일 | 모르는 필드를 보존한다. `anchor`는 `null` 허용, 빈 세션 ID는 해석 실패 | 고침(보존만) | 6.3 |
| 35 | dispatch로 배정받은 리뷰어의 좌석 | `Reviewer`가 된다(좌석은 3~6번) | 고침 | 7.3 |
| 36 | CLI 출력 | 결과는 stdout, 문구는 stderr. `--json`의 네 형태. 종료 코드 규칙 | 고침(`error`를 객체로, `human` 형태) | 8.1 |
| 37 | CLI 예외 목록 | 활성 표식 예외에 `rules`, 정책 오류 예외와 T-00에 `install`·`rules` | 받음 | 7.5, 7.8, 8.1 |
| 38 | `--repo`·`--json`의 자리 | 명령 이름 뒤 어디에나. 값이 겹치면 `--옵션=값` | 받음 | 8.1 |
| 39 | 10.1절에 없는 파일 | `flow.rs`, `cli.rs`, `model/` 하위 모듈을 적었다. `cmd/sync.rs`는 E의 것이다 | 고침(`sync.rs`의 주인 표기만) | 10.1, 18.2 |
| 40 | store에 없는 함수 | 뼈대가 더한 함수를 10.2절에 적었다 | 받음 | 10.2 |
| 41 | ext의 타입 | 뼈대의 정의가 정본이다. 여섯 git 메서드의 시그니처를 적었다 | 받음 | 10.2 |
| 42 | `OrcaMessage`의 `subject`·`outcome` | 있다 | 받음 | 10.2 |
| 43 | 추적 줄의 어휘 | `actor`와 `verdict`의 값을 적었다(`+sub`를 더한다) | 받음(접미사만) | 6.3 |
| 44 | archive와 migrate | 13.2절 4단계가 `landed_at`에 전환 시각을 쓴다 | 받음(F가 구현한다) | 6.2.1, 13.2 |
| 45 | `stage_of` 세부 | 엄격한 초과, `key` 없는 completion은 세지 않는다. 하위 배정은 건너뛴다 | 받음(하위 배정만 더한다) | 6.6 |
| 46 | 시나리오 형식 | 키마다 줄, 동사 목록, `verdict` 어휘. `host`·`parallel`·`pending`을 더했다 | 고침(키 셋) | 12.1 |
| 47 | 의도 수준 동사의 전제 | 흐름 동사가 앞 단계를 스스로 한다. 동결 뒤 `driver.rs`는 A만 고친다 | 받음 | 12.1 |
| 48 | Git Bash의 명령 길이 약 8KB | 설계와 무관하다. 구현 묶음은 긴 파일을 셸 heredoc이 아니라 파일 쓰기 도구로 쓴다 | - | - |

보고의 `needs`에 대한 답: `GitCli`와 `OrcaCli`는 뼈대가 메서드 전부를 완성본으로 넣는다(모든 묶음이 첫날부터 기댄다). 내장 템플릿의 자리는 `crates/fullops/assets/repo/`이고 상수 모듈은 `fullops::assets`다. `proc::run`은 뼈대의 기본 구현을 두고 D가 프로세스 트리 종료를 더한다. `abandoned.json`·`review/rule.json`의 전체 키(E)와 `lint/lint.json`의 전체 키·인덱스 표 문법(D)은 그 묶음이 정해 A 담당에게 `docs/formats.md` 반영을 요청한다.

### 5.4 모션그래픽 스킬 담당이 보고한 것

| 보고 | 정한 것 | 절 |
|---|---|---|
| 템플릿이 17개가 아니라 18개(#17 포함) | 받는다. 이슈에 모아 둔 템플릿을 싣는다는 요청에 맞다 | 11.3 |
| 1절 7번, 11.2·11.3·14절의 "모션 버림" | 모션을 뺐다. `render.mjs`와 스킬을 v1로 적었다 | 1, 11.2, 11.3, 14, 17 H6 |
| G4의 `.mjs` 0개 | `skills/fullops-motion/render.mjs` 하나는 예외다. `xtask dist`가 그 밖의 것을 잡는다 | 2.1, 10.5 |
| 패키지 배치가 `SKILL.md`만 적는다 | 스킬 폴더를 하위 폴더와 파일째 복사한다 | 10.4, 10.5 |
| 묶음 F의 스킬 수와 "스크립트 경로가 없다" | F는 8개를 쓰고 9개를 배포한다. 확인은 "Python 스크립트 경로가 없다"로 좁혔다 | 18.2 |
| `plugin/` 스킬 자산의 lint·리뷰 | 이 레포가 fullops를 적용할 때 `render.mjs`·`starter/**`·`templates/**`를 lint와 리뷰의 `exclude`에 넣는다 | 10.4 |
| 지시서의 템플릿 번호 | 본문에 `템플릿: #<번호> <이름>` 한 줄. front matter 필드를 더하지 않는다 | 11.3 |
| 활성 레포가 아니어도 진행한다, 도구가 없으면 승인받아 준비한다 | 받는다(스킬 문서의 규약이다) | 11.3, 14 |
| 웹·Unity 조작 테스트 | 그대로 버린다 | 1, 17 H6 |

### 5.5 병렬 진행에서 정한 것

| 물음 | 정한 것 | 이유 | 절 |
|---|---|---|---|
| 방침 키와 `subagent_level` | `parallel` 하나로 합쳤다. `off`·`read`·`on`(기본)·`ultra`. `migrate`는 `off` → `off`, 나머지와 누락 → `on` | 키 하나가 제한과 권장을 함께 나타낸다. `lite`는 1.24.0의 기본값이었다 | 6.1.1, 8.15, 13.2 |
| 호스트별 수단 | `Caps.subagent_tool`(`Agent`·`spawn_agent`·`spawn_subagent`·`invoke_subagent`)과 `Caps.workflow`(Claude Code만). 호스트와 무관한 수단은 Orca 하위 배정과 lead의 역할 단위 배정 | 규칙과 문구가 호스트 이름이 아니라 능력을 본다 | 5, 7.2, 8.15 |
| 수단을 고르는 기준 | 한 세션 안의 탐색·겹치지 않는 파일 묶음은 호스트 서브에이전트, 다른 모델이 필요한 부분 작업은 하위 배정, 서로 다른 워크트리가 필요한 독립 과제는 lead의 역할 단위 배정 | 워크트리가 하나면 게이트가 그대로 걸린다 | 8.15 |
| 안내가 닿는 자리 | S-01, `status`의 첫머리, dispatch의 spec, 스킬 문서. 문구는 `parallel_brief` 하나 | Orca의 preamble이 "task가 요구하지 않으면 하위 에이전트를 쓰지 말라"고 하므로 worker에게는 spec의 문장이 통로다. grok은 SessionStart의 글이 닿지 않는다 | 7.7, 8.5, 8.13, 8.15 |
| 울트라코드 | spec에 키워드를 넣지 않는다. Claude Code worker는 `parallel = "ultra"`일 때 Orca의 `--effort ultracode`로 띄운다. lead는 사용자가 직접 켠다. 없으면 `Agent`로 내려간다 | 공식 문서: 키워드는 사람이 직접 친 프롬프트에서만 opt-in이다. 실행 인자 `claude --effort ultracode`는 문서에 있는 길이다. Orca가 그 값을 넘기는지는 미정-M13 | 8.5, 8.15, 16 |
| T-08과 D-08 | `off`와 `read`에서만 막는다. `on`·`ultra`에서는 `Purpose:`도 요구하지 않는다 | 권장 방침에서 형식으로 막으면 늦어진다(DF-22) | 7.5, 8.5 |
| 하위 worker가 남은 채의 완료 보고 | 1.24.0에는 강제하는 규칙이 없었다(스킬 규약). `done`의 R-11을 새로 뒀다(DF-23) | 보고 하나가 변경 전부를 담는다 | 8.7, 12.3 |
| 하위 worker의 보고와 통합 | 보고는 부모의 Run으로 간다. 같은 워크트리라 병합이 없고 부모가 커밋·lint·`done`을 한다. completion을 만들지 않는다 | lead의 통합 대기에 섞이지 않는다 | 8.6, 8.15 |
| 인박스 "역할당 하나" | 하위 배정은 부모의 키·역할·워크트리로만 된다(D-13). 인박스와 과제명 파일을 만들지 않는다 | 0.9.12에서 폐기한 과제명 파일 병렬 배정을 되살리지 않는다 | 8.5, 11.4 |
| 유지할 결정과의 관계 | "리뷰·테스트는 최소·표적, LLM 호출을 늘리지 않음"은 리뷰와 테스트에 관한 것으로 읽는다. 병렬 서브에이전트는 별개로 권장하고 리뷰·테스트를 서브에이전트로 늘리지 않는다 | 레포 주인의 요구 | 3, 8.15 |
| 사용량 | `on`·`ultra`의 문구에 "사용량이 빨리 준다. 끄려면 `parallel`을 `off`로"가 들어 있다 | 켜고 끄는 것을 세션이 안다 | 8.15 |
| 시나리오와 지표 | R1~R8. 지표는 서브에이전트 호출 수, 워크플로 실행 수, 하위 배정 수(T-13이 `turns.jsonl`에 `kind`만 쓴다) | 본문 없이 병렬 사용을 센다 | 6.7, 12.2 |

### 5.6 남은 미정과 사람 결정

- 미정(16절): M10(grok)과 M11(agy)은 "세션에서 봐야 하는 것"만 남았다. M13이 새로 생겼다(Orca가 `--effort ultracode`를 넘기는가, 하위 배정을 Orca가 받는가). 셋 다 실환경 점검(12.4절 12~14번)에서 사람이 한 번 보고, 뼈대 동결을 막지 않는다.
- 사람 결정(17절): H11을 확정으로 바꿨다(네 호스트 모두 hook을 등록한다. agy에서 hook 실패가 도구를 막는 것으로 확인될 때만 agy의 hook을 뺀다). H12(병렬의 기본값과 `lite` → `on`의 이행, `ultra`의 방식)와 H13(grok의 전역 hook 폴더에 fullops 전용 등록 파일을 쓰는 것)을 더했다. H5에 DF-23을 더했다.
- 설계가 계약 문서의 권고와 다르게 정한 것은 셋이다(5.2절의 D3, D4의 턴, D10). 이유는 그 표에 있다.

## 6. 동결 전 점검 반영 (2026-11-14)

동결 직전의 설계와 뼈대를 다른 모델이 함께 점검해 낸 지적 16건이다. 문서와 코드, 근거(`docs/contracts/`, `scenarios/fixtures/`, 1.24.0의 `flow_gate.py`·`policy.py`·`setup.py`, Claude Code 공식 문서의 workflows 쪽)로 확인했다. 15건을 고쳤고 1건(14번)은 지적의 전제가 사실과 달라 작은 보강만 했다. 설계와 뼈대(`crates/`, `docs/formats.md`)를 같은 값으로 함께 고쳤다.

### 6.1 지적 16건

| # | 지적 | 판정 | 고친 것 | 절 |
|---|---|---|---|---|
| 1 | `docs/formats.md`에 †가 21곳 남았고 뼈대의 두 번째 빈틈이 설계에 없다 | 맞다. †는 머리말의 설명 한 줄을 빼면 20곳이다 | 20곳을 6.2절의 표대로 설계에 적고 †와 머리말의 설명을 지웠다 | 6.2절 |
| 2 | 하위 worker를 띄운 부모 worker가 턴을 끝낼 때 X-01·X-03이 먼저 걸리고, X-03의 탈출구(`done`)를 R-11이 거절한다. R4는 X-05를 기대한다 | 맞다 | "하위 작업 남음"(`State::sub_open`)을 6.6절에 정의했다. 참이면 X-01·X-03을 건너뛰고 X-05만 그 Run을 본다. 부모의 Stop 결과 표를 7.5절에 넣고 R4의 기대값을 그 표와 맞췄다. R-11이 같은 함수를 쓴다. 뼈대에 완성본과 시험을 넣었다 | 6.6, 7.5, 8.7, 8.15, 12.2 R4, 12.3 DF-23 |
| 3 | Windows의 Claude Code는 PowerShell 도구가 주 셸인데, 런처와 `.exe`가 한 폴더에 있는 `bin/`에서 맨 이름 `fullops`가 실행되는지 다루지 않았다 | 일부만 맞다. PowerShell 7.7과 5.1에서 PATH로 찾는 맨 이름은 `fullops.exe`로 풀린다(임시 폴더에서 직접 확인. 호스트는 쓰지 않았다). 실행되지 않는 것은 확장자 없는 경로를 준 경우뿐이다. Claude Code 세션에서의 확인은 남았다 | 10.3절에 확인한 사실과 규칙 셋(맨 이름, Windows의 경로에는 `.exe`, 그 밖의 호스트는 전체 경로)을 적었다. 실환경 점검 1번과 M1에 더했다. 안 풀릴 때 고칠 곳을 `spec_command` 하나로 좁혔다 | 8.5, 10.3, 12.4, 16 M1 |
| 4 | Workflow 승인 창이 Manual·accept edits에서 실행마다 뜬다. `ultra`로 띄운 worker가 멈춘다 | 맞다(공식 문서를 다시 읽어 확인했다) | 8.15절의 사실 목록·정한 것·한계에 적었다. fullops는 권한 모드를 바꾸지 않고 허용 규칙도 넣지 않는다. `dispatch`의 출력과 `doctor`가 한 줄 알린다. M13과 실환경 점검 14번, H12에 더했다 | 8.15, 12.4, 16 M13, 17 H12 |
| 5 | 1.24.0에서 `subagent_level`이 없으면 실제 동작은 `off`인데 `migrate`가 `on`으로 옮긴다 | 맞다(`policy.py`의 누락 기본값이 `off`다) | 누락 → `on`을 유지하고 13.2절의 원칙에서 하나뿐인 예외로 적었다. 보고서가 "꺼져 있었다"를 낸다. H12에 열린 결정으로 올렸다 | 8.15, 13.2, 12.2 R8, 17 H12 |
| 6 | `pending[]`에 completion ID가 없어 `landing`을 키와 SHA로 잇는다 | 맞다 | `pending[]`에 `id`를 넣고 `id`로 잇는다. 예시, `StatusPending`, `build_status`, 시험을 고쳤다 | 6.2.3 |
| 7 | `baseline(toml_text)`가 core에 있다고 적혀 있는데 core는 `toml`을 쓰지 않는다 | 맞다 | 두 함수(store의 글을 받는 함수, core의 고르는 함수)로 적었다. 뼈대는 그대로다 | 6.1.1, 10.2 |
| 8 | `load_deps(plugin_root)`로는 내장 사본을 읽을 수 없다 | 맞다 | `load_deps(plugin_root, builtin)`. 내장 사본의 상수는 `assets::DEPS_TOML`(F가 `plugin/deps.toml`을 만들 때 `include_str!`로 더한다) | 10.1, 10.2, 10.7 |
| 9 | J의 Jev 시나리오가 C의 `JevCurl`을 기다려야 한다 | 맞다. `JevCurl`은 전송 스키마(미정-M6)를 C가 정해야 해서 A의 완성본으로 올릴 수 없다 | `fake-curl`을 타는 단계는 `pending = "C"`. `ScriptJudge`는 프로세스 안의 시험에만 쓰고 단위 시험 종류에 하나를 더했다 | 10.2, 12.5, 18.2 |
| 10 | Orca가 `result` 없이 `error`로 거절한 배정의 처리가 없다 | 맞다 | 8.5절 결과 표에 줄을 더했다: 예약 기록을 지우고 종료 코드 4. I7에 경우를 더했다 | 8.5, 8.15, 10.2, 12.2 I7 |
| 11 | `Plan`·`Decision`의 이름이 겹치고 `TreeEntry`의 자리가 설계와 다르다 | 맞다 | 10.2절에 경로(`deps::Plan`, `explore::Decision`, `model::TreeEntry`)를 적고 18.1절의 "모두 `model`"에 예외를 적었다 | 10.2, 18.1 |
| 12 | spec의 `fullops`를 절대 경로로 바꾸는 주체와 방법이 없다. 하위 배정 문장에 `<KEY>`가 그대로 든다 | 맞다 | `BriefAt::Spec { command, key, sub }`로 `parallel_brief`가 문장 전체를 만든다. 실행 명령은 `spec_command`. spec에서 실행 명령으로 적는 자리 셋을 8.5절에 적었다. `SUB_DISPATCH_HINT` 상수를 지웠다 | 8.5, 8.15, 10.2 |
| 13 | 세션에 묶이지 않은 경로에서 R-08의 후보가 둘이 되고 R-11·R-01이 빠진다 | 맞다 | R-08 둘째 길의 후보에서 하위 배정을 뺀다. R-11은 대상 dispatch(묶인 것, 없으면 둘째 길) 기준으로 본다. 묶이지 않은 하위 worker 세션의 `done`은 R-11이 거절한다 | 8.7 |
| 14 | 수정 동사 검사를 뺀 것이 DF 목록에 없다 | 사실과 다르다. DF-6이 "lite 위임의 수정 동사 휴리스틱이 없다"를 이미 적고 있다 | 고치지 않았다. T-08 (g)에 DF-6을 가리키는 한 문장을 넣고 D7에 수정 동사가 든 경우를 더해 비교에서 의도한 차이로 잡히게 했다 | 7.5, 12.2 D7 |
| 15 | A의 완성본이 다른 묶음 소유 파일 안에 있다 | 맞다 | 파일을 옮기지 않고 규칙을 적었다: 그 함수·상수·타입과 10.2절의 모든 시그니처는 파일의 주인도 A 담당의 동의 없이 바꾸지 않는다 | 10.2 끝, 18.2 규칙 1 |
| 16 | agy의 통과 값 `ask`에서 사람 없는 worker가 멈출 수 있다 | 맞다(알려 둘 위험이다) | 7.2절에 위험을 적고 실환경 점검 13번과 M11에 더했다 | 7.2, 12.4, 16 M11 |

### 6.2 뼈대가 `docs/formats.md`에 †로 남긴 것 20곳

"받음"은 뼈대가 정한 것을 설계가 그대로 적었다는 뜻이고(뼈대는 고칠 것이 없다), "고침"은 설계와 뼈대를 함께 바꿨다는 뜻이다.

| # | †가 있던 곳 | 정한 것 | 뼈대 | 절 |
|---|---|---|---|---|
| 1 | `baseline`의 자리(두 줄)와 글이 없을 때의 `test_level` | store와 core의 두 함수. 글이 없으면 `test_level = "lite"` | 받음 | 6.1.1, 10.2 |
| 2 | find·context 결과의 `model` | Jev를 부르지 못했으면 `null` | 받음 | 6.1.5 |
| 3 | 패킷 `items[].source_basis` | 읽지 못한 항목은 `null` | 받음 | 6.1.5 |
| 4 | 패킷 `items[].evidence[]`의 `symbol`·`line`·`seed` | 값이 있는 것만 쓴다 | 받음 | 6.1.5 |
| 5 | `pending[].landing`을 잇는 키 | `pending[].id`(completion ID) | 고침 | 6.2.3 |
| 6 | `metrics`의 처음 값 | 모든 수가 0이고 `turns_per_task`가 `null`. `at == 0`이 "아직 계산하지 않았다" | 받음 | 6.2.3 |
| 7 | `DepsError::Parse`의 범위 | 읽기 오류, TOML 오류, 필수 필드 누락, 모르는 호스트 ID | 받음 | 10.2 |
| 8 | `load_deps`의 시그니처 | `load_deps(plugin_root, builtin)`. 내장 사본을 썼으면 경로가 비어 있다 | 받음 | 10.2, 10.7 |
| 9 | agy에서 `--event`가 없거나 값이 빠진 통과 | `{}` | 받음 | 7.1 |
| 10 | `fullops rules --json`의 형태 | `{"ok":true,"rules":[{"id","event","strength","escapes":[{"case","escape"}],"origin"}]}` | 받음 | 8.13 |
| 11 | `--json`일 때의 stderr | 거절·오류의 사람용 문구를 stderr에 함께 낸다 | 받음 | 8.1 |
| 12 | `DispatchRequest.sub` | 호출자가 dispatch가 묶인 세션이다. 부르는 쪽이 채운다 | 받음 | 10.2 |
| 13 | `CompletionNote`의 필드 | `key`, `role`, `sha`, `sha_source`, `outcome` | 받음 | 10.2 |
| 14 | `TreeEntry`의 자리 | `fullops_core::model`(store도 받는다) | 받음 | 10.2, 18.1 |
| 15 | spec의 하위 배정 문장을 누가 붙이는가 | `parallel_brief`가 `BriefAt::Spec`의 값으로 붙인다. `dispatch`는 떼지 않는다 | 고침 | 8.5, 8.15 |
| 16 | `messages::reason`이 문구를 못 찾았을 때 | `args`를 공백으로 이어 낸다 | 받음 | 10.2 |
| 17 | `diff_names`·`numstat`의 이름 변경과 `commit_only`의 새 파일 | `--no-renames`로 삭제와 추가로 낸다. `commit_only`는 바뀐 경로만 `add -A` 뒤 `commit --only` | 받음 | 9.1, 10.2 |
| 18 | `OrcaCli`의 필드 | `{ program, cwd, timeout }`와 `OrcaCli::new(cwd, timeout)` | 받음 | 10.2 |
| 19 | `worker_start`의 `Err` | 시작되지 않은 것이 확실한 실패(실행 파일 없음, Orca가 `error`로 거절). `dispatch`는 예약 기록을 지운다 | 받음(설계에 처리 줄을 더했다) | 8.5, 10.2 |

†가 없던 두 번째 빈틈 셋도 함께 적었다. X-01·X-03은 `Finding.case`를 쓰지 않는다: 탈출구 문장 하나가 두 쪽을 함께 적는다(7.5절. 받음). `HOST_COMMANDS`의 타입은 F가 정하고 뼈대는 두지 않는다(10.2절). 내장 자산: `deps.toml`의 내장 사본은 파일을 따로 두지 않고 `assets::DEPS_TOML`이 `plugin/deps.toml`을 읽는다(10.1절).

### 6.3 뼈대가 바뀐 곳

| 파일 | 바뀐 것 |
|---|---|
| `fullops-core/src/model/state.rs` | `StatusPending.id`. `State::sub_open`(완성본) |
| `fullops-core/src/model.rs` | `BriefAt<'a>`의 `Spec { command, key, sub }` |
| `fullops-core/src/messages/mod.rs` | `parallel_brief`가 하위 배정 문장을 `Spec`의 값으로 만든다. `spec_command`(완성본). `SUB_DISPATCH_HINT` 삭제 |
| `fullops-core/src/facts.rs` | `sub_open`의 시험 |
| `fullops-store/src/state.rs` | `pending[].id`를 쓰고 `landing`을 `id`로 잇는다 |
| `fullops-store/src/files.rs`, `lib.rs` | `fixed_bin`(완성본) |
| `fullops-store/tests/store.rs` | SHA가 없는 건의 `landing`이 이어지는지 본다 |
| `docs/formats.md` | † 20곳과 머리말의 설명을 지웠다. 4.4절(`pending[].id`), 8절(`BriefAt`, `spec_command`, `sub_open`, `fixed_bin`) |

### 6.4 남은 미정과 사람 결정

- 미정(16절): M1에 "Windows의 Claude Code에서 맨 이름 `fullops`가 풀리는가"를, M11에 "`ask` 통과에서 사람 없는 worker가 멈추지 않는가"를, M13에 "Orca가 띄운 Claude Code worker의 권한 모드와 Workflow 승인 창"을 더했다. 셋 다 실환경 점검(12.4절 1·13·14번)에서 사람이 한 번 보고 뼈대 동결을 막지 않는다. 함수 하나로 좁힌 것이 넷이 됐다(`spec_command`가 늘었다).
- 사람 결정(17절): H12에 둘을 더했다. (1) 키가 없어 1.24.0에서 꺼진 채 돌던 레포도 `migrate`가 `on`으로 옮긴다. (2) `ultra`는 worker가 auto 모드나 bypass로 뜨는 PC에서만 사람 없이 이어진다. 둘 다 열림이다.

## 7. 구현 묶음이 정한 것 (2026-11-14)

여덟 묶음(B hook, C 흐름 명령, D lint·문서, E 리뷰·통합, F 설치·이행·배포·스킬, G 비교·성능, H 패널, J 탐색)이 서로 다른 워크트리에서 구현하면서 설계의 빈 곳을 정했고, 그 보고(설계 빈틈과 다른 묶음에 필요한 것)를 한 브랜치에 합친 뒤의 코드와 대조해 설계와 형식 문서에 옮겼다. 건마다 합쳐진 코드에서 구현을 확인했다. "절" 칸에 절 번호만 있으면 `docs/design.md`의 절이고, 그 절 끝의 "구현 묶음이 정한 것" 목록이나 본문의 해당 문장에 적었다. `formats`는 `docs/formats.md`다. 구현이 설계의 의도와 어긋나 보이는 건은 문서를 고치지 않고 7.4절에 코드 문제로 모았다(절 칸에 "코드 문제 n").

### 7.1 건별 표

| 묶음 | # | 무엇이 비어 있었나 | 어떻게 정했나 | 절 |
|---|---|---|---|---|
| B | 1 | `Rule.check`의 시그니처로는 호출 문맥(레포 루트, `ORCA_CLI_COMMAND`의 이름, S-04의 조건, PATH의 git·orca 유무, 규칙이 내는 효과의 값)을 넘길 수 없다 | `rules::Scene { root, orca_names, self_install, missing_tools }`과 `rules::decide_in(scene, input, facts)`. 문맥은 `rules/call.rs`의 thread-local. 동결된 `decide`는 그대로 있고 `decide_in`을 부른다 | 7.1, 10.2, formats 7 |
| B | 2 | `Facts::session()`이 '세션 파일이 없다'와 '읽지 못했다'를 가르지 못한다 | `Unknown("no_session")`(`rules::NO_SESSION`)이 '없다'의 관례다 | 7.1, formats 7 |
| B | 3 | SessionStart를 받지 못한 세션에 UserPromptSubmit·Stop이 오는 경우(설계는 agy만 적었다) | 세션 파일을 쓰는 효과가 있으면 어느 호스트든 S-02와 같은 내용으로 먼저 만든다 | 7.1 |
| B | 4 | X-04의 '`handovers/logs/<KEY>.`로 시작하는 파일'을 볼 방법(`Facts`에 폴더 훑기가 없다) | `<KEY>.<역할>.r0~r9.md`의 존재로 본다. 차수가 10을 넘으면 놓친다 | 7.5(한계로 적음), 코드 문제 7 |
| B | 5 | S-04의 효과를 실행하는 방법(10.2절 표에 묶음 사이 함수가 없다) | 플러그인 루트의 실행본을 `install --only runtime`으로 띄운다(3초, 실패는 추적에만). 프로세스 안의 진입점은 F의 `cmd::runtime_stage` | 7.5, 10.2, formats 8 |
| B | 6 | T-11이 부르는 함수와 Run을 주지 않은 `check`의 처리 | C의 `record_message`를 그대로 부른다. Run이 없으면 lead의 열린 Run이 하나일 때만 그 Run으로 기록한다 | 7.5 |
| B | 7 | 12.2절 J1의 둘째 경우(로컬 기본 브랜치에만 있음)의 첫 차단 | 설계대로 구현하면 첫 차단이 X-01이고 X-06은 '함께 남은 것'에 붙는다. lead의 X-01에서 병합으로 들어온 커밋을 뺄지는 정하지 않았다 | 7.5(열린 문제로 적음) |
| B | 8 | Stop의 git 호출 상한 6이 worker와 dev 직접 작업 경로에 빠듯하다 | 시작점이 바닥과 같으면 조상 확인을 생략하고, '기록 경로만 바뀌었는가'를 lint 통과가 쓴다. 넘으면 `Unknown` | 7.5 |
| B | 9 | T-00의 대상 '전부'와 7.8절의 '모르는 도구는 통과' | 정책 오류에서도 모르는 도구는 통과한다 | 7.5 |
| B | 10 | 후보가 없는 호출이 읽는 파일(7.4절) | 설계 역할이 등록된 레포의 편집 호출에서만 `state.json`을 더 읽는다(좌석 판정) | 7.4 |
| B | 11 | 세션당 한 번 알림의 '그 밖의 이벤트' | lead의 Stop으로 좁혔다. 7.7절의 그 문장도 lead에게만 낸다 | 7.7, 7.8 |
| B | 12 | `changed()`의 코드 파일 판정이 쓰는 설정 | 작업 트리의 `[code]`와 `lint.json`의 `exclude`. 기준 시점 적용은 `lint`가 한다 | 6.6 |
| B | 14 | T-10의 '차수 접미사를 뗀 것', T-05 (b) | 접미사부터 끝까지 뗀다. 바뀐 뒤 글을 모르는 편집에서는 T-05 (b)를 걸지 않는다 | 7.5 |
| B | 15 | `blocks` 기록 실패로 경고로 낮출 때 '함께 남은 것'의 계속 막기 규칙 | 그 호출은 통과한다(여는 쪽). 다음 Stop에서 다시 평가한다 | 7.6 |
| B | 16 | 이벤트를 알기 전의 감시 스레드 기한 | 가장 긴 12초 | 7.1 |
| B | 17 | coor 모드에서 dispatch가 묶인 기본 브랜치 세션의 역할 안내 | '역할 규칙이 적용되지 않는다' 한 줄 | 7.7 |
| B | 18 | '상태 파일을 직접 주입하지 않는다'(12.1절)의 범위 | 인박스와 `PLANS.md`는 `file`로 준비할 수 있다. `routes/`·`state.json`·리뷰 기록은 넣지 않는다(N1의 파손만 예외) | 12.1 |
| B | 19 | 동사로 적을 수 없는 확인(날 입력, 파일과 fake-orca 기록의 단언) | `crates/fullops/tests/hook.rs`가 실제 바이너리로 본다 | 12.1, 10.1 |
| B | 20 | `docs/formats.md` 7절에 없는 공개 함수 | `read_trace`, `derive::{RECORD_PATHS, is_record_path, is_change_target, landing_of}`, `patch::repo_relative`, `shell::command_name` | formats 7 |
| C | 1 | 미정-M6: Jev 요청·응답의 전송 스키마 | TypeSafe System One HTTP API 형식(요청 `{model, state, questions}`, 응답 `{model, answers, usage}`). 선택지 설명은 `criteria`의 `null`, 역할 설명은 `state.roles` | 9.3, 16 |
| C | 2 | 응답에 `usage`의 토큰 수와 비용이 없을 수 있다 | 없거나 `null`이면 0, 있는데 정수가 아니면 실패. 비용은 없음 | 9.3 |
| C | 3 | `record_message`에 시각 인자가 없다 | core의 `flow.rs`가 시스템 시계를 직접 읽는다 | 코드 문제 1 |
| C | 4 | `record_message`에 조상 판정 인자가 없다 | SHA가 여럿이면 역할 브랜치 tip과 같은 것, 없으면 브랜치 tip | 8.6(지금 동작으로 적음), 코드 문제 2 |
| C | 5 | `check_dispatch`가 git 상태를 보지 못한다 | D-05의 워크트리 없음과 D-06의 snapshot 검사는 `cmd/dispatch.rs`가 이어서 하고 같은 거절 목록에 넣는다. H-04는 `logs/<KEY>.<R>.r0.md`의 존재 | 8.5 |
| C | 6 | `changed()`·`pass_covers`의 공용 시그니처가 뼈대에 없다 | `cmd/done.rs`에 따로 구현했다 | 10.2(남은 것으로 적음), 코드 문제 3 |
| C | 7 | CLI용 `Facts` 구현이 없다 | `cmd/dispatch.rs`의 `CliFacts`. git이 필요한 사실은 `Unknown` | 8.5 |
| C | 8 | `dispatch` 3·4단계와 `wait`의 'Run이 여럿' 거절에 규칙 ID가 없다 | `FullOps[publish]`, `FullOps[sync]`, `FullOps[wait]`(종료 코드 2) | 8.1, 8.5, 8.6, formats 7 |
| C | 9 | 리뷰 배정 spec의 끝 문장(리뷰어는 R-01에 걸린다) | 8.9절의 끝맺음을 적는다. 인박스가 없는 배정은 `Handover:` 조각을 뺀다 | 8.5 |
| C | 10 | D-03 예외의 범위와 D-10 | 글자 그대로: 같은 키의 통합 대기는 목적과 무관하게 막지 않는다. D-10은 Review에도 적용한다 | 8.5 |
| C | 11 | 원격이 앞서 있을 때 3단계의 push가 먼저 실패해 D-11에 닿지 못한다 | 로컬이 원격의 조상이면 push를 건너뛰어 D-11이 알린다 | 8.5 |
| C | 12 | D-07이 여는 결정의 선택지와 출력 형태 | `같은 모델로 다시 배정`·`중단`. D-07뿐이면 사람 손 형태(3), 다른 거절과 함께면 거절 형태 | 8.5 |
| C | 13 | `done --failed`가 타는 검사 | R-01만 검사하고 R-02~R-07을 건너뛴다. `reported`를 쓰고 `[실패]` 본문을 낸다. 인박스는 남는다 | 8.7 |
| C | 14 | `done`을 다시 실행할 때의 lint 증거 | `head` 쪽 조건만 본다. `--no-checks` 사유는 본문에 다시 나오지 않는다 | 8.7 |
| C | 15 | R-05의 폴더와 설계 역할 본문의 '만든 인박스 경로들' | `qa-reports/<KEY>-test/report.md`. `from`이 자기 역할인 인박스 | 8.7 |
| C | 16 | `wait --max-minutes 0`과 Orca 실행 파일이 없을 때 | 한 번의 기다림은 최소 1초이고 기다린 뒤에 만료를 본다. 실행 파일이 없으면 바로 종료 코드 4 | 8.6, 16(M3에 더함) |
| C | 17 | `status`가 통합을 확인할 때의 `drift`와 지표의 '사건' 범위 | `drift`는 세지 않는다. '사건'에 하위 배정과 예약 기록을 넣지 않는다 | 6.7, 코드 문제 6 |
| C | 18 | `task recover`의 호출자 검사와 WIP 커밋 | 그 역할의 브랜치를 체크아웃한 워크트리인지만 본다. `commit_only(["."])` | 8.4 |
| C | 19 | `plan add`의 중복, `plan check`의 종료 코드, `route --role`의 미등록 역할, `dispatch --dry-run`의 출력 | 사용법 오류(1), 0, 사용법 오류(1), 대상 워크트리·tuple·spec | 8.3, 8.5, 8.13 |
| C | 20 | 원본 체크아웃의 정의와 7단계의 '기준 test_level' | Git 공용 디렉터리가 있는 주 체크아웃. 작업 트리의 `fullops.toml` 값 | 8.5 |
| C | 21 | 12.2절 D3의 예시가 그대로는 성립하지 않는다(H-03이 먼저 걸린다) | 다른 키를 다른 역할에 배정해 D-03을 본다 | 12.2 D3 |
| C | 22 | `metrics`의 `at` | 0으로 돌려주고 부르는 쪽(`status`, M-13)이 시각을 넣는다 | 6.7 |
| C | 23 | 이름만 준 `curl`이 Windows에서 PATH보다 System32에서 먼저 찾아진다(시험 중 실제 curl이 가짜 키로 나간 사고) | PATH에서 처음 찾은 `curl`의 전체 경로를 실행한다 | 9.3 |
| C | 24 | `JevCurl`이 `--env-file`과 `--repo`를 받을 방법 | `JevCurl::at(repo_root, env_file)` → `JevCurlAt`. `provider()` | 9.3, formats 8 |
| C | 25 | 보내기 전 본문 검사가 `jev.rs`(`unsafe_text`)와 `explore`(`sendable_text`)에 따로 있다 | 그대로 둘 다 있다 | 코드 문제 10 |
| D | 1 | 8.11절 8번의 Job Object(안전한 API가 없다) | `taskkill /T /F /PID`. 먼저 끝난 부모의 손자는 찾지 못하고 5초만 더 기다린다 | 8.11, formats 8, 17 H17 |
| D | 2 | POSIX의 프로세스 그룹을 lint 명령에만 줄 수 없다(시그니처 동결) | `run`으로 띄우는 모든 프로세스에 `process_group(0)`. 신호는 `kill -KILL -- -<pgid>` 명령 | 8.11, formats 8 |
| D | 3 | `proc::run`의 기다리는 방식 | 출력 EOF를 먼저 기다린다. 자손이 파이프를 쥐면 제한 시간에 `TimedOut`. `TimedOut`에 부분 출력이 남는다 | 10.2, formats 8 |
| D | 4 | `--from` 기본값인 '`changed()`의 시작점'을 부를 함수가 없다 | 6.6절 1~3번을 `cmd/lint.rs`의 `default_start`에 구현. 인박스도 anchor도 없으면 바닥, 바닥도 없으면 `--from` 요구(1) | 8.11, 코드 문제 3 |
| D | 5 | lint의 거절 ID, `--json` 형태, 잠금 실패 | `FullOps[LINT]`. `{ok: <passed>, result, …}`. 잠금을 못 얻으면 종료 코드 1 | 8.1, 8.11, formats 8 |
| D | 6 | `config_sha256`의 정의 | 기준 시점 `lint.json` blob 바이트의 sha256. 없으면 내장 템플릿 글의 sha256. `fullops.toml`은 넣지 않는다 | 8.11, formats 5.6 |
| D | 7 | 컴파일하지 못한 정규식 규칙의 자리 | `commands[]`의 `{name: <코드>, kind: "rule", status: "unrunnable", reason}` | 8.11, formats 5.6 |
| D | 8 | 명령의 `paths`를 맞추는 대상 | `exclude`와 무관하게 바뀐 경로 전부(이름 변경은 앞뒤). 설계대로면 게이트가 약해져 1.24.0을 따랐다 | 8.11 |
| D | 9 | 코드 파일의 기준(1.24.0은 고정 확장자 목록) | 기준 시점 `[code].extensions`. DOC-001은 주석 문법을 아는 내장 확장자에만. 그 밖의 줄 수는 C 계열 주석 규칙 | 8.11 |
| D | 10 | Python의 코드 줄 수(tokenize가 없다) | 줄 머리의 삼중 따옴표를 docstring으로 보는 줄 훑기 | 8.11 |
| D | 11 | DOC-003의 제외 범위가 1.24.0과 다르다 | 설계대로. 인덱스·`project.md`·리뷰 `report.md`·QA 보고서는 바뀌면 front matter가 있어야 한다 | 8.11 |
| D | 12 | 내장 인덱스 템플릿에 front matter가 없어 상태 칸을 고친 커밋이 DOC-003에 걸린다 | 정하지 않았다 | 코드 문제 11 |
| D | 13 | 미정-M7: 산출물 인덱스 표의 열 문법 | 다섯 칸, 첫 칸 `D`+숫자 두 자리, 원천은 백틱 안의 첫 공백 앞까지, `/`로 끝나면 폴더, 같은 ID는 뒤 행. `summary`는 단계 칸 | 8.12, 10.2, 16, formats 3.6 |
| D | 14 | `doc stamp`의 빈 곳 여섯(`--id`, 인덱스 상태 칸, 없는 파일, `--path` 기준, owner·summary 누락, 본문) | `--id` 없음(인덱스에서 찾는다), 인덱스는 맞추지 않음, 제목 줄과 함께 만듦, `.fullops-squad` 기준, 종료 코드 1, 본문을 바꾸지 않음 | 8.12 |
| D | 15 | `doc check`의 종료 코드와 `--json` | 문제 있음 2, 인덱스 없음·없는 ID 1. `{ok, checked, unwritten, errors[], warnings[]}` | 8.12, formats 8 |
| D | 16 | `updated`의 날짜(std에 로컬 시간대가 없다) | UTC 날짜를 쓴다(한국에서는 09시 전까지 어제 날짜) | 코드 문제 8 |
| D | 17 | front matter `{…}` 값이 문자열 객체가 아닐 때 | 문법 오류, `doc check`는 'front matter 없음' | 8.12 |
| D | 18 | `expect`에 '출력에 없어야 한다'가 없다 | 비검출은 요약 줄을 `escape`로 단언한다(rs 전용) | 12.1 |
| D | 19 | Windows에서 확장자 없이 적은 `.cmd` 도구 | PATH와 PATHEXT로 찾는 `resolve_program` | 8.11 |
| D | 20 | `lint/lint.json`의 전체 키와 읽는 규칙 | 키 표, 내장 템플릿 위에 덮기(`size`만 한 단계 더), glob의 `*`가 `/`도 넘음, 어긋나면 종료 코드 1 | formats 3.6 |
| D | 21 | `result.json`의 보충(skipped의 `exit_code`, 빈 `log`, SIZE-002의 `path`) | `null`·0, 빈 글, 빈 글 | 8.11, formats 5.6 |
| D | 22 | lint 중 Ctrl+C·SIGTERM 처리(1.24.0에는 있었다) | 넣지 않았다 | 8.11(한계로 적음) |
| D | 23 | py와 rs의 종료 코드 차이(lint 미통과와 `doc check` 문제: 1과 2) | 비교에서 둘 다 '통과 아님'으로 옮긴다. 2분 넘는 LINT-002 검출 사례는 `--ignored`로만 돈다 | 12.1 |
| E | 1 | `review`·`resume`·`completion set-sha`·`decision`의 거절에 규칙 ID가 없다 | `RV-00`~`RV-10`, `HD-01`·`HD-02`, `DC-00`~`DC-03`. `sync`는 `M-11`, `hold`의 대상 없음은 `M-02` | 8.1, 8.8, 8.9, 8.10, formats 7 |
| E | 2 | M-03의 '깨끗하다'와 M-08의 '미커밋 리뷰 파일을 넣는다'가 부딪친다 | 기록 경로 밖에 변경이 없으면 깨끗한 것이다. M-07이 띄우는 `lint`는 같은 예외가 없다 | 8.8, 코드 문제 9 |
| E | 3 | 리뷰의 base(completion에는 base가 없다) | `merge-base(refs/heads/<base>, head)`. dev 직접 작업은 통합 기준 ref, anchor 순 | 8.8, 8.9, formats 3.5 |
| E | 4 | L4의 기대('M-04 거절')와 8.8절 표가 다르다 | 표를 따른다: 결정을 새로 열고 종료 코드 3(`review.auto`면 2) | 8.8, 12.2 L4 |
| E | 5 | M-04 표에 없는 두 경우(결론 없는 리뷰 기록, 만료된 열린 결정) | 거절(탈출구 `review check`). `dropped`로 닫고 새 결정을 연다 | 8.8 |
| E | 6 | check 9번의 `config_sha256` 비교(D의 계산식이 공개 함수가 아니다) | 구현하지 않았다. lint 결과의 `merge_base`가 리뷰 base의 조상인지로 대신한다 | 코드 문제 4 |
| E | 7 | `merge` 다시 실행의 판정 규칙 | 조상이면 M-04~M-06, 병합 기록 커밋이 있으면 M-07·M-08을 건너뛴다. 병합 전 tip은 병합 커밋의 첫 부모 | 8.8 |
| E | 8 | `Git` trait에 없는 호출 | `fullops_ext::run`으로 git을 직접 부른다(넷) | 10.2 |
| E | 9 | lead가 coordinator 브랜치에 있는 배치의 리뷰 파일 | 병합 기록 커밋에 들어가지 않는다 | 코드 문제 5 |
| E | 10 | 오프라인에서의 `settle`의 fetch와 M-09의 push | fetch는 건너뛴다. push는 오프라인에서도 한다 | 8.8, formats 8 |
| E | 11 | `rule.json`의 `include`, `policy_sha256`, `accepted.json`의 해시, 건너뛴 대상의 뼈대, `abandoned.json` | `include`는 쓰지 않는다. LF로 맞춘 글의 sha256. 파일 바이트의 sha256. `review_status: "skipped"`를 채운다. `{v, key, head, reason, at}` | 8.9, formats 3.5·3.6 |
| E | 12 | 통합 명령의 호출자 검사와 `sync`의 종료 코드 | 검사는 M-01뿐이다. 반영 못 한 역할이 있으면 2, 충돌해 되돌렸으면 3 | 8.8 |
| E | 13 | `gc`의 '정산된 dispatch'의 범위 | 완료 보고가 있는 과제는 archive로. 그 밖에는 정산된 조사·리뷰 dispatch와 부모가 없어진 하위 dispatch만 지운다. 끝난 구현 dispatch는 남긴다 | 6.8 |
| E | 14 | `drift`를 세는 범위 | 역할 브랜치 tip이 통째로 들어간 경우만(first-parent, 병합 커밋·기록 경로 제외). `merge`로 통합한 건은 `null` | 8.8 |
| E | 15 | `--sha`와 `set-sha`의 짧은 값 | 40자가 아니면 `rev-parse`로 푼다 | 8.8 |
| E | 16 | 시나리오 어휘의 한계(리뷰 폴더의 head 12자, 결정 만료, 특정 단계에서 죽이기) | `crates/fullops/tests/review_merge.rs`가 본다. 죽이는 대신 그 단계까지만 끝난 상태를 만든다 | 12.1, 10.1 |
| E | 17 | M-07에서 `lint`의 종료 코드 1과 제한 시간 | 1도 실패로 보고 되돌린다. 3600초 | 8.8 |
| E | 18 | check 9번의 등록 명령 누락·중복을 맞추는 기준 | 기준 시점 `lint.json`의 `commands[].name` | 8.9 |
| F | 1 | `install_plan`(순수 함수)이 경로를 모른다 | 자리표시자 `PACKAGE_ROOT`·`GROK_HOOK_FILE`·`FIXED_BIN`과 `Plan::bind` | 10.2, formats 8 |
| F | 2 | 설치·이행 명령의 거절에 규칙 ID가 없다 | `FullOps[install]`(출처 충돌), `FullOps[migrate]`(전제 위반) | 8.1, 10.3, 13.2, formats 7 |
| F | 3 | `doctor`의 종료 코드 | 알림이 있어도 0. 2를 내는 것은 `install --check` | 10.6, 12.2 Q6·Q10 |
| F | 4 | 되돌린 뒤 `fullops.toml`을 남기면 두 판의 hook이 함께 돈다 | `fullops.toml.rolled-back`으로 이름을 바꾼다 | 13.3, formats 2, 17 H18 |
| F | 5 | 1.24.0의 빈 인박스는 0바이트 파일이다 | `migrate`가 지우고 보고서에 내며 `--rollback`이 다시 만든다 | 13.2, 13.3 |
| F | 6 | 이슈 자동 모드의 잡 확인(Python판은 sqlite) | `fullops-issues/status.json`의 `enabled`와 `job.status`만 본다 | 13.2 |
| F | 7 | `doctor`·`install --check`의 '네트워크 없이 본다' | `FULLOPS_OFFLINE=1`이면 호스트 CLI를 부르지 않고 '모름'으로 둔다 | 8.1, 10.3, 10.6, formats 8 |
| F | 8 | fake-host 방식의 전제가 실제 CLI가 PATH에 있는 PC에서 깨진다 | install·doctor 단계는 PATH를 가짜 폴더 하나로 좁힌다. `Sandbox::command`가 실제 호스트 CLI·npx가 든 폴더를 PATH에서 뺀다 | 12.1, formats 9.1 |
| F | 9 | `plugin/`의 hook 등록 파일 | 정적 파일을 두지 않고 `xtask dist`가 `deps`의 표(`HOOK_TIMEOUTS`, `pre_tool_matcher`)에서 만든다 | 10.1, 10.5 |
| F | 10 | `xtask dist`의 인자 | `--root`, `--target`, `--prebuilt`, `--no-validate` | 10.5 |
| F | 11 | `init` 다시 실행(주석을 보존하는 TOML 편집 크레이트가 없다) | 최상위 키 줄만 바꾸고 역할 표를 끝에 덧붙인다. `[git]`은 바꾸지 않는다 | 10.6 |
| F | 12 | '심볼릭 링크 대상은 거부한다'의 범위 | `.fullops-squad`·`fullops.toml`이 링크면 전체 거절, 엔트리 문서나 개별 템플릿이 링크면 그 대상만 건너뛴다 | 10.6 |
| F | 13 | dev 모드 `primary_branch`의 출처 | 실행한 체크아웃의 브랜치(detached면 `mode`는 거절) | 10.6 |
| F | 14 | `init --local-only`의 역할 브랜치 | 만들지 않는다 | 10.6 |
| F | 15 | 1.24.0 coor 모드의 `primary_role`과 `제품 기획 역할` | `kind = "coordinator"`로 옮기고 `primary_role`은 적지 않는다. `kind = "design"` | 13.2 |
| F | 16 | 설치 기록의 `complete` | 건너뛴 단계가 있으면 `false`. `--only`는 이전 값을 잇는다. `deps.toml`이 바뀌면 다른 호스트의 값도 내린다 | 10.3, formats 6 |
| F | 17 | `install --check`가 목록을 읽지 못했을 때와 grok·agy의 id | 모름이면 빠졌다고 하지 않는다. 이름(`fullops`)만 맞아도 있는 것으로 본다 | 10.3 |
| F | 18 | 플러그인 루트 없이 고정 위치 실행본으로 실행한 실행본 단계 | 자기 자신을 복사하지 않는다 | 10.3 |
| F | 19 | `doctor`의 Git Bash 행과 agy 패키지 행 | Git Bash 행은 넣지 않았다(등록이 exec form이다). '활성 레포이고 설치 기록에 agy가 있다' | 10.6 |
| F | 20 | `upgrade`의 필수 적용 검사와 `--verify`의 종료 코드 | `applied_version`이 2.0.0보다 낮은 레포에서만. 통과 못 하면 2 | 10.6 |
| F | 21 | 버린 기능의 자산 | 넷을 싣지 않았다. 내장 `lint.json`의 `.fullops-squad/board/**` exclude는 남아 있다 | 11.3, 코드 문제 12 |
| F | 22 | 구동기에 `cargo xtask`와 동시 실행을 적을 방법이 없다 | Q9와 N2의 일부는 `crates/fullops/tests/bundle_f.rs`가 한다 | 12.1, 10.1 |
| F | 23 | `names = ["*"]` | `--skill *`를 글자 그대로 넘긴다(미정-M12) | 9.5, 16 |
| F | 24 | 패키지의 `INSTALL.md` 원본의 자리 | `plugin/INSTALL.md`. `xtask dist`가 패키지 루트로 복사한다 | 10.1 |
| F | 25 | S-04가 부를 진입점 | `cmd::runtime_stage(plugin_root)` | 10.2, formats 8 |
| F | 26 | `docs/formats.md`에 없는 것(`deps`의 표와 함수, `hosts`의 두 함수, 홈과 공용 디렉터리의 새 경로, 관리 블록 표식) | 적었다 | formats 2·6·8 |
| F | 27 | `LICENSE`와 매니페스트의 `license`·`repository` | `LICENSE`가 없다. `license`는 넣지 않았고 `repository`는 `tourbut/fullops` | 10.5, 17 H15 |
| F | 28 | `xtask dist`가 저장소 루트에 만드는 `dist/`와 카탈로그 둘 | 저장소에 넣지 않았다 | 10.5, 17 H16 |
| F | 29 | POSIX 런처의 실행 비트(Windows에서 만든 커밋) | `git update-index --chmod=+x`가 필요하다. `dist`는 POSIX에서만 실행 비트를 준다 | 10.5 |
| G | 1 | 12.4절의 '대표 입력 12개'(나열은 13개)와 '주요 명령'의 목록 | 13개. `rules --json`과 `status --json` | 12.4 |
| G | 2 | git·orca 호출 수와 파일 쓰기 수를 세는 법(대리 실행 파일이 없다) | `GIT_TRACE2_EVENT`, fake-orca의 `calls.jsonl`, 두 `fullops/` 폴더의 바뀐 파일 수. 세는 실행은 따로 한다 | 12.4 |
| G | 3 | 시나리오 형식에 DF를 적는 자리가 없다 | 12.2절 행의 DF, '더 나음', 1.24.0 칸의 `-`로 행 단위로 가린다 | 12.1 |
| G | 4 | 1.24.0의 caveman 경고(DF-12)가 모든 `session_starts`에서 회귀로 잡힌다 | py가 경고이고 rs가 이어지는 `session_starts`는 DF-12로 본다 | 12.1 |
| G | 5 | 흐름 동사의 판정 어휘가 py와 rs에서 다르다 | 흐름(이어짐·멈춤)만 견준다. hook 동사는 판정 종류를 견준다 | 12.1 |
| G | 6 | '병합된 과제 수'와 'lead가 받은 차단 수'를 세는 법 | 통합 기준 ref의 `<KEY> 구현` 커밋의 키 수. lead 단계 가운데 차단·거부인 수 | 12.4 |
| G | 7 | 1.24.0의 분류는 설계 역할이 있어야 돌고 오프라인이면 폴백이다 | py 구동기가 fake-curl과 가짜 키로 그 한 호출만 돌린다. 없으면 `architecture`를 등록한다 | 12.1 |
| G | 8 | 1.24.0의 lead Stop이 `worker-list`를 묻는다 | py 구동기가 `worker-list` 규칙 하나를 유지한다 | 12.1 |
| G | 9 | 1.24.0에는 준비 커밋·동기화·병합 명령이 없다 | `lead_dispatches`·`lead_merges`가 스킬 절차를 셸 도구 호출로 수행한다 | 12.1 |
| G | 10 | py의 PostToolUse 알림(DF-2) | 판정에 넣지 않는다. bench의 `pre_*`는 두 hook의 합이다 | 12.1, 12.4 |
| G | 11 | 1.24.0의 `stop_hook_active`(DF-11) | 막힌 세션에 다음 사용자 입력 전까지 참으로 싣는다 | 12.1 |
| G | 12 | 1.24.0에 대응이 없는 단계 | '기준선 없음'으로 센다 | 12.1 |
| G | 13 | `report.md`의 표 | 합격 점검 표와 '끝까지 간 정도' 표를 앞에 더했다 | 12.1 |
| G | 14 | rs 구동기의 흐름 동사가 `env`를 넘기지 않는다 | 세션 핸들이 있는 lead는 `runs_fullops`로 적는다 | 12.1, formats 9.4 |
| G | 15 | 시나리오 파일 이름과 ID | 이름의 첫 `-` 앞이 12.2절의 ID다 | 12.1 |
| G | 16 | 비활성 레포의 목표 15ms가 프로세스 바닥값과 거의 같다 | 합친 뒤 다시 재고 정한다 | 12.4, 16(M9) |
| G | 17 | testkit의 `bin_path`가 `target/<profile>/deps/`를 가정한다 | `xtask`가 자신을 `deps/`에 복사해 다시 실행한다(`rerun_in_deps`). 2026-11-15: rustc 1.100의 새 빌드 배치(`<프로필>/build/<패키지>/<해시>/out/`)에서 깨져, `bin_path`가 위쪽의 `debug`·`release` 폴더를 찾게 고치고 `rerun_in_deps`를 지웠다 | 문서에 적지 않음(구현 세부) |
| H | 1 | 설계는 패널을 TypeScript라고 적었다 | 빌드 단계와 npm 의존이 없는 JS(`worker.mjs`)와 HTML 한 파일 | 10.1, 14 |
| H | 2 | 계약 문서에 매니페스트의 파일 이름과 필드가 없다 | `orca-plugin.json`, `manifestVersion` 2, `contributes.panels`, `capabilities`, worker의 `activate` | contracts/orca 5 |
| H | 3 | 패널 프레임이 두 가지다(데스크톱의 격리 게스트, 브라우저 클라이언트의 srcdoc) | 인라인만 허용하는 쪽에 맞춰 CSS와 JS를 `index.html` 하나에 넣었다 | contracts/orca 5, 10.1 |
| H | 4 | `orca plugin check`는 components 패널만 그려 본다 | HTML 패널의 화면은 `plugin shot`이나 미리보기로 본다 | contracts/orca 5 |
| H | 5 | 미정-M4: worker가 fs로 읽을 수 있는가 | 코드로는 제한이 없다고 보고 fs로 읽게 만들었다. 실행으로는 확인하지 못했다. `status --json` 대안은 만들지 않았다 | 16(M4) |
| H | 6 | 패널이 어느 레포를 보여 주는가 | 워크스페이스에서 찾은 레포 가운데 활성 표식이나 `status.json`이 있는 것. 초점 워크스페이스의 레포를 먼저 | 10.1 |
| H | 7 | 갱신 방식 | 패널이 5초마다 worker에게 묻는다 | 10.1 |
| H | 8 | `status.json`의 `v`가 1보다 클 때 | 그리지 않고 '새 형식이다'를 보여 준다 | 10.1 |
| H | 9 | 매니페스트의 id와 version | `fullops-panel`, `2.0.0` | 17 H14 |
| H | 10 | Orca 밖의 미리보기 | `window.orca`가 없으면 `src/preview.js`의 표본으로 그린다 | 10.1 |
| H | 11 | `xtask dist`의 G4 검사와 패널의 `.js`·`.mjs` | 패널을 뺀다 | 10.5 |
| J | 1 | `PacketInput`에 인박스 템플릿 글이 없다 | `build_packet_from(input, template)`을 옆에 더했다 | 8.14, 10.2, formats 8 |
| J | 2 | `rebuild_packet`의 반환에 거절이 아닌 실패를 실을 자리가 없다 | 규칙 이름 `packet`, `exit`가 4 또는 1인 `Refusal`. `task recover`는 알리고 계속한다 | 8.4, 8.14, formats 7·8 |
| J | 3 | `JevCurl`이 `--env-file`을 받을 방법이 없었다 | J가 키 찾는 순서를 자기 쪽에 한 번 더 구현했고 `JevCurl::default()`를 부른다(C의 `JevCurl::at`을 쓰지 않는다) | 코드 문제 10 |
| J | 4 | 응답 검증과 요청 본문의 글 규칙 검사가 누구의 일인가 | `find`·`context`도 자기 쪽에서 검증하고 `error = "response"`로 폴백한다 | 8.14 |
| J | 5 | 시나리오로 적을 수 없는 확인(`input_sha256`, 파일 300개, 동시 실행) | `crates/fullops/tests/explore.rs`가 같은 레포에서 잇는다 | 12.1, 10.1 |
| J | 6 | `context --paths`의 상대 경로 기준 | 레포 루트. 거부된 경로의 `sources` 값은 `unavailable` | 8.14 |
| J | 7 | `context` 3번의 '34번째 줄 이후' | 35번째 줄부터 찾는다(1.24.0과 같다). 한 줄도 못 실으면 `too large` | 8.14 |
| J | 8 | 색인 항목의 `read_error` 값 | `not utf-8`, `unreadable`. 다음 실행에서 다시 읽는다 | 8.14, formats 5.5 |
| J | 9 | `packet build`의 사유와 근거 이름, '합쳐 64개'의 순서 | `seed definition` 등 여섯 이름. 정의 이름을 먼저 넣고 낱말을 정렬해 채운다 | 8.14 |
| J | 10 | 필수 문서 여섯 가운데 없는 파일 | 설계 그대로 `partial`이고 J-12에 걸린다 | 8.14(알려 둘 결과) |
| J | 11 | 65,536바이트를 넘는 파일 하나로 패킷이 `partial`이 된다 | 설계 그대로다 | 8.14(알려 둘 결과) |
| J | 12 | 지시서 파일도 문자 검색 대상인가 | 대상이다. 지난 패킷 블록을 뺀 글을 훑는다 | 8.14 |
| J | 13 | 패킷 블록의 '줄 <근거 줄들>'의 길이와 빈 '미확인' | 앞 12개와 `…`. 0건이면 줄을 쓰지 않는다. `## 완료 보고`가 없으면 끝에 붙인다 | 8.14 |
| J | 14 | J-04 문구의 '달라진 머리 필드' | `role`을 더했다 | 8.14 |
| J | 15 | `error` 값과 `usage.calls` | `unsafe`를 더했다. `context`도 같은 낱말. 실패한 호출도 센다 | 8.14, formats 3.7 |
| J | 16 | 읽히지 않는 옛 파일의 `history/` | 덮어쓰기 표대로 옮긴다(`keep_history`는 항상 참) | 8.14, formats 3.7 |
| J | 17 | `packet check`를 직접 실행할 때의 대상과 `--head` | 이 체크아웃. `--head`는 조상 검사의 기준 커밋만 바꾼다 | 8.14 |
| J | 18 | 색인의 `config_sha256`에 넣을 제외 목록의 글 | J가 `lint.json`의 `exclude`를 한 번 더 읽어 해시한다 | 문서에 적지 않음(형식은 formats 5.5 그대로) |
| J | 19 | 명시 경로의 '추적 중 변경 경로' | `git status`에서 미추적이 아닌 항목 | 8.14 |
| J | 20 | `history/`를 커밋하지 않게 하는 줄 | 내장 `.gitignore`에 `docs/evaluations/jev/history/`가 있다 | formats 3.7 |

건수는 163건이다(B 20, C 25, D 23, E 18, F 29, G 17, H 11, J 20). 그 가운데 문서에 옮긴 것이 154건이고, 코드 문제로만 넘긴 것이 7건(C3, C25, D12, D16, E6, E9, J3), 문서에 적지 않은 구현 세부가 2건(G17, J18)이다. 문서에 옮긴 것 가운데 B4, C4, C6, C17, D4, E2, F21의 7건은 지금 동작을 적으면서 코드 문제에도 올렸다.

### 7.2 새 규칙 ID와 `fullops rules`

| ID | 내는 명령 | 뜻 | 정본 절 | `fullops rules`의 표 |
|---|---|---|---|---|
| `RV-01`~`RV-10` | `review check` | 8.9절 check의 실패 항목 1~10번 | 8.9 | 없음 |
| `RV-00` | `review`의 그 밖의 거절 | 대상 없음, 폴더가 이미 있음, `waive`·`cleanup`·`supersede`의 전제 위반 | 8.9 | 없음 |
| `HD-01`, `HD-02` | `resume`, `completion set-sha` | 보류된 대상 없음. 모르는 메시지 ID·이미 통합된 completion·풀 수 없는 SHA | 8.8 | 없음 |
| `DC-00`~`DC-03` | `decision` | 없는 결정 ID, SHA 불일치, 만료, 허용 밖의 답한 사람 | 8.10 | 없음 |
| `M-11`(재사용) | `sync` | 반영하지 못한 역할 | 8.8 | 없음 |
| `M-02`(재사용) | `hold` | 대상 completion 없음 | 8.8 | 없음 |
| `FullOps[publish]`, `FullOps[sync]` | `dispatch` 3·4단계 | 기록 게시와 대상 동기화의 거절 | 8.5 | 없음 |
| `FullOps[wait]` | `wait` | 열린 Run이 여럿인데 `--run`이 없다 | 8.6 | 없음 |
| `FullOps[LINT]` | `lint` | 작업 트리가 더럽다 | 8.11 | 없음 |
| `FullOps[install]` | `install` | 마켓플레이스 출처 충돌 | 10.3 | 없음 |
| `FullOps[migrate]` | `migrate` | 전제 위반 | 13.2 | 없음 |
| `FullOps[packet]` | `task recover`의 알림 글 | `rebuild_packet`의 거절이 아닌 실패 | 8.14 | 없음 |

정리: `fullops rules`가 내는 표는 `fullops_core::rules::RULES`, 곧 hook 규칙 34개(S·P·T·X·F)뿐이고 설계 7.5절의 표와 같다. CLI의 거절 ID는 처음부터 그 표에 없었다(RT, H, D, R, M, J 계열도 없다). CLI 거절 ID의 정본은 설계 8절(과 10·13절)의 명령별 절이고, 위의 새 ID도 그 절에 적었다. 그래서 "규칙 표에 없는 ID가 출력에 나온다"는 뜻의 어긋남은 없다. 다만 번호가 없는 단계 이름 일곱(`publish`·`sync`·`wait`·`LINT`·`install`·`migrate`·`packet`)은 `FullOps[<규칙>]` 자리에 규칙 ID가 아닌 글이 온다. 번호를 줄지는 정하지 않았다(`docs/formats.md` 7절에 목록이 있다).

### 7.3 미정과 사람 결정

- 미정(16절): M6(Jev의 전송 스키마)과 M7(산출물 인덱스 표의 열 문법)을 닫아 표에서 내렸다. M4에 묶음 H가 코드로 확인한 것과 남은 확인(실행)을, M9에 첫 측정의 바닥값을 적었다. M3(`--timeout-ms`의 최솟값과 0의 뜻)과 M12(`--skill *`, `agy plugin list --json`의 형태)에 남은 확인을 더했다.
- 사람 결정(17절): H14(패널 플러그인의 id·버전과 배포 자리), H15(`LICENSE`와 매니페스트의 `license`·`repository`), H16(`xtask dist`의 산출물과 카탈로그를 어느 브랜치에 두는가), H17(Windows의 프로세스 트리 종료를 Job Object로 할 것인가. unsafe 또는 `windows-sys`가 필요하다), H18(`migrate --rollback`이 `fullops.toml`을 `fullops.toml.rolled-back`으로 바꾸는 것)을 더했다. 모두 열림이다.
- 설계에 열린 문제로 적은 것 하나: 12.2절 J1의 둘째 경우(B7). lead의 X-01에서 병합으로 들어온 커밋을 뺄지 정해야 한다.

### 7.4 문서를 고치지 않고 코드 문제로 넘긴 것

구현이 설계의 의도와 어긋나 보여 설계 쪽을 구현에 맞추지 않은 것이다. 통합 담당이 고치거나, 고치지 않기로 하면 그때 설계를 바꾼다.

| # | 묶음 | 자리 | 문제 | 설계의 근거 |
|---|---|---|---|---|
| 1 | C | `fullops-core/src/flow.rs`의 `record_message` | core가 시스템 시계를 직접 읽는다(시그니처에 시각 인자가 없다) | core는 시계·파일·프로세스에 닿지 않는다 |
| 2 | C | `fullops-core/src/flow.rs` 563줄 | 본문의 SHA가 여럿일 때 조상 판정 없이 브랜치 tip과 같은 것을 고른다 | 8.6절: 나머지를 모두 조상으로 가지는 하나 |
| 3 | B·C·D | `hook/facts_real.rs`, `cmd/done.rs`, `cmd/lint.rs`의 `default_start` | `changed()`·`pass_covers`·시작점 계산이 세 곳에 따로 있다 | 6.6절: X-01과 `done`이 같은 함수를 쓴다 |
| 4 | E | `cmd/review.rs` 562줄 | check 9번의 `config_sha256` 비교가 없다(D가 정의한 값으로 계산할 수 있다) | 8.9절 check 9번 |
| 5 | E | `cmd/merge.rs` 309줄 | lead가 coordinator 브랜치에 있으면 리뷰 파일이 병합 기록 커밋에 들어가지 않는다 | 8.8절 M-08 |
| 6 | C | `cmd/status.rs` 71줄 | `status`가 `landed_at`을 쓸 때 `drift`를 세지 않는다(`settle`과 같은 일을 하지 않는다) | 8.8절 끝 문단 |
| 7 | B | `fullops-core/src/rules/stop.rs` 162줄 | X-04가 `logs/`의 r0~r9만 본다 | 7.5절 X-04 |
| 8 | D | `cmd/doc.rs` 315줄 | `doc stamp`의 `updated`가 UTC 날짜다 | 8.12절: `updated`를 오늘로 |
| 9 | D·E | `cmd/lint.rs` 303줄 | `lint`의 깨끗함 검사에 기록 경로 예외가 없어, 미커밋 리뷰 파일이 있는 기본 워크트리에서 M-07의 lint가 거절된다(병합 결과의 tree가 다를 때) | 8.8절 M-07·M-08 |
| 10 | C·J | `cmd/find.rs`의 `jev_curl`, `fullops-ext/src/jev.rs`의 `unsafe_text` | `find`·`context`가 `JevCurl::default()`를 불러 `--env-file`로 준 키가 실제 호출에 닿지 않는다. 키 찾는 순서와 본문 글 검사가 두 곳에 따로 있다 | 9.3절: 키를 찾는 순서는 `--env-file`이 먼저. 구현은 `fullops-ext::jev` 하나 |
| 11 | D·F | `crates/fullops/assets/repo/docs/deliverables/README.md` | 내장 인덱스 템플릿에 front matter가 없어, 인덱스의 상태 칸을 고친 커밋이 DOC-003에 걸린다 | 8.11절 DOC-003, 8.12절(인덱스 상태는 사람이 고친다) |
| 12 | F | `crates/fullops/assets/repo/lint/lint.json` | 버린 기능의 `.fullops-squad/board/**` exclude가 남아 있다 | 17절 H6 |

## 8. 검증에서 드러난 것과 고친 방식 (2026-11-14~15)

여덟 묶음을 합친 뒤 통합 담당 다섯(I1 hook, I2 설치·비교, I3 탐색, I4 hook 쪽 확인, I5 흐름·리뷰·lint)이 묶음마다 따로 구현한 곳을 하나로 모으고 `pending` 단계를 풀었다. 그 뒤 검증자 여섯이 실제 바이너리로 결함을 찾았고(R1~R6), 영역별 수정 담당이 고치고 있다. 이 절은 (1) 통합이 정한 것, (2) 7.4절의 코드 문제 12건이 어떻게 됐는가, (3) 안내 문구·스킬·문서 영역(F6)이 고친 것, (4) 결함마다 고친 방식(다섯 영역의 수정, 흐름 쪽 다섯 바퀴, 비교 반영과 그 반박 확인)을 적는다. 검증에서 드러난 설계의 구멍과 그 상태는 `docs/design.md` 16.1절에, 남은 사람 결정은 17절 H19~H28에 있다.

### 8.1 통합이 정한 것

| # | 무엇을 | 어떻게 정했나 | 절 |
|---|---|---|---|
| 1 | 변경 계산이 세 곳에 따로 있었다 | `fullops/src/hook/changes.rs` 하나로 모았다(`GitGate`, `start_candidate`, `start_point`, `merged_in`, `changed`, `pass_covers`). hook은 호출 상한을 준 창구로, `done`과 `lint`는 상한 없는 창구로 부른다 | 6.6, 10.2 |
| 2 | `changed()`의 코드 파일 판정 기준 | 시작점 커밋의 `[code]`와 `lint.json`의 `exclude`. hook이 상한 때문에 그 blob을 읽지 못하면 작업 트리의 설정. 대상 후보가 없으면 blob을 읽지 않는다(7.1번 표의 B 행 서술을 뒤집었다. 검증 보고 R1-10) | 6.6 |
| 3 | 시작점 후보가 없을 때 | hook은 판정하지 않고(Unknown, 통과) CLI(`done`, `lint`)는 바닥을 쓴다. 후보가 `HEAD`와 같으면 바닥을 계산하지 않는다 | 6.6 |
| 4 | 12.2절 J1의 둘째 경우(로컬 기본 브랜치에만 병합. 7.3절에 열린 문제로 적었던 것) | lead의 `changed()`가 통합 위치 `PushLeft`인 통합 대기 보고의 SHA가 바꾼 파일을 뺀다. 그 경우의 차단은 X-06이다. 파일 단위라 lead가 같은 파일을 병합 뒤에 고친 변경은 놓친다(검증 보고 R1-7로 다시 올라왔다) | 6.6, 7.5 |
| 5 | X-05 (a)와 X-06의 순서 | lead의 Run에서 통합 위치가 `Landed`인 통합 대기 보고의 메시지는 미처리로 세지 않는다. 미처리 메시지가 있는 통합 대기 보고는 첫 Stop이 X-05 (a), 다음 Stop이 X-06이다 | 7.5 |
| 6 | S-04의 효과 | 프로세스를 띄우지 않고 hook 프로세스 안에서 `cmd::runtime_stage`를 부른다. 프로세스 방식은 다른 빌드가 도는 PC에서 SessionStart가 0.9~1.9초 걸렸고, 플러그인 루트에 이 OS의 바이너리가 없으면 조용히 실패했다 | 7.5, 10.2 |
| 7 | `record_message`의 시그니처 | `(state, run, msg, at, resolve, branch_tip, is_ancestor)`. core가 시계를 읽지 않고, 본문의 SHA가 여럿이면 나머지를 모두 조상으로 가지는 하나를 고른다 | 8.6, 10.2, formats 8 |
| 8 | `config_sha256` 계산 | `fullops_core::lint_rules::config_sha256` 하나. `review check` 9번이 리뷰 base 시점의 `lint.json` blob으로 비교한다 | 8.9, 8.11, 10.2 |
| 9 | lint의 깨끗함 검사 | 기록 경로의 미커밋 변경은 세지 않는다(M-03과 같은 예외). 미커밋 리뷰 파일이 있는 기본 워크트리에서 M-07의 lint가 거절되던 것을 고쳤다 | 8.11 |
| 10 | `status`가 통합이 확인된 보고를 닫을 때 | `settle`과 같은 `mark_landed`를 써서 `landed_at`과 `drift`를 함께 쓴다 | 8.8, 10.2 |
| 11 | Jev 호출의 키 찾기와 제공자 결정 | `JevCurlAt` 한 곳. `find`·`context`도 `JevCurl::at`으로 만든 `Judge`를 쓴다. 보내기 전 글 규칙은 `explore::sendable_text` 하나다. env 파일의 줄 형식을 적었다 | 9.3, 10.2 |
| 12 | `GitCli::blob_prefixes` | 크기를 먼저 묻고(`cat-file --batch-check`) 크기 합 16MiB마다 `cat-file --batch` 하나로 읽는다. P11의 '요청 1건'은 읽은 blob 수로 센다 | 10.2 |
| 13 | `proc::run`: 직접 띄운 프로세스가 끝났는데 자손이 파이프를 쥐고 있을 때 | 200ms만 더 읽고 `Exited(코드)`를 돌려준다(묶음 D는 제한 시간에 `TimedOut`으로 정했었다) | 10.2, formats 8 |
| 14 | 시나리오의 단계 키 `hook_args`·`df`·`py`, 흐름 동사의 `env`, `FULLOPS_TESTKIT_BIN_DIR` | 12.1절 '통합이 정한 것'과 formats 9.3·9.4절에 적었다. `xtask compare`는 단계 단위로 가리고 py 구동기가 끝까지 돌지 못한 시나리오를 실패로 센다 | 12.1, formats 9 |
| 15 | 내장 `lint/lint.json`의 exclude | 버린 기능의 `.fullops-squad/board/**`를 지웠다 | 11.3 |
| 16 | `install`의 인자 조합과 계획 | `--prune`·`--rollback`·`--remove-hooks`는 `--dry-run`·`--check`와 함께 주면 사용법 오류다. `--dry-run` 계획에 사용자 홈에 쓰는 파일(`deps.toml`, `install.json`, `skill-backups/`, `deps-state.json`)도 나온다. 스킬 백업에 실패한 묶음은 설치하지 않는다 | 10.3 |
| 17 | `migrate --rollback --dry-run` | 실행하지 않고 사용법을 낸다(되돌리기에는 미리 보기가 없다) | 13.3 |

통합 담당이 확인만 하고 코드를 설계대로 둔 것(열린 채 남은 것)은 `docs/design.md` 16.1절의 '통합에서 넘어온 채 열려 있는 것'에 있다.

### 8.2 7.4절의 코드 문제 12건

| # | 문제 | 지금 |
|---|---|---|
| 1 | `record_message`가 시계를 직접 읽는다 | 고쳤다(8.1의 7) |
| 2 | 본문의 SHA가 여럿일 때 조상 판정이 없다 | 고쳤다(8.1의 7) |
| 3 | 변경 계산이 세 곳에 따로 있다 | 고쳤다(8.1의 1) |
| 4 | `review check` 9번의 `config_sha256` 비교가 없다 | 고쳤다(8.1의 8) |
| 5 | lead가 coordinator 브랜치에 있으면 리뷰 파일이 병합 기록 커밋에 들어가지 않는다 | 남았다(`cmd/merge.rs`의 shortcut 주석) |
| 6 | `status`가 `drift`를 세지 않는다 | 고쳤다(8.1의 10) |
| 7 | X-04가 `logs/`의 r0~r9만 본다 | 남았다(`rules/stop.rs`의 shortcut 주석) |
| 8 | `doc stamp`의 `updated`가 UTC 날짜다 | 남았다(`cmd/doc.rs`의 shortcut 주석) |
| 9 | `lint`의 깨끗함 검사에 기록 경로 예외가 없다 | 고쳤다(8.1의 9) |
| 10 | `find`·`context`의 `--env-file` 키가 실제 호출에 닿지 않는다 | 고쳤다(8.1의 11) |
| 11 | 내장 산출물 인덱스 템플릿에 front matter가 없다 | 남았다 |
| 12 | 내장 `lint.json`에 `board/**` exclude가 남았다 | 고쳤다(8.1의 15) |

### 8.3 안내 문구·스킬·문서 영역(F6)이 고친 것

| 보고 | 무엇을 | 어떻게 | 절 |
|---|---|---|---|
| R6-3 | S-01의 역할 안내가 1.24.0보다 약했다 | `messages::hook::role_guide(guide, sub, split)`에 1.24.0 `BRIEF`·`PRODUCT_BRIEF`의 항목을 `fullops` 명령으로 되살렸다(묻는 기준, `ask`, `worker_done` 한 번과 종료 차단, 설계 보고 형식, tester의 제품 코드 금지, coordinator의 질문 위임과 묶음 승인, dev 주 담당의 범위 확인과 리뷰). `routing = "split"`이면 설계 좌석은 제품 기획자의 글을, coordinator와 worker는 책임 분리의 글을 받는다. 테스트 레벨 문구를 `TEST_BRIEF` 수준으로 되돌렸다. 넣지 않은 것: 현황판 단계(버린 기능), 병합 SHA는 리뷰한 SHA(M-04가 강제), 로그 재독 간격(`wait`가 흡수) | 7.7 |
| R6-4 | worker 질문에 답하는 길이 스킬과 안내에 없었다 | 스킬 `fullops-orca`에 "질문: lead가 전달한다" 절을 넣었다: `orca orchestration reply --id <메시지 ID> --body "<답>"`(계약 `docs/contracts/orca.md` 6절의 꼴), 설계·범위 질문은 새 키의 설계 과제로 설계 역할에 넘김, 사용자 결정은 `decision add --blocks <KEY> --blocks <메시지 ID>`. coordinator의 역할 안내에도 `reply` 명령을 넣었다. `wait`의 다음 안내 문구는 흐름 담당의 파일이라 고치지 않았다 | 7.7, 11.3 |
| R6-5 | caveman 주입이 비활성 레포에서 사라졌다 | 레포 주인이 1.24.0의 동작을 유지하기로 정했다. hook 진입이 표식이 없는 레포의 SessionStart에서 `rules::start_skill`(S-06의 조건과 읽기)만 부르고 caveman 글만 낸다. 그 밖의 이벤트는 그대로 아무것도 읽지 않는다 | 7.1, 7.5, 7.8, 11.1, 12.3 DF-12 |
| R6-8 | lint 기록이 없는 보고의 알림이 까닭을 `--no-checks`로 단정했다 | "lint 통과 기록이 없는 보고다(코드 변경이 없거나 `--no-checks`). 병합 때 `fullops merge`가 확인한다"로 바꾸고 실패 보고에는 내지 않는다. 문서만 바꾼 보고와 `--no-checks` 보고를 가르지는 않았다(`reported`에 사유 필드가 필요하다) | 8.6 |
| R6-9, R1-10 | 설계와 형식 문서에 통합 전 상태가 남아 있었다 | 8.1의 표대로 고쳤다. `fullops env link`를 스킬 `fullops-orca`의 bootstrap 절에 넣었다 | 6.6, 8.6, 10.2, 18.4 |
| R6-2(스킬 몫) | 설계 완료 뒤 구현 인박스를 배정하는 절차가 스킬에 없었다 | 스킬 `fullops-orca`에 "설계 완료 뒤" 절을 넣었다(병합 → 들어온 지시서마다 `dispatch <KEY> --role <역할> --agent … --model … --effort …`, tester는 구현 병합 뒤). `merge`와 Stop의 안내는 흐름·hook 담당의 몫이다 | 11.3 |

스킬 문서가 말하는 `fullops` 명령과 옵션은 인자 해석기와 다시 대조했다(없는 명령·옵션 0건). `crates/fullops/tests/bundle_f.rs`의 `skill_docs_name_real_commands_and_skills`가 옵션 이름까지 본다.

### 8.4 결함별 고친 방식

심각도는 검증 보고(R1~R6)와 비교 반박 확인의 판정이다. 바퀴마다 뒤집힌 결정은 마지막 것만 적고 '뒤집힘'에 한 줄로 이유를 남겼다. 지금 코드가 정답이다.

| 결함 | 심각도 | 고친 방식 | 반영한 절 |
|---|---|---|---|
| R1-1 `lint --from HEAD`의 빈 통과 기록을 M-05·`review check`가 받음 | high | `pass_covers`가 `pass.base`가 요구 시작점과 다르면 설정 지문도 본다. M-05의 `pass.json` 길과 `done`의 다시 실행 길이 시작점과 함께 부른다. check 9번에 'lint의 `merge_base`가 리뷰 base이거나 그 조상' | 설계 6.6, 8.8 M-05, 8.9 9번 |
| R1-2 `.gitattributes`·diff 설정이 추가 줄 검사를 끔 | high | diff 계열을 한 함수로 모아 속성·외부 diff·textconv·접두어를 고정. 남는 통로에는 '옛 글과 새 글이 다르면 모든 줄이 추가 줄' | 설계 8.11 4번, 9.1, formats 8 |
| R1-3 `-diff` 속성이 리뷰 줄 수를 0으로 | high | numstat도 고정 인자, `FileStat.binary`, 줄 수를 세지 못한 코드 파일은 리뷰 필요 | 설계 8.9, 9.1 |
| R1-4 날것 `git merge` 뒤 `fullops merge`가 게이트를 건너뜀 | high | 병합 기록 커밋이 있을 때만 건너뛴다. 없으면 M-04·M-05를 다시 판정하고, 이미 원격에 있으면 `ungated`로 표시한다. `--continue`도 게이트를 본다 | 설계 8.8, formats 8 |
| R1-5 결정의 답에 사람 증거가 없음 | high | 새 거절 DC-04(결정을 연 뒤의 사람 턴), 결정과 `waiver.json`의 `human_turn`·`via`, `decided_by`는 실제 답한 사람 | 설계 6.2.1, 8.9 waive, 8.10, formats 3.5·4.1, 17 H22 |
| R1-6 구현자 세션을 모르면 같은 세션 리뷰가 통과 | high | snapshot이 구현자 세션을 정하지 못하면 RV-00, check 4번은 `state.json`의 snapshot 값과 견줌 | 설계 8.9, formats 4.1 |
| R1-7 lead의 X-01이 병합된 파일을 경로째 뺌 | medium | 내용이 병합 SHA와 같은 파일만 뺀다(`diff(sha, HEAD)`에 없는 경로) | 설계 6.6 4번 |
| R1-8 원격이 먼저 나아가면 `merge` 다시 실행이 멈춤 | medium | M-03이 통합 기준 ref를 합치고 lint, 충돌은 종료 코드 3, 실패는 `reset --keep`. 오프라인 push 실패 안내 | 설계 8.8 M-03·M-09, 17 H27 |
| R1-9 옛 글에 NUL이 있으면 lint 검사를 건너뜀 | medium | 옛 글을 읽지 못하면 새 파일처럼 검사 | 설계 8.11 4번 |
| R1-10 6.6절의 코드 파일 판정 기준 문장이 코드와 반대 | low | 문서만 고침(F6) | 설계 6.6 |
| R2-1 커밋된 `remote`·`base`가 git 옵션으로 읽힘(임의 명령 실행) | critical | 설정 검증(원격 이름의 꼴, `check-ref-format`), git·Orca·`deps.toml` 값의 `-` 시작 거절과 `--`, 등록된 원격만, 온전한 refspec | 설계 6.1.1, 9.1, 9.2, 10.7, formats 3.1·8, 17 H24 |
| R2-2 Windows 별칭 이름으로 비밀 파일이 Jev로 감 | high | 끝 점·공백을 떼고 `:` 조각 거절, 실제 이름으로 다시 검사 | 설계 8.14 |
| R2-3 글 규칙이 흔한 비밀 꼴을 놓침 | high | 이름·접미사·따옴표·토큰 꼴을 넓히고 경로 목록을 더함. 색인 `parser`를 `map-v2`로 | 설계 6.3, 8.14, formats 5.5, 17 H23 |
| R2-4 `route --request-file`이 레포 밖 파일을 읽음 | high | 레포 안이고 경로 규칙을 통과한 파일만, 레포 상대 경로로 기록 | 설계 6.1.4, 8.3, formats 3.4 |
| R2-5 필수 문서가 없으면 J-12가 배정을 계속 막음 | medium | 만들 때 읽은 항목만 '없음'으로 건다 | 설계 8.14 J-12, 12.2 P14 |
| R2-6 `.env`의 BOM이 키를 가림 | low | BOM을 뗀다 | 설계 9.3 |
| R2-7 PATH의 상대 항목에서 레포 안 실행 파일이 돎 | high | `proc::find_program`이 절대 경로 항목만 보고 `proc::run`이 전체 경로로 띄운다 | 설계 9.3, formats 8, 17 H24 |
| R2-8 `route`에 `--env-file`이 없음 | low | 더했다 | 설계 8.3, formats 8 |
| R3-1 키 없는 보고가 있으면 X-06이 풀리지 않음 | high | 문구에 메시지 ID, 탈출구에 `completion set-sha … --key`와 `hold --completion <ID>`, `hold`가 KEY 없이 받음 | 설계 7.5 X-06, 8.8, formats 8 |
| R3-2 대소문자·junction 경로가 T-05·T-06·T-10을 지남 | high | `Facts::real_path`로 실제 경로를 풀고 규칙 이름을 정본 표기로 | 설계 7.4, 10.2, formats 8 |
| R3-3 셸 분류가 감싼 명령을 못 풂 | high | 괄호·중괄호·백틱 구분자, 큰따옴표 안 치환, 제어 키워드·앞붙이 명령, 세 단계 중첩, `eval`·`iex`·`Start-Process`, `.ps1`. 남은 한계를 적었다 | 설계 7.4 2·3·4·5·7번, 17 H5 |
| R3-4 `commit -m<글>`을 `-a`로 읽음 | low | 값을 받는 옵션 앞의 `a`만 센다 | 설계 7.4 9번 |
| R3-5 `Purpose : research`를 못 읽음 | low | `Purpose\s*[:=]\s*`, T-04와 같은 함수 | 설계 7.5 T-08 |
| R3-6 agy의 stdin 기한이 등록 타임아웃보다 김 | low | `--event`가 있으면 읽기 전부터 그 이벤트의 기한 | 설계 7.1 |
| R4-1 병합 전 수정 배정이 막힘(탈출구가 서로를 가리킴) | high | 병합 전 `task reopen`(`unmerged_record`, 재오픈 준비 커밋, 거절 셋), lead의 reopen은 class와 무관하게 H-02 통과, `fix_round` 하나가 RT-02·M-04·M-07·review의 탈출구를 만든다. 뒤집힘: 반려된 설계 과제를 '설계 역할에 다시 보낸다'에서 '구현 역할의 수정 차수는 lead가 연다(1.24.0과 같다), 설계 역할 자신의 보고가 반려되면 `route --force --request`로 다시 맡긴다'로 바꿨다. 설계 역할은 코드를 고치지 않기 때문이다(T-07) | 설계 8.3, 8.4, 8.5, 8.8, 8.9 |
| R4-1 이어서: spec의 반려 정보 | - | 뒤집힘: spec에 `Rejected SHA`·`Review result`를 넣었다가 지웠다. 형식을 늘리지 않고 반려 사유를 요청 글 하나로 전한다 | 설계 8.5 |
| R4-1 이어서: `done` 뒤 실패한 차수 | - | 뒤집힘: reopen을 허용하는 안 대신 '그 차수의 완료 기록을 지시서로 다시 보내기'를 골랐다. 보통 실패와 같은 재시도이고 기록을 다시 쓰지 않는다 | 설계 8.5 D-02 |
| R4-2 미리 보기 뒤 `wait`가 병합한 보고를 되살림 | high | `Landed` SHA의 dispatch 없는 보고를 통합 대기로 되살리지 않는다 | 설계 8.6 |
| R4-3 같은 키를 다시 보고하면 `merge <KEY>`가 M-02 | medium | `--completion <가장 늦은 ID>` 안내, M-10이 이미 `Landed`인 앞선 보고도 닫는다 | 설계 8.6, 8.8 M-10 |
| R4-4 성공한 `dispatch`를 다시 실행하면 worker가 하나 더 뜸 | high | D-10 `same`(Build·Fix를 한 배정으로, `--reason limit`만 예외), `task recover`가 끊긴 배정을 `lost`로 | 설계 8.5, 17 H21 |
| R4-5 인박스 front matter 오류면 `done`이 검사를 건너뜀 | medium | R-04 `syntax`로 거절(`--failed`는 보낸다) | 설계 8.7 |
| R4-6·R4-7·R4-8 CRLF, BOM, 모르는 enum 값 | low | 줄 끝 보존, BOM 떼기, 타입 오류는 옮기지 않고 '새 형식'으로 거절 | 설계 6.5, formats 4.1, 17 H19 |
| R5-1 `migrate` 중간 실패가 두 판의 표식을 남김 | high | 쓰기 전에 모두 계산하고, `fullops.toml`을 `git mv` 바로 앞에 쓰고, 실패하면 기록대로 되돌리고, 끝나지 않은 전환을 알아본다 | 설계 13.2, formats 2 |
| R5-2 `install --rollback`을 S-04가 바로 다시 올림 | medium | `install.json`의 `pinned`, S-04 조건, `doctor` 알림 | 설계 6.4, 7.5 S-04, 10.3, formats 6 |
| R5-3 `migrate`가 심볼릭 링크 엔트리 문서를 일반 파일로 바꿈 | medium | 링크면 쓰지 않고 보고, 표식이 링크면 거절 | 설계 13.2 |
| R5-4 전환 뒤 기본 템플릿이 Python 명령을 안내 | medium | 1.24.0 기본 글 12개를 front matter·모드 블록을 뺀 본문으로 판별해 바꾸고, 고친 문서는 Python 명령 줄을 보고 | 설계 13.2, 17 H25 |
| R5-5 Python판 레포에서 `init`이 됨 | high | `FullOps[init]` | 설계 8.1, 10.6, formats 7 |
| R5-6 끝 표식 없는 블록에서 `init`이 글을 지움 | high | `block_span` 하나, 깨진 블록은 고치지 않음 | 설계 10.6 |
| R5-7·R5-9 되돌린 뒤 닫힌 결정이 남음, 결정 번호 겹침 | medium | 지난 사본과 견줘 닫힌 것을 뺌, 닫힌 결정까지의 최대 번호 + 1 | 설계 13.2 |
| R5-8 `--dry-run`에 `PLANS.md` 문법 오류가 없음 | low | 검사를 쓰기 전 점검으로 옮김 | 설계 13.2 |
| R5-10 되돌린 엔트리 문서의 바이트가 다름 | low | `migrate.json` v 2에 전환 전 글 전문과 쓴 글의 sha, 그대로면 바이트 복원 | 설계 13.3, formats 2, 17 H25 |
| R6-1 `route --request` 글이 저장되지 않음 | high | `routes/<KEY>.request.md`(비밀 무늬면 공용 디렉터리)에 저장해 `request_file`에 적고 준비 커밋에 넣음. 옛 기록은 D-02 `request` | 설계 6.1.4, 8.3, 8.5, formats 2·3.4 |
| R6-2 설계 완료 뒤 구현 지시서 배정 안내가 없음 | high | `flow::leftover`의 '배정되지 않은 지시서'를 X-07·`status`·`wait`·`merge`가 낸다(차수 인식). 스킬은 F6이 고쳤다. 뒤집힘: 안내를 '`task new` → `dispatch`'로 적었다가 `dispatch`만으로 바꿨다(설계 과제의 지시서는 H-02 때문에 설계 역할만 쓴다) | 설계 6.6, 7.5 X-07, 8.5, 17 H20 |
| R6-3·R6-4·R6-5·R6-8·R6-9 안내 문구·스킬·문서 | medium~low | 8.3절 표. R6-4의 `wait` 안내에 `reply` 절차를 붙이는 일은 남았다 | 8.3절, 설계 8.6 |
| R6-6 lead가 worker의 하위 Run을 가로챔 | medium | `wait --run`이 남의 Run을 `FullOps[wait]`로 거절, `status`는 lead 소유만, 정산된 전임 worker의 Run은 다시 배정된 worker가 이어받음 | 설계 8.6, 8.1 |
| R6-7 실패 보고를 처리하면 과제가 '보고됨'으로 남음 | high | `derive::last_failed`(차수 인식. `dispatches[].round`), `ready()` 4번과 '실패한 채 남은 과제' 안내 | 설계 6.2.1, 6.6, formats 4.1 |
| (흐름 바퀴) 설계 역할 재배정 뒤 `review check`가 RV-09 | medium | 설계 역할 좌석의 `lint --from` 기본은 인박스 base, 없으면 바닥(anchor를 쓰지 않음) | 설계 8.11 1번 |
| (흐름 바퀴) escalation이 끝난 dispatch를 실패처럼 보이게 함 | medium | 이미 `done`인 정산은 바꾸지 않고 `limit_escalated`만 | 설계 8.6, formats 4.1 |
| (흐름 바퀴) `Unknown`을 '없음'으로 내려 게이트를 건너뜀(`done`, `packet check`, `review`, `route`) | high | 읽지 못하면 거절(R-04 `syntax`, `FullOps[packet]`, 사용법 오류) | 설계 8.1, 8.3, 8.7, formats 7 |
| 비교: f1 `commit -am`이 미추적 캡처로 T-09 거부 | medium | `GitAdd { paths, update }`와 `CommitScope`로 git이 담을 항목만 본다 | 설계 7.4 9번, 7.5 T-09, 10.2, formats 8 |
| 비교 반박: 하위 폴더 cwd의 `add -A`·`$D` 등이 T-09를 지남(위 수정의 회귀) | high | 레포 전체 표식을 `.`에서 `:/`로 바꾸고 `stage`, `--pathspec-from-file`, 풀리지 않은 확장, 경로 없는 add를 레포 전체로 본다 | 설계 7.4 9번, 7.5 T-09 |
| 비교 반박: 날것 `orchestration dispatch`(`--inject` 없음)가 분류 안 된 Task를 배정 | medium | `OrcaWorkerStart`로 분류해 T-01(`--dry-run`만 통과). DF-28의 근거를 고침 | 설계 7.4 8번, 7.5 T-01, 11.1, 12.2 C5, 12.3 DF-1·DF-28, contracts/orca.md 2.9 |
| 비교 반박: py 구동기의 `fullops <sub>` 지름길이 1.24.0 판정을 가림, 판정이 같은데 붙은 `df` | low | 지름길을 지우고 a3·a4 6단계에 DF-26, p2 30·r4 14의 `df`를 지우고 r4 18을 DF-33으로 | 설계 16.1(비교), 12.2 A3·A4 |

## 9. 2.1.0: 패킷 기능을 뗐다 (2026-11-17)

레포 주인이 정했다. 이유는 둘이다. `<KEY>-packet.json`은 과제당 1~4MB이고 worker는 항목마다 `<KEY>-packet-outcomes.json`을 써야 해서 토큰만 쓴다. 그리고 새 판에는 패킷을 새로 켜는 길이 없었다(1.24.0의 `requires_packet`만 이어받았다). 설계 3절의 "탐색 패킷은 선택" 결정은 이것으로 거두었다.

### 9.1 뗀 것

| 무엇을 | 내용 | 절 |
|---|---|---|
| 명령 | `fullops packet build\|check`와 `cmd/packet.rs`, 명령 표의 줄 | 8.2, 8.14 |
| 검사 | `check_packet`(`PacketCheck::{Delivery, Completion}`)과 부르던 세 곳: `dispatch`의 D-12, `done`의 R-10, `review check`의 10번(`RV-10`). 번호는 다시 쓰지 않는다. `review check`의 항목은 1~9번이다 | 8.5, 8.7, 8.9 |
| 거절 ID | J-03과 J-10~J-17, 단계 이름 `FullOps[packet]`. J-01·J-02·J-04는 `find`·`context`의 것으로 남는다 | 8.1, 8.14 |
| 타입과 함수 | `Packet`·`PacketOutcomes`·`PacketCategory`·`PacketCheck`와 딸린 타입, `PacketInput`·`Source`·`SourceBasis`, `build_packet`·`build_packet_from`·`packet_block`·`with_block`·`packet_source_paths`·`source_sha256`, `parse_packet`·`parse_packet_outcomes`, `read_packet`·`read_packet_outcomes`, `rebuild_packet`, `Repo::packet_path`·`packet_outcomes_path` | 5, 10.2 |
| `Route.requires_packet` | 필드와, `route`가 1.24.0의 `docs/evaluations/jev/<KEY>-route.json`에서 그 값을 옮기던 코드, `migrate` 보고서의 "requires_packet이 켜진 옛 route 기록" 줄. 이미 커밋된 route 기록에 그 키가 남아 있어도 읽힌다(`Route`는 모르는 필드를 거절하지 않는다. 시험이 고정한다). 다음에 쓸 때 키가 사라진다 | 6.1.4, 8.3, 13.2 |
| `dispatch` | spec의 `; Packet: …` 필드, 준비 커밋에 `docs/evaluations/jev/` 파일을 넣던 것 | 8.5 |
| `task recover` | 패킷을 다시 만들고 `패킷 갱신` 커밋을 하던 단계. 출력과 JSON의 `packet` 필드 | 8.4 |
| 인박스의 패킷 블록 | 쓰는 코드(`--write-inbox`). `instruction_sha256`이 `<!-- fullops-packet:start -->`~`end` 블록을 빼고 계산하는 규칙은 남겼다: 2.0.x가 쓴 인박스가 남아 있을 때 지문과 과제 글이 달라지지 않게 한다 | 6.1.5 |
| 시나리오 | P1, P3~P6, P12, P14(파일도 지웠다). P2와 P13은 `find`·`context`만으로 고쳐 남겼다 | 12.2 |
| 스킬 | `fullops-work`의 패킷·처리 기록 안내 | 11.3 |

### 9.2 탐색 결과의 자리

`find`·`context`는 남는다. 결과 파일(`<KEY>-find.json`, `<KEY>-documents-find.json`, `<KEY>-context.json`)과 덮어쓰기 전 사본(`history/`)은 커밋되는 `.fullops-squad/docs/evaluations/jev/`가 아니라 Git 공용 디렉터리 `<git-common-dir>/fullops/explore/`에 쓰고 읽는다(`Repo::explore_dir`). 모든 워크트리가 같은 파일을 보고 커밋되지 않는다.

| 따라 바뀐 것 | 내용 | 절 |
|---|---|---|
| 준비 커밋 | 탐색 결과를 넣지 않는다. worker는 공용 디렉터리의 같은 파일을 본다 | 8.5 |
| 내장 `.gitignore` | `docs/evaluations/jev/history/` 줄을 뺐다. `assets::GITIGNORE_LINES`는 비었고 `migrate`가 `.gitignore`에 더하는 줄이 없다. `upgrade`의 필수 적용 `explore-history-ignore`도 뺐다 | 6.1, 10.6 |
| 출력의 경로 | 원본 체크아웃에서는 `.git/fullops/explore/<파일>`, 역할 워크트리에서는 절대 경로다(레포 밖이라 상대 경로로 줄이지 않는다) | 8.14 |
| 워크트리 사이의 재사용 | 결과가 워크트리마다 따로가 아니므로, lead 체크아웃에서 만든 결과가 있는 키를 역할 워크트리에서 다시 돌리면 `head`가 달라 J-04(`--force`)다 | 8.14 |
| 이미 커밋된 파일 | `.fullops-squad/docs/evaluations/jev/`의 옛 탐색 결과·패킷·처리 기록은 지우지 않고 읽지도 않는다. 레포의 `.gitignore`에 남은 `docs/evaluations/jev/history/` 줄은 해가 없다 | 6.1, 13.2 |

`.fullops-squad`라는 폴더 이름과 나머지 경로는 같은 판의 다음 변경(10절)에서 바꿨다.

## 10. 2.1.0: `.fullops` 자리와 문서 트리 (2026-11-17)

레포 주인이 정했다(명세 `docs/proposals/2.1.0-repo-folder-and-artifacts.md`). 근거는 실사용 레포 점검이다: `.fullops-squad/` 아래 커밋 파일 9,309개, `docs/evaluations` 약 850MB, 1.24.0의 기계 파일과 사람 문서가 한 곳에 섞여 있고, 과제 하나의 기록이 `handovers/logs/`, `routes/`, `reviews/`, `docs/evaluations/qa-reports/`, `docs/evaluations/jev/` 다섯 곳에 흩어져 있었다. 17절 H2의 "레포 폴더 `.fullops-squad/` 유지"를 뒤집었다. 유지한 이유(Python판과 같은 폴더로 공존)는 Python판 플러그인을 Claude Code·grok에서 지우면서 사라졌다.

### 10.1 바뀐 것

| 무엇을 | 내용 | 절 |
|---|---|---|
| 레포 폴더 | `.fullops-squad/` → `.fullops/`. 활성 표식은 `.fullops/fullops.toml` | 1, 4, 6.1, 17 H2 |
| 문서 트리 | `config/`(lint.json, review.json), `guide/`(FULLOPS.md, project.md, orca-agents.md, lint.md, rules/, roles/, agents/), `templates/`, `inbox/to_<역할>.md`, `tasks/<KEY>/{route.json, request.md, <역할>.r<n>.md, reviews/<head12>/, qa/}`, `docs/`(제품 산출물), `archive/`(1.24.0 기록), `local/` | 6.1 |
| 경로 모듈 | `fullops_core::layout`: `DIR`, `LEGACY_DIR`, 레포 상대 경로 함수, `is_record`, `REQUIRED_DOCS`, 옛 자리의 대응 `moved`·`rewrite`. `Repo::squad()`는 `Repo::dir()`이 됐고 경로 메서드는 `root.join(layout::…)`만 한다. src의 다른 곳은 `.fullops` 문자열을 만들지 않는다 | 6.1, 10.2, formats 2절 |
| 흐름 기록 | `derive.rs`·`hold.rs`·`review.rs`가 따로 갖던 목록(`handovers/`, `docs/evaluations/`, `routes/`, `reviews/`, `PLANS.md`)을 `layout::is_record`(`PLANS.md`, `inbox/`, `tasks/`) 하나로 바꿨다. 리뷰 대상의 '기록이라 열람하지 않는다'도 같은 판정이다 | 6.6, 8.9 |
| hook 규칙 | T-05·T-06은 `inbox/` 바로 아래 `.md`(템플릿 예외가 없어졌다), T-09는 `tasks/` 아래 커밋 후보 가운데 `tasks/<KEY>/qa/`의 미디어와 그 폴더의 `report.md`, T-10은 차수 이름의 새 과제 폴더(`tasks/<KEY>-FIX/qa/…`인데 `tasks/<KEY>/`가 있다), `terminal send`의 주입 판정은 글 안의 `inbox/to_` | 7.4, 7.5 |
| QA 보고서 | `docs/evaluations/qa-reports/<KEY>-test/report.md` → `tasks/<KEY>/qa/report.md`. `done`의 R-05, tester 안내, 스킬이 따른다 | 8.7, 11.3 |
| 옛 자리 레포 | 비활성. SessionStart의 안내, 명령의 `FullOps[layout]` 거절(`status`·`upgrade`는 안내와 종료 코드 0), `doctor`의 행. 판정은 `fullops_store::legacy_marker` | 7.1, 13.6 |
| `migrate --layout [--dry-run]` | 거절 조건, 표대로 옮기기, 추적 해제와 `.fullops/local/legacy/`, 글 고치기, exclude 보강, `.gitignore`, `applied_version`, 커밋 하나 | 13.6 |
| `migrate --from-python` | 옛 자리에서 전환한 뒤 전환을 커밋하고 같은 실행에서 자리 옮김을 한다(커밋 둘). 없는 템플릿은 옛 자리의 경로로 더한다 | 13.2 |
| `migrate --rollback` | 옛 자리에서만 한다. 새 자리에서는 거절하고 자리 옮김 커밋의 `git revert`를 안내한다 | 13.3 |
| `migrate --finalize` | 표식과 `git rm` 안내의 경로가 새 자리를 본다 | 13.5 |
| lint | DOC-002·DOC-003의 대상에서 `archive/`와 `tasks/*/reviews/`를 뺐다. 새 규칙 QA-001(ERROR), QA-002(WARNING) | 8.11 |
| `doctor` | `.fullops/` 아래의 '무시 목록에 있으면서 추적되는 파일' 알림 | 10.6 |
| `init` | 새 트리를 만든다. 레포 루트가 사용자 홈이면 거절한다 | 10.6 |
| 탐색 | 문서 색인에서 `archive/`를 뺐다. 필수 문서 여섯의 경로가 `guide/` 아래다 | 8.14 |
| 내장 템플릿 | `crates/fullops/assets/repo/`를 새 트리로 옮기고 글의 경로를 고쳤다. `lint.json`의 `exclude`는 `inbox/`·`tasks/`·`archive/`·`guide/roles/`·`docs/evaluations/`, `review.json`의 `exclude`는 `tasks/`·`archive/`·`*.bak`. `.gitignore`는 `.env*`·`!.env.example`·`local/`·`**/raw/` | 6.1, 11.3 |
| 스킬·관리 블록·패널 | `plugin/skills/**`와 `managed-block.md`의 경로, Orca 패널의 활성 표식 경로와 판 번호 2.1.0, npx 실행기의 표식 판정 | 10.4, 11.3 |

### 10.2 명세와 다르게 정한 것

| 무엇을 | 명세 | 구현 | 이유 |
|---|---|---|---|
| `legacy_marker`의 자리 | `layout::legacy_marker(root)` | `fullops_store::legacy_marker(root)`(와 `legacy_root(cwd)`) | `fullops-core`는 파일에 닿지 않는다(10.1절). 폴더 이름은 `layout`의 상수를 쓴다 |
| 옛 자리 레포의 `status`·`upgrade` | 거절에서 빼는 명령 | 안내를 내고 종료 코드 0 | 활성 표식 없이는 요약도 필수 적용 검사도 못 한다. 세션 시작의 `fullops status`와 npx의 `upgrade --repo`가 실패로 보이지 않게 한다 |
| 파일 옮기기 | 추적 파일을 `git mv` | 파일 이동과 `git update-index --index-info` 한 번 | 결과가 같다. 파일 9천 개에 `git mv`를 한 번씩 부르면 Windows에서 여러 분이 걸리고 인덱스를 그만큼 다시 쓴다 |
| 추적에서 빼는 범위 | jev, OCR 중간 파일, 무시 목록에 있으면서 추적되는 파일 | 그것과 새 `.gitignore` 템플릿에 걸리는 자리로 갈 파일(`raw/` 아래 등) | 옮긴 직후 `doctor`가 바로 알릴 파일을 만들지 않는다 |
| 추적되지 않는 파일 | `.env*`·`local/`을 옮긴다 | 그 둘은 같은 이름으로, 나머지(옛 무시 목록에 걸려 있던 파일)는 `local/legacy/`로 | 옛 폴더를 남기지 않는다. 새 자리의 무시 목록에 걸리지 않을 파일이 작업 트리를 더럽히지 않는다 |
| exclude 보강 | `config/review.json` | `config/lint.json`에도 같은 둘을 더한다 | 2.0.x의 템플릿은 `handovers/**`·`docs/evaluations/**`로 끝난 지시서와 QA 폴더를 코드 lint에서 뺐다. 그 자리가 `tasks/`로 갔다 |
| 글 고치기의 엔트리 문서 | 관리 블록 안의 경로 치환 | 관리 블록을 새 블록으로 바꾼다 | 블록은 fullops가 관리하는 글이고 새 블록이 새 경로를 담는다 |
| `--from-python`의 커밋 | 13.2절은 커밋하지 않았다 | 전환 커밋과 자리 옮김 커밋 둘 | 자리 옮김이 깨끗한 작업 트리에서 커밋 하나를 만드는 단계다. 커밋을 나눠야 자리 옮김만 revert한 뒤 기존 `--rollback`이 그대로 된다 |
| `handovers/` 아래 그 밖의 파일 | 표에 없다 | `archive/handovers/` | 인박스(`to_*.md`)와 틀이 아닌 것은 옛 기록이다 |
| T-10 | 언급 없다 | 차수 이름의 새 과제 폴더로 옮겨 남겼다 | 같은 과제의 QA를 차수마다 새 폴더로 흩는 것을 막는 규칙이다. 폴더의 자리만 바뀌었다 |

### 10.3 남은 것

- 사용자 레포의 안내 문서(`guide/**`)에 접두어 없이 적힌 상대 경로(`handovers/_TEMPLATE.md`, `lint/lint.json` 등)는 `migrate --layout`이 고치지 않는다. 사람이 고치거나 새 템플릿의 글을 가져온다.
- QA 보고서가 역할별 파일(`tasks/<KEY>/qa/<역할>.md`)인 과제에서 T-09는 `report.md`만 링크의 근거로 본다. 그런 폴더에 미디어를 더 커밋하면 `report.md`에 링크를 적어야 한다.
- `scenarios/drivers/py_driver.py`는 시나리오의 새 자리 경로를 1.24.0의 자리로 옮겨 읽는다(`old_place`). 기준선 사본이 없는 환경이라 `cargo xtask compare`로 다시 재지 않았다.
- `Cargo.toml`·`package.json`의 판 번호, 릴리스 노트, 카탈로그는 따로 올린다.

## 11. 2.2.0: 모델 후보를 `fullops.toml`로 (2026-11-18)

레포 주인 결정(2026-11-18): 역할마다 쓸 수 있는 모델 후보를 `fullops.toml`에 두고 `orca-agents.md`는 없앤다. 목록 밖 조합은 `--why`가 있어야 받는다(경고만 하는 안 대신).

### 11.1 바뀐 것

- `[models]`: 키는 등록 역할 또는 `reviewer`, 값은 `{ agent, model, effort, about? }`의 배열(설계 6.1.1절). 검증은 키·agent(Orca 에이전트 ID)·빈 model/effort만 본다. effort 값의 목록은 호스트마다 달라 보지 않는다.
- `dispatch`: tuple 기본값에 '그 자리의 후보가 하나면 그 후보'를 더했다. D-09의 탈출구에 후보를 적는다. D-14(목록 밖 tuple에 `--why` 없음)를 더했다. 하위 배정은 D-14를 보지 않는다(tuple은 호출자 worker가 정한다).
- `route`: RT-06(같은 규칙). `--role`을 주면 Jev 분류 전에 본다.
- `orca-agents.md` 템플릿을 뗐다. 옛 템플릿 둘(1.24.0, 2.0.0~2.1.x)은 `assets/legacy/`에 남겨 `migrate`가 기본 글인지 견주는 데만 쓴다. 분류 기준·모델 고르는 법·중복 기동 금지·리뷰 모델의 대체(가장 강한 구현 후보)는 `fullops-orca` 스킬로 옮겼다.
- `migrate --models`(13.7절)와 `migrate --from-python`의 후보 옮김. `upgrade`의 필수 적용 `models`.

### 11.2 명세와 다르게 정한 것

- 기본 글 판별은 1.24.0처럼 sha256이 아니라 글을 견준다(front matter, 운영 모드 블록, CRLF, 겹친 빈 줄만 뺀다). 처음 구현은 배정표 행과 라우팅 줄도 빼고 견줬는데, 독립 검토가 '배정표의 모델 칸(후보 없는 역할의 고정 모델·기동 명령)과 사람이 더한 라우팅 줄이 지워진다'를 찾아 되돌렸다. 그래서 setup이 표를 채운 실제 레포는 대개 파일이 남는다(지우는 것보다 남기는 쪽으로 틀린다).
- 후보 절에서는 옮긴 줄만 뺀다. 옮기지 못한 후보 줄과 절 안의 사람 글은 `## 옮기지 못한 모델 후보 글` 아래에 남긴다(같은 검토: 처음 구현은 절을 통째로 지워 보고서에 없던 글도 사라졌다). 절의 끝과 코드 블록 판단은 읽기·빼기·`upgrade` 검사가 한 함수(`scan`)를 쓴다.
- 사람이 적은 절이 남으면 파일을 두고 다른 문서로 옮기지 않는다(`project.md`로 옮기면 coordinator 규칙이 모든 worker 세션의 필수 문서에 들어간다).
- RT-06은 tuple을 실제로 기록하는 자리에서만 본다. D-14는 route가 근거와 함께 기록한 같은 tuple이면 걸지 않는다. `migrate --models`는 lead 체크아웃에서만 한다.

### 11.3 남은 것

- 실사용 레포의 `orca-agents.md`에는 후보 절을 뺀 뒤 약 110줄의 레포 전용 운영 규칙이 남는다(옛 이름 `handovers/to_<역할>.md`, `packet-outcomes.json`, `PLANS.md`, `--override-role`이 섞여 있다). 정리와 자리는 레포 주인이 정한다.

## 12. 2.2.2: 질문 카드를 열린 결정으로 (2026-11-19)

레포 주인 결정(2026-11-19): (1) lead가 사용자에게 묻는 일은 질문 카드로만 한다(Claude Code는 `AskUserQuestion`). (2) 답하지 않은 카드는 선택지와 함께 Orca 패널에 남는다. (3) 1번 선택지가 추천안이다. 기록은 hook이 하고(자동), 추천 규칙도 hook이 강제한다. PostToolUse는 되살리지 않는다. Codex·grok·agy는 hook을 바꾸지 않고 글로 된 규칙으로 맞춘다.

### 12.1 바뀐 것

- 도구 대응(7.2절): `ToolKind::Ask`, `ToolCall.cards`(`Card { question, options }`). Claude Code의 PreToolUse 매처에 `AskUserQuestion`을 더했다. 규칙 후보(7.4절)에 질문 카드를 더했다.
- 규칙 셋(7.5절. hook 규칙은 37개가 된다): T-14(dispatch가 묶인 세션의 카드 거부), T-15(lead 카드의 1번 선택지에 추천 표시가 없으면 거부), T-16(lead 카드를 열린 결정으로 적는 효과). T-00은 질문 카드를 막지 않는다.
- `Effect::RecordCards`. hook은 판정을 낸 뒤 `state.json`을 한 번 쓰고 `status.json`이 함께 바뀐다. 여는 함수는 `decision add`와 같다(`cmd::decision::open`).
- `decision answer`의 사람 턴 확인(8.10절): `card: true`이고 `sha`가 없는 결정은 사람 턴 없이도 받는다.
- `status`의 열린 결정 줄에 선택지를 낸다.
- 관리 블록 한 줄, `upgrade`의 필수 적용 `question-card`(`AGENTS.md`의 블록에 그 줄이 있는가), 스킬 `fullops-orca`의 "질문: lead가 전달한다"·"사용자 결정 기록".
- 패널 2.2.2: 결정의 1번 선택지에 추천 배지, 결정의 과제 키가 버튼.

### 12.2 정한 것

| 항목 | 정한 것 | 이유 |
|---|---|---|
| worker의 카드 | 거부(T-14) | dispatch를 받은 세션에는 답할 사람이 없어 카드가 worker를 멈춘다. Orca의 preamble도 쓰지 말라고 하고, X-03의 탈출구가 이미 preamble의 `ask`를 가리킨다. dispatch 없이 역할 워크트리에서 사람이 연 세션은 그대로 둔다 |
| 통과에 싣는 글 | 없다 | 어댑터와 7.2절의 판정 출력 표에 PreToolUse의 `Context`가 없다. 계약 문서(`docs/contracts/claude-code.md` 4.2절)는 PreToolUse의 `additionalContext`를 적고 있으나, 결정 ID를 실으려면 기록을 판정 출력 전에 써야 한다. lead는 `fullops decision list --open`으로 ID를 본다 |
| 같은 질문의 범위 | 세션이 아니라 레포(`state.json`)의 열린 결정 | 결정에는 세션이 없다. 새 세션이 열린 결정을 다시 물을 때 같은 결정을 써야 한다 |
| 사람 턴 확인(DC-04) | `card: true`이고 `sha`가 없는 결정만 사람 턴 없이 받는다 | 카드의 답은 도구 결과로 돌아와 `human` 턴을 남기지 않는다. 그대로 두면 hook이 도는 레포에서 카드로 받은 답이 모두 DC-04로 거절된다. `card`는 카드를 띄울 때 적히므로 SHA 고정 결정(리뷰 면제)에는 증거로 쓰지 않는다(R1-5) |
| 과제 키 | 질문 글에 낱말로 적힌 아는 키가 하나일 때만 | 카드에는 과제 칸이 없다. 틀린 키보다 빈 키가 낫다 |
| 읽지 못한 카드 | 적지도 막지도 않는다 | `AskUserQuestion`의 인자 모양을 문서로 확인하지 못했다(추정) |
| 패널의 추천 배지 | 1번 선택지의 label에 표시가 있을 때만 | `merge`·`dispatch`·`route`가 여는 결정의 선택지(`진행`·`생략` 등)는 추천 순서가 아니다 |

### 12.3 남은 것

- `AskUserQuestion`의 `tool_input` 모양과 그 도구에 PreToolUse가 불리는지는 실환경에서 확인하지 못했다(`docs/contracts/claude-code.md` 6절).
- lead가 답을 받고 `decision answer`를 하지 않으면 결정이 열린 채 남는다. 이것을 막는 Stop 규칙은 없다(S-01과 `status`, 패널에 나온다).
- 기계가 여는 결정(M-04의 `진행`·`생략` 등)의 선택지에는 추천 표시가 없다. 카드로 다시 물을 때 lead가 1번에 `(추천)`을 붙인다.
- 시나리오 구동기에는 질문 카드의 동사가 없다. `tests/hook.rs`의 `question_cards_become_open_decisions`가 직접 본다.

## 13. 2.2.3: 병합·배정·동기화·리뷰 사본 고침 (2026-11-19)

실사용 레포의 보고 묶음. 근거와 시험 이름은 각 커밋에 있다.

- M-08: 리뷰 기록은 lead 체크아웃에 쓰이는데 병합 기록 커밋은 기본 워크트리에서 만든다. lead가 coordinator 워크트리면 리뷰 기록을 기본 워크트리로 옮겨 적어 같은 커밋에 넣고, 커밋 뒤 lead 쪽 사본을 치운다(M-11이 추적 파일로 다시 가져온다). 2.0.x의 `shortcut:` 주석이 남긴 한계였다.
- M-12와 snapshot 정리: Orca 계약에 터미널을 끝내는 명령이 없다(`terminal list`·`send`뿐). 그래서 '표시하고 나중에 다시'를 골랐다. 이미 있던 `hold`가 표시이고, `review::sweep`이 `merge`(어느 과제든)·`settle`·`review prune`에서 다시 본다. `status`와 lead의 Stop에는 넣지 않았다(Orca 조회 시간 때문). `SnapshotHold.abandon`을 더했다.
- 리뷰 사본 안의 `lint`: 건너뛰기 대신 거절(`FullOps[LINT]`)을 골랐다. 리뷰어는 lint를 다시 돌리지 않는다는 기존 규칙과 맞고, 사본에 빌드 출력이 남아 RV-05와 정리를 막는 일을 피한다. `review check`는 `targets.json`이 있는 체크아웃(`record_home`)에서 기록을 읽는다.
- `dispatch` 순서: 0단계(게시·동기화·D-11 미리 맞추기)를 준비 커밋 앞에 두었다. 되돌리기(커밋 취소)는 쓰지 않는다. `fullops sync --role`이 충돌을 다시 보이려면 커밋이 기본 브랜치에 있어야 하기 때문이다.
- 병합 옵션: `GitCli::merge` 하나에 `-c merge.directoryRenames=false`를 둔다. 파일 이름 변경 감지(`no-renames`)는 코드 병합에 필요해 끄지 않는다.

### 13.1 남은 것

- Windows CI의 `hook.rs` 시나리오 h1 흔들림: 재현하지 못했다(부하 아래 99회 통과). 가장 그럴듯한 원인은 UserPromptSubmit의 내부 기한(1.5초)을 넘겨 세션 쓰기(턴 증가)가 빠진 것이다(stdin을 1.6초 늦추면 같은 출력이 9/40회 나온다). 확정하려면 시나리오가 어긋날 때 앞 단계의 시간과 추적의 `err`를 함께 내게 한다. 기한이 원인이면 1.5초 예산을 다시 정하는 것은 설계 결정이다. (2026-12-24 확인: 12-12 CI에서 `relay_answers_close_plain_decisions_only`가 떨어질 때 함께 돌던 시험 셋이 모두 3초쯤 늦었고, 그 자리에 3초 지연을 넣으면 같은 줄에서 같은 출력으로 떨어진다. CI에 기한 초과가 직접 찍힌 기록은 없다. 기한을 PreToolUse와 같은 4초로 늘렸다. 등록 타임아웃은 5초 그대로라 4초 넘게 멈추면 여전히 빠진다. 사람 입력의 기록이 빠지면 DC-04가 실제 답을 거절하므로 시험만의 문제가 아니다.)
- 그 기한 초과는 `RUNNING`을 채우기 전(레포 찾기 전)에 걸리면 추적에 남지 않는다(7.8절과 어긋난다). 기한을 레포 찾기 뒤로 미루면 호스트 타임아웃을 넘을 수 있어 이번에는 고치지 않았다.

## 14. 2.2.4: 리뷰 기록·정리, 결정 번호, lint 로그 (2026-11-19)

실사용 레포의 보고 묶음 둘째. 근거와 시험 이름은 커밋 `75bed8e`에 있다.

- 리뷰어 끝맺음: 리뷰어가 `report.md`만 쓰고 `result.json` 뼈대를 둔 채 `worker_done`을 보내 lead의 `check`가 RV-03·RV-06으로 거절했다(2.2.3 이후의 일이라 `record_home`과는 다른 원인이다). 배정 spec의 끝 문장과 리뷰 스킬에서 `review check` 통과를 보고 전 필수로 바꿨다. hook으로 `worker_done`을 막는 것은 하지 않았다. lead의 `check`가 이미 막는 마지막 관문이고, 놓친 비용은 리뷰어 재요청 한 번이다.
- cleanup: 무시 파일 가운데 생성 캐시(`!!` 줄만)는 막지 않는다. 미추적·수정 상태의 캐시와 그 밖의 무시 파일(`.env` 링크 등)은 그대로 막는다.
- 결정 번호: 옛 체계의 프로젝트 결정 번호가 `PLANS.md`에 있으면 그 다음부터 매긴다. 결정을 여는 네 곳(`decision add`, M-04, T-16 카드, D-07 한도 결정)이 같은 `decision::open`을 쓴다. 이미 겹친 번호는 고치지 않는다.
- lint 로그: stdout과 stderr를 따로 받으므로 시간 순서는 알 수 없다. 둘 다 있으면 `--- stderr ---` 줄로 경계를 둔다. 실사용 레포에서 템플릿 준비 자식 프로세스의 `NO TESTS RAN`(stderr)이 끝줄에 와서 서버 시험이 0개 돈 것으로 읽혔다.
- 고치지 않은 보고: merge의 lint에서 난 "액세스가 거부되었습니다"는 `uv run --with-requirements`의 오류(Windows에서 uv 환경 파일을 다른 프로세스가 쥔 경우로 보인다)이고, worker의 heredoc·`sed -i` 확인 창은 Claude Code 내장 안전 검사가 명령 글의 `$$VAR`·`${VAR:?}`를 비면 위험한 삭제로 읽은 것이다. 둘 다 fullops 바깥이다.

## 15. 2.3.0: 단일 에이전트 루프, 메모 위생 (2026-11-21)

PR #52·#53·#54를 묶은 판. 근거는 `docs/decisions/single-agent-loop.md`와 이슈 #51에 있다.

- 병렬 방침: `init`의 `parallel` 기본값을 `on`에서 `read`로 낮췄다(10.6절, DF-22). 1.24.0 `migrate`는 `lite`와 값 없음을 `read`로 옮긴다(13절). 기존 2.x 레포의 값은 필수 키라 바뀌지 않는다.
- 템플릿: `handover.md`에서 verifier 하위 에이전트를 뺐고, `FULLOPS.md`는 세션 시작 때 `fullops status`만 실행한다. `init`은 있는 파일을 덮어쓰지 않으므로 기존 레포는 릴리스 노트를 보고 옮긴다. 필수 적용 검사는 더하지 않았다.
- 메모 위생(6.1.6절): `doctor`의 `메모` 행, `merge` M-08의 `MEMO-TIDY` 정리 과제 행, `task new`·`reopen`의 메모 경로(8.4절). `plan compact`(이슈 #51 방향 B)는 하지 않았다.
- 스킬: `fullops-orca`·`fullops-work`를 핵심 본문과 참조 파일로 나눴다. `cargo xtask baseline`(고정 케이스 10개, 모델 호출 없음)이 나누기 전후의 필수 문구를 본다.

## 16. 2.3.1: 사용량 기록, X-01 문구, Release 자동 생성 (2026-11-22)

PR #64·#65를 묶은 판.

- 사용량 기록(6.2.4절): hook·CLI·`lint`가 `usage/<UTC 날짜>.jsonl`에 호출마다 한 줄을 더한다. 원문은 쓰지 않고, 하루 1MB·날 파일 60개가 상한이다. `doctor`에 `사용량 기록` 줄을 더했다. 2026-11-22 사용량 감사에서 0회 항목을 데이터로 판단할 수 없어 넣었다. 정리 기준은 달력 날짜가 아니라 날 파일 수다(6.2 표 문구를 맞췄다).
- X-01(이슈 #57): BlockAlways일 때 안내 끝의 탈출구 문구를 고쳤다(7.5절 표). 판정은 그대로다. `delegation.md` 템플릿의 `on` 행에 쓰기 하위 에이전트를 기다리라는 문장을 더했다.
- 릴리스: `release.yml`이 릴리스 PR 머지 뒤 머지 커밋에 태그와 GitHub Release를 만든다(`docs/build.md`).

## 17. 2.3.2: 배정 준비의 원격 push 제거 (2026-11-28)

PR #70.

- 8.5절 3단계(기록 게시)가 원격에 push하지 않는다. 리뷰·재작업 배정 준비 중 리뷰 전 커밋이 든 기본 브랜치가 원격에 올라간 일(KnowsLink)이 근거다. worker는 로컬 ref로 base를 받는다.
- R-07: 기본 브랜치 위 직접 작업은 push하지 않고 한 줄로 알린다. 원격 반영은 M-09나 사람이 한다.

## 18. 2.3.3: linux-arm64, Python판 이전 문서 (2026-11-30)

PR #73.

- 10.4절의 배치에 `bin/fullops-linux-arm64`(`aarch64-unknown-linux-gnu`)를 더했다. 판정은 `install.rs`의 `binary_name`, npx `binaryName`, 런처가 같은 규칙이다. 릴리스는 arm64 러너에서 빌드하고 `file`로 아키텍처를 확인한다. `ci.yml`의 `arm64` 잡이 빌드·실행·판정 시험을 본다.
- `docs/migrate-from-python.md`: 13절의 이행 명령을 사용자 순서로 정리했다.
- 문서의 특정 레포 이름을 일반 표현으로 바꿨다.

## 19. 2.4.0: 중계 답, 증분 리뷰 판정, done의 push 제거, 운영 배포 길, LINT-ENV (2026-12-01)

두 운영 레포의 사용 기록(사람 턴의 대부분이 조율자를 거친 Orca 메시지였다)에서 나온 일곱 항목이다. 새 LLM 호출·통합 시험·상시 eval은 넣지 않았다.

- 중계 답(8.10절, 7.5절 P-02·T-11, H22): `[decision].relay` 발신자의 메시지를 `human-relay` 턴으로 남기고 DC-04가 SHA 없는 결정에 사람 턴으로 받는다. Orca의 발신자 주소는 부르는 쪽이 정하는 값이라(`docs/contracts/orca.md` 4절) SHA 고정 결정(리뷰 면제)에는 받지 않는다. T-16은 질문 글이 열린 결정 하나의 ID를 적었으면 그 결정을 다시 쓴다(M-04 결정과 카드의 중복 제거). M-04 안내가 그렇게 묻도록 적는다.
- 증분 리뷰 판정(8.8절 M-04, 8.9절): 수락된 리뷰 뒤의 수정분이 기준 아래면 리뷰가 필요 없다. 위험 경로 규칙은 전체 변경에 그대로다. `review waive`는 결정이 고정한 SHA를 head로 쓴다(한 과제에 완료 보고가 둘이면 RV-00으로 실패하던 것).
- T-14: `relay`를 둔 lead의 마지막 입력이 사람 입력이 아니면 질문 카드를 거부하고 `decision add` + 중계 send로 돌린다.
- R-07: `done`이 역할 브랜치를 원격에 올리지 않는다. `[git].push_role_branch = true`면 옛 동작이다.
- 운영 배포: 지시서 템플릿에 `운영 배포 작업`(스크립트 + `sha256` + 사람 실행)과 `배포 뒤 확인` 표를 넣었다. `fullops-orca` 스킬 `questions.md`에 같은 길을 적었다. `doctor`가 Claude Code의 `autoMode`는 사용자 설정에서만 읽힌다고 알린다(쓰지 않는다).
- lint: 시작하지 못한 명령(실행 파일 없음, 종료 127·9009)을 LINT-ENV로 가른다. M-07은 그것뿐이면 병합을 되돌리지 않는다. `doctor`가 등록 명령의 실행 파일을 본다. LINT-002 안내에 `paths` 예시를 붙였다.
- `doc check`가 `배포 뒤 확인` 절의 표 유무를 본다(8.12절).

## 20. 2.4.1: doc 검사·stamp의 front matter 수정 (2026-12-01)

PR #79.

- #78 `doc stamp`: front matter에 `이름: 값`이 아닌 줄이 있으면 쓰지 않고 멈춘다(`frontmatter::unread_line`).
- #77 lint: `lint.json` `exclude`에서 템플릿 기본값을 뺀 무늬는 DOC-002·DOC-003도 건너뛴다(`lint_rules::doc_excludes`).
- #56 DOC-003: `init`이 깐 `guide/agents/`·`guide/lint.md`·산출물 인덱스 README는 front matter를 요구하지 않는다.

## 21. 2.4.2: T-03 셸 터미널, init push 실패 이유, retire 안내, SIZE-001 (2026-12-03)

PR #85.

- #69 T-03: `--terminal` handle이 배정 기록에 없고 터미널을 모르는 열린 배정도 없으면 통과한다(`rules::tool::t03`).
- #55 init: 이유 없는 git 실패를 상태로 채운다(`init::why`, relocate 공유). push 실패에 재시도 명령을 붙인다.
- #59 retire-python: 공유 `plugins/` 링크와 마켓플레이스 재등록 안내.
- #58 SIZE-001: `.md` 줄 수에서 front matter를 뺀다(`lint_rules::code_lines`).

## 22. 2.5.0: lead 병목 완화(status --summary, 백그라운드·자동 병합, lead handover, 재배정 원인), X-02 삭제 (2026-12-08)

PR #88, #90(이슈 #89).

- `status --summary`: 과제별 자리와 놀고 있는 역할을 읽기 전용으로 낸다(`cmd::board`).
- `merge K1 K2 …`·`--background`·`--status`: 키마다 하위 `merge --json`을 차례로 돌린다. 백그라운드는 끝나면 lead 세션에 `merge_ready`를 보낸다(`cmd::merge_jobs`).
- `[integration] auto_merge_on_accept`(기본 꺼짐), `hold --all`·`resume --all [--merge]`, `state.json`의 `merge_gate`.
- `lead handover`: `<git-common-dir>/fullops/handover.md`. 컨텍스트 교체 권고는 신호가 없어 넣지 않았다.
- `dispatch --reason limit|credit|conflict|lost|other`, 반복 시 대체 제안, `--wait-until`(`tasks[<KEY>].reset_wait`). 원인을 적은 재배정은 D-10 같은 배정 검사를 건너뛴다.
- X-02(dev 직접 작업의 리뷰 증거) 삭제: 2주 사용량 감사에서 평가 0회.

## 23. 2.6.0: RSI 모드 (2026-12-08)

PR #93.

- `fullops rsi gate|tick|observe|add|handoff|check|set|pause|resume`(`cmd::rsi`). 설계 8.16절. 기본 꺼짐(`[rsi] enabled = false`).
- 레저 `<git-common-dir>/fullops/rsi/ledger.jsonl`(덧붙이기만). 관찰은 `state.json`·사용량 기록·리뷰 기록·`gh issue list`만 읽는다.
- 판정: 경험 분산 노이즈 바닥, 최소 표본, 비용 규칙. `check`: 보호 경로·기존 시험·누출·지침 줄 순증.
- 스킬 `fullops-rsi`(rsi 워크트리 + Orca 자동화 `--precheck "fullops rsi gate"` + `/loop`).

## 24. 2.7.0: RSI 재검토 반영, 드리밍, 안전장치 (2026-12-08)

PR #97. 재검토 기록은 `docs/rsi-review.md`.

- 판정: 활동량당 비율 비교, 기준 창을 넘기기 전 28일로, δ = 2·√(max(E·D, 1)·(1 + r)), E ≤ δ면 `pending`. `pending`은 닫지 못한다.
- 범위 검사: `fullops merge`가 레저의 과제를 같은 검사로 막는다(종료 3). `rsi check --decision`으로 사람 승인 면제. 옛 경로·인라인 시험 표지·`usage.rs`·`merge.rs`를 본다. 누출 패턴을 넓혔다.
- `[rsi]`는 커밋된 값과 작업 트리 값 가운데 더 조이는 쪽. `dream_every_cycles`(기본 12) 추가.
- 드리밍: `rsi dream`(결정적 재료, 회차 하나), `rsi lesson`(교훈 줄), `tick`의 `next = dream`. 레저 사건 `check`·`waive`·`dream`·`lesson`.
- 관찰과 넘기기가 `archive.jsonl`의 병합된 과제도 읽는다(그 전에는 병합한 RSI 과제가 계속 진행 중으로 남고 판정이 돌지 않았다).
- `archive.jsonl`의 과제 줄에 `failed`(병합 전 실패 보고의 시각, 없으면 생략)를 더했다. RSI 관찰이 병합 뒤에도 `failed:*`로 센다. 같은 SHA·기준의 `check` 줄과 같은 SHA의 `waive` 줄은 한 번만 적고, `waive` 줄의 `decided_by`는 결정의 `--by`나 `via`다(둘 다 없으면 거절).
- hook 규칙 T-17(세션의 `rsi resume` 거부)·T-18(RSI 기록 폴더 직접 편집 거부)을 더했다(규칙 38개). `rsi resume`은 표준 입력이 터미널일 때만 받는다. `pause`는 대기를 늘리기만 하고, `reverted`도 연속 실패로 센다.
- 레저 줄에 `prev`(앞 줄 글의 sha256 앞 16자)를 넣어 해시 사슬로 잇고 끝 줄의 값을 `ledger.head`에 적는다. 끊기면 `tampered`로 멈추고 `merge`가 종료 3으로 막는다. 2.6.0이 쓴 줄(`prev` 없음)은 사슬이 시작되기 전까지만 받는다.

## 25. 2.7.1: RSI 첫 회차에서 드러난 문제 (2026-12-09)

이슈 #100.

- `[rsi] lead`(고정 Orca 주소). `rsi handoff`는 열린 lead Run의 coordinator, 없으면 이 값으로 넘긴다. 둘 다 없으면 `no_lead`(종료 2)다.
- 넘길 곳도 판정할 진행 중 과제도 없으면 `rsi gate`가 `no_lead`로 멈추고, `rsi tick`은 회차를 적지 않고 `next = stop`을 낸다. 넘길 곳이 없으면 `propose`를 내지 않는다.
- 종류 `upstream`(fullops 업스트림 제안). `rsi add --kind upstream`, 또는 `--component`가 내장 양식의 레포 사본(`templates/handover.md`)일 때. `handoff`가 거절하고 `observe`의 `upstream`에 따로 보인다.
- 관찰의 진행 중·제안 줄에 그 과제가 잡은 신호의 14일 사건 수를 붙였다. 레저가 잡은 신호는 후보에서 빠지므로, 과제가 열려 있는 동안 다른 세션의 `observe`에는 그 신호가 보이지 않았다(사용량 기록은 `<git-common-dir>`에 있어 브랜치·워크트리와 무관하다).
- 내장 지시서 양식의 완료 기준과 검증 절에 `fullops doc stamp`로 증거 문서를 시작하라는 줄을 더했다(lint DOC-003).

## 26. 2.8.0: RSI 과제 선택 권한 (2026-12-09)

레포 주인의 요청: RSI가 낸 과제를 고르고 배정하는 판단도 에이전트에게 맡길 수 있게 한다.

- `[rsi] autonomy`(`off` 기본, `agent`). 켜면 RSI 회차와 lead가 RSI 과제를 고르고 배정하고 버리는 판단을 사람 승인 없이 한다. 브레이크, 범위 검사, 병합 게이트, 되돌릴 수 없는 일의 사람 승인은 그대로다(8.16절의 표).
- 켜는 열쇠는 둘이다: 기본 브랜치에 커밋된 값(못 읽으면 꺼짐)과 사람의 터미널 승인 `rsi resume --autonomy agent`(레저 사건 `grant`). 승인은 그때의 커밋에 묶여, 그 뒤 `autonomy` 줄을 건드린 커밋이 있으면 무효다.
- 프루닝 과제의 삭제도 권한이 켜져 있으면 결정 카드 없이 한다(주인 결정). 대상은 git이 추적하는 레포 안 파일이다. 프루닝이 아닌 과제의 파일 삭제, 운영 배포, 기본 동작 변경, 외부 공개, 범위 검사 위반의 면제는 사람 승인이다.
- 근거 기록: 권한이 켜져 있으면 `rsi handoff`에 `--why`, `rsi set --status dropped|rejected`에 `--note`가 필수다(없으면 종료 1). 레저 줄의 `why`·`autonomy`, `observe --all`의 닫힌 과제 줄, `observe`·`tick` JSON의 `autonomy`.
- hook 규칙은 더하지 않았다(규칙 수 그대로). 승인 명령이 `resume`이라 T-17이 세션의 호출을 막는다. `fullops.toml` 편집을 막는 규칙은 접었다(이유는 8.16절).

## 27. 2.9.0: RSI 회차 기록 (2026-12-09)

레포 주인의 요청: RSI를 한 번 돌 때마다 회차로 저장하고, 한 일을 `.fullops` 아래에 표준 양식대로 적게 한다.

- 회차 기록. 양식은 실행본에 내장한다(`assets/repo/templates/rsi-cycle.md`). `rsi record --summary --next --end`가 회차·시각·판·gate·관찰·레저 사건·권한 상태를 채우고 세션은 서술 셋만 준다. 회차마다 한 번이다. 자리는 `.fullops/rsi/cycles/<UTC 날짜>-<그날 순번>.md`이고 lint의 DOC-003을 통과한다(8.16절).
- 기본 브랜치에 들어가는 길. 기록은 `<git-common-dir>/fullops/rsi/records/`에서 기다리고 lead가 `rsi land`로 기록만 담은 커밋 하나를 만든다(push하지 않는다). 직접 push, 전용 브랜치, 넘길 때만 커밋하는 안은 접었다(이유는 8.16절).
- 빠진 기록 알림. `tick`·`observe`가 가장 최근에 끝난 회차의 기록이 없으면 알린다. 레저 사건 `record`, JSON `records`(`cycle`·`missing`·`waiting`).
- `rsi check`의 dev 직접 작업. merge-base가 완료 SHA 자신이라 범위가 비던 것을, 지시서 기록의 `base`부터 그 브랜치에 직접 올린 커밋(병합 커밋 제외)만 보게 고쳤다.
- `[rsi]`의 커밋된 값. 로컬 기본 브랜치가 원격 추적 ref의 조상이면 원격 추적 ref에서 읽는다. 과제 선택 권한의 승인과 커밋 확인도 같은 ref를 쓴다. 커밋된 값은 켜짐인데 작업 트리만 꺼짐이면 `disabled` 멈춤 글이 맞추는 명령을 알린다.
- hook 규칙은 더하지 않았다. `.fullops/rsi/cycles/`는 T-18이 막는 레저 자리가 아니다.

## 28. RSI 승인 모드의 병합·릴리스 (2026-12-10)

레포 주인의 결정: RSI 승인 모드(과제 선택 권한)일 때는 개선이 끝나면 병합과 릴리스도 사람에게 묻지 않고 진행한다.

- 넘기는 본문. 권한이 켜져 있으면 병합·push를 묻지 않고 하라는 문단이 붙는다. `[rsi] release`가 커밋돼 있으면 그 절차대로 릴리스까지, 없으면 병합까지다. 사람 승인 목록의 '외부 공개'는 권한이 켜져 있을 때 '외부 공개 채널 게시'로 좁힌다.
- `[rsi] release`(릴리스 절차의 자리. 한 줄 글). 커밋된 값과 작업 트리 값이 같을 때만 듣는다. 승인(`grant`)은 이 줄에 묶이지 않는다.
- `rsi release <ID> --version <판> --tag <태그>`와 레저 사건 `release`. `observe --all`의 닫힌 과제 줄, JSON `items[].released`, 회차 기록의 한 일에 나온다.
- 그대로인 것: 운영 배포, 외부 공개 채널 게시, 범위 검사 위반의 면제, 브레이크, 리뷰 판정·lint·범위 검사의 병합 게이트. hook 규칙은 더하지 않았다(릴리스를 막는 규칙이 없었다).
- 이 레포의 릴리스 절차(`docs/build.md`, `docs/install-and-retire.md` 1.8절 D10): 릴리스 PR의 머지는 사람 승인이되, 과제 선택 권한이 켜진 RSI 과제의 릴리스는 lead가 같은 확인을 하고 머지한다.

## 29. 2.10.0: Jev 제거 (2026-12-22)

레포 주인의 결정: Jev(TypeSafe) 호출을 모두 걷어낸다. 효과에 견줘 토큰 비용이 든다. 2026-12-18의 "find는 질문 변경 방식으로 Jev 유지"를 대신한다. 이 문서의 앞 절과 설계 16·18절에 남은 Jev 이야기는 그때의 기록이다.

- `find`. 배치와 짝 질문을 지우고 로컬 순위 하나로 바꿨다: seed 먼저, 나머지는 함께 바뀐 이력·드문 리터럴·낱말의 역순위 합이다(8.14절). 문서 범위는 있던 로컬 순위를 쓴다. `--max-calls`·`--env-file`과 결과의 `existence`·`semantic`·`probability`·`batch`·`presented_files`·`error`·`usage`·`model`을 지웠다. 결과 형식은 `v` 2이고 2.9.x의 결과는 없는 것으로 본다(J-04 없이 새로 만든다).
- `route`. Jev 분류와 `--env-file`을 지웠다. `--class`가 없으면 전과 같은 폴백으로 적고 다음에 칠 명령을 stderr에 알린다. 자동 분류 규칙은 새로 만들지 않았다. 스킬은 처음부터 `--class`·`--role`을 준다.
- `context`를 지웠다. Jev 없이는 모든 후보에 `keep`을 붙여 돌려주는 빈 명령이다. J-02도 뗐다.
- 함께 지운 것: `Judge` trait와 `JevCurl`, 응답 캐시, `FULLOPS_JEV_ENABLED`·`FULLOPS_JEV_CACHE_BYPASS`, doctor의 curl 검사, 의존 스킬 typesafe-ai, 시나리오 P9·P10.
- 남긴 것: route 기록의 `decided_by: jev`·`probabilities`·`thresholds` 읽기, 1.24.0 Jev 캐시 정리(`install --retire-python`), 1.24.0 기준선과 견주는 시험 도구의 `fake-curl`. 사용자의 키, `.env`, 이미 설치된 스킬, 옛 캐시·결과 파일은 건드리지 않는다.

## 30. `find` 제거 (2026-12-22)

레포 주인의 결정: `fullops find`(코드와 `--scope documents`)를 걷어낸다. 세 레포의 한 달 사용 기록에서 직접 호출이 3회이고 성공이 0회였다. 대체 기능은 넣지 않는다. 에이전트가 자기 검색 도구로 찾는다. 이 문서의 앞 절과 설계 16·18절에 남은 `find` 이야기는 그때의 기록이다.

- 지운 것: 명령, 탐색 색인과 결과 파일의 읽기·쓰기, 후보 순위, 지시서 지문, 거절 J-01·J-04, git의 `grep`·`log --name-only` 읽기, `memo::is_inbox_line`, 시나리오 P2·P7·P8·P11·P13, 스킬 참조 `explore.md`.
- 남긴 것: 경로·글 규칙(`sendable_path`·`sendable_text`)과 `repo_path`·`path_refusal`은 `route`가, `ls_tree`·`blob_prefixes`와 `header_summary`·`lint_excludes`는 `lint`가 쓴다.
- 없어진 명령의 안내. `cmd::REMOVED`에 든 이름을 부르면 없어졌다는 것과 대신 할 일을 한 줄로 내고 종료 코드 1로 끝난다. 2.10.0의 `context`는 이 안내 없이 "모르는 명령"으로 끝났다.
- 옛 색인(`<git-dir>/fullops/search/`)과 결과(`<git-common-dir>/fullops/explore/`)는 읽지도 지우지도 않는다. `.gitattributes`의 `fullops-explore` 표식은 효과가 없다.

## 31. 기다림의 한계와 헛막힘 줄이기 (2026-12-24)

- X-01·X-03의 결과 대기 명령에 한 시간 한계를 뒀다(`running::WAIT_LIMIT`, 세션 파일 `waits`). 글만 보고는 끝나는 명령인지 다 가릴 수 없다. 한계는 세션 기록의 실측이다: 끝까지 돈 결과 대기는 가장 긴 것이 55분(CI 폴링)이었다.
- 글로 확실한 넷은 바로 막는다: `go test -timeout`이 0이거나 한 시간을 넘거나 읽을 수 없음, 대입만 하는 반복 조건, 상수만 재는 반복 조건, 이름을 풀 수 없는 PowerShell 변수에 담은 실행.
- 남는 틈: 한계는 다음 Stop에서만 본다. 끝나지 않는 명령을 걸고 바로 턴을 끝낸 세션은 누가 깨울 때까지 멈춰 있다. 명령을 다시 띄우면 새로 센다.
- X-06·X-07·T-09·T-20은 기계가 확인하는 기록이나 명령의 글로 확실할 때만 통과한다(7.4·7.5절의 표). 하나라도 모르면 전처럼 막는다.
- T-18은 파일로 쓰는 옵션이 없는 읽기(`jq`, `cut`, `nl`, `tac`, `cmp`)를 읽기로 본다. 경로를 찍는 `find`, `du`, `sha256sum`은 그것을 `xargs rm`에 넘기는 꼴을 가릴 수 없어 넣지 않았다. 스크립트 실행은 그대로 막는다.
- squash로 병합한 브랜치는 조상이 아니므로 T-20이 계속 막는다.

## 32. 시작 글과 절차 글 줄이기 (2026-12-24)

세션마다, 과제마다 읽는 글에서 같은 뜻을 두 번 말하는 것과 그 자리에 필요 없는 것을 뺐다. 규칙과 판정은 바꾸지 않았다.

- S-01에서 인박스 규칙과 lint 게이트를 뺐다. 레포 지시문의 관리 블록이 같은 말을 한다. 블록은 `init`이 깐다. 블록을 지웠거나 표식이 깨진 레포에서는 막힐 때의 문구(X-01, T-05)만 남고, `doctor`의 레포 행이 그 문서를 알린다. `upgrade`의 `managed-block` 검사는 `applied_version`이 2.0.0보다 낮은 레포의 `AGENTS.md`만 본다.
- 관리 블록에서 뺀 것: hook이 막으면서 알려 주는 금지(과제 이름 지시서 T-05, 날것 `worker-start`와 터미널 주입 T-01~T-03), `status`가 무엇을 보여 주는지의 목록, 결정 ID를 찾는 명령(`fullops-orca`의 `questions.md`에 있다), 활성 표식의 조건(`guide/FULLOPS.md`의 첫 줄과 "활성 레포가 아닙니다"가 말한다), Windows의 전체 경로(스킬마다 있다. `~/.fullops/bin/fullops`는 PowerShell과 Git Bash에서 그대로 돌고 cmd에서는 돌지 않는다).
- `fullops-work`를 나눴다. 본문은 맡은 과제를 하는 쪽만 읽고, 과제를 나눠 인박스를 만들고 지시서를 쓰는 쪽은 `handover.md`를 읽는다.
- `guide/FULLOPS.md`에서 뺀 것: 표의 겹치는 행, 스킬이나 연결된 규칙 문서가 같은 말을 하는 문단(인박스 작성, 규칙 식별자 기록, 병합 절차).
- 이미 쓰는 레포: 관리 블록은 `fullops init`을, 안내 지도는 `fullops upgrade --templates --apply`를 돌려야 새 글이 된다. 돌리지 않아도 규칙은 같다. 옛 지도가 가리키는 `fullops-work`의 `역할 인박스 규칙` 절은 `handover.md`로 옮겨져 한 번 더 따라가야 한다. 관리 블록의 새 글은 `upgrade`가 알리지 않으므로 릴리스 노트에 적는다.
- 자리에 맞는 안내. T-01·T-02가 배정받지 않은 역할 세션과 역할 없는 세션에도 `fullops dispatch`를 권했는데 그 자리에서는 D-04로 거절된다. 권하는 글에 쓸 수 있는 자리를 적었다. 시험 `advised_commands_are_not_refused_for_the_seat`이 일곱 자리의 시작 안내와 거절 문구가 권한 명령을 실제로 부른다.
- 지시서 틀의 `## 완료 보고`에 `같은 꼴:` 한 줄을 더했다. 결함을 고친 과제가 같은 결함을 다른 자리에서 찾은 명령과 결과를 남긴다. 거절 규칙은 두지 않았다.

## 33. RSI를 점수로 돌린다 (2026-12-24)

레포 주인의 결정: RSI 회차는 점수를 재고, 점수를 올리는 과제를 고르고, 다시 재고, 목표에 닿으면 멈춘다(8.16절 "점수").

- 기준표는 레포마다 하나고 사람이 승인한 글만 듣는다. 승인 전의 회차는 전과 같다. 새 하위 명령은 없다: `observe rubric`, `check rubric`, `record --score·--rubric`, `add --metric`.
- 다른 세션의 확정은 단계가 바뀐 지표에만 둔다. 세는 지표가 그대로면 모델이 다시 읽지 않는다.
- 명령 수. 세 레포의 한 달 기록에서 회차당 평균 6.7번이었다. 이미 있던 이어 부르기(`tick --dream`, `add --handoff`와 서술 셋)에 더해, `route`가 회차 기록을 커밋하고, 병합 전의 겹친 `rsi check`와 권한 확인용 `observe`를 안내에서 뺐고, `record`가 다음 회차를 돌 수 있는지 함께 낸다. 옛 명령은 그대로 통한다. 게이트는 빼지 않았다.
- `cmd/rsi.rs`를 `cmd/rsi/` 아래 여러 파일로 나눴다(동작 그대로인 커밋을 따로 뒀다).
- 하지 않은 것: 측정 값으로 과제를 자동 판정하기(기록에서 신호로 가려진 판정이 3건뿐이었다), fullops가 기준표의 명령을 실행하기(커밋된 글이 명령이 되는 길이 생긴다).

## 34. 말투 본문과 안 쓰는 명령 셋 빼기 (2026-12-24)

레포 주인의 결정 둘이다. 이 문서의 앞 절과 설계 16·18절에 남은 이야기는 그때의 기록이다.

- S-06은 caveman 본문(앞 3,000자)을 넣지 않고 적용하라는 머리말과 본문의 경로만 넣는다. 세션마다 약 3,000자가 준다. 잃는 것: 에이전트가 본문을 읽지 않으면 말투가 덜 지켜진다.
- 30일 동안 부른 기록이 없는 `lead`, `env`, `gc`를 없앴다. 부르면 없어졌다는 것과 대신 할 일을 한 줄로 낸다(`cmd::REMOVED`, 종료 코드 1). `init`·`migrate`·`mode`는 드물어도 필요해서 남겼다.
  - `lead handover`: `status`와 `status --summary`가 외부 약속 말고는 같은 것을 낸다. 약속은 `PLANS.md`에 적는다. `status`가 인수인계 파일의 경로를 알리던 줄도 뺐다. 이미 쓴 파일은 읽지도 지우지도 않는다.
  - `env link`: 연결은 `dispatch`·`sync`·`task recover`가 그대로 한다.
  - `gc`: 부르는 명령이 없었다. 부모를 잃은 하위 배정을 닫는 일은 `gc`만 했고, 남으면 그 워크트리의 동기화가 계속 미뤄진다. 그것과 30일 지난 결정의 정리를 `merge`가 한다(`hold::sweep_old`). 스스로 도는 정리라 `gc`보다 좁다: 부모가 완료를 보고했거나 기록이 없거나 과제가 통합됐고, Run과 하위 배정이 모두 하루가 지난 것만 닫는다. 한도로 멈춘 부모의 하위 배정은 R-11이 계속 본다. 그 과제를 접거나 다른 역할로 옮겼으면 `task recover`가 끝난 하위 배정을 정산한다.
  - 옮기지 않은 정리: 예약 기록(지우면 다시 보낼 때 요청 ID가 바뀌어 worker가 둘 뜰 수 있다), 닫힌 snapshot(지우면 M-04의 구현자 확인이 리뷰어가 쓴 값으로 물러난다), 닫힌 Run과 완료 보고 없이 끝난 조사·리뷰 dispatch(다른 판정에 걸리지 않는다).

## 35. 헛막힘 아홉 가지 풀기 (2026-12-25)

레포 주인이 승인한 안 아홉이다. 한 달의 막힘 기록에서 헛막힘으로 가른 꼴만 푼다. 규칙은 하나도 빼지 않았고, 확인하지 못하면 전처럼 막는다.

- T-08: Claude Code의 읽기 에이전트 넷은 `Purpose:` 없이 부른다. 훅 입력에 도구 목록이 없어 이름으로 안다. 같은 이름의 정의 파일이 있으면 막는다. 남는 틈: `--agents` 옵션으로 그 세션에만 준 정의는 훅이 볼 수 없다.
- X-05: 완료 보고의 과제가 리뷰·재작업·결정을 기다리면 처리 안 한 메시지로 세지 않는다. X-06과 같은 함수를 쓴다. 그런 보고가 남은 Run은 열어 둔다.
- X-01·X-03: 끝나는지 모르는 백그라운드 명령도 한 시간(31절의 한계)까지 기다린다. X-06의 병합 대기는 넓히지 않았다.
- X-03: `fullops hold <KEY>`가 도는 배정에도 듣는다. lead만 적는다: worker가 적을 수 있으면 보고 없이 멈추는 길이 된다. 도는 배정의 터미널에서 부르면 lead 체크아웃에서도 거절한다. 터미널 환경 변수를 지우고 부르는 것까지는 막지 못한다. 남는 틈: 풀기를 잊으면 worker가 조용히 멈춰 있다. `status`에 나이와 재개 조건이 보인다.
- T-20: squash로 병합된 자기 브랜치를 지운다. 갈라진 뒤의 변경과 기준 브랜치의 커밋 하나를 바이트로 견준다. 줄 번호와 바이너리가 아닌 파일의 해시만 뺀다(앞선 다른 변경 때문에 달라진다). 같은 줄이 되풀이되는 파일의 다른 자리를 고친 커밋이 같아 보일 수 있어, 그 커밋에 브랜치를 합쳐도 바뀌는 것이 없는지 다시 본다. 잃는 것: 브랜치 안의 낱개 커밋 이력.
- T-09: `cd <레포 루트> && git add <경로> && … && git commit`은 담는 경로를 안다. `;`, `||`, 줄바꿈이 끼면 전처럼 레포 전체로 본다.
- T-18: 규칙은 그대로다. `fullops rsi export [<파일>]`이 기록 원문을 내고 거절 문구가 그 명령을 권한다.
- T-00: 설정이 깨졌을 때도 읽기만 하는 줄 아는 명령은 통과한다. 고치려면 먼저 읽어야 한다.
- X-04: 분류보다 늦게 받은 성공 보고가 있는 과제는 지시서가 다른 브랜치에만 있어도 끝난 것이다. 분류 기록은 워크트리마다 있으므로 분류한 시각을 세션 파일에도 적는다(`routed_at`). 이 필드가 생기기 전의 분류는 분류 기록이 읽힐 때만 통과한다.

## 36. 배포·공개·삭제의 사람 승인 (2026-12-24)

레포 주인의 결정: 운영 배포, 외부 공개, 데이터 삭제를 사람 승인 없이는 막는다. 헛막힘과 묻는 일이 늘 수 있음을 알고 골랐다.

- hook 규칙 T-21을 더했다(규칙 41개). `fullops.toml`에 `[approval]`이 있는 레포에서만 돈다. 이미 쓰는 레포는 절을 적기 전까지 달라지는 것이 없고 `doctor`와 `upgrade`가 알린다. 필수 적용으로 두지 않은 까닭: 무엇이 배포인지 기계가 정하면 시험 서버까지 막는다.
- 승인은 결정 기록이다(`decision add --approve`, 8.10절). 새 기록 파일을 만들지 않았다. 한 번 쓰는 것이 기본이고 상시 승인은 `--standing`이다.
- 중계 답을 받는다. H22가 막은 것(리뷰 면제, 보호 경로 면제)은 그대로 직접 입력만 받는다. 커밋에 묶인 승인이 중계로 닫히는 것은 이 규칙의 결정뿐이다. 조율자는 다른 일로도 메시지를 보내므로 결정 ID를 적은 중계 답만 센다.
- `turns.jsonl`에 입력이 적은 결정 ID(`ids`)를 남긴다. 결정 둘을 함께 물었을 때 하나만 적은 답이 다른 것까지 승인하지 않게 한다. 다른 결정(SHA 없는 결정, 리뷰 면제)의 판정에는 쓰지 않는다.
- 결정의 보관(30일)은 닫힌 때와 기한 가운데 늦은 쪽부터 센다. 상시 승인이 기한 전에 `state.json`에서 빠지지 않게 하고, 그동안은 승인 결정의 거절도 남긴다.
- `shell.rs`의 파서에서 here-doc의 본문과 셸 안의 셸을 돌려주게 나눴다. T-01~T-20도 함께 `nice`·`setsid`·`winpty`·`corepack` 뒤의 명령, Bash의 `$'…'`, 앞 낱말에 붙이거나 명령 앞에 적은 방향 바꾸기(`x>>log`, `< in tool`), `<<<`가 든 줄의 다음 줄을 읽는다. 마지막 것은 전부터 있던 구멍이다: `<<<`를 here-doc으로 보고 그 뒤를 모두 버려 어느 규칙도 걸리지 않았다. 세션 기록의 명령 35,159개에서 기존 분류가 달라진 것은 16개다. 15개는 `$'…'`의 글자 수를 옳게 센 것이고 하나는 `winpty fullops rsi resume`을 알아본 것(T-17)이며, 막힘이 바뀐 명령은 없다.
- 독립 리뷰가 찾은 것을 고쳤다: 하위 명령 자리가 아닌 낱말에 걸리던 헛막힘, 환경 변수로 넘긴 대상이 승인 글에서 빠지던 것, `uv run --env-file=prod.env`처럼 떼어 낸 옵션이 승인 글에서 빠지던 것, 스크립트 하나의 두 갈래 가운데 하나만 승인받던 것, PowerShell의 `$r = <명령>`과 `$env:NAME=…`을 읽지 않던 것, 바깥의 환경 변수가 안쪽 셸과 치환에서 빠지던 것, 뒤에 정한 환경 변수와 폴더가 앞의 치환에 붙던 것, 이 PC의 환경 변수가 `ssh` 안쪽에 붙던 것, `*`가 많은 꼴이나 `cd`를 수천 번 이은 글, 큰 스크립트를 되풀이해 부르는 글에서 hook의 기한을 넘기던 것(넘기면 모든 규칙이 꺼진다).
- 35절이 푼 네 가지(깨진 설정의 읽기, 읽기 에이전트, 루트에서 이은 커밋, 병합된 브랜치 삭제)에 공개 명령을 붙여도 막히는지 시험으로 본다. 그러다 찾은 둘을 고쳤다: T-20의 squash 확인이 시간을 쓴 뒤에 긴 글을 읽으면 기한을 넘기던 것(T-21 판정을 먼저 끝낸다), 앞 규칙이 이벤트의 git 상한을 다 쓴 호출에서 기본 브랜치의 설정을 못 읽어 작업 트리에서 늘린 `pass`가 듣던 것(그 읽기를 상한 밖으로 빼고 1초로 묶었다).
- 실측. 이 PC의 세션 기록에서 뽑은 서로 다른 셸 명령 35,159개를 실행하지 않고 넣었다. 빈 `[approval]`이면 18개가 걸렸고 모두 실제 `gh release create`였다. 배포 명령까지 적은 설정이면 67개이고 헛막힘은 없었다.
- 접은 것: 명령의 뜻을 LLM으로 가리기(호출마다 비용이 들고 답이 흔들린다), 모든 `ssh`·`docker` 명령을 막기(상태 보기까지 막는다), 승인 없이 막기만 하고 기록을 남기지 않기(무엇을 승인했는지 확인할 수 없다).

## 37. 꾸민 사람 입력 막기 (2026-12-24)

레포 주인의 결정: main 보호와 꾸민 입력 막기. 급히 고칠 때 한 단계가 늘어남을 알고 골랐다.

- hook 규칙 T-22를 더했다(규칙 42개). 모든 레포에서 돈다. 막는 넷과 남는 길은 설계 7.5절에 있다. 기록의 형식과 이미 있는 기록의 판정은 바꾸지 않았다.
- 알려진 두 길(`fullops hook`에 넣기, 기록 고치기) 말고 둘을 더 찾아 함께 막았다: 중계의 주소로 보내기, 다른 세션의 터미널에 답을 쳐 넣기.
- 실측. T-21과 같은 명령 35,159개를 실행하지 않고 넣었다. FullOps 레포의 세션에서 걸린 것은 17개이고 모두 헛막힘이다: hook을 임시 레포에서 손으로 시험하거나 시간을 잰 명령 6개, 임시 레포의 기록을 옮긴 것 1개, 지금은 없는 1.x CLI의 스크립트 10개. 독립 리뷰가 이 규칙을 만들던 날(12월 24일)의 명령 1,972개로 다시 쟀을 때는 `run([…, 'hook', 'claude'])`이 든 소스를 Python으로 고친 것 5개가 더 걸렸다(편집 도구로 하면 통과한다). 실제로 꾸민 것은 기록에 없었다. 등록된 중계 세션이 보낸 55개(제 주소로 11, 터미널로 44)는 규칙의 예외라 막히지 않는다.
- 독립 리뷰가 찾은 것을 고쳤다: 같은 글에서 정한 변수로 적은 경로, 만들어 바로 부른 스크립트(T-21도 함께 본다), 해석기 속의 `os.system`·`subprocess`와 파일을 쓰는 함수, PowerShell의 파이프와 식을 놓치던 것. `tar`·`find -exec cat`·`xxd` 같은 읽기, 다른 프로젝트의 같은 이름 파일, `cargo test --test hook codex`, `fullops hook claude`라는 글자가 든 문서를 고치는 것, PowerShell의 `foreach ($l in Get-Content …)`와 `Set-Content x (Get-Content …)`, 해석기로 기록을 밖에 복사하는 것을 헛막던 것. 기록 경로가 많은 글이 hook의 기한을 넘기던 것. 헛막힘을 풀다가 놓친 것도 다시 막았다: 함수나 문장으로 나눠 부르는 hook, 폴더와 나눠 적은 `waiver.json`, `--from`에 이어 붙인 중계 주소.
- 접은 것: 부모 프로세스를 거슬러 올라가 호스트를 확인하기(호스트의 hook과 도구가 같은 셸을 거쳐 구분되지 않는다), 기록에 서명 붙이기(같은 사용자가 키를 읽는다), `orca terminal send`를 모두 막기(개발 서버와 자기가 연 셸을 다루는 정상 쓰임이 대부분이다).
- main 보호는 설계와 적용 명령만 적었다(`docs/proposals/main-protection.md`). 깃허브 설정과 워크플로는 바꾸지 않았다.

## 38. 조율자를 거친 승인과 Run (2026-12-27)

레포 주인의 결정: 조율자(등록된 중계)와 lead 창이 함께 도는 레포에서 난 고장 셋을 고친다. 배정을 받은 세션이 병합하거나 승인을 적지 못하는 규칙은 그대로 둔다.

- `fullops wait`가 다른 세션이 맡은 Run을 묻지 않고 가져오던 것을 고쳤다. Orca의 `run-use`는 앞 세션이 살아 있어도 Run을 옮긴다. 이제 `--take`를 줄 때만 부른다. 종료 규칙 X-05의 안내, `--no-wait`, 기록에 없는 Run, 실패 뒤 재시도, `dispatch`의 Run 고르기가 모두 같다. 끝난 lead의 Run을 이어받는 데 한 단계가 는다.
- Orca는 `run-use`한 세션의 다른 Run을 모두 푼다. `wait`가 그 기록을 비우고 알린다. 전에는 풀린 Run이 이 세션의 것으로 남아 X-05가 통과시키고 `dispatch`가 골랐다. `consumer_fenced`는 문구로 갈라, 아무도 맡지 않은 이 세션의 Run은 다시 묶는다.
- 풀린 Run은 맡은 Run의 보고를 기다리는 동안 X-05가 권하지 않는다. 한 세션이 이어받은 Run은 하나만 깨움을 받으므로, 권하면 둘을 끝없이 오간다. 기다릴 것이 없어지면 한 번 알린다. 풀린 뒤 남이 가져갔는지는 Orca의 `consumer_generation`으로 가리고, 확인하지 못하면 `--take`를 받는다.
- 등록된 중계가 맡은 Run의 실행 중인 worker는 X-05가 막지 않고 `--take`를 권하지도 않는다. 이 세션이 받아 적고 처리하지 않은 메시지는 전처럼 한 번 막는다: 이미 읽은 것이라 중계는 받지 못한다.
- 중계 답은 그 글에 ID를 적은 결정만 닫는다. 전에는 D001만 적은 답이 D002도 닫았다. 사람이 lead 세션에 직접 친 답은 전과 같다.
- 배정을 받은 세션의 거절문(RT-01, M-01, D-13, DC-04)이 까닭과 갈 곳을 말한다. DC-04는 전에 등록된 주소가 옛것일 수 있다고 해 엉뚱한 곳을 보게 했다.
- Orca 주소를 견줄 때 `orca_session_id:`가 있든 없든 같은 세션으로 본다. T-22는 막는 쪽에만 이 견주기를 쓴다.
- 접은 것: 앞 세션이 살아 있는지 보고 스스로 가르기. Orca의 `run-show`는 채팅 세션이 맡은 Run의 주인을 비워서 돌려준다.

## 39. 확인을 끝내지 못한 위험한 명령 (2026-12-27)

레포 주인의 결정: 확인할 시간이 모자라거나 승인 설정을 읽지 못했을 때, 위험한 브랜치 명령과 배포·공개·삭제 명령을 통과시키지 않고 막는다. "시간이 넘으면 통과"(G2)의 예외다.

- T-20과 T-21은 명령의 글이 걸리면 거부를 먼저 걸어 두고 확인한다. 훅의 기한을 넘기면 그 거부를 내고, 같은 명령을 다시 실행하라고 적는다. 다른 규칙과 다른 명령은 전처럼 통과다.
- 기본 브랜치의 승인 설정은 "읽지 못함"과 "절이 없음"을 가른다. 기억해 둔 것이 없고 git도 답하지 못했을 때만 뻔한 명령(`OBVIOUS`)을 막는다. 절이 없는 것을 한 번 읽은 레포와 기본 브랜치가 없는 레포는 달라지지 않는다. 이때도 사람의 승인 기록이 있으면 통과한다.
- 기한을 넘겨 통과한 것을 7.8절대로 세션당 한 번 사용자에게 알린다. 전에는 추적에만 남았다.
- 시험이 떨어지면 그 임시 레포의 추적에서 시간을 넘긴 줄을 함께 보인다. 규칙이 허락한 통과와 시간을 넘긴 통과는 출력이 같다.
- 접은 것: 배포를 뜻하는 낱말이 든 명령이나 모든 셸 명령을 막기. 보통 작업까지 멈춘다.

## 40. 할 일을 다 확인한 뒤의 완료 (2026-12-28)

레포 주인의 결정: 지시서의 할 일 목록을 다 확인하지 않은 과제는 `fullops done`이 돌려보낸다. 전에는 목록에 체크하라는 글만 있고 보는 규칙이 없었다.

- `done`에 R-13을 더했다. 체크하지 않은 항목을 다른 거절과 함께 한 번에 보인다. 못 한 항목은 그 줄 끝의 `못 함: <까닭>`으로 통과한다. 까닭의 내용은 판정하지 않는다.
- 막지 않는 것: `--failed`, 인박스가 없는 과제, 그 절이나 `- [ ]` 목록이 없는 옛 지시서. 자세한 조건은 설계 8.7절에 있다.
- 사용량 기록은 바꾸지 않았다. 거절은 다른 규칙처럼 `cli` 줄의 `reason`에 `R-13`으로 남는다. 한 번에 넷 이상이 거절되면 앞의 셋만 남는 한도도 그대로다.
- 접은 것: 모델이 요구와 결과를 견주는 검사. 체크가 사실인지는 전처럼 리뷰가 본다.

## 41. 모아서 한 번에 하는 리뷰와 병합 검사 (2026-12-29)

레포 주인의 결정: 독립 리뷰를 과제마다 하지 않고 진행 중인 과제를 모아 한 번에 한다. 이어서, 병합과 배정이 서로를 기다리지 않게 한다.

- 리뷰가 필요한 과제는 `merge`가 모아 두고 `review batch`가 통합 후보 커밋 하나로 리뷰한다(설계 8.9절). 필요 판정의 기준(400줄, 15개, `always`)은 그대로다. `[review] batch_max_tasks = 1`이면 전과 같다.
- 모은 표시는 완료 보고의 보류 안에 둔다. 옛 판은 보통 보류로 읽고, 새 판을 받기 전에 시작한 과제는 전의 흐름대로 끝난다.
- 여러 과제의 병합 검사는 모은 커밋에서 한 번 돈다. 실패하면 원인 과제만 뺀다. 검사는 따로 둔 통합 워크트리에서 돌아 그동안 배정할 수 있다.
- 그 검사를 미리 해 둔다. 과제가 모이면 뒤에서 합친 커밋을 검사하고, 병합은 바로 그 커밋일 때만 검사를 되풀이하지 않는다. 과제, 기본 브랜치, 원격, 검사 명령의 실행 파일이 하나라도 달라지면 다시 검사한다. 리뷰와 승인은 병합할 때 판정한다. 과제마다 하던 git 호출은 묶음마다 한 번으로 줄였고 과제별 병합 기록 커밋은 그대로 남는다. 접은 것: push를 뒤로 미루기. 로컬에만 들어간 병합을 끝난 것으로 보이게 하기 때문이다.
- 되풀이되던 거절을 줄였다. 리뷰가 도는 중의 `review check`는 거절이 아니라 기다리라는 답이다. 결론이 `reject`인 묶음은 RV-07로 되돌리지 않는다. lint 증거는 worker가 다음 과제로 덮기 전, 모을 때 옮기고 검사한다.
- 느슨해진 것: D-03은 백그라운드 병합에 든 보고와 모은 보고를 세지 않는다. D-05는 `REVIEW-BATCH-<n>`의 리뷰에 역할을 요구하지 않는다. H-03은 모아 둔 과제의 지시서를 완료 기록으로 옮기고 같은 역할의 다음 과제를 받는다: 막으면 모으는 동안 그 역할이 쉰다. RV-07은 거절한 묶음에만 걸지 않는다. M-02는 그대로다: 보고가 여럿이면 고르지 않고 묻고, 모은 뒤 보고가 앞 보고의 커밋을 담은 때만 앞의 것을 세지 않는다. 재리뷰는 달라진 파일만 본다. 리뷰와 lint를 통과하지 못한 것이 기본 브랜치에 들어가는 길은 늘지 않았다.
- 엄격해진 것: 모을 때 lint 증거를 리뷰의 9번과 같은 조건으로 본다. 앞 과제가 모이거나 병합 중이면 그것을 기다리는 행은 준비된 것으로 보지 않는다.
- 필요한 리뷰는 묻지 않고 한다(`[review] auto`의 기본값이 참이 됐다). 값을 적어 둔 레포는 그 값을 따른다. 리뷰를 생략하는 길은 전처럼 사람의 결정뿐이다.
- 단순한 완료는 lead의 판단 없이 뒤에서 병합한다. `auto_merge_on_accept`를 켠 레포에서만이고, 조건은 설계 8.6절에 있다. 이미 켜 둔 레포는 수락된 과제에 더해 이것도 돈다.
- 어느 길로 병합해도 완료 기록이 한 줄 남는다. 날것 병합은 종료 hook이, PR의 squash처럼 보고와 이어지지 않는 것은 `completion land`가 남긴다. 밖에서 한 리뷰는 `review note`로 적되 독립 리뷰를 대신하지 않는다.
- 독립 리뷰의 지적을 고쳤다. 함께 병합과 백그라운드 병합은 검사하기 전의 글을 기본 브랜치에 올리지 않는다: 통합 워크트리를 못 쓰는 레포는 기본 워크트리의 HEAD만 떼어 검사하고, 원격과 합친 커밋도 통합 후보에만 담는다. 하나씩 이어 가는 병합은 전처럼 합친 뒤 검사하되, 끊긴 뒤 다시 부르면 push하기 전에 다시 검사한다. 되돌릴 때는 자기가 만든 커밋인지 보고, 남의 커밋이나 변경이 있으면 멈춰 알린다. 넣기 바로 전에 보류와 결정을 다시 읽는다. 죽은 백그라운드 병합은 잠금으로 알아보고 한 번 알린다. 접은 것: 표시를 남기고 기본 브랜치를 옮겨 검사한 뒤 되돌리기(끊긴 사이에 검사하지 않은 글이 기본 브랜치에 보인다).
- 재리뷰의 지적을 고쳤다. 기본 워크트리에 커밋하는 다른 명령도 병합과 같은 잠금을 얻는다. 원격에 없고 검사한 기록도 없는 앞선 커밋은 다른 과제를 병합할 때 함께 검사한다. 접은 것: 검사 명령이 고친 파일을 스스로 되돌리기(그 사이 사람이 고친 글과 가릴 수 없다).
- 접은 것: 과제 키도 보고도 없는 PR을 스스로 찾아 적기(어느 과제인지 알 수 없다), 배포·공개 명령을 모은 과제가 있다고 막기(알리기만 한다), 시간 상한을 지키는 타이머(lead가 움직일 때 본다), 기능마다 묶음을 나누는 설정.

## 42. 바뀐 산출물 찾기와 정리 (2026-12-29)

레포 주인의 결정: 설계나 코드가 바뀌면 해당 산출물을 찾아 고치고, 필요 없는 산출물은 정리한다. 전에는 지시서에 적은 산출물만 고쳤고, 빠졌는지 보는 규칙이 없었다.

- `doc check --changed`와 `done`의 R-14를 더했다. 끝낼 때 실제로 바뀐 파일로 다시 계산하므로 과제 도중에 설계가 바뀌어도 된다. 산출물마다 본문을 고치거나 고칠 필요가 없는 까닭을 적는다.
- R-14는 기본이 알림이다. 막는 것은 레포가 `[deliverables] require = true`를 병합한 뒤의 과제부터다. 실제 레포의 병합 40건에 돌렸을 때 답을 요구한 산출물 다섯에 하나쯤이 헛것이어서 기본으로 막지 않는다.
- 답이 필요한 것과 참고를 갈랐다. 경로만 이어진 것까지 답하게 하면 한 과제에 열 개가 넘게 나온다.
- 머리글에 `describes`를 더했다. 글로만 동작을 적은 문서는 이름과 경로로 찾지 못하므로 이 칸으로 잇는다.
- `doc check --stale`은 보여 주기만 한다. 지우는 것은 사람이 고른 뒤의 커밋 하나다.
- 접은 것: 넓게 뒤지는 찾기 명령, 코드 그래프, 모델 호출, 문서 생성기, 스스로 지우기.

## 43. 화면을 재어 견주기 (2026-12-29)

레포 주인의 결정: 디자인도 객관적으로 견주면서 완성도를 높인다. 전에는 `done`이 `디자인 스킬:` 줄만 보고, 찍어 보고 고치는 단계와 기준이 없었다.

- 스킬 `fullops-frontend`에 `measure.mjs`와 `compare.md`를 더했다. 화면을 크게 바꾼 과제만 전후를 같은 조건으로 재고, 많아야 두 번 고친다. 세는 것과 기준은 설계 11.3.1절에 있다.
- 쓰는 기기(`PC 전용`, `PC와 모바일`, `모바일 전용`)를 화면설계서나 `DESIGN.md`에 먼저 적고, 그 값이 재는 폭을 정한다. 새 설정 키를 두지 않았다: 화면 설계의 일이고 화면마다 다를 수 있다. 근거가 있으면 에이전트가 정하고, 없거나 어긋날 때만 한 번 묻는다. 값과 실제 배치의 어긋남은 규칙으로 막지 않는다.
- 크다는 기준은 시험을 뺀 화면 파일 30줄이다. 한 줄이나 몇 줄 고치는 과제에는 글도 알림도 늘지 않는다.
- `done`은 빠진 것을 알리기만 한다. 막는 것으로 바꾸려면 크게 바꾼 과제 가운데 기록을 남긴 비율을 먼저 보고 따로 정한다.
- 브라우저와 axe-core는 싣지 않는다. 쓰는 레포에 없으면 `못 잼`이고 과제는 그대로 끝난다. 글자 대비는 axe가 없는 레포에서도 같은 식으로 세려고 직접 잰다.
- 디자인 스킬의 기본을 만들 때 하나, 비평할 때 하나로 줄였다. 스킬 본문은 짧아졌고 `compare.md`는 큰 변경에서만 읽는다.
- 가린 견주기(전후의 순서를 섞고 만든 쪽이 아닌 보는 이가 고른다)는 기본으로 하지 않는다. 한 번 재 보니 하위 에이전트가 33,217토큰을 썼다. 대부분은 그림이 아니라 새 에이전트의 첫 문맥이다. 지시서가 켠 과제만 한다.
- 접은 것: 숫자와 취향을 합친 점수 하나(숫자는 엉성함을 거를 뿐 멋짐을 뜻하지 않는다), 화면 그림의 픽셀 견주기(바꾸려고 바꾼 화면은 늘 다르다), 새 설정 키.

## 44. 과제 기록, 짧은 지시서, 이어 받기 (2026-12-29)

레포 주인의 결정: 토큰을 적게 쓰고, 개발을 일관되고 빠르게 하고, 사람에게 덜 묻는다. lead가 나누고 병합하는 동안 worker가 놀지 않게 한다.

- 지시서 양식을 짧은 뼈대로 줄였다. 쓰는 법은 `fullops-work` 스킬 한 곳에만 있고 화면 절과 운영 배포 절은 그 과제에만 붙는다. 옛 양식으로 진행 중인 과제는 그대로 끝난다: 옛 안내 줄은 전처럼 보고로 세지 않고, 네 칸이 없는 지시서에는 R-15를 걸지 않는다.
- 완료 기준은 네 칸이다(목표 숫자, 확인 명령, 낮추지 않을 조건, 멈출 때). 빈칸은 배정할 때 알리고 막지 않는다. `--next`만 빈칸을 막는다.
- 증거는 `qa/report.md` 한 곳에 남기고 `done`이 명령과 결과의 쌍을 본다(R-15). 처음 14일은 알리기만 한다. 날짜는 레포가 새 판을 적용한 날부터 세고 `fullops.toml`에 적는다. 시계나 날짜를 믿을 수 없으면 막지 않는다.
- 과제 기록에 부탁받은 시각, 단계별 시각, 쉰 까닭, 토큰을 더했다. 거절 까닭을 앞의 셋만 남기던 한도(40절)를 없앴다.
- `take_next`, `[decision] notify`, `shared_docs`는 설정한 레포에서만 돈다. 기본은 모두 꺼짐이다.
- 이어 받기는 worker가 아니라 `merge`가 한다. Orca의 보고는 Run을 맡은 lead에게 가고, worker의 터미널은 보고 뒤 곧 닫힌다.
- Windows에서 기다리는 프로세스는 `Start-Process`로 띄운다. 바로 띄우면 부모의 출력 파이프를 물려받아, 출력을 끝까지 읽는 호출자가 10분을 기다렸다.
- 이어 받기는 한 번에 들어간 과제 수만큼까지 배정한다. 묶음 병합에서 하나만 배정하면 함께 끝난 다른 역할이 쉰다.
- 접은 것: 새 LLM 리뷰, 공유 문서를 명령이 스스로 옮기기(어느 절에 넣을지는 판단이라 lead가 옮긴다).

## 45. 덜 묻고 가볍게 시작하기 (2026-12-29)

레포 주인의 결정: 묻는 횟수와 첫 턴의 문맥을 줄인다. 지금 막히는 것이 새로 통과하지 않는 선에서만 한다.

- 배포·공개의 승인을 다섯 개까지 묶는다(8.10절). 새 hook은 만들지 않았다: 명령들을 `&&`로 이은 호출 하나로만 돌게 하면 앞이 실패했을 때 셸이 멈춘다. 명령 하나짜리 승인은 그대로다.
- 묶을 수 있는 명령은 허용 목록으로 정했다. 막는 목록은 모르는 도구가 지우는 일을 놓친다. 그래서 원격 스크립트로 배포하는 레포는 묻는 횟수가 거의 줄지 않는다.
- 커밋에 든 스크립트를 표준 입력으로 원격에 넘기는 명령도 묶지 않는다. 글만으로는 변수, 함수, 부르는 다른 스크립트와 서버의 환경까지 가릴 수 없다.
- 되돌릴 수 있는 선택은 추천안으로 먼저 하고 `choices`에 적는다. `decisions`에 표시를 달지 않고 목록을 나눈 까닭: 승인을 찾는 코드가 하나라도 표시를 빠뜨리면 에이전트의 선택이 승인이 된다. 거꾸로 배포·공개의 승인도 리뷰 면제나 RSI 범위 면제의 답으로 쓰지 못한다: 묶음 승인은 늘 커밋에 묶이므로 같은 커밋의 리뷰를 물은 결정과 헷갈릴 수 있다.
- `fullops light`를 더했다(10.8절). 처음에는 `disableClaudeAiConnectors`만 쓰려 했으나, 위키가 계정의 연결로 오는 레포에서는 위키까지 끊긴다. 쓰는 연결이 있으면 나머지를 하나씩 끈다.
- 의존 플러그인을 끄면 fullops가 통째로 꺼지고 hook도 사라진다. 그래서 의존으로 적힌 것은 쓴 적이 없어도 남긴다.
- 실측(첫 턴, opus, 두 번씩): 빈 레포 44,867·45,516 → 39,574·40,035토큰. 규칙과 안내 글이 있는 레포 48,605 → 43,582토큰.

## 46. 병합 뒤에 남은 배정과 다음 과제 받기의 결함 (2026-12-30)

레포 주인의 결정: 이슈 #216과 다음 과제 받기·`fetch`의 결함을 한 판으로 고친다. 새 명령과 설정은 두지 않는다.

- 병합된 과제의 옛 배정은 Orca에 물어 끝난 것만 정산한다. 다시 배정할 때(`--reason`) 바로 정산하지 않은 까닭: 그 사유는 사람이 적은 말이라 앞 worker가 아직 돌고 있을 수 있다. 병합, `settle`, 다음 배정이 같은 함수를 부르므로 이미 걸린 레포도 풀린다.
- `take_next`의 배포 판정은 2.17.0 그대로 둔다. `배포용 이미지`를 이름으로 보아 풀어 주려다 접었다. 이름인지 배포하라는 말인지 낱말로 가릴 수 없고(동사, 도구 이름, 표, 영어가 끝없이 나온다), 허용하는 꼴을 좁게 정해도 지시서의 다른 줄이 배포를 시킬 수 있다. 잘못 건너뛰면 손으로 한 번 배정하면 되지만, 잘못 시작하면 배포가 된다. 대신 건너뛴 까닭을 병합이 끝났다는 메시지에 보인다.
- 미리 써 둔 지시서에 `--ui`·`--deploy`가 요구하는 절이 없으면 `task new`가 거절한다. 절을 저절로 붙이지 않은 까닭: 사람이 쓴 글이고, 붙은 절의 빈칸은 어차피 채워야 한다.
- 병합에 딸린 정산은 Orca를 통틀어 5초만 기다린다. 병합 잠금을 쥐고 있기 때문이다. 넘은 것은 다음 `settle`이나 배정이 본다.
- `fetch`를 다시 하는 자리는 병합이 아니라 git 호출이다. 인증의 잠깐 오류와 없는 브랜치는 종료 코드가 같아(128) 가리지 않는다. 진짜 실패는 3초쯤 늦게 알린다. 10초가 지나 끝난 실패는 다시 하지 않는다.
- 접은 것: 정산만 하는 새 명령(`settle`이 한다), 다시 하는 횟수의 설정, 지시서를 읽고 배포인지 가리는 모델 호출.

## 47. 리뷰가 보지 않은 병합과 하지 않고 닫힌 후속 (2026-12-30)

레포 주인의 결정: 쓰면서 드러난 고장 넷을 원인이 있는 자리에서 가장 작게 고친다. 새 명령과 설정은 두지 않고, 막는 규칙은 X-06의 한 경우만 푼다.

- 증분 판정(M-04)은 그대로 두고 자동 병합에만 조건을 더했다. 작은 수정에 리뷰를 다시 요구하지 않는다는 2.4.0의 결정은 lead가 보고 병합할 때의 것이다. 자동 병합에는 보는 사람이 없다.
- 조건은 길마다 막지 않고 하나로 두었다: 리뷰를 맡긴 적이 있으면 가장 늦은 리뷰가 통과했고, 그 커밋이 담겨 있고, 그 뒤가 문서와 기록뿐이어야 한다. 처음에는 끝난 리뷰 뒤의 코드 변경만 보았다가, 거절된 코드에 문서만 얹은 것, amend와 rebase, 확인하지 않은 거절, 코드 확장자가 아닌 설정과 SQL이 빠져나갔다. 허용할 것을 적는 쪽이 새 길에도 닫혀 있다.
- 통과한 커밋을 rebase만 해도 자동 병합하지 않는다. 내용이 같은지 가리는 규칙을 더하는 것보다 lead가 한 번 보는 편이 간단하다.
- 기본 브랜치에서 받은 남의 변경은 리뷰 뒤에 고친 것으로 세지 않는다. 세면 기본 브랜치를 따라잡을 때마다 자동 병합이 멈춘다.
- 후속 줄의 끝 괄호는 그 일을 남긴 과제다. 그 과제의 통합은 후속을 했다는 증거가 아니다. 역할 자리의 과제 키만 맡은 과제로 보고, 글에 나온 키는 보지 않는다. 역할만 적힌 줄은 저절로 닫히지 않게 되지만, 열린 줄을 사람이 닫는 편이 하지 않은 일이 사라지는 것보다 낫다. `plan compact`도 같은 조건으로 열린 줄을 옮기고 있어 함께 고쳤다.
- 재리뷰에서 뺄 파일은 그 파일을 대상으로 삼은 가장 늦은 리뷰로 정한다. 어느 리뷰에서든 읽었으면 빼는 것으로 하면, 뒤의 리뷰가 거절한 파일까지 빠진다.
- 이미 병합된 커밋의 기준은 병합 커밋에서 찾는다. fast-forward로 들어갔으면 남은 흔적이 없으므로 추측하지 않고 `--from`을 받는다. 기준을 알 수 있는 커밋에는 받지 않는다: 리뷰의 기준을 손으로 좁히는 길이 된다.
- X-06이 막힌 원인은 정산이다. Orca의 '승인 창에서 기다린다'는 알림을 `wait`가 `escalated`로 정산해 도는 리뷰로 세지 않았다. 정산 자체는 재배정과 D-10이 쓰므로 바꾸지 않고, X-06이 그 배정도 Orca에 묻게 했다. 다시 맡긴 리뷰가 있으면 앞서 멈춘 것은 세지 않는다. X-06을 푸는 근거는 Orca가 `live`라고 확인한 것만이다.
- 접은 것: 지시서의 글에서 리뷰가 필요한지 읽기, 자동 재리뷰, `done --followup`이 맡을 과제 키를 받기.

## 48. 살아 있는 worker의 배정을 끝난 것으로 적던 것 (2026-12-31)

레포 주인의 결정: 결함을 원인이 있는 자리에서 가장 작게 고친다. 47절은 정산을 그대로 두고 X-06만 고쳤으나, 같은 정산 때문에 D-10이 같은 과제의 겹친 배정을 막지 못했다.

- 알림은 제목이나 본문의 글귀가 아니라 `payload.stopReason`과 `payload.kind`로 가른다. Orca 1.4.x의 코드에서 배정을 닫는 `stopReason`은 `exited`·`lost`·`never-ready`·`start-failed`다.
- `finished`(보고 없이 턴을 끝냈다), `errored`(오류나 한도로 멈췄다), `interrupted`(사람이 도중에 끊었다)는 Orca에서 배정이 열려 있어도 전처럼 정산한다. worker가 멈춘 것은 맞고, 열어 두면 lead의 재배정이 막힌다. 대신 그 worker가 뒤에 물으면 배정을 다시 연다.
- 하위 배정은 전처럼 정산한다. 부모에게는 멈춘 하위 배정을 닫는 명령이 없어, 열어 두면 `fullops done`이 R-11에 계속 걸린다.
- 그 사이 다시 배정한 과제의 앞 배정은 질문이 와도 열지 않는다. 열린 배정이 둘이면 `done`이 어느 것의 보고인지 고르지 못한다.
- 열어 둔 리뷰 배정은 worker를 멈춘 뒤 닫을 길이 없어 그 역할을 잠갔다. 병합에 딸린 정산은 배정 뒤에 받은 보고를 찾는데, 리뷰는 보고 뒤에 시작한다. `task recover`는 작업 배정만 닫았다. 그래서 정산은 병합된 과제의 리뷰·조사 배정을 시각과 상관없이 보고, `task recover`는 그 과제·역할의 리뷰·조사 배정도 본다. 둘 다 Orca가 끝났다고 답한 것만 닫는다.
- 리뷰·조사 배정의 정산은 닫기만 한다. 메시지를 적거나 처리 표시를 하면 lead가 받지 않은 리뷰 보고가 `wait`에 나오지 않는다. 받지 않은 보고가 있으면 닫지도 않고 `wait`에 맡긴다. 되찾은 보고의 처리 표시는 전처럼 작업 배정의 것만이다.
- 묶음 리뷰는 통합되는 보고도, `task recover`를 돌릴 워크트리도 없어 정산이 늘 본다. 도는 동안에는 배정과 병합마다 Orca를 한 번 더 부른다.

## 49. 예산을 넘은 재작업은 사용자에게 묻고 연다 (2026-12-31)

레포 주인의 결정: 재작업이 예산(2번)을 넘으면 사용자에게 질문을 올리고 계속한다. 전에는 "사용자에게 올려라"라고 알리기만 해서, 묻지 않은 채 같은 방식의 재작업이 이어졌다.

- 결정을 열었는지만 본다. 답을 기다리면 lead가 멈추고, lead가 무엇을 물었는지 낱말로 판정하면 잘못 막는다. 그래서 lead가 연 것이면 그 과제의 다른 질문도 센다.
- fullops가 스스로 연 결정(M-04와 묶음의 리뷰 질문, D-07의 한도 재배정)은 세지 않는다. `[review] auto = false`면 재작업 뒤의 병합마다 리뷰 질문이 열려 이 규칙이 늘 풀렸다. 기록에 새 칸을 두지 않고 fullops가 쓰는 질문의 글로 가린다.
- 첫 재오픈의 시각을 새로 적는다. 배정 기록에서 미루어 알 수도 있지만, 재오픈과 배정 사이에 연 결정을 놓친다.
- 접은 것: 줄인 범위나 바꾼 전제를 한 줄 적게 하기. 지시서에 이미 그런 글을 적고도 거절이 이어진 일이 있었다.

## 50. 화면을 확인할 브라우저를 레포가 고른다 (2026-12-31)

레포 주인의 지시: Orca를 쓰면 브라우저 확인을 Orca 브라우저로 하고, ego lite와 일반 Chrome도 후보로 두어 설정하게 한다. 기본은 Orca 브라우저다.

- 자리는 `[test] browser`다. `test_level`처럼 최상위에 두지 않은 것은 `init`이 다시 쓰는 키가 아니고, 뒤에 더한 선택 설정이 모두 표이기 때문이다.
- 적지 않은 것과 `orca`라고 적은 것을 가른다. 앞은 Orca를 쓸 수 없으면 Chrome으로 넘어가고, 뒤는 넘어가지 않고 알린다.
- 브라우저를 감싸는 명령을 만들지 않았다. 세 도구가 자기 안내를 내는 명령을 이미 갖고 있고 판마다 바뀐다. 스킬에는 그 안내를 읽는 명령만 적었다.
- 세션 시작 글과 `status`에 넣지 않았다. 화면을 열지 않는 세션이 대부분이다. 고르는 규칙은 `fullops-test`의 `browser.md`와 `doctor`의 행 두 곳에 있다. `doctor`는 호스트 CLI를 모두 불러 느려서 에이전트에게 부르라고 하지 않는다.

## 51. 검사를 기다리는 시간을 줄인다 (2026-12-31)

레포 주인의 결정: 이슈 #221의 여섯 가지를 모두 한다. 시험을 빼거나 게이트를 풀어서 줄이지 않는다. 새 설정을 적지 않은 레포는 대기열(2.19.0부터 자리 하나)만 빼고 전과 같이 돈다.

먼저 읽어 보니 둘은 이미 있었다. 명령별 `timeout_seconds`는 코드에 있고 안내에만 없었다. `fullops merge A B C`는 합친 트리를 한 번 검사하고 실패하면 반으로 갈라 원인 과제만 뺀다(8.8절). 그래서 이 둘은 빈 곳만 채운다.

| 항목 | 바꾸는 곳 | 설정(기본) | 실패할 때 | 시험 |
|---|---|---|---|---|
| 통과 기록 인정 | M-05(`merge.rs`), `pass.json`의 새 칸 `clean` | 없음 | 하나라도 다르거나 `clean`이 아니면 전처럼 M-05 | 같은 기록이면 병합, HEAD·base·설정·레벨·`clean`을 하나씩 틀리면 거절 |
| 과제가 바꾼 파일만 | `lint/scope.rs`, `pass.json`의 새 칸 `paths_from`과 `whole` | 없음 | 가리지 못하면 전처럼 넓은 범위. 건너뛴 명령은 병합이 합친 결과에서 돌린다 | main을 합친 문서 과제, 손으로 푼 충돌, 못 가리는 모양 셋, 병합 lint는 그대로, 건너뛴 검사가 깨지는 세 모양과 설정이 바뀐 모양(고르기 규칙은 표 시험 하나, 이름 재사용과 있던 명령에 합친 것은 진짜 병합으로)을 하나씩·묶음·미리 검사로, 코드 파일이 0인 과제, 앞 과제와 앞 회차, 깨진 기본 브랜치를 고친 뒤, 역할 없는 체크아웃 |
| 명령별 시간 제한 | LINT-003 | `commands[].timeout_seconds`(레포 값) | 80%를 넘으면 WARNING. 통과는 그대로 | 경계 값, 명령 값이 레포 값을 이긴다 |
| 대기열 | `fullops-store`의 `queue.rs`, `lint`, `merge` | `fullops.toml`의 `[test] lint_slots`(1) | 프로세스가 죽으면 OS가 잠금을 풀고 다음 차례가 표를 치운다 | 순서, 동시에 도는 수, 죽은 표, 앞당기기와 밀림 상한, 병합 안의 lint |
| 시험 나누기 | `lint/stages.rs`, 시험 수 읽기 | `commands[].shards`(나누지 않음) | 묶음 하나라도 실패하거나 시작하지 못하면 명령 전체가 실패 | 합친 결과, 한 묶음 실패, 시작 못 함, 시험 수와 `모름` |
| 묶음 병합 | 있던 `merge/group.rs`(차례를 기다리는 것만 더했다) | 없음 | 검사를 통과한 조합만 들어가고, 모두 실패하면 main은 그대로 | 모두 실패하면 로컬·원격 main이 그대로, 함께일 때만 실패하는 짝은 앞의 과제만 |

- **통과 기록.** 완료 보고의 `lint_head`가 그 SHA를 덮지 못할 때만 worker 워크트리의 `pass.json`을 본다. 이때는 네 값이 모두 같아야 한다. 보고가 lint를 적지 않았을 때 쓰던 느슨한 판정(더 옛 기준도 받는다)을 넓히지 않는다. 검사 명령이 파일을 고쳤으면 검사한 글과 커밋이 다르므로, 명령이 모두 끝난 뒤에도 HEAD와 작업 폴더가 그대로였는지를 `clean`으로 적는다. 이 칸이 없는 옛 기록은 받지 않는다.
  - 지금의 믿음 수준과 견주면: 서명 없는 로컬 파일을 믿는 것은 같다(검증 보고의 R1 미확인 항목). 보고에 lint가 없을 때 이미 보던 그 파일을, 보고가 옛 통과를 가리킬 때도 본다. 다른 것은 확인이 더 많다는 점이다. `pass_covers`를 그대로 거친 뒤 HEAD·base·설정 지문·레벨이 모두 같고 `clean`이어야 하므로, 지어내기가 전보다 쉬워지지 않는다. 판정은 보호 경로인 `merge.rs`에 두어 자기개선 회차가 풀지 못하게 한다.
- **과제의 범위.** 기본 브랜치가 아닌 브랜치에서, 병합 커밋으로 기본 브랜치를 합쳤을 때만 좁힌다. 좁힌 기준은 합친 기본 브랜치의 커밋 M이고, M과 HEAD가 다른 파일이 과제의 변경이다. 손으로 푼 충돌은 M과 다르므로 남는다. `paths` 판정에만 쓴다. `paths`가 없는 명령, 코드 변경 여부, 내장 검사는 전처럼 넓은 범위를 본다. 공통 조상이 둘 이상이거나, 갈라진 뒤 합친 적이 없거나, `--level`을 주었거나(전체 회귀용이다), 떼어 낸 HEAD면 좁히지 않는다. 병합 lint는 기본 브랜치나 떼어 낸 HEAD에서 돌므로 좁혀지지 않는다.
  - 병합은 검사하는 동안 로컬 main을 잠깐 옮겼다가 되돌릴 수 있다. 그 사이에 main을 합친 과제는 되돌려진 커밋을 'main에서 온 것'으로 보고 넘어간다. 그래서 `paths_from`이 지금 기본 브랜치에 없으면 M-05가 그 통과를 받지 않는다.
  - **건너뛴 명령은 병합이 합친 결과에서 돌린다.** 언제나 지키는 것은 둘이다. 가: worker가 건너뛴 명령은 합친 결과에서 반드시 돈다. 나: 병합의 검사 기준은 언제나 지금의 병합 전 tip과 그 설정이다. 앞의 세 모양은 하나씩 어겼다: 좁힌 통과를 그대로 다시 썼고(가), 코드 파일이 0인 과제와 앞 과제를 담은 과제에서 기록을 버렸고(가), 옛 시작점부터 옛 `lint.json`으로 다시 검사해 과제와 무관한 변경이 멀쩡한 과제를 막았다(나).
  - 그래서 옛 커밋은 **명령을 고를 때만** 쓴다. 병합은 `lint --from <병합 전 tip>`을 한 번 돌리고, 좁힌 통과마다 `--recheck <그 통과의 시작점>..<합친 기본 브랜치 커밋>..<검사한 커밋>`을 넘긴다. lint는 그때의 설정으로 '넓게 보면 돌았는데 좁혀서 건너뛴' 명령을 셈하고, 아래 표대로 고른 지금 설정의 명령을 바뀐 파일과 상관없이 돌린다. 통과가 여럿이면(함께 병합하는 과제, 아직 병합하지 않은 앞 회차와 앞 과제) 합집합이고 검사는 한 번이다. `--recheck`는 돌릴 명령을 늘리기만 한다.
  - 같은 명령인지는 이름이 아니라 **정의 전체**(`name`, `run`, `cwd`, `kind`, `level`, `required`, `paths`, `timeout_seconds`, `shards`)로 본다. 이름만 보면 옛 이름을 가벼운 검사가 쓰거나, 있던 명령에 합쳐지거나, 둘로 나뉠 때 진짜 검사가 빠진다. 검사가 어디로 옮겨 갔는지 짐작하지 않고, 옛 설정에 없던 정의를 모두 돌린다. 읽은 뒤의 값을 견주므로 칸의 차례와 기본값을 적었는지는 차이가 아니다. `paths`의 차례처럼 뜻이 같은 다른 차이는 달라진 것으로 보아 더 돌 뿐이다.

    | 옛 커밋과 지금 tip 사이 | 지금 tip에서 도는 것 |
    |---|---|
    | 건너뛴 명령이 모두 글자 그대로 있다 | 그 명령만(같은 이름이 둘이면 둘 다). 레벨이 맞지 않아도 돌린다 |
    | 건너뛴 명령이 하나라도 사라졌거나 달라졌다(이름, `run`, `paths`, 레벨, 제한 시간 등) | 건너뛴 이름의 지금 명령에 더해, 옛 설정에 똑같은 것이 없는 명령 모두. `paths`와 레벨이 맞지 않아도 돌린다 |
    | 위와 같은데 옛 설정에 없던 명령이 하나도 없다(검사를 지우기만 했다) | 모든 명령. 그만둔 것인지 있던 명령의 스크립트에 합친 것인지 알 수 없다 |
    | 건너뛴 명령은 그대로이고 새 명령이 생겼다 | 건너뛴 명령만 더한다. 새 명령은 병합 전 tip부터 바뀐 파일로 판정한다 |
    | 건너뛴 명령은 그대로이고 worker가 돌린 명령이 바뀌었다 | 더하지 않는다. 병합 전 tip부터 바뀐 파일로 판정한다 |
    | 명령 밖의 설정(전체 `timeout_seconds`, `parallel_tests`, `exclude`, 규칙, 시험 레벨)만 바뀌었다 | 건너뛴 명령만. 지금의 설정으로 돌린다 |
    | 정규식 규칙, 크기, LINT-002·LINT-003 | 병합 전 tip의 규칙과 제한 시간, 그 뒤에 바뀐 줄만 본다 |
    | 옛 커밋이나 그때의 설정을 git이 읽지 못한다 | 모든 명령 |
    | 보고의 기록이 깨져 어느 커밋인지 모른다 | M-05로 막는다. 바로 이 변경을 다시 검사한 통과가 있으면 그것을 따른다 |
  - 코드 파일을 바꾸지 않은 과제도 같다. 증거를 묻는 것(M-05)과 건너뛴 명령을 돌리는 것은 따로다. 그래서 main을 합친 문서 과제도 건너뛴 명령이 있으면 병합 때 검사가 한 번 돈다.
  - `done`은 통과 기록을 읽지 못했으면 그렇다고 적어 병합이 막게 하고, 통과 없이 다시 보고해도 앞서 적은 기록을 지우지 않는다. 역할이 없는 체크아웃은 좁히지 않는다: 그 통과는 PR로 올라가 `fullops merge`를 거치지 않는다.
  - **나의 예외 하나.** worker가 건너뛴 명령이 지금 tip에서도 실패하는 동안은 과제와 무관해도 막힌다. 깨진 기본 브랜치 위에서는 그 검사가 과제를 가려 주지 못한다. 누구 탓인지 다른 커밋을 꺼내 가리는 길은 보호 경로를 다시 복잡하게 만들어 두지 않았다. 거절 글이 명령의 이름과 기본 브랜치에서 먼저 돌려 볼 명령을 적고, 기본 브랜치를 고치면 다시 배정하지 않고 병합하면 된다. 건너뛴 명령이 사라지거나 달라져 표의 둘째, 셋째 줄로 함께 도는 명령도 같다: 그것이 지금 tip에서 실패하고 있으면 막힌다. 어느 것이 그 검사를 이어받았는지 모르기 때문이다.
  - 정의가 그대로인 명령이 옮겨 온 검사를 맡고 있으면 모를 수 있다. 이때 그 검사는 병합에서 돌지 않을 수 있다. 모양은 셋이다.
    - 건너뛴 명령을 지우며 있던 명령의 스크립트에 합치고, 무관한 새 명령을 함께 더했다.
    - 건너뛴 명령의 정의는 두고 스크립트만 가볍게 바꾸고, 진짜 검사는 새 명령으로 옮겼다.
    - 건너뛴 명령을 지웠는데 같은 스크립트를 다른 `paths`로 부르는 명령이 그대로 있고, 무관한 새 명령을 함께 더했다.
  - 원격이 없는 레포에서 검사 전에 끊긴 병합은 이미 들어와 있으므로, 그 병합 커밋의 첫 부모를 병합 전 tip으로 본다. 병합 커밋 없이 들어왔으면 worker가 마지막으로 좁힌 기본 브랜치의 커밋이다.
  - 건너뛴 명령은 `fullops merge`로 넣을 때만 돈다. 날것 `git merge`나 push, 역할 브랜치의 PR로 넣으면 돌지 않는다. 원격이 없는 레포에서 검사 중에 강제로 끝난 병합을 hook이 통합된 것으로 닫아도 그렇다. 2.18.0에서는 worker의 lint가 넓게 돌아 `done`에서 막히던 것이다.
  - 남은 빈 곳(전부터 있었다): main을 push한 뒤 `--from` 없이 돌린 lint는 시작점이 합친 main이라, main에서 온 파일만 보는 명령은 worker에서도 병합에서도 돌지 않는다. `paths`가 서로 기대는 폴더를 함께 적어야 막힌다.
- **대기열.** `<공용 폴더>/lint-queue/`에 표를 하나씩 둔다. 표마다 OS 잠금을 쥐고 있어, 잠금이 풀린 표는 죽은 것이다. PID나 시각으로 가리지 않는다. 먼저 온 표부터 시작한다. 자리는 `fullops lint` 하나(병합이면 검사 한 번)가 쥐고, 그 안의 명령과 묶음은 함께 돈다.
  - 돌릴 명령이 있을 때만 줄을 선다. 문서만 바꿔 명령이 모두 건너뛰어지는 lint는 기다리지 않는다. 기다리는 동안 커밋이나 작업 폴더가 바뀌었으면 처음부터 다시 셈한다.
  - 급한 과제는 `fullops lint --first <KEY>`로 기다리는 표를 앞으로 옮긴다. 두 번 앞지름을 당한 표는 급한 것과 같은 줄에서 온 차례대로 선다. 그래서 끝없이 밀리지 않는다.
  - 잠금의 차례는 `landing.lock` 다음이 자리다. 자리를 쥔 채 `landing.lock`을 기다리는 곳은 하나뿐이고, 10초 안에 얻지 못하면 자리를 내놓고 다시 선다. 병합이 자리를 쥐고 부르는 lint와 검사 명령이 다시 부르는 lint는 환경 변수로 그 사실을 알고 줄을 서지 않는다.
  - 체크아웃의 잠금은 둘이다. `lint/lock`은 기다리는 동안에도 쥐어 두 번째 lint를 바로 돌려보내고, hook이 '검사하는 중'을 아는 값이다. `lint/run.lock`은 자리를 얻은 뒤에 잡고 결과 파일을 지킨다. 하나였을 때는 줄을 선 lint가 자리를 쥔 병합의 lint를 막았고, 병합은 그것을 검사 실패로 읽었다. 하나를 자리 뒤로 옮기기만 하면 기다리는 worker의 종료를 X-01이 막게 되어(hook은 보호 경로다) 둘로 나눴다.
  - 자리가 둘 이상이거나 돌릴 명령이 없는 lint와는 여전히 겹칠 수 있다. 그때 병합은 과제를 탓하지 않고 그 lint가 끝나기를 기다린다. 기다린다는 것을 stderr에 한 번 알린다. lint를 되풀이해 띄워 보는 대신 잠금을 먼저 살펴본다: 되풀이하면 정상인 기다림이 사용 기록에 오류 종료로 쌓여 자기개선 신호를 흐린다. 기다림에 상한은 두지 않았다: 명령마다 제한 시간이 있고 죽은 프로세스의 잠금은 풀린다.
  - `git status`는 색인 잠금을 잡지 않게 부른다. 자리를 넘겨받은 lint의 `status`가 병합의 기록 커밋과 같은 순간에 돌아 커밋이 실패할 수 있었다.
  - 한계: 기본 워크트리에서 하는 병합은 `landing.lock`을 쥔 채 차례를 기다린다. 그동안 다른 병합, 배정, 기본 워크트리의 `task new`·`done`은 10초 뒤 거절되고, 거절 글이 대기열을 함께 알린다. 일시 정지된 프로세스가 쥔 자리는 스스로 풀리지 않는다.
  - 달라지는 점: 워크트리가 여럿인 레포에서 동시에 돌던 lint가 차례로 돈다. 전처럼 돌리려면 `lint_slots`를 올린다.
- **시험 나누기.** `{shard}`는 1부터 `{shards}`까지다. 묶음을 도구가 나누므로 새 시험 파일이 빠지지 않는다. 묶음마다의 시험 수는 pytest, cargo, nextest, Jest, Vitest, `node --test`의 요약 줄에서만 읽는다. 읽지 못하거나 두 도구의 요약이 섞였으면 `모름`이다. 통과한 묶음의 시험이 0개면 LINT-004(WARNING)로 알린다: 나누기 옵션이 틀려도 통과로 끝나는 도구가 있다. 시험 안에서 같은 도구를 다시 돌리면 그 요약까지 더해 수가 커질 수 있다. 동시에 도는 양은 `lint_slots` × `shards`다.
- **접은 것.** 급한 정도의 단계, 자리의 시간 상한(명령마다 제한이 있다), 묶음끼리의 시험 수를 이전 실행과 견주기, 도구마다의 나누기 옵션을 알아서 붙이기.
- **잰 것**(Windows, 6코어 12스레드, 다른 일도 도는 PC. 이 레포의 `lint_doc` 시험 32개, `fullops lint`로 돌림).

| 잰 것 | 나누지 않음 | `shards: 4` | 시험 수 |
|---|---|---|---|
| 시험을 하나씩 도는 도구(`RUST_TEST_THREADS=1`) | 143초 | 46초 | 32 / 8+8+8+8 |
| 이미 스레드로 나누는 도구(cargo 기본) | 38초, 59초 | 40초, 60초 | 32 / 8+8+8+8 |

  - 도구가 이미 코어를 다 쓰면 줄지 않는다. 그래서 이 레포의 `lint.json`에는 `shards`를 적지 않는다. PC가 바빴던 첫 회차(나누지 않음 160초·160초, 나눔 42초·82초)는 견주는 데 쓰지 않았다.
  - 두 워크트리에서 함께 부르면 자리 1개일 때 동시에 돈 검사가 1개(합쳐 98초. 뒤의 것은 결과의 초가 51초이고 기다린 시간은 들지 않았다), 자리 2개일 때 2개(합쳐 60초)였다. 자리 하나는 시간을 줄이는 값이 아니라 겹쳐서 넘기는 시간 초과를 막는 값이다.

## 52. 헛막힘 여섯을 고친다 (2027-01-02)

레포 주인의 결정: 느슨해지는 규칙 셋(DOC-003, SEC-001, ANTI-004)을 모두 푼다. 시험을 건너뛰는 표시를 일부 놓칠 수 있다. 새 기능과 새 설정은 없다.

- **머리글의 따옴표(DOC-002·DOC-003).** 형식 검사는 여전히 `render`와 글자를 견준다. 견주기 전에 글 값의 줄만 읽은 값 그대로, `"…"`, `'…'` 가운데 하나면 정해진 표기로 바꾼다. 읽은 값끼리만 견주지 않은 까닭: 그러면 주석, 순서, 목록 표기, 겹친 줄이 모두 통과한다. 목록 원소의 따옴표는 전처럼 막는다. `doc stamp`가 쓰는 글은 그대로다.
- **셸 변수(SEC-001).** 예외를 `SECRET_OK`에 넣지 않고 `SECRET`이 그 꼴을 건너뛰게 했다. `SECRET_OK`는 줄 전체를 풀어 주므로, 같은 줄에 진짜 값이 함께 있으면 놓친다. 작은따옴표는 셸이 변수를 풀지 않으므로 풀지 않았다. 이름은 환경 변수의 관례인 대문자·숫자·`_`만 받는다: 셸이 아닌 언어에서는 `"$ecret123"`이 진짜 값일 수 있다.
- **`fit(`(ANTI-004).** 괄호 뒤에 따옴표가 올 때만 보는 방법은 쓰지 않았다: 이름을 변수로 준 표식과 괄호 뒤에서 줄을 바꾼 표식을 놓치고, 글 `to fit ("…")`는 여전히 막는다. 표식은 문장이므로 문장이 시작하는 자리를 본다. 다른 표식(`xit`, `fdescribe`, `it.only` 등)의 판정은 그대로다.
- **Windows에서 띄우지 못한 명령.** 오류 193을 `NotProgram`으로 가른다. `doctor`는 `PATHEXT`가 아니라 `.exe`·`.com`·`.bat`·`.cmd`만 바로 뜨는 것으로 본다. `PATHEXT`에는 `.js`와 `.vbs`도 있는데, 바로 띄우면 같은 오류다.
- **상대 경로 실행 파일.** Windows는 부른 쪽의 폴더에서 찾고 다른 OS는 `cwd`에서 찾았다. Windows도 `cwd`에서 찾게 맞췄다.
- **`init --mode dev`.** 이미 dev 모드면 `primary_branch`를 두고 `--primary-role`만 반영한다. 주 담당 브랜치를 바꾸는 명령은 `fullops mode dev`다.
- **`upgrade --verify`.** 동작은 그대로 두고 도움말에 파일을 고친다고 적었다.

## 53. 기다리는 쪽을 헛되이 막지 않고, 보류를 자동 병합이 듣는다 (2027-01-02)

레포 주인의 결정: 막는 규칙 둘(X-01·X-03의 기다림, 배경 명령의 판정)을 허락한 만큼만 푼다. 새 기능과 새 설정은 없다.

- **보고 전의 보류(조임).** 작은 완료는 `wait`가 받는 순간 스스로 병합되는데, 보고 전의 `hold <KEY>`는 배정에만 적혀 자동 병합이 몰랐다. 성공 보고를 적을 때 그 과제의 보류를 보고로 옮긴다. 옮기면 `resume`, `merge`의 거절, `status`가 모두 전의 길로 듣는다. 옮기기만 하면 재작업의 새 보고나 재작업 앞의 보고가 보류를 지나치므로, 자동 병합의 판정(`wait`와 `review check`가 함께 쓴다)은 과제 단위로 본다: 그 과제의 보고나 배정 어디에든 풀지 않은 보류가 있으면 병합하지 않는다. `--completion`으로 보고를 골라 건 보류는 그 보고만의 것으로 남긴다: 통과한 커밋 위에 문서만 얹은 새 보고가 스스로 들어가는 전의 동작이 여기에 기댄다. lead가 손으로 부른 `fullops merge`는 전처럼 고른 보고의 보류만 본다. 지시서의 글을 읽어 리뷰가 필요한지 가리는 일은 47절대로 하지 않는다.
- **결정이나 보류를 기다리는 worker(X-01·X-03, 느슨해짐).** lead가 질문에 "사용자에게 묻는 중"이라고 답하면 Orca의 질문은 닫혀, 답을 기다리는 worker를 막았다. 그 과제에 lead가 연 결정이 열려 있거나 lead의 보류가 있으면 기다림으로 친다.
  - 결정을 연 쪽을 `by_lead`로 적고 그것만 센다. `hold`와 같은 판정이다: worker의 워크트리에서 불렀거나, 도는 배정이나 끝난 하위 worker의 터미널이면 lead가 아니다. 이 표시가 없던 옛 결정은 세지 않는다.
  - dev 직접 작업의 기다림과 달리 물은 뒤의 사람 턴은 보지 않는다. 사람이 lead와 다른 이야기를 해도 worker의 답은 오지 않았다. 답이 오면 결정이 닫히고 다시 막는다.
  - 하위 worker는 부모가 답하므로 전처럼 막는다.
- **이름이 `dev`인 스크립트(느슨해짐).** 시험과 검사를 모두 `node scripts/dev.mjs … check`로 돌리는 레포에서는 배경 시험이 늘 서버로 읽혔다. 인자에 끝나는 일이 있으면 모르는 명령으로 본다: 결과를 내는 명령으로 치지는 않으므로 한 시간 한계가 그대로 걸린다. 이름이 바로 `dev`인 것만이다: `start-dev`처럼 마디가 더 있는 이름은 `test`를 환경 이름으로 받는 서버일 수 있다. 옵션 바로 뒤의 낱말은 그 옵션의 값일 수 있어 세지 않고, 입력 파일의 이름과 머무는 말(`daemon`, `up`)이 든 것도 일로 치지 않는다. 함께, 붙여 쓴 PowerShell 대입(`$w='…/dev'`)의 폴더 이름을 명령으로 읽지 않는다. 값이 따옴표로 감싼 폴더이고 그 이름이 폴더를 옮기는 데만 쓰일 때다. 확장자가 있는 값과 다른 데 쓰는 이름은 전처럼 본다.
- **X-05의 글과 `--ack all`.** 끝난 Run의 메시지 ID 수십 개를 턴마다 되풀이했다. 막는 때와 지문은 그대로 두고 글만 줄였다. 하나면 ID를, 여럿이면 `all`을 적는다. 질문이 묻히지 않게 종류별 개수를 적는다.
- **만료된 결정.** 과제가 보관된 뒤에는 다시 물을 일이 없는데 세션마다 다시 물으라고 알렸다. 과제를 보관하는 정리에서 함께 닫고, 답이 아직 필요한 것이 묻히지 않게 닫은 ID를 알린다.
- **접은 것.** 지시서에 리뷰 부탁을 적는 칸, 설정 파일을 리뷰 판정의 줄 수에 넣기, 잘린 명령 글의 폴더 이름.

## 54. 화면을 만들기 전에 읽는 규칙 파일과 번호 검사 (2027-01-03)

레포 주인의 결정: UI와 UX 규칙을 한 파일에 담은 `DESIGN.md`를 만들고 그 번호로 화면을 검사하게 한다. 회사 샘플 넷을 넣고, 샘플의 작은 잘못은 고쳐서 넣는다. 꼴과 잇는 표는 설계 11.3.2절에 있다.

- **`fullops-frontend` 안에 넣었다.** 이 스킬이 이미 `DESIGN.md`를 정본으로 읽고 화면을 잰다. 새 스킬, 새 CLI 명령, 새 설정은 없다. 만드는 절차와 샘플은 쓸 때만 읽는다.
- **스크립트를 더하지 않고 `measure.mjs`에 `start`와 `check`를 넣었다.** 배포본의 스크립트는 둘이라는 G4를 지킨다. 받은 검사기는 Python과 YAML 꾸러미가 있어야 돈다.
- **생성기는 옮기지 않았다.** 받은 생성기는 네 회사의 값이 안에 적혀 있어 네 파일만 만든다. 샘플로 시작하면 복사로 끝나고, 공식 가이드로 시작하면 빈 틀 `samples/guide`를 채운다. 공통 규칙의 글이 다섯 파일에 겹치지만, 샘플은 저마다 온전한 파일이어야 하므로 글을 모아 만드는 길은 두지 않았다.
- **근거의 이름을 코드에 적지 않았다.** 받은 검사기는 회사 이름 목록으로 근거를 가려 새 회사를 모른다. 파일이 스스로 뜻을 적은 이름만 받게 바꿨다.
- **지켰다는 칸을 두지 않았다.** 잇는 번호마다 규칙의 글 가운데 일부만 잰다. 0이면 지켰다고 읽히는 칸이 있으면 재지 못한 것이 섞이므로, 어긴 것과 눈으로 볼 것 둘만 낸다.
- **작은 고침은 정본을 다 읽지 않는다.** 머리 값과 `COL`, `CMP`, `ACC`, 고치는 것에 맞는 묶음만 읽는다. 늘 읽는 묶음 셋은 리뷰의 의견을 따랐고, 놓치는 것이 얼마나 되는지는 재지 않았다.
- **공통 번호의 뜻은 바꾸지 않는다.** 잰 결과가 번호로 이어지므로, 뜻이 달라지면 새 번호를 쓴다.
- **샘플의 위아래 여백을 `spacing` 값으로 바꿨다.** 5, 10, 11, 15px은 높이에서 줄 높이를 뺀 나머지의 절반에 가까운 값이었다. Material과 Carbon의 버튼 코드도 이 여백을 높이에서 계산하고, 여백의 이름을 따로 두지 않는다. 그래서 공식 값인 높이를 두고, 여백은 높이 안에 들어가는 `spacing` 값으로 낮췄다. 글은 가운데에 두므로 한 줄짜리 부품의 모양은 같다. google 입력칸의 16px은 `spacing` 값이지만 테두리 2px을 더하면 높이 56px을 넘어 12px로 낮췄다. LAY-5의 글은 바꾸지 않았다. apple 버튼의 좌우 20px은 모양이 바뀌므로 `button-x`라는 이름을 더했다.
- **google의 어두운 화면은 `background-grouped`와 `surface`를 맞바꿨다.** Material의 어두운 화면에서는 surface-container가 surface-container-low보다 밝다. 두 색 모두 공식 값이다.
- **접은 것.** `[결정 D012]`의 결정이 정말 있는지 확인하기(hook과 CLI가 부르지 않는 스크립트가 결정 기록까지 읽어야 한다), YAML의 목록과 여러 줄 글 읽기(이 꼴은 쓰지 않고, 만나면 줄을 알린다), 값에 없는 색·크기·모서리를 화면에서 찾는 새 검사(지금은 `offtoken`과 `offscale`이 `var()`를 거치지 않은 값을 센다), 규칙 위반으로 완료 막기, 루트가 아닌 자리의 `DESIGN.md`, 공식 가이드 주소 목록.
