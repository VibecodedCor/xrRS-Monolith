//! Controls of windows for scripts: lists, buttons, tabs, sliders, fields to type in, bars, menus and boxes with a question. What they do
//! is in [`crate::interface`]. Those that they are derived from are in
//! [`super::windows`], and registered already.

use crate::program_order::renderer_names;
use super::bind::offer::{known, overload, Adopted, ByValue, Choice as Choose, Nothing, Pointer, Text};
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::calls::{adopt, Theirs};
use super::lua::State;
use super::windows::{derived, done, face, window, windows, Dialog, Frame, Line, Picture, Plain, Window, Words};
use crate::interface::combo_box::*;
use crate::interface::edit_box::*;
use crate::interface::gauges::Gauge;
use crate::interface::list_box::*;
use crate::interface::{map_info, menu_wheel, native};
use crate::interface::message_box::*;
use crate::interface::own::Held;
use crate::interface::page::{row, said, Control, Kind};
use crate::interface::pop_up::*;
use crate::interface::scroll::*;
use crate::interface::settings::*;
use crate::interface::spin::xr_rs_spin_text;
use crate::interface::tab_row::*;
use crate::interface::track_bar::*;
use crate::interface::window_tree::Face;
use crate::interface::{check_box, vision};
use crate::math::{color::Color, Rect, Vec2};
use core::ffi::CStr;
use core::ptr::{null, null_mut};

windows! {
    List: "CUIScrollView", List;
    Rows: "CUIListBox", ListBox;
    Row: "CUIListBoxItem", Row;
    MessageRow: "CUIListBoxItemMsgChain", MessageRow;
    Button: "CUIButton", PlainButton;
    ThreeLooks: "CUI3tButton", Button;
    Check: "CUICheckButton", Check;
    Spin: "CUICustomSpin", Spin;
    WholeSpin: "CUISpinNum", SpinWhole;
    FloatSpin: "CUISpinFlt", SpinFloat;
    NameSpin: "CUISpinText", SpinNames;
    Slider: "CUITrackBar", TrackBar;
    Choice: "CUIComboBox", Combo;
    Typing: "CUICustomEdit", TextField;
    Field: "CUIEditBox", Edit;
    Tabs: "CUITabControl", Tabs;
    Tab: "CUITabButton", Tab;
    Message: "CUIMessageBox", MessageBox;
    MessageDialog: "CUIMessageBoxEx", Dialog, BoxDialog, make_dialog;
    Bar: "CUIProgressBar", Bar;
    Menu: "CUIPropertiesBox", PopUp;
    Wheel: "CUIMMShniaga", Window, Wheel, menu_wheel::make;
    /// It is made with more than nothing.
    Vision: "CUIBinocularsVision", Window, Vision, || Face::NONE;
    MapInfo: "CUIMapInfo", Window, MapInfo, map_info::make;
}
derived!(Row MessageRow);
pub struct GameKinds([u8; 0]);
/// `COptionsManager`. There is nothing in it.
#[derive(Clone, Copy)]
pub struct Settings(#[allow(dead_code)] u8);
known!(GameKinds = "GAME_TYPE@", Settings = "CUIOptionsManagerScript@");

/// The [`crate::interface::own::Own`] of a window
unsafe fn held<T: Window>(window: *const T) -> *const Held {
    native::held(face(window))
}
unsafe fn new_row(kind: Kind, height: f32, me: *mut Weak) -> Face {
    let w = native::make_with(kind, null_mut(), height);
    native::belongs_to_script(w, me);
    w
}
/// A row, which can be one that a script has derived
fn shown_row(face: Face) -> Theirs<Row> {
    Theirs(face.as_ptr().cast())
}

/// The list in a [`Choice`]
unsafe fn list_of(choice: *mut Choice) -> *const Held {
    held::<Rows>(xr_rs_combo_list(held(choice)).as_ptr().cast())
}
/// What the row says, null for no row
unsafe fn row_words(list: *const Held, number: u32) -> Text {
    let rows = xr_rs_list_inside(list).children();
    Text(rows.get(number as usize).and_then(|&face| row::<crate::interface::list_box::Row>(face)).map_or(null(), |row| row.words()))
}
unsafe fn scrolled(list: *const List) -> [i32; 3] {
    let mut to = [0; 3];
    xr_rs_list_scrolled(held(list), &mut to);
    to
}

/// Changes what the bar shows, and paints it.
unsafe fn bar(bar: *mut Bar, change: impl FnOnce(&mut Gauge, Vec2) -> Option<u32>) -> Nothing {
    if let Some(color) = change(&mut *native::face::xr_rs_window_gauge(face(bar)), face(bar).size()) {
        paint(bar, color);
    }
    Nothing
}
unsafe fn paint(bar: *mut Bar, color: u32) {
    Control::of(Kind::Static, native::face::xr_rs_window_filling(face(bar))).tint(color);
}

/// # Safety
/// `l` is open.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_controls(l: *mut State) {
    lists(l);
    buttons(l);
    numbers(l);
    typing(l);
    boxes(l);
    others(l);
}

