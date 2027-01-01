//! The offline world of the game: what the rules in this module ask of the objects and of the rest of the game ([`Need`], [`Ask`]), and what
//! the rest of the game asks of it. From `alife_simulator*.cpp` and `xr_rs_life.cpp`.
//!
//! There is one world at a time. The server's thread and that of A-Life work on it one after the other.
//!
//! Original code by Dmitriy Iassenev (GSC Game World), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::host::{CHost, Host, Need, Result};
use super::life::{Face, Layout, Life, List};
use super::making::{self, Ask, Maker, Place, Point};
use super::saving::Clock;
use super::travel::Movement;
use super::world::{self, Loaded, World};
use super::{coming, known, orders, restrictions, simulator, switching, templates};
use crate::configs::{log, stop, Config};
use crate::engine_core::{configs, program};
use crate::file_system::game::files;
use crate::scripts::{engine::engine, threads};
use crate::core_math::start::is_given;
use crate::entities::answers::Question;
use crate::entities::brain::Brain;
use crate::entities::calls::tell;
use crate::entities::cast;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;
use crate::entities::body;
use crate::entities::object::{fields_of, line, Deed};
use crate::game_server;
use crate::game_settings::duplicate_story_id_crash;
use crate::game_sound::voices::random32;
use crate::items::upgrades::{xr_rs_upgrades_delete, xr_rs_upgrades_new, Workshop};
use crate::math::Vec3;
use crate::navigation::here;
use crate::navigation::paths::Way;
use crate::navigation::ways_ffi::OwnedGame;
use crate::net_packet::NetPacket;
use crate::num;
use crate::scripts::bind::offer::Text;
use crate::scripts::class_makers::xr_rs_make_server_object;
use crate::the_game::{xr_rs_game_time, Time};
use crate::the_level;
use core::ffi::{c_char, c_void, CStr};
use core::mem::offset_of;
use core::ptr::{self, null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Instant;

type E = *mut AbstractFields;

/// What the scripts that a game has besides those of its level do
#[derive(Clone, Copy)]
pub enum ScriptsOf {
    Begin,
    Update,
    End,
}

/// # Safety
/// The main thread, while there are scripts
pub(crate) unsafe fn scripts(what: ScriptsOf) {
    if let ScriptsOf::Update = what {
        return threads::go_on(threads::OF_GAME);
    }
    engine().remove_process(threads::OF_GAME);
    if let ScriptsOf::Begin = what {
        let config = Config::of_file(&files().path_in(c"$game_config$", b"script.ltx"));
        if let Some(section) = config.section(b"single") {
            let names = section.line(b"script").map_or(&b""[..], |line| line.second.text());
            engine().add_process(threads::OF_GAME, threads::named(names));
        }
    }
}

/// Is there such an object on the level that is not about to go?
pub(crate) unsafe fn is_on_level(id: u16) -> bool {
    crate::whole::game().find_any(id).is_some_and(|object| !object.goes() && !(*object.life()).is_removed)
}

/// [`simulator::Simulator`], as objects know it
static SIMULATOR: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static LIFE: AtomicPtr<Life> = AtomicPtr::new(null_mut());
/// Between [`Need::Begin`] and [`Need::Drop`]
static HAS_BEGUN: AtomicBool = AtomicBool::new(false);
/// `CRandom32` of the world: where somebody dies
static CHANCE: AtomicU32 = AtomicU32::new(0);
/// Upgrades of things, for this game
static UPGRADES: AtomicPtr<Workshop> = AtomicPtr::new(null_mut());


/// The lists of the world. Null while there is none
pub fn life() -> *mut Life {
    LIFE.load(Relaxed)
}

pub fn has_section(name: &[u8]) -> bool {
    settings().section(name).is_some()
}

/// What a line of the settings says
pub fn line_in(section: &[u8], key: &[u8]) -> Option<&'static [u8]> {
    settings().section(section)?.line(key).map(|line| line.second.text())
}

/// `Device.dwTimeGlobal`
pub fn now() -> u32 {
    game_server::time_of_frame()
}

