//! The game around the level, from the logos on: what a frame does and in which order, which intro plays when, gusts
//! of wind and sounds around the player, what is out of focus, and tips while a level loads. It is a part of [`Persistent`].
//! `src/xrGame/GamePersistent.cpp` has the few steps that need C++.
//!
//! Scripts run in some steps and may change all this meanwhile, so it is kept
//! in cells and never borrowed. An exception or a crash goes through with the whole stack.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::sync::OnceLock;

use crate::ambients::Ambient;
use crate::configs;
use crate::game_server::start::xr_rs_server_restart;
use crate::interface::game_windows;
use crate::core_math::start;
use crate::engine_cpp;
use crate::engine_device as device;
use crate::game_settings::flags::rsKeypress;
use crate::game_settings::{mt_Scheduler, mt_SchedulerRT};
use crate::game_sound::calls::{self as sounds, Sound, Who};
use crate::graphics::settings::psDeviceFlags2;
use crate::environment::{self, Environment};
use crate::graphics::light_track::sky_on;
use crate::handles::Particles;
use crate::player::Player;
use crate::{object, things};
use crate::game_orders;
use crate::input::owner::xr_rs_input_forget_buttons;
use crate::interface::main_menu::{self, xr_rs_main_menu_delete_start};
use crate::interface::native::settings;
use crate::interface::{overlay, tutorial_run};
use crate::loading_screen;
use crate::math::crt::{cosf, sinf};
use crate::math::scalar::{clamp, i_floor};
use crate::math::random::Shared;
use crate::math::{EPS_L, Matrix, PI_MUL_2, Quat, Vec3};
use crate::num::atof;
use crate::persistent::{self, Persistent};
use crate::rules::{Game, questions};
use crate::scripts::bind::offer::{New, Text};
use crate::text_and_console::{console_ffi::execute, console_window};
use crate::{scheduler, the_level};
use crate::scripts::calls::{Function, Given};
use crate::scripts::lua::NUMBER;
use crate::text_and_console::string_table::translated;

questions! {
    /// What a step needs to know or does, see [`Around::answer`]
    pub enum Ask {
        // ---- a frame ----
        /// How many more frames are drawn only to load what they need
        FramesLeft,
        DropTutorials,
        /// The loading screen
        HideScreen,
        CloseMenu,
        IsLevelReady,
        IsPaused,
        MoveCamera,
        EngineFrame,
        /// 1: planned updates have their own thread, 2: also those that come in each frame
        Scheduler,
        RunScheduler,
        RunEachFrame,
        PlayDemos,
        UpdateFocus,

        // ---- intros ----
        /// A game or a spawn was asked for
        HasStart,
        HasLevel,
        MayShowLogos,
        /// By the settings
        AsksForKey,
        IsSingle,
        IsNewGame,
        HasIntro,
        /// Is it still playing?
        IsIntroActive,
        MakeIntro,
        PlayLogo,
        HideConsole,
        EndLogo,
        /// Plays the one that asks for a key
        PlayLoaded,
        /// The game goes on without one
        GoOn,
        PlayGameIntro,
        EndGameIntro,

        // ---- wind and sounds around the player ----
        IsIndoor,
        WeatherWeight,
        /// Are there sounds and effects in the weather `a`? Fills [`Air::ambient`]
        HasAmbient,
        /// [`Air::sound`], at [`Air::place`]. The next two questions are about it
        PlaySound,
        HasLength,
        SoundLength,
        /// [`Air::sound`], that of an effect at [`Air::place`]
        PlayEffectSound,
    }
}

// ---- intros ----

/// What is done in a frame, until something else is: `m_intro_event`
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Nothing,
    StartLogo,
    WatchLogo,
    /// The level is there
    Loaded,
    WatchGame,
}

// ---- wind and sounds ----

/// A gust of wind. Times are in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Gust {
    start: f32,
    in_end: f32,
    end: f32,
    out_end: f32,
    on: bool,
    /// When its particles stop, in milliseconds
    stops_at: u32,
    from_strength: f32,
    to_strength: f32,
    /// The direction, turned from one to the other. w is 0.
    from: Quat,
    to: Quat,
}

/// What others see of it, in `CEnvironment`
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wind {
    strength: f32,
    factor: f32,
    direction: Vec3,
}

