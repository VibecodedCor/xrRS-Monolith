//! `CCustomMonster`: what people, mutants and rats have in common, as one: how they come into the world, where their eyes are and
//! what is in view, what an animation that moves them leaves behind, and the steps of [`crate::npc_order`] that are the same for
//! all of them. What a kind does otherwise is its [`Nature`]. Declared for C++ in `src/xrGame/xr_rs_common_npc.h`.
//!
//! Scripts run in some of this, so nothing is borrowed meanwhile.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::alife::game::life;
use crate::alive::Being;
use crate::condition::Condition;
use crate::configs::stop;
use crate::crews;
use crate::engine_device;
use crate::entities::fields::Entity;
use crate::frame_calls;
use crate::hit::Blow;
use crate::navigation::here;
use crate::game_object::{body as object_body, life as object_life};
use crate::graphics::hands as models;
use crate::math::{Matrix, Sphere, Vec3, EPS_L};
use crate::environment;
use crate::game_settings::{flags::mtSoundPlayer, g_mt_config};
use crate::game_sound::voices::Player as Talker;
use crate::navigation::movement::{self, Movement};
use crate::npc_memory::ears::Sound;
use crate::npc_memory::ffi as minds;
use crate::npc_memory::game::warn_player;
use crate::npc_memory::mind::Mind;
use crate::npc_order::{self, Ask, Body, Occasion};
use crate::object::{Kind, Object};
use crate::physics::walker::xr_rs_mover_load;
use crate::ragdoll::{body, support::{self, Support}};
use crate::rules::sight::Turn;
use crate::rules::arrival::comes;
use crate::rules::ffi::exports;
use crate::stop::until_thrown;
use crate::weather_config::Section;
use crate::scripts::ordered::{self, Ordered, Part};
use crate::scripts::orders::Order;
use crate::stats::counted;
use crate::work_lists::{xr_rs_later, xr_rs_not_later};
use crate::rules::living::{Living, Moments, Present, Sort};
use crate::senses::{self, Seeing};
use crate::engine_core::streams;
use crate::net_packet::NetPacket;
use crate::scheduler::Planned;
use crate::leftovers::spawn_waits;
use crate::level_heard;
use crate::mutants::{beast::Beast, rats::Rat};
use crate::stalkers::face::Stalker;
use crate::solids;
use crate::alive::ffi as mortal;
use crate::levels;
use crate::whole::{config, everybody, find, lines_of_config, Deed, What};
use crate::zones::restrictor::{xr_rs_restrictor_holds, Restrictor};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::mem::zeroed;

/// `STYPE_REACTTOSOUND` and `STYPE_VISIBLEFORAI`
const HEARS: u32 = 1 << 4;
const SEEN_BY_OTHERS: u32 = 1 << 3;
/// `ENEMY_...` and the others: all that `CMemoryManager::reload` reads apart from what everybody sees
const ALL_BUT_SIGHT: u32 = 2 | 4 | 8 | 16 | 32;

/// What one kind of them does otherwise than the others: `CCustomMonster` had a virtual function for each. All of it on the game's own
/// thread, and he is there meanwhile.
pub(crate) trait Nature {
    fn sort(&self) -> Sort;

    /// `feel_vision_isRelevant`: is that worth a look?
    unsafe fn watches(&self, other: Object) -> bool;

    /// `take_step`. None: he does it as everybody does.
    unsafe fn takes(&self, npc: &Npc, step: Ask, a: u32, killer: Option<Object>) -> Option<u32>;
    /// `Think`. Only for those who do not think step by step
    unsafe fn thinks(&self) {}
    /// `SelectAnimation`
    unsafe fn poses(&self);

