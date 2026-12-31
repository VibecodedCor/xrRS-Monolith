//! `ImGui`: windows that scripts make with Dear ImGui, mostly for debugging. The library is C++ of others. Its functions are passed on, some with
//! fewer arguments than there, as `script_imgui_script.cpp` and `script_imgui_inline.h` had them.

use super::bind::call::Overload;
use super::bind::offer::{free, known, offer_in, Answer, ByValue, Choice, New, Nothing, Out, Text};
use super::bind::whole::Whole;
use super::imgui_numbers::NUMBERS;
use super::lua::State;
use super::pass_on::{as_they_are, table, By, Of};
use crate::math::color::rgba_f;
use crate::math::{Color, Vec2, Vec3, Vec4};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{null, null_mut};

table! {
    /// The functions of the library, and what is made of them in [`own`]. Where it has several of a name, one has another name here. `*mut`
    /// are arguments that the library changes and scripts get back.
    ImGui, imgui;
    "?GetVersion@ImGui@@YAPEBDXZ"
        GetVersion: () -> Text;

    "?Begin@ImGui@@YA_NPEBDPEA_NH@Z"
        Begin: (Text, *mut bool, i32) -> bool;
    "?End@ImGui@@YAXXZ"
        End: ();
    "?BeginChild@ImGui@@YA_NPEBDAEBUImVec2@@HH@Z"
        BeginChild: (Text, By<Vec2>, i32, i32) -> bool;
    "?EndChild@ImGui@@YAXXZ"
        EndChild: ();
    "?IsWindowAppearing@ImGui@@YA_NXZ"
        IsWindowAppearing: () -> bool;
    "?IsWindowCollapsed@ImGui@@YA_NXZ"
        IsWindowCollapsed: () -> bool;
    "?IsWindowFocused@ImGui@@YA_NH@Z"
        IsWindowFocused: (i32) -> bool;
    "?IsWindowHovered@ImGui@@YA_NH@Z"
        IsWindowHovered: (i32) -> bool;
    "?GetWindowDpiScale@ImGui@@YAMXZ"
        GetWindowDpiScale: () -> f32;
    "?GetWindowPos@ImGui@@YA?AUImVec2@@XZ"
        GetWindowPos: (*mut Vec2);
    "?GetWindowSize@ImGui@@YA?AUImVec2@@XZ"
        GetWindowSize: (*mut Vec2);
    "?GetWindowWidth@ImGui@@YAMXZ"
        GetWindowWidth: () -> f32;
    "?GetWindowHeight@ImGui@@YAMXZ"
        GetWindowHeight: () -> f32;
    "?SetNextWindowPos@ImGui@@YAXAEBUImVec2@@H0@Z"
        SetNextWindowPos: (Of<Vec2>, i32, Of<Vec2>);
    "?SetNextWindowSize@ImGui@@YAXAEBUImVec2@@H@Z"
        SetNextWindowSize: (Of<Vec2>, i32);
    @SetNextWindowSizeConstraints: (Of<Vec2>, Of<Vec2>);
    "?SetNextWindowContentSize@ImGui@@YAXAEBUImVec2@@@Z"
        SetNextWindowContentSize: (Of<Vec2>);
    "?SetNextWindowCollapsed@ImGui@@YAX_NH@Z"
        SetNextWindowCollapsed: (bool, i32);
    "?SetNextWindowFocus@ImGui@@YAXXZ"
        SetNextWindowFocus: ();
    "?SetNextWindowScroll@ImGui@@YAXAEBUImVec2@@@Z"
        SetNextWindowScroll: (Of<Vec2>);
    "?SetNextWindowBgAlpha@ImGui@@YAXM@Z"
        SetNextWindowBgAlpha: (f32);
    "?SetWindowPos@ImGui@@YAXAEBUImVec2@@H@Z"
        SetWindowPos: (Of<Vec2>, i32);
    "?SetWindowSize@ImGui@@YAXAEBUImVec2@@H@Z"
        SetWindowSize: (Of<Vec2>, i32);
    "?SetWindowCollapsed@ImGui@@YAX_NH@Z"
        SetWindowCollapsed: (bool, i32);
    "?SetWindowCollapsed@ImGui@@YAXPEBD_NH@Z"
        SetWindowCollapsedOf: (Text, bool, i32);
    "?SetWindowFocus@ImGui@@YAXXZ"
        SetWindowFocus: ();
    "?SetWindowFocus@ImGui@@YAXPEBD@Z"
        SetWindowFocusTo: (Text);

    "?GetScrollX@ImGui@@YAMXZ"
        GetScrollX: () -> f32;
    "?GetScrollY@ImGui@@YAMXZ"
        GetScrollY: () -> f32;
    "?SetScrollX@ImGui@@YAXM@Z"
        SetScrollX: (f32);
    "?SetScrollY@ImGui@@YAXM@Z"
        SetScrollY: (f32);
    "?GetScrollMaxX@ImGui@@YAMXZ"
        GetScrollMaxX: () -> f32;
    "?GetScrollMaxY@ImGui@@YAMXZ"
        GetScrollMaxY: () -> f32;
    "?SetScrollHereX@ImGui@@YAXM@Z"
        SetScrollHereX: (f32);
    "?SetScrollHereY@ImGui@@YAXM@Z"
        SetScrollHereY: (f32);
    "?SetScrollFromPosX@ImGui@@YAXMM@Z"
        SetScrollFromPosX: (f32, f32);
    "?SetScrollFromPosY@ImGui@@YAXMM@Z"
        SetScrollFromPosY: (f32, f32);

    "?PushStyleColor@ImGui@@YAXHI@Z"
        PushStyleColor: (i32, u32);
    "?PushStyleColor@ImGui@@YAXHAEBUImVec4@@@Z"
        PushStyleColorOf: (i32, Of<Color>);
    "?PopStyleColor@ImGui@@YAXH@Z"
        PopStyleColor: (i32);
    "?PushStyleVar@ImGui@@YAXHM@Z"
        PushStyleVar: (i32, f32);
    "?PushStyleVar@ImGui@@YAXHAEBUImVec2@@@Z"
        PushStyleVarOf: (i32, By<Vec2>);
    "?PushStyleVarX@ImGui@@YAXHM@Z"
        PushStyleVarX: (i32, f32);
    "?PushStyleVarY@ImGui@@YAXHM@Z"
        PushStyleVarY: (i32, f32);
    "?PopStyleVar@ImGui@@YAXH@Z"
        PopStyleVar: (i32);
    "?GetStyleColorVec4@ImGui@@YAAEBUImVec4@@H@Z"
        GetStyleColorVec4: (i32) -> *const Color;
    /// The one of the game with this name, or the usual one
    @PushFont: (Text);
    "?PopFont@ImGui@@YAXXZ"
        PopFont: ();
    "?GetFontSize@ImGui@@YAMXZ"
        GetFontSize: () -> f32;
    "?PushItemFlag@ImGui@@YAXH_N@Z"
        PushItemFlag: (i32, bool);
    "?PopItemFlag@ImGui@@YAXXZ"
        PopItemFlag: ();
    "?PushItemWidth@ImGui@@YAXM@Z"
        PushItemWidth: (f32);
    "?PopItemWidth@ImGui@@YAXXZ"
        PopItemWidth: ();
    "?SetNextItemWidth@ImGui@@YAXM@Z"
        SetNextItemWidth: (f32);
    "?CalcItemWidth@ImGui@@YAMXZ"
        CalcItemWidth: () -> f32;
    "?PushTextWrapPos@ImGui@@YAXM@Z"
        PushTextWrapPos: (f32);
    "?PopTextWrapPos@ImGui@@YAXXZ"
        PopTextWrapPos: ();

    "?GetCursorScreenPos@ImGui@@YA?AUImVec2@@XZ"
        GetCursorScreenPos: (*mut Vec2);
    "?SetCursorScreenPos@ImGui@@YAXAEBUImVec2@@@Z"
        SetCursorScreenPos: (Of<Vec2>);
    "?GetContentRegionAvail@ImGui@@YA?AUImVec2@@XZ"
        GetContentRegionAvail: (*mut Vec2);
    "?GetCursorPos@ImGui@@YA?AUImVec2@@XZ"
        GetCursorPos: (*mut Vec2);
    "?GetCursorPosX@ImGui@@YAMXZ"
        GetCursorPosX: () -> f32;
    "?GetCursorPosY@ImGui@@YAMXZ"
        GetCursorPosY: () -> f32;
    "?SetCursorPos@ImGui@@YAXAEBUImVec2@@@Z"
        SetCursorPos: (Of<Vec2>);
    "?SetCursorPosX@ImGui@@YAXM@Z"
        SetCursorPosX: (f32);
    "?SetCursorPosY@ImGui@@YAXM@Z"
        SetCursorPosY: (f32);
    "?GetCursorStartPos@ImGui@@YA?AUImVec2@@XZ"
        GetCursorStartPos: (*mut Vec2);

    "?Separator@ImGui@@YAXXZ"
        Separator: ();
    "?SameLine@ImGui@@YAXMM@Z"
        SameLine: (f32, f32);
    "?NewLine@ImGui@@YAXXZ"
        NewLine: ();
    "?Spacing@ImGui@@YAXXZ"
        Spacing: ();
    "?Dummy@ImGui@@YAXAEBUImVec2@@@Z"
        Dummy: (Of<Vec2>);
    "?Indent@ImGui@@YAXM@Z"
        Indent: (f32);
    "?Unindent@ImGui@@YAXM@Z"
        Unindent: (f32);
    "?BeginGroup@ImGui@@YAXXZ"
        BeginGroup: ();
    "?EndGroup@ImGui@@YAXXZ"
        EndGroup: ();
    "?AlignTextToFramePadding@ImGui@@YAXXZ"
        AlignTextToFramePadding: ();
    "?GetTextLineHeight@ImGui@@YAMXZ"
        GetTextLineHeight: () -> f32;
    "?GetTextLineHeightWithSpacing@ImGui@@YAMXZ"
        GetTextLineHeightWithSpacing: () -> f32;
    "?GetFrameHeight@ImGui@@YAMXZ"
        GetFrameHeight: () -> f32;
    "?GetFrameHeightWithSpacing@ImGui@@YAMXZ"
        GetFrameHeightWithSpacing: () -> f32;

    "?PushID@ImGui@@YAXPEBD@Z"
        PushID: (Text);
    "?PushID@ImGui@@YAXH@Z"
        PushIDNumber: (i32);
    "?PopID@ImGui@@YAXXZ"
        PopID: ();
    "?GetID@ImGui@@YAIPEBD@Z"
        GetID: (Text) -> u32;
    "?GetID@ImGui@@YAIH@Z"
        GetIDNumber: (i32) -> u32;

    /// The text of these is a format of C for one number, which is 0.
    @TextColored: (Of<Color>, Text);
    @TextDisabled: (Text);
    @TextWrapped: (Text);
    @LabelText: (Text, Text);
    @BulletText: (Text);
    @SetTooltip: (Text);
    @SetItemTooltip: (Text);
    "?TextUnformatted@ImGui@@YAXPEBD0@Z"
        TextUnformatted: (Text, *const c_char);
    "?TextLink@ImGui@@YA_NPEBD@Z"
        TextLink: (Text) -> bool;
    "?TextLinkOpenURL@ImGui@@YAXPEBD0@Z"
        TextLinkOpenURL: (Text, Text);
    "?Bullet@ImGui@@YAXXZ"
        Bullet: ();
    "?SeparatorText@ImGui@@YAXPEBD@Z"
        SeparatorText: (Text);
    @CalcTextSize: (*mut Vec2, *const c_char, bool, f32);

    "?Button@ImGui@@YA_NPEBDAEBUImVec2@@@Z"
        Button: (Text, By<Vec2>) -> bool;
    "?SmallButton@ImGui@@YA_NPEBD@Z"
        SmallButton: (Text) -> bool;
    "?InvisibleButton@ImGui@@YA_NPEBDAEBUImVec2@@H@Z"
        InvisibleButton: (Text, By<Vec2>, i32) -> bool;
    "?ArrowButton@ImGui@@YA_NPEBDW4ImGuiDir@@@Z"
        ArrowButton: (Text, Choice) -> bool;
    "?Checkbox@ImGui@@YA_NPEBDPEA_N@Z"
        Checkbox: (Text, *mut bool) -> bool;
    "?RadioButton@ImGui@@YA_NPEBD_N@Z"
        RadioButton: (Text, bool) -> bool;
    "?ProgressBar@ImGui@@YAXMAEBUImVec2@@PEBD@Z"
        ProgressBar: (f32, By<Vec2>, Text);
    "?BeginCombo@ImGui@@YA_NPEBD0H@Z"
        BeginCombo: (Text, Text, i32) -> bool;
    "?EndCombo@ImGui@@YAXXZ"
        EndCombo: ();

    "?DragFloat@ImGui@@YA_NPEBDPEAMMMM0H@Z"
        DragFloat: (Text, *mut f32, f32, f32, f32, Text, i32) -> bool;
    "?DragFloat2@ImGui@@YA_NPEBDQEAMMMM0H@Z"
        DragFloat2: (Text, *mut Vec2, f32, f32, f32, Text, i32) -> bool;
    "?DragFloat3@ImGui@@YA_NPEBDQEAMMMM0H@Z"
        DragFloat3: (Text, *mut Vec3, f32, f32, f32, Text, i32) -> bool;
    "?DragFloat4@ImGui@@YA_NPEBDQEAMMMM0H@Z"
        DragFloat4: (Text, *mut Vec4, f32, f32, f32, Text, i32) -> bool;
    "?DragFloatRange2@ImGui@@YA_NPEBDPEAM1MMM00H@Z"
        DragFloatRange2: (Text, *mut f32, *mut f32, f32, f32, f32, Text, Text, i32) -> bool;
    "?SliderFloat@ImGui@@YA_NPEBDPEAMMM0H@Z"
        SliderFloat: (Text, *mut f32, f32, f32, Text, i32) -> bool;
    "?SliderFloat2@ImGui@@YA_NPEBDQEAMMM0H@Z"
        SliderFloat2: (Text, *mut Vec2, f32, f32, Text, i32) -> bool;
    "?SliderFloat3@ImGui@@YA_NPEBDQEAMMM0H@Z"
        SliderFloat3: (Text, *mut Vec3, f32, f32, Text, i32) -> bool;
    "?SliderFloat4@ImGui@@YA_NPEBDQEAMMM0H@Z"
        SliderFloat4: (Text, *mut Vec4, f32, f32, Text, i32) -> bool;
    "?SliderAngle@ImGui@@YA_NPEBDPEAMMM0H@Z"
        SliderAngle: (Text, *mut f32, f32, f32, Text, i32) -> bool;
    "?InputFloat@ImGui@@YA_NPEBDPEAMMM0H@Z"
        InputFloat: (Text, *mut f32, f32, f32, Text, i32) -> bool;
    "?InputFloat2@ImGui@@YA_NPEBDQEAM0H@Z"
        InputFloat2: (Text, *mut Vec2, Text, i32) -> bool;
    "?InputFloat3@ImGui@@YA_NPEBDQEAM0H@Z"
        InputFloat3: (Text, *mut Vec3, Text, i32) -> bool;
    "?InputFloat4@ImGui@@YA_NPEBDQEAM0H@Z"
        InputFloat4: (Text, *mut Vec4, Text, i32) -> bool;
    "?ColorEdit3@ImGui@@YA_NPEBDQEAMH@Z"
        ColorEdit3: (Text, *mut Color, i32) -> bool;
    "?ColorEdit4@ImGui@@YA_NPEBDQEAMH@Z"
        ColorEdit4: (Text, *mut Color, i32) -> bool;
    "?ColorPicker3@ImGui@@YA_NPEBDQEAMH@Z"
        ColorPicker3: (Text, *mut Color, i32) -> bool;
    @ColorPicker4: (Text, *mut Color, i32) -> bool;
    /// It does not change the color, but scripts get it back.
    "?ColorButton@ImGui@@YA_NPEBDAEBUImVec4@@HAEBUImVec2@@@Z"
        ColorButton: (Text, *mut Color, i32, By<Vec2>) -> bool;
    @InputText: (Text, *mut c_char, usize, i32) -> bool;
    @InputTextMultiline: (Text, *mut c_char, usize, *const Vec2, i32) -> bool;
    @InputTextWithHint: (Text, Text, *mut c_char, usize, i32) -> bool;

    "?TreeNode@ImGui@@YA_NPEBD@Z"
        TreeNode: (Text) -> bool;
    "?TreeNodeEx@ImGui@@YA_NPEBDH@Z"
        TreeNodeEx: (Text, i32) -> bool;
    "?TreePush@ImGui@@YAXPEBD@Z"
        TreePush: (Text);
    "?TreePop@ImGui@@YAXXZ"
        TreePop: ();
    "?GetTreeNodeToLabelSpacing@ImGui@@YAMXZ"
        GetTreeNodeToLabelSpacing: () -> f32;
    "?CollapsingHeader@ImGui@@YA_NPEBDH@Z"
        CollapsingHeader: (Text, i32) -> bool;
    "?CollapsingHeader@ImGui@@YA_NPEBDPEA_NH@Z"
        CollapsingHeaderWithClose: (Text, *mut bool, i32) -> bool;
    "?SetNextItemOpen@ImGui@@YAX_NH@Z"
        SetNextItemOpen: (bool, i32);
    "?BeginListBox@ImGui@@YA_NPEBDAEBUImVec2@@@Z"
        BeginListBox: (Text, By<Vec2>) -> bool;
    "?EndListBox@ImGui@@YAXXZ"
        EndListBox: ();
    "?Selectable@ImGui@@YA_NPEBD_NHAEBUImVec2@@@Z"
        Selectable: (Text, bool, i32, By<Vec2>) -> bool;

    "?BeginMenuBar@ImGui@@YA_NXZ"
        BeginMenuBar: () -> bool;
    "?EndMenuBar@ImGui@@YAXXZ"
        EndMenuBar: ();
    "?BeginMenu@ImGui@@YA_NPEBD_N@Z"
        BeginMenu: (Text, bool) -> bool;
    "?EndMenu@ImGui@@YAXXZ"
        EndMenu: ();
    "?MenuItem@ImGui@@YA_NPEBD0PEA_N_N@Z"
        MenuItem: (Text, Text, *mut bool, bool) -> bool;
    "?BeginTooltip@ImGui@@YA_NXZ"
        BeginTooltip: () -> bool;
    "?EndTooltip@ImGui@@YAXXZ"
        EndTooltip: ();
    "?BeginItemTooltip@ImGui@@YA_NXZ"
        BeginItemTooltip: () -> bool;
    "?BeginPopup@ImGui@@YA_NPEBDH@Z"
        BeginPopup: (Text, i32) -> bool;
    "?BeginPopupModal@ImGui@@YA_NPEBDPEA_NH@Z"
        BeginPopupModal: (Text, *mut bool, i32) -> bool;
    "?EndPopup@ImGui@@YAXXZ"
        EndPopup: ();
    "?OpenPopup@ImGui@@YAXPEBDH@Z"
        OpenPopup: (Text, i32);
    "?OpenPopup@ImGui@@YAXIH@Z"
        OpenPopupNumber: (u32, i32);
    "?OpenPopupOnItemClick@ImGui@@YAXPEBDH@Z"
        OpenPopupOnItemClick: (Text, i32);
    "?CloseCurrentPopup@ImGui@@YAXXZ"
        CloseCurrentPopup: ();
    "?BeginPopupContextItem@ImGui@@YA_NPEBDH@Z"
        BeginPopupContextItem: (Text, i32) -> bool;
    "?BeginPopupContextWindow@ImGui@@YA_NPEBDH@Z"
        BeginPopupContextWindow: (Text, i32) -> bool;
    "?BeginPopupContextVoid@ImGui@@YA_NPEBDH@Z"
        BeginPopupContextVoid: (Text, i32) -> bool;
    "?IsPopupOpen@ImGui@@YA_NPEBDH@Z"
        IsPopupOpen: (Text, i32) -> bool;

    "?BeginTable@ImGui@@YA_NPEBDHHAEBUImVec2@@M@Z"
        BeginTable: (Text, i32, i32, By<Vec2>, f32) -> bool;
    "?EndTable@ImGui@@YAXXZ"
        EndTable: ();
    "?TableNextRow@ImGui@@YAXHM@Z"
        TableNextRow: (i32, f32);
    "?TableNextColumn@ImGui@@YA_NXZ"
        TableNextColumn: () -> bool;
    "?TableSetColumnIndex@ImGui@@YA_NH@Z"
        TableSetColumnIndex: (i32) -> bool;
    "?TableSetupColumn@ImGui@@YAXPEBDHMI@Z"
        TableSetupColumn: (Text, i32, f32, u32);
    "?TableSetupScrollFreeze@ImGui@@YAXHH@Z"
        TableSetupScrollFreeze: (i32, i32);
    "?TableHeader@ImGui@@YAXPEBD@Z"
        TableHeader: (Text);
    "?TableHeadersRow@ImGui@@YAXXZ"
        TableHeadersRow: ();
    "?TableAngledHeadersRow@ImGui@@YAXXZ"
        TableAngledHeadersRow: ();
    "?TableGetColumnCount@ImGui@@YAHXZ"
        TableGetColumnCount: () -> i32;
    "?TableGetColumnIndex@ImGui@@YAHXZ"
        TableGetColumnIndex: () -> i32;
    "?TableGetRowIndex@ImGui@@YAHXZ"
        TableGetRowIndex: () -> i32;
    "?TableGetColumnName@ImGui@@YAPEBDH@Z"
        TableGetColumnName: (i32) -> Text;
    "?TableGetColumnFlags@ImGui@@YAHH@Z"
        TableGetColumnFlags: (i32) -> i32;
    "?TableGetHoveredColumn@ImGui@@YAHXZ"
        TableGetHoveredColumn: () -> i32;
    "?TableSetBgColor@ImGui@@YAXHIH@Z"
        TableSetBgColor: (i32, u32, i32);

    "?BeginTabBar@ImGui@@YA_NPEBDH@Z"
        BeginTabBar: (Text, i32) -> bool;
    "?EndTabBar@ImGui@@YAXXZ"
        EndTabBar: ();
    "?BeginTabItem@ImGui@@YA_NPEBDPEA_NH@Z"
        BeginTabItem: (Text, *mut bool, i32) -> bool;
    "?EndTabItem@ImGui@@YAXXZ"
        EndTabItem: ();
    "?TabItemButton@ImGui@@YA_NPEBDH@Z"
        TabItemButton: (Text, i32) -> bool;
    "?SetTabItemClosed@ImGui@@YAXPEBD@Z"
        SetTabItemClosed: (Text);
    "?BeginDisabled@ImGui@@YAX_N@Z"
        BeginDisabled: (bool);
    "?EndDisabled@ImGui@@YAXXZ"
        EndDisabled: ();
    "?PushClipRect@ImGui@@YAXAEBUImVec2@@0_N@Z"
        PushClipRect: (By<Vec2>, By<Vec2>, bool);
    "?PopClipRect@ImGui@@YAXXZ"
        PopClipRect: ();
    "?SetItemDefaultFocus@ImGui@@YAXXZ"
        SetItemDefaultFocus: ();
    "?SetKeyboardFocusHere@ImGui@@YAXH@Z"
        SetKeyboardFocusHere: (i32);
    "?SetNavCursorVisible@ImGui@@YAX_N@Z"
        SetNavCursorVisible: (bool);
    "?SetNextItemAllowOverlap@ImGui@@YAXXZ"
        SetNextItemAllowOverlap: ();

    "?IsItemHovered@ImGui@@YA_NH@Z"
        IsItemHovered: (i32) -> bool;
    "?IsItemActive@ImGui@@YA_NXZ"
        IsItemActive: () -> bool;
    "?IsItemFocused@ImGui@@YA_NXZ"
        IsItemFocused: () -> bool;
    "?IsItemClicked@ImGui@@YA_NH@Z"
        IsItemClicked: (i32) -> bool;
    "?IsItemVisible@ImGui@@YA_NXZ"
        IsItemVisible: () -> bool;
    "?IsItemEdited@ImGui@@YA_NXZ"
        IsItemEdited: () -> bool;
    "?IsItemActivated@ImGui@@YA_NXZ"
        IsItemActivated: () -> bool;
    "?IsItemDeactivated@ImGui@@YA_NXZ"
        IsItemDeactivated: () -> bool;
    "?IsItemDeactivatedAfterEdit@ImGui@@YA_NXZ"
        IsItemDeactivatedAfterEdit: () -> bool;
    "?IsItemToggledOpen@ImGui@@YA_NXZ"
        IsItemToggledOpen: () -> bool;
    "?IsAnyItemHovered@ImGui@@YA_NXZ"
        IsAnyItemHovered: () -> bool;
    "?IsAnyItemActive@ImGui@@YA_NXZ"
        IsAnyItemActive: () -> bool;
    "?IsAnyItemFocused@ImGui@@YA_NXZ"
        IsAnyItemFocused: () -> bool;
    "?GetItemID@ImGui@@YAIXZ"
        GetItemID: () -> u32;
    "?GetItemRectMin@ImGui@@YA?AUImVec2@@XZ"
        GetItemRectMin: (*mut Vec2);
    "?GetItemRectMax@ImGui@@YA?AUImVec2@@XZ"
        GetItemRectMax: (*mut Vec2);
    "?GetItemRectSize@ImGui@@YA?AUImVec2@@XZ"
        GetItemRectSize: (*mut Vec2);

    "?IsKeyDown@ImGui@@YA_NW4ImGuiKey@@@Z"
        IsKeyDown: (Choice) -> bool;
    "?IsKeyPressed@ImGui@@YA_NW4ImGuiKey@@_N@Z"
        IsKeyPressed: (Choice, bool) -> bool;
    "?IsKeyReleased@ImGui@@YA_NW4ImGuiKey@@@Z"
        IsKeyReleased: (Choice) -> bool;
    "?IsKeyChordPressed@ImGui@@YA_NH@Z"
        IsKeyChordPressed: (i32) -> bool;
    "?GetKeyPressedAmount@ImGui@@YAHW4ImGuiKey@@MM@Z"
        GetKeyPressedAmount: (Choice, f32, f32) -> i32;
    "?GetKeyName@ImGui@@YAPEBDW4ImGuiKey@@@Z"
        GetKeyName: (Choice) -> Text;
    "?SetNextFrameWantCaptureKeyboard@ImGui@@YAX_N@Z"
        SetNextFrameWantCaptureKeyboard: (bool);
    "?Shortcut@ImGui@@YA_NHH@Z"
        Shortcut: (i32, i32) -> bool;
    "?SetNextItemShortcut@ImGui@@YAXHH@Z"
        SetNextItemShortcut: (i32, i32);
    "?SetItemKeyOwner@ImGui@@YAXW4ImGuiKey@@@Z"
        SetItemKeyOwner: (Choice);
    "?SetItemKeyOwner@ImGui@@YAXW4ImGuiKey@@H@Z"
        SetItemKeyOwnerAs: (Choice, i32);

    "?IsMouseDown@ImGui@@YA_NH@Z"
        IsMouseDown: (i32) -> bool;
    "?IsMouseClicked@ImGui@@YA_NH_N@Z"
        IsMouseClicked: (i32, bool) -> bool;
    "?IsMouseReleased@ImGui@@YA_NH@Z"
        IsMouseReleased: (i32) -> bool;
    "?IsMouseDoubleClicked@ImGui@@YA_NH@Z"
        IsMouseDoubleClicked: (i32) -> bool;
    "?IsMouseReleasedWithDelay@ImGui@@YA_NHM@Z"
        IsMouseReleasedWithDelay: (i32, f32) -> bool;
    "?GetMouseClickedCount@ImGui@@YAHH@Z"
        GetMouseClickedCount: (i32) -> i32;
    "?IsMouseHoveringRect@ImGui@@YA_NAEBUImVec2@@0_N@Z"
        IsMouseHoveringRect: (By<Vec2>, By<Vec2>, bool) -> bool;
    "?IsMousePosValid@ImGui@@YA_NPEBUImVec2@@@Z"
        IsMousePosValid: (By<Vec2>) -> bool;
    "?IsAnyMouseDown@ImGui@@YA_NXZ"
        IsAnyMouseDown: () -> bool;
    "?GetMousePos@ImGui@@YA?AUImVec2@@XZ"
        GetMousePos: (*mut Vec2);
    "?GetMousePosOnOpeningCurrentPopup@ImGui@@YA?AUImVec2@@XZ"
        GetMousePosOnOpeningCurrentPopup: (*mut Vec2);
    "?IsMouseDragging@ImGui@@YA_NHM@Z"
        IsMouseDragging: (i32, f32) -> bool;
    "?GetMouseDragDelta@ImGui@@YA?AUImVec2@@HM@Z"
        GetMouseDragDelta: (*mut Vec2, i32, f32);
    "?ResetMouseDragDelta@ImGui@@YAXH@Z"
        ResetMouseDragDelta: (i32);
    "?SetNextFrameWantCaptureMouse@ImGui@@YAX_N@Z"
        SetNextFrameWantCaptureMouse: (bool);
    "?SetMouseCursor@ImGui@@YAXH@Z"
        SetMouseCursor: (i32);
    "?GetClipboardText@ImGui@@YAPEBDXZ"
        GetClipboardText: () -> Text;
    "?SetClipboardText@ImGui@@YAXPEBD@Z"
        SetClipboardText: (Text);

    /// Into the window of now, at places on the screen
    @DrawLine: (By<Vec2>, By<Vec2>, u32, f32);
    @DrawRectFilled: (By<Vec2>, By<Vec2>, u32, f32);
    @DrawRect: (By<Vec2>, By<Vec2>, u32, f32, f32);
    @DrawText: (By<Vec2>, u32, Text);
    @DrawTriangleFilled: (By<Vec2>, By<Vec2>, By<Vec2>, u32);
}