unsafe fn lists(l: *mut State) {
    type P = *mut List;
    List::made(c"CUIScrollView")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"AddWindow", vec![overload(|p: P, item: Pointer<Plain>, belongs_to_it: bool| done(xr_rs_list_add(held(p), face(item.0), belongs_to_it)))]),
            (c"RemoveWindow", vec![overload(|p: P, item: Pointer<Plain>| done(xr_rs_list_remove(held(p), face(item.0))))]),
            (c"Clear", vec![overload(|p: P| done(xr_rs_list_clear(held(p), face(p))))]),
            (c"ScrollToBegin", vec![overload(|p: P| done(xr_rs_list_to_end(held(p), face(p), false)))]),
            (c"ScrollToEnd", vec![overload(|p: P| done(xr_rs_list_to_end(held(p), face(p), true)))]),
            (c"GetMinScrollPos", vec![overload(|p: P| f64::from(scrolled(p)[0]))]),
            (c"GetMaxScrollPos", vec![overload(|p: P| f64::from(scrolled(p)[1]))]),
            (c"GetCurrentScrollPos", vec![overload(|p: P| f64::from(scrolled(p)[2]))]),
            (c"SetFixedScrollBar", vec![overload(|p: P, on: bool| done(xr_rs_list_set_has_bar(held(p), on)))]),
            (c"SetScrollPos", vec![overload(|p: P, to: i32| done(xr_rs_list_scroll_to(held(p), face(p), to)))]),
        ])
        .register(l, None);

    type R = *mut Rows;
    Rows::made(c"CUIListBox")
        .derived_from::<List>(0)
        .functions(vec![
            (c"ShowSelectedItem", vec![overload(|p: R, on: bool| done(Control::of(Kind::ListBox, face(p)).show(on)))]),
            (c"RemoveAll", vec![overload(|p: R| done(xr_rs_list_clear(held(p), face(p))))]),
            (c"GetSize", vec![overload(|p: R| xr_rs_list_inside(held(p)).children().len() as f64)]),
            (c"GetSelectedItem", vec![overload(|p: R| shown_row(xr_rs_rows_chosen(held(p))))]),
            (c"GetSelectedIndex", vec![overload(|p: R| f64::from(chosen_number(held(p))))]),
            (c"SetSelectedIndex", vec![overload(|p: R, number: u32| done(choose(held(p), number)))]),
            (c"SetItemHeight", vec![overload(|p: R, height: f32| done(Held::own::<crate::interface::scroll::List>(held(p)).look().borrow_mut().height = height))]),
            (c"GetItemHeight", vec![overload(|p: R| Held::own::<crate::interface::scroll::List>(held(p)).look().borrow().height)]),
            (c"GetItemByIndex", vec![overload(|p: R, number: i32| shown_row(xr_rs_rows_at(held(p), number as u32)))]),
            (c"GetItem", vec![overload(|p: R, number: u32| {
                Pointer::<Plain>(xr_rs_list_inside(held(p)).children().get(number as usize).map_or(null_mut(), |item| item.as_ptr().cast()))
            })]),
            (c"RemoveItem", vec![overload(|p: R, item: Pointer<Plain>| done(xr_rs_list_remove(held(p), face(item.0))))]),
            (c"AddTextItem", vec![overload(|p: R, text: Text| shown_row(xr_rs_rows_add(held(p), face(p), text.0)))]),
            (c"AddExistingItem", vec![overload(|p: R, row: Adopted<Row>| done(xr_rs_rows_add_made(held(p), face(p), face(row.0))))]),
        ])
        .register(l, None);

    type I = *mut Row;
    Row::whole(c"CUIListBoxItem")
        .derived_from::<Line>(0)
        .made_for_script_by(|height: f32| move |me| new_row(Kind::Row, height, me).as_ptr().cast::<Row>())
        .adopted_by(Some(adopt::<Row>))
        .functions(vec![
            (c"GetTextItem", vec![overload(|p: I| window::<Words>(xr_rs_row_text(held(p))))]),
            (c"AddTextField", vec![overload(|p: I, text: Text, width: f32| window::<Words>(xr_rs_row_append_text(held(p), face(p), text.0, width)))]),
            (c"AddIconField", vec![overload(|p: I, width: f32| window::<Picture>(xr_rs_row_append_picture(held(p), face(p), width)))]),
            (c"SetTextColor", vec![overload(|p: I, color: u32| done(Control::of(Kind::Text, xr_rs_row_text(held(p))).text_color(color)))]),
            (c"GetTAG", vec![overload(|p: I| f64::from((*xr_rs_row_numbers(held(p))).tag))]),
            (c"SetTAG", vec![overload(|p: I, tag: u32| done((*xr_rs_row_numbers(held(p))).tag = tag))]),
        ])
        .register(l, None);
    MessageRow::whole(c"CUIListBoxItemMsgChain")
        .derived_from::<Row>(0)
        .made_for_script_by(|height: f32| move |me| new_row(Kind::MessageRow, height, me).as_ptr().cast::<MessageRow>())
        .adopted_by(Some(adopt::<MessageRow>))
        .register(l, None);

    type C = *mut Choice;
    Choice::made(c"CUIComboBox")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"SetVertScroll", vec![overload(|p: C, on: bool| done(xr_rs_list_set_has_bar(list_of(p), on)))]),
            (c"SetListLength", vec![overload(|p: C, count: i32| done(xr_rs_combo_set_seen(held(p), count)))]),
            (c"CurrentID", vec![overload(|p: C| f64::from(xr_rs_combo_number(held(p))))]),
            (c"disable_id", vec![overload(|p: C, number: i32| done(xr_rs_combo_hide(held(p), number, true)))]),
            (c"enable_id", vec![overload(|p: C, number: i32| done(xr_rs_combo_hide(held(p), number, false)))]),
            (c"AddItem", vec![overload(|p: C, name: Text, number: i32| shown_row(xr_rs_combo_add(held(p), name.0, number)))]),
            (c"GetText", vec![overload(|p: C| Text(xr_rs_combo_text(held(p))))]),
            (c"GetTextOf", vec![overload(|p: C, number: i32| {
                let text = row_words(list_of(p), number as u32);
                if xr_rs_list_inside(list_of(p)).children().len() > number as u32 as usize { text } else { Text(c"".as_ptr()) }
            })]),
            (c"SetText", vec![overload(|p: C, text: Text| done(xr_rs_combo_set_text(held(p), text.0)))]),
            (c"ClearList", vec![overload(|p: C| done(xr_rs_combo_clear(held(p))))]),
            (c"SetCurrentOptValue", vec![overload(|p: C| done(xr_rs_setting_load(held(p))))]),
            (c"SetCurrentIdx", vec![overload(|p: C, number: u32| done(choose(list_of(p), number)))]),
            (c"GetCurrentIdx", vec![overload(|p: C| f64::from(chosen_number(list_of(p))))]),
        ])
        .register(l, None);
}
unsafe fn chosen_number(rows: *const Held) -> u32 {
    xr_rs_rows_number_of(rows, xr_rs_list_chosen(rows))
}
unsafe fn choose(rows: *const Held, number: u32) {
    xr_rs_list_choose(rows, xr_rs_rows_at(rows, number));
}

