//! The graphics card: its device, its queue of orders, and how far it has come with them.

use super::heaps::Slots;
use super::memory::{Gone, Memory, Piece, Pieces, Waiting};
use super::objects::{AdapterDesc, Answer};
use super::picture::Nothing;
use super::pipelines::Pipelines;
use ash::{ext, khr, vk, Device, Entry, Instance};
use core::ffi::{c_char, c_void, CStr};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock, PoisonError};

/// What Vulkan, or the loader of it, says when it can't
#[derive(Clone, Copy, PartialEq)]
pub struct Failed(pub vk::Result);
pub type Result<T> = core::result::Result<T, Failed>;
impl From<vk::Result> for Failed {
    fn from(it: vk::Result) -> Self {
        if it == vk::Result::ERROR_DEVICE_LOST {
            if let Some(gpu) = GPU.get() {
                gpu.is_lost.store(true, SeqCst);
            }
        }
        Self(it)
    }
}
impl core::fmt::Debug for Failed {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}
impl core::fmt::Display for Failed {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{:?} ({})", self.0, self.0)
    }
}
/// As the files that `dx12` has too want to ask for the number
impl Failed {
    pub fn code(self) -> Code {
        Code(match self.0 {
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY | vk::Result::ERROR_OUT_OF_HOST_MEMORY => 0x8007_000E_u32 as i32, // E_OUTOFMEMORY
            vk::Result::ERROR_DEVICE_LOST => 0x887A_0005_u32 as i32,                                                 // DXGI_ERROR_DEVICE_REMOVED
            vk::Result::ERROR_MEMORY_MAP_FAILED => 0x8007_0057_u32 as i32,                                           // E_INVALIDARG
            _ => 0x8000_4005_u32 as i32,                                                                             // E_FAIL
        })
    }
}
pub struct Code(pub Answer);

/// Orders go to the graphics card in batches, which are numbered from 1. Loads of textures and buffers have batches of their own,
/// for other threads make them.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Batch {
    pub draws: u64,
    pub uploads: u64,
}

/// Batches of one kind
pub struct Counter {
    fence: vk::Semaphore,
    /// The number of the batch that is written down now
    now: AtomicU64,
}
impl Counter {
    unsafe fn new(device: &Device) -> Result<Self> {
        let mut kind = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE).initial_value(0);
        Ok(Self { fence: device.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut kind), None)?, now: AtomicU64::new(1) })
    }
    pub fn now(&self) -> u64 {
        self.now.load(SeqCst)
    }
    /// A graphics card that is gone is done with everything.
    pub fn done(&self) -> u64 {
        // SAFETY: a plain call
        unsafe { gpu().device.get_semaphore_counter_value(self.fence) }.map_err(Failed::from).unwrap_or(u64::MAX)
    }
    /// Who waits for this one has to have sent it.
    pub unsafe fn wait(&self, number: u64) -> Result<()> {
        if self.done() >= number {
            return Ok(());
        }
        let (fences, numbers) = ([self.fence], [number]);
        Ok(gpu().device.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&fences).values(&numbers), u64::MAX)?)
    }
}

/// What a batch waits for before it touches the picture of the window, and what it tells when it is done
#[derive(Clone, Copy)]
pub struct Shown {
    pub is_ours: vk::Semaphore,
    pub is_drawn: vk::Semaphore,
}

