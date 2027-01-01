//! The graphics card: its device, its queue of orders, and how far it has come with them.

use super::heaps::{Samplers, Seen, Slots};
use super::memory::{Gone, Piece, Pieces, Waiting};
use super::picture::Nothing;
use super::pipelines::Pipelines;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock, PoisonError};
use windows::core::{IUnknown, Interface, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{CreateEventA, WaitForSingleObject, INFINITE};

/// Orders go to the graphics card in batches, which are numbered from 1. Loads of textures and buffers have batches of their own,
/// for other threads make them.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Batch {
    pub draws: u64,
    pub uploads: u64,
}

/// Batches of one kind
pub struct Counter {
    fence: ID3D12Fence,
    /// The number of the batch that is written down now
    now: AtomicU64,
}
impl Counter {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        Ok(Self { fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?, now: AtomicU64::new(1) })
    }
    pub fn now(&self) -> u64 {
        self.now.load(SeqCst)
    }
    pub fn done(&self) -> u64 {
        // SAFETY: a plain call. A graphics card that is gone says that all is done.
        unsafe { self.fence.GetCompletedValue() }
    }
    /// Who waits for this one has to have sent it.
    pub unsafe fn wait(&self, number: u64) -> Result<()> {
        if self.done() >= number {
            return Ok(());
        }
        let event: HANDLE = CreateEventA(None, false, false, None)?;
        let answer = self.fence.SetEventOnCompletion(number, event);
        if answer.is_ok() {
            WaitForSingleObject(event, INFINITE);
        }
        let _ = CloseHandle(event);
        answer
    }
    /// What the queue was given before this is a batch. Gives its number
    unsafe fn end(&self, queue: &ID3D12CommandQueue) -> Result<u64> {
        let number = self.now();
        queue.Signal(&self.fence, number)?;
        self.now.store(number + 1, SeqCst);
        Ok(number)
    }
}

/// A list of orders, and the memory for it, which can be used again once its batch is done
pub struct Orders {
    pub list: ID3D12GraphicsCommandList,
    now: ID3D12CommandAllocator,
    before: VecDeque<(u64, ID3D12CommandAllocator)>,
    /// What goes to the graphics card before `list`
    closed: Vec<Option<ID3D12CommandList>>,
    /// Those of them that are ours, and some that nobody uses now
    own: Vec<ID3D12GraphicsCommandList>,
    spare: Vec<ID3D12GraphicsCommandList>,
}
impl Orders {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let now: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &now, None)?;
        Ok(Self { list, now, before: VecDeque::new(), closed: Vec::new(), own: Vec::new(), spare: Vec::new() })
    }
    /// For another thread. It is never sent.
    pub fn other((list, now): (ID3D12GraphicsCommandList, ID3D12CommandAllocator)) -> Self {
        Self { list, now, before: VecDeque::new(), closed: Vec::new(), own: Vec::new(), spare: Vec::new() }
    }
    pub fn exchange(&mut self, (list, now): (ID3D12GraphicsCommandList, ID3D12CommandAllocator)) -> (ID3D12GraphicsCommandList, ID3D12CommandAllocator) {
        (core::mem::replace(&mut self.list, list), core::mem::replace(&mut self.now, now))
    }
    /// Puts a list of somebody else behind the orders so far. What follows begins with nothing set.
    pub unsafe fn insert(&mut self, gpu: &Gpu, other: &ID3D12GraphicsCommandList) -> Result<()> {
        self.list.Close()?;
        let next = match self.spare.pop() {
            Some(list) => {
                list.Reset(&self.now, None)?;
                list
            }
            None => gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &self.now, None)?,
        };
        let own = core::mem::replace(&mut self.list, next);
        self.closed.extend([Some(own.cast()?), Some(other.cast()?)]);
        self.own.push(own);
        Ok(())
    }
    /// Gives the orders so far to the graphics card, and begins anew.
    unsafe fn send(&mut self, gpu: &Gpu, as_batch: &Counter) -> Result<u64> {
        self.list.Close()?;
        self.closed.push(Some(self.list.cast()?));
        gpu.queue.ExecuteCommandLists(&self.closed);
        self.closed.clear();
        self.spare.append(&mut self.own);
        let number = as_batch.end(&gpu.queue)?;
        let next = match self.before.front() {
            Some(&(batch, _)) if batch <= as_batch.done() => self.before.pop_front().unwrap().1,
            _ => gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
        };
        next.Reset()?;
        self.before.push_back((number, core::mem::replace(&mut self.now, next)));
        self.list.Reset(&self.now, None)?;
        Ok(number)
    }
}

