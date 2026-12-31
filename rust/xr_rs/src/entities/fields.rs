//! The fields of server objects. Which of them an object has, and where, says its [`Kind`]: [`super::body`]. C++ has those that it looks
//! at in `xr_rs_records.h`. What a class does with them is in this module.

use super::body::{column, place_in};
use super::brain::Brain;
use super::cast;
use super::kinds::Kind;
use crate::configs::{self, SharedStr};
use crate::crash;
use crate::engine_core::configs::{ini_destroy, Ini};
use crate::engine_core::memory;
use crate::math::Vec3;
use crate::scripts::bind::weak::Weak;
use core::ffi::{c_char, c_void, CStr};
use core::marker::PhantomData;
use core::mem::{offset_of, size_of};
use core::ptr;

/// `xr_vector`, with the memory of the engine, as C++ has some of them for itself. What an object has goes with it: [`super::body`].
#[repr(C)]
pub struct List<T> {
    begin: *mut T,
    end: *mut T,
    room: *mut T,
}

impl<T> List<T> {
    pub(crate) const fn empty() -> List<T> {
        List { begin: ptr::null_mut(), end: ptr::null_mut(), room: ptr::null_mut() }
    }

    /// For somebody who only reads it, as long as these are there
    pub(crate) fn of(all: &[T]) -> List<T> {
        let core::ops::Range { start, end } = all.as_ptr_range();
        List { begin: start.cast_mut(), end: end.cast_mut(), room: end.cast_mut() }
    }

    pub fn all(&self) -> &[T] {
        // SAFETY: the list of a living object
        unsafe {
            if self.begin == self.end {
                &[]
            } else {
                core::slice::from_raw_parts(self.begin, self.end.offset_from_unsigned(self.begin))
            }
        }
    }

    pub fn all_mut(&mut self) -> &mut [T] {
        // SAFETY: as above
        unsafe {
            if self.begin == self.end {
                &mut []
            } else {
                core::slice::from_raw_parts_mut(self.begin, self.end.offset_from_unsigned(self.begin))
            }
        }
    }
}

/// What a [`List`] may be of: plain numbers, that are 0 when they are new, and nothing to free
pub trait Listed: Copy {}
impl Listed for u8 {}
impl Listed for u16 {}
impl Listed for SharedStr {}
impl Listed for Shape {}
impl Listed for NetState {}
impl Listed for Door {}
impl Listed for Wheel {}
impl Listed for Barrel {}
impl Listed for Terrain {}

impl<T: Listed> List<T> {
    /// Makes room for so many. The new ones are empty, or 0.
    pub fn resize(&mut self, count: usize) -> &mut [T] {
        let before = self.all().len();
        // SAFETY: the memory is this list's own, and all that is not used yet is written before it counts.
        unsafe {
            let room = if self.begin.is_null() { 0 } else { self.room.offset_from_unsigned(self.begin) };
            if count > room {
                let room = count.max(room + room / 2);
                let new: *mut T = memory::alloc_raw(room * size_of::<T>()).cast();
                if new.is_null() {
                    crash::fatal("no memory for a list of a server object");
                }
                if before != 0 {
                    ptr::copy_nonoverlapping(self.begin, new, before);
                }
                if !self.begin.is_null() {
                    memory::free(self.begin.cast());
                }
                (self.begin, self.room) = (new, new.add(room));
            }
            if count > before {
                ptr::write_bytes(self.begin.add(before), 0, count - before);
            }
            self.end = self.begin.wrapping_add(count);
        }
        self.all_mut()
    }

    pub fn set(&mut self, to: &[T]) {
        self.resize(to.len()).copy_from_slice(to);
    }

    /// Nobody uses it any more.
    pub fn free(&mut self) {
        if !self.begin.is_null() {
            // SAFETY: as above
            unsafe { memory::free(self.begin.cast()) };
        }
        *self = Self::empty();
    }
}

impl List<SharedStr> {
    /// One more text at the end
    pub fn push(&mut self, text: *const c_char) {
        let count = self.all().len();
        set_text(&mut self.resize(count + 1)[count], text);
    }
}

/// `svector`: a list that lies in the object, so it has a longest length.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShortList<T, const MAX: usize> {
    items: [T; MAX],
    count: u32,
}

