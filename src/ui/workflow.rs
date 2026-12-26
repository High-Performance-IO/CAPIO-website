//! The tool that writes a CAPIO-CL file. The window keeps what the user chose; CAPIO-CL checks it
//! and writes the file.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::canvas::{self, Camera};
use super::fmt::{
    self, FORM_GAP as GAP, Json, Tone, clean, count, form_hint as hint, form_label as label,
    notice, panel, panel_with, quiet,
};
use super::{Act, App, Dialog, Pending, store};

const DRAFT: &str = "workflow-draft.json";
/// How long the window waits after a change before it checks the workflow.
const SETTLE: Duration = Duration::from_millis(250);

static LAST_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn new_id() -> String {
    let n = LAST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{n}", crate::format::now_ms())
}

/// A file of the workflow, as the form has it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Rule {
    id: String,
    target: String,
    excluded: bool,
    /// `file` or `dir`.
    kind: String,
    producers: String,
    consumers: String,
    commit: String,
    closes: String,
    deps: String,
    files: String,
    mode: String,
    media: String,
    permanent: bool,
    home: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            id: new_id(),
            target: String::new(),
            excluded: false,
            kind: "file".into(),
            producers: String::new(),
            consumers: String::new(),
            commit: "on_termination".into(),
            closes: String::new(),
            deps: String::new(),
            files: String::new(),
            mode: "update".into(),
            media: "fs".into(),
            permanent: false,
            home: String::new(),
        }
    }
}

/// A name for a list of paths.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Group {
    id: String,
    name: String,
    paths: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Draft {
    name: String,
    configuration: String,
    groups: Vec<Group>,
    rules: Vec<Rule>,
}

impl Default for Draft {
    fn default() -> Self {
        Draft {
            name: "my_workflow".into(),
            configuration: String::new(),
            groups: Vec::new(),
            rules: Vec::new(),
        }
    }
}

/// The names in a list that commas or spaces separate, once each.
fn names(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for name in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|n| !n.is_empty())
    {
        if !found.iter().any(|f| f == name) {
            found.push(name.to_string());
        }
    }
    found
}

/// The lines of a text that are not empty, once each.
fn lines(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !found.iter().any(|f| f == line) {
            found.push(line.to_string());
        }
    }
    found
}

// ---- between the form and a CAPIO-CL document

pub fn to_document(draft: &Draft) -> Value {
    let graph: Vec<Value> = draft
        .rules
        .iter()
        .map(|r| {
            let mut rule = Map::new();
            if r.excluded {
                rule.insert("exclude".into(), json!(true));
                if names(&format!("{} {}", r.producers, r.consumers)).is_empty() {
                    return json!({ r.target.trim(): rule });
                }
            }
            let commit = if r.commit == "on_close" && !r.closes.is_empty() {
                format!("on_close:{}", r.closes)
            } else {
                r.commit.clone()
            };
            let mut streaming = Map::new();
            streaming.insert("commit".into(), json!(commit));
            streaming.insert("mode".into(), json!(r.mode));
            if r.commit == "on_file" {
                streaming.insert("file_deps".into(), json!(lines(&r.deps)));
            }
            if r.kind == "dir" && !r.files.is_empty() {
                let files = r.files.parse::<i64>().map_or(json!(r.files), |n| json!(n));
                streaming.insert("n_files".into(), files);
            }
            let mut storage = Map::new();
            storage.insert("media".into(), json!(r.media));
            storage.insert("permanent".into(), json!(r.permanent));
            if !r.home.trim().is_empty() {
                storage.insert("home_node".into(), json!(r.home.trim()));
            }
            rule.insert("type".into(), json!(r.kind));
            rule.insert("producers".into(), json!(names(&r.producers)));
            rule.insert("consumers".into(), json!(names(&r.consumers)));
            rule.insert("streaming".into(), Value::Object(streaming));
            rule.insert("storage".into(), Value::Object(storage));
            json!({ r.target.trim(): rule })
        })
        .collect();
    let mut document = Map::new();
    document.insert("version".into(), json!("2.0"));
    document.insert("name".into(), json!(draft.name.trim()));
    if !draft.configuration.trim().is_empty() {
        document.insert("configuration".into(), json!(draft.configuration.trim()));
    }
    if !draft.groups.is_empty() {
        let aliases: Map<String, Value> = draft
            .groups
            .iter()
            .map(|g| (g.name.trim().to_string(), json!(lines(&g.paths))))
            .collect();
        document.insert("aliases".into(), Value::Object(aliases));
    }
    document.insert("graph".into(), Value::Array(graph));
    Value::Object(document)
}

pub fn from_document(document: &Value) -> Draft {
    let joined = |list: &[Value], by: &str| fmt::strings(list).join(by);
    let groups = (document["aliases"].as_object().into_iter().flatten())
        .map(|(name, paths)| Group {
            id: new_id(),
            name: name.clone(),
            paths: joined(
                paths.as_array().map(Vec::as_slice).unwrap_or_default(),
                "\n",
            ),
        })
        .collect();
    let rules = document
        .list("graph")
        .iter()
        .filter_map(|item| {
            let (target, rule) = item.as_object()?.iter().next()?;
            let (streaming, storage) = (&rule["streaming"], &rule["storage"]);
            let commit = streaming["commit"].as_str().unwrap_or("on_termination");
            let (commit, closes) = commit.split_once(':').unwrap_or((commit, ""));
            let mode = match streaming["mode"].as_str() {
                Some(mode) => mode.to_string(),
                None if !rule["streaming"].is_null() => "no_update".into(),
                None => "update".into(),
            };
            Some(Rule {
                target: target.clone(),
                excluded: rule.b("exclude"),
                kind: rule["type"].as_str().unwrap_or("file").to_string(),
                producers: joined(rule.list("producers"), ", "),
                consumers: joined(rule.list("consumers"), ", "),
                commit: commit.to_string(),
                closes: closes.to_string(),
                deps: joined(streaming.list("file_deps"), "\n"),
                files: match &streaming["n_files"] {
                    Value::Null => String::new(),
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                },
                mode,
                media: storage["media"].as_str().unwrap_or("fs").to_string(),
                permanent: storage.b("permanent"),
                home: storage.s("home_node").to_string(),
                ..Rule::default()
            })
        })
        .collect();
    Draft {
        name: document.s("name").to_string(),
        configuration: document.s("configuration").to_string(),
        groups,
        rules,
    }
}