struct Uploads {
    orders: Orders,
    /// Bytes that wait
    size: u64,
    /// What is copied from, and the batch that does it
    pieces: VecDeque<(u64, Piece)>,
}
/// So much waits at most for the next picture.
const MOST_WAITING: u64 = 64 << 20;
/// And so many batches of that at most, when a level is loaded faster than the graphics card takes it
const LOADS_AHEAD: u64 = 3;

pub struct Gpu {
    pub device: ID3D12Device,
    pub queue: ID3D12CommandQueue,
    pub draws: Counter,
    uploaded: Counter,
    uploads: Mutex<Uploads>,
    pub pieces: Pieces,
    waiting: Waiting,
    pub slots: Slots,
    /// Which pictures shaders see
    pub seen: Seen,
    pub samplers: Mutex<Samplers>,
    /// For those who write down orders on other threads: closed, and done
    lists: Mutex<Vec<(ID3D12GraphicsCommandList, ID3D12CommandAllocator)>>,
    pub pipelines: Pipelines,
    pub nothing: OnceLock<Nothing>,
    complaints: Option<Complaints>,
}
/// What Microsoft's checks find, if they were asked for
struct Complaints {
    queue: ID3D12InfoQueue,
    /// Which kinds the log has, and how often
    said: Mutex<HashMap<i32, u32>>,
}
impl Complaints {
    /// The log gets so many of a kind.
    const MOST: u32 = 5;
    fn new(queue: ID3D12InfoQueue) -> Self {
        Self { queue, said: Mutex::default() }
    }
    /// Writes the new ones to the log
    unsafe fn tell(&self) {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        for i in 0..self.queue.GetNumStoredMessages() {
            let mut size = 0;
            if self.queue.GetMessage(i, None, &mut size).is_err() || size == 0 {
                continue;
            }
            // Of 8 bytes, for the message begins with numbers and pointers
            let mut room = vec![0u64; size.div_ceil(8)];
            let message = room.as_mut_ptr().cast::<D3D12_MESSAGE>();
            if self.queue.GetMessage(i, Some(message), &mut size).is_err() {
                continue;
            }
            let message = &*message;
            // That clearing a picture may be a little slower, for nobody said the colour when it was made; and that a shader writes a
            // colour where there is no target for it, as Direct3D 11 let it
            const ALLOWED: [D3D12_MESSAGE_ID; 3] = [D3D12_MESSAGE_ID_CREATEGRAPHICSPIPELINESTATE_RENDERTARGETVIEW_NOT_SET, D3D12_MESSAGE_ID_CLEARRENDERTARGETVIEW_MISMATCHINGCLEARVALUE, D3D12_MESSAGE_ID_CLEARDEPTHSTENCILVIEW_MISMATCHINGCLEARVALUE];
            if ALLOWED.contains(&message.ID) || message.Severity == D3D12_MESSAGE_SEVERITY_INFO || message.Severity == D3D12_MESSAGE_SEVERITY_MESSAGE {
                continue;
            }
            let times = said.entry(message.ID.0).or_default();
            *times += 1;
            if *times <= Self::MOST {
                let text = core::slice::from_raw_parts(message.pDescription, message.DescriptionByteLength);
                let text = String::from_utf8_lossy(text);
                super::events::say(&format!("! DirectX 12 check {}: {}", message.ID.0, text.trim_end_matches('\0')));
            }
        }
        self.queue.ClearStoredMessages();
    }
}
// SAFETY: Direct3D 12 lets all threads use the device and the queue. Lists are behind locks.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

static GPU: OnceLock<Gpu> = OnceLock::new();
/// The one that [`open`] found
pub fn gpu() -> &'static Gpu {
    GPU.get().expect("the graphics card is there")
}