impl<T: Copy, const MAX: usize> ShortList<T, MAX> {
    pub const fn full(items: [T; MAX]) -> Self {
        Self { items, count: MAX as u32 }
    }

    pub fn all(&self) -> &[T] {
        &self.items[..self.count as usize]
    }

    /// As it lies there, also behind the end
    pub(crate) fn at(&self, i: usize) -> T {
        self.items[i]
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// False: it is full.
    #[must_use]
    pub fn push(&mut self, item: T) -> bool {
        let place = self.items.get_mut(self.count as usize);
        place.map(|place| *place = item).inspect(|()| self.count += 1).is_some()
    }
}

/// Puts another text there. It ends with a zero.
pub fn set_text(text: &mut SharedStr, to: *const c_char) {
    // SAFETY: a text of an object, as the caller says
    let new = if to.is_null() { SharedStr::NULL } else { configs::shared(unsafe { CStr::from_ptr(to) }.to_bytes()) };
    *text = new;
}

/// A text that belongs to the object alone
pub fn set_own_text(text: &mut *mut c_char, to: *const c_char) {
    // SAFETY: as above, and the old one was made here
    unsafe {
        let new = if to.is_null() { ptr::null_mut() } else { memory::text(CStr::from_ptr(to).to_bytes()) };
        memory::free(core::mem::replace(text, new).cast());
    }
}

pub fn drop_ini(ini: &mut *mut Ini) {
    let old = core::mem::replace(ini, ptr::null_mut());
    if !old.is_null() {
        // SAFETY: the file belongs to the object.
        unsafe { ini_destroy(old) }
    }
}

impl VisualFields {
    /// `set_visual`: the name in small letters and without the end of the file's name
    pub fn set(&mut self, name: &CStr) {
        let name = name.to_bytes();
        let mut name = name[..name.iter().rposition(|&c| c == b'.').unwrap_or(name.len())].to_ascii_lowercase();
        name.push(0);
        set_text(&mut self.visual_name, name.as_ptr().cast());
    }
}

impl ALifeTraderAbstractFields {
    /// Old versions saved the number of a character.
    pub fn set_old_character(&mut self, number: i32) {
        set_text(&mut self.specific_character, cast::old_character(number));
    }

    pub fn set_old_profile(&mut self, number: i32) {
        set_text(&mut self.character_profile, cast::old_profile(number));
    }
}

/// An object, known by the fields that all have
#[derive(Clone, Copy)]
pub struct Entity<'a> {
    object: *mut AbstractFields,
    lives: PhantomData<&'a ()>,
}

impl<'a> Entity<'a> {
    /// # Safety
    /// `object` lives that long, and nobody else works on it.
    pub unsafe fn new(object: *mut AbstractFields) -> Self {
        Self { object, lives: PhantomData }
    }

    pub fn address(&self) -> *mut AbstractFields {
        self.object
    }

    /// The fields that a class adds. Nobody may hold those of the same class at the same time.
    #[allow(clippy::mut_from_ref)]
    pub fn of<T: Fields>(&self) -> &'a mut T {
        // SAFETY: the table has the place for each kind that has this part.
        unsafe {
            let kind = Kind::ALL[(*self.object).kind as usize];
            debug_assert!(kind.is(T::KIND));
            &mut *self.object.byte_add(place_in(kind, T::COLUMN)).cast()
        }
    }

    /// The same for an object that is being made: they are all 0 or empty.
    #[allow(clippy::mut_from_ref)]
    pub fn new_fields<T: Fields>(&self) -> &'a mut T {
        let fields = self.of::<T>();
        // SAFETY: numbers, null pointers, and texts and lists that are empty, for which C++ also has zeros and nothing to free
        unsafe { ptr::write_bytes(fields, 0, 1) };
        fields
    }

    pub fn kind(&self) -> Kind {
        // SAFETY: the object lives.
        Kind::ALL[unsafe { (*self.object).kind } as usize]
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.kind().is(kind)
    }

    /// What a human thinks of weapons and equipment
    pub fn preferences(&self) -> &'a mut HumanPreferences {
        // SAFETY: a human, who has them from the start
        unsafe { Brain::of(*self) }.preferences.as_mut().expect("only people like things")
    }

    pub fn member_count(&self) -> u32 {
        assert!(self.is(Kind::ALifeOnlineOfflineGroup));
        // SAFETY: a squad
        unsafe { Brain::of(*self) }.members.len() as u32
    }
}