/// The number that scripts have for the version of their objects
pub fn script_version() -> u16 {
    static VERSION: OnceLock<u16> = OnceLock::new();
    *VERSION.get_or_init(|| line_in(b"script", b"current_server_entity_version").map_or(0, num::atoi) as u16)
}

pub fn settings() -> &'static Config {
    configs::settings()
}

/// What the settings say of an object
pub fn text_of(e: Entity, key: &[u8]) -> &'static [u8] {
    let section = e.of::<AbstractFields>().name.text();
    let line = settings().section(section).and_then(|section| section.line(key));
    line.map_or_else(
        || {
            stop(line!(b"There is no ", key, b" in ", section));
            &b""[..]
        },
        |line| line.second.text(),
    )
}

/// One of a list by its number
///
/// # Safety
/// There is a world.
pub unsafe fn life_of<'a>(list: List, id: u16) -> Option<Entity<'a>> {
    match (*life()).from(list, 0, id.into()) {
        Some((there, face)) if there == id => Some(Entity::new(fields_of(face))),
        _ => None,
    }
}

/// The clock of a game that has begun
pub(crate) fn clock() -> Option<&'static mut Clock> {
    // SAFETY: it stays until the game ends, and is used from one place at a time.
    HAS_BEGUN.load(Relaxed).then(|| unsafe { &mut (*life()).world.clock })
}

/// The time of the game's world. There is one.
pub unsafe fn time() -> u64 {
    (*life()).world.clock.time(now())
}

/// As the level has it: `CLevel::GetGameTime`
pub unsafe fn time_of_the_level() -> u64 {
    xr_rs_game_time(Time::Game)
}

pub unsafe fn time_or_that_of_the_level() -> u64 {
    if life().is_null() {
        time_of_the_level()
    } else {
        time()
    }
}

// ---- what the rules ask ----

/// What one call has while it goes on
struct Call {
    /// For the packets of objects that are saved
    packet: *mut NetPacket,
    /// Of a patrol path: whose ways are counted
    point: u32,
}

unsafe extern "C" fn start_timer() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

unsafe extern "C" fn timer_seconds(started: u64) -> f32 {
    (start_timer().wrapping_sub(started) as f64 / 1e9) as f32
}

unsafe extern "C" fn whole_map() -> *const OwnedGame {
    here::map().map_or(null(), |map| map.game())
}

unsafe extern "C" fn ask(call: *mut c_void, what: Need, face: Face, a: u32, point: *const Vec3, to: *mut u32) -> bool {
    *to = answer(call.cast(), what, face, a, point);
    true
}

/// # Safety
/// There is a world. `packet` may be null if nothing is saved.
unsafe fn with_packet<R>(packet: *mut NetPacket, act: impl FnOnce(Host) -> Result<R>) -> R {
    let mut call = Call { packet, point: 0 };
    let host = CHost { ctx: (&raw mut call).cast(), ask, start_timer, timer_seconds, game: whole_map };
    act(Host(&host)).unwrap_or_else(|_| unreachable!("nothing is thrown in Rust"))
}

/// Lets a rule work on the world.
///
/// # Safety
/// There is a world, and nothing of it is borrowed.
pub unsafe fn with<R>(act: impl FnOnce(Host) -> Result<R>) -> R {
    with_packet(null_mut(), act)
}

unsafe fn say_of(e: Entity, text: &[u8]) {
    log(line!(b"! [A-Life] object [", e.label(), b"][", e.id().to_string(), b"] ", text));
}

