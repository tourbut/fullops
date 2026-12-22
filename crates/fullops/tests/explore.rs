//! 탐색(묶음 J)의 통합 시험: `scenarios/p*.toml`을 `rs` 구동기로 돌리고, 시나리오 형식으로 적지 못하는 것
//! (파일 내용, fake-curl이 불리지 않은 것, 동시 실행)을
//! 같은 임시 레포에서 이어서 본다. 실제 네트워크로 나가지 않는다(가짜 curl이 PATH 맨 앞에 있다).
//! 끝의 r2_* 시험은 결과와 바깥 프로세스로 나가는 것(경로·글 규칙, route의 요청 파일, git 인자, PATH)의 회귀 시험이다.

use fullops_testkit::driver::mismatches;
use fullops_testkit::{Driver, Run, Sandbox, Setup, scenario};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// 시나리오를 끝까지 돌리고 구동기를 돌려준다. `pending` 단계는 건너뛴다.
fn play(name: &str) -> Driver {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scenarios")
        .join(format!("{name}.toml"));
    let scenario = scenario::load(&path).unwrap();
    let mut driver = Driver::new(&scenario.setup);
    for (n, step) in scenario.steps.iter().enumerate() {
        if step.pending.is_some() {
            continue;
        }
        let result = driver
            .step(step)
            .unwrap_or_else(|e| panic!("{name} {}단계: {e}", n + 1));
        let diff = step
            .expect
            .as_ref()
            .map(|expect| mismatches(expect, &result))
            .unwrap_or_default();
        assert!(
            diff.is_empty(),
            "{name} {}단계({}): {}\n출력: {}",
            n + 1,
            step.act,
            diff.join(", "),
            result.output
        );
    }
    driver
}