/// Lists of orders, and the memory for them, which can be used again once their batch is done
pub struct Pool {
    pool: vk::CommandPool,
    lists: Vec<vk::CommandBuffer>,
    used: usize,
}
impl Pool {
    unsafe fn new(device: &Device, family: u32) -> Result<Self> {
        let pool = device.create_command_pool(&vk::CommandPoolCreateInfo::default().flags(vk::CommandPoolCreateFlags::TRANSIENT).queue_family_index(family), None)?;
        Ok(Self { pool, lists: vec![], used: 0 })
    }
    /// A list that has begun
    unsafe fn begin(&mut self, device: &Device) -> Result<vk::CommandBuffer> {
        if self.used == self.lists.len() {
            self.lists.extend(device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.pool).command_buffer_count(1))?);
        }
        let list = self.lists[self.used];
        self.used += 1;
        device.begin_command_buffer(list, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))?;
        Ok(list)
    }
    unsafe fn empty(&mut self, device: &Device) -> Result<()> {
        self.used = 0;
        Ok(device.reset_command_pool(self.pool, vk::CommandPoolResetFlags::empty())?)
    }
}
// SAFETY: one thread at a time has it.
unsafe impl Send for Pool {}

/// A list of orders that is written down now, and those that go to the graphics card together with it
pub struct Orders {
    pub list: vk::CommandBuffer,
    pool: Pool,
    /// Lists that come before this one in the batch, and the memory of those that other threads wrote
    lists: Vec<vk::CommandBuffer>,
    of_others: Vec<Pool>,
    /// By the batch that uses them
    before: VecDeque<(u64, Pool)>,
}
impl Orders {
    unsafe fn new(device: &Device, family: u32) -> Result<Self> {
        let mut pool = Pool::new(device, family)?;
        Ok(Self { list: pool.begin(device)?, pool, lists: vec![], of_others: vec![], before: VecDeque::new() })
    }
    /// Gives the orders so far to the graphics card, and begins anew.
    unsafe fn send(&mut self, gpu: &Gpu, as_batch: &Counter, shown: Option<Shown>) -> Result<u64> {
        gpu.device.end_command_buffer(self.list)?;
        let number = as_batch.now();
        let signal = |semaphore, value| vk::SemaphoreSubmitInfo::default().semaphore(semaphore).value(value).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS);
        let mut after = vec![signal(as_batch.fence, number)];
        let mut before = vec![];
        if let Some(shown) = shown {
            before.push(signal(shown.is_ours, 0));
            after.push(signal(shown.is_drawn, 0));
        }
        self.lists.push(self.list);
        let lists: Vec<_> = self.lists.drain(..).map(|list| vk::CommandBufferSubmitInfo::default().command_buffer(list)).collect();
        let batch = vk::SubmitInfo2::default().command_buffer_infos(&lists).wait_semaphore_infos(&before).signal_semaphore_infos(&after);
        {
            let queue = gpu.queue.lock().unwrap_or_else(PoisonError::into_inner);
            gpu.device.queue_submit2(*queue, &[batch], vk::Fence::null())?;
        }
        as_batch.now.store(number + 1, SeqCst);
        if !self.of_others.is_empty() {
            gpu.pools().extend(self.of_others.drain(..).map(|pool| (number, pool)));
        }
        let mut next = match self.before.front() {
            Some((batch, _)) if *batch <= as_batch.done() => self.before.pop_front().unwrap().1,
            _ => Pool::new(&gpu.device, gpu.family)?,
        };
        next.empty(&gpu.device)?;
        self.before.push_back((number, core::mem::replace(&mut self.pool, next)));
        self.list = self.pool.begin(&gpu.device)?;
        Ok(number)
    }
    /// What another thread wrote comes now, and a new list for what comes after it.
    pub unsafe fn insert(&mut self, list: vk::CommandBuffer, pool: Pool) -> Result<()> {
        let device = &gpu().device;
        device.end_command_buffer(self.list)?;
        self.lists.extend([self.list, list]);
        self.of_others.push(pool);
        self.list = self.pool.begin(device)?;
        Ok(())
    }
    /// The list as it is, for [`insert`](Self::insert) of the thread that draws, and begins anew.
    pub unsafe fn take(&mut self) -> Result<(vk::CommandBuffer, Pool)> {
        let gpu = gpu();
        gpu.device.end_command_buffer(self.list)?;
        let done = gpu.draws.done();
        let known = {
            let mut all = gpu.pools();
            all.iter().position(|(batch, _)| *batch <= done).map(|i| all.swap_remove(i).1)
        };
        let mut next = match known {
            Some(pool) => pool,
            None => Pool::new(&gpu.device, gpu.family)?,
        };
        next.empty(&gpu.device)?;
        let list = core::mem::replace(&mut self.list, next.begin(&gpu.device)?);
        Ok((list, core::mem::replace(&mut self.pool, next)))
    }
}

