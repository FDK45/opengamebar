//! The look: colours, fonts, icons and reusable building blocks.
//! Rules: neutral greys, one accent colour for active things, no gradients, small radii.
use crate::i18n::tr;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Layout, Margin, Painter, Rect, Response, RichText, Role, Sense, Shape, Stroke,
    StrokeKind, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use std::sync::Arc;

pub struct Palette {
    pub back: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Palette = Palette {
    back: rgb(0x161617),
    surface: rgb(0x1F1F21),
    raised: rgb(0x2B2B2E),
    line: rgb(0x38383C),
    text: rgb(0xEDEDEB),
    weak: rgb(0xA6A6A2),
    accent: rgb(0xF27A35),
    on_accent: rgb(0x1C0D04),
    warning: rgb(0xE8B84A),
    danger: rgb(0xF0625D),
};

pub const LIGHT: Palette = Palette {
    back: rgb(0xF3F3F1),
    surface: rgb(0xFFFFFF),
    raised: rgb(0xE9E9E6),
    line: rgb(0xD6D6D2),
    text: rgb(0x1B1B1A),
    weak: rgb(0x5C5C58),
    accent: rgb(0xBF4A0B),
    on_accent: rgb(0xFFFFFF),
    warning: rgb(0x7A5600),
    danger: rgb(0xBC2B26),
};

pub fn colors(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

const RADIUS: CornerRadius = CornerRadius::same(5);

fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, bold_family()))
}

const CHINESE: &[&str] = &[
    "C:/Windows/Fonts/msyh.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
];

pub fn has_chinese() -> bool {
    static THERE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| CHINESE.iter().any(|p| std::path::Path::new(p).exists()));
    *THERE
}

/// The system font; if it is missing, the built-in one stays.
fn fonts() -> FontDefinitions {
    const REGULAR: &[&str] = &[
        "C:/Windows/Fonts/segoeui.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    const BOLD: &[&str] = &[
        "C:/Windows/Fonts/seguisb.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ];
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (paths, name, family) in [(REGULAR, "system", FontFamily::Proportional), (BOLD, "system-bold", bold_family())] {
        let mut list = fallback.clone();
        if let Some(data) = paths.iter().find_map(|p| std::fs::read(p).ok()) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            list.insert(0, name.into());
        }
        fonts.families.insert(family, list);
    }
    // Chinese needs its own font; it is large, so only for those who read it
    if crate::i18n::code() == "zh"
        && let Some(data) = CHINESE.iter().find_map(|p| std::fs::read(p).ok())
    {
        fonts.font_data.insert("chinese".into(), Arc::new(FontData::from_owned(data)));
        fonts.families.values_mut().for_each(|list| list.insert(1.min(list.len()), "chinese".into()));
    }
    fonts
}

/// After the language changed
pub fn renew_fonts(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
}

pub fn apply_style(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let p = if theme == egui::Theme::Dark { &DARK } else { &LIGHT };
        ctx.style_mut_of(theme, |style| {
            let font = |size| FontId::new(size, FontFamily::Proportional);
            style.text_styles.insert(TextStyle::Heading, font(24.0));
            style.text_styles.insert(TextStyle::Body, font(14.0));
            style.text_styles.insert(TextStyle::Button, font(14.0));
            style.text_styles.insert(TextStyle::Small, font(12.5));
            style.spacing.item_spacing = vec2(8.0, 8.0);
            style.spacing.button_padding = vec2(12.0, 5.0);
            style.spacing.interact_size.y = 30.0;
            style.spacing.slider_width = 190.0;
            style.spacing.slider_rail_height = 4.0;
            style.spacing.combo_width = 180.0;
            style.spacing.scroll = egui::style::ScrollStyle::thin();
            let v = &mut style.visuals;
            v.panel_fill = p.back;
            v.window_fill = p.surface;
            v.window_stroke = Stroke::new(1.0, p.line);
            v.window_corner_radius = CornerRadius::same(8);
            v.menu_corner_radius = CornerRadius::same(6);
            v.extreme_bg_color = p.back;
            v.override_text_color = Some(p.text);
            v.weak_text_color = Some(p.weak);
            v.selection.bg_fill = p.accent;
            v.selection.stroke = Stroke::new(1.0, p.on_accent);
            v.slider_trailing_fill = true;
            v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = RADIUS;
                w.weak_bg_fill = p.raised;
                w.bg_fill = p.line;
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.0, p.text);
                w.expansion = 0.0;
            }
            v.widgets.hovered.weak_bg_fill = p.line;
            v.widgets.active.weak_bg_fill = p.line;
            // visible keyboard focus
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.weak);
            v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
        });
    }
}

