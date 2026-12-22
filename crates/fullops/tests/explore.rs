//! 바깥 프로세스로 나가는 것(route의 요청 파일, git 인자, PATH)과 옛 Jev 설정의 회귀 시험이다.
//! 실제 네트워크로 나가지 않는다(가짜 curl이 PATH 맨 앞에 있다).

use fullops_testkit::{Sandbox, Setup};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn read(path: &Path) -> Value {
    serde_json::from_slice(
        &std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .unwrap()
}

/// 옛 판의 키가 남은 온라인 환경(2.9.x까지는 이 환경에서 네트워크를 불렀다).
const ONLINE: [(&str, &str); 2] = [
    ("FULLOPS_OFFLINE", "0"),
    ("TYPESAFE_API_KEY", "scenario-key"),
];

/// 필수 문서 여섯과 코드 하나가 있는 레포. 가짜 curl이 PATH 맨 앞에 있다.
fn outbound_repo() -> Sandbox {
    let sb = Sandbox::with(&Setup::default());
    sb.install_fakes(&["curl"]);
    let lead = sb.path("lead");
    for doc in [
        "FULLOPS.md",
        "project.md",
        "rules/common/README.md",
        "rules/common/coding-style.md",
        "rules/common/security.md",
        "rules/common/testing.md",
    ] {
        let path = lead.join(".fullops").join(doc);
        sb.write(&path, &format!("# {doc}\n\n공통 기준 문서.\n"));
    }
    sb.write(
        &lead.join("src/pay/retry.rs"),
        "pub fn retry(order: u32) -> u32 {\n    order\n}\n",
    );
    sb
}

fn commit_all(sb: &Sandbox) {
    let lead = sb.path("lead");
    sb.git_ok(&lead, &["add", "-A", "-f", "--", "."]);
    sb.git_ok(&lead, &["commit", "-q", "-m", "시험 파일"]);
}

fn write_inbox(sb: &Sandbox) {
    let front = "---\nid: handover-dev\ntitle: PAY-12 — 결제 재시도\nstatus: draft\nkey: PAY-12\nrole: dev\ngoal: 결제 재시도\nround: 0\n---\n";
    sb.write(
        &sb.path("lead").join(".fullops/inbox/to_dev.md"),
        &format!(
            "{front}# PAY-12 — 결제 재시도\n\n`retry`의 중복 클릭을 막는다.\n\n## 완료 보고\n\n"
        ),
    );
}

/// Windows의 8.3 짧은 이름. 볼륨이 짧은 이름을 만들지 않으면 `None`이다.
#[cfg(windows)]
fn short_name(file: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/C for %I in (\"{}\") do @echo %~nxsI",
            file.display()
        ))
        .output()
        .ok()?;
    let short = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let long = file.file_name()?.to_string_lossy().into_owned();
    (!short.is_empty() && !short.eq_ignore_ascii_case(&long)).then_some(short)
}

#[cfg(not(windows))]
fn short_name(_: &Path) -> Option<String> {
    None
}

// R2-2·R2-4: route의 요청 파일은 경로 규칙을 거친 레포 안의 파일만 읽는다.
// 같은 파일을 여는 다른 이름(끝의 점, 대소문자, `::$DATA`, 8.3 짧은 이름)으로도 비밀 파일은 읽지 않는다
#[test]
fn r2_route_reads_request_files_only_inside_the_repo() {
    let sb = outbound_repo();
    let lead = sb.path("lead");
    sb.write(
        &lead.join("docs/request.md"),
        "결제 재시도 버튼의 중복 클릭을 막는다.\n",
    );
    sb.write(&lead.join("config/prod.env"), "DB=ROUTE-SECRET-2\n");
    for file in [
        ".netrc",
        "id_rsa",
        ".git-credentials",
        "deploy/kubeconfig",
        "keys/id_ed25519.pub",
    ] {
        sb.write(&lead.join(file), "ROUTE-SECRET-3\n");
    }
    commit_all(&sb);
    let outside = sb.root.join("outside-secret.txt");
    sb.write(
        &outside,
        "DATABASE_URL=postgres://admin:ROUTE-SECRET-1@db.internal/prod\n",
    );
    let outside = outside.to_string_lossy().into_owned();
    // 짧은 이름은 글자만으로는 비밀 경로가 아니다. 실제 이름으로 다시 봐야 걸린다
    let short = short_name(&lead.join("keys/id_ed25519.pub")).map(|name| format!("keys/{name}"));

    let aliases = [
        ".netrc.",
        "id_rsa.",
        "id_rsa ",
        ".NETRC",
        ".netrc::$DATA",
        ".git-credentials",
        "deploy/kubeconfig",
    ];
    let aliases = aliases.into_iter().chain(short.as_deref());
    for (file, why) in [
        (outside.as_str(), "outside repo"),
        ("../outside-secret.txt", "outside repo"),
        ("config/prod.env", "sensitive path"),
        ("docs/none.md", "not a file"),
    ]
    .into_iter()
    .chain(aliases.map(|file| (file, "sensitive path")))
    {
        let args = ["route", "PAY-13", "--request-file", file];
        let run = sb.fullops(&lead, &args, &ONLINE, b"");
        assert_eq!(run.code, Some(1), "{file}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{file}: {}", run.stderr);
    }
    assert!(!lead.join(".fullops/tasks/PAY-13/route.json").exists());

    // 레포 안의 파일은 읽는다
    let args = ["route", "PAY-13", "--request-file", "./docs/request.md"];
    let run = sb.fullops(&lead, &args, &ONLINE, b"");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let route = read(&lead.join(".fullops/tasks/PAY-13/route.json"));
    assert_eq!(route["request_file"], "docs/request.md");
}

