//! The states of a mutant: a tree, in which each state chooses one of those below it, until one is
//! reached that has the mutant do something. The mutant as a whole is the state at the top.
//!
//! What a state is ([`Kind`]) says which rules it goes by; the rules are in the modules beside this one.
//! What it remembers ([`Node`]) stays while other states are at work, because some rules look at that
//! when they are asked again.
//!
//! Port of `CState`, `CMonsterStateManager` and the classes made of them in `states/`, `group_states/`
//! and the folders of the mutants in `src/xrGame/ai/monsters`.
//!
//! While the game does something for a state it may ask the tree again: whether a jump may begin, or
//! what the state is called. So nothing is borrowed meanwhile: whatever changes is in a cell.

use super::kinds::{whole, Below, Kind, Whole};
use super::state::*;
use super::mutant::{GameHost, Host, Itself, Parts};
use super::{act, action, burer, next, own, plan, sound, start, told, NOWHERE};
use super::{Ask, AttackOnRun, ChimeraAttack, GroupAttack, GroupRun, Haste, LookAround, Mind, Mutant, Orders, Plan, Rule, Setting};
use crate::mutants::knows::Who;
use crate::rules::Game;
use core::cell::Cell;
use Kind::By;

/// `EControlType`
mod control {
    pub const JUMP: u32 = 6;
    pub const ANTI_AIM: u32 = 18;
}

/// Where a snork goes that seeks its enemy. Nobody ever set another node than the first one.
const FOLLOWED_NODE: u32 = 0;

/// What only some states remember
enum Own {
    Nothing,
    Look(Cell<LookAround>),
    OnRun(Cell<AttackOnRun>),
    GroupRun(Cell<GroupRun>),
    GroupAttack(Cell<GroupAttack>),
    Jumps(Cell<ChimeraAttack>),
    /// The corpse did not come along.
    HasFailed(Cell<bool>),
}

struct Node {
    kind: Kind,
    /// Those right below, by what they are called there, in this order
    below: Vec<(u32, usize)>,
    /// The one of them that is at work, or [`NONE`]
    chosen: Cell<u32>,
    before: Cell<u32>,
    since: Cell<u32>,
    mind: Cell<Mind>,
    /// What it was told to do
    plan: Cell<Plan>,
    own: Own,
    /// May the mutant hide from its enemy's aim, or jump, right now?
    allows: Cell<bool>,
}

/// All states of one mutant. The first node is the mutant as a whole.
pub struct Tree {
    nodes: Vec<Node>,
    itself: Itself,
}

/// Which corpse a state keeps in mind: `EMeal`
fn meal(rule: Rule) -> u32 {
    match rule {
        Rule::Eat => 0,
        Rule::Eating => 1,
        Rule::GroupEat => 2,
        _ => 3,
    }
}

impl Tree {
    /// # Safety
    /// As for [`Itself::new`]
    pub unsafe fn new(mutant: Whole, parts: Parts) -> Tree {
        let (kind, below) = whole(mutant);
        Tree::of(kind, below, Itself::new(mutant, parts))
    }

    /// # Safety
    /// `host` answers with its context, and may call this again. Only one thread uses the tree.
    pub(in crate::mutants) unsafe fn does(&self, deed: Deed, a: u32, host: &GameHost) -> u32 {
        let host = &Host::new(host, &self.itself);
        match deed {
            Deed::Reinit => self.reinit(0, host),
            Deed::Update => self.update(host),
            Deed::Force => self.select(0, a, host),
            Deed::GoOnForced => {
                if let Some(below) = self.chosen(0) {
                    self.go_on(below, host);
                }
            }
            Deed::Stop => self.stop(0, host),
            Deed::Allows => return self.allows(0, a, host).into(),
            Deed::State => return self.state(0),
            Deed::Begin => self.begin(0, host),
            Deed::GoOn => self.go_on(0, host),
            Deed::Finish => self.finish(0, host),
            Deed::Starts => return self.starts(0, host).into(),
            Deed::Ends => return self.ends(0, host).into(),
        }
        0
    }

    /// Somebody or something is gone.
    pub(in crate::mutants) fn loses(&self, who: Who) {
        if self.itself.forget(who) {
            self.lose_thing();
        }
    }

    /// A dog begins anew.
    pub(in crate::mutants) fn reset_dog(&self) {
        self.itself.reset_dog();
    }

