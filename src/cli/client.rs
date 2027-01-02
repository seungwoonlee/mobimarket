use crate::cli::models::*;
use crate::config::CLI_PATH;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const CLI_TIMEOUT: Duration = Duration::from_secs(30);
const TASKLIST_TIMEOUT: Duration = Duration::from_secs(3);
const ERROR_PREVIEW_CHARS: usize = 200;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 표준 Base64 인코더 (Zero-Dependency 유지용)
pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Windows 레거시 콘솔 코드페이지(CP949) 손실 방지를 위해 비ASCII 본문을 `base64:<UTF-8>` 형태로 변환
pub fn encode_cli_body_if_non_ascii(body: &str) -> String {
    if body.is_ascii() {
        body.to_string()
    } else {
        format!("base64:{}", encode_base64(body.as_bytes()))
    }
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let preview: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}... (전체 길이: {})", preview, s.len())
    } else {
        preview
    }
}

/// 마비노기 모바일 게임 프로세스(MabinogiMobile.exe) 실행 여부 확인 (창 팝업 없음, 타임아웃 방어)
pub fn is_game_process_running() -> bool {
    #[cfg(windows)]
    {
        use std::io::Read;
        use std::os::windows::process::CommandExt;
        use std::time::Instant;

        let mut child = match std::process::Command::new("tasklist")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/FI", "IMAGENAME eq MabinogiMobile.exe", "/NH"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return false,
        };

        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    let mut buf = Vec::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        let _ = stdout.read_to_end(&mut buf);
                    }
                    let stdout = String::from_utf8_lossy(&buf);
                    return stdout.contains("MabinogiMobile.exe");
                }
                Ok(None) => {
                    if start.elapsed() >= TASKLIST_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 게임이 정상 종료 코드로 돌려주는 호가 조회 거절 응답을 안내문으로 바꾼다
fn price_detail_error(stdout: &str) -> Option<String> {
    let body: serde_json::Value = serde_json::from_str(stdout).ok()?;
    let code = body.get("error")?.as_str()?;
    let text = match code {
        "not_found" => "거래소에서 이 품목을 찾지 못했습니다.",
        "ambiguous_item" => "같은 이름의 품목이 여러 등급이라 호가를 하나로 정할 수 없습니다.",
        "rate_limited" => "호가 조회가 잠시 제한됐습니다. 잠시 후 새로고침해 주세요.",
        "market_locked" => "이 캐릭터는 아직 거래소를 이용할 수 없습니다.",
        _ => "거래소가 응답하지 않습니다. 잠시 후 새로고침해 주세요.",
    };
    Some(format!("{text} ({code})"))
}

/// 호가 조회 제한(1초당 1회)에 여유를 둔 간격
pub const PRICE_DETAIL_MIN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(1100);

/// 받아 둔 제작 목록을 다시 쓰는 시간
const CRAFTABLE_ITEMS_TTL: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Default)]
pub struct CliClient {
    cli_path: String,
    /// 마지막 호가 조회 시각 (1초당 1회 제한을 여러 호출자가 함께 지킨다)
    last_price_detail: tokio::sync::Mutex<Option<tokio::time::Instant>>,
    /// 수집과 화면 새로고침이 함께 쓰는 제작 목록
    craftable_items: tokio::sync::Mutex<Option<(tokio::time::Instant, CraftableItemsResponse)>>,
}

