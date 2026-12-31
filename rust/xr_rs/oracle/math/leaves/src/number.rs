use super::Op;
use xr_rs::math::{color::*, scalar::*, *};

pub const OPS: &[Op] = &[
    ("min max", |i, o| { let (a, b) = (i.f(), i.f()); o.put((min(a, b), max(a, b))) }),
    ("clamp", |i, o| o.put(clamp(i.f(), i.f(), i.f()))),
    ("clamp int", |i, o| o.put(clamp_i(i.int(), i.int(), i.int()))),
    ("similar", |i, o| { let (a, b, c) = (i.f(), i.f(), i.f()); o.put((similar(a, b, EPS), similar(a, b, c), is_zero(a, EPS_S), is_zero(a, c))) }),
    ("valid", |i, o| o.put(is_valid(i.f()))),
    ("degrees", |i, o| { let a = i.f(); o.put((deg2rad(a), rad2deg(a))) }),
    ("snap", |i, o| o.put(snap_to(i.f(), i.f()))),
    ("lerp", |i, o| { let (a, b, c) = (i.f(), i.f(), i.f()); o.put((lerp(a, b, c), lerp_clamped(a, b, c))) }),
    ("inertion", |i, o| o.put(inertion(i.f(), i.f(), i.f()))),
    ("pow", |i, o| o.put(pow(i.f(), i.f()))),
    ("pow round", |i, o| { let (a, n, d) = (i.f(), i.u(), i.f()); let p = [2.0, 0.5, 1.0, 0.0][n as usize & 3]; o.put((pow(a, p), pow(a, p + d * 1e-5))) }),
    ("ordered", |i, o| { let (a, b, c) = (i.f(), i.f(), i.f()); o.put((are_ordered(a, b, c), is_between(a, b, c))) }),
    ("trunc", |i, o| o.put(trunc(i.f()))),
    ("floor ceil", |i, o| { let a = i.f(); o.put((i_floor(a), i_ceil(a))) }),
    ("floor ceil near", |i, o| {
        let (n, b) = (i.int(), i.f());
        let a = (n % 1_000_000) as f32;
        o.put((i_floor(a), i_ceil(a), i_floor(b), i_ceil(b), i_floor(a.next_up()), i_ceil(a.next_down())))
    }),
    ("gremlin", |i, o| { let a = i.f(); o.put((is_gremlin(a), is_denormal(a))) }),
    ("approximate", |i, o| { let a = i.f(); o.put((apx_inv_sqrt(a), apx_asin(a), apx_acos(a))) }),
    ("bits", |i, o| {
        let a = i.u();
        o.put((lowest_bit(a), is_pow2(a), count_ones(a)));
        let a = a & 0x7fff_ffff;
        o.put(pow2_ceil(if a > 0x4000_0000 { 0 } else { a }))
    }),
    ("angle normalize", |i, o| { let a = i.f(); o.put((angle::normalize_always(a), angle::normalize(a), angle::normalize_signed(a))) }),
    ("angle normalize any", |i, o| { let a = i.f(); o.put((angle::normalize_always(a), angle::normalize(a), angle::normalize_signed(a))) }),
    ("angle difference", |i, o| { let (a, b) = (i.f(), i.f()); o.put((angle::difference_signed(a, b), angle::difference(a, b))) }),
    ("angle turn", |i, o| { let mut a = i.f(); o.put(angle::turn(&mut a, i.f(), i.f(), i.f())); o.put(a) }),
    ("angle turn near", |i, o| { let mut a = i.f(); o.put(angle::turn(&mut a, i.f(), i.f(), i.f())); o.put(a) }),
    ("angle lerp", |i, o| o.put(angle::lerp(i.f(), i.f(), i.f()))),
    ("angle inertion", |i, o| o.put(angle::inertion(i.f(), i.f(), i.f(), i.f(), i.f()))),
    ("angle inertion var", |i, o| o.put(angle::inertion_var(i.f(), i.f(), i.f(), i.f(), i.f(), i.f()))),
    ("angle euler inertion", |i, o| o.put(angle::euler_inertion(i.v(), i.v(), i.f(), i.f()))),
    ("angle euler inertion near", |i, o| o.put(angle::euler_inertion(i.v(), i.v(), i.f(), i.f()))),
    ("random int", |i, o| {
        let mut r = Random::new(i.int());
        let (a, b, c) = (i.int(), i.int(), i.int());
        o.put((r.rand_i(), r.rand_i_max(a), r.rand_i_range(b, c), r.rand_is(a), r.rand_is_offs(b, c)));
        r.seed(c);
        o.put((r.rand_i(), Random::MAX_I))
    }),
    ("random float", |i, o| {
        let mut r = Random::new(i.int());
        let (a, b, c) = (i.f(), i.f(), i.f());
        o.put((r.rand_f(), r.rand_f_max(a), r.rand_f_range(b, c), r.rand_fs(a), r.rand_fs_offs(b, c), Random::default().rand_f()))
    }),
    ("color pack", |i, o| {
        let (a, b, c, d) = (i.u(), i.u(), i.u(), i.u());
        assert_eq!(argb(a, b, c, d), rgba(b, c, d, a));
        o.put((argb(a, b, c, d), xrgb(b, c, d)))
    }),
    ("color pack float", |i, o| {
        let (a, b, c, d) = (i.f(), i.f(), i.f(), i.f());
        assert_eq!(argb_f(a, b, c, d), rgba_f(b, c, d, a));
        o.put(argb_f(a, b, c, d))
    }),
    ("color parts", |i, o| {
        let (a, b) = (i.u(), i.u());
        o.put((get_r(a), get_g(a), get_b(a), get_a(a), subst_red(a, b), subst_green(a, b), subst_blue(a, b), subst_alpha(a, b)));
        o.put(bgr2rgb(a))
    }),
    ("color u32", |i, o| {
        let a = i.u();
        let (c, w) = (Color::from_u32(a), Color::from_windows(a));
        o.put((c, w, c.to_u32(), w.to_u32(), c.to_windows(), w.to_windows()))
    }),
    ("color to u32", |i, o| { let c = i.c(); o.put((c.to_u32(), c.to_windows())) }),
    ("color adjust", |i, o| { let (c, f) = (i.c(), i.f()); o.put((c.adjust_contrast(f), c.adjust_saturation(f))) }),
    ("color arithmetic", |i, o| {
        let (c, d, f) = (i.c(), i.c(), i.f());
        o.put((c.modulate(d), c.negative(), c.sub_rgb(f), c.add_rgb(f), c.add_rgba(f), c.mul_rgb(f), c.mul_rgba(f)))
    }),
    ("color length", |i, o| { let c = i.c(); o.put((c.square_magnitude_rgb(), c.magnitude_rgb(), c.intensity(), c.normalize_rgb())) }),
    ("color lerp", |i, o| { let (a, b, c, t) = (i.c(), i.c(), i.c(), i.f()); o.put((a.lerp(b, t), Color::lerp3(a, b, c, t))) }),
    ("color similar", |i, o| {
        let (a, b, e) = (i.c(), i.c(), i.f());
        o.put((a.similar_rgb(b, EPS_L), a.similar_rgba(b, EPS_L), a.similar_rgb(b, e), a.similar_rgba(b, e), a.is_valid()))
    }),
    ("pack float", |i, o| { let (a, b, c) = (i.f(), i.f(), i.f()); o.put((pack::q16(a, b, c) as u32, pack::q8(a, b, c) as u32)) }),
    ("pack float unit", |i, o| { let a = i.f(); o.put((pack::q16(a, 0.0, 1.0) as u32, pack::q8(a, 0.0, 1.0) as u32)) }),
    ("pack angle", |i, o| { let a = i.f(); o.put((pack::angle16(a) as u32, pack::angle8(a) as u32)) }),
    ("unpack float", |i, o| { let (a, b, c) = (i.u(), i.f(), i.f()); o.put((pack::from_q16(a as u16, b, c), pack::from_q8(a as u8, b, c))) }),
    ("unpack angle", |i, o| { let a = i.u(); o.put((pack::from_angle16(a as u16), pack::from_angle8(a as u8))) }),
    // With several NaN the sum of the axes has the sign of one of them, and the compiler picks which.
    ("pack direction", |i, o| {
        let v = i.v();
        let nan = [v.x, v.y, v.z].iter().filter(|a| a.is_nan()).count();
        o.put(pack::dir(if nan > 1 { Vec3::new(0.0, 0.0, 1.0) } else { v }) as u32)
    }),
    ("unpack direction", |i, o| o.put(pack::from_dir(i.u() as u16))),
    ("pack vector", |i, o| { let (d, l) = pack::sdir(i.v()); o.put((d as u32, l)) }),
    ("unpack vector", |i, o| o.put(pack::from_sdir(i.u() as u16, i.f()))),
];