/// What blows, with an effect
#[derive(Clone, Copy)]
struct Blast {
    life_ms: u32,
    in_time: f32,
    out_time: f32,
    strength: f32,
    direction: Vec3,
}

/// What is asked about next. It is written between two questions.
struct Air {
    weather: *mut Environment,
    /// Where the next sound plays
    place: Vec3,
    ambient: *const Ambient,
    sound: *mut c_void,
    /// Of the kind of sounds
    name: *const c_char,
}

impl Air {
    fn of(weather: *mut Environment) -> Air {
        Air { weather, place: Vec3::ZERO, ambient: ptr::null(), sound: ptr::null_mut(), name: ptr::null() }
    }
}

fn part_of(now: f32, start: f32, end: f32) -> f32 {
    let all = end - start;
    if all != 0.0 { (now - start) / all } else { 0.0 }
}

impl Gust {
    fn set_times(&mut self, b: &Blast, now: f32, now_ms: u32) {
        let life = b.life_ms as f32 / 1000.0;
        self.stops_at = now_ms.wrapping_add(b.life_ms);
        self.start = now;
        self.in_end = now + b.in_time;
        self.end = now + life;
        self.out_end = now + life + b.out_time;
        self.on = true;
    }

    fn set_wind(&mut self, b: &Blast, wind: Wind) {
        let turn = |v: Vec3| Quat::new(0.0, v.x, v.y, v.z);
        self.from_strength = wind.strength;
        self.to_strength = b.strength;
        // from a calm it comes the right way at once
        self.from = turn(if wind.strength == 0.0 { b.direction } else { wind.direction });
        self.to = turn(b.direction);
    }

    fn strength_at(&self, t: f32) -> f32 {
        self.from_strength + t * (self.to_strength - self.from_strength)
    }

    /// One frame. True if the particles have to stop.
    fn blow(&mut self, wind: &mut Wind, now: f32, now_ms: u32, indoor: bool) -> bool {
        if now >= self.start && now <= self.in_end && self.on {
            let t = part_of(now, self.start, self.in_end);
            let turned = self.from.slerp(self.to, t);
            wind.direction = Vec3::new(turned.x, turned.y, turned.z);
            wind.strength = self.strength_at(t);
        }
        let stops = indoor || now_ms >= self.stops_at;
        if stops {
            wind.factor = 0.0;
        }
        if now >= self.end && self.on {
            self.from_strength = wind.strength;
            self.to_strength = 0.0;
            self.on = false;
        }
        if now >= self.end && now <= self.out_end {
            wind.strength = self.strength_at(part_of(now, self.end, self.out_end));
        }
        if now > self.out_end && self.out_end != 0.0 {
            wind.strength = 0.0;
        }
        stops
    }
}

/// Where a sound is: that far from the camera in some direction, and above it
fn sound_place(angle: f32, distance: f32, camera: Vec3) -> Vec3 {
    let p = Vec3::new(cosf(angle), 0.0, sinf(angle)).normalize().mul(distance).add(camera);
    Vec3::new(p.x, p.y + 10.0, p.z)
}

/// Where an effect is: near the place that it asks for, never right there
fn effect_place(offset: Vec3, camera: Vec3, random: &Shared) -> Vec3 {
    let beside = || {
        let far = random.rand_f_range(0.5, 5.0);
        far * if random.rand_f_range(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 }
    };
    let x = offset.x + beside();
    let z = offset.z + beside();
    camera.add(Vec3::new(x, offset.y, z))
}

// ---- what is out of focus ----

/// Near, middle and far
#[derive(Clone, Copy, Debug, PartialEq)]
struct Focus {
    to: Vec3,
    now: Vec3,
    from: Vec3,
    usual: Vec3,
    /// It is what the player looks at
    follows: bool,
}

impl Focus {
    fn aim(&mut self, to: Vec3) {
        self.to = to;
        self.from = self.now;
    }

    /// `UpdateDof`: there in 0.2 seconds
    fn step(&mut self, dt: f32) {
        if self.now.similar(self.to, EPS_L) {
            return;
        }
        let v = self.now.add(self.to.sub(self.from).mul(dt / 0.2));
        let keep = |v: f32, to: f32, from: f32| if to < from { clamp(v, to, from) } else { clamp(v, from, to) };
        let (to, from) = (self.to, self.from);
        self.now = Vec3::new(keep(v.x, to.x, from.x), keep(v.y, to.y, from.y), keep(v.z, to.z, from.z));
    }
}

