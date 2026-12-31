//! 리뷰·통합 명령(`merge`의 M, `review`, `hold`·`resume`·`settle`, `sync`, `decision`)의 문구. 묶음 E가 채운다. 다른 묶음은 이 파일을 고치지 않는다(설계 18.2절).
//! 설계가 ID를 주지 않은 거절에는 이 파일이 ID를 붙였다: `RV-01`~`RV-09`는 `review check`의 실패 항목 번호(8.9절),
//! `RV-00`은 그 밖의 `review` 거절, `HD`는 `resume`·`completion set-sha`, `DC`는 `decision answer`(8.10절)다.

use crate::model::Refusal;

/// 규칙 ID의 사유 문구. 이 파일이 맡지 않는 ID면 `None`이다. `args`의 첫 값은 같은 규칙 안의 경우이고 나머지는 그 검사가 넘긴 값이다.
pub fn reason(id: &str, args: &[String]) -> Option<String> {
    let (case, rest) = args.split_first()?;
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    text(id, case, &rest).map(|(reason, _)| reason)
}

/// 거절 한 건. 종료 코드는 2다.
pub fn refusal(rule: &'static str, case: &str, args: &[&str]) -> Refusal {
    let (reason, escape) =
        text(rule, case, args).unwrap_or_else(|| (args.join(" "), String::new()));
    Refusal {
        rule,
        reason,
        escape,
        exit: 2,
    }
}

/// worker가 좁혀서 건너뛴 명령이 합친 결과에서 실패했을 때 M-07 앞에 붙이는 글.
pub fn skipped_failed(names: &str, runs: &str) -> String {
    format!(
        "worker가 건너뛰어 여기서 돌린 검사 {names}가 실패했습니다. 과제가 아니라 기본 브랜치가 이미 깨져 있어도 이렇게 됩니다. 기본 브랜치에서 {runs}를 먼저 돌려 봅니다. 거기서도 실패하면 기본 브랜치를 고친 뒤 다시 배정하지 않고 `fullops merge`를 다시 실행합니다. 거기서 통과하면 과제의 문제입니다."
    )
}

/// 사람 손이 필요한 종료(코드 3)의 글. 거절과 같은 꼴이라 규칙 ID가 보인다.
pub fn human(rule: &str, case: &str, args: &[&str]) -> String {
    let (reason, escape) =
        text(rule, case, args).unwrap_or_else(|| (args.join(" "), String::new()));
    super::refusal(rule, &reason, &escape)
}

/// 배정을 받은 세션이 lead의 일을 하려 할 때 갈 곳.
const BOUND: &str = "이 세션은 Orca 배정을 받아 lead가 아닙니다. 기본 브랜치 체크아웃에서 배정 없이 연 창(lead)에 맡깁니다.";