    fn of(kind: Kind, below: Below, itself: Itself) -> Tree {
        let mut tree = Tree { nodes: Vec::new(), itself };
        tree.add(kind, below);
        tree
    }

    fn add(&mut self, kind: Kind, below: Below) -> usize {
        let n = self.nodes.len();
        let own = match kind {
            Kind::LookForEnemy => Own::Look(Cell::new(LookAround::default())),
            Kind::OnRun => Own::OnRun(Cell::new(AttackOnRun::default())),
            Kind::RunInGroup => Own::GroupRun(Cell::new(GroupRun::default())),
            Kind::AttackInGroup => Own::GroupAttack(Cell::new(GroupAttack::default())),
            Kind::AttackByJumps => Own::Jumps(Cell::new(ChimeraAttack::default())),
            By(Rule::Drag | Rule::GroupDrag) => Own::HasFailed(Cell::new(false)),
            _ => Own::Nothing,
        };
        self.nodes.push(Node {
            kind: kind.behaves(),
            below: Vec::new(),
            chosen: Cell::new(NONE),
            before: Cell::new(NONE),
            since: Cell::new(0),
            mind: Cell::new(Mind::default()),
            plan: Cell::new(kind.first_plan()),
            own,
            allows: Cell::new(false),
        });
        let mut all: Vec<_> = below.iter().map(|&(id, kind)| (id, self.add(kind, kind.below()))).collect();
        all.sort_by_key(|&(id, _)| id);
        self.nodes[n].below = all;
        n
    }

    fn child(&self, n: usize, id: u32) -> Option<usize> {
        self.nodes[n].below.iter().find(|below| below.0 == id).map(|below| below.1)
    }

    fn chosen(&self, n: usize) -> Option<usize> {
        self.child(n, self.nodes[n].chosen.get())
    }

    fn mind(&self, n: usize, host: &Host) -> Mind {
        let node = &self.nodes[n];
        Mind {
            now: host.now,
            chosen: node.chosen.get(),
            before: node.before.get(),
            since: node.since.get(),
            ..node.mind.get()
        }
    }

    fn remember(&self, n: usize, change: impl FnOnce(&mut Mind)) {
        let mut mind = self.nodes[n].mind.get();
        change(&mut mind);
        self.nodes[n].mind.set(mind);
    }

    // ---- rules ---------------------------------------------------------------------------

    /// Has a rule decided for a state. It may ask about the states below, and only this knows them.
    fn ask<T>(&self, n: usize, host: &Host, rule: impl FnOnce(&mut Mind, Mutant) -> T) -> T {
        let node = &self.nodes[n];
        let answer = |what: Ask, a: u32, b: u32| match what {
            Ask::HasState => self.child(n, a).is_some().into(),
            Ask::Starts => {
                // The burer's way to hide from an aim asks whether it may.
                node.allows.set(node.kind == By(Rule::BurerAttack) && a == BURER_HIDE);
                let starts = self.child(n, a).is_some_and(|below| self.starts(below, host));
                node.allows.set(false);
                starts.into()
            }
            Ask::Ends => self.child(n, a).is_some_and(|below| self.ends(below, host)).into(),
            Ask::MayJump | Ask::DoJump => {
                node.allows.set(true);
                let answer = host.game().ask(what, a, b);
                node.allows.set(false);
                answer
            }
            _ => host.game().ask(what, a, b),
        };
        let mut mind = self.mind(n, host);
        let result = rule(&mut mind, Game(&answer));
        node.mind.set(mind);
        result
    }

    fn enters(&self, n: usize, rule: Rule, host: &Host) {
        self.ask(n, host, |mind, game| act::enters(rule, mind, game));
    }

    fn acts(&self, n: usize, rule: Rule, host: &Host) {
        host.carry_out(&self.orders(n, rule, host));
    }

    fn orders(&self, n: usize, rule: Rule, host: &Host) -> Orders {
        self.ask(n, host, |mind, game| act::acts(rule, mind, game))
    }

    fn acts_as_told(&self, n: usize, rule: Rule, host: &Host) {
        let mut plan = self.nodes[n].plan.get();
        let orders = self.ask(n, host, |mind, game| told::acts(rule, &mut plan, mind, game));
        host.carry_out(&orders);
        self.nodes[n].plan.set(plan);
    }

    /// Changes what the state remembers for itself, by its own rules.
    fn with<O: Copy, T>(&self, n: usize, own: &Cell<O>, host: &Host, rule: impl FnOnce(&mut O, &Mind, Mutant) -> T) -> T {
        let mut now = own.get();
        let result = self.ask(n, host, |mind, game| rule(&mut now, mind, game));
        own.set(now);
        result
    }

