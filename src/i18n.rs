//! All UI texts live here. Only English for now; later the language can be
//! picked from the system locale by extending `Lang` and the `match` arms.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
}

#[derive(Clone, Copy)]
pub enum K {
    Title,
    Domain,
    FindBackups,
    Backups,
    NoBackups,
    Extract,
    Extracting,
    Extracted,
    Searching,
    Error,
}

pub fn t(_l: Lang, k: K) -> &'static str {
    match k {
        K::Title => "AD Backup Explorer",
        K::Domain => "Domain (DNS name)",
        K::FindBackups => "Find backups",
        K::Backups => "Available backups",
        K::NoBackups => "No backups found.",
        K::Extract => "Open selected backup",
        K::Extracting => "Extracting...",
        K::Extracted => "Extracted to",
        K::Searching => "Searching...",
        K::Error => "Error",
    }
}