// 2.10.0: 2.9.x가 남긴 Jev의 설정·기록·키와 없어진 `find`의 설정이 있어도 그대로 읽히고, 어느 명령도 네트워크를 부르지 않는다
#[test]
fn leftovers_of_jev_are_read_and_never_called() {
    let sb = outbound_repo();
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[jev]\nenabled = true\n\n[find]\nlimit = 5\n"),
    )
    .unwrap();
    let env_file = "TYPESAFE_API_KEY=old-file-key\n";
    sb.write(&lead.join(".fullops/.env"), env_file);
    let old = json!({
        "v": 1, "key": "PAY-12", "class": "direct", "role": "dev", "deliverables": [], "origin": "user",
        "decided_by": "jev", "reason": "", "request_file": null, "request_sha256": null,
        "probabilities": { "scope": 0.91, "role": 0.77 },
        "thresholds": { "scope": 0.8, "role": 0.6, "deliverable": 0.5 },
        "tuples": {}, "created_at": 1794500000, "history": []
    });
    let record = lead.join(".fullops/tasks/PAY-12/route.json");
    sb.write(&record, &old.to_string());
    commit_all(&sb);
    write_inbox(&sb);
    let ok = |args: &[&str]| {
        let run = sb.fullops(&lead, args, &ONLINE, b"");
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        run
    };
    let shown = ok(&["route", "PAY-12", "--request", "결제 재시도", "--json"]);
    assert!(shown.stdout.contains("0.91"), "{}", shown.stdout);
    // 다시 분류해도 옛 기록은 history에 그대로 남는다
    ok(&["route", "PAY-12", "--force", "--request", "결제 재시도"]);
    let now = read(&record);
    assert_eq!(now["decided_by"], "fallback");
    assert!(now.get("probabilities").is_none());
    assert_eq!(now["history"][0]["thresholds"], old["thresholds"]);
    ok(&["status"]);
    assert!(sb.curl_calls().is_empty());
    let kept = std::fs::read_to_string(lead.join(".fullops/.env")).unwrap();
    assert_eq!(kept, env_file);
}

// R2-7: PATH에 상대 항목(`.`)이 있어도 레포에 놓인 git은 돌지 않는다
#[test]
fn r2_relative_path_entries_never_run_planted_executables() {
    let sb = outbound_repo();
    let lead = sb.path("lead");
    commit_all(&sb);
    write_inbox(&sb);
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let real_git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .find(|dir| dir.is_absolute() && dir.join(exe("git")).is_file())
        .expect("PATH에 git이 있다");
    // 심은 실행 파일은 불리면 fake-host의 호출 기록에 남는다
    std::fs::copy(fullops_testkit::bin("fake-host"), lead.join(exe("git"))).unwrap();
    // lint는 깨끗한 작업 트리를 요구한다. 심은 파일만 무시 목록에 넣는다
    sb.write(&lead.join(".git/info/exclude"), &exe("git"));
    let path = std::env::join_paths([PathBuf::from("."), sb.bin_dir.clone(), real_git]).unwrap();
    // `Sandbox::fullops`는 상대 PATH를 절대 경로로 바꾸므로 명령을 직접 만든다
    let mut cmd = sb.command(fullops_testkit::bin("fullops"), &lead);
    cmd.args(["lint", "--from", "HEAD", "--json"])
        .envs(ONLINE)
        .env("PATH", path);
    let run = sb.run(cmd, b"");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(sb.host_calls().is_empty(), "{:?}", sb.host_calls());
}

// R2-1: 커밋된 fullops.toml의 원격·기본 브랜치가 git의 옵션이 되지 않는다. 그런 설정은 정책 오류다
#[test]
fn r2_config_values_never_become_git_options() {
    let (remote, base) = ("remote = \"origin\"", "base = \"main\"");
    for (name, good, evil) in [
        (
            "[git].remote",
            remote,
            "remote = \"--upload-pack=touch r2-marker\"",
        ),
        (
            "[git].base",
            base,
            "base = \"--upload-pack=touch r2-marker\"",
        ),
        (
            "[git].remote",
            remote,
            "remote = \"ext::sh -c touch% r2-marker\"",
        ),
        ("[git].remote", remote, "remote = \"../planted.git\""),
    ] {
        let sb = outbound_repo();
        let lead = sb.path("lead");
        let toml = lead.join(".fullops/fullops.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        assert!(text.contains(good), "{text}");
        std::fs::write(&toml, text.replace(good, evil)).unwrap();
        commit_all(&sb);
        // status는 정책 오류에서도 돌지만 fetch하지 않는다
        let run = sb.cli(&lead, &["status", "--fetch"]);
        assert_eq!(run.code, Some(0), "{evil}: {}", run.stderr);
        // 설정을 쓰는 명령은 종료 코드 2로 거절하고 어느 값인지 알린다
        let run = sb.cli(&lead, &["route", "PAY-1", "--request", "결제 재시도"]);
        assert_eq!(run.code, Some(2), "{evil}: {}", run.stderr);
        assert!(run.stderr.contains(name), "{evil}: {}", run.stderr);
        assert!(!lead.join("r2-marker").exists() && !lead.join("main").exists());
    }
}