unsafe fn answer(call: *mut Call, what: Need, face: Face, a: u32, point: *const Vec3) -> u32 {
    use Need::*;
    let e = || Entity::new(fields_of(face));
    let of = |id: u32| (*life()).entity(id as u16);
    let object = |id: u32| of(id).unwrap_or_else(|| panic!("A-Life has no object {id}"));
    let points = || &*face.cast::<Way>().cast_const();
    let at = |id: u32| points().index(id).unwrap_or(0);
    let text = || CStr::from_ptr(face.cast_const().cast()).to_bytes();
    match what {
        IsRedundant => return e().is_redundant().into(),
        UsesAiMap => return e().answer(Question::UsedAiLocations).into(),
        KeepsData => return e().answer(Question::KeepSavedDataAnyway).into(),
        ClearData => e().clear_client_data(),
        Synchronize => return e().synchronize_location().into(),
        TryOnline => e().try_online(),
        TryOffline => e().try_offline(),
        CanOnline => return e().answer(Question::CanSwitchOnline).into(),
        CanOffline => return e().answer(Question::CanSwitchOffline).into(),
        FailedOnline => e().failed_online(),
        SwitchOnline => e().does(Deed::SwitchOnline),
        SwitchOffline => e().does(Deed::SwitchOffline),
        NeedsUpdate => return if !e().is(Kind::ALifeSchedulable) { 0 } else { 1 + u32::from(e().needs_update()) },
        Schedule => e().schedule(),
        Unschedule => e().unschedule(),
        NoSuchPlace => say_of(e(), line!(b"is at place ", a.to_string(), b", which the game graph does not have")),
        TakeActor => {
            if !e().is(Kind::ALifeCreatureActor) {
                stop(b"Invalid flag M_SPAWN_OBJECT_ASPLAYER for non-actor object!");
            }
            (*life()).actor = Some(face);
        }
        IsCarried => return (e().is(Kind::ALifeInventoryItem) && e().of::<AbstractFields>().id_parent != u16::MAX).into(),
        TellBefore => e().does(Deed::BeforeRegister),
        NumberTaken => say_of(e(), b"has the number of another one"),
        StoryTaken => {
            let story = e().of::<ALifeObjectFields>().story_id.to_string();
            if duplicate_story_id_crash.get() != 0 {
                stop(line!(b"Specified story object is already in the Story registry! ", story, b" ", e().label()));
            }
            log(line!(
                b"![CALifeStoryRegistry::add] Specified story object is already in the Story registry! item ID [",
                story,
                b"], Object [",
                e().label(),
                b"]"
            ));
        }
        SetUp => {
            if e().is(Kind::ALifeSmartZone) {
                (*life()).add(List::Terrains, e().id(), face);
            }
            if e().is(Kind::ALifeOnlineOfflineGroup) {
                (*life()).add(List::Squads, e().id(), face);
            }
            e().of::<ALifeObjectFields>().simulator = SIMULATOR.load(Relaxed);
        }
        AttachToParent => {
            let parent = object(e().of::<AbstractFields>().id_parent.into());
            let children = &mut parent.of::<AbstractFields>().children;
            let count = children.all().len();
            children.resize(count + 1)[count] = e().id();
            parent.attach(e(), false);
        }
        TellRegistered => e().does(Deed::Register),
        TellUnregistered => e().does(Deed::Unregister),
        DetachFromParent => object(e().of::<AbstractFields>().id_parent.into()).detach(e(), a != 0, true),
        NoSuchStory => {
            log(line!(b"Cannot find story object with id [", e().of::<ALifeObjectFields>().story_id.to_string(), b"] in the Story registry!"))
        }
        LeaveLists => {
            if e().is(Kind::ALifeSmartZone) {
                (*life()).remove(List::Terrains, e().id());
            }
            if e().is(Kind::ALifeOnlineOfflineGroup) {
                (*life()).remove(List::Squads, e().id());
            }
        }
        Destroy => leave_table(e()),
        ChildCount => return e().of::<AbstractFields>().children.all().len() as u32,
        Child => return e().of::<AbstractFields>().children.all()[a as usize].into(),
        NoSuchChild => say_of(e(), line!(b"has a child [", a.to_string(), b"] that does not exist")),
        NotAnItem => stop(line!(b"Non inventory item object has parent?! ", e().label())),
        IsItem => return e().is(Kind::ALifeInventoryItem).into(),
        LeaveServer => {
            e().of::<AbstractFields>().flags |= SPAWN_UPDATE;
            leave_table(e());
        }
        EnterServer => enter_server(e()),
        KeepNumber => e().of::<AbstractFields>().id = game_server::here().new_number(e().id()),
        CanSave => return e().answer(Question::CanSave).into(),
        TakeChild => e().attach(object(a), true),
        MemberCount => return e().member_count(),
        Member => return Brain::of(e()).members.iter().nth(a as usize).map_or(1 << 16, |(&id, it)| u32::from(id) | u32::from(it.is_null()) << 16),
        AddOnline => add_online(e(), false),
        RemoveOnline => remove_online(e(), false),
        AddMember => {
            let member = object(a);
            member.of::<ALifeMonsterAbstractFields>().group_id = e().id();
            Brain::of(e()).members.insert(member.id(), member.address());
        }
        StartAtMember => {
            let (member, squad) = (object(a), e());
            let (from, to) = (member.of::<MovementFields>(), squad.of::<MovementFields>());
            (to.going_speed, to.current_level_going_speed) = (from.going_speed, from.current_level_going_speed);
            squad.of::<ALifeObjectFields>().flags |= USED_AI_LOCATIONS;
        }
        TakeTask => Brain::take_task(e()),
        Squad => return if e().is(Kind::ALifeMonsterAbstract) { e().squad_of().into() } else { 1 << 16 },
        IsSquadOnline => return of(a).is_some_and(|it| it.is(Kind::ALifeOnlineOfflineGroup) && it.of::<ALifeObjectFields>().online).into(),
        StayHere => e().of::<MovementFields>().next_graph_id = e().of::<ALifeObjectFields>().graph_id,
        NotThere => log(line!(b"! cannot teleport entity with id ", a.to_string())),
        PointCount => return points().points().len() as u32,
        PointAt => return points().points()[a as usize].id,
        PointPlace => return points().more()[at(a)].crossing.into(),
        PointVertex => return points().points()[at(a)].cell,
        WayCount => {
            (*call).point = a;
            return points().points()[at(a)].link_count;
        }
        WayTo => return points().path().links[(points().points()[at((*call).point)].first_link + a) as usize].to,
        Random => return Entity::new(fields_of(face)).random().rand_i_max(a as i32) as u32,
        GoToPoint => {
            let movement = &mut *face.cast::<Movement>();
            let path = &*movement.patrol.points.cast::<Way>().cast_const();
            let index = path.index(a).unwrap_or(0);
            movement.way.target_place = path.more()[index].crossing.into();
            movement.way.target_vertex = path.points()[index].cell;
            movement.way.target_position = path.points()[index].position;
        }
        IsEnabled => return e().is_enabled(object(a).address()).into(),
        Suitability => return e().suitability(object(a).address()).to_bits(),
        JoinTerrain => {
            if let Some(terrain) = life_of(List::Terrains, e().of::<ALifeMonsterAbstractFields>().smart_terrain_id) {
                terrain.register_npc(e().address());
            }
        }
        IsVertex => return here::level(|graph, _| graph.valid(a)).unwrap_or(false).into(),
        IsPosition => return here::level(|graph, _| graph.valid_position(*point)).unwrap_or(false).into(),
        IsInside => return here::level(|graph, _| graph.inside(a, *point)).unwrap_or(false).into(),
        VertexAt => return here::level(|graph, _| graph.vertex_id(*point)).filter(|_| here::level_matches_its_table()).unwrap_or(u32::MAX),
        NoSuchVertex => say_of(e(), line!(b"is on cell ", a.to_string(), b", which the level does not have")),
        FindVertex => return here::level(|graph, _| graph.find_vertex(a, *point)).unwrap_or(u32::MAX),
        CreateFrom => drop(from_template(templates::template(a as u16), a as u16)),
        SpawnPacket => {
            e().spawn_write((*call).packet, true);
            return (*(*call).packet).w_tell();
        }
        UpdatePacket => {
            let packet = (*call).packet;
            let _ = (*packet).w_begin(M_UPDATE);
            e().update_write(packet);
            return (*packet).w_tell();
        }
        Update => e().update(),
        Say => log(text()),
        Broken => stop(text()),
        Now => return now(),
        Delete => body::destroy(face.cast()),
        CallScript => {
            let call = &*face.cast::<world::Call>().cast_const();
            tell(CStr::from_ptr(call.function).to_bytes(), Text(call.text));
        }
        MakeLoaded => make_loaded(&mut *face.cast()),
        SquadLoaded => e().is_loaded(),
        LoadSpawns => {
            let file = &mut *face.cast::<world::SpawnFile>();
            file.guid = templates::load(CStr::from_ptr(file.name).to_bytes(), file.saved.as_ref());
        }
        TranslateOld => templates::translate_saved(),
        Begin => {
            known::begin();
            UPGRADES.store(xr_rs_upgrades_new(&settings().lines()), Relaxed);
            HAS_BEGUN.store(true, Relaxed);
        }
        Drop => {
            templates::close();
            known::end();
            xr_rs_upgrades_delete(UPGRADES.swap(null_mut(), Relaxed));
            HAS_BEGUN.store(false, Relaxed);
        }
        LoadRegistries => known::load(&*face.cast()),
        SaveRegistries => known::save(&*face.cast()),
        RateOffline => crate::crews::ratings::judge().begin(true),
        FreeNumbers => _ = game_server::here().new_number(0), // nobody gets it
        SaveClient => the_level::tell_saved_states(),
        NameGame => the_level::set_server_options(game_server::here().name_game(text())),
        StartLevel => simulator::start_level(),
        Title => crate::persistent::xr_rs_loading_shows(null()),
        Dropped => the_level::forget_lists(),
    }
    0
}

