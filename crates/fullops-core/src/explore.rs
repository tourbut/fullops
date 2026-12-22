//! 기록에 남겨도 되는 경로와 글의 규칙(설계 8.14절). `route`가 요청 파일과 요청 글에 쓴다.

use fancy_regex::Regex;
use std::sync::LazyLock;

fn sensitive(piece: &str) -> bool {
    // Windows는 끝의 점·공백을 뗀 이름으로 파일을 연다(`.netrc.`은 `.netrc`다). `:` 뒤는 대체 데이터 스트림이다
    let p = piece.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    if p.is_empty() || p.contains(':') {
        return true;
    }
    let stem = p.split('.').next().unwrap_or_default();
    p.starts_with(".env")
        || p.starts_with(".secret")
        || p.split(['.', '_', '-']).any(|word| word == "env")
        || [
            ".git",
            ".codex",
            ".agents",
            ".claude",
            ".grok",
            ".gemini",
            ".ssh",
            ".aws",
            ".netrc",
            "_netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            ".credentials",
            ".kube",
            ".docker",
            ".dockercfg",
            ".pgpass",
            ".htpasswd",
        ]
        .contains(&p.as_str())
        || [
            "secret",
            "secrets",
            "credential",
            "credentials",
            "kubeconfig",
        ]
        .contains(&stem)
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
            .contains(&p.strip_suffix(".pub").unwrap_or(&p))
        || [".pem", ".key", ".p12", ".pfx"]
            .iter()
            .any(|end| p.ends_with(end))
}

/// 읽고 기록해도 되는 경로인가: 레포 상대 경로이고 어느 조각도 비밀 경로 무늬에 안 걸린다.
/// 심볼릭 링크와 일반 파일 여부는 파일 시스템을 보는 쪽(명령)이 가린다.
pub fn sendable_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && path
            .split('/')
            .all(|piece| !piece.is_empty() && piece != "." && piece != ".." && !sensitive(piece))
}

static SECRET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        // 이름 뒤에 복수형이나 `_`·`-`로 이은 말(`SECRET_ACCESS_KEY`), 닫는 따옴표(JSON·YAML의 키, JSON 글 안에서는 `\"`)가 올 수 있다
        r"(?i:API[_-]?KEY|ACCESS[_-]?KEY|PRIVATE[_-]?KEY|CLIENT-KEY-DATA|SECRET|PASSWORD|PASSWD|PASSPHRASE|TOKEN|CREDENTIAL)",
        r#"(?:s|S|[_-][\w-]*)?(?:\\*["'])?\s*[:=]\s*\S"#,
        r"|-----BEGIN[^\n]*PRIVATE KEY-----",
        r"|sk-[A-Za-z0-9_-]{12,}",
        // GitHub·Slack 토큰, AWS 접근 키 ID, JWT
        r"|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}",
        r"|AKIA[0-9A-Z]{16}|eyJ[\w-]{8,}\.[\w-]{8,}\.",
        // 주소에 든 `사용자:비밀번호@`, netrc의 `login … password …`, `Bearer <토큰>`
        r"|://[^/\s:@]+:[^/\s@]+@",
        r"|(?i:login\s+\S+\s+password\s+\S|bearer\s+[\w.~+/-]{12,})",
    ))
    .ok()
});

/// 기록에 남겨도 되는 글인가: 비밀값 무늬가 없다. 판정하지 못하면 남기지 않는 쪽이다.
pub fn sendable_text(text: &str) -> bool {
    SECRET
        .as_ref()
        .is_some_and(|re| matches!(re.is_match(text), Ok(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 설계 8.14절 "기록에 남겨도 되는 경로와 글"의 표
    #[test]
    fn path_and_text_rules_follow_the_design_table() {
        for path in [
            ".env",
            "app/.env.local",
            ".secrets/x",
            "config/prod.env",
            "env.py",
            "a/my_env-1.txt",
            ".git/config",
            ".claude/settings.json",
            "home/.SSH/known_hosts",
            "secret.yaml",
            "x/Credentials",
            "id_rsa",
            "keys/id_ed25519.pub",
            "a.pem",
            "tls/server.KEY",
            "b.p12",
            "../x",
            "a//b",
            "a\\b",
            "",
            // R2-2: Windows가 같은 파일로 여는 이름(끝의 점·공백, 대체 데이터 스트림)
            ".netrc.",
            "id_rsa. ",
            ".env::$DATA",
            "docs/a.md:stream",
            "a/ /b",
            // R2-3: 자격 증명 파일
            ".git-credentials",
            "home/.credentials",
            "_netrc",
            "deploy/kubeconfig",
            "kubeconfig.yaml",
            ".kube/config",
            ".docker/config.json",
            ".pgpass",
        ] {
            assert!(!sendable_path(path), "{path}");
        }
        for path in [
            "src/environment.rs",
            ".github/workflows/ci.yml",
            ".gitignore",
            "docs/secretary.md",
            "src/pay/retry.rs",
            ".fullops/guide/project.md",
            "keys/id_rsa_notes.md",
        ] {
            assert!(sendable_path(path), "{path}");
        }
        for text in [
            "API_KEY=abc",
            "api-key : x",
            "ApiKey= 1",
            "my secret: yes",
            "PASSWORD =\thunter2",
            "token:abc",
            "-----BEGIN RSA PRIVATE KEY-----",
            "key sk-abcDEF123456_-x",
            // R2-3: 따옴표로 닫은 키, 접미사가 붙은 이름, 토큰, 주소의 비밀번호
            r#"{"password": "x"}"#,
            r#"{\"password\": \"x\"}"#,
            "'token' : x",
            "AWS_SECRET_ACCESS_KEY=abc",
            "def f(secret_access_key=\"x\")",
            "aws_access_key_id = abc",
            "secrets:\n  db: x",
            "db_passwd=x",
            "private_key: x",
            "client-key-data: LS0t",
            "credentials = x",
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "github_pat_abcdefghijklmnopqrstuv",
            "xoxb-1234567890-abc",
            "id AKIAIOSFODNN7EXAMPLE",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.sig",
            "postgres://admin:hunter2@db.internal/prod",
            "machine a.example login bob password hunter2",
            "Authorization: Bearer abcdefghijkl",
        ] {
            assert!(!sendable_text(text), "{text}");
        }
        for text in [
            "",
            "tokens are counted",
            "the secret is safe",
            "sk-short",
            "SK-ABCDEFGHIJKLMNOP",
            "-----BEGIN CERTIFICATE-----",
            "password\n\nnext",
            "tokenizer = make()",
            "secretary: kim",
            "https://example.com:8080/a@b",
            "git@github.com:org/repo.git",
            "ghp_short",
            "the bearer of news",
        ] {
            assert!(sendable_text(text), "{text}");
        }
    }
}
