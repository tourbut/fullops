//! 하위 명령의 `--help`(이슈 #60). 사용법 줄은 설계 8절의 명령별 사용법을 옮긴 것이다.
//! 모든 명령이 받는 `--repo <경로>`·`--json`은 `text`가 붙인다. 표에 빠진 옵션은 아래 시험이 잡는다.

use super::Command;

const USAGE: &[(&str, &str)] = &[
    (
        "route",
        "fullops route <KEY> (--request-file <경로> | --request \"<글>\")
        [--class direct|design|product|unresolved --role <역할> --reason \"<근거>\"]
        [--agent <CLI> --model <모델> --effort <effort> --why \"<이유>\"]
        [--origin user|bot] [--deliverable <Dnn>]... [--force] [--distinct] [--env-file <경로>]
fullops route <KEY> --tuple-only --role <역할|reviewer> --agent … --model … --effort … [--why …]",
    ),
    (
        "find",
        "fullops find <KEY> --role <R> [--scope code|documents] [--limit <N>] [--max-calls <N>] [--force] [--env-file <경로>]",
    ),
    (
        "context",
        "fullops context <KEY> --role <R> --paths <경로>... [--required <경로>]... [--force] [--env-file <경로>]",
    ),
    (
        "task",
        "fullops task new    --role <R> --key <KEY> --goal \"<한 줄>\" [--base <ref>]
fullops task reopen --role <R> --key <KEY> --goal \"<수정 목표>\" [--base <ref>]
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
fullops dispatch <KEY> --reason <원인> --wait-until \"<리셋 시각>\"",
    ),
    (
        "wait",
        "fullops wait [--run <ID>] [--ack <메시지 ID>]... [--max-minutes <N>] [--no-wait]",
    ),
    (
        "done",
        "fullops done [--failed \"<사유>\"] [--followup \"<역할>: <글>\"]... [--no-checks \"<사유>\"]",
    ),
    (
        "merge",
        "fullops merge <KEY> [--completion <메시지 ID>] [--accept-missing-lint \"<사유>\"] [--no-push] [--continue | --abort]
fullops merge <KEY> <KEY>… [--background] [--accept-missing-lint \"<사유>\"] [--no-push]
fullops merge --status\n(--job <ID>는 --background 작업의 하위 프로세스만 쓴다)",
    ),
    (
        "hold",
        "fullops hold <KEY> --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\" [--completion <ID>]
fullops hold --completion <ID> --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\"
fullops hold --all --reason \"<사유>\" --owner \"<담당>\" --resume \"<재개 조건>\"",
    ),
    ("lead", "fullops lead handover [--promise \"<외부 약속>\"]..."),
    (
        "resume",
        "fullops resume <KEY> [--completion <ID>]\nfullops resume --all [--merge]",
    ),
    ("settle", "fullops settle"),
    (
        "completion",
        "fullops completion set-sha <메시지 ID> <SHA> [--key <KEY>] | completion close <메시지 ID> --as abandoned|superseded --reason <사유> [--decision <ID>]",
    ),
    ("sync", "fullops sync [--role <R>] [--self]"),
    (
        "review",
        "fullops review need [<KEY>] [--from <ref>] [--to <ref>]   # 키가 없으면 기준 브랜치와 HEAD의 갈림점부터 HEAD까지
fullops review snapshot <KEY> [--sha <SHA>] [--implementer-session <ID>]
fullops review check <KEY> [--sha <SHA>]
fullops review waive <KEY> --decision <ID> --reason \"<사용자 지시 요지>\"
fullops review cleanup <KEY> [--sha <SHA>] (--finished | --abandon --reason \"<사유>\")
fullops review supersede <KEY> --old <head 12자> --new <head 12자>
fullops review prune",
    ),
    (
        "decision",
        "fullops decision add --question \"<질문>\" [--key <KEY>] [--option <선택지>]... [--blocks <과제 키 또는 메시지 ID>]...
        [--sha <SHA>] [--risk <위험>]... [--origin user|bot] [--allow <허용>]... [--repository <레포>]
fullops decision answer <ID> --answer \"<답>\" [--by <사람>] [--via user|bot] [--sha <SHA>]
fullops decision drop <ID> --reason \"<사유>\"
fullops decision list [--open]",
    ),
    (
        "lint",
        "fullops lint [--from <ref>] [--level <레벨>] [--out <경로>]",
    ),
    (
        "doc",
        "fullops doc check [--id <Dnn>] [--strict]
fullops doc stamp --path <경로> [--owner <담당>] [--summary \"<요약>\"] [--task <KEY>] [--status draft|review|approved]",
    ),
    ("env", "fullops env link"),
    ("gc", "fullops gc"),
    (
        "rsi",
        "fullops rsi gate|tick|observe|add|set|record|release|land|pause|resume|handoff|check|dream|lesson [<ID>] [옵션]
옵션(하위 명령마다 받는 것이 다르다): --kind --component --title --hypothesis --done-when --signal --status
        --note --evidence --text --decision --to --minutes --reason --why --autonomy --summary --next --end --version --tag
        (모두 값을 받는다) --self --all --supersede",
    ),
    ("status", "fullops status [--fetch] [--summary]"),
    (
        "why",
        "fullops why [--session <sid>] [--last <N>] [--rule <ID>]",
    ),
    ("mode", "fullops mode dev --primary-role <R>"),
    ("upgrade", "fullops upgrade [--verify | --templates [--apply]]"),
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

/// 명령 하나의 도움말: 한 줄 설명, 사용법, 공통 옵션.
pub fn text(command: &Command) -> String {
    let usage = USAGE
        .iter()
        .find(|(name, _)| *name == command.name)
        .map_or("", |(_, u)| u);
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
            "find" => include_str!("find.rs"),
            "context" => include_str!("context.rs"),
            "task" => include_str!("task.rs"),
            "plan" => include_str!("plan.rs"),
            "dispatch" => include_str!("dispatch.rs"),
            "wait" => include_str!("wait.rs"),
            "done" => include_str!("done.rs"),
            "merge" => include_str!("merge.rs"),
            "hold" | "resume" | "settle" | "completion" => include_str!("hold.rs"),
            "lead" => include_str!("lead.rs"),
            "sync" => include_str!("sync.rs"),
            "review" => include_str!("review.rs"),
            "decision" => include_str!("decision.rs"),
            "lint" => include_str!("lint.rs"),
            "doc" => include_str!("doc.rs"),
            "env" => include_str!("env.rs"),
            "gc" => include_str!("gc.rs"),
            "rsi" => include_str!("rsi.rs"),
            "status" => include_str!("status.rs"),
            "why" => include_str!("why.rs"),
            "mode" => include_str!("mode.rs"),
            "upgrade" => include_str!("upgrade.rs"),
            "rules" => include_str!("rules.rs"),
            "init" => include_str!("init.rs"),
            "migrate" => include_str!("migrate.rs"),
            "install" => include_str!("install.rs"),
            "doctor" => include_str!("doctor.rs"),
            other => panic!("소스 파일을 모르는 명령: {other}"),
        }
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
