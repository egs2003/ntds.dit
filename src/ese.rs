//! Thin wrapper over the Windows built-in ESE engine (esent.dll).
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

#[repr(C)]
struct RetInfo { cb: u32, ib: u32, itag: u32, next: u32 }

#[repr(C)]
#[derive(Default)]
struct ColList { cb: u32, tableid: usize, c_record: u32, ids: [u32; 14] }

#[link(name = "esent")]
extern "system" {
    fn JetCreateInstanceW(inst: *mut usize, name: *const u16) -> i32;
    fn JetSetSystemParameterW(inst: *mut usize, ses: usize, id: u32, l: usize, s: *const u16) -> i32;
    fn JetInit(inst: *mut usize) -> i32;
    fn JetTerm(inst: usize) -> i32;
    fn JetBeginSessionW(inst: usize, ses: *mut usize, user: *const u16, pwd: *const u16) -> i32;
    fn JetAttachDatabaseW(ses: usize, file: *const u16, grbit: u32) -> i32;
    fn JetOpenDatabaseW(ses: usize, file: *const u16, conn: *const u16, dbid: *mut u32, grbit: u32) -> i32;
    fn JetOpenTableW(ses: usize, dbid: u32, name: *const u16, p: *const c_void, cb: u32, grbit: u32, tid: *mut usize) -> i32;
    fn JetCloseTable(ses: usize, tid: usize) -> i32;
    fn JetGetTableColumnInfoW(ses: usize, tid: usize, col: *const u16, res: *mut c_void, cb: u32, level: u32) -> i32;
    fn JetMove(ses: usize, tid: usize, crow: i32, grbit: u32) -> i32;
    fn JetRetrieveColumn(ses: usize, tid: usize, col: u32, data: *mut c_void, cb: u32, actual: *mut u32, grbit: u32, ri: *mut RetInfo) -> i32;
    fn JetMakeKey(ses: usize, tid: usize, data: *const c_void, cb: u32, grbit: u32) -> i32;
    fn JetSeek(ses: usize, tid: usize, grbit: u32) -> i32;
}

fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() }

fn hint(rc: i32) -> &'static str {
    match rc {
        -1030 => "(engine already initialized)",
        -550 => "(database not cleanly shut down)",
        -1811 => "(file not found)",
        -1032 => "(access denied)",
        -1213 => "(page size mismatch)",
        -1206 | -1018 => "(database corrupted)",
        _ => "",
    }
}

fn chk(rc: i32, what: &str) -> Result<(), String> {
    if rc < 0 { Err(format!("{what}: ESE error {rc} {}", hint(rc))) } else { Ok(()) }
}

pub fn le(b: &[u8]) -> u32 {
    let mut a = [0u8; 4];
    for (i, x) in b.iter().take(4).enumerate() { a[i] = *x; }
    u32::from_le_bytes(a)
}

pub fn le64(b: &[u8]) -> u64 {
    let mut a = [0u8; 8];
    for (i, x) in b.iter().take(8).enumerate() { a[i] = *x; }
    u64::from_le_bytes(a)
}

pub fn utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u)
}

pub fn text(b: &[u8], cp: u32) -> String {
    if cp == 1200 { utf16(b) } else { String::from_utf8_lossy(b).into_owned() }
}

/// Page size from the ESE file header (offset 236).
fn page_size(p: &Path) -> Option<u32> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    f.seek(SeekFrom::Start(236)).ok()?;
    let mut b = [0u8; 4];
    f.read_exact(&mut b).ok()?;
    let v = u32::from_le_bytes(b);
    if v.is_power_of_two() && (2048..=32768).contains(&v) { Some(v) } else { None }
}

pub struct Ese { inst: usize, ses: usize, dbid: u32 }
pub struct Table { ses: usize, tid: usize }
pub struct Col { pub id: u32, pub name: String, pub typ: u32, pub cp: u32 }

fn param(inst: &mut usize, id: u32, n: usize, s: Option<&str>) -> Result<(), String> {
    let ws = s.map(w);
    let p = ws.as_ref().map_or(null(), |v| v.as_ptr());
    chk(unsafe { JetSetSystemParameterW(inst as *mut usize, 0, id, n, p) }, &format!("JetSetSystemParameter(param {id})"))
}