    /// `head_orientation`: how his head is turned, if not as his body
    unsafe fn head(&self) -> Option<*const Turn> {
        None
    }
    /// `get_custom_pitch_speed`: how fast he leans
    unsafe fn leaning(&self, usual: f32) -> f32 {
        usual
    }
    /// `ProcessScripts`: he does what scripts order.
    unsafe fn obeys_scripts(&self, npc: &Npc) {
        (*npc.orders).obey();
    }
    /// `bfAssign...`: he follows a part of an order.
    unsafe fn follows(&self, npc: &Npc, part: Part, order: *mut Order) {
        (*npc.orders).follow(part, order);
    }
    /// `SetScriptControl`: a script is about to take him or to let him go.
    unsafe fn is_taken(&self, _by_script: bool) {}
    /// `get_enemy_strength`
    unsafe fn strength_of_enemy(&self) -> i32 {
        0
    }
    /// No animation moves him any more.
    unsafe fn is_let_go(&self) {}
    /// `Exec_Look`: he turns for so many seconds.
    unsafe fn turns(&self, npc: &Npc, time: f32) {
        if !npc.it.is_led() {
            npc.turns(self.leaning((*npc.movement().body()).speed), time);
        }
    }
    /// What he looks through changes how far and how wide he sees.
    unsafe fn looks_through(&self, _range: &mut f32, _angle: &mut f32) {}
    /// Does he look where his vehicle goes?
    unsafe fn rides(&self) -> bool {
        false
    }

    /// `is_base_monster_with_enemy`
    unsafe fn is_fighting(&self) -> bool {
        false
    }
    /// `GetCurrentEnemy`, `GetCurrentCorpse`: for scripts
    unsafe fn whom(&self, _corpse: bool) -> Option<Object> {
        None
    }
    /// `useful` of an enemy that is one for everybody
    unsafe fn minds_enemy(&self, _who: Object) -> bool {
        true
    }
    unsafe fn enemy_changes(&self) {}
    /// `useful` and `evaluate` of a thing
    unsafe fn wants(&self, _thing: Object) -> bool {
        false
    }
    unsafe fn rates(&self, _thing: Object) -> f32 {
        0.0
    }

    /// `critical_wound_external_conditions_suitable`, `critical_wounded_state_start`
    unsafe fn may_show_wound(&self) -> bool {
        true
    }
    unsafe fn shows_wound(&self, _npc: &Npc) {}
}

/// `XrRsCommonNpc`: who it is, with all of his that is owned here. It stays as long as he does.
#[repr(C)]
pub struct Npc {
    pub(crate) it: Object,
    pub(crate) being: *mut Being,
    pub(crate) condition: *mut Condition,
    pub(crate) present: *const Present,
    pub(crate) moments: *mut Moments,
    pub(crate) living: *mut Living,
    pub(crate) mind: *const Mind,
    pub(crate) movement: *const Movement,
    pub(crate) seeing: *const Seeing,
    pub(crate) orders: *const Ordered,
    pub(crate) talker: *const Talker,
    /// Nobody's at first
    nature: Cell<Option<&'static dyn Nature>>,
}

impl Npc {
    // SAFETY of all here: everything is as old as he is, and only the game's own thread asks.

    fn present(&self) -> &Present {
        unsafe { &*self.present }
    }

    fn movement(&self) -> &Movement {
        unsafe { &*self.movement }
    }

    fn is_alive(&self) -> bool {
        crews::is_alive(self.it)
    }

    /// He is of this kind from now on. It stays as long as he does.
    pub(crate) fn is_a(&self, nature: &'static dyn Nature) {
        self.nature.set(Some(nature));
    }