struct Uploads {
    orders: Orders,
    /// Whether there is anything in them, and the bytes that wait
    is_empty: bool,
    size: u64,
    /// What is copied from, and the batch that does it
    pieces: VecDeque<(u64, Piece)>,
}
/// So much waits at most for the next picture.
const MOST_WAITING: u64 = 64 << 20;
/// And so many batches of that at most, when a level is loaded faster than the graphics card takes it
const LOADS_AHEAD: u64 = 3;

/// What this graphics card has that not every one does
#[derive(Clone, Copy, Debug)]
pub struct Has {
    /// Depths of 24 bits with a stencil
    pub depth_24: bool,
    /// Rules for infinity and the like in shaders
    pub strict: bool,
    /// Borders of any colour
    pub borders: bool,
    /// Textures that are mirrored once
    pub mirror_once: bool,
    pub counts: bool,
    pub two_sources: bool,
}

pub struct Gpu {
    _entry: Entry,
    pub instance: Instance,
    pub physical: vk::PhysicalDevice,
    pub device: Device,
    pub queue: Mutex<vk::Queue>,
    pub family: u32,
    pub push: khr::push_descriptor::Device,
    pub surface: khr::surface::Instance,
    pub window_surface: khr::win32_surface::Instance,
    pub chain: khr::swapchain::Device,
    /// Names for tools, if there is one
    pub names: Option<ext::debug_utils::Device>,
    pub limits: vk::PhysicalDeviceLimits,
    pub has: Has,
    pub draws: Counter,
    uploaded: Counter,
    uploads: Mutex<Uploads>,
    /// Of lists that other threads wrote, by the batch that uses them
    pools: Mutex<Vec<(u64, Pool)>>,
    pub memory: Memory,
    pub pieces: Pieces,
    waiting: Waiting,
    pub slots: Slots,
    pub pipelines: Pipelines,
    pub nothing: OnceLock<Nothing>,
    is_lost: AtomicBool,
}
// SAFETY: Vulkan lets all threads use the device; the queue and lists are behind locks.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

static GPU: OnceLock<Gpu> = OnceLock::new();
/// The one that [`open`] found
pub fn gpu() -> &'static Gpu {
    GPU.get().expect("the graphics card is there")
}

/// How many mistakes Vulkan's own checks found
pub static MISTAKES: AtomicU32 = AtomicU32::new(0);
/// What they find, if they were asked for, goes to the log, but not too often.
unsafe extern "system" fn complain(how: vk::DebugUtilsMessageSeverityFlagsEXT, _: vk::DebugUtilsMessageTypeFlagsEXT, what: *const vk::DebugUtilsMessengerCallbackDataEXT, _: *mut c_void) -> vk::Bool32 {
    const MOST: u32 = 5;
    static SAID: Mutex<Option<HashMap<i32, u32>>> = Mutex::new(None);
    let text = |p: *const c_char| if p.is_null() { Default::default() } else { CStr::from_ptr(p).to_string_lossy() };
    if how.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        MISTAKES.fetch_add(1, SeqCst);
    }
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    let times = said.get_or_insert_default().entry((*what).message_id_number).or_default();
    *times += 1;
    if *times <= MOST {
        super::events::say(&format!("! Vulkan check {}: {}", text((*what).p_message_id_name), text((*what).p_message)));
    }
    vk::FALSE
}