// ---- all of it ----

/// There are never more sounds around the player at once.
const CHANNELS: usize = 32;

/// What a frame leaves for the next one
pub struct Around {
    next: Cell<Next>,
    /// When each channel plays again, 0 before its first time
    sounds: [Cell<u32>; CHANNELS],
    next_effect: Cell<u32>,
    gust: Cell<Gust>,
    /// Of the effect that comes with a gust
    particles: RefCell<Option<Particles>>,
    focus: Cell<Focus>,
    /// Its window is not in front, and it was paused when it went to the back the last time.
    is_behind: Cell<bool>,
    was_paused: Cell<bool>,
}

fn change<T: Copy>(cell: &Cell<T>, with: impl FnOnce(&mut T)) {
    let mut value = cell.get();
    with(&mut value);
    cell.set(value);
}

impl Around {
    pub(crate) fn new() -> Around {
        let v = Vec3::ZERO;
        Around {
            next: Cell::new(Next::StartLogo),
            sounds: [const { Cell::new(0) }; CHANNELS],
            next_effect: Cell::new(0),
            gust: Cell::new(Gust::default()),
            particles: RefCell::new(None),
            focus: Cell::new(Focus { to: v, now: v, from: v, usual: v, follows: false }),
            is_behind: Cell::new(false),
            was_paused: Cell::new(false),
        }
    }

    /// The next step on the way into the game
    fn step(&self, game: Game<Ask>) {
        let frames = game.number(Ask::FramesLeft);
        // An intro that is over, or gone
        let watch = |end| {
            if !game.is(Ask::HasIntro) {
                self.next.set(Next::Nothing);
            } else if !game.is(Ask::IsIntroActive) {
                self.next.set(Next::Nothing);
                game.act(end, 0);
            }
        };
        match self.next.get() {
            Next::Nothing => {}
            Next::StartLogo if frames != 0 => {}
            Next::StartLogo => {
                self.next.set(Next::WatchLogo);
                if game.is(Ask::HasStart) || game.is(Ask::HasLevel) {
                    return;
                }
                game.act(Ask::MakeIntro, 0);
                if game.is(Ask::MayShowLogos) {
                    game.act(Ask::PlayLogo, 0);
                }
                game.act(Ask::HideConsole, 0);
            }
            Next::WatchLogo => watch(Ask::EndLogo),
            Next::Loaded if frames > 2 => {}
            Next::Loaded => {
                if game.is(Ask::IsLevelReady) && game.is(Ask::IsSingle) {
                    if game.is(Ask::AsksForKey) {
                        game.act(Ask::MakeIntro, 0);
                        game.act(Ask::PlayLoaded, 0);
                    } else {
                        game.act(Ask::GoOn, 0);
                    }
                }
                self.next.set(Next::Nothing);
            }
            Next::WatchGame => watch(Ask::EndGameIntro),
        }
    }

    /// `start_game_intro`: the player pressed a key after loading
    fn begin(&self, game: Game<Ask>) {
        if game.is(Ask::IsLevelReady) && game.number(Ask::FramesLeft) <= 2 {
            self.next.set(Next::WatchGame);
            if game.is(Ask::IsNewGame) {
                game.act(Ask::MakeIntro, 0);
                game.act(Ask::PlayGameIntro, 0);
            }
        }
    }

    /// `OnFrame`
    fn frame(&self, game: Game<Ask>, air: *mut Air) {
        if game.number(Ask::FramesLeft) == 5 && self.next.get() == Next::Nothing {
            self.next.set(Next::Loaded);
        }
        game.act(Ask::DropTutorials, 0);
        self.step(game);
        if game.number(Ask::FramesLeft) == 0 && !game.is(Ask::HasIntro) && self.next.get() == Next::Nothing {
            game.act(Ask::HideScreen, 0);
        }
        game.act(Ask::CloseMenu, 0);
        if !game.is(Ask::IsLevelReady) {
            return;
        }
        if game.is(Ask::IsPaused) {
            game.act(Ask::MoveCamera, 0);
        }
        game.act(Ask::EngineFrame, 0);
        if !game.is(Ask::IsPaused) {
            match game.number(Ask::Scheduler) {
                0 => game.act(Ask::RunScheduler, 0),
                1 => game.act(Ask::RunEachFrame, 0),
                _ => {}
            }
            if game.is(Ask::HasLevel) {
                self.air(game, air);
            }
        }
        game.act(Ask::PlayDemos, 0);
        game.act(Ask::UpdateFocus, 0);
    }