    pub(crate) fn nature(&self) -> &'static dyn Nature {
        self.nature.get().expect("he is of some kind")
    }

    /// An NPC by its object. None for the player, cars and all that is no NPC
    pub(crate) fn of(it: Object) -> Option<&'static Npc> {
        // SAFETY: C++ gives this for the kind.
        it.part(Kind::CustomMonster).map(|npc| unsafe { npc.cast().as_ref() })
    }

    /// Null if he has none
    pub(crate) unsafe fn support(&self) -> *mut Support {
        support::of(self.it)
    }

    /// `head_orientation`
    pub(crate) unsafe fn head(&self) -> *const Turn {
        self.nature().head().unwrap_or(self.movement().body())
    }

    /// `update_range_fov`: how far and how wide he sees in this weather, if it would be that much with bare eyes
    pub(crate) unsafe fn sights(&self, mut range: f32, mut angle: f32) -> (f32, f32) {
        self.nature().looks_through(&mut range, &mut angle);
        let weather = environment::Environment::look_now();
        // What is farther away is offline.
        let far = life().as_ref().map_or(weather.far_plane, |life| life.settings.online_distance);
        ((*self.living).sight_range(range, self.present().eye_range.get(), far, weather.fog_density), angle)
    }

    /// `sees_so_far`: the same now, in degrees
    unsafe fn sees_so_far(&self) -> (f32, f32) {
        let (range, angle) = (self.present().eye_range.get(), self.present().eye_fov.get());
        if !self.is_alive() {
            return (range, angle);
        }
        self.sights((*minds::xr_rs_npc_vision(self.mind)).max_view_distance * range, angle)
    }

    /// `Exec_Look`: he turns to where he wants to look, at the speeds of his body and of his head.
    unsafe fn turns(&self, pitch_speed: f32, time: f32) {
        self.movement().turns(time, pitch_speed);
        let stands = self.present().stands.get();
        self.it.set_place(Matrix { c: self.it.position(), ..Matrix::from_hpb(-stands.model_yaw, -stands.pitch, 0.0) });
    }

    /// `eye_pp_s0`: where his eyes are, by how his head is turned
    unsafe fn turns_eyes(&self) {
        let head = (*self.head()).current;
        let form = self.it.place();
        let bone = models::bone(self.bones(), self.present().eye_bone.get() as u16);
        self.present().moves_eyes(&form, &*bone, head.yaw, head.pitch, self.nature().rides().then_some(form.k));
    }

    /// `eye_pp_s1`: what may be there to be seen
    unsafe fn looks_around(&self) {
        let (range, angle) = self.sees_so_far();
        (*self.seeing).query(&self.present().view(angle, range));
    }

    /// `update_sound_player`, now or beside the next picture
    unsafe fn plays_sounds(&self) {
        let talker = self.talker.cast_mut().cast();
        if g_mt_config.get() & mtSoundPlayer != 0 { xr_rs_later(talker, update_talker) } else { update_talker(talker) }
    }

    /// `update_critical_wounded`: is this hit one too many for this bone? Then he shows it.
    pub(crate) unsafe fn takes_wound(&self, bone: u16, power: f32) -> bool {
        let living = &*self.living;
        let is_wounded = living.is_too_much(power, now()) && self.nature().may_show_wound() && living.is_wounded(bone);
        if is_wounded {
            self.nature().shows_wound(self);
        }
        is_wounded
    }

    /// The steps of a frame, of an update that is planned or of his death. `ms`: since the last update
    unsafe fn goes_through(&self, occasion: Occasion, ms: u32, killer: Option<Object>) {
        let order = Steps { npc: self, killer };
        let body: *const Turn = self.movement().body();
        let seen = if self.nature().sort() == Sort::Person { self.head() } else { body };
        let body = Body {
            present: self.present,
            moments: self.moments,
            form: self.it.place_at(),
            body,
            seen,
            sort: self.nature().sort(),
            now: now(),
        };
        npc_order::order((&raw const order).cast_mut().cast(), step_of, &body, occasion, ms);
    }

    /// `ms`: since the last one
    pub(crate) unsafe fn updates(&self, ms: u32) {
        self.goes_through(Occasion::Update, ms, None);
    }

    pub(crate) unsafe fn frame(&self) {
        self.goes_through(Occasion::Frame, 0, None);
    }

    pub(crate) unsafe fn dies(&self, killer: Option<Object>) {
        self.goes_through(Occasion::Death, 0, killer);
    }

    fn bones(&self) -> models::Bones {
        unsafe { models::bones(self.it.visual().cast()) }
    }

    /// `eye_pp_s2`: what of that nothing hides. Another thread looks.
    fn sees(&self) {
        let present = self.present();
        let now = unsafe { everybody().server_time() };
        let since = now.wrapping_sub(present.looked_at.replace(now));
        let look = Look {
            by: self.seeing as usize,
            eye: present.eyes.get().c,
            time: since as f32 / 1000.0,
            threshold: unsafe { (*minds::xr_rs_npc_vision(self.mind)).transparency_threshold },
        };
        // SAFETY: the engine waits for this before anybody goes.
        frame_calls::start(move || unsafe { (*(look.by as *const Seeing)).update(look.eye, look.time, look.threshold) });
    }

    /// What everybody does in this step
    unsafe fn takes(&self, step: Ask, a: u32, killer: Option<Object>) -> u32 {
        match step {
            Ask::IsAlive => return self.is_alive().into(),
            Ask::Health => return (*self.condition).health.to_bits(),
            Ask::ServerTime => return everybody().server_time(),
            Ask::Animate => self.nature().poses(),
            Ask::UpdateBody => body::xr_rs_body_update(self.support().cast()),
            Ask::Look => self.nature().turns(self, f32::from_bits(a)),

            // ---- a frame ----
            Ask::UpdateObject => object_body::has_frame(self.it),
            Ask::PlaySounds => self.plays_sounds(),
            Ask::MoveByAnimation => self.it.follow_leader(),
            Ask::IsMovedByAnimation => return self.it.is_led().into(),
            Ask::Go => {
                let present = self.present();
                let time = present.since_drawn.get() as f32 / 1000.0;
                movement::xr_rs_movement_frame(self.movement(), (*self.support()).mover, &mut (*present.stands.as_ptr()).place, time);
            }
            Ask::IsAnimatedByScript => {
                if ordered::xr_rs_ordered_motion_ended(&*self.orders) {
                    levels::obeys(self.it);
                }
                return ordered::xr_rs_ordered_play_motion(&*self.orders).into();
            }
            Ask::TurnEyes => self.turns_eyes(),

            // ---- an update that is planned ----
            Ask::TellSoundsEnd => ordered::xr_rs_ordered_tell_sounds(&*self.orders),
            Ask::LookAround => self.looks_around(),
            Ask::SeeThings => self.sees(),
            Ask::Remember => minds::xr_rs_npc_update(self.mind, f32::from_bits(a), core::ptr::null()),
            Ask::UpdateEntity => {
                object_life::thinks(self.it, a);
                self.it.as_living().ages();
            }
            Ask::MeasureThinking => {
                let timer = &mut (*counted()).think;
                if a != 0 { timer.start() } else { timer.stop() }
            }
            Ask::IsLedByScript => return (*self.orders).has_control().into(),
            Ask::ObeyScript => levels::obeys(self.it),
            Ask::HasSpawned => return ((*engine_device::data()).frame > (*self.it.life()).spawned_at).into(),
            Ask::Think => self.nature().thinks(),
            Ask::MoveBody => body::xr_rs_body_think(self.support().cast(), a),

            // ---- death ----
            Ask::Die => self.it.as_living().dies(killer),
            Ask::SeeNobody => warn_player(self.it, 0.0),
            _ => panic!("nobody has told how {step:?} is done"),
        }
        0
    }
}

