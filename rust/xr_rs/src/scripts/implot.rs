//! `ImPlot`: diagrams that scripts draw into windows of [`super::imgui`]. The library is C++ of others. It does not look whether a diagram is
//! being made, whether an axis is there or how long a table of a script is, so all of that is seen to here. Before:
//! `script_implot_script.cpp`.

use super::bind::offer::{free, known, offer_in, Any, ByValue, New, Nothing, Out, Text};
use super::bind::whole::Whole;
use super::lua::{lua, State, NUMBER, STRING, TABLE as LUA_TABLE};
use super::pass_on::table;
use crate::math::{Color, Vec2};
use core::cell::Cell;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null;
use std::ffi::CString;

/// How a line, an area or bars look
#[derive(Clone, Copy)]
struct Look {
    line: Color,
    weight: f32,
    fill: Color,
    alpha: f32,
    flags: i32,
}

/// `IMPLOT_AUTO_COL`: the next color of the library
const AUTO: Color = Color::new(0.0, 0.0, 0.0, -1.0);
const USUAL: Look = Look { line: AUTO, weight: 1.0, fill: AUTO, alpha: 1.0, flags: 0 };

/// `ImPlotSpec`
#[repr(C)]
struct Spec {
    line: Color,
    lines: *const u32,
    weight: f32,
    fill: Color,
    fills: *const u32,
    alpha: f32,
    marker: i32,
    marker_size: f32,
    marker_sizes: *const f32,
    marker_line: Color,
    marker_lines: *const u32,
    marker_fill: Color,
    marker_fills: *const u32,
    size: f32,
    offset: i32,
    stride: i32,
    flags: i32,
}
const _: () = assert!(size_of::<Spec>() == 144 && core::mem::offset_of!(Spec, flags) == 140);
const NO_MARKER: i32 = -2;
/// `IMPLOT_AUTO`: as the library thinks best
const ANY: i32 = -1;

impl From<Look> for Spec {
    fn from(it: Look) -> Self {
        Self {
            line: it.line,
            lines: null(),
            weight: it.weight,
            fill: it.fill,
            fills: null(),
            alpha: it.alpha,
            marker: NO_MARKER,
            marker_size: 4.0,
            marker_sizes: null(),
            marker_line: AUTO,
            marker_lines: null(),
            marker_fill: AUTO,
            marker_fills: null(),
            size: 4.0,
            offset: 0,
            stride: ANY,
            flags: it.flags,
        }
    }
}

/// Where the numbers of a line are
type Numbers = *const f64;

table! {
    /// The functions of the library, and what [`own`] makes of it
    ImPlot, implot;
    /// Whether the library is ready
    @HasContext: () -> bool;
    /// Whether a diagram is being made
    @IsInPlot: () -> bool;
    /// Whether its axes can still be changed. Only asked in a diagram, as the next one
    @IsInSetup: () -> bool;
    /// Only for an axis below [`AXES`]
    @HasAxis: (i32) -> bool;
    "?BeginPlot@ImPlot@@YA_NPEBDAEBUImVec2@@H@Z"
        BeginPlot: (Text, *const Vec2, i32) -> bool;
    "?EndPlot@ImPlot@@YAXXZ"
        EndPlot: ();
    "?SetupAxes@ImPlot@@YAXPEBD0HH@Z"
        SetupAxes: (Text, Text, i32, i32);
    "?SetupAxisLimits@ImPlot@@YAXHNNH@Z"
        SetupAxisLimits: (i32, f64, f64, i32);
    "?SetupAxisTicks@ImPlot@@YAXHPEBNHQEBQEBD_N@Z"
        SetupAxisTicks: (i32, Numbers, i32, *const *const c_char, bool);
    "?SetupLegend@ImPlot@@YAXHH@Z"
        SetupLegend: (i32, i32);
    "?IsPlotHovered@ImPlot@@YA_NXZ"
        IsPlotHovered: () -> bool;
    @GetPlotMousePos: (*mut Vec2);
    "??$PlotLine@N@ImPlot@@YAXPEBDPEBN1HAEBUImPlotSpec@@@Z"
        PlotLine: (Text, Numbers, Numbers, i32, &Spec);
    "??$PlotShaded@N@ImPlot@@YAXPEBDPEBN1HNAEBUImPlotSpec@@@Z"
        PlotShaded: (Text, Numbers, Numbers, i32, f64, &Spec);
    "??$PlotShaded@N@ImPlot@@YAXPEBDPEBN11HAEBUImPlotSpec@@@Z"
        PlotShadedBand: (Text, Numbers, Numbers, Numbers, i32, &Spec);
    "??$PlotScatter@N@ImPlot@@YAXPEBDPEBN1HAEBUImPlotSpec@@@Z"
        PlotScatter: (Text, Numbers, Numbers, i32, &Spec);
    "??$PlotBars@N@ImPlot@@YAXPEBDPEBN1HNAEBUImPlotSpec@@@Z"
        PlotBars: (Text, Numbers, Numbers, i32, f64, &Spec);
}

