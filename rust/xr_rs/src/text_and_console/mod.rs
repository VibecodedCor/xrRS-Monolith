//! The console and the texts the player reads.
//!
//! [`console`] are the rules of the console (`XR_IOConsole*.cpp` and
//! `xr_ioc_cmd.h` in `src/xrEngine`): what a typed line means, which values a
//! command takes, how a value is written to `user.ltx`, the suggestions and the
//! history. [`console_view`] is what it shows, and [`console_window`] its window. [`numbers`] are the ways of reading and writing numbers that only
//! these need. [`string_table`] is the table of translated texts
//! (`CStringTable`), and [`ui_text`] measures texts and breaks
//! them into lines (`GameFont.cpp`, `MbHelpers.cpp`); [`font_file`] reads the fonts and [`game_font`] writes with them. [`text_block`] is the text of a window
//! (`src/xrGame/ui/UILines.cpp`).
//! [`lua_xml`] makes tables for the scripts of XML files, and text of the tables.
//! [`xml_tree`] is the engine's own reader of XML files (`src/xrXMLParser`), and [`xml_files`] puts files together before and finds
//! nodes behind it. [`xml_items`] finds in them what has an id.

pub mod console;
pub mod console_ffi;
pub mod console_view;
pub mod console_window;
pub mod font_file;
pub mod game_font;
pub mod lua_xml;
pub mod numbers;
pub mod settings;
pub mod string_table;
pub mod text_block;
pub mod ui_text;
mod ui_text_ffi;
pub mod values;
pub mod xml_files;
pub mod xml_items;
pub mod xml_tree;