/// What happens to him, for his whole life
impl Npc {
    /// What everybody of them does with a deed, before or after what his kind does with it. None: that is no matter of an NPC.
    pub(crate) unsafe fn does(&self, deed: Deed) -> Option<bool> {
        let it = self.it;
        match deed.what {
            What::Reads => self.reads(deed.with().cast()),
            What::ReadsAgain => self.reads_again(deed.with().cast()),
            What::BeginsAgain => self.begins_again(),
            What::Comes => return Some(self.comes(deed.with())),
            What::Goes => self.goes(),
            What::Frame => self.frame(),
            What::Think => self.updates(deed.which),
            What::Dies => self.dies(Object::new(deed.with())),
            What::Hit => self.is_hit(deed.with().cast()),
            What::Forgets => self.forgets(Object::new(deed.with())),
            What::Save => self.saves(deed.packet()),
            What::Load => self.loads(deed.with()),
            What::SaveState => object_life::saves(it, deed.packet()),
            What::Event => self.happens(deed.packet(), deed.which as u16),
            What::LookChanged => {
                object_body::looks_else(it);
                mortal::xr_rs_mortal_looks_else(it);
            }
            What::Moves => {
                object_life::xr_rs_object_moves(it);
                self.present().noted_place.set(it.position());
            }
            What::Drawn => object_life::is_drawn(it, deed.with().cast()),
            _ => return None,
        }
        Some(true)
    }

    /// An animation moves him from now on.
    pub(crate) unsafe fn is_led(&self) {
        let (present, movement) = (self.present(), self.movement());
        present.could_move.set(movement.is_enabled());
        movement.enable(false);
    }

    /// An animation does not move him any more, and he looks where it has left him.
    pub(crate) unsafe fn is_let_go(&self) {
        let (present, movement) = (self.present(), self.movement());
        movement.enable(present.could_move.get());
        let (yaw, pitch) = present.faces(&self.it.place());
        movement.faces(yaw, pitch);
        self.nature().is_let_go();
    }

