use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// Face index and path, in order of preference.
// shortcut: fixed paths only; replaced when the UI font is decided (U-10).
fn candidates() -> Vec<(u32, PathBuf)> {
    if cfg!(windows) {
        let root =
            std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc", "segoeui.ttf"]
            .map(|name| (0, root.join("Fonts").join(name)))
            .to_vec()
    } else {
        [
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ]
        .map(|path| (0, PathBuf::from(path)))
        .to_vec()
    }
}

pub fn load() -> Result<FontDefinitions, Box<dyn Error>> {
    let mut tried = String::new();
    for (index, path) in candidates() {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let mut data = FontData::from_owned(bytes);
                data.index = index;
                let mut fonts = FontDefinitions::empty();
                fonts.font_data.insert("ui".to_owned(), Arc::new(data));
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    fonts.families.insert(family, vec!["ui".to_owned()]);
                }
                return Ok(fonts);
            }
            Err(error) => tried.push_str(&format!("\n{}: {error}", path.display())),
        }
    }
    Err(format!("no usable UI font:{tried}").into())
}
