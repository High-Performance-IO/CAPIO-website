//! The tool that writes the configuration file of the CAPIO server, one component at a time. The
//! options, their help and their limits come from CAPIO, which also checks the values and writes the
//! file. The window only says in which step each option is, and which ones come first.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::fmt::{self, Json, Tone, count, notice, quiet};
use super::{Act, App, Dialog, Pending, docs, workflow};

const BACKEND: &str = "capio.backend.selected";
const DISCOVERY: &str = "capio.discovery.selected";
const CONTROL: &str = "capio.control.";
/// The widest a text of help is, to be read without losing the line.
const READABLE: f32 = 720.0;
/// The width of a field or a list.
const FIELD: f32 = 420.0;
const SETTLE: Duration = Duration::from_millis(250);

/// A step: an option is in the first one that has the beginning of its key, and those that no step
/// has are in the last. The `first` ones show at once, the rest under More options.
struct Step {
    id: &'static str,
    title: &'static str,
    about: &'static str,
    of: &'static [&'static str],
    first: &'static [&'static str],
}

const STEPS: [Step; 7] = [
    Step {
        id: "backend",
        title: "Backend",
        about: "Communication between the servers.",
        of: &["capio.backend."],
        first: &[
            ".selected",
            ".control_url",
            ".auth_key",
            ".mtcl.protocol",
            ".mtcl.port",
        ],
    },
    Step {
        id: "discovery",
        title: "Discovery",
        about: "Method used by the servers to find each other.",
        of: &["capio.discovery."],
        first: &["."],
    },
    Step {
        id: "workflow",
        title: "Workflow",
        about: "CAPIO-CL file and options of the workflow.",
        of: &["capiocl."],
        first: &[".config_path", ".workflow_name", ".store_all_in_memory"],
    },
    Step {
        id: "files",
        title: "Storage",
        about: "Directories and memory used for the files.",
        of: &["capio.root", "capio.metadata_dir", "capio.storage."],
        first: &["capio.root", ".file_initial_size"],
    },
    Step {
        id: "control",
        title: "Control service",
        about: "Service of the server to which the Monitor connects.",
        of: &[CONTROL],
        first: &[".enabled", ".tailnet_port", ".token"],
    },
    Step {
        id: "speed",
        title: "Performance",
        about: "Cache sizes, timeouts and polling intervals.",
        of: &["capio.cache.", "capio.location.", "capio.polling."],
        first: &["capio.cache."],
    },
    Step {
        id: "other",
        title: "Debugging",
        about: "Options for debugging, and any option not listed in the other sections.",
        of: &[],
        first: &["."],
    },
];
const REVIEW: Step = Step {
    id: "review",
    title: "Summary",
    about: "Options that differ from the defaults, and the resulting file.",
    of: &[],
    first: &[],
};

/// What the choices mean, in a few words.
fn meaning(name: &str) -> &'static str {
    match name {
        "none" => "Single server, no communication",
        "mtcl" => "Servers on the same network, over MTCL",
        "mpi" => "MPI. Requires mpiexec",
        "mpisync" => "MPI with blocking receives. Requires mpiexec",
        "tailnet" => "Servers on different networks, over a Headscale tailnet",
        "mcast" => "UDP multicast",
        "fs" => "Token files in a shared directory",
        "headscale" => "Nodes of the tailnet. Requires the tailnet backend",
        _ => "",
    }
}

fn step_of(key: &str) -> &'static Step {
    STEPS
        .iter()
        .find(|s| s.of.iter().any(|start| key.starts_with(start)))
        .unwrap_or(&STEPS[STEPS.len() - 1])
}

#[derive(Default)]
pub struct Editor {
    options: Option<Vec<Value>>,
    /// The options are being read.
    asked: bool,
    /// What the user set, as text, by key. Kept while the window is open, the secrets too.
    values: BTreeMap<String, String>,
    yaml: String,
    error: String,
    note: String,
    search: String,
    step: &'static str,
    more: bool,
    due: Option<Instant>,
}

impl Editor {
    pub fn wants_options(&mut self) -> bool {
        let wants = self.options.is_none() && !self.asked;
        self.asked |= wants;
        wants
    }

    pub fn loaded(&mut self, result: Result<Value, String>) {
        self.asked = false;
        match result {
            Ok(options) => {
                self.options = Some(options.as_array().cloned().unwrap_or_default());
                self.check();
            }
            Err(error) => self.error = error,
        }
    }

