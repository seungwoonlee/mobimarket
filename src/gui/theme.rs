//! 화면 공통 테마: 색, 글꼴, 카드, 아이콘

use crate::config::{get_equipment_slot, EquipmentSlot};
use eframe::egui::{
    self, Button, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Rounding,
    Stroke, TextStyle, TextureHandle, TextureOptions, Ui,
};

pub const BG: Color32 = Color32::from_rgb(13, 13, 15);
pub const PANEL: Color32 = Color32::from_rgb(22, 22, 26);
pub const FIELD: Color32 = Color32::from_rgb(31, 31, 36);
pub const HOVER: Color32 = Color32::from_rgb(42, 42, 48);
pub const LINE: Color32 = Color32::from_rgb(58, 58, 64);
pub const INK: Color32 = Color32::from_rgb(243, 240, 234);
pub const MUTE: Color32 = Color32::from_rgb(180, 180, 188);
pub const DIM: Color32 = Color32::from_rgb(138, 138, 148);
/// 강조: 선택된 항목, 가격, 주요 버튼
pub const AMBER: Color32 = Color32::from_rgb(255, 180, 90);
pub const ON_AMBER: Color32 = Color32::from_rgb(42, 26, 8);
pub const SELECTED: Color32 = Color32::from_rgb(58, 42, 23);
pub const GOLD: Color32 = Color32::from_rgb(255, 211, 110);
/// 이익·최저가·정상
pub const MINT: Color32 = Color32::from_rgb(134, 221, 176);
/// 손해·최고가·오류
pub const CORAL: Color32 = Color32::from_rgb(255, 155, 135);
pub const BLUE: Color32 = Color32::from_rgb(143, 184, 255);
pub const LILAC: Color32 = Color32::from_rgb(201, 167, 240);

const ICON_CELL: f32 = 64.0;
const ICON_COLUMNS: usize = 10;
/// assets/icons.png 안의 아이콘 순서 (원본은 assets/icons.svg, 64px 칸 10열)
const ICONS: &[&str] = &[
    "tag", "hammer", "star", "star_off", "coin", "grid", "log", "crown", "magic", "soul",
    "box", "bag", "ghost", "snow", "wave", "ice", "sword", "cal", "clock", "sand",
    "down", "basket", "find", "chart", "scroll", "list", "bolt", "low", "high", "ok",
    "scale", "basket_amber", "ingot", "leather", "cloth", "armor", "ring", "fire", "target", "wallet",
    "refresh", "warn", "bulb", "off", "wait", "hold", "stone_heosang", "stone_posik", "stone_simhae", "stone_mangjip",
    "stone_bokjong", "stone_tamnik", "soul_gongmyeong", "soul_padong", "soul_mangnyeong", "soul_wonnyeom", "soul_samnim", "soul_yasaeng", "soul_dongto", "soul_modok",
    "soul_boksu", "soul_hanpa",
];

#[derive(Clone)]
struct Textures {
    icons: TextureHandle,
    game: TextureHandle,
}

fn decode_png(bytes: &[u8]) -> egui::ColorImage {
    let icon = eframe::icon_data::from_png_bytes(bytes).expect("내장 PNG 해석 실패");
    egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// 글꼴, 색, 아이콘을 등록한다. 앱 시작 시 한 번만 호출
pub fn setup(ctx: &egui::Context) {
    setup_fonts(ctx);
    setup_style(ctx);

    let options = TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    let textures = Textures {
        icons: ctx.load_texture("icons", decode_png(include_bytes!("../../assets/icons.png")), options),
        game: ctx.load_texture("game_icon", decode_png(include_bytes!("../../assets/game_icon.png")), options),
    };
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, textures));
}