unsafe fn instance(checks: bool) -> core::result::Result<(Entry, Instance, bool), String> {
    let entry = Entry::load().map_err(|e| format!("there is no Vulkan on this computer: {e}"))?;
    let version = entry.try_enumerate_instance_version().ok().flatten().unwrap_or(vk::API_VERSION_1_0);
    if version < vk::API_VERSION_1_3 {
        return Err("Vulkan 1.3 is needed, a newer driver of the graphics card may have it".into());
    }
    const CHECKS: &CStr = c"VK_LAYER_KHRONOS_validation";
    let has_checks = checks && entry.enumerate_instance_layer_properties().unwrap_or_default().iter().any(|l| l.layer_name_as_c_str() == Ok(CHECKS));
    if checks && !has_checks {
        super::events::say("! No checks of Vulkan: the Vulkan SDK has them");
    }
    let known = entry.enumerate_instance_extension_properties(None).unwrap_or_default();
    let is_known = |name: &CStr| known.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
    let mut wanted = vec![khr::surface::NAME, khr::win32_surface::NAME];
    wanted.extend([ext::swapchain_colorspace::NAME, ext::debug_utils::NAME].into_iter().filter(|name| is_known(name)));
    let wanted: Vec<_> = wanted.into_iter().map(CStr::as_ptr).collect();
    let layers: Vec<_> = has_checks.then_some(CHECKS.as_ptr()).into_iter().collect();
    let about = vk::ApplicationInfo::default().application_name(c"Anomaly").engine_name(c"X-Ray").api_version(vk::API_VERSION_1_3);
    let info = vk::InstanceCreateInfo::default().application_info(&about).enabled_extension_names(&wanted).enabled_layer_names(&layers);
    let instance = entry.create_instance(&info, None).map_err(|e| format!("Vulkan does not start: {e:?}"))?;
    let has_names = is_known(ext::debug_utils::NAME);
    if checks && has_names {
        use vk::{DebugUtilsMessageSeverityFlagsEXT as How, DebugUtilsMessageTypeFlagsEXT as Of};
        let info = vk::DebugUtilsMessengerCreateInfoEXT::default().message_severity(How::ERROR | How::WARNING).message_type(Of::VALIDATION | Of::GENERAL).pfn_user_callback(Some(complain));
        let _ = ext::debug_utils::Instance::new(&entry, &instance).create_debug_utils_messenger(&info, None);
    }
    Ok((entry, instance, has_names))
}

/// The one that Windows means, or else one of its own memory
unsafe fn find(instance: &Instance, adapter: Option<&AdapterDesc>) -> core::result::Result<vk::PhysicalDevice, String> {
    let all = instance.enumerate_physical_devices().map_err(|e| format!("no graphics card can do Vulkan: {e:?}"))?;
    let worth = |card: &vk::PhysicalDevice| {
        let mut id = vk::PhysicalDeviceIDProperties::default();
        let mut about = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
        instance.get_physical_device_properties2(*card, &mut about);
        let about = about.properties;
        let is_same = adapter.is_some_and(|a| id.device_luid_valid != 0 && id.device_luid == core::mem::transmute::<[u32; 2], [u8; 8]>(a.luid));
        let is_like = adapter.is_some_and(|a| [a.vendor, a.device] == [about.vendor_id, about.device_id]);
        let kind = match about.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 2,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
            _ => 0,
        };
        (about.api_version >= vk::API_VERSION_1_3, is_same, is_like, kind)
    };
    all.into_iter().filter(|card| worth(card).0).max_by_key(worth).ok_or_else(|| "no graphics card can do Vulkan 1.3, a newer driver may have it".into())
}