/// Functions that want something more of the library
#[allow(non_snake_case)]
mod own {
    use super::*;
    use crate::dear_imgui::raw;
    use core::ffi::c_void;

    from_cpp! {
        "?PushFont@ImGui@@YAXPEAUImFont@@@Z" fn font(a: *mut c_void);
        "?SetNextWindowSizeConstraints@ImGui@@YAXAEBUImVec2@@0P6AXPEAUImGuiSizeCallbackData@@@ZPEAX@Z" fn limits(a: Of<Vec2>, b: Of<Vec2>, c: *const c_void, d: *mut c_void);
        // These want what the format asks for, one number. Windows passes it as it would pass it to a function that has it.
        "?TextColored@ImGui@@YAXAEBUImVec4@@PEBDZZ" fn colored(a: Of<Color>, b: Text, c: c_int);
        "?TextDisabled@ImGui@@YAXPEBDZZ" fn disabled(a: Text, b: c_int);
        "?TextWrapped@ImGui@@YAXPEBDZZ" fn wrapped(a: Text, b: c_int);
        "?LabelText@ImGui@@YAXPEBD0ZZ" fn label(a: Text, b: Text, c: c_int);
        "?BulletText@ImGui@@YAXPEBDZZ" fn bullet(a: Text, b: c_int);
        "?SetTooltip@ImGui@@YAXPEBDZZ" fn tooltip(a: Text, b: c_int);
        "?SetItemTooltip@ImGui@@YAXPEBDZZ" fn item_tooltip(a: Text, b: c_int);
        "?CalcTextSize@ImGui@@YA?AUImVec2@@PEBD0_NM@Z" fn size_of_text(a: *mut Vec2, b: *const c_char, c: *const c_char, d: bool, e: f32) -> *mut Vec2;
        "?ColorPicker4@ImGui@@YA_NPEBDQEAMHPEBM@Z" fn picker(a: Text, b: *mut Color, c: c_int, d: *const Color) -> bool;
        "?InputText@ImGui@@YA_NPEBDPEAD_KHP6AHPEAUImGuiInputTextCallbackData@@@ZPEAX@Z" fn input(a: Text, b: *mut c_char, c: usize, d: c_int, e: *const c_void, f: *mut c_void) -> bool;
        "?InputTextMultiline@ImGui@@YA_NPEBDPEAD_KAEBUImVec2@@HP6AHPEAUImGuiInputTextCallbackData@@@ZPEAX@Z" fn input_lines(a: Text, b: *mut c_char, c: usize, d: *const Vec2, e: c_int, f: *const c_void, g: *mut c_void) -> bool;
        "?InputTextWithHint@ImGui@@YA_NPEBD0PEAD_KHP6AHPEAUImGuiInputTextCallbackData@@@ZPEAX@Z" fn input_hint(a: Text, b: Text, c: *mut c_char, d: usize, e: c_int, f: *const c_void, g: *mut c_void) -> bool;
        "?AddLine@ImDrawList@@QEAAXAEBUImVec2@@0IM@Z" fn line(a: *mut c_void, b: By<Vec2>, c: By<Vec2>, d: u32, e: f32);
        "?AddRectFilled@ImDrawList@@QEAAXAEBUImVec2@@0IMH@Z" fn filled(a: *mut c_void, b: By<Vec2>, c: By<Vec2>, d: u32, e: f32, f: c_int);
        "?AddRect@ImDrawList@@QEAAXAEBUImVec2@@0IMHM@Z" fn frame(a: *mut c_void, b: By<Vec2>, c: By<Vec2>, d: u32, e: f32, f: c_int, g: f32);
        "?AddText@ImDrawList@@QEAAXAEBUImVec2@@IPEBD1@Z" fn text(a: *mut c_void, b: By<Vec2>, c: u32, d: Text, e: *const c_char);
        "?AddTriangleFilled@ImDrawList@@QEAAXAEBUImVec2@@00I@Z" fn triangle(a: *mut c_void, b: By<Vec2>, c: By<Vec2>, d: By<Vec2>, e: u32);
    }

