//! The C interface of what traders buy and sell. Keep it in step with `src/xrGame/xr_rs_trade.h`.

use super::carried_ffi::section;
use super::owner::Owner;
use super::prices::{all, all_there, forget_all, read_goods, supply, Trader, TraderKept};
use crate::configs;
use crate::object::Object;
use crate::stop::until_thrown;
use crate::weather_config::Config;
use core::ffi::{c_char, CStr};

const _: () = assert!(core::mem::size_of::<Trader>() == 12);

// The safety of all of these rests on the C++ side keeping to the header. While a price is made scripts are asked, which do
// not change what a trader buys and sells then; the C++ had references into its lists at the same time.

/// Null if the config threw
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_trader_new(config: &Config, name: *const c_char) -> Option<Box<TraderKept>> {
    let mut trader = None;
    xr_rs_traders_all(config);
    until_thrown(|| trader = Some(Box::new(TraderKept::new(&unsafe { section(config, name) }))));
    trader
}

/// The lists for all traders. Null if the config threw
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_traders_all(config: &Config) -> *mut TraderKept {
    let mut there = core::ptr::null_mut();
    until_thrown(|| there = all(|| TraderKept::new(&unsafe { section(config, c"trade".as_ptr()) })));
    there
}

/// The game is over.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_traders_end() {
    forget_all();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_trader_trades(trader: &TraderKept, list: u32, name: *const c_char) -> bool {
    trader.trades(all_there(), list as usize, unsafe { CStr::from_ptr(name) })
}

/// False if the config has no such section
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_trader_read(trader: &mut TraderKept, list: u32, config: &configs::Config, name: *const c_char) -> bool {
    read_goods(trader, list as usize, config, CStr::from_ptr(name))
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_trader_supply(who: Object, config: &configs::Config, name: *const c_char) {
    if let Some(owner) = Owner::of(who) {
        Owner::bag(owner).sell_useless();
    }
    supply(who, config, CStr::from_ptr(name));
}
