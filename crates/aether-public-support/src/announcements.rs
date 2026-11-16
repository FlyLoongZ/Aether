//! The announcements block: three route families that share one payload builder.
//!
//! `admin_routes` is the `announcements_manage` family (create/update/delete),
//! `public_routes` the anonymous `announcements` family (list/active/detail) and
//! `user_routes` the `announcement_user` family (list, unread count, required
//! unread, read-all, read-status).

#[path = "announcements/admin_routes.rs"]
mod announcements_admin_routes;
#[path = "announcements/public_routes.rs"]
mod announcements_public_routes;
#[path = "announcements/shared.rs"]
mod announcements_shared;
#[path = "announcements/user_routes.rs"]
mod announcements_user_routes;

pub use self::announcements_admin_routes::maybe_build_local_admin_announcements_response;
pub use self::announcements_public_routes::maybe_build_local_public_announcements_response;
pub use self::announcements_user_routes::maybe_build_local_announcement_user_response;