    /// `WeathersUpdate`. Random numbers are drawn in this order.
    fn air(&self, game: Game<Ask>, air: *mut Air) {
        // SAFETY: the weather stays as long as the game, and this is the main thread. Nothing of it is borrowed while the game is asked.
        let (now, now_ms, camera) = unsafe { ((*device::data()).time.global, (*device::data()).time.global_ms, (*device::data()).numbers.position) };
        let weather = unsafe { (*air).weather };
        let wind = move || unsafe {
            let (strength, factor, direction) = (*weather).blows();
            Wind { strength: *strength, factor: *factor, direction: *direction }
        };
        let indoor = game.is(Ask::IsIndoor);
        let random = crate::graphics::painter::random();
        let drawn = random.rand_f();
        let which = !(drawn < 1.0 - game.float(Ask::WeatherWeight)) as u32;
        if game.of(Ask::HasAmbient, which) {
            let around = unsafe { &*(*air).ambient }.contents(); // stays, whatever a script does to the weather
            for (sounds, next) in around.sounds.iter().zip(&self.sounds) {
                if next.get() == 0 {
                    next.set(now_ms.wrapping_add(sounds.silence(true, random)));
                } else if now_ms > next.get() {
                    let sound = sounds.pick(random);
                    let angle = random.rand_f_max(PI_MUL_2);
                    let distance = sounds.distance(random);
                    unsafe {
                        (*air).place = sound_place(angle, distance, camera);
                        ((*air).sound, (*air).name) = (sound, sounds.name.as_ptr());
                    }
                    game.act(Ask::PlaySound, 0);
                    if game.is(Ask::HasLength) {
                        let length = i_floor(game.float(Ask::SoundLength) * 1000.0) as u32;
                        next.set(now_ms.wrapping_add(length).wrapping_add(sounds.silence(false, random)));
                    }
                }
            }
            let may = !indoor && self.particles.borrow().is_none() && now_ms > self.next_effect.get();
            if let Some(effect) = may.then(|| around.pick_effect(random)).flatten() {
                let n = &effect.numbers;
                let blast = Blast {
                    life_ms: n.life_time, in_time: n.blast_in, out_time: n.blast_out, strength: n.blast, direction: n.blast_direction,
                };
                unsafe { *(*weather).blows().1 = n.gust };
                self.next_effect.set(now_ms.wrapping_add(around.effect_silence(random)));
                change(&self.gust, |g| g.set_times(&blast, now, now_ms));
                let particles = Particles::of_level(&effect.particles);
                let place = effect_place(n.offset, camera, random);
                particles.move_to(&Matrix::translate(place), &Vec3::ZERO);
                particles.play();
                *self.particles.borrow_mut() = Some(particles);
                if let Some(sound) = &effect.sound {
                    unsafe { ((*air).place, (*air).sound) = (place, sound.address) };
                    game.act(Ask::PlayEffectSound, 0);
                }
                change(&self.gust, |g| g.set_wind(&blast, wind())); // a script may have changed the wind
            }
        }
        let mut blows = wind();
        let mut stops = false;
        change(&self.gust, |g| stops = g.blow(&mut blows, now, now_ms, indoor));
        unsafe {
            let (strength, factor, direction) = (*weather).blows();
            (*strength, *factor, *direction) = (blows.strength, blows.factor, blows.direction);
        }
        let mut particles = self.particles.borrow_mut();
        if let (true, Some(p)) = (stops, &*particles) {
            p.fade();
        }
        if particles.as_ref().is_some_and(|p| !p.plays()) {
            *particles = None;
        }
    }
}

// ---- what a step does ----

fn call_script(name: &[u8]) {
    // SAFETY: scripts are open as long as there is a game.
    unsafe {
        if let Some(script) = Function::find(name) {
            script.call(());
        }
    }
}