    /// A new file, with the options already read.
    pub fn clear(&mut self) {
        let options = self.options.take();
        *self = Editor {
            options,
            ..Editor::default()
        };
        self.check();
    }

    pub fn tick(&mut self) {
        if self.due.is_some_and(|due| Instant::now() >= due) {
            self.check();
        }
    }

    fn changed(&mut self) {
        self.due = Some(Instant::now() + SETTLE);
    }

    /// Have CAPIO check the values and write the file.
    fn check(&mut self) {
        self.due = None;
        if self.options.is_none() {
            return;
        }
        match crate::configuration::compose(&self.values) {
            Ok(yaml) => (self.yaml, self.error) = (yaml, String::new()),
            Err(error) => self.error = error.to_string(),
        }
    }

    fn option(&self, key: &str) -> Option<&Value> {
        self.options.as_ref()?.iter().find(|o| o.s("key") == key)
    }

    /// What the server uses, as text: the value that is set, or the default.
    fn value(&self, key: &str) -> String {
        if let Some(set) = self.values.get(key) {
            return set.clone();
        }
        self.option(key)
            .map_or(String::new(), |o| text(&o["default"]))
    }

    /// Set an option; an empty value, or a choice that is the default, is an option that is not set.
    fn set(&mut self, key: &str, picked: String, choice: bool) {
        let default = self
            .option(key)
            .map(|o| text(&o["default"]))
            .unwrap_or_default();
        if picked.is_empty() || (choice && picked == default) {
            self.values.remove(key);
        } else {
            self.values.insert(key.to_string(), picked.clone());
        }
        // the tailnet has its own discovery, which works with nothing else
        if key == BACKEND {
            if picked == "tailnet" {
                self.values.insert(DISCOVERY.into(), "headscale".into());
            } else if picked == "none"
                || self.values.get(DISCOVERY).is_some_and(|d| d == "headscale")
            {
                self.values.remove(DISCOVERY);
            }
        }
        self.changed();
    }

    fn steps(&self) -> Vec<&'static Step> {
        let discovery = self.value(BACKEND) != "none" || self.values.contains_key(DISCOVERY);
        STEPS
            .iter()
            .filter(|s| s.id != "discovery" || discovery)
            .chain([&REVIEW])
            .collect()
    }

    fn current(&self) -> &'static Step {
        let all = self.steps();
        all.iter()
            .find(|s| s.id == self.step)
            .copied()
            .unwrap_or(all[0])
    }

    fn show_step(&mut self, id: &'static str) {
        (self.step, self.search, self.more) = (id, String::new(), false);
    }

    /// The step of the option that CAPIO refuses, from its message.
    fn wrong(&self) -> &'static str {
        if self.error.is_empty() {
            return "";
        }
        let key = self
            .values
            .keys()
            .find(|k| self.error.contains(&format!("'{k}'")));
        key.map_or("", |key| step_of(key).id)
    }

    /// Whether the option matters with what is chosen: that of another backend, or of a part that
    /// is off, does not. One that is set always shows.
    fn matters(&self, key: &str) -> bool {
        if self.values.contains_key(key) {
            return true;
        }
        if let Some((part, rest)) = key.split_once(".config.")
            && let Some((name, _)) = rest.split_once('.')
        {
            return self.value(&format!("{part}.selected")) == name;
        }
        if key == format!("{CONTROL}tailnet_port") && self.value(BACKEND) != "tailnet" {
            return false;
        }
        let names: Vec<&str> = key.split('.').collect();
        for n in (1..names.len()).rev() {
            let above = format!("{}.enabled", names[..n].join("."));
            if above != key && self.option(&above).is_some() && self.value(&above) != "true" {
                return false;
            }
        }
        true
    }

    /// What the server would refuse when it starts, and the check of the file cannot tell.
    fn warnings(&self, id: &str) -> Vec<&'static str> {
        let has = |key: &str| self.values.get(key).is_some_and(|v| !v.is_empty());
        let tailnet = self.value(BACKEND) == "tailnet";
        let found = self.value(DISCOVERY) == "headscale";
        let control = self.value(&format!("{CONTROL}enabled")) == "true";
        let reachable = ["mtcl", "tailnet"].contains(&self.value(BACKEND).as_str());
        let mut said = Vec::new();
        if id == "backend" && tailnet && !has("capio.backend.config.tailnet.control_url") {
            said.push("The tailnet backend requires control_url.");
        }
        if id == "discovery" && tailnet != found {
            said.push("The tailnet backend and the headscale discovery must be selected together.");
        }
        if id == "control" && control && reachable && !has(&format!("{CONTROL}token")) {
            said.push("A token is required: without it the servers do not start. It is a password between them and the Monitor. Choose any long text, or generate it.");
        }
        if id == "control" && control && !reachable {
            said.push("The Monitor needs the mtcl backend, also for a single server, or the tailnet backend.");
        }
        said
    }

    fn open(&mut self) -> Result<String, String> {
        let Some(file) = rfd::FileDialog::new()
            .set_title("Open a configuration")
            .add_filter("CAPIO configuration (YAML)", &["yaml", "yml"])
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return Ok(String::new());
        };
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let content = std::fs::read_to_string(&file).map_err(|error| format!("{name}: {error}"))?;
        let values =
            crate::configuration::settings(&content).map_err(|error| format!("{name}: {error}"))?;
        self.values = (values.as_object().into_iter().flatten())
            .map(|(key, value)| (key.clone(), text(value)))
            .filter(|(_, value)| !value.is_empty())
            .collect();
        (self.note, self.step, self.search) = (String::new(), "review", String::new());
        self.check();
        Ok(format!("{name} opened."))
    }
}

