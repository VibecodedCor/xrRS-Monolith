//! What happens to a [`Car`]: it comes and goes, somebody gets in, looks around and gets out, it is hit and explodes. `CCar`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_settings::psMouseSensVerticalK;
use super::*;
use crate::area::{self, target, RayDefs};
use crate::cdb::OPT_CULL;
use crate::collide_form::Form;
use crate::condition::read_immunities;
use crate::entities::fields::{ALifeCarFields, Entity, PHSkeletonFields, VisualFields};
use crate::game_server::events::ev;
use crate::graphics::hands::Instance;
use crate::hit::{kind::STRIKE, Blow};
use crate::items::bag::Carried;
use crate::items::explosive::flag::EXPLODED;
use crate::mutants::beast::told::face;
use crate::npc_memory::ffi::xr_rs_npc_sees;
use crate::npc_memory::mind::Mind;
use crate::npc_memory::watcher::{xr_rs_watcher_free, xr_rs_watcher_new, xr_rs_watcher_reload, xr_rs_watcher_sight};
use crate::object::Kind;
use crate::player::Player;
use crate::physics::contacts::Meeting;
use crate::physics::hands::Touch;
use crate::physics::objects::Own;
use crate::scripts::bind::offer::{New, Pointer};
use crate::scripts::calls::Function;
use crate::scripts::records::Hit;
use crate::solids::{self, pieces, skeleton, world};
use crate::vehicles::mounts::{FIRE, STOP};
use crate::vehicles::ride::{self, use_turret};
use crate::vehicles::world::{Shot, CHASES, FIRST, FREE};
use crate::weapon::gun_shot;
use crate::whole::{is, Deed, What as Happens, Whole};
use core::ffi::{c_void, CStr};

/// It is told about steps of the physics as long as it is in the world.
static STEPS: Own = Own {
    tune: |c| unsafe {
        if (*c.cast::<Car>()).drone.is_none() {
            before_step(c.cast());
        }
    },
    update: |c| unsafe {
        let c = c.cast::<Car>();
        let is_on = (*c).is_on;
        match &mut (*c).drone {
            Some(drone) => drone.fly(is_on),
            None => after_step(c, hands::step_time()),
        }
    },
    forget: |_, _| {},
};

impl Drop for Car {
    fn drop(&mut self) {
        // SAFETY: nothing if it has left the world
        unsafe {
            hands::hear_steps(&mut self.steps, false);
            xr_rs_watcher_free(self.memory);
        }
    }
}

impl Car {
    /// Whoever sits in it, if it is a player
    pub(super) fn player(&self) -> Option<Object> {
        self.rider.filter(|_| self.has_player)
    }

    fn camera(&self) -> &Camera {
        &self.cameras[self.watches as usize]
    }

    /// `Action`: something with its gun, if it has one
    pub(crate) unsafe fn act_gun(&mut self, what: u16, on: bool) {
        if let Some(gun) = &mut self.gun {
            let then = gun.act(what, on);
            pull(gun, then);
        }
    }

    /// The camera that is a part of it leads the one through which the player looks.
    fn look_with_turret(&self) {
        if self.watches == FIRST {
            self.camera().turn_to(Vec2::new(self.turret.now.y, self.turret.now.x));
        }
    }
}

/// `Initiator`: who did what it does
pub(crate) unsafe fn initiator(c: *mut Car) -> u16 {
    let me = (*c).me;
    (*c).rider.filter(|_| now(c).health > 0.0).unwrap_or(me.object).id()
}

/// Asks a function of the scripts, whose name may not be that of one.
fn script(name: &Option<CString>) -> Option<Function> {
    // SAFETY: scripts are open as long as there are objects.
    name.as_ref().and_then(|name| unsafe { Function::find(name.as_bytes()) })
}

// ---- it comes ----------------------------------------------------------------------------

/// `Load`
unsafe fn read(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    me.usual(deed);
    me.object.show_to_ai(true);
    me.with_section_of_game(deed.text(), |from| {
        let name = |key| from.ask_name(key, false).map(CStr::to_owned);
        ((*c).before_hit, (*c).before_use) = (name(c"on_before_hit"), name(c"on_before_use"));
        if let Some(hint) = from.ask_text(c"use_action_hint", false) {
            me.set_hint(Some(hint));
        }
    });
}

