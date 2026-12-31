//! Functions of scripts as the engine calls them, by a name or as a script gave them: what `luabind::functor`, `luabind::object` and
//! `CScriptCallbackEx` are for C++. For everything of the engine that is Rust.
//!
//! ```ignore
//! if let Some(told) = Function::find(b"_G.CALifeUpdateManager__on_before_change_level") {
//!     told.call((Pointer(object), 3.0_f32, Text(name)));
//! }
//! let may: bool = Function::find(b"_G.CInventory__eat").map_or(true, |f| f.ask((Pointer(item),)));
//! ```
//!
//! What can be given is what functions for scripts answer ([`Answer`]), and what comes back is what they take ([`Argument`]). An error in the
//! script ends the game. Only Lua's lack of memory jumps past a call, as it does everywhere.

use super::bind::call::call_script;
use super::bind::object::select;
use super::bind::offer::{Answer, Argument, Known, LuaFunction, Nothing, Pointer};
use super::bind::weak::Weak;
use super::engine::engine;
use super::lua::{lua, State, BOOLEAN, NIL, NO_REFERENCE, NUMBER, STRING};
use core::cell::Cell;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;

/// A value of Lua that is kept from being collected, as long as this is there (`luabind::object`). It belongs to the game's scripts as a
/// whole, not to the coroutine that gave it, which may be gone by the time the value is used.
pub struct Kept {
    l: *mut State,
    at: c_int,
}

impl Kept {
    /// Takes what is at the top of the stack.
    ///
    /// # Safety
    /// There is something on it.
    pub unsafe fn top(l: *mut State) -> Self {
        let at = lua().keep(l);
        Self { l: if super::engine::is_there() { engine().vm() } else { l }, at }
    }

    /// # Safety
    /// `i` is a place on the stack.
    pub unsafe fn of(l: *mut State, i: c_int) -> Self {
        (lua().pushvalue)(l, i);
        Self::top(l)
    }

    /// Puts it on the stack.
    ///
    /// # Safety
    /// Lua is still open, as for all below.
    pub unsafe fn push(&self) {
        lua().kept(self.l, self.at)
    }

    pub fn state(&self) -> *mut State {
        self.l
    }

    unsafe fn look<R>(&self, look: impl FnOnce(*mut State) -> R) -> R {
        self.push();
        let seen = look(self.l);
        lua().pop(self.l, 1);
        seen
    }

    pub unsafe fn kind(&self) -> c_int {
        self.look(|l| (lua().kind)(l, -1))
    }

    /// What it is worth as this, if it fits
    pub unsafe fn get<T: Argument>(&self) -> Option<T> {
        self.look(|l| (T::fits(l, -1) >= 0).then(|| T::get(l, -1)))
    }

    /// What is under `name` in it, if it is a table and has that
    pub unsafe fn field(&self, name: &[u8]) -> Option<Kept> {
        self.push();
        let is_table = (lua().kind)(self.l, -1) == super::lua::TABLE;
        let field = is_table.then(|| {
            lua().push(self.l, name);
            (lua().gettable)(self.l, -2);
            Kept::top(self.l)
        });
        lua().pop(self.l, 1);
        match field {
            Some(field) if field.kind() != NIL => Some(field),
            _ => None,
        }
    }
}

impl Clone for Kept {
    fn clone(&self) -> Self {
        // SAFETY: Lua is open as long as something of it is kept.
        unsafe {
            self.push();
            Self::top(self.l)
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: as above
        unsafe { lua().forget(self.l, self.at) }
    }
}

/// `lua_equal`, but for tables and objects whose class has an `__eq`
impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: as above
        unsafe {
            let kind = self.kind();
            kind == other.kind()
                && match kind {
                    NUMBER => self.look(|l| (lua().tonumber)(l, -1)) == other.look(|l| (lua().tonumber)(l, -1)),
                    BOOLEAN => self.look(|l| (lua().toboolean)(l, -1)) == other.look(|l| (lua().toboolean)(l, -1)),
                    STRING => self.look(|l| lua().text(l, -1).map(<[u8]>::to_vec)) == other.look(|l| lua().text(l, -1).map(<[u8]>::to_vec)),
                    _ => self.look(|l| (lua().topointer)(l, -1)) == other.look(|l| (lua().topointer)(l, -1)),
                }
        }
    }
}

impl Answer for &Kept {
    unsafe fn give(self, l: *mut State) -> c_int {
        lua().kept(l, self.at);
        1
    }
}

/// All that a call gives
pub trait Given {
    /// Puts them on the stack. How many
    unsafe fn push(self, l: *mut State) -> c_int;
}

macro_rules! given {
    ($($name:ident)*) => {
        #[allow(non_snake_case, unused_variables)]
        impl<$($name: Answer),*> Given for ($($name,)*) {
            unsafe fn push(self, l: *mut State) -> c_int {
                let ($($name,)*) = self;
                0 $(+ $name.give(l))*
            }
        }
    };
}
given!();
given!(A);
given!(A B);
given!(A B C);
given!(A B C D);
given!(A B C D E);
given!(A B C D E F);
given!(A B C D E F G);
given!(A B C D E F G H);

