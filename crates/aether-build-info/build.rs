use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    for variable in [
        "AETHER_BUILD_VERSION",
        "AETHER_BUILD_TYPE",
        "AETHER_VERSION",
        "GITHUB_REF_NAME",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }

    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_default();
    for path in [
        manifest_dir.join("../../.git/HEAD"),
        manifest_dir.join("../../.git/index"),
        manifest_dir.join("../../.git/refs/tags"),
        manifest_dir.join("../../.git/refs/heads"),
        manifest_dir.join("../../.git/logs/HEAD"),
        manifest_dir.join("../../.git/packed-refs"),
    ] {
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }

    let package_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let version = env::var("AETHER_BUILD_VERSION")
        .ok()
        .and_then(|value| normalize_version(&value))
        .or_else(|| {
            env::var("AETHER_VERSION")
                .ok()
                .and_then(|value| normalize_version(&value))
        })
        .or_else(|| {
            env::var("GITHUB_REF_NAME")
                .ok()
                .and_then(|value| normalize_version(&value))
        })
        .or_else(git_describe_version)
        .unwrap_or(package_version);

    let build_type = env::var("AETHER_BUILD_TYPE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "source".to_string());

    println!("cargo:rustc-env=AETHER_BUILD_INFO_VERSION={version}");
    println!("cargo:rustc-env=AETHER_BUILD_INFO_TYPE={build_type}");
}

fn git_describe_version() -> Option<String> {
    let output = Command::new("git")
        .args([
            "describe",
            "--tags",
            "--match",
            "v[0-9]*",
            "--always",
            "--dirty",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    normalize_version(&String::from_utf8(output.stdout).ok()?)
}

fn normalize_version(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.strip_prefix('v').unwrap_or(trimmed).to_string())
}