/// How loud a sound is: `{ volume_mult = number }` of what a script answers, or as loud as ever. Without a script it is as it was.
pub(crate) fn volume_by_script(name: &[u8], given: impl Given) -> f32 {
    // SAFETY: as above
    unsafe {
        let Some(script) = Function::find(name) else { return 1.0 };
        let volume = script.answer(given).field(b"volume_mult").filter(|volume| volume.kind() == NUMBER);
        volume.and_then(|volume| volume.get()).unwrap_or(1.0)
    }
}

/// The name of the file of what sounds next, or null
unsafe fn file_of(air: *const Air) -> Text {
    Text(Sound::of((*air).sound).and_then(|sound| sound.file().map(CStr::as_ptr)).unwrap_or(ptr::null()))
}

fn say(text: &str) {
    engine_cpp::say(text);
}

impl Around {
    /// Lua may veto a sound (0) or make it quieter.
    fn play(&self, air: &Air, volume: f32) {
        let Some(sound) = (unsafe { Sound::of(air.sound) }) else { return };
        const EPS_S: f32 = 0.000_000_1;
        if volume > EPS_S {
            sounds::play(sound, Who::NOBODY, air.place, 0, 0.0);
            if volume < 1.0 {
                sounds::set_volume(sound, volume);
            }
        }
    }

    fn update_focus(&self) {
        /// How much nearer and farther than what the player looks at is still in focus
        static PICK: OnceLock<[f32; 2]> = OnceLock::new();
        let [near, far] = *PICK.get_or_init(|| {
            let about = settings().section(b"zone_pick_dof");
            [b"near" as &[u8], b"far"].map(|line| match about.and_then(|about| about.line(line)) {
                Some(line) => atof(line.second.text()) as f32,
                None => {
                    configs::stop(&[b"Can't find variable ", line, b" in [zone_pick_dof]"].concat());
                    0.0
                }
            })
        });
        let distance = if self.focus.get().follows { overlay::range_ahead() } else { 0.0 };
        self.step_focus(unsafe { (*device::data()).time.delta }, distance, near, far);
    }

    /// `distance` is that of what the player looks at, and counts only if the focus follows that.
    fn step_focus(&self, dt: f32, distance: f32, near: f32, far: f32) {
        change(&self.focus, |f| {
            if f.follows {
                f.aim(Vec3::new(distance + near, distance, distance + far));
            }
            f.step(dt);
        });
    }

    fn save_after_crash(&self) {
        the_level::save_if_it_crashes();
        call_script(b"_G.OnLoadingScreenDismissed");
    }