    /// `Load`
    pub(crate) unsafe fn reads(&self, section: *const c_char) {
        let name = CStr::from_ptr(section);
        object_life::reads(self.it, name);
        self.it.as_living().reads(name);
        if let Some(support) = self.support().as_ref() {
            self.it.as_living().reads_material(name);
            until_thrown(|| xr_rs_mover_load(&mut *support.mover, &config(), section));
        }
        movement::xr_rs_movement_learn_places(self.movement(), section);
        let config = config();
        let section = Section::new(&config, name);
        let at = self.it.position();
        self.it.set_position(Vec3::new(at.x, at.y + EPS_L, at.z));
        until_thrown(|| {
            self.present().eye_fov.set(section.float(c"eye_fov"));
            self.present().eye_range.set(section.float(c"eye_range"));
        });
    }

    /// `reinit`: how he is before anything happened to him
    pub(crate) unsafe fn begins_again(&self) {
        ordered::xr_rs_ordered_begin_again(&*self.orders);
        object_life::begins_again(self.it);
        if !self.support().is_null() {
            self.it.as_living().begins_on_ground();
        }
        movement::xr_rs_movement_begin_again(self.movement());
        self.present().begins_again(now());
        let config = config();
        until_thrown(|| {
            let section = self.it.section();
            let own = Section::new(&config, section.c_str().expect("he has a section"));
            (*self.living).begin(&own, self.nature().sort(), |of_bones, add| {
                let bones = self.bones();
                let Some(lines) = lines_of_config().section_any_case(of_bones.to_bytes()) else {
                    return stop(format!("Can't open section '{}'", of_bones.to_string_lossy()).as_bytes());
                };
                lines.lines().iter().for_each(|line| add(models::find(bones, line.first.c_text())));
            });
        });
    }

    /// `reload`
    pub(crate) unsafe fn reads_again(&self, section: *const c_char) {
        crate::game_sound::voices::xr_rs_talker_begin_again(&*self.talker);
        object_life::xr_rs_object_reads_again(self.it);
        self.it.as_living().reads_again(CStr::from_ptr(section));
        movement::xr_rs_movement_read(self.movement(), section);
        let config = config();
        until_thrown(|| (*self.living).read(&Section::new(&config, CStr::from_ptr(section))));
    }

    /// `net_Spawn`: false if he does not come
    pub(crate) unsafe fn comes(&self, record: *mut c_void) -> bool {
        self.movement().comes(Entity::new(record.cast()));
        let section = self.it.section();
        minds::xr_rs_npc_reload(self.mind, section.c_str().map_or(core::ptr::null(), CStr::as_ptr), ALL_BUT_SIGHT);
        minds::xr_rs_npc_reinit(self.mind);
        if !self.it.as_living().comes(record) {
            return false;
        }
        levels::is_here(self.it);
        Planned::set_pace(self.it.planned(), 100, 250);
        let goal = comes(self, record, !here::played().is_null());
        self.it.set_in_tree(SEEN_BY_OTHERS, true);
        if self.is_alive() {
            self.it.set_in_tree(HEARS, true);
        }
        let config = config();
        let section = self.it.section();
        until_thrown(|| {
            let own = Section::new(&config, section.c_str().expect("he has a section"));
            let head = own.ask_text(c"bone_head", true).unwrap_or_default();
            self.present().eye_bone.set(models::find(self.bones(), head.as_ptr()).into());
        });
        if goal != u32::MAX {
            movement::xr_rs_movement_go_to_cell(self.movement(), goal);
        }
        true
    }

    /// `net_Destroy`
    pub(crate) unsafe fn goes(&self) {
        self.it.as_living().goes();
        ordered::xr_rs_ordered_come(&*self.orders, false);
        (*self.talker).fall_silent(u32::MAX);
        movement::xr_rs_movement_go_away(self.movement());
        xr_rs_not_later(self.talker.cast_mut().cast(), update_talker);
        warn_player(self.it, 0.0);
    }

    /// `Hit`
    pub(crate) unsafe fn is_hit(&self, blow: *mut Blow) {
        if !self.present().is_invulnerable.get() {
            self.it.as_living().is_hit(blow);
        }
    }

    /// `net_Relcase`
    pub(crate) unsafe fn forgets(&self, other: Option<Object>) {
        self.it.as_living().forgets(other);
        (*self.mind).remove_object(other.map_or(0, |other| other.address() as usize), self.is_alive());
    }