/// What the form lacks, which a document cannot even say. The rest is for CAPIO-CL to tell.
pub fn lacks(draft: &Draft) -> Option<String> {
    let twice = |all: &[String]| -> Option<String> {
        let mut seen = BTreeSet::new();
        all.iter().find(|name| !seen.insert(name.as_str())).cloned()
    };
    let targets: Vec<String> = draft
        .rules
        .iter()
        .map(|r| r.target.trim().to_string())
        .collect();
    let named: Vec<String> = draft
        .groups
        .iter()
        .map(|g| g.name.trim().to_string())
        .collect();
    if targets.iter().any(String::is_empty) {
        return Some("The path of a file is missing.".into());
    }
    if named.iter().any(String::is_empty) {
        return Some("The name of a group is missing.".into());
    }
    if let Some(target) = twice(&targets) {
        return Some(format!("{target} is defined more than once."));
    }
    if let Some(name) = twice(&named) {
        return Some(format!("The group {name} is defined more than once."));
    }
    let active = draft.rules.iter().filter(|r| !r.excluded);
    if let Some(r) = active
        .clone()
        .find(|r| r.commit == "on_file" && lines(&r.deps).is_empty())
    {
        return Some(format!(
            "{}: the commit rule on_file requires at least one file.",
            r.target
        ));
    }
    if let Some(r) = active
        .clone()
        .find(|r| r.commit == "n_files" && r.files.is_empty())
    {
        return Some(format!(
            "{}: the commit rule n_files requires the number of files.",
            r.target
        ));
    }
    None
}

/// Check `draft` with CAPIO-CL: the file it writes, or what is wrong.
fn written(draft: &Draft) -> Result<String, String> {
    if let Some(missing) = lacks(draft) {
        return Err(missing);
    }
    let text = to_document(draft).to_string();
    let reply = crate::native::workflow(&text).map_err(|error| error.to_string())?;
    Ok(reply.s("yaml").to_string())
}

/// How many files name the group.
fn uses(draft: &Draft, name: &str) -> usize {
    let named = |r: &&Rule| {
        r.target.trim() == name
            || (r.commit == "on_file" && lines(&r.deps).iter().any(|d| d == name))
    };
    draft.rules.iter().filter(named).count()
}

// ---- the dialog of a file or a group. It works on a copy, which goes in the draft when it is saved.

enum Item {
    Rule(Box<Rule>),
    Group(Group),
}

pub struct Entry {
    it: Item,
    /// Whether it is in the draft already.
    known: bool,
    error: String,
    /// What is typed in the fields of the producers and the consumers, not added yet.
    typed: [String; 2],
}

impl Entry {
    fn title(&self) -> String {
        let what = if matches!(self.it, Item::Rule(_)) {
            "file"
        } else {
            "group"
        };
        format!("{} {what}", if self.known { "Edit" } else { "Add" })
    }

    /// What was typed and not added is not lost when the dialog is saved.
    fn settle(&mut self) {
        if let Item::Rule(r) = &mut self.it {
            for (i, field) in [&mut r.producers, &mut r.consumers].into_iter().enumerate() {
                let typed = std::mem::take(&mut self.typed[i]);
                *field = names(&format!("{field} {typed}")).join(", ");
            }
        }
    }
}

pub struct Editor {
    draft: Draft,
    editing: Option<Entry>,
    yaml: String,
    error: String,
    note: String,
    /// When the draft must be checked, after it changed.
    due: Option<Instant>,
    camera: Camera,
    /// What the places of the flow are of, and the places.
    drawn: String,
    places: HashMap<String, (Pos2, f32)>,
}

impl Editor {
    /// The draft that was kept, or a new one.
    pub fn begin() -> Editor {
        let draft = store::read(DRAFT).and_then(|text| serde_json::from_str(&text).ok());
        Editor {
            draft: draft.unwrap_or_default(),
            ..Editor::blank()
        }
    }

    pub fn blank() -> Editor {
        store::remove(DRAFT);
        Editor {
            draft: Draft::default(),
            editing: None,
            yaml: String::new(),
            error: String::new(),
            note: String::new(),
            due: None,
            camera: Camera::default(),
            drawn: String::new(),
            places: HashMap::new(),
        }
    }

    pub fn editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Keep the draft, and have CAPIO-CL check it and write the file.
    pub fn check(&mut self) {
        self.due = None;
        if let Ok(text) = serde_json::to_string(&self.draft) {
            store::write(DRAFT, &text);
        }
        match written(&self.draft) {
            Ok(yaml) => (self.yaml, self.error) = (yaml, String::new()),
            Err(error) => self.error = error,
        }
    }

    fn changed(&mut self) {
        self.due = Some(Instant::now() + SETTLE);
    }

    /// Check the draft if it changed a while ago.
    pub fn tick(&mut self) {
        if self.due.is_some_and(|due| Instant::now() >= due) {
            self.check();
        }
    }

    pub fn edit_rule(&mut self, id: Option<String>) {
        let known = id
            .as_ref()
            .and_then(|id| self.draft.rules.iter().find(|r| &r.id == id))
            .cloned();
        self.editing = Some(Entry {
            known: known.is_some(),
            it: Item::Rule(Box::new(known.unwrap_or_default())),
            error: String::new(),
            typed: Default::default(),
        });
    }

