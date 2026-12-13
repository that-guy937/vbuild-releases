//! Application state and the commands behind the user interface.

mod appicon;
mod camera;
mod dialogs;
mod icons;
mod menu;
mod modify;
mod panels;
mod recent;
mod renderer;
mod ribbon;
mod select;
mod settings;
mod settings_window;
mod theme;
mod updates;
mod viewport;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, ViewportCommand};
use eframe::glow;
use glam::IVec3;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle,
};
use vbuild::fill::{Pattern, Scope};
use vbuild::history::History;
use vbuild::model::{Grid, MAX_DIM, Project, Transform};
use vbuild::teardown::{self, ExportOptions, Issue, Material};
use vbuild::update::Update;
use vbuild::{ops, palette, vox};

use camera::{Camera, View};
use recent::Recent;
use renderer::Renderer;
use select::{SelectBy, VoxelSelection};
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Attach,
    Erase,
    Paint,
    Fill,
    Pick,
    /// Click an object to work on it.
    Select,
    /// Drag a whole object.
    Move,
    /// Box-select voxels of the current object.
    SelectVoxels,
    /// Drag the selected voxels.
    MoveVoxels,
    /// Reflect voxels across a plane.
    Mirror,
    /// Place copies of voxels in a row.
    Repeat,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Brush,
    Box,
    Line,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    Object,
    View,
    Teardown,
}

/// Actions requested by the interface, run after the frame has been laid out.
#[derive(Clone, Copy)]
pub enum Command {
    New,
    Open,
    Save,
    SaveAs,
    Import,
    ExportSelected,
    ExportTeardown,
    Exit,
    Settings,
    Help,
    Undo,
    Redo,
    NewObject,
    Duplicate,
    Delete,
    Merge,
    Rotate(usize),
    Flip(usize),
    Nudge(IVec3),
    Trim,
    ApplySize,
    DropToGround,
    Recentre,
    ToggleHidden,
    Isolate,
    ShowAll,
    SelectAllVoxels,
    Deselect,
    DeleteVoxels,
    /// Carry out what the Mirror or Repeat tool is previewing.
    ApplyModify,
    SetView(View),
    Frame,
    TeardownPalette,
    DefaultPalette,
    AssignMaterial(Material),
    CheckModel,
}

/// Something that would lose unsaved work.
pub enum Pending {
    New,
    Open(Option<PathBuf>),
    Quit,
    /// Close and run this downloaded installer.
    Update(PathBuf),
}

pub enum Dialog {
    Unsaved(Pending),
    Export(ExportOptions),
    Check(Vec<Issue>),
    Help,
    Message { title: String, text: String },
    /// A newer version has been found.
    Update(Update),
}

/// The editor's own window, so that system dialogs open on top of it.
#[derive(Clone, Copy)]
struct ParentWindow {
    window: RawWindowHandle,
    display: RawDisplayHandle,
}

impl HasWindowHandle for ParentWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the window outlives the application that holds this handle.
        Ok(unsafe { WindowHandle::borrow_raw(self.window) })
    }
}

impl HasDisplayHandle for ParentWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: as above.
        Ok(unsafe { DisplayHandle::borrow_raw(self.display) })
    }
}