// ---------------------------------------------------------------- Icons

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Home,
    Mixer,
    Keys,
    Voice,
    Rules,
    Camera,
    Record,
    /// back in time
    Clip,
    Overlay,
    Settings,
    Play,
    Pause,
    Next,
    Previous,
    Sound,
    Silent,
    Up,
    Down,
    Edit,
    Remove,
    Music,
    /// crossed-out microphone
    Muted,
    /// disco ball: Party Mode
    Party,
    Load,
    Notice,
    Clock,
    /// speech bubble
    Message,
    /// a gamepad
    Games,
    /// a note and an arrow down
    Quieter,
    /// a person who can be heard
    Person,
    /// crosshair: a round is on
    Round,
    /// warning sign: last one alive
    Tight,
    /// an eye: out of the round
    Watching,
    /// four corners: full screen
    Full,
    /// magnifying glasses
    Closer,
    Further,
}

enum Part {
    Line(&'static [(f32, f32)]),
    Fill(&'static [(f32, f32)]),
    Ring(f32, f32, f32),
    Disc(f32, f32, f32),
    Box(f32, f32, f32, f32),
}

impl Icon {
    /// On a 24 x 24 grid
    fn parts(self) -> &'static [Part] {
        use Part::*;
        const SPEAKER: Part = Fill(&[(3.0, 9.5), (6.5, 9.5), (11.0, 5.5), (11.0, 18.5), (6.5, 14.5), (3.0, 14.5)]);
        match self {
            Icon::Full => &[
                Line(&[(4.5, 9.5), (4.5, 5.0), (9.0, 5.0)]),
                Line(&[(15.0, 5.0), (19.5, 5.0), (19.5, 9.5)]),
                Line(&[(19.5, 14.5), (19.5, 19.0), (15.0, 19.0)]),
                Line(&[(9.0, 19.0), (4.5, 19.0), (4.5, 14.5)]),
            ],
            Icon::Closer => &[Ring(10.5, 10.5, 6.5), Line(&[(15.3, 15.3), (20.5, 20.5)]), Line(&[(7.5, 10.5), (13.5, 10.5)]), Line(&[(10.5, 7.5), (10.5, 13.5)])],
            Icon::Further => &[Ring(10.5, 10.5, 6.5), Line(&[(15.3, 15.3), (20.5, 20.5)]), Line(&[(7.5, 10.5), (13.5, 10.5)])],
            Icon::Home => &[Line(&[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)]), Line(&[(6.0, 10.0), (6.0, 20.0), (18.0, 20.0), (18.0, 10.0)])],
            Icon::Mixer => &[
                Line(&[(6.0, 4.0), (6.0, 20.0)]),
                Line(&[(12.0, 4.0), (12.0, 20.0)]),
                Line(&[(18.0, 4.0), (18.0, 20.0)]),
                Disc(6.0, 15.0, 2.6),
                Disc(12.0, 8.0, 2.6),
                Disc(18.0, 12.5, 2.6),
            ],
            Icon::Keys => &[Box(3.0, 6.5, 18.0, 11.5), Line(&[(8.0, 14.8), (16.0, 14.8)]), Disc(7.0, 10.5, 1.0), Disc(12.0, 10.5, 1.0), Disc(17.0, 10.5, 1.0)],
            Icon::Voice => &[
                Line(&[(9.0, 11.0), (9.0, 6.5), (10.0, 4.7), (12.0, 4.0), (14.0, 4.7), (15.0, 6.5), (15.0, 11.0), (14.0, 12.9), (12.0, 13.6), (10.0, 12.9), (9.0, 11.0)]),
                Line(&[(5.5, 10.5), (6.0, 13.5), (8.5, 16.2), (12.0, 17.0), (15.5, 16.2), (18.0, 13.5), (18.5, 10.5)]),
                Line(&[(12.0, 17.0), (12.0, 20.5)]),
            ],
            // volume that briefly gives way
            Icon::Rules => &[
                Line(&[(3.5, 4.5), (3.5, 19.5)]),
                Line(&[(7.75, 7.5), (7.75, 16.5)]),
                Line(&[(12.0, 10.5), (12.0, 13.5)]),
                Line(&[(16.25, 7.5), (16.25, 16.5)]),
                Line(&[(20.5, 4.5), (20.5, 19.5)]),
            ],
            Icon::Camera => &[Line(&[(3.0, 8.0), (7.5, 8.0), (9.0, 5.5), (15.0, 5.5), (16.5, 8.0), (21.0, 8.0), (21.0, 19.0), (3.0, 19.0), (3.0, 8.0)]), Ring(12.0, 13.2, 3.4)],
            Icon::Record => &[Ring(12.0, 12.0, 8.5), Disc(12.0, 12.0, 4.5)],
            Icon::Clip => &[
                Line(&[(5.0, 4.5), (5.0, 9.0), (9.5, 9.0)]),
                Line(&[
                    (5.0, 9.0),
                    (7.4, 6.0),
                    (11.0, 4.3),
                    (15.0, 4.5),
                    (18.4, 6.6),
                    (20.3, 10.0),
                    (20.3, 14.0),
                    (18.4, 17.4),
                    (15.0, 19.5),
                    (11.0, 19.7),
                    (7.4, 18.0),
                    (5.0, 15.0),
                ]),
                Fill(&[(10.5, 8.7), (16.0, 12.0), (10.5, 15.3)]),
            ],
            Icon::Overlay => &[Box(3.0, 5.0, 18.0, 14.0), Fill(&[(5.5, 7.5), (12.0, 7.5), (12.0, 12.0), (5.5, 12.0)])],
            Icon::Settings => &[
                Line(&[(3.5, 7.0), (12.5, 7.0)]),
                Line(&[(17.5, 7.0), (20.5, 7.0)]),
                Ring(15.0, 7.0, 2.5),
                Line(&[(3.5, 17.0), (6.5, 17.0)]),
                Line(&[(11.5, 17.0), (20.5, 17.0)]),
                Ring(9.0, 17.0, 2.5),
            ],
            Icon::Play => &[Fill(&[(7.5, 5.0), (19.0, 12.0), (7.5, 19.0)])],
            Icon::Pause => &[Fill(&[(6.5, 5.5), (10.0, 5.5), (10.0, 18.5), (6.5, 18.5)]), Fill(&[(14.0, 5.5), (17.5, 5.5), (17.5, 18.5), (14.0, 18.5)])],
            Icon::Next => &[Fill(&[(5.5, 6.0), (15.0, 12.0), (5.5, 18.0)]), Fill(&[(16.0, 6.0), (18.5, 6.0), (18.5, 18.0), (16.0, 18.0)])],
            Icon::Previous => &[Fill(&[(18.5, 6.0), (18.5, 18.0), (9.0, 12.0)]), Fill(&[(5.5, 6.0), (8.0, 6.0), (8.0, 18.0), (5.5, 18.0)])],
            Icon::Sound => &[SPEAKER, Line(&[(14.0, 9.0), (15.3, 12.0), (14.0, 15.0)]), Line(&[(17.0, 6.5), (19.3, 12.0), (17.0, 17.5)])],
            Icon::Silent => &[SPEAKER, Line(&[(14.5, 9.0), (20.5, 15.0)]), Line(&[(20.5, 9.0), (14.5, 15.0)])],
            Icon::Up => &[Line(&[(6.0, 14.5), (12.0, 8.5), (18.0, 14.5)])],
            Icon::Down => &[Line(&[(6.0, 9.5), (12.0, 15.5), (18.0, 9.5)])],
            Icon::Edit => &[Line(&[(5.0, 19.0), (5.8, 15.3), (15.8, 5.3), (18.7, 8.2), (8.7, 18.2), (5.0, 19.0)])],
            Icon::Remove => &[Line(&[(6.5, 6.5), (17.5, 17.5)]), Line(&[(17.5, 6.5), (6.5, 17.5)])],
            Icon::Muted => &[
                Line(&[(9.0, 9.5), (9.0, 11.0), (10.0, 12.9), (12.0, 13.6)]),
                Line(&[(9.4, 5.6), (10.0, 4.7), (12.0, 4.0), (14.0, 4.7), (15.0, 6.5), (15.0, 10.5)]),
                Line(&[(5.5, 10.5), (6.0, 13.5), (8.5, 16.2), (12.0, 17.0), (14.5, 16.5)]),
                Line(&[(17.4, 14.2), (18.0, 13.5), (18.5, 10.5)]),
                Line(&[(12.0, 17.0), (12.0, 20.5)]),
                Line(&[(4.5, 4.0), (19.5, 19.5)]),
            ],
            Icon::Games => &[Box(2.5, 6.5, 19.0, 11.5), Line(&[(7.5, 9.8), (7.5, 14.8)]), Line(&[(5.0, 12.3), (10.0, 12.3)]), Disc(15.0, 13.8, 1.2), Disc(17.8, 10.8, 1.2)],
            Icon::Party => &[
                Line(&[(12.0, 2.5), (12.0, 6.0)]),
                Ring(12.0, 13.5, 7.5),
                Line(&[(4.5, 13.5), (19.5, 13.5)]),
                Line(&[(6.0, 9.5), (18.0, 9.5)]),
                Line(&[(6.0, 17.5), (18.0, 17.5)]),
                Line(&[(12.0, 6.0), (9.2, 9.5), (8.5, 13.5), (9.2, 17.5), (12.0, 21.0), (14.8, 17.5), (15.5, 13.5), (14.8, 9.5), (12.0, 6.0)]),
            ],
            Icon::Load => &[Line(&[(5.5, 19.0), (5.5, 13.0)]), Line(&[(12.0, 19.0), (12.0, 5.0)]), Line(&[(18.5, 19.0), (18.5, 9.5)])],
            Icon::Clock => &[Ring(12.0, 12.0, 8.5), Line(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)])],
            Icon::Notice => &[Ring(12.0, 12.0, 8.5), Line(&[(12.0, 11.0), (12.0, 16.5)]), Disc(12.0, 7.8, 1.2)],
            Icon::Message => &[
                Line(&[(3.5, 5.0), (20.5, 5.0), (20.5, 16.5), (11.5, 16.5), (7.0, 20.5), (7.0, 16.5), (3.5, 16.5), (3.5, 5.0)]),
                Line(&[(7.5, 9.0), (16.5, 9.0)]),
                Line(&[(7.5, 12.5), (13.5, 12.5)]),
            ],
            Icon::Quieter => {
                &[Ring(6.0, 17.0, 2.6), Line(&[(8.6, 17.0), (8.6, 4.5), (12.5, 7.5)]), Line(&[(18.0, 6.0), (18.0, 18.0)]), Line(&[(14.3, 14.3), (18.0, 18.0), (21.7, 14.3)])]
            }
            Icon::Person => &[
                Ring(8.5, 8.0, 3.6),
                Line(&[(2.5, 20.0), (3.2, 16.8), (5.5, 15.0), (11.5, 15.0), (13.8, 16.8), (14.5, 20.0)]),
                Line(&[(15.5, 5.5), (16.6, 8.0), (15.5, 10.5)]),
                Line(&[(18.6, 3.5), (20.6, 8.0), (18.6, 12.5)]),
            ],
            Icon::Round => &[
                Ring(12.0, 12.0, 6.5),
                Line(&[(12.0, 2.5), (12.0, 8.5)]),
                Line(&[(12.0, 15.5), (12.0, 21.5)]),
                Line(&[(2.5, 12.0), (8.5, 12.0)]),
                Line(&[(15.5, 12.0), (21.5, 12.0)]),
            ],
            Icon::Tight => &[Line(&[(12.0, 4.0), (21.0, 19.5), (3.0, 19.5), (12.0, 4.0)]), Line(&[(12.0, 10.0), (12.0, 14.0)]), Disc(12.0, 16.8, 1.1)],
            Icon::Watching => {
                &[Line(&[(2.5, 12.0), (6.5, 7.8), (12.0, 6.0), (17.5, 7.8), (21.5, 12.0), (17.5, 16.2), (12.0, 18.0), (6.5, 16.2), (2.5, 12.0)]), Disc(12.0, 12.0, 2.8)]
            }
            Icon::Music => &[Ring(7.5, 17.0, 2.6), Ring(16.5, 15.0, 2.6), Line(&[(10.1, 17.0), (10.1, 6.5), (19.1, 4.5), (19.1, 15.0)])],
        }
    }

    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let scale = rect.width() / 24.0;
        let at = |&(x, y): &(f32, f32)| rect.min + vec2(x, y) * scale;
        let stroke = Stroke::new((1.7 * scale).max(1.2), color);
        for part in self.parts() {
            painter.add(match *part {
                Part::Line(points) => Shape::line(points.iter().map(at).collect(), stroke),
                Part::Fill(points) => Shape::convex_polygon(points.iter().map(at).collect(), color, Stroke::NONE),
                Part::Ring(x, y, r) => Shape::circle_stroke(at(&(x, y)), r * scale, stroke),
                Part::Disc(x, y, r) => Shape::circle_filled(at(&(x, y)), r * scale, color),
                Part::Box(x, y, w, h) => Shape::rect_stroke(Rect::from_min_size(at(&(x, y)), vec2(w, h) * scale), 2.0 * scale, stroke, StrokeKind::Middle),
            });
        }
    }

    pub fn show(self, ui: &mut Ui, size: f32, color: Color32) {
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        self.paint(ui.painter(), rect, color);
    }
}

