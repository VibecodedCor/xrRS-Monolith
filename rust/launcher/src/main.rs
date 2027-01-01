//! The launcher of the xrRS engine, with the look of an X-ray film: pick a game or a modpack, a renderer and a few settings.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod games;
mod library;
mod mo2;
mod motion;
mod settings;
mod start;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use games::{Api, Game};
use library::{Kept, Library};
use motion::{eased, mix, Pose, Slide};
use settings::{Settings, SHADOWS};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const SIZE: [f32; 2] = [1200.0, 720.0];
const SIDE: f32 = 36.0;

const GROUND: Color32 = Color32::from_rgb(3, 5, 6);
const PANEL: Color32 = Color32::from_rgb(10, 18, 22);
const EDGE: Color32 = Color32::from_rgb(85, 113, 126);
const DIM_EDGE: Color32 = Color32::from_rgb(59, 82, 93);
const TEXT: Color32 = Color32::from_rgb(214, 236, 245);
const SOFT: Color32 = Color32::from_rgb(169, 195, 207);
const LIT: Color32 = Color32::from_rgb(207, 238, 251);
const ON_LIT: Color32 = Color32::from_rgb(6, 34, 46);
const PLAY: Color32 = Color32::from_rgb(255, 122, 69);
const ON_PLAY: Color32 = Color32::from_rgb(28, 8, 0);
const PLAY_HOVERED: Color32 = Color32::from_rgb(255, 152, 110);
const OFF: Color32 = Color32::from_rgb(26, 38, 44);

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
fn normal(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../art/icon.png")).expect("the icon is a picture");
    let window = egui::ViewportBuilder::default()
        .with_inner_size(SIZE)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_decorations(false)
        .with_icon(icon);
    let options = eframe::NativeOptions { viewport: window, centered: true, persist_window: false, ..Default::default() };
    eframe::run_native("xrRS Monolith", options, Box::new(|context| Ok(Box::new(Launcher::new(&context.egui_ctx)))))
}

fn look(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let all = [
        ("medium", &include_bytes!("../art/ChivoMono-Medium.ttf")[..]),
        ("semibold", &include_bytes!("../art/ChivoMono-SemiBold.ttf")[..]),
    ];
    for (name, data) in all {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(data).into());
    }
    // Behind ours stay those of egui, for letters that ours doesn't have.
    let others = fonts.families[&FontFamily::Proportional].clone();
    let with = |first: &str| [vec![first.to_owned()], others.clone()].concat();
    fonts.families.insert(FontFamily::Name("bold".into()), with("semibold"));
    fonts.families.insert(FontFamily::Proportional, with("medium"));
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(egui::TextStyle::Body, normal(15.0));
        style.text_styles.insert(egui::TextStyle::Button, normal(15.0));
        style.spacing.interact_size = vec2(40.0, 40.0);
        style.spacing.button_padding = vec2(14.0, 8.0);
        style.spacing.icon_width = 22.0;
        style.spacing.icon_width_inner = 14.0;
        style.spacing.icon_spacing = 10.0;
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        v.panel_fill = GROUND;
        v.window_fill = PANEL;
        v.extreme_bg_color = PANEL;
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.selection.bg_fill = Color32::from_rgb(40, 84, 102);
        v.selection.stroke = Stroke::new(2.0, PLAY);
        for (w, edge, fill) in [
            (&mut v.widgets.noninteractive, DIM_EDGE, GROUND),
            (&mut v.widgets.inactive, EDGE, PANEL),
            (&mut v.widgets.hovered, LIT, Color32::from_rgb(20, 36, 43)),
            (&mut v.widgets.active, PLAY, Color32::from_rgb(28, 48, 57)),
            (&mut v.widgets.open, LIT, Color32::from_rgb(20, 36, 43)),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, edge);
            w.fg_stroke = Stroke::new(1.5, TEXT);
            w.corner_radius = 3.into();
            w.expansion = 0.0;
        }
    });
}

#[derive(PartialEq)]
enum Page {
    Play,
    Library,
}