pub struct VBuildApp {
    parent: Option<ParentWindow>,
    project: Project,
    history: History,
    path: Option<PathBuf>,
    selected: u64,
    color: u8,
    tool: Tool,
    shape: Shape,
    voxel_selection: Option<VoxelSelection>,
    /// The selected voxels, ready to draw.
    highlight: select::Highlight,
    /// How Select Voxels picks cells.
    select_by: SelectBy,
    /// Selecting by colour takes only the voxels joined to the clicked one.
    colour_connected: bool,
    brush_size: i32,
    brush_round: bool,
    mirror: [bool; 3],
    /// Settings of the Mirror and Repeat tools.
    modify: modify::Modify,
    fill_pattern: Pattern,
    fill_scope: Scope,
    /// Palette indices that random and noise fills choose from.
    fill_mix: BTreeSet<u8>,
    fill_seed: u32,
    noise_scale: f32,
    noise_detail: u32,
    /// Whether the application menu is showing.
    menu_open: bool,
    /// Where the button that opens it was drawn.
    menu_button: egui::Rect,
    recent: Recent,
    tab: Tab,
    ribbon_open: bool,
    settings: Settings,
    /// The settings as last written to disk.
    saved_settings: Settings,
    settings_open: bool,
    settings_page: settings_window::Page,
    /// The look egui has been styled for.
    styled_for: Option<theme::Look>,
    /// A detached panel window is being dragged in or typed into.
    panel_busy: bool,
    camera: Camera,
    renderer: Option<Arc<Mutex<Renderer>>>,
    stroke: Option<viewport::Stroke>,
    /// Cell under the pointer, for the status bar.
    hover: Option<(IVec3, bool)>,
    status: String,
    commands: Vec<Command>,
    dialog: Option<Dialog>,
    /// Document as it was before an edit that is still in progress in a widget.
    edit_snapshot: Option<Project>,
    size_input: IVec3,
    size_input_for: (u64, IVec3),
    export_options: ExportOptions,
    allow_close: bool,
    title: String,
    updater: updates::Updater,
}