/// `ImPlotPlot`, and an `ImPlotAxis` of it. `names.py` compares them.
mod plot {
    pub const AXES: usize = 24;
    pub const AXIS: usize = 376;
    pub const AXIS_ENABLED: usize = 364;
    pub const SETUP_LOCKED: usize = 2550;
}

#[allow(non_snake_case)]
mod own {
    use super::*;
    use core::ffi::c_void;

    from_cpp! {
        "?GetCurrentContext@ImPlot@@YAPEAUImPlotContext@@XZ" fn context() -> *mut c_void;
        "?GetCurrentPlot@ImPlot@@YAPEAUImPlotPlot@@XZ" fn current() -> *const bool;
        "?GetPlotMousePos@ImPlot@@YA?AUImPlotPoint@@HH@Z" fn mouse(a: *mut [f64; 2], b: i32, c: i32) -> *mut [f64; 2];
    }

    pub unsafe extern "C-unwind" fn HasContext() -> bool {
        !context().is_null()
    }
    pub unsafe extern "C-unwind" fn IsInPlot() -> bool {
        !current().is_null()
    }
    pub unsafe extern "C-unwind" fn IsInSetup() -> bool {
        !*current().add(plot::SETUP_LOCKED)
    }
    pub unsafe extern "C-unwind" fn HasAxis(axis: i32) -> bool {
        *current().add(plot::AXES + axis as usize * plot::AXIS + plot::AXIS_ENABLED)
    }
    pub unsafe extern "C-unwind" fn GetPlotMousePos(to: *mut Vec2) {
        let mut at = [0.0; 2];
        mouse(&mut at, ANY, ANY);
        *to = Vec2::new(at[0] as f32, at[1] as f32);
    }
}

/// `ImAxis_COUNT`
const AXES: i32 = 6;

/// What stands for the classes that only have numbers
struct Classes;
known!(Classes);

const NUMBERS: &[(&CStr, &[(&CStr, i32)])] = &[
    (
        c"ImPlotFlags",
        &[
            (c"None", 0),
            (c"NoTitle", 1),
            (c"NoLegend", 2),
            (c"NoMouseText", 4),
            (c"NoInputs", 8),
            (c"NoMenus", 1 << 4),
            (c"NoBoxSelect", 1 << 5),
            (c"Crosshairs", 1 << 8),
            (c"CanvasOnly", 0x37),
        ],
    ),
    (
        c"ImPlotAxisFlags",
        &[
            (c"None", 0),
            (c"NoLabel", 1),
            (c"NoGridLines", 2),
            (c"NoTickMarks", 4),
            (c"NoTickLabels", 8),
            (c"Opposite", 1 << 8),
            (c"AutoFit", 1 << 11),
            (c"NoDecorations", 0xf),
        ],
    ),
    (c"ImPlotCond", &[(c"None", 0), (c"Always", 1), (c"Once", 2)]),
    (c"ImAxis", &[(c"X1", 0), (c"X2", 1), (c"X3", 2), (c"Y1", 3), (c"Y2", 4), (c"Y3", 5)]),
    (c"ImPlotBarsFlags", &[(c"None", 0), (c"Horizontal", 1 << 10)]),
    (c"ImPlotLegendFlags", &[(c"None", 0), (c"NoButtons", 1), (c"NoMenus", 8), (c"Outside", 1 << 4), (c"Horizontal", 1 << 5)]),
    (
        c"ImPlotLocation",
        &[
            (c"Center", 0),
            (c"North", 1),
            (c"South", 2),
            (c"West", 4),
            (c"East", 8),
            (c"NorthWest", 5),
            (c"NorthEast", 9),
            (c"SouthWest", 6),
            (c"SouthEast", 10),
        ],
    ),
];