unsafe fn buttons(l: *mut State) {
    Button::made(c"CUIButton").derived_from::<Picture>(0).register(l, None);
    ThreeLooks::made(c"CUI3tButton").derived_from::<Button>(0).register(l, None);
    type P = *mut Check;
    Check::made(c"CUICheckButton")
        .derived_from::<ThreeLooks>(0)
        .functions(vec![
            (c"GetCheck", vec![overload(|p: *const Check| Control::of(Kind::Check, face(p)).is_pressed())]),
            (c"SetCheck", vec![overload(|p: P, on: bool| done(Control::of(Kind::Check, face(p)).press(on)))]),
            (c"SetVisualState", vec![overload(|p: P, look: i32| done(check_box::xr_rs_check_set_look(held(p), look)))]),
            (c"SetDependControl", vec![overload(|p: P, other: Pointer<Plain>| done(check_box::xr_rs_check_set_follower(held(p), face(other.0))))]),
        ])
        .register(l, None);

    type T = *mut Tabs;
    Tabs::made(c"CUITabControl")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"AddItem", vec![
                overload(|p: T, tab: Adopted<Tab>| {
                    xr_rs_tabs_take(held(p), face(tab.0));
                    true
                }),
                // For old scripts. Such a tab has no name.
                overload(|p: T, text: Text, texture: Text, at: ByValue<Vec2>, size: ByValue<Vec2>| {
                    let tab: *mut Tab = Tab::make().as_ptr().cast();
                    let button = Control::of(Kind::Button, face(tab));
                    button.button_init(at.0, size.0);
                    crate::interface::tab_button::xr_rs_tab_picture(held(tab), texture.0);
                    button.text(said(text.0));
                    xr_rs_tabs_take(held(p), face(tab));
                    true
                }),
            ]),
            (c"RemoveAll", vec![overload(|p: T| done(xr_rs_tabs_clear(held(p))))]),
            (c"AddTab", vec![overload(|p: T, name: Text, text: Text, behind: Text| xr_rs_tabs_add(held(p), name.0, text.0, behind.0))]),
            (c"SetTabIcon", vec![overload(|p: T, name: Text, picture: Text| xr_rs_tabs_set_icon(held(p), name.0, picture.0))]),
            (c"RecalcScroll", vec![overload(|p: T| done(xr_rs_tabs_measure(held(p))))]),
            (c"GetActiveId", vec![overload(|p: T| Text(xr_rs_tabs_chosen(held(p))))]),
            (c"GetTabsCount", vec![overload(|p: *const Tabs| f64::from(xr_rs_tabs_count(held(p))))]),
            (c"SetActiveTab", vec![overload(|p: T, name: Text| done(xr_rs_tabs_choose(held(p), name.0)))]),
            (c"GetButtonById", vec![overload(|p: T, name: Text| window::<Tab>(xr_rs_tabs_find(held(p), name.0)))]),
            (c"GetEnabled", vec![overload(|p: *const Tabs| xr_rs_tabs_listens(held(p)))]),
            (c"SetEnabled", vec![overload(|p: T, on: bool| done(xr_rs_tabs_listen(held(p), on)))]),
            (c"ResetTab", vec![overload(|p: T| done(xr_rs_tabs_choose_none(held(p))))]),
        ])
        .register(l, None);
    Tab::made(c"CUITabButton").derived_from::<Button>(0).register(l, None);
}

