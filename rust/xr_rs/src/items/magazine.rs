//! The ammunition of a weapon: its magazines, the kind it takes, reloading and unloading. From `Weapon.cpp`,
//! `WeaponMagazined.cpp`, `WeaponMagazinedWGrenade.cpp`, the shotguns, `WeaponSSRS.cpp` and `WeaponStatMgunFire.cpp`.
//!
//! What the owner carries stays in C++ and is asked through [`Supplies`]. Any answer may run a script that changes the same
//! weapon, so nothing is borrowed or remembered over a question: [`Loader`] looks at the weapon anew each time.

use crate::weapon::{back_into_box, cartridges_to_load, enough_ammo, pick_ammo, unload, Stock, Unloaded};
use core::ffi::{c_char, c_void};
use core::ptr;

/// `undefined_ammo_type`
pub const NONE: u8 = 255;

/// A box of cartridges, `CWeaponAmmo*`. Only handed back, never followed.
pub type AmmoBox = *mut c_void;

/// `SCartridgeParam`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub distance: f32,
    pub spread: f32,
    pub hit: f32,
    pub impulse: f32,
    pub armor_piercing: f32,
    pub air_resistance: f32,
    pub speed: f32,
    pub recoil: f32,
    pub pellets: i32,
    pub wear: f32,
    pub mark_size: f32,
    pub color: u8,
    pub tracer_silenced: u8,
}

/// `XrRsCartridge`. Names are those of shared strings: the same name is at the same address, for as long as the game runs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cartridge {
    pub section: *const c_char,
    pub short_name: *const c_char,
    pub numbers: Numbers,
    pub material: u16,
    pub kind: u8,
    pub one_tracer_in_five: u8,
    pub flags: u8,
}

/// `XrRsAmmo`: what C++ reads and writes directly
#[repr(C)]
pub struct Head {
    /// The box that was found last
    pub found: AmmoBox,
    /// How many cartridges are in the magazine. A saved game sets it before the cartridges are there.
    pub loaded: i32,
    pub size: i32,
    /// Of the magazine that is not in use: the launcher's, or the rifle's while the launcher is
    pub other_size: i32,
    pub kind: u8,
    /// The kind to change to with the next reload, or [`NONE`]
    pub next: u8,
    pub other_kind: u8,
    pub other_loaded: u8,
    /// Only the kind of now may be loaded
    pub locked: u8,
}

/// `XrRsAmmo` and what only Rust sees
#[repr(C)]
pub struct Ammo {
    pub head: Head,
    /// The last one is fired next.
    pub rounds: Vec<Cartridge>,
    /// One of the kind that was loaded last
    pub usual: Cartridge,
    pub other_rounds: Vec<Cartridge>,
    pub other_usual: Cartridge,
}

impl Ammo {
    pub fn new(usual: Cartridge) -> Ammo {
        Ammo {
            head: Head {
                found: ptr::null_mut(),
                loaded: -1,
                size: -1,
                other_size: 0,
                kind: 0,
                next: NONE,
                other_kind: 0,
                other_loaded: 0,
                locked: 0,
            },
            rounds: Vec::new(),
            usual,
            other_rounds: Vec::new(),
            other_usual: usual,
        }
    }

    /// `PerformSwitchGL`: the launcher under the barrel, or back
    pub fn switch(&mut self, to_launcher: bool) {
        let h = &mut self.head;
        h.size = if to_launcher { 1 } else { h.other_size };
        core::mem::swap(&mut h.kind, &mut h.other_kind);
        core::mem::swap(&mut self.usual, &mut self.other_usual);
        core::mem::swap(&mut self.rounds, &mut self.other_rounds);
        self.head.loaded = self.rounds.len() as i32;
    }

    /// The top one is gone.
    pub fn fired(&mut self) {
        self.rounds.pop();
        self.head.loaded = self.head.loaded.wrapping_sub(1);
    }

    /// `net_Spawn`: as many as a saved weapon had, of the usual kind
    pub fn fill(&mut self) {
        for _ in 0..self.head.loaded {
            self.rounds.push(self.usual);
        }
    }
}

