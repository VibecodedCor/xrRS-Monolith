// Shadows of the sun, light of the sky, mirrors, and the vertices of what has bones. Compiled by build.sh: `trace`, `gather`, `smooth`,
// `move`, `mirror`, `settle`.
#define ROOT "CBV(b0), RootConstants(num32BitConstants=4, b1), SRV(t0), SRV(t1), SRV(t2), SRV(t3), SRV(t4), UAV(u0, space=1), " \
	"DescriptorTable(UAV(u0, numDescriptors=14)), " \
	"DescriptorTable(SRV(t0, space=1, numDescriptors=unbounded, flags=DESCRIPTORS_VOLATILE)), " \
	"StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_WRAP, addressV=TEXTURE_ADDRESS_WRAP)"

cbuffer Now : register(b0)
{
	float3 eye;       uint frame;
	float3 right;     uint flags;     // SUN, SKY, BEFORE, HALF
	float3 up;        uint sky_rays;
	float3 forward;   float reach;    // of rays to the sky, in metres
	float4 lens;      // from a place in the picture and its distance to right and up
	float3 sun;       float sun_size; // where it is, and how wide, as a part of the distance
	float3 sun_color; float sky_light; // how bright the sky is that the engine multiplies with what is found here
	uint2 size;       float bounce;   float longest; // how much light that is thrown back counts; pictures to remember
	row_major float4x4 before;        // from the world to the last picture
	float4 lens_hands;
	float3 sky_color; float fog_start; // how much fog there is: the distance times `fog_grows` and this
	float3 fog_color; float fog_grows;
	float3 sun_light; float wet;       // as shaders multiply it with a surface, and so is `sky_color`
};
cbuffer Step : register(b1) { uint4 job; };

static const uint SUN = 1, SKY = 2, BEFORE = 4;
// Only every other pixel asks for the sky, and the others in the next picture
static const uint HALF = 8;
// There are no shaders of mods for mirrors, so all of it is done here: puddles, the sky in them, and how strong they are
static const uint ALONE = 16;
// Only every other pixel looks into its mirror, as with HALF
static const uint HALF_MIRRORS = 32;
static const float NOT_ASKED = -1;
// Masks of things
static const uint OTHERS = 1, PLAYER = 2;
static const uint MOVES = 0xFFFFFF; // number of all that has bones

RaytracingAccelerationStructure scene : register(t0);
StructuredBuffer<uint> indices : register(t1);
StructuredBuffer<uint> places : register(t2);    // on pictures, two whole numbers
struct Part { uint first_index, picture; float step; uint holes; };
StructuredBuffer<Part> parts : register(t3);
StructuredBuffer<float3> corners : register(t4);
Texture2D<float4> pictures[] : register(t0, space1);
SamplerState smooth_repeat : register(s0);

// 0: normal as the camera sees it and distance, by Direct3D 11: 0 for the sky, less than 0 for what is in the hands. 1: sun and sky, for it.
// 2, 3: normal in the world and distance, of this and the last picture in turn. 4, 5: sun, sky, how many pictures they are from, in turn
// 6, 7: in between
RWTexture2D<float4> all[8] : register(u0);
// Of mirrors, only there if they are wanted. 0: what is on the screen, by Direct3D 11, and how much of a mirror each pixel is. 1: what is seen
// in them, for it: colour, times how much of that was found, and that. 2, 3: the same, of this and the last picture in turn
// 4: what one ray has found, and how far away; 0 is nothing. 5: one row, what the screen shows for some light, see `shown`
RWTexture2D<float4> mirrors[6] : register(u8);
RWStructuredBuffer<float3> moved : register(u0, space1);
static const uint SCENE = 0, SEEN = 1, SEEN_THEN = 2, FOUND = 4, TONES = 5;
static const uint SURFACE = 0, LIGHT = 1, WORLD = 2, KEPT = 4, WORK = 6;

uint next(inout uint seed)
{
	seed = seed * 747796405u + 2891336453u;
	const uint word = ((seed >> ((seed >> 28) + 4)) ^ seed) * 277803737u;
	return (word >> 22) ^ word;
}
float2 two(inout uint seed) { const uint a = next(seed), b = next(seed); return float2(a >> 8, b >> 8) / 16777216.0; }