    fn edit_group(&mut self, id: Option<String>) {
        let known = id
            .as_ref()
            .and_then(|id| self.draft.groups.iter().find(|g| &g.id == id))
            .cloned();
        self.editing = Some(Entry {
            known: known.is_some(),
            it: Item::Group(known.unwrap_or_else(|| Group {
                id: new_id(),
                ..Group::default()
            })),
            error: String::new(),
            typed: Default::default(),
        });
    }

    /// The draft with what the dialog has. A group that changes its name changes it where it is used.
    fn with_entry(&self, entry: &Entry) -> Draft {
        let mut next = self.draft.clone();
        match &entry.it {
            Item::Rule(rule) => match next.rules.iter_mut().find(|r| r.id == rule.id) {
                Some(old) => *old = (**rule).clone(),
                None => next.rules.push((**rule).clone()),
            },
            Item::Group(group) => {
                let before = next
                    .groups
                    .iter()
                    .find(|g| g.id == group.id)
                    .map(|g| g.name.trim().to_string());
                match next.groups.iter_mut().find(|g| g.id == group.id) {
                    Some(old) => *old = group.clone(),
                    None => next.groups.push(group.clone()),
                }
                let after = group.name.trim();
                if let Some(before) =
                    before.filter(|b| !b.is_empty() && !after.is_empty() && b != after)
                {
                    for r in &mut next.rules {
                        if r.target.trim() == before {
                            r.target = after.to_string();
                        }
                        let deps: Vec<String> = lines(&r.deps)
                            .into_iter()
                            .map(|d| if d == before { after.to_string() } else { d })
                            .collect();
                        r.deps = deps.join("\n");
                    }
                }
            }
        }
        next
    }

    fn open(&mut self) -> Result<String, String> {
        let Some(file) = rfd::FileDialog::new()
            .set_title("Open a workflow")
            .add_filter("CAPIO-CL (YAML or JSON)", &["yaml", "yml", "json"])
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return Ok(String::new());
        };
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = std::fs::read_to_string(&file).map_err(|error| format!("{name}: {error}"))?;
        let reply = crate::native::workflow(&text).map_err(|error| format!("{name}: {error}"))?;
        self.draft = from_document(&reply["document"]);
        let version = reply.s("version");
        self.note = if version == "2.0" {
            String::new()
        } else {
            format!("{name} is of version {version}: it is now of version 2.0.")
        };
        self.check();
        Ok(format!("{name} opened."))
    }
}

/// Save `text` where the user chooses, named `name` at first.
pub fn save(text: &str, name: &str) -> Result<String, String> {
    let Some(file) = rfd::FileDialog::new()
        .set_title("Save the file")
        .set_file_name(name)
        .save_file()
    else {
        return Ok(String::new());
    };
    std::fs::write(&file, text).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(format!("Saved {}.", file.display()))
}

/// What the rule does when its file is complete.
fn completion(r: &Rule) -> String {
    if r.excluded {
        "excluded".into()
    } else if r.commit == "on_close" && !r.closes.is_empty() {
        format!("on_close:{}", r.closes)
    } else if r.commit == "n_files" {
        format!(
            "n_files: {}",
            if r.files.is_empty() { "?" } else { &r.files }
        )
    } else {
        r.commit.clone()
    }
}

const COMMITS: [(&str, &str); 4] = [
    ("on_termination", "on_termination: all producers terminate"),
    ("on_close", "on_close: the file is closed"),
    ("on_file", "on_file: other files are committed"),
    ("n_files", "n_files: the directory has N files"),
];

/// The file to save, beside the form: shared with the configuration.
pub fn result(
    ui: &mut Ui,
    file: &str,
    yaml: &str,
    error: &str,
    note: &str,
    good: &str,
) -> (bool, bool) {
    let (mut copy, mut save) = (false, false);
    panel(
        ui,
        file,
        |ui| {
            save = ui
                .add_enabled(!yaml.is_empty(), fmt::main_button(ui, "Save…"))
                .clicked();
            copy = ui
                .add_enabled(!yaml.is_empty(), egui::Button::new("Copy"))
                .clicked();
        },
        |ui| {
            if !note.is_empty() {
                notice(ui, Tone::Plain, note);
            }
            if !error.is_empty() {
                notice(ui, Tone::Warn, error);
            } else if !yaml.is_empty() {
                ui.label(RichText::new(good).color(fmt::tone(ui, Tone::Good)));
            }
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(4.0)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(("yaml", file))
                        .max_height(620.0)
                        .show(ui, |ui| {
                            if !error.is_empty() {
                                ui.multiply_opacity(0.5);
                            }
                            ui.label(RichText::new(yaml).monospace());
                        });
                });
        },
    );
    (copy, save)
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let wide = ui.available_width() > 1000.0;
    if wide {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.columns(2, |columns| {
            let [left, right] = columns else {
                unreachable!()
            };
            form(app, left);
            file_panel(app, right);
        });
    } else {
        form(app, ui);
        ui.add_space(16.0);
        file_panel(app, ui);
    }
}

fn file_panel(app: &mut App, ui: &mut Ui) {
    let ed = &app.workflow;
    let good = format!(
        "✓ Valid CAPIO-CL 2.0, {}",
        count(ed.draft.rules.len(), "file")
    );
    let (copy, save_it) = result(ui, "workflow.yaml", &ed.yaml, &ed.error, &ed.note, &good);
    if copy {
        ui.ctx().copy_text(app.workflow.yaml.clone());
        app.say("Copied.", true);
    }
    if save_it {
        match save(&app.workflow.yaml, "workflow.yaml") {
            Ok(done) if !done.is_empty() => app.say(done, true),
            Ok(_) => {}
            Err(error) => app.say(error, false),
        }
    }
}