/// What the owner has for the weapon, and what happens around it. The count of [`Stock`] is that of single cartridges.
pub trait Supplies: Stock {
    /// Looks for a box of this kind and remembers it as the one that was found: null if there is none.
    fn find_box(&mut self, kind: u32) -> AmmoBox;
    fn has_kind(&mut self, kind: u8) -> bool;
    /// `CCartridge::Load`
    fn load(&mut self, kind: u8) -> Cartridge;
    /// The same for the magazine that is not in use
    fn load_other(&mut self, kind: u8, plain: bool) -> Cartridge;
    fn weight(&mut self, section: *const c_char) -> f32;
    fn unlimited(&mut self) -> bool;
    fn has_inventory(&mut self) -> bool;
    fn in_box(&mut self, b: AmmoBox) -> u16;
    fn section(&mut self, b: AmmoBox) -> *const c_char;
    /// Takes one out of the box. What the box does not say stays as it was.
    fn take(&mut self, b: AmmoBox, one: &mut Cartridge) -> bool;
    /// An empty box goes away.
    fn throw_away(&mut self, b: AmmoBox);
    /// Of this name, and its size and what is in it
    fn box_named(&mut self, section: *const c_char) -> Option<(AmmoBox, u16, u16)>;
    fn put_back(&mut self, b: AmmoBox, count: u16);
    fn new_box(&mut self, count: u32, section: *const c_char);
    /// The rockets of a launcher are taken out.
    fn take_out_rockets(&mut self);
    /// Tells the scripts that the magazine is empty.
    fn emptied(&mut self);
    /// `UnloadMagazine` and `ReloadMagazine` of the weapon, which may do more than the functions here
    fn unload(&mut self, keep: bool);
    fn reload(&mut self);
}

/// The boxes of [`Supplies`] as something to choose from
pub(super) struct Boxes<'a, S: Supplies> {
    pub supplies: &'a mut S,
    pub found: AmmoBox,
}

impl<S: Supplies> Stock for Boxes<'_, S> {
    fn types(&self) -> u32 {
        // The engine has always counted them in one byte here.
        u32::from(self.supplies.types() as u8)
    }
    fn count(&mut self, kind: u32) -> u32 {
        self.found = self.supplies.find_box(kind);
        u32::from(!self.found.is_null())
    }
}

/// Works on a weapon that scripts may change at every question.
pub struct Loader<'a, S: Supplies> {
    ammo: *mut Ammo,
    ask: &'a mut S,
}

