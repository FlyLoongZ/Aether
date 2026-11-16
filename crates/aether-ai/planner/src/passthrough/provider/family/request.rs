//! The per-family transport policy predicates a same-format provider request is
//! classified with. The candidate loop that calls these stays in the gateway;
//! only the pure classification moved here.

pub mod policy;