    /// `save`
    unsafe fn saves(&self, packet: &mut NetPacket) {
        const FITS: &str = "NET_Packet overflow: an NPC exceeds the 16 KB of a packet";
        packet.w_u8(solids::xr_rs_solid_state(self.it.solid())).expect(FITS);
        mortal::xr_rs_mortal_saves(self.it, packet);
        if self.is_alive() {
            packet.w(&minds::saved(self.mind)).expect(FITS);
        }
    }

    /// `load`, from an `IReader`
    unsafe fn loads(&self, from: *mut c_void) {
        solids::xr_rs_solid_loaded(streams::read(from, |saved| saved.r_u8()).unwrap_or(0));
        streams::read_rest(from, |saved| mortal::xr_rs_mortal_loads(self.it, saved.as_ptr().cast(), saved.len() as i32));
        if self.is_alive() {
            streams::read_rest(from, |saved| minds::load(self.mind, saved));
        }
    }

    /// `OnEvent`
    unsafe fn happens(&self, packet: &mut NetPacket, event: u16) {
        const DIES: u16 = 6;
        object_life::happens(self.it, packet, event);
        if event == DIES {
            let killer = packet.r_u16().ok().and_then(find);
            self.it.deed(Deed::of(What::Dies, 0, killer.map_or(core::ptr::null_mut(), |killer| killer.address())));
        }
    }
}

struct Steps<'a> {
    npc: &'a Npc,
    killer: Option<Object>,
}

unsafe extern "C-unwind" fn step_of(order: *mut c_void, what: u32, a: u32, _: u32) -> u32 {
    let order = &*order.cast::<Steps>();
    // SAFETY: only steps are asked for.
    let step = core::mem::transmute::<u32, Ask>(what);
    let own = order.npc.nature().takes(order.npc, step, a, order.killer);
    own.unwrap_or_else(|| order.npc.takes(step, a, order.killer))
}

unsafe extern "C-unwind" fn update_talker(talker: *mut c_void) {
    (*talker.cast::<Talker>()).update();
}

fn now() -> u32 {
    // SAFETY: the engine has it from the start.
    unsafe { (*engine_device::data()).time.global_ms }
}

struct Look {
    by: usize,
    eye: Vec3,
    time: f32,
    threshold: f32,
}

/// `feel_touch_on_contact`: does `thing` let itself be touched by `who`, a zone or a stalker?
pub(crate) unsafe fn lets_touch(thing: Object, who: Object) -> bool {
    /// `STYPE_VISIBLEFORAI`
    const FOR_AI: u32 = 1 << 3;
    if let Some(player) = crate::player::Player::of(thing) {
        return player.lets_touch(who);
    }
    if let Some(npc) = Npc::of(thing) {
        let him = crate::stalkers::parts::Parts::of(thing);
        return him.is_none_or(|him| him.is_touched(who)) && feels(npc, who.address(), EPS_L);
    }
    if thing.is(Kind::CustomZone) {
        return thing.sorts() & FOR_AI != 0;
    }
    thing.whole::<crate::zones::restrictor::SmartCover>().is_none()
}
/// What somebody touches: the player, a stalker or a mutant
pub(crate) unsafe fn touched_by(who: Object) -> Vec<Object> {
    use crate::senses::Feels;
    let all = if let Some(player) = crate::player::Player::of(who) {
        player.touching().all()
    } else if let Some(stalker) = who.whole::<crate::stalkers::face::Stalker>() {
        (*stalker).touching().all()
    } else if let Some(beast) = who.whole::<crate::mutants::beast::Beast>() {
        (*beast).touching().all()
    } else {
        Vec::new()
    };
    all.into_iter().filter_map(Object::new).collect()
}
/// `feel_sound_new`: somebody hears a sound of this kind from there, which `whose` makes.
pub(crate) unsafe fn hears(who: Object, whose: *mut c_void, kind: u32, is_speech: bool, place: Vec3, mut power: f32) {
    if let Some(player) = crate::player::Player::of(who) {
        // The display shows only how loud they are themselves.
        if whose == who.address() {
            player.makes_noise(power);
        }
        return;
    }
    if let Some(beast) = who.whole::<crate::mutants::beast::Beast>() {
        (*beast).hears(whose, kind, place, power);
        return;
    }
    let Some(npc) = Npc::of(who) else { return };
    if let Some(rat) = who.whole::<crate::mutants::rats::Rat>() {
        if !npc.is_alive() {
            return;
        }
        (*rat).hears(whose, kind, &mut power);
    }
    if npc.is_alive() && !npc.it.goes() {
        minds::xr_rs_npc_hears(npc.mind, &Sound { object: whose as _, position: place, kind, power }, if is_speech { whose as usize } else { 0 });
    }
}