/// `M_SPAWN_UPDATE`: the object is not new, only its place in the server is.
const SPAWN_UPDATE: u16 = 1 << 6;
const USED_AI_LOCATIONS: u32 = 1 << 7;
const M_UPDATE: u16 = 0;
const M_SPAWN: u16 = 1;

/// The server forgets it.
unsafe fn leave_table(e: Entity) {
    game_server::here().destroy_entity(e);
}

unsafe fn enter_server(e: Entity) {
    game_server::here().spawn(&mut NetPacket::new(), Some(e));
    e.of::<AbstractFields>().flags &= !SPAWN_UPDATE;
}

/// An object of a save
unsafe fn make_loaded(from: &mut Loaded) {
    let mut packet = NetPacket::new();
    let fill = |packet: &mut NetPacket, data: *const u8, size: u32, kind: u16| {
        let _ = packet.construct(core::slice::from_raw_parts(data, size as usize));
        if packet.r_begin().0 != kind {
            stop(b"The saved game has another packet where an object should be");
        }
    };
    fill(&mut packet, from.spawn, from.spawn_size, M_SPAWN);
    let mut section = packet.r_string_z().unwrap_or_default();
    section.push(0);
    let made = xr_rs_make_server_object(section.as_ptr().cast());
    if made.is_null() {
        section.pop();
        return log(line!(b"! Can't create entity '", section, b"'"));
    }
    let e = Entity::new(made);
    if !e.is(Kind::ALifeDynamicObject) {
        stop(b"Non-ALife object in the saved game!");
    }
    packet.read_start();
    e.spawn_read(&mut *packet);
    if from.update.is_null() {
        stop(b"The saved game ends in the middle of an object");
    }
    fill(&mut packet, from.update, from.update_size, M_UPDATE);
    e.update_read(&mut *packet);
    from.made = e.face();
}

