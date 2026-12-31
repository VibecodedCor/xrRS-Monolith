//! What Rust needs of the game while it works on the lists of [`super::life`]: whatever a script may
//! override is a virtual function of the C++ object, and is asked for here.

use super::life::Face;
use crate::math::Vec3;
use crate::navigation::game_graph::GameGraph;
use crate::navigation::ways_ffi::OwnedGame;
use core::ffi::c_void;

/// A question to an object, or something it is to do. A number that goes with it is in brackets.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Need {
    /// Should the object be deleted?
    IsRedundant,
    UsesAiMap,
    KeepsData,
    ClearData,
    /// Correct vertex and place after the object moved. No if it cannot be on this level.
    Synchronize,
    TryOnline,
    TryOffline,
    CanOnline,
    CanOffline,
    FailedOnline,
    SwitchOnline,
    SwitchOffline,
    /// 0: nothing that is updated, 1: not any more, 2: yes.
    NeedsUpdate,
    Schedule,
    /// (it may be that it is not scheduled) Without that, a script is asked if it should have been.
    Unschedule,
    /// It gets a place that the game graph does not have.
    NoSuchPlace,
    // ---- a new object ----
    /// This is the player. C++ tells the lists.
    TakeActor,
    StartLevel,
    /// Is it an item that somebody carries?
    IsCarried,
    /// It is about to be registered.
    TellBefore,
    /// There is another object with its number, which stays.
    NumberTaken,
    /// There is another object with its number in the story, which stays.
    StoryTaken,
    /// It joins the lists of terrains or squads, if it is one, and gets to know its simulator.
    SetUp,
    /// Whatever it is inside of takes it.
    AttachToParent,
    TellRegistered,
    // ---- an object that goes ----
    TellUnregistered,
    /// (as one does offline?) Whatever it is inside of lets go of it.
    DetachFromParent,
    NoSuchStory,
    /// It leaves the lists of terrains and squads.
    LeaveLists,
    /// The server's object goes.
    Destroy,
    // ---- what an object carries ----
    ChildCount,
    /// (index) The number of the object there.
    Child,
    /// (number) It carries something that does not exist.
    NoSuchChild,
    /// (number) There is something in a box that does not belong there.
    NotAnItem,
    IsItem,
    /// The client loses it, to get it anew with `EnterServer`.
    LeaveServer,
    EnterServer,
    /// It takes its number again from those that are free.
    KeepNumber,
    CanSave,
    /// (number) Takes the item that has this number.
    TakeChild,
    // ---- squads ----
    MemberCount,
    /// (index) The number of the member there, and 65536 more if only that is known yet.
    Member,
    /// A member goes online, as a part of its squad.
    AddOnline,
    RemoveOnline,
    /// (number) That one is a member now.
    AddMember,
    /// (number) The squad begins with this member and is as fast. It uses the AI map from now on.
    StartAtMember,
    /// It takes what it is to do from its terrain or a script, with where that is, and says how fast it is.
    TakeTask,
    // ---- orders ----
    /// The number of the squad that somebody is in, 65535 for none, 65536 for a thing that cannot be in one.
    Squad,
    /// (number) Is this a squad, and online?
    IsSquadOnline,
    /// The next place of a monster is the one where it is.
    StayHere,
    /// (number) Somebody is to be moved who does not exist.
    NotThere,
    // ---- a patrol path, by its address ----
    PointCount,
    /// (index) The number of the point there.
    PointAt,
    /// (point) Its place.
    PointPlace,
    /// (point) Its vertex.
    PointVertex,
    /// (point) The next questions about ways are about this one. How many ways it has.
    WayCount,
    /// (index) The point at the end of this way.
    WayTo,
    // ---- somebody on a patrol ----
    /// (upper limit) His own `randI`.
    Random,
    /// (point) He goes to this one of his path. By the address of his [`super::travel::Movement`].
    GoToPoint,
    // ---- a terrain, by its other address ----
    /// (number) Does it take this NPC?
    IsEnabled,
    /// (number) How good it is for this NPC, the bits of a float.
    Suitability,
    /// The NPC registers at the terrain that he has now.
    JoinTerrain,
    // ---- the map of the level ----
    /// (vertex) Is it one of this level?
    IsVertex,
    /// Is this point within the bounds of the AI map?
    IsPosition,
    /// (vertex) Is this point inside it?
    IsInside,
    /// (vertex to begin with) The vertex for this point.
    FindVertex,
    /// The vertex below this point. None of the level if it was not built together with the table of its places
    VertexAt,
    /// (vertex) The level does not have that.
    NoSuchVertex,
    // ---- not about an object ----
    /// The functions that rate things are asked about the offline world from now on.
    RateOffline,
    /// (template) An object is made from it.
    CreateFrom,
    // ---- saving an object ----
    /// C++ puts its packet where `Save` says. The answer is how long it is.
    SpawnPacket,
    UpdatePacket,
    // ---- a scheduled object, by its other address ----
    Update,
    // ---- a whole game: [`super::world`]. What goes with it comes by its address. ----
    /// (a text) A line for the log.
    Say,
    /// (a text) The game ends with it, as something is broken.
    Broken,
    /// `Device.dwTimeGlobal`
    Now,
    /// The loading screen shows that it goes on.
    Title,
    /// An object is deleted.
    Delete,
    /// Whatever C++ has besides the objects goes.
    Drop,
    /// The lists are empty.
    Dropped,
    /// C++ makes its part of an empty world.
    Begin,
    /// (`Call`) A function of a script, if there is one.
    CallScript,
    /// (`SpawnFile`) The templates and the map of all levels.
    LoadSpawns,
    /// All numbers for objects are free.
    FreeNumbers,
    /// (`Loaded`) An object of a save.
    MakeLoaded,
    /// The objects of a save that was made without some levels get the numbers that places have now.
    TranslateOld,
    /// (`Bytes`)
    LoadRegistries,
    SaveRegistries,
    /// A squad gets its members, by their numbers.
    SquadLoaded,
    // ---- to another level ----
    /// The client writes the state of all its objects to the server's.
    SaveClient,
    /// (a text) The game that starts next has this name.
    NameGame,
}

