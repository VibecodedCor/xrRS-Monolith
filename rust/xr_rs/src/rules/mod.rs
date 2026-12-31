//! Rules of the game: who likes whom ([`relations`]), what things cost ([`trade`]), what fits
//! into an inventory ([`inventory`]), what NPCs do with items ([`npc_items`]), whom they fight
//! ([`enemies`], [`squad`]), what they fear ([`dangers`]) and say ([`voices`]), how they use smart
//! covers ([`smart_covers`]), where stalkers look
//! ([`sight`]) and how they aim ([`aim`]), what they know about the world ([`world`]) and what they
//! can do about it ([`plans`]), what they do then ([`stalker`]) and with what is in their hands
//! ([`handler`]), which animations they play ([`stanim`]), how they rate each other ([`ratings`]), go
//! around things ([`avoid`]) and turn their heads ([`stalker_bones`]), what everybody alive has in common ([`living`]), what scripts order them to do
//! ([`orders`]) and what the server does with the objects of A-Life on the level ([`server`]), from
//! `src/xrGame`.
//!
//! Also what pushes monsters about ([`urges`]), who leads a group
//! ([`groups`]), and what NPCs keep to until they choose
//! again ([`choices`]).
//!
//! And how pictures and frames of the interface are drawn ([`pictures`]).
//!
//! The people, the items, the registries and the scripts stay in C++. The code here decides, and
//! asks for what it needs and for what is to be done through a [`Game`] while it runs. What it
//! asks, and in which order, is the same as in the C++, because scripts take part in some answers
//! and check mode compares the questions.

pub mod aim;
pub mod arrival;
pub mod avoid;
pub mod choices;
pub mod dangers;
pub mod enemies;
pub mod ffi;
pub mod groups;
pub mod handler;
pub mod inventory;
pub mod living;
pub mod npc_ffi;
pub mod npc_items;
pub mod orders;
pub mod pictures;
pub mod plans;
pub mod ratings;
pub mod relations;
pub mod sight;
pub mod smart_covers;
pub mod squad;
pub mod stalker;
pub mod stalker_bones;
pub mod stalker_calm;
pub mod stalker_fight;
pub mod stanim;
pub mod trade;
pub mod urges;
pub mod voices;
pub mod world;

use core::ffi::c_void;
use core::marker::PhantomData;

/// The numbers of the questions, which C++ has in the same order.
pub trait Question: Copy {
    fn number(self) -> u32;
    /// The question with a number from [`number`](Self::number).
    ///
    /// # Safety
    /// There is one.
    unsafe fn of_number(number: u32) -> Self;
}

/// Defines what a piece asks of the game.
macro_rules! questions {
    ($(#[$doc:meta])* pub enum $name:ident { $($(#[$what:meta])* $question:ident,)* }) => {
        $(#[$doc])*
        #[repr(u32)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name { $($(#[$what])* $question,)* }
        impl $crate::rules::Question for $name {
            fn number(self) -> u32 {
                self as u32
            }
            unsafe fn of_number(number: u32) -> Self {
                core::mem::transmute(number)
            }
        }
    };
}
pub(crate) use questions;

/// The game that answers the questions `A`. Two numbers go with each, and one comes back.
///
/// If something goes wrong in the game while it answers, it answers 0 from then on, so every loop
/// has to end with that.
///
/// It calls the function of C++ directly, because the rules ask very often.
pub struct Game<'a, A> {
    ctx: *mut c_void,
    ask: AskFn,
    lives: PhantomData<(&'a (), fn(A))>,
}

/// `xr_rs_rules::Host::ask`: the context, the question and its two numbers.
pub(crate) type AskFn = unsafe extern "C-unwind" fn(ctx: *mut c_void, what: u32, a: u32, b: u32) -> u32;

/// A function as the game, for tests and for rules that ask on behalf of others.
#[allow(non_snake_case)]
pub fn Game<A: Question, F: Fn(A, u32, u32) -> u32>(answer: &F) -> Game<'_, A> {
    /// SAFETY: `ctx` is the function that [`Game`] got, and `what` the number of one of the questions.
    unsafe extern "C-unwind" fn ask<A: Question, F: Fn(A, u32, u32) -> u32>(ctx: *mut c_void, what: u32, a: u32, b: u32) -> u32 {
        (*ctx.cast::<F>())(A::of_number(what), a, b)
    }
    Game { ctx: (answer as *const F).cast_mut().cast(), ask: ask::<A, F>, lives: PhantomData }
}

impl<A> Clone for Game<'_, A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for Game<'_, A> {}

impl<A: Question> Game<'_, A> {
    /// # Safety
    /// `ask` may be called with `ctx` and any of the questions as long as this lives.
    pub(crate) unsafe fn of_host(ctx: *mut c_void, ask: AskFn) -> Self {
        Game { ctx, ask, lives: PhantomData }
    }

    pub(crate) fn number(self, what: A) -> u32 {
        self.number_of(what, 0)
    }

    pub(crate) fn number_of(self, what: A, a: u32) -> u32 {
        self.ask(what, a, 0)
    }

    pub(crate) fn is(self, what: A) -> bool {
        self.number(what) != 0
    }

    pub(crate) fn of(self, what: A, a: u32) -> bool {
        self.number_of(what, a) != 0
    }

    pub(crate) fn float(self, what: A) -> f32 {
        f32::from_bits(self.number(what))
    }

    pub(crate) fn ask(self, what: A, a: u32, b: u32) -> u32 {
        // SAFETY: whoever made this promised it.
        unsafe { (self.ask)(self.ctx, what.number(), a, b) }
    }

    pub(crate) fn about(self, what: A, a: u32, b: u32) -> bool {
        self.ask(what, a, b) != 0
    }

    pub(crate) fn float_of(self, what: A, a: u32, b: u32) -> f32 {
        f32::from_bits(self.ask(what, a, b))
    }

    /// Has something done.
    pub(crate) fn act(self, what: A, a: u32) {
        self.ask(what, a, 0);
    }

    /// Has something done that takes two numbers.
    pub(crate) fn act_on(self, what: A, a: u32, b: u32) {
        self.ask(what, a, b);
    }
}
