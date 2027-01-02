use std::path::PathBuf;

pub const CLI_PATH: &str = r"C:\Nexon\MabinogiMobile\MabinogiMobile_CLI.exe";
pub const DEFAULT_COLLECT_INTERVAL_SECS: u64 = 1800; // 기본 30분
pub const SHARED_MARKET_URL: &str =
    "https://seungwoonlee.github.io/mobimarket/shared_market.json";
/// 공유 시세를 올리는 저장소와 파일
pub const SHARED_REPO: &str = "seungwoonlee/mobimarket";
pub const SHARED_FILE: &str = "data/bundled_seed.json";
pub const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const MARKET_FEE_RATE: f64 = 0.10; // 거래소 판매 수수료 (10%)

pub const DRAGON_SCALE: &str = "마력 깃든 용비늘";

/// 5대 시세 비교 그룹 정의
pub const GROUP_HIGH_VALUE: &[&str] = &[
    "마력 깃든 용비늘",
    "그랜드 앙상블 토탈 패키지",
    "이상한 고양이의 특별 무기 선택 상자",
    "바람개비 모자 상자(거래가능)",
];

pub const GROUP_MAGIC_STONES: &[&str] = &[
    "허상의 마력석",
    "포식의 마력석",
    "심해의 마력석",
    "망집의 마력석",
    "복종의 마력석",
    "탐닉의 마력석",
];

pub const GROUP_SOUL_STONES: &[&str] = &[
    "공명의 영혼석",
    "파동의 영혼석",
    "망령의 영혼석",
    "원념의 영혼석",
    "삼림의 영혼석",
    "야생의 영혼석",
    "동토의 영혼석",
    "모독의 영혼석",
    "복수의 영혼석",
    "한파의 영혼석",
];

/// 주기 수집 시 자동 발견할 상자류/컬렉션 및 주요 장비 시리즈 마켓 검색 키워드
pub const AUTO_DISCOVER_KEYWORDS: &[&str] = &[
    "선택 상자",
    "패키지",
    "모자 상자",
    "컬렉션",
    "잔영",
    "서리",
    "해연",
    "혹한",
];

/// 주요 장비 시리즈 키워드 (매물 없어도 주요 품목에 항상 표시)
pub const SERIES_EQUIPMENT_KEYWORDS: &[&str] = &["잔영", "서리", "해연", "혹한"];

pub const GROUP_BOXES: &[&str] = &[
    // 선택 상자 (9종)
    "이상한 고양이의 특별 무기 선택 상자",
    "이상한 고양이의 특별 악기 선택 상자",
    "카라그 드라군 패션 선택 상자",
    "두근두근 눈 쿠폰 선택 상자",
    "두근두근 입 쿠폰 선택 상자",
    "콩닥콩닥 눈 쿠폰 선택 상자",
    "콩닥콩닥 입 쿠폰 선택 상자",
    "모르 코르세어 패션 선택 상자",
    "붉은 눈 글라스기브넨 특별 전리품 선택 상자",
    // 패키지 (6종: 기존 시드 1 + 실측 5)
    "그랜드 앙상블 토탈 패키지",
    "크리온 스트라이커 컬렉션 패키지",
    "크리온 팝 패치 컬렉션 패키지",
    "크리온 와이어 컬렉션 패키지",
    "크리온 독 택 컬렉션 패키지",
    "이스칼드 레아스 토탈 패키지",
    // 모자 상자 (1종)
    "바람개비 모자 상자(거래가능)",
];

pub const GROUP_BAGS: &[&str] = &[
    // 컬렉션 전체 (13종)
    "서머 바캉스 컬렉션 백",
    "크리온 스트라이커 컬렉션 패키지",
    "크리온 팝 패치 컬렉션 패키지",
    "크리온 와이어 컬렉션 패키지",
    "크리온 독 택 컬렉션 패키지",
    "조이풀 크루 컬렉션 백",
    "코지데이 컬렉션 백",
    "마일드 하베스트 컬렉션 백",
    "러스틱 저니 컬렉션 백",
    "카마인 에버모어 로즈 패치 컬렉션 백",
    "윈터 플레이크 이어링 컬렉션 백",
    "클라우드 플라이트 컬렉션 백",
    "스트리트 고스 코핀 백 컬렉션 백",
];

