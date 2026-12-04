#![windows_subsystem = "windows"]
mod backup;
mod db;
mod ese;
mod i18n;
mod icons;
mod restore;

use backup::Backup;
use db::Db;
use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};
use i18n::{t, Lang, K};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

const SEL: Color32 = Color32::from_rgb(0xCC, 0xE8, 0xFF);
const HOVER: Color32 = Color32::from_rgb(0xE5, 0xF3, 0xFF);
const TEXT: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
const GREY: Color32 = Color32::from_rgb(0x70, 0x70, 0x70);
const HEADER: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF6);
const LINE: Color32 = Color32::from_rgb(0xD9, 0xD9, 0xD9);

#[derive(PartialEq, Clone, Copy)]
enum View { Dir, Gpo }

enum Msg {
    Backups(Result<Vec<Backup>, String>),
    Progress(String),
    Loaded(Result<(Box<Db>, Option<PathBuf>), String>),
    Log(String),
    RestoreDone,
}

struct Rs {
    open: bool,
    custom: bool,
    target: String,
    children: bool,
    members: bool,
    acls: bool,
    password: String,
    log: Vec<String>,
    running: bool,
    confirm: bool,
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
    policies: Option<PathBuf>,
    view: View,
    cont: Option<i32>,
    obj: Option<i32>,
    shown_obj: Option<i32>,
    expanded: HashSet<i32>,
    sel: HashSet<i32>,
    anchor: Option<usize>,
    search: String,
    list: Vec<usize>,
    list_key: Option<(Option<i32>, String)>,
    attrs: Vec<(String, String)>,
    desc: HashMap<i32, String>,
    attr_frac: f32,
    attr_col: f32,
    col_name: f32,
    col_type: f32,
    tree_frac: f32,
    gpo_sel: Option<usize>,
    gpo_filter: String,
    gpo_files: Vec<(String, u64)>,
    rs: Rs,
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
            policies: None,
            view: View::Dir,
            cont: None,
            obj: None,
            shown_obj: None,
            expanded: HashSet::new(),
            sel: HashSet::new(),
            anchor: None,
            search: String::new(),
            list: vec![],
            list_key: None,
            attrs: vec![],
            desc: HashMap::new(),
            attr_frac: 0.38,
            attr_col: 0.34,
            col_name: 300.0,
            col_type: 170.0,
            tree_frac: 0.22,
            gpo_sel: None,
            gpo_filter: String::new(),
            gpo_files: vec![],
            rs: Rs {
                open: false, custom: false, target: String::new(), children: false, members: true,
                acls: true, password: String::new(), log: vec![], running: false, confirm: false,
            },
        }
    }
}

// ------------------------------------------------------------------ helpers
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

fn pane_frame() -> egui::Frame {
    egui::Frame::none().fill(Color32::WHITE).stroke(Stroke::new(1.0, Color32::from_rgb(0xA0, 0xA0, 0xA0))).inner_margin(2.0)
}

fn kind_for(db: &Db, i: usize) -> icons::Kind {
    if let Some(p) = db.partition(i) {
        return if p == "Domain partition" { icons::Kind::Domain } else { icons::Kind::Partition };
    }
    icons::kind_of(&db.class_of(i))
}

fn flatten(db: &Db, exp: &HashSet<i32>) -> Vec<(usize, usize, bool)> {
    let mut out = vec![];
    let mut stack: Vec<(usize, usize)> = db.roots.iter().rev().map(|&i| (i, 0)).collect();
    while let Some((i, d)) = stack.pop() {
        let dnt = db.objs[i].dnt;
        let kids: &[usize] = db.tree_kids.get(&dnt).map(|v| v.as_slice()).unwrap_or(&[]);
        out.push((i, d, !kids.is_empty()));
        if exp.contains(&dnt) { for &c in kids.iter().rev() { stack.push((c, d + 1)); } }
    }
    out
}

