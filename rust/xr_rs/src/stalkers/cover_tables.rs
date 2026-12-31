//! Reads the tables in which scripts describe smart covers: `smart_covers.descriptions.<name>`, with its loopholes and the
//! ways between them. Was in `src/xrGame/smart_cover_description.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! What a table should have and has not ends the game with a text, as before; what is there too much does not count.

use super::smart_covers::{Act, Description, Name, Outline, Passage, Step};
use crate::math::Vec3;
use crate::scripts::bind::offer::{Any, Argument, ByValue, Text};
use crate::scripts::lua::{lua, State, STRING, TABLE};
use core::ffi::{c_int, CStr};

/// Reads something, or says what is wrong.
pub type Try<T> = Result<T, String>;

/// What the engine does for this, `xr_rs_cover_scripts` in `src/xrGame/cover_point.h`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Scripts {
    pub l: *mut State,
    /// Puts the table with this name at the top of the stack. False if there is none.
    pub find: unsafe extern "C-unwind" fn(name: Text) -> bool,
    /// The entry of a text in the store of shared strings
    pub keep: unsafe extern "C" fn(text: Text) -> Name,
}

fn show(text: &CStr) -> String {
    text.to_string_lossy().into_owned()
}

impl Scripts {
    /// The place of what `read` leaves at the top is given back, whatever it says.
    unsafe fn at_top<T>(&self, read: impl FnOnce(c_int) -> Try<T>) -> Try<T> {
        let at = (lua().gettop)(self.l);
        let what = read(at);
        (lua().settop)(self.l, at - 1);
        what
    }

    /// What is in a table under a name
    unsafe fn part<T>(&self, table: c_int, name: &CStr, read: impl FnOnce(c_int) -> Try<T>) -> Try<T> {
        lua().push(self.l, name.to_bytes());
        (lua().gettable)(self.l, table);
        self.at_top(|at| read(at).map_err(|why| format!("{}: {why}", show(name))))
    }

    /// The same, for what is a number, a text and so on
    unsafe fn value<T: Argument>(&self, table: c_int, name: &CStr) -> Try<T> {
        self.part(table, name, |at| if T::fits(self.l, at) < 0 { Err("is missing or something else".into()) } else { Ok(T::get(self.l, at)) })
    }

    unsafe fn kept(&self, table: c_int, name: &CStr) -> Try<Name> {
        // As long as it is on the stack
        self.part(table, name, |at| self.keep_at(at))
    }

    /// The world outside of a cover has no name.
    unsafe fn stop(&self, table: c_int, name: &CStr) -> Try<Name> {
        self.part(table, name, |at| if Text::fits(self.l, at) >= 0 && Text::get(self.l, at).bytes().is_empty() { Ok(Name::NONE) } else { self.keep_at(at) })
    }

    unsafe fn keep_at(&self, at: c_int) -> Try<Name> {
        if Text::fits(self.l, at) < 0 { Err("is no text".into()) } else { Ok((self.keep)(Text::get(self.l, at))) }
    }

    /// Everything in a table: where its key and where it is itself.
    unsafe fn each(&self, table: c_int, mut take: impl FnMut(c_int, c_int) -> Try<()>) -> Try<()> {
        let (l, lua) = (self.l, lua());
        if (lua.kind)(l, table) != TABLE || (lua.checkstack)(l, 8) == 0 {
            return Err("is no table".into());
        }
        (lua.pushnil)(l);
        while (lua.next)(l, table) != 0 {
            let at = (lua.gettop)(l);
            take(at - 1, at)?;
            (lua.settop)(l, at - 1);
        }
        Ok(())
    }

    /// The tables in a table. Anything else does not count.
    unsafe fn tables(&self, table: c_int, mut take: impl FnMut(c_int, c_int) -> Try<()>) -> Try<()> {
        self.each(table, |key, at| if (lua().kind)(self.l, at) == TABLE { take(key, at) } else { Ok(()) })
    }

    /// The texts in a table
    unsafe fn animations(&self, table: c_int) -> Try<Vec<Name>> {
        let mut all = Vec::new();
        self.each(table, |_, at| {
            if (lua().kind)(self.l, at) == STRING {
                all.push(self.keep_at(at)?);
            }
            Ok(())
        })?;
        Ok(all)
    }

    /// What one can do at a loophole
    unsafe fn act(&self, name: c_int, table: c_int) -> Try<Act> {
        let mut shows = Vec::new();
        self.part(table, c"animations", |at| {
            self.tables(at, |name, list| {
                shows.push((self.keep_at(name)?, self.animations(list)?));
                Ok(())
            })
        })?;
        Ok((self.keep_at(name)?, shows))
    }