fn form(app: &mut App, ui: &mut Ui) {
    let mut open = false;
    let mut new = false;
    panel(
        ui,
        "Workflow",
        |ui| {
            new = ui.button("New").clicked();
            open = ui.button("Open…").clicked();
        },
        |ui| {
            let ed = &mut app.workflow;
            let mut changed = false;
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.columns(2, |columns| {
                let ui = &mut columns[0];
                label(ui, "Name");
                let field =
                    egui::TextEdit::singleline(&mut ed.draft.name).desired_width(f32::INFINITY);
                changed |= ui.add(field).changed();
                hint(ui, "Must match CAPIO_WORKFLOW_NAME.");
                let ui = &mut columns[1];
                label(ui, "CAPIO-CL configuration (TOML, optional)");
                let field = egui::TextEdit::singleline(&mut ed.draft.configuration)
                    .hint_text("runtime.toml")
                    .desired_width(f32::INFINITY);
                changed |= ui.add(field).changed();
            });
            if changed {
                ed.changed();
            }
        },
    );
    if open {
        match app.workflow.open() {
            Ok(done) if !done.is_empty() => app.say(done, true),
            Ok(_) => {}
            Err(error) => app.say(error, false),
        }
    }
    if new {
        let used = app.workflow.draft.rules.len() + app.workflow.draft.groups.len();
        if used > 0 {
            app.dialog = Some(Dialog::Confirm {
                title: "Discard the current file?".into(),
                items: Vec::new(),
                text: "Changes that were not saved are lost.".into(),
                action: "New file".into(),
                then: Pending::NewWorkflow,
            });
        } else {
            app.workflow = Editor::blank();
            app.workflow.check();
        }
    }
    ui.add_space(16.0);
    if app.workflow.draft.rules.iter().any(|r| !r.excluded) {
        panel(ui, "Data flow", |_| {}, |ui| flow(app, ui));
        ui.add_space(16.0);
    }
    let rules = app.workflow.draft.rules.clone();
    let title = if rules.is_empty() {
        "Files".to_string()
    } else {
        format!("Files ({})", rules.len())
    };
    panel_with(
        ui,
        &title,
        app,
        |ui, app| {
            if ui.button("Add file").clicked() {
                app.acts.push(Act::EditRule(None));
            }
        },
        |ui, app| {
            if rules.is_empty() {
                ui.label(quiet("No files defined."));
                return;
            }
            egui::ScrollArea::horizontal()
                .id_salt("rules")
                .show(ui, |ui| {
                    egui::Grid::new("rules")
                        .striped(true)
                        .spacing([28.0, 12.0])
                        .show(ui, |ui| {
                            for title in ["Path", "Producers", "Consumers", "Commit rule", "Mode"] {
                                ui.label(quiet(title));
                            }
                            ui.end_row();
                            for r in &rules {
                                ui.horizontal(|ui| {
                                    if ui.link(RichText::new(clean(&r.target)).strong()).clicked() {
                                        app.acts.push(Act::EditRule(Some(r.id.clone())));
                                    }
                                    if r.kind == "dir" {
                                        ui.label(quiet("directory"));
                                    }
                                });
                                ui.label(names(&r.producers).join(", "));
                                ui.label(names(&r.consumers).join(", "));
                                ui.label(completion(r));
                                ui.label(if r.excluded { "" } else { r.mode.as_str() });
                                ui.end_row();
                            }
                        });
                });
        },
    );
    ui.add_space(16.0);
    let groups = app.workflow.draft.groups.clone();
    let title = if groups.is_empty() {
        "Groups".to_string()
    } else {
        format!("Groups ({})", groups.len())
    };
    let mut edit = None;
    panel_with(
        ui,
        &title,
        &mut edit,
        |ui, edit| {
            if ui.button("Add group").clicked() {
                *edit = Some(None);
            }
        },
        |ui, edit| {
            if groups.is_empty() {
                ui.label(quiet(
                    "No groups defined. A group (alias) is a name for a list of paths.",
                ));
                return;
            }
            egui::Grid::new("groups")
                .striped(true)
                .spacing([28.0, 12.0])
                .show(ui, |ui| {
                    ui.label(quiet("Name"));
                    ui.label(quiet("Paths"));
                    ui.end_row();
                    for g in &groups {
                        if ui.link(RichText::new(clean(&g.name)).strong()).clicked() {
                            *edit = Some(Some(g.id.clone()));
                        }
                        ui.label(lines(&g.paths).join(", "));
                        ui.end_row();
                    }
                });
        },
    );
    if let Some(id) = edit {
        app.workflow.edit_group(id);
    }
}

// ---- the picture of the workflow: its steps, the files, and who writes and reads each one, from
// left to right

struct FlowNode {
    id: String,
    label: String,
    /// A step of the workflow, or the rule of a file.
    rule: Option<String>,
    dir: bool,
}

struct FlowEdge {
    from: String,
    to: String,
    stream: bool,
    tip: String,
}

fn short(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > 26 {
        format!("…{}", chars[chars.len() - 25..].iter().collect::<String>())
    } else {
        text.to_string()
    }
}

