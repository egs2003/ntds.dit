#![windows_subsystem = "windows"]
mod backup;
mod db;
mod ese;
mod i18n;
mod restore;

use backup::Backup;
use db::Db;
use eframe::egui;
use i18n::{t, Lang, K};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(PartialEq, Clone, Copy)]
enum View { Dir, Gpo }

enum Msg {
    Backups(Result<Vec<Backup>, String>),
    Progress(String),
    Log(String),
    RestoreDone,
    Loaded(Result<(Box<Db>, Option<PathBuf>), String>),
}

struct App {
    lang: Lang,
    domain: String,
    backups: Vec<Backup>,
    selected: Option<usize>,
    status: String,
    busy: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    db: Option<Box<Db>>,
    cont: Option<i32>,    // container shown in the list
    obj: Option<i32>,     // object whose attributes are shown
    shown_obj: Option<i32>,
    search: String,
    list: Vec<usize>,
    list_key: Option<(Option<i32>, String)>,
    attrs: Vec<(String, String)>,
    view: View,
    gpo_sel: Option<usize>,
    gpo_filter: String,
    gpo_files: Vec<(String, u64)>,
    policies: Option<PathBuf>,
    checked: HashSet<i32>,
    target_custom: bool,
    target_dn: String,
    opt_children: bool,
    opt_members: bool,
    password: String,
    rlog: Vec<String>,
    confirm: bool,
    restoring: bool,
}

impl Default for App {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            lang: Lang::En,
            domain: std::env::var("USERDNSDOMAIN").unwrap_or_default(),
            backups: vec![],
            selected: None,
            status: String::new(),
            busy: false,
            tx,
            rx,
            db: None,
            cont: None,
            obj: None,
            shown_obj: None,
            search: String::new(),
            list: vec![],
            list_key: None,
            attrs: vec![],
            view: View::Dir,
            gpo_sel: None,
            gpo_filter: String::new(),
            gpo_files: vec![],
            policies: None,
            checked: HashSet::new(),
            target_custom: false,
            target_dn: String::new(),
            opt_children: false,
            opt_members: true,
            password: String::new(),
            rlog: vec![],
            confirm: false,
            restoring: false,
        }
    }
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) { return Some(f); }
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Some(p);
        }
    }
    None
}

fn find_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) { return Some(p); }
            if let Some(f) = find_dir(&p, name) { return Some(f); }
        }
    }
    None
}

fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
    if out.len() > 5000 { return; }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(base, &p, out); } else {
                let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().to_string();
                out.push((rel, e.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
}

fn gpo_files(dir: &Path) -> Vec<(String, u64)> {
    let mut v = vec![];
    walk(dir, dir, &mut v);
    v.sort();
    v
}

fn open_backup(b: &Backup, tx: &Sender<Msg>, ctx: &egui::Context) -> Result<(Box<Db>, Option<PathBuf>), String> {
    let prog = |s: String| { let _ = tx.send(Msg::Progress(s)); ctx.request_repaint(); };
    prog("Extracting...".into());
    let dir = backup::extract(b)?;
    let dit = find_file(&dir, "ntds.dit").ok_or("ntds.dit not found in backup")?;
    let work = std::env::temp_dir().join("adbackup-explorer").join("ese-work");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let policies = find_dir(&dir, "Policies");
    Db::load(&dit, &work, &prog).map(|d| (Box::new(d), policies))
}

fn tree(ui: &mut egui::Ui, db: &Db, i: usize, sel: &mut Option<i32>) {
    // merge chains of DC= levels that have no siblings into one node
    let mut cur = i;
    let mut parts = vec![db.label(i)];
    while db.objs[cur].rdn == 1376281 {
        match db.children.get(&db.objs[cur].dnt) {
            Some(c) if c.len() == 1 && db.objs[c[0]].rdn == 1376281 && !db.is_nc_head(c[0]) => {
                cur = c[0];
                parts.push(db.label(cur));
            }
            _ => break,
        }
    }
    parts.reverse();
    let o = &db.objs[cur];
    let part = db.partition(cur);
    let mut label = format!("{} {}", db.icon(cur), parts.join(","));
    if let Some(p) = part { label.push_str(&format!("   [{p}]")); }
    let label = if part.is_some() {
        egui::RichText::new(label).strong().color(egui::Color32::from_rgb(0, 80, 160))
    } else {
        egui::RichText::new(label)
    };
    let kids = db.tree_kids.get(&o.dnt).filter(|k| !k.is_empty());
    match kids {
        None => {
            if ui.selectable_label(*sel == Some(o.dnt), label).clicked() { *sel = Some(o.dnt); }
        }
        Some(k) => {
            let r = egui::CollapsingHeader::new(label).id_salt(o.dnt).show(ui, |ui| {
                for &c in k { tree(ui, db, c, sel); }
            });
            if r.header_response.clicked() { *sel = Some(o.dnt); }
        }
    }
}

fn selection(checked: &HashSet<i32>, obj: Option<i32>) -> Vec<i32> {
    if !checked.is_empty() { checked.iter().copied().collect() } else { obj.into_iter().collect() }
}

impl App {
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Backups(r) => {
                    self.busy = false;
                    match r {
                        Ok(v) => {
                            self.status = if v.is_empty() { t(self.lang, K::NoBackups).into() } else { String::new() };
                            self.backups = v;
                            self.selected = None;
                        }
                        Err(e) => self.status = format!("{}: {e}", t(self.lang, K::Error)),
                    }
                }
                Msg::Progress(s) => self.status = s,
                Msg::Log(s) => self.rlog.push(s),
                Msg::RestoreDone => self.restoring = false,
                Msg::Loaded(r) => {
                    self.busy = false;
                    match r {
                        Ok((d, pol)) => {
                            self.db = Some(d);
                            self.policies = pol;
                            self.gpo_sel = None;
                            self.gpo_files.clear();
                            self.cont = None;
                            self.obj = None;
                            self.shown_obj = None;
                            self.list_key = None;
                            self.attrs.clear();
                            self.status.clear();
                        }
                        Err(e) => self.status = format!("{}: {e}", t(self.lang, K::Error)),
                    }
                }
            }
        }
        if self.busy { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
    }

    fn select_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let l = self.lang;
        ui.heading(t(l, K::Title));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(t(l, K::Domain));
            let resp = ui.text_edit_singleline(&mut self.domain);
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can = !self.busy && !self.domain.trim().is_empty();
            let clicked = ui.add_enabled(can, egui::Button::new(t(l, K::FindBackups))).clicked();
            if can && (clicked || enter) {
                self.busy = true;
                self.status = t(l, K::Searching).into();
                let d = self.domain.trim().to_string();
                let tx = self.tx.clone();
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
            if ui.selectable_label(self.selected == Some(i), txt).clicked() { self.selected = Some(i); }
        }
        ui.add_space(8.0);
        if ui.add_enabled(!self.busy && self.selected.is_some(), egui::Button::new(t(l, K::Extract))).clicked() {
            if let Some(i) = self.selected {
                let b = self.backups[i].clone();
                self.busy = true;
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let r = open_backup(&b, &tx, &ctx);
                    let _ = tx.send(Msg::Loaded(r));
                    ctx.request_repaint();
                });
            }
        }
        ui.add_space(8.0);
        ui.label(&self.status);
    }

    fn explorer_ui(&mut self, ctx: &egui::Context) {
        let l = self.lang;
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(t(l, K::Title));
                ui.selectable_value(&mut self.view, View::Dir, t(l, K::TabDir));
                ui.selectable_value(&mut self.view, View::Gpo, t(l, K::TabGpo));
                if ui.button(t(l, K::Close)).clicked() {
                    self.db = None;
                    self.attrs.clear();
                }
            });
        });
        let Some(db) = self.db.as_deref_mut() else { return };

        // refresh object list when container / search changed
        let key = (self.cont, self.search.clone());
        if self.list_key.as_ref() != Some(&key) {
            self.list = if self.search.trim().is_empty() {
                match self.cont {
                    Some(c) => db.children.get(&c).cloned().unwrap_or_default(),
                    None => db.roots.clone(),
                }
            } else {
                let n = self.search.trim().to_lowercase();
                (0..db.objs.len())
                    .filter(|&i| db.objs[i].rdn != 0 && db.objs[i].dnt > 2)
                    .filter(|&i| db.objs[i].name.to_lowercase().contains(&n) || db.class_of(i).to_lowercase().contains(&n))
                    .take(3000)
                    .collect()
            };
            self.list_key = Some(key);
        }
        if self.obj != self.shown_obj {
            self.attrs = self.obj.map(|d| db.attributes(d)).unwrap_or_default();
            self.shown_obj = self.obj;
        }
        let db: &Db = db;

        // restore panel
        let nsel = selection(&self.checked, self.obj).len();
        egui::TopBottomPanel::bottom("restore").show(ctx, |ui| {
            egui::CollapsingHeader::new(format!("{} ({nsel})", t(l, K::Restore))).default_open(false).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.target_custom, false, t(l, K::TargetOrig));
                    ui.radio_value(&mut self.target_custom, true, t(l, K::TargetCustom));
                    if self.target_custom {
                        ui.add(egui::TextEdit::singleline(&mut self.target_dn).desired_width(420.0));
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.opt_children, t(l, K::WithChildren));
                    ui.checkbox(&mut self.opt_members, t(l, K::WithMembers));
                });
                ui.horizontal(|ui| {
                    ui.label(t(l, K::InitialPw));
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                });
                let can = nsel > 0 && !self.restoring && (!self.target_custom || !self.target_dn.trim().is_empty());
                ui.horizontal(|ui| {
                    if ui.add_enabled(can, egui::Button::new(t(l, K::RestoreBtn))).clicked() { self.confirm = true; }
                    if ui.button(t(l, K::ClearSel)).clicked() { self.checked.clear(); }
                });
                egui::ScrollArea::vertical().max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                    for line in &self.rlog { ui.add(egui::Label::new(line).selectable(true)); }
                });
            });
        });
        if self.confirm {
            let mut go = false;
            let mut close = false;
            let target = if self.target_custom { self.target_dn.trim().to_string() } else { "original location".to_string() };
            egui::Window::new(t(l, K::Confirm)).collapsible(false).resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label(format!("{nsel} selected object(s){} -> {target}",
                        if self.opt_children { " + children" } else { "" }));
                    ui.label("Missing objects are created in the live AD. Existing objects are skipped.");
                    ui.horizontal(|ui| {
                        if ui.button(t(l, K::Yes)).clicked() { go = true; }
                        if ui.button(t(l, K::No)).clicked() { close = true; }
                    });
                });
            if go {
                let sel = selection(&self.checked, self.obj);
                let tgt = if self.target_custom { Some(self.target_dn.trim().to_string()) } else { None };
                let items = restore::build_plan(db, &sel, tgt.as_deref(), self.opt_children, self.opt_members);
                let opts = restore::Opts {
                    password: if self.password.is_empty() { None } else { Some(self.password.clone()) },
                    sysvol_src: self.policies.clone(),
                    domain: self.domain.trim().to_string(),
                };
                self.restoring = true;
                self.rlog.clear();
                self.rlog.push(format!("Planned {} object(s)", items.len()));
                let tx = self.tx.clone();
                let c2 = ctx.clone();
                std::thread::spawn(move || {
                    restore::execute(items, opts, &|s| { let _ = tx.send(Msg::Log(s)); c2.request_repaint(); });
                    let _ = tx.send(Msg::RestoreDone);
                    c2.request_repaint();
                });
                close = true;
            }
            if close { self.confirm = false; }
        }

        if self.view == View::Dir {
            egui::SidePanel::left("tree").resizable(true).default_width(320.0).show(ctx, |ui| {
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    let mut sel = self.cont;
                    for &r in &db.roots { tree(ui, db, r, &mut sel); }
                    if sel != self.cont { self.cont = sel; self.obj = sel; self.search.clear(); }
                });
            });
        } else {
            egui::SidePanel::left("gpos").resizable(true).default_width(360.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t(l, K::Search));
                    ui.text_edit_singleline(&mut self.gpo_filter);
                });
                let f = self.gpo_filter.trim().to_lowercase();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for (k, (i, dn)) in db.gpos.iter().enumerate() {
                        let o = &db.objs[*i];
                        let name = if dn.is_empty() { o.name.clone() } else { dn.clone() };
                        if !f.is_empty() && !name.to_lowercase().contains(&f) && !o.name.to_lowercase().contains(&f) { continue; }
                        ui.horizontal(|ui| {
                            let mut c = self.checked.contains(&o.dnt);
                            if ui.checkbox(&mut c, "").changed() {
                                if c { self.checked.insert(o.dnt); } else { self.checked.remove(&o.dnt); }
                            }
                            if ui.selectable_label(self.gpo_sel == Some(k), format!("📜 {name}")).clicked() {
                                self.gpo_sel = Some(k);
                                self.obj = Some(o.dnt);
                                self.gpo_files = self.policies.as_ref().map(|p| gpo_files(&p.join(&o.name))).unwrap_or_default();
                            }
                        });
                    }
                });
            });
        }

        egui::SidePanel::right("attrs").resizable(true).default_width(560.0).show(ctx, |ui| {
            if self.obj.is_none() {
                ui.label(t(l, K::SelectObj));
                return;
            }
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("attr_grid").striped(true).num_columns(2).show(ui, |ui| {
                    ui.strong(t(l, K::Attribute));
                    ui.strong(t(l, K::Value));
                    ui.end_row();
                    let mut prev = "";
                    for (n, v) in &self.attrs {
                        if n.as_str() == prev { ui.label(""); } else { ui.add(egui::Label::new(n).selectable(true)); }
                        prev = n.as_str();
                        ui.add(egui::Label::new(v).selectable(true));
                        ui.end_row();
                    }
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.view == View::Gpo {
                let Some(k) = self.gpo_sel else { ui.label(t(l, K::SelectGpo)); return };
                let (i, dn) = &db.gpos[k];
                let o = &db.objs[*i];
                ui.heading(if dn.is_empty() { o.name.clone() } else { dn.clone() });
                ui.label(format!("GUID: {}", o.name));
                ui.label(format!("DN: {}", db.dn(o.dnt)));
                ui.add_space(8.0);
                ui.strong(t(l, K::Links));
                let links = db.gpo_links(&o.name);
                if links.is_empty() {
                    ui.label(t(l, K::NotLinked));
                } else {
                    egui::Grid::new("gpo_links").striped(true).show(ui, |ui| {
                        ui.strong(t(l, K::Target));
                        ui.strong(t(l, K::Status));
                        ui.strong(t(l, K::Enforced));
                        ui.strong(t(l, K::Order));
                        ui.end_row();
                        for lk in links {
                            let to = &db.objs[lk.target];
                            ui.add(egui::Label::new(format!("{} {}", db.icon(lk.target), db.dn(to.dnt))).selectable(true));
                            ui.label(if lk.enabled { "Enabled" } else { "Disabled" });
                            ui.label(if lk.enforced { "Yes" } else { "No" });
                            ui.label(lk.order.to_string());
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(8.0);
                ui.strong(t(l, K::Sysvol));
                if self.policies.is_none() {
                    ui.label(t(l, K::NoSysvol));
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for (p, sz) in &self.gpo_files {
                            ui.add(egui::Label::new(format!("{p}   ({})", backup::human(*sz))).selectable(true));
                        }
                    });
                }
                return;
            }
            ui.horizontal(|ui| {
                ui.label(t(l, K::Search));
                ui.text_edit_singleline(&mut self.search);
                ui.label(format!("{} {}", self.list.len(), t(l, K::Objects)));
            });
            ui.separator();
            let rh = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, rh, self.list.len(), |ui, range| {
                for k in range {
                    let i = self.list[k];
                    let o = &db.objs[i];
                    let mut txt = format!("{} {}   [{}]", db.icon(i), db.label(i), db.class_of(i));
                    if let Some(p) = db.partition(i) { txt.push_str(&format!("   [{p}]")); }
                    ui.horizontal(|ui| {
                        let mut c = self.checked.contains(&o.dnt);
                        if ui.checkbox(&mut c, "").changed() {
                            if c { self.checked.insert(o.dnt); } else { self.checked.remove(&o.dnt); }
                        }
                        let r = ui.selectable_label(self.obj == Some(o.dnt), txt);
                        if r.clicked() { self.obj = Some(o.dnt); }
                        if r.double_clicked() { self.cont = Some(o.dnt); self.search.clear(); }
                    });
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        // Light theme. Later: follow the system theme.
        ctx.set_visuals(egui::Visuals::light());
        self.poll(ctx);
        if self.db.is_some() {
            self.explorer_ui(ctx);
        } else {
            egui::CentralPanel::default().show(ctx, |ui| self.select_ui(ui, ctx));
        }
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native("AD Backup Explorer", opts, Box::new(|_cc| Ok(Box::new(App::default()))))
}