    unsafe fn loophole(&self, to: &mut Description, table: c_int) -> Try<()> {
        let name = self.kept(table, c"id")?;
        // Has to be there, but only the acts say so
        self.value::<bool>(table, c"usable")?;
        let place = |name| unsafe { self.value::<ByValue<Vec3>>(table, name) }.map(|it| it.0);
        let wrong = to.add_loophole(&Outline {
            name,
            place: place(c"fov_position")?,
            direction: place(c"fov_direction")?,
            danger_direction: place(c"danger_fov_direction")?,
            enter_direction: place(c"enter_direction")?,
        });
        for (i, direction) in ["fov", "danger fov", "enter"].iter().enumerate() {
            if wrong & 1 << i != 0 {
                let of = self.part(table, c"id", |at| Ok(String::from_utf8_lossy(Text::get(self.l, at).bytes()).into_owned()))?;
                crate::configs::log(format!("! {direction} direction for loophole {of} is setup incorrectly").as_bytes());
            }
        }

        self.part(table, c"actions", |at| {
            self.tables(at, |name, act| {
                to.add_act(self.act(name, act)?);
                Ok(())
            })
        })?;
        if !to.is_usable() {
            return Ok(());
        }
        self.part(table, c"transitions", |at| {
            self.each(at, |_, change| {
                let (from, act) = (self.stop(change, c"action_from")?, self.stop(change, c"action_to")?);
                let animations = self.part(change, c"animations", |at| self.animations(at))?;
                to.add_change(from, act, self.value(change, c"weight")?, animations);
                Ok(())
            })
        })?;
        to.set_sight(self.value(table, c"fov")?, self.value(table, c"danger_fov")?, self.value(table, c"range")?);
        Ok(())
    }

    /// One way from a loophole to another
    unsafe fn passage(&self, table: c_int) -> Try<Passage> {
        let (condition, about) = (self.kept(table, c"precondition_functor")?, self.kept(table, c"precondition_params")?);
        let mut steps = Vec::new();
        self.part(table, c"actions", |at| {
            self.each(at, |_, step| {
                steps.push(Step {
                    place: self.value::<ByValue<Vec3>>(step, c"position")?.0,
                    animation: self.kept(step, c"animation")?,
                    is_animated: (self.stop(step, c"animation")? != Name::NONE).into(),
                    body: self.value::<i32>(step, c"body_state")? as u32,
                    movement: self.value::<i32>(step, c"movement_type")? as u32,
                });
                Ok(())
            })
        })?;
        Ok(Passage { condition, about, steps })
    }

    unsafe fn way(&self, to: &mut Description, table: c_int) -> Try<()> {
        let (from, loophole) = (self.stop(table, c"vertex0")?, self.stop(table, c"vertex1")?);
        let passages = to.add_way(from, loophole, self.value(table, c"weight")?);
        self.part(table, c"actions", |at| {
            self.each(at, |_, passage| {
                passages.push(Box::new(self.passage(passage)?));
                Ok(())
            })
        })
    }

    /// The tables in `smart_covers.descriptions.<name>.<part>`
    unsafe fn part_of(&self, name: &CStr, part: &str, mut take: impl FnMut(c_int) -> Try<()>) -> Try<()> {
        let table = [b"smart_covers.descriptions.", name.to_bytes(), b".", part.as_bytes(), b"\0"].concat();
        if !(self.find)(Text(table.as_ptr().cast())) {
            return Err(format!("{part}: there is no such table"));
        }
        self.at_top(|at| self.tables(at, |_, table| take(table))).map_err(|why| format!("{part}: {why}"))
    }

    /// Reads a description. Without scripts that is not possible.
    ///
    /// # Safety
    /// This is what the engine has now.
    pub unsafe fn description(&self, name: &CStr) -> Try<Description> {
        let mut new = Description::new((self.keep)(Text(name.as_ptr())));
        self.part_of(name, "loopholes", |table| self.loophole(&mut new, table))?;
        self.part_of(name, "transitions", |table| self.way(&mut new, table))?;
        new.open_doors();
        Ok(new)
    }

    /// The names in a table of a server object for which it says true
    ///
    /// # Safety
    /// As above. `table` is a place on the stack.
    pub unsafe fn names(&self, table: Any) -> Try<Vec<Name>> {
        let mut all = Vec::new();
        self.each(table.at, |key, at| {
            let name = self.keep_at(key)?;
            if bool::fits(self.l, at) < 0 {
                return Err("is not true or false".into());
            }
            if bool::get(self.l, at) {
                all.push(name);
            }
            Ok(())
        })?;
        Ok(all)
    }
}