/// `net_Spawn`
unsafe fn appear(c: *mut Car, deed: Deed) -> bool {
    let me = (*c).me;
    if !me.usual(deed) {
        return false;
    }
    me.skeleton_comes(deed);
    let model = me.model();
    let record = me.record(deed);
    let moves = models::moves(model);
    if !moves.is_null() {
        if let Some(name) = record.of::<VisualFields>().startup_animation.c_str().filter(|name| !name.is_empty()) {
            models::play_needed(moves, name.as_ptr());
        }
        models::calculate(model, true);
    }
    me.show(true, true);
    let health = record.of::<ALifeCarFields>().health;
    crate::creatures::set_health(me.object, health);
    (*c).has_exploded = health <= 0.0;
    if !(*c).has_exploded {
        me.work(true);
    }
    look_hurt(c);

    let ini = models::settings(model);
    let config = me.config_at(ini);
    let from = |name| Section::new(&config, name);
    if has(c, c"destroyed") {
        pieces::load(me.pieces(), ini, c"destroyed", true);
    }
    if has(c, c"mounted_weapon_definition") {
        (*c).gun = Some(Gun::new(me, &from(c"mounted_weapon_definition")));
        me.work(true);
    }
    if has(c, c"visual_memory_definition") {
        xr_rs_watcher_free((*c).memory);
        (*c).memory = xr_rs_watcher_new(me.object, &*(*c).view, None);
        read_memory(c, from(c"visual_memory_definition").ask_text(c"section", true).unwrap_or_default());
    }
    models::keep_near(me.object.visual().cast(), true);

    let car = from(CAR);
    (*c).goes_by_itself = car.ask_text(c"remote_control", false).is_some_and(|text| is_true(text.to_bytes()));
    (&mut (*c).sight).load(c, &car);
    (*c).nearest = car.float_if(c"viewport_near").unwrap_or(-1.0);
    for (camera, key) in (&(*c).cameras).iter().zip([c"cam_first", c"cam_chase", c"cam_free"]) {
        if let Some(name) = from(c"camera").ask_text(key, false) {
            camera.load(name);
        }
    }
    if has(c, c"drone_definition") {
        (*c).drone = Some(Drone::new(me));
    }
    (*c).turret.appear(model, &from(c"visual_camera_definition"));
    crate::scripts::ordered::xr_rs_ordered_come(&*(*c).orders, true);
    me.show(true, true);
    true
}

/// What it remembers, if it does
unsafe fn mind<'a>(c: *mut Car) -> Option<&'a Mind> {
    (*c).memory.as_ref().map(|memory| &**xr_rs_watcher_sight(memory))
}

/// `car_memory::reload`
unsafe fn read_memory(c: *mut Car, section: &CStr) {
    let me = (*c).me;
    xr_rs_watcher_reload(&*(*c).memory, section.as_ptr());
    me.with_section_of_game(section, |from| {
        let view = &mut (*c).view;
        (view.fov, view.aspect, view.range) = (from.float(c"view_fov_deg"), from.float(c"view_aspect"), from.float(c"view_far_plane"));
    });
}

