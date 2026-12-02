//! In-memory model of an NTDS.dit: object tree, schema names, links, attributes.
use crate::ese::{le, le64, text, Col, Ese, Table};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct Obj {
    pub dnt: i32,
    pub pdnt: i32,
    pub name: String,
    pub rdn: u32,
    pub classes: Vec<u32>,
    pub deleted: bool,
    pub nc: i32,
}

pub struct GpLink {
    pub target: usize, // object index carrying the gPLink
    pub guid: String,  // lower case, no braces
    pub enabled: bool,
    pub enforced: bool,
    pub order: usize,
}

pub struct Db {
    dt: Table, // must drop before _ese
    _ese: Ese,
    att_cols: Vec<(u32, u32, u32, u32)>, // id, number, type, codepage
    pub objs: Vec<Obj>,
    pub idx: HashMap<i32, usize>,
    pub children: HashMap<i32, Vec<usize>>,
    pub tree_kids: HashMap<i32, Vec<usize>>,
    pub roots: Vec<usize>,
    pub heads: HashSet<i32>,
    class_names: HashMap<u32, String>,
    attr_names: HashMap<u32, String>,
    attr_syntax: HashMap<u32, u32>,
    link_names: HashMap<u32, String>,
    links: HashMap<i32, Vec<(u32, i32)>>,
    pub gpos: Vec<(usize, String)>, // object index, displayName
    pub gp_links: Vec<GpLink>,
    sds: HashMap<u64, Vec<u8>>,
    member_base: Option<u32>,
    rev_members: HashMap<i32, Vec<i32>>,
}
unsafe impl Send for Db {}

fn norm_sd(b: &[u8]) -> Option<Vec<u8>> {
    for k in 0..b.len().min(48) {
        if b.len() < k + 20 { break; }
        let s = &b[k..];
        if s[0] != 1 || s[1] != 0 || s[3] & 0x80 == 0 { continue; }
        let u = |o: usize| u32::from_le_bytes([s[o], s[o + 1], s[o + 2], s[o + 3]]) as usize;
        let (ow, gr, sa, da) = (u(4), u(8), u(12), u(16));
        if ow == 0 || ow + 8 > s.len() || (gr != 0 && gr + 8 > s.len())
            || (da != 0 && da + 8 > s.len()) || (sa != 0 && sa + 8 > s.len()) { continue; }
        let sid_end = |o: usize| if o == 0 { 0 } else { o + 8 + 4 * (s[o + 1] as usize) };
        let acl_end = |o: usize| if o == 0 { 0 } else { o + u16::from_le_bytes([s[o + 2], s[o + 3]]) as usize };
        let end = [sid_end(ow), sid_end(gr), acl_end(sa), acl_end(da), 20].into_iter().max().unwrap();
        if end > s.len() { continue; }
        let mut v = s[..end].to_vec();
        v[12..16].copy_from_slice(&[0, 0, 0, 0]); // drop SACL (needs special privilege)
        let c = u16::from_le_bytes([v[2], v[3]]) & !0x0010;
        v[2..4].copy_from_slice(&c.to_le_bytes());
        return Some(v);
    }
    None
}

fn parse_col(name: &str) -> Option<u32> {
    name.strip_prefix("ATT")?.get(1..)?.parse().ok()
}

pub fn rdn_prefix(t: u32) -> &'static str {
    match t { 3 => "CN", 11 => "OU", 1376281 => "DC", 10 => "O", 6 => "C", 7 => "L", 8 => "ST", _ => "RDN" }
}