float3 place(uint2 at, float far)
{
	const float2 screen = (at + 0.5) / size * float2(2, -2) + float2(-1, 1);
	const float4 through = far < 0 ? lens_hands : lens;
	return eye + abs(far) * (forward + right * ((screen.x - through.z) * through.x) + up * ((screen.y - through.w) * through.y));
}
float2 on_picture(Part part, uint triangle_, float2 bary)
{
	float2 at[3];
	for (uint i = 0; i < 3; ++i)
	{
		const uint both = places[indices[part.first_index + 3 * triangle_ + i]];
		at[i] = float2(int2(both << 16, both) >> 16) * part.step;
	}
	return at[0] + bary.x * (at[1] - at[0]) + bary.y * (at[2] - at[0]);
}
bool is_leaf(uint part, uint triangle_, float2 bary)
{
	const Part p = parts[part];
	return pictures[NonUniformResourceIndex(p.picture)].SampleLevel(smooth_repeat, on_picture(p, triangle_, bary), 0).a > 0.5;
}
#define LOOK(query, instance_mask, from, start, to, far) \
	{ \
		const RayDesc ray = {from, start, to, far}; \
		query.TraceRayInline(scene, RAY_FLAG_NONE, instance_mask, ray); \
		while (query.Proceed()) \
			if (query.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE && \
				is_leaf(query.CandidateInstanceID() + query.CandidateGeometryIndex(), query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics())) \
				query.CommitNonOpaqueTriangleHit(); \
	}
// Trees sway in the picture, but not here. So a trunk may stand inside of itself, and what is so near of a tree is not looked at.
// Trees are the only things of the level that stand somewhere: all else has its place in its corners.
// People have few triangles and normals that make them look round, so rays along the skin would hit the body that they start from.
static const float START = 0.001, SWAY = 0.35, SKIN = 0.08, INSIDE = 0.5;
// From where to look again, or 0 if this counts
float again(uint id, float3x4 there, float far, bool is_front)
{
	if (id == MOVES) return far < SKIN ? SKIN : !is_front && far < INSIDE ? far + 0.005 : 0;
	return far < SWAY && any(float3(there._m03, there._m13, there._m23) != 0) ? SWAY : 0;
}
bool is_free(uint mask, float3 from, float3 to, float far)
{
	RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
	LOOK(query, mask, from, START, to, far)
	if (query.CommittedStatus() == COMMITTED_NOTHING) return true;
	const float start = again(query.CommittedInstanceID(), query.CommittedObjectToWorld3x4(), query.CommittedRayT(), true);
	if (start == 0) return false;
	LOOK(query, mask, from, start, to, far)
	return query.CommittedStatus() == COMMITTED_NOTHING;
}
float bright(float3 color) { return dot(color, float3(0.2126, 0.7152, 0.0722)); }