// ---------------------------------------------------------------- Building blocks

/// State as a dot with text: lit while it applies
pub fn lamp(ui: &mut Ui, on: bool, text: &str) {
    let p = colors(ui);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 20.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, if on { p.accent } else { p.line });
        ui.add(egui::Label::new(RichText::new(text).color(if on { p.text } else { p.weak })).wrap());
    });
}

/// The app's logo
pub fn logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let scale = size / 32.0;
    for (left, top, right, bottom, r, [red, green, blue]) in crate::platform::MARK {
        let part = Rect::from_min_max(rect.min + vec2(left, top) * scale, rect.min + vec2(right, bottom) * scale);
        ui.painter().add(egui::epaint::RectShape::filled(part, egui::CornerRadius::same((r * scale).round() as u8), Color32::from_rgb(red, green, blue)));
    }
}

/// A panel with a heading; `line` separates multiple rows inside it.
pub fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    if !title.is_empty() {
        ui.add_space(6.0);
        ui.label(bold(title, 15.0));
    }
    let p = colors(ui);
    Frame::new().fill(p.surface).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
    ui.add_space(6.0);
}

pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, colors(ui).line.gamma_multiply(0.7));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(colors(ui).weak)).wrap());
}

/// Label on the left, control on the right.
pub fn row(ui: &mut Ui, label: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    row_center(ui, label, detail, control);
}

