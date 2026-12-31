//! The six crosshairs, one near and one far for each of the camera, the weapon and the device in the other hand: where they
//! are, how bright they are and what is written under them. `CHUDTarget`, `TargetCrosshair`, `CHUDCrosshair` and `CHUDRecon`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::graphics::fill::Align;
use crate::graphics::painter::ShaderRef;
use crate::graphics::picture_list::kind;
use crate::interface::screen::{self, Point};
use super::{facing, follow, lerp, look, recognize, scale, tilted, tint, with_opacity, Drawn, Size, Slow, Speeds, Who};
use crate::interface::map_marks::word;
use crate::interface::things;
use crate::object::{Kind, Object};
use crate::rules::relations::{self, By};
use crate::scripts::owners::Carrier;
use crate::text_and_console::string_table::translated;
use crate::creatures;
use crate::math::color;
use crate::math::scalar::{clamp, i_floor};
use crate::math::{Matrix, Vec2, Vec3};
use core::cell::Cell;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// `CROSSHAIR_SHOW` and the others
pub const SHOWS: u32 = 1;
pub const PICTURE: u32 = 1 << 1;
pub const FOLLOWS_SLOWLY: u32 = 1 << 2;
pub const NAMES: u32 = 1 << 3;
pub const LINE: u32 = 1 << 4;

/// What nothing special, an enemy, somebody neutral and a friend are shown with
const USUAL: u32 = 0x80ff_ffff;
const ENEMY: u32 = 0x80ff_0000;
const NEUTRAL: u32 = 0x80ff_ff80;
const FRIEND: u32 = 0x8000_ff00;

type Name = [u8; 32];

/// `CrosshairSettings`: the console writes into them
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    pub flags: u32,
    pub shader: Name,
    pub texture: Name,
    pub follow_rate: f32,
    pub size: f32,
    pub depth: f32,
    pub color: u32,
    pub hidden_opacity: f32,
    pub fade_rate: f32,
    pub most_name_opacity: f32,
}

/// As the game starts. The others are the same for all.
pub const fn first(flags: u32, texture: &CStr, size: f32, depth: f32) -> Settings {
    const fn name(text: &CStr) -> Name {
        let text = text.to_bytes();
        let mut name = [0; 32];
        let mut i = 0;
        while i < text.len() {
            name[i] = text[i];
            i += 1;
        }
        name
    }
    Settings {
        flags,
        shader: name(c"hud\\cursor"),
        texture: name(texture),
        follow_rate: 40.0,
        size,
        depth,
        color: 0xffff_ffff,
        hidden_opacity: 0.25,
        fade_rate: 40.0,
        most_name_opacity: 0.5,
    }
}

impl Settings {
    fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    fn size(&self) -> Size {
        Size { size: self.size, depth: self.depth }
    }
}

/// What the barrel or the camera points at, out of `SPickParam`
pub struct Sight {
    pub(crate) start: Vec3,
    pub(crate) dir: Vec3,
    /// How far it was looked, and how far away something was
    pub(crate) range: f32,
    pub(crate) found: f32,
    pub(crate) object: *mut c_void,
    pub(crate) barrel: Matrix,
    /// The barrel where the player sees it, and a point a little behind its end
    pub(crate) barrel_seen: Matrix,
    pub(crate) behind: Vec3,
    pub(crate) is_blocked: bool,
}

/// The frame
pub struct View {
    pub(crate) view: Matrix,
    pub(crate) camera: Matrix,
    pub(crate) whole: Matrix,
    pub(crate) project: Matrix,
    pub(crate) eye: Vec3,
    pub(crate) dt: f32,
    pub(crate) far_plane: f32,
    pub(crate) fov: f32,
    /// Of the target of rendering
    pub(crate) size: Vec2,
    pub(crate) color: u32,
    pub(crate) speeds: Speeds,
    pub(crate) draws: bool,
    pub(crate) names: bool,
    pub(crate) distance: bool,
    /// The crosshair turns with the weapon, and names go where the crosshair is
    pub(crate) tilts: bool,
    pub(crate) names_follow: bool,
    /// Every crosshair is there, whatever is in the hands
    pub(crate) all: bool,
}

/// `XrRsAimSeen`: who or what is there
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Seen {
    is_there: bool,
    is_monster: bool,
    is_person: bool,
    is_item: bool,
    /// There is a player who can have friends
    is_looked_at: bool,
    /// He can be a friend too
    has_relation: bool,
    /// `ALife::ERelationType`
    relation: u32,
}

/// What is written
struct Text {
    at: Vec2,
    names: [*const c_char; 2],
    name_color: u32,
    color: u32,
    dist: f32,
    has_names: bool,
    has_distance: bool,
}

