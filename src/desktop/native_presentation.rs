//! AppKit interactions that can defer a presentation change.
unsafe extern "C" {
    fn textamp_platform_modal_active() -> u32;
}
pub(super) fn modal_active() -> bool {
    // # Safety: called on GPUI's main thread; the function only inspects AppKit objects.
    unsafe { textamp_platform_modal_active() != 0 }
}
