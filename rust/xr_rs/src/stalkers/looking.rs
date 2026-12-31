//! What a stalker's looks ask of him and of the things around him: `CSightManager`. What he looks at, and how he turns there, is in
//! [`looks`](super::looks).

use super::aimers::{xr_rs_aimer_turn, Aimer};
use super::looks::{sort, way, Aim, Ask, CHost, Look, World};
use super::parts::Parts;
use super::world::*;
use super::smart_covers::Name;
use super::animations::Partly;
use crate::crews;
use crate::follow::leader::{xr_rs_leader_is_starting, xr_rs_leader_leads, xr_rs_leader_start};
use crate::graphics::hands as models;
use crate::graphics::skeleton::body::xr_rs_bones_bounds;
use crate::math::scalar::deg2rad;
use crate::math::Vec3;
use crate::object::{Kind, Object};
use crate::weather_config::Section;
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};

/// One time that he looks
struct Glance<'a> {
    him: &'a Parts,
    /// How his bones were turned before [`Ask::LetBonesGo`]
    partly: Cell<Partly>,
}

/// Where a bone of something is
unsafe fn bone(object: Object, name: *const c_char) -> Vec3 {
    let bones = models::bones(object.visual().cast());
    object.place().transform_tiny((*models::bone_now(bones, models::find(bones, name))).c)
}

unsafe extern "C" fn answer(ctx: *mut c_void, what: Ask, a: u64, b: u64) -> u64 {
    (*ctx.cast::<Glance>()).answer(what, a, b)
}

impl Glance<'_> {
    unsafe fn answer(&self, what: Ask, a: u64, b: u64) -> u64 {
        let him = self.him;
        let object = Object::new(a as *mut c_void).unwrap_or(him.object);
        let give = |place: Vec3| {
            (b as *mut Vec3).write(place);
            1
        };
        let target = || target(object);
        match what {
            // ---- himself ----
            Ask::IsMoved => him.leader().is_some_and(|leader| xr_rs_leader_leads(leader)).into(),
            Ask::HasMover => him.leader().is_some().into(),
            Ask::IsMoverBlending => him.leader().is_some_and(|leader| xr_rs_leader_is_starting(leader)).into(),
            Ask::IsHeld => him.is_in_vehicle().into(),
            Ask::FieldOfView => him.field_of_view().to_bits().into(),
            Ask::HasWeapon => (!him.best_weapon().is_null()).into(),
            Ask::IsArmed => (!him.active().is_null()).into(),
            Ask::CanKillEnemy => him.would_hit_enemy().into(),
            Ask::CanKillMember => him.would_hit_member().into(),

            // ---- somebody or something ----
            Ask::Kind => {
                use super::looks::kind;
                let bit = |is: bool, bit: u32| if is { bit } else { 0 };
                let is_entity = object.is(Kind::EntityAlive);
                u64::from(target_kind(object)) | u64::from(
                    bit(object.is(Kind::Actor), kind::ACTOR)
                        | bit(object.is(Kind::Stalker), kind::STALKER)
                        | bit(is_entity, kind::ENTITY)
                        | bit(is_entity && crews::is_alive(object), kind::ALIVE),
                )
            }
            Ask::Center => give(target().center),
            Ask::Measure => {
                xr_rs_bones_bounds(&*models::bones(object.visual().cast()), false);
                0
            }
            Ask::Head => give(bone(object, c"bip01_head".as_ptr())),
            Ask::FirstEye => give(target().first_eye),
            Ask::ActiveEye => give(target().active_eye),
            Ask::AimBone => match him.looks.aim_bone.get() {
                Name::NONE => 0,
                name => give(bone(object, name.text())),
            },
            Ask::IsInView => him.sees_now(object).into(),
            Ask::VisiblePoint => give(him.seen_point(object)),

            // ---- bones and chance ----
            Ask::LetBonesGo => {
                self.partly.set(him.animations.partly.get());
                him.untie();
                (self.partly.get() != Partly::No).into()
            }
            Ask::Aim => {
                him.aim(&mut *(a as *mut Aim));
                him.tie(self.partly.get());
                0
            }
            Ask::Random => {
                let [from, to] = [a, b].map(|x| f32::from_bits(x as u32));
                dice().draw(|random| random.rand_f_range(from, to)).to_bits().into()
            }
        }
    }
}