/// `XrRsLifeHost`
#[repr(C)]
pub struct CHost {
    pub(super) ctx: *mut c_void,
    pub(super) ask: unsafe extern "C" fn(ctx: *mut c_void, what: Need, face: Face, a: u32, point: *const Vec3, answer: *mut u32) -> bool,
    pub(super) start_timer: unsafe extern "C" fn() -> u64,
    pub(super) timer_seconds: unsafe extern "C" fn(started: u64) -> f32,
    /// The game graph, null while there is none. A new game changes it.
    pub(super) game: unsafe extern "C" fn() -> *const OwnedGame,
}

/// Something was thrown in C++, which throws it on once Rust has returned. Nothing more is done.
#[derive(Clone, Copy, Debug)]
pub struct Thrown;

pub type Result<T> = core::result::Result<T, Thrown>;

#[derive(Clone, Copy)]
pub struct Host<'a>(pub &'a CHost);

impl<'a> Host<'a> {
    fn call(self, what: Need, face: Face, a: u32, point: *const Vec3) -> Result<u32> {
        let mut answer = 0;
        // SAFETY: a host is made by C++, and the objects in the lists exist.
        let fine = unsafe { (self.0.ask)(self.0.ctx, what, face, a, point, &mut answer) };
        if fine {
            Ok(answer)
        } else {
            Err(Thrown)
        }
    }

    pub fn number(self, what: Need, face: Face, a: u32) -> Result<u32> {
        self.call(what, face, a, core::ptr::null())
    }

    pub fn is(self, what: Need, face: Face) -> Result<bool> {
        Ok(self.number(what, face, 0)? != 0)
    }

    pub fn act(self, what: Need, face: Face) -> Result<()> {
        self.number(what, face, 0).map(|_| ())
    }

    /// About the maps.
    pub fn map(self, what: Need, vertex: u32, point: &Vec3) -> Result<u32> {
        self.call(what, core::ptr::null_mut(), vertex, point)
    }

    /// The places of all levels and the ways between them. Nobody closes any of them while Rust runs.
    pub fn graph(self) -> GameGraph<'a> {
        // SAFETY: C++ has it as long as the world that it is about.
        let game: Option<&'a OwnedGame> = unsafe { (self.0.game)().as_ref() };
        game.map_or(GameGraph::NOTHING, |game| game.graph())
    }

    /// The place that a vertex of this level belongs to, and how far it is.
    pub fn place_of(self, vertex: u32) -> Option<(u16, f32)> {
        // SAFETY: as in `graph`.
        let game = unsafe { (self.0.game)().as_ref() }?;
        game.cross_table().get(vertex as usize).map(|cell| (cell.vertex_id, cell.distance))
    }

    pub fn start_timer(self) -> Timer {
        // SAFETY: a host is made by C++.
        let started = unsafe { (self.0.start_timer)() };
        Timer { started, seconds: self.0.timer_seconds }
    }
}

/// The game's own clock.
pub struct Timer {
    started: u64,
    seconds: unsafe extern "C" fn(started: u64) -> f32,
}

impl Timer {
    pub fn seconds(&self) -> f32 {
        // SAFETY: a host is made by C++.
        unsafe { (self.seconds)(self.started) }
    }
}
