#![windows_subsystem = "windows"]
mod backup;
mod i18n;

use backup::Backup;
use eframe::egui;
use i18n::{t, Lang, K};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

enum Msg {
    Backups(Result<Vec<Backup>, String>),
    Extracted(Result<PathBuf, String>),
}

struct App {
    lang: Lang,
    domain: String,
    backups: Vec<Backup>,
    selected: Option<usize>,
    status: String,
    busy: bool,
    rx: Option<Receiver<Msg>>,
    extracted: Option<PathBuf>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            lang: Lang::En,
            domain: std::env::var("USERDNSDOMAIN").unwrap_or_default(),
            backups: vec![],
            selected: None,
            status: String::new(),
            busy: false,
            rx: None,
            extracted: None,
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        // Light theme. Later: follow the system theme (ctx.set_theme(ThemePreference::System)).
        ctx.set_visuals(egui::Visuals::light());

        if let Some(rx) = &self.rx {
            if let Ok(m) = rx.try_recv() {
                self.busy = false;
                match m {
                    Msg::Backups(Ok(v)) => {
                        self.status = if v.is_empty() { t(self.lang, K::NoBackups).into() } else { String::new() };
                        self.backups = v;
                        self.selected = None;
                    }
                    Msg::Extracted(Ok(p)) => {
                        self.status = format!("{} {}", t(self.lang, K::Extracted), p.display());
                        self.extracted = Some(p);
                    }
                    Msg::Backups(Err(e)) | Msg::Extracted(Err(e)) => {
                        self.status = format!("{}: {e}", t(self.lang, K::Error));
                    }
                }
                self.rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let l = self.lang;
            ui.heading(t(l, K::Title));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(t(l, K::Domain));
                let resp = ui.text_edit_singleline(&mut self.domain);
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let can = !self.busy && !self.domain.trim().is_empty();
                let clicked = ui
                    .add_enabled(can, egui::Button::new(t(l, K::FindBackups)))
                    .clicked();
                if can && (clicked || enter) {
                    let (tx, rx) = channel();
                    self.rx = Some(rx);
                    self.busy = true;
                    self.status = t(l, K::Searching).into();
                    let d = self.domain.trim().to_string();
                    std::thread::spawn(move || {
                        let r = backup::find_pdc(&d).and_then(|p| backup::list_backups(&p));
                        let _ = tx.send(Msg::Backups(r));
                    });
                }
            });
            ui.add_space(8.0);
            ui.strong(t(l, K::Backups));
            for (i, b) in self.backups.iter().enumerate() {
                let txt = format!("{}   ({})", b.date, backup::human(b.size));
                if ui.selectable_label(self.selected == Some(i), txt).clicked() {
                    self.selected = Some(i);
                }
            }
            ui.add_space(8.0);
            if ui.add_enabled(!self.busy && self.selected.is_some(),
                egui::Button::new(t(l, K::Extract))).clicked()
            {
                if let Some(i) = self.selected {
                    let b = self.backups[i].clone();
                    let (tx, rx) = channel();
                    self.rx = Some(rx);
                    self.busy = true;
                    self.status = t(l, K::Extracting).into();
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::Extracted(backup::extract(&b)));
                    });
                }
            }
            ui.add_space(8.0);
            ui.label(&self.status);
        });
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "AD Backup Explorer",
        opts,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}