impl Parts {
    /// How far he turns his body to look at something
    pub(super) unsafe fn read_look(&self, section: &Section) {
        let angle = |key, otherwise: f32| deg2rad(section.float_if(key).unwrap_or(otherwise));
        self.looks.set_limits(angle(c"max_left_torso_angle", 90.0), angle(c"max_right_torso_angle", 60.0));
    }

    /// He looks where he looks now.
    pub(super) unsafe fn look_on(&self) {
        self.looks.set(Look::new(sort::CURRENT_DIRECTION, Vec3::ZERO, 0, false, false));
    }

    /// `remove_links`
    pub(super) unsafe fn look_forgets(&self, id: u16) {
        self.looks.forget(id, self.head.read_unaligned(), self.mind().fields());
    }

    /// As the movement of a script says
    pub(super) unsafe fn look_as_told(&self, kind: u32, at: Vec3) {
        let (kind, body) = if kind == sort::FIRE_POSITION { (sort::POSITION, true) } else { (kind, false) };
        self.looks.set(Look::new(kind, at, 0, body, false));
    }

    /// How his bones have to turn to aim at something
    unsafe fn aim(&self, aim: &mut Aim) {
        let config = crate::whole::config();
        let name = self.object.section();
        let own = Section::new(&config, name.c_str().unwrap_or_default());
        let bone = |line: &CStr| own.ask_text(line, true).unwrap_or_default().as_ptr();
        let leader = self.leader();
        let mut aimer = Aimer {
            bones: self.bones(),
            start: leader.as_deref().map_or(self.object.place(), |leader| *xr_rs_leader_start(leader)),
            motion: self.looks.motion.get().text(),
            keeps_root: aim.at_start != 0 && leader.is_some_and(|leader| xr_rs_leader_is_starting(leader)),
            spine: bone(c"bone_spin"),
            shoulder: bone(c"bone_shoulder"),
            ..Aimer::NONE
        };
        if aim.with_head != 0 {
            aimer.head = bone(c"bone_head");
        } else {
            aimer.right = bone(c"weapon_bone0");
            aimer.left = bone(c"weapon_bone2");
            let name = self.section_of(self.best_weapon());
            let weapon = Section::new(&config, name.c_str().unwrap_or_default());
            aimer.position = weapon.vec3(c"position");
            aimer.orientation = weapon.vec3(c"orientation");
            let held = self.look_at(self.best_weapon()).object.expect("a thing is an object");
            aimer.fire_point = crate::solids::scaled_point(held, weapon.vec3(c"fire_point"));
        }
        xr_rs_aimer_turn(&aimer, aim);
    }

    /// With what his looks ask for
    unsafe fn glance<T>(&self, look: impl FnOnce(World) -> T) -> T {
        let glance = Glance { him: self, partly: Cell::new(Partly::No) };
        let host = CHost {
            ctx: (&raw const glance).cast_mut().cast(),
            ask: answer,
            now: now(),
            thrown: Cell::new(0),
            body: self.body.cast(),
            head: self.head.cast(),
            form: (&raw const (*self.object.form()).place).cast(),
            eye: self.eye_place().cast(),
            own: self.object.address() as usize,
            fields: self.mind().fields(),
            fighter: self.fighter,
            journey: self.journey,
            level: self.level(),
            cell: self.cell(),
            server_ahead: 0,
        };
        look(World::new(&host))
    }

    /// `CSightManager::update`: chooses what to look at.
    pub(super) unsafe fn choose_look(&self) {
        self.glance(|w| self.looks.update(w));
    }

    /// `Exec_Look`: turns body, head and bones for one frame.
    pub(super) unsafe fn turn_gaze(&self, time_delta: f32) {
        self.glance(|w| self.looks.turn(time_delta, w));
    }

    pub(super) unsafe fn open_eyes(&self, on: bool) {
        self.glance(|w| self.looks.enable(on, w));
    }

    /// `GetDirectionAngles`: heading and pitch of the way that he goes, if he goes anywhere
    pub(super) unsafe fn way(&self) -> Option<(f32, f32)> {
        self.glance(way)
    }
}
