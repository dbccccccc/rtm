//! Program icons. Extraction runs on a worker thread, and only for rows that are actually visible.

use super::theme::Palette;
use super::widgets::generic_icon;
use crate::model::IconImage;
use eframe::egui::{self, Color32, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct IconCache {
    textures: HashMap<String, Option<TextureHandle>>,
    tx: Sender<String>,
    rx: Receiver<(String, Option<IconImage>)>,
}

impl IconCache {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, req_rx) = channel::<String>();
        let (res_tx, rx) = channel::<(String, Option<IconImage>)>();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                unsafe {
                    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                }
                while let Ok(path) = req_rx.recv() {
                    let img = crate::sys::icons::extract_icon(&path);
                    if res_tx.send((path, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        Self {
            textures: HashMap::new(),
            tx,
            rx,
        }
    }

    /// Turn finished extractions into textures (bounded per frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        for _ in 0..24 {
            let Ok((path, img)) = self.rx.try_recv() else {
                break;
            };
            let tex = img.map(|i| {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [i.width as usize, i.height as usize],
                    &i.rgba,
                );
                ctx.load_texture(format!("icon:{path}"), image, egui::TextureOptions::LINEAR)
            });
            self.textures.insert(path, tex);
        }
    }

    fn get(&mut self, path: &str) -> Option<&TextureHandle> {
        if path.is_empty() {
            return None;
        }
        if !self.textures.contains_key(path) {
            // Requested once; shows the placeholder until the worker answers.
            self.textures.insert(path.to_string(), None);
            let _ = self.tx.send(path.to_string());
        }
        self.textures.get(path).and_then(|t| t.as_ref())
    }

    /// Allocate a 16x16 slot and draw the icon of `path` (or a neutral placeholder).
    pub fn show(&mut self, ui: &mut Ui, path: &str, pal: &Palette) {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        let rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        if !ui.is_rect_visible(rect) {
            return;
        }
        match self.get(path) {
            Some(tex) => {
                ui.painter().image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            None => generic_icon(ui.painter(), rect, pal),
        }
    }
}