    macro_rules! own {
        ($(fn $name:ident($($arg:ident: $t:ty),*) $(-> $answer:ty)? $body:block)*) => {
            $(pub unsafe extern "C-unwind" fn $name($($arg: $t),*) $(-> $answer)? $body)*
        };
    }
    own! {
        fn SetNextWindowSizeConstraints(least: Of<Vec2>, most: Of<Vec2>) { limits(least, most, null(), null_mut()) }
        fn PushFont(name: Text) { font(crate::editor::font_of_name(name.0)) }
        fn TextColored(color: Of<Color>, text: Text) { colored(color, text, 0) }
        fn TextDisabled(text: Text) { disabled(text, 0) }
        fn TextWrapped(text: Text) { wrapped(text, 0) }
        fn LabelText(name: Text, text: Text) { label(name, text, 0) }
        fn BulletText(text: Text) { bullet(text, 0) }
        fn SetTooltip(text: Text) { tooltip(text, 0) }
        fn SetItemTooltip(text: Text) { item_tooltip(text, 0) }
        fn CalcTextSize(to: *mut Vec2, text: *const c_char, hides_id: bool, wraps_at: f32) { size_of_text(to, text, null(), hides_id, wraps_at); }
        fn ColorPicker4(name: Text, color: *mut Color, flags: i32) -> bool { picker(name, color, flags, null()) }
        fn InputText(name: Text, text: *mut c_char, room: usize, flags: i32) -> bool { input(name, text, room, flags, null(), null_mut()) }
        fn InputTextMultiline(name: Text, text: *mut c_char, room: usize, size: *const Vec2, flags: i32) -> bool {
            input_lines(name, text, room, size, flags, null(), null_mut())
        }
        fn InputTextWithHint(name: Text, hint: Text, text: *mut c_char, room: usize, flags: i32) -> bool {
            input_hint(name, hint, text, room, flags, null(), null_mut())
        }
        fn DrawLine(a: By<Vec2>, b: By<Vec2>, color: u32, width: f32) { line(raw::GetWindowDrawList(), a, b, color, width) }
        fn DrawRectFilled(a: By<Vec2>, b: By<Vec2>, color: u32, round: f32) { filled(raw::GetWindowDrawList(), a, b, color, round, 0) }
        fn DrawRect(a: By<Vec2>, b: By<Vec2>, color: u32, round: f32, width: f32) { frame(raw::GetWindowDrawList(), a, b, color, round, 0, width) }
        fn DrawText(at: By<Vec2>, color: u32, words: Text) { text(raw::GetWindowDrawList(), at, color, words, null()) }
        fn DrawTriangleFilled(a: By<Vec2>, b: By<Vec2>, c: By<Vec2>, color: u32) { triangle(raw::GetWindowDrawList(), a, b, c, color) }
    }
}

