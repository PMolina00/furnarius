//! Typed roles and the permission matrix. Authorization decisions are made only through `Role::allows`,
//! so the rules live in one place and an unrecognized role can never be granted anything.

/// Account role as stored in the `users.role` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    Editor,
}

/// An action a handler performs on behalf of the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    ViewServers,
    CreateServer,
    OperateServer,
    DeleteServer,
    UseConsole,
    ViewTemplates,
    ReloadTemplates,
    ManageUsers,
    ViewSystem,
}

impl Role {
    /// Exact, case-sensitive match on the stored value; anything else is `None` (denied).
    /// Lenient parsing here would let a hand-edited or corrupted row silently gain a role.
    pub fn parse(value: &str) -> Option<Role> {
        match value {
            "admin" => Some(Role::Admin),
            "editor" => Some(Role::Editor),
            _ => None,
        }
    }

    /// The value persisted in the database and returned by the API.
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Editor => "editor",
        }
    }

    /// Deny by default: the Editor arm names every permission (no wildcard), so adding a permission
    /// fails to compile until someone decides explicitly whether editors get it.
    pub const fn allows(self, permission: Permission) -> bool {
        match self {
            Role::Admin => true,
            Role::Editor => match permission {
                Permission::ViewServers
                | Permission::CreateServer
                | Permission::OperateServer
                | Permission::UseConsole
                | Permission::ViewTemplates
                | Permission::ViewSystem => true,
                Permission::DeleteServer
                | Permission::ReloadTemplates
                | Permission::ManageUsers => false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_only_exact_stored_values() {
        assert_eq!(Role::parse("admin"), Some(Role::Admin));
        assert_eq!(Role::parse("editor"), Some(Role::Editor));

        for rejected in [
            "", "Admin", "ADMIN", " admin", "admin ", "root", "viewer", "admin\0", "Editor",
        ] {
            assert_eq!(Role::parse(rejected), None, "{rejected:?} must not parse");
        }
    }

    #[test]
    fn as_str_round_trips_through_parse() {
        assert_eq!(Role::Admin.as_str(), "admin");
        assert_eq!(Role::Editor.as_str(), "editor");
        for role in [Role::Admin, Role::Editor] {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
    }

    /// The approved permission matrix, one row per permission: (permission, admin, editor).
    /// Changing any cell in `Role::allows` must fail this test.
    const MATRIX: [(Permission, bool, bool); 9] = [
        (Permission::ViewServers, true, true),
        (Permission::CreateServer, true, true),
        (Permission::OperateServer, true, true),
        (Permission::DeleteServer, true, false),
        (Permission::UseConsole, true, true),
        (Permission::ViewTemplates, true, true),
        (Permission::ReloadTemplates, true, false),
        (Permission::ManageUsers, true, false),
        (Permission::ViewSystem, true, true),
    ];

    #[test]
    fn allows_matches_the_permission_matrix() {
        for (permission, admin, editor) in MATRIX {
            assert_eq!(
                Role::Admin.allows(permission),
                admin,
                "admin / {permission:?}"
            );
            assert_eq!(
                Role::Editor.allows(permission),
                editor,
                "editor / {permission:?}"
            );
        }
    }

    #[test]
    fn matrix_lists_every_permission_once() {
        // Exhaustive match: adding a permission without a matrix row fails to compile here.
        let row_of = |permission: Permission| match permission {
            Permission::ViewServers => 0,
            Permission::CreateServer => 1,
            Permission::OperateServer => 2,
            Permission::DeleteServer => 3,
            Permission::UseConsole => 4,
            Permission::ViewTemplates => 5,
            Permission::ReloadTemplates => 6,
            Permission::ManageUsers => 7,
            Permission::ViewSystem => 8,
        };
        for (index, (permission, _, _)) in MATRIX.iter().enumerate() {
            assert_eq!(row_of(*permission), index, "{permission:?} out of place");
        }
    }
}
