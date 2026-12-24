use std::cell::Cell;
use std::io;
use std::ptr;
use std::rc::Rc;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerFrameInfoHistory, GetPointerInfo, GetPointerPenInfo,
    POINTER_INFO, POINTER_PEN_INFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageExtraInfo, MSG, PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
};
use windows_sys::core::BOOL;
use winit::event_loop::EventLoopBuilder;
use winit::platform::windows::EventLoopBuilderExtWindows;

use crate::{InputLog, Pen, Queries};

pub fn watch_input<T>(builder: &mut EventLoopBuilder<T>) -> Rc<Cell<InputLog>> {
    let log = Rc::new(Cell::new(InputLog::default()));
    let shared = Rc::clone(&log);
    builder.with_msg_hook(move |message| {
        // SAFETY: winit passes a pointer to the MSG it just received, valid during this call.
        let message = unsafe { &*message.cast::<MSG>() };
        let mut log = shared.get();
        record(&mut log, message);
        shared.set(log);
        false
    });
    log
}

fn record(log: &mut InputLog, message: &MSG) {
    let count = match message.message {
        WM_POINTERDOWN => &mut log.pointer_down,
        WM_POINTERUPDATE => &mut log.pointer_move,
        WM_POINTERUP => &mut log.pointer_up,
        WM_MOUSEMOVE => &mut log.mouse_move,
        WM_LBUTTONDOWN => &mut log.mouse_down,
        _ => return,
    };
    *count = count.saturating_add(1);

    if matches!(message.message, WM_MOUSEMOVE | WM_LBUTTONDOWN) {
        if made_from_pen() {
            log.mouse_from_pen = log.mouse_from_pen.saturating_add(1);
        }
    } else {
        // GET_POINTERID_WPARAM
        record_pointer(log, (message.wParam & 0xffff) as u32);
    }
}

fn made_from_pen() -> bool {
    // SAFETY: no arguments; it reads the message this thread received last.
    let extra = unsafe { GetMessageExtraInfo() };
    // MI_WP_SIGNATURE: Windows marks mouse messages made from a pen or touch.
    extra as u32 & 0xffff_ff00 == 0xff51_5700
}

fn record_pointer(log: &mut InputLog, id: u32) {
    log.history.record(query_history(id));

    let mut info = POINTER_INFO::default();
    // SAFETY: `info` is valid for writes.
    let found = log.info.record(unsafe { GetPointerInfo(id, &mut info) });
    if !found {
        return;
    }
    log.pointer_type = Some(info.pointerType);

    let (mut device, mut display) = (RECT::default(), RECT::default());
    // SAFETY: both rectangles are valid for writes.
    let result = unsafe { GetPointerDeviceRects(info.sourceDevice, &mut device, &mut display) };
    log.device.record(result);

    if info.pointerType != PT_PEN {
        return;
    }
    let mut pen = POINTER_PEN_INFO::default();
    // SAFETY: `pen` is valid for writes.
    if unsafe { GetPointerPenInfo(id, &mut pen) } != 0 {
        let reported = |mask: u32| pen.penMask & mask != 0;
        let last = log.pen.unwrap_or_default();
        log.pen = Some(Pen {
            max_pressure: last
                .max_pressure
                .max(reported(PEN_MASK_PRESSURE).then_some(pen.pressure)),
            tilt_x: reported(PEN_MASK_TILT_X).then_some(pen.tiltX),
            tilt_y: reported(PEN_MASK_TILT_Y).then_some(pen.tiltY),
        });
    }
}

/// Makes the same two calls as winit.
fn query_history(id: u32) -> BOOL {
    let (mut entries, mut pointers) = (0, 0);
    // SAFETY: both counts are valid for writes; a null buffer asks for the counts only.
    let counted =
        unsafe { GetPointerFrameInfoHistory(id, &mut entries, &mut pointers, ptr::null_mut()) };
    if counted == 0 {
        return counted;
    }
    let mut history = vec![POINTER_INFO::default(); entries as usize * pointers as usize];
    // SAFETY: the buffer holds `entries * pointers` elements, as the counts state.
    unsafe { GetPointerFrameInfoHistory(id, &mut entries, &mut pointers, history.as_mut_ptr()) }
}

impl Queries {
    /// Call right after the query, before the thread's last error changes.
    fn record(&mut self, result: BOOL) -> bool {
        let ok = result != 0;
        if ok {
            self.ok = self.ok.saturating_add(1);
        } else {
            self.last_error = io::Error::last_os_error().raw_os_error();
            self.failed = self.failed.saturating_add(1);
        }
        ok
    }
}