/// Like `row`; returns the height at which the control sits.
pub fn row_center(ui: &mut Ui, label: &str, detail: &str, control: impl FnOnce(&mut Ui)) -> f32 {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        // as much room for the text as the control leaves; its width is only known afterwards
        let id = ui.scope_id().with(("control", label));
        let known = ui.data(|d| d.get_temp::<f32>(id));
        let width = (ui.available_width() - known.map_or(290.0, |w| w + 24.0)).max(140.0);
        ui.allocate_ui_with_layout(vec2(width, 38.0), Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 1.0;
            if detail.is_empty() {
                ui.add_space(9.5); // single line: level with the control
            }
            ui.add(egui::Label::new(label).wrap());
            if !detail.is_empty() {
                hint(ui, detail);
            }
        });
        let place = ui.with_layout(Layout::right_to_left(Align::Center), control).response.rect;
        let used = place.width();
        if known.is_none_or(|w| (w - used).abs() > 1.0) {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("row width");
        }
        place.center().y
    })
    .inner
}

/// Slider at the right edge of a row, with the value to its right as everywhere.
pub fn slider(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(190.0 + 8.0 + VALUE, 30.0), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.x = VALUE;
        ui.spacing_mut().slider_width = 190.0;
        add(ui);
    });
}

/// Width of the number field next to a slider, fits "100 %"
pub const VALUE: f32 = 63.0;

fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 7.0, Stroke::new(1.5, colors(ui).text), StrokeKind::Outside);
    }
}

pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), *on, label));
    let p = colors(ui);
    let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.12);
    ui.painter().rect_filled(rect, 5.0, p.line.lerp_to_gamma(p.accent, t));
    let knob = Rect::from_center_size(pos2(egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t), rect.center().y), vec2(14.0, 14.0));
    ui.painter().rect_filled(knob, 3.0, if *on { p.on_accent } else { p.weak });
    focus_ring(ui, &response, rect);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Several mutually exclusive options side by side.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = colors(ui);
    Frame::new().fill(p.back).corner_radius(RADIUS).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.spacing_mut().button_padding = vec2(10.0, 3.0);
        ui.spacing_mut().interact_size.y = 26.0;
        ui.horizontal(|ui| {
            // at the right edge egui lays out from right to left
            let mut order: Vec<_> = options.iter().collect();
            if ui.layout().prefer_right_to_left() {
                order.reverse();
            }
            for (option, name) in order {
                let selected = value == option;
                let text = RichText::new(*name).size(13.0).color(if selected { p.text } else { p.weak });
                let fill = if selected { p.line } else { Color32::TRANSPARENT };
                let button = ui.add(egui::Button::new(text).fill(fill).min_size(vec2(0.0, 26.0)));
                button.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, *name));
                if button.clicked() {
                    *value = *option;
                }
            }
        });
    });
}

