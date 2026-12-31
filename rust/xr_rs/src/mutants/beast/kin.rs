//! What only its kind of mutant has: `CMutant`

use super::super::common::may_start;
use super::super::body::{action, aims_well, direction_to, ray_to};
use super::super::kind::{Call, Deed as Wish, Event, Kind, Liftable, Player, Raising};
use super::super::common::Gift;
use super::super::control::jump_flight;
use super::super::kind::Shown;
use super::super::powers::burer::thing;
use super::super::powers::controller::xr_rs_mutant_controller_forgets;
use super::super::powers::ghost::Senses;
use super::super::powers::psy_dog::Parent;
use super::super::tables::Anim;
use super::super::states::tree::{xr_rs_mutant_finds, Deed as Thought};
use super::super::states::Ask;
use super::person::*;
use super::*;
use crate::gear::throws::{Arc, Flight};
use crate::area::{pick, target, touching};
use crate::math::PI_DIV_6;
use crate::navigation::detail_path::Velocity;
use crate::object::Kind as Sort;
use crate::game_logic::date_time::split_time;
use crate::game_server::events::ev;
use crate::hit::kind;
use crate::items::missile::held_by_beast;
use crate::physics::hands;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::calls::Function;
use crate::scripts::records::Hit as Told;
use crate::whole::everybody;
use crate::weather_config::Section;

unsafe extern "C-unwind" fn ask(ctx: *mut c_void, what: Wish, a: u32, b: u32, who: Who, data: *const c_void, place: &Vec3) -> u32 {
    Beast::of(ctx).does_for_kind(what, a, b, who, data, place)
}

/// A motion of the kind is over. The thread of the bones comes here.
unsafe extern "C-unwind" fn motion_ends(blend: *mut models::Blend) {
    (*(*blend).callback_param.cast::<Kind>()).notes_end();
}

/// The node of the player
unsafe fn cell_of_player() -> u32 {
    cell_of(object(game().actor()))
}

impl Beast {
    /// None if nothing sets it apart
    pub(super) unsafe fn kind(&self) -> Option<&Kind> {
        self.kind.get().as_ref()
    }

    pub(super) unsafe fn with_kind<R>(&self, act: impl FnOnce(&Kind, &Call) -> R) -> Option<R> {
        let host = self.steering_host();
        let game = game();
        let call = Call::new(&self.controls, &host, self.ctx(), ask, self.me().cast_mut(), game.frame());
        self.kind().map(|kind| act(kind, &call))
    }

    /// `jump`: a script wants it
    pub(crate) unsafe fn jumps(&self, place: Vec3, force: f32) {
        self.with_kind(|kind, call| kind.jumps(call, place, force));
    }

    pub(super) unsafe fn happens(&self, event: Event, a: u32, b: u32) -> u32 {
        self.with_kind(|kind, call| kind.happens(call, event, a, b)).unwrap_or(0)
    }

    /// `check_start_conditions`: may that begin now?
    pub(super) unsafe fn may_try(&self, what: u32) -> bool {
        let kind_allows = |event| self.kind.get().is_null() || self.happens(event, what, 0) != 0;
        kind_allows(Event::MayTry)
            && self.thinks(Thought::Allows, what) != 0
            && may_start(what, self.state(), self.controls.has_strikes())
            && kind_allows(Event::MayStart)
    }

    pub(super) unsafe fn answers_of_kind(&self, what: Ask, a: u32, b: u32, who: Who, place: &Vec3) -> u32 {
        self.with_kind(|kind, call| kind.answers(call, what, a, b, who, *place)).unwrap_or(0)
    }

    pub(super) unsafe fn learns_speed(&self, line: Option<&CStr>, id: u32) {
        let config = crate::whole::config();
        let section = self.object.section();
        self.controls.read_speeds(&Section::new(&config, section.c_str().unwrap_or_default()), line, id);
        self.way_learns();
    }

    /// Its way needs the speeds, too. It keeps those that it has.
    pub(super) unsafe fn way_learns(&self) {
        self.controls.each_speed(|id, velocity| {
            self.controls.way_learns(Velocity { id, linear: velocity.linear, angular: velocity.angular_path, real_angular: velocity.angular_real });
        });
    }

