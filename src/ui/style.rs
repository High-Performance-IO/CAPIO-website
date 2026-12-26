//! The look of the window: its fonts, its colours and its spacing, for the light and the dark theme.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Ui, Vec2,
};

/// The family of the titles.
pub const SEMIBOLD: &str = "semibold";

/// The colours of one theme.
#[derive(Clone, Copy)]
pub struct Palette {
    /// Behind everything: the page.
    pub page: Color32,
    /// The side bar.
    pub side: Color32,
    /// Cards and panels.
    pub card: Color32,
    /// The lines around cards and between parts.
    pub line: Color32,
    /// Fields, and what is set into a card.
    pub field: Color32,
    pub hover: Color32,
    pub text: Color32,
    pub strong: Color32,
    pub weak: Color32,
    pub accent: Color32,
    /// The accent, faint: behind what is chosen.
    pub chosen: Color32,
}

pub fn palette(dark: bool) -> Palette {
    let rgb = Color32::from_rgb;
    if dark {
        Palette {
            page: rgb(0x10, 0x13, 0x18),
            side: rgb(0x0b, 0x0d, 0x11),
            card: rgb(0x17, 0x1b, 0x22),
            line: rgb(0x27, 0x2d, 0x37),
            field: rgb(0x0f, 0x12, 0x17),
            hover: rgb(0x22, 0x28, 0x31),
            text: rgb(0xc9, 0xd1, 0xdb),
            strong: rgb(0xf3, 0xf5, 0xf8),
            weak: rgb(0x7d, 0x87, 0x95),
            accent: rgb(0x4d, 0x94, 0xff),
            chosen: Color32::from_rgba_unmultiplied(0x4d, 0x94, 0xff, 38),
        }
    } else {
        Palette {
            page: rgb(0xf5, 0xf6, 0xf8),
            side: rgb(0xec, 0xee, 0xf2),
            card: rgb(0xff, 0xff, 0xff),
            line: rgb(0xe1, 0xe4, 0xea),
            field: rgb(0xf8, 0xf9, 0xfb),
            hover: rgb(0xe8, 0xeb, 0xf0),
            text: rgb(0x33, 0x3b, 0x47),
            strong: rgb(0x0f, 0x17, 0x22),
            weak: rgb(0x6b, 0x74, 0x80),
            accent: rgb(0x1f, 0x6f, 0xe5),
            chosen: Color32::from_rgba_unmultiplied(0x1f, 0x6f, 0xe5, 28),
        }
    }
}

pub fn of(ui: &Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

/// Inter for the text, and its semibold for the titles. The fonts of egui stay after them, for the
/// symbols.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-SemiBold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    let fallbacks = fonts.families[&FontFamily::Proportional].clone();
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "Inter".into());
    let mut semibold = vec!["Inter-SemiBold".to_string()];
    semibold.extend(fallbacks);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold);
    ctx.set_fonts(fonts);
}

/// The font of titles, of `size`.
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

fn widget(fill: Color32, line: Color32, text: Color32, radius: u8) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, line),
        corner_radius: CornerRadius::same(radius),
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    }
}

fn style(base: &mut egui::Style, dark: bool) {
    let p = palette(dark);
    base.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.5)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
        (TextStyle::Heading, title(20.0)),
    ]
    .into();
    let spacing = &mut base.spacing;
    spacing.item_spacing = Vec2::new(8.0, 6.0);
    spacing.button_padding = Vec2::new(10.0, 4.0);
    spacing.interact_size = Vec2::new(40.0, 26.0);
    spacing.window_margin = Margin::same(18);
    spacing.menu_margin = Margin::same(6);
    spacing.combo_height = 280.0;
    spacing.indent = 16.0;

    let v = &mut base.visuals;
    *v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = None;
    v.weak_text_color = Some(p.weak);
    v.hyperlink_color = p.accent;
    v.panel_fill = p.page;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    let shadow = if dark { 120 } else { 28 };
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(shadow),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(shadow / 2),
    };
    v.faint_bg_color = if dark {
        Color32::from_rgb(0x1b, 0x20, 0x28)
    } else {
        Color32::from_rgb(0xf6, 0xf7, 0xf9)
    };
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.selection.bg_fill = p.chosen;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;

    let w = &mut v.widgets;
    w.noninteractive = widget(p.card, p.line, p.text, 6);
    w.inactive = widget(p.hover, Color32::TRANSPARENT, p.text, 6);
    w.inactive.weak_bg_fill = if dark {
        Color32::from_rgb(0x1f, 0x24, 0x2c)
    } else {
        Color32::from_rgb(0xee, 0xf0, 0xf4)
    };
    w.hovered = widget(p.hover, p.line, p.strong, 6);
    w.hovered.weak_bg_fill = p.hover;
    w.active = widget(p.chosen, p.accent, p.strong, 6);
    w.open = widget(p.hover, p.line, p.strong, 6);
}

/// The styles of both themes.
pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.style_mut_of(Theme::Dark, |s| style(s, true));
    ctx.style_mut_of(Theme::Light, |s| style(s, false));
}

/// A card: what goes together, on the page.
pub fn card(ui: &Ui) -> egui::Frame {
    let p = of(ui);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 14))
}

/// The title of a page, what it is, and its actions at the right.
pub fn header(ui: &mut Ui, title: &str, about: &str, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .font(self::title(22.0))
                    .color(of(ui).strong),
            );
            if !about.is_empty() {
                ui.label(egui::RichText::new(about).color(of(ui).weak));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
    });
    ui.add_space(14.0);
}

/// An item of the side bar: an icon, a name, and a count. True when clicked.
pub fn nav_item(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    count: Option<(String, Color32)>,
    chosen: bool,
) -> egui::Response {
    let p = of(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), egui::Sense::click());
    let painter = ui.painter();
    if chosen {
        painter.rect_filled(rect, 6, p.chosen);
    } else if response.hovered() {
        painter.rect_filled(rect, 6, p.hover);
    }
    let color = if chosen { p.strong } else { p.text };
    let icon_color = if chosen { p.accent } else { p.weak };
    let middle = rect.center().y;
    painter.text(
        egui::pos2(rect.left() + 12.0, middle),
        egui::Align2::LEFT_CENTER,
        icon,
        FontId::proportional(14.0),
        icon_color,
    );
    let font = if chosen {
        title(13.5)
    } else {
        FontId::proportional(13.5)
    };
    painter.text(
        egui::pos2(rect.left() + 36.0, middle),
        egui::Align2::LEFT_CENTER,
        name,
        font,
        color,
    );
    if let Some((count, tint)) = count {
        let galley = painter.layout_no_wrap(count, FontId::proportional(11.5), tint);
        let size = galley.size() + Vec2::new(12.0, 4.0);
        let pill = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 10.0 - size.x / 2.0, middle),
            size,
        );
        let fill = Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 30);
        painter.rect_filled(pill, 9, fill);
        painter.galley(pill.center() - galley.size() / 2.0, galley, tint);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The small title of a group of the side bar.
pub fn nav_section(ui: &mut Ui, name: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(
            egui::RichText::new(name.to_uppercase())
                .font(title(10.5))
                .color(of(ui).weak)
                .extra_letter_spacing(0.8),
        );
    });
    ui.add_space(2.0);
}