impl Ese {
    pub fn open(dit: &Path, work: &Path) -> Result<Ese, String> {
        let mut wd = work.to_string_lossy().to_string();
        if !wd.ends_with('\\') { wd.push('\\'); }
        // page size is a process-wide setting: must be set before any instance exists
        let psize = page_size(dit).unwrap_or(8192);
        let rc = unsafe { JetSetSystemParameterW(null_mut(), 0, 64, psize as usize, null()) };
        if rc < 0 && rc != -1030 { chk(rc, &format!("JetSetSystemParameter(page size {psize})"))?; }
        let mut inst = 0usize;
        chk(unsafe { JetCreateInstanceW(&mut inst, w("adexplorer").as_ptr()) }, "JetCreateInstance")?;
        let r = (|| -> Result<Ese, String> {
            param(&mut inst, 0, 0, Some(&wd))?; // system path
            param(&mut inst, 1, 0, Some(&wd))?; // temp path
            param(&mut inst, 2, 0, Some(&wd))?; // log path
            param(&mut inst, 3, 0, Some("edb"))?; // base name
            param(&mut inst, 17, 1, None)?; // circular log
            param(&mut inst, 34, 0, Some("off"))?; // recovery off
            chk(unsafe { JetInit(&mut inst) }, &format!("JetInit (page size {psize})"))?;
            let mut ses = 0usize;
            chk(unsafe { JetBeginSessionW(inst, &mut ses, null(), null()) }, "JetBeginSession")?;
            let f = w(&dit.to_string_lossy());
            chk(unsafe { JetAttachDatabaseW(ses, f.as_ptr(), 1) }, &format!("JetAttachDatabase (page size {psize})"))?;
            let mut dbid = 0u32;
            chk(unsafe { JetOpenDatabaseW(ses, f.as_ptr(), null(), &mut dbid, 1) }, "JetOpenDatabase")?;
            Ok(Ese { inst, ses, dbid })
        })();
        if r.is_err() { unsafe { JetTerm(inst); } }
        r
    }
}

impl Drop for Ese {
    fn drop(&mut self) { unsafe { JetTerm(self.inst); } }
}

impl Drop for Table {
    fn drop(&mut self) { unsafe { JetCloseTable(self.ses, self.tid); } }
}

impl Table {
    pub fn open(e: &Ese, name: &str) -> Result<Table, String> {
        let mut tid = 0usize;
        chk(unsafe { JetOpenTableW(e.ses, e.dbid, w(name).as_ptr(), null(), 0, 4, &mut tid) }, &format!("JetOpenTable({name})"))?;
        Ok(Table { ses: e.ses, tid })
    }

    pub fn first(&self) -> bool { unsafe { JetMove(self.ses, self.tid, i32::MIN, 0) == 0 } }
    pub fn next(&self) -> bool { unsafe { JetMove(self.ses, self.tid, 1, 0) == 0 } }

    /// Seek on the primary index (DNT) for an i32 key.
    pub fn seek_i32(&self, k: i32) -> bool {
        unsafe {
            JetMakeKey(self.ses, self.tid, &k as *const i32 as *const c_void, 4, 1) >= 0
                && JetSeek(self.ses, self.tid, 2) == 0
        }
    }

    /// Value `tag` (1-based) of a column in the current record; None if NULL.
    pub fn get(&self, col: u32, tag: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; 256];
        loop {
            let mut actual = 0u32;
            let mut ri = RetInfo { cb: 16, ib: 0, itag: tag, next: 0 };
            let rc = unsafe {
                JetRetrieveColumn(self.ses, self.tid, col, buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32, &mut actual, 0, &mut ri)
            };
            if rc == 1006 {
                let n = (actual as usize).max(buf.len() * 2);
                buf.resize(n, 0);
                continue;
            }
            if rc != 0 { return None; }
            buf.truncate(actual as usize);
            return Some(buf);
        }
    }

    pub fn get_all(&self, col: u32) -> Vec<Vec<u8>> {
        let mut v = vec![];
        for tag in 1..4096 {
            match self.get(col, tag) { Some(b) => v.push(b), None => break }
        }
        v
    }

    pub fn columns(&self) -> Result<Vec<Col>, String> {
        let mut cl = ColList::default();
        cl.cb = std::mem::size_of::<ColList>() as u32;
        chk(unsafe {
            JetGetTableColumnInfoW(self.ses, self.tid, null(), &mut cl as *mut ColList as *mut c_void, cl.cb, 1)
        }, "JetGetTableColumnInfo")?;
        let t = Table { ses: self.ses, tid: cl.tableid };
        let mut v = vec![];
        let mut ok = t.first();
        while ok {
            let name = t.get(cl.ids[1], 1).map(|b| utf16(&b)).unwrap_or_default();
            let id = t.get(cl.ids[2], 1).map(|b| le(&b)).unwrap_or(0);
            let typ = t.get(cl.ids[3], 1).map(|b| le(&b)).unwrap_or(0);
            let cp = t.get(cl.ids[6], 1).map(|b| le(&b)).unwrap_or(0);
            v.push(Col { id, name, typ, cp });
            ok = t.next();
        }
        Ok(v)
    }
}
