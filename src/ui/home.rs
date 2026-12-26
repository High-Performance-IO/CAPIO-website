//! The first page: where to go from here.

use eframe::egui::{self, ImageSource, RichText, Ui};

use super::fmt::quiet;
use super::{Act, App, Look, docs};

fn icon(name: &str) -> ImageSource<'static> {
    match name {
        "monitor" => egui::include_image!("../../assets/icons/monitor.svg"),
        "capio-cl" => egui::include_image!("../../assets/icons/capio-cl.svg"),
        "configuration" => egui::include_image!("../../assets/icons/configuration.svg"),
        "manual" => egui::include_image!("../../assets/icons/manual.svg"),
        "capio" => egui::include_image!("../../assets/icons/capio.svg"),
        "pycapio" => egui::include_image!("../../assets/icons/pycapio.svg"),
        "calf" => egui::include_image!("../../assets/icons/calf.svg"),
        _ => egui::include_image!("../../assets/icons/capio-tools.svg"),
    }
}

/// The components, with their icon, what they are, the folder of their manual and their repository.
const COMPONENTS: [(&str, &str, &str, &str, &str); 5] = [
    (
        "capio",
        "CAPIO",
        "Middleware that injects streaming into file-based workflows",
        "capio",
        "capio",
    ),
    (
        "capio-cl",
        "CAPIO-CL",
        "Coordination language of the workflows",
        "capiocl",
        "CAPIO-CL",
    ),
    (
        "pycapio",
        "PyCAPIO",
        "CAPIO for Python applications",
        "pycapio",
        "PyCAPIO",
    ),
    ("calf", "CALF", "Logging library", "calf", "CALF"),
    (
        "capio-tools",
        "capio-tools",
        "Monitor and configuration editors",
        "",
        "capio-tools",
    ),
];

/// The documentation of the components: a card each, with its guides.
pub fn show(app: &mut App, ui: &mut Ui, _look: &Look) {
    let manual = super::fmt::main_button(ui, "Open the manual  ↗");
    if ui
        .add(manual)
        .on_hover_text("All the components, for the releases and the development versions")
        .clicked()
    {
        app.acts.push(Act::Manual(docs::FIRST.into()));
    }
    ui.add_space(16.0);
    let columns = ((ui.available_width() + 14.0) / 360.0)
        .floor()
        .clamp(1.0, 3.0) as usize;
    let width = (ui.available_width() - 14.0 * (columns - 1) as f32) / columns as f32;
    for row in COMPONENTS.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            for (name, title, about, guide, repository) in row {
                // the row of cards is horizontal; what is in a card goes down
                super::style::card(ui).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 34.0);
                        ui.set_min_height(118.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Image::new(icon(name))
                                    .fit_to_exact_size(egui::vec2(36.0, 36.0)),
                            );
                            ui.vertical(|ui| {
                                ui.label(RichText::new(*title).font(super::style::title(15.0)));
                                ui.label(quiet(*about));
                            });
                        });
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            let repo =
                                format!("https://github.com/High-Performance-IO/{repository}");
                            if guide.is_empty() {
                                if ui.button("Documentation ↗").clicked() {
                                    app.acts.push(Act::Browse(format!(
                                        "{repo}/blob/master/docs/README.md"
                                    )));
                                }
                            } else {
                                for (text, which) in
                                    [("User guide", "user"), ("Developer guide", "developer")]
                                {
                                    if ui.button(text).clicked() {
                                        app.acts.push(Act::Manual(docs::guide(guide, which)));
                                    }
                                }
                            }
                            if ui.button("GitHub ↗").clicked() {
                                app.acts.push(Act::Browse(repo));
                            }
                        });
                    })
                });
            }
        });
        ui.add_space(14.0);
    }
}