    fn answer(&self, air: *mut Air, what: Ask, a: u32) -> u32 {
        // SAFETY: all this is of the main thread. Nothing of `air` is borrowed while a script is called that could come back here.
        unsafe {
            match what {
                // ---- a frame ----
                Ask::FramesLeft => return (*device::data()).hidden_left,
                Ask::DropTutorials => tutorial_run::xr_rs_tutorials_clean(),
                Ask::HideScreen => loading_screen::hide(),
                Ask::CloseMenu => {
                    if !main_menu::is_active() {
                        xr_rs_main_menu_delete_start(false);
                    }
                }
                Ask::IsLevelReady => return (device::has_level() && device::is_level_ready()).into(),
                Ask::IsPaused => return device::is_paused().into(),
                Ask::MoveCamera => {
                    if let Some(player) = Player::current() {
                        player.shows_what_they_see();
                    }
                },
                Ask::EngineFrame => {
                    if !device::is_paused() || (*device::data()).hidden_left != 0 {
                        environment::xr_rs_environment_frame((*air).weather, ptr::null_mut());
                    }
                }
                Ask::Scheduler => return if mt_Scheduler.get() == 0 { 0 } else { 1 + (mt_SchedulerRT.get() != 0) as u32 },
                Ask::RunScheduler => scheduler::update(),
                Ask::RunEachFrame => {
                    scheduler::xr_rs_scheduler_begin_update();
                    scheduler::xr_rs_scheduler_update_realtime();
                },
                Ask::PlayDemos => game_orders::play_demos(),
                Ask::UpdateFocus => self.update_focus(),

                // ---- intros ----
                Ask::HasStart => return persistent::has_start().into(),
                Ask::HasLevel => return device::has_level().into(),
                Ask::MayShowLogos => return (!start::is_given("skiplogo")).into(),
                Ask::AsksForKey => return (psDeviceFlags2.get() & rsKeypress != 0 && *engine_cpp::the().needs_key).into(),
                Ask::IsSingle => return (persistent::kind() == persistent::SINGLE).into(),
                Ask::IsNewGame => return persistent::is_new().into(),
                Ask::HasIntro => return tutorial_run::xr_rs_intro_is_there().into(),
                Ask::IsIntroActive => return tutorial_run::xr_rs_intro_is_active().into(),
                Ask::MakeIntro => tutorial_run::xr_rs_intro_make(),
                Ask::PlayLogo => {
                    tutorial_run::xr_rs_intro_start(c"intro_logo".as_ptr(), None);
                    say("intro_start intro_logo");
                }
                Ask::HideConsole => console_window::hide(),
                Ask::EndLogo => {
                    tutorial_run::xr_rs_intro_drop();
                    say("intro_delete ::update_logo_intro");
                    execute("main_menu on");
                }
                Ask::PlayLoaded => {
                    tutorial_run::xr_rs_intro_start(c"game_loaded".as_ptr(), Some(on_loaded));
                    say("intro_start game_loaded");
                    xr_rs_input_forget_buttons();
                    // The prompt to press any key appears.
                    call_script(b"_G.OnLoadingScreenKeyPrompt");
                }
                Ask::GoOn => {
                    say("intro_start game_loaded");
                    xr_rs_input_forget_buttons();
                    call_script(b"_G.OnLoadingScreenKeyPrompt");
                    self.save_after_crash();
                }
                Ask::PlayGameIntro => {
                    tutorial_run::xr_rs_intro_start(c"intro_game".as_ptr(), None);
                    say("intro_start intro_game");
                }
                Ask::EndGameIntro => {
                    tutorial_run::xr_rs_intro_drop();
                    say("intro_delete ::update_game_intro");
                }

                // ---- wind and sounds around the player ----
                Ask::IsIndoor => {
                    // Little light of the sky comes to the one who is looked through.
                    let player = things::viewer().filter(|who| who.is(object::Kind::Actor));
                    return player.is_none_or(|who| sky_on(who) < 0.05).into();
                },
                Ask::WeatherWeight => return (*(*air).weather).weight().to_bits(),
                Ask::HasAmbient => {
                    let ambient = (*(*air).weather).around(a as usize);
                    (*air).ambient = ambient;
                    return (!ambient.is_null()).into();
                }
                Ask::PlaySound => {
                    let file = file_of(air);
                    let file = if file.0.is_null() { Text(c"".as_ptr()) } else { file };
                    let volume = volume_by_script(b"_G.COnAmbientBed", (Text((*air).name), file, New((*air).place)));
                    self.play(&*air, volume);
                }
                Ask::HasLength => return (!file_of(air).0.is_null() && !start::is_given("nosound")).into(),
                Ask::SoundLength => return Sound::of((*air).sound).map_or(0, |sound| sounds::length(sound).to_bits()),
                Ask::PlayEffectSound => {
                    // The particles and the wind come whatever the script says.
                    let file = file_of(air);
                    if !file.0.is_null() {
                        let volume = volume_by_script(b"_G.COnAmbientEffectSound", (file, New((*air).place)));
                        self.play(&*air, volume);
                    }
                }
            }
        }
        0
    }
}

fn now() -> Option<&'static Around> {
    // SAFETY: it stays from the start of the program to its end, and only the main thread asks.
    unsafe { persistent::it().as_ref() }.map(|game: &Persistent| &game.around)
}
/// `SetEffectorDOF`: nearest, sharp and farthest. None is the usual focus, `RestoreEffectorDOF`.
pub(crate) fn focus_at(to: Option<Vec3>) {
    if let Some(around) = now() {
        around.aim_focus(to);
    }
}
/// `SetPickableEffectorDOF`
pub(crate) fn focus_follows(on: bool) {
    if let Some(around) = now() {
        around.follow_focus(on);
    }
}

/// The world of the level begins anew with this saved game.
///
/// # Safety
/// For the main thread. `game` is a C string, and all objects have gone.
pub(crate) unsafe fn restart_world(game: *const c_char) {
    xr_rs_server_restart(game);
}