/// What stands for the classes that only have numbers
struct Numbers;
known!(Numbers);

/// Where the library gives a place, with these arguments behind it
macro_rules! place {
    ($function:ident $(, $arg:expr)*) => {{
        let mut to = Vec2::ZERO;
        (imgui().$function)(&mut to $(, $arg)*);
        New(to)
    }};
}

macro_rules! places {
    ($($function:ident)*) => { [$((as_they_are!(@name $function), free(|| place!($function)))),*] };
}

/// The size of a button that says none
const BUTTON: Vec2 = Vec2::new(80.0, 22.0);

/// Lets the player type into `text`, of which there may be `room` bytes with the 0 at the end. Gives the text then, and if it has changed.
unsafe fn typed(text: Text, room: i32, ask: impl FnOnce(*mut c_char, usize) -> bool) -> (Letters, bool) {
    let room = room.max(1) as usize;
    let mut letters = if text.0.is_null() { Vec::new() } else { CStr::from_ptr(text.0).to_bytes().to_vec() };
    // The library writes as much as there may be. A longer text is still whole, and ends with a 0.
    letters.resize(room.max(letters.len()) + 1, 0);
    let changed = ask(letters.as_mut_ptr().cast(), room);
    let length = letters.iter().position(|&c| c == 0).unwrap_or(letters.len());
    letters.truncate(length);
    (Letters(letters), changed)
}