/// 탐색 결과의 자리: Git 공용 디렉터리(모든 워크트리가 함께 본다). lead가 원본 체크아웃이다.
fn explore(driver: &Driver) -> PathBuf {
    driver.sb.path("lead").join(".git/fullops/explore")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(
        &std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .unwrap()
}

fn cli(driver: &Driver, args: &[&str]) -> Run {
    driver.sb.cli(&driver.sb.path("lead"), args)
}

/// 옛 판의 키가 남은 온라인 환경(2.9.x까지는 이 환경에서 네트워크를 불렀다).
const ONLINE: [(&str, &str); 2] = [
    ("FULLOPS_OFFLINE", "0"),
    ("TYPESAFE_API_KEY", "scenario-key"),
];

#[test]
fn p2_results_live_in_the_shared_dir_and_stay_out_of_the_tree() {
    let d = play("p2");
    let lead = d.sb.path("lead");
    // 탐색 결과는 Git 공용 디렉터리에 있다. 커밋되는 폴더에는 생기지 않고 준비 커밋에도 들지 않는다
    for who in ["lead", "dev"] {
        let old = d.sb.path(who).join(".fullops/docs/evaluations/jev");
        assert!(!old.exists(), "{}", old.display());
    }
    assert!(!d.sb.git_ok(&lead, &["ls-files"]).contains("PAY-12-"));
    let names = ["find", "documents-find"];
    for name in names {
        assert!(explore(&d).join(format!("PAY-12-{name}.json")).is_file());
    }
    // 진행 체크와 front matter만 고친 뒤의 find는 있던 결과를 냈다(history가 없다)
    assert!(!explore(&d).join("history").exists());
    // 탐색 결과는 본문 없이 경로·요약·지문만 담는다
    let find = read(&explore(&d).join("PAY-12-find.json"));
    assert_eq!(find["v"], 2);
    assert_eq!(
        find["seed_paths"],
        json!(["docs/pay.md", "src/pay/card.rs", "src/pay/retry.rs"])
    );
    assert!(!find.to_string().contains("중복 클릭"));
}

#[test]
fn p7_find_is_local_even_with_an_old_key_in_the_environment() {
    let d = play("p7");
    let find = read(&explore(&d).join("PAY-12-find.json"));
    let candidates = find["candidates"].as_array().unwrap();
    assert!(!candidates.is_empty() && candidates.iter().all(|c| c["basis"] == "local"));
    // 파일 머리 설명이 요약이 되고, 경로에 과제의 낱말이 없는 파일도 요약으로 후보가 된다
    let gate = candidates.iter().find(|c| c["path"] == "src/pay/gate.rs");
    assert_eq!(
        gate.map(|c| &c["summary"]),
        Some(&json!("retry 버튼의 연타를 세는 문지기."))
    );
    assert!(d.sb.curl_calls().is_empty());
}

#[test]
fn p8_secret_files_stay_out_of_the_map_and_results() {
    let d = play("p8");
    let dir = explore(&d);
    let (code, documents) = (
        read(&dir.join("PAY-12-find.json")),
        read(&dir.join("PAY-12-documents-find.json")),
    );
    // 지도: 코드는 README.md·docs/pay.md·src/empty.txt(빈 파일이라 제외)·src/pay/* 가운데 읽을 수 있는 것
    assert_eq!(code["files"], 4, "{code}");
    assert_eq!(documents["files"], 9, "{documents}");
    for result in [&code, &documents] {
        let text = result.to_string();
        for word in ["hunter2", "prod.env", "secrets.yaml", "blob.rs", "link.rs"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
    }
    assert!(!code.to_string().contains(".env"));
    // 비밀값 무늬가 든 파일은 경로만 후보가 될 수 있다
    let mut candidates = code["candidates"].as_array().unwrap().iter();
    assert!(
        candidates
            .clone()
            .any(|c| c["path"] == "src/pay/retry.rs" && c["basis"] == "local")
    );
    let keys = candidates.find(|c| c["path"] == "src/keys.rs");
    assert!(keys.is_none_or(|c| c["summary"] == ""), "{keys:?}");
    // 색인에도 비밀 파일의 요약이 없다
    let index =
        std::fs::read_to_string(d.sb.path("lead").join(".git/fullops/search/code.json")).unwrap();
    assert!(!index.contains("hunter2") && !index.contains("\"path\": \".env\""));
    let keys = read(Path::new(
        &d.sb.path("lead").join(".git/fullops/search/code.json"),
    ));
    let keys = keys["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "src/keys.rs")
        .unwrap();
    assert_eq!(
        (&keys["searchable"], &keys["definitions"]),
        (&json!(false), &json!([]))
    );
}

#[test]
fn p11_index_handles_concurrent_runs() {
    // 색인과 결과를 지우고 두 find를 동시에 돌린다. 둘 다 같은 결과이고 색인이 온전하다
    let d = play("p11");
    let lead = d.sb.path("lead");
    let index = lead.join(".git/fullops/search/code.json");
    let before = read(&index);
    std::fs::remove_file(&index).unwrap();
    std::fs::remove_file(explore(&d).join("PAY-12-find.json")).unwrap();
    let find = ["find", "PAY-12", "--role", "dev", "--json"];
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| cli(&d, &find));
        let b = scope.spawn(|| cli(&d, &find));
        (a.join().unwrap(), b.join().unwrap())
    });
    let result = |run: &Run| -> Value {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let mut out: Value = serde_json::from_str(&run.stdout).unwrap();
        // 먼저 끝난 쪽의 결과를 다른 쪽이 다시 낼 수 있다
        out["result"]["created_at"] = Value::Null;
        out["result"].take()
    };
    assert_eq!(result(&a), result(&b));
    assert_eq!(read(&index), before);
    // 색인은 바뀐 파일의 새 blob을 담는다
    let retry = before["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "src/pay/retry.rs")
        .unwrap();
    assert_eq!(
        retry["blob"],
        d.sb.git_ok(&lead, &["rev-parse", "HEAD:src/pay/retry.rs"])
    );
}

#[test]
fn p13_stale_results_are_neither_reused_nor_overwritten_silently() {
    let d = play("p13");
    let dir = explore(&d);
    let history = || dir.join("history").read_dir().unwrap().count();
    // --force가 이전 결과를 남겼다
    assert_eq!(history(), 1);
    // 같은 입력으로 다시: 있던 결과를 낸다
    let find = ["find", "PAY-12", "--role", "dev", "--json"];
    let run = cli(&d, &find);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!((run.code, &out["reused"]), (Some(0), &json!(true)));
    // 옛 형식의 파일(2.9.x의 v 1)은 없는 것으로 보고 --force 없이 history로 옮긴 뒤 새로 만든다
    let file = dir.join("PAY-12-find.json");
    let mut old = read(&file);
    old["v"] = json!(1);
    old["input_sha256"] = json!("2.9.x");
    old["semantic"] = json!(true);
    std::fs::write(&file, old.to_string()).unwrap();
    let run = cli(&d, &find);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(read(&file)["v"], 2);
    assert_eq!(history(), 2);
}

// ── R2: 비밀값과 바깥 프로세스(결과, git, PATH) ─────────────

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

// R2-3: 흔한 비밀 꼴(따옴표 키, 접미사가 붙은 이름, 토큰, 주소의 비밀번호)은 find의 출력과 색인에 나오지 않는다
#[test]
fn r2_common_secret_shapes_never_reach_the_output() {
    let sb = outbound_repo();
    let lead = sb.path("lead");
    sb.write(
        &lead.join(".netrc"),
        "machine api.example.com login bob password NETRC-SECRET-1\n",
    );
    sb.write(&lead.join("id_rsa"), "IDRSA-SECRET-2 not a pem\n");
    sb.write(
        &lead.join("deploy/kubeconfig"),
        "users:\n- name: admin\n  user:\n    client-key-data: KUBE-SECRET-3LS0tLS1CRUdJTiBSU0Eg\n",
    );
    sb.write(
        &lead.join("config/settings.json"),
        "{\n  \"db\": {\n    \"password\": \"JSON-SECRET-4\"\n  }\n}\n",
    );
    sb.write(
        &lead.join("deploy/aws.sh"),
        "export AWS_SECRET_ACCESS_KEY=AWS-SECRET-5wJalrXUtnFEMI\n",
    );
    sb.write(
        &lead.join(".git-credentials"),
        "https://bob:GITCRED-SECRET-6@github.com\n",
    );
    sb.write(
        &lead.join("src/pay/aws.py"),
        "# retry client. ghp_FINDHEADERSECRETabcdefghijklmnopqrstuvwx\ndef retry_client(secret_access_key=\"FIND-DEF-SECRET-7\"):\n    pass\n",
    );
    sb.write(
        &lead.join("docs/db.md"),
        "# DB\n\nDATABASE_URL=postgres://admin:URL-SECRET-8@db.internal/prod\n",
    );
    sb.write(
        &lead.join("docs/netrc-notes.txt"),
        "machine api.example.com login bob password NETRC-SECRET-9\n",
    );
    sb.write(
        &lead.join("keys/id_ed25519.pub"),
        "ssh-ed25519 SHORTNAME-SECRET-10\n",
    );
    commit_all(&sb);
    write_inbox(&sb);
    let secrets = [
        "NETRC-SECRET-1",
        "IDRSA-SECRET-2",
        "KUBE-SECRET-3",
        "JSON-SECRET-4",
        "AWS-SECRET-5",
        "GITCRED-SECRET-6",
        "FIND-DEF-SECRET-7",
        "ghp_FINDHEADERSECRET",
        "URL-SECRET-8",
        "NETRC-SECRET-9",
        "SHORTNAME-SECRET-10",
    ];
    let leaked = |text: &str| -> Vec<&str> {
        let found = secrets.iter().filter(|s| text.contains(**s));
        found.copied().collect()
    };

    // 머리 주석과 정의 줄에 비밀이 든 파일은 경로만 나온다
    let args = ["find", "PAY-12", "--role", "dev", "--json"];
    let run = sb.fullops(&lead, &args, &ONLINE, b"");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(leaked(&run.stdout), Vec::<&str>::new());
    assert!(run.stdout.contains("src/pay/retry.rs"));
    let index = std::fs::read_to_string(lead.join(".git/fullops/search/code.json")).unwrap();
    assert_eq!(leaked(&index), Vec::<&str>::new());
}

// R2-2·R2-4: route의 요청 파일은 탐색과 같은 경로 규칙을 거친 레포 안의 파일만 읽는다.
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

// 2.10.0: 2.9.x가 남긴 Jev의 설정·기록·키가 있어도 그대로 읽히고, 어느 명령도 네트워크를 부르지 않는다
#[test]
fn leftovers_of_jev_are_read_and_never_called() {
    let sb = outbound_repo();
    let lead = sb.path("lead");
    let toml = lead.join(".fullops/fullops.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, format!("{text}\n[jev]\nenabled = true\n")).unwrap();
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
    ok(&["find", "PAY-12", "--role", "dev"]);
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
    let path = std::env::join_paths([PathBuf::from("."), sb.bin_dir.clone(), real_git]).unwrap();
    // `Sandbox::fullops`는 상대 PATH를 절대 경로로 바꾸므로 명령을 직접 만든다
    let mut cmd = sb.command(fullops_testkit::bin("fullops"), &lead);
    cmd.args(["find", "PAY-12", "--role", "dev", "--json"])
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
