//! Multipart/boundary parsing for the upload routes.
//!
//! The parser is HTTP-layer knowledge and lives in `aether_ai_formats::multipart`
//! next to the other request-shape contracts; it is re-exported here so the
//! handler import surface stays one path and the part/size ceilings travel with
//! it.

pub use aether_ai_formats::multipart::{
    find_multipart_boundary, find_multipart_boundary_after_crlf, parse_multipart_boundary,
    parse_multipart_fields, MultipartField, MAX_MULTIPART_PARTS, MAX_MULTIPART_PART_HEADER_BYTES,
};