fn elements(rules: &[&Rule]) -> (Vec<FlowNode>, Vec<FlowEdge>) {
    let mut steps: Vec<String> = Vec::new();
    for r in rules {
        for name in names(&r.producers).into_iter().chain(names(&r.consumers)) {
            if !steps.contains(&name) {
                steps.push(name);
            }
        }
    }
    let mut nodes: Vec<FlowNode> = steps
        .iter()
        .map(|s| FlowNode {
            id: format!("s {s}"),
            label: s.clone(),
            rule: None,
            dir: false,
        })
        .collect();
    let mut edges = Vec::new();
    for r in rules {
        let target = r.target.trim().to_string();
        let file = format!("f {}", r.id);
        nodes.push(FlowNode {
            id: file.clone(),
            label: target.clone(),
            rule: Some(r.id.clone()),
            dir: r.kind == "dir",
        });
        let stream = r.mode == "no_update";
        for p in names(&r.producers) {
            edges.push(FlowEdge {
                from: format!("s {p}"),
                to: file.clone(),
                stream: false,
                tip: format!("{p} writes {target}"),
            });
        }
        for c in names(&r.consumers) {
            let how = if stream {
                " while it is written"
            } else {
                " once it is complete"
            };
            edges.push(FlowEdge {
                from: file.clone(),
                to: format!("s {c}"),
                stream,
                tip: format!("{c} reads {target}{how}"),
            });
        }
    }
    (nodes, edges)
}

fn width(label: &str) -> f32 {
    label.chars().count().min(26) as f32 * 7.0 + 30.0
}

/// The place and the width of each node: its column is after the nodes that lead to it, and each
/// column is in the order of what leads to it, so that fewer lines cross.
fn arrange(nodes: &[FlowNode], edges: &[FlowEdge]) -> HashMap<String, (Pos2, f32)> {
    let mut at: HashMap<&str, usize> = nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let most = nodes.len().min(60);
    for _ in 0..most {
        let mut moved = false;
        for e in edges {
            let next = at[e.from.as_str()] + 1;
            if next > at[e.to.as_str()] && next < most {
                at.insert(&e.to, next);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let mut columns: Vec<Vec<&FlowNode>> = vec![Vec::new(); at.values().max().map_or(0, |m| m + 1)];
    for n in nodes {
        columns[at[n.id.as_str()]].push(n);
    }
    let mut places: HashMap<String, (Pos2, f32)> = HashMap::new();
    let mut x = 0.0;
    for column in columns.iter_mut().filter(|c| !c.is_empty()) {
        let height = |n: &FlowNode| {
            let before: Vec<f32> = edges
                .iter()
                .filter(|e| e.to == n.id)
                .filter_map(|e| places.get(&e.from))
                .map(|p| p.0.y)
                .collect();
            if before.is_empty() {
                0.0
            } else {
                before.iter().sum::<f32>() / before.len() as f32
            }
        };
        column.sort_by(|a, b| height(a).total_cmp(&height(b)));
        let wide = column
            .iter()
            .map(|n| width(&short(&n.label)))
            .fold(0.0, f32::max);
        x += wide / 2.0;
        let count = column.len() as f32;
        for (i, n) in column.iter().enumerate() {
            let y = (i as f32 - (count - 1.0) / 2.0) * 52.0;
            places.insert(n.id.clone(), (Pos2::new(x, y), width(&short(&n.label))));
        }
        x += wide / 2.0 + 70.0;
    }
    places
}

fn flow(app: &mut App, ui: &mut Ui) {
    let ed = &mut app.workflow;
    let drawn: Vec<&Rule> = ed.draft.rules.iter().filter(|r| !r.excluded).collect();
    let (nodes, edges) = elements(&drawn);
    let shape: String = nodes
        .iter()
        .map(|n| format!("{}\n{}\n", n.id, n.label))
        .collect::<String>()
        + &edges
            .iter()
            .map(|e| format!("{}>{}\n", e.from, e.to))
            .collect::<String>();
    if shape != ed.drawn {
        ed.places = arrange(&nodes, &edges);
        ed.drawn = shape;
        ed.camera.moved = false;
    }
    let size = Vec2::new(ui.available_width(), 300.0);
    let (response, rect) = canvas::canvas(ui, size, &mut ed.camera);
    let points: Vec<Pos2> = ed
        .places
        .values()
        .flat_map(|(p, w)| [*p - Vec2::new(w / 2.0, 17.0), *p + Vec2::new(w / 2.0, 17.0)])
        .collect();
    let bounds = Rect::from_points(&points);
    if !ed.camera.moved && !points.is_empty() {
        ed.camera.fit(rect, bounds, 1.1);
    }
    let camera = ed.camera;
    let painter = ui.painter_at(rect);
    let dark = ui.visuals().dark_mode;
    let edge = if dark {
        Color32::from_gray(120)
    } else {
        Color32::from_gray(160)
    };
    let stream = fmt::series(dark, "three");
    let accent = fmt::accent(ui);
    let ink = ui.visuals().text_color();
    let font = egui::FontId::proportional(12.0 * camera.scale.clamp(0.6, 1.2));
    let place = |id: &str| {
        ed.places
            .get(id)
            .map(|(p, w)| (camera.to_screen(rect, *p), w * camera.scale))
    };
    let hover = response.hover_pos();
    let mut tip = None;
    let mut chosen = None;
    let box_of = |p: Pos2, w: f32| Rect::from_center_size(p, Vec2::new(w, 30.0 * camera.scale));
    for e in &edges {
        let (Some((a, wa)), Some((b, wb))) = (place(&e.from), place(&e.to)) else {
            continue;
        };
        let start = a + Vec2::new(wa / 2.0, 0.0);
        let end = b - Vec2::new(wb / 2.0, 0.0);
        let color = if e.stream { stream } else { edge };
        if e.stream {
            canvas::dashed(&painter, start, end, Stroke::new(1.5, color), 6.0, 4.0);
        } else {
            painter.line_segment([start, end], Stroke::new(1.5, color));
        }
        canvas::arrow_head(&painter, start, end, color, 8.0 * camera.scale.max(0.6));
        if hover.is_some_and(|h| canvas::distance(h, start, end) < 5.0) {
            tip = Some(e.tip.clone());
        }
    }
    for n in &nodes {
        let Some((p, w)) = place(&n.id) else { continue };
        let r = box_of(p, w);
        let (fill, border, radius) = match (&n.rule, n.dir) {
            (None, _) => (
                fmt::soft(ui, Tone::Plain)
                    .gamma_multiply(0.0)
                    .gamma_multiply(1.0),
                accent,
                6.0,
            ),
            (Some(_), false) => (ui.visuals().extreme_bg_color, edge, r.height() / 2.0),
            (Some(_), true) => (ui.visuals().extreme_bg_color, edge, 0.0),
        };
        let fill = if n.rule.is_none() {
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36)
        } else {
            fill
        };
        painter.rect(
            r,
            radius,
            fill,
            Stroke::new(1.5, border),
            egui::StrokeKind::Inside,
        );
        let text = RichText::new(short(&n.label));
        let galley = painter.layout_no_wrap(text.text().to_string(), font.clone(), ink);
        painter.galley(r.center() - galley.size() / 2.0, galley, ink);
        if hover.is_some_and(|h| r.contains(h)) {
            tip = Some(n.label.clone());
            if n.rule.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    chosen = n.rule.clone();
                }
            }
        }
    }
    if let Some(tip) = tip {
        response.clone().on_hover_text_at_pointer(tip);
    }
    if canvas::controls(ui, rect, &mut ed.camera) {
        ed.camera.fit(rect, bounds, 1.1);
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("━").color(edge));
        ui.label(quiet("update"));
        ui.label(RichText::new("┅").color(stream));
        ui.label(quiet("no_update"));
        ui.label(quiet("Drag to pan, Ctrl+wheel to zoom"));
    });
    if let Some(id) = chosen {
        app.acts.push(Act::EditRule(Some(id)));
    }
}

