//! The pictures that go to the monitor. What the engine draws to is a picture of its own; here it is copied to the next one that the
//! window shows, whatever size and format that has, and then shown.

use super::gpu::{gpu, Result, Shown};
use super::line;
use super::objects::{Object, Window};
use super::times::{self, Of};
use ash::vk;

/// A few more than frames can be on their way
const WAITS: usize = 4;

pub struct Chain {
    surface: vk::SurfaceKHR,
    window: Window,
    chain: vk::SwapchainKHR,
    pictures: Vec<vk::Image>,
    /// For each of them
    is_drawn: Vec<vk::Semaphore>,
    /// The batch that uses it
    is_ours: [(vk::Semaphore, u64); WAITS],
    next: usize,
    size: [u32; 2],
    format: vk::SurfaceFormatKHR,
    /// The format of our picture
    wanted: vk::Format,
    hdr10: bool,
    waits_for_monitor: bool,
    /// The window has changed, and it has to be made anew.
    is_old: bool,
}

/// The best one that there is: without waiting, or with the monitor
fn mode(there: &[vk::PresentModeKHR], waits: bool) -> vk::PresentModeKHR {
    use vk::PresentModeKHR as M;
    let wanted: &[M] = if waits { &[] } else { &[M::IMMEDIATE, M::MAILBOX] };
    wanted.iter().copied().find(|m| there.contains(m)).unwrap_or(M::FIFO)
}
fn format(there: &[vk::SurfaceFormatKHR], wanted: vk::Format, hdr10: bool) -> Option<vk::SurfaceFormatKHR> {
    use vk::{ColorSpaceKHR as C, Format as F};
    let space = if hdr10 { C::HDR10_ST2084_EXT } else { C::SRGB_NONLINEAR };
    let worth = |f: &vk::SurfaceFormatKHR| match f.format {
        it if it == wanted => 3,
        F::A2R10G10B10_UNORM_PACK32 | F::A2B10G10R10_UNORM_PACK32 if hdr10 => 2,
        F::B8G8R8A8_UNORM | F::R8G8B8A8_UNORM if !hdr10 => 2,
        _ => 0,
    };
    there.iter().copied().filter(|f| f.color_space == space && worth(f) != 0).max_by_key(worth)
}