fn expand_to(db: &Db, dnt: i32, exp: &mut HashSet<i32>) {
    let mut cur = dnt;
    for _ in 0..64 {
        let Some(&i) = db.idx.get(&cur) else { break };
        if db.is_nc_head(i) { break; }
        cur = db.objs[i].pdnt;
        exp.insert(cur);
    }
}

fn handle_select(sel: &mut HashSet<i32>, anchor: &mut Option<usize>, order: &[i32], k: usize, m: egui::Modifiers) {
    let d = order[k];
    if m.shift && anchor.is_some() {
        let a = anchor.unwrap().min(order.len() - 1);
        let (lo, hi) = if a <= k { (a, k) } else { (k, a) };
        if !m.command { sel.clear(); }
        for x in &order[lo..=hi] { sel.insert(*x); }
    } else if m.command {
        if !sel.remove(&d) { sel.insert(d); }
        *anchor = Some(k);
    } else {
        sel.clear();
        sel.insert(d);
        *anchor = Some(k);
    }
}

fn draw_check(p: &egui::Painter, rect: Rect, on: bool) {
    let b = Rect::from_min_size(pos2(rect.min.x + 5.0, rect.center().y - 6.5), vec2(13.0, 13.0));
    p.rect_filled(b, 0.0, Color32::WHITE);
    p.rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_rgb(0x33, 0x33, 0x33)));
    if on {
        let s = Stroke::new(2.0, Color32::from_rgb(0x00, 0x78, 0xD7));
        p.line_segment([pos2(b.min.x + 3.0, b.center().y), pos2(b.min.x + 5.5, b.max.y - 3.0)], s);
        p.line_segment([pos2(b.min.x + 5.5, b.max.y - 3.0), pos2(b.max.x - 2.5, b.min.y + 3.0)], s);
    }
}

fn selection(sel: &HashSet<i32>, obj: Option<i32>) -> Vec<i32> {
    if !sel.is_empty() { sel.iter().copied().collect() } else { obj.into_iter().collect() }
}

fn row(ui: &mut egui::Ui, h: f32, selected: bool) -> (Rect, egui::Response, egui::Painter) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(400.0), h), Sense::click());
    let p = ui.painter_at(rect);
    if selected { p.rect_filled(rect, 0.0, SEL); } else if resp.hovered() { p.rect_filled(rect, 0.0, HOVER); }
    (rect, resp, p)
}

