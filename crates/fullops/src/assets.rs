//! 내장 자산의 상수(설계 10.1절). 원본은 `crates/fullops/assets/` 아래에 있다.
//! 아래 넷은 뼈대(묶음 A)가 둔 것이고 이름·파일 자리·표 머리·안내 문장을 동결 뒤 바꾸지 않는다(파서가 기댄다).
//! 그 밖의 자산 파일과 상수는 묶음 F가 이 모듈에 덧붙인다.

/// `.fullops/PLANS.md`의 내장 템플릿. `parse_plan`·`read_plan`의 `template` 인자다.
pub const PLANS_MD: &str = include_str!("../assets/repo/PLANS.md");

/// 인박스 본문의 내장 템플릿. `task new`가 쓰고 `done`의 R-04가 템플릿 안내 문장을 가리는 데 쓴다.
pub const HANDOVER_TEMPLATE: &str = include_str!("../assets/repo/templates/handover.md");
/// `task new --ui`·`--deploy`가 `## 갱신할 산출물` 앞에 붙이는 절.
pub const HANDOVER_UI: &str = include_str!("../assets/handover/ui.md");
pub const HANDOVER_DEPLOY: &str = include_str!("../assets/handover/deploy.md");
/// 2.16.0까지의 양식이 `## 완료 보고`에 두던 안내 줄 전부. 옛 양식의 인박스를 끝낼 때 `done`이 이 줄을 worker의 글로 세지 않는다.
pub const LEGACY_REPORT_LINES: &str = include_str!("../assets/handover/legacy-report.txt");
/// RSI 회차 기록 양식. `rsi record`가 채운다. 레포에 사본을 깔지 않는다(실행본의 글만 쓴다).
pub const RSI_CYCLE_TEMPLATE: &str = include_str!("../assets/repo/templates/rsi-cycle.md");

/// RSI 기준표의 양식(채점 규칙 포함). `rsi observe rubric`이 기준표가 없는 레포에서 낸다. 레포에 깔지 않는다.
pub const RSI_RUBRIC_TEMPLATE: &str = include_str!("../assets/repo/templates/rsi-rubric.toml");

/// `.fullops/config/lint.json`의 내장 템플릿. `lint_excludes`의 `template_lint_json` 인자다.
pub const LINT_JSON: &str = include_str!("../assets/repo/config/lint.json");

/// 산출물 인덱스 `docs/deliverables/README.md`의 내장 템플릿. 인덱스 표의 기준이다.
pub const DELIVERABLES_README: &str = include_str!("../assets/repo/docs/deliverables/README.md");

/// 의존 목록의 내장 사본(설계 10.7절). `plugin/deps.toml`을 빌드할 때 읽은 글이고 `load_deps`의 `builtin` 인자다.
pub const DEPS_TOML: &str = include_str!("../../../plugin/deps.toml");

/// `guide/rules/delegation.md`의 내장 템플릿(병렬 방침의 정본. 설계 8.15절).
pub const DELEGATION_MD: &str = include_str!("../assets/repo/guide/rules/delegation.md");

/// 1.24.0 템플릿의 `rules/delegation.md`(LF로 맞춘 글)의 sha256. `migrate`가 사람이 고친 흔적이 있는지 가린다.
pub const DELEGATION_1_24_SHA256: &str =
    "b34ad71bceb0c81a90e53a2e900bc323095e5abf599dc4fe4059ee46367d2d4b";

/// 새 템플릿과 글이 다른 1.24.0 템플릿 문서 `(옛 자리 `.fullops-squad/` 기준 상대 경로, LF로 맞춘 글의 sha256)`. `migrate`가 기본 글 그대로인 파일을 새 템플릿으로 바꾼다.
/// 새 템플릿은 `template_for`가 찾는다.
pub const STOCK_1_24: &[(&str, &str)] = &[
    (
        "FULLOPS.md",
        "137e7ee33581ffef944fc11c3804ab858f89e89f49b0f2c20709387e6a74a304",
    ),
    (
        "docs/agents/document-writing.md",
        "253ae1ba3f18973f1a8d51d84ad8dd5e262b138a0fe939f0fd9088a20cb40c73",
    ),
    (
        "docs/deliverables/README.md",
        "98ff905f13c17220c150b8602ee7d8722d3123630fddd557adb5f9d4338c7224",
    ),
    (
        "docs/planning/intents/_TEMPLATE.md",
        "f40cf313a6cdef6f61a1b8c7068ae7a74b47e5a49ef30564880cc0040756af09",
    ),
    (
        "handovers/_TEMPLATE.md",
        "3bf33becfe55e9449df909ebbeeab5a8931797362d4df9617dec8c6a8ab5428e",
    ),
    (
        "lint/README.md",
        "70bce7373f735831d1444b952e8165879d502c317fe34bb4f2b1484dc122dc04",
    ),
    (
        "review/_REPORT.md",
        "47145317fa03c8132db75b730467edd5d092a70f55e546f6b48c0c0302d6e8d3",
    ),
    (
        "rules/common/README.md",
        "1a6cef530153e0f811ca3ca1a116e3d545b181a03b279f8d9dd3dddbf3aea40b",
    ),
    (
        "rules/common/testing.md",
        "939ebea35c4bda2cb44536875dbb4c6527502fd31662902119334065f057ef7c",
    ),
    ("rules/delegation.md", DELEGATION_1_24_SHA256),
];