/// An anomaly is felt within its shape only. Null and everything else is
pub(crate) unsafe fn feels(npc: &Npc, other: *mut c_void, radius: f32) -> bool {
    let Some(zone) = Object::new(other).filter(|other| other.is(Kind::CustomZone)).and_then(|zone| zone.part(Kind::Restrictor)) else { return true };
    let zone: *mut Restrictor = *zone.as_ptr().cast();
    xr_rs_restrictor_holds(&*zone, &Sphere { p: npc.it.position(), r: radius })
}

/// `feel_vision_isRelevant`: is it worth a look? The eyes ask.
unsafe extern "C-unwind" fn is_worth_a_look(who: *mut c_void, other: *mut c_void) -> bool {
    Object::new(other).is_some_and(|other| (*who.cast::<Npc>()).nature().watches(other))
}

impl Npc {
    /// Makes all that he has, and says where C++ finds it, before those who look for it there.
    unsafe fn begins(it: Object, being: *mut Being, condition: *mut Condition, place: *mut *const Npc) -> &'static Npc {
        let npc = Box::into_raw(Box::<Npc>::new_uninit()).cast::<Npc>();
        let seeing = senses::xr_rs_eyes_new(npc.cast(), is_worth_a_look, it.address());
        npc.write(Npc {
            it,
            being,
            condition,
            present: Box::into_raw(Box::new(zeroed())),
            moments: Box::into_raw(Box::default()),
            living: Box::into_raw(Box::default()),
            mind: minds::xr_rs_npc_new(it, seeing),
            movement: movement::xr_rs_movement_new(it),
            seeing,
            orders: Ordered::of(it).expect("scripts can give him orders"),
            talker: Box::into_raw(Box::new(Talker::new(it))),
            nature: Cell::new(None),
        });
        *place = npc;
        &*npc
    }

    /// He is being destroyed, and has left everybody else before.
    unsafe fn ends(npc: *mut Npc, who: Object, id: u16) {
        if npc.is_null() {
            return spawn_waits::xr_rs_spawn_waits_end(id);
        }
        minds::xr_rs_npc_end((*npc).mind.cast_mut());
        movement::xr_rs_movement_free((*npc).movement.cast_mut());
        drop(Box::from_raw((*npc).talker.cast_mut()));
        drop(Box::from_raw((*npc).living));
        level_heard::forget(who);
        spawn_waits::xr_rs_spawn_waits_end(id);
        senses::xr_rs_eyes_free((*npc).seeing.cast_mut());
        drop(Box::from_raw((*npc).moments));
        drop(Box::from_raw((*npc).present.cast_mut()));
        drop(Box::from_raw(npc));
    }

    /// `net_Export` of everybody of them
    pub(crate) unsafe fn tells(&self, packet: &mut NetPacket) {
        let last = (*self.moments).0.back().expect("he has been somewhere");
        crate::mutants::tells(self.it, &*self.being, &*self.condition, last, packet);
    }
}

exports! {
    /// `_construct`: his class has its base. `place`: where C++ has what this makes
    fn xr_rs_common_npc_is_made(it: Object, being: *mut Being, condition: *mut Condition, place: *mut *const Npc) {
        let npc = Npc::begins(it, being, condition, place);
        if let Some(him) = it.whole::<Stalker>() {
            support::xr_rs_support_new(it, body::Kind::Person);
            (*him).is_made(npc);
        } else if let Some(beast) = it.whole::<Beast>() {
            support::xr_rs_support_new(it, body::Kind::Mutant);
            (*beast).is_linked(npc);
        } else {
            (*it.whole::<Rat>().expect("there are no others")).is_linked(npc);
        }
    }

    /// Null for one that was never made
    fn xr_rs_common_npc_ends(npc: *mut Npc, who: Object, id: u16) {
        Npc::ends(npc, who, id);
    }

}
