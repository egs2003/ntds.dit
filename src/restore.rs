//! Restore: re-create objects from the backup in the live AD via wldap32.
use crate::db::{rdn_prefix, Db};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

pub struct Item {
    pub dn: String,
    pub class: String,
    pub attrs: Vec<(String, Vec<Vec<u8>>)>,
    pub uac: Option<u32>,
    pub members: Vec<String>,
    pub member_of: Vec<String>,
    pub gpo: Option<String>,
    pub sd: Option<Vec<u8>>,
    dnt: i32,
}

pub struct Opts {
    pub password: Option<String>,
    pub sysvol_src: Option<PathBuf>,
    pub domain: String,
    pub dry_run: bool,
}

const DENY: &[&str] = &[
    "objectguid", "objectsid", "whencreated", "whenchanged", "usncreated", "usnchanged",
    "instancetype", "distinguishedname", "name", "dscorepropagationdata", "ntsecuritydescriptor",
    "samaccounttype", "systemflags", "iscriticalsystemobject", "primarygroupid", "pwdlastset",
    "lastlogon", "lastlogontimestamp", "lastlogoff", "badpwdcount", "badpasswordtime",
    "logoncount", "lockouttime", "memberof", "unicodepwd", "dbcspwd", "ntpwdhistory",
    "lmpwdhistory", "supplementalcredentials", "objectcategory", "sidhistory", "admincount",
    "replpropertymetadata", "usnsource", "isdeleted", "isrecycled", "lastknownparent",
    "msds-lastknownrdn", "msds-keyversionnumber", "ridsetreferences", "objectclass",
    "msds-secondarykrbtgtnumber",
];

fn denied(name: &str, rdn_attr: &str) -> bool {
    let n = name.to_lowercase();
    DENY.contains(&n.as_str())
        || n == rdn_attr
        || n.starts_with("msds-last")
        || n.starts_with("msds-failed")
        || n.starts_with("msds-user-account-control-computed")
}

pub fn esc_rdn(s: &str) -> String {
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=' => { o.push('\\'); o.push(c); }
            '#' | ' ' if i == 0 => { o.push('\\'); o.push(c); }
            _ => o.push(c),
        }
    }
    if o.ends_with(' ') && !o.ends_with("\\ ") { o.pop(); o.push_str("\\ "); }
    o
}

fn depth(db: &Db, mut i: usize) -> usize {
    let mut d = 0;
    while d < 64 {
        match db.idx.get(&db.objs[i].pdnt) { Some(&p) if p != i => { i = p; d += 1; } _ => break }
    }
    d
}

fn add_node(db: &Db, i: usize, with_children: bool, seen: &mut HashSet<i32>, order: &mut Vec<usize>) {
    let o = &db.objs[i];
    if !seen.insert(o.dnt) { return; }
    if o.dnt > 2 && o.rdn != 0 && !o.name.is_empty() && !o.deleted && !db.is_nc_head(i) {
        order.push(i);
    }
    let gpo = db.class_of(i).eq_ignore_ascii_case("groupPolicyContainer");
    if with_children || gpo {
        if let Some(c) = db.children.get(&o.dnt) {
            for &ci in c { add_node(db, ci, with_children || gpo, seen, order); }
        }
    }
}

