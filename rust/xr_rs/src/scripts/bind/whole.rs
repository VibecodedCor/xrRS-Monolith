//! Classes that are Rust's as a whole: what makes an object, its functions, fields and numbers, and what it is derived from. For a
//! script nothing tells them from a class that C++ describes with luabind's templates, and C++ gives and takes their objects as
//! before: all it says is which type they are there.

use super::call::{define, Callable, OnStack, Overload};
use super::class::{self, BaseOf, Class, Constructor, Description, Destructor, Named};
use super::object::{Object, OWNER};
use super::offer::{offer, offer_fields, Answer, Argument, Known, Shown};
use super::registry::class_of;
use super::weak::Weak;
use crate::scripts::lua::{lua, State, GLOBALS, TABLE};
use core::ffi::{c_int, c_void, CStr};
use core::marker::PhantomData;
use core::ptr::null;

/// `|x: f32, ...| T`: makes an object. It has nothing to remember, so that its type is enough to call it. `A` are its arguments.
pub trait Makes<T, A>: Copy + 'static {
    const ARITY: c_int;
    unsafe extern "C-unwind" fn fits(l: *mut State, data: *const c_void) -> c_int;
    unsafe fn made(l: *mut State) -> T;
}

macro_rules! makes {
    ($($arg:ident $at:literal),*; $arity:literal) => {
        impl<F, T, $($arg: Argument),*> Makes<T, ($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> T + Copy + 'static,
        {
            const ARITY: c_int = $arity;
            unsafe extern "C-unwind" fn fits(_l: *mut State, _: *const c_void) -> c_int {
                let steps = 0;
                $(let more = $arg::fits(_l, $at);
                if more < 0 { return -1; }
                let steps = steps + more;)*
                steps
            }
            #[allow(non_snake_case)]
            unsafe fn made(_l: *mut State) -> T {
                const { assert!(size_of::<F>() == 0) };
                $(let $arg = $arg::get(_l, $at);)*
                core::mem::zeroed::<F>()($($arg),*)
            }
        }
    };
}
// The class itself is in the first place.
makes!(; 0);
makes!(A 2; 1);
makes!(A 2, B 3; 2);
makes!(A 2, B 3, C 4; 3);
makes!(A 2, B 3, C 4, D 5; 4);
makes!(A 2, B 3, C 4, D 5, E 6; 5);
makes!(A 2, B 3, C 4, D 5, E 6, G 7; 6);

unsafe extern "C-unwind" fn make_or_refuse<T, A, E: AsRef<[u8]>, F: Makes<Result<T, E>, A>>(l: *mut State, _: *const *mut Weak) -> *mut c_void {
    match F::made(l) {
        Ok(made) => Box::into_raw(Box::new(made)).cast(),
        Err(why) => {
            lua().push(l, why.as_ref());
            drop(why);
            (lua().error)(l);
            core::ptr::null_mut()
        }
    }
}
unsafe extern "C-unwind" fn make<T, A, F: Makes<T, A>>(l: *mut State, _: *const *mut Weak) -> *mut c_void {
    Box::into_raw(Box::new(F::made(l))).cast()
}

/// The engine has made it.
unsafe extern "C-unwind" fn take<T, A, F: Makes<*mut T, A>>(l: *mut State, _: *const *mut Weak) -> *mut c_void {
    F::made(l).cast()
}

/// The engine makes it, and it gets to know its script.
unsafe extern "C-unwind" fn take_for<T, A, G: FnOnce(*mut Weak) -> *mut T, F: Makes<G, A>>(l: *mut State, me: *const *mut Weak) -> *mut c_void {
    F::made(l)(*me).cast()
}

unsafe extern "C-unwind" fn make_at<T, A, F: Makes<T, A>>(l: *mut State, room: *mut c_void) {
    room.cast::<T>().write(F::made(l));
}

unsafe extern "C-unwind" fn destroy<T>(at: *mut c_void) {
    drop(Box::from_raw(at.cast::<T>()));
}

/// Whether Lua has the objects in its own memory. The rest, and what a class of a script is derived from, are boxes.
const fn stays_in_lua<T>() -> bool {
    !core::mem::needs_drop::<T>() && size_of::<T>() <= 64 && align_of::<T>() <= 8
}

/// An object that the engine has made for Lua, which has it from now on. Its class says with [`Whole::destroyed_by`] how it goes.
pub struct Given<T>(pub *mut T);

impl<T: Known> Answer for Given<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        let class = &*class_of(l, T::type_info());
        Object::push(l, self.0.cast(), class, OWNER, class.head.destructor);
        1
    }
}

