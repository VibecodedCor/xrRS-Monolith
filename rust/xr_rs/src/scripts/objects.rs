//! What scripts ask every `game_object`: who and where it is, how it is (health, power, wounds), on whose side, and what kind of
//! thing. Most of it lies in the object itself or in what Rust keeps of somebody ([`Being`], [`Condition`]), so nobody is asked.
//!
//! What an object that is gone answers is as it was in C++: where that had an answer it is the answer still, and an error of the script
//! where the game ended.

use crate::crews;
use super::bind::class::Class;
use super::bind::object::Object as Shown;
use super::bind::offer::{Known, offer, offer_fields, overload, worked_out, Answer, New, Nothing, Pointer, Text};
use super::bind::registry::{class_of, named, TypeInfo};
use super::bind::whole::Whole;
use super::listeners;
use super::people;
use super::ordered::{xr_rs_ordered_count, xr_rs_ordered_enemy_strength, xr_rs_ordered_is_controlled, Ordered};
use super::lua::{lua, State};
use super::owners::{complain, given, object as object_or_error, shown, Miss, Object, Try, G};
use super::configs::Config as Settings;
use super::solid_bodies::Shell;
use super::records::GameObject;
use super::times::Time;
use crate::alive::{deeds::Body, Being};
use crate::condition::Condition;
use crate::items::holder;
use crate::math::{Matrix, Vec3};
use core::ffi::{c_int, c_void};
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicPtr;

/// The kinds of things that scripts can ask for
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Actor,
    Car,
    Helicopter,
    InventoryOwner,
    InventoryBox,
    CustomZone,
    TorridZone,
    MosquitoBald,
    ZoneCampfire,
    InventoryItem,
    CustomOutfit,
    Helmet,
    Artefact,
    Ammo,
    Weapon,
    Knife,
    Binoculars,
    Magazined,
    WithLauncher,
    Missile,
    Explosive,
    HangingLamp,
    Holder,
    StandGun,
    Projector,
    PhysicObject,
    EntityAlive,
    Monster,
    Scope,
    Silencer,
    Launcher,
    Restrictor,
    Stalker,
    Mutant,
    Trader,
    HudItem,
    Scripted,
    ShellHolder,
    Medkit,
    Eatable,
    Antirad,
    Food,
    Bottle,
}
const KINDS: usize = Kind::Bottle as usize + 1;
/// What C++ calls them
const NAMES: [&str; KINDS] = [
    "CActor", "CCar", "CHelicopter", "CInventoryOwner", "CInventoryBox", "CCustomZone", "CTorridZone", "CMosquitoBald", "CZoneCampfire",
    "CInventoryItem", "CCustomOutfit", "CHelmet", "CArtefact", "CWeaponAmmo", "CWeapon", "CWeaponKnife", "CWeaponBinoculars",
    "CWeaponMagazined", "CWeaponMagazinedWGrenade", "CMissile", "CExplosive", "CHangingLamp", "CHolderCustom", "CWeaponStatMgun",
    "CProjector", "CPhysicObject", "CEntityAlive", "CCustomMonster", "CScope", "CSilencer", "CGrenadeLauncher", "CSpaceRestrictor",
    "CAI_Stalker", "CBaseMonster", "CAI_Trader", "CHudItem", "CScriptEntity", "CPhysicsShellHolder", "CMedkit", "CEatableItem",
    "CAntirad", "CFoodItem", "CBottleItem",
];
/// The class that scripts have for such a thing
fn class_for(kind: Kind) -> TypeInfo {
    static ALL: [AtomicPtr<c_void>; KINDS] = [const { AtomicPtr::new(null_mut()) }; KINDS];
    named(&ALL[kind as usize], NAMES[kind as usize])
}

/// What an object is called, and what its model is
#[derive(Clone, Copy)]
pub(super) enum Name {
    Name,
    Section,
    Visual,
}