fn fmt_time(secs: i64) -> String {
    let s = if secs > 10_000_000_000 { secs / 10_000_000 } else { secs };
    chrono::DateTime::from_timestamp(s - 11_644_473_600, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default()
}

fn hex(b: &[u8]) -> String {
    let n = b.len().min(48);
    let mut s: String = b[..n].iter().map(|x| format!("{x:02x}")).collect();
    if b.len() > n { s.push_str(&format!("... ({} bytes)", b.len())); }
    s
}

fn sid(b: &[u8]) -> String {
    if b.len() < 8 { return hex(b); }
    let n = b[1] as usize;
    let auth = b[2..8].iter().fold(0u64, |a, x| (a << 8) | *x as u64);
    let mut s = format!("S-{}-{}", b[0], auth);
    for i in 0..n {
        let o = 8 + i * 4;
        if o + 4 > b.len() { break; }
        let c = [b[o], b[o + 1], b[o + 2], b[o + 3]];
        // NTDS stores the last sub-authority (RID) big-endian
        let v = if i + 1 == n && n > 1 { u32::from_be_bytes(c) } else { u32::from_le_bytes(c) };
        s.push_str(&format!("-{v}"));
    }
    s
}

fn guid(b: &[u8]) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        b[8], b[9],
        b[10..16].iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

impl Db {
    pub fn load(dit: &Path, work: &Path, prog: &dyn Fn(String)) -> Result<Db, String> {
        prog("Opening database...".into());
        let ese = Ese::open(dit, work)?;
        let dt = Table::open(&ese, "datatable")?;
        let cols = dt.columns()?;
        let find = |n: &str| cols.iter().find(|c| c.name == n).map(|c| c.id);
        let mut by_num: HashMap<u32, (u32, u32, u32)> = HashMap::new();
        let mut att_cols = vec![];
        for c in &cols {
            if let Some(n) = parse_col(&c.name) {
                by_num.insert(n, (c.id, c.typ, c.cp));
                att_cols.push((c.id, n, c.typ, c.cp));
            }
        }
        let dnt_c = find("DNT_col").ok_or("DNT_col not found - not an NTDS database?")?;
        let pdnt_c = find("PDNT_col").ok_or("PDNT_col not found")?;
        let rdn_c = find("RDNtyp_col");
        let nc_c = find("NCDNT_col");
        let id_of = |n: u32| by_num.get(&n).map(|t| t.0);
        let name_c = by_num.get(&589825).copied();
        let u = |c: Option<u32>| c.and_then(|c| dt.get(c, 1)).map(|b| le(&b));
        let s = |n: u32| {
            by_num.get(&n).and_then(|&(id, _, cp)| dt.get(id, 1).map(|b| text(&b, cp)))
        };

        let mut gpl: Vec<(usize, String)> = vec![];
        let mut gpo_c: Vec<(usize, String)> = vec![];
        let mut objs: Vec<Obj> = vec![];
        let mut class_names = HashMap::new();
        let mut attr_names = HashMap::new();
        let mut attr_syntax = HashMap::new();
        let mut link_names = HashMap::new();

        let mut ok = dt.first();
        while ok {
            let dnt = u(Some(dnt_c)).unwrap_or(0) as i32;
            let pdnt = u(Some(pdnt_c)).unwrap_or(0) as i32;
            let name = name_c.and_then(|(id, _, cp)| dt.get(id, 1).map(|b| text(&b, cp))).unwrap_or_default();
            let rdn = u(rdn_c).unwrap_or(0);
            let nc = u(nc_c).map(|v| v as i32).unwrap_or(-1);
            let classes: Vec<u32> = id_of(0)
                .map(|id| dt.get_all(id).iter().map(|b| le(b)).collect())
                .unwrap_or_default();
            let deleted = u(id_of(131120)).map(|v| v != 0).unwrap_or(false);

            if classes.contains(&196622) {
                // attributeSchema
                let col = u(id_of(591540)).or(u(id_of(131102)));
                if let (Some(col), Some(n)) = (col, s(131532)) {
                    attr_names.insert(col, n.clone());
                    if let Some(sy) = u(id_of(131104)) { attr_syntax.insert(col, sy); }
                    if let Some(l) = u(id_of(131122)) {
                        if l > 0 && l % 2 == 0 { link_names.insert(l / 2, n); }
                    }
                }
            } else if classes.contains(&196621) {
                // classSchema
                if let (Some(g), Some(n)) = (u(id_of(131094)), s(131532)) { class_names.insert(g, n); }
            }
            if let Some(g) = s(590715) {
                if !g.trim().is_empty() { gpl.push((objs.len(), g)); }
            }
            if name.len() == 38 && name.starts_with('{') && name.ends_with('}') {
                gpo_c.push((objs.len(), s(131085).unwrap_or_default()));
            }
            objs.push(Obj { dnt, pdnt, name, rdn, classes, deleted, nc });
            if objs.len() % 5000 == 0 { prog(format!("Reading objects... {}", objs.len())); }
            ok = dt.next();
        }

        // link table (group members etc.)
        prog("Reading links...".into());
        let mut links: HashMap<i32, Vec<(u32, i32)>> = HashMap::new();
        if let Ok(lt) = Table::open(&ese, "link_table") {
            if let Ok(lc) = lt.columns() {
                let f = |n: &str| lc.iter().find(|c| c.name == n).map(|c| c.id);
                if let (Some(a), Some(b), Some(base)) = (f("link_DNT"), f("backlink_DNT"), f("link_base")) {
                    let mut ok = lt.first();
                    while ok {
                        let g = |c: u32| lt.get(c, 1).map(|x| le(&x));
                        if let (Some(s), Some(t), Some(bs)) = (g(a), g(b), g(base)) {
                            links.entry(s as i32).or_default().push((bs, t as i32));
                        }
                        ok = lt.next();
                    }
                }
            }
        }

        let mut sds: HashMap<u64, Vec<u8>> = HashMap::new();
        if let Ok(st) = Table::open(&ese, "sd_table") {
            if let Ok(sc) = st.columns() {
                let f = |n: &str| sc.iter().find(|c| c.name == n).map(|c| c.id);
                if let (Some(a), Some(b)) = (f("sd_id"), f("sd_value")) {
                    let mut ok = st.first();
                    while ok {
                        if let (Some(i), Some(v)) = (st.get(a, 1), st.get(b, 1)) { sds.insert(le64(&i), v); }
                        ok = st.next();
                    }
                }
            }
        }

        prog("Building tree...".into());
        let idx: HashMap<i32, usize> = objs.iter().enumerate().map(|(i, o)| (o.dnt, i)).collect();
        let mut children: HashMap<i32, Vec<usize>> = HashMap::new();
        let mut roots = vec![];
        let valid = |d: i32| idx.get(&d).map_or(false, |&i| {
            let o = &objs[i];
            o.dnt > 2 && o.rdn != 0 && !o.name.is_empty() && !o.classes.is_empty()
        });
        // naming context heads = targets of the nCName attribute of crossRef objects
        let mut heads: HashSet<i32> = HashSet::new();
        let ncname = attr_names.iter().find(|(_, n)| n.eq_ignore_ascii_case("nCName")).map(|(k, _)| *k);
        let xref = class_names.iter().find(|(_, n)| n.eq_ignore_ascii_case("crossRef")).map(|(k, _)| *k);
        if let (Some(nc), Some(xr)) = (ncname, xref) {
            if let Some(&(id, _, _)) = by_num.get(&nc) {
                for o in objs.iter().filter(|o| o.classes.contains(&xr)) {
                    if dt.seek_i32(o.dnt) {
                        if let Some(b) = dt.get(id, 1) {
                            if b.len() >= 4 {
                                let d = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                                if valid(d) { heads.insert(d); }
                            }
                        }
                    }
                }
            }
        }
        // classes that only occur at the root of a partition
        let cls_ids: Vec<u32> = class_names.iter()
            .filter(|(_, n)| ["domaindns", "configuration", "dmd"].contains(&n.to_lowercase().as_str()))
            .map(|(k, _)| *k).collect();
        for o in &objs {
            if valid(o.dnt) && o.classes.iter().any(|c| cls_ids.contains(c)) { heads.insert(o.dnt); }
        }
        if heads.is_empty() {
            heads = objs.iter().filter(|o| valid(o.dnt) && o.nc == o.dnt).map(|o| o.dnt).collect();
        }
        let use_nc = !heads.is_empty();
        for (i, o) in objs.iter().enumerate() {
            if o.dnt <= 2 || o.rdn == 0 || o.name.is_empty() { continue; }
            if use_nc && heads.contains(&o.dnt) { roots.push(i); continue; }
            let parent_ok = o.pdnt > 2 && idx.get(&o.pdnt).map_or(false, |&p| objs[p].rdn != 0);
            if parent_ok { children.entry(o.pdnt).or_default().push(i); } else if !use_nc { roots.push(i); }
        }
        let key = |i: &usize| objs[*i].name.to_lowercase();
        roots.sort_by_key(key);
        for v in children.values_mut() { v.sort_by_key(|i| objs[*i].name.to_lowercase()); }
        let tree_kids: HashMap<i32, Vec<usize>> = children
            .iter()
            .map(|(k, v)| (*k, v.iter().copied().filter(|&c| children.contains_key(&objs[c].dnt)).collect()))
            .collect();

        prog(format!("Done: {} objects", objs.len()));
        let member_base = link_names.iter().find(|(_, n)| n.as_str() == "member").map(|(b, _)| *b);
        let mut rev_members: HashMap<i32, Vec<i32>> = HashMap::new();
        if let Some(mb) = member_base {
            for (g, v) in &links {
                for (b, t) in v { if *b == mb { rev_members.entry(*t).or_default().push(*g); } }
            }
        }
        let mut db = Db { dt, _ese: ese, att_cols, objs, idx, children, tree_kids, roots,
                class_names, attr_names, attr_syntax, link_names, links,
                gpos: vec![], gp_links: vec![], sds, member_base, rev_members, heads };
        let mut gpos: Vec<(usize, String)> = gpo_c
            .into_iter()
            .filter(|(i, _)| db.class_of(*i).eq_ignore_ascii_case("groupPolicyContainer"))
            .collect();
        gpos.sort_by_key(|(i, n)| (if n.is_empty() { db.objs[*i].name.clone() } else { n.clone() }).to_lowercase());
        let mut gp_links = vec![];
        for (tgt, g) in &gpl {
            let segs: Vec<&str> = g.split('[').filter(|x| !x.trim().is_empty()).collect();
            let n = segs.len();
            for (k, seg) in segs.iter().enumerate() {
                let seg = seg.trim().trim_end_matches(']');
                let (path, opt) = seg.rsplit_once(';').unwrap_or((seg, "0"));
                let guid = path.split('{').nth(1).and_then(|x| x.split('}').next()).unwrap_or("").to_lowercase();
                let o: u32 = opt.trim().parse().unwrap_or(0);
                gp_links.push(GpLink { target: *tgt, guid, enabled: o & 1 == 0, enforced: o & 2 != 0, order: n - k });
            }
        }
        {
            let mut keyed: Vec<(usize, (u8, String))> = db.roots.iter()
                .map(|&i| (i, (db.part_rank(i), db.dn(db.objs[i].dnt).to_lowercase()))).collect();
            keyed.sort_by(|a, b| a.1.cmp(&b.1));
            db.roots = keyed.into_iter().map(|x| x.0).collect();
        }
        db.gpos = gpos;
        db.gp_links = gp_links;
        Ok(db)
    }

    pub fn part_rank(&self, i: usize) -> u8 {
        match self.partition(i) {
            Some("Domain partition") => 0,
            Some("Configuration partition") => 1,
            Some("Schema partition") => 2,
            Some("Domain DNS Zones partition") => 3,
            Some("Forest DNS Zones partition") => 4,
            _ => 5,
        }
    }

    pub fn description(&self, dnt: i32) -> String {
        if !self.dt.seek_i32(dnt) { return String::new(); }
        self.att_cols.iter().find(|c| c.1 == 13)
            .and_then(|&(id, _, _, cp)| self.dt.get(id, 1).map(|b| text(&b, cp)))
            .unwrap_or_default()
    }

    /// Self-relative security descriptor from sd_table (SACL removed).
    pub fn sd_of(&self, dnt: i32) -> Option<Vec<u8>> {
        if !self.dt.seek_i32(dnt) { return None; }
        let id = self.att_cols.iter().find(|c| c.1 == 131353)?.0;
        let raw = self.dt.get(id, 1)?;
        norm_sd(self.sds.get(&le64(&raw))?)
    }

    pub fn members(&self, dnt: i32) -> Vec<i32> {
        self.links.get(&dnt)
            .map(|v| v.iter().filter(|(b, _)| Some(*b) == self.member_base).map(|(_, t)| *t).collect())
            .unwrap_or_default()
    }

    pub fn groups_of(&self, dnt: i32) -> Vec<i32> {
        self.rev_members.get(&dnt).cloned().unwrap_or_default()
    }

    /// Attribute values converted to LDAP wire format (for restore).
    pub fn ldap_attrs(&self, dnt: i32) -> Vec<(String, Vec<Vec<u8>>)> {
        let mut out = vec![];
        if !self.dt.seek_i32(dnt) { return out; }
        for &(id, num, typ, cp) in &self.att_cols {
            let Some(name) = self.attr_names.get(&num).cloned() else { continue };
            let syn = self.attr_syntax.get(&num).copied().unwrap_or(0);
            if num == 0 || matches!(syn, 0x80011 | 0x8000F | 0x80007 | 0x80002) { continue; }
            let mut vals: Vec<Vec<u8>> = vec![];
            for b in self.dt.get_all(id) {
                let v: Option<Vec<u8>> = match typ {
                    4 | 14 if b.len() == 4 => {
                        let x = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        match syn {
                            0x80001 => { let d = self.dn(x); if d.is_empty() { None } else { Some(d.into_bytes()) } }
                            0x80008 => Some((if x != 0 { "TRUE" } else { "FALSE" }).as_bytes().to_vec()),
                            _ => Some(x.to_string().into_bytes()),
                        }
                    }
                    5 | 15 if b.len() == 8 => {
                        let x = i64::from_le_bytes(b[..8].try_into().unwrap());
                        if syn == 0x8000B {
                            let s = if x > 10_000_000_000 { x / 10_000_000 } else { x };
                            chrono::DateTime::from_timestamp(s - 11_644_473_600, 0)
                                .map(|d| d.format("%Y%m%d%H%M%S.0Z").to_string().into_bytes())
                        } else { Some(x.to_string().into_bytes()) }
                    }
                    10 | 12 => Some(text(&b, cp).into_bytes()),
                    _ => Some(b),
                };
                if let Some(v) = v { vals.push(v); }
            }
            if !vals.is_empty() { out.push((name, vals)); }
        }
        out
    }

    pub fn gpo_links(&self, guid: &str) -> Vec<&GpLink> {
        let g = guid.trim_matches(|c| c == '{' || c == '}').to_lowercase();
        self.gp_links.iter().filter(|l| l.guid == g).collect()
    }

    pub fn dn(&self, dnt: i32) -> String {
        let mut parts = vec![];
        let mut cur = dnt;
        for _ in 0..64 {
            let Some(&i) = self.idx.get(&cur) else { break };
            let o = &self.objs[i];
            if o.rdn == 0 || o.name.is_empty() { break; }
            parts.push(format!("{}={}", rdn_prefix(o.rdn), o.name));
            cur = o.pdnt;
        }
        parts.join(",")
    }

    pub fn is_nc_head(&self, i: usize) -> bool {
        self.heads.contains(&self.objs[i].dnt)
    }

    /// Kind of partition if object `i` is a naming context head.
    pub fn partition(&self, i: usize) -> Option<&'static str> {
        if !self.is_nc_head(i) { return None; }
        let o = &self.objs[i];
        let n = o.name.to_lowercase();
        Some(match n.as_str() {
            "configuration" => "Configuration partition",
            "schema" => "Schema partition",
            "domaindnszones" => "Domain DNS Zones partition",
            "forestdnszones" => "Forest DNS Zones partition",
            _ if self.class_of(i).eq_ignore_ascii_case("domainDNS") => "Domain partition",
            _ => "Application partition",
        })
    }

    pub fn icon(&self, i: usize) -> &'static str {
        match self.class_of(i).to_lowercase().as_str() {
            "organizationalunit" => "📁",
            "container" => "📂",
            "domaindns" | "dnszone" => "🌐",
            "user" | "inetorgperson" => "👤",
            "group" => "👥",
            "computer" => "💻",
            "grouppolicycontainer" => "📜",
            "server" | "ntdsdsa" => "🖥",
            "printqueue" => "🖨",
            "site" | "subnet" | "sitelink" | "nTDSConnection" => "🔗",
            "dnsnode" => "🔗",
            "classschema" | "attributeschema" => "⚙",
            "contact" => "📇",
            _ => "📄",
        }
    }

    pub fn label(&self, i: usize) -> String {
        let o = &self.objs[i];
        format!("{}={}{}", rdn_prefix(o.rdn), o.name, if o.deleted { " (deleted)" } else { "" })
    }

    /// Name without the RDN type prefix (like ADUC shows it).
    pub fn label_plain(&self, i: usize) -> String {
        let o = &self.objs[i];
        format!("{}{}", o.name, if o.deleted { " (deleted)" } else { "" })
    }

    pub fn class_of(&self, i: usize) -> String {
        let c = &self.objs[i].classes;
        let pick = if c.first() == Some(&65536) { c.last() } else { c.first() };
        pick.map(|v| self.oid_name(*v)).unwrap_or_default()
    }

    fn oid_name(&self, v: u32) -> String {
        self.class_names.get(&v).or_else(|| self.attr_names.get(&v)).cloned().unwrap_or_else(|| v.to_string())
    }

    fn fmt(&self, num: u32, name: &str, typ: u32, cp: u32, b: &[u8]) -> String {
        let syn = self.attr_syntax.get(&num).copied().unwrap_or(0);
        match typ {
            4 | 14 if b.len() == 4 => {
                let v = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if num == 0 { return self.oid_name(v as u32); }
                match syn {
                    0x80001 => {
                        let d = self.dn(v);
                        if d.is_empty() { format!("<DNT {v}>") } else { d }
                    }
                    0x80002 => self.oid_name(v as u32),
                    0x80008 => (if v != 0 { "TRUE" } else { "FALSE" }).into(),
                    _ => v.to_string(),
                }
            }
            5 | 15 if b.len() == 8 => {
                let v = i64::from_le_bytes(b.try_into().unwrap());
                if syn == 0x8000B { fmt_time(v) }
                else if v > 100_000_000_000_000_000 && v < 250_000_000_000_000_000 {
                    format!("{v}  ({})", fmt_time(v))
                } else { v.to_string() }
            }
            10 | 12 => text(b, cp),
            _ => {
                if syn == 0x80011 || name == "objectSid" { sid(b) }
                else if b.len() == 16 && name.to_lowercase().ends_with("guid") { guid(b) }
                else { hex(b) }
            }
        }
    }

    /// All attributes (datatable columns + link table) of one object.
    pub fn attributes(&mut self, dnt: i32) -> Vec<(String, String)> {
        let mut out = vec![("distinguishedName".to_string(), self.dn(dnt))];
        if self.dt.seek_i32(dnt) {
            for &(id, num, typ, cp) in &self.att_cols {
                if num == 49 { continue; } // distinguishedName: shown computed instead
                let name = self.attr_names.get(&num).cloned().unwrap_or_else(|| format!("(unknown {num})"));
                for v in self.dt.get_all(id) {
                    out.push((name.clone(), self.fmt(num, &name, typ, cp, &v)));
                }
            }
        }
        if let Some(l) = self.links.get(&dnt) {
            for (base, t) in l {
                let name = self.link_names.get(base).cloned().unwrap_or_else(|| format!("(link {base})"));
                let d = self.dn(*t);
                out.push((name, if d.is_empty() { format!("<DNT {t}>") } else { d }));
            }
        }
        out.sort_by_key(|(n, _)| n.to_lowercase());
        out
    }
}

#[allow(dead_code)]
fn _unused(_: &Col) {}