thread_local! {
    /// What `SetNextLineStyle` and `SetNextFillStyle` have said, until something is drawn or the diagram begins or ends
    static NEXT: Cell<Look> = const { Cell::new(USUAL) };
}

fn take_look(flags: i32) -> Look {
    Look { flags, ..NEXT.replace(USUAL) }
}

unsafe fn is_in_plot() -> bool {
    (implot().HasContext)() && (implot().IsInPlot)()
}

unsafe fn is_in_setup() -> bool {
    is_in_plot() && (implot().IsInSetup)()
}

unsafe fn has_axis(axis: i32) -> bool {
    (0..AXES).contains(&axis) && (implot().HasAxis)(axis)
}

impl Any {
    unsafe fn is_table(self) -> bool {
        (lua().kind)(self.l, self.at) == LUA_TABLE
    }

    /// Reads the value with this number, counted from 0, if it is of this kind.
    unsafe fn read<R>(self, i: i32, kind: c_int, read: impl FnOnce(c_int) -> R) -> Option<R> {
        let lua = lua();
        (lua.pushnumber)(self.l, f64::from(i) + 1.0);
        (lua.gettable)(self.l, self.at);
        let value = ((lua.kind)(self.l, -1) == kind).then(|| read(-1));
        lua.pop(self.l, 1);
        value
    }

    unsafe fn number(self, i: i32) -> Option<f64> {
        self.read(i, NUMBER, |at| (lua().tonumber)(self.l, at))
    }
}

/// As many numbers of all tables as there are in each of them, and at most `count`. None outside of a diagram
unsafe fn columns<const N: usize>(tables: [Any; N], count: i32) -> ([Vec<f64>; N], i32) {
    let mut all = [const { Vec::new() }; N];
    if !is_in_plot() || !tables.iter().all(|t| t.is_table()) {
        return (all, 0);
    }
    'rows: for i in 0..count {
        let mut row = [0.0; N];
        for (value, table) in row.iter_mut().zip(tables) {
            match table.number(i) {
                Some(number) => *value = number,
                None => break 'rows,
            }
        }
        all.iter_mut().zip(row).for_each(|(column, value)| column.push(value));
    }
    let count = all[0].len() as i32;
    (all, count)
}

unsafe fn set_ticks(axis: i32, values: Any, labels: Any, count: i32, keeps_usual: bool) {
    if !is_in_setup() || !has_axis(axis) || !values.is_table() {
        return;
    }
    let has_labels = labels.is_table();
    let (mut places, mut texts) = (Vec::new(), Vec::<CString>::new());
    for i in 0..count {
        let Some(place) = values.number(i) else { break };
        if has_labels {
            let Some(text) = labels.read(i, STRING, |at| CStr::from_ptr((lua().tolstring)(labels.l, at, core::ptr::null_mut())).into()) else {
                break;
            };
            texts.push(text);
        }
        places.push(place);
    }
    if places.is_empty() {
        return;
    }
    // The library copies them.
    let texts: Vec<_> = texts.iter().map(|text| text.as_ptr()).collect();
    (implot().SetupAxisTicks)(axis, places.as_ptr(), places.len() as i32, if has_labels { texts.as_ptr() } else { null() }, keeps_usual);
}

unsafe fn bars(name: Text, x: Any, y: Any, count: i32, width: f64, flags: i32) -> Nothing {
    let ([x, y], count) = columns([x, y], count);
    let look = Spec::from(take_look(flags));
    if count > 0 {
        (implot().PlotBars)(name, x.as_ptr(), y.as_ptr(), count, width, &look);
    }
    Nothing
}

