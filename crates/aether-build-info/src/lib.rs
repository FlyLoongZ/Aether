//! Build metadata shared by every Aether crate that reports a version.
//!
//! `cargo:rustc-env` from a build script only applies to the package that owns
//! that script. Keeping the computation here lets dependency crates read the
//! same values through this library instead of falling back to their own
//! `CARGO_PKG_VERSION`.

/// Version captured when this crate was built.
///
/// Precedence: `AETHER_BUILD_VERSION`, `AETHER_VERSION`, `GITHUB_REF_NAME`,
/// `git describe --tags --match 'v[0-9]*' --always --dirty`, then this crate's
/// Cargo package version.
pub const VERSION: &str = env!("AETHER_BUILD_INFO_VERSION");

/// Build type captured when this crate was built.
///
/// Set `AETHER_BUILD_TYPE=release` for release artifacts; defaults to
/// `source`.
pub const BUILD_TYPE: &str = env!("AETHER_BUILD_INFO_TYPE");

#[cfg(test)]
mod tests {
    #[test]
    fn build_metadata_is_present() {
        assert!(!super::VERSION.trim().is_empty());
        assert!(!super::BUILD_TYPE.trim().is_empty());
    }
}