struct Letters(Vec<u8>);

impl Answer for Letters {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.0.as_slice().give(l)
    }
}

unsafe fn functions() -> Vec<(&'static CStr, Overload)> {
    let mut all = Vec::from(as_they_are!(imgui;
        GetVersion, Begin, End, BeginChild, EndChild, IsWindowAppearing, IsWindowCollapsed, IsWindowFocused, IsWindowHovered, GetWindowDpiScale,
        GetWindowWidth, GetWindowHeight, SetNextWindowPos, SetNextWindowSize, SetNextWindowSizeConstraints, SetNextWindowContentSize,
        SetNextWindowCollapsed, SetNextWindowFocus, SetNextWindowScroll, SetNextWindowBgAlpha, SetWindowPos, SetWindowSize, SetWindowCollapsed,
        SetWindowCollapsedOf as c"SetWindowCollapsed", SetWindowFocus, SetWindowFocusTo as c"SetWindowFocus",
        GetScrollX, GetScrollY, SetScrollX, SetScrollY, GetScrollMaxX, GetScrollMaxY, SetScrollHereX, SetScrollHereY, SetScrollFromPosX, SetScrollFromPosY,
        PushStyleColor, PushStyleColorOf as c"PushStyleColor", PopStyleColor, PushStyleVar, PushStyleVarOf as c"PushStyleVar", PushStyleVarX, PushStyleVarY,
        PopStyleVar, PushFont, PopFont, GetFontSize, PushItemFlag, PopItemFlag, PushItemWidth, PopItemWidth, SetNextItemWidth, CalcItemWidth,
        PushTextWrapPos, PopTextWrapPos,
        SetCursorScreenPos, GetCursorPosX, GetCursorPosY, SetCursorPos, SetCursorPosX, SetCursorPosY,
        Separator, SameLine, NewLine, Spacing, Dummy, Indent, Unindent, BeginGroup, EndGroup, AlignTextToFramePadding, GetTextLineHeight,
        GetTextLineHeightWithSpacing, GetFrameHeight, GetFrameHeightWithSpacing,
        PushID, PushIDNumber as c"PushID", PopID, GetID, GetIDNumber as c"GetID",
        TextColored, TextDisabled, TextWrapped, LabelText, BulletText, SetTooltip, SetItemTooltip, TextLink, TextLinkOpenURL, Bullet, SeparatorText,
        Button, SmallButton, InvisibleButton, ArrowButton, Checkbox, RadioButton, ProgressBar, BeginCombo, EndCombo,
        DragFloat, DragFloat2, DragFloat3, DragFloat4, DragFloatRange2, SliderFloat, SliderFloat2, SliderFloat3, SliderFloat4, SliderAngle,
        InputFloat, InputFloat2, InputFloat3, InputFloat4, ColorEdit3, ColorEdit4, ColorPicker3, ColorPicker4, ColorButton,
        TreeNode, TreeNodeEx, TreePush, TreePop, GetTreeNodeToLabelSpacing, CollapsingHeader, SetNextItemOpen, BeginListBox, EndListBox, Selectable,
        BeginMenuBar, EndMenuBar, BeginMenu, EndMenu, MenuItem, BeginTooltip, EndTooltip, BeginItemTooltip, BeginPopup, BeginPopupModal, EndPopup,
        OpenPopup, OpenPopupNumber as c"OpenPopup", OpenPopupOnItemClick, CloseCurrentPopup, BeginPopupContextItem, BeginPopupContextWindow,
        BeginPopupContextVoid, IsPopupOpen,
        BeginTable, EndTable, TableNextRow, TableNextColumn, TableSetColumnIndex, TableSetupColumn, TableSetupScrollFreeze, TableHeader, TableHeadersRow,
        TableAngledHeadersRow, TableGetColumnCount, TableGetColumnIndex, TableGetRowIndex, TableGetColumnName, TableGetColumnFlags,
        // It never did what its name says.
        TableAngledHeadersRow as c"TableSetColumnEnabled", TableGetHoveredColumn,
        BeginTabBar, EndTabBar, BeginTabItem, EndTabItem, TabItemButton, SetTabItemClosed, BeginDisabled, EndDisabled, PushClipRect, PopClipRect,
        SetItemDefaultFocus, SetKeyboardFocusHere, SetNavCursorVisible, SetNextItemAllowOverlap,
        IsItemHovered, IsItemActive, IsItemFocused, IsItemClicked, IsItemVisible, IsItemEdited, IsItemActivated, IsItemDeactivated,
        IsItemDeactivatedAfterEdit, IsItemToggledOpen, IsAnyItemHovered, IsAnyItemActive, IsAnyItemFocused, GetItemID,
        IsKeyDown, IsKeyPressed, IsKeyReleased, IsKeyChordPressed, GetKeyPressedAmount, GetKeyName, SetNextFrameWantCaptureKeyboard,
        Shortcut, SetNextItemShortcut, SetItemKeyOwner, SetItemKeyOwnerAs as c"SetItemKeyOwner",
        IsMouseDown, IsMouseClicked, IsMouseReleased, IsMouseDoubleClicked, IsMouseReleasedWithDelay, GetMouseClickedCount, IsMouseHoveringRect,
        IsMousePosValid, IsAnyMouseDown, IsMouseDragging, ResetMouseDragDelta, SetNextFrameWantCaptureMouse, SetMouseCursor, GetClipboardText,
        SetClipboardText, DrawLine, DrawRectFilled, DrawRect, DrawText, DrawTriangleFilled,
    ));
    let places = places!(GetWindowPos GetWindowSize GetCursorScreenPos GetContentRegionAvail GetCursorPos GetCursorStartPos GetItemRectMin GetItemRectMax
        GetItemRectSize GetMousePos GetMousePosOnOpeningCurrentPopup);
    all.extend(places);
    all.extend(shorter());
    all
}

