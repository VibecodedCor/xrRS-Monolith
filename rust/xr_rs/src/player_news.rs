//! The news that the player has got, with what was said in talks: how they come at once or later, and the list for the PDA,
//! which [`known`] keeps and saves.
//! Port of `game_news.cpp` and `actor_communication.cpp`.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

#![allow(clippy::missing_safety_doc)]

use crate::alife::known;
use crate::creatures;
use crate::engine_device;
use crate::interface::game_windows;
use crate::interface::messages;
use crate::interface::native::game_time;
use crate::player_update::Update;
use std::ffi::CString;
use std::sync::Arc;

/// `GAME_NEWS_DATA::eNewsType`
pub const NEWS: u32 = 0;
pub const TALK: u32 = 1;
/// `DEFAULT_NEWS_SHOW_TIME`, in milliseconds
const SHOW_TIME: i32 = 5000;

/// `GAME_NEWS_DATA`
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub kind: u32,
    /// Names of texts, or texts
    pub caption: CString,
    pub text: CString,
    pub picture: CString,
    /// When the player got it
    pub time: u64,
    /// How long it stays on the screen, in milliseconds
    pub show_time: i32,
}

impl News {
    pub fn new(kind: u32, caption: CString, text: CString, picture: CString) -> News {
        News { kind, caption, text, picture, time: 0, show_time: SHOW_TIME }
    }
}

/// Nothing else of the game is to be asked in `act`.
unsafe fn with_list<R>(act: impl FnOnce(&mut Vec<Arc<News>>) -> R) -> R {
    known::with_news(creatures::actor().id(), act)
}

/// In the order of the list, as they are now
pub unsafe fn all() -> Vec<Arc<News>> {
    with_list(|all| all.clone())
}

/// Puts them into another order.
pub unsafe fn arrange(order: &[u32]) {
    with_list(|all| *all = order.iter().map(|&place| all[place as usize].clone()).collect());
}

/// The player gets it now, without a word on the screen.
pub unsafe fn note(news: News) -> Arc<News> {
    let news = Arc::new(News { time: game_time(), ..news });
    with_list(|all| all.push(news.clone()));
    news
}

/// `AddGameNews`: it is shown, too.
pub unsafe fn add(news: News) {
    let news = note(news);
    if let Some(windows) = game_windows::now() {
        messages::add(windows.message_window(), &news);
        game_windows::update_pda();
    }
}

/// `AddGameNews_deffered`: after so many milliseconds
pub unsafe fn add_later(update: &mut Update, news: News, delay: i32) {
    let time = (*engine_device::data()).time.global_ms.wrapping_add(delay as u32);
    update.news_wait(news, time);
}

/// What is said about news of this time is something else now. False if there are none.
pub unsafe fn change(time: u64, caption: CString, text: CString, picture: CString) -> bool {
    with_list(|all| {
        let news = all.iter_mut().find(|news| news.time == time);
        news.map(|news| *news = Arc::new(News { caption, text, picture, ..(**news).clone() })).is_some()
    })
}

/// `UpdateDefferedMessages`: those that have waited long enough come.
///
/// # Safety
/// `update` is that of the player.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_player_news_come(update: *mut Update) {
    let now = (*engine_device::data()).time.global_ms;
    while let Some(news) = (*update).news_due(now) {
        add(news);
    }
}