    /// `CMutant::does`
    unsafe fn does_for_kind(&self, what: Wish, a: u32, b: u32, who: Who, data: *const c_void, place: &Vec3) -> u32 {
        let game = game();
        match what {
            Wish::Say => self.says(a, 0),
            Wish::LearnSpeed => self.learns_speed(Some(text(data.cast())), a),
            Wish::IsAlive => return self.life().is_alive().into(),
            Wish::IsKnown => return game.is_known(self.object).into(),
            Wish::Think => self.goes_on(),
            Wish::IsFollower => return self.squad().is_some_and(|squad| squad.leader() != self.me()).into(),
            Wish::IsPlayer => return Object::new(who.cast_mut()).is_some_and(|who| who.is(Sort::Actor)).into(),
            Wish::Play => {
                let moves = self.moves();
                models::play_told(moves, models::needed_motion(moves, data.cast()), true, motion_ends, self.kind.get().cast());
            }
            Wish::StayWithin => self.home.set_moves(a, b),
            Wish::Forget => (*self.mind.get()).reset_dog(),
            Wish::LeaveFood => {
                let being = &mut *game.life_of(who).unwrap_unchecked().being;
                being.use_timeout = a;
                being.eat(false, game.now());
            }
            Wish::IsGone => return object(who).goes().into(),
            Wish::RayTo => {
                let hit = pick(*place, *data.cast::<Vec3>(), f32::from_bits(a), target::STATIC | target::OBJECT, &[]);
                let hit = hit.filter(|hit| !who.is_null() && hit.object.cast_const() == who);
                return hit.map_or(u32::MAX, |hit| hit.range.to_bits());
            }

            Wish::MayGoTo => return self.zones().allow_place(*place).into(),
            Wish::MayJumpTo => {
                let cell = self.zones().straight_on(self.cell(), self.place(), *place);
                return (level(|graph| graph.valid(cell)) && self.zones().allow_cell(cell)).into();
            }
            Wish::FindNode => {
                let from = cell_of_player();
                let to = &mut *data.cast_mut().cast::<Vec3>();
                let cell = straight(from, level(|graph| graph.position(from)), *to);
                if cell == NONE {
                    return 0;
                }
                *to = level(|graph| graph.position(cell));
                return 1;
            }
            Wish::OpenSide => return level(|graph| graph.cover_angle(cell_of_player(), PI_DIV_6, true, false)).to_bits(),
            Wish::Draw => return game.random().rand_f_range(f32::from_bits(a), f32::from_bits(b)).to_bits(),
            Wish::SeenFor => return self.knows.shown.sees_for(game.now()),
            Wish::SeesPlayer => return game.sees(self.me(), game.actor(), true).into(),
            Wish::LearnEnemy => {
                if let Some(other) = game.beast(who).as_ref() {
                    self.knows.learn_from(&other.knows);
                }
            }
            Wish::ReadyMotions => self.steers(|controls| controls.begin_motions(self.blows.get())),
            Wish::LearnWaySpeed => {
                let velocity = &*data.cast::<super::super::control::VelocityParam>();
                self.controls.way_learns(Velocity { id: a, linear: velocity.linear, angular: velocity.angular_path, real_angular: velocity.angular_real });
            }

            Wish::Look => {
                let found = touching(*place, f32::from_bits(a));
                let count = found.len() as u32;
                self.near.replace(found);
                return count;
            }
            Wish::Thing => return self.pushed(self.nth(a)),
            Wish::ThingDistance => return self.nth(a).position().distance_to(*place).to_bits(),
            Wish::PushThing => {
                let thing = self.nth(a);
                if let Some(body) = thing.body() {
                    hands::hit(body, &direction_to(*place, thing.position(), *data.cast()), f32::from_bits(b) * hands::shell_mass(body));
                }
            }
            Wish::TellThing => {
                if let Some(tell) = Function::find(b"_G.CPseudoGigant__OnStartStompAnimation") {
                    tell.call((Pointer(game.face(self.nth(a).address())), Pointer(self.face())));
                }
            }
            Wish::HitThing => self.stomps(self.nth(a), f32::from_bits(b)),

            Wish::MoveThings => self.lifts().update(),
            Wish::DropThings => {
                if a != 0 {
                    self.lifts().each(|thing| game.hits(thing, None, &Hits::Usually));
                }
                self.lifts().end(true);
            }
            Wish::LiftedCount => return self.lifts().lifting.in_the_air(),
            Wish::FirstLifted => *data.cast_mut().cast::<Who>() = self.lifts().first().map_or(null(), |thing| thing.address().cast_const()),
            Wish::WhatIs => return self.what_is(self.it_or_nth(who, a)),
            Wish::MassOf => return self.it_or_nth(who, a).body().map_or(0.0, |body| hands::shell_mass(body)).to_bits(),
            Wish::WhichThing => *data.cast_mut().cast::<Who>() = self.nth(a).address(),
            Wish::Sees => {
                let thing = self.nth(a);
                let from = center(thing);
                let ray = ray_to(from, *place);
                let hit = (ray.is_long_enough != 0).then(|| pick(from, ray.dir, ray.range, target::STATIC | target::OBJECT, &[thing.address()])).flatten();
                return hit.is_some_and(|hit| !hit.object.is_null() && hit.object.cast_const() == game.actor()).into();
            }
            Wish::Raise => {
                let (thing, how) = (object(who), &*data.cast::<Raising>());
                if how.is_grenade {
                    held_by_beast(thing, self);
                }
                self.lifts().lift(thing, how);
            }
            Wish::Throw => {
                let how = match b {
                    0 => Hits::Usually,
                    1 => Hits::ForMe,
                    _ => Hits::Hurts(*data.cast()),
                };
                game.hits(object(who), Some(self.object), &how);
                self.lifts().throw(object(who), *place, f32::from_bits(a));
            }
            Wish::TellPlayer => {
                let Some(player) = Object::new(game.actor().cast_mut()) else { return 0 };
                *data.cast_mut().cast() = Player {
                    who: player.address(),
                    place: player.position(),
                    center: center(player),
                    head: head_of(player),
                    node_place: level(|graph| graph.position(cell_of(player))),
                    pitch: player.direction().p(),
                };
                return 1;
            }
            Wish::FindThings => {
                let things: Vec<Who> = touching(*place, f32::from_bits(a)).into_iter().map(|thing| thing.address().cast_const()).collect();
                xr_rs_mutant_finds(&*self.mind.get(), things.as_ptr(), things.len() as u32);
            }
            Wish::ReadyThrowAll => {
                let mut held = Vec::new();
                self.lifts().each(|thing| held.push(thing));
                for thing in held {
                    if !thing.body().is_some_and(|body| hands::is_active(body)) {
                        continue;
                    }
                    if self.lifts().lifting.is_on() && crate::items::missile::grenade(thing).is_some() {
                        held_by_beast(thing, null());
                    }
                    game.stops_particles(thing, data.cast());
                }
            }
            Wish::FaceEnemy => {
                let Some(enemy) = Object::new(self.knows.shown.enemy.get().cast_mut()) else { return 0 };
                if !aims_well(self.place(), self.object.direction(), enemy.position()) {
                    self.controls.face(self.place(), enemy.position(), game.now(), 0, 0.0);
                }
                self.controls.wants_action(action::STAND_IDLE);
            }

            Wish::MayHideFromAim => return self.defends(Order::MayDefend).into(),
            Wish::IsHiddenFromAim => return self.is_defending().into(),
            Wish::HideFromAim => self.steers(|controls| controls.activate(part::ANTI_AIM)),

            Wish::ReadyHead => self.readies_neck(),
            Wish::HeadTurned => return self.neck.turned().to_bits(),
            Wish::TurnHead => self.neck.turn(&*data.cast()),
            Wish::TirePlayer => {
                if let Some(person) = person() {
                    person.tires(f32::from_bits(a));
                }
            }
            Wish::PlayerPower => return person().map_or(0, |person| person.power().to_bits()),
            Wish::DropWeapon => return person().is_some_and(|person| person.drops_weapon()).into(),
            Wish::LoseWeapon => {
                if let Some(person) = person() {
                    person.lets_go_of_weapon();
                }
            }

            Wish::Rand => return mind::rand() as u32,
            Wish::Hour => return split_time(everybody().world_time()).hours as u32,
            Wish::IsWayBlocked => return self.is_way_blocked(*place, who).into(),
            Wish::IsSeen => return self.has_in_view(who).into(),
            Wish::Strike => self.strikes(who, f32::from_bits(a), f32::from_bits(b), Vec3::new(0.0, 0.0, 1.0), kind::STRIKE, false),
            Wish::ShowStomp => {
                const FROM_ABOVE: Vec3 = Vec3::new(0.0, -99.0, 0.0);
                game.bends_grass(self.object, *place, FROM_ABOVE, 5.0, 20.0);
                self.with_kind(|kind, call| {
                    if let Some(giant) = kind.giant() {
                        call.shows(giant.settings.get().kick_particles, *place, self.object.direction(), Shown::Once).leave();
                    }
                });
            }
            Wish::Enemy => return self.enemy_on_foot(),
            Wish::EnemyDistance => return object(self.knows.shown.enemy.get()).position().distance_to(self.place()).to_bits(),
            Wish::HitEnemy => self.stomps_player(f32::from_bits(a)),

            Wish::ShowOn => {
                let on = object(who);
                if a == 0 || on.is(Sort::Actor) {
                    self.shines(on, data.cast(), *place);
                }
            }
            Wish::HideOn => {
                let on = if who.is_null() { game.actor() } else { who };
                if let Some(on) = Object::new(on.cast_mut()) {
                    game.stops_particles(on, data.cast());
                }
            }
            Wish::WaveBegins => {
                self.tells_scripts("_G.CBurerOnGravi");
                game.bends_grass(self.object, *place, self.object.direction(), 3.0, 13.0);
            }
            Wish::LetScripts => self.lets_scripts_take(a != 0),

            Wish::Senses => {
                let senses = &mut *data.cast_mut().cast::<Senses>();
                senses.has_actor = !game.actor().is_null();
                senses.works = self.haunts_player();
                if senses.works {
                    senses.actor = object(game.actor()).position();
                    senses.place = self.place();
                    senses.immunity = person().map_or(0.0, |person| person.immunity());
                }
            }
            Wish::Vanish => {
                self.hides(true);
                self.loses_body();
            }
            Wish::Hide => {
                self.hides(a != 0);
                if a != 0 {
                    self.loses_body();
                } else {
                    const ANY: u32 = u32::MAX;
                    self.steers(|controls| controls.does(Order::PlayOne, controls.does(Order::MotionOf, Anim::Misc0 as u32, ANY), 0));
                    self.object.set_position(*place);
                    self.gets_body();
                }
            }
            Wish::TellWound => {
                let blow = &*self.blow.get();
                let on_bone = (*models::bone_now(bones(self.object), blow.bone)).transform_tiny({ blow.place }.0);
                *data.cast_mut().cast() = self.object.place().transform_tiny(on_bone);
            }

            Wish::ReadyBody => self.readies_body(),
            Wish::PutOnBody => self.puts_on_body(a != 0),
            Wish::Appear => self.object.show(true),
            Wish::Drink => {
                let condition = &mut *self.condition.get().cast_mut();
                condition.health = crate::math::scalar::min(condition.health + f32::from_bits(a), condition.max_health);
                // Nothing else tells scripts who takes the health of the player.
                self.tells_scripts("_G.CBloodsuckerOnVampire");
            }
            Wish::DragVictim => {
                if bones(object(who)).is_null() {
                    return 0;
                }
                if let Some(squad) = self.squad() {
                    squad.lock_corpse(who, true);
                }
                return self.captures(who, data.cast()).into();
            }

            Wish::MayObey => return game.beast(who).as_ref().is_some_and(|other| other.common.can(Gift::Obeys) && other.common.controller.get().is_null()).into(),
            Wish::Obey => (*game.beast(who)).obeys(self),
            Wish::BeFree => (*game.beast(who)).is_free(),

            Wish::MakePhantom => {
                let (cell, is_there) = self.cell_around(self.cell(), 4.0, 8.0, 5);
                if is_there {
                    self.makes_phantom(data.cast(), cell, level(|graph| graph.position(cell)));
                }
                return is_there.into();
            }
            Wish::DropPhantom => return (*game.beast(who)).happens(Event::IsDropped, 0, 0),
            Wish::SawPlayer => {
                let (knows, player) = (&(*game.beast(who)).knows.shown, game.actor());
                return if knows.enemy.get() == player { game.now() } else { knows.saw(player) };
            }
            Wish::FindParent => {
                let Some(dog) = self.thing.find(a as u16) else { return 0 };
                let Some(own) = game.beast(dog.address()).as_ref().and_then(|dog| dog.kind()).and_then(Kind::psy_dog) else { return 0 };
                *data.cast_mut().cast() = Parent { who: dog.address(), dog: own };
                self.shares_zones(dog);
                return 1;
            }
            Wish::BeThere => self.thing.show(a != 0, a != 0),
            Wish::StartParticles => self.shines(self.object, data.cast(), LOW),
            Wish::GoAway => self.object.send_event(ev::DESTROY, |_| ()),
            _ => return self.does_to_player(what, a, who, data, place).unwrap_or(0),
        }
        0
    }
}