/// (사유, 탈출구).
fn text(id: &str, case: &str, a: &[&str]) -> Option<(String, String)> {
    let v = |i: usize| a.get(i).copied().unwrap_or_default();
    // 수정 배정은 반려된 보고를 쓴 역할에 간다. 그 다음 값은 그 역할이 설계 역할일 때만 있는 route class다
    let role = |i: usize| a.get(i).copied().filter(|r| !r.is_empty());
    let (reason, escape) = match (id, case) {
        ("M-01", _) => (
            format!("`fullops merge`는 lead만 실행합니다(호출자: {}). 과제 선택 권한(`autonomy = agent`)이 듣는 레포의 RSI 과제는 worker도 대신 병합합니다.", v(0)),
            match v(0).contains('+') {
                true => format!("{BOUND} 구현한 세션은 자기 일을 병합하지 않습니다."),
                false => "lead 세션에서 다시 실행합니다.".to_string(),
            },
        ),
        ("M-02", "none") => (
            format!("{}의 통합 대기 완료 보고가 없습니다.", v(0)),
            format!(
                "`fullops wait --run <R>`로 보고를 받거나 `fullops status`로 확인합니다. 이미 PR이나 git으로 병합한 RSI 과제면 `fullops rsi land {} --sha <병합 커밋>`으로 적습니다.",
                v(0)
            ),
        ),
        ("M-02", "held") => (
            format!("{}의 완료 보고가 보류 중입니다.", v(0)),
            format!("`fullops resume {}`", v(0)),
        ),
        ("M-02", "changed") => (
            format!("검사하는 동안 {}의 완료 보고가 바뀌어 넣지 않았습니다.", v(0)),
            format!("`fullops status`로 지금 보고를 확인한 뒤 `fullops merge {}`", v(0)),
        ),
        ("M-02", "gate") => (
            format!("검사하는 동안 병합 보류가 걸려 {}를 넣지 않았습니다({}).", v(0), v(1)),
            "보류를 풀 때 `fullops resume --all --merge`".into(),
        ),
        ("M-02", "asked") => (
            format!("검사하는 동안 {}의 결정 {}가 열려 넣지 않았습니다.", v(0), v(1)),
            format!("답을 `fullops decision answer {}`로 적은 뒤 `fullops merge {}`", v(1), v(0)),
        ),
        ("M-02", "many") => (
            format!("{}의 통합 대기 완료 보고가 여럿입니다: {}.", v(0), v(1)),
            "`--completion <메시지 ID>`로 하나를 고릅니다.".into(),
        ),
        ("M-02", "nosha") => (
            format!("완료 보고 {}에 SHA가 없습니다.", v(0)),
            format!("`fullops completion set-sha {} <SHA>`", v(0)),
        ),
        ("M-03", "nowt") => (
            format!("기본 브랜치 `{}`를 체크아웃한 워크트리가 없습니다.", v(0)),
            "기본 브랜치를 체크아웃한 워크트리를 둔 뒤 다시 실행합니다.".into(),
        ),
        ("M-03", "dirty") => (
            format!(
                "기본 워크트리({})에 커밋하지 않은 변경이 있습니다: {}.",
                v(0),
                v(1)
            ),
            "커밋하거나 치운 뒤 다시 실행합니다.".into(),
        ),
        ("M-03", "merging") => (
            "기본 워크트리에 병합이 진행 중입니다.".into(),
            format!(
                "충돌을 해결해 스테이징했으면 `fullops merge {0} --continue`, 포기하면 `fullops merge {0} --abort`",
                v(0)
            ),
        ),
        ("M-03", "diverged") => (
            format!(
                "원격 기본 브랜치가 먼저 나아가 {}를 병합하다 충돌했습니다({}).",
                v(1),
                v(2)
            ),
            format!(
                "해결해 스테이징한 뒤 `fullops merge {0} --continue`, 포기하면 `fullops merge {0} --abort`",
                v(0)
            ),
        ),
        ("M-04", "rejected") => (
            format!(
                "{} {}의 리뷰 결론이 reject이거나 미해결 critical·high가 있습니다.",
                v(0),
                v(1)
            ),
            format!(
                "수정 배정({}) 뒤 새 SHA로 다시 리뷰합니다.",
                super::flow::fix_round(v(0), role(2), role(3))
            ),
        ),
        ("M-04", "unfinished") => (
            format!("{} {}의 리뷰 기록이 아직 수락되지 않았습니다.", v(0), v(1)),
            format!("리뷰를 마친 뒤 `fullops review check {}`", v(0)),
        ),
        ("M-04", "auto") => (
            format!("{} {}은 독립 리뷰가 필요합니다({}).", v(0), v(1), v(2)),
            format!("`fullops review snapshot {}`", v(0)),
        ),
        ("M-04", "skip") => (
            format!(
                "결정 {}의 답이 생략인데 {} {}의 면제 기록이 없습니다.",
                v(2),
                v(0),
                v(1)
            ),
            format!(
                "`fullops review waive {} --decision {} --reason \"<사용자 지시 요지>\"`",
                v(0),
                v(2)
            ),
        ),
        ("M-04", "proceed") => (
            format!(
                "결정 {}의 답이 진행인데 {} {}의 리뷰 기록이 없습니다.",
                v(2),
                v(0),
                v(1)
            ),
            format!("`fullops review snapshot {}`", v(0)),
        ),
        ("M-04", "ask") => (
            format!(
                "{} {}은 독립 리뷰가 필요합니다({}). 결정 {}가 열려 있습니다.",
                v(0),
                v(1),
                v(2),
                v(3)
            ),
            format!(
                "사용자에게 진행·생략을 묻고 `fullops decision answer {} --answer <진행|생략> --sha {}`. 카드나 중계로 물을 때는 새 결정을 열지 말고 질문 글에 {}를 적는다(같은 결정을 다시 쓴다). 이 결정은 lead 세션의 사람 입력 뒤에만 닫힌다(중계 답으로는 닫히지 않는다)",
                v(3),
                v(4),
                v(3)
            ),
        ),
        ("M-05", "evidence") => (
            format!("{}의 lint 결과가 리뷰의 증거가 되지 못합니다: {}", v(0), v(1)),
            format!("worker 워크트리에서 `fullops lint`를 다시 돌린 뒤 `fullops merge {}`", v(0)),
        ),
        ("M-05", _) => (
            format!("{} {}을 덮는 lint 통과 기록이 없습니다.", v(0), v(1)),
            format!(
                "worker 워크트리에서 `fullops lint`(로컬 `{1}`이 원격에 아직 없는 커밋을 담고 있으면 `fullops lint --from {1}`), 또는 `fullops merge {0} --accept-missing-lint \"<사유>\"`",
                v(0),
                v(2)
            ),
        ),
        ("M-06", _) => (
            format!("{} 병합이 충돌했습니다({}).", v(0), v(1)),
            format!(
                "해결해 스테이징한 뒤 `fullops merge {0} --continue`, 포기하면 `fullops merge {0} --abort`",
                v(0)
            ),
        ),
        ("M-07", "env") => (
            format!(
                "병합 뒤 lint의 등록 명령이 이 PC에서 시작하지 못했습니다(LINT-ENV). 코드 실패가 아니라 병합을 되돌리지 않았습니다. {}",
                v(1)
            ),
            format!(
                "`fullops doctor`로 실행 파일을 확인해 환경을 고친 뒤 `fullops merge {}`를 다시 실행한다. 당장 고칠 수 없으면 `fullops hold {} --reason \"lint 실행 환경\" --owner … --resume …`",
                v(0),
                v(0)
            ),
        ),
        ("M-07", "group") => (
            format!("모은 커밋의 검사가 {} 때문에 통과하지 못해 이 과제만 뺐습니다. {}", v(0), v(1)),
            format!(
                "고칠 것이면 수정 배정한 뒤 다시 병합하고, 미룰 것이면 `fullops hold {} --reason … --owner … --resume …`",
                v(0)
            ),
        ),
        ("M-07", "group_env") => (
            format!("모은 커밋을 검사할 등록 명령이 이 PC에서 시작하지 못해 병합하지 않았습니다(LINT-ENV). {}", v(1)),
            format!("`fullops doctor`로 실행 파일을 확인해 환경을 고친 뒤 `fullops merge {}`", v(0)),
        ),
        ("M-07", "kept") => (
            format!(
                "{}는 이 명령 전에 `{}`에 들어와 있었고, 원격에 없는 커밋의 lint가 통과하지 못했습니다. push하지 않았고 `{1}`는 그대로 두었습니다. {}",
                v(0),
                v(1),
                v(2)
            ),
            format!("`{}`에서 고쳐 커밋한 뒤 `fullops merge {}`를 다시 실행합니다.", v(1), v(0)),
        ),
        ("M-07", _) => (
            format!(
                "병합 뒤 lint가 통과하지 못해 기본 브랜치를 병합 전({})으로 되돌렸습니다. {}",
                v(1),
                v(2)
            ),
            format!(
                "수정 배정({}) 또는 `fullops hold {} --reason … --owner … --resume …`",
                super::flow::fix_round(v(0), role(3), role(4)),
                v(0)
            ),
        ),
        ("M-11", "pending") => (
            format!("동기화하지 못한 역할이 있습니다: {}.", v(0)),
            "그 worker의 완료 뒤 `fullops sync --role <R>`".into(),
        ),
        ("M-11", "conflict") => (
            format!(
                "기본 브랜치를 반영하다 충돌해 되돌렸습니다: {}.",
                v(0)
            ),
            "그 워크트리에서 기본 브랜치를 손으로 병합한 뒤 `fullops sync`".into(),
        ),
        ("HD-01", "lead") => (
            format!("{}의 도는 배정은 lead만 보류합니다.", v(0)),
            "멈춰야 하면 preamble의 `ask`로 lead에게 묻습니다.".into(),
        ),
        ("HD-01", _) => (
            format!("{}의 보류 중인 완료 보고가 없습니다.", v(0)),
            "`fullops status`로 확인합니다.".into(),
        ),
        ("HD-02", "unknown") => (
            format!("완료 보고 {}를 찾지 못했습니다.", v(0)),
            "`fullops status --json`의 `pending[].id`를 씁니다.".into(),
        ),
        ("HD-02", "landed") => (
            format!("완료 보고 {}는 이미 통합됐습니다.", v(0)),
            "이 보고에 더 할 일은 없습니다. 고칠 것이 남았으면 새 과제로 보냅니다(`fullops status`로 남은 것을 봅니다).".into(),
        ),
        ("HD-02", "sha") => (
            format!("`{}`를 커밋으로 풀지 못했습니다.", v(0)),
            "이 레포에 있는 커밋의 SHA를 줍니다.".into(),
        ),
        ("HD-02", "not_landed") => (
            format!("{}가 기본 브랜치({})에 없습니다.", v(0), v(1)),
            "`git fetch` 뒤 기본 브랜치에 들어간 커밋(병합 커밋이나 squash 커밋)을 줍니다. 아직 들어가지 않았으면 `fullops merge <KEY>`".into(),
        ),
        ("HD-02", "lead") => (
            "통합을 손으로 적는 것은 lead만 합니다.".into(),
            "lead 세션에서 실행합니다.".into(),
        ),
        ("HD-02", "many") => (
            format!("{}의 닫히지 않은 완료 보고가 여럿입니다: {}.", v(0), v(1)),
            "이 커밋으로 들어간 보고를 `--completion <메시지 ID>`로 고릅니다. 나머지는 `fullops completion close <메시지 ID> --as superseded --reason \"<사유>\"`".into(),
        ),
        ("HD-02", "differs") => (
            format!("{}에는 {}가 보고한 커밋 {}이 담겨 있지 않습니다.", v(0), v(1), v(2)),
            "squash처럼 다른 커밋으로 들어간 것이 맞으면 `--reason \"<PR 주소나 까닭>\"`을 함께 줍니다. 보고한 커밋은 완료 기록에 함께 남습니다.".into(),
        ),
        ("HD-02", "no_key") => (
            format!("{}의 커밋 메시지에 {}가 없어 그 과제의 병합인지 알 수 없습니다.", v(0), v(1)),
            "맞는 커밋이면 `--reason \"<PR 주소나 까닭>\"`을 함께 줍니다.".into(),
        ),
        ("DC-00", _) => (
            format!("결정 {}를 찾지 못했습니다.", v(0)),
            "`fullops decision list`".into(),
        ),
        ("DC-01", _) => (
            format!(
                "결정 {}는 SHA {}에 고정돼 있는데 `--sha`가 없거나 다릅니다.",
                v(0),
                v(1)
            ),
            format!(
                "`fullops decision answer {} --answer … --sha {}`",
                v(0),
                v(1)
            ),
        ),
        ("DC-02", _) => (
            format!("결정 {}는 만료됐습니다(연 지 24시간이 지났다).", v(0)),
            "다시 묻습니다: `fullops merge <KEY>` 또는 `fullops decision add`".into(),
        ),
        ("DC-03", _) => (
            format!("{}는 결정 {}에 답할 수 있는 사람이 아닙니다.", v(1), v(0)),
            format!("허용된 사람({})이 `--by`로 답합니다.", v(2)),
        ),
        ("DC-04", case) => (
            format!(
                "결정 {}를 연 뒤 lead 세션에 사람 턴이 없습니다. 사람이 정할 것을 에이전트가 스스로 답할 수 없습니다.",
                v(0)
            ),
            match (case, v(1)) {
                ("bound", _) => format!(
                    "{BOUND} 사람이 그 창에 직접 답하거나 등록된 중계가 그 창에 `{0}`를 적어 답하게 한 뒤 다시 실행합니다. 이 세션에 온 답은 세지 않습니다.",
                    v(0)
                ),
                ("bound_sha", _) => format!(
                    "{BOUND} SHA에 고정된 결정이라 사람이 그 창에 직접 답한 뒤 다시 실행합니다. 이 세션에 온 답과 중계의 답은 세지 않습니다."
                ),
                ("approval", _) => "사람에게 결정 ID로 물어 답을 받은 뒤 다시 실행합니다. 사람이 lead 세션에 직접 입력하거나, `[decision] relay`에 등록된 중계가 이 결정 ID를 적어 답해야 합니다. 질문 카드에서 고른 것만으로는 닫히지 않으니 채팅에 한 줄을 입력받습니다. 다른 결정 ID만 적은 답은 그 결정에만 씁니다.".into(),
                ("approval_blind", _) => "이 레포에는 사람 입력 기록(`turns.jsonl`)이 없어 누구의 답인지 알 수 없습니다. lead 세션에서 FullOps hook이 도는지 `fullops doctor`로 본 뒤 사람의 답을 다시 받습니다.".into(),
                ("sha", _) => "사용자에게 물어 lead 세션에서 직접 답을 받은 뒤 다시 실행합니다. SHA에 고정된 결정은 중계 채팅의 답으로 닫히지 않습니다.".into(),
                (_, "") => "사용자에게 물어 답을 받은 뒤 다시 실행합니다.".into(),
                (_, relay) => format!(
                    "사용자에게 물어 답을 받은 뒤 다시 실행합니다. 중계 채팅의 답은 이 결정 ID를 적은 것만 셉니다(한 글에 여덟 개까지. 더 많으면 나눠 답합니다). ID를 적은 중계 답을 이미 받았는데도 이 거절이 나오면 `.fullops/fullops.toml`의 `[decision] relay`에 등록된 주소({relay})가 옛것일 수 있습니다. 지금 중계 채팅의 주소와 다르면 사용자에게 고쳐 달라고 합니다."
                ),
            },
        ),
        ("DC-05", "answer") => (
            format!("결정 {}는 배포·공개·삭제의 승인이라 답이 `승인`이나 `거절`이어야 합니다(받은 답: {}).", v(0), v(1)),
            format!("사람의 답이 승인이면 `fullops decision answer {} --answer 승인`, 아니면 `--answer 거절`", v(0)),
        ),
        ("DC-05", "off") => (
            "이 레포의 `fullops.toml`에 `[approval]`이 없어 승인이 필요한 명령이 없습니다.".into(),
            "막을 명령이 있으면 `[approval]`에 적습니다. 무엇을 적을지는 `fullops doctor`가 알려 줍니다.".into(),
        ),
        ("DC-05", "free") => (
            format!("`{}`는 이 레포에서 승인이 필요한 명령이 아닙니다.", v(0)),
            "그대로 실행합니다. 막힌 명령인데 이 글이 나오면 막힌 워크트리에서 원래 명령을 그대로 `--approve`에 줍니다(하위 폴더에서 막혔으면 `cd <폴더> && <원래 명령>`). 막아야 하는 명령이면 `fullops.toml`의 `[approval]`에 적습니다.".into(),
        ),
        ("DC-05", "open") => (
            format!("`{}`에 값을 모르는 변수나 치환이 있어 무엇에 대한 승인인지 정할 수 없습니다.", v(0)),
            "변수 자리에 실제 값을 적은 명령을 주고, 실행도 그 글로 합니다. `$`가 값의 글자면 막힌 원래 명령을 그대로 줍니다.".into(),
        ),
        ("DC-05", "most") => (
            format!("승인 하나에 명령을 {}개까지 묶습니다.", v(0)),
            "나눠서 묻습니다.".into(),
        ),
        ("DC-05", "apart") => (
            format!("묶어 물을 수 없습니다. {}", v(0)),
            "그 명령은 `--approve` 하나로 따로 묻고, 나머지는 다시 묶습니다.".into(),
        ),
        ("DC-05", _) => (
            "승인이 필요한 명령이 둘 이상입니다. 승인은 명령마다 받습니다.".into(),
            "`--approve`마다 명령 하나씩 적습니다.".into(),
        ),
        ("RV-00", "implementer") => (
            format!("{}의 구현자 세션을 알 수 없습니다.", v(0)),
            {
                let run = |sid: &str| {
                    format!(
                        "`fullops review snapshot {} --sha {} --implementer-session {sid}`",
                        v(0),
                        v(1)
                    )
                };
                // 어느 세션이 구현했는지는 부른 쪽만 안다: 이 세션 ID는 조건을 붙여 준다
                match v(2) {
                    "" => run("<구현한 세션 ID>"),
                    own => format!(
                        "이 세션이 구현했으면 {}, 아니면 그 ID 자리에 구현한 세션의 ID를 줍니다.",
                        run(own)
                    ),
                }
            },
        ),
        ("RV-00", "nohead") => (
            format!("{}의 리뷰할 SHA를 정하지 못했습니다.", v(0)),
            "`--sha <SHA>`로 줍니다(`review need`는 `--to <SHA>`).".into(),
        ),
        ("RV-00", "landed") => (
            format!(
                "{} {}는 병합 커밋 없이 `{}`에 이미 들어 있어 병합 직전의 기준 커밋을 알 수 없습니다.",
                v(0),
                v(1),
                v(2)
            ),
            format!(
                "`git log --first-parent --oneline {}`에서 그 과제의 첫 커밋 바로 앞 커밋을 찾아 `fullops review snapshot {} --sha {} --from <그 커밋>`",
                v(2),
                v(0),
                v(1)
            ),
        ),
        ("RV-00", "exists") => (
            format!("리뷰 기록 {}가 이미 있습니다. 덮어쓰지 않습니다.", v(0)),
            "같은 SHA의 리뷰는 그 폴더에서 이어 가고, 새 리뷰는 새 SHA로 엽니다.".into(),
        ),
        ("RV-00", "norecord") => (
            format!("리뷰 기록 {}가 없거나 읽을 수 없습니다.", v(0)),
            format!("`fullops review snapshot {}`", v(1)),
        ),
        ("RV-00", "nosnapshot") => (
            format!("{}의 열린 snapshot이 없습니다.", v(0)),
            "`fullops review prune`으로 목록을 봅니다.".into(),
        ),
        ("RV-00", "held") => (
            format!("snapshot {}를 정리하지 못했습니다: {}", v(0), v(1)),
            "사유를 없앤 뒤 `fullops review cleanup`을 다시 실행합니다.".into(),
        ),
        ("RV-00", "decision") => (
            format!(
                "결정 {}가 answered가 아니거나 SHA가 리뷰할 head({})와 다릅니다.",
                v(0),
                v(1)
            ),
            "그 SHA에 고정된 결정에 사용자의 답을 `fullops decision answer`로 기록합니다.".into(),
        ),
        ("RV-00", "human") => (
            format!("결정 {}의 답은 사람 입력을 확인하지 못한 채 기록됐습니다. 리뷰를 면제할 수 없습니다.", v(0)),
            format!(
                "독립 리뷰를 받습니다. 사용자가 생략을 원하면 `fullops decision add --key {} --sha {} --question …`으로 다시 묻고, lead 세션에서 사용자가 직접 답한 뒤 `fullops decision answer`로 기록합니다.",
                v(1),
                v(2)
            ),
        ),
        ("RV-00", "supersede") => (
            format!("{}를 {}로 대체할 수 없습니다: {}", v(0), v(1), v(2)),
            "새 리뷰를 `fullops review check`로 수락한 뒤 다시 실행합니다.".into(),
        ),
        (id, _) if id.starts_with("RV-") => (
            v(0).to_string(),
            "리뷰 기록을 고친 뒤 `fullops review check`를 다시 실행합니다. base·head가 달라졌으면 새 SHA로 `fullops review snapshot`".into(),
        ),
        _ => return None,
    };
    Some((reason, escape))
}