// ---- objects go online and offline ----

/// # Safety
/// An object of the world. Scripts run. That goes for all below.
pub unsafe fn add_online(e: Entity, update_registries: bool) {
    e.of::<ALifeObjectFields>().online = true;
    leave_table(e);
    e.of::<AbstractFields>().flags |= SPAWN_UPDATE;
    enter_server(e);
    if ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(is_given) {
        log(line!(b"[LSS] Spawning object [", e.label(), b"][", e.of::<AbstractFields>().name.text(), b"][", e.id().to_string(), b"]"));
    }
    e.add_online(update_registries);
}

pub unsafe fn remove_online(e: Entity, update_registries: bool) {
    e.of::<ALifeObjectFields>().online = false;
    let server = game_server::here();
    // What only the client has, such as the bolt of somebody who is online, is not in the lists.
    let is_ours = |&id: &u16| server.object(id).as_ref().is_some_and(|child| child.alife_control);
    let children: Vec<u16> = e.of::<AbstractFields>().children.all().iter().copied().filter(is_ours).collect();
    server.destroy_all(e);
    e.of::<AbstractFields>().id = server.new_number(e.id());
    e.add_offline(&children, update_registries);
}

// ---- objects are made and die ----

/// The one who makes objects for this world
pub unsafe fn maker() -> Maker {
    Maker { ctx: null_mut(), ask: maker_asks, settings: configs::settings(), random: program::random() }
}