/// 1.24.0 setup이 문서 머리에 찍은 front matter와 그 뒤의 글 `(front matter, 본문)`. LF로 맞춘 글을 받는다.
pub fn split_front_matter(text: &str) -> (&str, &str) {
    let end = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n"))
        .map_or(0, |at| at + "---\n".len() + "\n---\n".len());
    text.split_at(end)
}

/// 레포의 템플릿 문서가 1.24.0의 기본 글 그대로인가. setup이 찍는 front matter와 운영 모드 블록은 견주지 않는다.
pub fn is_stock_1_24(rel: &str, text: &str) -> bool {
    let Some((_, stock)) = STOCK_1_24.iter().find(|(path, _)| *path == rel) else {
        return false;
    };
    let text = text.replace("\r\n", "\n");
    let body = split_front_matter(&text).1.trim_start_matches('\n');
    // 운영 모드 블록은 setup이 본문 앞에 넣는다(testing.md는 템플릿에 이미 들어 있다)
    let without_mode = body
        .strip_prefix("<!-- fullops-mode:start -->")
        .and_then(|rest| rest.split_once("<!-- fullops-mode:end -->"))
        .map(|(_, rest)| rest.trim_start_matches('\n'));
    [Some(body), without_mode]
        .into_iter()
        .flatten()
        .any(|body| fullops_core::model::sha256_hex(body.as_bytes()) == *stock)
}

/// 옛 자리(`.fullops-squad/` 기준) 템플릿 문서의 새 내장 템플릿. `migrate --from-python`이 옛 자리에서 글을 바꿀 때 쓴다.
pub fn template_for(old_rel: &str) -> Option<&'static str> {
    let new = fullops_core::layout::moved(old_rel, &|_| false)?;
    REPO_FILES
        .iter()
        .find(|(rel, _)| *rel == new)
        .map(|(_, text)| *text)
}

/// 2.2.0에서 뗀 `orca-agents.md` 템플릿(1.24.0, 2.0.0~2.1.x). 모델 후보는 `fullops.toml`의 `[models]`로 갔다.
/// `migrate`가 후보 절을 뺀 나머지가 이 글 그대로인지 보고 그 파일을 지운다.
pub const ORCA_AGENTS_OLD: [&str; 2] = [
    include_str!("../assets/legacy/orca-agents-1.24.md"),
    include_str!("../assets/legacy/orca-agents-2.0.md"),
];

/// 2.0.x까지의 템플릿 파일 자리(`.fullops-squad/` 기준). `migrate --from-python`이 옛 자리에 없는 것을 더한다.
pub const LEGACY_FILES: &[&str] = &[
    "FULLOPS.md",
    "project.md",
    "PLANS.md",
    ".gitignore",
    ".env.example",
    "handovers/_TEMPLATE.md",
    "lint/lint.json",
    "lint/README.md",
    "review/rule.json",
    "review/_REPORT.md",
    "rules/delegation.md",
    "rules/common/README.md",
    "rules/common/coding-style.md",
    "rules/common/security.md",
    "rules/common/testing.md",
    "rules/common/ECC-LICENSE.txt",
    "docs/deliverables/README.md",
    "docs/agents/document-writing.md",
    "docs/planning/intents/_TEMPLATE.md",
];

/// `init`이 `.fullops/` 아래에 없을 때만 만드는 파일 `(상대 경로, 내용)`. 트리는 설계 6.1절이다.
pub const REPO_FILES: &[(&str, &str)] = &[
    ("PLANS.md", PLANS_MD),
    (".gitignore", include_str!("../assets/repo/.gitignore")),
    (".env.example", include_str!("../assets/repo/.env.example")),
    ("config/lint.json", LINT_JSON),
    (
        "config/review.json",
        include_str!("../assets/repo/config/review.json"),
    ),
    (
        "guide/FULLOPS.md",
        include_str!("../assets/repo/guide/FULLOPS.md"),
    ),
    (
        "guide/project.md",
        include_str!("../assets/repo/guide/project.md"),
    ),
    (
        "guide/lint.md",
        include_str!("../assets/repo/guide/lint.md"),
    ),
    ("guide/rules/delegation.md", DELEGATION_MD),
    (
        "guide/rules/common/README.md",
        include_str!("../assets/repo/guide/rules/common/README.md"),
    ),
    (
        "guide/rules/common/coding-style.md",
        include_str!("../assets/repo/guide/rules/common/coding-style.md"),
    ),
    (
        "guide/rules/common/security.md",
        include_str!("../assets/repo/guide/rules/common/security.md"),
    ),
    (
        "guide/rules/common/testing.md",
        include_str!("../assets/repo/guide/rules/common/testing.md"),
    ),
    (
        "guide/rules/common/ECC-LICENSE.txt",
        include_str!("../assets/repo/guide/rules/common/ECC-LICENSE.txt"),
    ),
    (
        "guide/agents/document-writing.md",
        include_str!("../assets/repo/guide/agents/document-writing.md"),
    ),
    ("templates/handover.md", HANDOVER_TEMPLATE),
    (
        "templates/review-report.md",
        include_str!("../assets/repo/templates/review-report.md"),
    ),
    (
        "templates/intent.md",
        include_str!("../assets/repo/templates/intent.md"),
    ),
    ("docs/deliverables/README.md", DELIVERABLES_README),
];

