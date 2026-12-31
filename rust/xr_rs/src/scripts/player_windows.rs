//! For scripts: the player's menu, the PDA, what is always on the screen, and the main menu.

use super::bind::call::call_script;
use super::bind::offer::{self, free, known, marked, offer_in, offer_to_all, only_read, overload, property, Answer, Any, Argument, LuaFunction, Nothing, Pointer, Text, With};
use super::bind::whole::Whole;
use super::controls::{Bar, Tabs};
use super::lua::{lua, State};
use super::records::GameObject;
use super::windows::{done, face, hide_dialog, show_dialog, window, windows, Dialog, Holder, Picture, Plain, Window, Words, HIDE_DIALOG, IS_SHOWN, SHOW_DIALOG};
use crate::interface::captions::Caption;
use crate::interface::game_windows::{self, GameWindows};
use crate::interface::main_menu;
use crate::interface::hud_page::{fake_danger, fake_dangers, Display as Shown, HudStates, Main, States};
use crate::interface::page::{said, Control, Kind};
use crate::interface::{hud_page, messages, motion_icon, player_menu};
use crate::interface::shared::Rc;
use crate::interface::pda_window;
use crate::interface::player_menu::{menu_in, Menu, Thing};
use crate::interface::window_tree::Face;
use crate::interface::zone_map::ZoneMap;
use crate::items::bag::Carried;
use super::{objects, owners};
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;

windows! {
    PlayerMenu: "CUIActorMenu", Dialog, Menu, player_menu::make;
    Pda: "CUIPdaWnd", Dialog, Pda, pda_window::make;
    Display: "CUIMainIngameWnd", Window, Display, hud_page::make;
    MotionIcon: "CUIMotionIcon", Window, Motion, motion_icon::make;
    Messages: "CUIMessagesWindow", Window, Messages, messages::make;
    StatesWindow: "CUIHudStatesWnd", Window, States, hud_page::make_states;
}
struct ListTypes([u8; 0]);
/// `CMainMenu`
struct MainMenu([u8; 0]);
struct Recording([u8; 0]);
/// `CUIGameCustom`
struct Game([u8; 0]);
known!(ZoneMap = "CUIZoneMap@", ListTypes = "EDDListType@", MainMenu = "CMainMenu@", Recording = "demo_info@", Game = "CUIGameCustom@", Caption = "StaticDrawableWrapper@");

/// What scripts know a thing by, null for none
unsafe fn object_of(thing: Thing) -> Pointer<GameObject> {
    owners::face(Carried::of_class(thing))
}

/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_player_windows(l: *mut State) {
    menu(l);
    pda(l);
    display(l);
    offer_in(
        l,
        c"ActorMenu",
        &[
            (c"get_pda_menu", free(|| of_game::<Pda>(GameWindows::pda))),
            (c"get_actor_menu", free(|| of_game::<PlayerMenu>(GameWindows::menu))),
            (c"get_menu_mode", free(|| {
                let Pointer(menu) = of_game::<PlayerMenu>(GameWindows::menu);
                f64::from(if menu.is_null() { 0 } else { of_menu(menu).mode() as u8 })
            })),
            (c"get_maingame", free(|| of_game::<Display>(GameWindows::display))),
            (c"get_messages_menu", free(|| of_game::<Messages>(GameWindows::message_window))),
        ],
    );
    main_menu(l);
    game(l);
}

/// One of the windows of the game that runs, null if there is none
fn of_game<T>(which: impl FnOnce(&GameWindows) -> Face) -> Pointer<T> {
    window(game_windows::now().map_or(Face::NONE, which))
}