unsafe fn numbers(l: *mut State) {
    Spin::whole(c"CUICustomSpin")
        .derived_from::<Plain>(0)
        .functions(vec![(c"GetText", vec![overload(|p: *mut Spin| Text(xr_rs_spin_text(held(p))))])])
        .register(l, None);
    WholeSpin::made(c"CUISpinNum").derived_from::<Spin>(0).register(l, None);
    FloatSpin::made(c"CUISpinFlt").derived_from::<Spin>(0).register(l, None);
    NameSpin::made(c"CUISpinText").derived_from::<Spin>(0).register(l, None);

    type P = *mut Slider;
    Slider::made(c"CUITrackBar")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"GetCheck", vec![overload(|p: P| xr_rs_track_bar_whole(held(p)) != 0)]),
            (c"SetCheck", vec![overload(|p: P, on: bool| done(xr_rs_track_bar_check(held(p), on)))]),
            (c"GetIValue", vec![overload(|p: P| f64::from(xr_rs_track_bar_whole(held(p))))]),
            (c"GetFValue", vec![overload(|p: P| xr_rs_track_bar_float(held(p)))]),
            (c"SetIValue", vec![overload(|p: P, to: i32| done(xr_rs_track_bar_set_whole(held(p), to)))]),
            (c"SetFValue", vec![overload(|p: P, to: f32| done(xr_rs_track_bar_set_float(held(p), to)))]),
            (c"SetStep", vec![overload(|p: P, step: f32| done(xr_rs_track_bar_set_step(held(p), step)))]),
            (c"GetInvert", vec![overload(|p: *const Slider| xr_rs_track_bar_is_inverted(held(p)))]),
            (c"SetInvert", vec![overload(|p: P, on: bool| done(xr_rs_track_bar_invert(held(p), on)))]),
            (c"SetOptIBounds", vec![overload(|p: P, least: i32, most: i32| done(xr_rs_track_bar_set_whole_bounds(held(p), least, most)))]),
            (c"SetOptFBounds", vec![overload(|p: P, least: f32, most: f32| done(xr_rs_track_bar_set_float_bounds(held(p), least, most)))]),
            (c"SetCurrentValue", vec![overload(|p: P| done(xr_rs_setting_load(held(p))))]),
        ])
        .register(l, None);

    type B = *mut Bar;
    unsafe fn gauge<'a>(bar: B) -> &'a mut Gauge {
        &mut *native::face::xr_rs_window_gauge(face(bar))
    }
    Bar::made(c"CUIProgressBar")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"SetProgressPos", vec![overload(|p: B, to: f32| bar(p, |gauge, size| gauge.set(to, false, size)))]),
            (c"SetProgressPosInstant", vec![overload(|p: B, to: f32| bar(p, |gauge, size| gauge.set(to, true, size)))]),
            (c"GetProgressPos", vec![overload(|p: B| gauge(p).target)]),
            (c"GetRange_min", vec![overload(|p: B| gauge(p).low)]),
            (c"GetRange_max", vec![overload(|p: B| gauge(p).high)]),
            (c"SetRange", vec![overload(|p: B, low: f32, high: f32| {
                bar(p, |gauge, size| {
                    (gauge.low, gauge.high) = (low, high);
                    gauge.fit(size)
                })
            })]),
            (c"ShowBackground", vec![overload(|p: B, on: bool| done(gauge(p).has_background = on))]),
            (c"SetColor", vec![overload(|p: B, color: u32| done(paint(p, color)))]),
            (c"UseColor", vec![overload(|p: B, on: bool| done(gauge(p).is_colored = on))]),
            // All three change the same color, since they came to scripts.
            (c"SetMinColor", vec![overload(set_color)]),
            (c"SetMiddleColor", vec![overload(set_color)]),
            (c"SetMaxColor", vec![overload(set_color)]),
            (c"GetProgressStatic", vec![overload(|p: B| window::<Picture>(native::face::xr_rs_window_filling(face(p))))]),
            (c"GetSnapNoDelay", vec![overload(|p: B| gauge(p).snaps)]),
            (c"SetSnapNoDelay", vec![overload(|p: B, on: bool| done(gauge(p).snaps = on))]),
            (c"SnapProgressPos", vec![overload(|p: B| done(gauge(p).now = gauge(p).target))]),
        ])
        .register(l, None);
}
fn set_color(bar: *mut Bar, color: u32) -> Nothing {
    // SAFETY: it is a bar.
    done(unsafe { (*native::face::xr_rs_window_gauge(face(bar))).colors[0] = Color::from_u32(color) })
}

