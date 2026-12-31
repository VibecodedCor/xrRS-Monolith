//! What happens to a mutant as a whole, from its birth to its end: `CBaseMonster`, `CMutant` and the classes of its kinds, as the game
//! knows them by `src/xrGame/ai/monsters/mutant.h`

use super::super::kind::Event;
use super::super::knows::{known, xr_rs_mutant_knows_set_time};
use super::super::powers::burer::Blow as Shielded;
use super::super::powers::ghost::xr_rs_mutant_ghost_is_near;
use super::super::states::tree::xr_rs_mutant_smells;
use super::super::states::kinds::Whole as Kin;
use super::super::states::tree::Deed as Thought;
use super::super::tables::{xr_rs_mutant_sounds, Sounds};
use super::super::controls;
use super::*;
use crate::common_npc::{self, Npc};
use crate::entities::fields::ALifeMonsterBaseFields;
use crate::game_server::events::ev;
use crate::hit::{kind, NO_BONE};
use crate::navigation::detail_path::Velocity;
use crate::game_sound::voices::Lesson;
use crate::net_packet::NetPacket;
use crate::npc_order::Ask as Step;
use crate::object::Kind as Sort;
use crate::things::xr_rs_thing_crow;
use crate::rules::living::{Moment, Sort as OfNpc};
use crate::rules::sight::Turn;
use crate::scripts::ordered::Part;
use crate::scripts::orders::Order as ByScript;
use crate::whole::{Deed, Kind as Name, What, Whole};

/// `MonsterSound::eMonsterSoundCustom`
const CUSTOM: u32 = 1 << 14;
/// `eMonsterSoundDie` and `eMonsterSoundDieInAnomaly`
const DIES: u32 = 7;
const DIES_IN_ANOMALY: u32 = 8;
/// `DEFAULT_SAMPLE_COUNT`: so many sounds a line of the config names at most
const MOST: u32 = 32;

/// What a class of C++ is, and whether it is a phantom of that
fn kin_of(name: Name) -> (Kin, bool) {
    let kin = match name {
        Name::Bloodsucker => Kin::Bloodsucker,
        Name::Boar => Kin::Boar,
        Name::Burer => Kin::Burer,
        Name::Cat => Kin::Cat,
        Name::Chimera => Kin::Chimera,
        Name::Controller => Kin::Controller,
        Name::Dog => Kin::Dog,
        Name::Flesh => Kin::Flesh,
        Name::Fracture => Kin::Fracture,
        Name::Giant => Kin::Gigant,
        Name::Poltergeist => Kin::Poltergeist,
        Name::PsyDog => Kin::PsyDog,
        Name::Pseudodog | Name::PsyDogPhantom => Kin::Pseudodog,
        Name::Snork => Kin::Snork,
        Name::Tushkano => Kin::Tushkano,
        Name::Zombie => Kin::Zombie,
        _ => unreachable!("no mutant"),
    };
    (kin, matches!(name, Name::PsyDogPhantom))
}

impl Beast {
    fn new(thing: Me) -> Beast {
        let object = thing.object;
        let controls = Controls::new();
        controls.have_usual_parts();
        // SAFETY: these are numbers, flags and texts that are not there yet.
        let (nature, settings, melee, on_move) = unsafe { core::mem::zeroed::<(Nature, Changeable, Melee, Rush)>() };
        let nature = Nature { head_bone: c"bip01_head".as_ptr(), ..nature };
        let beast = Beast {
            thing,
            object,
            common: Mutant::new().into(),
            knows: Box::default(),
            controls: controls.into(),
            home: Home::new().into(),
            settings: Cell::new(settings).into(),
            mind: Cell::new(null_mut()),
            links: OnceCell::new(),
            zones: Cell::new(null()),
            memory: Cell::new(null()),
            being: Cell::new(null_mut()),
            walker: Walker::new(object),
            touched: Touching::default(),
            condition: Cell::new(null()),
            melee: melee.into(),
            on_move: Cell::new(on_move).into(),
            nature: Cell::new(nature).into(),
            blows: Cell::new(null()),
            present: Cell::new(null()),
            kind: Cell::new(null_mut()),
            task: Cell::new(null()),
            lifts: Cell::new(None),
            near: RefCell::default(),
            usual: Cell::new(settings),
            harms: core::array::from_fn(|_| Harm::new(object)),
            guard: Guard::default(),
            anomalies: Zones::default(),
            neck: Neck::default(),
            pushed_by: Cell::new(null()),
            blow: Cell::new(null()),
            hold: Hold::default(),
            aura_look: Cell::default(),
            aura: Cell::new(null_mut()),
            covers: [false, true].map(CoverSearch::of_beast),
            panic: Cell::new(null_mut()),
            usual_look: RefCell::default(),
        };
        let (kin, is_phantom) = kin_of(thing.kind);
        beast.becomes(kin, is_phantom);
        if kin == Kin::Dog {
            // SAFETY: it thinks since a moment ago.
            unsafe { xr_rs_mutant_smells(&*beast.mind.get(), u32::MAX, game().random().rand_i_range(0, 3) as u32) };
        }
        beast
    }