impl<S: Supplies> Loader<'_, S> {
    /// # Safety
    /// `ammo` must stay where it is until the loader is gone, and nobody else may hold a reference to it.
    pub unsafe fn new(ammo: *mut Ammo, ask: &mut S) -> Loader<'_, S> {
        Loader { ammo, ask }
    }

    /// Never to be kept over a question
    fn ammo(&mut self) -> &mut Ammo {
        // SAFETY: see `new`. The borrow of `self` ends before anybody is asked.
        unsafe { &mut *self.ammo }
    }

    fn change_kind(&mut self) {
        let h = &mut self.ammo().head;
        if h.next != NONE {
            h.kind = h.next;
            h.next = NONE;
        }
    }

    /// Scripts may say any number: one that is no kind of this weapon becomes the first, as when a weapon comes into the game.
    fn kind_there_is(&mut self) -> u8 {
        let kind = self.ammo().head.kind;
        if kind == 0 || self.ask.has_kind(kind) {
            return kind;
        }
        crate::configs::log(format!("! a weapon has no ammo of kind {kind}: it gets that of kind 0").as_bytes());
        self.ammo().head.kind = 0;
        0
    }

    /// One of the kind that is loaded now
    fn usual(&mut self) -> Cartridge {
        let kind = self.ammo().head.kind;
        if self.ammo().usual.kind != kind {
            let one = self.ask.load(kind);
            self.ammo().usual = one;
        }
        self.ammo().usual
    }

    /// Puts so many on top, out of the box if there is one to take from.
    fn put(&mut self, mut one: Cartridge, count: u32, limited: bool) {
        for _ in 0..count {
            if limited {
                self.take(&mut one);
            }
            let a = self.ammo();
            a.head.loaded = a.head.loaded.wrapping_add(1);
            one.kind = a.head.kind;
            a.rounds.push(one);
        }
    }

    fn left_in_box(&mut self) -> u32 {
        match self.ammo().head.found {
            b if b.is_null() => 0,
            b => self.ask.in_box(b).into(),
        }
    }

    fn throw_away_empty_box(&mut self) {
        let found = self.ammo().head.found;
        if !found.is_null() && self.ask.in_box(found) == 0 {
            self.ask.throw_away(found);
        }
    }

    /// `ReloadMagazine` of all but those on a stand: false if it did not get as far as the magazine
    pub fn reload(&mut self) -> bool {
        if self.ammo().head.locked == 0 {
            self.ammo().head.found = ptr::null_mut();
        }
        if !self.ask.has_inventory() {
            return false;
        }
        self.change_kind();
        self.ask.take_out_rockets();
        self.reload_kind()
    }

    /// `ReloadMagazine` of a gun on a stand
    pub fn reload_on_stand(&mut self) -> bool {
        if self.ammo().head.locked == 0 {
            self.ammo().head.found = ptr::null_mut();
        }
        self.reload_kind()
    }

    /// The part that all weapons have
    fn reload_kind(&mut self) -> bool {
        if !self.ask.unlimited() {
            let kind = self.ammo().head.kind;
            if !self.ask.has_kind(kind) {
                return false;
            }
            // Of the kind of now, or of any if the magazine is empty
            let only_this = self.ammo().head.locked != 0 || self.ammo().head.loaded != 0;
            let mut boxes = Boxes { supplies: &mut *self.ask, found: ptr::null_mut() };
            let picked = pick_ammo(&mut boxes, kind.into(), only_this) as u8;
            let found = boxes.found;
            let h = &mut self.ammo().head;
            h.kind = picked;
            h.found = found;
        }
        if self.ammo().head.found.is_null() && !self.ask.unlimited() {
            return false;
        }
        if self.ammo().head.locked == 0 {
            if let Some(top) = self.ammo().rounds.last().map(|one| one.section) {
                let found = self.ammo().head.found;
                if found.is_null() || self.ask.section(found) != top {
                    let unlimited = self.ask.unlimited();
                    self.ask.unload(!unlimited);
                }
            }
        }
        let one = self.usual();
        let unlimited = self.ask.unlimited();
        let in_box = if unlimited { 0 } else { self.left_in_box() };
        let h = &self.ammo().head;
        let count = cartridges_to_load(h.loaded, h.size, in_box, unlimited);
        self.put(one, count, !unlimited);
        self.throw_away_empty_box();
        if self.ammo().head.size > self.ammo().head.loaded {
            self.ammo().head.locked = 1;
            self.ask.reload();
            self.ammo().head.locked = 0;
        }
        true
    }

    /// `UnloadMagazine`: what comes out goes into boxes that are there already, and the rest into new ones.
    pub fn unload(&mut self, keep: bool, on_a_stand: bool) {
        let a = self.ammo();
        let names: Vec<_> = a.rounds.drain(..).rev().map(|one| one.section).collect();
        a.head.loaded = a.head.loaded.wrapping_sub(names.len() as i32);
        let mut kinds = vec![Unloaded::default(); names.len()];
        let count = unload(&names, &mut kinds);
        if !on_a_stand {
            self.ask.emptied();
        }
        if !keep {
            return;
        }
        if on_a_stand && !self.ask.has_inventory() {
            return;
        }
        for u in &kinds[..count] {
            // Guns on a stand can hold more than two bytes can count
            let mut left = if on_a_stand { u.count } else { u32::from(u.count as u16) };
            if self.ask.has_inventory() {
                if let Some((b, size, now)) = self.ask.box_named(u.kind) {
                    let back = back_into_box(size, now, left as u16);
                    self.ask.put_back(b, now.wrapping_add(back));
                    left = left.wrapping_sub(back.into());
                }
            }
            if left != 0 {
                self.ask.new_box(left, u.kind);
            }
        }
    }

    /// `HaveCartridgeInInventory`: may change to a kind that there is enough of.
    pub fn has(&mut self, count: u8) -> bool {
        if self.ask.unlimited() {
            return true;
        }
        if !self.ask.has_inventory() {
            return false;
        }
        let mut kind = self.ammo().head.kind.into();
        let enough = enough_ammo(self.ask, &mut kind, count.into());
        self.ammo().head.kind = kind as u8;
        enough
    }

    /// `AddCartridge` of weapons that take them one by one. Returns how many did not fit, or nothing if
    /// it did not get as far as the magazine.
    pub fn add(&mut self, count: u8) -> Option<u8> {
        self.change_kind();
        if !self.has(1) || self.ammo().head.loaded >= self.ammo().head.size {
            return None;
        }
        let kind = self.kind_there_is();
        let found = self.ask.find_box(kind.into());
        self.ammo().head.found = found;
        let one = self.usual();
        let unlimited = self.ask.unlimited();
        let in_box = if unlimited { 0 } else { self.left_in_box() };
        let fits = cartridges_to_load(0, count.into(), in_box, unlimited);
        self.put(one, fits, !unlimited);
        self.throw_away_empty_box();
        Some(count.wrapping_sub(fits as u8))
    }

    fn take(&mut self, one: &mut Cartridge) -> bool {
        let found = self.ammo().head.found;
        !found.is_null() && self.ask.take(found, one)
    }

    /// `SetAmmoElapsed`: more are of the kind of now, fewer are taken from the top.
    pub fn set_count(&mut self, count: u32) {
        self.ammo().head.loaded = count as i32;
        let count = count as usize;
        if count > self.ammo().rounds.len() {
            let kind = self.kind_there_is();
            let one = self.ask.load(kind);
            self.ammo().rounds.resize(count, one);
        } else {
            self.ammo().rounds.truncate(count);
        }
    }

    /// `SetAmmoElapsed2`
    pub fn set_other_count(&mut self, count: u8) {
        self.ammo().head.other_loaded = count;
        if usize::from(count) < self.ammo().other_rounds.len() {
            self.ammo().other_rounds.truncate(count.into());
        } else {
            self.fill_other(count.into(), false);
        }
    }

    /// Until there are so many in the magazine that is not in use. `plain`: without what the weapon adds to the cartridge
    pub fn fill_other(&mut self, count: usize, plain: bool) {
        if count > self.ammo().other_rounds.len() {
            let kind = self.ammo().head.other_kind;
            let one = self.ask.load_other(kind, plain);
            self.ammo().other_rounds.resize(count, one);
        }
    }

    /// The kinds of all cartridges come from the server, the lowest first.
    pub fn set_kind(&mut self, place: usize, kind: u8) {
        let Some(now) = self.ammo().rounds.get(place).map(|one| one.kind) else { return };
        if kind != now && self.ask.has_kind(kind) {
            let one = self.ask.load(kind);
            if let Some(place) = self.ammo().rounds.get_mut(place) {
                *place = one;
            }
        }
    }

    /// `GetMagazineWeight`
    pub fn weight(&mut self, other: bool) -> f32 {
        let (mut all, mut last, mut one) = (0.0, ptr::null(), 0.0);
        let mut i = 0;
        loop {
            let a = self.ammo();
            let Some(section) = (if other { &a.other_rounds } else { &a.rounds }).get(i).map(|r| r.section) else {
                return all;
            };
            if section != last {
                last = section;
                one = self.ask.weight(section);
            }
            all += one;
            i += 1;
        }
    }
}