// ---- the dialog

/// A field of the names of steps: each one is a badge, beside a field that suggests the steps that
/// the workflow has.
fn steps(
    ui: &mut Ui,
    all: &[String],
    value: &mut String,
    typed: &mut String,
    label: &str,
    hint: &str,
) {
    ui.label(RichText::new(label).strong());
    let mut has = names(value);
    let mut drop = None;
    // a box like a text field: the badges, then the field, wrapped within the box
    let frame = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.inactive.bg_stroke)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 4));
    let boxed = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for name in &has {
                // one widget per badge, so that the row wraps before it and not through it
                let badge = egui::Button::new(RichText::new(format!("{}  ×", clean(name))))
                    .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.45))
                    .corner_radius(10.0);
                if ui
                    .add(badge)
                    .on_hover_text(format!("Remove {name}"))
                    .clicked()
                {
                    drop = Some(name.clone());
                }
            }
            // read before the field changes it: Backspace removes a badge only in a field that was
            // empty already
            let was_empty = typed.is_empty();
            let field = ui.add(
                egui::TextEdit::singleline(typed)
                    // a badge more must not change its id, or the field loses the focus
                    .id_salt(("steps", label))
                    .frame(egui::Frame::NONE)
                    .hint_text(if has.is_empty() {
                        "Application name"
                    } else {
                        "Add another"
                    })
                    // Enter adds the name and the field keeps the focus
                    .return_key(None)
                    .desired_width(ui.available_width().max(120.0)),
            );
            // what is typed becomes badges up to its last separator, and the rest stays in the field
            if let Some(cut) = typed.rfind([' ', ',']) {
                let done = typed[..=cut].to_string();
                *typed = typed[cut + 1..].to_string();
                has.extend(names(&done));
            }
            if field.has_focus() {
                let (enter, back) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::Backspace),
                    )
                });
                if enter && !typed.trim().is_empty() {
                    has.push(std::mem::take(typed).trim().to_string());
                }
                if back && was_empty {
                    has.pop();
                }
            }
            field
        })
        .inner
    });
    // a click anywhere in the box goes to the field
    let field = boxed.inner;
    if boxed.response.interact(egui::Sense::click()).clicked() {
        field.request_focus();
    }
    // the steps of the workflow that are not here yet: always shown, so that a click on one is not
    // lost when the field loses the focus
    let text = typed.trim().to_lowercase();
    let mut found: Vec<&String> = all
        .iter()
        .filter(|n| !has.contains(n) && n.to_lowercase().contains(&text))
        .collect();
    found.sort_by_key(|n| (!n.to_lowercase().starts_with(&text), n.to_string()));
    if !found.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(quiet("Add:").small());
            for name in found.into_iter().take(12) {
                if ui
                    .small_button(RichText::new(format!("+ {name}")).weak())
                    .clicked()
                {
                    has.push(name.clone());
                    typed.clear();
                }
            }
        });
    }
    if let Some(name) = drop {
        has.retain(|n| *n != name);
    }
    *value = names(&has.join(", ")).join(", ");
    if !hint.is_empty() {
        ui.label(quiet(hint).small());
    }
}

/// A part of the dialog: its title, a line, and its fields.
fn section(ui: &mut Ui, title: &str, first: bool, add: impl FnOnce(&mut Ui)) {
    if !first {
        ui.add_space(GAP);
    }
    ui.label(
        RichText::new(title)
            .color(ui.visuals().weak_text_color())
            .small()
            .strong(),
    );
    ui.separator();
    ui.add_space(6.0);
    add(ui);
}

/// Two fields side by side, of the same width.
fn pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.columns(2, |columns| {
        columns[0].spacing_mut().item_spacing.x = 16.0;
        left(&mut columns[0]);
        right(&mut columns[1]);
    });
}

fn choose(ui: &mut Ui, id: &str, text: &str, value: &mut String, options: &[(&str, &str)]) {
    label(ui, text);
    let shown = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or(value.clone(), |(_, text)| text.to_string());
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (v, text) in options {
                ui.selectable_value(value, v.to_string(), *text);
            }
        });
}

