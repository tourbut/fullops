//! 하위 명령의 `--help`(이슈 #60). 사용법 줄은 설계 8절의 명령별 사용법을 옮긴 것이다.
//! 모든 명령이 받는 `--repo <경로>`·`--json`은 `text`가 붙인다. 표에 빠진 옵션은 아래 시험이 잡는다.

use super::Command;

const USAGE: &[(&str, &str)] = &[
    (
        "route",
        "fullops route <KEY> (--request-file <경로> | --request \"<글>\")
        [--class direct|design|product|unresolved --role <역할> --reason \"<근거>\"]
        [--agent <CLI> --model <모델> --effort <effort> --why \"<이유>\"]
        [--origin user|bot] [--deliverable <Dnn>]... [--force] [--distinct]
fullops route <KEY> --tuple-only --role <역할|reviewer> --agent … --model … --effort … [--why …]",
    ),
    (
        "task",
        "fullops task new    --role <R> --key <KEY> --goal \"<한 줄>\" [--base <ref>] [--ui] [--deploy]
fullops task reopen --role <R> --key <KEY> --goal \"<수정 목표>\" [--base <ref>] [--ui] [--deploy]
fullops task recover --role <R> --key <KEY>",
    ),
    (
        "plan",
        "fullops plan list | ready | check
fullops plan add <KEY> --role <R> --goal \"…\" --source \"…\" [--after K,…] [--status \"…\"]
fullops plan set <KEY> \"<상태 칸 글>\"
fullops plan compact [--days N] [--dry-run]",
    ),
    (
        "dispatch",
        "fullops dispatch <KEY> [--role <R>] [--purpose build|fix|review|research] [--run <ID>]
        [--terminal <핸들>] [--agent <CLI> --model <모델> --effort <effort>] [--why \"<이유>\"]
        [--sha <40자>] [--reason limit|credit|conflict|lost|other] [--brief \"<글>\"] [--dry-run]
fullops dispatch <KEY> --reason <원인> --wait-until \"<리셋 시각>\"
fullops dispatch --next [--role <R>]   # `[integration] take_next`를 켠 레포: 미리 써 둔 다음 지시서를 쉬는 역할에 배정",
    ),
    (
        "wait",
        "fullops wait [--run <ID>] [--take] [--ack <메시지 ID>]... [--max-minutes <N>] [--no-wait]
fullops wait --run <ID> --ack all --no-wait   # 이미 받은 메시지를 한꺼번에 처리 표시한다. 병합할 완료 보고는 빼고, Run은 가져오지 않는다",
    ),
    (
        "done",
        "fullops done [--failed \"<사유>\"] [--followup \"<역할>: <글>\"]... [--lint | --no-checks \"<사유>\"]   # --lint: 통과 기록이 없으면 `fullops lint`를 먼저 돌린다",
    ),
    (
        "merge",
        "fullops merge <KEY> [--completion <메시지 ID>] [--accept-missing-lint \"<사유>\"] [--no-push] [--foreground] [--alone] [--continue | --abort]   # --alone: 모으지 않고 이 과제만 리뷰한다
fullops merge <KEY> <KEY>… [--background | --foreground] [--accept-missing-lint \"<사유>\"] [--no-push]   # 모은 커밋에서 검사를 한 번 돌린다. 검사가 길면 뒤에서 돌고 끝나면 알린다
fullops merge --status\n(--job <ID>는 --background 작업의, --ahead는 미리 하는 검사의 하위 프로세스만 쓴다)",
    ),
    (
        "hold",
        "fullops hold <KEY> --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\" [--completion <ID>]   # 보고 전이면 도는 배정에 건다(lead만). 보고가 와도 `resume` 전에는 자동으로 병합하지 않는다
fullops hold --completion <ID> --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\"   # --completion을 주면 이 보고만 보류하고, 뒤에 오는 보고는 막지 않는다
fullops hold --all --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\"",
    ),
    (
        "resume",
        "fullops resume <KEY> [--completion <ID>]\nfullops resume --all [--merge]",
    ),
    ("settle", "fullops settle"),
    (
        "completion",
        "fullops completion set-sha <메시지 ID> <SHA> [--key <KEY>] | completion close <메시지 ID> --as abandoned|superseded --reason <사유> [--decision <ID>]
fullops completion land <KEY> --sha <기본 브랜치의 커밋> [--completion <메시지 ID>] [--reason \"<사유>\"]   # `fullops merge`를 거치지 않은 병합(PR, squash)을 완료 기록에 남긴다",
    ),
    ("sync", "fullops sync [--role <R>] [--self]"),
    (
        "review",
        "fullops review need [<KEY>] [--from <ref>] [--to <ref>]   # 키가 없으면 기준 브랜치와 HEAD의 갈림점부터 HEAD까지. 키와 함께 준 범위는 그 과제의 기본값(완료 보고의 SHA)을 대신한다
fullops review batch   # 모은 과제의 리뷰를 지금 시작하거나, 연 묶음의 다음 할 일을 알린다
fullops review snapshot <KEY> [--sha <SHA>] [--implementer-session <ID>] [--from <SHA>]   # --from: 이미 병합된 커밋의 병합 직전 기준
fullops review check <KEY> [--sha <SHA>]
fullops review waive <KEY> --decision <ID> --reason \"<사용자 지시 요지>\"
fullops review cleanup <KEY> [--sha <SHA>] (--finished | --abandon --reason \"<사유>\")
fullops review supersede <KEY> --old <head 12자> --new <head 12자>
fullops review prune
fullops review note <KEY> --by subagent|pr --text \"<어디서 했고 결론이 무엇인가>\" [--sha <SHA>]   # 기록만 한다. 독립 리뷰를 대신하지 않는다",
    ),
    (
        "decision",
        "fullops decision add --question \"<질문>\" [--key <KEY>] [--option <선택지>]... [--blocks <과제 키 또는 메시지 ID>]...
        [--sha <SHA>] [--risk <위험>]... [--origin user|bot] [--allow <허용>]... [--repository <레포>]
fullops decision add --approve \"<명령>\" [--standing [--days <일>]] [--sha <SHA>]
        배포·공개·삭제의 승인을 묻는 결정(T-21). 답은 `승인`이나 `거절`이다. --standing은 `*`(낱말 안)와 `**`(남은 낱말)를 쓴 꼴을 기한 동안 묻지 않는다
fullops decision add --approve \"<명령>\" --approve \"<명령>\"... --undo \"<되돌리는 방법>\" [--sha <SHA>]
        배포·공개를 다섯 개까지 묶어 한 번에 묻는다. 삭제이거나 삭제인지 분명하지 않은 것은 묶지 못한다. 승인 뒤 적힌 차례대로 `&&`로 이은 한 줄로 한 번 실행한다
fullops decision add --key <KEY> --question \"<무엇을>\" --chose \"<고른 것>\" --why \"<까닭>\" --undo \"<되돌리는 방법>\"
        묻지 않고 추천안으로 정한 것을 적는다. 사람의 승인이 아니고, `fullops done`이 완료 보고에 모아 싣는다
fullops decision answer <ID> --answer \"<답>\" [--by <사람>] [--via user|bot] [--sha <SHA>]
fullops decision drop <ID> --reason \"<사유>\"
fullops decision list [--open]\n(notify <ID>는 `[decision] notify`를 켠 레포에서 기다리는 하위 프로세스만 쓴다)",
    ),
    (
        "lint",
        "fullops lint [--from <ref>] [--level <레벨>] [--out <경로>]   # 다른 워크트리의 검사가 돌면 차례를 기다린다
fullops lint --first <KEY>   # 기다리는 그 과제의 검사를 앞에 세운다\n(--recheck는 병합이 부르는 하위 프로세스만 쓴다)",
    ),
    (
        "doc",
        "fullops doc check [--id <Dnn>] [--strict]
fullops doc check --changed [--from <ref>] [--to <ref>]   # 바뀐 코드·설계에서 영향받는 산출물
fullops doc check --stale   # 정리 후보(지우지 않는다)
fullops doc stamp --path <경로> [--owner <담당>] [--summary \"<요약>\"] [--task <KEY>] [--status draft|review|approved]
        [--describes <경로 glob이나 ID>]...",
    ),
    (
        "rsi",
        "fullops rsi gate
fullops rsi tick [--dream] [--all]   # --dream: 드리밍 차례면 `rsi dream`까지 이어 한다
fullops rsi observe [<ID>] [--all]
fullops rsi observe rubric
fullops rsi export [<파일>]   # 기록 폴더의 파일 원문을 그대로 낸다(읽기만). 기본은 ledger.jsonl
fullops rsi add --kind <improve|feature|prune|upstream> --title \"<제목>\" --hypothesis \"<가설>\" --done-when \"<완료 조건>\" [--signal <신호>] [--component <구성요소>] [--metric \"<지표>:<목표 단계>|none:<결함|보안|손실|지시> <까닭>\"] [--handoff [--to <주소> | --self] [--why \"<고른 근거>\"]] [--summary … --next … --end …]
fullops rsi handoff <ID> [--to <주소> | --self] [--why \"<고른 근거>\"] [--summary … --next … --end …]
fullops rsi check <ID> [--decision <결정 ID>]
fullops rsi check rubric [--decision <결정 ID>]   # 기준표의 검사와 사람 승인
fullops rsi set <ID> --status <adopted|no_effect|regressed|rejected|refuted|dropped|reverted> [--note \"<왜>\"] [--evidence \"<명령과 결과>\"] [--supersede] [--summary … --next … --end …]
fullops rsi set <ID> --note \"<메모>\" [--summary … --next … --end …]
fullops rsi land [<ID> --sha <병합 커밋>]
fullops rsi release <ID> --version <판> --tag <태그>
fullops rsi record --summary \"<이번 회차에 한 일>\" --next \"<다음 회차에 볼 것>\" --end \"<끝난 이유>\" [--score <측정 JSON>] [--rubric <기준표 초안>]
    (add·handoff·set·lesson에 이 셋을 모두 함께 주면 그 명령이 성공한 뒤 기록까지 한다)
fullops rsi dream
fullops rsi lesson [<L-ID>] [--text \"<한 줄, 200자까지>\"] [--evidence <ID,ID>] [--status <active|retired>] [--note \"<왜>\"] [--summary … --next … --end …]
fullops rsi pause --minutes <N> [--reason <limit|credit>]
fullops rsi resume [--autonomy agent]   (사람이 터미널에서 직접)",
    ),
    ("status", "fullops status [--fetch] [--summary]"),
    (
        "why",
        "fullops why [--session <sid>] [--last <N>] [--rule <ID>]",
    ),
    ("mode", "fullops mode dev --primary-role <R>"),
    (
        "light",
        "fullops light [--days <N>] [--keep <이름>]... [--write]",
    ),
    (
        "upgrade",
        "fullops upgrade [--verify | --templates [--apply]]   # --verify는 검사가 통과하면 `fullops.toml`을 고친다. 보기만 하려면 옵션 없이 부른다",
    ),
    ("rules", "fullops rules [--markdown]"),
    (
        "init",
        "fullops init --roles a,b [--kind <역할>=<kind>]... [--mode coor|dev --primary-role R]
        [--remote origin --base main | --local-only] [--test-level L] [--parallel off|read|on|ultra] [--dry-run]",
    ),
    (
        "migrate",
        "fullops migrate --from-python [--dry-run] [--early] | --rollback | --finalize [--apply]
fullops migrate --layout [--dry-run]
fullops migrate --models [--dry-run]",
    ),
    (
        "install",
        "fullops install [--hosts <claude,codex,grok,agy>|all] [--only runtime|plugin|deps]... [--dry-run] [--allow-downgrade]
fullops install --check [--hosts …]
fullops install --prune | --rollback | --remove-hooks
fullops install --restore-skills [--apply]
fullops install --retire-python [--repos <경로,…>] [--remove-meter] [--apply]
fullops install --retire-python --restore <시각> [--apply]",
    ),
    ("doctor", "fullops doctor"),
];

/// 하위 명령 `sub`의 사용법 줄들.
pub fn forms(command: &str, sub: &str) -> Vec<&'static str> {
    let head = ["fullops", command, sub];
    USAGE
        .iter()
        .filter(|(name, _)| *name == command)
        .flat_map(|(_, usage)| usage.lines())
        .filter(|line| line.split_whitespace().take(3).eq(head))
        .collect()
}

/// 명령 하나의 도움말: 한 줄 설명, 사용법, 공통 옵션.
pub fn text(command: &Command) -> String {
    text_of(command, None)
}

/// `sub`가 아는 하위 명령이면 그 사용법만 싣는다(이어지는 들여쓴 줄까지). 모르면 전부다.
pub fn text_of(command: &Command, sub: Option<&str>) -> String {
    let all = USAGE
        .iter()
        .find(|(name, _)| *name == command.name)
        .map_or("", |(_, u)| u);
    let head = ["fullops", command.name, sub.unwrap_or_default()];
    let mut mine = false;
    let picked: Vec<&str> = all
        .lines()
        .filter(|line| {
            if line.starts_with("fullops ") {
                mine = line.split_whitespace().take(3).eq(head);
            }
            mine
        })
        .collect();
    let usage = match picked.is_empty() {
        true => all.to_string(),
        false => picked.join("\n"),
    };
    format!(
        "fullops {}: {}\n\n사용법:\n{usage}\n\n모든 명령이 받는 옵션: --repo <경로>, --json\n",
        command.name, command.about
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 명령을 맡은 소스 파일. 한 파일이 여러 명령을 맡기도 한다.
    fn source(name: &str) -> &'static str {
        match name {
            "route" => include_str!("route.rs"),
            "task" => include_str!("task.rs"),
            "plan" => include_str!("plan.rs"),
            "dispatch" => include_str!("dispatch.rs"),
            "wait" => include_str!("wait.rs"),
            "done" => include_str!("done.rs"),
            "merge" => include_str!("merge.rs"),
            "hold" | "resume" | "settle" | "completion" => include_str!("hold.rs"),
            "sync" => include_str!("sync.rs"),
            "review" => include_str!("review.rs"),
            "decision" => include_str!("decision.rs"),
            "lint" => include_str!("lint.rs"),
            "doc" => include_str!("doc.rs"),
            "rsi" => include_str!("rsi.rs"),
            "status" => include_str!("status.rs"),
            "why" => include_str!("why.rs"),
            "mode" => include_str!("mode.rs"),
            "light" => include_str!("light.rs"),
            "upgrade" => include_str!("upgrade.rs"),
            "rules" => include_str!("rules.rs"),
            "init" => include_str!("init.rs"),
            "migrate" => include_str!("migrate.rs"),
            "install" => include_str!("install.rs"),
            "doctor" => include_str!("doctor.rs"),
            other => panic!("소스 파일을 모르는 명령: {other}"),
        }
    }

    /// `upgrade --verify`가 파일을 고친다는 것을 도움말이 알린다.
    #[test]
    fn upgrade_help_says_verify_writes() {
        let upgrade = super::super::COMMANDS.iter().find(|c| c.name == "upgrade");
        assert!(text(upgrade.unwrap()).contains("`fullops.toml`을 고친다"));
    }

    #[test]
    fn a_known_sub_command_gets_only_its_own_usage() {
        let named = |n: &str| super::super::COMMANDS.iter().find(|c| c.name == n).unwrap();
        let add = text_of(named("decision"), Some("add"));
        assert!(
            add.contains("--question") && add.contains("--allow") && !add.contains("decision drop")
        );
        // 모르는 낱말과 하위 명령이 없는 명령은 전부 낸다
        assert_eq!(text_of(named("review"), Some("A-1")), text(named("review")));
        assert_eq!(text_of(named("lint"), Some("--help")), text(named("lint")));
    }

    /// 모든 명령에 사용법이 있고, 소스가 받는 긴 옵션(`Long("…")`)이 같은 파일의 명령들 사용법 어딘가에 있다.
    #[test]
    fn every_command_documents_its_options() {
        for command in super::super::COMMANDS {
            assert!(
                USAGE.iter().any(|(n, _)| *n == command.name),
                "사용법이 없다: {}",
                command.name
            );
            let src = source(command.name);
            let shared: String = super::super::COMMANDS
                .iter()
                .filter(|c| source(c.name) == src)
                .map(text)
                .collect();
            for option in src.split("Long(\"").skip(1) {
                let option = option.split('"').next().unwrap_or_default();
                assert!(
                    shared.contains(&format!("--{option}")),
                    "{}의 사용법에 --{option}이 없다",
                    command.name
                );
            }
        }
    }
}