    // ---- choosing ------------------------------------------------------------------------

    fn select(&self, n: usize, id: u32, host: &Host) {
        let node = &self.nodes[n];
        if node.chosen.get() == id {
            return;
        }
        let Some(below) = self.child(n, id) else { return };
        if let Some(old) = self.chosen(n) {
            self.stop(old, host);
        }
        node.chosen.set(id);
        self.tell(n, below, host);
        self.begin(below, host);
    }

    /// `id` is an answer of [`next::next`].
    fn choose(&self, n: usize, id: u32, host: &Host) {
        let node = &self.nodes[n];
        match id {
            NONE | KEEP => {}
            AGAIN => {
                if let Some(old) = self.chosen(n) {
                    self.stop(old, host);
                }
                node.chosen.set(NONE);
                node.before.set(NONE);
            }
            _ => self.select(n, id, host),
        }
    }

    fn choose_by(&self, n: usize, rule: Rule, host: &Host) {
        let id = self.ask(n, host, |mind, game| next::next(rule, mind, game));
        self.choose(n, id, host);
    }

    /// The state below is told what to do.
    fn tell(&self, n: usize, below: usize, host: &Host) {
        let node = &self.nodes[n];
        let chosen = node.chosen.get();
        let idle_delay = || host.game().setting(Setting::IdleDelay);
        let plan = match (node.kind, &node.own) {
            (_, Own::Look(look)) => self.with(n, look, host, |look, _, game| look.plan(chosen, game)),
            (_, Own::GroupAttack(attack)) => self.with(n, attack, host, |attack, _, game| attack.plan(chosen, game)),
            (Kind::Follow, _) if chosen == HIDE_IN_COVER => {
                let plan = Plan::go_ex(action::RUN, host.game().node_place(FOLLOWED_NODE), FOLLOWED_NODE, 0.0);
                Plan { time_out: 200_000, ..plan.hurry(Haste::Aggressive, false).say(sound::IDLE, idle_delay()) }
            }
            (Kind::Follow, _) => Plan::stand(action::STAND, 0, sound::IDLE, idle_delay()),
            (Kind::CaptureJump, _) => Plan::stand(action::STAND, 0, u32::MAX, u32::MAX),
            (By(Rule::WholeBurer), _) if chosen == SCANNING => {
                Plan::stand(action::LOOK_AROUND, 0, sound::IDLE, idle_delay())
            }
            (Kind::BurerMelee, _) => self.plan(n, Rule::Attack, host),
            (By(rule), _) => self.plan(n, rule, host),
            _ => return,
        };
        if plan.is_nothing() {
            return;
        }
        self.nodes[below].plan.set(plan);
    }

    fn plan(&self, n: usize, rule: Rule, host: &Host) -> Plan {
        self.ask(n, host, |mind, game| plan::plans(rule, mind, game))
    }

    // ---- beginning and ending ------------------------------------------------------------

    fn reinit(&self, n: usize, host: &Host) {
        if let Some(below) = self.chosen(n) {
            self.stop(below, host);
        }
        for &(_, below) in &self.nodes[n].below {
            self.reinit(below, host);
        }
        self.reset(n);
        match self.nodes[n].kind {
            By(Rule::Eat | Rule::GroupEat | Rule::Threaten) => self.remember(n, |mind| mind.time = 0),
            By(Rule::WholeController) => host.act(Ask::DoFeelDanger, 0),
            _ => {}
        }
    }

    fn reset(&self, n: usize) {
        let node = &self.nodes[n];
        node.chosen.set(NONE);
        node.before.set(NONE);
        node.since.set(0);
    }