// ---- C interface, declared for C++ in src/xrGame/xr_rs_game_around.h -----------------------------

impl Around {
    /// The level is left: its particles are gone at once.
    pub(crate) fn leave(&self) {
        self.particles.take();
    }
}

/// One frame
pub(crate) unsafe fn frame() {
    let Some(around) = now() else { return };
    let mut air = Air::of((*persistent::it()).weather);
    let air = &raw mut air;
    around.frame(Game(&|what, a, _| around.answer(air, what, a)), air)
}

/// The player pressed a key after the level was loaded.
unsafe extern "C-unwind" fn on_loaded() {
    tutorial_run::xr_rs_intro_drop();
    loading_screen::hide();
    let Some(around) = now() else { return };
    around.begin(Game(&|what, a, _| around.answer(ptr::null_mut(), what, a)));
    around.save_after_crash();
}

/// The window of the game comes to the front or goes to the back, where the game is paused.
pub(crate) unsafe fn front(is_front: bool) {
    let Some(around) = now() else { return };
    if is_front {
        // Whoever paused it before goes on with that, but for the sounds.
        device::pause(false, !around.was_paused.get(), true);
    } else if !around.is_behind.get() {
        around.was_paused.set(device::is_paused());
        device::set_paused(true);
    }
    around.is_behind.set(!is_front);
}

/// A tip on the loading screen, which a script chooses for this level
///
/// # Safety
/// `level` is a C string.
pub(crate) unsafe fn show_tip(level: *const c_char) {
    let Some(script) = Function::find_for::<f32>(b"loadscreen.get_tip_number") else {
        return configs::stop(b"there is no function loadscreen.get_tip_number");
    };
    let number = script.ask::<f32>((Text(level),)) as u8;
    if number > 0 {
        let title = [translated(c"ls_tip_number").to_bytes(), format!("{number}:").as_bytes()].concat();
        let tip = CString::new(format!("ls_tip_{number}")).unwrap_or_default();
        loading_screen::show_texts([translated(c"ls_header").to_bytes(), &title, translated(&tip).to_bytes()]);
    }
}

/// A part of the engine's editor is drawn, to which scripts may add.
pub(crate) fn editor_drawn(part: &CStr) {
    if device::has_level() && device::is_level_ready() {
        // SAFETY: a level has scripts.
        unsafe {
            if let Some(script) = Function::find(b"callbacks_gameobject.on_imgui_render") {
                script.call((Text(part.as_ptr()),));
            }
        }
    }
}
pub(crate) fn editor_shown(shown: bool) {
    if device::has_level() && device::is_level_ready() {
        // SAFETY: as above
        unsafe {
            if let Some(script) = Function::find(b"callbacks_gameobject.on_imgui_show") {
                script.call((shown,));
            }
        }
    }
}

/// The player has gone into another room of the level.
pub(crate) fn entered(room: u32) {
    if let Some(windows) = game_windows::now() {
        windows.enter(room);
    }
}

/// The usual focus, at once
pub(crate) fn focus_usual(focus: &Vec3) {
    if let Some(around) = now() {
        around.set_usual_focus(*focus);
    }
}
/// `SetEffectorDOF`. Null is the usual one.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn xr_rs_focus_aim(to: Option<&Vec3>) {
    if let Some(around) = now() {
        around.aim_focus(to.copied());
    }
}
pub(crate) fn focus_now(to: &mut Vec3) {
    if let Some(around) = now() {
        *to = around.focus.get().now;
    }
}

