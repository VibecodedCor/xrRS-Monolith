//! Names of parts of a frame for tools: `ID3DUserDefinedAnnotation`.

use super::objects::{Annotation, Object};

/// # Safety
/// For all of these: it is the annotation of the graphics card's [`Screen`](super::screen::Screen). A name ends with a zero.
pub unsafe fn is_heard(annotation: Object) -> bool {
    Annotation(annotation).GetStatus() != 0
}
/// Whether somebody was told of it
/// # Safety
/// See [`is_heard`]
pub unsafe fn begin(annotation: Object, name: *const u16) -> bool {
    Annotation(annotation).BeginEvent(name) >= 0
}
/// # Safety
/// See [`is_heard`]
pub unsafe fn end(annotation: Object) {
    Annotation(annotation).EndEvent();
}
