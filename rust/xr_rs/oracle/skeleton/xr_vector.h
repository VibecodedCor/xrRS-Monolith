// What the engine's xr_vector has, and no more constructors than that.
#pragma once
template <class T, class A = std::allocator<T>> class xr_vector : public std::vector<T, A>
{
	typedef std::vector<T, A> inherited;

public:
	xr_vector() : inherited() {}
	xr_vector(size_t _count, const T& _value) : inherited(_count, _value) {}
	explicit xr_vector(size_t _count) : inherited(_count) {}
	u32 size() const { return (u32)inherited::size(); }
	void clear_and_free() { inherited::clear(); inherited::shrink_to_fit(); }
	void clear_not_free() { inherited::clear(); }
};