    /// It is of that kind from now on, and thinks as they do.
    fn becomes(&self, kin: Kin, is_phantom: bool) {
        self.common.becomes(kin);
        if matches!(kin, Kin::Burer | Kin::Poltergeist) {
            self.lifts.set(Some(Box::leak(Telekinesis::new())));
        }
        self.kind.set(Box::into_raw(Box::new(Kind::new(kin, is_phantom, &self.controls))));
        // SAFETY: it was made a moment ago.
        unsafe { self.begins_to_think(kin, (*self.kind.get()).own()) };
    }

    // ---- it comes and goes

    /// `net_Spawn`
    unsafe fn comes(&self, deed: Deed) -> bool {
        if !self.thing.usual(deed) {
            return false;
        }
        assert!(here::map().is_some() && here::level(|_, _| ()).is_some(), "There is no AI-Map, level graph, cross table, or graph is not compiled into the game graph!");
        living::joins(self.me());
        self.has_come();
        if self.is_scripted() {
            self.steers(|controls| controls.does(Order::ForgetTracks, 0, 0));
            self.obeys_scripts();
        }
        self.body_comes(deed.with(), self.thing.record(deed).address());
        self.steers(|controls| controls.update(true));
        self.steers(|controls| controls.update(false));
        match self.thing.kind {
            Name::Poltergeist => {
                self.loses_body();
                self.object.show(!self.life().is_alive());
                self.happens(Event::Appears, 0, 0);
            }
            Name::PsyDogPhantom => {
                let parent = self.thing.record(deed).of::<ALifeMonsterBaseFields>().spec_object_id;
                self.happens(Event::Appears, parent.into(), 0);
            }
            _ => (),
        }
        true
    }

    /// `net_Destroy`
    unsafe fn goes(&self, deed: Deed) {
        let lets_go = match self.thing.kind {
            // It may be taken away in the middle of its attack.
            Name::Controller => person::is_ready(),
            Name::PsyDog | Name::PsyDogPhantom => true,
            _ => false,
        };
        if lets_go {
            self.happens(Event::IsLeaving, 0, 0);
        }
        self.is_set_free();
        self.thinks(Thought::Stop, 0);
        self.thing.usual(deed);
        self.body_goes();
        living::leaves(self.me());
        self.happens(Event::Leaves, 0, 0);
    }

    /// `Load`
    unsafe fn reads(&self, deed: Deed) {
        self.thing.usual(deed);
        let section = deed.with().cast_const().cast::<c_char>();
        self.loads(section);
        self.body_reads(section);
        (*self.condition.get().cast_mut()).health = self.nature.get().health as f32;
        self.loads_motions(section);
        self.loads_more(section);
        self.thing.with_section_of_game(text(section), |section| self.with_kind(|kind, call| kind.read(section, call)));

        let invisible = |linear, angular| {
            self.controls.way_learns(Velocity { id: controls::velocity::INVISIBLE, linear, angular, real_angular: angular });
        };
        let Some(kind) = self.kind() else { return };
        if let Some(sucker) = kind.sucker() {
            const REMEMBERS: u32 = 40_000;
            let settings = sucker.settings.get();
            xr_rs_mutant_knows_set_time(&self.knows, known::ENEMIES, REMEMBERS);
            invisible(settings.invisible_speed, settings.invisible_turn);
        }
        if let Some(ghost) = kind.ghost() {
            let settings = ghost.settings.get();
            invisible(settings.invisible_speed, settings.invisible_turn);
        }
    }

    /// `reload`
    unsafe fn reads_again(&self, deed: Deed) {
        self.thing.usual(deed);
        let section = deed.with().cast_const().cast::<c_char>();
        self.learns_steps(section);
        crate::navigation::movement::xr_rs_movement_read(self.movement(), section);
        let (common, own) = (xr_rs_mutant_sounds(Kin::Zombie, true), xr_rs_mutant_sounds(self.common.kin(), false));
        self.thing.with_section_of_game(text(section), |section| {
            self.learns_sounds(section, &common);
            self.common.is_indoor.set(section.ask_text(c"monster_type", false) == Some(c"indoor"));
        });
        self.finds_home();
        self.thing.with_section_of_game(text(section), |section| self.learns_sounds(section, &own));
        // It has no motions if it is dead.
        self.happens(Event::Loads, (!self.moves().is_null()).into(), 0);
    }