// ------------------------------------------------------------------ restore window
fn restore_ui(ui: &mut egui::Ui, rs: &mut Rs, db: &Db, sel: &[i32], domain: &str,
              policies: &Option<PathBuf>, tx: &Sender<Msg>, l: Lang) {
    let ctx = ui.ctx().clone();
    ui.heading(t(l, K::RestoreTitle));
    ui.label(t(l, K::RestoreIntro));
    ui.add_space(6.0);
    ui.strong(format!("{} ({})", t(l, K::SelectedObjs), sel.len()));
    egui::Frame::none().fill(Color32::WHITE).stroke(Stroke::new(1.0, LINE)).inner_margin(4.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("rs_sel").max_height(130.0).auto_shrink([false, true]).show(ui, |ui| {
            for d in sel {
                if let Some(&i) = db.idx.get(d) {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        icons::paint(&ui.painter_at(r), r, kind_for(db, i));
                        ui.label(format!("{}   [{}]   {}", db.objs[i].name, db.class_of(i), db.dn(*d)));
                    });
                }
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.radio_value(&mut rs.custom, false, t(l, K::TargetOrig));
        ui.radio_value(&mut rs.custom, true, t(l, K::TargetCustom));
        if rs.custom { ui.add(egui::TextEdit::singleline(&mut rs.target).desired_width(420.0)); }
    });
    ui.checkbox(&mut rs.children, t(l, K::WithChildren));
    ui.checkbox(&mut rs.acls, t(l, K::WithAcls));
    ui.checkbox(&mut rs.members, t(l, K::WithMembers));
    ui.horizontal(|ui| {
        ui.label(t(l, K::InitialPw));
        ui.add(egui::TextEdit::singleline(&mut rs.password).password(true));
    });
    ui.add_space(6.0);

    let can = !sel.is_empty() && !rs.running && (!rs.custom || !rs.target.trim().is_empty());
    let mut start: Option<bool> = None;
    ui.horizontal(|ui| {
        if ui.add_enabled(can, egui::Button::new(t(l, K::Preview))).clicked() { start = Some(true); }
        if !rs.confirm {
            if ui.add_enabled(can, egui::Button::new(t(l, K::DoRestore))).clicked() { rs.confirm = true; }
        } else {
            ui.colored_label(Color32::from_rgb(0xA0, 0x20, 0x20), t(l, K::ConfirmAsk));
            if ui.button(t(l, K::Yes)).clicked() { start = Some(false); rs.confirm = false; }
            if ui.button(t(l, K::No)).clicked() { rs.confirm = false; }
        }
    });
    if let Some(dry) = start {
        let tgt = if rs.custom { Some(rs.target.trim().to_string()) } else { None };
        let items = restore::build_plan(db, sel, tgt.as_deref(), rs.children, rs.members, rs.acls);
        let opts = restore::Opts {
            password: if rs.password.is_empty() { None } else { Some(rs.password.clone()) },
            sysvol_src: policies.clone(),
            domain: domain.to_string(),
            dry_run: dry,
        };
        rs.running = true;
        rs.log.clear();
        rs.log.push(format!("Planned {} object(s){}", items.len(), if dry { " (preview)" } else { "" }));
        let tx = tx.clone();
        std::thread::spawn(move || {
            restore::execute(items, opts, &|s| { let _ = tx.send(Msg::Log(s)); ctx.request_repaint(); });
            let _ = tx.send(Msg::RestoreDone);
            ctx.request_repaint();
        });
    }
    ui.add_space(6.0);
    ui.strong(t(l, K::Log));
    egui::Frame::none().fill(Color32::WHITE).stroke(Stroke::new(1.0, LINE)).inner_margin(4.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("rs_log").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            for line in &rs.log { ui.add(egui::Label::new(egui::RichText::new(line).monospace()).selectable(true)); }
        });
    });
}