/// A function of a script (`luabind::functor`)
#[derive(Clone, PartialEq)]
pub struct Function(pub Kept);

/// What the engine keeps of a function it asked for by its name goes by what it wants of it.
fn kind<R>() -> u64 {
    core::any::type_name::<R>().bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

impl Function {
    /// The function that scripts call `name`, as in `_G.on_key_press` or `bind_stalker.actor_init`, if there is one. Loads its script.
    ///
    /// # Safety
    /// Scripts are open.
    pub unsafe fn find(name: &[u8]) -> Option<Self> {
        Self::find_for::<Nothing>(name)
    }

    /// The same, for those that [`ask`](Self::ask) for an `R`
    pub unsafe fn find_for<R>(name: &[u8]) -> Option<Self> {
        let engine = engine();
        engine.function(name, kind::<R>()).then(|| Self(Kept::top(engine.vm())))
    }

    /// What a script gave: a function, or its name. nil is none, and so is a name that there is not.
    ///
    /// # Safety
    /// `at` is a place on the stack.
    pub unsafe fn at(l: *mut State, at: c_int) -> Option<Self> {
        match (lua().kind)(l, at) {
            STRING => lua().text(l, at).filter(|name| !name.is_empty()).and_then(|name| Self::find(name)),
            NIL => None,
            _ => Some(Self(Kept::of(l, at))),
        }
    }

    /// Calls it, and `look` sees the answers at the top of the stack.
    pub unsafe fn with<R>(&self, given: impl Given, answers: c_int, look: impl FnOnce(*mut State) -> R) -> R {
        let l = self.0.l;
        let top = (lua().gettop)(l);
        self.0.push();
        let count = given.push(l);
        call_script(l, count, answers);
        let seen = look(l);
        (lua().settop)(l, top);
        seen
    }

    pub unsafe fn call(&self, given: impl Given) {
        self.with(given, 0, |_| ())
    }

    /// As luabind takes it: nil is 0 or false. What it cannot take ends the game there; here it is what `R` makes of it.
    pub unsafe fn ask<R: Argument>(&self, given: impl Given) -> R {
        self.with(given, 1, |l| R::get(l, -1))
    }

    /// Whatever it answers, for longer than the call
    pub unsafe fn answer(&self, given: impl Given) -> Kept {
        self.with(given, 1, |l| Kept::of(l, -1))
    }

    /// A text that it answers, copied
    pub unsafe fn text(&self, given: impl Given) -> Option<Vec<u8>> {
        self.with(given, 1, |l| lua().text(l, -1).map(<[u8]>::to_vec))
    }
}

impl LuaFunction {
    /// Calls it where it is, while the script that gave it waits.
    ///
    /// # Safety
    /// It is still on the stack.
    pub unsafe fn with<R>(self, given: impl Given, answers: c_int, look: impl FnOnce(*mut State) -> R) -> R {
        let l = self.l;
        let top = (lua().gettop)(l);
        (lua().pushvalue)(l, self.at);
        let count = given.push(l);
        call_script(l, count, answers);
        let seen = look(l);
        (lua().settop)(l, top);
        seen
    }

    pub unsafe fn call(self, given: impl Given) {
        self.with(given, 0, |_| ())
    }

    pub unsafe fn ask<R: Argument>(self, given: impl Given) -> R {
        self.with(given, 1, |l| R::get(l, -1))
    }
}

/// What a script wants called when something happens, and its object that the function belongs to, if it named one (`CScriptCallbackEx`)
#[derive(Default, Clone, PartialEq)]
pub struct Callback {
    function: Option<Function>,
    with: Option<Kept>,
}

impl Callback {
    /// What a script gave: a function at `function`, and an object at `with` unless that is 0. nil takes away what was there.
    ///
    /// # Safety
    /// Both are places on the stack.
    pub unsafe fn at(l: *mut State, function: c_int, with: c_int) -> Self {
        let some = |i| i != 0 && (lua().kind)(l, i) > NIL;
        Self { function: some(function).then(|| Function(Kept::of(l, function))), with: some(with).then(|| Kept::of(l, with)) }
    }

    pub fn is_set(&self) -> bool {
        self.function.is_some()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Puts the function on the stack and what it is told first. How much that is, and None if nothing is set. For C++, which does the rest
    ///
    /// # Safety
    /// Lua is open.
    pub unsafe fn push(&self) -> Option<(*mut State, c_int)> {
        let function = &self.function.as_ref()?.0;
        function.push();
        Some((function.l, self.with.as_ref().map_or(0, |with| with.give(function.l))))
    }

    /// The script may set or clear this callback while it runs, so it is a share that runs.
    ///
    /// # Safety
    /// `this` is one, and nobody has borrowed it.
    pub unsafe fn with<R>(this: *const Self, given: impl Given, answers: c_int, look: impl FnOnce(*mut State) -> R) -> Option<R> {
        let Self { function, with } = (*this).clone();
        let function = function?;
        Some(match &with {
            Some(with) => function.with(Behind(with, given), answers, look),
            None => function.with(given, answers, look),
        })
    }

    pub unsafe fn call(this: *const Self, given: impl Given) {
        Self::with(this, given, 0, |_| ());
    }

    /// For C++, which gives the rest itself: puts the function on the stack, and its object if it has one. How many are given with that
    pub unsafe fn begin(&self, count: &mut c_int) -> *mut State {
        let Some(function) = &self.function else { return null_mut() };
        let l = function.0.l;
        function.0.push();
        *count = self.with.as_ref().map_or(0, |with| with.give(l));
        l
    }

    /// The answer, if there is somebody to ask
    pub unsafe fn ask<R: Argument>(this: *const Self, given: impl Given) -> Option<R> {
        Self::with(this, given, 1, |l| R::get(l, -1))
    }
}

struct Behind<'a, G>(&'a Kept, G);

impl<G: Given> Given for Behind<'_, G> {
    unsafe fn push(self, l: *mut State) -> c_int {
        self.0.give(l) + self.1.push(l)
    }
}