/// Functions with fewer arguments than those of the library, and what is more than to pass something on
unsafe fn shorter() -> Vec<(&'static CStr, Overload)> {
    macro_rules! short {
        (|$($arg:ident: $t:ty),*| $function:ident($($value:expr),*)) => {
            free(|$($arg: $t),*| {
                (imgui().$function)($($value),*);
                Nothing
            })
        };
        (|| $function:ident($($value:expr),*)) => {
            free(|| {
                (imgui().$function)($($value),*);
                Nothing
            })
        };
        (|$($arg:ident: $t:ty),*| is $function:ident($($value:expr),*)) => { free(|$($arg: $t),*| (imgui().$function)($($value),*)) };
    }
    const NO: Vec2 = Vec2::ZERO;
    vec![
        (c"SetNextWindowPos", short!(|at: Out<Vec2>| SetNextWindowPos(Of(at.0), 0, Of(&NO)))),
        (c"SetNextWindowPos", short!(|at: Out<Vec2>, when: i32| SetNextWindowPos(Of(at.0), when, Of(&NO)))),
        (c"SetWindowCollapsed", short!(|on: bool| SetWindowCollapsed(on, 0))),
        (c"SetScrollFromPosX", short!(|x: f32| SetScrollFromPosX(x, 0.5))),
        (c"SetScrollFromPosY", short!(|y: f32| SetScrollFromPosY(y, 0.5))),
        (c"PopStyleColor", short!(|| PopStyleColor(1))),
        (c"PopStyleVar", short!(|| PopStyleVar(1))),
        (c"SameLine", short!(|| SameLine(0.0, -1.0))),
        (c"SameLine", short!(|x: f32| SameLine(x, -1.0))),
        (c"BeginDisabled", short!(|| BeginDisabled(true))),
        (c"OpenPopup", short!(|name: Text| OpenPopup(name, 0))),
        (c"OpenPopup", short!(|id: u32| OpenPopupNumber(id, 0))),
        (c"IsPopupOpen", short!(|name: Text| is IsPopupOpen(name, 0))),
        (c"Button", short!(|name: Text| is Button(name, By(&BUTTON)))),
        (c"InvisibleButton", short!(|name: Text| is InvisibleButton(name, By(&BUTTON), 0))),
        (c"InvisibleButton", short!(|name: Text, size: ByValue<Vec2>| is InvisibleButton(name, By(&size.0), 0))),
        (c"CollapsingHeader", short!(|name: Text| is CollapsingHeader(name, 0))),
        (c"BeginMenu", short!(|name: Text| is BeginMenu(name, true))),
        (c"IsKeyPressed", short!(|key: Choice| is IsKeyPressed(key, true))),
        (c"Shortcut", short!(|keys: i32| is Shortcut(keys, 0))),
        (c"IsMouseHoveringRect", short!(|from: ByValue<Vec2>, to: ByValue<Vec2>| is IsMouseHoveringRect(By(&from.0), By(&to.0), true))),
    ]
    .into_iter()
    .chain([
        // These two fit a script that gives nil for the second argument just as well as the one with flags, which comes first.
        (c"CollapsingHeader", free(|name: Text, mut is_shown: bool| ((imgui().CollapsingHeaderWithClose)(name, &mut is_shown, 0), is_shown))),
        (c"CollapsingHeader", super::pass_on::pass_on(|| imgui().CollapsingHeaderWithClose)),
        (c"Text", free(|text: Text, end: Text| shown(text, end))),
        (c"TextUnformatted", free(|text: Text, end: Text| shown(text, end))),
        (c"CalcTextSize", free(|text: Text, hides_id: bool, wraps_at: f32| place!(CalcTextSize, text.0, hides_id, wraps_at))),
        (c"GetMouseDragDelta", free(|button: i32, least: f32| place!(GetMouseDragDelta, button, least))),
        (c"GetStyleColor", free(|which: i32| New(*(imgui().GetStyleColorVec4)(which)))),
        (
            c"TableSetBgColor",
            free(|target: i32, color: Out<Color>, column: i32| {
                let Color { r, g, b, a } = *color.0;
                (imgui().TableSetBgColor)(target, rgba_f(r, g, b, a), column);
                Nothing
            }),
        ),
        // The last argument says nothing, but C++ wanted it.
        (
            c"InputText",
            free(|name: Text, text: Text, room: i32, flags: i32, _changed: bool| {
                typed(text, room, |letters, room| (imgui().InputText)(name, letters, room, flags))
            }),
        ),
        (
            c"InputTextMultiline",
            free(|name: Text, text: Text, room: i32, size: ByValue<Vec2>, flags: i32, _changed: bool| {
                typed(text, room, |letters, room| (imgui().InputTextMultiline)(name, letters, room, &size.0, flags))
            }),
        ),
        (
            c"InputTextWithHint",
            free(|name: Text, hint: Text, text: Text, room: i32, flags: i32, _changed: bool| {
                typed(text, room, |letters, room| (imgui().InputTextWithHint)(name, hint, letters, room, flags))
            }),
        ),
    ])
    .collect()
}

/// The end of a text has to be a place in the same text, so a second text can only be a mistake.
unsafe fn shown(text: Text, _end: Text) -> impl Answer {
    (imgui().TextUnformatted)(text, null());
    Nothing
}

/// # Safety
/// `l` is the state of the scripts.
pub unsafe fn offer(l: *mut State) {
    offer_in(l, c"ImGui", &functions());
    for (name, all) in NUMBERS {
        Whole::<Numbers>::new(name).constants(all).register(l, None);
    }
}
