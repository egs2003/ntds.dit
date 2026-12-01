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
    Close,
    Search,
    Attribute,
    Value,
    Objects,
    SelectObj,
    TabDir,
    TabGpo,
    Links,
    NotLinked,
    Target,
    Status,
    Enforced,
    Order,
    Sysvol,
    NoSysvol,
    SelectGpo,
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
        K::Close => "Close backup",
        K::Search => "Search (name / class)",
        K::Attribute => "Attribute",
        K::Value => "Value",
        K::Objects => "Objects",
        K::TabDir => "Directory",
        K::TabGpo => "GPOs",
        K::Links => "Linked to",
        K::NotLinked => "Not linked anywhere.",
        K::Target => "Target",
        K::Status => "Status",
        K::Enforced => "Enforced",
        K::Order => "Order",
        K::Sysvol => "SYSVOL files",
        K::NoSysvol => "No SYSVOL data (Policies folder) found in this backup.",
        K::SelectGpo => "Select a GPO.",
        K::SelectObj => "Select an object to see its attributes.",
    }
}