/// 레시피 및 가공 제작 핵심 재료 리스트 (재료 품목 그룹 및 기본 모니터링 대상)
pub const GROUP_MATERIALS: &[&str] = &[
    // 영혼석 10종 (시즌3 신규 4종 포함)
    "공명의 영혼석",
    "파동의 영혼석",
    "망령의 영혼석",
    "원념의 영혼석",
    "삼림의 영혼석",
    "야생의 영혼석",
    "동토의 영혼석",
    "모독의 영혼석",
    "복수의 영혼석",
    "한파의 영혼석",
    // 마력석 6종 (시즌3 신규 3종 포함)
    "허상의 마력석",
    "포식의 마력석",
    "심해의 마력석",
    "망집의 마력석",
    "복종의 마력석",
    "탐닉의 마력석",
    // 금속 제련 체인
    "흑철강괴",
    "백금강괴",
    "운철괴",
    "은합금괴",
    "특수강괴",
    "합금강괴",
    // 목공 가공 체인
    "특급 목재+",
    "특급 목재",
    "최상급 목재+",
    "최상급 목재",
    "상급 목재+",
    "상급 목재",
    "부드러운 목재",
    "단단한 목재",
    // 가죽 가공 체인
    "특급 가죽+",
    "특급 가죽",
    "최상급 가죽+",
    "최상급 가죽",
    "상급 가죽+",
    "상급 가죽",
    // 방직 가공 체인
    "특급 옷감+",
    "특급 옷감",
    "최상급 옷감+",
    "최상급 옷감",
    "상급 옷감+",
    "상급 옷감",
    // 실크 방직 체인
    "특급 실크",
    "최상급 실크",
    "상급 실크",
    // 보석 및 특수 재료
    "세공된 가넷ZZ",
    "세공된 페리도트ZZ",
    "마력 깃든 용비늘",
];

/// 기본 모니터링 대상 주요 품목 리스트 (잔영, 해연 주요 장비 및 전 계열 재료 기본 포함)
pub const DEFAULT_MONITORED_NAMES: &[&str] = &[
    "마력 깃든 용비늘",
    "허상의 마력석",
    "포식의 마력석",
    "심해의 마력석",
    "망집의 마력석",
    "복종의 마력석",
    "탐닉의 마력석",
    "공명의 영혼석",
    "파동의 영혼석",
    "망령의 영혼석",
    "원념의 영혼석",
    "삼림의 영혼석",
    "야생의 영혼석",
    "동토의 영혼석",
    "모독의 영혼석",
    "복수의 영혼석",
    "한파의 영혼석",
    // 상자류 (선택 상자 9종 + 패키지 6종 + 모자 상자 1종)
    "이상한 고양이의 특별 무기 선택 상자",
    "이상한 고양이의 특별 악기 선택 상자",
    "카라그 드라군 패션 선택 상자",
    "두근두근 눈 쿠폰 선택 상자",
    "두근두근 입 쿠폰 선택 상자",
    "콩닥콩닥 눈 쿠폰 선택 상자",
    "콩닥콩닥 입 쿠폰 선택 상자",
    "모르 코르세어 패션 선택 상자",
    "붉은 눈 글라스기브넨 특별 전리품 선택 상자",
    "그랜드 앙상블 토탈 패키지",
    "크리온 스트라이커 컬렉션 패키지",
    "크리온 팝 패치 컬렉션 패키지",
    "크리온 와이어 컬렉션 패키지",
    "크리온 독 택 컬렉션 패키지",
    "이스칼드 레아스 토탈 패키지",
    "바람개비 모자 상자(거래가능)",
    // 컬렉션 백 (패키지 4종은 상단 중복 제외)
    "서머 바캉스 컬렉션 백",
    "조이풀 크루 컬렉션 백",
    "코지데이 컬렉션 백",
    "마일드 하베스트 컬렉션 백",
    "러스틱 저니 컬렉션 백",
    "카마인 에버모어 로즈 패치 컬렉션 백",
    "윈터 플레이크 이어링 컬렉션 백",
    "클라우드 플라이트 컬렉션 백",
    "스트리트 고스 코핀 백 컬렉션 백",
    // 잔영 대표 장비 기본 조사 항목
    "잔영의 라이트 크로스보우ZZ",
    "잔영의 가죽 갑옷 상의ZZ",
    "잔영의 가죽 갑옷 하의ZZ",
    "잔영의 페리도트 네크리스ZZ",
    "잔영의 페리도트 링ZZ",
    "잔영의 론 엣지소드ZZ",
    "잔영의 비늘 갑옷 상의ZZ",
    "잔영의 마블 힐링 완드ZZ",
    "잔영의 전투복 상의ZZ",
    // 해연 대표 장비 기본 조사 항목
    "해연의 라이트 크로스보우ZZ",
    "해연의 가죽 갑옷 상의ZZ",
    "해연의 가죽 갑옷 하의ZZ",
    "해연의 페리도트 네크리스ZZ",
    "해연의 페리도트 링ZZ",
    "해연의 론 엣지소드ZZ",
    "해연의 비늘 갑옷 상의ZZ",
    "해연의 마블 힐링 완드ZZ",
    "해연의 전투복 상의ZZ",
    // 10대 핵심 가공 제작 재료 (데카 벌이 완제품 및 중간재)
    "특급 실크",
    "최상급 실크",
    "상급 실크",
    "흑철강괴",
    "백금강괴",
    "운철괴",
    "은합금괴",
    "특수강괴",
    "합금강괴",
    "특급 목재+",
    "특급 목재",
    "최상급 목재+",
    "최상급 목재",
    "상급 목재+",
    "상급 목재",
    "특급 가죽+",
    "특급 가죽",
    "최상급 가죽+",
    "최상급 가죽",
    "상급 가죽+",
    "상급 가죽",
    "특급 옷감+",
    "특급 옷감",
    "최상급 옷감+",
    "최상급 옷감",
    "상급 옷감+",
    "상급 옷감",
    "부드러운 목재",
    "단단한 목재",
    // 악세서리 제작 보석
    "세공된 가넷ZZ",
    "세공된 페리도트ZZ",
];

