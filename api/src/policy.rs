//! Who may do what. One function decides, so every route asks the same thing.

use serde::{Deserialize, Serialize};

/// Ordered, so that `min` gives the lower of two roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Read,
    ReadWrite,
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "read-write",
            Self::Admin => "admin",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "read" => Some(Self::Read),
            "read-write" => Some(Self::ReadWrite),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Read, search and view history.
    ReadContent,
    /// Create, edit, move and delete.
    WriteContent,
    /// Restore deleted items and old versions.
    RestoreContent,
    PermanentRemove,
    ExportDomain,
    AssignRoles,
    /// View a domain's audit log and change list.
    ViewDomainAudit,
    /// Change a domain's own settings, such as whether AI chat is on.
    ConfigureDomain,
    /// Create, rename and archive domains.
    ManageDomains,
    /// Register agents, and view the system audit log.
    ManageSystem,
}

pub const ACTIONS: [Action; 10] = [
    Action::ReadContent,
    Action::WriteContent,
    Action::RestoreContent,
    Action::PermanentRemove,
    Action::ExportDomain,
    Action::AssignRoles,
    Action::ViewDomainAudit,
    Action::ConfigureDomain,
    Action::ManageDomains,
    Action::ManageSystem,
];

/// What a caller holds in one domain: a role there, and whether they are a
/// system admin. A system admin with no role has no access to content.
#[derive(Clone, Copy, Debug)]
pub struct Grant {
    pub role: Option<Role>,
    pub system_admin: bool,
}

pub fn allowed(grant: Grant, action: Action) -> bool {
    let at_least = |needed: Role| grant.role.is_some_and(|role| role >= needed);
    match action {
        Action::ReadContent => at_least(Role::Read),
        Action::WriteContent | Action::RestoreContent => at_least(Role::ReadWrite),
        Action::PermanentRemove
        | Action::ExportDomain
        | Action::ViewDomainAudit
        | Action::ConfigureDomain => at_least(Role::Admin),
        Action::AssignRoles => at_least(Role::Admin) || grant.system_admin,
        Action::ManageDomains | Action::ManageSystem => grant.system_admin,
    }
}

/// The role an app gets when it acts for a user: the lower of the two.
pub fn acting_for(app: Option<Role>, user: Option<Role>) -> Option<Role> {
    app.zip(user).map(|(app, user)| app.min(user))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn grant(role: Option<Role>, system_admin: bool) -> Grant {
        Grant { role, system_admin }
    }

    /// The permissions table from the requirements, one row per action. The
    /// columns are no role, read, read/write, domain admin and system admin
    /// without a domain role.
    #[test]
    fn every_cell_of_the_permissions_table() {
        let table: [(Action, [bool; 5]); 10] = [
            (ReadContent, [false, true, true, true, false]),
            (WriteContent, [false, false, true, true, false]),
            (RestoreContent, [false, false, true, true, false]),
            (PermanentRemove, [false, false, false, true, false]),
            (ExportDomain, [false, false, false, true, false]),
            (AssignRoles, [false, false, false, true, true]),
            (ViewDomainAudit, [false, false, false, true, false]),
            (ConfigureDomain, [false, false, false, true, false]),
            (ManageDomains, [false, false, false, false, true]),
            (ManageSystem, [false, false, false, false, true]),
        ];
        assert_eq!(table.len(), ACTIONS.len());
        for (action, expected) in table {
            assert!(ACTIONS.contains(&action));
            let holders = [
                grant(None, false),
                grant(Some(Role::Read), false),
                grant(Some(Role::ReadWrite), false),
                grant(Some(Role::Admin), false),
                grant(None, true),
            ];
            for (holder, expected) in holders.into_iter().zip(expected) {
                assert_eq!(allowed(holder, action), expected, "{action:?} {holder:?}");
            }
        }
    }

    #[test]
    fn a_system_admin_keeps_the_rights_of_any_role_they_also_hold() {
        assert!(allowed(grant(Some(Role::Read), true), ReadContent));
        assert!(!allowed(grant(Some(Role::Read), true), WriteContent));
        assert!(allowed(grant(Some(Role::Admin), true), ManageDomains));
    }

    #[test]
    fn an_app_gets_the_lower_role_and_none_if_either_has_none() {
        assert_eq!(
            acting_for(Some(Role::ReadWrite), Some(Role::Admin)),
            Some(Role::ReadWrite)
        );
        assert_eq!(
            acting_for(Some(Role::Read), Some(Role::Read)),
            Some(Role::Read)
        );
        assert_eq!(acting_for(None, Some(Role::Admin)), None);
        assert_eq!(acting_for(Some(Role::Admin), None), None);
    }

    #[test]
    fn roles_round_trip_through_text() {
        for role in [Role::Read, Role::ReadWrite, Role::Admin] {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
        assert_eq!(Role::parse("owner"), None);
        assert!(Role::Read < Role::ReadWrite && Role::ReadWrite < Role::Admin);
    }
}