fn number(ui: &mut Ui, text: &str, value: &mut String, placeholder: &str) {
    label(ui, text);
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(placeholder)
            .desired_width(ui.available_width()),
    );
}

fn rule_form(
    ui: &mut Ui,
    r: &mut Rule,
    typed: &mut [String; 2],
    all: &[String],
    acts: &mut Vec<Act>,
) {
    section(ui, "FILE", true, |ui| {
        label(ui, "Path");
        ui.add(
            egui::TextEdit::singleline(&mut r.target)
                .hint_text("results/*.dat")
                .desired_width(f32::INFINITY),
        );
        hint(
            ui,
            "Path relative to CAPIO_DIR, pattern (* and ?) or group name.",
        );
        ui.add_space(10.0);
        ui.checkbox(&mut r.excluded, "Exclude: not handled by CAPIO");
    });
    if r.excluded {
        return;
    }
    let [producers, consumers] = typed;
    section(ui, "APPLICATIONS", false, |ui| {
        // one above the other, at the width of the dialog: side by side the badges have no room
        steps(ui, all, &mut r.producers, producers, "Producers", "");
        ui.add_space(12.0);
        steps(
            ui,
            all,
            &mut r.consumers,
            consumers,
            "Consumers",
            "Values of CAPIO_APP_NAME. Press Enter or comma to add each one.",
        );
    });
    section(ui, "COMMIT", false, |ui| {
        if r.kind == "file" && r.commit == "n_files" {
            r.commit = "on_termination".into();
        }
        let commits: Vec<(&str, &str)> = COMMITS
            .iter()
            .copied()
            .filter(|(id, _)| *id != "n_files" || r.kind == "dir")
            .collect();
        pair(
            ui,
            |ui| {
                choose(
                    ui,
                    "kind",
                    "Type",
                    &mut r.kind,
                    &[("file", "file"), ("dir", "directory")],
                )
            },
            |ui| choose(ui, "commit", "Commit rule", &mut r.commit, &commits),
        );
        let closes = r.commit == "on_close";
        let files = r.kind == "dir";
        if closes || files {
            ui.add_space(12.0);
            pair(
                ui,
                |ui| {
                    if files {
                        let text = if r.commit == "n_files" {
                            "Number of files"
                        } else {
                            "Number of files (optional)"
                        };
                        number(ui, text, &mut r.files, "");
                    }
                },
                |ui| {
                    if closes {
                        number(ui, "Number of closes", &mut r.closes, "1");
                    }
                },
            );
        }
        if r.commit == "on_file" {
            ui.add_space(12.0);
            label(ui, "File dependencies");
            ui.add(
                egui::TextEdit::multiline(&mut r.deps)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            hint(ui, "Paths or group names, one per line.");
        }
    });
    section(ui, "READING AND STORAGE", false, |ui| {
        pair(
            ui,
            |ui| {
                choose(
                    ui,
                    "mode",
                    "Mode",
                    &mut r.mode,
                    &[
                        ("update", "update: read after the commit"),
                        ("no_update", "no_update: read while written"),
                    ],
                )
            },
            |ui| {
                choose(
                    ui,
                    "media",
                    "Storage",
                    &mut r.media,
                    &[("fs", "File system"), ("memory", "Memory")],
                )
            },
        );
        ui.add_space(12.0);
        pair(
            ui,
            |ui| {
                label(ui, "Home node");
                ui.add(
                    egui::TextEdit::singleline(&mut r.home)
                        .hint_text("default: the node that creates it")
                        .desired_width(ui.available_width()),
                );
                hint(
                    ui,
                    "Node that stores the file. create: the node that creates it.",
                );
            },
            |ui| {
                label(ui, "After the workflow");
                ui.checkbox(&mut r.permanent, "Permanent: keep the file");
            },
        );
    });
    ui.add_space(GAP);
    ui.horizontal(|ui| {
        ui.label(quiet("Manual:"));
        for (place, text) in [
            ("capiocl/capiocl_semantics.html#commit-rule", "commit rules"),
            ("capiocl/capiocl_semantics.html#firing-rule", "modes"),
            ("capiocl/capiocl_syntax_v2.html#storage", "storage"),
        ] {
            if ui.link(text).clicked() {
                acts.push(Act::Manual(place.into()));
            }
        }
    });
}

/// What the user did in the dialog.
enum Done {
    Nothing,
    Save,
    Delete,
    Duplicate,
    Cancel,
}

pub fn entry_dialog(app: &mut App, ctx: &egui::Context) {
    let Some(mut entry) = app.workflow.editing.take() else {
        return;
    };
    let all: Vec<String> = {
        let mut all: Vec<String> = Vec::new();
        let rules = app.workflow.draft.rules.iter();
        let current = match &entry.it {
            Item::Rule(r) => Some(&**r),
            Item::Group(_) => None,
        };
        for r in rules.chain(current) {
            for name in names(&r.producers).into_iter().chain(names(&r.consumers)) {
                if !all.contains(&name) {
                    all.push(name);
                }
            }
        }
        all
    };
    let mut done = Done::Nothing;
    let mut acts = Vec::new();
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(24));
    let modal = egui::Modal::new(egui::Id::unique("entry"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(640.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.heading(entry.title());
            ui.add_space(14.0);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 220.0).clamp(240.0, 620.0))
                .show(ui, |ui| {
                    // room for the scroll bar, so that it does not cover the fields
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            right: 12,
                            ..Default::default()
                        })
                        .show(ui, |ui| match &mut entry.it {
                            Item::Rule(r) => rule_form(ui, r, &mut entry.typed, &all, &mut acts),
                            Item::Group(g) => {
                                label(ui, "Name");
                                ui.add(
                                    egui::TextEdit::singleline(&mut g.name)
                                        .hint_text("inputs")
                                        .desired_width(f32::INFINITY),
                                );
                                ui.add_space(GAP);
                                label(ui, "Paths");
                                ui.add(
                                    egui::TextEdit::multiline(&mut g.paths)
                                        .desired_rows(6)
                                        .desired_width(f32::INFINITY),
                                );
                                hint(ui, "One per line.");
                            }
                        });
                });
            ui.add_space(12.0);
            if !entry.error.is_empty() {
                notice(ui, Tone::Bad, &entry.error);
            }
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if entry.known {
                    if ui.add(fmt::danger("Delete")).clicked() {
                        done = Done::Delete;
                    }
                    if matches!(entry.it, Item::Rule(_)) && ui.button("Duplicate").clicked() {
                        done = Done::Duplicate;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(fmt::main_button(
                            ui,
                            if entry.known { "Save" } else { "Add" },
                        ))
                        .clicked()
                    {
                        done = Done::Save;
                    }
                    if ui.button("Cancel").clicked() {
                        done = Done::Cancel;
                    }
                });
            });
        });
    app.acts.extend(acts);
    if modal.should_close() && matches!(done, Done::Nothing) {
        done = Done::Cancel;
    }
    let ed = &mut app.workflow;
    match done {
        Done::Nothing => ed.editing = Some(entry),
        Done::Cancel => {}
        Done::Save => {
            entry.settle();
            let draft = ed.with_entry(&entry);
            // what was wrong before does not keep the dialog open
            match written(&draft) {
                Err(error) if error != ed.error => {
                    entry.error = error;
                    ed.editing = Some(entry);
                }
                _ => {
                    ed.draft = draft;
                    ed.check();
                }
            }
        }
        Done::Duplicate => {
            entry.settle();
            if let Item::Rule(r) = &entry.it {
                let copy = Rule {
                    id: new_id(),
                    target: String::new(),
                    ..(**r).clone()
                };
                ed.editing = Some(Entry {
                    it: Item::Rule(Box::new(copy)),
                    known: false,
                    error: String::new(),
                    typed: Default::default(),
                });
            }
        }
        Done::Delete => {
            let (text, left) = match &entry.it {
                Item::Rule(r) => {
                    ed.draft.rules.retain(|old| old.id != r.id);
                    (r.target.clone(), 0)
                }
                Item::Group(g) => {
                    let left = uses(&ed.draft, g.name.trim());
                    ed.draft.groups.retain(|old| old.id != g.id);
                    (g.name.clone(), left)
                }
            };
            ed.check();
            let mut said = format!("{text} deleted.");
            if left > 0 {
                let verb = if left == 1 { "refers" } else { "refer" };
                said += &format!(
                    " {} still {verb} to it: the name is now treated as a path.",
                    count(left, "file")
                );
            }
            app.say(said, left == 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            name: "w".into(),
            configuration: String::new(),
            groups: vec![Group {
                id: "g".into(),
                name: "inputs".into(),
                paths: "a\nb\n".into(),
            }],
            rules: vec![
                Rule {
                    target: "out/".into(),
                    kind: "dir".into(),
                    producers: "make, make".into(),
                    consumers: "read".into(),
                    commit: "n_files".into(),
                    files: "8".into(),
                    ..Rule::default()
                },
                Rule {
                    target: "log".into(),
                    producers: "make".into(),
                    commit: "on_close".into(),
                    closes: "2".into(),
                    mode: "no_update".into(),
                    ..Rule::default()
                },
            ],
        }
    }

    #[test]
    fn a_draft_and_its_document_say_the_same() {
        let document = to_document(&draft());
        assert_eq!(document["graph"][0]["out/"]["streaming"]["n_files"], 8);
        assert_eq!(document["graph"][0]["out/"]["producers"], json!(["make"]));
        assert_eq!(
            document["graph"][1]["log"]["streaming"]["commit"],
            "on_close:2"
        );
        assert_eq!(document["aliases"]["inputs"], json!(["a", "b"]));
        let back = from_document(&document);
        assert_eq!(back.rules[0].files, "8");
        assert_eq!(back.rules[1].closes, "2");
        assert_eq!(back.rules[1].mode, "no_update");
        assert_eq!(back.groups[0].paths, "a\nb");
    }

    #[test]
    fn what_a_document_cannot_say_is_told() {
        let mut wrong = draft();
        wrong.rules[1].target = "out/".into();
        assert_eq!(
            lacks(&wrong).as_deref(),
            Some("out/ is defined more than once.")
        );
        let mut wrong = draft();
        wrong.rules[0].files.clear();
        assert!(lacks(&wrong).unwrap().contains("n_files"));
        assert_eq!(lacks(&draft()), None);
        assert!(written(&draft()).unwrap().contains("n_files"));
    }

    #[test]
    fn a_group_that_is_renamed_is_renamed_where_it_is_used() {
        let mut editor = Editor {
            draft: draft(),
            ..Editor::blank()
        };
        editor.draft.rules[0].target = "inputs".into();
        let renamed = Group {
            id: "g".into(),
            name: "sources".into(),
            paths: "a".into(),
        };
        let entry = Entry {
            it: Item::Group(renamed),
            known: true,
            error: String::new(),
            typed: Default::default(),
        };
        let next = editor.with_entry(&entry);
        assert_eq!(next.rules[0].target, "sources");
        assert_eq!(uses(&next, "sources"), 1);
    }

    #[test]
    fn the_flow_goes_from_writers_to_readers() {
        let d = draft();
        let rules: Vec<&Rule> = d.rules.iter().collect();
        let (nodes, edges) = elements(&rules);
        let places = arrange(&nodes, &edges);
        let x = |id: &str| places[id].0.x;
        assert!(x("s make") < x(&format!("f {}", d.rules[0].id)));
        assert!(x(&format!("f {}", d.rules[0].id)) < x("s read"));
    }
}