/// Lua's state for the game's scripts, or null before they are loaded
///
/// # Safety
/// As for [`engine`]
pub unsafe fn state() -> *mut State {
    if super::engine::is_there() {
        engine().vm()
    } else {
        null_mut()
    }
}

/// What a script has made of an object of the engine whose functions scripts may replace (`luabind::wrap_base`): the engine asks here instead
/// of doing it. By a reference that does not keep the script's object alive, and by one that does once the engine has it.
pub struct Script {
    me: *mut Weak,
    kept: Cell<c_int>,
}

/// An object of which a script may have made its own
pub trait Scripted {
    fn script(&self) -> &Script;
}

impl Script {
    /// For an object that the engine makes for itself
    pub const NONE: Script = Script { me: null_mut(), kept: Cell::new(NO_REFERENCE) };

    /// # Safety
    /// `me` is what [`Whole::made_for_script_by`](super::bind::whole::Whole::made_for_script_by) gives.
    pub unsafe fn new(me: *mut Weak) -> Self {
        (*me).share();
        Self { me, kept: Cell::new(NO_REFERENCE) }
    }

    pub fn is_there(&self) -> bool {
        !self.me.is_null()
    }

    /// The engine has it from now on.
    ///
    /// # Safety
    /// As for all below: a script has made it, and its Lua is open.
    pub unsafe fn adopt(&self) {
        if let Some(me) = self.me.as_ref() {
            me.get(me.state);
            let before = self.kept.replace(lua().keep(me.state));
            lua().forget(me.state, before);
        }
    }

    /// Calls the function `name` of the script, or what the engine does itself if the script has none. An error in it ends the game.
    unsafe fn with<R>(&self, name: &CStr, given: impl Given, answers: c_int, look: impl FnOnce(*mut State) -> R) -> R {
        let l = (*self.me).state;
        let top = (lua().gettop)(l);
        (*self.me).get(l);
        // It is there as long as the engine has the object, and while a script calls it.
        (lua().pushvalue)(l, -1);
        select(l, name);
        (lua().insert)(l, -2);
        let count = given.push(l) + 1;
        call_script(l, count, answers);
        let seen = look(l);
        (lua().settop)(l, top);
        seen
    }

    pub unsafe fn call(&self, name: &CStr, given: impl Given) {
        self.with(name, given, 0, |_| ())
    }

    pub unsafe fn ask<R: Argument>(&self, name: &CStr, given: impl Given) -> R {
        self.with(name, given, 1, |l| R::get(l, -1))
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        // SAFETY: `me` is its share, and nothing is asked of a Lua that is closed.
        unsafe {
            if let Some(me) = self.me.as_ref() {
                if me.is_open() {
                    lua().forget(me.state, self.kept.get());
                }
                Weak::release(self.me);
            }
        }
    }
}

/// An object of the engine for a script, which gets back what it has made of it. Null is nil.
pub struct Theirs<T>(pub *mut T);

impl<T: Known + Scripted> Answer for Theirs<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        match self.0.as_ref().map(Scripted::script).filter(|script| script.is_there()) {
            Some(script) => (*script.me).get(l),
            None => return Pointer(self.0).give(l),
        }
        1
    }
}

/// For [`Whole::adopted_by`](super::bind::whole::Whole::adopted_by): when the engine gets one
///
/// # Safety
/// There is such an object.
pub unsafe extern "C-unwind" fn adopt<T: Scripted>(at: *mut c_void) {
    (*at.cast::<T>()).script().adopt()
}