/// `CShapeData::shape_def`: a part of a volume
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    /// 0: a ball, 1: a box
    pub kind: u8,
    /// The middle and the radius, or the four rows of a matrix
    pub data: [[f32; 4]; 4],
}

/// `SPHNetState`: how a body lies and moves
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NetState {
    pub linear_vel: Vec3,
    pub angular_vel: Vec3,
    pub force: Vec3,
    pub torque: Vec3,
    pub position: Vec3,
    pub previous_position: Vec3,
    /// x, y, z, w
    pub quaternion: [f32; 4],
    pub previous_quaternion: [f32; 4],
    /// 0 or 1, but an update can have anything there
    pub enabled: u8,
}

/// `SPHBonesData`: how the bones of a body lie
#[repr(C)]
pub struct Bones {
    /// Which ones are visible
    pub mask: u64,
    pub root: u16,
    pub bones: List<NetState>,
    /// The box that the places are fractions of
    pub min: Vec3,
    pub max: Vec3,
}

/// `CSE_ALifeCar::SDoorState`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Door {
    pub open_state: u8,
    pub health: f32,
}

/// `CSE_ALifeCar::SWheelState`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wheel {
    pub health: f32,
}

/// `CSE_ALifeStationaryMgun::SBarrel`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Barrel {
    pub elapsed: u16,
}

/// What is saved of the brain of a human
pub struct HumanPreferences {
    pub equipment: ShortList<u8, 5>,
    pub main_weapon: ShortList<u8, 4>,
}

/// `CMovementManagerHolder`: where monsters, people and squads go while nobody sees them
#[repr(C)]
pub struct MovementFields {
    pub next_graph_id: u16,
    pub prev_graph_id: u16,
    pub going_speed: f32,
    pub current_level_going_speed: f32,
    pub cur_speed: f32,
    pub distance_from_point: f32,
    pub distance_to_point: f32,
    /// Where they may go
    pub terrains: List<Terrain>,
    /// [`super::brain`]: Rust's own. None before `init`
    pub brain: *mut Brain,
}

/// `STerrainPlace`: four kinds that a place can be of, 255 for any
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Terrain(pub ShortList<u8, 4>);
impl Terrain {
    pub(crate) fn mask(&self) -> [u8; 4] {
        self.0.items
    }
}

impl Fields for MovementFields {
    const KIND: Kind = Kind::ALifeSchedulable;
    const COLUMN: usize = column::MOVEMENT;
}

/// The fields that a class adds to those of its bases
pub trait Fields {
    const KIND: Kind;
    /// In the table of places: [`super::body`]
    const COLUMN: usize = Self::KIND as usize;
}