/// `SpawnInitPhysics`: its shell is made.
unsafe fn embody(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    let (model, ini) = (me.model(), models::settings(me.model()));
    assert!(!ini.is_null(), "Car has no description !!! See ActorEditor Object - UserData");
    me.read_blast(ini);
    let config = me.config_at(ini);
    let from = |name| Section::new(&config, name);
    if from(c"car_sound").ask_text(c"snd_volume", false).is_none() {
        crate::configs::log(b"! Car doesn't contain sound params");
    }
    load(c, &from(CAR));
    if has(c, c"animations") {
        (*c).pose = num::atoi(from(c"animations").text(c"driver_animation_type")) as u16;
    }

    let moves = models::moves(model);
    if !moves.is_null() {
        models::play_needed(moves, c"idle".as_ptr());
        models::calculate(model, true);
    }
    let shell = me.make_shell(false);
    hands::be_exact(shell);
    solids::apply(me.solid, (*me.object.life()).ini, false);
    solids::apply(me.solid, ini, false);
    models::calculate_anew(model);

    (*c).receiver.listen(me.solid);
    if has(c, c"air_resistance") {
        let factor = |key| from(c"air_resistance").float(key);
        hands::resist_air(shell, 0.0002 * factor(c"linear_factor"), 0.05 * factor(c"angular_factor"));
    }
    if let Some(name) = from(CAR).ask_text(c"steer", false) {
        (*c).steering_bone = models::find(model, name.as_ptr());
        models::tie(model, (*c).steering_bone, hands::LEADS, turn_steering_wheel, c.cast(), false);
    }
    (*c).has_exploded = false;
    hands::keep_speed(shell, 1.0, 1.0);
    init(c, &from(CAR));
    for line in solids::lines(ini, c"damage_items") {
        let bone = models::find(model, line.first.c_text());
        assert!(bone != NO_BONE, "Wrong bone name {}", solids::said(line.first));
        assert!(harden(c, bone, num::atof(line.second.text()) as f32), "only wheel and doors bones allowed for damage defs {}", solids::said(line.first));
    }
    if has(c, c"immunities") {
        read_immunities(&from(c"immunities"), false, &mut (*c).immunities);
    }
    me.object.as_living().reads_damage(ini, c"car_definition");
    act(c, What::Stand);
    if me.record(deed).of::<PHSkeletonFields>().flags & skeleton::flags::SAVED_DATA == 0 {
        lock_doors(c);
    }
    (*c).steps.game = c.cast();
    hands::hear_steps(&raw mut (*c).steps, true);
    hands::hit(shell, &Vec3::new(0.0, -1.0, 0.0), 0.1);
}

/// `cb_Steer`
unsafe extern "C-unwind" fn turn_steering_wheel(bone: *mut Instance) {
    let turn = (*(*bone).callback_param().cast::<Car>()).steering;
    let turned = (*(*bone).transform()).mul_43(&Matrix::rotate_z(turn));
    Instance::put(bone, &turned);
}

/// `net_Destroy`
unsafe fn vanish(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    stop_engine(c);
    if let Some(player) = (*c).player() {
        if let Some(player) = Player::of(player) {
            player.gets_out(true);
        }
    }
    if (*c).steering_bone != NO_BONE {
        models::untie(me.model(), (*c).steering_bone);
    }
    (*(*c).orders).comes(false);
    me.usual(deed);
    alight(c);
    leave(c);
    hands::hear_steps(&raw mut (*c).steps, false);
    me.skeleton_goes();
    pieces::forget(me.pieces());
    (*c).receiver.forget();
    solids::drop_shell(me.solid);
}

unsafe fn alight(c: *mut Car) {
    ((*c).rider, (*c).has_player) = (None, false);
    (*c).me.seat(None);
}

// ---- it is saved -------------------------------------------------------------------------

/// `SaveNetState`
unsafe fn save(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    me.usual(deed);
    me.skeleton_saves(deed);
    let place = stands(c);
    let packet = deed.packet();
    let mut put = || -> crate::net_packet::Result<()> {
        packet.w_vec3(place.c.into())?;
        packet.w_vec3(place.xyz().into())?;
        packet.w_u16((&(*c).doors).len() as u16)?;
        for door in &(*c).doors {
            packet.w_u8(door.state as u8)?;
            packet.w_float(door.wear.health)?;
        }
        packet.w_u16((&(*c).wheels).len() as u16)?;
        for wheel in &(*c).wheels {
            packet.w_float(wheel.wear.health)?;
        }
        packet.w_float(now(c).health)
    };
    put().expect("a car is too large for its packet");
}

/// `RestoreNetState`
pub(crate) unsafe fn restore(c: *mut Car, record: Entity) {
    let me = (*c).me;
    if record.of::<PHSkeletonFields>().flags & skeleton::flags::SAVED_DATA == 0 {
        return;
    }
    skeleton::restore(me.skeleton(), me.solid, record);
    let saved = record.of::<ALifeCarFields>();
    for (i, door) in saved.doors.all().iter().enumerate().take((&(*c).doors).len()) {
        restore_door(c, i, door.open_state, door.health);
    }
    for (i, wheel) in saved.wheels.all().iter().enumerate().take((&(*c).wheels).len()) {
        restore_part(c, Part::Wheel(i), wheel.health);
    }
}

// ---- time passes -------------------------------------------------------------------------

