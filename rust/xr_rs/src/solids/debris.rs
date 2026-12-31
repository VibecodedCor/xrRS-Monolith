//! What broke off something else and lies about: `CPhysicsSkeletonObject`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::skeleton;
use crate::solids::skeleton::Skeleton;
use crate::entities::fields::PHSkeletonFields;
use crate::graphics::hands as models;
use crate::physics::hands;
use crate::whole::{self, is, Deed, Me, What, Whole};

pub struct Debris {
    me: Me,
    skeleton: Skeleton,
}

impl Whole for Debris {
    const IS: u32 = is::SAVED | is::WITHOUT_CELLS;
    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Debris {
        Debris { me, skeleton: Skeleton::default() }
    }

    unsafe fn does(it: *mut Debris, deed: Deed) -> bool {
        let me = (*it).me;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                skeleton::read(&crate::weather_config::Section::new(&whole::config(), deed.text()));
            }
            What::Comes => {
                let is_here = me.usual(deed);
                me.be_hit_by_bones();
                me.skeleton_comes(deed);
                me.show(true, true);
                let shell = me.shell();
                if shell.is_null() || !hands::is_breakable(shell) {
                    super::think(me.solid, false);
                }
                return is_here;
            }
            What::Body => {
                let model = me.model();
                if me.shell().is_null() && !me.object.visual().is_null() {
                    let is_awake = me.record(deed).of::<PHSkeletonFields>().flags & skeleton::flags::ACTIVE != 0;
                    me.make_shell(!is_awake);
                }
                if !model.is_null() {
                    models::calculate_anew(model);
                }
            }
            What::Frame => {
                me.usual(deed);
                me.follow_shell();
            }
            What::Think => {
                me.usual(deed);
                me.skeleton_thinks();
            }
            What::SaveState => {
                me.usual(deed);
                me.skeleton_saves(deed);
            }
            What::Goes => {
                me.usual(deed);
                me.skeleton_goes();
            }
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Debris) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }
}