impl Around {
    fn set_usual_focus(&self, v: Vec3) {
        change(&self.focus, |f| *f = Focus { to: v, now: v, from: v, usual: v, ..*f });
    }
    /// While it follows what the player looks at, the next frame aims anew.
    fn aim_focus(&self, to: Option<Vec3>) {
        change(&self.focus, |f| f.aim(to.unwrap_or(f.usual)));
    }
    fn follow_focus(&self, follows: bool) {
        change(&self.focus, |f| f.follows = follows);
        if !follows {
            self.aim_focus(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What a step does in a game that answers these questions with yes
    fn play(around: &Around, yes: &[Ask], frames: u32, rule: impl Fn(&Around, Game<Ask>)) -> Vec<Ask> {
        let done = RefCell::new(Vec::new());
        let answer = |what, _, _| {
            done.borrow_mut().push(what);
            if what == Ask::FramesLeft { frames } else { yes.contains(&what) as u32 }
        };
        rule(around, Game(&answer));
        done.into_inner()
    }

    #[test]
    fn logos_play_only_without_a_game() {
        let a = Around::new();
        assert!(!play(&a, &[Ask::MayShowLogos], 1, Around::step).contains(&Ask::MakeIntro));
        let done = play(&a, &[Ask::MayShowLogos], 0, Around::step);
        assert!(done.contains(&Ask::MakeIntro) && done.contains(&Ask::PlayLogo));
        assert!(!play(&a, &[Ask::HasIntro, Ask::IsIntroActive], 0, Around::step).contains(&Ask::EndLogo));
        assert!(play(&a, &[Ask::HasIntro], 0, Around::step).contains(&Ask::EndLogo));
        assert_eq!(a.next.get(), Next::Nothing);
        let a = Around::new();
        assert!(!play(&a, &[Ask::MayShowLogos, Ask::HasStart], 0, Around::step).contains(&Ask::MakeIntro));
        assert_eq!(a.next.get(), Next::WatchLogo);
    }

    #[test]
    fn a_loaded_game_asks_for_a_key_or_goes_on() {
        let ready = [Ask::HasLevel, Ask::IsLevelReady, Ask::IsSingle];
        let last = |yes: &[Ask], frames| {
            let a = Around::new();
            a.next.set(Next::Loaded);
            (*play(&a, yes, frames, Around::step).last().unwrap(), a.next.get())
        };
        assert_eq!(last(&ready, 3), (Ask::FramesLeft, Next::Loaded));
        assert_eq!(last(&ready, 2), (Ask::GoOn, Next::Nothing));
        assert_eq!(last(&[&ready[..], &[Ask::AsksForKey]].concat(), 2), (Ask::PlayLoaded, Next::Nothing));
        assert_eq!(last(&[Ask::HasLevel], 0), (Ask::IsLevelReady, Next::Nothing));
        let a = Around::new();
        assert!(play(&a, &[&ready[..], &[Ask::IsNewGame]].concat(), 0, Around::begin).contains(&Ask::PlayGameIntro));
        assert_eq!(a.next.get(), Next::WatchGame);
    }

    #[test]
    fn a_gust_comes_and_goes() {
        let mut g = Gust::default();
        let mut w = Wind { strength: 0.0, factor: 2.0, direction: Vec3::ZERO };
        let b = Blast { life_ms: 4000, in_time: 2.0, out_time: 2.0, strength: 1.0, direction: Vec3::new(1.0, 0.0, 0.0) };
        g.set_times(&b, 8.0, 8000);
        g.set_wind(&b, w);
        assert!(!g.blow(&mut w, 9.0, 9000, false));
        assert_eq!(w, Wind { strength: 0.5, factor: 2.0, direction: b.direction });
        g.blow(&mut w, 10.0, 10000, false);
        assert!(g.blow(&mut w, 12.0, 12000, false));
        assert_eq!((w.strength, g.on, w.factor), (1.0, false, 0.0));
        g.blow(&mut w, 13.0, 13000, false);
        assert_eq!(w.strength, 0.5);
        g.blow(&mut w, 15.0, 15000, false);
        assert_eq!(w.strength, 0.0);
    }

    #[test]
    fn focus_gets_there_and_stays() {
        let v = |x| Vec3::new(x, x, x);
        let a = Around::new();
        let now = || a.focus.get().now;
        a.set_usual_focus(v(2.0));
        a.aim_focus(Some(v(0.0)));
        a.step_focus(0.1, 0.0, 0.0, 0.0);
        assert_eq!(now(), v(1.0));
        a.step_focus(0.5, 0.0, 0.0, 0.0);
        assert_eq!(now(), v(0.0));
        a.follow_focus(true);
        a.aim_focus(None); // not while it follows
        a.step_focus(1.0, 10.0, -4.0, 4.0);
        assert_eq!(now(), Vec3::new(6.0, 10.0, 14.0));
        a.follow_focus(false);
        assert_eq!(a.focus.get().to, v(2.0));
    }
}