/// A value as the fields have it.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A short name: the key without what the step already says.
fn label(key: &str) -> String {
    let mut text = key
        .strip_prefix("capiocl.")
        .or_else(|| key.strip_prefix("capio."))
        .unwrap_or(key);
    for part in ["backend.", "discovery.", "control.", "storage."] {
        if let Some(rest) = text.strip_prefix(part) {
            text = rest;
            break;
        }
    }
    if let Some(rest) = text.strip_prefix("config.")
        && let Some((_, rest)) = rest.split_once('.')
    {
        text = rest;
    }
    let mut words: Vec<String> = text.split(['.', '_']).map(String::from).collect();
    match words.last().map(String::as_str) {
        Some("ms") => *words.last_mut().expect("a word") = "(ms)".into(),
        Some("us") => *words.last_mut().expect("a word") = "(µs)".into(),
        _ => {}
    }
    for word in &mut words {
        if ["url", "ip", "api"].contains(&word.as_str()) {
            *word = word.to_uppercase();
        }
    }
    let joined = words.join(" ");
    let mut chars = joined.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The names that the help puts in quotes, when CAPIO accepts others too.
fn names(o: &Value) -> Vec<String> {
    let choices = fmt::strings(o.list("choices"));
    if !choices.is_empty() {
        return choices.into_iter().map(String::from).collect();
    }
    let mut found: Vec<String> = Vec::new();
    for name in o.s("help").split('\'').skip(1).step_by(2) {
        if !name.is_empty()
            && name.chars().all(|c| c.is_ascii_lowercase())
            && !found.iter().any(|f| f == name)
        {
            found.push(name.to_string());
        }
    }
    found
}

/// A token that nobody can guess.
fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|error| format!("Cannot generate a token: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn problem(ui: &mut Ui, error: &str, key: &str) {
    if error.contains(&format!("'{key}'")) {
        notice(ui, Tone::Bad, error);
    }
}

fn help(ui: &mut Ui, o: &Value, acts: &mut Vec<Act>) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(ui.available_width().min(READABLE));
        ui.label(quiet(o.s("help")).small());
        if let Some(place) = docs::option(o.s("key"))
            && ui.small_button("Manual ↗").clicked()
        {
            acts.push(Act::Manual(place));
        }
    });
}