/// 윈도우에 들어 있는 맑은 고딕을 쓴다. 파일이 없으면 egui 기본 글꼴로 표시
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let mut load = |name: &str, path: &str| {
        std::fs::read(path)
            .map(|data| fonts.font_data.insert(name.to_owned(), FontData::from_owned(data)))
            .is_ok()
    };
    let has_regular = load("malgun", r"C:\Windows\Fonts\malgun.ttf");
    let has_bold = load("malgun_bold", r"C:\Windows\Fonts\malgunbd.ttf");

    let mut regular = fallback;
    if has_regular {
        regular.insert(0, "malgun".to_owned());
    }
    let mut bold = regular.clone();
    if has_bold {
        bold.insert(0, "malgun_bold".to_owned());
    }
    fonts.families.insert(FontFamily::Proportional, regular.clone());
    fonts.families.insert(FontFamily::Monospace, regular);
    fonts.families.insert(FontFamily::Name("semibold".into()), bold);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    v.window_rounding = Rounding::same(14.0);
    v.menu_rounding = Rounding::same(10.0);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = Color32::from_rgb(28, 28, 33);
    v.hyperlink_color = AMBER;
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0_f32, AMBER);

    let w = &mut v.widgets;
    for (state, fill, stroke, text) in [
        (&mut w.noninteractive, PANEL, HOVER, INK),
        (&mut w.inactive, FIELD, LINE, INK),
        (&mut w.hovered, HOVER, DIM, INK),
        (&mut w.active, SELECTED, AMBER, INK),
        (&mut w.open, HOVER, LINE, INK),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, stroke);
        state.fg_stroke = Stroke::new(1.0_f32, text);
        state.rounding = Rounding::same(9.0);
        state.expansion = 0.0;
    }
    // 슬라이더 손잡이와 체크박스가 배경에 묻히지 않게 함
    w.inactive.bg_fill = LINE;

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(10.0, 3.0);
        // 한 줄에 놓인 글자·버튼·아이콘의 세로 중심이 맞도록 줄 높이를 버튼 높이로 통일
        s.spacing.interact_size.y = 28.0;
        s.spacing.window_margin = egui::Margin::same(14.0);
        s.spacing.item_spacing = egui::vec2(8.0, 5.0);
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, semibold(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(TextStyle::Heading, semibold(20.0));
    });
}

pub fn card() -> egui::Frame {
    egui::Frame::none()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, HOVER))
        .rounding(12.0)
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
}

/// 정해진 사각형을 꽉 채우는 카드. 좌우 카드의 위아래 끝을 맞출 때 쓴다
pub fn card_in<R>(ui: &mut Ui, rect: egui::Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    card()
        .show(&mut child, |ui| {
            ui.set_min_size(ui.available_size());
            add(ui)
        })
        .inner
}

fn textures(ctx: &egui::Context) -> Textures {
    ctx.data(|d| d.get_temp(egui::Id::NULL)).expect("theme::setup이 먼저 호출되어야 함")
}

pub fn icon(ctx: &egui::Context, name: &str, size: f32) -> egui::Image<'static> {
    let index = ICONS.iter().position(|n| *n == name);
    debug_assert!(index.is_some(), "없는 아이콘: {name}");
    let index = index.unwrap_or(0);
    let tex = textures(ctx).icons;
    let cell = egui::vec2(ICON_CELL, ICON_CELL) / tex.size_vec2();
    let min = egui::pos2(
        (index % ICON_COLUMNS) as f32 * cell.x,
        (index / ICON_COLUMNS) as f32 * cell.y,
    );
    egui::Image::new((tex.id(), egui::vec2(size, size)))
        .uv(egui::Rect::from_min_size(min, cell))
        .fit_to_exact_size(egui::vec2(size, size))
}

pub fn game_icon(ctx: &egui::Context, size: f32) -> egui::Image<'static> {
    egui::Image::new((textures(ctx).game.id(), egui::vec2(size, size)))
        .fit_to_exact_size(egui::vec2(size, size))
        .rounding(size / 4.0)
}

/// 내용 높이만큼만 차지하는 가로 줄
fn tight_row<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = egui::vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add).inner
}

/// 아이콘과 글을 한 칸에 나란히 표시 (표의 한 칸으로도 쓸 수 있음)
pub fn icon_label(ui: &mut Ui, name: &str, text: RichText) -> egui::Response {
    tight_row(ui, 19.0, |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.add(icon(ui.ctx(), name, 17.0));
        ui.label(text)
    })
}

pub fn heading(ui: &mut Ui, name: &str, text: &str, size: f32) {
    tight_row(ui, size + 6.0, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(icon(ui.ctx(), name, size + 1.0));
        ui.label(RichText::new(text).font(semibold(size)).color(INK));
    });
}

pub fn icon_button(ctx: &egui::Context, name: &str, text: impl Into<RichText>) -> Button<'static> {
    Button::image_and_text(icon(ctx, name, 17.0), text.into())
}

pub fn primary_button(ctx: &egui::Context, name: &str, text: &str) -> Button<'static> {
    icon_button(ctx, name, RichText::new(text).color(ON_AMBER))
        .fill(AMBER)
        .stroke(Stroke::new(1.0_f32, AMBER))
}

