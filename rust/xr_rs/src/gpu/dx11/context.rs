//! `ID3D11DeviceContext1`: the functions that Direct3D 11 takes its orders with, in the order in which they are in its table.
//!
//! The list was made from the C headers of mingw-w64 with `oracle/gpu/header.py`, and the rig there compares the two again.
//! The names are those of Direct3D. From the list come the table itself, the numbers of the functions, and a second table
//! whose functions write down what they are called with and hand it on ([`WATCHED`]).

#![allow(non_snake_case, non_camel_case_types)]

use super::record::Watched;
use core::ffi::c_void;

/// Some object of Direct3D, or null
pub type Object = *mut c_void;

/// What the kinds of arguments in the list are
#[rustfmt::skip]
macro_rules! kind {
    (u32) => { u32 };
    (i32) => { i32 };
    (f32) => { f32 };
    (u8) => { u8 };
    (object) => { Object };
    // So many of them, or null
    (objects $n:ident) => { *const Object };
    (numbers $n:ident) => { *const u32 };
    (viewports $n:ident) => { *const [u32; 6] };
    (rects $n:ident) => { *const [u32; 4] };
    // Four or six numbers, or null
    (four) => { *const [u32; 4] };
    (six) => { *const [u32; 6] };
    // Of any size
    (data) => { *const c_void };
    // For an answer
    (to) => { *mut c_void };
    (to_objects) => { *mut Object };
}

/// How an argument is written down. After a pointer that may be null comes whether it was.
macro_rules! write_down {
    ($to:ident, $value:ident, f32) => { $to.push($value.to_bits() as u64) };
    ($to:ident, $value:ident, u8) => { $to.push($value as u64) };
    ($to:ident, $value:ident, u32) => { $to.push($value as u64) };
    ($to:ident, $value:ident, i32) => { $to.push($value as u32 as u64) };
    ($to:ident, $value:ident, objects $n:ident) => {
        // Null means that all are null
        (0..count($n)).for_each(|i| $to.push(if $value.is_null() { 0 } else { *$value.add(i) as u64 }))
    };
    ($to:ident, $value:ident, numbers $n:ident) => { list($to, $value, count($n)) };
    ($to:ident, $value:ident, viewports $n:ident) => { list($to, $value.cast(), 6 * count($n)) };
    ($to:ident, $value:ident, rects $n:ident) => { list($to, $value.cast(), 4 * count($n)) };
    ($to:ident, $value:ident, four) => { list($to, $value.cast(), 4) };
    ($to:ident, $value:ident, six) => { list($to, $value.cast(), 6) };
    // object, data, to, to_objects
    ($to:ident, $value:ident, $kind:ident) => { $to.push($value as u64) };
}

/// Direct3D has no list longer than this. A larger number is one of those with a meaning of its own, such as
/// D3D11_KEEP_UNORDERED_ACCESS_VIEWS, and has no list.
const LONGEST: u32 = 128;
fn count(n: u32) -> usize {
    if n > LONGEST { 0 } else { n as usize }
}
unsafe fn list(to: &mut Vec<u64>, from: *const u32, n: usize) {
    to.push(!from.is_null() as u64);
    if !from.is_null() {
        (0..n).for_each(|i| to.push(from.add(i).read_unaligned() as u64));
    }
}

macro_rules! declare {
    ($(fn $name:ident($($arg:ident: $kind:ident $(($of:ident))?),*) $(-> $result:ty)?;)*) => {
        /// The table of functions that such an object begins with
        #[repr(C)]
        pub struct Functions {
            pub QueryInterface: unsafe extern "system" fn(Object, *const [u32; 4], *mut Object) -> i32,
            pub AddRef: unsafe extern "system" fn(Object) -> u32,
            pub Release: unsafe extern "system" fn(Object) -> u32,
            $(pub $name: unsafe extern "system" fn(Object, $(kind!($kind $($of)?)),*) $(-> $result)?,)*
        }

        /// The functions without the three that every object has
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Call { $($name),* }
        impl Call {
            pub const ALL: &'static [Call] = &[$(Call::$name),*];
            pub const NAMES: &'static [&'static str] = &[$(stringify!($name)),*];
            pub fn name(self) -> &'static str {
                Self::NAMES[self as usize]
            }
        }

        mod watch {
            use super::*;
            $(pub unsafe extern "system" fn $name(this: Object, $($arg: kind!($kind $($of)?)),*) $(-> $result)? {
                let to = &*(this as *const Watched);
                to.note(Call::$name, |_to| { $(write_down!(_to, $arg, $kind $($of)?);)* });
                ((*to.real_functions()).$name)(to.real, $($arg),*)
            })*
        }
        /// Write down, hand on
        pub static WATCHED: Functions = Functions {
            QueryInterface: super::record::query_interface,
            AddRef: super::record::add_ref,
            Release: super::record::release,
            $($name: watch::$name,)*
        };
    };
}