/// The field of an option. It gives the new value when the user changes it, and whether it is a choice.
fn field(ed: &Editor, ui: &mut Ui, o: &Value, acts: &mut Vec<Act>) -> Option<(String, bool)> {
    let key = o.s("key");
    let mut changed = None;
    if key.ends_with(".selected") {
        let chosen = ed.value(key);
        let mut all = names(o);
        if !all.contains(&chosen) {
            all.push(chosen.clone());
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            for name in &all {
                let on = *name == chosen;
                // a tile: the name, and what it means under it
                let p = super::style::of(ui);
                let mut job = egui::text::LayoutJob::default();
                let name_color = if on { p.accent } else { p.strong };
                job.append(
                    name,
                    0.0,
                    egui::TextFormat::simple(super::style::title(13.5), name_color),
                );
                if !meaning(name).is_empty() {
                    let font = egui::FontId::proportional(12.0);
                    job.append(
                        &format!("\n{}", meaning(name)),
                        0.0,
                        egui::TextFormat::simple(font, p.weak),
                    );
                }
                let tile = egui::Button::new(job)
                    .fill(if on { p.chosen } else { p.card })
                    .stroke(egui::Stroke::new(1.0, if on { p.accent } else { p.line }))
                    .corner_radius(8)
                    .min_size(egui::vec2(200.0, 52.0));
                if ui.add(tile).clicked() && !on {
                    changed = Some((name.clone(), true));
                }
            }
        });
        help(ui, o, acts);
        problem(ui, &ed.error, key);
        return changed;
    }
    let set = ed.values.get(key).cloned().unwrap_or_default();
    let by = if o.b("chosen_by_server") {
        "chosen by the server".to_string()
    } else {
        text(&o["default"])
    };
    let name = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label(key)).strong());
            ui.label(RichText::new(key).weak().small().monospace());
        });
        ui.add_space(fmt::LABEL_GAP);
    };
    if o["default"].is_boolean() && !o.b("chosen_by_server") {
        // the box and its name on one line: a box alone on a line says nothing
        let mut on = ed.value(key) == "true";
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut on, RichText::new(label(key)).strong())
                .changed()
            {
                changed = Some((on.to_string(), true));
            }
            ui.label(RichText::new(key).weak().small().monospace());
        });
    } else if o["default"].is_boolean() {
        name(ui);
        let shown = match set.as_str() {
            "true" => "yes",
            "false" => "no",
            _ => by.as_str(),
        };
        egui::ComboBox::from_id_salt(key)
            .selected_text(shown)
            .width(FIELD)
            .show_ui(ui, |ui| {
                for (id, name) in [("", by.as_str()), ("true", "yes"), ("false", "no")] {
                    if ui.selectable_label(set == id, name).clicked() && set != id {
                        changed = Some((id.to_string(), false));
                    }
                }
            });
    } else {
        name(ui);
        ui.horizontal(|ui| {
            let mut typed = set.clone();
            let edit = egui::TextEdit::singleline(&mut typed)
                .hint_text(by.as_str())
                .password(o.b("secret"))
                .desired_width(FIELD.min(ui.available_width() - 100.0));
            if ui.add(edit).changed() {
                changed = Some((typed, false));
            }
            if key == format!("{CONTROL}token") && set.is_empty() && ui.button("Generate").clicked()
            {
                match new_token() {
                    Ok(token) => changed = Some((token, false)),
                    Err(error) => eprintln!("{error}"),
                }
            }
        });
    }
    help(ui, o, acts);
    problem(ui, &ed.error, key);
    changed
}

/// The options of a step, those that come first, and the others under More options.
fn questions(
    ed: &Editor,
    ui: &mut Ui,
    step: &Step,
    acts: &mut Vec<Act>,
    more: &mut bool,
) -> Vec<(String, String, bool)> {
    let mut changes = Vec::new();
    for text in ed.warnings(step.id) {
        notice(ui, Tone::Warn, text);
    }
    let options = ed.options.as_deref().unwrap_or_default();
    let mut here: Vec<Value> = options
        .iter()
        .filter(|o| step_of(o.s("key")).id == step.id && ed.matters(o.s("key")))
        .cloned()
        .collect();
    // the keys that only CAPIO-CL knows, from a file that was opened
    if step.id == "workflow" {
        for key in ed.values.keys().filter(|k| ed.option(k).is_none()) {
            here.push(serde_json::json!({"key": key, "default": "", "help": "CAPIO-CL option not recognised by this version.", "choices": []}));
        }
    }
    let (first, rest): (Vec<&Value>, Vec<&Value>) = here
        .iter()
        .partition(|o| step.first.iter().any(|part| o.s("key").contains(part)));
    let open = ed.more
        || rest
            .iter()
            .any(|o| ed.error.contains(&format!("'{}'", o.s("key"))));
    let mut one = |ui: &mut Ui, o: &Value, i: usize| {
        if i > 0 {
            ui.add_space(fmt::FORM_GAP / 2.0);
            ui.separator();
            ui.add_space(fmt::FORM_GAP / 2.0);
        }
        if let Some((v, choice)) = field(ed, ui, o, acts) {
            changes.push((o.s("key").to_string(), v, choice));
        }
    };
    for (i, o) in first.iter().enumerate() {
        one(ui, o, i);
    }
    if !rest.is_empty() {
        ui.add_space(fmt::FORM_GAP);
        let set = rest
            .iter()
            .filter(|o| ed.values.contains_key(o.s("key")))
            .count();
        let text = if open {
            "Fewer options".to_string()
        } else if set > 0 {
            format!("More options ({}, {set} set)", rest.len())
        } else {
            format!("More options ({})", rest.len())
        };
        if ui.button(text).clicked() {
            *more = !open;
        }
    }
    if open {
        ui.add_space(fmt::FORM_GAP / 2.0);
        for (i, o) in rest.iter().enumerate() {
            one(ui, o, i + first.len().min(1));
        }
    }
    changes
}