/// Somebody who has a side and can die
#[derive(Clone, Copy)]
pub(super) struct Somebody {
    being: *mut Being,
    pub(super) condition: *mut Condition,
    /// `CEntityAlive`. Everybody is, but C++ asks for it.
    pub(super) is_alive_kind: bool,
}

/// `ALife::eRelationTypeDummy`
const NO_RELATION: c_int = -1;
const NO_TEXT: Text = Text(null());

/// What a script means, or nothing if that is gone. The object knows what scripts have for it.
pub(super) unsafe fn there(g: G) -> Option<*mut Object> {
    listeners::there(g).map(|o| o.address().cast())
}

pub(super) fn game(o: *mut Object) -> crate::object::Object {
    crate::object::Object::new(o.cast()).expect("a script means an object that is there")
}

/// The same for functions that end with an error if it is gone. The engine writes down more about it if it is told to.
pub(super) unsafe fn object(g: G) -> Try<*mut Object> {
    object_or_error(g)
}

/// Its `IRenderable`
pub(super) unsafe fn drawn(o: *mut Object) -> *mut c_void {
    game(o).form().byte_sub(crate::object::FORM_OF_DRAWN).cast()
}

/// Where it is and how it is turned, `XFORM()`
pub(super) unsafe fn form(o: *mut Object) -> *mut Matrix {
    &raw mut (*game(o).form()).place
}

pub(super) unsafe fn id(o: *mut Object) -> u16 {
    game(o).id()
}

pub(super) unsafe fn name_of(o: *mut Object, which: Name) -> Text {
    let o = game(o);
    Text(match which {
        Name::Name => o.name(),
        Name::Section => o.section(),
        Name::Visual => o.visual_name(),
    }
    .c_text())
}

unsafe fn name(o: *mut Object) -> String {
    shown(name_of(o, Name::Name))
}

/// What C++ has as an object of this class
pub(super) unsafe fn part(o: *mut Object, kind: Kind) -> Option<*mut c_void> {
    use crate::items::states::kind as gun;
    use crate::object::Kind as Is;
    use crate::whole::Kind as Whole;
    let o = game(o);
    // The classes that scripts know are the object itself: see `level_classes.rs`.
    let is = |kinds: &[Whole]| o.whole_kind().is_some_and(|kind| kinds.contains(&kind));
    let weapon = |kinds| (o.is(Is::Weapon) && crate::items::gun::Arm::is_one_of(o, kinds)).then_some(o.address());
    let itself = |yes: bool| yes.then_some(o.address());
    let kind = match kind {
        Kind::TorridZone => return itself(is(&[Whole::Torrid])),
        Kind::MosquitoBald => return itself(is(&[Whole::Mosquito, Whole::Torrid, Whole::Campfire])),
        Kind::ZoneCampfire => return itself(is(&[Whole::Campfire])),
        Kind::StandGun => return itself(is(&[Whole::Stand])),
        Kind::PhysicObject => return itself(o.is(Is::PhysicObject)),
        Kind::Restrictor => return itself(o.is(Is::Restrictor)),
        Kind::Medkit if !is(&[Whole::Medkit]) => return None,
        Kind::Antirad if !is(&[Whole::Antirad]) => return None,
        Kind::Food if !is(&[Whole::Meal, Whole::Bottle]) => return None,
        Kind::Bottle if !is(&[Whole::Bottle]) => return None,
        Kind::Medkit | Kind::Antirad | Kind::Food | Kind::Bottle | Kind::Eatable => return itself(o.is(Is::EatableItem)),
        Kind::Actor => Is::Actor,
        Kind::Car => Is::Car,
        Kind::Helicopter => Is::Helicopter,
        Kind::InventoryOwner => Is::InventoryOwner,
        Kind::InventoryBox => Is::InventoryBox,
        Kind::CustomZone => Is::CustomZone,
        Kind::InventoryItem => Is::InventoryItem,
        Kind::CustomOutfit => return itself(o.is(Is::Outfit)),
        Kind::Helmet => return itself(o.is(Is::Helmet)),
        Kind::Artefact => return itself(o.is(Is::Artefact)),
        Kind::Ammo => return itself(o.is(Is::WeaponAmmo)),
        Kind::Weapon => return itself(o.is(Is::Weapon)),
        Kind::Knife => return weapon(gun::KNIFE),
        Kind::Binoculars => return weapon(gun::BINOCULARS),
        Kind::Magazined => return weapon(gun::MAGAZINED),
        Kind::WithLauncher => return weapon(gun::LAUNCHER),
        Kind::Missile => return itself(o.is(Is::Missile)),
        Kind::Explosive => Is::Explosive,
        Kind::HangingLamp => Is::HangingLamp,
        Kind::Holder => Is::Holder,
        Kind::Projector => Is::Projector,
        Kind::EntityAlive => Is::EntityAlive,
        Kind::Monster => Is::CustomMonster,
        Kind::Scope => return itself(o.is(Is::Scope)),
        Kind::Silencer => return itself(o.is(Is::Silencer)),
        Kind::Launcher => return itself(o.is(Is::GrenadeLauncher)),
        Kind::Stalker => Is::Stalker,
        Kind::Mutant => Is::BaseMonster,
        Kind::Trader => Is::Trader,
        Kind::HudItem => return crate::items::hand_calls::Hand::of(o).map(|hand| hand.item().cast()),
        Kind::Scripted => Is::ScriptEntity,
        Kind::ShellHolder => Is::PhysicsShellHolder,
    };
    o.part(kind).map(|part| part.as_ptr())
}