/// 2.0.0 이후 릴리스에 실린 `REPO_FILES` 템플릿의 판 `(경로, LF로 맞춘 글의 sha256, 그 글이 마지막으로 실린 릴리스)`.
/// 마지막 릴리스가 빈 행이 지금 템플릿이다. `upgrade`가 레포 파일이 이전 판 그대로인지, `applied_version` 뒤에 템플릿이 바뀌었는지 가린다(#68).
/// 템플릿을 고치면 지금 행의 빈 칸에 현재 판 번호를 적고 새 글의 해시를 빈 칸으로 더한다(`template_versions_are_recorded`가 잡는다).
#[rustfmt::skip]
pub const TEMPLATE_SHA256: &[(&str, &str, &str)] = &[
    ("PLANS.md", "e42c6123254ff9f60fcc513ac9d9419fef4060b0bc2d641371c4d6e7f5d0c599", "2.0.4"),
    ("PLANS.md", "318d02ccb4b85e4eeca215a2e9f31f09c3724744d7f536dbc774c25490eb376a", ""),
    (".gitignore", "3df112b048cbfcd8631fb711881f292b3b528a237e49bfb46aabf044b521c611", "2.0.4"),
    (".gitignore", "c1f2793f36658052b50a4ebf42f86382cd6e63e15fa974067b0aa992674a6af1", ""),
    (".env.example", "4782c97dd32f7cc4d336f92c7ef223d509a4859c9521cc93e7a31418d171f659", "2.9.32"),
    (".env.example", "63c3f30137662ada03dc789c47a7f38aa375ffc73d2f778521261c46d7fee132", ""),
    ("config/lint.json", "d18a21bd28e6b3fe2100aaac6d49092b627002cdf1602217e57ea2ca4dfcc67e", "2.9.25"),
    ("config/lint.json", "71cb9dcf28f28caaf9994438a2c84a138900d7053fa05f485683ff2668f0df0b", ""),
    ("config/review.json", "70f0df96517bc993e393e51d838e983a486695e633be92b57f86deacd267a940", ""),
    ("guide/FULLOPS.md", "b3b92dfd4e71a98418a5e850c060ae3518fb16649ae0d28d4fbde4ddbe62986f", "2.1.1"),
    ("guide/FULLOPS.md", "8efa239bbdc6214de3e85e0df4c3dfc4ec856298703408e4d3d45d9f68086c5e", "2.2.4"),
    ("guide/FULLOPS.md", "6846a4d759f9d5dfe0cd42a25ff4586fb19566e215fa59bd74201d0a8387396f", "2.9.23"),
    ("guide/FULLOPS.md", "4d46eca4a0072135f1f2743ca887e0b1662661b99aea2f66ce700c94572aea84", "2.13.0"),
    ("guide/FULLOPS.md", "c249bf3f985bb490db2e2101db9d167e70262551b2c287c5b5826e39ed0e4b2c", "2.14.1"),
    ("guide/FULLOPS.md", "dec6cf9c6f8145deca33ff0af88ddb848b9a19cf29f78c925a6e19d9524cddf3", ""),
    ("guide/project.md", "5a122abc5927e1a9367d953fd1b837b696c66fabf75e1a09a2195932b6e9d275", "2.2.4"),
    ("guide/project.md", "f519222b201582e06afcf2e2d12c86407d3f935d49cc853b85d6995f7bf3079b", "2.9.23"),
    ("guide/project.md", "cc0bdae97dc7acd75324791bd6b7859ec859ddb32dca26aa303052c1683912b8", "2.14.1"),
    ("guide/project.md", "7db711bb48bf6fe4c21948e215c8029a65b8a8f185411bb40e9740b900f9d5b6", "2.16.0"),
    ("guide/project.md", "3ee3e8999ee13a38fdf84a87bd6f9879fef39ac10e85a704ba5e1fca58927522", ""),
    ("guide/lint.md", "41c2d64f0fcbc9bff869f1be8b237696caf03bcc3b6e63a9d68bddbdd5ad20d5", "2.2.3"),
    ("guide/lint.md", "837f8b589ee1e5ad0e1d0eb277aaae3c59d20305115ba821938695bed1b4b634", "2.3.3"),
    ("guide/lint.md", "0e8fc8b0d581d03e9618751be8796a0564481e46b6e5b08cbb49f41eb846e67a", "2.9.21"),
    ("guide/lint.md", "8192c7445374769dc79005f75a3943c9b6c752e1deef599c1a096446190b3703", "2.10.3"),
    ("guide/lint.md", "46db85ac86c9693868bbb60a47a16bc702eba77046b599ff0e417073abdc7af3", "2.14.1"),
    ("guide/lint.md", "d565de8e983bb636b18d9d8f112a884e58442be5b172dc17ab28fbecf8e90be2", "2.15.0"),
    ("guide/lint.md", "be6e9313796c3ff39c71a847e01c6a40fb52ccc66b30269bfe52fad0c5d5b07e", "2.16.0"),
    ("guide/lint.md", "1f7fcf80e46899e8cac4833b6086231170f424db1adfb60f89c5ac6650b2da20", "2.18.0"),
    ("guide/lint.md", "0284f697582875534f9fadd326135497ec5ff5102d509b944fe3a19462610cb8", "2.19.0"),
    ("guide/lint.md", "8c7423322e4f7beb1ae4e4e7c0f1bbad3cb1cbbdadbaa7a9ab6449f46e0a66ab", ""),
    ("guide/rules/delegation.md", "72ec4e3b43d12641d847546645b317687539eb245f279169ccbfc633af125ba0", "2.2.4"),
    ("guide/rules/delegation.md", "ed492bde324786adfc6a5cf6ce758939e9ef10a706563896e482ce346c529674", "2.3.0"),
    ("guide/rules/delegation.md", "dd17471ca797547ec5c3c631b1e747837c5aa7c2c42570e7bdbcb25c9758515c", "2.14.1"),
    ("guide/rules/delegation.md", "1be63b71e33e2dccbb947037939050add1aef4170e47d6529817e91358211cd5", ""),
    ("guide/rules/common/README.md", "9faa7f4a376f6009830e27ba6f122ddeb96d351ea71ca40798f5d408a41aed12", "2.14.1"),
    ("guide/rules/common/README.md", "88b3fe1eea20b35ed41367f26e39060b60df3a9f96f59e0f18c404a02dbd152a", ""),
    ("guide/rules/common/coding-style.md", "4bfae58fa596aaa93eb32a4a36c4b8f50c0da99fe6b9596477fad978ecf1a035", ""),
    ("guide/rules/common/security.md", "d50e6f431b037879e67f303da3a8bd0c1b6e2750c6d7721e2894d66643cd6674", ""),
    ("guide/rules/common/testing.md", "4bcef2204b99a63b52427cdb1c84e79d7c46096fd5c7c259bb058cb2a3f689d2", "2.9.25"),
    ("guide/rules/common/testing.md", "9890b0aab2131b87957bf0f9ea25a34a8827dad9184ae0a80d7e39f0a27caa40", "2.14.1"),
    ("guide/rules/common/testing.md", "1349d012175b00f2d0789b8eaad8fa5c49a5252c4fa29a22ff16f7a3f523d851", "2.16.0"),
    ("guide/rules/common/testing.md", "21ebf4de015568442a3d584b368ae685e2713f4ca1df55627e53d2d574002f69", ""),
    ("guide/rules/common/ECC-LICENSE.txt", "326146379f01bb137c0a5d3c54770c1aa31076705c8b88a7f6b26a460f6221b2", "2.14.1"),
    ("guide/rules/common/ECC-LICENSE.txt", "bf74f23fea6a0ce8da7be58eef007ce0a1d6624464fe3d14f76ce2c5da090053", ""),
    ("guide/agents/document-writing.md", "c567b0811576f1ef42a6b61c22c52c272387c5a1e3f0bc9d7265f32e9cc02b60", "2.10.3"),
    ("guide/agents/document-writing.md", "98b1014911bffa2c436a765239e9542b5265aa58b60d56d69b80a2e3e4e3a62b", ""),
    ("guide/agents/domain.md", "2b177e6574a555b36b8227f04a0a6fe9966ad3a4f05c8652543bd9bcc5123786", "2.9.23"),
    ("guide/agents/issue-tracker.md", "250087dd31186f586f9f1dfb86652a4321bc229a5d5a17c2627037f35bd07833", "2.9.23"),
    ("guide/agents/triage-labels.md", "4d655e3509e9f32a9643f0031a3b27a0a7be35de00bca5bc31a9e7a9e9c5a772", "2.9.23"),
    ("templates/handover.md", "02b8f7bd71b791c7c9658b4629e518c0079798192eedc67a9d8d1c06be7aa06d", "2.2.4"),
    ("templates/handover.md", "ee783851afdb65cb0a081298bbf92f30313f68dd9071d71190d0ec5998009d54", "2.3.3"),
    ("templates/handover.md", "20859b96a68e1250e4fa2d818a99f5a188c85ad1af516ce825465f6ecb6d57c0", "2.7.0"),
    ("templates/handover.md", "c88c4e019869789ec09d9f300339e7889c10fd6c8b6fa13b11c8f63052322a94", "2.9.1"),
    ("templates/handover.md", "041816b57c31100aa1a9624073b6f89a0edd2eccb59d6ea6da2d75a938629615", "2.9.4"),
    ("templates/handover.md", "972c7c21fa8d5cda62c72aa59db3385f8b3341bc7a45ae6e5a69365fae639e9b", "2.9.12"),
    ("templates/handover.md", "80037db9001ae87ba41924fc2d61e5fc0dafbd3eceef3d8b59cc44ce6f912c4f", "2.9.25"),
    ("templates/handover.md", "61881241600c337cde7da2376dcd2ee37ce3b5bdd8c26ca2a1e27c783e518c3f", "2.9.26"),
    ("templates/handover.md", "92da2c6d3ac7ffd38aaa8d9fac329064fb75b229fd97918e406e13ddb6196471", "2.9.32"),
    ("templates/handover.md", "43984f7769d80b93cfce96666d0c02e343370f667b2bd384d525e4f9618d9c84", "2.10.3"),
    ("templates/handover.md", "1859c49459f1ad1d67be0afadb0bee4ea84eec334ba0d30796c1c73179febd4b", "2.11.2"),
    ("templates/handover.md", "89308d842e21673a4e35e917075235ad4ef120e2487ddd642cc62e0f07d5d9a7", "2.13.0"),
    ("templates/handover.md", "8032b56b01983d2ffdcc2154002c6d66415bcae67d44c61aaadff737948502b8", "2.14.1"),
    ("templates/handover.md", "a9d5349432bdbbd75b9b5d56e0256f0d55ab16152fab40c1cb14e5bb75b6a5da", "2.15.1"),
    ("templates/handover.md", "7500eb0507b2bdd71e243f3fdd930b56dee4fdcc91b9c228751adf02c6f7ecbc", "2.16.0"),
    ("templates/handover.md", "3eb06d700016f72b4ac66feea1c9c6721748fdcc3b7e17bd6905d5c80444a176", ""),
    ("templates/review-report.md", "0db6d863e938dd35fcb1dec0fc192a516abc1f21e628d5594e1299dc663f1764", ""),
    ("templates/intent.md", "6fcf4460b27e04391c097bd50f8fa64f1a57dff2f0c895e6d5445025939dc688", ""),
    ("docs/deliverables/README.md", "ef5ac8c0a70a51793cbbdb37849104066d8ee8af6aca528d2bfc0c3146a7b318", "2.0.4"),
    ("docs/deliverables/README.md", "219497c72d19423590fe20931e72350115c150dc8c58090a917f46ed1c565638", "2.9.27"),
    ("docs/deliverables/README.md", "b3c3ce975906e899cb8b266607d36996502e10a68fa105445a82b761e52cf4b1", "2.16.0"),
    ("docs/deliverables/README.md", "af613750415feef0c669f4a4d08802632002a8d99c14dc835d020f8ec477449d", ""),
];