unsafe extern "C" fn maker_asks(_: *mut c_void, what: Ask, object: E, with: *const c_void, to: *mut *mut c_void) -> bool {
    *to = made_by(what, object, with);
    true
}

unsafe fn made_by(what: Ask, object: E, with_this: *const c_void) -> *mut c_void {
    let e = || Entity::new(object);
    let map = || here::map().expect("A-Life has a map of all levels");
    match what {
        Ask::Make => {
            let section = with_this.cast::<c_char>();
            let name = || CStr::from_ptr(section).to_bytes();
            let made = xr_rs_make_server_object(section);
            if made.is_null() {
                stop(line!(b"Cannot find item with section ", name()));
            }
            if !Entity::new(made).is(Kind::ALifeDynamicObject) {
                stop(line!(b"A-Life cannot have an object of the section ", name()));
            }
            return made.cast();
        }
        Ask::NewId => return ptr::without_provenance_mut(game_server::here().new_number(u16::MAX).into()),
        Ask::CopyFrom => {
            let from = Entity::new(with_this.cast_mut().cast());
            let mut packet = NetPacket::new();
            from.spawn_write(&mut *packet, true);
            packet.read_start();
            e().spawn_read(&mut *packet);
            let _ = packet.w_begin(M_UPDATE);
            from.update_write(&mut *packet);
            packet.r_begin();
            e().update_read(&mut *packet);
        }
        Ask::CheckVertex => {
            if e().answer(Question::UsedAiLocations) && e().of::<ALifeObjectFields>().node_id == u32::MAX {
                stop(line!(b"Invalid vertex for object ", e().label()));
            }
        }
        Ask::MemberSection => {
            let section = settings().section(e().of::<AbstractFields>().name.text());
            let Some(line) = section.and_then(|section| section.line(b"monster_section")) else {
                stop(line!(b"There is no monster_section in ", e().of::<AbstractFields>().name.text()));
                return null_mut();
            };
            return line.second.c_text().cast_mut().cast();
        }
        Ask::Register => register(e(), true),
        Ask::Supply => e().spawn_supplies(),
        Ask::TellSpawned => e().does(Deed::Spawn),
        Ask::CanSave => return ptr::without_provenance_mut(e().answer(Question::CanSave).into()),
        Ask::AssignToGraph => with(|host| switching::assign(life(), e().face(), host)),
        Ask::Parent => return (*life()).entity(e().of::<AbstractFields>().id_parent).map_or(null_mut(), |parent| parent.address().cast()),
        Ask::ChooseCharacter => {
            let trader = e().of::<ALifeTraderAbstractFields>();
            set_text(&mut trader.specific_character, null());
            trader.community_index = NO_COMMUNITY;
            e().choose_character();
            let pda = Entity::new(with_this.cast_mut().cast()).of::<ALifeItemPDAFields>();
            set_text(&mut pda.specific_character, e().of::<ALifeTraderAbstractFields>().specific_character.c_text());
        }
        Ask::OwnConfig => return ptr::from_ref(e().ini()).cast_mut().cast(),
        Ask::CharacterSupplies => {
            return cast::supplies(&e().of::<ALifeTraderAbstractFields>().specific_character).map_or(null_mut(), |config| ptr::from_ref(config).cast_mut().cast())
        },
        Ask::LevelName => {
            let level = map().graph().vertex(e().of::<ALifeObjectFields>().graph_id.into()).level_id();
            let level = map().level_of_id(level.into()).unwrap_or_else(|| panic!("there is no level {level}"));
            return level.name.as_ptr().cast_mut().cast();
        }
        Ask::DeathPoint => {
            let place = u32::from(*with_this.cast::<u16>());
            let graph = map().graph();
            let vertex = graph.vertex(place);
            let points = graph.death_points(vertex);
            if points.is_empty() {
                /// The last one of these. Its reader copies it at once.
                static ITSELF: AtomicPtr<Point> = AtomicPtr::new(null_mut());
                let point = Box::into_raw(Box::new(Point::of(vertex)));
                let last = ITSELF.swap(point, Relaxed);
                if !last.is_null() {
                    drop(Box::from_raw(last));
                }
                return point.cast();
            }
            let chance = draw(points.len() as u32) as usize;
            return points[chance].as_ptr().cast_mut().cast::<Point>().cast();
        }
        Ask::Unschedule => e().unschedule(),
        Ask::MoveInGraph => {
            let was = *with_this.cast::<u16>();
            with(|host| switching::leave(life(), e().face(), was, true, host));
            with(|host| switching::enter(life(), e().face(), e().of::<ALifeObjectFields>().graph_id, true, host));
        }
    }
    null_mut()
}