// ------------------------------------------------------------------ app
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
                Msg::Log(s) => self.rs.log.push(s),
                Msg::RestoreDone => self.rs.running = false,
                Msg::Loaded(r) => {
                    self.busy = false;
                    match r {
                        Ok((d, pol)) => {
                            self.db = Some(d);
                            self.policies = pol;
                            self.cont = None;
                            self.obj = None;
                            self.shown_obj = None;
                            self.list_key = None;
                            self.expanded.clear();
                            self.sel.clear();
                            self.desc.clear();
                            self.gpo_sel = None;
                            self.gpo_files.clear();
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
        egui::Frame::none().fill(Color32::WHITE).stroke(Stroke::new(1.0, LINE)).inner_margin(2.0).show(ui, |ui| {
            for (i, b) in self.backups.iter().enumerate() {
                let (rect, resp, p) = row(ui, 20.0, self.selected == Some(i));
                p.text(pos2(rect.min.x + 6.0, rect.center().y), Align2::LEFT_CENTER,
                    format!("{}    {}", b.date, backup::human(b.size)), egui::TextStyle::Body.resolve(ui.style()), TEXT);
                if resp.clicked() { self.selected = Some(i); }
            }
            if self.backups.is_empty() { ui.label(" "); }
        });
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
        let nsel = selection(&self.sel, self.obj).len();
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.view, View::Dir, t(l, K::TabDir));
                ui.selectable_value(&mut self.view, View::Gpo, t(l, K::TabGpo));
                ui.separator();
                if ui.add_enabled(nsel > 0, egui::Button::new(t(l, K::RestoreBtn))).clicked() { self.rs.open = true; }
                ui.separator();
                if ui.button(t(l, K::Close)).clicked() { self.db = None; self.attrs.clear(); self.rs.open = false; }
            });
        });
        let Some(db) = self.db.as_deref_mut() else { return };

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
            self.anchor = None;
        }
        if self.obj != self.shown_obj {
            self.attrs = self.obj.map(|d| db.attributes(d)).unwrap_or_default();
            self.shown_obj = self.obj;
        }
        let db: &Db = db;

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{} objects   |   {} partitions   |   {} selected", db.objs.len(), db.roots.len(), nsel));
                if let Some(d) = self.obj { ui.separator(); ui.label(db.dn(d)); }
            });
        });

        let font = egui::TextStyle::Body.resolve(&ctx.style());
        let sw = ctx.screen_rect().width().max(400.0);
        let bucket = (sw / 16.0) as i32;

        if self.view == View::Dir {
            let tr = egui::SidePanel::left(egui::Id::new(("tree", bucket))).resizable(true)
                .default_width(self.tree_frac * sw).width_range(sw * 0.1..=sw * 0.6).frame(pane_frame()).show(ctx, |ui| {
                let rows = flatten(db, &self.expanded);
                egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, 20.0, rows.len(), |ui, range| {
                    for k in range {
                        let (i, d, has) = rows[k];
                        let o = &db.objs[i];
                        let (rect, resp, p) = row(ui, 20.0, self.cont == Some(o.dnt));
                        let x0 = rect.min.x + 4.0 + d as f32 * 16.0;
                        if has { icons::arrow(&p, pos2(x0 + 5.0, rect.center().y), self.expanded.contains(&o.dnt)); }
                        icons::paint(&p, Rect::from_min_size(pos2(x0 + 14.0, rect.min.y + 2.0), vec2(16.0, 16.0)), kind_for(db, i));
                        let label = if d == 0 { db.dn(o.dnt) } else { o.name.clone() };
                        let r = p.text(pos2(x0 + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font.clone(), TEXT);
                        if d == 0 {
                            if let Some(pt) = db.partition(i) {
                                p.text(pos2(r.max.x + 8.0, rect.center().y), Align2::LEFT_CENTER, format!("[{pt}]"), font.clone(), GREY);
                            }
                        }
                        if resp.clicked() {
                            let on_arrow = has && resp.interact_pointer_pos().map_or(false, |pp| pp.x < x0 + 13.0);
                            if on_arrow {
                                if !self.expanded.remove(&o.dnt) { self.expanded.insert(o.dnt); }
                            } else {
                                self.cont = Some(o.dnt);
                                self.obj = Some(o.dnt);
                                self.search.clear();
                            }
                        }
                        if resp.double_clicked() && has {
                            if !self.expanded.remove(&o.dnt) { self.expanded.insert(o.dnt); }
                        }
                    }
                });
            });
            self.tree_frac = (tr.response.rect.width() / sw).clamp(0.1, 0.6);
        } else {
            let tr = egui::SidePanel::left(egui::Id::new(("gpos", bucket))).resizable(true)
                .default_width(self.tree_frac * sw).width_range(sw * 0.1..=sw * 0.6).frame(pane_frame()).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t(l, K::Search));
                    ui.text_edit_singleline(&mut self.gpo_filter);
                });
                let f = self.gpo_filter.trim().to_lowercase();
                let vis: Vec<usize> = (0..db.gpos.len()).filter(|&k| {
                    let (i, dn) = &db.gpos[k];
                    f.is_empty() || dn.to_lowercase().contains(&f) || db.objs[*i].name.to_lowercase().contains(&f)
                }).collect();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 20.0, vis.len(), |ui, range| {
                    for vk in range {
                        let k = vis[vk];
                        let (i, dn) = &db.gpos[k];
                        let o = &db.objs[*i];
                        let name = if dn.is_empty() { o.name.clone() } else { dn.clone() };
                        let (rect, resp, p) = row(ui, 20.0, self.obj == Some(o.dnt));
                        draw_check(&p, rect, self.sel.contains(&o.dnt));
                        icons::paint(&p, Rect::from_min_size(pos2(rect.min.x + 24.0, rect.min.y + 2.0), vec2(16.0, 16.0)), icons::Kind::Gpo);
                        p.text(pos2(rect.min.x + 46.0, rect.center().y), Align2::LEFT_CENTER, name, font.clone(), TEXT);
                        if resp.clicked() {
                            let on_box = resp.interact_pointer_pos().map_or(false, |pp| pp.x < rect.min.x + 22.0);
                            if on_box {
                                if !self.sel.remove(&o.dnt) { self.sel.insert(o.dnt); }
                            } else {
                                self.gpo_sel = Some(k);
                                self.obj = Some(o.dnt);
                                self.gpo_files = self.policies.as_ref().map(|pp| gpo_files(&pp.join(&o.name))).unwrap_or_default();
                            }
                        }
                    }
                });
            });
            self.tree_frac = (tr.response.rect.width() / sw).clamp(0.1, 0.6);
        }

        let ar = egui::SidePanel::right(egui::Id::new(("attrs", bucket))).resizable(true)
            .default_width(self.attr_frac * sw).width_range(sw * 0.15..=sw * 0.7).frame(pane_frame()).show(ctx, |ui| {
            if self.obj.is_none() {
                ui.label(t(l, K::SelectObj));
                return;
            }
            let aw = ui.available_width();
            let (hr, _) = ui.allocate_exact_size(vec2(aw, 22.0), Sense::hover());
            let xs = hr.min.x + (aw * self.attr_col).clamp(60.0, (aw - 60.0).max(61.0));
            {
                let p = ui.painter_at(hr);
                p.rect_filled(hr, 0.0, HEADER);
                p.line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, LINE));
                p.line_segment([pos2(xs, hr.min.y), pos2(xs, hr.max.y)], Stroke::new(1.0, LINE));
                p.text(pos2(hr.min.x + 6.0, hr.center().y), Align2::LEFT_CENTER, t(l, K::Attribute), font.clone(), TEXT);
                p.text(pos2(xs + 6.0, hr.center().y), Align2::LEFT_CENTER, t(l, K::Value), font.clone(), TEXT);
            }
            let sp = ui.interact(
                Rect::from_center_size(pos2(xs, hr.center().y), vec2(8.0, hr.height())),
                ui.make_persistent_id("attr_split"), Sense::drag());
            if sp.hovered() || sp.dragged() { ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal); }
            if sp.dragged() { self.attr_col = ((xs - hr.min.x + sp.drag_delta().x) / aw).clamp(0.1, 0.8); }
            let name_w = (xs - hr.min.x - 12.0).max(20.0);
            let val_w = (hr.max.x - xs - 12.0).max(20.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut prev = "";
                let mut grp = 0usize;
                for (n, v) in &self.attrs {
                    let show_name = n.as_str() != prev;
                    prev = n.as_str();
                    if show_name { grp += 1; }
                    let flat = v.replace(['\r', '\n'], " ");
                    let gn = ui.fonts(|f| f.layout_no_wrap(if show_name { n.clone() } else { String::new() }, font.clone(), TEXT));
                    let gv = ui.fonts(|f| f.layout_no_wrap(flat, font.clone(), TEXT));
                    let trunc = gn.size().x > name_w || gv.size().x > val_w;
                    let (rect, resp) = ui.allocate_exact_size(vec2(aw, 20.0), Sense::click());
                    let bg = if grp % 2 == 0 { Color32::WHITE } else { Color32::from_rgb(0xE9, 0xF0, 0xF9) };
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 0.0, bg);
                    if resp.hovered() { p.rect_filled(rect, 0.0, HOVER); }
                    let clip = |a: f32, b: f32| p.with_clip_rect(Rect::from_min_max(pos2(a, rect.min.y), pos2(b.max(a), rect.max.y)));
                    clip(rect.min.x, xs - 6.0).galley(pos2(rect.min.x + 6.0, rect.min.y + 2.0), gn, TEXT);
                    clip(xs + 6.0, rect.max.x).galley(pos2(xs + 6.0, rect.min.y + 2.0), gv, TEXT);
                    resp.context_menu(|ui| {
                        if ui.button("Copy value").clicked() { ui.ctx().copy_text(v.clone()); ui.close_menu(); }
                        if ui.button("Copy attribute and value").clicked() { ui.ctx().copy_text(format!("{n}: {v}")); ui.close_menu(); }
                    });
                    if trunc { resp.on_hover_text(format!("{n}: {v}")); }
                }
            });
        });
        self.attr_frac = (ar.response.rect.width() / sw).clamp(0.15, 0.7);

        egui::CentralPanel::default().frame(pane_frame()).show(ctx, |ui| {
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
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                icons::paint(&ui.painter_at(r), r, kind_for(db, lk.target));
                                ui.add(egui::Label::new(db.dn(to.dnt)).selectable(true));
                            });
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
            let (hr, hresp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
            {
                let all = !self.list.is_empty() && self.list.iter().all(|&j| self.sel.contains(&db.objs[j].dnt));
                if hresp.clicked() && hresp.interact_pointer_pos().map_or(false, |pp| pp.x < hr.min.x + 22.0) {
                    for &j in &self.list {
                        if all { self.sel.remove(&db.objs[j].dnt); } else { self.sel.insert(db.objs[j].dnt); }
                    }
                }
                let p = ui.painter_at(hr);
                p.rect_filled(hr, 0.0, HEADER);
                p.line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, LINE));
                draw_check(&p, hr, all);
                let x1 = hr.min.x + 46.0 + self.col_name;
                let x2 = x1 + self.col_type;
                for (x, s) in [(hr.min.x + 46.0, K::ColName), (x1 + 6.0, K::ColType), (x2 + 6.0, K::ColDesc)] {
                    p.text(pos2(x, hr.center().y), Align2::LEFT_CENTER, t(l, s), font.clone(), TEXT);
                }
                p.line_segment([pos2(x1, hr.min.y), pos2(x1, hr.max.y)], Stroke::new(1.0, LINE));
                p.line_segment([pos2(x2, hr.min.y), pos2(x2, hr.max.y)], Stroke::new(1.0, LINE));
            }
            for (idn, which) in [("col_split_1", 0), ("col_split_2", 1)] {
                let x = hr.min.x + 46.0 + self.col_name + if which == 1 { self.col_type } else { 0.0 };
                let sp = ui.interact(Rect::from_center_size(pos2(x, hr.center().y), vec2(8.0, hr.height())),
                    ui.make_persistent_id(idn), Sense::drag());
                if sp.hovered() || sp.dragged() { ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal); }
                if sp.dragged() {
                    let dx = sp.drag_delta().x;
                    if which == 0 { self.col_name = (self.col_name + dx).clamp(60.0, 1500.0); }
                    else { self.col_type = (self.col_type + dx).clamp(60.0, 1000.0); }
                }
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 20.0, self.list.len(), |ui, range| {
                for k in range {
                    let i = self.list[k];
                    let o = &db.objs[i];
                    let dnt = o.dnt;
                    let (rect, resp, p) = row(ui, 20.0, self.obj == Some(dnt));
                    draw_check(&p, rect, self.sel.contains(&dnt));
                    icons::paint(&p, Rect::from_min_size(pos2(rect.min.x + 24.0, rect.min.y + 2.0), vec2(16.0, 16.0)), kind_for(db, i));
                    let cy = rect.center().y;
                    let x0 = rect.min.x + 46.0;
                    let x1 = x0 + self.col_name;
                    let x2 = x1 + self.col_type;
                    let cell = |a: f32, b: f32| p.with_clip_rect(Rect::from_min_max(pos2(a, rect.min.y), pos2(b.max(a), rect.max.y)));
                    cell(x0, x1 - 6.0).text(pos2(x0, cy), Align2::LEFT_CENTER, db.label_plain(i), font.clone(), TEXT);
                    cell(x1 + 6.0, x2 - 6.0).text(pos2(x1 + 6.0, cy), Align2::LEFT_CENTER, db.class_of(i), font.clone(), TEXT);
                    let d = self.desc.entry(dnt).or_insert_with(|| db.description(dnt));
                    cell(x2 + 6.0, rect.max.x).text(pos2(x2 + 6.0, cy), Align2::LEFT_CENTER, d.as_str(), font.clone(), GREY);
                    if resp.clicked() {
                        let on_box = resp.interact_pointer_pos().map_or(false, |pp| pp.x < rect.min.x + 22.0);
                        if on_box {
                            if !self.sel.remove(&dnt) { self.sel.insert(dnt); }
                        } else {
                            self.obj = Some(dnt);
                        }
                    }
                    if resp.double_clicked() {
                        self.cont = Some(dnt);
                        self.obj = Some(dnt);
                        self.search.clear();
                        expand_to(db, dnt, &mut self.expanded);
                    }
                }
            });
        });

        // separate restore window
        if self.rs.open {
            let sel = selection(&self.sel, self.obj);
            let vid = egui::ViewportId::from_hash_of("restore_window");
            let builder = egui::ViewportBuilder::default()
                .with_title(t(l, K::RestoreTitle))
                .with_inner_size([860.0, 640.0]);
            ctx.show_viewport_immediate(vid, builder, |ctx2, class| {
                if class == egui::ViewportClass::Embedded {
                    let mut open = true;
                    egui::Window::new(t(l, K::RestoreTitle)).open(&mut open).default_size([760.0, 560.0]).show(ctx2, |ui| {
                        restore_ui(ui, &mut self.rs, db, &sel, self.domain.trim(), &self.policies, &self.tx, l);
                    });
                    if !open { self.rs.open = false; }
                } else {
                    egui::CentralPanel::default().show(ctx2, |ui| {
                        restore_ui(ui, &mut self.rs, db, &sel, self.domain.trim(), &self.policies, &self.tx, l);
                    });
                    if ctx2.input(|i| i.viewport().close_requested()) { self.rs.open = false; }
                }
            });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.poll(ctx);
        if self.db.is_some() {
            self.explorer_ui(ctx);
        } else {
            egui::CentralPanel::default().show(ctx, |ui| self.select_ui(ui, ctx));
        }
    }
}

