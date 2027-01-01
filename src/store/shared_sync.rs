use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const MAX_SHARED_JSON_BYTES: usize = 20 * 1024 * 1024; // 20 MB 안전 상한
const CURL_TIMEOUT_SECS: &str = "15";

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