    unsafe fn learns_sounds(&self, section: &crate::weather_config::Section, sounds: &Sounds) {
        for row in sounds.all() {
            let Some(line) = row.line.get() else { continue };
            let Some(sound) = section.ask_text(line, row.needed) else { continue };
            let bone = row.bone.get().unwrap_or(text(self.nature.get().head_bone));
            let lesson = Lesson { prefix: sound, max_count: MOST, sound_type: row.noise as u32, priority: row.priority, mask: row.channels, bone, is_speech: false };
            self.learns_sound(row.id, &lesson);
        }
    }

    // ---- its time

    /// `UpdateCL`
    unsafe fn sees_frame(&self, deed: Deed) {
        let kin = self.common.kin();
        if matches!(kin, Kin::Poltergeist | Kin::Bloodsucker) {
            self.happens(Event::Senses, 0, 0);
        }
        self.thing.usual(deed);
        if matches!(kin, Kin::Dog | Kin::Burer | Kin::Poltergeist | Kin::Bloodsucker) {
            self.happens(Event::Frame, 0, 0);
        }
        let game = game();
        match kin {
            Kin::Poltergeist => {
                let player = game.actor();
                if !player.is_null() && game.sees(player, self.me(), false) && xr_rs_mutant_ghost_is_near(object(player).position().distance_to(self.place())) {
                    xr_rs_thing_crow(self.object);
                }
            }
            Kin::Bloodsucker => {
                self.turns_player();
                let has_body = self.kind().and_then(Kind::sucker).is_none_or(|sucker| !sucker.has_no_body.get());
                self.collides(has_body);
            }
            _ => (),
        }
    }

    /// `shedule_Update`
    unsafe fn goes_by(&self, deed: Deed) {
        if self.common.is_a(Kin::Poltergeist) && !self.haunts_player() {
            self.drops_player();
        }
        self.thing.usual(deed);
        self.happens(Event::Goes, 0, 0);
        if self.lends_eyes() {
            self.says(CUSTOM | 7, 0);
        }
    }

    // ---- hits

    /// `Hit`
    unsafe fn is_hit(&self, deed: Deed) {
        let blow = deed.blow();
        let by_bullet = blow.kind == kind::FIRE_WOUND;
        let who: Who = blow.who.map_or(null(), |who| who.address().cast_const());
        if matches!(self.thing.kind, Name::PsyDogPhantom) {
            let by_enemy = !who.is_null() && who == self.knows.shown.enemy.get();
            self.happens(Event::IsStruck, by_enemy.into(), 0);
            return;
        }
        if let Some(kind) = self.kind() {
            if let Some(burer) = kind.burer() {
                match burer.is_hit(by_bullet, game().frame()) {
                    Shielded::Lands => (),
                    Shielded::Sparks => {
                        self.sparks(burer.settings().shield_particles, blow);
                        return;
                    }
                    Shielded::IsHeldOff => return,
                }
            }
            if kind.sucker().is_some_and(|sucker| sucker.settings.get().ignores_collision_hits) {
                return;
            }
        }
        if self.common.is_a(Kin::Poltergeist) {
            self.blow.set(blow);
            let shows = self.life().is_alive() && by_bullet && blow.bone != NO_BONE;
            self.happens(Event::IsAboutToBeHit, (who == game().actor()).into(), shows.into());
        }
        if self.takes_hit(blow) {
            self.thing.usual(deed);
        }
        let life = self.life();
        if life.is_alive() {
            let by_bullet = deed.blow().kind == kind::FIRE_WOUND;
            self.happens(Event::IsHit, (*life.condition).health.to_bits(), by_bullet.into());
        }
    }

    /// `Die`
    unsafe fn dies(&self, deed: Deed) {
        let leaves_corpse = game().ghosts_leave_corpses();
        // Or else nobody ever sees that it is dead.
        if let Some(ghost) = self.kind().and_then(Kind::ghost).filter(|_| self.common.is_invisible.get()) {
            if leaves_corpse || !ghost.settings.get().burns {
                self.object.show(true);
                let mut there = self.object.place();
                there.c = ghost.place.get();
                if self.object.body().is_some() {
                    self.moves_corpse(&there);
                } else {
                    self.object.set_position(there.c);
                }
            }
        }
        self.thing.usual(deed);
        self.happens(Event::Dies, 0, 0);
    }

