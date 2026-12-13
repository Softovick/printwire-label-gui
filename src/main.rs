#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod render;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use eframe::egui;
use image::{DynamicImage, GrayImage, Luma};
use printwire::Paper;
use render::{LabelData, render_label};

const PAPERS: [(&str, Paper); 3] = [
    ("50 × 30 мм", printwire::LABEL_50X30),
    ("40 × 30 мм", printwire::LABEL_40X30),
    ("30 × 20 мм", printwire::LABEL_30X20),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaperMode {
    Continuous,
    Gap,
}

#[derive(Clone, Copy)]
enum Tone {
    Info,
    Ok,
    Error,
}

impl Tone {
    fn color(self) -> egui::Color32 {
        match self {
            Self::Info => egui::Color32::GRAY,
            Self::Ok => egui::Color32::from_rgb(0, 160, 80),
            Self::Error => egui::Color32::from_rgb(200, 40, 40),
        }
    }
}

struct App {
    name: String,
    specs: String,
    serial: String,
    qr: String,
    address: String,
    paper_idx: usize,
    paper_mode: PaperMode,
    copies: u8,
    dirty: bool,
    image: Option<GrayImage>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
    status: String,
    tone: Tone,
    print_rx: Option<Receiver<Result<String>>>,
    calibrating: bool,
}

impl App {
    fn new() -> Self {
        Self {
            name: "Мини-принтер MXW01".into(),
            specs: "BLE 5.0 · 203 dpi\n48 мм · USB-C".into(),
            serial: "MXW01-2026-0001".into(),
            qr: String::new(),
            address: String::new(),
            paper_idx: 0,
            paper_mode: PaperMode::Gap,
            copies: 1,
            dirty: true,
            image: None,
            texture: None,
            error: None,
            status: "Заполните поля, затем сохраните PNG или напечатайте этикетку.".into(),
            tone: Tone::Info,
            print_rx: None,
            calibrating: false,
        }
    }

    fn paper(&self) -> Paper {
        PAPERS[self.paper_idx].1
    }

    fn data(&self) -> LabelData {
        LabelData {
            name: self.name.clone(),
            specs: self.specs.clone(),
            serial: self.serial.clone(),
            qr: self.qr.clone(),
        }
    }

    fn refresh_preview(&mut self, ctx: &egui::Context) {
        match render_label(&self.data(), self.paper()) {
            Ok(img) => {
                let size = [img.width() as usize, img.height() as usize];
                let color = egui::ColorImage::from_gray(size, img.as_raw());
                self.texture =
                    Some(ctx.load_texture("label-preview", color, egui::TextureOptions::NEAREST));
                self.image = Some(img);
                self.error = None;
            }
            Err(err) => {
                self.image = None;
                self.texture = None;
                self.error = Some(format!("{err:#}"));
            }
        }
        self.dirty = false;
    }

    fn save_png(&mut self) {
        let Some(img) = &self.image else {
            self.set_status("Нет макета: исправьте ошибку в полях.", Tone::Error);
            return;
        };
        let dir = Path::new("labels");
        if let Err(err) = std::fs::create_dir_all(dir) {
            self.set_status(format!("Не удалось создать labels/: {err}"), Tone::Error);
            return;
        }
        let path = dir.join(format!("{}.png", file_stem(&self.serial)));
        let dyn_img = DynamicImage::ImageLuma8(img.clone());
        match dyn_img.save(&path) {
            Ok(()) => self.set_status(
                format!(
                    "Сохранено: {} · printwire image --paper {} --fit none --dither none {}",
                    path.display(),
                    self.paper().name,
                    path.display()
                ),
                Tone::Ok,
            ),
            Err(err) => self.set_status(format!("Ошибка сохранения: {err}"), Tone::Error),
        }
    }

    fn start_print(&mut self) {
        if self.print_rx.is_some() {
            self.set_status("Печать уже идёт…", Tone::Info);
            return;
        }
        let Some(img) = self.image.clone() else {
            self.set_status("Нет макета: исправьте ошибку в полях.", Tone::Error);
            return;
        };
        let paper = self.paper();
        let copies = self.copies;
        let continuous = self.paper_mode == PaperMode::Continuous;
        let address = self.address.trim().to_string();
        let address = if address.is_empty() {
            None
        } else {
            Some(address)
        };
        let (tx, rx) = mpsc::channel();
        self.print_rx = Some(rx);
        self.set_status("Подключаюсь к принтеру…", Tone::Info);

        thread::spawn(move || {
            let result = (|| -> Result<String> {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .context("tokio runtime")?;
                rt.block_on(async move {
                    let printer =
                        printwire::Printer::open(address.as_deref(), Duration::from_secs(20))
                            .await?;
                    let opts = printwire::ImageOptions {
                        fit: printwire::Fit::Exact,
                        dither: printwire::Dither::None,
                        threshold: 128,
                        ..Default::default()
                    };
                    if continuous {
                        let stacked = stack_labels(&img, copies, paper.gap);
                        let paper = printwire::Paper {
                            name: "batch",
                            width_mm: paper.width_mm,
                            printable_width: paper.printable_width,
                            label_height: 0,
                            gap: 0,
                        };
                        let img = DynamicImage::ImageLuma8(stacked);
                        let job = printwire::Job {
                            feed: -1,
                            ..printwire::Job::new(paper)
                        };
                        printer.print_image(&img, &opts, job).await?;
                    } else {
                        let img = DynamicImage::ImageLuma8(img);
                        for _ in 0..copies {
                            printer
                                .print_image(&img, &opts, printwire::Job::new(paper))
                                .await?;
                        }
                    }
                    printer.close().await?;
                    let mode = if continuous {
                        "непрерывная"
                    } else {
                        "с зазорами"
                    };
                    Ok(format!("Напечатано этикеток: {copies} ({mode})"))
                })
            })();
            let _ = tx.send(result);
        });
    }

    fn start_calibrate(&mut self) {
        if self.print_rx.is_some() {
            self.set_status("Принтер занят…", Tone::Info);
            return;
        }
        let address = self.address.trim().to_string();
        let address = if address.is_empty() {
            None
        } else {
            Some(address)
        };
        let (tx, rx) = mpsc::channel();
        self.print_rx = Some(rx);
        self.calibrating = true;
        self.set_status("Калибровка: нужна лента с зазорами…", Tone::Info);

        thread::spawn(move || {
            let result = (|| -> Result<String> {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .context("tokio runtime")?;
                rt.block_on(async move {
                    let printer =
                        printwire::Printer::open(address.as_deref(), Duration::from_secs(20))
                            .await?;
                    printer.calibrate().await?;
                    printer.close().await?;
                    Ok("Калибровка завершена".to_string())
                })
            })();
            let _ = tx.send(result);
        });
    }

    fn poll_print(&mut self) {
        let Some(rx) = &self.print_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(msg)) => {
                self.print_rx = None;
                self.calibrating = false;
                self.set_status(msg, Tone::Ok);
            }
            Ok(Err(err)) => {
                self.print_rx = None;
                self.calibrating = false;
                self.set_status(format!("{err:#}"), Tone::Error);
            }
            Err(TryRecvError::Disconnected) => {
                self.print_rx = None;
                self.calibrating = false;
                self.set_status("Поток печати завершился без ответа.", Tone::Error);
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn set_status(&mut self, text: impl Into<String>, tone: Tone) {
        self.status = text.into();
        self.tone = tone;
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.label("Название");
        if ui
            .add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY))
            .changed()
        {
            self.dirty = true;
        }

        ui.label("Характеристики");
        if ui
            .add(
                egui::TextEdit::multiline(&mut self.specs)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.dirty = true;
        }
        ui.small("Каждая строка — отдельная характеристика");

        ui.label("Серийный номер");
        if ui
            .add(egui::TextEdit::singleline(&mut self.serial).desired_width(f32::INFINITY))
            .changed()
        {
            self.dirty = true;
        }

        ui.label("Содержимое QR");
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.qr)
                    .hint_text("по умолчанию = серийный номер")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.dirty = true;
        }

        ui.label("Принтер (адрес или MAC)");
        ui.add(
            egui::TextEdit::singleline(&mut self.address)
                .hint_text("авто")
                .desired_width(f32::INFINITY),
        );

        ui.add_space(8.0);
        ui.label("Размер этикетки");
        egui::ComboBox::from_id_salt("paper")
            .width(ui.available_width())
            .selected_text(PAPERS[self.paper_idx].0)
            .show_ui(ui, |ui| {
                for (idx, (name, _)) in PAPERS.iter().enumerate() {
                    if ui
                        .selectable_value(&mut self.paper_idx, idx, *name)
                        .changed()
                    {
                        self.dirty = true;
                    }
                }
            });

        ui.label("Бумага");
        egui::ComboBox::from_id_salt("paper_mode")
            .width(ui.available_width())
            .selected_text(match self.paper_mode {
                PaperMode::Continuous => "Непрерывная",
                PaperMode::Gap => "С зазорами",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.paper_mode, PaperMode::Continuous, "Непрерывная");
                ui.selectable_value(&mut self.paper_mode, PaperMode::Gap, "С зазорами");
            });

        ui.horizontal(|ui| {
            ui.label("Копии");
            ui.add(egui::DragValue::new(&mut self.copies).range(1..=99));
        });
        ui.small(match self.paper_mode {
            PaperMode::Continuous => "Копии одним растром; возможен собственный хвост принтера.",
            PaperMode::Gap => "Сначала «Калибровка»; затем принтер ищет зазоры.",
        });

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.image.is_some(), egui::Button::new("Сохранить PNG"))
                .clicked()
            {
                self.save_png();
            }
            if ui
                .add_enabled(
                    self.paper_mode == PaperMode::Gap && self.print_rx.is_none(),
                    egui::Button::new("Калибровка"),
                )
                .clicked()
            {
                self.start_calibrate();
            }
            if ui
                .add_enabled(
                    self.image.is_some() && self.print_rx.is_none(),
                    egui::Button::new("Печать"),
                )
                .clicked()
            {
                self.start_print();
            }
        });
        if self.print_rx.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.calibrating {
                    "Калибровка…"
                } else {
                    "Печать…"
                });
            });
        }

        ui.add_space(12.0);
        ui.small("Ctrl+S — PNG · Ctrl+P — печать");
        ui.small("labels/<серийный номер>.png");
        ui.add_space(8.0);
        ui.small("Перед печатью закройте FunPrint на телефоне.");
        ui.small("Первую этикетку совместите с головкой вручную.");
    }

    fn preview(&self, ui: &mut egui::Ui) {
        let paper = self.paper();
        ui.horizontal(|ui| {
            ui.heading("Макет");
            ui.label(format!(
                "{}×{} точек · 203 dpi",
                paper.printable(),
                paper.label_height
            ));
        });
        ui.separator();

        if let Some(err) = &self.error {
            ui.colored_label(
                egui::Color32::from_rgb(200, 40, 40),
                format!("Не помещается: {err}"),
            );
            return;
        }
        let (Some(texture), Some(image)) = (&self.texture, &self.image) else {
            ui.label("Нет макета");
            return;
        };

        let avail = ui.available_size();
        let w = image.width() as f32;
        let h = image.height() as f32;
        let scale = (avail.x / w).min(avail.y / h).max(1.0);
        let size = egui::vec2(w * scale, h * scale);
        ui.with_layout(
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                ui.add(egui::Image::new(texture).fit_to_exact_size(size));
            },
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.save_png();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)) {
            self.start_print();
        }
        if self.dirty {
            self.refresh_preview(&ctx);
        }
        self.poll_print();
        if self.print_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading(concat!("PRINTWIRE LABEL v", env!("CARGO_PKG_VERSION")));
                ui.label("MXW01 / FunPrint · дизайнер этикеток");
            });
            ui.add_space(4.0);
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(4.0);
            ui.colored_label(self.tone.color(), &self.status);
            ui.add_space(4.0);
        });

        egui::Panel::left("form")
            .exact_size(340.0)
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.form(ui));
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            self.preview(ui);
        });
    }
}

fn stack_labels(img: &GrayImage, copies: u8, gap: usize) -> GrayImage {
    let copies = copies.max(1) as usize;
    let width = img.width();
    let height = img.height() as usize;
    let total = height * copies + gap * (copies - 1);
    let mut out = GrayImage::from_pixel(width, total as u32, Luma([255]));
    for i in 0..copies {
        image::imageops::replace(&mut out, img, 0, (i * (height + gap)) as i64);
    }
    out
}

fn file_stem(serial: &str) -> String {
    let name: String = serial
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('_');
    if name.is_empty() {
        "label".into()
    } else {
        name.chars().take(40).collect()
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        concat!("PRINTWIRE LABEL v", env!("CARGO_PKG_VERSION")),
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_copies_with_gap() {
        let img = GrayImage::from_pixel(384, 240, Luma([255]));
        let out = stack_labels(&img, 3, 16);
        assert_eq!(out.width(), 384);
        assert_eq!(out.height(), 240 * 3 + 16 * 2);
        assert_eq!(stack_labels(&img, 0, 16).height(), 240);
    }
}