/// Where the particles of a body begin
const LOW: Vec3 = Vec3::new(0.0, 0.1, 0.0);

impl Beast {
    /// `StartParticles`
    unsafe fn shines(&self, on: Object, name: *const c_char, dir: Vec3) {
        game().starts_particles(on, name, dir);
    }

    /// A function of the scripts that wants to hear of that
    pub(super) unsafe fn tells_scripts(&self, function: &str) {
        if let Some(tell) = Function::find(function.as_bytes()) {
            tell.call((Pointer(self.face()),));
        }
    }

    /// Are both alive, a poltergeist and the player?
    pub(super) unsafe fn haunts_player(&self) -> bool {
        self.life().is_alive() && game().life_of(game().actor()).is_some_and(|life| life.is_alive())
    }

    /// Is something else than that one in the way of a jump?
    unsafe fn is_way_blocked(&self, to: Vec3, ignored: Who) -> bool {
        let time = self.steers(|controls| controls.plan_flight(to));
        let flight = jump_flight(self.place(), to, time, hands::gravity());
        let arc = Arc { start: flight.start, velocity: flight.velocity, gravity: Vec3::new(0.0, -hands::gravity(), 0.0) };
        let way = Flight { arc, end: flight.target, time, size: Vec3::new(0.8, 1.4, 0.8) };
        flight.long_enough != 0 && way.is_blocked_for(self.object, Object::new(ignored.cast_mut()))
    }

