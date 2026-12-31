//! What `gamedata/scripts/slaxml.script` does with every XML file of the game before mods change it, for the script: `xr_rs_xml`. The
//! tables of a text, and the text of the tables again. The rules are in [`crate::text_and_console::lua_xml`].

use super::lua::{lua, State, GLOBALS, NIL, STRING, TABLE};
use crate::text_and_console::lua_xml::{read, Step, Writer};
use core::ffi::c_int;
use core::slice::from_raw_parts;

/// Deepest table in a table when writing
const MAX_DEPTH: c_int = 250;

/// Room on Lua's stack for the tables that are open
const ROOM: c_int = MAX_DEPTH * 2 + 20;

/// Gives scripts the table.
pub unsafe fn offer(l: *mut State) {
    lua().push(l, b"xr_rs_xml");
    (lua().createtable)(l, 0, 3);
    for (name, function) in [(&b"mode"[..], mode as super::lua::CFunction), (b"read", read_tables), (b"write", write_tables)] {
        (lua().pushcclosure)(l, function, 0);
        set(l, name);
    }
    (lua().rawset)(l, GLOBALS);
}

/// `name` of the table below the top becomes what is at the top, which goes.
unsafe fn set(l: *mut State, name: &[u8]) {
    lua().push(l, name);
    (lua().insert)(l, -2);
    (lua().rawset)(l, -3);
}

/// The script once could be told to do it itself.
unsafe extern "C-unwind" fn mode(l: *mut State) -> c_int {
    lua().push(l, b"rust");
    1
}

unsafe fn text<'a>(l: *mut State, at: c_int) -> Option<&'a [u8]> {
    if (lua().kind)(l, at) != STRING {
        return None;
    }
    let mut length = 0;
    let text = (lua().tolstring)(l, at, &mut length);
    Some(from_raw_parts(text.cast(), length))
}

/// `read(xml, strip)`: the tables, and a list of those whose `el` is still to be made from what is in `<?name ... ?>`. Nothing if the
/// script has to read the file.
unsafe extern "C-unwind" fn read_tables(l: *mut State) -> c_int {
    let lua = lua();
    let Some(xml) = text(l, 1) else { return 0 };
    if (lua.checkstack)(l, ROOM) == 0 {
        return 0;
    }
    let Some(dom) = read(xml, (lua.toboolean)(l, 2) != 0) else { return 0 };

    let table = || (lua.createtable)(l, 0, 0);
    table();
    let instructions = (lua.gettop)(l);
    let mut instruction_count = 0;
    // Two places for each tag that is open: its table and its kids. They grow in the same steps as those of the script, so that pairs()
    // goes through them in the same order.
    table();
    let doc = (lua.gettop)(l);
    lua.push(l, b"!doc");
    set(l, b"el");
    table();
    (lua.pushvalue)(l, -1);
    (lua.insert)(l, -3);
    set(l, b"kids");
    (lua.insert)(l, -2);
    let mut places = vec![0]; // of the last kid, by depth

    for step in &dom.steps {
        let (is_tag, el) = match *step {
            Step::Open(el) => (true, el),
            Step::Text(el) | Step::Instruction(el) => (false, el),
            Step::Close => {
                lua.pop(l, 2);
                places.pop();
                continue;
            }
        };
        let kids = (lua.gettop)(l);
        let parent = kids - 1;
        table();
        lua.push(l, dom.bytes(el));
        set(l, b"el");
        if is_tag {
            table();
            (lua.pushvalue)(l, -1);
            (lua.insert)(l, -3);
            set(l, b"kids"); // the table is on top for now
        }
        (lua.pushvalue)(l, parent);
        set(l, b"parent");
        if matches!(step, Step::Instruction(_)) {
            instruction_count += 1;
            (lua.pushvalue)(l, -1);
            (lua.rawseti)(l, instructions, instruction_count);
        }
        if let Some(place) = places.last_mut() {
            *place += 1;
            if is_tag {
                (lua.pushvalue)(l, -1);
            }
            (lua.rawseti)(l, kids, *place);
        }
        if is_tag {
            (lua.insert)(l, -2);
            places.push(0);
        }
    }
    (lua.pushvalue)(l, doc);
    (lua.pushvalue)(l, instructions);
    2
}

/// `write(tables)`: the text, or nothing if the script has to write it
unsafe extern "C-unwind" fn write_tables(l: *mut State) -> c_int {
    let lua = lua();
    if (lua.checkstack)(l, ROOM) == 0 {
        return 0;
    }
    let mut text = Writer::default();
    (lua.pushvalue)(l, 1);
    let is_known = write(l, &mut text, 0);
    lua.pop(l, 1);
    if is_known {
        lua.push(l, &text.out);
    }
    is_known.into()
}

/// Fields are read without asking a metatable, so a table that has one is left to the script.
unsafe fn is_plain(l: *mut State, at: c_int) -> bool {
    if (lua().kind)(l, at) != TABLE {
        return false;
    }
    let has_metatable = (lua().getmetatable)(l, at) != 0;
    if has_metatable {
        lua().pop(l, 1);
    }
    !has_metatable
}

/// Writes the table at the top, which stays there. False if the script has to do it: then something is odd.
unsafe fn write(l: *mut State, to: &mut Writer, depth: c_int) -> bool {
    let lua = lua();
    if depth > MAX_DEPTH || !is_plain(l, -1) {
        return false;
    }
    lua.rawget_name(l, b"el");
    // The table keeps the text.
    let el = text(l, -1);
    lua.pop(l, 1);
    let Some(el) = el else { return false };
    let Some((&first, el)) = el.split_first() else { return depth > 0 };
    let is_tag = first == b'<';
    match first {
        b'#' => {
            to.text(el);
            return true;
        }
        b'?' => {
            to.instruction(el);
            return true;
        }
        b'<' => {}
        b'!' if depth == 0 => {}
        b'!' => return false,
        _ => return depth > 0, // the script passes over it
    }
    let kids = lua.rawget_name(l, b"kids");
    let mut is_known = is_tag && kids == NIL;
    if is_known {
        to.open(el, false);
    } else if is_plain(l, -1) {
        (lua.rawgeti)(l, -1, 1);
        let has_kids = (lua.kind)(l, -1) != NIL;
        lua.pop(l, 1);
        if is_tag {
            to.open(el, has_kids);
        }
        is_known = write_kids(l, to, depth);
        if is_tag && has_kids {
            to.close();
        }
    }
    lua.pop(l, 1);
    is_known
}

/// Writes each of the kids, which are at the top and stay there.
unsafe fn write_kids(l: *mut State, to: &mut Writer, depth: c_int) -> bool {
    for i in 1.. {
        (lua().rawgeti)(l, -1, i);
        let is_there = (lua().kind)(l, -1) != NIL;
        let is_known = !is_there || write(l, to, depth + 1);
        lua().pop(l, 1);
        if !is_there || !is_known {
            return is_known;
        }
    }
    true
}

/// Only this table, for `oracle/lua_xml`
#[cfg(not(windows))]
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_xml_offer(l: *mut State) {
    offer(l);
}