pub fn build_plan(db: &Db, sel: &[i32], target: Option<&str>, children: bool, memberships: bool, acls: bool) -> Vec<Item> {
    let selset: HashSet<i32> = sel.iter().copied().collect();
    let mut order = vec![];
    let mut seen = HashSet::new();
    for d in sel {
        if let Some(&i) = db.idx.get(d) { add_node(db, i, children, &mut seen, &mut order); }
    }
    order.sort_by_key(|&i| depth(db, i));

    let mut map: HashMap<i32, String> = HashMap::new();
    let mut items = vec![];
    for &i in &order {
        let o = &db.objs[i];
        let t = match rdn_prefix(o.rdn) { "RDN" => "CN", x => x };
        let rdn = format!("{}={}", t, esc_rdn(&o.name));
        let parent = map
            .get(&o.pdnt)
            .cloned()
            .or_else(|| if selset.contains(&o.dnt) { target.map(|x| x.to_string()) } else { None })
            .unwrap_or_else(|| db.dn(o.pdnt));
        let dn = format!("{rdn},{parent}");
        map.insert(o.dnt, dn.clone());

        let class = db.class_of(i);
        let mut attrs = db.ldap_attrs(o.dnt);
        let rdn_attr = t.to_lowercase();
        attrs.retain(|(n, _)| !denied(n, &rdn_attr));
        let mut uac = None;
        if let Some(p) = attrs.iter().position(|(n, _)| n.eq_ignore_ascii_case("userAccountControl")) {
            let (_, v) = attrs.remove(p);
            uac = v.first().and_then(|b| String::from_utf8_lossy(b).parse::<u32>().ok());
        }
        let gpo = if class.eq_ignore_ascii_case("groupPolicyContainer") { Some(o.name.clone()) } else { None };
        let sd = if acls { db.sd_of(o.dnt) } else { None };
        items.push(Item { dn, class, attrs, uac, members: vec![], member_of: vec![], gpo, sd, dnt: o.dnt });
    }
    let name_of = |d: i32| map.get(&d).cloned().unwrap_or_else(|| db.dn(d));
    for it in items.iter_mut() {
        it.members = db.members(it.dnt).into_iter().map(&name_of).filter(|s| !s.is_empty()).collect();
        if memberships {
            it.member_of = db.groups_of(it.dnt).into_iter().map(&name_of).filter(|s| !s.is_empty()).collect();
        }
    }
    items
}

// ---------------------------------------------------------------- wldap32
#[repr(C)]
struct BerVal { len: u32, val: *mut u8 }
#[repr(C)]
struct LdapMod { op: u32, typ: *mut u16, vals: *mut *mut BerVal }

#[link(name = "wldap32")]
extern "C" {
    fn ldap_initW(host: *const u16, port: u32) -> *mut c_void;
    fn ldap_set_optionW(ld: *mut c_void, opt: i32, val: *const c_void) -> u32;
    fn ldap_connect(ld: *mut c_void, timeout: *const c_void) -> u32;
    fn ldap_bind_sW(ld: *mut c_void, dn: *const u16, cred: *const u16, method: u32) -> u32;
    fn ldap_add_sW(ld: *mut c_void, dn: *const u16, attrs: *mut *mut LdapMod) -> u32;
    fn ldap_modify_sW(ld: *mut c_void, dn: *const u16, mods: *mut *mut LdapMod) -> u32;
    fn ldap_search_sW(ld: *mut c_void, base: *const u16, scope: u32, filter: *const u16,
        attrs: *mut *mut u16, attrsonly: u32, res: *mut *mut c_void) -> u32;
    fn ldap_msgfree(res: *mut c_void) -> u32;
    fn ldap_unbind(ld: *mut c_void) -> u32;
    fn ldap_err2stringW(err: u32) -> *mut u16;
}

fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() }

fn err(rc: u32) -> String {
    unsafe {
        let p = ldap_err2stringW(rc);
        if p.is_null() { return format!("LDAP error {rc}"); }
        let mut n = 0;
        while *p.add(n) != 0 { n += 1; }
        format!("{} ({rc})", String::from_utf16_lossy(std::slice::from_raw_parts(p, n)))
    }
}

type Mod = (u32, String, Vec<Vec<u8>>); // op, attribute, values

