//! Small hand-drawn, coloured icons (16x16) in the style of the Windows MMC consoles.
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Folder, Ou, Domain, Partition, User, Group, Computer, Gpo, Page, Dns }

pub fn kind_of(class: &str) -> Kind {
    match class.to_lowercase().as_str() {
        "organizationalunit" => Kind::Ou,
        "container" | "builtindomain" | "lostandfound" => Kind::Folder,
        "domaindns" => Kind::Domain,
        "user" | "inetorgperson" | "contact" => Kind::User,
        "group" => Kind::Group,
        "computer" => Kind::Computer,
        "grouppolicycontainer" => Kind::Gpo,
        "dnszone" | "dnsnode" => Kind::Dns,
        "configuration" | "dmd" => Kind::Partition,
        _ => Kind::Page,
    }
}

fn c(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }

pub fn arrow(p: &Painter, at: Pos2, open: bool) {
    let col = c(0x6A, 0x6A, 0x6A);
    let pts = if open {
        vec![Pos2::new(at.x - 3.5, at.y - 2.0), Pos2::new(at.x + 3.5, at.y - 2.0), Pos2::new(at.x, at.y + 3.0)]
    } else {
        vec![Pos2::new(at.x - 2.0, at.y - 4.0), Pos2::new(at.x - 2.0, at.y + 4.0), Pos2::new(at.x + 3.0, at.y)]
    };
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

pub fn paint(p: &Painter, r: Rect, k: Kind) {
    let at = |x: f32, y: f32| Pos2::new(r.min.x + x, r.min.y + y);
    let rc = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let line = Stroke::new(1.0, c(0x9A, 0x7A, 0x1E));
    match k {
        Kind::Folder | Kind::Ou => {
            p.rect_filled(rc(1.0, 2.0, 7.0, 5.0), 1.0, c(0xE2, 0xB3, 0x3D));
            p.rect_filled(rc(1.0, 4.0, 15.0, 14.0), 1.0, c(0xF8, 0xD9, 0x6E));
            p.rect_stroke(rc(1.0, 4.0, 15.0, 14.0), 1.0, line);
            if k == Kind::Ou {
                p.rect_filled(rc(8.0, 8.0, 14.0, 13.5), 1.0, c(0x2B, 0x6C, 0xB8));
                p.rect_filled(rc(9.5, 9.5, 12.5, 11.5), 0.0, Color32::WHITE);
            }
        }
        Kind::Domain | Kind::Dns => {
            let col = if k == Kind::Domain { c(0x2F, 0x7F, 0xD0) } else { c(0x3E, 0x9A, 0x4A) };
            p.circle_filled(at(8.0, 8.0), 7.0, col);
            let w = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 190));
            p.line_segment([at(1.5, 8.0), at(14.5, 8.0)], w);
            p.line_segment([at(8.0, 1.5), at(8.0, 14.5)], w);
            p.line_segment([at(3.0, 4.5), at(13.0, 4.5)], w);
            p.line_segment([at(3.0, 11.5), at(13.0, 11.5)], w);
        }
        Kind::Partition => {
            p.rect_filled(rc(3.0, 4.0, 13.0, 13.0), 2.0, c(0x4F, 0x86, 0xC6));
            p.rect_filled(rc(3.0, 2.5, 13.0, 6.5), 2.0, c(0x8F, 0xBB, 0xE8));
            p.line_segment([at(3.0, 8.5), at(13.0, 8.5)], Stroke::new(1.0, c(0x2E, 0x5E, 0x96)));
            p.line_segment([at(3.0, 11.0), at(13.0, 11.0)], Stroke::new(1.0, c(0x2E, 0x5E, 0x96)));
        }
        Kind::User | Kind::Group => {
            let body = |dx: f32, col: Color32| {
                p.circle_filled(at(8.0 + dx, 5.0), 3.0, col);
                p.rect_filled(rc(3.5 + dx, 9.0, 12.5 + dx, 15.0), 4.0, col);
            };
            if k == Kind::Group {
                body(-2.5, c(0x8A, 0xA8, 0xCC));
                body(2.5, c(0x3F, 0x6F, 0xB0));
            } else {
                body(0.0, c(0x3F, 0x6F, 0xB0));
            }
        }
        Kind::Computer => {
            p.rect_filled(rc(1.5, 2.0, 14.5, 10.5), 1.0, c(0x70, 0x76, 0x80));
            p.rect_filled(rc(3.0, 3.5, 13.0, 9.0), 0.0, c(0x9C, 0xCB, 0xF2));
            p.rect_filled(rc(6.5, 10.5, 9.5, 12.5), 0.0, c(0x70, 0x76, 0x80));
            p.rect_filled(rc(4.0, 12.5, 12.0, 14.0), 1.0, c(0x90, 0x96, 0xA0));
        }
        Kind::Gpo => {
            p.rect_filled(rc(3.0, 1.5, 13.0, 14.5), 1.0, Color32::WHITE);
            p.rect_stroke(rc(3.0, 1.5, 13.0, 14.5), 1.0, Stroke::new(1.0, c(0x80, 0x80, 0x80)));
            for y in [4.5f32, 7.0, 9.5] {
                p.line_segment([at(5.0, y), at(11.0, y)], Stroke::new(1.0, c(0x9A, 0xB4, 0xD6)));
            }
            p.circle_filled(at(11.0, 12.0), 3.0, c(0xE8, 0xB2, 0x2A));
        }
        Kind::Page => {
            p.rect_filled(rc(3.0, 1.5, 13.0, 14.5), 1.0, Color32::WHITE);
            p.rect_stroke(rc(3.0, 1.5, 13.0, 14.5), 1.0, Stroke::new(1.0, c(0x80, 0x80, 0x80)));
            p.line_segment([at(5.0, 5.0), at(11.0, 5.0)], Stroke::new(1.0, c(0xB0, 0xB0, 0xB0)));
            p.line_segment([at(5.0, 8.0), at(11.0, 8.0)], Stroke::new(1.0, c(0xB0, 0xB0, 0xB0)));
        }
    }
}