/// One of several things that can each be on or off, in a line that wraps
pub fn chip(ui: &mut Ui, on: bool, name: &str) -> Response {
    let p = colors(ui);
    let text = if on { bold(name, 13.5).color(p.back) } else { RichText::new(name).size(13.5) };
    let response = ui.add(egui::Button::new(text).fill(if on { p.text } else { p.raised }));
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    response
}

pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let p = colors(ui);
    ui.add(egui::Button::new(bold(text, 14.0).color(p.back)).fill(p.text))
}

/// Icon-only button; the name appears on hover and for screen readers.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let p = colors(ui);
    if response.hovered() {
        ui.painter().rect_filled(rect, 5.0, p.raised);
    }
    let color = if ui.is_enabled() { p.text } else { p.line };
    icon.paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(size, size) * 0.62), color);
    focus_ring(ui, &response, rect);
    response.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Large button on the home page: icon, name, state.
pub fn tile(ui: &mut Ui, width: f32, icon: Icon, name: &str, state: &str, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 84.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{name}: {state}")));
    let p = colors(ui);
    let t = ui.ctx().animate_bool_with_time(response.id, on, 0.12);
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.1);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, p.surface.lerp_to_gamma(p.raised, hover));
    let color = p.weak.lerp_to_gamma(p.accent, t);
    icon.paint(&painter, Rect::from_min_size(rect.min + vec2(14.0, 13.0), vec2(20.0, 20.0)), color);
    let text = |y: f32, font: FontId, color: Color32, content: &str| {
        let mut job = egui::text::LayoutJob::simple_singleline(content.into(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - 26.0);
        let galley = painter.layout_job(job);
        painter.galley(rect.min + vec2(14.0, y), galley, color);
    };
    text(39.0, FontId::new(14.0, bold_family()), p.text, name);
    text(59.0, FontId::new(12.5, FontFamily::Proportional), p.weak, state);
    focus_ring(ui, &response, rect);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Keys as on a keyboard.
pub fn keycaps(ui: &mut Ui, parts: &[String]) {
    let p = colors(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut order: Vec<_> = parts.iter().collect();
        if ui.layout().prefer_right_to_left() {
            order.reverse();
        }
        for part in order {
            Frame::new().fill(p.raised).corner_radius(CornerRadius::same(4)).inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                ui.label(RichText::new(part).size(13.0));
            });
        }
    });
}