fn call_mods(mods: &[Mod], f: &mut dyn FnMut(*mut *mut LdapMod) -> u32) -> u32 {
    let names: Vec<Vec<u16>> = mods.iter().map(|m| w(&m.1)).collect();
    let mut bv: Vec<Vec<BerVal>> = mods
        .iter()
        .map(|m| m.2.iter().map(|v| BerVal { len: v.len() as u32, val: v.as_ptr() as *mut u8 }).collect())
        .collect();
    let mut bp: Vec<Vec<*mut BerVal>> = bv
        .iter_mut()
        .map(|b| {
            let mut p: Vec<*mut BerVal> = b.iter_mut().map(|x| x as *mut BerVal).collect();
            p.push(null_mut());
            p
        })
        .collect();
    let mut lm: Vec<LdapMod> = mods
        .iter()
        .enumerate()
        .map(|(i, m)| LdapMod { op: m.0 | 0x80, typ: names[i].as_ptr() as *mut u16, vals: bp[i].as_mut_ptr() })
        .collect();
    let mut lp: Vec<*mut LdapMod> = lm.iter_mut().map(|x| x as *mut LdapMod).collect();
    lp.push(null_mut());
    f(lp.as_mut_ptr())
}

struct Ldap(*mut c_void);

impl Ldap {
    fn connect(server: &str) -> Result<Ldap, String> {
        unsafe {
            let ld = ldap_initW(w(server).as_ptr(), 389);
            if ld.is_null() { return Err("ldap_init failed".into()); }
            let ver: u32 = 3;
            ldap_set_optionW(ld, 0x11, &ver as *const u32 as *const c_void);
            let rc = ldap_connect(ld, null());
            if rc != 0 { return Err(format!("connect: {}", err(rc))); }
            ldap_set_optionW(ld, 0x95, 1 as *const c_void); // sign
            ldap_set_optionW(ld, 0x96, 1 as *const c_void); // encrypt
            let rc = ldap_bind_sW(ld, null(), null(), 0x0486); // negotiate, current user
            if rc != 0 { return Err(format!("bind: {}", err(rc))); }
            Ok(Ldap(ld))
        }
    }

    fn exists(&self, dn: &str) -> bool {
        unsafe {
            let mut res: *mut c_void = null_mut();
            let rc = ldap_search_sW(self.0, w(dn).as_ptr(), 0, w("(objectClass=*)").as_ptr(), null_mut(), 0, &mut res);
            if !res.is_null() { ldap_msgfree(res); }
            rc == 0
        }
    }

    fn add(&self, dn: &str, mods: &[Mod]) -> Result<(), String> {
        let d = w(dn);
        let rc = call_mods(mods, &mut |p| unsafe { ldap_add_sW(self.0, d.as_ptr(), p) });
        if rc == 0 { Ok(()) } else { Err(err(rc)) }
    }

    fn modify(&self, dn: &str, op: u32, attr: &str, vals: Vec<Vec<u8>>) -> Result<(), String> {
        let d = w(dn);
        let mods = vec![(op, attr.to_string(), vals)];
        let rc = call_mods(&mods, &mut |p| unsafe { ldap_modify_sW(self.0, d.as_ptr(), p) });
        if rc == 0 { Ok(()) } else { Err(err(rc)) }
    }
}

impl Drop for Ldap {
    fn drop(&mut self) { unsafe { ldap_unbind(self.0); } }
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(dst)?;
    let mut n = 0;
    for e in std::fs::read_dir(src)?.flatten() {
        let p = e.path();
        let t = dst.join(e.file_name());
        if p.is_dir() { n += copy_dir(&p, &t)?; } else if !t.exists() { std::fs::copy(&p, &t)?; n += 1; } // never overwrite
    }
    Ok(n)
}

