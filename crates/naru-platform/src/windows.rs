use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerFrameInfoHistory, GetPointerInfo, GetPointerPenInfo,
    GetPointerPenInfoHistory, POINTER_FLAG_INCONTACT, POINTER_INFO, POINTER_PEN_INFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageExtraInfo, MSG, PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
};
use windows_sys::core::BOOL;
use winit::event_loop::EventLoopBuilder;
use winit::platform::windows::EventLoopBuilderExtWindows;

use crate::{InputLog, InputWatch, Pen, PenPoint, Queries};

/// Points kept when nothing reads them, about 50 seconds of drawing.
const MAX_WAITING: usize = 10_000;

pub fn watch_input<T>(builder: &mut EventLoopBuilder<T>) -> InputWatch {
    let watch = InputWatch::default();
    let shared = watch.clone();
    builder.with_msg_hook(move |message| {
        // SAFETY: winit passes a pointer to the MSG it just received, valid during this call.
        let message = unsafe { &*message.cast::<MSG>() };
        let mut log = shared.log.get();
        record(&mut log, message);
        shared.log.set(log);
        if matches!(
            message.message,
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP
        ) {
            let mut points = shared.points.take();
            if points.len() < MAX_WAITING {
                points.extend(read_points(message).unwrap_or_default());
            }
            shared.points.set(points);
        }
        false
    });
    watch
}

/// Reads every position merged into this message, oldest first. `None` if it is not from a pen.
fn read_points(message: &MSG) -> Option<Vec<PenPoint>> {
    let id = (message.wParam & 0xffff) as u32;
    let mut newest = POINTER_PEN_INFO::default();
    // SAFETY: `newest` is valid for writes. The call fails for anything but a pen.
    if unsafe { GetPointerPenInfo(id, &mut newest) } == 0 {
        return None;
    }

    let mut count = newest.pointerInfo.historyCount.max(1);
    let mut history = vec![newest; count as usize];
    // SAFETY: the buffer holds `count` elements.
    if unsafe { GetPointerPenInfoHistory(id, &mut count, history.as_mut_ptr()) } == 0 {
        return None;
    }
    history.truncate(count as usize);

    let (mut device, mut display) = (RECT::default(), RECT::default());
    let source = newest.pointerInfo.sourceDevice;
    // SAFETY: both rectangles are valid for writes.
    if unsafe { GetPointerDeviceRects(source, &mut device, &mut display) } == 0 {
        return None;
    }
    let mut origin = POINT::default();
    // SAFETY: `origin` is valid for writes; Windows checks the window handle.
    if unsafe { ClientToScreen(message.hwnd, &mut origin) } == 0 {
        return None;
    }

    history
        .iter()
        .enumerate()
        .rev()
        .map(|(age, pen)| {
            let info = &pen.pointerInfo;
            let fine = info.ptHimetricLocationRaw;
            let pixel = info.ptPixelLocationRaw;
            let x = to_pixels(
                fine.x,
                (device.left, device.right),
                (display.left, display.right),
            )?;
            let y = to_pixels(
                fine.y,
                (device.top, device.bottom),
                (display.top, display.bottom),
            )?;
            Some(PenPoint {
                merged: age != 0,
                contact: info.pointerFlags & POINTER_FLAG_INCONTACT != 0,
                time_ms: info.dwTime,
                position: [x - f64::from(origin.x), y - f64::from(origin.y)],
                pixel: [pixel.x - origin.x, pixel.y - origin.y],
            })
        })
        .collect()
}

/// `value` is counted from the start of the device range, in 0.01 mm.
fn to_pixels(value: i32, device: (i32, i32), display: (i32, i32)) -> Option<f64> {
    let range = device.1 - device.0;
    (range > 0).then(|| {
        let ratio = f64::from(display.1 - display.0) / f64::from(range);
        f64::from(display.0) + f64::from(value) * ratio
    })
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

#[cfg(test)]
mod tests {
    use super::to_pixels;

    #[test]
    fn device_units_become_screen_pixels() {
        assert_eq!(to_pixels(25, (0, 200), (0, 100)), Some(12.5));
        assert_eq!(to_pixels(25, (0, 200), (-100, 0)), Some(-87.5));
        assert_eq!(to_pixels(25, (0, 0), (0, 100)), None);
    }
}
