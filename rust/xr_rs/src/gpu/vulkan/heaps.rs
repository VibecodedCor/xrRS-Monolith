//! Places for descriptors. All pictures, samplers and rows are in one large set that every shader sees. Each has its place there as long
//! as it lives, and a shader is only told the number of it.

use super::gpu::gpu;
use super::memory::Gone;
use super::translate::row;
use ash::{vk, Device};
use std::sync::{Mutex, PoisonError};

pub const KINDS: usize = 5;
/// What they are, by their [`row`], and how many there can be
const ALL: [(vk::DescriptorType, u32); KINDS] = [
    (vk::DescriptorType::SAMPLED_IMAGE, 200_000),
    (vk::DescriptorType::SAMPLER, 2048),
    (vk::DescriptorType::UNIFORM_TEXEL_BUFFER, 4096),
    (vk::DescriptorType::STORAGE_IMAGE, 4096),
    (vk::DescriptorType::STORAGE_TEXEL_BUFFER, 4096),
];

/// A place. It is free again when this goes and the graphics card is done with what was drawn with it.
pub struct Slot {
    pub number: u32,
    row: u32,
}
impl Drop for Slot {
    fn drop(&mut self) {
        // Samplers stay: there are only so many different ones.
        if self.row != row::SAMPLERS {
            gpu().retire(Gone::Slot(self.row, self.number));
        }
    }
}
#[derive(Default)]
struct OfKind {
    most: u32,
    next: u32,
    free: Vec<u32>,
}
pub struct Slots {
    pub layout: vk::DescriptorSetLayout,
    pub set: vk::DescriptorSet,
    all: [Mutex<OfKind>; KINDS],
    /// Samplers by what they are made of
    samplers: Mutex<std::collections::HashMap<[u32; 13], u32>>,
}
impl Slots {
    pub unsafe fn new(device: &Device, limits: &vk::PhysicalDeviceDescriptorIndexingProperties) -> ash::prelude::VkResult<Self> {
        let most = [
            limits.max_descriptor_set_update_after_bind_sampled_images.min(limits.max_per_stage_descriptor_update_after_bind_sampled_images),
            limits.max_descriptor_set_update_after_bind_samplers.min(limits.max_per_stage_descriptor_update_after_bind_samplers),
            // Together with the pictures
            u32::MAX,
            limits.max_descriptor_set_update_after_bind_storage_images.min(limits.max_per_stage_descriptor_update_after_bind_storage_images),
            u32::MAX,
        ];
        let texels = ALL[2].1;
        let mut counts: [u32; KINDS] = core::array::from_fn(|i| ALL[i].1.min(most[i]));
        counts[0] = counts[0].min(most[0].saturating_sub(texels)).min(limits.max_per_stage_update_after_bind_resources.saturating_sub(4 * texels)).max(1024);
        counts[3] = counts[3].min(most[3].saturating_sub(ALL[4].1).max(64));
        let bindings: Vec<_> = (0..KINDS)
            .map(|i| vk::DescriptorSetLayoutBinding::default().binding(i as u32).descriptor_type(ALL[i].0).descriptor_count(counts[i]).stage_flags(vk::ShaderStageFlags::ALL))
            .collect();
        let flags = [vk::DescriptorBindingFlags::UPDATE_AFTER_BIND | vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING; KINDS];
        let mut flags = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let info = vk::DescriptorSetLayoutCreateInfo::default().flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL).bindings(&bindings).push_next(&mut flags);
        let layout = device.create_descriptor_set_layout(&info, None)?;
        let sizes: Vec<_> = (0..KINDS).map(|i| vk::DescriptorPoolSize { ty: ALL[i].0, descriptor_count: counts[i] }).collect();
        let info = vk::DescriptorPoolCreateInfo::default().flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND).max_sets(1).pool_sizes(&sizes);
        let pool = device.create_descriptor_pool(&info, None)?;
        let set = device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&[layout]))?[0];
        Ok(Self { layout, set, all: counts.map(|most| Mutex::new(OfKind { most, ..Default::default() })), samplers: Mutex::default() })
    }
    fn new_slot(&self, row: u32) -> Slot {
        let mut of = self.all[row as usize].lock().unwrap_or_else(PoisonError::into_inner);
        let number = of.free.pop().unwrap_or_else(|| {
            of.next += 1;
            of.next - 1
        });
        if number >= of.most {
            super::events::stop(&format!("Vulkan has no room for more than {} pictures", of.most));
        }
        Slot { number, row }
    }
    /// The graphics card is done with it.
    pub fn give_back(&self, row: u32, number: u32) {
        self.all[row as usize].lock().unwrap_or_else(PoisonError::into_inner).free.push(number);
    }
}

unsafe fn write(slot: &Slot, what: impl FnOnce(vk::WriteDescriptorSet) -> vk::WriteDescriptorSet) {
    let to = vk::WriteDescriptorSet::default().dst_set(gpu().slots.set).dst_binding(slot.row).dst_array_element(slot.number).descriptor_count(1).descriptor_type(ALL[slot.row as usize].0);
    gpu().device.update_descriptor_sets(&[what(to)], &[]);
}
/// For a picture that shaders see, or write to
pub unsafe fn picture(view: vk::ImageView, is_written: bool) -> Slot {
    let slot = gpu().slots.new_slot(if is_written { row::WRITTEN_IMAGES } else { row::IMAGES });
    let info = [vk::DescriptorImageInfo { image_view: view, image_layout: if is_written { vk::ImageLayout::GENERAL } else { vk::ImageLayout::READ_ONLY_OPTIMAL }, sampler: vk::Sampler::null() }];
    write(&slot, |w| vk::WriteDescriptorSet { p_image_info: info.as_ptr(), ..w });
    slot
}
/// For rows of a buffer
pub unsafe fn rows(view: vk::BufferView, is_written: bool) -> Slot {
    let slot = gpu().slots.new_slot(if is_written { row::WRITTEN_TEXELS } else { row::TEXELS });
    let views = [view];
    write(&slot, |w| vk::WriteDescriptorSet { p_texel_buffer_view: views.as_ptr(), ..w });
    slot
}
/// `key`: what it is made of. Who asks for the same again gets the same.
pub unsafe fn sampler(key: [u32; 13], make: impl FnOnce() -> vk::Sampler) -> Slot {
    let mut known = gpu().slots.samplers.lock().unwrap_or_else(PoisonError::into_inner);
    let number = *known.entry(key).or_insert_with(|| {
        let slot = gpu().slots.new_slot(row::SAMPLERS);
        let info = [vk::DescriptorImageInfo { sampler: make(), ..Default::default() }];
        write(&slot, |w| vk::WriteDescriptorSet { p_image_info: info.as_ptr(), ..w });
        slot.number
    });
    Slot { number, row: row::SAMPLERS }
}
