//! All UI texts live here. English only for now; later the language can be
//! picked from the system locale by extending `Lang` and the `match` arms.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
}

#[derive(Clone, Copy)]
pub enum K {
    Title, Domain, FindBackups, Backups, NoBackups, Extract, Searching, Error, Close,
    Search, Attribute, Value, Objects, SelectObj, TabDir, TabGpo, Links, NotLinked,
    Target, Status, Enforced, Order, Sysvol, NoSysvol, SelectGpo, Attributes,
    ColName, ColType, ColDesc, RestoreBtn, RestoreTitle, RestoreIntro, TargetOrig,
    TargetCustom, WithChildren, WithMembers, WithAcls, InitialPw, Preview, DoRestore,
    ConfirmAsk, Yes, No, Log, SelectedObjs,
}

pub fn t(_l: Lang, k: K) -> &'static str {
    match k {
        K::Title => "Active Directory Backup Explorer",
        K::Domain => "Domain (DNS name):",
        K::FindBackups => "Find backups",
        K::Backups => "Available backups",
        K::NoBackups => "No backups found.",
        K::Extract => "Open selected backup",
        K::Searching => "Searching...",
        K::Error => "Error",
        K::Close => "Close backup",
        K::Search => "Find:",
        K::Attribute => "Attribute",
        K::Value => "Value",
        K::Objects => "object(s)",
        K::SelectObj => "Select an object to see its attributes.",
        K::TabDir => "Directory",
        K::TabGpo => "Group Policy Objects",
        K::Links => "Linked to",
        K::NotLinked => "Not linked anywhere.",
        K::Target => "Target",
        K::Status => "Status",
        K::Enforced => "Enforced",
        K::Order => "Order",
        K::Sysvol => "SYSVOL files",
        K::NoSysvol => "No SYSVOL data (Policies folder) found in this backup.",
        K::SelectGpo => "Select a GPO.",
        K::Attributes => "Attributes",
        K::ColName => "Name",
        K::ColType => "Type",
        K::ColDesc => "Description",
        K::RestoreBtn => "Restore...",
        K::RestoreTitle => "Restore objects",
        K::RestoreIntro => "Missing objects are created in the live directory from the backup. Existing objects are never overwritten or changed; they are skipped. Group memberships are only added, never removed.",
        K::TargetOrig => "Original location",
        K::TargetCustom => "Other location (parent DN):",
        K::WithChildren => "Include child objects",
        K::WithMembers => "Restore group memberships (add only)",
        K::WithAcls => "Restore permissions (ACL / security filtering)",
        K::InitialPw => "Initial password for users (optional; without it users are created disabled):",
        K::Preview => "Preview (no changes)",
        K::DoRestore => "Restore now",
        K::ConfirmAsk => "Create the missing objects in the live directory now?",
        K::Yes => "Yes, restore",
        K::No => "Cancel",
        K::Log => "Log",
        K::SelectedObjs => "Selected objects",
    }
}