/// `BIND_FUNCTION`: something that is gone is just not of this class, and the log does not say which object it was.
fn no_member(class: &str, member: &str) {
    complain(format!("{class} : cannot access class member CScriptGameObject::{member}!"));
}

unsafe fn known<T>(g: G, member: &str, otherwise: T, of: impl FnOnce(*mut Object) -> T) -> T {
    match there(g) {
        Some(o) => of(o),
        None => {
            no_member("CGameObject", member);
            otherwise
        }
    }
}

unsafe fn of_kind<T>(g: G, kind: Kind, class: &str, member: &str, otherwise: T, of: impl FnOnce(*mut Object) -> T) -> T {
    match there(g).filter(|o| part(*o, kind).is_some()) {
        Some(o) => of(o),
        None => {
            no_member(class, member);
            otherwise
        }
    }
}

/// Does something with somebody whom scripts can give orders to.
unsafe fn ordered<T>(g: G, member: &str, otherwise: T, of: impl FnOnce(crate::object::Object, &Ordered) -> T) -> T {
    match there(g).and_then(|o| Some((game(o), people::orders(game(o))?))) {
        Some((it, orders)) => of(it, orders),
        None => {
            no_member("CScriptEntity", member);
            otherwise
        }
    }
}

pub(super) unsafe fn somebody(o: *mut Object) -> Option<Somebody> {
    let body = game(o).living()?;
    Some(Somebody { being: body.being, condition: body.condition, is_alive_kind: game(o).is(crate::object::Kind::EntityAlive) })
}

/// Of somebody who has a side and can die
unsafe fn entity<T>(g: G, member: &str, otherwise: T, of: impl FnOnce(&Being, &Condition) -> T) -> T {
    match there(g).and_then(|o| somebody(o)) {
        Some(it) => of(&*it.being, &*it.condition),
        None => {
            no_member("CEntity", member);
            otherwise
        }
    }
}

/// Of somebody alive, or who was
unsafe fn condition<T>(g: G, member: &str, otherwise: T, of: impl FnOnce(&mut Condition) -> T) -> T {
    match there(g).and_then(|o| somebody(o)).filter(|it| it.is_alive_kind) {
        Some(it) => of(&mut *it.condition),
        None => {
            no_member("CEntityAlive", member);
            otherwise
        }
    }
}