const NO_COMMUNITY: i32 = -1;

/// 0 up to `count`, which is left out
fn draw(count: u32) -> u32 {
    let mut seed = CHANCE.load(Relaxed);
    let drawn = random32(&mut seed, count);
    CHANCE.store(seed, Relaxed);
    drawn
}

unsafe extern "C" fn log_line(line: *const c_char) {
    log(CStr::from_ptr(line).to_bytes());
}

pub unsafe fn register(e: Entity, is_new: bool) {
    with(|host| coming::register(life(), e.face(), is_new, !(*life()).world.is_loading, host));
}

unsafe fn from_template(template: E, number: u16) -> E {
    if templates::is_added(number) && game_server::here().free_numbers() == 0 {
        let number = number.to_string();
        log(line!(b"! [spawn_overlays] added spawn ", number, b" needs an object id and none are free, the alife object limit was reached"));
    }
    making::xr_rs_make_from_template(&maker(), template, number, (*life()).actor.is_some())
}

// ---- C interface, declared in src/xrGame/xr_rs_world.h ----

/// A world with nothing in it, until [`end_world`]
///
/// # Safety
/// There is no other one.
pub(super) unsafe fn begin_world(of: *mut c_void, seed: u32) {
    CHANCE.store(seed, Relaxed);
    SIMULATOR.store(of, Relaxed);
    let life = Box::into_raw(Box::new(Life::new(layout())));
    LIFE.store(life, Relaxed);
    World::configure(life, settings());
}

/// # Safety
/// Nobody uses it any more.
pub(super) unsafe fn end_world() {
    let life = LIFE.swap(null_mut(), Relaxed);
    SIMULATOR.store(null_mut(), Relaxed);
    if !life.is_null() {
        drop(Box::from_raw(life));
    }
}

/// From what C++ calls an object to its fields. All that A-Life has begin alike.
fn layout() -> Layout {
    let place = |of: Kind| body::place_in_all(of as usize);
    let all = |field: usize| (place(Kind::Abstract) + field) as u32;
    let object = |field: usize| (place(Kind::ALifeObject) + field) as u32;
    Layout {
        id: all(offset_of!(AbstractFields, id)),
        parent: all(offset_of!(AbstractFields, id_parent)),
        flags: all(offset_of!(AbstractFields, flags)),
        position: all(offset_of!(AbstractFields, position)),
        place: object(offset_of!(ALifeObjectFields, graph_id)),
        vertex: object(offset_of!(ALifeObjectFields, node_id)),
        distance: object(offset_of!(ALifeObjectFields, distance)),
        online: object(offset_of!(ALifeObjectFields, online)),
        controlled: object(offset_of!(ALifeObjectFields, direct_control)),
        alive_offline: all(offset_of!(AbstractFields, alife_control)),
        story: object(offset_of!(ALifeObjectFields, story_id)),
        turn: (place(Kind::ALifeDynamicObject) + offset_of!(ALifeDynamicObjectFields, switch_counter)) as u32,
        spawn: all(offset_of!(AbstractFields, spawn_id)),
    }
}

