//! A surface to draw a graph on, which the user moves by dragging and zooms with Ctrl and the wheel.
//! The wheel alone still scrolls the page.

use eframe::egui::{self, Pos2, Rect, Response, Sense, Ui, Vec2};

/// Where the drawing is: what is at the origin, and how large.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub offset: Vec2,
    pub scale: f32,
    /// Whether the user moved it: then it is not fitted again.
    pub moved: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            offset: Vec2::ZERO,
            scale: 1.0,
            moved: false,
        }
    }
}

impl Camera {
    pub fn to_screen(self, rect: Rect, point: Pos2) -> Pos2 {
        rect.center() + self.offset + point.to_vec2() * self.scale
    }

    /// Show all of `bounds` in `rect`, no larger than `most`.
    pub fn fit(&mut self, rect: Rect, bounds: Rect, most: f32) {
        let room = rect.shrink(18.0).size();
        let size = bounds.size().max(Vec2::splat(1.0));
        self.scale = (room.x / size.x).min(room.y / size.y).min(most);
        self.offset = -bounds.center().to_vec2() * self.scale;
        self.moved = false;
    }

    pub fn zoom(&mut self, by: f32, around: Vec2) {
        let scale = (self.scale * by).clamp(0.1, 4.0);
        let by = scale / self.scale;
        self.offset = around + (self.offset - around) * by;
        self.scale = scale;
        self.moved = true;
    }
}

/// Take a rectangle of `size` for a drawing, and move `camera` as the user asks.
pub fn canvas(ui: &mut Ui, size: Vec2, camera: &mut Camera) -> (Response, Rect) {
    canvas_with(ui, size, camera, true)
}

/// As [`canvas`]; a drag pans only if `pan`, else the caller tells what it moves.
pub fn canvas_with(ui: &mut Ui, size: Vec2, camera: &mut Camera, pan: bool) -> (Response, Rect) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if pan && response.dragged() {
        camera.offset += response.drag_delta();
        camera.moved = true;
    }
    if response.hovered() {
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0
            && let Some(at) = ui.input(|i| i.pointer.hover_pos())
        {
            camera.zoom(zoom, at - rect.center());
        }
    }
    if response.double_clicked() {
        camera.moved = false;
    }
    ui.painter()
        .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
    (response, rect)
}

/// The buttons that zoom and fit a drawing. True if it must be fitted again.
pub fn controls(ui: &mut Ui, rect: Rect, camera: &mut Camera) -> bool {
    let mut fit = false;
    let at = Rect::from_min_size(
        rect.right_top() + egui::vec2(-34.0, 6.0),
        egui::vec2(28.0, 90.0),
    );
    // a child of its own, which takes no room where the page goes on below
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at));
    ui.scope(|ui| {
        ui.vertical(|ui| {
            if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                camera.zoom(1.25, Vec2::ZERO);
            }
            if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                camera.zoom(0.8, Vec2::ZERO);
            }
            if ui.small_button("⟲").on_hover_text("Fit").clicked() {
                fit = true;
            }
        });
    });
    fit
}

/// The distance from `p` to the segment from `a` to `b`.
pub fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// A dashed line from `a` to `b`.
pub fn dashed(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    stroke: egui::Stroke,
    dash: f32,
    gap: f32,
) {
    painter.extend(egui::Shape::dashed_line(&[a, b], stroke, dash, gap));
}

/// An arrow head at `to`, coming from `from`.
pub fn arrow_head(painter: &egui::Painter, from: Pos2, to: Pos2, color: egui::Color32, size: f32) {
    let direction = (to - from).normalized();
    let side = direction.rot90() * size * 0.5;
    let back = to - direction * size;
    painter.add(egui::Shape::convex_polygon(
        vec![to, back + side, back - side],
        color,
        egui::Stroke::NONE,
    ));
}