/// Of something of one kind, or a line in the log with the section
unsafe fn told<T>(g: G, kind: Kind, miss: Miss, otherwise: T, of: impl FnOnce(*mut Object) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match part(o, kind) {
        Some(_) => of(o),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn alive(g: G) -> Try<bool> {
    let o = object(g)?;
    Ok(match somebody(o) {
        Some(it) => (*it.condition).health > 0.0,
        None => {
            Miss::Member("CSciptEntity", "Alive").tell(o);
            false
        }
    })
}

unsafe fn death_time(g: G) -> Try<New<Time>> {
    let o = object(g)?;
    Ok(New(Time(match somebody(o) {
        Some(it) => (*it.being).game_death,
        None => {
            Miss::Line("CSciptEntity : cannot access class member GameDeathTime!").tell(o);
            0
        }
    })))
}

unsafe fn kill(g: G, who: Pointer<GameObject>, bypass_actor_check: bool) -> Try<Nothing> {
    let o = object(g)?;
    match somebody(o) {
        None => complain(format!("{} cannot access class member Kill!", name(o))),
        Some(it) if (*it.being).level_death != 0 => complain(format!("attempt to kill dead object {}", name(o))),
        Some(it) => {
            let by = if who.0.is_null() { o } else { given(who)? };
            Body { it: game(o), being: it.being, condition: it.condition }.is_killed(id(by), bypass_actor_check);
        }
    }
    Ok(Nothing)
}

unsafe fn relation(g: G, who: Pointer<GameObject>) -> Try<c_int> {
    let o = object(g)?;
    if part(o, Kind::EntityAlive).is_none() {
        complain(format!("{} cannot access class member GetRelationType!", name(o)));
        return Ok(NO_RELATION);
    }
    let who = given(who)?;
    if part(who, Kind::EntityAlive).is_none() {
        complain(format!("{} cannot apply GetRelationType method for non-alive object!", name(who)));
        return Ok(NO_RELATION);
    }
    Ok(crate::npc_memory::game::relation(game(o), game(who)) as c_int)
}

/// The name or the section of who hit last, nil if nobody has
unsafe fn who_hit(g: G, member: &str, which: Name) -> Try<Text> {
    let o = object(g)?;
    Ok(match part(o, Kind::EntityAlive) {
        Some(_) => (*game(o).as_living().condition).last_hitter.map_or(NO_TEXT, |who| name_of(who.address().cast(), which)),
        None => {
            complain(format!("CScriptGameObject [{}]: cannot access class member  {member}()", shown(name_of(o, Name::Section))));
            NO_TEXT
        }
    })
}

unsafe fn change_team(g: G, team: u8, squad: u8, group: u8) -> Try<Nothing> {
    let o = object(g)?;
    match part(o, Kind::Monster) {
        Some(_) => people::change_team(game(o), [team, squad, group].map(i32::from)),
        None => complain(format!("CCustomMonster[{}]: cannot access class member ChangeTeam!", shown(name_of(o, Name::Section)))),
    }
    Ok(Nothing)
}

/// Where it is, and its cell of the level
pub(super) unsafe fn stands(o: *mut Object) -> (Vec3, u32) {
    (game(o).position(), (*game(o).stands_on()).cell)
}

/// Something of the engine as an object of its own class for the script, nil if there is nothing
struct As(*mut c_void, TypeInfo);

const NIL: As = As(null_mut(), null());

impl Answer for As {
    unsafe fn give(self, l: *mut State) -> c_int {
        let class: *mut Class = if self.0.is_null() { null_mut() } else { class_of(l, self.1) };
        if class.is_null() {
            (lua().pushnil)(l);
        } else {
            Shown::push(l, self.0, &*class, 0, None);
        }
        1
    }
}

unsafe fn is(g: G, kind: Kind) -> bool {
    there(g).is_some_and(|o| part(o, kind).is_some())
}

unsafe fn cast(o: *mut Object, kind: Kind) -> As {
    As(part(o, kind).unwrap_or(null_mut()), class_for(kind))
}

/// Nil for something that is gone
unsafe fn cast_quiet(g: G, kind: Kind) -> As {
    there(g).map_or(NIL, |o| cast(o, kind))
}

unsafe fn cast_told(g: G, kind: Kind, miss: Miss) -> Try<As> {
    let o = object(g)?;
    let it = cast(o, kind);
    if it.0.is_null() {
        miss.tell(o);
    }
    Ok(it)
}

/// The same where C++ only wrote a line without the object's name, also for one that is gone
unsafe fn cast_line(g: G, kind: Kind, line: &str) -> As {
    let it = cast_quiet(g, kind);
    if it.0.is_null() {
        complain(line.into());
    }
    it
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`, after [`people`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_objects(l: *mut State) {

    macro_rules! one {
        ($($name:literal => |$g:ident $(, $a:ident: $t:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$g: G $(, $a: $t)*| unsafe { $does })])),*]
        };
    }
    /// What kind of thing it is, and that thing
    macro_rules! kinds {
        ($($name:literal => $does:ident $kind:ident;)*) => {
            vec![$(($name, vec![overload(|g: G| unsafe { $does(g, Kind::$kind) })])),*]
        };
    }
    /// Those of somebody who can die
    macro_rules! sides {
        ($($name:literal $member:literal, $otherwise:expr => |$being:ident, $condition:ident| $does:expr;)*) => {
            vec![$(($name, vec![overload(|g: G| unsafe { entity(g, $member, $otherwise, |$being, $condition| $does) })])),*]
        };
    }
    /// How somebody is: what scripts read, what they set, and what they change
    macro_rules! conditions {
        ($($name:literal => $get:literal |$from:ident| $does:expr, $set:literal |$to:ident, $value:ident| $sets:expr;)*) => {
            vec![$(worked_out::<GameObject, f32>(
                $name,
                |g| unsafe { condition(g, $get, -1.0, |$from| $does) },
                |g, $value| unsafe { condition(g, $set, (), |$to| $sets) },
            )),*]
        };
    }
    macro_rules! changes {
        ($($name:literal $member:literal => |$of:ident, $by:ident| $does:expr;)*) => {
            vec![$(($name, vec![overload(|g: G, $by: f32| unsafe {
                condition(g, $member, (), |$of| $does);
                Nothing
            })])),*]
        };
    }
    const fn monster(member: &'static str) -> Miss {
        Miss::Member("CCustomMonster", member)
    }

    let mut functions = one! {
        c"position" => |g| New(known(g, "Position", Vec3::ZERO, |o| game(o).position()));
        c"direction" => |g| New(known(g, "Direction", Vec3::ZERO, |o| game(o).direction()));
        c"clsid" => |g| object(g).map(|o| f64::from((*game(o).life()).script_class));
        c"id" => |g| known(g, "ID", 65535.0, |o| f64::from(id(o)));
        c"story_id" => |g| known(g, "story_id", f64::from(u32::MAX), |o| f64::from((*game(o).life()).story));
        c"section" => |g| object(g).map(|o| name_of(o, Name::Section));
        c"name" => |g| object(g).map(|o| name_of(o, Name::Name));
        c"get_visual_name" => |g| object(g).map(|o| name_of(o, Name::Visual));
        c"parent" => |g| object(g).map(|o| game(o).parent().map_or(Pointer(null_mut()), |o| o.for_scripts()));
        c"spawn_ini" => |g| object(g).map(|o| As((*game(o).life()).ini, Settings::type_info()));
        c"level_vertex_id" => |g| object(g).map(|o| f64::from((*game(o).stands_on()).cell));
        c"game_vertex_id" => |g| object(g).map(|o| f64::from((*game(o).stands_on()).point));

        c"mass" => |g| of_kind(g, Kind::ShellHolder, "CPhysicsShellHolder", "Mass", -1.0, |it| game(it).mass());
        c"accuracy" => |g| of_kind(g, Kind::InventoryOwner, "CInventoryOwner", "Accuracy", -1.0, |it| holder::spread(game(it)));
        c"fov" => |g| of_kind(g, Kind::EntityAlive, "CEntityAlive", "GetFOV", -1.0, |it| people::sees(game(it)).0);
        c"range" => |g| of_kind(g, Kind::EntityAlive, "CEntityAlive", "GetRange", -1.0, |it| people::sees(game(it)).1);
        c"set_fov" => |g, fov: f32| told(g, Kind::Monster, monster("set_fov"), Nothing, |it| {
            (*people::npc(game(it)).present).eye_fov.set(fov);
            Nothing
        });
        c"set_range" => |g, range: f32| told(g, Kind::Monster, monster("set_range"), Nothing, |it| {
            (*people::npc(game(it)).present).eye_range.set(range);
            Nothing
        });

        c"game_death_time" => |g| death_time(g);
        c"alive" => |g| alive(g);
        c"kill" => |g, who: Pointer<GameObject>, bypass: bool| kill(g, who, bypass);
        c"change_team" => |g, team: u8, squad: u8, group: u8| change_team(g, team, squad, group);
        c"relation" => |g, who: Pointer<GameObject>| relation(g, who).map(f64::from);
        c"who_hit_name" => |g| who_hit(g, "WhoHitName", Name::Name);
        c"who_hit_section_name" => |g| who_hit(g, "WhoHitSectionName", Name::Section);
        c"set_health_ex" => |g, health: f32| {
            if let Some(it) = there(g).and_then(|o| somebody(o)) {
                (*it.condition).health = if health < -0.01 { -0.01 } else if health > 1.0 { 1.0 } else { health };
            }
            Nothing
        };
        c"set_can_be_harmed" => |g, on: bool| {
            let o = object(g)?;
            match somebody(o).filter(|it| it.is_alive_kind) {
                Some(it) => (*it.condition).body.can_be_harmed = on.into(),
                None => Miss::Member("CEntityAlive", "set_can_be_harmed").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"set_health_restore_boost" => |g, boost: f32| {
            let o = object(g)?;
            match somebody(o).filter(|it| it.is_alive_kind) {
                Some(it) => (*it.condition).body.health_restore_boost = if boost < 0.0 { 0.0 } else { boost },
                None => complain("CEntityAlive : cannot access class member set_health_restore_boost!".into()),
            }
            Try::Ok(Nothing)
        };
        c"can_be_harmed" => |g| {
            let o = object(g)?;
            let it = somebody(o).filter(|it| it.is_alive_kind);
            if it.is_none() {
                Miss::Member("CEntityAlive", "can_be_harmed").tell(o);
            }
            Try::Ok(it.is_some_and(|it| (*it.condition).body.can_be_harmed != 0))
        };

        c"script" => |g, on: bool, name: Text| {
            ordered(g, "SetScriptControl", (), |_, orders| people::lead(orders, on, name));
            Nothing
        };
        c"get_script" => |g| ordered(g, "GetScriptControl", false, |_, orders| xr_rs_ordered_is_controlled(orders));
        c"get_script_name" => |g| ordered(g, "GetScriptControlName", Text(c"".as_ptr()), |_, orders| people::script_of(orders));
        c"get_enemy_strength" => |g| ordered(g, "GetEnemyStrength", 0.0, |_, orders| f64::from(xr_rs_ordered_enemy_strength(orders)));
        c"action_count" => |g| ordered(g, "GetActionCount", 0.0, |_, orders| f64::from(xr_rs_ordered_count(orders)));
        c"can_script_capture" => |g| ordered(g, "can_script_capture", false, |_, orders| people::may_be_taken(orders));
        c"reset_action_queue" => |g| told(g, Kind::Scripted, Miss::Member("CSciptEntity", "ResetActionQueue"), Nothing, |it| {
            if let Some(orders) = people::orders(game(it)) {
                people::forget_orders(orders);
            }
            Nothing
        });

        c"get_helicopter" => |g| cast_told(g, Kind::Helicopter, Miss::Member("CGameObject", "get_helicopter"));
        c"get_car" => |g| cast_told(g, Kind::Car, Miss::Member("CGameObject", "get_car"));
        c"get_stmgun" => |g| cast_line(g, Kind::StandGun, "CGameObject : cannot access class member get_stmgun!");
        c"get_hanging_lamp" => |g| cast_line(g, Kind::HangingLamp, "get_hanging_lamp: CGameObject : it is not a lamp!");
        c"get_holder_class" => |g| cast_line(g, Kind::Holder, "get_custom_holder: CGameObject : it is not a holder!");
        c"get_current_holder" => |g| there(g).map_or(NIL, |o| As(people::rides(game(o)), class_for(Kind::Holder)));
        c"get_physics_shell" => |g| {
            let o = there(g).filter(|o| part(*o, Kind::ShellHolder).is_some());
            Pointer::<Shell>(o.and_then(|o| game(o).body()).map_or(null_mut(), |body| super::solid_bodies::of_shell(body)))
        };
    };
    functions.push((
        c"invulnerable",
        vec![
            overload(|g: G| unsafe { told(g, Kind::Monster, monster("invulnerable"), false, |it| (*people::npc(game(it)).present).is_invulnerable.get()) }),
            overload(|g: G, on: bool| unsafe {
                told(g, Kind::Monster, monster("invulnerable"), Nothing, |it| {
                    (*people::npc(game(it)).present).is_invulnerable.set(on);
                    Nothing
                })
            }),
        ],
    ));
    functions.extend(sides! {
        c"death_time" "DeathTime", 0.0 => |being, _condition| f64::from(being.level_death);
        c"max_health" "MaxHealth", -1.0 => |_being, condition| condition.max_health;
        c"team" "Team", -1.0 => |being, _condition| f64::from(being.team);
        c"squad" "Squad", -1.0 => |being, _condition| f64::from(being.squad);
        c"group" "Group", -1.0 => |being, _condition| f64::from(being.group);
    });
    functions.extend(changes! {
        c"change_health" "ChangeHealth" => |c, by| c.body.delta_health += if c.body.can_be_harmed != 0 || by > 0.0 { by } else { 0.0 };
        c"change_psy_health" "ChangePsyHealth" => |c, by| c.body.delta_psy_health += by;
        c"change_power" "ChangePower" => |c, by| c.body.delta_power += by;
        // Only the player is ever hungry.
        c"change_satiety" "ChangeSatiety" => |c, by| if let Some(player) = &mut c.player { player.actor.satiety_change += by };
        c"change_radiation" "ChangeRadiation" => |c, by| c.body.delta_radiation += by;
        c"change_morale" "ChangeMorale" => |c, by| c.body.delta_morale += by;
    });
    functions.extend(kinds! {
        c"is_entity_alive" => is EntityAlive;
        c"is_inventory_item" => is InventoryItem;
        c"is_inventory_owner" => is InventoryOwner;
        c"is_actor" => is Actor;
        c"is_custom_monster" => is Monster;
        c"is_weapon" => is Weapon;
        c"is_outfit" => is CustomOutfit;
        c"is_helmet" => is Helmet;
        c"is_scope" => is Scope;
        c"is_silencer" => is Silencer;
        c"is_grenade_launcher" => is Launcher;
        c"is_weapon_magazined" => is Magazined;
        c"is_space_restrictor" => is Restrictor;
        c"is_stalker" => is Stalker;
        c"is_anomaly" => is CustomZone;
        c"is_monster" => is Mutant;
        c"is_trader" => is Trader;
        c"is_hud_item" => is HudItem;
        c"is_artefact" => is Artefact;
        c"is_ammo" => is Ammo;
        c"is_weapon_gl" => is WithLauncher;
        c"is_inventory_box" => is InventoryBox;
        c"cast_Actor" => cast_quiet Actor;
        c"cast_Car" => cast_quiet Car;
        c"cast_Heli" => cast_quiet Helicopter;
        c"cast_InventoryOwner" => cast_quiet InventoryOwner;
        c"cast_InventoryBox" => cast_quiet InventoryBox;
        c"cast_CustomZone" => cast_quiet CustomZone;
        c"cast_TorridZone" => cast_quiet TorridZone;
        c"cast_MosquitoBald" => cast_quiet MosquitoBald;
        c"cast_ZoneCampfire" => cast_quiet ZoneCampfire;
        c"cast_InventoryItem" => cast_quiet InventoryItem;
        c"cast_CustomOutfit" => cast_quiet CustomOutfit;
        c"cast_Helmet" => cast_quiet Helmet;
        c"cast_Artefact" => cast_quiet Artefact;
        c"cast_Ammo" => cast_quiet Ammo;
        c"cast_Weapon" => cast_quiet Weapon;
        c"cast_Knife" => cast_quiet Knife;
        c"cast_Binoculars" => cast_quiet Binoculars;
        c"cast_WeaponMagazined" => cast_quiet Magazined;
        c"cast_WeaponMagazinedWGrenade" => cast_quiet WithLauncher;
        c"cast_Missile" => cast_quiet Missile;
        c"cast_Explosive" => cast_quiet Explosive;
        c"get_projector" => cast_quiet Projector;
        c"get_campfire" => cast_quiet ZoneCampfire;
        c"get_artefact" => cast_quiet Artefact;
        c"get_physics_object" => cast_quiet PhysicObject;
        c"cast_EatableItem" => cast_item Eatable;
        c"cast_Medkit" => cast_item Medkit;
        c"cast_Antirad" => cast_item Antirad;
        c"cast_FoodItem" => cast_item Food;
        c"cast_BottleItem" => cast_item Bottle;
    });
    offer::<GameObject>(l, functions);
    let properties = conditions! {
        c"health" => "GetHealth" |c| c.health, "SetHealth" |c, to| c.health = to;
        c"psy_health" => "GetPsyHealth" |c| c.body.psy_health, "SetPsyHealth" |c, to| c.body.psy_health = to;
        c"power" => "GetPower" |c| c.body.power, "SetPower" |c, to| c.body.power = to;
        // Nobody reads the player's here, as it always was: in C++ his own function has another type than the one that is asked.
        c"satiety" => "GetSatiety" |_c| 1.0, "SetSatiety" |c, to| if let Some(player) = &mut c.player { player.actor.satiety = to };
        c"radiation" => "GetRadiation" |c| c.body.radiation, "SetRadiation" |c, to| c.body.radiation = to;
        c"morale" => "GetMorale" |c| c.body.morale, "SetMorale" |c, to| c.body.morale = to;
        c"bleeding" => "GetBleeding" |c| c.bleeding(), "ChangeBleeding" |c, to| c.heal(to);
    };
    offer_fields::<GameObject>(l, properties);
}

/// The object itself has to be there for these.
unsafe fn cast_item(g: G, kind: Kind) -> Try<As> {
    object(g).map(|o| cast(o, kind))
}

/// The class `game_object`, before anything is offered for it
///
/// # Safety
/// `l` is an open state, and `info` what C++ calls `CScriptGameObject`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_game_object(l: *mut State) {
    Whole::<GameObject>::new(c"game_object")
        .constants(&[
            // `ALife::ERelationType`
            (c"friend", 0),
            (c"neutral", 1),
            (c"enemy", 2),
            (c"dummy", -1),
            // `ScriptEntity::EActionType`
            (c"movement", 0),
            (c"watch", 1),
            (c"animation", 2),
            (c"sound", 3),
            (c"particle", 4),
            (c"object", 5),
            (c"action_type_count", 6),
            // `MovementManager::EPathType`
            (c"game_path", 0),
            (c"level_path", 1),
            (c"patrol_path", 2),
            (c"no_path", 3),
            // `ESelectionType`
            (c"alifeMovementTypeMask", 0),
            (c"alifeMovementTypeRandom", 1),
            // `EPdaMsg`
            (c"dialog_pda_msg", 0),
            (c"info_pda_msg", 1),
            (c"no_pda_msg", 2),
            // `RELATION_REGISTRY::ERelationAction`
            (c"relation_kill", 0),
            (c"relation_attack", 1),
            (c"relation_fight_help_human", 2),
            (c"relation_fight_help_monster", 4),
        ])
        .register(l, None);
}