/// `get_hud()`: all windows over the game, and captions
unsafe fn game(l: *mut State) {
    type P = *mut Game;
    unsafe fn it<'a>(p: P) -> &'a GameWindows {
        &*p.cast()
    }
    unsafe fn dangers(p: P) -> Rc<HudStates> {
        Control::of(Kind::Window, it(p).display()).own::<Shown>().states()
    }
    Whole::<Caption>::new(c"StaticDrawableWrapper")
        .fields(vec![property(c"m_endTime", |c: *mut Caption| (*c).end(), |c: *mut Caption, to: f32| (*c).end_at(to))])
        .functions(vec![(c"wnd", vec![overload(|c: *const Caption| window::<Picture>((*c).window()))])])
        .register(l, None);
    Whole::<Game>::new(c"CUIGameCustom")
        .derived_from::<Holder>(GameWindows::DIALOGS_AT as isize)
        .functions(vec![
            (c"AddCustomStatic", vec![overload(|p: P, name: offer::There<Text>, is_only: bool| Pointer(it(p).caption(said(name.0 .0), is_only)))]),
            (c"GetCustomStatic", vec![overload(|p: P, name: Text| Pointer(if name.0.is_null() { null_mut() } else { it(p).find_caption(said(name.0)) }))]),
            (c"RemoveCustomStatic", vec![overload(|p: P, name: Text| {
                if !name.0.is_null() {
                    it(p).remove_caption(said(name.0));
                }
                Nothing
            })]),
            (c"HideActorMenu", vec![overload(|p: P| done(it(p).close_menu()))]),
            (c"UpdateActorMenu", vec![overload(|p: P| done(it(p).refresh_menu()))]),
            (c"CurrentItemAtCell", vec![overload(|p: P| object_of(it(p).current_thing()))]),
            (c"GetWindow", vec![overload(|p: P| window::<Plain>(it(p).window()))]),
            // The PDA hides itself.
            (c"HidePdaMenu", vec![overload(|_: P| Nothing)]),
            (c"show_messages", vec![overload(|p: P| done(it(p).messages(true)))]),
            (c"hide_messages", vec![overload(|p: P| done(it(p).messages(false)))]),
            (c"update_fake_indicators", vec![overload(|p: P, which: u8, power: f32| done(fake_danger(&dangers(p), which, power)))]),
            (c"enable_fake_indicators", vec![overload(|p: P, on: bool| done(fake_dangers(&dangers(p), on)))]),
            (c"TalkMenuSetVisible", vec![overload(|p: P, on: bool| done(it(p).see_talk(on)))]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"get_hud", free(|| Pointer(game_windows::now().map_or(null_mut(), |w| core::ptr::from_ref(w).cast_mut().cast::<Game>()))))]);
}

/// Fields with controls: `name => class: place in what $of gives`
macro_rules! parts {
    ($of:ident, $class:ty; $($name:literal => $as:ty: $field:ident $([$at:literal])?;)*) => {
        vec![$(only_read($name, |p: *mut $class| window::<$as>($of(p).$field $([$at])?))),*]
    };
}

/// `ShowDialog`, `HideDialog` and `IsShown`, which scripts can ask such a dialog itself for
macro_rules! dialog {
    ($class:ty) => {
        vec![
            (c"IsShown", vec![marked(IS_SHOWN, overload(|p: *mut $class| face(p).is_shown()))]),
            (c"ShowDialog", vec![marked(SHOW_DIALOG, overload(|p: *mut $class, hides_display: bool| done(show_dialog(p.cast(), hides_display))))]),
            (c"HideDialog", vec![marked(HIDE_DIALOG, overload(|p: *mut $class| done(hide_dialog(p.cast()))))]),
        ]
    };
}

unsafe fn of_menu(menu: *mut PlayerMenu) -> Rc<Menu> {
    menu_in(Control::of(Kind::Window, face(menu)))
}

unsafe fn menu(l: *mut State) {
    Whole::<ListTypes>::new(c"EDDListType")
        .constants(&[
            (c"iInvalid", 0),
            (c"iActorSlot", 1),
            (c"iActorBag", 2),
            (c"iActorBelt", 3),
            (c"iActorTrade", 4),
            (c"iPartnerTradeBag", 5),
            (c"iPartnerTrade", 6),
            (c"iDeadBodyBag", 7),
            (c"iQuickSlot", 8),
            (c"iTrashSlot", 9),
        ])
        .register(l, None);

    type P = *mut PlayerMenu;
    /// Lights the things of a list that `fits` says yes to.
    unsafe fn light<F: Fn(Thing) -> bool>(p: P, list: u8, slot: u16, fits: F) {
        of_menu(p).light_those(list.into(), slot, fits);
    }
    unsafe fn wear(p: P, object: *mut GameObject, on_belt: bool, by_force: bool, slot: u16) -> owners::Try<bool> {
        let thing = if object.is_null() { None } else { owners::item(objects::object(object)?) };
        Ok(thing.is_some_and(|thing| of_menu(p).wear(thing.item(), on_belt, by_force, slot)))
    }
    PlayerMenu::made(c"CUIActorMenu")
        .derived_from::<Dialog>(0)
        .functions(dialog!(PlayerMenu))
        .functions(vec![
            (c"get_drag_item", vec![overload(|p: P| object_of(of_menu(p).chosen_thing()))]),
            (c"highlight_section_in_slot", vec![overload(|p: P, section: Text, list: u8, slot: u16| {
                done(light(p, list, slot, |thing| {
                    !section.0.is_null() && CStr::from_ptr(section.0) == Carried::of_class(thing).section()
                }))
            })]),
            (c"highlight_for_each_in_slot", vec![overload(|p: P, ask: LuaFunction, list: u8, slot: u16| {
                done(light(p, list, slot, |thing| {
                    let (lua, l) = (lua(), ask.l);
                    (lua.pushvalue)(l, ask.at);
                    object_of(thing).give(l);
                    call_script(l, 1, 1);
                    let yes = (lua.toboolean)(l, -1) == 1;
                    lua.pop(l, 1);
                    yes
                }))
            })]),
            (c"refresh_current_cell_item", vec![overload(|p: P| done(of_menu(p).spread()))]),
            (c"ToSlot", vec![overload(|p: P, thing: Pointer<GameObject>, by_force: bool, slot: u16| wear(p, thing.0, false, by_force, slot))]),
            (c"ToBelt", vec![overload(|p: P, thing: Pointer<GameObject>, by_force: bool| wear(p, thing.0, true, by_force, 0))]),
        ])
        .register(l, None);
}