    /// `CPseudoGigant::HitEntity`: a thing near its foot
    unsafe fn stomps(&self, thing: Object, power: f32) {
        const LIVING: f32 = 80.0 * 80.0;
        let game = game();
        let is_alive = game.life_of(thing.address()).is_some_and(|life| life.is_alive());
        let mut blow = Harmed {
            who: Some(self.object),
            bone: senses::root_of(thing),
            // What does not live is pushed later.
            impulse: if is_alive { LIVING } else { 0.0 },
            kind: kind::STRIKE,
            ..self.blow_of(Vec3::new(0.0, 1.0, 0.0), power)
        };
        let bone = blow.bone;
        let faces = (Pointer(game.face(thing.address())), Pointer(self.face()));
        let mut told = Told::of(&blow, self.face());
        let is_hit = senses::may("_G.CPseudoGigant__BeforeHitCallback", |ask| {
            let is_hit = ask.ask::<bool>((faces.0, faces.1, Pointer(&raw mut told), f64::from(bone)));
            if is_hit {
                self.applies(&told, &mut blow);
            }
            is_hit
        });
        if !is_hit {
            return;
        }
        self.hits_at_once(thing, &mut blow);
        if let Some(tell) = Function::find(b"_G.CPseudoGigant__HitCallback") {
            tell.call((faces.0, faces.1, Pointer(&raw mut told), f64::from(blow.bone)));
        }
    }

