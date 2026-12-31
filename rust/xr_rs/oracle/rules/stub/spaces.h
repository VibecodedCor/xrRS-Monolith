// Test-rig stand-in for what of the device the places of the hands need.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
#pragma pack(push, 1) // as in vector.h
#include "_vector4.h"
#include "_matrix.h"
#pragma pack(pop)
struct RigViews
{
	Fmatrix mView, mProjectHud, mProjectCamAttached, mInvView, mInvProject, mFullTransform;
	Fvector vCameraRight;
	float ViewportNear;
};