unsafe fn pda(l: *mut State) {
    type P = *mut Pda;
    Pda::made(c"CUIPdaWnd")
        .derived_from::<Dialog>(0)
        .functions(dialog!(Pda))
        .functions(vec![
            (c"SetActiveSubdialog", vec![overload(|p: P, name: Text| done(pda_window::xr_rs_pda_window_open(face(p), name.0)))]),
            (c"SetActiveDialog", vec![overload(|p: P, page: Pointer<Plain>| done(pda_window::xr_rs_pda_window_set_page(face(p), face(page.0))))]),
            (c"GetActiveDialog", vec![overload(|p: P| window::<Plain>(pda_window::xr_rs_pda_window_page(face(p))))]),
            (c"GetActiveSection", vec![overload(|p: P| Text(pda_window::xr_rs_pda_window_name(face(p))))]),
            // The window's, and those of the pages of tasks, ranking and news. Without the last three, or with nil, those stay as they are.
            (c"SetPdaXml", vec![
                overload(|p: P, file: Text| done(pda_window::set_layouts(face(p), [Some(file.c_str().to_owned()), None, None, None]))),
                overload(|p: P, file: Any, tasks: Any, ranking: Any, news: Any| {
                    done(pda_window::set_layouts(face(p), [file, tasks, ranking, news].map(|name| {
                        let name = <Text as Argument>::get(name.l, name.at);
                        (!name.0.is_null()).then(|| name.c_str().to_owned())
                    })))
                }),
            ]),
            (c"GetPdaXml", vec![overload(|p: P| Text(pda_window::xr_rs_pda_window_layout(face(p))))]),
            (c"GetTabControl", vec![overload(|p: P| window::<Tabs>(pda_window::xr_rs_pda_window_tabs(face(p))))]),
            (c"RebuildTabs", vec![overload(|p: P| done(pda_window::xr_rs_pda_window_refill_tabs(face(p))))]),
        ])
        .register(l, None);
}

