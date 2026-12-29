//! `fullops light`: 이 레포의 최근 Claude Code 세션이 쓴 적 없는 스킬·플러그인·연결을 레포 설정에서 뺀다(설계 10.8절).
//! 기본은 보여 주기만 한다. `--write`가 `<레포>/.claude/settings.json`에 없는 항목만 더한다. 사용자의 전역 설정은 읽지도 쓰지도 않는다.

use super::install::load_deps;
use crate::cli::{CliError, Ctx, EXIT_OK, EXIT_REFUSED};
use fullops_ext::{Git, GitCli};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const DAYS: u32 = 30;
/// 이보다 적은 세션으로는 안 쓴다고 말할 수 없다.
const ENOUGH: usize = 10;
/// `claude mcp list`는 연결마다 상태를 확인하느라 느리다.
const TIMEOUT: Duration = Duration::from_secs(120);
const SETTINGS: &str = ".claude/settings.json";

/// 세션 기록에서 센 것. 스킬 이름은 부른 그대로(`plugin:skill`), 서버는 도구 이름에 적힌 꼴이다.
#[derive(Default)]
struct Seen {
    sessions: usize,
    skills: BTreeMap<String, usize>,
    servers: BTreeMap<String, usize>,
    /// 가장 새 세션이 받은 스킬 목록과 그 기록의 시각.
    listed: Option<(SystemTime, Vec<String>)>,
}

/// `plugin:skill`의 뒷부분.
fn short(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// 도구 이름에 적히는 서버 이름의 꼴(`claude.ai Slack` → `claude_ai_Slack`).
fn slug(name: &str, to: char) -> String {
    let keep = |c: char| c.is_ascii_alphanumeric() || (to == '_' && matches!(c, '-' | '_'));
    name.chars().map(|c| if keep(c) { c } else { to }).collect()
}

fn json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            json_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

/// 기록 한 줄에서 부른 스킬과 서버를 센다.
fn count(line: &Value, seen: &mut Seen) {
    let mut skill = |name: &str| {
        // 명령 글에서 온 `*`이나 `{name}`은 이름이 아니다
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
        if !name.is_empty() && name.chars().all(plain) {
            *seen.skills.entry(name.to_string()).or_default() += 1;
        }
    };
    let content = &line["message"]["content"];
    // 사람이 친 `/이름`
    let typed = content.as_str().into_iter().chain(
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str()),
    );
    for text in typed.filter(|_| line["type"] == "user") {
        for part in text.split("<command-name>").skip(1) {
            let name = part.split('<').next().unwrap_or_default();
            skill(name.trim().trim_start_matches('/'));
        }
    }
    for call in content.as_array().into_iter().flatten() {
        if call["type"] != "tool_use" {
            continue;
        }
        let input = &call["input"];
        for key in ["skill", "subagent_type"] {
            if let Some(name) = input[key].as_str() {
                skill(name.trim_start_matches('/'));
            }
        }
        // 스킬 파일을 직접 읽은 것도 쓴 것이다
        let raw = input.to_string().replace("\\\\", "/");
        for (at, _) in raw.match_indices("/SKILL.md") {
            skill(raw[..at].rsplit('/').next().unwrap_or_default());
        }
        let name = call["name"].as_str().unwrap_or_default();
        if let Some((server, _)) = name
            .strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__"))
        {
            *seen.servers.entry(server.to_string()).or_default() += 1;
        }
    }
}