/// Opens this graphics card, or any. It stays open until the program ends: what the engine holds may outlive its screen.
pub unsafe fn open(adapter: Option<&IUnknown>, checks: bool) -> Result<&'static Gpu> {
    super::times::begin();
    if let Some(gpu) = GPU.get() {
        return Ok(gpu);
    }
    if checks {
        let mut debug: Option<ID3D12Debug> = None;
        match D3D12GetDebugInterface(&mut debug) {
            Ok(()) => debug.unwrap().EnableDebugLayer(),
            Err(e) => super::events::say(&format!("! No checks of DirectX 12 (Windows' optional feature \"Graphics Tools\" has them): {e}")),
        }
    }
    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    let device = device.unwrap();
    let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?;
    let new = Gpu {
        complaints: if checks { device.cast().ok().map(Complaints::new) } else { None },
        draws: Counter::new(&device)?,
        uploaded: Counter::new(&device)?,
        uploads: Mutex::new(Uploads { orders: Orders::new(&device)?, size: 0, pieces: VecDeque::new() }),
        pieces: Pieces::default(),
        waiting: Waiting::default(),
        slots: Slots::default(),
        seen: Seen::new(&device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1_000_000)?,
        samplers: Mutex::new(Samplers::new(&device, 0)?),
        lists: Mutex::default(),
        pipelines: Pipelines::new(&device)?,
        nothing: OnceLock::new(),
        queue,
        device,
    };
    let gpu = GPU.get_or_init(|| new);
    gpu.nothing.get_or_init(Nothing::new);
    Ok(gpu)
}
/// Whether there is a graphics card for it. Nothing is opened.
pub unsafe fn is_supported() -> Result<()> {
    D3D12CreateDevice::<_, ID3D12Device>(None::<&IUnknown>, D3D_FEATURE_LEVEL_11_0, core::ptr::null_mut())
}

impl Gpu {
    pub unsafe fn orders(&self) -> Result<Orders> {
        Orders::new(&self.device)
    }
    /// Writes down how something gets its first contents, and keeps the piece they come from until that is done. Any thread
    pub unsafe fn upload(&self, size: u64, from: Piece, write: impl FnOnce(&ID3D12GraphicsCommandList)) -> Result<()> {
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        write(&uploads.orders.list);
        uploads.size += size.max(1);
        uploads.pieces.push_back((self.uploaded.now(), from));
        if uploads.size >= MOST_WAITING {
            self.send_uploads(&mut uploads)?;
            self.uploaded.wait(self.uploaded.now().saturating_sub(LOADS_AHEAD))?;
        }
        Ok(())
    }
    unsafe fn send_uploads(&self, uploads: &mut Uploads) -> Result<()> {
        if uploads.size != 0 {
            uploads.size = 0;
            uploads.orders.send(self, &self.uploaded)?;
        }
        let done = self.uploaded.done();
        while uploads.pieces.front().is_some_and(|(batch, _)| *batch <= done) {
            self.pieces.give_back(uploads.pieces.pop_front().unwrap().1);
        }
        Ok(())
    }
    /// A batch of what is drawn, after all that was loaded before it
    pub unsafe fn send(&self, orders: &mut Orders) -> Result<u64> {
        // Held to the end, so that no other thread loads anything meanwhile
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        self.send_uploads(&mut uploads)?;
        let sent = orders.send(self, &self.draws);
        if let Some(complaints) = &self.complaints {
            complaints.tell();
        }
        let number = sent?;
        self.clean(&uploads);
        Ok(number)
    }
    /// What the graphics card is done with can be used again. `uploads`: held, so that nobody loads anything meanwhile
    unsafe fn clean(&self, uploads: &Uploads) {
        // If the batch of loads that is written down now has nothing in it, it is not sent until it has. What names it waits only for the
        // one before.
        let (now, done) = (self.uploaded.now(), self.uploaded.done());
        let loaded = if uploads.size == 0 && done.saturating_add(1) >= now { now } else { done };
        self.waiting.clean(Batch { draws: self.draws.done(), uploads: loaded }, |gone| match gone {
            Gone::Piece(piece) => self.pieces.give_back(piece),
            Gone::Chunk(chunk) => self.seen.give_back(chunk),
            Gone::Listed(list, memory) => self.lists.lock().unwrap_or_else(PoisonError::into_inner).push((list, memory)),
            _ => {}
        });
    }
    /// The same after a wait
    pub unsafe fn clean_up(&self) {
        self.clean(&self.uploads.lock().unwrap_or_else(PoisonError::into_inner));
    }
    /// An open list with memory of its own
    pub unsafe fn list(&self) -> Result<(ID3D12GraphicsCommandList, ID3D12CommandAllocator)> {
        let known = self.lists.lock().unwrap_or_else(PoisonError::into_inner).pop();
        if let Some((list, memory)) = known {
            memory.Reset()?;
            list.Reset(&memory, None)?;
            return Ok((list, memory));
        }
        let memory: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        Ok((self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &memory, None)?, memory))
    }
    /// Lets go of something when all orders that may use it are done
    pub fn retire(&self, what: impl Into<Gone>) {
        self.waiting.add(Batch { draws: self.draws.now(), uploads: self.uploaded.now() }, what.into());
    }
    /// Why it is gone, if it is
    pub fn lost(&self) -> Option<String> {
        // SAFETY: a plain call
        unsafe { self.device.GetDeviceRemovedReason() }.err().map(|e| e.to_string())
    }
}