pub fn execute(items: Vec<Item>, opts: Opts, log: &dyn Fn(String)) {
    let server = match crate::backup::find_pdc(&opts.domain) {
        Ok(s) => s,
        Err(e) => { log(format!("ERROR: cannot find PDC: {e}")); return; }
    };
    let ld = match Ldap::connect(&server) {
        Ok(l) => l,
        Err(e) => { log(format!("ERROR: {e}")); return; }
    };
    log(format!("Connected to {server}"));
    let (mut ok, mut skipped, mut failed) = (0, 0, 0);
    for it in &items {
        if ld.exists(&it.dn) {
            log(format!("SKIP (exists): {}", it.dn));
            skipped += 1;
            continue;
        }
        if opts.dry_run {
            log(format!("WOULD CREATE: {}  [{} attributes{}{}]", it.dn, it.attrs.len(),
                if it.sd.is_some() { ", ACL" } else { "" },
                if it.members.is_empty() { String::new() } else { format!(", {} members", it.members.len()) }));
            ok += 1;
            continue;
        }
        let is_user = it.class.eq_ignore_ascii_case("user") || it.class.eq_ignore_ascii_case("inetOrgPerson");
        let mut mods: Vec<Mod> = vec![(0, "objectClass".into(), vec![it.class.clone().into_bytes()])];
        for (n, v) in &it.attrs { mods.push((0, n.clone(), v.clone())); }
        match (is_user, it.uac) {
            (true, u) => mods.push((0, "userAccountControl".into(), vec![(u.unwrap_or(512) | 2).to_string().into_bytes()])),
            (false, Some(u)) => mods.push((0, "userAccountControl".into(), vec![u.to_string().into_bytes()])),
            _ => {}
        }
        if let Some(sd) = &it.sd { mods.push((0, "nTSecurityDescriptor".into(), vec![sd.clone()])); }
        let mut res = ld.add(&it.dn, &mods);
        let sd_err = if it.sd.is_some() { res.as_ref().err().cloned() } else { None };
        if let Some(e1) = sd_err {
            mods.pop();
            res = ld.add(&it.dn, &mods);
            if res.is_ok() { log(format!("  WARN: ACL not applied ({e1}) - default permissions used")); }
        }
        if let Err(e) = res {
            log(format!("FAIL: {} -> {e}", it.dn));
            failed += 1;
            continue;
        }
        ok += 1;
        log(format!("OK: {}", it.dn));

        if is_user {
            match &opts.password {
                Some(p) => {
                    let q = format!("\"{p}\"");
                    let bytes: Vec<u8> = q.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                    match ld.modify(&it.dn, 2, "unicodePwd", vec![bytes]) {
                        Ok(()) => {
                            let u = it.uac.unwrap_or(512);
                            if let Err(e) = ld.modify(&it.dn, 2, "userAccountControl", vec![u.to_string().into_bytes()]) {
                                log(format!("  WARN: could not enable account: {e}"));
                            }
                        }
                        Err(e) => log(format!("  WARN: password not set, account stays disabled: {e}")),
                    }
                }
                None => log("  note: account created disabled (no password given)".into()),
            }
        }
        let mut mfail = 0;
        for m in &it.members {
            if ld.modify(&it.dn, 0, "member", vec![m.clone().into_bytes()]).is_err() { mfail += 1; }
        }
        if !it.members.is_empty() {
            log(format!("  members: {} added, {} failed", it.members.len() - mfail, mfail));
        }
        for g in &it.member_of {
            if !ld.exists(g) { log(format!("  group not found, skipped: {g}")); continue; }
            match ld.modify(g, 0, "member", vec![it.dn.clone().into_bytes()]) {
                Ok(()) => log(format!("  added to group {g}")),
                Err(e) => log(format!("  group {g}: {e}")),
            }
        }
        if let (Some(guid), Some(src)) = (&it.gpo, &opts.sysvol_src) {
            let s = src.join(guid);
            let d = PathBuf::from(format!(r"\\{}\SYSVOL\{}\Policies\{}", server, opts.domain, guid));
            if s.is_dir() {
                match copy_dir(&s, &d) {
                    Ok(n) => log(format!("  SYSVOL: {n} file(s) copied to {}", d.display())),
                    Err(e) => log(format!("  SYSVOL copy failed: {e}")),
                }
            } else {
                log(format!("  SYSVOL folder not in backup: {guid}"));
            }
        }
    }
    if opts.dry_run {
        log(format!("Preview finished: {ok} would be created, {skipped} already exist (skipped). Nothing was changed."));
    } else {
        log(format!("Finished: {ok} created, {skipped} skipped, {failed} failed"));
    }
}