unsafe fn display(l: *mut State) {
    type P = *mut Display;
    /// It lives as long as its window, which the script asks.
    unsafe fn shown<'a>(p: P) -> &'a Shown {
        &*Rc::as_ptr(&Control::of(Kind::Window, face(p)).own::<Shown>())
    }
    unsafe fn on<'a>(p: P) -> &'a Main {
        &shown(p).parts().main
    }
    Display::made(c"CUIMainIngameWnd")
        .derived_from::<Plain>(0)
        .fields(parts! { on, Display;
            c"UIStaticDiskIO" => Picture: disk;
            c"UIStaticQuickHelp" => Words: hint;
            c"m_ind_bleeding" => Picture: lights[0];
            c"m_ind_radiation" => Picture: lights[1];
            c"m_ind_starvation" => Picture: lights[2];
            c"m_ind_weapon_broken" => Picture: lights[3];
            c"m_ind_helmet_broken" => Picture: lights[4];
            c"m_ind_outfit_broken" => Picture: lights[5];
            c"m_ind_overweight" => Picture: lights[6];
            c"m_ind_boost_psy" => Picture: boosts[0];
            c"m_ind_boost_radia" => Picture: boosts[1];
            c"m_ind_boost_chem" => Picture: boosts[2];
            c"m_ind_boost_wound" => Picture: boosts[3];
            c"m_ind_boost_weight" => Picture: boosts[4];
            c"m_ind_boost_health" => Picture: boosts[5];
            c"m_ind_boost_power" => Picture: boosts[6];
            c"m_ind_boost_rad" => Picture: boosts[7];
            c"m_QuickSlotText1" => Words: keys[0];
            c"m_QuickSlotText2" => Words: keys[1];
            c"m_QuickSlotText3" => Words: keys[2];
            c"m_QuickSlotText4" => Words: keys[3];
        })
        .fields(vec![
            only_read(c"UIMotionIcon", |p: P| window::<MotionIcon>(shown(p).parts().motion.face())),
            only_read(c"UIZoneMap", |p: P| Pointer(shown(p).map.get())),
            only_read(c"m_ui_hud_states", |p: P| window::<StatesWindow>(shown(p).parts().states.face())),
        ])
        .functions(vec![(c"GetQuickSlotIcons", vec![overload(|p: P| {
            let icons = on(p).slots;
            With(move |l| table_of(l, icons))
        })])])
        .register(l, None);

    type Z = *mut ZoneMap;
    Whole::<ZoneMap>::new(c"CUIZoneMap")
        .made_by(|| ZoneMap::empty())
        .fields(vec![
            property(c"disabled", |p: Z| (*p).disabled, |p: Z, on: bool| (*p).disabled = on),
            only_read(c"visible", |p: Z| (*p).visible),
        ])
        .functions(vec![
            (c"MapFrame", vec![overload(|p: Z| window::<Plain>((*p).frame().face()))]),
            (c"Background", vec![overload(|p: Z| window::<Picture>((*p).ring().face()))]),
        ])
        .register(l, None);
    MotionIcon::made(c"CUIMotionIcon").derived_from::<Plain>(0).register(l, None);
    Messages::made(c"CUIMessagesWindow").derived_from::<Plain>(0).register(l, None);

    type S = *mut StatesWindow;
    unsafe fn states<'a>(p: S) -> &'a mut States {
        &mut *Control::of(Kind::Window, face(p)).own::<HudStates>().states()
    }
    macro_rules! wanted {
        ($($name:literal: $number:literal),*) => {
            vec![$(property($name, |p: S| states(p).is_wanted[$number], |p: S, on: bool| states(p).is_wanted[$number] = on)),*]
        };
    }
    StatesWindow::made(c"CUIHudStatesWnd")
        .derived_from::<Plain>(0)
        .fields(parts! { states, StatesWindow;
            c"m_back" => Picture: back;
            c"m_ui_weapon_cur_ammo" => Words: ammo;
            c"m_ui_weapon_fmj_ammo" => Words: kinds[0];
            c"m_ui_weapon_ap_ammo" => Words: kinds[1];
            c"m_ui_weapon_third_ammo" => Words: kinds[2];
            c"m_fire_mode" => Words: fire_mode;
            c"m_ui_grenade" => Words: grenades;
            c"m_ui_weapon_icon" => Picture: weapon;
            c"m_ui_health_bar" => Bar: bars[0];
            c"m_ui_stamina_bar" => Bar: bars[1];
            c"m_ui_psy_bar" => Bar: bars[2];
            c"m_radia_damage" => Picture: unused;
        })
        .fields(vec![
            only_read(c"m_ui_weapon_ammo_color_active", |p: S| f64::from(states(p).colors[0])),
            only_read(c"m_ui_weapon_ammo_color_inactive", |p: S| f64::from(states(p).colors[1])),
        ])
        .fields(wanted![c"m_ui_health_bar_show": 0, c"m_ui_stamina_bar_show": 1, c"m_ui_psy_bar_show": 2])
        .register(l, None);
}
/// Counted from 1
unsafe fn table_of(l: *mut State, pictures: [Face; 4]) -> There {
    (lua().createtable)(l, 0, 0);
    for (i, picture) in (1..).zip(pictures) {
        window::<Picture>(picture).give(l);
        (lua().rawseti)(l, -2, i);
    }
    There
}
/// It is on the stack already.
struct There;
impl Answer for There {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

/// Most of it was for games of several players.
unsafe fn main_menu(l: *mut State) {
    type P = *mut MainMenu;
    Whole::<MainMenu>::new(c"CMainMenu")
        .functions(vec![
            (c"ValidateCDKey", vec![overload(|_: P| true)]),
            (c"GetGSVer", vec![overload(|_: P| Text(c"".as_ptr()))]),
            (c"GetCDKey", vec![overload(|_: P| Text(c"".as_ptr()))]),
            (c"GetPlayerName", vec![overload(|_: P| Text(c"Stalker".as_ptr()))]),
            (c"GetDemoInfo", vec![overload(|_: P, _file: Text| Pointer::<Recording>(null_mut()))]),
        ])
        .register(l, None);
    offer_in(l, c"main_menu", &[(c"get_main_menu", free(|| Pointer(main_menu::now().map_or(null_mut(), |menu| core::ptr::from_ref(menu).cast_mut().cast::<MainMenu>()))))]);
}