    fn begin(&self, n: usize, host: &Host) {
        use Rule::*;
        let node = &self.nodes[n];
        node.since.set(host.now);
        node.chosen.set(NONE);
        node.before.set(NONE);

        let forget_time = || self.remember(n, |mind| mind.time = 0);
        match node.kind {
            By(Attack) | Kind::BurerMelee => {
                host.act(Ask::DoReadyMelee, 0);
                forget_time();
            }
            By(Camp) => host.act(Ask::DoLockCover, node.mind.get().node),
            By(RunAttack) => host.act(Ask::DoForgetStrike, 0),
            By(Eat | GroupEat) => {
                let By(rule) = node.kind else { return };
                host.act(Ask::DoNoteCorpse, meal(rule));
                if rule == Eat {
                    host.act(Ask::DoLockCorpse, 0);
                }
            }
            By(Eating | GroupEating | RestFun) => forget_time(),
            By(Drag) => self.begin_to_drag(n, Drag, host),
            By(GroupDrag) => self.begin_to_drag(n, GroupDrag, host),
            By(Rest | RestAlone) => {
                self.enters(n, Rest, host);
                host.act(Ask::DoMindAnomalies, 1);
            }
            By(GroupRest) => {
                self.enters(n, GroupRest, host);
                host.act(Ask::DoMindAnomalies, 1);
            }
            By(RestSleep) => host.act(Ask::DoSleep, 1),
            By(Restrictor) => {
                host.act(Ask::DoPreparePath, 0);
                host.act(Ask::DoGoToRestriction, 0);
            }
            By(Terrain) => host.act(Ask::DoTakeTask, 0),
            By(TerrainWalk) => {
                host.act(Ask::DoPreparePath, 0);
                host.act(Ask::DoTakeTask, 0);
            }
            By(Vampire) => {
                host.act(Ask::DoHoldActor, 1);
                self.enters(n, Vampire, host);
                host.act(Ask::DoBeginDrink, 0);
            }
            By(BurerWave) => {
                self.enters(n, BurerWave, host);
                host.act(Ask::DoForgetForcedWave, 0);
                host.act(Ask::DoLetScripts, 0);
            }
            By(BurerShield) => {
                host.act(Ask::DoLetScripts, 0);
                self.enters(n, BurerShield, host);
            }
            By(BurerTele) => {
                host.act(Ask::DoSelectThing, NONE);
                self.enters(n, BurerTele, host);
                host.act(Ask::DoLetScripts, 0);
            }
            By(rule @ (HittedMoveOut | PsyDogHide | ControlHide | BurerRun)) => {
                self.enters(n, rule, host);
                host.act(Ask::DoPreparePath, 0);
            }
            By(Run | FindRun | HittedHide | PanicRun | GroupPanicRun | Steal | StealOut | HomeRest | ZombieRun)
            | By(PoltergeistAttack | Hide | Move | MoveEx | Radius | RadiusSpread | ThreatenWalk | ThreatenSteal) => {
                host.act(Ask::DoPreparePath, 0);
                let By(rule) = node.kind else { return };
                self.enters(n, rule, host);
            }
            By(rule) => self.enters(n, rule, host),
            Kind::AntiAim => host.act(Ask::DoHideFromAim, 0),
            _ => {}
        }
        match &node.own {
            Own::Look(look) => look.set(self.ask(n, host, |_, game| LookAround::begin(game))),
            Own::OnRun(run) => {
                host.act(Ask::DoForgetStrike, 0);
                host.act(Ask::DoPreparePath, 0);
                self.with(n, run, host, |run, mind, game| run.begin(mind.now, game));
            }
            Own::GroupRun(run) => {
                host.act(Ask::DoPreparePath, 0);
                self.with(n, run, host, |run, mind, game| run.begin(mind.now, game));
            }
            Own::GroupAttack(attack) => {
                host.act(Ask::DoReadyMelee, 0);
                host.act(Ask::DoJoinFight, 0);
                attack.set(GroupAttack::begin(host.game()));
            }
            Own::Jumps(attack) => {
                host.act(Ask::DoReadyMelee, 0);
                self.with(n, attack, host, |attack, mind, game| attack.begin(mind.now, game));
            }
            Own::HasFailed(_) | Own::Nothing => {}
        }
    }

    fn begin_to_drag(&self, n: usize, rule: Rule, host: &Host) {
        let grip = host.game().number_of(Ask::DoGrip, (rule == Rule::GroupDrag).into());
        if let Own::HasFailed(has_failed) = &self.nodes[n].own {
            has_failed.set(grip != grip::HOLDS);
        }
        if grip == grip::HOLDS {
            self.enters(n, rule, host);
        }
        if grip != grip::KNOWS_NO_BONE {
            host.act(Ask::DoPreparePath, 0);
        }
    }

    /// The state has ended.
    fn finish(&self, n: usize, host: &Host) {
        self.leave(n, false, host);
    }

    /// Another state is at work now.
    fn stop(&self, n: usize, host: &Host) {
        self.leave(n, true, host);
    }