/// # Safety
/// `l` is the state of the scripts.
pub unsafe fn offer(l: *mut State) {
    let functions = [
        (
            c"BeginPlot",
            free(|title: Text, size: ByValue<Vec2>, flags: i32| {
                if !(implot().HasContext)() || (implot().IsInPlot)() {
                    return false;
                }
                NEXT.set(USUAL);
                (implot().BeginPlot)(title, &size.0, flags)
            }),
        ),
        (
            c"EndPlot",
            free(|| {
                NEXT.set(USUAL);
                if is_in_plot() {
                    (implot().EndPlot)();
                }
                Nothing
            }),
        ),
        (
            c"SetupAxes",
            free(|x: Text, y: Text, x_flags: i32, y_flags: i32| {
                if is_in_setup() {
                    (implot().SetupAxes)(x, y, x_flags, y_flags);
                }
                Nothing
            }),
        ),
        (
            c"SetupAxisLimits",
            free(|axis: i32, from: f64, to: f64, when: i32| {
                if is_in_setup() && has_axis(axis) {
                    (implot().SetupAxisLimits)(axis, from, to, when);
                }
                Nothing
            }),
        ),
        (
            c"SetupAxisTicks",
            free(|axis: i32, values: Any, labels: Any, count: i32, keeps_usual: bool| {
                set_ticks(axis, values, labels, count, keeps_usual);
                Nothing
            }),
        ),
        (
            c"SetupLegend",
            free(|place: i32, flags: i32| {
                if is_in_setup() {
                    (implot().SetupLegend)(place, flags);
                }
                Nothing
            }),
        ),
        (
            c"SetNextLineStyle",
            free(|color: Out<Color>, weight: f32| {
                let mut next = NEXT.get();
                next.line = *color.0;
                if weight > 0.0 {
                    next.weight = weight;
                }
                NEXT.set(next);
                Nothing
            }),
        ),
        (
            c"SetNextFillStyle",
            free(|color: Out<Color>, alpha: f32| {
                NEXT.set(Look { fill: *color.0, alpha: alpha.clamp(0.0, 1.0), ..NEXT.get() });
                Nothing
            }),
        ),
        (c"IsPlotHovered", free(|| is_in_plot() && (implot().IsPlotHovered)())),
        (
            // In the measures of the first two axes
            c"GetPlotMousePos",
            free(|| {
                let mut at = Vec2::ZERO;
                if is_in_plot() {
                    (implot().GetPlotMousePos)(&mut at);
                }
                New(at)
            }),
        ),
        (
            c"PlotLine",
            free(|name: Text, x: Any, y: Any, count: i32| {
                let ([x, y], count) = columns([x, y], count);
                let look = Spec::from(take_look(0));
                if count > 0 {
                    (implot().PlotLine)(name, x.as_ptr(), y.as_ptr(), count, &look);
                }
                Nothing
            }),
        ),
        (
            // Between the line and this height
            c"PlotShaded",
            free(|name: Text, x: Any, y: Any, count: i32, from: f64| {
                let ([x, y], count) = columns([x, y], count);
                let look = Spec::from(take_look(0));
                if count > 0 {
                    (implot().PlotShaded)(name, x.as_ptr(), y.as_ptr(), count, from, &look);
                }
                Nothing
            }),
        ),
        (
            // Between two lines
            c"PlotShadedBand",
            free(|name: Text, x: Any, y: Any, other: Any, count: i32| {
                let ([x, y, other], count) = columns([x, y, other], count);
                let look = Spec::from(take_look(0));
                if count > 0 {
                    (implot().PlotShadedBand)(name, x.as_ptr(), y.as_ptr(), other.as_ptr(), count, &look);
                }
                Nothing
            }),
        ),
        (
            c"PlotScatter",
            free(|name: Text, x: Any, y: Any, count: i32| {
                let ([x, y], count) = columns([x, y], count);
                let look = Spec::from(take_look(0));
                if count > 0 {
                    (implot().PlotScatter)(name, x.as_ptr(), y.as_ptr(), count, &look);
                }
                Nothing
            }),
        ),
        (c"PlotBars", free(|name: Text, x: Any, y: Any, count: i32, width: f64| bars(name, x, y, count, width, 0))),
        (c"PlotBars", free(|name: Text, x: Any, y: Any, count: i32, width: f64, flags: i32| bars(name, x, y, count, width, flags))),
    ];
    offer_in(l, c"ImPlot", &functions);
    for (name, all) in NUMBERS {
        Whole::<Classes>::new(name).constants(all).register(l, None);
    }
}