static const float THROUGH_LEAVES = 0.45;
// How much of the sky comes from there: 1 if it is seen, else what the thing in between throws back, in the same unit
float from_there(uint mask, float3 from, float3 to)
{
	RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
	LOOK(query, mask, from, START, to, reach)
	for (uint i = 0; i < 3 && query.CommittedStatus() != COMMITTED_NOTHING; ++i)
	{
		const float start = again(query.CommittedInstanceID(), query.CommittedObjectToWorld3x4(), query.CommittedRayT(), query.CommittedTriangleFrontFace());
		if (start == 0) break;
		LOOK(query, mask, from, start, to, reach)
	}
	if (query.CommittedStatus() == COMMITTED_NOTHING) return 1;
	const bool of_level = query.CommittedInstanceID() != MOVES;
	// Leaves let light through and throw it to each other: with nothing behind them the crown of a tree would be black.
	if (of_level && parts[query.CommittedInstanceID() + query.CommittedGeometryIndex()].holes) return THROUGH_LEAVES;
	if (bounce == 0) return 0;

	float3 color = 0.25, normal = -to;
	if (of_level)
	{
		const uint t = query.CommittedPrimitiveIndex();
		const Part p = parts[query.CommittedInstanceID() + query.CommittedGeometryIndex()];
		color = pictures[NonUniformResourceIndex(p.picture)].SampleLevel(smooth_repeat, on_picture(p, t, query.CommittedTriangleBarycentrics()), 3).rgb;
		color *= color; // about linear
		const float3 a = corners[indices[p.first_index + 3 * t]];
		const float3 across = cross(corners[indices[p.first_index + 3 * t + 1]] - a, corners[indices[p.first_index + 3 * t + 2]] - a);
		normal = mul((float3x3)query.CommittedObjectToWorld3x4(), across);
		normal *= (dot(normal, to) > 0 ? -1 : 1) / max(length(normal), 1e-12);
	}
	const float3 hit = from + to * query.CommittedRayT() + normal * 0.03;
	const float facing = dot(normal, sun);
	const float lit = facing > 0 && any(sun_color > 0) && is_free(mask, hit, sun, 300) ? facing : 0;
	// Not more than this: single rays that find something bright would be seen as grain.
	return min(bounce * (bright(color * sun_color) * lit / max(sky_light, 0.02) + bright(color) * 0.3), 3);
}

// Which of the two pixels beside this one, along `along`, is on the same surface: the one whose distance differs less
int2 closer(uint world, int2 at, int2 along, float far)
{
	const int2 a = clamp(at - along, 0, int2(size) - 1), b = clamp(at + along, 0, int2(size) - 1);
	const float2 there = float2(all[world][a].w, all[world][b].w);
	const float2 off = float2(any(a != at) && there.x * far > 0 ? abs(there.x - far) : 1e9, any(b != at) && there.y * far > 0 ? abs(there.y - far) : 1e9);
	return off.x < off.y ? a : b;
}
// The flat surface that a pixel is on, without the bumps of its normal. Distances have only 11 bits, which is coarser than from one pixel
// to the next, so it is looked for some pixels away.
bool flat_from(uint world, int2 at, float far, float3 here, int step, inout float3 normal)
{
	const int2 beside = closer(world, at, int2(step, 0), far), below = closer(world, at, int2(0, step), far);
	const float2 there = float2(all[world][beside].w, all[world][below].w);
	if (any(there * far <= 0) || any(abs(there - far) > 0.15 * abs(far))) return false;
	const float3 across = cross(place(beside, there.x) - here, place(below, there.y) - here);
	if (dot(across, across) == 0) return false;
	normal = normalize(across);
	if (dot(normal, here - eye) > 0) normal = -normal;
	return true;
}
float3 flat_normal(uint world, int2 at, float far, float3 here, float3 otherwise)
{
	flat_from(world, at, far, here, max(size.y / 180, 1), otherwise);
	return otherwise;
}