    fn leave(&self, n: usize, is_stopped: bool, host: &Host) {
        use Rule::*;
        let node = &self.nodes[n];
        match node.kind {
            // Nothing below it, and it does not even forget when it began.
            Kind::AttackByJumps => {
                let Own::Jumps(attack) = &node.own else { return };
                return host.act(Ask::DoLeaveJump, attack.get().phase());
            }
            Kind::OnRun => host.game().act_on(Ask::DoOverride, NONE, NONE),
            By(BurerAttack) => self.stop_animation(host),
            By(BurerTele) => {
                host.act(Ask::DoReadyThrowAll, 0);
                self.enters(n, BurerThrowAll, host);
                host.act(Ask::DoDropThings, 0);
                host.act(Ask::DoLetScripts, 1);
            }
            _ => {}
        }

        if let (true, Some(below)) = (is_stopped, self.chosen(n)) {
            self.stop(below, host);
        }
        self.reset(n);

        let unlock = || host.act(Ask::DoUnlockCover, node.mind.get().node);
        match node.kind {
            By(Camp | HomeDanger | RestIdle | GroupRestIdle) => unlock(),
            By(HomeAttack) if node.mind.get().node != NOWHERE => unlock(),
            By(Run) | Kind::RunInGroup => {
                let mut orders = Orders::default();
                orders.stop_extrapolating();
                host.carry_out(&orders);
            }
            By(Eat) => host.act(Ask::DoUnlockCorpse, 0),
            By(GroupEat) => self.stop_eating(n, is_stopped, host),
            By(Drag | GroupDrag) => host.act(Ask::DoRelease, 0),
            By(Rest | RestAlone | GroupRest) => host.act(Ask::DoMindAnomalies, 0),
            By(RestSleep) => host.act(Ask::DoSleep, 0),
            Kind::AttackInGroup => host.act(Ask::DoLeaveFight, is_stopped.into()),
            By(Vampire) => host.act(Ask::DoEndDrink, 0),
            By(BurerWave) => {
                if is_stopped {
                    host.act(Ask::DoStopWave, 0);
                }
                host.act(Ask::DoLetScripts, (!is_stopped).into());
            }
            By(BurerShield) => {
                host.act(Ask::DoDropShield, 0);
                host.act(Ask::DoLetScripts, (!is_stopped).into());
            }
            By(ControlHide) => host.act(Ask::DoFeelDanger, 1),
            By(Threaten) => self.remember(n, |mind| mind.time = host.now),
            _ => {}
        }
    }

    /// A dog leaves its corpse to the others.
    fn stop_eating(&self, n: usize, is_stopped: bool, host: &Host) {
        let is_mine = host.game().of(Ask::IsNotedCorpse, meal(Rule::GroupEat)) && host.is(Ask::HasEaten);
        if is_stopped {
            if is_mine && self.ends(n, host) {
                host.act(Ask::DoRelease, 0);
                host.act(Ask::DoFreeCorpse, 0);
                host.act(Ask::DoForgetCorpse, 0);
            }
            if host.is(Ask::HasEnemy) {
                host.act(Ask::DoRelease, 0);
            }
        } else {
            if is_mine {
                host.act(Ask::DoFreeCorpse, 0);
            }
            host.act(Ask::DoRelease, 0);
        }
        host.act(Ask::DoForgetCorpse, 0);
        host.act(Ask::DoHasJustEaten, 1);
    }

    fn stop_animation(&self, host: &Host) {
        if host.game().number(Ask::Override) != NONE {
            host.act(Ask::DoClearOverride, 0);
        }
    }

    // ---- questions from above ------------------------------------------------------------

    fn starts(&self, n: usize, host: &Host) -> bool {
        let rule = match self.nodes[n].kind {
            By(Rule::ZombieRun) | Kind::RunInGroup => Rule::Run,
            Kind::OnRun => Rule::RunAttack,
            Kind::BurerMelee => return burer::strikes(self.to_enemy(host)),
            Kind::AntiAim => return host.is(Ask::MayHideFromAim),
            By(rule) => rule,
            _ => return true,
        };
        if let Rule::Eating | Rule::GroupEating = rule {
            host.act(Ask::DoNoteCorpse, meal(rule));
        }
        self.ask(n, host, |mind, game| start::starts(rule, mind, game))
    }

