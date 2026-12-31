#pragma once
#include "scene.h"
#include "xrCDB.h"
#include "Frustum.h"
template <class T, class... A> T* xr_new(A&&... a) { return new T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#include "FVF.h"