    /// Of a bloodsucker: the predator's, or as usual
    unsafe fn puts_on_body(&self, of_predator: bool) {
        let Some(sucker) = self.kind().and_then(Kind::sucker) else { return };
        let settings = sucker.settings.get();
        if of_predator {
            crate::things::change_model(self.object, crate::configs::shared(core::ffi::CStr::from_ptr(settings.predator_visual).to_bytes()));
        } else {
            let look = self.usual_look.borrow().clone();
            crate::things::change_model(self.object, crate::configs::shared(look.to_bytes()));
            self.body_changes();
        }
        self.learns_harm();
        self.steers(|controls| controls.does(Order::RestartTracks, 0, 0));
        self.shines(self.object, settings.invisible_particles, LOW);
    }

    // ---- others, whom it obeys

    /// `obey`: another one leads it from now on.
    unsafe fn obeys(&self, controller: &Beast) {
        let life = |of: &Beast| {
            let being = &*of.being.get();
            [being.team as i32, being.squad as i32, being.group as i32]
        };
        self.common.controller.set(controller.me());
        self.common.follows.set(controller.me());
        self.common.free.set(life(self));
        self.changes_team(life(controller));
    }

    unsafe fn is_free(&self) {
        self.changes_team(self.common.free.get());
        self.common.controller.set(null());
    }