pub struct Whole<T> {
    destructor: Destructor,
    adopt: Option<Destructor>,
    name: &'static CStr,
    bases: Vec<BaseOf>,
    #[cfg(test)]
    base_names: Vec<&'static str>,
    constructors: Vec<Constructor>,
    constants: Vec<Named<c_int>>,
    functions: Vec<(&'static CStr, Vec<Overload>)>,
    fields: Vec<Shown>,
    statics: Vec<(&'static CStr, Overload)>,
    _is: PhantomData<T>,
}

impl<T: Known> Whole<T> {
    pub fn new(name: &'static CStr) -> Self {
        Self {
            destructor: destroy::<T>,
            adopt: None,
            name,
            bases: Vec::new(),
            #[cfg(test)]
            base_names: Vec::new(),
            constructors: Vec::new(),
            constants: Vec::new(),
            functions: Vec::new(),
            fields: Vec::new(),
            statics: Vec::new(),
            _is: PhantomData,
        }
    }

    /// Its base, which is registered already and lies so far behind the beginning of an object
    pub fn derived_from<B: Known>(mut self, offset: isize) -> Self {
        #[cfg(test)]
        self.base_names.push(core::any::type_name::<B>());
        self.bases.push(BaseOf { type_info: B::type_info(), offset });
        self
    }

    /// Of constructors that fit equally well the first is taken.
    pub fn made_by<A, F: Makes<T, A>>(mut self, _: F) -> Self {
        self.constructors.push(Constructor {
            arity: F::ARITY,
            wants_self: 0,
            fits: Callable { run: Some(F::fits as OnStack), data: [0; 4] },
            make: make::<T, A, F>,
            make_at: if stays_in_lua::<T>() { Some(make_at::<T, A, F>) } else { None },
            size: size_of::<T>(),
        });
        self
    }

    /// The same for a class that cannot be made of everything: `|x: f32, ...| Result<T, _>`. The script is told why.
    pub fn made_or_refused_by<A, E: AsRef<[u8]>, F: Makes<Result<T, E>, A>>(mut self, _: F) -> Self {
        self.constructors.push(Constructor {
            arity: F::ARITY,
            wants_self: 0,
            fits: Callable { run: Some(F::fits as OnStack), data: [0; 4] },
            make: make_or_refuse::<T, A, E, F>,
            make_at: None,
            size: size_of::<T>(),
        });
        self
    }

    /// For objects that only the engine can make: `|x: f32, ...| *mut T`. Such a class says too how they go.
    pub fn made_there_by<A, F: Makes<*mut T, A>>(mut self, _: F) -> Self {
        self.constructors.push(Constructor {
            arity: F::ARITY,
            wants_self: 0,
            fits: Callable { run: Some(F::fits as OnStack), data: [0; 4] },
            make: take::<T, A, F>,
            make_at: None,
            size: 0,
        });
        self
    }

    /// The same for objects that scripts derive from, whose functions the engine calls: `|x: f32, ...| move |me| *mut T`
    pub fn made_for_script_by<A, G: FnOnce(*mut Weak) -> *mut T, F: Makes<G, A>>(mut self, _: F) -> Self {
        self.constructors.push(Constructor {
            arity: F::ARITY,
            wants_self: 1,
            fits: Callable { run: Some(F::fits as OnStack), data: [0; 4] },
            make: take_for::<T, A, G, F>,
            make_at: None,
            size: 0,
        });
        self
    }

    /// What happens when the engine takes over the object of a script
    pub fn adopted_by(mut self, adopt: Option<Destructor>) -> Self {
        self.adopt = adopt;
        self
    }

    /// What the engine does with an object that Lua had and nobody needs any more
    pub fn destroyed_by(mut self, destructor: Destructor) -> Self {
        self.destructor = destructor;
        self
    }

    /// Numbers that belong to the class: `game.CTime.DateToDay`
    pub fn constants(mut self, all: &[(&'static CStr, c_int)]) -> Self {
        self.constants.extend(all.iter().map(|&(name, value)| Named { name: name.as_ptr(), value }));
        self
    }

    pub fn functions(mut self, all: Vec<(&'static CStr, Vec<Overload>)>) -> Self {
        self.functions.extend(all);
        self
    }

    /// See `fields!`
    pub fn fields(mut self, all: Vec<Shown>) -> Self {
        self.fields.extend(all);
        self
    }

    /// Functions that are called without an object
    pub fn statics(mut self, all: Vec<(&'static CStr, Overload)>) -> Self {
        self.statics.extend(all);
        self
    }

    /// Lets scripts have it, in `module` or among everything. An error jumps out only if there is no memory left.
    pub unsafe fn register(self, l: *mut State, module: Option<&CStr>) {
        #[cfg(test)]
        if l.is_null() {
            return self.tell(module);
        }
        self.show(l, module);
    }

    /// See `scripts/roll.rs`
    #[cfg(test)]
    fn tell(self, module: Option<&CStr>) {
        use crate::scripts::roll;
        // SAFETY: these are literals.
        let text = |at| unsafe { CStr::from_ptr::<'static>(at) };
        let name = module.map_or(String::new(), |m| m.to_str().unwrap().to_owned() + ".") + self.name.to_str().unwrap();
        roll::class(&name, &self.base_names, self.constructors.iter().map(|c| c.arity), self.constants.iter().map(|c| (text(c.name), c.value)));
        roll::methods(&name, &self.functions);
        roll::fields(&name, &self.fields);
        roll::statics(&name, &self.statics);
    }

    unsafe fn show(self, l: *mut State, module: Option<&CStr>) {
        let lua = lua();
        (lua.pushvalue)(l, GLOBALS);
        if let Some(module) = module {
            if lua.rawget_name(l, module.to_bytes()) != TABLE {
                lua.pop(l, 1);
                lua.push(l, module.to_bytes());
                (lua.createtable)(l, 0, 0);
                (lua.pushvalue)(l, -1);
                (lua.insert)(l, -3);
                (lua.rawset)(l, -4);
            }
        }
        (lua.pushstring)(l, self.name.as_ptr());
        let class: *mut Class = class::register(
            l,
            &Description {
                name: self.name.as_ptr(),
                type_info: T::type_info(),
                destructor: Some(self.destructor),
                adopt: self.adopt,
                bases: self.bases.as_ptr(),
                base_count: self.bases.len(),
                constructors: self.constructors.as_ptr(),
                constructor_count: self.constructors.len(),
                methods: null(),
                method_count: 0,
                getters: null(),
                getter_count: 0,
                setters: null(),
                setter_count: 0,
                constants: self.constants.as_ptr(),
                constant_count: self.constants.len(),
            },
        );
        offer::<T>(l, self.functions);
        offer_fields::<T>(l, self.fields);
        lua.kept(l, (*class).statics);
        for (name, overload) in &self.statics {
            define(l, name.as_ptr(), overload);
        }
        lua.pop(l, 1);
        (lua.settable)(l, -3);
        lua.pop(l, if module.is_some() { 2 } else { 1 });
    }
}
