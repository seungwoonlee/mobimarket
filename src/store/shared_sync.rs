use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const MAX_SHARED_JSON_BYTES: usize = 20 * 1024 * 1024; // 20 MB 안전 상한
const CURL_TIMEOUT_SECS: &str = "15";
const GH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

fn validate_http_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("공유 시세 URL이 비어 있습니다.".to_string());
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(format!("허용되지 않는 URL 스킴입니다: {}", trimmed));
    }
    Ok(())
}

fn preview_text(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let preview: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", preview)
    } else {
        preview
    }
}

/// OS 내장 curl로 원격 공유 시세 JSON을 내려받는다 (Zero-Dependency 유지).
pub async fn fetch_shared_market_json(url: &str) -> Result<String, String> {
    validate_http_url(url)?;
    let url = url.trim().to_string();

    tokio::task::spawn_blocking(move || {
        let bin = if cfg!(windows) { "curl.exe" } else { "curl" };
        let mut cmd = Command::new(bin);
        cmd.args([
            "-fsSL",
            "--max-time",
            CURL_TIMEOUT_SECS,
            "--max-filesize",
            &MAX_SHARED_JSON_BYTES.to_string(),
            "--",
            &url,
        ]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let output = cmd
            .output()
            .map_err(|e| format!("{} 실행 실패: {}", bin, e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "공유 시세 다운로드 실패 ({}): {}",
                output.status,
                preview_text(stderr.trim(), 200)
            ));
        }

        if output.stdout.len() > MAX_SHARED_JSON_BYTES {
            return Err(format!(
                "공유 시세 응답이 크기 한도(20 MB)를 초과했습니다 ({} bytes)",
                output.stdout.len()
            ));
        }

        String::from_utf8(output.stdout)
            .map_err(|e| format!("공유 시세 응답 UTF-8 디코딩 실패: {}", e))
    })
    .await
    .map_err(|e| format!("공유 시세 다운로드 태스크 오류: {}", e))?
}

/// GitHub에 있는 공유 파일. `sha`는 올릴 때 그 사이 다른 변경이 없었는지 확인하는 데 쓴다
pub struct ServerFile {
    pub json: String,
    pub sha: String,
}

/// 저장소 주인 계정으로 gh에 로그인된 PC인지 (동기화 버튼 표시용). 설정 파일만 읽어 네트워크를 쓰지 않는다.
/// 실제 권한은 올릴 때 GitHub가 확인하므로, 이 값을 속여도 서버는 바꿀 수 없다
pub async fn is_owner_pc() -> bool {
    let owner = crate::config::SHARED_REPO.split('/').next().unwrap_or_default();
    let args = ["config", "get", "user", "-h", "github.com"];
    run_gh(args.iter().map(|a| a.to_string()).collect(), None).await.is_ok_and(|user| user.trim() == owner)
}

/// 이 PC의 GitHub CLI(gh) 로그인으로 저장소에 쓸 수 있는지 확인한다. 앱에는 토큰을 넣지 않는다
pub async fn can_upload() -> bool {
    let path = format!("repos/{}", crate::config::SHARED_REPO);
    matches!(run_gh(vec!["api".into(), path, "--jq".into(), ".permissions.push".into()], None).await, Ok(out) if out.trim() == "true")
}

/// 배포가 늦을 수 있는 Pages 대신 저장소의 최신 파일을 읽는다
pub async fn fetch_server_file() -> Result<ServerFile, String> {
    let repo = crate::config::SHARED_REPO;
    let path = format!("repos/{repo}/contents/{}", crate::config::SHARED_FILE);
    let sha = run_gh(vec!["api".into(), path, "--jq".into(), ".sha".into()], None).await?.trim().to_string();
    let blob = format!("repos/{repo}/git/blobs/{sha}");
    let json = run_gh(
        vec!["api".into(), blob, "-H".into(), "Accept: application/vnd.github.raw+json".into()],
        None,
    )
    .await?;
    Ok(ServerFile { json, sha })
}

/// 공유 파일을 커밋한다. 읽은 뒤 서버 파일이 바뀌었으면 GitHub가 거절하므로 남의 기록을 덮어쓰지 않는다
pub async fn upload_server_file(json: &str, sha: &str) -> Result<(), String> {
    if json.len() > MAX_SHARED_JSON_BYTES {
        return Err("공유 자료가 20 MB를 넘어 올리지 않았습니다. 올리면 다른 사용자가 받을 수 없습니다.".to_string());
    }
    let body = serde_json::json!({
        "message": format!("data: 공유 시세 업데이트 ({})", chrono::Local::now().format("%Y-%m-%d %H:%M")),
        "content": crate::cli::client::encode_base64(json.as_bytes()),
        "sha": sha,
    })
    .to_string();
    let path = format!("repos/{}/contents/{}", crate::config::SHARED_REPO, crate::config::SHARED_FILE);
    let args = ["api", "-X", "PUT", &path, "--input", "-", "--jq", ".commit.sha"];
    run_gh(args.iter().map(|a| a.to_string()).collect(), Some(body)).await.map(|_| ())
}

async fn run_gh(args: Vec<String>, stdin: Option<String>) -> Result<String, String> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let mut cmd = tokio::process::Command::new("gh");
    cmd.args(&args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let run = async move {
        let mut child = cmd.spawn()?;
        if let (Some(body), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(body.as_bytes()).await?;
        }
        child.wait_with_output().await
    };
    let output = tokio::time::timeout(GH_TIMEOUT, run)
        .await
        .map_err(|_| format!("GitHub 응답 시간 초과({}초)", GH_TIMEOUT.as_secs()))?
        .map_err(|e| format!("GitHub CLI(gh) 실행 실패: {e}"))?;
    if !output.status.success() {
        return Err(format!("GitHub 요청 실패: {}", preview_text(String::from_utf8_lossy(&output.stderr).trim(), 200)));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("GitHub 응답 디코딩 실패: {e}"))
}