/// `shedule_Update`
unsafe fn think(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    me.usual(deed);
    if (*me.pieces()).is_destroyed() {
        pieces::think(me.pieces(), me.solid);
    } else {
        me.skeleton_thinks();
    }
    smoulder(c);
    if (*c).has_exploded && !(*(*c).blast.at()).explodes() && !me.object.is_enabled() {
        me.object.enable(true);
    }
}

/// `UpdateCL`
unsafe fn frame(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    me.usual(deed);
    if (*c).gun.is_some() {
        use_gun(c);
        if let (Some(gun), view) = (&(*c).gun, &mut (*c).view) {
            (view.at, view.dir, view.up) = (gun.at, gun.dir, gun.up);
        }
    }
    act(c, What::CatchUp);
    if (*c).rider.is_some() {
        return;
    }
    follow(c);
    (*(*c).orders).obeys_if_taken();
}

/// `VisualUpdate`
unsafe fn follow(c: *mut Car) {
    let me = (*c).me;
    if me.follow_shell() {
        models::calculate(me.model(), false);
    }
    if (*c).turret.turns(me.now().1) {
        (*c).look_with_turret();
    }
    if let (Some(rider), Some(sits)) = ((*c).rider.filter(|_| !(*c).goes_by_itself), &(*c).sits) {
        if hands::is_awake(shell(c)) {
            rider.set_place(stands(c).mul_43(sits));
        }
    }
    go_on(c);
}

/// `UpdateEx`: whoever sits in it has a frame.
unsafe fn ride(c: *mut Car, fov: f32) {
    follow(c);
    if (*c).player().and_then(Player::of).is_some_and(Player::is_viewed) {
        look_out(c, fov);
        (*c).camera().show((*c).nearest);
    }
}

// ---- its gun -----------------------------------------------------------------------------

unsafe fn pull(gun: &mut Gun, then: u32) {
    match then {
        FIRE => gun.trigger.work(true),
        STOP => gun.trigger.work(false),
        _ => {}
    }
}

/// `CCarWeapon::UpdateCL`
unsafe fn use_gun(c: *mut Car) {
    let me = (*c).me;
    let passed = me.now().1;
    let Some(gun) = &mut (*c).gun else { return };
    let gun: *mut Gun = &raw mut **gun;
    if !(*gun).is_on {
        return;
    }
    Gun::turn(gun, me.model(), &stands(c), passed);
    let next = (*gun).trigger.next();
    *next -= passed;
    (*gun).trigger.glow();
    pull(&mut *gun, (*gun).trigger_by_itself());
    if !(*gun).trigger.works() {
        *next = crate::math::scalar::clamp(*next, 0.0, f32::MAX);
        return;
    }
    if gun_shot(&mut *next, (*gun).trigger.pause()) {
        let owner = if (*c).rider.is_some() { 0 } else { me.object.id() };
        let number = crate::whole::everybody().random().rand_i_range(0, 30);
        let (from, dir) = ((*gun).at, (*gun).dir);
        (*gun).trigger.shoot(&Shot { from, dir, owner, has_shells: false, number });
        (*gun).trigger.play(None, &from);
        if let Some(told) = Function::find(b"_G.CCar__OnWeaponFired") {
            told.call((Pointer(face(me.object.address())),));
        }
    }
}

/// `SetParam`: it shall look at a place in the world.
pub(crate) unsafe fn aim_gun_at(c: *mut Car, place: Vec3) {
    if let Some(gun) = &mut (*c).gun {
        gun.look_at(place);
    }
}

// ---- it is hit ---------------------------------------------------------------------------

/// `Hit`
unsafe fn hit(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    let mut blow = *deed.blow();
    take_hit(c, blow.bone, blow.power, blow.kind == STRIKE);
    let of_bone = if blow.kind == STRIKE { 1.0 } else { me.object.as_living().scale(blow.bone, false).hit };
    blow.power = hit_power(blow.power, (&(*c).immunities)[blow.kind as usize], of_bone);

    let own = || Pointer(face(me.object.address()));
    let by = |blow: &Blow| face(blow.who.map_or(null_mut(), Object::address).cast_const());
    if let Some(may) = script(&(*c).before_hit) {
        let mut told = Hit::of(&blow, by(&blow));
        if !may.ask::<bool>((own(), Pointer(&raw mut told), f64::from(blow.bone))) {
            return;
        }
    }
    me.usual(Deed::hit_with(&mut blow));
    if let Some(tell) = Function::find(b"_G.CCar__OnHit") {
        let mut told = Hit::of(&blow, by(&blow));
        tell.call((own(), Pointer(by(&blow)), Pointer(&raw mut told), f64::from(blow.bone)));
    }
    be_hurt(c, true);
}