/// Opens this graphics card, or any. It stays open until the program ends: what the engine holds may outlive its screen.
pub unsafe fn open(adapter: Option<&AdapterDesc>, checks: bool) -> core::result::Result<&'static Gpu, String> {
    if let Some(gpu) = GPU.get() {
        return Ok(gpu);
    }
    super::times::begin();
    let new = make(adapter, checks)?;
    let gpu = GPU.get_or_init(|| new);
    let nothing = Nothing::new().map_err(|e| e.to_string())?;
    gpu.nothing.get_or_init(|| nothing);
    Ok(gpu)
}
unsafe fn make(adapter: Option<&AdapterDesc>, checks: bool) -> core::result::Result<Gpu, String> {
    let (entry, instance, has_names) = instance(checks)?;
    let physical = find(&instance, adapter)?;
    let mut indexing = vk::PhysicalDeviceDescriptorIndexingProperties::default();
    let mut floats = vk::PhysicalDeviceFloatControlsProperties::default();
    let mut pushes = vk::PhysicalDevicePushDescriptorPropertiesKHR::default();
    let mut about = vk::PhysicalDeviceProperties2::default().push_next(&mut indexing).push_next(&mut floats).push_next(&mut pushes);
    instance.get_physical_device_properties2(physical, &mut about);
    let limits = about.properties.limits;
    let known = instance.enumerate_device_extension_properties(physical).unwrap_or_default();
    let is_known = |name: &CStr| known.iter().any(|e| e.extension_name_as_c_str() == Ok(name));

    let family = instance.get_physical_device_queue_family_properties(physical).iter().position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE));
    let family = family.ok_or("the graphics card has no queue that draws and computes")? as u32;

    // ---- what it has to have ----
    let mut f11 = vk::PhysicalDeviceVulkan11Features::default();
    let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default();
    let mut there = vk::PhysicalDeviceFeatures2::default().push_next(&mut f11).push_next(&mut f12).push_next(&mut f13);
    if is_known(ext::custom_border_color::NAME) {
        there = there.push_next(&mut border);
    }
    instance.get_physical_device_features2(physical, &mut there);
    let f = there.features;
    let mut missing: Vec<&str> = vec![];
    macro_rules! need {
        ($($of:ident.$name:ident)*) => {$( if $of.$name == 0 { missing.push(stringify!($name)); } )*};
    }
    need! {
        f.robust_buffer_access f.image_cube_array f.independent_blend f.geometry_shader f.fill_mode_non_solid f.depth_clamp f.depth_bias_clamp f.sampler_anisotropy
        f.texture_compression_bc f.occlusion_query_precise f.sample_rate_shading f.shader_storage_image_extended_formats f.shader_storage_image_read_without_format
        f.shader_storage_image_write_without_format f.shader_sampled_image_array_dynamic_indexing f.shader_storage_image_array_dynamic_indexing
        f.shader_clip_distance f.shader_image_gather_extended f11.shader_draw_parameters f12.runtime_descriptor_array f12.descriptor_binding_partially_bound
        f12.descriptor_binding_sampled_image_update_after_bind f12.descriptor_binding_storage_image_update_after_bind
        f12.descriptor_binding_uniform_texel_buffer_update_after_bind f12.descriptor_binding_storage_texel_buffer_update_after_bind
        f12.descriptor_binding_update_unused_while_pending f12.buffer_device_address f12.timeline_semaphore f12.scalar_block_layout
        f12.shader_uniform_texel_buffer_array_dynamic_indexing f12.shader_storage_texel_buffer_array_dynamic_indexing
        f13.dynamic_rendering f13.synchronization2 f13.shader_demote_to_helper_invocation f13.robust_image_access
    }
    for (name, is_there) in [
        ("VK_KHR_swapchain", is_known(khr::swapchain::NAME)),
        ("VK_KHR_push_descriptor", is_known(khr::push_descriptor::NAME) && pushes.max_push_descriptors >= 32),
        ("256 bytes of push constants", limits.max_push_constants_size >= 256),
    ] {
        if !is_there {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        return Err(format!("the graphics card or its driver does not have {}", missing.join(", ")));
    }

    let depth_24 = instance.get_physical_device_format_properties(physical, vk::Format::D24_UNORM_S8_UINT).optimal_tiling_features;
    let has = Has {
        depth_24: depth_24.contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT | vk::FormatFeatureFlags::SAMPLED_IMAGE),
        strict: floats.shader_signed_zero_inf_nan_preserve_float32 != 0,
        borders: border.custom_border_colors != 0 && border.custom_border_color_without_format != 0,
        mirror_once: f12.sampler_mirror_clamp_to_edge != 0,
        counts: f.pipeline_statistics_query != 0,
        two_sources: f.dual_src_blend != 0,
    };
    let core = vk::PhysicalDeviceFeatures {
        robust_buffer_access: 1,
        image_cube_array: 1,
        independent_blend: 1,
        geometry_shader: 1,
        dual_src_blend: f.dual_src_blend,
        fill_mode_non_solid: 1,
        depth_clamp: 1,
        depth_bias_clamp: 1,
        sampler_anisotropy: 1,
        texture_compression_bc: 1,
        occlusion_query_precise: 1,
        pipeline_statistics_query: f.pipeline_statistics_query,
        sample_rate_shading: 1,
        shader_storage_image_extended_formats: 1,
        shader_storage_image_read_without_format: 1,
        shader_storage_image_write_without_format: 1,
        shader_sampled_image_array_dynamic_indexing: 1,
        shader_storage_image_array_dynamic_indexing: 1,
        shader_clip_distance: 1,
        shader_image_gather_extended: 1,
        ..Default::default()
    };
    let mut use_11 = vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(true);
    let mut use_12 = vk::PhysicalDeviceVulkan12Features::default()
        .descriptor_indexing(f12.descriptor_indexing != 0)
        .runtime_descriptor_array(true)
        .descriptor_binding_partially_bound(true)
        .descriptor_binding_sampled_image_update_after_bind(true)
        .descriptor_binding_storage_image_update_after_bind(true)
        .descriptor_binding_uniform_texel_buffer_update_after_bind(true)
        .descriptor_binding_storage_texel_buffer_update_after_bind(true)
        .descriptor_binding_update_unused_while_pending(true)
        .shader_uniform_texel_buffer_array_dynamic_indexing(true)
        .shader_storage_texel_buffer_array_dynamic_indexing(true)
        .buffer_device_address(true)
        .timeline_semaphore(true)
        .scalar_block_layout(true)
        .sampler_mirror_clamp_to_edge(has.mirror_once);
    let mut use_13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true).synchronization2(true).shader_demote_to_helper_invocation(true).robust_image_access(true).maintenance4(f13.maintenance4 != 0);
    let mut use_border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default().custom_border_colors(true).custom_border_color_without_format(true);
    let mut names = vec![khr::swapchain::NAME.as_ptr(), khr::push_descriptor::NAME.as_ptr()];
    let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
    let mut info = vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&core).push_next(&mut use_11).push_next(&mut use_12).push_next(&mut use_13);
    if has.borders {
        names.push(ext::custom_border_color::NAME.as_ptr());
        info = info.push_next(&mut use_border);
    }
    let device = instance.create_device(physical, &info.enabled_extension_names(&names), None).map_err(|e| format!("Vulkan does not open the graphics card: {e:?}"))?;
    let made = || -> Result<_> {
        let slots = Slots::new(&device, &indexing)?;
        let pipelines = Pipelines::new(&device, slots.layout)?;
        Ok((slots, pipelines, Counter::new(&device)?, Counter::new(&device)?, Orders::new(&device, family)?))
    };
    let (slots, pipelines, draws, uploaded, orders) = made().map_err(|e| e.to_string())?;
    Ok(Gpu {
        queue: Mutex::new(device.get_device_queue(family, 0)),
        push: khr::push_descriptor::Device::new(&instance, &device),
        surface: khr::surface::Instance::new(&entry, &instance),
        window_surface: khr::win32_surface::Instance::new(&entry, &instance),
        chain: khr::swapchain::Device::new(&instance, &device),
        names: (checks && has_names).then(|| ext::debug_utils::Device::new(&instance, &device)),
        memory: Memory::new(&instance.get_physical_device_memory_properties(physical)),
        pieces: Pieces::default(),
        waiting: Waiting::default(),
        nothing: OnceLock::new(),
        uploads: Mutex::new(Uploads { orders, is_empty: true, size: 0, pieces: VecDeque::new() }),
        pools: Mutex::default(),
        is_lost: AtomicBool::new(false),
        _entry: entry,
        instance,
        physical,
        device,
        family,
        limits,
        has,
        draws,
        uploaded,
        slots,
        pipelines,
    })
}
/// Whether there is a graphics card for it. None is opened.
pub unsafe fn is_supported() -> core::result::Result<(), String> {
    if GPU.get().is_some() {
        return Ok(());
    }
    let (_entry, instance, _) = instance(false)?;
    let found = find(&instance, None).map(drop);
    instance.destroy_instance(None);
    found
}

