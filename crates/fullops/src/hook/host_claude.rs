//! Claude Code 어댑터(설계 7.2절 표의 `claude` 열).

use super::{DecodeError, Host, decode_snake, edit_op, encode_claude, joined, text, tool};
use fullops_core::model::{
    Card, Dialect, EventKind, HookInput, HostId, ToolCall, ToolKind, Verdict,
};
use fullops_core::running::{awaits_result, may_wait};
use serde_json::Value;

pub struct Claude;

/// `AskUserQuestion`의 질문 글과 선택지 label(`questions[].question`, `questions[].options[].label`).
/// 모양이 다른 질문이 하나라도 있으면 빈 목록이다: 기록도 거부도 하지 않는다.
fn cards_of(args: &Value) -> Vec<Card> {
    let card = |q: &Value| {
        let labels = q["options"].as_array().filter(|o| !o.is_empty())?;
        Some(Card {
            question: text(q, "question").filter(|t| !t.trim().is_empty())?,
            options: labels
                .iter()
                .map(|o| text(o, "label"))
                .collect::<Option<_>>()?,
        })
    };
    let questions = args["questions"].as_array();
    questions
        .and_then(|list| list.iter().map(card).collect())
        .unwrap_or_default()
}

/// Stop 입력의 `background_tasks`에서 도는 하위 에이전트가 있는가와, 결과를 기다리는 명령의 작업 ID들. 글로 "기다린다"고 한 것과 스스로 한 예약(`session_crons`)은 보지 않는다.
/// 끝나는지 모르는 명령도 센다(시간 한계는 규칙이 건다). 개발 서버처럼 끝나지 않는 줄 아는 명령과 모르는 종류의 작업은 세지 않는다.
fn awaiting(v: &Value) -> (bool, Vec<String>, Vec<String>) {
    let merge = |command: &str| {
        let words: Vec<&str> = command.split_whitespace().collect();
        words.windows(2).any(|w| {
            let program = w[0].trim_matches(['"', '\'']).trim_end_matches(".exe");
            program.ends_with("fullops") && w[1] == "merge"
        })
    };
    let (mut agent, mut commands, mut merging) = (false, Vec::new(), Vec::new());
    let running = |t: &&Value| t["status"] == "running";
    for t in v["background_tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(running)
    {
        match t["type"].as_str().unwrap_or("") {
            "subagent" | "workflow" => agent = true,
            "shell" | "monitor" => {
                if let Some(command) = text(t, "command").filter(|c| may_wait(c)) {
                    let id = text(t, "id").unwrap_or_else(|| command.clone());
                    if merge(&command) && awaits_result(&command) {
                        merging.push(id.clone());
                    }
                    commands.push(id);
                }
            }
            _ => {}
        }
    }
    (agent, commands, merging)
}

fn tool_of(name: &str, args: &Value) -> ToolCall {
    let shell = |dialect| ToolCall {
        command: text(args, "command"),
        ..tool(name, ToolKind::Shell(dialect))
    };
    match name {
        "Bash" => shell(Dialect::Bash),
        "PowerShell" => shell(Dialect::PowerShell),
        "Write" => ToolCall {
            file_path: text(args, "file_path"),
            content: text(args, "content"),
            ..tool(name, ToolKind::Write)
        },
        "Edit" => ToolCall {
            file_path: text(args, "file_path"),
            edits: edit_op(args, "old_string", "new_string")
                .into_iter()
                .collect(),
            ..tool(name, ToolKind::Edit)
        },
        "MultiEdit" => ToolCall {
            file_path: text(args, "file_path"),
            edits: args["edits"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| edit_op(e, "old_string", "new_string"))
                .collect(),
            ..tool(name, ToolKind::Edit)
        },
        "Agent" | "Task" => ToolCall {
            text: joined(args, &["prompt", "description"]),
            agent: text(args, "subagent_type"),
            ..tool(name, ToolKind::SubAgent)
        },
        "Workflow" => tool(name, ToolKind::Workflow),
        "AskUserQuestion" => ToolCall {
            cards: cards_of(args),
            ..tool(name, ToolKind::Ask)
        },
        _ => tool(name, ToolKind::Other),
    }
}

impl Host for Claude {
    fn id(&self) -> HostId {
        HostId::Claude
    }

    fn decode(&self, raw: &[u8], event_arg: Option<&str>) -> Result<HookInput, DecodeError> {
        let (input, v) = decode_snake(raw, event_arg, tool_of)?;
        if input.event != EventKind::Stop {
            return Ok(input);
        }
        let (awaiting, waits, merging) = awaiting(&v);
        Ok(HookInput {
            awaiting,
            waits,
            merging,
            ..input
        })
    }

    fn encode(&self, event: EventKind, v: &Verdict) -> String {
        encode_claude(event, v, false)
    }

    /// 모든 이벤트에서 `{}`다.
    fn pass(&self, _event_arg: Option<&str>) -> &'static str {
        super::EMPTY
    }
}
