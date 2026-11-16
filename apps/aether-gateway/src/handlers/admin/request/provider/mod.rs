use super::{
    AdminAppState, AdminGatewayProviderTransportSnapshot, AdminKiroRequestAuth,
    AdminProviderOAuthTemplate,
};
use crate::GatewayError;
use std::collections::BTreeMap;

mod builders;
mod catalog;
mod oauth;
mod routes;
mod tasks;
mod transport;