impl Gpu {
    fn pools(&self) -> std::sync::MutexGuard<'_, Vec<(u64, Pool)>> {
        self.pools.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Nobody uses what was written down with it.
    pub fn give_back(&self, pool: Pool) {
        self.pools().push((0, pool));
    }
    pub unsafe fn orders(&self) -> Result<Orders> {
        Orders::new(&self.device, self.family)
    }
    /// Writes down how something gets its first contents, and keeps the piece they come from until that is done. Any thread
    pub unsafe fn upload(&self, size: u64, from: Option<Piece>, write: impl FnOnce(&Device, vk::CommandBuffer)) -> Result<()> {
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        write(&self.device, uploads.orders.list);
        uploads.is_empty = false;
        uploads.size += size;
        if let Some(from) = from {
            uploads.pieces.push_back((self.uploaded.now(), from));
        }
        if uploads.size >= MOST_WAITING {
            self.send_uploads(&mut uploads)?;
            self.uploaded.wait(self.uploaded.now().saturating_sub(LOADS_AHEAD))?;
        }
        Ok(())
    }
    unsafe fn send_uploads(&self, uploads: &mut Uploads) -> Result<()> {
        if !uploads.is_empty {
            (uploads.is_empty, uploads.size) = (true, 0);
            // All that comes after may read what was copied.
            use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
            let all = [vk::MemoryBarrier2::default().src_stage_mask(S::ALL_TRANSFER).src_access_mask(A::TRANSFER_WRITE).dst_stage_mask(S::ALL_COMMANDS).dst_access_mask(A::MEMORY_READ | A::MEMORY_WRITE)];
            self.device.cmd_pipeline_barrier2(uploads.orders.list, &vk::DependencyInfo::default().memory_barriers(&all));
            uploads.orders.send(self, &self.uploaded, None)?;
        }
        let done = self.uploaded.done();
        while uploads.pieces.front().is_some_and(|(batch, _)| *batch <= done) {
            self.pieces.give_back(uploads.pieces.pop_front().unwrap().1);
        }
        Ok(())
    }
    /// A batch of what is drawn, after all that was loaded before it
    pub unsafe fn send(&self, orders: &mut Orders, shown: Option<Shown>) -> Result<u64> {
        // Held to the end, so that no other thread loads anything meanwhile
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        self.send_uploads(&mut uploads)?;
        let number = orders.send(self, &self.draws, shown)?;
        // The batch of loads that is written down now has nothing in it, and is not sent until it has. What names it waits only for the one before.
        let (now, done) = (self.uploaded.now(), self.uploaded.done());
        let loaded = if done.saturating_add(1) >= now { now } else { done };
        self.waiting.clean(Batch { draws: self.draws.done(), uploads: loaded });
        Ok(number)
    }
    /// Lets go of something when all orders that may use it are done
    pub fn retire(&self, what: impl Into<Gone>) {
        self.waiting.add(Batch { draws: self.draws.now(), uploads: self.uploaded.now() }, what.into());
    }
    /// Why it is gone, if it is
    pub fn lost(&self) -> Option<String> {
        self.is_lost.load(SeqCst).then(|| "the graphics card was lost: its driver stopped or was changed".into())
    }
}