impl Cartridge {
    /// Before C++ has written to it
    pub const NONE: Cartridge = Cartridge {
        section: core::ptr::null(),
        short_name: core::ptr::null(),
        numbers: Numbers {
            distance: 1.0,
            spread: 1.0,
            hit: 1.0,
            impulse: 1.0,
            armor_piercing: 0.0,
            air_resistance: 0.0,
            speed: 1.0,
            recoil: 1.0,
            pellets: 1,
            wear: 1.0,
            mark_size: 0.0,
            color: 0,
            tracer_silenced: 0,
        },
        material: u16::MAX,
        kind: 0,
        one_tracer_in_five: 0,
        flags: 0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names of the three kinds
    static NAMES: [&core::ffi::CStr; 3] = [c"a", c"b", c"c"];
    fn name(kind: u8) -> *const c_char {
        NAMES[usize::from(kind)].as_ptr()
    }
    fn cartridge(kind: u8, spread: f32) -> Cartridge {
        let numbers = Numbers {
            distance: 1.0,
            spread,
            hit: 1.0,
            impulse: 1.0,
            armor_piercing: 0.0,
            air_resistance: 0.0,
            speed: 1.0,
            recoil: 1.0,
            pellets: 1,
            wear: 1.0,
            mark_size: 0.0,
            color: 0,
            tracer_silenced: 0,
        };
        Cartridge { section: name(kind), short_name: ptr::null(), numbers, material: 0, kind, one_tracer_in_five: 0, flags: 0 }
    }

    /// Boxes of 10 each; the kind is the place, and so is the address (but for 1 more).
    struct Owner {
        ammo: *mut Ammo,
        boxes: Vec<(u8, u16)>,
        unlimited: bool,
        told: Vec<String>,
    }

    impl Owner {
        fn first(&self, kind: u32) -> usize {
            self.boxes.iter().position(|b| u32::from(b.0) == kind).map_or(0, |i| i + 1)
        }
        fn at(&mut self, b: AmmoBox) -> &mut (u8, u16) {
            &mut self.boxes[b as usize - 1]
        }
        fn work<R>(&mut self, work: impl FnOnce(&mut Loader<Owner>) -> R) -> R {
            work(&mut unsafe { Loader::new(self.ammo, self) })
        }
    }

    impl Stock for Owner {
        fn types(&self) -> u32 {
            3
        }
        fn count(&mut self, kind: u32) -> u32 {
            self.boxes.iter().filter(|b| u32::from(b.0) == kind).map(|b| u32::from(b.1)).sum()
        }
    }

    impl Supplies for Owner {
        fn find_box(&mut self, kind: u32) -> AmmoBox {
            self.first(kind) as AmmoBox
        }
        fn has_kind(&mut self, kind: u8) -> bool {
            kind < 3
        }
        fn load(&mut self, kind: u8) -> Cartridge {
            cartridge(kind, 1.0)
        }
        fn load_other(&mut self, kind: u8, plain: bool) -> Cartridge {
            cartridge(kind, if plain { 3.0 } else { 4.0 })
        }
        fn weight(&mut self, section: *const c_char) -> f32 {
            self.told.push("weight".into());
            if section == name(0) { 1.0 } else { 10.0 }
        }
        fn unlimited(&mut self) -> bool {
            self.unlimited
        }
        fn has_inventory(&mut self) -> bool {
            true
        }
        fn in_box(&mut self, b: AmmoBox) -> u16 {
            self.at(b).1
        }
        fn section(&mut self, b: AmmoBox) -> *const c_char {
            name(self.at(b).0)
        }
        fn take(&mut self, b: AmmoBox, one: &mut Cartridge) -> bool {
            let b = self.at(b);
            let any = b.1 != 0;
            if any {
                b.1 -= 1;
                *one = cartridge(b.0, 2.0);
            }
            any
        }
        fn throw_away(&mut self, b: AmmoBox) {
            self.told.push("empty box".into());
            self.at(b).0 = 9;
        }
        fn box_named(&mut self, section: *const c_char) -> Option<(AmmoBox, u16, u16)> {
            let i = self.boxes.iter().position(|b| b.0 < 3 && name(b.0) == section)?;
            Some(((i + 1) as AmmoBox, 10, self.boxes[i].1))
        }
        fn put_back(&mut self, b: AmmoBox, count: u16) {
            self.at(b).1 = count;
        }
        fn new_box(&mut self, count: u32, section: *const c_char) {
            let kind = (0..3).find(|&k| name(k) == section).unwrap();
            self.told.push(format!("{count} of {kind}"));
        }
        fn take_out_rockets(&mut self) {}
        fn emptied(&mut self) {
            self.told.push("emptied".into());
        }
        fn unload(&mut self, keep: bool) {
            self.work(|l| l.unload(keep, false));
        }
        fn reload(&mut self) {
            self.work(|l| l.reload());
        }
    }

    fn with(size: i32, boxes: &[(u8, u16)], test: impl FnOnce(&mut Owner)) {
        let mut ammo = Ammo::new(cartridge(0, 1.0));
        ammo.head.size = size;
        ammo.head.loaded = 0;
        let ammo = Box::into_raw(Box::new(ammo));
        test(&mut Owner { ammo, boxes: boxes.to_vec(), unlimited: false, told: Vec::new() });
        drop(unsafe { Box::from_raw(ammo) });
    }

    fn kinds(o: &Owner) -> Vec<u8> {
        let a = unsafe { &*o.ammo };
        assert_eq!(a.head.loaded as usize, a.rounds.len());
        a.rounds.iter().map(|one| one.kind).collect()
    }

    #[test]
    fn a_kind_that_is_none() {
        let mut ammo = Ammo::new(cartridge(0, 1.0));
        ammo.head.size = 8;
        ammo.head.loaded = 0;
        let mut o = Owner { ammo: &mut ammo, boxes: Vec::new(), unlimited: true, told: Vec::new() };
        ammo.head.kind = 7;
        assert_eq!(o.work(|l| l.add(1)), Some(0));
        assert_eq!((ammo.head.kind, ammo.head.loaded, ammo.rounds.len()), (0, 1, 1));
        ammo.head.kind = 3;
        o.work(|l| l.set_count(5));
        assert_eq!((ammo.head.kind, ammo.rounds.len(), ammo.rounds[4].section), (0, 5, name(0)));
    }

    #[test]
    fn a_second_box_is_opened_and_empty_ones_go_away() {
        with(8, &[(1, 5), (1, 2), (1, 9)], |o| {
            unsafe { (*o.ammo).head.kind = 1 };
            assert!(o.work(|l| l.reload()));
            assert_eq!(kinds(o), [1; 8]);
            assert_eq!(o.told, ["empty box", "empty box"]);
            assert_eq!(o.boxes[2].1, 8);
            let a = unsafe { &*o.ammo };
            assert_eq!((a.head.locked, a.rounds[7].numbers.spread, a.usual.numbers.spread), (0, 2.0, 1.0));
        });
    }

    #[test]
    fn another_kind_empties_the_magazine_first() {
        with(4, &[(0, 7), (2, 3)], |o| {
            o.work(|l| l.reload());
            unsafe { (*o.ammo).head.next = 2 };
            o.work(|l| l.reload());
            assert_eq!(kinds(o), [2; 3]);
            // The rest goes back into the box it came from.
            assert_eq!((o.boxes[0], unsafe { (*o.ammo).head.next }), ((0, 7), NONE));
            assert_eq!(o.told, ["emptied", "empty box"]);
        });
    }

    #[test]
    fn what_no_box_has_room_for_gets_a_new_one() {
        with(6, &[(1, 8)], |o| {
            o.unlimited = true;
            unsafe { (*o.ammo).head.kind = 1 };
            o.work(|l| l.reload());
            o.work(|l| l.unload(true, false));
            assert_eq!((kinds(o).len(), o.boxes[0].1), (0, 10));
            assert_eq!(o.told, ["emptied", "4 of 1"]);
        });
    }

    #[test]
    fn single_cartridges_go_on_with_another_kind() {
        with(3, &[(0, 1), (1, 5)], |o| {
            assert_eq!(o.work(|l| l.add(1)), Some(0));
            assert_eq!(o.work(|l| l.add(2)), Some(0));
            assert_eq!(kinds(o), [0, 1, 1]);
            assert_eq!(o.work(|l| l.add(1)), None);
            assert_eq!(o.told, ["empty box"]);
        });
    }

    #[test]
    fn the_launcher_and_back() {
        with(30, &[], |o| {
            let a = unsafe { &mut *o.ammo };
            (a.head.other_size, a.head.kind, a.head.other_kind) = (30, 1, 2);
            o.work(|l| l.set_count(4));
            o.work(|l| l.set_other_count(1));
            a.switch(true);
            assert_eq!((a.head.size, a.head.kind, a.head.other_kind), (1, 2, 1));
            assert_eq!(kinds(o), [2]);
            assert_eq!(a.rounds[0].numbers.spread, 4.0);
            a.fired();
            assert_eq!((a.rounds.len(), a.head.loaded), (0, 0));
            a.switch(false);
            assert_eq!((a.head.size, kinds(o)), (30, vec![1; 4]));
        });
    }

    #[test]
    fn counts_and_kinds_from_a_saved_game() {
        with(9, &[], |o| {
            let a = unsafe { &mut *o.ammo };
            a.head.loaded = 3;
            a.fill();
            assert_eq!(kinds(o), [0; 3]);
            for (place, kind) in [(1, 2), (2, 7), (5, 1)] {
                o.work(|l| l.set_kind(place, kind));
            }
            assert_eq!(kinds(o), [0, 2, 0]);
            assert_eq!(o.work(|l| l.weight(false)), 12.0);
            assert_eq!(o.told.len(), 3);
            o.work(|l| l.set_count(2));
            assert_eq!(kinds(o), [0, 2]);
            o.work(|l| l.fill_other(2, true));
            o.work(|l| l.fill_other(1, true));
            assert_eq!((a.other_rounds.len(), a.other_rounds[0].numbers.spread), (2, 3.0));
            o.work(|l| l.set_other_count(1));
            assert_eq!((a.other_rounds.len(), a.head.other_loaded), (1, 1));
        });
    }
}