impl VBuildApp {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        let settings = Settings::load();
        theme::set_current(settings.look);
        theme::apply(&cc.egui_ctx, settings.look);
        // The interface scale is a setting, so egui's own zoom keys are off.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(settings.ui_scale);
        let mut status = String::new();
        let renderer = match cc.gl.as_ref().map(|gl| Renderer::new(gl)) {
            Some(Ok(renderer)) => Some(Arc::new(Mutex::new(renderer))),
            Some(Err(e)) => {
                status = format!("3D view unavailable: {e}");
                None
            }
            None => {
                status = "3D view unavailable: no OpenGL context".into();
                None
            }
        };
        let project = Project::starting(settings.start_size(), settings.start_teardown);
        let selected = project.objects[0].id;
        let parent = match (cc.window_handle(), cc.display_handle()) {
            (Ok(window), Ok(display)) => Some(ParentWindow {
                window: window.as_raw(),
                display: display.as_raw(),
            }),
            _ => None,
        };
        let mut app = Self {
            parent,
            project,
            history: History::default(),
            path: None,
            selected,
            color: settings.start_colour,
            tool: Tool::Attach,
            shape: Shape::Brush,
            voxel_selection: None,
            highlight: select::Highlight::default(),
            select_by: SelectBy::Box,
            colour_connected: false,
            brush_size: settings.start_brush_size,
            brush_round: settings.start_brush_round,
            mirror: [false; 3],
            modify: modify::Modify::default(),
            fill_pattern: Pattern::Solid,
            fill_scope: Scope::SameColor,
            // The first row of wood shades.
            fill_mix: (57..=64).collect(),
            fill_seed: 1,
            noise_scale: 8.0,
            noise_detail: 2,
            menu_open: false,
            menu_button: egui::Rect::NOTHING,
            recent: Recent::load(),
            tab: Tab::Home,
            ribbon_open: true,
            saved_settings: settings.clone(),
            settings_open: false,
            settings_page: settings_window::Page::Appearance,
            styled_for: Some(settings.look),
            panel_busy: false,
            camera: Camera {
                orthographic: settings.start_flat,
                ..Camera::default()
            },
            settings,
            renderer,
            stroke: None,
            hover: None,
            status,
            commands: Vec::new(),
            dialog: None,
            edit_snapshot: None,
            size_input: IVec3::splat(40),
            size_input_for: (0, IVec3::ZERO),
            export_options: ExportOptions::default(),
            allow_close: false,
            title: String::new(),
            updater: updates::Updater::new(),
        };
        if app.settings.auto_update {
            app.updater.check(&cc.egui_ctx, false);
        }
        app.frame_all();
        if let Some(path) = file {
            app.load(&path);
        }
        app
    }

    fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "Untitled".to_owned(), |n| n.to_string_lossy().into_owned())
    }

    fn file_dialog(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.parent {
            Some(parent) => dialog.set_parent(parent),
            None => dialog,
        }
    }

    fn vox_dialog(&self) -> rfd::FileDialog {
        self.file_dialog().add_filter("MagicaVoxel project", &["vox"])
    }

    fn message(&mut self, title: &str, text: impl Into<String>) {
        self.dialog = Some(Dialog::Message { title: title.into(), text: text.into() });
    }

    /// Makes sure the selection refers to an existing object.
    fn ensure_selection(&mut self) {
        if self.project.object(self.selected).is_none() {
            self.selected = self.project.objects.first().map_or(0, |o| o.id);
        }
        // Voxels can be selected only while they are still inside their object.
        if let Some(s) = &self.voxel_selection {
            match self.project.object(s.object).map(|o| o.grid.size()) {
                None => self.voxel_selection = None,
                Some(size) if size != s.mask.size() => {
                    self.voxel_selection = s.moved(IVec3::ZERO, size);
                }
                Some(_) => {}
            }
        }
    }

    /// Runs an edit as one undo step. `change` returns false if it did nothing.
    fn edit(&mut self, change: impl FnOnce(&mut Project) -> bool) {
        self.flush_edit();
        let before = self.project.clone();
        if change(&mut self.project) {
            self.history.commit(before);
        }
        self.ensure_selection();
    }

    /// Call before changing the document from a widget that edits continuously.
    fn begin_edit(&mut self) {
        if self.edit_snapshot.is_none() {
            self.edit_snapshot = Some(self.project.clone());
        }
    }

    fn flush_edit(&mut self) {
        if let Some(before) = self.edit_snapshot.take() {
            self.history.commit(before);
        }
    }

    fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        self.stroke = None;
        self.voxel_selection = None;
        self.modify = modify::Modify::default();
        self.edit_snapshot = None;
        self.project = project;
        self.history = History::default();
        self.path = path;
        let first_visible = self.project.objects.iter().find(|o| !self.project.is_hidden(o));
        self.selected = first_visible
            .or(self.project.objects.first())
            .map_or(0, |o| o.id);
        if let Some((_, index)) = self
            .project
            .object(self.selected)
            .and_then(|o| o.grid.voxels().next())
        {
            self.color = index;
        }
        self.size_input_for = (0, IVec3::ZERO);
        self.frame_all();
    }

    fn load(&mut self, path: &Path) {
        let loaded = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| vox::read(&bytes).map_err(|e| e.to_string()));
        match loaded {
            Ok(loaded) => {
                let count = loaded.project.objects.len();
                self.replace_project(loaded.project, Some(path.to_owned()));
                self.recent.add(path);
                self.status = format!("Opened {} ({count} objects)", self.file_name());
                if !loaded.warnings.is_empty() {
                    self.message("Opened with notes", loaded.warnings.join("\n"));
                }
            }
            Err(e) => {
                if !path.exists() {
                    self.recent.remove(path);
                }
                self.message("Could not open file", format!("{}\n\n{e}", path.display()));
            }
        }
    }

    /// Saves to the current path, asking for one if needed. Returns true on success.
    fn save(&mut self, ask: bool) -> bool {
        self.finish_stroke();
        self.flush_edit();
        let path = match &self.path {
            Some(path) if !ask => path.clone(),
            _ => {
                let name = match &self.path {
                    Some(_) => self.file_name(),
                    None => "untitled.vox".into(),
                };
                let Some(path) = self.vox_dialog().set_file_name(name).save_file() else {
                    return false;
                };
                path
            }
        };
        match write_file(&path, &vox::write(&self.project)) {
            Ok(()) => {
                self.recent.add(&path);
                self.path = Some(path);
                self.history.mark_saved();
                self.status = format!("Saved {}", self.file_name());
                true
            }
            Err(e) => {
                self.message("Could not save", format!("{}\n\n{e}", path.display()));
                false
            }
        }
    }

    fn import(&mut self) {
        let Some(paths) = self.vox_dialog().pick_files() else { return };
        let mut added = 0;
        let mut approximated = 0;
        let mut errors = Vec::new();
        for path in paths {
            let loaded = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| vox::read(&bytes).map_err(|e| e.to_string()));
            match loaded {
                Ok(mut loaded) => {
                    // Give unnamed objects the file's name so they can be told apart.
                    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                    for object in &mut loaded.project.objects {
                        if object.name.is_empty() {
                            object.name = stem.clone().unwrap_or_else(|| "imported".into());
                        }
                    }
                    let mut first = None;
                    self.edit(|project| {
                        let (ids, approx) = ops::import_objects(project, &loaded.project);
                        added += ids.len();
                        approximated += approx;
                        first = ids.first().copied();
                        !ids.is_empty()
                    });
                    if let Some(id) = first {
                        self.selected = id;
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        if added > 0 {
            self.status = format!("Imported {added} objects");
            self.frame_all();
        }
        if approximated > 0 {
            errors.push(format!(
                "The palette is full, so {approximated} colours were matched to the nearest one."
            ));
        }
        if !errors.is_empty() {
            self.message("Import", errors.join("\n"));
        }
    }

    fn export_selected(&mut self) {
        let Some(object) = self.project.object(self.selected) else { return };
        let name = if object.name.is_empty() { "object" } else { &object.name };
        let file = format!("{name}.vox").replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_");
        let mut single = self.project.clone();
        let mut copy = object.clone();
        copy.local = self.project.world_transform(object);
        copy.parent = None;
        copy.hidden = false;
        copy.layer = 0;
        single.objects = vec![copy];
        single.groups.clear();
        let Some(path) = self.vox_dialog().set_file_name(file).save_file() else { return };
        match write_file(&path, &vox::write(&single)) {
            Ok(()) => self.status = format!("Exported {}", path.display()),
            Err(e) => self.message("Could not export", e.to_string()),
        }
    }

    /// Asks where to put the mod and writes it.
    fn write_teardown_mod(&mut self) {
        let files = match teardown::build_mod(&self.project, &self.export_options) {
            Ok(files) => files,
            Err(e) => return self.message("Nothing to export", e),
        };
        let mut picker = self
            .file_dialog()
            .set_title("Choose the folder that will contain the mod (usually Teardown\\mods)");
        if let Some(mods) = teardown_mods_dir() {
            picker = picker.set_directory(mods);
        }
        let Some(parent) = picker.pick_folder() else { return };
        let dir = parent.join(&files.folder);
        let occupied = std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some());
        if occupied {
            let mut question = rfd::MessageDialog::new()
                .set_title("Replace mod files?")
                .set_description(format!(
                    "{} already exists. Replace info.txt, main.xml, spawn.txt and the exported model?",
                    dir.display()
                ))
                .set_buttons(rfd::MessageButtons::YesNo);
            if let Some(parent) = &self.parent {
                question = question.set_parent(parent);
            }
            let answer = question.show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        match teardown::write_mod(&dir, &files) {
            Ok(()) => self.message(
                "Teardown mod exported",
                format!(
                    "{} objects written to\n{}\n\nIn Teardown, open the Mods menu and play \"{}\".",
                    files.object_count,
                    dir.display(),
                    self.export_options.mod_name
                ),
            ),
            Err(e) => self.message("Could not export", e.to_string()),
        }
    }

    /// World bounds of the visible objects, preferring their voxels over empty space.
    fn bounds_of(&self, only: Option<u64>) -> Option<(glam::Vec3, glam::Vec3)> {
        self.project
            .objects
            .iter()
            .filter(|o| match only {
                Some(id) => o.id == id,
                None => !self.project.is_hidden(o),
            })
            .map(|o| {
                let place = self.project.placement(o);
                match o.grid.filled_bounds() {
                    Some((lo, hi)) => {
                        let a = place.grid_to_world(lo.as_vec3());
                        let b = place.grid_to_world((hi + IVec3::ONE).as_vec3());
                        (a.min(b), a.max(b))
                    }
                    None => place.world_bounds(o.grid.size()),
                }
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    fn frame_all(&mut self) {
        if let Some((lo, hi)) = self.bounds_of(None) {
            self.camera.frame(lo, hi);
        }
    }

    fn request(&mut self, pending: Pending) {
        self.finish_stroke();
        self.flush_edit();
        if self.history.is_dirty() {
            self.dialog = Some(Dialog::Unsaved(pending));
        } else {
            self.proceed(pending);
        }
    }

    /// Carries out an action once unsaved work has been dealt with.
    fn proceed(&mut self, pending: Pending) {
        match pending {
            Pending::New => {
                let size = self.settings.start_size();
                let project = Project::starting(size, self.settings.start_teardown);
                self.replace_project(project, None);
                self.color = self.settings.start_colour;
                self.status = "New project".into();
            }
            Pending::Open(path) => {
                if let Some(path) = path.or_else(|| self.vox_dialog().pick_file()) {
                    self.load(&path);
                }
            }
            // Closing happens in `ui`, which has the context.
            Pending::Quit => self.allow_close = true,
            Pending::Update(installer) => match updates::run_installer(&installer) {
                Ok(()) => self.allow_close = true,
                Err(e) => self.message("Could not start the installer", e.to_string()),
            },
        }
    }

    fn run(&mut self, command: Command) {
        self.finish_stroke();
        self.flush_edit();
        self.menu_open = false;
        let selected = self.selected;
        match command {
            Command::New => self.request(Pending::New),
            Command::Open => self.request(Pending::Open(None)),
            Command::Save => {
                self.save(false);
            }
            Command::SaveAs => {
                self.save(true);
            }
            Command::Import => self.import(),
            Command::ExportSelected => self.export_selected(),
            Command::ExportTeardown => {
                if self.export_options.author.is_empty() {
                    self.export_options.author = match self.settings.author.trim() {
                        "" => std::env::var("USERNAME").unwrap_or_default(),
                        author => author.to_owned(),
                    };
                }
                self.dialog = Some(Dialog::Export(self.export_options.clone()));
            }
            Command::Exit => self.request(Pending::Quit),
            Command::Settings => self.settings_open = true,
            Command::Help => self.dialog = Some(Dialog::Help),
            Command::Undo => {
                if self.history.undo(&mut self.project) {
                    self.status = "Undone".into();
                }
                self.ensure_selection();
            }
            Command::Redo => {
                if self.history.redo(&mut self.project) {
                    self.status = "Redone".into();
                }
                self.ensure_selection();
            }
            Command::NewObject => {
                let size = self.settings.start_size();
                // Place it to the right of everything that is there already.
                let x = self
                    .bounds_of(None)
                    .map_or(0, |(_, hi)| hi.x.ceil() as i32 + size.x / 2 + 2);
                let mut id = 0;
                self.edit(|p| {
                    let pos = IVec3::new(x.min(MAX_DIM * 16), 0, size.z / 2);
                    id = p.add_object("object", Grid::new(size), Transform::at(pos));
                    true
                });
                self.selected = id;
                self.frame_all();
            }
            Command::Duplicate => {
                let mut copy = None;
                self.edit(|p| {
                    copy = ops::duplicate_object(p, selected);
                    copy.is_some()
                });
                if let Some(id) = copy {
                    self.selected = id;
                }
            }
            Command::Delete => {
                let mut deleted = false;
                self.edit(|p| {
                    deleted = ops::delete_object(p, selected);
                    deleted
                });
                if !deleted {
                    self.status = "A project needs at least one object".into();
                }
            }
            Command::Merge => {
                let mut outcome = Err(String::new());
                self.edit(|p| {
                    outcome = ops::merge_visible(p);
                    outcome.is_ok()
                });
                match outcome {
                    Ok(id) => self.selected = id,
                    Err(e) => self.message("Cannot merge", e),
                }
            }
            Command::Rotate(axis) => self.edit(|p| {
                ops::rotate_object(p, selected, axis);
                true
            }),
            Command::Flip(axis) => self.edit(|p| {
                ops::flip_object(p, selected, axis);
                true
            }),
            Command::Nudge(delta) => self.edit(|p| {
                ops::move_object(p, selected, delta);
                true
            }),
            Command::Trim => self.edit(|p| {
                let before = p.object(selected).map(|o| o.grid.size());
                ops::trim_object(p, selected);
                before != p.object(selected).map(|o| o.grid.size())
            }),
            Command::ApplySize => {
                let size = self.size_input;
                let mut lost = 0;
                self.edit(|p| {
                    let Some(before) = p.object(selected).map(|o| (o.grid.size(), o.grid.count()))
                    else {
                        return false;
                    };
                    ops::resize_object(p, selected, size);
                    let Some(o) = p.object(selected) else { return false };
                    lost = before.1 - o.grid.count();
                    o.grid.size() != before.0
                });
                if lost > 0 {
                    self.status = format!("{lost} voxels did not fit and were removed (Ctrl+Z restores)");
                }
            }
            Command::DropToGround | Command::Recentre => {
                let Some((lo, hi)) = self.bounds_of(Some(selected)) else { return };
                let delta = if matches!(command, Command::DropToGround) {
                    IVec3::new(0, 0, -lo.z.round() as i32)
                } else {
                    let middle = (lo + hi) * 0.5;
                    IVec3::new(-middle.x.round() as i32, -middle.y.round() as i32, 0)
                };
                if delta != IVec3::ZERO {
                    self.edit(|p| {
                        ops::move_object(p, selected, delta);
                        true
                    });
                }
            }
            Command::ToggleHidden => self.edit(|p| {
                let Some(o) = p.object_mut(selected) else { return false };
                o.hidden = !o.hidden;
                true
            }),
            Command::Isolate => self.edit(|p| {
                for o in &mut p.objects {
                    o.hidden = o.id != selected;
                }
                true
            }),
            Command::ShowAll => self.edit(|p| {
                for o in &mut p.objects {
                    o.hidden = false;
                }
                for g in &mut p.groups {
                    g.hidden = false;
                }
                for l in &mut p.layers {
                    l.attrs.retain(|(k, _)| k != "_hidden");
                }
                true
            }),
            Command::SelectAllVoxels => {
                if let Some(object) = self.project.object(selected) {
                    let size = object.grid.size();
                    self.voxel_selection =
                        VoxelSelection::with_box(None, selected, size, IVec3::ZERO, size - IVec3::ONE);
                    let keeps = matches!(self.tool, Tool::SelectVoxels | Tool::MoveVoxels)
                        || modify::is_modify(self.tool);
                    if !keeps {
                        self.set_tool(Tool::SelectVoxels);
                    }
                }
            }
            Command::Deselect => self.voxel_selection = None,
            Command::DeleteVoxels => {
                if let Some(mask) = self.selection().map(|s| s.mask.clone()) {
                    self.edit(|p| {
                        p.object_mut(selected).is_some_and(|o| {
                            let cells = mask.voxels().map(|(p, _)| p);
                            ops::apply(&mut o.grid, cells, ops::Mode::Erase, 0, [false; 3])
                        })
                    });
                }
            }
            Command::ApplyModify => self.apply_modify(),
            Command::SetView(view) => self.camera.set_view(view),
            Command::Frame => {
                if let Some((lo, hi)) = self.bounds_of(Some(selected)) {
                    self.camera.frame(lo, hi);
                }
            }
            Command::TeardownPalette => {
                self.edit(|p| {
                    palette::apply_teardown(p);
                    true
                });
                self.status = "Teardown palette applied; voxels keep their index".into();
            }
            Command::DefaultPalette => {
                self.edit(|p| {
                    p.palette = palette::magicavoxel_default();
                    p.materials.clear();
                    p.extra_chunks.retain(|(id, _)| id != b"NOTE" && id != b"IMAP");
                    true
                });
                self.status = "MagicaVoxel default palette applied".into();
            }
            Command::AssignMaterial(material) => {
                let color = self.color;
                let mut outcome = Ok(color);
                self.edit(|p| {
                    outcome = ops::assign_material(p, color, material);
                    outcome.as_ref().is_ok_and(|slot| *slot != color)
                });
                match outcome {
                    Ok(slot) => {
                        self.color = slot;
                        self.status = format!(
                            "Colour is now {} (index {slot})",
                            material.label().to_lowercase()
                        );
                    }
                    Err(e) => self.message("Cannot change material", e),
                }
            }
            Command::CheckModel => self.dialog = Some(Dialog::Check(teardown::check(&self.project))),
        }
    }

    /// Brings the interface in line with the settings, which may have just changed.
    fn apply_settings(&mut self, ctx: &egui::Context) {
        theme::set_current(self.settings.look);
        if self.styled_for != Some(self.settings.look) {
            theme::apply(ctx, self.settings.look);
            self.styled_for = Some(self.settings.look);
        }
        // Rescaling in the middle of a drag would move the slider being dragged.
        if !ctx.input(|i| i.pointer.any_down()) && ctx.zoom_factor() != self.settings.ui_scale {
            ctx.set_zoom_factor(self.settings.ui_scale);
        }
        self.history.set_limit(self.settings.undo_steps);
    }

    fn set_tool(&mut self, tool: Tool) {
        if tool != self.tool {
            self.reset_modify();
        }
        self.tool = tool;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        let command = Modifiers::COMMAND;
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let typing = ctx.text_edit_focused() || self.menu_open;
        let has_selection = self.voxel_selection.is_some();
        // Tools for which a selection, not the object, is what Delete removes.
        let voxel_tool = matches!(self.tool, Tool::SelectVoxels | Tool::MoveVoxels)
            || modify::is_modify(self.tool);
        let mut queued = Vec::new();
        let mut tool = None;
        ctx.input_mut(|i| {
            let mut on = |m: Modifiers, k: Key| i.consume_shortcut(&KeyboardShortcut::new(m, k));
            // The more specific combination has to be consumed first.
            if on(shift, Key::S) {
                queued.push(Command::SaveAs);
            }
            if on(command, Key::S) {
                queued.push(Command::Save);
            }
            if on(command, Key::O) {
                queued.push(Command::Open);
            }
            if on(command, Key::N) {
                queued.push(Command::New);
            }
            if on(Modifiers::NONE, Key::F1) {
                queued.push(Command::Help);
            }
            if on(Modifiers::ALT, Key::S) {
                queued.push(Command::Settings);
            }
            if typing {
                return;
            }
            if on(shift, Key::Z) || on(command, Key::Y) {
                queued.push(Command::Redo);
            }
            if on(command, Key::Z) {
                queued.push(Command::Undo);
            }
            if on(command, Key::D) {
                queued.push(Command::Duplicate);
            }
            if on(command, Key::A) {
                queued.push(Command::SelectAllVoxels);
            }
            let none = Modifiers::NONE;
            if has_selection && on(none, Key::Escape) {
                queued.push(Command::Deselect);
            }
            if modify::is_modify(self.tool) && on(none, Key::Enter) {
                queued.push(Command::ApplyModify);
            }
            let delete = if voxel_tool && has_selection { Command::DeleteVoxels } else { Command::Delete };
            for (key, command) in [
                (Key::Delete, delete),
                (Key::F, Command::Frame),
                (Key::H, Command::ToggleHidden),
                (Key::ArrowLeft, Command::Nudge(IVec3::NEG_X)),
                (Key::ArrowRight, Command::Nudge(IVec3::X)),
                (Key::ArrowUp, Command::Nudge(IVec3::Y)),
                (Key::ArrowDown, Command::Nudge(IVec3::NEG_Y)),
                (Key::PageUp, Command::Nudge(IVec3::Z)),
                (Key::PageDown, Command::Nudge(IVec3::NEG_Z)),
            ] {
                if on(none, key) {
                    queued.push(command);
                }
            }
            for (key, t) in [
                (Key::A, Tool::Attach),
                (Key::E, Tool::Erase),
                (Key::P, Tool::Paint),
                (Key::G, Tool::Fill),
                (Key::I, Tool::Pick),
                (Key::V, Tool::Select),
                (Key::M, Tool::Move),
                (Key::S, Tool::SelectVoxels),
                (Key::T, Tool::MoveVoxels),
                (Key::X, Tool::Mirror),
                (Key::R, Tool::Repeat),
            ] {
                if on(none, key) {
                    tool = Some(t);
                }
            }
            // The number keys choose the shape, or how to select.
            let selecting = self.tool == Tool::SelectVoxels;
            for (key, shape, by) in [
                (Key::Num1, Shape::Brush, SelectBy::Brush),
                (Key::Num2, Shape::Box, SelectBy::Box),
                (Key::Num3, Shape::Line, SelectBy::Colour),
            ] {
                if on(none, key) {
                    if selecting {
                        self.select_by = by;
                    } else {
                        self.shape = shape;
                    }
                }
            }
            if on(none, Key::O) {
                self.camera.orthographic = !self.camera.orthographic;
            }
            if on(none, Key::OpenBracket) {
                self.brush_size = (self.brush_size - 1).max(1);
            }
            if on(none, Key::CloseBracket) {
                self.brush_size = (self.brush_size + 1).min(32);
            }
        });
        if let Some(t) = tool {
            self.set_tool(t);
        }
        self.commands.extend(queued);
    }
}

impl eframe::App for VBuildApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ensure_selection();

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            self.finish_stroke();
            self.flush_edit();
            if self.history.is_dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Unsaved(Pending::Quit));
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped
            && self.dialog.is_none()
        {
            self.request(Pending::Open(Some(path)));
        }
        self.shortcuts(&ctx);
        self.apply_settings(&ctx);
        self.poll_updates(&ctx);

        egui::Panel::top("ribbon")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ui, |ui| self.ribbon(ui));
        if self.settings.status_bar {
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        }
        self.sync_size_input();
        self.docked_panels(ui);
        egui::CentralPanel::no_frame().show(ui, |ui| self.viewport(ui));
        // After the view, so the click that closes the menu does not also edit.
        self.application_menu(&ctx);
        self.detached_panels(&ctx);
        self.settings_window(&ctx);
        self.dialogs(&ctx);

        let commands = std::mem::take(&mut self.commands);
        if !commands.is_empty() {
            for command in commands {
                self.run(command);
            }
            ctx.request_repaint();
        }
        // A widget edit is finished once nothing is being dragged or typed.
        if !self.panel_busy && !ctx.input(|i| i.pointer.any_down()) && !ctx.text_edit_focused() {
            self.flush_edit();
            if self.settings != self.saved_settings {
                self.settings.save();
                self.saved_settings = self.settings.clone();
            }
        }

        let marker = if self.history.is_dirty() { "*" } else { "" };
        let title = format!("{}{marker} - VBuild", self.file_name());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if self.allow_close && !ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        if self.settings != self.saved_settings {
            self.settings.save();
        }
        if let (Some(gl), Some(renderer)) = (gl, &self.renderer)
            && let Ok(mut renderer) = renderer.lock()
        {
            renderer.destroy(gl);
        }
    }
}

/// Writes through a temporary file so a failure never leaves a half written project.
fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

fn teardown_mods_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    ["Documents", "OneDrive\\Documents"]
        .into_iter()
        .map(|docs| home.join(docs).join("Teardown").join("mods"))
        .find(|p| p.is_dir())
}

/// Read before the window exists, so it can open maximised.
pub fn start_maximized() -> bool {
    Settings::load().maximized
}

/// The icon of the window, which is also the one on the taskbar.
pub fn window_icon() -> egui::IconData {
    const SIZE: u32 = 256;
    egui::IconData { rgba: appicon::app_icon(SIZE), width: SIZE, height: SIZE }
}