    /// `OnEvent`
    unsafe fn hears_of(&self, deed: Deed) {
        self.thing.usual(deed);
        if deed.which != ev::KILL_SOMEONE.into() {
            return;
        }
        let Ok(id) = deed.packet().r_u16() else { return };
        if let Some(whom) = self.thing.find(id).filter(|whom| whom.is(Sort::Entity)) {
            self.has_killed(whom);
        }
    }

    /// `renderable_Render`
    unsafe fn is_drawn(&self, deed: Deed) {
        let sees_heat = game().sees_heat();
        match self.kind() {
            Some(kind) if kind.ghost().is_some() => models::seen_in(self.object.visual().cast(), game().frame()),
            Some(kind) if kind.sucker().is_some_and(|sucker| sucker.is_unseen()) && !sees_heat => return,
            _ => (),
        }
        self.thing.usual(deed);
    }

    // ---- its steps

    /// `take_step`. Was that for it?
    unsafe fn takes_step(&self, what: Step, a: u32) -> bool {
        match what {
            Step::KeepApart => self.keeps_apart(),
            Step::Scream => self.says(if a != 0 { DIES_IN_ANOMALY } else { DIES }, 0),
            Step::LeaveSquad => {
                living::leaves(self.me());
                self.pushed_by.set(null());
                self.leaves_controller();
            }
            _ => return self.takes_own_step(what, a),
        }
        true
    }

    /// `Think`
    unsafe fn acts(&self) {
        let is_psy = matches!(self.thing.kind, Name::PsyDog | Name::PsyDogPhantom);
        if matches!(self.thing.kind, Name::PsyDogPhantom) && self.happens(Event::MayThink, 0, 0) == 0 {
            return;
        }
        if self.life().is_alive() && !self.object.goes() {
            if self.common.is_a(Kin::Controller) {
                self.happens(Event::Thinks, 0, 0);
            }
            self.thinks_on();
        }
        if is_psy {
            self.happens(Event::HasThought, 0, 0);
        }
    }
}

impl common_npc::Nature for Beast {
    fn sort(&self) -> OfNpc {
        OfNpc::Mutant
    }

    unsafe fn watches(&self, other: Object) -> bool {
        /// `STYPE_VISIBLEFORAI`
        const SEEN: u32 = 1 << 3;
        self.minds(other.address(), other.sorts() & SEEN != 0)
    }

    unsafe fn obeys_scripts(&self, _: &Npc) {
        Beast::obeys_scripts(self);
    }

    unsafe fn follows(&self, _: &Npc, part: Part, order: *mut ByScript) {
        self.follows_part(part, order);
    }

    unsafe fn is_taken(&self, by_script: bool) {
        self.thinks(Thought::Stop, 0);
        if by_script && !self.is_scripted() {
            self.is_led_anew();
        }
    }

    unsafe fn strength_of_enemy(&self) -> i32 {
        Beast::strength_of_enemy(self) as i32
    }

    unsafe fn takes(&self, npc: &Npc, step: Step, a: u32, killer: Option<Object>) -> Option<u32> {
        let a = match step {
            Step::Step => {
                self.walks();
                return Some(0);
            }
            Step::Scream => killer.is_some_and(|killer| (*npc.living).is_special_killer(killer.class())).into(),
            _ => a,
        };
        self.takes_step(step, a).then_some(0)
    }

    unsafe fn thinks(&self) {
        self.acts()
    }

    unsafe fn poses(&self) {
        self.steers(|controls| controls.does(Order::PlayTracks, 0, 0));
    }

    /// Only a controller turns its head without its body.
    unsafe fn head(&self) -> Option<*const Turn> {
        self.kind().and_then(Kind::controller).map(|controller| (&raw const *controller).cast())
    }

    unsafe fn is_fighting(&self) -> bool {
        !self.knows.shown.enemy.get().is_null()
    }

    /// Whom it fights, or the dead one that it eats, if they are still there
    unsafe fn whom(&self, corpse: bool) -> Option<Object> {
        let shown = &self.knows.shown;
        let who = if corpse { shown.corpse.get() } else { shown.enemy.get() };
        let is_right = !who.is_null() && !object(who).goes() && game().life_of(who).is_some_and(|life| life.is_alive() != corpse);
        is_right.then(|| object(who))
    }

    unsafe fn wants(&self, thing: Object) -> bool {
        self.may_eat(thing)
    }