/// 버튼만큼 둥글리면 라디오 버튼처럼 보여서 모서리를 줄인 체크박스
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            state.rounding = Rounding::same(4.0);
        }
        ui.checkbox(checked, text)
    })
    .inner
}

/// 여러 개 중 하나를 고르는 둥근 선택 버튼
pub fn chip(ui: &mut Ui, selected: bool, name: &str, text: &str) -> egui::Response {
    let color = if selected { AMBER } else { INK };
    let mut button = icon_button(ui.ctx(), name, RichText::new(text).color(color))
        .rounding(14.0)
        .min_size(egui::vec2(0.0, 28.0));
    if selected {
        button = button.fill(SELECTED).stroke(Stroke::new(1.0_f32, AMBER));
    }
    ui.add(button)
}

/// 품목 이름으로 아이콘을 고른다
pub fn item_icon(name: &str) -> &'static str {
    const STONES: [(&str, &str); 16] = [
        ("허상의 마력석", "stone_heosang"),
        ("포식의 마력석", "stone_posik"),
        ("심해의 마력석", "stone_simhae"),
        ("망집의 마력석", "stone_mangjip"),
        ("복종의 마력석", "stone_bokjong"),
        ("탐닉의 마력석", "stone_tamnik"),
        ("공명의 영혼석", "soul_gongmyeong"),
        ("파동의 영혼석", "soul_padong"),
        ("망령의 영혼석", "soul_mangnyeong"),
        ("원념의 영혼석", "soul_wonnyeom"),
        ("삼림의 영혼석", "soul_samnim"),
        ("야생의 영혼석", "soul_yasaeng"),
        ("동토의 영혼석", "soul_dongto"),
        ("모독의 영혼석", "soul_modok"),
        ("복수의 영혼석", "soul_boksu"),
        ("한파의 영혼석", "soul_hanpa"),
    ];
    // 상자·패키지는 이름에 무기나 옷 이름이 섞여 있어 장비보다 먼저 판별
    const KEYWORDS: [(&str, &str); 14] = [
        ("상자", "box"),
        ("컬렉션", "bag"),
        ("패키지", "bag"),
        ("용비늘", "scale"),
        ("마력석", "magic"),
        ("영혼석", "soul"),
        ("강괴", "ingot"),
        ("철괴", "ingot"),
        ("금괴", "ingot"),
        ("목재", "log"),
        ("가죽", "leather"),
        ("옷감", "cloth"),
        ("실크", "cloth"),
        ("세공된", "crown"),
    ];
    if let Some((_, icon)) = STONES.iter().chain(&KEYWORDS).find(|(key, _)| name.contains(key)) {
        return icon;
    }
    match get_equipment_slot(name) {
        EquipmentSlot::Weapon => "sword",
        EquipmentSlot::Armor => "armor",
        EquipmentSlot::Accessory => "ring",
        EquipmentSlot::Other => "box",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sheet_has_a_cell_for_every_name() {
        let sheet = decode_png(include_bytes!("../../assets/icons.png"));
        let cell = ICON_CELL as usize;
        assert_eq!(sheet.width(), ICON_COLUMNS * cell);
        for (i, name) in ICONS.iter().enumerate() {
            assert_eq!(ICONS.iter().position(|n| n == name), Some(i), "중복: {name}");
            let (x0, y0) = (i % ICON_COLUMNS * cell, i / ICON_COLUMNS * cell);
            let drawn = (y0..y0 + cell)
                .any(|y| (x0..x0 + cell).any(|x| sheet.pixels[y * sheet.width() + x].a() > 0));
            assert!(drawn, "빈 칸: {name}");
        }
    }

    #[test]
    fn item_icon_picks_existing_icon_by_name() {
        for (name, expected) in [
            ("심해의 마력석", "stone_simhae"),
            ("백금강괴", "ingot"),
            ("운철괴", "ingot"),
            ("특급 목재+", "log"),
            ("이상한 고양이의 특별 무기 선택 상자", "box"),
            ("코지데이 컬렉션 백", "bag"),
            ("서리의 누비 전투복 상의ZZ", "armor"),
        ] {
            assert_eq!(item_icon(name), expected, "{name}");
        }
        for name in crate::config::DEFAULT_MONITORED_NAMES.iter().chain(crate::config::GROUP_MATERIALS) {
            assert!(ICONS.contains(&item_icon(name)), "{name}");
        }
    }
}