/// `PHHit`
unsafe fn be_pushed(c: *mut Car, blow: &Blow) {
    let shell = shell(c);
    if shell.is_null() || (*c).steering_bone == blow.bone {
        return;
    }
    let push = if (*c).steps.is_active() { push_by(c, blow.dir, blow.impulse) } else { Some((blow.dir, blow.impulse)) };
    if let Some((dir, strength)) = push {
        hands::take_hit(shell, &{ blow.place.0 }, &dir, strength, blow.bone, blow.kind == crate::hit::kind::EXPLOSION);
    }
}

/// `CarExplode`
pub(crate) unsafe fn explode(c: *mut Car) {
    if (*c).has_exploded {
        return;
    }
    let me = (*c).me;
    skeleton::is_not_saved(me.skeleton());
    (*c).act_gun(crate::vehicles::car_gun::IS_ON, false);
    act(c, What::LightsOff);
    (*c).has_exploded = true;
    me.blast();
    if let Some(player) = (*c).player() {
        if let Some(player) = Player::of(player) {
            player.gets_out(false);
            player.stops_walking_if_dead();
        }
    }
    pieces::destroy(me.pieces(), me.solid, me.object.id(), c"physic_destroyable_object");
    stop_engine(c);
}

// ---- somebody sits in it -----------------------------------------------------------------

/// `Use`: whether whoever does it can get in or out now. Doors that they look at open and close.
unsafe fn use_by(c: *mut Car, pos: Vec3, dir: Vec3, feet: Vec3) -> bool {
    let me = (*c).me;
    if let Some(may) = script(&(*c).before_use) {
        if !may.ask::<bool>((Pointer(face(me.object.address())), New(pos), New(dir), New(feet))) {
            return false;
        }
    }
    if (*c).goes_by_itself {
        return true;
    }
    if (*c).rider.is_none() && lets_in(c, pos, dir, feet) {
        return true;
    }
    let ray = RayDefs { start: pos, dir, range: 3.0, flags: OPT_CULL, target: target::OBJECT };
    let mut found = Vec::new();
    if let Some(form) = Form::of(me.object.shape()) {
        form.ray(&ray, &mut found);
    }
    for hit in found {
        match use_door(c, hit.element as u16, pos, dir, (*c).rider.is_some()) {
            0 => {}
            1 => break,
            _ => return false,
        }
    }
    (*c).rider.is_some() && lets_out(c, pos, dir)
}

/// `ActorObstacleCallback`: what characters do not get through stops the car too, as long as somebody sits in it.
unsafe extern "C-unwind" fn stop_at_obstacle(collide: *mut bool, _: bool, _: *mut Meeting, one: *mut c_void, other: *mut c_void) {
    *collide = *collide || hands::stops_characters(one) || hands::stops_characters(other);
}
const _: Touch = stop_at_obstacle;

/// `attach_Actor`
unsafe fn board(c: *mut Car, who: Object) -> bool {
    let me = (*c).me;
    if (*c).rider.is_some() || (*me.pieces()).is_destroyed() {
        return false;
    }
    me.seat(Some(who));
    ((*c).rider, (*c).has_player) = (Some(who), who.is(Kind::Actor));

    let model = me.model();
    let config = me.config_at(models::settings(model));
    let seat = match Section::new(&config, CAR).ask_text(c"driver_place", false) {
        Some(name) => models::find(model, name.as_ptr()),
        None => {
            who.show(false);
            models::root(model)
        }
    };
    if (*c).sits.is_none() {
        assert!(seat != NO_BONE, "[car_definition] driver_place: the model has no such bone");
        (*c).sits = Some(*models::bone_now(model, seat));
    }
    watch(c, FIRST);
    wake(c);
    hands::hear_touch(shell(c), true, stop_at_obstacle);
    me.work(true);
    let_wheels_go(c);
    if let Some(drone) = &mut (*c).drone {
        drone.let_go();
    }
    use_turret(&raw mut (*c).turret, model, shell(c), true);
    true
}

