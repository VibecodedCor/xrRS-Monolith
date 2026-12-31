//! A torch that burns down in the hand, Rust as a whole ([`crate::whole`]), from `CFlare`. Nothing in the game lights one, so there is only
//! what its item shows.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use crate::items::holdable;
use super::bag::TO_DROP;
use super::holdable::Held;
use crate::whole::{Deed, Me, What, Whole};

/// Its states have numbers of their own.
const HIDDEN: u32 = 0;
const SHOWING: u32 = 1;
const IDLE: u32 = 2;
const HIDING: u32 = 3;
const DROPPING: u32 = 4;

pub struct Flare {
    me: Me,
    held: Held,
}

impl Whole for Flare {
    const IS: u32 = 0;
    const WANTS: u32 = holdable::WANTS;

    unsafe fn new(me: Me) -> Flare {
        Flare { me, held: Held::new(me, ()) }
    }

    unsafe fn held(it: *mut Flare) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Flare, deed: Deed) -> bool {
        let Flare { me, held } = *it;
        let hand = held.hand;
        match deed.what {
            What::Comes => {
                let is_there = me.usual(deed);
                hand.switch_to(HIDDEN);
                return is_there;
            }
            What::StateComes => {
                let before = *deed.answer::<u32>();
                me.usual(deed);
                match deed.which {
                    SHOWING => {
                        hand.take();
                        hand.play_first(c"anm_show");
                    }
                    HIDING if before != HIDING => hand.play(c"anm_hide"),
                    DROPPING => hand.play(c"anm_drop"),
                    HIDDEN | IDLE => {}
                    _ => return true,
                }
                hand.pending(!matches!(deed.which, HIDDEN | IDLE));
            }
            What::MotionEnds => match deed.which {
                SHOWING => {
                    hand.switch_to(IDLE);
                    hand.play_idle();
                }
                DROPPING => {
                    (*held.item).thing.set(TO_DROP, true);
                    hand.switch_to(HIDDEN);
                    me.work(true);
                }
                _ => {}
            },
            What::FollowsHands => {}
            _ => return me.usual(deed),
        }
        true
    }
}
