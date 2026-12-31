#pragma once
#include <vector>
#include <unordered_map>
namespace concurrency { struct task_group { template<class F> void run(const F&){} void wait(){} void cancel(){} };
template<class T,class A=std::allocator<T>> struct concurrent_vector : std::vector<T,A> { using std::vector<T,A>::vector; };
template<class T,class U> struct concurrent_unordered_map : std::unordered_map<T,U> {};
template<class I,class F> void parallel_for(I,I,F){} template<class I,class F> void parallel_for_each(I,I,F){} }
