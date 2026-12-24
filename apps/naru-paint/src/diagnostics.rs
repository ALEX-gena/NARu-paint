use std::env::consts::{ARCH, OS};

use egui::Ui;
use naru_update::State;
use wgpu::{AdapterInfo, PresentMode};
use winit::event::{Force, Touch};

pub struct Diagnostics {
    pub adapter: AdapterInfo,
    pub present_mode: PresentMode,
    pub last_touch: Option<Touch>,
    pub update_error: Option<String>,
    text: String,
}

impl Diagnostics {
    pub fn new(adapter: AdapterInfo, present_mode: PresentMode) -> Self {
        Self {
            adapter,
            present_mode,
            last_touch: None,
            update_error: None,
            text: String::new(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, scale: f64, size: (u32, u32)) {
        let report = self.report(scale, size);
        ui.heading("NARu-paint 動作確認版");
        ui.label("まだ絵は描けません。下の内容をコピーして開発者に送ってください。");
        ui.separator();
        ui.label(&report);
        if ui.button("この内容をコピー").clicked() {
            ui.ctx().copy_text(report);
        }
        ui.separator();
        let label = ui.label("日本語入力の確認");
        ui.text_edit_singleline(&mut self.text)
            .labelled_by(label.id);
        ui.separator();
        ui.label("表示モード");
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut self.present_mode,
                PresentMode::AutoVsync,
                "標準 (VSync)",
            );
            ui.radio_value(&mut self.present_mode, PresentMode::AutoNoVsync, "低遅延");
        });
    }

    /// Returns true when the user asks to restart into the new version.
    pub fn show_update(&self, ui: &mut Ui, state: Option<&State>) -> bool {
        ui.label("更新");
        if let Some(error) = &self.update_error {
            ui.label(format!(
                "更新できませんでした。今の版のまま使えます。\n{error}"
            ));
        }
        match state {
            None => ui.label("この版は自動更新の対象外です。"),
            Some(State::Checking) => ui.label("新しい版を確認しています。"),
            Some(State::UpToDate) => ui.label("最新版です。"),
            Some(State::Downloading { version, percent }) => {
                ui.label(format!("{version} をダウンロードしています: {percent}%"))
            }
            Some(State::Failed(error)) => {
                ui.label(format!("更新を確認できませんでした。\n{error}"))
            }
            Some(State::Ready { version }) => {
                ui.label(format!("{version} の準備ができました。"));
                return ui.button("再起動して更新").clicked();
            }
        };
        false
    }

    fn report(&self, scale: f64, (width, height): (u32, u32)) -> String {
        let AdapterInfo {
            name,
            backend,
            driver,
            driver_info,
            ..
        } = &self.adapter;
        format!(
            "NARu-paint {} ({OS} {ARCH})\nGPU: {name} / {backend:?} / {driver} {driver_info}\n\
             窓: {width}x{height} px、拡大率 {scale}\n表示モード: {:?}\n入力文字: {}\nペン・タッチ: {}",
            env!("CARGO_PKG_VERSION"),
            self.present_mode,
            self.text,
            self.last_touch
                .as_ref()
                .map_or_else(|| "まだなし".to_owned(), describe_touch),
        )
    }
}

fn describe_touch(touch: &Touch) -> String {
    let force = match touch.force {
        None => "筆圧なし".to_owned(),
        Some(Force::Normalized(value)) => format!("筆圧 {value:.3}"),
        Some(Force::Calibrated {
            force,
            max_possible_force,
            ..
        }) => format!("筆圧 {force:.3} / {max_possible_force:.3}"),
    };
    format!("({:.2}, {:.2}) {force}", touch.location.x, touch.location.y)
}