/// History of the last 30 seconds with the current value.
pub fn graph(ui: &mut Ui, width: f32, name: &str, values: &[f32]) {
    let p = colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 62.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.text(rect.left_top(), egui::Align2::LEFT_TOP, name, FontId::new(13.0, FontFamily::Proportional), p.weak);
    let now = values.last().map_or("–".into(), |v| format!("{v:.0} %"));
    painter.text(rect.right_top(), egui::Align2::RIGHT_TOP, now, FontId::new(14.0, bold_family()), p.text);
    let area = rect.with_min_y(rect.top() + 26.0);
    painter.hline(area.x_range(), area.bottom() - 0.5, Stroke::new(1.0, p.line));
    let step = area.width() / 59.0;
    let points =
        values.iter().rev().take(60).enumerate().map(|(i, v)| pos2(area.right() - i as f32 * step, area.bottom() - 1.0 - (area.height() - 3.0) * v.clamp(0.0, 100.0) / 100.0));
    painter.add(Shape::line(points.collect(), Stroke::new(1.5, p.accent)));
}

/// Below a volume slider: how loud the program is right now, and what the mix does to it
pub fn level_row(ui: &mut Ui, level: Option<f32>, mixed: Option<(f32, f32, &str)>, left: f32) {
    let p = colors(ui);
    ui.horizontal(|ui| {
        ui.add_space(left);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some(level) = level {
                let (rect, response) = ui.allocate_exact_size(vec2((ui.available_width() - VALUE - 8.0).max(80.0), 4.0), Sense::hover());
                // equal steps for the ear: 60 dB from left to right
                let heard = if level > 0.001 { (1.0 + level.log10() / 3.0).clamp(0.0, 1.0) } else { 0.0 };
                let heard = ui.ctx().animate_value_with_time(response.id, heard, 0.09);
                ui.painter().rect_filled(rect, 2.0, p.back);
                ui.painter().rect_filled(rect.with_max_x(rect.left() + rect.width() * heard), 2.0, p.weak);
            }
            if let Some((normal, now, why)) = mixed {
                let what = if now < normal { tr("Quieter", "Leiser") } else { tr("Louder", "Lauter") };
                ui.label(RichText::new(format!("{what}: {why}. {} {:.0} %", tr("Normally", "Normal"), normal * 100.0)).size(12.5).color(p.accent));
            }
        });
    });
}