unsafe fn typing(l: *mut State) {
    type P = *mut Typing;
    Typing::whole(c"CUICustomEdit")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"SetText", vec![overload(|p: P, text: Text| done(xr_rs_edit_set_text(held(p), text.0)))]),
            (c"GetText", vec![overload(|p: *const Typing| Text(xr_rs_edit_text(held(p))))]),
            (c"CaptureFocus", vec![overload(|p: P, on: bool| done(xr_rs_edit_type_here(held(p), on)))]),
            (c"SetNextFocusCapturer", vec![overload(|p: P, next: Pointer<Typing>| done(xr_rs_edit_set_next(held(p), face(next.0))))]),
        ])
        .register(l, None);
    Field::made(c"CUIEditBox")
        .derived_from::<Typing>(0)
        .functions(vec![(c"InitTexture", vec![overload(|p: *mut Field, name: Text| {
            done(Control::of(Kind::Line, xr_rs_edit_background(held(p))).frame_picture(said(name.0)))
        })])])
        .register(l, None);
}

impl Message {
    unsafe fn build(message: *mut Message, template: Text) {
        xr_rs_message_box_build(&*native::message_box_in(face(message)), face(message), template.0);
    }
}

unsafe fn boxes(l: *mut State) {
    unsafe fn inside<'a>(message: *const Message) -> &'a MessageBox {
        &*native::message_box_in(face(message))
    }
    type P = *mut Message;
    Message::made(c"CUIMessageBox")
        .derived_from::<Picture>(0)
        .functions(vec![
            (c"InitMessageBox", vec![overload(|p: P, template: Text| done(Message::build(p, template)))]),
            (c"SetText", vec![overload(|p: P, text: Text| done(xr_rs_message_box_set_text(inside(p), text.0)))]),
            (c"GetHost", vec![overload(|p: P| Text(xr_rs_message_box_host(inside(p))))]),
            (c"GetPassword", vec![overload(|p: P| Text(xr_rs_message_box_password(inside(p))))]),
        ])
        .register(l, None);

    type D = *mut MessageDialog;
    unsafe fn inside_of<'a>(dialog: *const MessageDialog) -> &'a MessageBox {
        &*box_in(face(dialog))
    }
    MessageDialog::made(c"CUIMessageBoxEx")
        .derived_from::<Dialog>(0)
        .functions(vec![
            (c"InitMessageBox", vec![overload(|p: D, template: Text| done(fill_dialog(face(p), said(template.0))))]),
            (c"SetText", vec![overload(|p: D, text: Text| done(xr_rs_message_box_set_text(inside_of(p), text.0)))]),
            (c"GetHost", vec![overload(|p: D| Text(xr_rs_message_box_host(inside_of(p))))]),
            (c"GetPassword", vec![overload(|p: D| Text(xr_rs_message_box_password(inside_of(p))))]),
        ])
        .register(l, None);

    type M = *mut Menu;
    Menu::made(c"CUIPropertiesBox")
        .derived_from::<Frame>(0)
        .functions(vec![
            (c"RemoveItem", vec![overload(|p: M, tag: u32| done(xr_rs_pop_up_remove_with_tag(held(p), tag)))]),
            (c"RemoveAll", vec![overload(|p: M| done(xr_rs_pop_up_clear(held(p))))]),
            // C++ took the two numbers for places in the memory, and the game ended.
            (c"Show", vec![overload(|p: M, x: i32, y: i32| {
                done(xr_rs_pop_up_show(held(p), face(p), &Rect::new(0.0, 0.0, 1024.0, 768.0), &Vec2::new(x as f32, y as f32)))
            })]),
            (c"ShowAt", vec![overload(|p: M, room: Rect, point: Vec2| done(xr_rs_pop_up_show(held(p), face(p), &room, &point)))]),
            (c"Hide", vec![overload(|p: M| done(xr_rs_pop_up_hide(held(p), face(p))))]),
            (c"GetSelectedItem", vec![overload(|p: M| shown_row(xr_rs_pop_up_clicked(held(p))))]),
            (c"AutoUpdateSize", vec![overload(|p: M| done(xr_rs_pop_up_fit(held(p), face(p))))]),
            (c"AddItem", vec![overload(|p: M, text: Text| add_line(p, text, 0)), overload(|p: M, text: Text, tag: u32| add_line(p, text, tag))]),
            (c"AddHeader", vec![overload(|p: M, text: Text| {
                xr_rs_pop_up_add_header(held(p), text.0);
                Nothing
            })]),
            (c"AddSubmenu", vec![overload(|p: M, label: Text| window::<Menu>(xr_rs_pop_up_add_menu(held(p), face(p), label.0)))]),
            (c"InitPropertiesBox", vec![overload(|p: M, at: ByValue<Vec2>, size: ByValue<Vec2>| {
                done(xr_rs_pop_up_init(held(p), face(p), &at.0, &size.0))
            })]),
        ])
        .register(l, None);
}
unsafe fn add_line(menu: *mut Menu, text: Text, tag: u32) -> bool {
    xr_rs_pop_up_add(held(menu), text.0, &Numbers { data: null_mut(), tag });
    true
}

