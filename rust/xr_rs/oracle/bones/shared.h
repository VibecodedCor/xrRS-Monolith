// Locks and memory shared between models, with the cost and the layout they have in the game.
#pragma once
#include <atomic>
struct xrSRWLock
{
	std::atomic<u64> state{0};
	void AcquireExclusive() { u64 free = 0; while (!state.compare_exchange_weak(free, 1)) free = 0; }
	void ReleaseExclusive() { state.fetch_sub(1); }
	void AcquireShared() { u64 now = state.load(std::memory_order_relaxed) & ~u64(1); while (!state.compare_exchange_weak(now, now + 2)) now &= ~u64(1); }
	void ReleaseShared() { state.fetch_sub(2); }
};
struct xrSRWLockGuard
{
	xrSRWLock* lock;
	bool shared;
	xrSRWLockGuard(xrSRWLock* l, bool s) : lock(l), shared(s) { shared ? lock->AcquireShared() : lock->AcquireExclusive(); }
	~xrSRWLockGuard() { shared ? lock->ReleaseShared() : lock->ReleaseExclusive(); }
};
#pragma pack(push, 4) // as in xrsharedmem.h
struct smem_value { u32 dwReference, dwCRC, dwLength, _align_16; u8 value[]; };
template <class T> struct ref_smem
{
	smem_value* p_ = nullptr;
	T* operator*() const { return (T*)(p_ ? p_->value : nullptr); }
	const T& operator[](size_t i) const { return (*(*this))[i]; }
	T& operator[](size_t i) { return (*(*this))[i]; }
	const smem_value* _get() const { return p_; }
	u32 size() { return 0; }
	u32 ref_count() { return 1; }
};
#pragma pack(pop)