// One ray to the sun and some into the sky for each pixel
[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void trace(uint2 at : SV_DispatchThreadID)
{
	if (any(at >= size)) return;
	const uint world = WORLD + job.x;
	const float4 surface = all[SURFACE][at];
	const float far = abs(surface.w);
	const bool in_hands = surface.w < 0;
	if (far == 0)
	{
		all[world][at] = 0;
		all[WORK][at] = float4(1, 1, 0, 0);
		return;
	}
	const float3 normal = normalize(right * surface.x + up * surface.y + forward * surface.z + 1e-6);
	all[world][at] = float4(normal, surface.w);

	// What is in the hands is not in the shadow of the body that holds it.
	const uint mask = in_hands || far < 1.3 ? OTHERS : OTHERS | PLAYER;
	// Away from the flat surface: the bumps of the normal would give each pixel a place of its own, and shadows edges with grain.
	const float3 here = place(at, surface.w), ground = flat_normal(SURFACE, at, surface.w, here, normal);
	const float3 off = ground * max(0.015, far * 0.0015), from = here + off;
	uint seed = (at.y * size.x + at.x) ^ (frame * 0x9E3779B9u);
	next(seed);

	// Where little is known of the last pictures, as on what moves, more rays make up for it.
	const bool is_new = (flags & BEFORE) && all[KEPT + 1 - job.x][at].z < 4;
	float lit = 1;
	if (flags & SUN)
	{
		const float3 side = normalize(cross(sun, abs(sun.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0)));
		// Leaves are lit from both sides, so what faces away is asked too.
		const float3 start = dot(ground, sun) < 0 ? here - off : from;
		const uint rays = is_new ? 4 : 1;
		const float2 r = two(seed);
		lit = 0;
		for (uint i = 0; i < rays; ++i)
		{
			// Each has its own part of the sun.
			const float turn = (r.x + float(i) / rays) * 6.2831853, out_ = sqrt(frac(r.y + i * 0.618034));
			lit += is_free(mask, start, normalize(sun + sun_size * out_ * (side * cos(turn) + cross(sun, side) * sin(turn))), 1500);
		}
		lit /= rays;
	}
	float sky = 1;
	if (in_hands)
		sky = 1;
	else if ((flags & HALF) && !is_new && (at.x + at.y + frame & 1))
		sky = NOT_ASKED;
	else if (flags & SKY)
	{
		sky = 0;
		const uint rays = is_new ? max(sky_rays, 4) : sky_rays;
		for (uint i = 0; i < rays; ++i)
		{
			const float2 r = two(seed);
			const float z = r.x * 2 - 1, turn = r.y * 6.2831853, wide = sqrt(saturate(1 - z * z));
			sky += from_there(mask, from, normalize(normal * 1.001 + float3(wide * cos(turn), wide * sin(turn), z)));
		}
		sky /= rays;
	}
	all[WORK][at] = float4(lit, sky, 0, 0);
}

// Normals have the small bumps of the surface, and these change with each step of the player. So only a great difference counts.
static const float OTHER_WAY = 0.25;

// With what the last pictures had found for the same places
[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void gather(uint2 at : SV_DispatchThreadID)
{
	if (any(at >= size)) return;
	float4 now = all[WORK][at];
	const float4 surface = all[WORLD + job.x][at];
	const float far = abs(surface.w);
	if (far == 0) { all[KEPT + job.x][at] = float4(1, 1, 0, 0); all[WORK + 1][at] = float4(1, 1, 0, 0); return; }

	float3 found = 0;
	float weights = 0;
	if ((flags & BEFORE) && surface.w > 0)
	{
		const float4 then = mul(float4(place(at, surface.w), 1), before);
		// On ground that is far away the distance changes a lot from one pixel to the next.
		const float2 beside = float2(all[WORLD + job.x][closer(WORLD + job.x, at, int2(1, 0), surface.w)].w,
			all[WORLD + job.x][closer(WORLD + job.x, at, int2(0, 1), surface.w)].w);
		const float2 change = min(abs(beside - surface.w), 0.2 * surface.w);
		const float loose = 0.03 * surface.w + 0.02 + 1.5 * (change.x + change.y);
		if (then.w > 0.05)
		{
			const float2 there = (then.xy / then.w * float2(0.5, -0.5) + 0.5) * size - 0.5;
			const float2 part = frac(there);
			for (uint i = 0; i < 4; ++i)
			{
				const int2 step = int2(i & 1, i >> 1), from = int2(floor(there)) + step;
				if (any(from < 0) || any(from >= int2(size))) continue;
				const float4 other = all[WORLD + 1 - job.x][from];
				if (other.w <= 0 || abs(other.w - then.w) > loose || dot(other.xyz, surface.xyz) < OTHER_WAY) continue;
				const float2 w = lerp(1 - part, part, step);
				found += all[KEPT + 1 - job.x][from].xyz * (w.x * w.y);
				weights += w.x * w.y;
			}
		}
	}
	if (weights <= 0.05 && far < 1.3 && (flags & BEFORE))
	{
		// What is in the hands goes with the camera.
		const float4 other = all[WORLD + 1 - job.x][at];
		if (other.w * surface.w > 0 && abs(other.w) < 1.3)
		{
			found = all[KEPT + 1 - job.x][at].xyz;
			weights = 1;
		}
	}
	const bool asked = now.y >= 0;
	if (!asked)
	{
		// Those beside it were.
		float2 beside = 0;
		for (uint i = 0; i < 4; ++i)
		{
			const int2 from = int2(at) + (i < 2 ? int2(int(i) * 2 - 1, 0) : int2(0, int(i) * 2 - 5));
			if (any(from < 0) || any(from >= int2(size))) continue;
			const float4 other = all[WORLD + job.x][from];
			if (other.w * surface.w <= 0) continue;
			const float same = abs(other.w - surface.w) < 0.04 * far + 0.02 ? saturate(dot(other.xyz, surface.xyz)) + 0.01 : 0.01;
			beside += float2(all[WORK][from].y, 1) * same;
		}
		now.y = beside.y > 0 ? beside.x / beside.y : 1;
	}
	float count = 0;
	float2 result = now.xy;
	if (weights > 0.05)
	{
		found /= weights;
		// Shadows move: what is old may not be far from what is around the place now.
		float2 sums = 0;
		for (int y = -2; y <= 2; ++y)
			for (int x = -2; x <= 2; ++x)
			{
				const float one = all[WORK][clamp(int2(at) + int2(x, y), 0, int2(size) - 1)].x;
				sums += float2(one, one * one);
			}
		sums /= 25;
		const float wide = sqrt(max(sums.y - sums.x * sums.x, 0)) + 0.04;
		count = min(found.z, longest);
		result.x = lerp(clamp(found.x, sums.x - wide, sums.x + wide), now.x, 1 / (min(count, 8) + 1));
		result.y = asked ? lerp(found.y, now.y, 1 / (count + 1)) : found.y;
	}
	count += flags & HALF ? 0.5 : 1;
	all[KEPT + job.x][at] = float4(result, count, 0);
	all[WORK + 1][at] = float4(result, count, 0);
}

// Makes a place like those around it on the same surface. job: number of the picture, from, to, distance
[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void smooth(uint2 at : SV_DispatchThreadID)
{
	if (any(at >= size)) return;
	const float4 surface = all[WORLD + job.x][at];
	const float4 middle = all[job.y][at];
	if (surface.w == 0) { all[job.z][at] = middle; return; }
	const float3 here = place(at, surface.w);
	const int step = job.w;
	// Flat, without the bumps that the normal has
	const float3 flat_ = flat_normal(WORLD + job.x, at, surface.w, here, surface.xyz);
	// What is new has one ray, which says nothing about how it differs from what is around. What has been seen for long needs little.
	const float known = saturate(middle.z / 24), fresh = saturate(1 - middle.z / 6);
	const float2 strict = float2(lerp(3, 0.5, fresh), lerp(2, 6, known) * (1 - fresh)); // most of the sun has no noise

	float2 sums = middle.xy, weights = 1;
	for (int y = -1; y <= 1; ++y)
		for (int x = -1; x <= 1; ++x)
		{
			if (x == 0 && y == 0) continue;
			const int2 from = int2(at) + int2(x, y) * step;
			if (any(from < 0) || any(from >= int2(size))) continue;
			const float4 other = all[WORLD + job.x][from];
			if (other.w * surface.w <= 0) continue;
			const float4 value = all[job.y][from];
			const float turned = saturate(dot(surface.xyz, other.xyz));
			if (turned < OTHER_WAY) continue;
			const float away = abs(dot(flat_, place(from, other.w) - here)) / (0.006 * abs(surface.w) + 0.01);
			const float near = exp(-away) * (x != 0 && y != 0 ? 0.35 : 0.6);
			const float2 w = near * float2(step <= 2 || (fresh > 0.5 && step <= 4), pow(turned, lerp(3, 10, known))) * exp(-strict * abs(value.xy - middle.xy));
			sums += value.xy * w;
			weights += w;
		}
	all[job.z][at] = float4(sums / weights, middle.z, 0);
}

// ---- What has bones: t1 its vertices, five numbers each, t4 its bones: axes and place, u0 where they are now
// job: first bone, first vertex to write, how many
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void move(uint number : SV_DispatchThreadID)
{
	if (number >= job.z) return;
	const uint first = 5 * number;
	const float4 from = float4(asfloat(uint3(indices[first], indices[first + 1], indices[first + 2])), 1);
	const uint bones = indices[first + 3], weights = indices[first + 4];
	float3 to = 0;
	for (uint i = 0; i < 4; ++i)
	{
		const float w = (weights >> (8 * i) & 255) / 255.0;
		if (w == 0) continue;
		const uint bone = 4 * (job.x + (bones >> (8 * i) & 255));
		to += w * (corners[bone] * from.x + corners[bone + 1] * from.y + corners[bone + 2] * from.z + corners[bone + 3]);
	}
	moved[job.y + number] = to;
}

// ---- Mirrors, after the light of the picture is done

static const float MIRROR_REACH = 200, LEAST = 0.02;
static const uint STEPS = 64;
static const float BRIGHTEST = 8;
// What the screen shows for this light: the engine has asked the mods' shaders for some, the darkest close together
float3 shown(float3 light)
{
	const float3 at = sqrt(saturate(light / BRIGHTEST)) * (STEPS - 1);
	const uint3 first = min(uint3(at), STEPS - 2);
	const float3 low = float3(mirrors[TONES][uint2(first.x, 0)].r, mirrors[TONES][uint2(first.y, 0)].g, mirrors[TONES][uint2(first.z, 0)].b);
	const float3 high = float3(mirrors[TONES][uint2(first.x + 1, 0)].r, mirrors[TONES][uint2(first.y + 1, 0)].g, mirrors[TONES][uint2(first.z + 1, 0)].b);
	return lerp(low, high, at - first);
}
float grid(float2 at)
{
	const float2 part = frac(at), smooth_ = part * part * (3 - 2 * part);
	float4 four;
	for (uint i = 0; i < 4; ++i)
	{
		uint seed = asuint(int(floor(at.x)) + int(i & 1)) * 73856093u ^ asuint(int(floor(at.y)) + int(i >> 1)) * 19349663u;
		next(seed);
		four[i] = (next(seed) >> 8) / 16777216.0;
	}
	return lerp(lerp(four.x, four.y, smooth_.x), lerp(four.z, four.w, smooth_.x), smooth_.y);
}
// Where rain falls on flat ground, some places are full of water.
float puddle(float3 here, float3 ground)
{
	if (wet <= 0 || ground.y < 0.95) return 0;
	const float deep = 0.65 * grid(here.xz * 0.45) + 0.35 * grid(here.xz * 1.7);
	const float most = smoothstep(0.72 - 0.22 * wet, 0.8 - 0.22 * wet, deep) * smoothstep(0.95, 0.985, ground.y);
	return most > 0 && is_free(OTHERS, here + ground * 0.05, float3(0.05, 0.998, 0.03), 60) ? most : 0;
}
// Which pixel shows this direction or place, if any
bool on_screen(float3 there, out uint2 pixel)
{
	const float depth = dot(there, forward);
	pixel = 0;
	if (depth <= 0.05) return false;
	const float2 at = ((float2(dot(there, right), dot(there, up)) / (depth * lens.xy) + lens.zw) * float2(0.5, -0.5) + 0.5) * size;
	if (min(at.x, at.y) < 0 || at.x >= size.x || at.y >= size.y) return false;
	pixel = uint2(at);
	return true;
}

// The sky in this direction: that of the screen, or beyond its edge the last of it, which goes over into the mean light of the sky
float3 sky_there(uint world, float3 to)
{
	const float3 otherwise = shown(sky_color * sky_color);
	const float depth = dot(to, forward);
	if (depth <= 0.05) return otherwise;
	const float2 at = (float2(dot(to, right), dot(to, up)) / (depth * lens.xy) + lens.zw) * float2(0.5, -0.5) + 0.5;
	const float2 inside = saturate(at);
	const uint2 pixel = min(uint2(inside * size), size - 1);
	if (all[world][pixel].w != 0) return otherwise;
	return lerp(mirrors[SCENE][pixel].rgb, otherwise, smoothstep(0, 1, length(at - inside)));
}

// One ray for each pixel that is something of a mirror
[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void mirror(uint2 at : SV_DispatchThreadID)
{
	if (any(at >= size)) return;
	mirrors[FOUND][at] = 0;
	const uint world = WORLD + job.x;
	const float4 surface = all[world][at];
	// What is in the hands is not where it seems to be, and keeps the mirrors of the mods.
	const bool alone = flags & ALONE;
	if (surface.w <= 0 || (mirrors[SCENE][at].a < LEAST && !(alone && wet > 0))) return;

	const float3 here = place(at, surface.w), look = normalize(here - eye);
	// A mirror shows more of what is wrong with it, so further away if the surface goes on
	float3 ground = flat_normal(world, at, surface.w, here, surface.xyz), further = ground;
	if (flat_from(world, at, surface.w, here, max(size.y / 60, 1), further) && dot(further, ground) > 0.9)
		ground = further;
	float3 normal_here = dot(surface.xyz, look) > 0 ? ground : surface.xyz;
	if (alone)
	{
		// Water is flat, and a better mirror the more it is seen from the side.
		// Of all else the small bumps count little: there is one ray for a pixel, and it would be grain.
		const float water = puddle(here, ground), side_ = 1 - saturate(-look.y);
		normal_here = normalize(lerp(lerp(ground, normal_here, 0.25), float3(0, 1, 0), water));
		const float strength = max(mirrors[SCENE][at].a, water * (0.06 + 0.94 * side_ * side_ * side_));
		mirrors[SCENE][at] = float4(mirrors[SCENE][at].rgb, strength);
		if (strength < LEAST) return;
	}
	if ((flags & HALF_MIRRORS) && (at.x + at.y + frame & 1)) { mirrors[FOUND][at] = NOT_ASKED; return; }
	float3 to = reflect(look, normal_here);
	// Bumps may send it into the surface.
	to = normalize(to + ground * max(0.02 - dot(to, ground), 0));
	const float3 from = here + ground * max(0.01, surface.w * 0.0015);
	const uint mask = OTHERS | PLAYER;

	RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
	LOOK(query, mask, from, START, to, MIRROR_REACH)
	for (uint i = 0; i < 3 && query.CommittedStatus() != COMMITTED_NOTHING; ++i)
	{
		const float start = again(query.CommittedInstanceID(), query.CommittedObjectToWorld3x4(), query.CommittedRayT(), query.CommittedTriangleFrontFace());
		if (start == 0) break;
		LOOK(query, mask, from, start, to, MIRROR_REACH)
	}
	uint2 pixel;
	if (query.CommittedStatus() == COMMITTED_NOTHING)
	{
		// Shaders of mods know the sky themselves.
		if (alone)
			mirrors[FOUND][at] = float4(sky_there(world, to), MIRROR_REACH);
		return;
	}
	const float far = query.CommittedRayT();
	const float3 hit = from + to * far;

	// Is it on the screen, and nothing before it?
	const float3 there = hit - eye;
	if (on_screen(there, pixel))
	{
		const float seen = all[world][pixel].w, depth = dot(there, forward);
		if (seen > 0 && abs(seen - depth) < 0.01 * depth + 0.06)
		{
			mirrors[FOUND][at] = float4(mirrors[SCENE][pixel].rgb, far);
			return;
		}
	}

	float3 color = 0.2, normal = -to;
	if (query.CommittedInstanceID() != MOVES)
	{
		const uint t = query.CommittedPrimitiveIndex();
		const Part p = parts[query.CommittedInstanceID() + query.CommittedGeometryIndex()];
		const float mip = clamp(log2((surface.w + far) * 0.12), 0, 5);
		color = pictures[NonUniformResourceIndex(p.picture)].SampleLevel(smooth_repeat, on_picture(p, t, query.CommittedTriangleBarycentrics()), mip).rgb;
		const float3 a = corners[indices[p.first_index + 3 * t]];
		const float3 across = cross(corners[indices[p.first_index + 3 * t + 1]] - a, corners[indices[p.first_index + 3 * t + 2]] - a);
		normal = mul((float3x3)query.CommittedObjectToWorld3x4(), across);
		normal *= (dot(normal, to) > 0 ? -1 : 1) / max(length(normal), 1e-12);
	}
	color *= color; // about linear
	uint seed = (at.y * size.x + at.x) ^ (frame * 0x9E3779B9u) ^ 0x5bd1e995u;
	next(seed);
	const float3 before_it = hit + normal * 0.03;
	const float facing = dot(normal, sun);
	const float lit = facing > 0 && any(sun_light > 0) && is_free(mask, before_it, sun, 300) ? facing : 0;
	const float2 r = two(seed);
	const float z = r.x * 2 - 1, turn = r.y * 6.2831853, wide = sqrt(saturate(1 - z * z));
	const float open = is_free(mask, before_it, normalize(normal * 1.001 + float3(wide * cos(turn), wide * sin(turn), z)), 40) ? 1 : 0.15;
	const float3 light = shown(color * (sun_light * sun_light * lit + sky_color * sky_color * open));
	mirrors[FOUND][at] = float4(lerp(light, shown(fog_color * fog_color), saturate(length(there) * fog_grows + fog_start)), far);
}

// With what the last pictures had found. job.y: there was one with mirrors.
[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void settle(uint2 at : SV_DispatchThreadID)
{
	if (any(at >= size)) return;
	const uint world = WORLD + job.x, now_at = SEEN_THEN + job.x, then_at = SEEN_THEN + 1 - job.x;
	const float4 found = mirrors[FOUND][at];
	const float4 surface = all[world][at];
	if (surface.w <= 0 || mirrors[SCENE][at].a < LEAST) { mirrors[now_at][at] = 0; mirrors[SEEN][at] = 0; return; }

	// How far away most of what is seen around here is, and between which colours
	float4 sum = 0, squares = 0;
	float far = 0, hits = 0, count = 0;
	for (int y = -1; y <= 1; ++y)
		for (int x = -1; x <= 1; ++x)
		{
			const int2 from = int2(at) + int2(x, y);
			if (any(from < 0) || any(from >= int2(size)) || mirrors[SCENE][from].a < LEAST) continue;
			if (abs(all[world][from].w - surface.w) > 0.1 * surface.w) continue;
			const float4 one = mirrors[FOUND][from];
			if (one.w < 0) continue;
			const float4 value = one.w > 0 ? float4(one.rgb, 1) : 0;
			sum += value;
			squares += value * value;
			far += one.w;
			hits += one.w > 0;
			++count;
		}
	count = max(count, 1);
	const float4 mean = sum / count, now = found.w < 0 ? mean : found.w > 0 ? float4(found.rgb, 1) : 0, wide = sqrt(max(squares / count - mean * mean, 0)) * 1.25 + 0.02;
	float4 result = lerp(mean, now, 0.5);

	if ((flags & BEFORE) && job.y)
	{
		// What is seen in a mirror moves as if it were as far behind it.
		const float3 here = place(at, surface.w);
		const float3 behind = here + normalize(here - eye) * (hits > 0 ? far / hits : 100);
		const float4 then = mul(float4(behind, 1), before), then_here = mul(float4(here, 1), before);
		if (then.w > 0.05 && then_here.w > 0.05)
		{
			const float2 there = (then.xy / then.w * float2(0.5, -0.5) + 0.5) * size - 0.5;
			const float2 part = frac(there);
			float4 old = 0;
			float weights = 0;
			for (uint i = 0; i < 4; ++i)
			{
				const int2 step = int2(i & 1, i >> 1), from = int2(floor(there)) + step;
				if (any(from < 0) || any(from >= int2(size))) continue;
				const float4 other = all[WORLD + 1 - job.x][from];
				if (other.w <= 0 || abs(other.w - then_here.w) > 0.1 * then_here.w + 0.05 || dot(other.xyz, surface.xyz) < 0.7) continue;
				const float2 w = lerp(1 - part, part, step);
				old += mirrors[then_at][from] * (w.x * w.y);
				weights += w.x * w.y;
			}
			if (weights > 0.05)
				result = lerp(clamp(old / weights, mean - wide, mean + wide), now, 0.12);
		}
	}
	mirrors[now_at][at] = result;
	mirrors[SEEN][at] = flags & ALONE ? result * mirrors[SCENE][at].a : result;
}