macro_rules! for_the_game {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)? = $body:expr;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// There is a world, the objects are in it, and the pointers are valid.
        pub(crate) unsafe fn $name($($arg: $type),*) $(-> $out)? {
            $body
        }
    )*};
}

for_the_game! {
    xr_rs_world_save(name: *const c_char) = {
        let mut packet = NetPacket::new();
        let data = packet.data.as_ptr();
        with_packet(&mut *packet, |host| world::save(life(), data, CStr::from_ptr(name).to_bytes(), host));
    };
    /// `goal` is the packet that says where to. No if the player is on his way already.
    xr_rs_world_change_level(goal: *mut NetPacket) -> bool = {
        let mut packet = NetPacket::new();
        let data = packet.data.as_ptr();
        with_packet(&mut *packet, |host| world::change_level(life(), data, goal, host))
    };
    xr_rs_world_choose_saved(name: *const c_char, may_be_missing: bool) -> bool =
        with(|host| world::choose_saved(CStr::from_ptr(name).to_bytes(), may_be_missing, host));
    xr_rs_world_update_level(next_is_free: bool) = with(|host| switching::update_level(life(), next_is_free, host));
    xr_rs_world_update_scheduled() = {
        crate::crews::ratings::judge().begin(true);
        with(|host| Life::scheduled_round(life(), host));
    };

    /// With all that it carries. `is_destroyed`: the server forgets it too.
    xr_rs_world_release(e: E, is_destroyed: bool) = {
        let e = Entity::new(e);
        let Some(known) = (*life()).entity(e.id()) else {
            return stop(line!(b"A-Life does not know an object that is to go: ", e.label()));
        };
        with(|host| coming::release(life(), known.face(), is_destroyed, host));
    };
    xr_rs_world_make(section: *const c_char, place: &Place, parent: u16, is_registered: bool) -> E =
        making::xr_rs_make_item(&maker(), section, place, parent, is_registered);
    xr_rs_world_make_from(template: E, number: u16) -> E = from_template(template, number);
    /// It was made on the level.
    xr_rs_world_make_known(e: E) = making::xr_rs_make_known(&maker(), e);
    xr_rs_world_make_dead(monster: E, place: u16) = {
        if !Entity::new(monster).of::<AbstractFields>().children.all().is_empty() {
            stop(b"Nobody drops what he has when he dies offline");
        }
        making::xr_rs_make_dead(&maker(), monster, place);
    };
    xr_rs_world_teleport(id: u16, place: u16, vertex: u32, position: &Vec3) =
        with(|host| orders::teleport(life(), id, &orders::Spot { place, vertex, position }, host));

    /// On the level somebody lets go of a thing.
    xr_rs_world_dropped(owner: E, item: E) = {
        let (owner, item) = (Entity::new(owner), Entity::new(item));
        item.of::<ALifeObjectFields>().graph_id = owner.of::<ALifeObjectFields>().graph_id;
        (*life()).enter_level(item.face());
        owner.detach(item, false, false);
    };
    /// The zones that a creature has to stay in or keep out of, see [`super::restrictions`]
    xr_rs_world_restrict(adds: bool, id: u16, zone: u16, kind: i32) =
        restrictions::change(&*life(), log_line, adds, id, zone, restrictions::Zones::from(kind));
    xr_rs_world_remove_restrictions(id: u16, kind: i32) = restrictions::remove_all(&*life(), log_line, id, kind);
}