fn setup(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(b) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), egui::FontData::from_owned(b));
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) { f.insert(0, "segoe".into()); }
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::light();
    let grey = Color32::from_rgb(0xF0, 0xF0, 0xF0);
    v.panel_fill = grey;
    v.window_fill = grey;
    v.extreme_bg_color = Color32::WHITE;
    v.faint_bg_color = Color32::from_rgb(0xE8, 0xEE, 0xF7);
    v.selection.bg_fill = SEL;
    v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x78, 0xD7));
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xD0, 0xD0, 0xD0));
    let btn = Color32::from_rgb(0xE1, 0xE1, 0xE1);
    v.widgets.inactive.weak_bg_fill = btn;
    v.widgets.inactive.bg_fill = btn;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xAD, 0xAD, 0xAD));
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE5, 0xF1, 0xFB);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0xE5, 0xF1, 0xFB);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x78, 0xD7));
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0xCC, 0xE4, 0xF7);
    v.widgets.active.bg_fill = Color32::from_rgb(0xCC, 0xE4, 0xF7);
    v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x54, 0x99));
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
        w.rounding = egui::Rounding::ZERO;
    }
    v.window_rounding = egui::Rounding::ZERO;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 3.0);
        s.spacing.button_padding = vec2(10.0, 2.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(18.0));
        s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.0));
    });
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1360.0, 820.0]).with_title("Active Directory Backup Explorer"),
        ..Default::default()
    };
    eframe::run_native("Active Directory Backup Explorer", opts, Box::new(|cc| {
        setup(&cc.egui_ctx);
        Ok(Box::new(App::default()))
    }))
}
