use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Backup {
    pub date: String, // yyyy-mm-dd
    pub path: PathBuf,
    pub size: u64,
}

/// Returns the PDC host name (without leading backslashes) of `domain`.
#[cfg(windows)]
pub fn find_pdc(domain: &str) -> Result<String, String> {
    use windows::core::PCWSTR;
    use windows::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
    use windows::Win32::Networking::ActiveDirectory::{DsGetDcNameW, DOMAIN_CONTROLLER_INFOW};

    const DS_PDC_REQUIRED: u32 = 0x80;
    const DS_FORCE_REDISCOVERY: u32 = 0x1;
    const DS_RETURN_DNS_NAME: u32 = 0x4000_0000;

    let wide: Vec<u16> = domain.encode_utf16().chain(Some(0)).collect();
    let mut info: *mut DOMAIN_CONTROLLER_INFOW = std::ptr::null_mut();
    unsafe {
        let rc = DsGetDcNameW(
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            None,
            PCWSTR::null(),
            DS_PDC_REQUIRED | DS_FORCE_REDISCOVERY | DS_RETURN_DNS_NAME,
            &mut info,
        );
        if rc != 0 || info.is_null() {
            return Err(format!("DsGetDcName failed (code {rc})"));
        }
        let name = (*info)
            .DomainControllerName
            .to_string()
            .map_err(|e| e.to_string());
        let _ = NetApiBufferFree(Some(info as *const _));
        Ok(name?.trim_start_matches('\\').to_string())
    }
}

#[cfg(not(windows))]
pub fn find_pdc(_domain: &str) -> Result<String, String> {
    Err("Windows only".into())
}

/// Lists the 10 newest `yyyy-mm-dd.zip` files on the PDC.
pub fn list_backups(pdc: &str) -> Result<Vec<Backup>, String> {
    let dir = format!(r"\\{pdc}\c$\adm\adbackup");
    let rd = fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))?;
    let mut v: Vec<Backup> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let stem = name.strip_suffix(".zip").or_else(|| name.strip_suffix(".ZIP"))?;
            if !is_date(stem) {
                return None;
            }
            let size = e.metadata().ok()?.len();
            Some(Backup { date: stem.to_string(), path: e.path(), size })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date));
    v.truncate(10);
    Ok(v)
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }
        })
}

/// Extracts the zip into %TEMP%\adbackup-explorer\<date> and returns that folder.
pub fn extract(b: &Backup) -> Result<PathBuf, String> {
    let out = std::env::temp_dir().join("adbackup-explorer").join(&b.date);
    if out.exists() {
        fs::remove_dir_all(&out).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let f = fs::File::open(&b.path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(io::BufReader::new(f)).map_err(|e| e.to_string())?;
    z.extract(&out).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn human(n: u64) -> String {
    if n < 1024 { return format!("{n} B"); }
    if n < 1_048_576 { return format!("{:.1} KB", n as f64 / 1024.0); }
    let mb = n as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.2} GB", mb / 1024.0) } else { format!("{:.1} MB", mb) }
}

#[allow(dead_code)]
pub fn exists(p: &Path) -> bool {
    p.exists()
}