    fn ends(&self, n: usize, host: &Host) -> bool {
        use Rule::*;
        let node = &self.nodes[n];
        let by = |rule| self.ask(n, host, |mind, game| start::ends(rule, mind, game));
        let as_told = |rule| self.ask(n, host, |mind, game| told::ends(rule, &node.plan.get(), mind, game));
        match node.kind {
            Kind::RunInGroup | By(ZombieRun) => by(Run),
            Kind::BurerMelee => burer::stops_striking(self.to_enemy(host)),
            Kind::AntiAim => !host.is(Ask::IsHiddenFromAim),
            Kind::LookForEnemy => matches!(&node.own, Own::Look(look) if look.get().is_over()),
            By(GroupPanicRun) => by(PanicRun),
            By(GroupCustom) => host.is(Ask::HasAnimationEnded),
            By(RunAttack) => {
                let struck_at = host.game().number(Ask::StruckAt);
                self.remember(n, |mind| mind.time = struck_at);
                by(RunAttack)
            }
            By(Camp) => {
                if let (CAMP_CAMP, Some(below)) = (node.chosen.get(), self.chosen(n)) {
                    self.remember(n, |mind| mind.time = self.nodes[below].since.get());
                }
                by(Camp)
            }
            By(rule @ (Eat | Eating | GroupEat | GroupEating)) => {
                let is_same = host.game().number_of(Ask::IsNotedCorpse, meal(rule));
                self.remember(n, |mind| mind.flag = is_same);
                by(rule)
            }
            By(rule @ (Drag | GroupDrag)) => {
                matches!(&node.own, Own::HasFailed(yes) if yes.get()) || !host.is(Ask::IsGripping) || by(rule)
            }
            By(BurerRun) => {
                let ends = by(BurerRun);
                if ends {
                    host.act(Ask::DoTurnToEnemy, 0);
                }
                ends
            }
            By(rule @ (ThreatenWalk | ThreatenSteal)) => as_told(MoveEx) || by(rule),
            By(rule @ (Told | ToldLook | LookPoint | LookOpen | Hide | Move | MoveEx | Radius | RadiusSpread)) => {
                as_told(rule)
            }
            By(rule) => by(rule),
            _ => false,
        }
    }

    fn to_enemy(&self, host: &Host) -> f32 {
        own::distance(Ask::Place, Ask::EnemyPlace, host.game())
    }

    /// May the mutant begin to be moved in this way (`EControlType`)?
    fn allows(&self, n: usize, control: u32, host: &Host) -> bool {
        let node = &self.nodes[n];
        match (node.kind, &node.own) {
            (_, Own::OnRun(run)) => self.with(n, run, host, |run, _, game| run.allows(control, game)),
            (By(Rule::BurerAttack), _) => control != control::ANTI_AIM || node.allows.get(),
            (_, Own::Jumps(_)) => control != control::JUMP || node.allows.get(),
            (By(Rule::WholeController), _) => control == control::ANTI_AIM && node.chosen.get() == RUN,
            _ => self.chosen(n).is_none_or(|below| self.allows(below, control, host)),
        }
    }

    /// `EMonsterState`: what is at work at the bottom
    fn state(&self, n: usize) -> u32 {
        match self.chosen(n).map(|below| self.state(below)) {
            None => NONE,
            Some(NONE) => self.nodes[n].chosen.get(),
            Some(state) => state,
        }
    }

    // ---- at work -------------------------------------------------------------------------

    /// The state below does what it does.
    fn go_below(&self, n: usize, host: &Host) {
        if let Some(below) = self.chosen(n) {
            self.go_on(below, host);
        }
        let node = &self.nodes[n];
        node.before.set(node.chosen.get());
    }