impl Text {
    /// Below that place, in the middle: the distance, and the names below it
    unsafe fn write(&self) {
        let is_active = (*crate::engine_device::data()).is_active != 0;
        let font = screen::letters(screen::font(screen::Which::Graffiti19));
        font.pen.align = Align::Center;
        let at = screen::from_middle(Vec2::new(self.at.x, self.at.y + 0.05));
        font.pen.at = at;
        if self.has_distance {
            font.skip(1.0);
        }
        if self.has_names {
            font.pen.color = self.name_color;
            for line in self.names.into_iter().filter(|line| is_active && !line.is_null()) {
                font.write(CStr::from_ptr(line).to_bytes());
            }
        }
        if self.has_distance {
            font.pen.at = at;
            font.pen.color = self.color;
            if is_active {
                font.write(format!("{:4.1}", self.dist as f64).as_bytes());
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Picture,
    Lines,
    /// One line from point to point
    Strip,
}

/// They go with the crosshair: at the end of the program the renderer is gone already.
#[derive(Default)]
struct Pictures {
    all: [Option<ShaderRef>; 6],
    wire: Option<ShaderRef>,
}
impl Pictures {
    /// Only the thread that draws
    fn draw(&mut self, shape: Shape, which: u32, points: &[Point]) {
        let shader = if shape == Shape::Picture {
            &self.all[which as usize]
        } else {
            if self.wire.is_none() {
                self.wire = ShaderRef::make_with(c"hud\\crosshair", None);
            }
            &self.wire
        };
        let Some(shader) = shader else { return };
        let kind = match shape {
            Shape::Picture => kind::TRIANGLE_STRIP,
            Shape::Lines => kind::LINES,
            Shape::Strip => kind::LINE_STRIP,
        };
        // SAFETY: see above
        unsafe { screen::draw_points(shader.address(), kind, points.iter().copied()) }
    }
}

/// Whether it is a `CPoltergeist`, which is there although nobody sees it
type IsGhost = unsafe extern "C-unwind" fn(Object) -> bool;

unsafe fn see(object: Object, is_ghost: IsGhost) -> Seen {
    let mut seen = Seen { is_there: object.is_visible() || is_ghost(object), ..Seen::default() };
    if !seen.is_there {
        return seen;
    }
    let we = crate::things::owner().filter(|who| who.is(Kind::EntityAlive)).and_then(|who| Carrier::of(who));
    seen.is_looked_at = we.is_some();
    if object.is(Kind::EntityAlive) && creatures::health(object) > 0.0 {
        seen.is_monster = object.is(Kind::BaseMonster);
        seen.is_person = !seen.is_monster;
        if let (true, Some(he), Some(we)) = (seen.is_person, Carrier::of(object), we) {
            seen.has_relation = true;
            seen.relation = he.relation(&we);
        }
    } else {
        seen.is_item = object.is(Kind::InventoryItem);
    }
    seen
}
/// The name and the community of a person
unsafe fn about(object: Object) -> [*const c_char; 2] {
    let Some(who) = Carrier::of(object) else { return [null(); 2] };
    let name = word(translated(&who.name())).as_ptr();
    let community = CStr::from_ptr(relations::xr_rs_people_name(By::Community, who.community()));
    [name, translated(community).as_ptr()]
}

/// What is known of whom the crosshair is on
#[derive(Clone, Copy)]
struct Names {
    /// How far the name has come, from 0 to 1
    known: f32,
    lines: [*const c_char; 2],
    color: u32,
    dist: f32,
    at: Vec3,
}

#[derive(Clone, Copy)]
struct One {
    pos: Vec3,
    opacity: f32,
    at: Matrix,
    scale: f32,
    color: u32,
    names: Names,
    /// Of the picture that was made
    made: Option<(Name, Name)>,
}

impl One {
    const NEW: One = One {
        pos: Vec3::ZERO,
        opacity: 1.0,
        at: Matrix::IDENTITY,
        scale: 0.0,
        color: 0,
        names: Names { known: 0.0, lines: [core::ptr::null(); 2], color: USUAL, dist: 0.0, at: Vec3::ZERO },
        made: None,
    };
}

/// One of the frame: its settings, what it is on and who does the work
#[derive(Clone, Copy)]
struct Frame<'a> {
    view: &'a View,
    sight: &'a Sight,
    is_ghost: IsGhost,
}

impl Names {
    /// `CHUDRecon::Update`
    fn look(&mut self, f: Frame) {
        let (view, object) = (f.view, f.sight.object);
        self.dist = f.sight.found;
        self.lines = [core::ptr::null(); 2];
        self.color = USUAL;
        if !view.names {
            return;
        }
        let object = Object::new(object);
        // SAFETY: the ray has just hit it.
        let seen = object.map_or_else(Seen::default, |it| unsafe { see(it, f.is_ghost) });
        let who = match seen {
            Seen { is_there: false, .. } => Who::Nobody,
            Seen { is_monster: true, .. } => Who::Other,
            Seen { is_person: true, .. } => Who::Person,
            Seen { is_item: true, is_looked_at: true, .. } if self.dist < 4.0 => Who::Item,
            _ => Who::Other,
        };
        let shows = recognize(&mut self.known, who, view.dt, &view.speeds);
        if seen.is_there && seen.is_monster {
            self.color = ENEMY;
        }
        match who {
            Who::Person if seen.has_relation => {
                self.color = match seen.relation {
                    0 => FRIEND,
                    1 => NEUTRAL,
                    2 => ENEMY,
                    _ => USUAL,
                };
                if shows {
                    self.lines = object.map_or([null(); 2], |it| unsafe { about(it) });
                }
            }
            Who::Item if shows => self.lines[0] = object.and_then(|it| it.part(Kind::InventoryItem)).map_or(null(), |it| unsafe { things::it(it.as_ptr()).name.c_text() }),
            _ => {}
        }
    }

    /// `CHUDRecon::Render`
    fn write(&self, f: Frame, follows: bool) {
        let mut at = Vec2::ZERO;
        if follows {
            let v = f.view.whole.transform_w(self.at);
            at = Vec2::new(v.x, -v.y);
        }
        let text = Text {
            at,
            names: self.lines,
            // It is there from the half on
            name_color: color::subst_alpha(self.color, i_floor(255.0 * (self.known - 0.5) * 2.0) as u32),
            color: self.color,
            dist: self.dist,
            has_names: f.view.names,
            has_distance: f.view.distance,
        };
        if text.has_names || text.has_distance {
            // SAFETY: only the thread that draws comes here
            unsafe { text.write() };
        }
    }
}

impl One {
    /// `TargetCrosshair::Update`
    fn update(&mut self, s: &Settings, f: Frame, is_far: bool) {
        let (view, sight) = (f.view, f.sight);
        let dist = if is_far { view.far_plane } else { sight.found };
        let slow = Slow { range: sight.range, rate: s.follow_rate, dt: view.dt };
        self.pos = follow(self.pos, &sight.barrel_seen, &view.view, dist, s.is(FOLLOWS_SLOWLY).then_some(&slow));
        self.at = facing(&view.camera, self.pos);

        self.names.at = self.at.c;
        self.names.look(f);
        self.names.color = with_opacity(self.names.color, clamp(self.opacity, 0.0, s.most_name_opacity));
        self.color = tint(self.names.color, s.color, view.color, self.opacity);
        if view.tilts {
            self.at = tilted(&self.at, &sight.barrel, &view.camera);
        }

        let mut target = 1.0;
        if !is_far && !sight.is_blocked {
            let (dir, range) = look(view.eye, sight.start, sight.dir, dist);
            if unsafe { crate::interface::overlay::is_hidden(&view.eye, &dir, range) } {
                target = s.hidden_opacity;
            }
        }
        self.opacity = lerp(self.opacity, target, view.dt * s.fade_rate);
    }

    /// `TargetCrosshair::Render`. `which` picture is its own.
    fn draw(&mut self, s: &Settings, f: Frame, to: &mut Pictures, radii: [f32; 2], follows: bool, which: u32) {
        if s.is(NAMES) {
            self.names.write(f, follows);
        }
        let drawn = Drawn::new(&f.view.whole, &self.at, f.view.size, self.scale);
        let point = |at, u, v| Point { at, uv: Vec2::new(u, v), color: self.color };
        if s.is(PICTURE) {
            let names = (until_end(&s.shader), until_end(&s.texture));
            if self.made != Some(names) {
                self.made = Some(names);
                let [shader, texture] = [&names.0, &names.1].map(|name| CStr::from_bytes_until_nul(name).unwrap_or_default());
                to.all[which as usize] = ShaderRef::make(shader, texture);
            }
            let [a, b, c, d] = drawn.picture(radii[1]);
            to.draw(Shape::Picture, which, &[point(a, 0.0, 1.0), point(b, 0.0, 0.0), point(c, 1.0, 1.0), point(d, 1.0, 0.0)]);
        } else {
            self.made = None;
            to.draw(Shape::Lines, which, &drawn.lines(radii[0], radii[1]).map(|at| point(at, 0.0, 0.0)));
        }
    }
}

/// The text with nothing but zeros behind it, so that equal ones are equal
fn until_end(name: &Name) -> Name {
    let mut to = [0; 32];
    let len = name.iter().position(|&c| c == 0).unwrap_or(31);
    to[..len].copy_from_slice(&name[..len]);
    to
}

/// `CrosshairPair`: the near one and the far one, whose settings come in the same order
type Pair = [One; 2];
type Both<'a> = &'a [&'a Settings; 2];

/// `CrosshairPair::Update`
fn update(pair: &mut Pair, s: Both, f: Frame) {
    pair[0].update(s[0], f, false);
    pair[1].update(s[1], f, true);
    let view = f.view;
    pair[0].scale = scale(&view.whole, &pair[0].at, s[0].size(), Some((&s[1].size(), view.far_plane)), view.fov);
    pair[1].scale = scale(&view.whole, &pair[1].at, s[1].size(), None, view.fov);
}

/// `CrosshairPair::Render`
fn draw(pair: &mut Pair, s: Both, f: Frame, to: &mut Pictures, radii: [f32; 2], follows: bool, first: u32) {
    if !f.view.draws {
        return;
    }
    for (i, one) in pair.iter_mut().enumerate() {
        if s[i].is(SHOWS) {
            one.draw(s[i], f, to, radii, follows, first + i as u32);
        }
    }
    let lines = [s[0].is(LINE), s[1].is(LINE)];
    if lines == [false; 2] {
        return;
    }
    // From the barrel to where it points
    let on_screen = |view: &Matrix, v: Vec3| {
        let v = view.transform(v);
        super::on_screen(v.x, v.y, f.view.size)
    };
    let point = |at, color| Point { at, uv: Vec2::ZERO, color };
    let near = pair[0].color;
    let mut points = [point(Vec2::ZERO, 0); 4];
    points[0] = point(on_screen(&f.view.whole, f.sight.behind), color::subst_alpha(near, 0));
    points[1] = point(on_screen(&f.view.whole, f.sight.barrel_seen.c), near);
    let mut count = 2;
    for (one, _) in pair.iter().zip(lines).filter(|(_, line)| *line) {
        points[count] = point(on_screen(&f.view.project, one.pos), one.color);
        count += 1;
    }
    to.draw(Shape::Strip, first, &points[..count]);
}

/// `CHUDTarget`
pub struct Crosshairs {
    is_shown: AtomicBool,
    /// Of the camera, the weapon and the device
    pairs: [Cell<Pair>; 3],
    /// Where the lines begin and end
    radii: [f32; 2],
    /// Only the thread that draws has them.
    pictures: Cell<Pictures>,
}

#[derive(Clone, Copy)]
pub struct Hand<'a> {
    /// Null if there is nothing in it
    pub(crate) sight: Option<&'a Sight>,
    pub(crate) is_weapon: bool,
}

const CAMERA: usize = 0;
const WEAPON: usize = 1;
const DEVICE: usize = 2;

impl Crosshairs {
    pub fn show(&self, shows: bool) {
        self.is_shown.store(shows, Relaxed);
    }
    pub fn is_shown(&self) -> bool {
        self.is_shown.load(Relaxed)
    }
    pub fn new(radii: [f32; 2]) -> Crosshairs {
        Crosshairs { is_shown: AtomicBool::new(false), pairs: [const { Cell::new([One::NEW; 2]) }; 3], radii, pictures: Cell::default() }
    }

    /// `CHUDTarget::Render`: the crosshair of the right hand, or of the left one, or of the camera if both are empty
    pub fn render(&self, settings: &[[&Settings; 2]; 3], view: &View, hands: [Hand; 2], camera: &Sight, is_ghost: IsGhost) {
        let one = |which: usize, sight| {
            let f = Frame { view, sight, is_ghost };
            let (cell, s) = (&self.pairs[which], &settings[which]);
            let mut pair = cell.get();
            update(&mut pair, s, f);
            cell.set(pair);
            let mut pictures = self.pictures.take();
            draw(&mut pair, s, f, &mut pictures, self.radii, view.names_follow && which != CAMERA, which as u32 * 2);
            self.pictures.set(pictures);
            cell.set(pair);
        };
        for hand in hands {
            if let Some(sight) = hand.sight {
                one(if hand.is_weapon { WEAPON } else { DEVICE }, sight);
                if !view.all {
                    return;
                }
            }
        }
        one(CAMERA, camera);
    }
}

const _: () = assert!(size_of::<Settings>() == 96 && size_of::<Seen>() == 12);
