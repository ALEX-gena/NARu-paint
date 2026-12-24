//! Operating system input that winit does not expose.

#[cfg(windows)]
mod windows;

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use winit::event_loop::EventLoopBuilder;

/// Input messages seen before winit handles them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputLog {
    pub pointer_down: u32,
    pub pointer_move: u32,
    pub pointer_up: u32,
    /// `POINTER_INPUT_TYPE` of the last pointer message.
    pub pointer_type: Option<i32>,
    /// winit drops the input when the history or device query fails.
    pub history: Queries,
    pub info: Queries,
    pub device: Queries,
    pub pen: Option<Pen>,
    pub mouse_move: u32,
    pub mouse_down: u32,
    /// Mouse messages that Windows made from a pen or touch.
    pub mouse_from_pen: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Queries {
    pub ok: u32,
    pub failed: u32,
    pub last_error: Option<i32>,
}

/// Values the pen does not report are `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    /// A lifted pen reports 0, so the last value would say nothing.
    pub max_pressure: Option<u32>,
    pub tilt_x: Option<i32>,
    pub tilt_y: Option<i32>,
}

/// One pen position. Several can arrive in a single message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenPoint {
    /// False for the last point of a message, true for the ones before it.
    pub merged: bool,
    pub contact: bool,
    pub time_ms: u32,
    /// Physical pixels in the window, with the fraction the device reports.
    pub position: [f64; 2],
    /// The same position as Windows rounds it.
    pub pixel: [i32; 2],
}

/// Shares what the message hook records. Clones refer to the same record.
#[derive(Clone, Default)]
pub struct InputWatch {
    pub log: Rc<Cell<InputLog>>,
    /// Oldest first. The reader takes them out.
    pub points: Rc<Cell<Vec<PenPoint>>>,
}

/// Returns `None` where winit input is not watched.
pub fn watch_input<T>(builder: &mut EventLoopBuilder<T>) -> Option<InputWatch> {
    #[cfg(windows)]
    {
        Some(windows::watch_input(builder))
    }
    #[cfg(not(windows))]
    {
        let _ = builder;
        None
    }
}

impl fmt::Display for InputLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.pointer_type {
            None => "なし".to_owned(),
            Some(2) => "タッチ".to_owned(),
            Some(3) => "ペン".to_owned(),
            Some(other) => format!("その他 {other}"),
        };
        writeln!(
            f,
            "Pointer: 押す {} / 動く {} / 離す {}、種類 {kind}\n取得: 履歴 {}、情報 {}、機器 {}",
            self.pointer_down,
            self.pointer_move,
            self.pointer_up,
            self.history,
            self.info,
            self.device,
        )?;
        if let Some(pen) = self.pen {
            writeln!(
                f,
                "ペンの値: 最大筆圧 {}、傾き ({}, {})",
                value(pen.max_pressure),
                value(pen.tilt_x),
                value(pen.tilt_y),
            )?;
        }
        write!(
            f,
            "Mouse: 動く {} / 押す {}、うちペン由来 {}",
            self.mouse_move, self.mouse_down, self.mouse_from_pen
        )
    }
}

impl fmt::Display for Queries {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "成功 {} 失敗 {}", self.ok, self.failed)?;
        self.last_error
            .map_or(Ok(()), |code| write!(f, " (エラー {code})"))
    }
}

fn value(value: Option<impl fmt::Display>) -> String {
    value.map_or_else(|| "なし".to_owned(), |value| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_values_are_not_shown_as_zero() {
        let log = InputLog {
            pointer_move: 5,
            pointer_type: Some(3),
            device: Queries {
                ok: 0,
                failed: 5,
                last_error: Some(87),
            },
            pen: Some(Pen {
                max_pressure: Some(0),
                tilt_x: None,
                tilt_y: Some(-12),
            }),
            ..InputLog::default()
        };
        assert_eq!(
            log.to_string(),
            "Pointer: 押す 0 / 動く 5 / 離す 0、種類 ペン\n\
             取得: 履歴 成功 0 失敗 0、情報 成功 0 失敗 0、機器 成功 0 失敗 5 (エラー 87)\n\
             ペンの値: 最大筆圧 0、傾き (なし, -12)\n\
             Mouse: 動く 0 / 押す 0、うちペン由来 0"
        );
    }
}
