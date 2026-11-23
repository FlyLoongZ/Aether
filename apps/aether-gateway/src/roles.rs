//! 角色名与控制台权限判定只有一份，在 `aether-domain-users`。
//!
//! 这里只做再导出，`crate::roles::…` 的调用点因此不必改路径。

pub(crate) use aether_domain_users::roles::{
    can_access_admin_console, can_write_admin_console, is_full_admin_role,
};