unsafe fn others(l: *mut State) {
    type P = *mut Wheel;
    Wheel::whole(c"CUIMMShniaga")
        .derived_from::<Plain>(0)
        .constants(&[(c"epi_main", 0), (c"epi_new_game", 1), (c"epi_new_network_game", 2)])
        .functions(vec![
            (c"SetVisibleMagnifier", vec![overload(|p: P, on: bool| done(menu_wheel::show_magnifier(face(p), on)))]),
            (c"SetPage", vec![overload(|p: P, page: Choose, file: Text, path: Text| {
                done(menu_wheel::set_page(face(p), page.0 as u32, CStr::from_ptr(file.0), CStr::from_ptr(path.0)))
            })]),
            (c"ShowPage", vec![overload(|p: P, page: Choose| done(menu_wheel::show_page(face(p), page.0 as u32)))]),
        ])
        .register(l, None);

    type V = *mut Vision;
    unsafe fn look<'a>(vision: V) -> &'a mut vision::Look {
        vision::look(face(vision))
    }
    Vision::whole(c"CUIBinocularsVision")
        .derived_from::<Plain>(0)
        .made_there_by(|a: Text, b: Text, c: Text, d: Text, size: Vec2| new_vision(&[a, b, c, d], size))
        .made_there_by(|section: Text| vision::make_of(said(section.0)).as_ptr().cast::<Vision>())
        .functions(vec![
            (c"SetFrameColor", vec![overload(|p: V, color: u32| done(look(p).color = color))]),
            (c"SetSpeed", vec![overload(|p: V, speed: f32| done(look(p).speed = speed))]),
            (c"SetRelationColors", vec![overload(|p: V, friend: u32, neutral: u32, enemy: u32| {
                let look = look(p);
                (look.friend, look.neutral, look.enemy) = (friend, neutral, enemy);
                Nothing
            })]),
            (c"SetFoundSound", vec![overload(|p: V, path: Text| done(vision::set_sound(face(p), false, said(path.0))))]),
            (c"SetCatchSound", vec![overload(|p: V, path: Text| done(vision::set_sound(face(p), true, said(path.0))))]),
        ])
        .register(l, None);

    MapInfo::made(c"CUIMapInfo")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"Init", vec![overload(|p: *mut MapInfo, at: ByValue<Vec2>, size: ByValue<Vec2>| done(map_info::place(face(p), at.0, size.0)))]),
            (c"InitMap", vec![overload(|p: *mut MapInfo, map: Text, version: Text| done(map_info::show(face(p), map.0, version.0)))]),
        ])
        .register(l, None);

    type S = *mut Settings;
    Whole::<Settings>::new(c"COptionsManager")
        .made_by(|| Settings(0))
        .functions(vec![
            (c"SaveBackupValues", vec![overload(|_: S, group: Text| done(xr_rs_settings_do(Deed::Keep, group.0)))]),
            (c"SetCurrentValues", vec![overload(|_: S, group: Text| done(xr_rs_settings_do(Deed::Load, group.0)))]),
            (c"SaveValues", vec![overload(|_: S, group: Text| done(xr_rs_settings_do(Deed::Save, group.0)))]),
            (c"UndoGroup", vec![overload(|_: S, group: Text| done(xr_rs_settings_do(Deed::Undo, group.0)))]),
            (c"OptionsPostAccept", vec![overload(|_: S| done(xr_rs_settings_start_again()))]),
            (c"SendMessage2Group", vec![overload(|_: S, group: Text, message: Text| done(xr_rs_settings_tell(group.0, message.0)))]),
            (c"NeedSystemRestart", vec![overload(|_: S| xr_rs_settings_is_needed(Works::WithNewGame))]),
            (c"NeedVidRestart", vec![overload(|_: S| xr_rs_settings_is_needed(Works::WithNewPicture))]),
            (c"GetRendererName", vec![overload(|_: S, number: i32| renderer(number))]),
        ])
        .register(l, None);

    Whole::<GameKinds>::new(c"GAME_TYPE")
        .constants(&[
            (c"GAME_UNKNOWN", -1),
            (c"eGameIDDeathmatch", 2),
            (c"eGameIDTeamDeathmatch", 4),
            (c"eGameIDArtefactHunt", 8),
            (c"eGameIDCaptureTheArtefact", 16),
        ])
        .register(l, None);
}
/// What the console calls the renderer, "" if there are not so many
unsafe fn renderer(number: i32) -> Text {
    let mut at = renderer_names();
    let mut left = number;
    while !(*at).name.is_null() {
        if left == 0 {
            return Text((*at).name);
        }
        left = left.wrapping_sub(1);
        at = at.add(1);
    }
    Text(c"".as_ptr())
}
/// For a layout file that a script reads
pub(super) unsafe fn new_vision(corners: &[Text; 4], size: Vec2) -> *mut Vision {
    vision::make(corners.map(|name| said(name.0).to_owned()), size).as_ptr().cast()
}