impl Chain {
    /// `hdr10`: numbers for bright monitors. Without one that can show them it goes on without.
    pub unsafe fn new(window: Window, wanted: vk::Format, hdr10: bool) -> Result<Self> {
        windows::core::link!("kernel32.dll" "system" fn GetModuleHandleA(name: *const u8) -> isize);
        let info = vk::Win32SurfaceCreateInfoKHR::default().hwnd(window as isize).hinstance(GetModuleHandleA(core::ptr::null()));
        let surface = gpu().window_surface.create_win32_surface(&info, None)?;
        if !gpu().surface.get_physical_device_surface_support(gpu().physical, gpu().family, surface)? {
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED.into());
        }
        let mut is_ours = [(vk::Semaphore::null(), 0); WAITS];
        for of in &mut is_ours {
            of.0 = gpu().device.create_semaphore(&Default::default(), None)?;
        }
        let mut new = Self {
            surface,
            window,
            chain: vk::SwapchainKHR::null(),
            pictures: vec![],
            is_drawn: vec![],
            is_ours,
            next: 0,
            size: [0; 2],
            format: Default::default(),
            wanted,
            hdr10,
            waits_for_monitor: false,
            is_old: true,
        };
        new.choose_format()?;
        Ok(new)
    }
    unsafe fn choose_format(&mut self) -> Result<()> {
        let there = gpu().surface.get_physical_device_surface_formats(gpu().physical, self.surface)?;
        let mut found = format(&there, self.wanted, self.hdr10);
        if self.hdr10 && found.is_none() {
            super::events::say("HDR10 color space unsupported, failed to enable HDR10 output");
            (self.hdr10, found) = (false, format(&there, self.wanted, false));
        }
        self.format = found.or(there.first().copied()).ok_or(vk::Result::ERROR_FORMAT_NOT_SUPPORTED)?;
        Ok(())
    }
    pub fn window(&self) -> Window {
        self.window
    }
    /// Another size, or full screen: it is made anew before the next picture.
    pub fn changed(&mut self) {
        self.is_old = true;
    }
    /// False: the window is so small that it shows nothing.
    unsafe fn make(&mut self) -> Result<bool> {
        let (on, physical) = (&gpu().surface, gpu().physical);
        let can = on.get_physical_device_surface_capabilities(physical, self.surface)?;
        let size = if can.current_extent.width == u32::MAX { can.max_image_extent } else { can.current_extent };
        if size.width == 0 || size.height == 0 {
            return Ok(false);
        }
        let most = if can.max_image_count == 0 { u32::MAX } else { can.max_image_count };
        let there = on.get_physical_device_surface_present_modes(physical, self.surface)?;
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface)
            // One that is shown and two that are on their way
            .min_image_count((can.min_image_count + 1).max(3).min(most))
            .image_format(self.format.format)
            .image_color_space(self.format.color_space)
            .image_extent(size)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::TRANSFER_DST)
            .pre_transform(can.current_transform)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
            .present_mode(mode(&there, self.waits_for_monitor))
            .clipped(true)
            .old_swapchain(self.chain);
        let new = gpu().chain.create_swapchain(&info, None)?;
        self.let_go();
        self.chain = new;
        self.pictures = gpu().chain.get_swapchain_images(new)?;
        for _ in 0..self.pictures.len() {
            self.is_drawn.push(gpu().device.create_semaphore(&Default::default(), None)?);
        }
        (self.size, self.is_old) = ([size.width, size.height], false);
        Ok(true)
    }
    /// Nobody may be drawing to them, nor the monitor still wait for one.
    unsafe fn let_go(&mut self) {
        if self.chain != vk::SwapchainKHR::null() {
            {
                let queue = gpu().queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let _ = gpu().device.queue_wait_idle(*queue);
            }
            gpu().chain.destroy_swapchain(self.chain, None);
            self.is_drawn.drain(..).for_each(|s| gpu().device.destroy_semaphore(s, None));
            self.chain = vk::SwapchainKHR::null();
        }
    }
    /// The next picture of the window, or none if there is nothing to show it in
    unsafe fn take(&mut self) -> Result<Option<(u32, vk::Semaphore)>> {
        for _ in 0..3 {
            if self.is_old && !self.make()? {
                return Ok(None);
            }
            let (is_ours, batch) = self.is_ours[self.next];
            gpu().draws.wait(batch)?;
            match gpu().chain.acquire_next_image(self.chain, u64::MAX, is_ours, vk::Fence::null()) {
                Ok((number, is_odd)) => {
                    self.is_old = is_odd;
                    return Ok(Some((number, is_ours)));
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.is_old = true,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }
    /// Shows what was drawn to `from`, with all orders so far. `waits`: for the rhythm of the monitor
    pub unsafe fn show(&mut self, from: Object, waits: bool) -> Result<()> {
        let line = line::now();
        if self.waits_for_monitor != waits {
            (self.waits_for_monitor, self.is_old) = (waits, true);
        }
        let start = times::start();
        let taken = self.take()?;
        line.times.end(Of::Take, start);
        let Some((number, is_ours)) = taken else {
            let number = line.send();
            line.end_picture(number);
            return Ok(());
        };
        line.copy_to_window(from, self.pictures[number as usize], self.size, self.format.format == self.wanted);
        let is_drawn = self.is_drawn[number as usize];
        let batch = line.send_with(Some(Shown { is_ours, is_drawn }));
        self.is_ours[self.next].1 = batch;
        self.next = (self.next + 1) % WAITS;
        let start = times::start();
        let (after, chains, numbers) = ([is_drawn], [self.chain], [number]);
        let answer = {
            let queue = gpu().queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            gpu().chain.queue_present(*queue, &vk::PresentInfoKHR::default().wait_semaphores(&after).swapchains(&chains).image_indices(&numbers))
        };
        line.times.end(Of::Show, start);
        match answer {
            Ok(is_odd) => self.is_old |= is_odd,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.is_old = true,
            Err(e) => return Err(e.into()),
        }
        line.end_picture(batch);
        Ok(())
    }
}
impl Drop for Chain {
    fn drop(&mut self) {
        // SAFETY: the thread that draws closes the window, and has sent all orders.
        unsafe {
            self.let_go();
            let queue = gpu().queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = gpu().device.queue_wait_idle(*queue);
            self.is_ours.iter().for_each(|(s, _)| gpu().device.destroy_semaphore(*s, None));
            gpu().surface.destroy_surface(self.surface, None);
        }
    }
}
// SAFETY: only the thread of the window uses it.
unsafe impl Send for Chain {}

#[cfg(test)]
mod tests {
    use super::*;
    use vk::{ColorSpaceKHR as C, Format as F, PresentModeKHR as M};

    #[test]
    fn modes_and_formats() {
        assert_eq!([mode(&[M::FIFO, M::MAILBOX], false), mode(&[M::FIFO, M::IMMEDIATE], false), mode(&[M::FIFO, M::IMMEDIATE], true), mode(&[M::FIFO], false)], [M::MAILBOX, M::IMMEDIATE, M::FIFO, M::FIFO]);
        let all = [(F::B8G8R8A8_SRGB, C::SRGB_NONLINEAR), (F::B8G8R8A8_UNORM, C::SRGB_NONLINEAR), (F::A2B10G10R10_UNORM_PACK32, C::HDR10_ST2084_EXT)].map(|(format, color_space)| vk::SurfaceFormatKHR { format, color_space });
        assert_eq!(format(&all, F::R8G8B8A8_UNORM, false), Some(all[1]));
        assert_eq!(format(&all, F::A2B10G10R10_UNORM_PACK32, true), Some(all[2]));
        assert_eq!(format(&all[..2], F::A2B10G10R10_UNORM_PACK32, true), None);
    }
}