/// What the work beside the window found
enum News {
    /// Entries of the library, looked at again
    Library(Vec<(Kept, Option<Game>)>),
    /// Found on the drives, or in a folder that the player chose
    Found(Vec<Game>, &'static str),
}

struct Launcher {
    crab: egui::TextureHandle,
    page: Page,
    all: Vec<(Kept, Option<Game>)>,
    chosen: usize,
    api: Api,
    settings: Settings,
    news: Option<Receiver<News>>,
    message: String,
    /// The game that runs, or Mod Organizer with it
    playing: Option<std::process::Child>,
    asked_to_clear: bool,
    /// Seconds, which stand still while nothing is drawn
    clock: f32,
    /// Whether the player wants no animations
    calm: bool,
    /// When the message, the page, the last scan of the film and the last start began
    message_since: f32,
    /// Whether the message goes away by itself. What the player has to do something about stays.
    brief: bool,
    page_since: f32,
    scan_since: f32,
    start_since: Option<f32>,
    /// Which plate the light is under
    light: Slide,
    /// Where the line under the name of the page is
    tab: Slide,
    options: bool,
}

/// How long the window shows that the game starts, before it goes out of the way
const STARTING: f32 = 1.1;
const SCAN: f32 = 1.3;

impl Launcher {
    fn new(ctx: &egui::Context) -> Self {
        look(ctx);
        let picture = image::load_from_memory(include_bytes!("../art/crab.jpg")).expect("the crab is a picture").into_rgba8();
        let size = [picture.width() as usize, picture.height() as usize];
        let crab = ctx.load_texture("crab", egui::ColorImage::from_rgba_unmultiplied(size, &picture), egui::TextureOptions::LINEAR);
        let mut me = Launcher {
            crab,
            page: Page::Play,
            all: Vec::new(),
            chosen: 0,
            api: Api::Dx11,
            settings: Settings::default(),
            news: None,
            message: String::new(),
            playing: None,
            asked_to_clear: false,
            clock: 0.0,
            calm: motion::wants_calm(),
            message_since: 0.0,
            brief: false,
            page_since: 0.0,
            scan_since: 0.0,
            start_since: None,
            light: Slide::at(0.0),
            tab: Slide::at(0.0),
            options: false,
        };
        match Library::read() {
            Some(library) => {
                me.chosen = library.last;
                me.api = Api::ALL.get(library.api).copied().unwrap_or(Api::Dx11);
                me.light = Slide::at(me.api as usize as f32);
                me.work(ctx, move || {
                    News::Library(library.all.into_iter().map(|k| (k.clone(), Library::look(&k))).collect())
                });
            }
            None => me.search(ctx),
        }
        me
    }