/// 빈 채로 두는 폴더. `init`이 `.gitkeep`을 둔다.
pub const REPO_DIRS: &[&str] = &[
    "inbox",
    "tasks",
    "guide/roles",
    "docs/design-docs/adr",
    "docs/design-docs/mockups",
    "docs/evaluations/scenarios",
    "docs/exec-plans/phases",
    "docs/generated",
    "docs/operations",
    "docs/planning/intents",
    "docs/planning/product-specs",
];

/// `.fullops/.gitignore`의 템플릿 줄(주석 빼고). `migrate --layout`이 옮긴 `.gitignore`에 없는 줄을 더한다.
pub fn ignore_lines() -> impl Iterator<Item = &'static str> {
    include_str!("../assets/repo/.gitignore")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// `.fullops-squad/.gitignore`에 있어야 하는 줄(옛 자리. `migrate --from-python`이 쓴다). `init`의 템플릿에 있고 `migrate`가 없으면 더한다.
/// 2.1.0부터 비었다(탐색 결과가 Git 공용 디렉터리로 가서 `docs/evaluations/jev/history/` 줄이 필요 없다).
pub const GITIGNORE_LINES: &[&str] = &[];

/// 엔트리 문서(`AGENTS.md`·`CLAUDE.md`·`GEMINI.md`)의 관리 블록. 셋 다 같은 글이다(설계 10.6절).
pub const MANAGED_BLOCK: &str = include_str!("../assets/managed-block.md");
pub const BLOCK_START: &str = "<!-- fullops:start -->";
pub const BLOCK_END: &str = "<!-- fullops:end -->";
pub const ENTRY_DOCS: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];