impl CliClient {
    pub fn new() -> Self {
        let cli_path = std::env::var("MOBIMARKET_CLI_PATH")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| CLI_PATH.to_string());
        Self {
            cli_path,
            last_price_detail: tokio::sync::Mutex::new(None),
            craftable_items: tokio::sync::Mutex::new(None),
        }
    }

    /// 콘솔 창 없이 백그라운드에서 실행되며 타임아웃 시 종료되는 Command 생성
    fn build_cmd(&self) -> Command {
        let mut cmd = Command::new(&self.cli_path);
        cmd.kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }

    /// 공용 CLI 실행 헬퍼 (타임아웃 + 종료 코드 + stderr 검사)
    async fn run_cli_stdout(&self, args: &[&str], op_name: &str) -> Result<String, String> {
        let mut cmd = self.build_cmd();
        cmd.args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = tokio::time::timeout(CLI_TIMEOUT, cmd.output())
            .await
            .map_err(|_| format!("{} CLI 응답 시간 초과({}초)", op_name, CLI_TIMEOUT.as_secs()))?
            .map_err(|e| format!("{} CLI 실행 실패: {}", op_name, e))?;

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "{} 에러 종료({:?}): {}",
                op_name,
                output.status.code(),
                stderr.trim()
            ));
        }

        Ok(stdout)
    }

    /// 게임 CLI status 확인 (pipe connected 여부)
    pub async fn check_status(&self) -> Result<CliStatus, String> {
        let stdout = self.run_cli_stdout(&["status"], "status").await?;
        serde_json::from_str::<CliStatus>(&stdout).map_err(|e| {
            format!(
                "status JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 내 캐릭터 정보 및 현재 직업 확인 (get_my_info)
    pub async fn get_my_info(&self) -> Result<MyInfoResponse, String> {
        let stdout = self.run_cli_stdout(&["get_my_info"], "get_my_info").await?;
        serde_json::from_str::<MyInfoResponse>(&stdout).map_err(|e| {
            format!(
                "get_my_info JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 마켓 시세 일괄 조회 (names 배열)
    pub async fn get_market_prices(&self, names: &[String]) -> Result<MarketPricesResponse, String> {
        let body = serde_json::json!({ "names": names }).to_string();
        let encoded = encode_cli_body_if_non_ascii(&body);
        if encoded.len() > 28_000 {
            return Err(format!(
                "get_market_prices 요청 인자가 명령줄 안전 한도를 초과했습니다 ({} bytes)",
                encoded.len()
            ));
        }
        let stdout = self
            .run_cli_stdout(&["get_market_prices", &encoded], "get_market_prices")
            .await?;
        let response = serde_json::from_str::<MarketPricesResponse>(&stdout).map_err(|e| {
            format!(
                "get_market_prices JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })?;
        // 게임이 조회를 거절하면 종료 코드 0과 함께 Results 없이 error만 온다
        if response.results.is_none() {
            return Err(format!("get_market_prices 거절: {}", truncate_preview(&stdout, ERROR_PREVIEW_CHARS)));
        }
        Ok(response)
    }

    /// 전체 제작 레시피 조회 (get_craftable_items). 응답이 커서 1분 안에는 받아 둔 목록을 돌려준다
    pub async fn get_craftable_items(&self) -> Result<CraftableItemsResponse, String> {
        // 잠근 채로 조회해, 동시에 부르면 뒤에 온 쪽이 앞의 결과를 쓴다
        let mut cached = self.craftable_items.lock().await;
        if let Some((at, items)) = &*cached {
            if at.elapsed() < CRAFTABLE_ITEMS_TTL {
                return Ok(items.clone());
            }
        }
        let stdout = self
            .run_cli_stdout(&["get_craftable_items"], "get_craftable_items")
            .await?;
        let items = serde_json::from_str::<CraftableItemsResponse>(&stdout).map_err(|e| {
            format!(
                "get_craftable_items JSON 파싱 실패: {} (출력 길이: {})",
                e,
                stdout.len()
            )
        })?;
        *cached = Some((tokio::time::Instant::now(), items.clone()));
        Ok(items)
    }

    /// 가방 + 내창고 + 공용창고 전체 보유 아이템 조회 (get_items)
    pub async fn get_items(&self) -> Result<Vec<OwnedItem>, String> {
        let stdout = self.run_cli_stdout(&["get_items"], "get_items").await?;
        serde_json::from_str::<Vec<OwnedItem>>(&stdout)
            .map_err(|e| format!("get_items JSON 파싱 실패: {} (출력 길이: {})", e, stdout.len()))
    }

    /// 인게임 마켓 즐겨찾기 목록 조회 (get_market_prices {"favorites": true})
    pub async fn get_market_favorites(&self) -> Result<FavoriteMarketResponse, String> {
        let body = r#"{"favorites":true}"#;
        let stdout = self
            .run_cli_stdout(&["get_market_prices", body], "get_market_favorites")
            .await?;
        serde_json::from_str::<FavoriteMarketResponse>(&stdout).map_err(|e| {
            format!(
                "get_market_favorites JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 단일 품목 상세 호가 3단계 및 최근 평균 거래가 조회 (get_market_price_detail, 1초당 1회 제한)
    pub async fn get_market_price_detail(
        &self,
        display_name: &str,
        rarity: Option<&str>,
        star: Option<i64>,
        season: Option<&str>,
    ) -> Result<MarketPriceDetail, String> {
        let mut map = serde_json::Map::new();
        map.insert(
            "displayName".to_string(),
            serde_json::Value::String(display_name.to_string()),
        );
        if let Some(r) = rarity {
            map.insert("rarity".to_string(), serde_json::Value::String(r.to_string()));
        }
        if let Some(s) = star {
            map.insert("star".to_string(), serde_json::Value::Number(s.into()));
        }
        if let Some(sn) = season {
            map.insert(
                "season".to_string(),
                serde_json::Value::String(sn.to_string()),
            );
        }
        let body = serde_json::Value::Object(map).to_string();
        let encoded = encode_cli_body_if_non_ascii(&body);

        // 프로세스 시작이 늦어져도 간격이 줄지 않도록, 앞 조회가 끝난 시각부터 잰다
        let mut last = self.last_price_detail.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + PRICE_DETAIL_MIN_INTERVAL).await;
        }
        let result = self
            .run_cli_stdout(&["get_market_price_detail", &encoded], "get_market_price_detail")
            .await;
        *last = Some(tokio::time::Instant::now());
        drop(last);
        let stdout = result?;
        if let Some(message) = price_detail_error(&stdout) {
            return Err(message);
        }
        serde_json::from_str::<MarketPriceDetail>(&stdout).map_err(|e| {
            format!(
                "get_market_price_detail JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 진행 중 / 완료된 가공 대기열 조회 (get_altering_works)
    pub async fn get_altering_works(&self) -> Result<AlteringWorksResponse, String> {
        let stdout = self
            .run_cli_stdout(&["get_altering_works"], "get_altering_works")
            .await?;
        serde_json::from_str::<AlteringWorksResponse>(&stdout).map_err(|e| {
            format!(
                "get_altering_works JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 주요 재화 잔액 조회 (get_currencies: 데카, 정령의 날개 등)
    pub async fn get_currencies(&self) -> Result<Vec<CurrencyEntry>, String> {
        let stdout = self
            .run_cli_stdout(&["get_currencies"], "get_currencies")
            .await?;
        serde_json::from_str::<Vec<CurrencyEntry>>(&stdout).map_err(|e| {
            format!(
                "get_currencies JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }

    /// 일간/주간 성장 가이드 조회 (get_growth_guide)
    pub async fn get_growth_guide(&self) -> Result<GrowthGuideResponse, String> {
        let stdout = self
            .run_cli_stdout(&["get_growth_guide"], "get_growth_guide")
            .await?;
        serde_json::from_str::<GrowthGuideResponse>(&stdout).map_err(|e| {
            format!(
                "get_growth_guide JSON 파싱 실패: {} (출력: {})",
                e,
                truncate_preview(&stdout, ERROR_PREVIEW_CHARS)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::price_detail_error;

    #[test]
    fn price_detail_rejection_becomes_readable_message() {
        let not_found = price_detail_error(r#"{"error":"not_found","message":"No market entry"}"#).unwrap();
        assert!(not_found.contains("찾지 못했습니다") && not_found.contains("not_found"));
        assert_eq!(price_detail_error(r#"{"DisplayName":"특급 목재","PriceTiers":[]}"#), None);
    }
}