fn review(app: &mut App, ui: &mut Ui) -> Option<&'static str> {
    let ed = &app.settings;
    let options = ed.options.as_deref().unwrap_or_default();
    let secret: BTreeSet<&str> = options
        .iter()
        .filter(|o| o.b("secret"))
        .map(|o| o.s("key"))
        .collect();
    let mut go = None;
    let parts: Vec<&Step> = ed
        .steps()
        .into_iter()
        .filter(|s| s.id != REVIEW.id)
        .collect();
    for part in &parts {
        for text in ed.warnings(part.id) {
            notice(ui, Tone::Warn, text);
        }
    }
    egui::Grid::new("summary")
        .num_columns(2)
        .spacing([28.0, 14.0])
        .show(ui, |ui| {
            for part in &parts {
                if ui.link(RichText::new(part.title).strong()).clicked() {
                    go = Some(part.id);
                }
                ui.vertical(|ui| {
                    let keys: Vec<&String> = ed
                        .values
                        .keys()
                        .filter(|k| step_of(k).id == part.id)
                        .collect();
                    if keys.is_empty() {
                        ui.label(quiet("defaults"));
                    }
                    for key in keys {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(key).weak().monospace());
                            ui.label(if secret.contains(key.as_str()) {
                                "••••••".to_string()
                            } else {
                                ed.values[key].clone()
                            });
                        });
                    }
                });
                ui.end_row();
            }
        });
    ui.add_space(fmt::FORM_GAP);
    if ed.values.is_empty() {
        notice(
            ui,
            Tone::Plain,
            "All options have their default value. No configuration file is required.",
        );
        return go;
    }
    let good = format!("✓ Valid, {}", count(ed.values.len(), "setting"));
    let (copy, save) = workflow::result(ui, "capio.yaml", &ed.yaml, &ed.error, &ed.note, &good);
    if secret.iter().any(|key| ed.values.contains_key(*key)) {
        notice(
            ui,
            Tone::Warn,
            "The file contains a secret. Restrict its permissions: chmod 600 capio.yaml",
        );
    }
    ui.horizontal(|ui| {
        ui.label(quiet("Usage:"));
        ui.label(RichText::new("capio_server capio.yaml").monospace());
    });
    if copy {
        ui.ctx().copy_text(ed.yaml.clone());
        app.say("Copied.", true);
    }
    if save {
        match workflow::save(&app.settings.yaml, "capio.yaml") {
            Ok(done) if !done.is_empty() => app.say(done, true),
            Ok(_) => {}
            Err(error) => app.say(error, false),
        }
    }
    go
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.settings.options.is_none() {
        if app.settings.error.is_empty() {
            ui.label(quiet("Loading…"));
        } else {
            notice(ui, Tone::Bad, &app.settings.error);
        }
        return;
    }
    let mut go: Option<&'static str> = None;
    let mut open = false;
    let mut new = false;
    let mut next = false;
    let mut acts = Vec::new();
    let mut changes = Vec::new();
    let mut more = app.settings.more;
    ui.horizontal_top(|ui| {
        // the steps, the search and the files
        ui.vertical(|ui| {
            ui.set_width(200.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let ed = &app.settings;
            let (current, bad) = (ed.current().id, ed.wrong());
            for (i, s) in ed.steps().iter().enumerate() {
                let mark = if s.id == bad {
                    "!".to_string()
                } else {
                    (i + 1).to_string()
                };
                let mut text = RichText::new(format!("{mark}  {}", s.title));
                if s.id == bad {
                    text = text.color(fmt::tone(ui, Tone::Bad));
                }
                let on = s.id == current && ed.search.trim().is_empty();
                if ui
                    .add(egui::Button::selectable(on, text).min_size(egui::vec2(190.0, 26.0)))
                    .clicked()
                {
                    go = Some(s.id);
                }
            }
            ui.add_space(16.0);
            let search = ui.add(
                egui::TextEdit::singleline(&mut app.settings.search)
                    .hint_text("Search options ( / )")
                    .desired_width(190.0),
            );
            if std::mem::take(&mut app.focus_filter) {
                search.request_focus();
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                open = ui.button("Open…").clicked();
                new = ui.button("New").clicked();
            });
        });
        ui.add_space(12.0);
        // the step in a card, so that its fields stand out from the page
        super::style::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            // the row of the page lays out from left to right, and the card from the top down
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let ed = &app.settings;
                if !ed.search.trim().is_empty() {
                    let words: Vec<String> = ed
                        .search
                        .to_lowercase()
                        .split_whitespace()
                        .map(String::from)
                        .collect();
                    let options = ed.options.as_deref().unwrap_or_default();
                    let found: Vec<&Value> = options
                        .iter()
                        .filter(|o| {
                            let all =
                                format!("{} {} {}", o.s("key"), label(o.s("key")), o.s("help"))
                                    .to_lowercase();
                            words.iter().all(|w| all.contains(w))
                        })
                        .collect();
                    ui.heading(format!("{} found", count(found.len(), "option")));
                    for (i, o) in found.into_iter().enumerate() {
                        ui.add_space(if i == 0 { 12.0 } else { fmt::FORM_GAP / 2.0 });
                        if i > 0 {
                            ui.separator();
                            ui.add_space(fmt::FORM_GAP / 2.0);
                        }
                        if let Some((v, choice)) = field(ed, ui, o, &mut acts) {
                            changes.push((o.s("key").to_string(), v, choice));
                        }
                    }
                    return;
                }
                let all = ed.steps();
                let step = ed.current();
                let at = all.iter().position(|s| s.id == step.id).unwrap_or(0);
                ui.label(quiet(format!("Step {} of {}", at + 1, all.len())));
                ui.heading(step.title);
                ui.label(quiet(step.about));
                ui.add_space(fmt::FORM_GAP);
                if step.id == REVIEW.id {
                    go = review(app, ui).or(go);
                } else {
                    changes = questions(ed, ui, step, &mut acts, &mut more);
                }
                ui.add_space(fmt::FORM_GAP);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if at > 0 && ui.button("Back").clicked() {
                        go = Some(all[at - 1].id);
                    }
                    if step.id != REVIEW.id {
                        if ui.button("Go to summary").clicked() {
                            go = Some(REVIEW.id);
                        }
                        if ui
                            .add(fmt::main_button(
                                ui,
                                &format!("Next: {}", all[at + 1].title),
                            ))
                            .clicked()
                        {
                            next = true;
                        }
                    }
                });
            });
        });
    });
    app.acts.extend(acts);
    let ed = &mut app.settings;
    ed.more = more;
    for (key, value, choice) in changes {
        ed.set(&key, value, choice);
    }
    // CAPIO checks what the step has before the next one
    if next {
        ed.check();
        let all = ed.steps();
        let current = ed.current().id;
        if ed.wrong() != current
            && let Some(at) = all.iter().position(|s| s.id == current)
        {
            go = all.get(at + 1).map(|s| s.id);
        }
    }
    if let Some(id) = go {
        ed.show_step(id);
    }
    if open {
        match app.settings.open() {
            Ok(done) if !done.is_empty() => app.say(done, true),
            Ok(_) => {}
            Err(error) => app.say(error, false),
        }
    }
    if new {
        if app.settings.values.is_empty() {
            app.settings.clear();
        } else {
            app.dialog = Some(Dialog::Confirm {
                title: "Discard the current file?".into(),
                items: Vec::new(),
                text: "Changes that were not saved are lost.".into(),
                action: "New file".into(),
                then: Pending::NewSettings,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_named_without_what_their_step_says() {
        assert_eq!(
            label("capio.backend.config.tailnet.control_url"),
            "Control URL"
        );
        assert_eq!(label("capio.polling.interval_ms"), "Polling interval (ms)");
        assert_eq!(label("capiocl.workflow_name"), "Workflow name");
        assert_eq!(step_of("capio.storage.file_initial_size").id, "files");
        assert_eq!(step_of("capio.log.level").id, "other");
    }

    #[test]
    fn a_token_is_long_and_new() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