    /// May it be wounded so that it cannot go on?
    unsafe fn may_show_wound(&self) -> bool {
        self.steers(|controls| controls.may_start(part::SEQUENCER)) && self.controls.stands()
    }

    /// The motion stays until the wound is over.
    unsafe fn shows_wound(&self, npc: &Npc) {
        let motion = (*npc.living).motion().map_or(null(), CStr::as_ptr);
        self.steers(|controls| controls.suffers(motion))
    }
}

/// `net_Export` of a mutant, a rat or a stalker
pub(crate) unsafe fn tells(object: Object, being: &Being, condition: &Condition, now: &Moment, packet: &mut NetPacket) {
    let vertex = orders::map_point_of(object);
    let level_point = here::map().and_then(|map| map.graph().vertices().get(vertex as usize)).map(|vertex| vertex.level_point);
    let distance = level_point.map_or(0.0, |there| object.position().distance_to(there));
    let mut write = || {
        packet.w_float(condition.health)?;
        packet.w_u32(now.time)?;
        packet.w_u8(0)?;
        packet.w_vec3(now.place.into())?;
        for angle in [now.model_yaw, now.yaw, now.pitch, now.roll] {
            packet.w_float(angle)?;
        }
        for number in [being.team as u8, being.squad as u8, being.group as u8] {
            packet.w_u8(number)?;
        }
        packet.w_u16(vertex)?;
        packet.w_u16(vertex)?;
        packet.w_float(distance)?;
        packet.w_float(distance)
    };
    write().expect("room for a mutant");
}

impl Beast {
    /// `can_be_seen`
    pub(crate) unsafe fn is_seen(&self) -> bool {
        const FULLY: i32 = 2;
        self.kind().and_then(Kind::sucker).is_none_or(|sucker| sucker.shows() == FULLY)
    }

    /// Of all of them it has one.
    pub(crate) fn rank(&self) -> i32 {
        self.nature.get().rank
    }
}

impl Whole for Beast {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::ReadsAgain.bit() | What::BeginsAgain.bit() | What::Forgets.bit() | What::Dies.bit() | What::Drawn.bit();

    unsafe fn new(me: Me) -> Self {
        Beast::new(me)
    }

    unsafe fn does(it: *mut Self, deed: Deed) -> bool {
        let beast = &*it.cast_const();
        match deed.what {
            What::Comes => return beast.comes(deed),
            What::Goes => beast.goes(deed),
            What::Frame => beast.sees_frame(deed),
            What::Think => beast.goes_by(deed),
            What::Hit => beast.is_hit(deed),
            What::Dies => beast.dies(deed),
            What::Event => beast.hears_of(deed),
            What::SaveState => {
                beast.thing.usual(deed);
                beast.body_is_saved(deed.with());
            }
            What::Exports => beast.npc().tells(deed.packet()),
            What::Reads => beast.reads(deed),
            What::ReadsAgain => beast.reads_again(deed),
            What::BeginsAgain => {
                beast.thing.usual(deed);
                beast.is_new();
                beast.happens(Event::Begins, 0, 0);
            }
            What::Forgets => {
                beast.thing.usual(deed);
                beast.loses(deed.with());
                if let Some(who) = Object::new(deed.with()) {
                    beast.body_forgets(who);
                }
            }
            What::Drawn => beast.is_drawn(deed),
            _ => return beast.thing.usual(deed),
        }
        true
    }
}

impl Drop for Beast {
    fn drop(&mut self) {
        crate::senses::listens_no_more(self);
        // SAFETY: both are its own.
        unsafe {
            let mind = self.mind.replace(null_mut());
            if !mind.is_null() {
                drop(Box::from_raw(mind));
            }
            let kind = self.kind.replace(null_mut());
            if !kind.is_null() {
                drop(Box::from_raw(kind));
            }
            self.lifts_nothing();
        }
    }
}

impl Beast {
    /// It is about to be destroyed, and leaves the player alone.
    pub(crate) unsafe fn ends(&self) {
        if self.common.is_a(Kin::Poltergeist) {
            self.drops_player();
        }
        self.defends(Order::EndDefence);
        self.harms_no_more();
    }

    // ---- how it looks to others

    pub(crate) fn is_a_zombie(&self) -> bool {
        self.common.is_a(Kin::Zombie)
    }

    pub(crate) unsafe fn is_transparent(&self) -> bool {
        self.kind().and_then(Kind::sucker).is_some_and(|sucker| sucker.is_unseen())
    }
}

exports! {
    /// `force_visibility_state`
    fn xr_rs_beast_is_shown(beast: &Beast, state: i32) {
        beast.happens(Event::IsShown, state as u32, 0);
    }
}