/// 가공 제작 재료 레시피 정의 구조체 (2-Track 원가 체인 분석용)
#[derive(Clone, Debug)]
pub struct MaterialRecipeDef {
    pub name: &'static str,
    pub category: &'static str,
    pub default_duration_secs: u32,
    pub produced_per_craft: i64,
    /// 1차 직접 투입 원재료 (품명, 필요수량)
    pub primary_ingredient: (&'static str, i64),
    /// 2차 하위 원재료 (품명, 필요수량, 1차재료 1회산출량)
    pub secondary_ingredient: Option<(&'static str, i64, i64)>,
}

pub const MATERIAL_RECIPES: &[MaterialRecipeDef] = &[
    MaterialRecipeDef {
        name: "특급 실크",
        category: "실크 방직",
        default_duration_secs: 180,
        produced_per_craft: 2,
        primary_ingredient: ("최상급 실크", 4),
        secondary_ingredient: Some(("상급 실크", 4, 2)),
    },
    MaterialRecipeDef {
        name: "최상급 실크",
        category: "실크 방직",
        default_duration_secs: 120,
        produced_per_craft: 2,
        primary_ingredient: ("상급 실크", 4),
        secondary_ingredient: None,
    },
    MaterialRecipeDef {
        name: "백금강괴",
        category: "금속 제련",
        default_duration_secs: 180,
        produced_per_craft: 3,
        primary_ingredient: ("운철괴", 5),
        secondary_ingredient: Some(("은합금괴", 5, 3)),
    },
    MaterialRecipeDef {
        name: "운철괴",
        category: "금속 제련",
        default_duration_secs: 150,
        produced_per_craft: 3,
        primary_ingredient: ("은합금괴", 5),
        secondary_ingredient: Some(("특수강괴", 5, 3)),
    },
    MaterialRecipeDef {
        name: "특급 목재",
        category: "목공 가공",
        default_duration_secs: 180,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 목재+", 5),
        secondary_ingredient: Some(("최상급 목재", 5, 3)),
    },
    MaterialRecipeDef {
        name: "최상급 목재+",
        category: "목공 가공",
        default_duration_secs: 150,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 목재", 5),
        secondary_ingredient: Some(("상급 목재+", 5, 3)),
    },
    MaterialRecipeDef {
        name: "특급 가죽",
        category: "가죽 가공",
        default_duration_secs: 180,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 가죽+", 5),
        secondary_ingredient: Some(("최상급 가죽", 5, 3)),
    },
    MaterialRecipeDef {
        name: "최상급 가죽+",
        category: "가죽 가공",
        default_duration_secs: 150,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 가죽", 5),
        secondary_ingredient: Some(("상급 가죽+", 5, 3)),
    },
    MaterialRecipeDef {
        name: "특급 옷감",
        category: "방직 가공",
        default_duration_secs: 180,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 옷감+", 5),
        secondary_ingredient: Some(("최상급 옷감", 5, 3)),
    },
    MaterialRecipeDef {
        name: "최상급 옷감+",
        category: "방직 가공",
        default_duration_secs: 150,
        produced_per_craft: 3,
        primary_ingredient: ("최상급 옷감", 5),
        secondary_ingredient: Some(("상급 옷감+", 5, 3)),
    },
];

/// 장비 부위(슬롯) 구분
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EquipmentSlot {
    Weapon,
    Armor,
    Accessory,
    Other,
}

#[allow(dead_code)]
impl EquipmentSlot {
    pub fn label(&self) -> &'static str {
        match self {
            EquipmentSlot::Weapon => "무기",
            EquipmentSlot::Armor => "방어구",
            EquipmentSlot::Accessory => "장신구",
            EquipmentSlot::Other => "기타",
        }
    }
}

fn has_armor_token(name: &str, token: &str) -> bool {
    name == token
        || name.ends_with(token)
        || name.ends_with(&format!("{}ZZ", token))
        || name.contains(&format!(" {}", token))
}

/// 아이템 이름으로 장비 부위 판별
/// - 장신구는 오직 '네크리스'와 '링' 2가지뿐임!
/// - '마블 힐링 완드' 등 '힐링'이 포함된 아이템이 '링'으로 오분류되지 않도록 방어
/// - '허상의 마력석' 등이 '상의'로 인해 방어구로 오분류되지 않도록 토큰 경계 검사
pub fn get_equipment_slot(name: &str) -> EquipmentSlot {
    let is_ring = name == "링"
        || name.contains(" 링")
        || name.ends_with("링ZZ")
        || name.ends_with("링");

    if name.contains("네크리스") || is_ring {
        EquipmentSlot::Accessory
    } else if name.contains("갑옷")
        || name.contains("전투복")
        || has_armor_token(name, "상의")
        || has_armor_token(name, "하의")
        || has_armor_token(name, "투구")
        || has_armor_token(name, "장갑")
        || has_armor_token(name, "신발")
    {
        EquipmentSlot::Armor
    } else if name.contains("소드") || name.contains("부채") || name.contains("코일")
        || name.contains("케인") || name.contains("너클") || name.contains("보우")
        || name.contains("크로스보우") || name.contains("핼버드") || name.contains("완드")
        || name.contains("스태프") || name.contains("단검") || name.contains("대거")
        || name.contains("오브") || name.contains("하프") || name.contains("류트")
    {
        EquipmentSlot::Weapon
    } else {
        EquipmentSlot::Other
    }
}

/// 캐릭터의 현재 직업(job_name)에 따른 1:1 전용 장비 판별
/// - 장신구: 네크리스, 링 2가지만 전 직업 공용 허용
/// - 무기: 각 직업당 오직 고유 무기 딱 1종만 허용
/// - 방어구: 직업 계열에 맞는 중갑(비늘)/가죽/천옷(전투복) 5종만 허용
pub fn is_job_equipment(job_name: &str, item_name: &str) -> bool {
    let slot = get_equipment_slot(item_name);

    // 1. 장신구 (네크리스, 링 2종류만 전 직업 공용)
    if slot == EquipmentSlot::Accessory {
        return true;
    }

    let job = job_name.trim();
    if job.is_empty() || job == "미연동" {
        return true;
    }

    // 2. 직업별 1:1 고유 무기 및 방어구 매칭 테이블 (순서 중요: 구체적인 직업명을 먼저 검사)
    const JOB_EQUIPMENT_RULES: &[(&[&str], &str, &str)] = &[
        (&["석궁"], "라이트 크로스보우", "가죽 갑옷"),
        (&["장궁"], "라이트 롱보우", "가죽 갑옷"),
        (&["궁수", "명사수"], "숏보우", "가죽 갑옷"),
        (&["검술사", "검사"], "론 엣지소드", "비늘 갑옷"),
        (&["대검"], "그레이트 소드", "비늘 갑옷"),
        (&["기사"], "라이트 핼버드", "비늘 갑옷"),
        (&["전사"], "숏소드", "비늘 갑옷"),
        (&["듀얼", "쌍검"], "샤프 듀얼소드", "가죽 갑옷"),
        (&["격투", "인파이터"], "라이트 너클", "가죽 갑옷"),
        (&["도적", "어쌔신"], "서펜트 의식용 단검", "가죽 갑옷"),
        (&["댄서"], "꽃잎 접부채", "가죽 갑옷"),
        (&["악사"], "커브드 하프", "가죽 갑옷"),
        (&["음유"], "켈틱 류트", "가죽 갑옷"),
        (&["빙결"], "스노우 오브", "전투복"),
        (&["화염", "전격"], "우드 완드", "전투복"),
        (&["마법"], "크리스탈 스태프", "전투복"),
        (&["힐러"], "마블 힐링 완드", "전투복"),
        (&["사제"], "라운드헤드 케인", "전투복"),
        (&["수도"], "블런트 쿼터스태프", "전투복"),
        (&["암흑"], "라운드 코일", "전투복"),
    ];

    for &(keywords, weapon, armor) in JOB_EQUIPMENT_RULES {
        if keywords.iter().any(|kw| job.contains(kw)) {
            return match slot {
                EquipmentSlot::Weapon => item_name.contains(weapon),
                EquipmentSlot::Armor => item_name.contains(armor),
                _ => false,
            };
        }
    }

    // 매칭 규칙에 없는 신규/미정의 직업은 장비를 숨기지 않도록 허용(true)으로 fallback
    true
}

/// SQLite DB 파일 저장 경로: .exe 실행 파일과 동일한 이름의 .db 파일 생성 (예: mobi_market.exe -> mobi_market.db)
pub fn get_db_path() -> PathBuf {
    if let Ok(mut exe_path) = std::env::current_exe() {
        exe_path.set_extension("db");
        exe_path
    } else {
        PathBuf::from("mobi_market.db")
    }
}

/// 원격 공유 시세 JSON URL 반환 (환경변수 MOBIMARKET_SHARED_URL 우선)
pub fn get_shared_market_url() -> String {
    if let Ok(url) = std::env::var("MOBIMARKET_SHARED_URL") {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    SHARED_MARKET_URL.to_string()
}

/// 숫자 1000단위 콤마 포맷터 (i64::MIN 안전 처리)
pub fn format_number(val: i64) -> String {
    let raw = val.unsigned_abs().to_string();
    let mut result = String::with_capacity(raw.len() + raw.len() / 3 + 1);
    let len = raw.len();
    for (i, c) in raw.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    if val < 0 {
        format!("-{}", result)
    } else {
        result
    }
}

/// 부호(+/-) 포함 숫자 1000단위 콤마 포맷터
pub fn format_signed_number(val: i64) -> String {
    if val > 0 {
        format!("+{}", format_number(val))
    } else {
        format_number(val)
    }
}

/// 띄어쓰기 및 대소문자 무시 검색용 정규화 헬퍼 (공백 제거 + 소문자화)
pub fn normalize_search_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// 'ZZ' 접미사가 있으면 반복 제거한 기본 이름 반환 (Python strip_zz와 규칙 통일)
pub fn strip_zz_suffix(item_name: &str) -> &str {
    let mut s = item_name;
    while let Some(stripped) = s.strip_suffix("ZZ") {
        s = stripped;
    }
    s
}

/// 'ZZ' 접미사가 있으면 모두 뗀 이름, 없으면 붙인 이름
pub fn alt_zz_name(item_name: &str) -> String {
    if item_name.ends_with("ZZ") {
        strip_zz_suffix(item_name).to_string()
    } else {
        format!("{}ZZ", item_name)
    }
}

/// 시세 맵에서 ZZ 양방향 호환으로 가격 조회
pub fn lookup_price(prices: &std::collections::HashMap<String, i64>, name: &str) -> Option<i64> {
    prices
        .get(name)
        .or_else(|| prices.get(&alt_zz_name(name)))
        .copied()
}

/// 모든 유저가 기본적으로 넘치게 보유하여 구매 가치가 없는 무가치 기본 재료 판별 (원가 0데카 취급)
pub fn is_zero_cost_material(name: &str) -> bool {
    strip_zz_suffix(name.trim()) == "세공된 페리도트"
}