    /// It tells the one whom it obeys, if there is one, that it does no more.
    pub(super) unsafe fn leaves_controller(&self) {
        let by = self.common.controller.get();
        if by.is_null() {
            return;
        }
        if let Some(controller) = game().beast(by).as_ref().and_then(|by| by.kind()).and_then(Kind::controller) {
            xr_rs_mutant_controller_forgets(controller, self.me());
        }
        self.common.controller.set(null());
    }

    /// It goes while it obeys.
    pub(super) unsafe fn is_set_free(&self) {
        if !self.common.controller.get().is_null() {
            self.changes_team(self.common.free.get());
            self.leaves_controller();
        }
    }

    pub(crate) unsafe fn changes_team(&self, to: [i32; 3]) {
        let being = &*self.being.get();
        if to == [being.team as i32, being.squad as i32, being.group as i32] {
            return;
        }
        living::leaves(self.me());
        self.joins_team(to);
        living::joins(self.me());
        self.pushed_by.set(self.squad().map_or(null(), |squad| squad));
    }

    /// Only of a burer and a poltergeist
    fn lifts(&self) -> &Telekinesis {
        self.lifts.get().expect("a mutant that lifts things")
    }

    pub(super) unsafe fn lifts_nothing(&self) {
        if let Some(lifts) = self.lifts.take() {
            drop(Box::from_raw((&raw const *lifts).cast_mut()));
        }
    }

    pub(super) unsafe fn drops(&self, who: Who) {
        if let (Some(lifts), Some(who)) = (self.lifts.get(), Object::new(who.cast_mut())) {
            lifts.forget(who);
        }
    }

    /// The thing with that number, since it has looked
    fn nth(&self, i: u32) -> Object {
        self.near.borrow()[i as usize]
    }

    unsafe fn it_or_nth(&self, who: Who, i: u32) -> Object {
        Object::new(who.cast_mut()).unwrap_or_else(|| self.nth(i))
    }

    /// `mutant_powers::pushed`
    unsafe fn pushed(&self, what: Object) -> u32 {
        if !what.is(Sort::PhysicsShellHolder) {
            return 0;
        }
        let of = |is: bool, bit: u32| if is { bit } else { 0 };
        of(what.body().is_some(), thing::IS_SOLID)
            | of(game().is_for_quest(what), thing::IS_FOR_QUEST)
            | of(what.id() != 0 && what.id() != self.object.id(), thing::IS_OTHER)
    }

    /// [`Liftable`]
    unsafe fn what_is(&self, what: Object) -> u32 {
        let body = if what.is(Sort::PhysicsShellHolder) { what.body() } else { None };
        let Some(body) = body.filter(|&body| hands::is_active(body)) else { return 0 };
        let game = game();
        let is_mutant = what.is(Sort::CustomMonster);
        let ini = (*what.life()).ini;
        let of = |is: bool, bit: u32| if is { bit } else { 0 };
        Liftable::IS_SOLID
            | of(is_mutant, Liftable::IS_MUTANT)
            | of(is_mutant && game.life_of(what.address()).is_some_and(|life| life.is_alive()), Liftable::IS_ALIVE)
            | of(!ini.is_null() && has_section_in(ini, c"ph_heavy"), Liftable::IS_HEAVY)
            | of(what == self.object || self.lifts().has(what), Liftable::IS_TAKEN)
            | of(hands::falls(body), Liftable::FALLS)
            | of(game.is_for_quest(what), Liftable::IS_FOR_QUEST)
            | of(game.lifts_corpses(), Liftable::LIFTS_CORPSES)
            | of(crate::items::missile::grenade(what).is_some(), Liftable::IS_GRENADE)
    }
}

/// A grenade that it holds in the air explodes or goes.
pub(crate) unsafe fn drops_grenade(beast: *const Beast, grenade: Object) {
    (*beast).drops(grenade.address());
}