macro_rules! fields {
    ($($(#[$about:meta])* $fields:ident of $kind:ident, $size:literal bytes { $($(#[$what:meta])* $name:ident: $type:ty,)* })*) => {
    $(
        $(#[$about])*
        #[repr(C)]
        pub struct $fields { $($(#[$what])* pub $name: $type,)* }

        // C++ compares the same number.
        const _: () = assert!(size_of::<$fields>() == $size);

        impl Fields for $fields {
            const KIND: Kind = Kind::$kind;
        }
    )*
        /// The fields that a kind adds, with their size and what their place is a multiple of
        pub(super) const SIZES: &[(Kind, usize, usize)] = &[$((Kind::$kind, size_of::<$fields>(), align_of::<$fields>())),*];
    };
}

fields! {
    /// `CSE_Abstract`
    AbstractFields of Abstract, 200 bytes {
        /// `s_name_replace`: its own name, null if it has none
        name_replace: *mut c_char,
        kind: u8,
        script: *const *const Weak,
        net_ready: i32,
        net_processed: i32,
        /// `m_wVersion`: the layout of the packet that it comes from
        version: u16,
        script_version: u16,
        respawn_time: u16,
        id: u16,
        id_parent: u16,
        id_phantom: u16,
        owner: *mut c_void,
        /// The section that it is made from
        name: SharedStr,
        game_type: u16,
        rp: u8,
        flags: u16,
        children: List<u16>,
        position: Vec3,
        angle: Vec3,
        class_id: u64,
        script_clsid: i32,
        /// Settings of its own, as text
        ini_string: SharedStr,
        ini_file: *mut Ini,
        alife_control: bool,
        spawn_id: u16,
        spawn_flags: u32,
        client_data: List<u8>,
    }
    /// `CSE_ALifeObject`
    ALifeObjectFields of ALifeObject, 40 bytes {
        graph_id: u16,
        distance: f32,
        online: bool,
        direct_control: bool,
        node_id: u32,
        flags: u32,
        story_id: u32,
        spawn_story_id: u32,
        simulator: *mut c_void,
    }
    /// `CSE_Visual`: the model
    VisualFields of Visual, 40 bytes {
        visual_name: SharedStr,
        startup_animation: SharedStr,
        flags: u8,
    }
    /// `CSE_Temporary`
    TemporaryFields of Temporary, 4 bytes {
        node_id: u32,
    }
    /// `CSE_ALifeGraphPoint`: a place that a level can be entered at
    ALifeGraphPointFields of ALifeGraphPoint, 40 bytes {
        level_name: SharedStr,
        point_name: SharedStr,
        locations: [u8; 4],
    }
    /// `CSE_ALifeInventoryItem`: what one can carry
    ALifeInventoryItemFields of ALifeInventoryItem, 176 bytes {
        /// 1 is new, 0 is broken
        condition: f32,
        mass: f32,
        cost: u32,
        health_value: i32,
        food_value: i32,
        deterioration_value: f32,
        last_update_time: u32,
        upgrades: List<SharedStr>,
        prev_freezed: bool,
        freezed: bool,
        freeze_time: u32,
        num_items: u8,
        state: NetState,
    }
    /// `CSE_ALifeItem`
    ALifeItemFields of ALifeItem, 1 bytes {
        physics_disabled: bool,
    }
    /// `CSE_ALifeItemTorch`
    ALifeItemTorchFields of ALifeItemTorch, 3 bytes {
        active: bool,
        nightvision_active: bool,
        attached: bool,
    }
    /// `CSE_ALifeItemAmmo`: a box of rounds
    ALifeItemAmmoFields of ALifeItemAmmo, 4 bytes {
        /// How many are left
        elapsed: u16,
        box_size: u16,
    }
    /// `CSE_ALifeItemWeapon`
    ALifeItemWeaponFields of ALifeItemWeapon, 64 bytes {
        scope_status: u32,
        silencer_status: u32,
        grenade_launcher_status: u32,
        timestamp: u32,
        flags: u8,
        state: u8,
        ammo_type: u8,
        ammo_current: u16,
        /// Rounds in the magazine
        ammo_elapsed: u16,
        /// The kind of the grenades in the two high bits, how many below
        elapsed_grenades: u8,
        hit_power: f32,
        hit_type: u32,
        /// Belongs to the config
        ammo_sections: *const c_char,
        ammo_available: u32,
        /// Which of scope, silencer and grenade launcher are on it
        addon_flags: u8,
        zoom: u8,
        ef_main_weapon_type: u32,
        ef_weapon_type: u32,
    }
    /// `CSE_ALifeItemWeaponMagazined`
    ALifeItemWeaponMagazinedFields of ALifeItemWeaponMagazined, 1 bytes {
        fire_mode: u8,
    }
    /// `CSE_ALifeItemWeaponMagazinedWGL`: with a grenade launcher
    ALifeItemWeaponMagazinedWGLFields of ALifeItemWeaponMagazinedWGL, 1 bytes {
        grenade_mode: bool,
    }
    /// `CSE_ALifeItemWeaponShotGun`
    ALifeItemWeaponShotGunFields of ALifeItemWeaponShotGun, 24 bytes {
        /// Of which kind each shell in the tube is
        ammo_ids: List<u8>,
    }
    /// `CSE_ALifeItemDetector`
    ALifeItemDetectorFields of ALifeItemDetector, 4 bytes {
        ef_detector_type: u32,
    }
    /// `CSE_ALifeItemArtefact`
    ALifeItemArtefactFields of ALifeItemArtefact, 4 bytes {
        anomaly_value: f32,
    }
    /// `CSE_ALifeItemPDA`
    ALifeItemPDAFields of ALifeItemPDA, 40 bytes {
        original_owner: u16,
        specific_character: SharedStr,
        info_portion: SharedStr,
    }
    /// `CSE_ALifeItemDocument`
    ALifeItemDocumentFields of ALifeItemDocument, 16 bytes {
        doc: SharedStr,
    }
    /// `CSE_ALifeItemGrenade`
    ALifeItemGrenadeFields of ALifeItemGrenade, 4 bytes {
        ef_weapon_type: u32,
    }
    /// `CSE_ALifeItemBolt`
    ALifeItemBoltFields of ALifeItemBolt, 4 bytes {
        ef_weapon_type: u32,
    }
    /// `CSE_ALifeItemCustomOutfit`
    ALifeItemCustomOutfitFields of ALifeItemCustomOutfit, 4 bytes {
        ef_equipment_type: u32,
    }
    /// `CSE_Motion`: a path that it moves along
    MotionFields of Motion, 16 bytes {
        motion_name: SharedStr,
    }
    /// `CShapeData`, a base of `CSE_Shape`: the volume that it takes
    ShapeFields of Shape, 24 bytes {
        shapes: List<Shape>,
    }
    /// `CSE_ALifeDynamicObject`
    ALifeDynamicObjectFields of ALifeDynamicObject, 16 bytes {
        time_id: u64,
        switch_counter: u64,
    }
    /// `CSE_ALifeSpaceRestrictor`
    ALifeSpaceRestrictorFields of ALifeSpaceRestrictor, 1 bytes {
        restrictor_type: u8,
    }
    /// `CSE_ALifeLevelChanger`: where the way to another level leads
    ALifeLevelChangerFields of ALifeLevelChanger, 72 bytes {
        next_graph_id: u16,
        next_node_id: u32,
        next_position: Vec3,
        angles: Vec3,
        level_name: SharedStr,
        point_name: SharedStr,
        /// Does not ask
        silent_mode: i32,
    }
    /// `CSE_ALifeTeamBaseZone`
    ALifeTeamBaseZoneFields of ALifeTeamBaseZone, 1 bytes {
        team: u8,
    }
    /// `CSE_ALifeObjectClimable`: a ladder
    ALifeObjectClimableFields of ALifeObjectClimable, 16 bytes {
        material: SharedStr,
    }
    /// `CSE_SmartCover`. What scripts say about its loopholes is in [`super::body::Loopholes`].
    SmartCoverFields of SmartCover, 40 bytes {
        description: SharedStr,
        hold_position_time: f32,
        enter_min_enemy_distance: f32,
        exit_min_enemy_distance: f32,
        is_combat_cover: i32,
        can_fire: i32,
    }
    /// `CSE_ALifeCustomZone`
    ALifeCustomZoneFields of ALifeCustomZone, 20 bytes {
        hit_type: u32,
        owner_id: u32,
        enabled_time: u32,
        disabled_time: u32,
        start_time_shift: u32,
    }
    /// `CSE_ALifeAnomalousZone`
    ALifeAnomalousZoneFields of ALifeAnomalousZone, 24 bytes {
        best_weapon: *mut c_void,
        offline_interactive_radius: f32,
        artefact_position_offset: u32,
        artefact_spawn_count: u16,
    }
    /// `CSE_ALifeZoneVisual`
    ALifeZoneVisualFields of ALifeZoneVisual, 16 bytes {
        attack_animation: SharedStr,
    }
    /// `CSE_PHSkeleton`: a body with bones that physics moves
    PHSkeletonFields of PHSkeleton, 80 bytes {
        flags: u8,
        bones: Bones,
        /// The object that it broke off from
        source_id: u16,
    }
    /// `CSE_ALifeObjectPhysic`
    ALifeObjectPhysicFields of ALifeObjectPhysic, 144 bytes {
        joint_type: u32,
        mass: f32,
        fixed_bones: SharedStr,
        freeze_time: u32,
        num_items: u8,
        prev_freezed: bool,
        freezed: bool,
        state: NetState,
    }
    /// `CSE_ALifeObjectHangingLamp`
    ALifeObjectHangingLampFields of ALifeObjectHangingLamp, 176 bytes {
        flags: u16,
        color: u32,
        brightness: f32,
        color_animator: SharedStr,
        light_texture: SharedStr,
        range: f32,
        virtual_size: f32,
        light_ambient_bone: SharedStr,
        light_main_bone: SharedStr,
        fixed_bones: SharedStr,
        spot_cone_angle: f32,
        ambient_radius: f32,
        ambient_power: f32,
        ambient_texture: SharedStr,
        volumetric_quality: f32,
        volumetric_intensity: f32,
        volumetric_distance: f32,
        glow_texture: SharedStr,
        glow_radius: f32,
        health: f32,
    }
    /// `CSE_ALifeHelicopter`
    ALifeHelicopterFields of ALifeHelicopter, 16 bytes {
        engine_sound: SharedStr,
    }
    /// `CSE_ALifeCar`
    ALifeCarFields of ALifeCar, 56 bytes {
        doors: List<Door>,
        wheels: List<Wheel>,
        health: f32,
    }
    /// `CSE_ALifeObjectBreakable`
    ALifeObjectBreakableFields of ALifeObjectBreakable, 4 bytes {
        health: f32,
    }
    /// `CSE_ALifeStationaryMgun`
    ALifeStationaryMgunFields of ALifeStationaryMgun, 48 bytes {
        working: bool,
        enemy_dir: Vec3,
        ammo_type: u8,
        ammo_elapsed: u16,
        barrels: List<Barrel>,
    }
    /// `CSE_ALifeInventoryBox`: a box to put things into
    ALifeInventoryBoxFields of ALifeInventoryBox, 24 bytes {
        can_take: bool,
        closed: bool,
        tip_text: SharedStr,
    }
    /// `CSE_ALifeGroupAbstract`: a pack that is one object until somebody sees it
    ALifeGroupAbstractFields of ALifeGroupAbstract, 40 bytes {
        members: List<u16>,
        create_spawn_positions: bool,
        count: u16,
        next_birth_time: u64,
    }
    /// `CSE_ALifeTraderAbstract`: everyone who has money and a name. C++ has the name.
    ALifeTraderAbstractFields of ALifeTraderAbstract, 112 bytes {
        money: u32,
        max_item_mass: f32,
        flags: u32,
        community_index: i32,
        reputation: i32,
        rank: i32,
        icon_name: SharedStr,
        deadbody_can_take: bool,
        deadbody_closed: bool,
        character_profile: SharedStr,
        specific_character: SharedStr,
        /// Translated
        shown_name: SharedStr,
        own_name: SharedStr,
    }
    /// `CSE_ALifeSchedulable`
    ALifeSchedulableFields of ALifeSchedulable, 8 bytes {
        /// The round when he had his last turn
        turn: u64,
    }
    /// `CSE_ALifeCreatureAbstract`: what is alive
    ALifeCreatureAbstractFields of ALifeCreatureAbstract, 128 bytes {
        /// 0 to 1, or -1 for a dead one
        health: f32,
        killer_id: u16,
        team: u8,
        squad: u8,
        group: u8,
        morale: f32,
        accuracy: f32,
        intelligence: f32,
        timestamp: u32,
        flags: u8,
        /// Where the model faces
        model_yaw: f32,
        /// yaw, pitch, roll
        torso: [f32; 3],
        death_is_processed: bool,
        out_restrictions: List<u16>,
        in_restrictions: List<u16>,
        ef_creature_type: u32,
        ef_weapon_type: u32,
        ef_detector_type: u32,
        game_death_time: u64,
    }
    /// `CSE_ALifeMonsterAbstract`: monsters and people that go on living where nobody sees them
    ALifeMonsterAbstractFields of ALifeMonsterAbstract, 128 bytes {
        max_health: f32,
        retreat_threshold: f32,
        eye_range: f32,
        hit_power: f32,
        hit_type: u32,
        out_space_restrictors: SharedStr,
        in_space_restrictors: SharedStr,
        immunity_factors: ShortList<f32, 11>,
        smart_terrain_id: u16,
        /// 0 or 1, but a save can have anything there
        task_reached: u8,
        rank: i32,
        stay_after_death_time_interval: u64,
        group_id: u16,
    }
    /// `CSE_ALifeCreatureActor`: the player
    ALifeCreatureActorFields of ALifeCreatureActor, 1176 bytes {
        /// Walks, crouches, jumps and so on
        mstate: u16,
        accel: Vec3,
        velocity: Vec3,
        radiation: f32,
        /// The active slot
        weapon: u8,
        /// How many parts the body has: 1 for a living one, 0 if there is nothing about it
        num_items: u16,
        holder_id: u16,
        alive_state: NetState,
        bone_data_size: u8,
        /// A box, then so many bytes for each part
        dead_body: [u8; 1024],
    }
    /// `CSE_ALifeMonsterRat`
    ALifeMonsterRatFields of ALifeMonsterRat, 80 bytes {
        eye_fov: f32,
        eye_range: f32,
        min_speed: f32,
        max_speed: f32,
        attack_speed: f32,
        max_pursuit_radius: f32,
        max_home_radius: f32,
        morale_success_attack_quant: f32,
        morale_death_quant: f32,
        morale_fear_quant: f32,
        morale_restore_quant: f32,
        morale_restore_time_interval: u16,
        morale_min_value: f32,
        morale_max_value: f32,
        morale_normal_value: f32,
        hit_power: f32,
        hit_interval: u16,
        attack_distance: f32,
        attack_angle: f32,
        attack_success_probability: f32,
    }
    /// `CSE_ALifeMonsterZombie`
    ALifeMonsterZombieFields of ALifeMonsterZombie, 44 bytes {
        eye_fov: f32,
        eye_range: f32,
        min_speed: f32,
        max_speed: f32,
        attack_speed: f32,
        max_pursuit_radius: f32,
        max_home_radius: f32,
        hit_power: f32,
        hit_interval: u16,
        attack_distance: f32,
        attack_angle: f32,
    }
    /// `CSE_ALifeMonsterBase`
    ALifeMonsterBaseFields of ALifeMonsterBase, 2 bytes {
        spec_object_id: u16,
    }
    /// `CSE_ALifeHumanStalker`
    ALifeHumanStalkerFields of ALifeHumanStalker, 16 bytes {
        start_dialog: SharedStr,
    }
}

// The places of what C++ looks at are compared there too, since vectors and flags are packed there: `xr_rs_records.h`.
const _: () = {
    assert!(offset_of!(AbstractFields, game_type) == 72 && offset_of!(AbstractFields, flags) == 76 && offset_of!(AbstractFields, position) == 104);
    assert!(offset_of!(AbstractFields, angle) == 116 && offset_of!(AbstractFields, spawn_flags) == 172 && offset_of!(ALifeObjectFields, flags) == 16);
    assert!(offset_of!(ALifeInventoryItemFields, state) == 68 && offset_of!(NetState, quaternion) == 72 && offset_of!(NetState, enabled) == 104);
    assert!(size_of::<NetState>() == 108 && offset_of!(ALifeItemWeaponFields, addon_flags) == 52);
    assert!(offset_of!(ALifeLevelChangerFields, next_position) == 8 && offset_of!(ALifeLevelChangerFields, angles) == 20);
    assert!(size_of::<Shape>() == 68 && offset_of!(Shape, data) == 4);
    assert!(offset_of!(PHSkeletonFields, bones) == 8 && offset_of!(Bones, min) == 40 && offset_of!(Bones, max) == 52);
    assert!(offset_of!(ALifeObjectPhysicFields, state) == 32 && offset_of!(ALifeObjectHangingLampFields, color) == 4);
    assert!(offset_of!(ALifeStationaryMgunFields, enemy_dir) == 4 && offset_of!(ALifeTraderAbstractFields, flags) == 8);
    assert!(offset_of!(ALifeCreatureAbstractFields, torso) == 36 && offset_of!(ALifeMonsterAbstractFields, smart_terrain_id) == 104);
    assert!(offset_of!(ALifeCreatureActorFields, accel) == 4 && offset_of!(ALifeCreatureActorFields, velocity) == 16);
    assert!(offset_of!(ALifeCreatureActorFields, alive_state) == 40 && offset_of!(ALifeCreatureActorFields, dead_body) == 149);
    assert!(size_of::<Door>() == 8 && size_of::<Wheel>() == 4 && size_of::<Barrel>() == 2);
    assert!(size_of::<Terrain>() == 8 && size_of::<MovementFields>() == 56);
};