    /// Does something that may take a while on another thread.
    fn work(&mut self, ctx: &egui::Context, what: impl FnOnce() -> News + Send + 'static) {
        let (to, from) = channel();
        self.news = Some(from);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = to.send(what());
            ctx.request_repaint();
        });
    }

    fn search(&mut self, ctx: &egui::Context) {
        self.say("Looking for games and modpacks on your drives.");
        self.work(ctx, || {
            let own = std::env::current_exe().ok();
            let own = own.as_deref().and_then(|p| p.parent());
            News::Found(games::find(&start::drives(), own), "I found nothing new. Add the folder yourself.")
        });
    }

    fn add(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        let folder = rfd::FileDialog::new().set_title("Choose the folder of Mod Organizer or of Anomaly").pick_folder();
        #[cfg(not(windows))]
        let folder = std::env::var_os("XRRS_ADD").map(std::path::PathBuf::from);
        if let Some(folder) = folder {
            self.say("Looking into that folder.");
            self.work(ctx, move || {
                News::Found(games::meant_by(&folder), "No Anomaly and no Mod Organizer for it in that folder, or it's already in the list.")
            });
        }
    }

    fn say(&mut self, what: impl Into<String>) {
        self.message = what.into();
        self.message_since = self.clock;
        self.brief = false;
    }

    fn say_briefly(&mut self, what: impl Into<String>) {
        self.say(what);
        self.brief = !self.calm;
    }

    fn take_news(&mut self) {
        let Some(news) = self.news.as_ref().and_then(|n| n.try_recv().ok()) else { return };
        self.news = None;
        self.message.clear();
        match news {
            News::Library(all) => {
                self.all = all;
                self.choose(self.chosen);
            }
            News::Found(games, none) => {
                let was_empty = self.all.is_empty();
                let before = self.all.len();
                for game in games {
                    if let Some((_, known)) = self.all.iter_mut().find(|(k, _)| game.is_same(&k.place, k.global.as_deref())) {
                        *known = Some(game);
                        continue;
                    }
                    let kept = Kept {
                        place: game.place.clone(),
                        global: game.global().map(str::to_owned),
                        name: library::plain(&game.name),
                        profile: game.first_profile(),
                    };
                    self.all.push((kept, Some(game)));
                }
                match self.all.len() - before {
                    0 => self.say(none),
                    1 => self.say_briefly(format!("Added {}.", self.all[before].0.name)),
                    n => self.say_briefly(format!("Added {n} games and modpacks.")),
                }
                self.choose(if was_empty { 0 } else { self.chosen });
                self.save();
            }
        }
    }

    fn choose(&mut self, which: usize) {
        self.chosen = which.min(self.all.len().saturating_sub(1));
        self.asked_to_clear = false;
        self.settings = self.game().map(|g| Settings::read(&g.folder)).unwrap_or_default();
        // A renderer that this game doesn't have gives way to one that it has.
        if let Some(there) = self.game().filter(|g| g.engines[self.api as usize].is_none()).and_then(|g| Api::ALL.into_iter().find(|&a| g.engines[a as usize].is_some())) {
            self.pick(there);
        }
    }

    fn pick(&mut self, api: Api) {
        self.asked_to_clear = false;
        if self.api != api {
            self.api = api;
            self.light.go(self.clock, api as usize as f32);
            self.scan_since = self.clock;
        }
    }

    fn show(&mut self, page: Page) {
        self.asked_to_clear = false;
        self.options = false;
        if self.page != page {
            self.page_since = self.clock;
            self.tab.go(self.clock, if page == Page::Play { 0.0 } else { 1.0 });
            self.page = page;
            self.message.clear();
        }
    }

    fn save(&mut self) {
        let library = Library { all: self.all.iter().map(|(k, _)| k.clone()).collect(), last: self.chosen, api: self.api as usize };
        if let Err(e) = library.write() {
            self.say(format!("Your list couldn't be saved: {e}"));
        }
    }

    fn game(&self) -> Option<&Game> {
        self.all.get(self.chosen)?.1.as_ref()
    }

    fn play(&mut self, ctx: &egui::Context) {
        let Some((kept, Some(game))) = self.all.get(self.chosen) else { return };
        let Some(engine) = &game.engines[self.api as usize] else { return };
        if game.modpack.is_some() && start::is_running("ModOrganizer.exe") {
            self.say("Mod Organizer is open. Close it, then press Play again.");
            return;
        }
        if let Err(e) = self.settings.write(&game.folder) {
            self.say(format!("The settings couldn't be saved, so the game wasn't started: {e}"));
            return;
        }
        match start::start(game, engine, &kept.profile) {
            Ok(child) => {
                self.playing = Some(child);
                self.say(format!("{} is running.", kept.name));
                self.options = false;
                self.save();
                if self.calm {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                } else {
                    self.start_since = Some(self.clock);
                }
            }
            Err(e) => self.say(format!("It couldn't be started: {e}")),
        }
    }

    fn watch(&mut self, ctx: &egui::Context) {
        let Some(child) = &mut self.playing else { return };
        let end = match child.try_wait() {
            Ok(None) => return ctx.request_repaint_after(Duration::from_secs(1)),
            Ok(Some(end)) if end.success() => "The game was closed.".to_owned(),
            Ok(Some(end)) => format!("The game ended with an error ({end})."),
            Err(e) => format!("I lost sight of the game: {e}"),
        };
        self.say(end);
        self.start_since = None;
        self.scan_since = self.clock;
        self.playing = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    }

    fn clear(&mut self) {
        let Some(game) = self.game() else { return };
        let Some(engine) = &game.engines[self.api as usize] else { return };
        if !self.asked_to_clear {
            self.asked_to_clear = true;
            self.say("This deletes the compiled shaders. The next start takes longer. Press again to do it.");
            return;
        }
        let said = match start::clear_shaders(&game.folder, engine) {
            Ok(n) => format!("Deleted {n} compiled shaders."),
            Err(e) => format!("The shaders couldn't be deleted: {e}"),
        };
        self.say(said);
        self.asked_to_clear = false;
    }
}

/// A plain switch with its name
fn switch(ui: &mut Ui, on: &mut bool, name: &str) {
    let (area, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, name));
    let t = ui.ctx().animate_bool_with_time(response.id, *on, if motion::wants_calm() { 0.0 } else { 0.14 });
    let paint = ui.painter();
    paint.text(area.left_center(), Align2::LEFT_CENTER, name, normal(15.0), if response.hovered() { LIT } else { TEXT });
    let track = Rect::from_center_size(area.right_center() - vec2(21.0, 0.0), vec2(42.0, 22.0));
    let edge = if response.has_focus() { Stroke::new(3.0, PLAY) } else { Stroke::new(1.0, mix(EDGE, LIT, t)) };
    paint.rect(track, 11.0, mix(GROUND, LIT, t), edge, StrokeKind::Outside);
    paint.circle_filled(pos2(egui::lerp(track.left() + 11.0..=track.right() - 11.0, t), track.center().y), 7.0, mix(SOFT, ON_LIT, t));
}