    fn go_on(&self, n: usize, host: &Host) {
        use Rule::*;
        let node = &self.nodes[n];
        match node.kind {
            By(rule @ (Attack | Rest | RestAlone | GroupRest)) => {
                self.choose_by(n, rule, host);
                self.go_below(n, host);
                if rule == Attack {
                    host.act(Ask::DoGoalAttack, 0);
                }
            }
            Kind::BurerMelee => {
                self.choose_by(n, Attack, host);
                self.go_below(n, host);
                host.act(Ask::DoGoalAttack, 0);
            }
            By(Controlled) => {
                self.choose_by(n, Controlled, host);
                self.go_below(n, host);
            }
            By(GroupCustom) => {
                self.select(n, CUSTOM, host);
                host.act(Ask::DoStartAnimation, 0);
                self.go_below(n, host);
            }
            Kind::CaptureJump => {
                self.select(n, CUSTOM, host);
                self.go_below(n, host);
            }
            By(BurerAttack) => {
                host.act(Ask::DoGoalAttack, 0);
                self.stop_animation(host);
                self.lead(n, BurerAttack, host);
            }
            By(ControllerAttack) => {
                host.act(Ask::DoClearOverride, 0);
                self.lead(n, ControllerAttack, host);
            }
            By(PoltergeistAttack) => self.lead(n, PoltergeistAttack, host),
            By(rule @ (Eating | GroupEating)) => {
                if host.game().of(Ask::IsNotedCorpse, meal(rule)) {
                    self.acts(n, rule, host);
                    if node.mind.get().flag != 0 {
                        host.act(Ask::DoEat, meal(rule));
                    }
                }
            }
            By(rule @ (Drag | GroupDrag)) => {
                if matches!(&node.own, Own::HasFailed(has_failed) if !has_failed.get()) {
                    self.acts(n, rule, host);
                }
            }
            By(RestFun) => {
                self.acts(n, RestFun, host);
                if node.mind.get().flag != 0 && host.is(Ask::DoKick) {
                    self.remember(n, |mind| mind.time = host.now);
                }
            }
            By(TerrainWalk) => {
                self.acts(n, TerrainWalk, host);
                host.act(Ask::DoWalkToTask, 0);
            }
            By(rule @ (ThreatenWalk | ThreatenSteal)) => {
                node.plan.set(self.plan(n, rule, host));
                self.acts_as_told(n, MoveEx, host);
            }
            By(ControlHide) => {
                let orders = self.orders(n, ControlHide, host);
                host.carry_out(&orders);
                host.game().tell(orders.sight());
                host.act(Ask::DoRunLooking, 0);
            }
            By(rule @ (BurerWave | BurerShield)) => {
                let orders = self.orders(n, rule, host);
                host.act(Ask::DoFaceEnemy, 0);
                host.carry_out(&orders);
            }
            By(BurerTele) => {
                self.acts(n, BurerTele, host);
                host.act(Ask::DoFaceEnemy, 0);
            }
            By(Vampire) => {
                host.act(Ask::DoHoldActor, 0);
                self.acts(n, Vampire, host);
            }
            Kind::AntiAim => {
                host.act(Ask::DoFaceEnemy, 0);
                host.act(Ask::DoStandIdle, 0);
            }
            By(rule @ (Told | ToldLook | LookPoint | LookOpen | Hide | Move | MoveEx | Radius | RadiusSpread)) => {
                self.acts_as_told(n, rule, host);
            }
            By(rule) if node.below.is_empty() => self.acts(n, rule, host),
            _ => match &node.own {
                Own::OnRun(run) => {
                    let orders = self.with(n, run, host, |run, mind, game| run.act(mind.now, game));
                    host.carry_out(&orders);
                }
                Own::GroupRun(run) => {
                    let orders = self.with(n, run, host, |run, mind, game| run.act(mind, game));
                    host.carry_out(&orders);
                }
                Own::Jumps(attack) => {
                    host.act(Ask::DoAttackPhase, attack.get().phase());
                    let orders = self.with(n, attack, host, |attack, mind, game| attack.act(mind.now, game));
                    host.carry_out(&orders);
                }
                Own::GroupAttack(attack) => {
                    host.act(Ask::DoMindScriptEnemy, 0);
                    let id = self.with(n, attack, host, |attack, mind, game| attack.next(mind, game));
                    if id != STOP {
                        self.choose(n, id, host);
                        self.go_below(n, host);
                        host.act(Ask::DoGoalAttack, 0);
                    }
                }
                _ => self.go_on_usually(n, host),
            },
        }
    }

    /// Keeps to one of the states below until that has ended.
    fn go_on_usually(&self, n: usize, host: &Host) {
        let node = &self.nodes[n];
        self.reconsider(n, host);
        if node.chosen.get() == NONE {
            self.choose_anew(n, host);
        }
        self.go_below(n, host);
        if let Some(below) = self.chosen(n) {
            if self.ends(below, host) {
                self.finish(below, host);
                node.chosen.set(NONE);
            }
        }
    }

    /// Even before the state below has ended
    fn reconsider(&self, n: usize, host: &Host) {
        let node = &self.nodes[n];
        match (node.kind, &node.own) {
            (By(Rule::Panic), _) => self.choose_by(n, Rule::PanicForced, host),
            (By(Rule::Terrain), _) => self.choose_by(n, Rule::TerrainForced, host),
            (Kind::Follow, _) => {
                if node.chosen.get() == CAMP_IN_COVER && host.game().number(Ask::Node) != FOLLOWED_NODE {
                    node.chosen.set(NONE);
                }
            }
            _ => {}
        }
    }

