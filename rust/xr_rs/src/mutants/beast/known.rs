//! What a mutant asks about those it knows: `CMutantKnows::Talk`

use super::super::fight;
use super::super::knows::{Ask, Deed as Known, Host, Now, Somebody};
use super::super::states::kinds::Whole;
use super::*;

unsafe extern "C-unwind" fn look(_: *mut c_void, who: Who, somebody: &mut Somebody) {
    let object = object(who);
    let about = game().life_of(who).map(|life| (life.is_alive(), cell_of(object), (*life.being).team as u32, (*life.being).food));
    *somebody = Somebody::of(object.position(), object.goes(), about);
}

unsafe extern "C-unwind" fn ask(ctx: *mut c_void, what: Ask, who: Who, place: &Vec3) -> u32 {
    Beast::of(ctx).knows_of(what, who, *place)
}

impl Beast {
    unsafe fn knows_of(&self, what: Ask, who: Who, place: Vec3) -> u32 {
        let game = game();
        match what {
            Ask::IsUseful | Ask::IsWorthIt => game.is_useful(self.object, who).into(),
            Ask::Sees => game.sees(self.me(), who, false).into(),
            Ask::SeesRightNow => game.sees(self.me(), who, true).into(),
            Ask::IsSeenByActor => game.sees(game.actor(), self.me(), false).into(),
            Ask::Relation => game.relation(self.object, who),
            Ask::IsAtHome => self.home.is_home(place, self.home.most()).into(),
            Ask::IsEaten => (*(game.life_of(who).unwrap_unchecked()).being).is_taken(game.now()).into(),
            Ask::IsFaced => self.is_faced(who).into(),
            Ask::Threat => self.threat(),
            Ask::IsDamaged => ((*self.condition.get()).health < self.settings().damaged_below).into(),
            Ask::DoWarnHome => {
                if self.common.is_a(Whole::Dog) {
                    if let Some(squad) = self.squad() {
                        squad.warn_home(game.now());
                    }
                }
                0
            }
        }
    }

    /// Does somebody look at it?
    unsafe fn is_faced(&self, by: Who) -> bool {
        fight::sees(&game().eyes(by), self.place())
    }

    /// Does the enemy see it right now?
    pub(super) unsafe fn is_seen_by_enemy(&self) -> bool {
        game().sees(self.knows.shown.enemy.get(), self.me(), true)
    }

    pub(super) unsafe fn sees_enemy(&self) -> bool {
        game().sees(self.me(), self.knows.shown.enemy.get(), true)
    }

    /// What it notes, chooses or forgets. While it asks, the game may tell it something else.
    pub(super) unsafe fn learns(&self, deed: Known, who: Who) -> u32 {
        let mut seen: Vec<usize> = Vec::new();
        let mut enemies = 0;
        if deed == Known::Update {
            (*self.memory.get()).look(|inner| {
                seen.reserve(inner.enemies.len() + inner.items.len());
                seen.extend_from_slice(&inner.enemies);
                enemies = seen.len();
                seen.extend_from_slice(&inner.items);
            });
        }
        let (enemies, things) = seen.split_at(enemies);
        let nature = &self.nature.get();
        let now = Now {
            time: game().now(),
            place: self.place(),
            node: self.cell(),
            team: (*self.being.get()).team as u32,
            hit_range: nature.feels_who_hit,
            noise_range: nature.feels_noise,
            range: nature.feels_enemy,
            actor: game().actor(),
            enemies: enemies.as_ptr().cast(),
            enemies_count: enemies.len() as u32,
            things_count: things.len() as u32,
            things: things.as_ptr().cast(),
        };
        self.knows.does(deed, who, &Host { ctx: self.ctx(), look, ask, now })
    }

    /// `UpdateMemory`
    pub(super) unsafe fn remembers(&self) {
        let feels = self.learns(Known::Update, null());
        self.common.feels(feels);
    }
}