/// One moment in the history of the user's voice, as it was. The limit may change afterwards.
#[derive(Clone, Copy)]
pub struct Heard {
    pub score: f32,
    /// A voice was heard; a normal one has the score 0 and should still be visible
    pub speaking: bool,
}

/// Height of a bar, and is it above the limit? None: silence. Judged by the limit as it is now,
/// so that the colours always fit the line the user sees.
fn voice_bar(heard: Heard, limit: f32, height: f32) -> Option<(f32, bool)> {
    let bar = height * (heard.score / 2.0).clamp(0.0, 1.0);
    (heard.speaking || heard.score > 0.02).then_some((bar.max(5.0), heard.score > limit))
}

/// History of the user's voice with a draggable limit. `history`: one bar per
/// value, newest on the right; 0 = normal voice or silence, 2 = very loud.
pub fn voice_graph(ui: &mut Ui, history: &std::collections::VecDeque<Heard>, length: usize, limit: &mut f32, range: std::ops::RangeInclusive<f32>) {
    let p = colors(ui);
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), 132.0), Sense::click_and_drag());
    let response = response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let rect = outer.with_min_x(outer.left() + 74.0);
    let (low, height) = (rect.bottom() - 9.0, rect.height() - 18.0);
    let y = |v: f32| low - height * (v / 2.0).clamp(0.0, 1.0);
    if let Some(at) = response.interact_pointer_pos() {
        *limit = ((low - at.y) / height * 2.0).clamp(*range.start(), *range.end());
    }
    let painter = ui.painter_at(outer);
    painter.rect_filled(rect, 4.0, p.back);
    painter.rect_filled(rect.with_max_y(y(*limit)), 4.0, p.danger.gamma_multiply(0.10));
    for (value, name) in [(0.0, tr("normal", "normal")), (1.0, tr("loud", "laut")), (2.0, tr("very loud", "sehr laut"))] {
        painter.text(egui::pos2(outer.left(), y(value)), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.0), p.weak);
        painter.hline(rect.x_range(), y(value), Stroke::new(1.0, p.line));
    }
    let step = rect.width() / length as f32;
    for (i, heard) in history.iter().rev().take(length).enumerate() {
        let right = rect.right() - i as f32 * step;
        if let Some((bar, over)) = voice_bar(*heard, *limit, height) {
            let bar = egui::Rect::from_min_max(egui::pos2(right - step + 1.0, low - bar), egui::pos2(right, low));
            painter.rect_filled(bar, 1.0, if over { p.danger } else { p.accent });
        }
    }
    let at = y(*limit);
    painter.hline(rect.x_range(), at, Stroke::new(2.0, p.text));
    painter.circle_filled(egui::pos2(rect.right() - 12.0, at), 6.0, p.text);
    // above the line, below it at the very top
    let (side, gap) = if at - rect.top() > 22.0 { (egui::Align2::LEFT_BOTTOM, -4.0) } else { (egui::Align2::LEFT_TOP, 4.0) };
    painter.text(egui::pos2(rect.left() + 8.0, at + gap), side, tr("Warns from here", "Ab hier Warnung"), egui::FontId::proportional(12.0), p.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graph_shows_the_voice_and_not_the_limit() {
        let heard = |score, speaking| Heard { score, speaking };
        assert_eq!(voice_bar(heard(0.0, false), 1.0, 100.0), None, "silence");
        assert_eq!(voice_bar(heard(0.0, true), 1.0, 100.0), Some((5.0, false)), "a normal voice can be seen");
        let loud = |limit| voice_bar(heard(1.2, true), limit, 100.0).map(|(height, over)| (height.round(), over));
        assert_eq!(loud(1.3), Some((60.0, false)));
        // the limit moves: the bar stays as high as the voice was, only its colour follows
        assert_eq!(loud(0.7), Some((60.0, true)));
    }
}