    fn choose_anew(&self, n: usize, host: &Host) {
        let node = &self.nodes[n];
        match (node.kind, &node.own) {
            (_, Own::Look(look)) => {
                let id = self.with(n, look, host, |look, _, game| look.next(game));
                self.choose(n, id, host);
            }
            (Kind::Follow, _) => {
                let is_there = host.game().number(Ask::Node) == FOLLOWED_NODE;
                self.select(n, if is_there { CAMP_IN_COVER } else { HIDE_IN_COVER }, host);
            }
            (Kind::PsyAttack, _) => self.select(n, HIDE_IN_COVER, host),
            (By(rule), _) => {
                self.choose_by(n, rule, host);
                if rule == Rule::GroupHearDanger && node.mind.get().flag != 0 {
                    host.act(Ask::DoGiveOrders, 0);
                }
            }
            _ => {}
        }
    }

    /// The state does something itself, and one below it perhaps too.
    fn lead(&self, n: usize, rule: Rule, host: &Host) {
        let node = &self.nodes[n];
        let mut orders = Orders::default();
        let id = self.ask(n, host, |mind, game| own::leads(rule, mind, &mut orders, game));
        let is_alone = id == STOP;
        if is_alone {
            node.chosen.set(NONE);
            node.before.set(NONE);
        } else {
            self.select(n, id, host);
        }
        host.carry_out(&orders);
        if !is_alone && !orders.is_left_alone() {
            self.go_below(n, host);
        }
    }

    // ---- the mutant as a whole -----------------------------------------------------------

    fn update(&self, host: &Host) {
        const TOP: usize = 0;
        let top = &self.nodes[TOP];
        let rule = match top.kind {
            By(rule) => rule,
            _ => Rule::WholeCat,
        };
        let jumps_away = rule == Rule::WholeBloodsucker && host.is(Ask::JumpsAway);

        let id = self.ask(TOP, host, |mind, game| next::next(rule, mind, game));
        if id != STOP {
            self.select(TOP, id, host);
            let (before, chosen) = (top.before.get(), top.chosen.get());
            if rule == Rule::WholeDog {
                if before != chosen && host.is(Ask::IsAnimated) {
                    host.act(Ask::DoEndAnimation, 0);
                }
                if before == EAT && chosen != EAT {
                    host.act(Ask::DoRelease, 0);
                }
            }
            if top.kind == Kind::Snork && chosen == ATTACK && before != ATTACK {
                host.act(Ask::DoThreaten, 0);
            }
            self.go_below(TOP, host);
        }

        if jumps_away {
            host.act(Ask::DoDragVictim, 0);
        }
    }

    /// What a burer was about to throw is gone.
    fn lose_thing(&self) {
        for node in self.nodes.iter().filter(|node| node.kind == By(Rule::BurerTele)) {
            let mut mind = node.mind.get();
            burer::lose_thing(&mut mind);
            node.mind.set(mind);
        }
    }
}

/// `EGrip`: what comes of gripping a corpse
mod grip {
    pub const HOLDS: u32 = 1;
    /// The corpse's config does not say by which bones it may be dragged.
    pub const KNOWS_NO_BONE: u32 = 2;
}

// ---- C interface: src/xrGame/ai/monsters/mutant_mind.cpp ---------------------------------

/// `xr_rs_mutants::EDeed`: what is to be done with a tree.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deed {
    Reinit,
    Update,
    /// `EMonsterState`, which a script wants
    Force,
    /// What a script wanted
    GoOnForced,
    Stop,
    /// `EControlType`. May it begin?
    Allows,
    /// The answer is an `EMonsterState`.
    State,
    // For the rig, which plays single states too
    Begin,
    GoOn,
    Finish,
    Starts,
    Ends,
}

/// What there is near the place that [`Ask::DoLookForThings`] is about
/// # Safety
/// So many things are there, or none.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mutant_finds(tree: &Tree, things: *const Who, count: u32) {
    if count != 0 {
        tree.itself.special.finds(core::slice::from_raw_parts(things, count as usize));
    }
}

/// How often it smells about, and since when (or -1)
#[no_mangle]
pub extern "C" fn xr_rs_mutant_smells(tree: &Tree, since: u32, times: u32) {
    tree.itself.set_smells(since, times);
}