/// Where things of a part of the window go
fn part(ui: &mut Ui, rect: Rect, layout: egui::Layout, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), add);
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn row() -> egui::Layout {
    egui::Layout::left_to_right(egui::Align::Center)
}
fn column() -> egui::Layout {
    egui::Layout::top_down(egui::Align::Min)
}

/// A button that is painted by hand. It says its name to screen readers and shows when the keyboard is on it.
fn place_button(ui: &mut Ui, area: Rect, name: &str, on: bool) -> egui::Response {
    let sense = if on { Sense::click() } else { Sense::hover() };
    let response = ui.interact(area, ui.scope_id().with(name), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name));
    if response.has_focus() {
        ui.painter().rect_stroke(area, 3.0, Stroke::new(3.0, PLAY), StrokeKind::Outside);
    }
    if on { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

impl Launcher {
    fn header(&mut self, ui: &mut Ui) {
        let drag = ui.interact(rect(0.0, 0.0, SIZE[0], 56.0), ui.scope_id().with("header"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        ui.painter().text(pos2(SIDE, 28.0), Align2::LEFT_CENTER, "xrRS Monolith", bold(17.0), TEXT);
        let tab = self.tab.now(self.clock);
        let line = egui::Rangef::new(egui::lerp(216.0..=286.0, tab), egui::lerp(254.0..=364.0, tab));
        ui.painter().hline(line, 42.0, Stroke::new(2.0, PLAY));
        for (x, width, name, page) in [(206.0, 58.0, "Play", Page::Play), (276.0, 98.0, "Modpacks", Page::Library)] {
            let area = rect(x, 6.0, width, 44.0);
            let here = self.page == page;
            let response = place_button(ui, area, name, true);
            let color = if here { PLAY } else if response.hovered() { LIT } else { TEXT };
            ui.painter().text(area.center(), Align2::CENTER_CENTER, name, normal(15.0), color);
            if response.clicked() {
                self.show(page);
            }
        }
        for (x, name) in [(SIZE[0] - 104.0, "Minimize"), (SIZE[0] - 56.0, "Close")] {
            let area = rect(x, 6.0, 48.0, 44.0);
            let response = place_button(ui, area, name, true);
            if response.hovered() {
                ui.painter().rect_filled(area, 3.0, OFF);
            }
            let (c, line) = (area.center(), Stroke::new(1.5, TEXT));
            if name == "Close" {
                ui.painter().line_segment([c - vec2(5.5, 5.5), c + vec2(5.5, 5.5)], line);
                ui.painter().line_segment([c + vec2(-5.5, 5.5), c + vec2(5.5, -5.5)], line);
            } else {
                ui.painter().line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], line);
            }
            if response.clicked() {
                let what = if name == "Close" { egui::ViewportCommand::Close } else { egui::ViewportCommand::Minimized(true) };
                ui.ctx().send_viewport_cmd(what);
            }
        }
    }

    /// Draws on for as long as something moves. Behind another window, and while the game runs, nothing does.
    fn repaint(&self, ctx: &egui::Context) {
        if self.calm {
            return;
        }
        let since = self.page_since.max(self.message_since).max(self.scan_since);
        let fast = self.clock - since < SCAN || self.light.moves(self.clock) || self.tab.moves(self.clock) || self.start_since.is_some();
        if fast {
            ctx.request_repaint();
        } else if self.playing.is_none() && self.page == Page::Play && ctx.input(|i| i.focused) {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// The crab. A scan goes over it when the window opens and when the renderer changes.
    fn film(&self, ui: &Ui) {
        let size = self.crab.resolution_vec2();
        let area = rect(210.0, 50.0, 780.0, 780.0 * size.y / size.x);
        let page = eased(self.clock, self.page_since, 0.4);
        let there = if self.page == Page::Play { page } else { 1.0 - page };
        if there <= 0.0 {
            return;
        }
        let scan = ((self.clock - self.scan_since) / SCAN).clamp(0.0, 1.0) * 1.2;
        let first = self.scan_since == 0.0;
        // Twice, when the game starts
        let snap = self.start_since.map_or(0.0, |since| ((self.clock - since) * 12.0).sin().max(0.0) * f32::from(self.clock - since < 0.79));
        let pose = Pose { clock: if self.calm { 0.0 } else { self.clock }, snap };
        let film = motion::film(self.crab.id(), area, pose, |uv| {
            let shown = if first { ((scan - uv.y) * 8.0).clamp(0.0, 1.0) } else { 1.0 };
            Color32::WHITE.gamma_multiply(shown * there)
        });
        ui.painter().add(film);
        if scan < 1.2 {
            let light = motion::film(self.crab.id(), area, pose, |uv| {
                let near = 1.0 - ((scan - uv.y).abs() * 7.0).min(1.0);
                Color32::from_additive_luminance((near * near * there * 210.0) as u8)
            });
            ui.painter().add(light);
        }
        let clear = Color32::from_rgba_unmultiplied(GROUND.r(), GROUND.g(), GROUND.b(), 0);
        ui.painter().add(motion::fade(rect(1.0, 380.0, SIZE[0] - 2.0, 180.0), clear, GROUND));
    }

    fn play_page(&mut self, ui: &mut Ui) {
        ui.multiply_opacity(eased(self.clock, self.page_since, 0.4));
        // What is lower comes a little later.
        let late = |n: f32| 18.0 * (1.0 - eased(self.clock, self.page_since + 0.07 * n, 0.45));
        let (plates, bar) = (480.0 + late(0.0), 628.0 + late(1.5));
        self.message_line(ui, 448.0);
        self.plates(ui, plates);
        self.bar(ui, bar);
        self.play_button(ui, rect(SIZE[0] - SIDE - 245.0, bar - 4.0, 245.0, 56.0));
        self.options_panel(ui, bar);
    }

    fn message_line(&self, ui: &Ui, y: f32) {
        if !self.message.is_empty() {
            let paint = ui.painter();
            let text = paint.layout(self.message.clone(), normal(15.0), LIT, SIZE[0] - 2.0 * SIDE - 24.0);
            let gone = if self.brief { eased(self.clock, self.message_since + 5.0, 0.5) } else { 0.0 };
            let there = eased(self.clock, self.message_since, 0.3) - gone;
            if there <= 0.0 {
                return;
            }
            let mut paint = paint.clone();
            paint.multiply_opacity(there);
            let area = Rect::from_min_size(pos2(SIDE, y - text.size().y / 2.0 - 7.0 + 8.0 * (1.0 - there)), text.size() + vec2(24.0, 14.0));
            let area = area.translate(vec2(0.0, (y + 15.0 - area.bottom()).min(0.0)));
            paint.rect_filled(area, 3.0, Color32::from_rgba_unmultiplied(10, 18, 22, 235));
            paint.galley(area.min + vec2(12.0, 7.0), text, LIT);
        }
    }

    /// What a renderer's plate says, and whether it can be played
    fn state(&self, api: Api) -> (&'static str, bool) {
        match (api, self.game().map(|g| &g.engines[api as usize])) {
            (_, None) => ("", false),
            (_, Some(None)) => ("Not in this game yet", false),
            (Api::Dx11, Some(Some(e))) if !e.ours => ("The game's original engine", true),
            (Api::Dx11, _) => ("Recommended", true),
            _ => ("Test version, no DLSS or FSR yet", true),
        }
    }

    fn plates(&mut self, ui: &mut Ui, y: f32) {
        const WIDTH: f32 = 365.333;
        let place = |n: f32| rect(SIDE + n * 381.333, y, WIDTH, 112.0);
        let mut responses = Vec::new();
        for (n, api) in Api::ALL.into_iter().enumerate() {
            let area = place(n as f32);
            let mut response = place_button(ui, area, api.name(), true);
            let hovered = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), if self.calm { 0.0 } else { 0.12 });
            if self.game().is_some() && !self.state(api).1 {
                response = response.on_hover_text(format!("Put {} beside the game's other engine files, then open the launcher again.", api.file()));
            }
            ui.painter().rect(area, 3.0, Color32::from_rgba_unmultiplied(9, 17, 21, 224), Stroke::new(1.0, mix(DIM_EDGE, LIT, hovered)), StrokeKind::Inside);
            responses.push((api, response));
        }
        let light = place(self.light.now(self.clock));
        let breath = if self.calm { 0.0 } else { (self.clock * 1.6).sin() * 12.0 };
        let glow = Color32::from_rgba_unmultiplied(150, 215, 245, (88.0 + breath) as u8);
        ui.painter().add(egui::Shadow { offset: [0, 0], blur: 40, spread: 0, color: glow }.as_shape(light, 3.0));
        ui.painter().rect_filled(light, 3.0, LIT);
        for (n, (api, response)) in responses.into_iter().enumerate() {
            let area = place(n as f32);
            let (state, there) = self.state(api);
            let pale = if there { TEXT } else { mix(GROUND, SOFT, 0.72) };
            let write = |clip: Rect, color: Color32| {
                let paint = ui.painter().with_clip_rect(clip);
                paint.text(area.min + vec2(20.0, 44.0), Align2::LEFT_CENTER, api.name(), bold(30.0), color);
                paint.text(area.min + vec2(20.0, 83.0), Align2::LEFT_CENTER, state, normal(14.0), color);
            };
            // Letters are dark where the light is behind them.
            write(area, pale);
            let lit = area.intersect(light);
            if lit.is_positive() {
                ui.painter().with_clip_rect(lit).rect_filled(light, 3.0, LIT);
                write(lit, ON_LIT);
            }
            if response.clicked() {
                self.pick(api);
            }
        }
    }

    /// Which game, which profile with how many mods, and the options
    fn bar(&mut self, ui: &mut Ui, y: f32) {
        part(ui, rect(SIDE, y, 840.0, 48.0), row(), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.spacing_mut().interact_size.y = 48.0;
            if self.all.is_empty() {
                ui.add_enabled_ui(self.news.is_none(), |ui| {
                    if ui.button("Add a game or modpack").clicked() {
                        self.add(&ui.ctx().clone());
                    }
                    if ui.button("Search my drives").clicked() {
                        self.search(&ui.ctx().clone());
                    }
                });
                return;
            }
            let mut chosen = self.chosen;
            // A long name is cut off at the width of its own part.
            ui.allocate_ui_with_layout(vec2(250.0, 48.0), row(), |ui| {
                egui::ComboBox::from_id_salt("game").width(250.0).height(300.0).truncate().selected_text(&self.all[chosen].0.name).show_ui(ui, |ui| {
                    for (n, (kept, _)) in self.all.iter().enumerate() {
                        ui.selectable_value(&mut chosen, n, &kept.name);
                    }
                });
            });
            if chosen != self.chosen {
                self.message.clear();
                self.choose(chosen);
                self.save();
            }
            let (kept, game) = &mut self.all[chosen];
            let old = kept.profile.clone();
            match game {
                None if self.news.is_some() => {}
                None => {
                    ui.label("Not there now. Is its drive plugged in?");
                }
                Some(Game { modpack: Some(pack), .. }) => {
                    let text = |p: &mo2::Profile| format!("{}, {} mods", p.name, p.mods);
                    let now = pack.profiles.iter().find(|p| p.name == kept.profile).map_or("Pick a profile".into(), text);
                    ui.allocate_ui_with_layout(vec2(310.0, 48.0), row(), |ui| {
                        egui::ComboBox::from_id_salt("profile").width(310.0).height(300.0).truncate().selected_text(now).show_ui(ui, |ui| {
                            for p in &pack.profiles {
                                ui.selectable_value(&mut kept.profile, p.name.clone(), text(p));
                            }
                        });
                    });
                }
                Some(_) => {}
            }
            if old != self.all[chosen].0.profile {
                self.save();
            }
            let can = self.game().is_some() && self.playing.is_none();
            if ui.add_enabled(can, egui::Button::new("Options").selected(self.options)).clicked() {
                self.options = !self.options;
                self.asked_to_clear = false;
            }
        });
    }

    fn options_panel(&mut self, ui: &mut Ui, bar: f32) {
        let id = ui.scope_id().with("options");
        let t = ui.ctx().animate_bool_with_time(id, self.options, if self.calm { 0.0 } else { 0.16 });
        if t <= 0.0 {
            return;
        }
        let size = vec2(360.0, 290.0);
        let modpack = self.game().is_some_and(|g| g.modpack.is_some());
        // Above its button, which is further left without a profile
        let x = if modpack { 620.0 } else { 298.0 };
        let at = pos2(x, bar - 12.0 - size.y + 14.0 * (1.0 - t));
        let panel = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(at).constrain(false).show(ui.ctx(), |ui| {
            ui.multiply_opacity(t);
            ui.set_min_size(size);
            let area = Rect::from_min_size(at, size);
            ui.painter().rect(area, 3.0, PANEL, Stroke::new(1.0, EDGE), StrokeKind::Inside);
            part(ui, area.shrink(20.0), column(), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.label("Shadow quality");
                let width = (area.width() - 40.0 - 16.0) / 3.0;
                for half in [[None, Some(0), Some(1)], [Some(2), Some(3), Some(4)]] {
                    ui.horizontal(|ui| {
                        for size in half {
                            let on = self.settings.shadows == size;
                            let name = size.map_or("Default", |s: usize| SHADOWS[s]);
                            let text = RichText::new(name).color(if on { ON_LIT } else { TEXT });
                            let button = egui::Button::new(text).min_size(vec2(width, 34.0));
                            let button = if on { button.fill(LIT) } else { button };
                            if ui.add(button).clicked() {
                                self.settings.shadows = size;
                            }
                        }
                    });
                }
                ui.add_space(4.0);
                switch(ui, &mut self.settings.sounds_early, "Load sounds early");
                switch(ui, &mut self.settings.debug, "Debug mode");
                let there = self.state(self.api).1;
                let name = if self.asked_to_clear { "Yes, delete them" } else { "Clear compiled shaders" };
                if ui.add_enabled(there, egui::Button::new(name).min_size(vec2(area.width() - 40.0, 38.0))).clicked() {
                    self.clear();
                }
            });
        });
        let left = ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| p.y < bar && !panel.response.rect.contains(p)));
        if left {
            self.options = false;
            self.asked_to_clear = false;
        }
    }

    fn play_button(&mut self, ui: &mut Ui, area: Rect) {
        let there = self.state(self.api).1;
        let ready = there && self.news.is_none() && self.playing.is_none() && self.has_profile();
        let name = match () {
            _ if self.start_since.is_some() => "Starting",
            _ if self.playing.is_some() => "Running",
            _ if self.game().is_some() && !there => "Not installed",
            _ => "Play",
        };
        let response = place_button(ui, area, &format!("{name} "), ready);
        let time = if self.calm { 0.0 } else { 0.15 };
        let on = ui.ctx().animate_bool_with_time(ui.scope_id().with("ready"), ready || self.start_since.is_some(), time);
        let hovered = ui.ctx().animate_bool_with_time(ui.scope_id().with("hot"), ready && response.hovered(), time);
        let fill = mix(OFF, mix(PLAY, PLAY_HOVERED, hovered), on);
        let glow = egui::Shadow { offset: [0, 0], blur: 30, spread: 0, color: PLAY.gamma_multiply(0.45 * hovered) };
        ui.painter().add(glow.as_shape(area, 3.0));
        ui.painter().rect_filled(area, 3.0, fill);
        if let Some(since) = self.start_since {
            // A light runs over it.
            let x = area.left() - 90.0 + (area.width() + 90.0) * ((self.clock - since) / STARTING * 2.0).fract();
            let mut mesh = egui::Mesh::default();
            for (dx, alpha) in [(0.0, 0.0), (45.0, 0.45), (90.0, 0.0)] {
                for y in [area.top(), area.bottom()] {
                    mesh.colored_vertex(pos2(x + dx, y), Color32::WHITE.gamma_multiply(alpha));
                }
            }
            for n in [0, 2] {
                mesh.add_triangle(n, n + 1, n + 2);
                mesh.add_triangle(n + 1, n + 3, n + 2);
            }
            ui.painter().with_clip_rect(area).add(mesh);
        }
        ui.painter().text(area.center(), Align2::CENTER_CENTER, name, bold(21.0), mix(SOFT, ON_PLAY, on));
        if response.clicked() {
            self.play(&ui.ctx().clone());
        }
    }

    /// A modpack is played with one of its profiles.
    fn has_profile(&self) -> bool {
        let Some((kept, Some(game))) = self.all.get(self.chosen) else { return false };
        game.modpack.as_ref().is_none_or(|p| p.profiles.iter().any(|p| p.name == kept.profile))
    }

    fn library_page(&mut self, ui: &mut Ui) {
        let (clock, since) = (self.clock, self.page_since);
        ui.multiply_opacity(eased(clock, since, 0.3));
        ui.painter().text(pos2(SIDE, 102.0), Align2::LEFT_CENTER, "Your games and modpacks", bold(28.0), TEXT);
        part(ui, rect(SIDE, 132.0, 1128.0, 44.0), row(), |ui| {
            ui.add_enabled_ui(self.news.is_none(), |ui| {
                ui.horizontal_centered(|ui| {
                    if ui.button("Add a folder").clicked() {
                        self.add(&ui.ctx().clone());
                    }
                    if ui.button("Search my drives").clicked() {
                        self.search(&ui.ctx().clone());
                    }
                });
            });
            ui.add_space(8.0);
            ui.label(RichText::new(&self.message).color(LIT));
        });
        let (mut gone, mut play, mut renamed) = (None, None, false);
        part(ui, rect(SIDE, 194.0, 1128.0, 494.0), column(), |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                for (n, (kept, game)) in self.all.iter_mut().enumerate() {
                    let (area, _) = ui.allocate_exact_size(vec2(1112.0, 96.0), Sense::hover());
                    // One comes after the other.
                    let there = eased(clock, since + 0.05 * n.min(8) as f32, 0.35);
                    let area = area.translate(vec2(0.0, 22.0 * (1.0 - there)));
                    let edge = if n == self.chosen { LIT } else { DIM_EDGE };
                    let edge = if ui.rect_contains_pointer(area) { mix(edge, LIT, 0.5) } else { edge };
                    ui.painter().rect(area, 3.0, PANEL, Stroke::new(1.0, edge), StrokeKind::Inside);
                    let at = area.min;
                    ui.push_id(n, |ui| {
                        let name = egui::TextEdit::singleline(&mut kept.name).font(bold(20.0)).text_color(TEXT).frame(egui::Frame::NONE);
                        let name = ui.put(Rect::from_min_size(at + vec2(16.0, 14.0), vec2(440.0, 34.0)), name);
                        renamed |= name.on_hover_text("Click to rename").lost_focus();
                        let place = egui::Label::new(RichText::new(kept.place.display().to_string()).color(SOFT)).truncate();
                        part(ui, Rect::from_min_size(at + vec2(16.0, 56.0), vec2(460.0, 24.0)), row(), |ui| {
                            ui.add(place);
                        });
                        let (first, second) = match game {
                            None => ("Not there now".to_owned(), "Is its drive plugged in?".to_owned()),
                            Some(Game { modpack: None, .. }) => ("Anomaly".into(), "Without Mod Organizer".into()),
                            Some(Game { modpack: Some(pack), .. }) => {
                                let count = pack.profiles.len();
                                let mods = pack.profiles.iter().find(|p| p.name == kept.profile).map_or(0, |p| p.mods);
                                let word = if count == 1 { "profile" } else { "profiles" };
                                (format!("{count} {word}, {mods} mods on"), kept.profile.clone())
                            }
                        };
                        for (text, color, y) in [(first, TEXT, 20.0), (second, SOFT, 54.0)] {
                            part(ui, Rect::from_min_size(at + vec2(500.0, y), vec2(360.0, 24.0)), row(), |ui| {
                                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
                            });
                        }
                        part(ui, Rect::from_min_size(at + vec2(880.0, 0.0), vec2(216.0, 96.0)), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").on_hover_text("Takes it off this list. No file is deleted.").clicked() {
                                gone = Some(n);
                            }
                            if ui.add_enabled(game.is_some(), egui::Button::new("Choose")).clicked() {
                                play = Some(n);
                            }
                        });
                    });
                }
            });
        });
        if let Some(n) = play {
            self.choose(n);
            self.show(Page::Play);
        }
        if let Some(n) = gone {
            self.all.remove(n);
            self.choose(self.chosen - usize::from(n < self.chosen));
        }
        if renamed || gone.is_some() || play.is_some() {
            self.save();
        }
    }
}

impl eframe::App for Launcher {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // After a pause things go on where they were.
        self.clock += if self.calm { 10.0 } else { ctx.input(|i| i.unstable_dt).min(0.05) };
        self.take_news();
        self.watch(ctx);
        if self.start_since.is_some_and(|since| self.clock - since > STARTING) {
            self.start_since = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.repaint(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, GROUND);
        self.film(ui);
        ui.scope(|ui| match self.page {
            Page::Play => self.play_page(ui),
            Page::Library => self.library_page(ui),
        });
        self.header(ui);
        ui.painter().rect_stroke(Rect::from_min_size(pos2(0.0, 0.0), SIZE.into()), 0.0, Stroke::new(1.0, DIM_EDGE), StrokeKind::Inside);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        GROUND.to_normalized_gamma_f32()
    }
}