/// `detach_Actor`
unsafe fn let_out(c: *mut Car) {
    let Some(rider) = (*c).rider else { return };
    let me = (*c).me;
    rider.show(true);
    alight(c);
    hands::hear_touch(shell(c), false, stop_at_obstacle);
    act(c, What::Rest);
    me.work(false);
    if let Some(drone) = &mut (*c).drone {
        drone.let_go();
    }
    use_turret(&raw mut (*c).turret, me.model(), shell(c), false);
}

/// `OnCameraChange`: another one of its three cameras
pub(super) unsafe fn watch(c: *mut Car, camera: u32) {
    if let Some(rider) = (*c).rider {
        if camera == FIRST {
            rider.show((*c).goes_by_itself);
        } else if (*c).watches == FIRST {
            rider.show(true);
        }
    }
    if (*c).watches != camera {
        (*c).watches = camera;
        if camera == FREE {
            let camera = (*c).camera();
            camera.turn_to(Vec2::new(stands(c).xyzi().y, camera.turned().y));
        }
    }
}

/// `cam_Update`
unsafe fn look_out(c: *mut Car, fov: f32) {
    let place = stands(c);
    let view = (*c).sight.view();
    let camera = (*c).camera();
    let is_first = (*c).watches == FIRST;
    let has_bone = view.bone != NO_BONE;
    let eyes = if has_bone && is_first { (*models::bone(model(c), view.bone)).c } else { (*c).seat };
    if let Some(player) = (*c).player().filter(|_| is_first && !(has_bone && (*c).goes_by_itself)) {
        camera.turn_head(player);
    }
    camera.look(place.transform_tiny(eyes), Vec3::ZERO, if has_bone { fov / view.zoom } else { fov });
}

