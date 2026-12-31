//! Pictures that mods show through a lane: `$user$bus_` and its name is a texture for every shader, and shows what
//! another one has. Ported from `bus_textures_update` in `dxRenderDeviceRender.cpp`.

use super::host::{string, text, Alias, Host, Now, Shown, NOTHING};
use crate::gpu::dx11::context::Object;

#[derive(Default)]
pub struct Slots {
    slots: Vec<Slot>,
    /// Which lanes they are of, see `ShaderBus::texture_serial`
    serial: u32,
}
struct Slot {
    alias: Alias,
    from: Shown,
    /// What the alias shows now
    surface: Object,
}

impl Slots {
    /// Once in a frame: other slots if a lane has another texture now. The others follow a texture whose surface is another one.
    pub fn update(&mut self, host: &'static Host, now: &Now, serial: u32) {
        if serial != self.serial {
            self.serial = serial;
            // The old ones keep their textures loaded until the new ones have them.
            let new = (0..).map_while(|i| host.lane_texture(i)).filter_map(|(id, name)| Self::make(host, id, name)).collect();
            let old = core::mem::replace(&mut self.slots, new);
            old.iter().for_each(|s| s.alias.show_nothing());
        }
        for s in &mut self.slots {
            let surface = s.from.look(now.frame);
            if surface != s.surface {
                s.alias.show_surface(surface);
                s.surface = surface;
            }
        }
    }
    fn make(host: &'static Host, id: super::host::Text, name: super::host::Text) -> Option<Slot> {
        // Safety: both are strings of the bus, which does not change meanwhile.
        let (id, name) = unsafe { (text(id), text(name)) };
        if name.is_empty() {
            return None;
        }
        let from = Shown::new(host, name)?;
        Some(Slot { alias: Alias::new(host, &string(&[b"$user$bus_", id.to_bytes()])), from, surface: NOTHING })
    }
    /// No surface may outlive a reset or the device.
    pub fn release(&mut self) {
        for s in &mut self.slots {
            s.alias.show_nothing();
            s.surface = NOTHING;
        }
    }
}