/// 내장 릴리스 노트 `(버전, 글)`. 오래된 것부터다. `upgrade`가 `applied_version` 이후의 것을 낸다.
pub const RELEASES: &[(&str, &str)] = &[
    ("2.0.0", include_str!("../assets/releases/2.0.0.md")),
    ("2.0.1", include_str!("../assets/releases/2.0.1.md")),
    ("2.0.2", include_str!("../assets/releases/2.0.2.md")),
    ("2.0.3", include_str!("../assets/releases/2.0.3.md")),
    ("2.0.4", include_str!("../assets/releases/2.0.4.md")),
    ("2.1.0", include_str!("../assets/releases/2.1.0.md")),
    ("2.1.1", include_str!("../assets/releases/2.1.1.md")),
    ("2.2.0", include_str!("../assets/releases/2.2.0.md")),
    ("2.2.1", include_str!("../assets/releases/2.2.1.md")),
    ("2.2.2", include_str!("../assets/releases/2.2.2.md")),
    ("2.2.3", include_str!("../assets/releases/2.2.3.md")),
    ("2.2.4", include_str!("../assets/releases/2.2.4.md")),
    ("2.3.0", include_str!("../assets/releases/2.3.0.md")),
    ("2.3.1", include_str!("../assets/releases/2.3.1.md")),
    ("2.3.2", include_str!("../assets/releases/2.3.2.md")),
    ("2.3.3", include_str!("../assets/releases/2.3.3.md")),
    ("2.4.0", include_str!("../assets/releases/2.4.0.md")),
    ("2.4.1", include_str!("../assets/releases/2.4.1.md")),
    ("2.4.2", include_str!("../assets/releases/2.4.2.md")),
    ("2.5.0", include_str!("../assets/releases/2.5.0.md")),
    ("2.6.0", include_str!("../assets/releases/2.6.0.md")),
    ("2.7.0", include_str!("../assets/releases/2.7.0.md")),
    ("2.7.1", include_str!("../assets/releases/2.7.1.md")),
    ("2.7.2", include_str!("../assets/releases/2.7.2.md")),
    ("2.7.3", include_str!("../assets/releases/2.7.3.md")),
    ("2.8.0", include_str!("../assets/releases/2.8.0.md")),
    ("2.9.0", include_str!("../assets/releases/2.9.0.md")),
    ("2.9.1", include_str!("../assets/releases/2.9.1.md")),
    ("2.9.2", include_str!("../assets/releases/2.9.2.md")),
    ("2.9.3", include_str!("../assets/releases/2.9.3.md")),
    ("2.9.4", include_str!("../assets/releases/2.9.4.md")),
    ("2.9.5", include_str!("../assets/releases/2.9.5.md")),
    ("2.9.6", include_str!("../assets/releases/2.9.6.md")),
    ("2.9.7", include_str!("../assets/releases/2.9.7.md")),
    ("2.9.8", include_str!("../assets/releases/2.9.8.md")),
    ("2.9.9", include_str!("../assets/releases/2.9.9.md")),
    ("2.9.10", include_str!("../assets/releases/2.9.10.md")),
    ("2.9.11", include_str!("../assets/releases/2.9.11.md")),
    ("2.9.12", include_str!("../assets/releases/2.9.12.md")),
    ("2.9.13", include_str!("../assets/releases/2.9.13.md")),
    ("2.9.14", include_str!("../assets/releases/2.9.14.md")),
    ("2.9.15", include_str!("../assets/releases/2.9.15.md")),
    ("2.9.16", include_str!("../assets/releases/2.9.16.md")),
    ("2.9.17", include_str!("../assets/releases/2.9.17.md")),
    ("2.9.18", include_str!("../assets/releases/2.9.18.md")),
    ("2.9.19", include_str!("../assets/releases/2.9.19.md")),
    ("2.9.20", include_str!("../assets/releases/2.9.20.md")),
    ("2.9.21", include_str!("../assets/releases/2.9.21.md")),
    ("2.9.22", include_str!("../assets/releases/2.9.22.md")),
    ("2.9.23", include_str!("../assets/releases/2.9.23.md")),
    ("2.9.24", include_str!("../assets/releases/2.9.24.md")),
    ("2.9.25", include_str!("../assets/releases/2.9.25.md")),
    ("2.9.26", include_str!("../assets/releases/2.9.26.md")),
    ("2.9.27", include_str!("../assets/releases/2.9.27.md")),
    ("2.9.28", include_str!("../assets/releases/2.9.28.md")),
    ("2.9.29", include_str!("../assets/releases/2.9.29.md")),
    ("2.9.30", include_str!("../assets/releases/2.9.30.md")),
    ("2.9.31", include_str!("../assets/releases/2.9.31.md")),
    ("2.9.32", include_str!("../assets/releases/2.9.32.md")),
    ("2.10.0", include_str!("../assets/releases/2.10.0.md")),
    ("2.10.1", include_str!("../assets/releases/2.10.1.md")),
    ("2.10.2", include_str!("../assets/releases/2.10.2.md")),
    ("2.10.3", include_str!("../assets/releases/2.10.3.md")),
    ("2.11.0", include_str!("../assets/releases/2.11.0.md")),
    ("2.11.1", include_str!("../assets/releases/2.11.1.md")),
    ("2.11.2", include_str!("../assets/releases/2.11.2.md")),
    ("2.12.0", include_str!("../assets/releases/2.12.0.md")),
    ("2.13.0", include_str!("../assets/releases/2.13.0.md")),
    ("2.14.0", include_str!("../assets/releases/2.14.0.md")),
    ("2.14.1", include_str!("../assets/releases/2.14.1.md")),
    ("2.15.0", include_str!("../assets/releases/2.15.0.md")),
    ("2.15.1", include_str!("../assets/releases/2.15.1.md")),
    ("2.16.0", include_str!("../assets/releases/2.16.0.md")),
    ("2.17.0", include_str!("../assets/releases/2.17.0.md")),
    ("2.17.1", include_str!("../assets/releases/2.17.1.md")),
    ("2.17.2", include_str!("../assets/releases/2.17.2.md")),
    ("2.17.3", include_str!("../assets/releases/2.17.3.md")),
    ("2.18.0", include_str!("../assets/releases/2.18.0.md")),
    ("2.19.0", include_str!("../assets/releases/2.19.0.md")),
    ("2.19.1", include_str!("../assets/releases/2.19.1.md")),
    ("2.19.2", include_str!("../assets/releases/2.19.2.md")),
    ("2.20.0", include_str!("../assets/releases/2.20.0.md")),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_versions_are_recorded() {
        for (rel, text) in REPO_FILES {
            let sha = fullops_core::model::sha256_hex(text.replace("\r\n", "\n").as_bytes());
            assert!(
                TEMPLATE_SHA256.contains(&(rel, sha.as_str(), "")),
                "{rel} 템플릿이 바뀌었다: TEMPLATE_SHA256의 지금 행에 판 번호를 적고 (\"{rel}\", \"{sha}\", \"\")를 더한다"
            );
        }
        assert_eq!(
            TEMPLATE_SHA256
                .iter()
                .filter(|(_, _, last)| last.is_empty())
                .count(),
            REPO_FILES.len()
        );
    }

    #[test]
    fn fresh_init_has_no_memo_warnings() {
        // init이 까는 파일·폴더만 있는 레포에서 `guide/`·`templates/`의 경로가 모두 살아 있다(doctor의 메모 항목)
        let mut present: Vec<String> = REPO_FILES
            .iter()
            .map(|(p, _)| fullops_core::layout::at(p))
            .chain(REPO_DIRS.iter().map(fullops_core::layout::at))
            .chain(ENTRY_DOCS.iter().map(|d| d.to_string()))
            .collect();
        present.push(fullops_core::layout::config_toml().into());
        let exists = |p: &str| {
            present
                .iter()
                .any(|f| f == p || f.starts_with(&format!("{p}/")))
        };
        let issues: Vec<_> = REPO_FILES
            .iter()
            .filter(|(p, _)| {
                p.ends_with(".md") && (p.starts_with("guide/") || p.starts_with("templates/"))
            })
            .flat_map(|(p, text)| {
                fullops_core::memo::broken_refs(
                    &fullops_core::layout::at(p),
                    text,
                    &exists,
                    &|_| true,
                )
            })
            .collect();
        assert!(issues.is_empty(), "{issues:#?}");
    }

    #[test]
    fn stock_1_24_ignores_what_setup_stamps() {
        // 1.24.0의 docs/agents/document-writing.md 그대로
        let stock = "# 문서 작성 규칙\n\nFullOps가 작성하는 Markdown 문서에 적용한다. 기획·설계·실행 계획·핸드오버·컨텍스트·QA·리뷰·조립 문서를 포함한다.\n기존 문서는 다음 수정 때 적용한다. 빈 인박스와 원본 외부 문서·도구 로그는 그대로 보존한다. 플러그인 스킬의 front matter는 호스트의 스킬 스키마를 따른다.\n\n## Front matter\n\n문서 맨 위에 `title`, `status`, `updated`, `owner`, `summary`를 등록한다. 과제 문서는 `tasks`에 과제 키를 연결한다.\n`status`는 문서 승인 상태(`draft`, `review`, `approved`)다. 작업 진행 상태는 본문에 쓴다. `approved`에는 승인 근거가 필요하다.\n`updated`는 마지막 수정 날짜다. `owner`는 담당 역할이다. `summary`는 목적과 핵심 내용을 설명하는 한 줄이다. 검색은 `title`과 `summary`를 사용하므로 파일명 반복으로 채우지 않는다.\n\n`python3 <deliverables.py> --repo <레포 루트> --stamp --path <.fullops-squad 기준 경로> --owner <역할> --summary <한 줄 요약> --task <과제 키>`로 쓴다.\nD01–D13 원천 문서는 같은 명령에 `--id DNN`을 추가한다. 이때 `id`와 인덱스 상태도 관리한다. 기존 front matter와 본문은 보존된다.\n`work.py new`는 핸드오버의 front matter를 생성한다. 본문 첫 줄은 `# <과제 키> — <목표>`로 유지한다.\n코드 위치는 `jev_find.py find --scope code`로 찾는다. 문서는 `--scope documents`로 별도 탐색한다. 두 지도를 분리해 문서 후보가 코드 후보를 밀어내는 것을 방지한다. 커밋된 HEAD만 검색한다. 메타데이터가 없는 기존 문서는 본문 제목을 사용한다.\n\n## 한국어 STE 작성 원칙\n\n[ASD-STE100](https://www.asd-ste100.org/about_STE.html)의 명확한 기술 문장 원칙을 한국어에 적용한다. 영어 사전과 문법을 검증한 ASD-STE100 준수 문서로 표시하지 않는다.\n\n- 한 문장에 한 가지 사실이나 동작을 쓴다. 긴 문장은 나눈다.\n- 주체와 대상을 명시한다. 동작은 능동형으로 쓴다. 절차는 실행 순서대로 번호를 붙인다.\n- 한 단계에는 한 동작을 쓴다. 조건을 동작 앞에 쓴다. 동작 뒤에 확인 가능한 결과를 쓴다.\n- 같은 개념에는 같은 용어를 쓴다. 프로젝트 정본의 용어를 사용하고 새 약어는 처음에 설명한다.\n- 수치·단위·경로·버전·완료 조건을 명시한다. 추측은 미확정으로 표시하고 필요한 근거를 적는다.\n- 경고는 관련 동작 앞에 쓴다. 위험과 피하는 방법을 명시한다.\n- 코드·식별자·명령·인용문은 원문을 유지한다. 한국어 문장에 영어 단어 수 제한을 기계적으로 적용하지 않는다.\n\n작성자와 검토자는 front matter, 용어 일관성, 문장별 단일 의미, 절차 순서, 확인 가능한 결과를 확인한다. 자동 메타데이터 검사는 문장의 의미나 STE 준수를 보증하지 않는다.\n";
        let rel = "docs/agents/document-writing.md";
        assert!(is_stock_1_24(rel, stock));
        // setup이 찍는 front matter와 운영 모드 블록, Windows 체크아웃의 CRLF는 견주지 않는다
        let stamped = format!("---\ntitle: 문서 작성 규칙\nupdated: 2026-11-01\n---\n\n{stock}");
        assert_eq!(
            split_front_matter(&stamped).0,
            "---\ntitle: 문서 작성 규칙\nupdated: 2026-11-01\n---\n"
        );
        assert!(is_stock_1_24(rel, &stamped));
        assert!(is_stock_1_24(rel, &stamped.replace('\n', "\r\n")));
        let moded = format!(
            "---\ntitle: t\n---\n<!-- fullops-mode:start -->\n## 운영 책임\n<!-- fullops-mode:end -->\n\n{stock}"
        );
        assert!(is_stock_1_24(rel, &moded));
        // 사람이 고친 글과 표에 없는 경로는 기본 글이 아니다
        assert!(!is_stock_1_24(rel, &format!("{stock}- 사람이 더한 줄\n")));
        assert!(!is_stock_1_24("project.md", stock));
        // 옛 자리의 템플릿 파일은 새 템플릿 전부와 하나씩 맞는다
        assert_eq!(LEGACY_FILES.len(), REPO_FILES.len());
        for rel in LEGACY_FILES {
            assert!(template_for(rel).is_some(), "{rel}");
        }
        // 표의 경로에는 모두 새 템플릿이 있고 새 템플릿은 1.24.0의 글이 아니다
        for (rel, _) in STOCK_1_24 {
            assert!(
                template_for(rel).is_some_and(|text| !is_stock_1_24(rel, text)),
                "{rel}"
            );
        }
    }

    #[test]
    fn templates_keep_the_parts_parsers_depend_on() {
        // PLANS.md: 과제 표의 머리와 위임 범위 절. 템플릿 자신은 행도 위임 문장도 없는 것으로 읽힌다
        let header = "| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |\n|---|---|---|---|---|\n";
        assert!(PLANS_MD.contains(header));
        let plan = fullops_core::parse_plan(PLANS_MD, PLANS_MD);
        assert!(plan.rows.is_empty() && plan.delegation.is_empty() && plan.parse_errors.is_empty());
        let row = format!("{header}| PAY-12 | 결제 재시도 | DEV | 대기 | 사용자 지시 |\n");
        let filled =
            format!("{PLANS_MD}- 2026-11-14 \"결제 묶음은 끝까지\"\n").replace(header, &row);
        let plan = fullops_core::parse_plan(&filled, PLANS_MD);
        assert_eq!((plan.rows.len(), plan.delegation.len()), (1, 1));
        assert_eq!(plan.rows[0].role.as_ref().map(|r| r.as_str()), Some("dev"));

        // 인박스 템플릿: 설계 6.1.3절이 든 절 제목과 완료 보고 절
        for heading in [
            "## 현재 상황과 확인 근거",
            "## 적용 기준과 예외",
            "## 먼저 읽을 문서",
            "## 해야 할 일과 파일 소유권",
            "## 완료 기준과 검증",
            "## 갱신할 산출물",
            "## 제약·협업·후속",
            "## 완료 보고",
        ] {
            assert!(
                HANDOVER_TEMPLATE.lines().any(|line| line == heading),
                "{heading}"
            );
        }
        assert!(HANDOVER_TEMPLATE.contains("`fullops done`"));
        // 1.24.0의 스크립트 표기와 CR이 없다
        for template in [PLANS_MD, HANDOVER_TEMPLATE, LINT_JSON, DELIVERABLES_README] {
            assert!(!template.contains(".py ") && !template.contains("python3"));
            assert!(!template.contains('\r'));
        }

        // lint.json: 1.24.0 형식 그대로. exclude가 있다
        let lint: serde_json::Value = serde_json::from_str(LINT_JSON).expect("lint.json");
        assert!(
            lint["exclude"].as_array().is_some_and(|e| !e.is_empty()) && lint["rules"].is_array()
        );

        // 그 밖의 템플릿에도 1.24.0의 스크립트 표기와 CR이 없고 .gitignore에 필요한 줄이 있다
        for (path, text) in REPO_FILES.iter().chain(&[("관리 블록", MANAGED_BLOCK)]) {
            assert!(!text.contains(char::from(13)), "{path}: CR");
            for banned in ["python3", "fullops.json", "subagent_level", "jev_"] {
                assert!(!text.contains(banned), "{path}: {banned}");
            }
        }
        let ignore = REPO_FILES
            .iter()
            .find(|(p, _)| *p == ".gitignore")
            .unwrap()
            .1;
        assert!(
            GITIGNORE_LINES
                .iter()
                .all(|l| ignore.lines().any(|i| i == *l))
        );
        assert!(DELEGATION_MD.contains("fullops dispatch <자기 KEY> --brief"));
        assert!(!is_stock_1_24("rules/delegation.md", DELEGATION_MD));

        // 산출물 인덱스: 표 머리와 D01~D13 행
        assert!(DELIVERABLES_README.contains("| ID | 단계 | 산출물 | 원천 | 상태 |"));
        for n in 1..=13 {
            assert!(
                DELIVERABLES_README.contains(&format!("| D{n:02} |")),
                "D{n:02}"
            );
        }
    }
}