/// `OnMouseMove`
unsafe fn hear_mouse(c: *mut Car, [dx, dy]: [i32; 2]) {
    let me = (*c).me;
    if !me.object.is_local() {
        return;
    }
    let camera = (*c).camera();
    camera.hear(dx, dy, psMouseSensVerticalK.get());
    if let Some(gun) = (&mut (*c).gun).as_mut().filter(|gun| gun.is_on) {
        gun.look_at(ride::aim(camera.place(), camera.dir(), me.aim_range()));
    }
    if (*c).turret.is_there {
        (*c).turret.hear(&camera.mouse(dx, dy));
        if (*c).turret.at_once {
            (*c).look_with_turret();
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_car_has(c: *mut Car, orders: *const crate::scripts::ordered::Ordered) {
    (*c).orders = orders;
}

/// How fast it is, or how fast whoever gets out of it is then
pub(crate) unsafe fn velocity(c: *mut Car, is_way_out: bool) -> Vec3 {
    let shell = shell(c);
    let mut velocity = Vec3::ZERO;
    if !is_way_out {
        hands::speed(shell, &mut velocity);
    } else if !shell.is_null() && hands::is_active(shell) {
        hands::speed_at(hands::part(shell, 0), &first_way_out(c), &mut velocity);
    }
    velocity
}

/// `GetSpeed`: how fast it goes forward
pub(crate) unsafe fn speed(c: *mut Car) -> f32 {
    let mut velocity = Vec3::ZERO;
    hands::speed(shell(c), &mut velocity);
    velocity.dot(stands(c).k)
}

/// `isObjectVisible`: whether it remembers to see somebody, or nothing of the level is between them if it remembers nobody
pub(crate) unsafe fn sees(c: *mut Car, whom: Option<Object>) -> bool {
    let me = (*c).me;
    let Some(whom) = whom else {
        crate::configs::log(b"Attempt to call CCar::isObjectVisible method wihth passed NULL parameter");
        return false;
    };
    if let Some(mind) = mind(c) {
        return xr_rs_npc_sees(mind, whom.address() as usize, 0, core::ptr::null()) != 0;
    }
    let mut from = me.object.bounds_now().p;
    if let Some(gun) = &(*c).gun {
        from.y = me.object.position().y + gun.height;
    }
    let (dir, range) = ride::sight(from, whom.bounds_now().p);
    area::test(from, dir, range, target::STATIC, None, null_mut()) == 0
}

// ---- its boot ----------------------------------------------------------------------------

/// `OnEvent`: it gets a thing or gives one.
unsafe fn hear_event(c: *mut Car, deed: Deed) {
    let me = (*c).me;
    me.usual(deed);
    let kind = deed.which as u16;
    if !matches!(kind, ev::TAKE | ev::REJECT) {
        return;
    }
    let packet = deed.packet();
    let id = packet.r_u16().expect("a car is not told what it gets or gives");
    let Some(thing) = me.find(id) else { return };
    if kind == ev::REJECT {
        let goes = !packet.r_eof() && packet.r_u8().is_ok_and(|goes| goes != 0);
        thing.set_goes_soon(goes);
        (*c).bag.goes(Carried::of(thing), goes, goes);
    } else if (*c).bag.can_take(Carried::of(thing)) {
        me.hold(thing, true, false);
        (*c).bag.comes(Carried::of(thing), true, false);
    } else if thing.parent() == Some(me.object) {
        me.object.send_event(ev::REJECT, |packet| packet.w_u16(thing.id()).expect("a number is short"));
    }
}

impl Car {
    /// `CanRemoveObject`: nothing of it burns or is heard any more.
    pub(crate) unsafe fn can_vanish(c: *mut Car) -> bool {
        let blast = (*c).blast.at();
        (*blast).blast.flags & EXPLODED != 0 && !(*blast).is_heard()
    }
}

impl Whole for Car {
    const IS: u32 = is::LIVELY | is::OBSTACLE | is::WITHOUT_CELLS | is::SAVED;
    const WANTS: u32 =
        Happens::Reads.bit() | Happens::ReadsAgain.bit() | Happens::BeginsAgain.bit() | Happens::Forgets.bit() | Happens::Drawn.bit() | Happens::Dies.bit();

    unsafe fn new(me: Me) -> Car {
        let camera = |which, section| Camera::new(me, which, section);
        let cameras = [camera(FIRST, c"car_firsteye_cam"), camera(CHASES, c"car_look_cam"), camera(FREE, c"car_free_cam")];
        Car::new(me, cameras, Updated::of(&STEPS))
    }

    unsafe fn does(c: *mut Car, deed: Deed) -> bool {
        let me = (*c).me;
        match deed.what {
            Happens::Comes => return appear(c, deed),
            Happens::Body => embody(c, deed),
            Happens::Goes => vanish(c, deed),
            Happens::Frame => frame(c, deed),
            Happens::Think => think(c, deed),
            Happens::SaveState => save(c, deed),
            Happens::Event => hear_event(c, deed),
            Happens::Hit => hit(c, deed),
            Happens::Pushed => be_pushed(c, deed.blow()),
            Happens::Bumped => (*c).receiver.struck(me.solid, deed.which as u16, world::struck(deed)),
            Happens::Reads => read(c, deed),
            Happens::ReadsAgain => {
                me.usual(deed);
                if !(*c).memory.is_null() {
                    read_memory(c, deed.text());
                }
            }
            Happens::BeginsAgain => {
                me.usual(deed);
                if let Some(mind) = mind(c) {
                    mind.begin();
                }
            }
            Happens::Forgets => {
                me.usual(deed);
                if let Some(mind) = mind(c) {
                    mind.remove_object(deed.with() as usize, true);
                }
            }
            Happens::Drawn => {
                me.usual(deed);
                if let Some(gun) = &(*c).gun {
                    gun.trigger.draw();
                }
            }
            Happens::Dies => {
                me.usual(deed);
                explode(c);
            }
            Happens::Used => {
                let [pos, dir, feet] = *deed.answer::<[*const Vec3; 3]>();
                return use_by(c, *pos, *dir, *feet);
            }
            Happens::Boards => return Object::new(deed.with()).is_some_and(|who| board(c, who)),
            Happens::Alights => let_out(c),
            Happens::Ridden => ride(c, *deed.answer()),
            Happens::Mouse => hear_mouse(c, *deed.answer()),
            Happens::Steered => match deed.which & 3 {
                2 => keys::hold(c, deed.which >> 2),
                how => keys::press(c, deed.which >> 2, how == 1),
            },
            Happens::IsInside => return (*c).watches == FIRST,
            Happens::MayShoot => {}
            Happens::WayOut => *deed.answer() = first_way_out(c),
            Happens::Eyes => *deed.answer() = (*c).camera().raw(),
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Car) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }

    unsafe fn pieces(it: *mut Car) -> Option<*mut Pieces> {
        Some(&raw mut (*it).pieces)
    }
}