/// `roots`의 세션 기록을 읽는다. 폴더 이름은 작업 폴더의 경로에서 글자와 숫자만 남긴 꼴이다.
fn sessions(projects: &Path, roots: &[String], since: SystemTime) -> Seen {
    let mut seen = Seen::default();
    for folder in std::fs::read_dir(projects).into_iter().flatten().flatten() {
        let name = folder.file_name().to_string_lossy().into_owned();
        // 비슷한 이름의 다른 레포가 섞이면 남기는 것이 늘 뿐이다
        let ours = |r: &String| {
            name.strip_prefix(r.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        };
        if !roots.iter().any(ours) {
            continue;
        }
        let mut files = Vec::new();
        json_files(&folder.path(), &mut files);
        for file in files {
            let at = file.metadata().and_then(|m| m.modified());
            let Some(at) = at.ok().filter(|at| *at >= since) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            seen.sessions += usize::from(file.parent() == Some(&folder.path()));
            for line in String::from_utf8_lossy(&bytes).lines() {
                let listing = line.contains("\"skill_listing\"");
                if !listing && !line.contains("\"tool_use\"") && !line.contains("<command-name>") {
                    continue;
                }
                let Ok(line) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                count(&line, &mut seen);
                let listed = &line["attachment"];
                let newer = seen.listed.as_ref().is_none_or(|(old, _)| at >= *old);
                if listed["type"] == "skill_listing" && listed["isInitial"] == true && newer {
                    let names = listed["names"].as_array().into_iter().flatten();
                    let names = names.filter_map(|n| n.as_str().map(str::to_string));
                    seen.listed = Some((at, names.collect()));
                }
            }
        }
    }
    seen
}

fn claude(root: &Path, args: &[&str]) -> Result<String, CliError> {
    let argv: Vec<String> = std::iter::once("claude")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let out = fullops_ext::run(&argv, root, TIMEOUT, &[], None);
    if !out.ok() {
        return Err(CliError::Internal(format!(
            "`{}`가 답하지 않아 무엇이 켜져 있는지 모릅니다.",
            argv.join(" ")
        )));
    }
    Ok(out.stdout_text())
}

/// 레포의 안내 글과 fullops 스킬. 여기에 이름을 적은 스킬은 아직 안 불렀어도 쓰는 것이다.
fn guides(root: &Path, own: Option<&Path>) -> String {
    fn walk(dir: &Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "md") {
                out.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut out = String::new();
    for name in ["AGENTS.md", "CLAUDE.md", "GEMINI.md"] {
        out.push_str(&std::fs::read_to_string(root.join(name)).unwrap_or_default());
    }
    for dir in [".fullops/guide", ".claude", ".agents"] {
        walk(&root.join(dir), &mut out);
    }
    if let Some(own) = own {
        walk(&own.join("skills"), &mut out);
    }
    out
}

fn names_in(text: &str, name: &str) -> bool {
    ["`", "/", "$", ":"].iter().any(|lead| {
        let word = format!("{lead}{name}");
        text.match_indices(&word).any(|(at, _)| {
            let next = text[at + word.len()..].chars().next();
            !next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
        })
    })
}

/// 켜진 플러그인이 의존으로 적은 플러그인. 의존을 끄면 그 플러그인이 통째로 꺼진다.
fn needed(plugins: &[Value]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for path in plugins.iter().filter_map(|p| p["installPath"].as_str()) {
        let file = Path::new(path).join(".claude-plugin/plugin.json");
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let json: Value = serde_json::from_str(&text).unwrap_or_default();
        for dep in json["dependencies"].as_array().into_iter().flatten() {
            let id = dep.as_str().or(dep["name"].as_str()).unwrap_or_default();
            out.insert(plugin_name(id).to_string());
        }
    }
    out
}

fn plugin_name(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

/// 뺄 것 셋: 스킬, 플러그인 ID, 연결.
fn unused(
    ctx: &Ctx,
    seen: &Seen,
    keep: &[String],
    now: &Value,
) -> Result<Map<String, Value>, CliError> {
    let root = &ctx.repo()?.root;
    let plugins: Vec<Value> = serde_json::from_str(&claude(root, &["plugin", "list", "--json"])?)
        .map_err(|_| {
        CliError::Internal("`claude plugin list --json`을 읽지 못했습니다.".into())
    })?;
    let id = |p: &Value| p["id"].as_str().unwrap_or_default().to_string();
    let (deps, _) = load_deps(None)?;
    let own = plugins
        .iter()
        .find(|p| plugin_name(&id(p)) == deps.own.plugin)
        .and_then(|p| p["installPath"].as_str())
        .map(PathBuf::from);
    let guide = guides(root, own.as_deref());

    // 이름만 견준다: 같은 이름의 다른 것이 남는 쪽으로 틀린다
    let mut kept: BTreeSet<String> = needed(&plugins);
    kept.extend(keep.iter().cloned());
    kept.insert(deps.own.plugin.clone());
    kept.extend(deps.plugins.iter().map(|p| plugin_name(&p.id).to_string()));
    kept.extend(deps.skills.iter().flat_map(|s| s.names.clone()));
    kept.extend(deps.mcp.iter().map(|m| m.name.clone()));
    kept.extend(deps.optional.iter().map(|o| o.name.clone()));
    kept.extend(ctx.config()?.wiki.servers.iter().cloned());
    let called = |name: &str| {
        let hit = |used: &String| used == name || used == short(name) || name == short(used);
        seen.skills.keys().any(hit)
    };
    let stays = |name: &str| {
        let short = short(name);
        kept.contains(name) || kept.contains(short) || called(name) || names_in(&guide, short)
    };
    let served = |name: &str| {
        let bare = name.rsplit([' ', ':']).next().unwrap_or(name);
        let same = |s: &String| {
            let tail = s.strip_prefix("claude_ai_").unwrap_or(s);
            *s == slug(name, '_')
                || tail.eq_ignore_ascii_case(&slug(bare, '_'))
                || s.ends_with(&format!("_{}", slug(bare, '_')))
        };
        kept.iter()
            .any(|k| k.eq_ignore_ascii_case(bare) || k == name)
            || seen.servers.keys().any(same)
    };
    let listed = seen.listed.as_ref().map_or(&[][..], |(_, names)| names);

    let mut skills = Map::new();
    for name in listed {
        // 플러그인의 스킬에는 이 설정이 듣지 않는다. 계정에서 온 스킬(`anthropic-skills:`)에는 듣는다
        let of_plugin = name.contains(':') && !name.starts_with("anthropic-skills:");
        let of_repo = [".claude", ".agents"]
            .iter()
            .any(|d| root.join(d).join("skills").join(name).is_dir())
            || root.join(format!(".claude/commands/{name}.md")).is_file();
        if !of_plugin && !of_repo && !stays(name) {
            // 모델의 목록에서만 뺀다. 사람은 여전히 `/이름`으로 부른다
            skills.insert(name.clone(), json!("user-invocable-only"));
        }
    }
    let mut off = Map::new();
    for plugin in plugins.iter().filter(|p| p["enabled"] == true) {
        let id = id(plugin);
        let name = plugin_name(&id);
        let prefix = format!("{name}:");
        let path = Path::new(plugin["installPath"].as_str().unwrap_or_default());
        // 가장 새 목록은 다른 계정의 세션일 수 있어 설치된 폴더를 본다
        let mut own_skills = ["skills", "commands"]
            .iter()
            .flat_map(|dir| {
                std::fs::read_dir(path.join(dir))
                    .into_iter()
                    .flatten()
                    .flatten()
            })
            .filter_map(|e| Some(format!("{prefix}{}", e.path().file_stem()?.to_str()?)))
            .peekable();
        // 부른 흔적이 기록에 남는 것만 고른다: hook을 싣는 플러그인은 썼는지 알 수 없다
        let visible = own_skills.peek().is_some() || path.join(".mcp.json").is_file();
        let hooks = path.join("hooks").exists();
        let used = kept.contains(name)
            || seen.skills.keys().any(|s| s.starts_with(&prefix))
            || own_skills.any(|s| called(&s) || guide.contains(&s))
            || seen
                .servers
                .keys()
                .any(|s| s.starts_with(&format!("plugin_{}_", slug(name, '_'))));
        if visible && !hooks && !used && !id.ends_with("@builtin") {
            off.insert(id, json!(false));
        }
    }
    let list = claude(root, &["mcp", "list"])?;
    let of_repo: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".mcp.json")).unwrap_or_default())
            .unwrap_or_default();
    let servers: Vec<&str> = list
        .lines()
        .filter_map(|l| l.split_once(": ").map(|(name, _)| name.trim()))
        // 플러그인의 연결은 플러그인을 따라간다
        .filter(|n| !n.starts_with("plugin:") && of_repo["mcpServers"].get(n).is_none())
        .collect();
    let account = |n: &&str| n.starts_with("claude.ai ");
    let all_account =
        !servers.iter().copied().any(|n| account(&n) && served(n)) && servers.iter().any(account);
    let deny: Vec<Value> = servers
        .iter()
        .filter(|n| !served(n) && !(all_account && account(n)))
        .map(|n| json!({ "serverName": n }))
        .collect();

    // 이미 있는 값은 사람이 정한 것이다
    let mut out = Map::new();
    for (key, mut entries) in [("skillOverrides", skills), ("enabledPlugins", off)] {
        entries.retain(|name, _| now[key].get(name).is_none());
        if !entries.is_empty() {
            out.insert(key.into(), Value::Object(entries));
        }
    }
    if all_account && now.get("disableClaudeAiConnectors").is_none() {
        out.insert("disableClaudeAiConnectors".into(), json!(true));
    }
    let had = now["deniedMcpServers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let deny: Vec<Value> = deny.into_iter().filter(|d| !had.contains(d)).collect();
    if !deny.is_empty() {
        out.insert("deniedMcpServers".into(), Value::Array(deny));
    }
    Ok(out)
}

/// 맨 바깥 객체에서 `key`의 값이 시작하는 바이트. `text`는 올바른 JSON 객체다.
fn value_at(text: &str, key: &str) -> Option<usize> {
    let (mut depth, mut open, mut escaped) = (0, None, false);
    for (at, c) in text.char_indices() {
        if let Some(start) = open {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => {
                    open = None;
                    let rest = text[at + 1..].trim_start();
                    if depth == 1 && &text[start + 1..at] == key && rest.starts_with(':') {
                        return Some(text.len() - rest[1..].trim_start().len());
                    }
                }
                _ => {}
            }
            continue;
        }
        match c {
            '"' => open = Some(at),
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// 있던 글은 그대로 두고 `add`를 끼운다. 끼운 결과가 기대한 값이 아니면 `None`이다.
fn merged(text: &str, add: &Map<String, Value>) -> Option<String> {
    let mut out = match text.trim() {
        "" => "{}\n".to_string(),
        _ => text.to_string(),
    };
    let mut want: Value = serde_json::from_str(&out).ok()?;
    want.as_object()?;
    for (key, value) in add {
        // 여는 괄호 바로 뒤에 넣는다. 있던 열쇠면 그 값의 괄호, 없으면 맨 바깥 괄호다
        let (at, depth, entry) = match (value_at(&out, key), value) {
            (None, _) => {
                want[key] = value.clone();
                let mut one = Map::new();
                one.insert(key.clone(), value.clone());
                (out.find('{')?, 1, Value::Object(one))
            }
            (Some(at), Value::Object(entries)) => {
                want[key].as_object_mut()?.extend(entries.clone());
                (at, 2, value.clone())
            }
            (Some(at), Value::Array(items)) => {
                let had = want[key].as_array_mut()?;
                had.splice(..0, items.iter().cloned());
                (at, 2, value.clone())
            }
            _ => return None,
        };
        let pretty = serde_json::to_string_pretty(&entry).ok()?;
        let inner = &pretty[1..pretty.len() - 1];
        let inner = inner
            .trim_end()
            .replace('\n', &format!("\n{}", "  ".repeat(depth - 1)));
        let rest = &out[at + 1..];
        let tail = match rest.trim_start().chars().next()? {
            '}' | ']' => format!("\n{}{}", "  ".repeat(depth - 1), rest.trim_start()),
            _ => format!(",{rest}"),
        };
        out = format!("{}{inner}{tail}", &out[..=at]);
    }
    if text.contains("\r\n") {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    (serde_json::from_str::<Value>(&out).ok()? == want).then_some(out)
}

pub fn run(ctx: &Ctx, mut parser: lexopt::Parser) -> Result<u8, CliError> {
    use lexopt::prelude::Long;
    let (mut days, mut keep, mut write) = (DAYS, Vec::new(), false);
    while let Some(arg) = parser.next()? {
        match arg {
            Long("days") => days = lexopt::ValueExt::parse(&parser.value()?)?,
            Long("keep") => keep.push(lexopt::ValueExt::string(parser.value()?)?),
            Long("write") => write = true,
            other => return Err(other.unexpected().into()),
        }
    }
    let repo = ctx.repo()?;
    let path = repo.root.join(SETTINGS);
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read?,
    };
    let broken = || {
        CliError::Usage(format!(
            "`{SETTINGS}`이 JSON 객체가 아니라 고치지 않습니다."
        ))
    };
    let now: Value = match text.trim() {
        "" => json!({}),
        _ => serde_json::from_str(&text).map_err(|_| broken())?,
    };
    now.as_object().ok_or_else(broken)?;

    let trees = GitCli::cli(repo.root.clone()).worktrees();
    let trees = trees.yes().unwrap_or_default();
    let main = trees.first().map_or(&repo.root, |t| &t.path);
    let mut roots = vec![slug(&repo.root.to_string_lossy(), '-')];
    for tree in &trees {
        roots.push(slug(&tree.path.to_string_lossy(), '-'));
        // Orca는 `<폴더>/<레포 이름>/<워크트리>`에 만든다. 지운 워크트리의 기록도 그 아래에 있다
        roots.extend(
            tree.path
                .parent()
                .filter(|p| p.file_name() == main.file_name())
                .map(|p| slug(&p.to_string_lossy(), '-')),
        );
    }
    let home = super::doctor::config_dir("CLAUDE_CONFIG_DIR", ".claude")
        .ok_or_else(|| CliError::Internal("Claude Code의 설정 폴더를 찾지 못했습니다.".into()))?;
    let since = SystemTime::now()
        .checked_sub(Duration::from_secs(u64::from(days) * 86_400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let seen = sessions(&home.join("projects"), &roots, since);
    if seen.sessions < ENOUGH || seen.listed.is_none() {
        ctx.print(
            &format!(
                "최근 {days}일의 Claude Code 세션이 {}개뿐이라 무엇을 안 쓰는지 고르지 않습니다({ENOUGH}개부터). `--days`로 기간을 늘리거나 더 쓴 뒤 다시 실행합니다.",
                seen.sessions
            ),
            json!({ "sessions": seen.sessions, "add": {} }),
        );
        return Ok(EXIT_REFUSED);
    }
    let add = unused(ctx, &seen, &keep, &now)?;
    let next = merged(&text, &add).ok_or_else(|| {
        CliError::Usage(format!(
            "`{SETTINGS}`에 있던 값의 모양이 달라 합치지 못합니다. 아무것도 바꾸지 않았습니다."
        ))
    })?;
    let used = |m: &BTreeMap<String, usize>| {
        let list: Vec<String> = m.iter().map(|(n, c)| format!("{n} {c}")).collect();
        list.join(", ")
    };
    let mut human = format!(
        "최근 {days}일의 세션 {}개에서 쓴 것(횟수)은 남깁니다.\n- 스킬·명령·하위 에이전트: {}\n- 연결: {}\n",
        seen.sessions,
        used(&seen.skills),
        used(&seen.servers)
    );
    if add.is_empty() {
        human.push_str("더 뺄 것이 없습니다.");
    } else {
        human.push_str(&format!(
            "`{SETTINGS}`에 더할 것(있던 값은 그대로 둡니다):\n{}\n남길 것은 `--keep <이름>`으로 뺍니다. 되돌리기: 위 항목을 지우거나 이 파일의 커밋을 `git revert`합니다. 새 세션부터 듣습니다.",
            serde_json::to_string_pretty(&add).unwrap_or_default()
        ));
        if write {
            fullops_store::write_atomic(&path, next.as_bytes())?;
            human.push_str("\n적었습니다. 이 파일만 따로 커밋합니다.");
        } else {
            human.push_str("\n아직 적지 않았습니다. 사용자가 동의하면 `--write`를 붙입니다.");
        }
    }
    ctx.print(
        &human,
        json!({ "sessions": seen.sessions, "skills": seen.skills, "servers": seen.servers,
            "add": add, "written": write && !add.is_empty() }),
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_keeps_every_byte_that_was_there() {
        let add = json!({ "skillOverrides": { "a": "off" }, "deniedMcpServers": [{ "serverName": "s" }] });
        let add = add.as_object().unwrap();
        let old = "{\n  \"hooks\": {\"skillOverrides\": [1]},\n  \"note\": \"\\\"skillOverrides\\\": {\",\n  \"skillOverrides\": { \"b\":\"on\" },\n  \"deniedMcpServers\": []\n}\n";
        let new = merged(old, add).unwrap();
        for part in [
            "\"hooks\": {\"skillOverrides\": [1]},",
            "\"b\":\"on\" }",
            "\"note\": \"\\\"skillOverrides\\\": {\",",
        ] {
            assert!(new.contains(part), "{new}");
        }
        let v: Value = serde_json::from_str(&new).unwrap();
        assert_eq!(v["skillOverrides"], json!({ "a": "off", "b": "on" }));
        assert_eq!(v["deniedMcpServers"], json!([{ "serverName": "s" }]));
        for empty in ["", "{}", "{\r\n}\r\n"] {
            let new = merged(empty, add).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&new).unwrap(),
                json!(add),
                "{new}"
            );
        }
        // 모양이 다르거나 JSON이 아니면 손대지 않는다
        for bad in [
            "[]",
            "{ // 주석\n}",
            "{\"skillOverrides\": 1}",
            "{\"skillOverrides\": []}",
        ] {
            assert!(merged(bad, add).is_none(), "{bad}");
        }
    }

    #[test]
    fn names_are_whole_words() {
        assert!(names_in("`docs` 스킬", "docs") && names_in("/loop 5m", "loop"));
        assert!(!names_in("`docs/design.md`와 `docs-old`", "docs") && !names_in("run", "run"));
    }
}