#[rustfmt::skip]
declare! {
    fn GetDevice(device: to_objects);
    fn GetPrivateData(guid: four, data_size: to, data: to) -> i32;
    fn SetPrivateData(guid: four, data_size: u32, data: data) -> i32;
    fn SetPrivateDataInterface(guid: four, data: data) -> i32;
    fn VSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn PSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn PSSetShader(pixel_shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn PSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn VSSetShader(vertex_shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn DrawIndexed(index_count: u32, start_index_location: u32, base_vertex_location: i32);
    fn Draw(vertex_count: u32, start_vertex_location: u32);
    fn Map(resource: object, subresource: u32, map_type: u32, map_flags: u32, mapped_resource: to) -> i32;
    fn Unmap(resource: object, subresource: u32);
    fn PSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn IASetInputLayout(input_layout: object);
    fn IASetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: objects(num_buffers), strides: numbers(num_buffers), offsets: numbers(num_buffers));
    fn IASetIndexBuffer(index_buffer: object, format: u32, offset: u32);
    fn DrawIndexedInstanced(index_count_per_instance: u32, instance_count: u32, start_index_location: u32, base_vertex_location: i32, start_instance_location: u32);
    fn DrawInstanced(vertex_count_per_instance: u32, instance_count: u32, start_vertex_location: u32, start_instance_location: u32);
    fn GSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn GSSetShader(shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn IASetPrimitiveTopology(topology: u32);
    fn VSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn VSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn Begin(asynchronous: object);
    fn End(asynchronous: object);
    fn GetData(asynchronous: object, data: to, data_size: u32, get_data_flags: u32) -> i32;
    fn SetPredication(predicate: object, predicate_value: i32);
    fn GSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn GSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn OMSetRenderTargets(num_views: u32, render_target_views: objects(num_views), depth_stencil_view: object);
    fn OMSetRenderTargetsAndUnorderedAccessViews(num_rtvs: u32, render_target_views: objects(num_rtvs), depth_stencil_view: object, uav_start_slot: u32, num_uavs: u32, unordered_access_views: objects(num_uavs), uav_initial_counts: numbers(num_uavs));
    fn OMSetBlendState(blend_state: object, blend_factor: four, sample_mask: u32);
    fn OMSetDepthStencilState(depth_stencil_state: object, stencil_ref: u32);
    fn SOSetTargets(num_buffers: u32, targets: objects(num_buffers), offsets: numbers(num_buffers));
    fn DrawAuto();
    fn DrawIndexedInstancedIndirect(buffer_for_args: object, aligned_byte_offset_for_args: u32);
    fn DrawInstancedIndirect(buffer_for_args: object, aligned_byte_offset_for_args: u32);
    fn Dispatch(thread_group_count_x: u32, thread_group_count_y: u32, thread_group_count_z: u32);
    fn DispatchIndirect(buffer_for_args: object, aligned_byte_offset_for_args: u32);
    fn RSSetState(rasterizer_state: object);
    fn RSSetViewports(num_viewports: u32, viewports: viewports(num_viewports));
    fn RSSetScissorRects(num_rects: u32, rects: rects(num_rects));
    fn CopySubresourceRegion(dst_resource: object, dst_subresource: u32, dst_x: u32, dst_y: u32, dst_z: u32, src_resource: object, src_subresource: u32, src_box: six);
    fn CopyResource(dst_resource: object, src_resource: object);
    fn UpdateSubresource(dst_resource: object, dst_subresource: u32, dst_box: six, src_data: data, src_row_pitch: u32, src_depth_pitch: u32);
    fn CopyStructureCount(dst_buffer: object, dst_aligned_byte_offset: u32, src_view: object);
    fn ClearRenderTargetView(render_target_view: object, color_rgba: four);
    fn ClearUnorderedAccessViewUint(unordered_access_view: object, values: four);
    fn ClearUnorderedAccessViewFloat(unordered_access_view: object, values: four);
    fn ClearDepthStencilView(depth_stencil_view: object, clear_flags: u32, depth: f32, stencil: u8);
    fn GenerateMips(shader_resource_view: object);
    fn SetResourceMinLOD(resource: object, min_lod: f32);
    fn GetResourceMinLOD(resource: object) -> f32;
    fn ResolveSubresource(dst_resource: object, dst_subresource: u32, src_resource: object, src_subresource: u32, format: u32);
    fn ExecuteCommandList(command_list: object, restore_context_state: i32);
    fn HSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn HSSetShader(hull_shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn HSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn HSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn DSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn DSSetShader(domain_shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn DSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn DSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn CSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: objects(num_views));
    fn CSSetUnorderedAccessViews(start_slot: u32, num_uavs: u32, unordered_access_views: objects(num_uavs), uav_initial_counts: numbers(num_uavs));
    fn CSSetShader(compute_shader: object, class_instances: objects(num_class_instances), num_class_instances: u32);
    fn CSSetSamplers(start_slot: u32, num_samplers: u32, samplers: objects(num_samplers));
    fn CSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers));
    fn VSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn PSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn PSGetShader(pixel_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn PSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn VSGetShader(vertex_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn PSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn IAGetInputLayout(input_layout: to_objects);
    fn IAGetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: to_objects, strides: to, offsets: to);
    fn IAGetIndexBuffer(index_buffer: to_objects, format: to, offset: to);
    fn GSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn GSGetShader(geometry_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn IAGetPrimitiveTopology(topology: to);
    fn VSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn VSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn GetPredication(predicate: to_objects, predicate_value: to);
    fn GSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn GSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn OMGetRenderTargets(num_views: u32, render_target_views: to_objects, depth_stencil_view: to_objects);
    fn OMGetRenderTargetsAndUnorderedAccessViews(num_rtvs: u32, render_target_views: to_objects, depth_stencil_view: to_objects, uav_start_slot: u32, num_uavs: u32, unordered_access_views: to_objects);
    fn OMGetBlendState(blend_state: to_objects, blend_factor: to, sample_mask: to);
    fn OMGetDepthStencilState(depth_stencil_state: to_objects, stencil_ref: to);
    fn SOGetTargets(num_buffers: u32, targets: to_objects);
    fn RSGetState(rasterizer_state: to_objects);
    fn RSGetViewports(num_viewports: to, viewports: to);
    fn RSGetScissorRects(num_rects: to, rects: to);
    fn HSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn HSGetShader(hull_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn HSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn HSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn DSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn DSGetShader(domain_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn DSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn DSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn CSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: to_objects);
    fn CSGetUnorderedAccessViews(start_slot: u32, num_uavs: u32, unordered_access_views: to_objects);
    fn CSGetShader(compute_shader: to_objects, class_instances: to_objects, num_class_instances: to);
    fn CSGetSamplers(start_slot: u32, num_samplers: u32, samplers: to_objects);
    fn CSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: to_objects);
    fn ClearState();
    fn Flush();
    fn GetType() -> u32;
    fn GetContextFlags() -> u32;
    fn FinishCommandList(restore_deferred_context_state: i32, command_list: to_objects) -> i32;
    fn CopySubresourceRegion1(dst_resource: object, dst_subresource: u32, dst_x: u32, dst_y: u32, dst_z: u32, src_resource: object, src_subresource: u32, src_box: six, copy_flags: u32);
    fn UpdateSubresource1(dst_resource: object, dst_subresource: u32, dst_box: six, src_data: data, src_row_pitch: u32, src_depth_pitch: u32, copy_flags: u32);
    fn DiscardResource(resource: object);
    fn DiscardView(resource_view: object);
    fn VSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn HSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn DSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn GSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn PSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn CSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: objects(num_buffers), first_constant: numbers(num_buffers), num_constants: numbers(num_buffers));
    fn VSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn HSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn DSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn GSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn PSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn CSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: to_objects, first_constant: to, num_constants: to);
    fn SwapDeviceContextState(state: object, previous_state: to_objects);
    fn ClearView(view: object, color: four, rect: rects(num_rects), num_rects: u32);
    fn DiscardView1(resource_view: object, rects: rects(num_rects), num_rects: u32);
}
