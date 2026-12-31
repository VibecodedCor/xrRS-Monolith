//! The decisions of the game's interface (`src/xrGame/ui`): where things are, who
//! gets a click or a key, what fits where. The tree of windows, and pictures and frames, belong to Rust.
//! Textures, sounds and script callbacks stay in the C++ objects.
//!
//! [`window_tree`] is the tree of windows (`UIWindow.cpp`), [`drawing`] draws pictures and frames
//! (`UIStaticItem.cpp`, `UIFrameWindow.cpp`, `UIFrameLineWnd.cpp`), [`window`] its rules and `ui_base.cpp`, [`shelf`] the player's things in
//! their cells and [`grid`] where they are, [`scroll`] scroll bars and lists that scroll,
//! with their rules in [`list`], [`list_box`] lists of texts, [`pop_up`] the menus on a right click, [`map`] the maps of the PDA and the minimap
//! (`UIMap.cpp`, `UIMapWnd.cpp`), with their state in [`map_state`] and [`map_widget`], [`xml`] the values in the layout files (`UIXmlInit.cpp`),
//! [`menu`] the player's inventory with trade, body search and upgrades (`UIActorMenu*.cpp`),
//! [`hud`] what the player always sees (`UIMainIngameWnd.cpp`, `UIHudStatesWnd.cpp`), and what is shown there in [`hud_page`], its bars, scales
//! and marks of hits in [`gauges`] and what it remembers of the player in [`senses`], [`pda`]
//! news, tasks and ranking, with the pages in [`news_page`], [`task_page`] and [`ranking_page`], and [`messages`] on the screen, [`talk`] the
//! rules of the window for talking to someone and [`talk_page`] the window itself (`UITalkWnd.cpp`), [`controls`] and [`tabs`] what the main menu and
//! the options are made of (`UIMessageBox.cpp`, `UITabControl.cpp`), [`tab_row`] what
//! tabs remember, [`check_box`], [`spin`], [`track_bar`], [`edit_box`], [`combo_box`] and [`key_list`] the controls of settings ([`settings`]), [`items`] what is
//! told about an item, and numbers of its icon, and
//! [`main_menu`] the main menu, [`menu_wheel`] its buttons and wheel, [`open_dialogs`] the dialogs that are open, [`game_windows`] all that is over the game
//! and what opens and closes it.
//!
//! [`screens`] tutorials and other small screens (`UIGameTutorial.cpp`).

pub mod button;
pub mod captions;
pub mod check_box;
pub mod combo_box;
pub mod controls;
pub mod device_screen;
pub mod drawing;
pub mod edit_box;
pub mod game_windows;
pub mod gauges;
mod gauges_ffi;
pub mod grid;
pub mod hints;
pub mod hit_marks;
mod hud;
mod hud_ffi;
pub mod hud_page;
pub mod item_card;
pub mod items;
pub mod key_list;
pub mod layout;
pub mod lights;
pub mod list;
pub mod list_box;
pub mod looks;
pub mod main_menu;
pub mod map;
pub mod map_doors;
pub mod map_game;
pub mod map_hint;
pub mod map_info;
pub mod map_marks;
pub mod map_spot;
pub mod map_state;
pub mod map_view;
pub mod map_widget;
pub mod map_window;
pub mod menu;
pub mod menu_wheel;
pub mod message_box;
pub mod messages;
pub mod model_icon;
pub mod motion_icon;
pub mod native;
pub mod news;
pub mod news_page;
pub(crate) mod game_host;
pub mod open_dialogs;
pub mod overlay;
pub mod own;
pub mod page;
pub mod pda;
pub mod pda_ffi;
pub mod pda_window;
pub mod person_card;
pub mod player_menu;
pub mod player_state;
pub mod pop_up;
pub mod ranking_page;
pub mod screen;
mod screens;
pub mod shared;
pub mod shelf;
pub mod things;
pub mod textures;
pub mod tutorial;
pub mod tutorial_run;
pub mod senses;
pub mod settings;
pub mod spin;
pub mod track_bar;
pub mod scroll;
pub mod tab_row;
pub mod tab_button;
pub mod tabs;
pub mod talk;
pub mod talk_page;
pub mod task_page;
pub mod upgrade_page;
pub mod vision;
pub mod window;
mod window_ffi;
pub mod window_tree;
pub mod xml;
pub mod zone_map;
