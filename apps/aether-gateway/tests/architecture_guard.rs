//! Executable architecture guardrails.
//!
//! The previous guard was a 14k-line tree of source-string assertions. This
//! file keeps only the checks the compiler cannot express: SQL ownership,
//! sensitive log fields, removed legacy components, and crate dependency tiers.
//! Each check is intentionally small and fails with the offending path.

use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const SKIP_DIRS: &[&str] = &["target", ".git", "node_modules", "dist"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

fn gateway_src(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(relative)
}

fn read_workspace_file(relative: &str) -> String {
    fs::read_to_string(workspace_root().join(relative))
        .unwrap_or_else(|error| panic!("failed to read {relative}: {error}"))
}

fn workspace_file_exists(relative: &str) -> bool {
    workspace_root().join(relative).exists()
}

/// Walks `root` recursively and collects every file whose extension is in
/// `extensions`. `SKIP_DIRS` keeps build output out of the walk; directory
/// symlinks would be followed, and the scanned trees contain none today.
fn collect_source_files(root: &Path, extensions: &[&str], files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("directory entry should be readable").path();
        if path.is_dir() {
            let name = path.file_name().and_then(|value| value.to_str());
            if name.is_some_and(|name| SKIP_DIRS.contains(&name)) {
                continue;
            }
            collect_source_files(&path, extensions, files);
        } else if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| extensions.contains(&extension))
        {
            files.push(path);
        }
    }
}

fn source_files(root: &Path) -> Vec<(String, String)> {
    source_files_with_extensions(root, &["rs"])
}

/// Reads every file under `root` whose extension is in `extensions`, returning
/// `(workspace-relative path, contents)` in sorted path order so that failure
/// output stays stable.
fn source_files_with_extensions(root: &Path, extensions: &[&str]) -> Vec<(String, String)> {
    let mut files = Vec::new();
    collect_source_files(root, extensions, &mut files);
    files.sort();
    let workspace = workspace_root();
    files
        .into_iter()
        .map(|path| {
            let relative = path
                .strip_prefix(&workspace)
                .unwrap_or(&path)
                .display()
                .to_string();
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            (relative, source)
        })
        .collect()
}

/// True when a workspace-relative Rust path is test code rather than production
/// code: anything under `tests/` or `test_support/`, the `*_tests.rs` suffix,
/// and the bare `tests.rs` / `testing.rs` module files the crates use to hold
/// their inline test bodies.
///
/// The test is path based only, so a `#[cfg(test)] mod tests` inside a
/// production file is still scanned: that is where a production helper is
/// exercised, and where a copied `+00:00` renderer first tends to appear.
fn is_test_source(relative: &str) -> bool {
    let normalized = format!("/{relative}");
    let file_name = relative.rsplit('/').next().unwrap_or(relative);
    normalized.contains("/tests/")
        || normalized.contains("/test_support/")
        || relative.ends_with("_tests.rs")
        || matches!(file_name, "tests.rs" | "testing.rs")
}

fn assert_no_patterns(root: &Path, patterns: &[&str], label: &str) {
    let violations = source_files(root)
        .into_iter()
        .filter_map(|(path, source)| {
            let hits = patterns
                .iter()
                .filter(|pattern| source.contains(**pattern))
                .copied()
                .collect::<Vec<_>>();
            (!hits.is_empty()).then(|| format!("{path} -> {}", hits.join(", ")))
        })
        .collect::<Vec<_>>();

    assert!(violations.is_empty(), "{label}:\n{}", violations.join("\n"));
}

fn contains_identifier(source: &str, needle: &str) -> bool {
    source
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .any(|identifier| identifier == needle)
}

fn assert_no_sqlx_queries(root: &Path) {
    let patterns = [
        "sqlx::query(",
        "sqlx::query_scalar",
        "sqlx::postgres::PgRow",
        "sqlx::Row",
        "PostgresPoolFactory",
        "query_scalar::<",
        "QueryBuilder<",
    ];
    let violations = source_files(root)
        .into_iter()
        .filter_map(|(path, source)| {
            let mut hits = patterns
                .iter()
                .filter(|pattern| source.contains(**pattern))
                .copied()
                .collect::<Vec<_>>();
            if contains_identifier(&source, "PostgresPool") {
                hits.push("PostgresPool");
            }
            (!hits.is_empty()).then(|| format!("{path} -> {}", hits.join(", ")))
        })
        .collect::<Vec<_>>();

    assert!(
        violations.is_empty(),
        "disallowed SQL ownership violations:\n{}",
        violations.join("\n")
    );
}

fn assert_manifest_excludes(path: &str, forbidden: &[&str]) {
    let manifest = read_workspace_file(path);
    let violations = forbidden
        .iter()
        .filter(|dependency| manifest.contains(**dependency))
        .copied()
        .collect::<Vec<_>>();
    assert!(
        violations.is_empty(),
        "{path} crosses its dependency tier through: {}",
        violations.join(", ")
    );
}

/// Directory that owns every SQL statement in the workspace.
const POSTGRES_ADAPTER_SRC: &str = "crates/aether-data/adapters/postgres/src";

/// Baseline allowlist for the `*_unix_ms` epoch-projection ratchet.
const SQL_EPOCH_ALIAS_ALLOWLIST: &str = "apps/aether-gateway/tests/sql_epoch_alias_allowlist.txt";

/// Baseline allowlist for the compatibility helpers that must disappear.
const UNIT_HELPER_ALLOWLIST: &str = "apps/aether-gateway/tests/unit_helpers_allowlist.txt";

/// The literal that `chrono`'s default RFC 3339 renderer produces, which spells
/// UTC as `+00:00`. `to_rfc3339_opts` has a different spelling, so this needle
/// never matches the `Z`-emitting form.
const DEFAULT_RFC3339_RENDERER: &str = ".to_rfc3339()";

/// Compatibility helpers that exist only because of the seconds/milliseconds
/// confusion in the SQL adapters, named without their `fn ` prefix so that a
/// reintroduction after deletion is caught.
const LEGACY_UNIT_HELPERS: &[&str] = &["stored_timestamp_unix_secs"];

/// How far the backward walk looks for the start of a `SELECT` item. Bounds the
/// scan on large files; a wider projection is simply truncated.
const MAX_SQL_ITEM_SCAN: usize = 2_000;

/// Output aliases that flatten an instant back to an epoch count, and the
/// `sqlx` row accessor that reads one back by name.
const EPOCH_ALIAS_SUFFIXES: &[&str] = &["_unix_secs", "_unix_ms"];
const TRY_GET_MARKER: &str = "try_get";
const ALIAS_MARKER: &str = " AS ";

/// The identifier that immediately follows `marker` in `source`.
fn identifier_after(source: &str, offset: usize, marker_len: usize) -> Option<&str> {
    let rest = &source[offset + marker_len..];
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Names read with `try_get("…")` that the same file never produces under that
/// name — it only ever produces `<name>_unix_secs` or `<name>_unix_ms`.
///
/// The failure this exists to catch: a decoder renamed from `created_at_unix_secs`
/// to `created_at` while the SQL alias stayed behind. The query still ran and the
/// decode failed with `ColumnNotFound`. The compiler cannot see it (this codebase
/// uses runtime `sqlx::query`, not the `query!` macro), and the DB-gated tests are
/// skipped without a database, so several instances reached a green build.
///
/// Scoped per file on purpose. A project-wide scan would flag a legitimate
/// `try_get("created_at")` merely because some unrelated query aliases
/// `created_at_unix_secs`.
fn decoded_names_missing_from_aliases(source: &str) -> Vec<String> {
    let mut epoch_bases: Vec<String> = Vec::new();
    let mut plain_aliases: Vec<String> = Vec::new();
    for (offset, _) in source.match_indices(ALIAS_MARKER) {
        let Some(name) = identifier_after(source, offset, ALIAS_MARKER.len()) else {
            continue;
        };
        match EPOCH_ALIAS_SUFFIXES
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))
        {
            Some(base) => epoch_bases.push(base.to_string()),
            None => plain_aliases.push(name.to_string()),
        }
    }
    if epoch_bases.is_empty() {
        return Vec::new();
    }

    let mut offenders = Vec::new();
    for (offset, _) in source.match_indices(TRY_GET_MARKER) {
        let rest = &source[offset + TRY_GET_MARKER.len()..];
        // The column name is the first string literal after the accessor.
        let Some(open) = rest.find('"') else {
            continue;
        };
        let Some(close) = rest[open + 1..].find('"') else {
            continue;
        };
        let decoded = &rest[open + 1..open + 1 + close];
        if epoch_bases.iter().any(|base| base == decoded)
            && !plain_aliases.iter().any(|name| name == decoded)
        {
            offenders.push(format!(
                "decodes `{decoded}` but the file only aliases it as a `{decoded}_unix_secs`/`_unix_ms` projection"
            ));
        }
    }
    offenders.sort();
    offenders.dedup();
    offenders
}

/// A module's own source plus every `.sql` file it pulls in with `include_str!`.
///
/// The decoder and the SQL it feeds usually live in different files:
/// `UPSERT_FIRST_BYTE_SQL = include_str!("queries/upsert_first_byte_sql.sql")`
/// then `row.try_get("created_at")` a few hundred lines below. Scoping the check
/// to a single file would miss exactly that pairing, so the bundle reproduces
/// what the compiler actually sees.
fn module_source_bundle(path: &Path, source: &str) -> String {
    let directory = path.parent().unwrap_or(Path::new("."));
    let mut bundle = source.to_string();
    for (offset, _) in source.match_indices("include_str!(") {
        let rest = &source[offset + "include_str!(".len()..];
        let Some(open) = rest.find('"') else {
            continue;
        };
        let Some(close) = rest[open + 1..].find('"') else {
            continue;
        };
        let relative = &rest[open + 1..open + 1 + close];
        if let Ok(included) = std::fs::read_to_string(directory.join(relative)) {
            bundle.push_str("\n");
            bundle.push_str(&included);
        }
    }
    bundle
}

/// The `chrono` accessors that turn an instant into a scalar. A value produced by
/// one of these is a time in some unit, so any `as` cast applied to it is a unit
/// decision that the compiler cannot check.
const CHRONO_SCALAR_ACCESSORS: &[&str] = &[
    ".timestamp()",
    ".timestamp_millis()",
    ".timestamp_micros()",
    ".num_seconds()",
    ".num_milliseconds()",
    ".num_days()",
    ".num_hours()",
    ".num_minutes()",
];

/// Integer types that an `as` cast can silently narrow or reinterpret.
///
/// `f64` is deliberately absent: `as f64` is lossless for every instant this
/// service can hold (a `f64` integral range of 2^53 seconds is ~285 million
/// years), and several call sites genuinely need a float for duration math.
const JAGGED_INTEGER_TYPES: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
];

/// Finds production-code casts that reinterpret a time value.
///
/// Returns `path:line` for each hit. Test code is excluded twice over: the file
/// is skipped when it is a test source, and an inline `#[cfg(test)]` module truncates
/// the scan because fixtures legitimately build raw epoch values.
fn jagged_time_cast_offenders(source: &str) -> Vec<usize> {
    let production = match source.find("#[cfg(test)]") {
        Some(offset) => &source[..offset],
        None => source,
    };

    let mut lines = Vec::new();
    for accessor in CHRONO_SCALAR_ACCESSORS {
        let mut search_from = 0;
        while let Some(found) = production[search_from..].find(accessor) {
            let start = search_from + found;
            search_from = start + accessor.len();
            // The cast must apply to *this* accessor's result, so `as` has to
            // follow immediately. Matching anywhere later would flag statements
            // like `a.timestamp_millis() < b as i64`, where the cast belongs to
            // a different expression entirely.
            let rest = production[start + accessor.len()..].trim_start();
            let Some(rest) = rest.strip_prefix("as ") else {
                continue;
            };
            let target = rest
                .trim_start()
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default();
            if JAGGED_INTEGER_TYPES.contains(&target) {
                lines.push(line_number(production, start));
            }
        }
    }
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Scans adapter sources for `EXTRACT(EPOCH ...)` projections whose alias
/// promises milliseconds.
///
/// PostgreSQL's `EXTRACT(EPOCH FROM ts)` returns *seconds*, so a projection
/// aliased `*_unix_ms` without a `* 1000` scale factor hands callers seconds
/// under a millisecond name. The staged migration in
/// `crates/aether-data/adapters/postgres` removes them; this scan is the ratchet
/// that stops new ones from appearing meanwhile.
///
/// The scan is deliberately a text approximation, not a SQL parser:
///
/// * It looks for `AS <ident>_unix_ms`, so an alias written without the `AS`
///   keyword (`...::bigint created_at`) is not seen at all.
/// * The "select item" is approximated by walking backwards from the alias to
///   the first `,`, `;`, or `SELECT` keyword outside parentheses, or at most
///   [`MAX_SQL_ITEM_SCAN`] characters. A projection wider than that window is
///   truncated, which can only hide a `* 1000` scale factor that sits far from
///   its alias.
/// * Only `EXTRACT(EPOCH ...)` counts as a seconds source. `date_part('epoch', ...)`
///   is not matched, and neither are raw `*_unix_ms` columns or
///   `NULL::bigint AS created_at` placeholders - those carry no epoch expression
///   to judge, so they are out of scope for this check.
/// * The `* 1000` test looks for the scale factor anywhere in the select item, so
///   an unrelated multiplication would silence a projection, while a conversion
///   expressed as division (`... / 1000` on a millisecond column) would still be
///   reported. Neither shape exists today.
/// * Rust sources are scanned as raw text, so the SQL inside `r#"..."#` and
///   `"..."` literals is covered, including test modules that embed queries.
/// * The scope is `crates/aether-data/adapters/postgres/src/**` only. The sibling
///   `migrations/` directory is schema history, not a source of projections, and
///   is deliberately left out.
struct SqlEpochAliasScan {
    alias: Regex,
    epoch: Regex,
    scale: Regex,
}

impl SqlEpochAliasScan {
    fn new() -> Self {
        Self {
            // The alias that promises milliseconds.
            alias: Regex::new(r"(?i)\bAS\s+([A-Za-z_][A-Za-z0-9_]*_unix_ms)\b")
                .expect("`_unix_ms` alias pattern should compile"),
            // The expression that yields seconds.
            epoch: Regex::new(r"(?i)\bEXTRACT\s*\(\s*EPOCH\s+FROM")
                .expect("epoch projection pattern should compile"),
            // Any conversion to milliseconds inside the projection.
            scale: Regex::new(r"\*\s*1000\b").expect("scale factor pattern should compile"),
        }
    }

    /// Returns `(line, alias)` for every `_unix_ms` projection that scales its
    /// epoch seconds nowhere in the select item. Aliases are lowercased so the
    /// allowlist stays stable if someone changes the case of an alias.
    fn violations(&self, source: &str) -> Vec<(usize, String)> {
        let mut violations = Vec::new();
        for capture in self.alias.captures_iter(source) {
            let alias_match = capture.get(0).expect("capture 0 should exist");
            let alias = capture.get(1).expect("capture 1 should exist");
            let item_start = sql_select_item_start(source, alias_match.start());
            let item = &source[item_start..alias_match.end()];
            if self.epoch.is_match(item) && !self.scale.is_match(item) {
                violations.push((
                    line_number(source, alias_match.start()),
                    alias.as_str().to_ascii_lowercase(),
                ));
            }
        }
        violations
    }
}

fn line_number(source: &str, offset: usize) -> usize {
    source[..offset]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

/// Approximates where the `SELECT` item containing `alias_start` begins.
///
/// Walks backwards over the enclosing parentheses and stops at the first `,` or
/// `;` outside them, at a `SELECT` keyword outside them, or at
/// [`MAX_SQL_ITEM_SCAN`] characters. The result may be earlier than the true
/// item start (extra text is harmless) but never later, except for the window
/// cut.
fn sql_select_item_start(source: &str, alias_start: usize) -> usize {
    let floor = alias_start.saturating_sub(MAX_SQL_ITEM_SCAN);
    let mut depth = 0usize;
    let mut start = None;
    for (index, character) in source[..alias_start].char_indices().rev() {
        if index < floor {
            break;
        }
        match character {
            ')' => depth += 1,
            '(' => depth = depth.saturating_sub(1),
            ',' | ';' if depth == 0 => {
                start = Some(index + 1);
                break;
            }
            _ if depth == 0 && ends_with_select_keyword(&source[..index]) => {
                start = Some(index);
                break;
            }
            _ => {}
        }
    }
    let mut start = start.unwrap_or(floor);
    // `floor` can land inside a multi-byte character; advance to the next
    // boundary so slicing stays valid.
    while !source.is_char_boundary(start) {
        start += 1;
    }
    start
}

fn ends_with_select_keyword(prefix: &str) -> bool {
    const KEYWORD: &[u8] = b"SELECT";
    let bytes = prefix.as_bytes();
    let keyword_start = bytes.len().checked_sub(KEYWORD.len());
    let Some(keyword_start) = keyword_start else {
        return false;
    };
    if !bytes[keyword_start..].eq_ignore_ascii_case(KEYWORD) {
        return false;
    }
    let before = bytes
        .len()
        .checked_sub(KEYWORD.len() + 1)
        .map(|index| bytes[index]);
    !before.is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Reads a `<relative/path>  <name>` allowlist, ignoring blank lines and `#`
/// comments.
///
/// Repeating a line is meaningful: each line stands for one occurrence in the
/// tree, so the number of lines is part of the baseline. Without that, a file
/// that is already allowlisted could quietly grow another bad site.
fn read_allowlist_entries(relative: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for line in allowlist_lines(relative) {
        let mut fields = line.split_whitespace();
        let path = fields
            .next()
            .unwrap_or_else(|| panic!("malformed allowlist entry `{line}` in {relative}"));
        let name = fields.next().unwrap_or_else(|| {
            panic!("allowlist entry `{line}` in {relative} is missing its name column")
        });
        assert!(
            fields.next().is_none(),
            "allowlist entry `{line}` in {relative} has more than two columns"
        );
        entries.push((path.to_string(), name.to_string()));
    }
    entries.sort();
    entries
}

/// Yields the meaningful lines of an allowlist: trimmed, with blank lines and
/// `#` comments removed. Shared by the per-occurrence and the per-count parsers
/// so both formats skip their header the same way.
fn allowlist_lines(relative: &str) -> Vec<String> {
    read_workspace_file(relative)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Reads a `<relative/path> <count>` allowlist into a `path -> count` map.
///

/// Returns the 1-based line numbers of every textual `.to_rfc3339()` occurrence.
///
/// `match_indices` reports non-overlapping matches, so two renderers on one line
/// are still two occurrences.
/// Occurrences of chrono's default `+00:00` renderer, as 1-based line numbers.
///
/// `.to_rfc3339()` is textually ambiguous: on a `DateTime` it emits `+00:00`, but
/// `UnixSecs::to_rfc3339` / `UnixMillis::to_rfc3339` resolve to the inherent
/// methods in `aether-contracts`, which pass `use_z = true` and emit
/// `Z`. Counting those as violations would make the ratchet measure the wrong
/// thing, so a match is skipped when the receiver window mentions a typed unit.
fn default_rfc3339_lines(source: &str) -> Vec<usize> {
    const RECEIVER_WINDOW: usize = 240;
    source
        .match_indices(DEFAULT_RFC3339_RENDERER)
        .filter(|(offset, _)| {
            // Clamp to a char boundary: the sources contain non-ASCII text
            // (Chinese strings), and a raw byte index can land inside a
            // multi-byte character.
            let mut start = offset.saturating_sub(RECEIVER_WINDOW);
            while start > 0 && !source.is_char_boundary(start) {
                start -= 1;
            }
            let receiver = &source[start..*offset];
            !receiver.contains("UnixSecs") && !receiver.contains("UnixMillis")
        })
        .map(|(offset, _)| line_number(source, offset))
        .collect()
}

/// Compares the occurrences found in the tree against an allowlist treated as a
/// multiset.
///
/// Returns the occurrences the allowlist does not cover (new bad sites, which
/// must be fixed) and the allowlisted entries whose occurrence is gone (stale
/// entries, which must be deleted so the ratchet can only tighten).
fn split_against_allowlist(
    found: &[(String, String)],
    allowlist: Vec<(String, String)>,
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut allowance = BTreeMap::new();
    for entry in allowlist {
        *allowance.entry(entry).or_insert(0usize) += 1;
    }
    let mut unexplained = Vec::new();
    for entry in found {
        match allowance.get_mut(entry) {
            Some(count) if *count > 0 => *count -= 1,
            _ => unexplained.push(entry.clone()),
        }
    }
    let stale = allowance
        .into_iter()
        .flat_map(|(entry, count)| std::iter::repeat(entry).take(count))
        .collect();
    (unexplained, stale)
}

fn describe_entries(entries: &[(String, String)]) -> String {
    if entries.is_empty() {
        return "  (none)".to_string();
    }
    entries
        .iter()
        .map(|(path, name)| format!("  {path}  {name}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn no_disabled_test_modules() {
    for root in ["apps", "crates"] {
        let violations = source_files(&workspace_root().join(root))
            .into_iter()
            .filter(|(path, _)| !path.ends_with("tests/architecture_guard.rs"))
            .filter_map(|(path, source)| {
                source
                    .contains("cfg(any())")
                    .then_some(format!("{path} -> cfg(any())"))
            })
            .collect::<Vec<_>>();
        assert!(
            violations.is_empty(),
            "disabled test modules are not allowed:\n{}",
            violations.join("\n")
        );
    }
}

#[test]
fn handlers_do_not_inline_sql_queries() {
    assert_no_sqlx_queries(&gateway_src("handlers"));
}

#[test]
fn gateway_runtime_does_not_inline_sql_queries() {
    assert_no_sqlx_queries(&gateway_src("state/runtime"));
}

#[test]
fn hotspot_modules_do_not_log_sensitive_payload_like_fields() {
    let patterns = [
        "report_context = ?",
        "payload = ?",
        "headers = ?",
        "original_request_body = ?",
        "provider_request_body = ?",
        "request_body = ?",
        "response_body = ?",
    ];
    for root in [
        gateway_src("ai_serving"),
        gateway_src("execution_runtime"),
        gateway_src("usage"),
        gateway_src("async_task"),
    ] {
        assert_no_patterns(
            &root,
            &patterns,
            "hotspot modules must not log payload-like fields",
        );
    }
}

#[test]
fn gateway_does_not_log_raw_request_queries_or_credential_bearing_urls() {
    let patterns = [
        "request_query_string = %",
        "request_query_string = ?",
        "request_path_and_query = %request_context.request_path_and_query()",
        "request_path_and_query = ?request_context.request_path_and_query()",
        "upstream_url = %",
        "upstream_url = ?",
        "plan_url = %",
        "plan_url = ?",
        "token_url = %",
        "token_url = ?",
        "endpoint_base_url = %",
        "endpoint_base_url = ?",
        "url = %plan.url",
        "url = ?plan.url",
    ];
    for root in [
        gateway_src("ai_serving"),
        gateway_src("execution_runtime"),
        gateway_src("handlers"),
        gateway_src("maintenance"),
        gateway_src("oauth"),
        gateway_src("state"),
        workspace_root().join("crates/aether-gateway/maintenance-core/src"),
        workspace_root().join("crates/aether-provider/transport/src"),
    ] {
        assert_no_patterns(
            &root,
            &patterns,
            "raw request queries and credential-bearing URLs must not be logged",
        );
    }
}

#[test]
fn identity_oauth_does_not_persist_raw_userinfo_claims() {
    // The repository moved into `aether-oauth` (it used to reach 15 operations
    // straight off `AppState`); the guard follows it so the invariant keeps
    // holding at the new home.
    let source = read_workspace_file("crates/aether-oauth/src/gateway/identity_repo.rs");
    assert!(
        !source.contains("claims.raw"),
        "identity OAuth must persist only dedicated claim fields, never raw userinfo JSON"
    );
}

#[test]
fn handlers_do_not_depend_on_raw_state_records() {
    assert_no_patterns(
        &gateway_src("handlers"),
        &[
            "StoredUserSessionRecord",
            "StoredUserPreferenceRecord",
            "AdminPaymentCallbackRecord",
        ],
        "handlers must use handler-facing state views instead of raw stored records",
    );
}

#[test]
fn pure_policy_crates_do_not_depend_on_runtime_adapters() {
    assert_manifest_excludes(
        "crates/aether-task/core/Cargo.toml",
        &[
            "axum",
            "sqlx",
            "redis",
            "reqwest",
            "wreq",
            "tokio",
            "aether-data =",
            "aether-gateway",
        ],
    );
}

#[test]
fn database_adapters_are_independent_driver_boundaries() {
    let path = "crates/aether-data/adapters/postgres/Cargo.toml";
    let manifest = read_workspace_file(path);
    assert!(manifest.contains("aether-data-contracts.workspace = true"));
    assert!(manifest.contains("features = [\"postgres\""));
    assert_manifest_excludes(path, &["aether-gateway", "axum"]);
}

#[test]
fn gateway_runtime_components_keep_focused_dependency_surfaces() {
    assert_manifest_excludes(
        "crates/aether-gateway/frontdoor/Cargo.toml",
        &[
            "aether-data",
            "aether-provider-transport",
            "aether-gateway-workers",
            "sqlx",
            "redis",
        ],
    );
    assert_manifest_excludes(
        "crates/aether-gateway/workers/Cargo.toml",
        &[
            "axum",
            "aether-gateway-frontdoor",
            "aether-provider-transport",
        ],
    );
    assert_manifest_excludes(
        "crates/aether-gateway/execution/Cargo.toml",
        &[
            "axum",
            "sqlx",
            "redis",
            "aether-data",
            "aether-gateway-frontdoor",
            "aether-gateway-workers",
        ],
    );
    assert_manifest_excludes(
        "crates/aether-gateway/control/Cargo.toml",
        &[
            "sqlx",
            "redis",
            "reqwest",
            "aether-data",
            "aether-provider-transport",
            "aether-gateway-workers",
        ],
    );
    assert_manifest_excludes(
        "crates/aether-testing/loadtools/Cargo.toml",
        &[
            "aether-gateway",
            "aether-testkit",
            "aether-data",
            "axum",
            "redis",
        ],
    );
}

#[test]
fn ai_serving_crate_owns_attempt_loop_without_gateway_runtime_deps() {
    assert_manifest_excludes(
        "crates/aether-ai/serving/Cargo.toml",
        &["axum", "sqlx", "redis", "aether-gateway"],
    );
}

#[test]
fn data_query_helpers_belong_to_adapters_not_the_runtime_facade() {
    let data_manifest = read_workspace_file("crates/aether-data/runtime/Cargo.toml");
    assert!(
        !data_manifest.contains("query"),
        "aether-data should not keep query helpers after SQL repositories move to adapters"
    );
    assert!(workspace_root()
        .join("crates/aether-data/adapters/postgres/src/query.rs")
        .exists());
}

#[test]
fn data_facade_always_includes_postgres() {
    let data_manifest = read_workspace_file("crates/aether-data/runtime/Cargo.toml");
    assert!(!data_manifest.contains("all-drivers"));
    assert!(!data_manifest.contains("postgres = ["));
    assert!(data_manifest.contains("aether-data-postgres.workspace = true"));

    let gateway_manifest = read_workspace_file("apps/aether-gateway/Cargo.toml");
    assert!(gateway_manifest.contains("aether-data.workspace = true"));
}

#[test]
fn testkit_gateway_harness_is_opt_in() {
    let manifest = read_workspace_file("crates/aether-testing/testkit/Cargo.toml");
    assert!(manifest.contains("default = []"));
    assert!(manifest.contains("gateway = [\"dep:aether-gateway\", \"dep:aether-runtime-state\"]"));
    assert!(manifest.contains("postgres = [\"dep:aether-data\", \"dep:sqlx\"]"));
    assert!(manifest.contains(
        "aether-gateway = { workspace = true, features = [\"testkit\"], optional = true }"
    ));

    let lib = read_workspace_file("crates/aether-testing/testkit/src/lib.rs").replace("\r\n", "\n");
    assert!(
        lib.contains("#[cfg(feature = \"gateway\")]\nmod gateway;"),
        "aether-testkit::gateway should be feature-gated"
    );
    assert!(
        lib.contains("#[cfg(feature = \"postgres\")]\nmod postgres;"),
        "the Postgres helper should be feature-gated"
    );

    let integration_manifest = read_workspace_file("crates/aether-testing/integration/Cargo.toml");
    assert!(integration_manifest
        .contains("aether-testkit = { workspace = true, features = [\"gateway\", \"postgres\"] }"));
}

#[test]
fn tunnel_feature_is_removed() {
    for removed_path in [
        "apps/aether-tunnel",
        "crates/aether-gateway/tunnel",
        "apps/aether-gateway/src/tunnel",
        "crates/aether-contracts/src/tunnel.rs",
        "crates/aether-contracts/src/tunnel_security.rs",
        "crates/aether-testing/testkit/src/tunnel.rs",
        "crates/aether-testing/integration/tests/tunnel_runtime_e2e.rs",
        ".github/workflows/build-tunnel.yml",
        "tests/tunnel_installer_config_security_test.sh",
    ] {
        assert!(
            !workspace_file_exists(removed_path),
            "removed tunnel component {removed_path} must not reappear"
        );
    }

    let workspace = read_workspace_file("Cargo.toml");
    let gateway_manifest = read_workspace_file("apps/aether-gateway/Cargo.toml");
    let lockfile = read_workspace_file("Cargo.lock");
    for forbidden in [
        "apps/aether-tunnel",
        "aether-tunnel",
        "aether_gateway_tunnel",
    ] {
        assert!(
            !workspace.contains(forbidden)
                && !gateway_manifest.contains(forbidden)
                && !lockfile.contains(forbidden),
            "workspace must not reference removed tunnel component {forbidden}"
        );
    }

    let gateway_lib = read_workspace_file("apps/aether-gateway/src/lib.rs");
    assert!(
        !gateway_lib.contains("mod tunnel") && !gateway_lib.contains("crate::tunnel"),
        "gateway must not declare a tunnel module"
    );

    let env_example = read_workspace_file(".env.example");
    assert!(
        !env_example.contains("AETHER_TUNNEL_"),
        ".env.example must not expose removed AETHER_TUNNEL_* variables"
    );
}

#[test]
fn legacy_ai_pipeline_identifiers_are_removed() {
    let forbidden = [
        "aether-ai-pipeline",
        "aether_ai_pipeline",
        "ai_pipeline::",
        "ai_pipeline_api",
        "PipelineFinalizeError",
    ];
    let violations = [
        "apps/aether-gateway/src",
        "crates/aether-ai/serving/src",
        "crates/aether-ai/formats/src",
    ]
    .into_iter()
    .flat_map(|root| source_files(&workspace_root().join(root)))
    .filter(|(path, _)| !path.contains("/tests/"))
    .filter_map(|(path, source)| {
        let hits = forbidden
            .iter()
            .filter(|pattern| source.contains(**pattern))
            .copied()
            .collect::<Vec<_>>();
        (!hits.is_empty()).then(|| format!("{path} -> {}", hits.join(", ")))
    })
    .collect::<Vec<_>>();

    assert!(
        violations.is_empty(),
        "legacy AI pipeline identifiers must not remain in active code:\n{}",
        violations.join("\n")
    );

    let workspace = read_workspace_file("Cargo.toml");
    let gateway_manifest = read_workspace_file("apps/aether-gateway/Cargo.toml");
    assert!(!workspace.contains("aether-ai-pipeline"));
    assert!(!gateway_manifest.contains("aether-ai-pipeline"));
}

/// PostgreSQL's `EXTRACT(EPOCH FROM ts)` returns seconds, yet the Postgres
/// adapter used to alias that value `*_unix_ms` without multiplying by 1000, so
/// consumers that trusted the name read seconds as milliseconds. The staged
/// migration fixes the projections file by file.
///
/// This is the ratchet around that migration: the known-bad sites are recorded
/// in `apps/aether-gateway/tests/sql_epoch_alias_allowlist.txt`, and the test
/// fails both when a projection exists that the baseline does not cover (new
/// code cannot add one) and when a baseline line has no matching projection
/// (fixing a site forces deleting its line, so the baseline can only shrink).
#[test]
fn sql_epoch_projections_do_not_alias_seconds_as_unix_ms() {
    let scan = SqlEpochAliasScan::new();
    let mut sites = Vec::new();
    for (path, source) in
        source_files_with_extensions(&workspace_root().join(POSTGRES_ADAPTER_SRC), &["rs", "sql"])
    {
        for (line, alias) in scan.violations(&source) {
            sites.push((path.clone(), alias, line));
        }
    }

    let found = sites
        .iter()
        .map(|(path, alias, _)| (path.clone(), alias.clone()))
        .collect::<Vec<_>>();
    let (unexplained, stale) =
        split_against_allowlist(&found, read_allowlist_entries(SQL_EPOCH_ALIAS_ALLOWLIST));

    let unexplained_report = unexplained
        .iter()
        .map(|(path, alias)| {
            let lines = sites
                .iter()
                .filter(|(site_path, site_alias, _)| site_path == path && site_alias == alias)
                .map(|(_, _, line)| line.to_string())
                .collect::<Vec<_>>();
            format!(
                "  {path}:{} -> AS {alias} hands out epoch seconds",
                lines.join(",")
            )
        })
        .collect::<Vec<_>>();

    assert!(
        unexplained.is_empty(),
        "`EXTRACT(EPOCH ...)` returns seconds, so a `*_unix_ms` alias without `* 1000` \
         hands consumers seconds under a millisecond name; fix these projections instead \
         of extending {SQL_EPOCH_ALIAS_ALLOWLIST}:\n{}",
        unexplained_report.join("\n")
    );
    assert!(
        stale.is_empty(),
        "{SQL_EPOCH_ALIAS_ALLOWLIST} still lists projections that no longer exist; delete \
         these lines so the baseline can only shrink:\n{}",
        describe_entries(&stale)
    );
}

/// `stored_timestamp_unix_secs` guesses whether a `*_unix_ms` value really holds
/// seconds or milliseconds, and it exists only because the SQL adapters alias
/// epoch seconds as milliseconds. Once the staged migration has fixed those
/// projections the helper has to be deleted rather than kept as a safety net
/// that hides the next unit mistake.
///
/// Same ratchet shape as the SQL guard: the single definition that exists today
/// is recorded in `apps/aether-gateway/tests/unit_helpers_allowlist.txt`, and the
/// test fails when a definition exists that the allowlist does not cover or when
/// an allowlist line outlives its definition.
#[test]
fn legacy_stored_timestamp_unix_secs_helper_only_shrinks() {
    let mut found = Vec::new();
    for (path, source) in source_files(&workspace_root().join("crates")) {
        for helper in LEGACY_UNIT_HELPERS {
            // Matched with the parameter list so a prose mention of the helper
            // does not count as a definition.
            let needle = format!("fn {helper}(");
            for _ in 0..source.matches(needle.as_str()).count() {
                found.push((path.clone(), helper.to_string()));
            }
        }
    }

    let allowlist = read_allowlist_entries(UNIT_HELPER_ALLOWLIST);
    assert!(
        allowlist.len() <= 1,
        "{UNIT_HELPER_ALLOWLIST} is a removal ratchet: it may hold at most the single \
         known-bad helper definition, never a growing list:\n{}",
        describe_entries(&allowlist)
    );

    let (unexplained, stale) = split_against_allowlist(&found, allowlist);
    assert!(
        unexplained.is_empty(),
        "these compatibility helpers exist only because `*_unix_ms` values may hold seconds \
         and must not be reintroduced:\n{}",
        describe_entries(&unexplained)
    );
    assert!(
        stale.is_empty(),
        "{UNIT_HELPER_ALLOWLIST} still lists helper definitions that no longer exist; delete \
         these lines:\n{}",
        describe_entries(&stale)
    );
}

#[test]
fn jagged_time_cast_detector_only_flags_casts_on_the_accessor() {
    // Positive: the cast applies to the accessor's own result.
    assert_eq!(
        jagged_time_cast_offenders("let a = x.timestamp() as i64;"),
        vec![1]
    );
    assert_eq!(
        jagged_time_cast_offenders("let a = (now - then).num_seconds() as u64;"),
        vec![1]
    );

    // Negative: the cast belongs to a neighbouring expression, so the time value
    // itself is untouched.
    assert!(jagged_time_cast_offenders("if a.timestamp_millis() < b as i64 {}").is_empty());
    assert!(jagged_time_cast_offenders("d.num_days() + 1 != days.len() as i64").is_empty());

    // Negative: `as f64` is a documented exception, and `i128::from` is the
    // width-safe spelling the guard wants people to use.
    assert!(jagged_time_cast_offenders("let a = x.num_seconds() as f64;").is_empty());
    assert!(jagged_time_cast_offenders("let a = i128::from(d.num_days());").is_empty());

    // Negative: fixtures legitimately build raw epoch values.
    assert!(jagged_time_cast_offenders(
        "fn f() {}\n#[cfg(test)]\nmod t { fn g() { x.timestamp() as u64; } }"
    )
    .is_empty());
}

/// Every column a decoder reads by name must be a name its SQL actually produces.
///
/// This is the only check that catches the `try_get("created_at")` vs
/// `AS created_at_unix_secs` class of bug: it is invisible to the compiler
/// (runtime `sqlx::query`), and the DB-gated tests that would hit it are skipped
/// without a database.
#[test]
fn sql_projections_produce_the_columns_the_decoders_read() {
    let mut offenders = Vec::new();
    for root in ["crates", "apps"] {
        for (relative, source) in source_files(&workspace_root().join(root)) {
            if is_test_source(&relative) {
                continue;
            }
            let bundle = module_source_bundle(&workspace_root().join(&relative), &source);
            for finding in decoded_names_missing_from_aliases(&bundle) {
                offenders.push(format!("  {relative}: {finding}"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "a decoder reads a column name that its SQL never produces under that name. \
         Either the projection still aliases `<name>_unix_secs`/`_unix_ms`, or the decoder \
         was renamed and the alias was not. `sqlx` reports this as `ColumnNotFound` at \
         runtime, only on the affected path:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn epoch_alias_detector_matches_only_the_broken_pairing() {
    // Positive: the projection aliases the epoch form, the decoder reads the base.
    let broken = "const SQL: &str = \"SELECT CAST(EXTRACT(EPOCH FROM created_at) AS BIGINT) AS created_at_unix_secs\";\n\
                  fn f(row: PgRow) { let x = row.try_get(\"created_at\"); }";
    assert_eq!(decoded_names_missing_from_aliases(broken).len(), 1);

    // Negative: decoder and alias agree.
    let consistent = "const SQL: &str = \"SELECT 1 AS created_at_unix_secs\";\n\
                      fn f(row: PgRow) { let x = row.try_get(\"created_at_unix_secs\"); }";
    assert!(decoded_names_missing_from_aliases(consistent).is_empty());

    // Negative: the file also produces the plain name, so the read is legitimate.
    let both = "const A: &str = \"SELECT 1 AS created_at_unix_secs\";\n\
                const B: &str = \"RETURNING created_at AS created_at\";\n\
                fn f(row: PgRow) { let x = row.try_get(\"created_at\"); }";
    assert!(decoded_names_missing_from_aliases(both).is_empty());

    // Negative: no epoch alias at all — nothing to contradict.
    let plain = "fn f(row: PgRow) { let x = row.try_get(\"created_at\"); }";
    assert!(decoded_names_missing_from_aliases(plain).is_empty());

    // Positive: the pairing is split across an `include_str!` boundary, which is
    // how the real bug looked (`mod.rs` decodes, `queries/x.sql` projects).
    let included = std::env::temp_dir().join("aether_guard_epoch_alias.sql");
    std::fs::write(
        &included,
        "RETURNING request_id, CAST(EXTRACT(EPOCH FROM created_at) AS BIGINT) AS created_at_unix_secs",
    )
    .expect("temp sql should be writable");
    let module = std::env::temp_dir().join("aether_guard_module.rs");
    let source = "const SQL: &str = include_str!(\"aether_guard_epoch_alias.sql\");\n\
                  fn f(row: PgRow) { let x = row.try_get(\"created_at\"); }";
    let bundle = module_source_bundle(&module, source);
    assert_eq!(
        decoded_names_missing_from_aliases(&bundle).len(),
        1,
        "an epoch alias pulled in by include_str! must still be matched against the decoder"
    );
}

/// A time value must never be narrowed with `as`.
///
/// `as` on a scalar cast is the mechanism behind the original bug: `u64::MAX as
/// i64` is `-1`, which reaches `DateTime::from_timestamp` as 1969 rather than as
/// an error. Every conversion out of an instant therefore names its intent —
/// `i64::try_from(..)` or `.try_to_datetime()` — so an out-of-range value stays a
/// visible failure instead of becoming a plausible-looking date.
///
/// `as f64` is not flagged: it is lossless across the whole representable range
/// and several call sites need a float duration.
#[test]
fn time_values_are_never_narrowed_with_as_casts() {
    let mut offenders = Vec::new();
    for root in ["crates", "apps"] {
        for (path, source) in source_files(&workspace_root().join(root)) {
            if is_test_source(&path) {
                continue;
            }
            for line in jagged_time_cast_offenders(&source) {
                offenders.push(format!("  {path}:{line}"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "a `chrono` accessor is cast with `as`, which wraps instead of failing. Use \
         `i64::try_from(value)` / `u64::try_from(value)` and propagate the error, or \
         `value.try_to_datetime()` when converting a raw epoch count. `as f64` is allowed; \
         integer targets are not:\n{}",
        offenders.join("\n")
    );
}

/// RFC 3339 only allows two timestamps to be compared as strings when every
/// producer spells the zone suffix the same way. `chrono`'s default renderer
/// writes UTC as `+00:00`, while `to_rfc3339_opts(SecondsFormat::*, true)` writes
/// `Z`, so two endpoints printing different spellings of the same instant sort
/// wrongly against each other.
///
/// The sanctioned boundary renderers live in `aether_contracts::unix_time`:
///
/// * `rfc3339_utc(DateTime<Utc>)` — the default for any instant;
/// * `rfc3339_utc_opt(Option<DateTime<Utc>>)` — the same for an optional instant;
/// * `rfc3339_with_offset(DateTime<Tz>)` — **only** for a calendar label in a
///   caller-requested time zone, where printing `Z` would move the calendar date
///   (a monthly bucket end in `Asia/Shanghai` must stay
///   `…T00:00:00+08:00`, not become the previous day in `Z`).
///
/// This test bans the default renderer rather than ratcheting it: any new
/// `.to_rfc3339()` call fails here.
///
/// The scan is a text scan, not a Rust parse:
///
/// * It counts the literal `.to_rfc3339()`. `.to_rfc3339_opts(` has a different
///   spelling and is never matched, so a call site that reaches for
///   `to_rfc3339_opts` directly bypasses this guard entirely; a call written with
///   anything between the name and the argument list (a comment, a newline) would
///   also be invisible.
/// * Receivers whose preceding window mentions `UnixSecs` or `UnixMillis` are
///   skipped: those contract types already render `Z`.
/// * The skip rules are path based, so a `#[cfg(test)]` module that lives inside a
///   production file *is* scanned along with the code above it. Test files
///   themselves are not: a fixture may legitimately build an offset-carrying
///   string to feed a parser.
#[test]
fn rfc3339_output_uses_one_of_the_sanctioned_renderers() {
    let mut offenders = Vec::new();
    for root in ["crates", "apps"] {
        for (path, source) in source_files(&workspace_root().join(root)) {
            if is_test_source(&path) {
                continue;
            }
            for line in default_rfc3339_lines(&source) {
                offenders.push(format!("  {path}:{line}"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "`.to_rfc3339()` renders UTC as `+00:00`, which does not sort against the `Z` form the \
         rest of the workspace uses. Render with `aether_contracts::rfc3339_utc` / \
         `rfc3339_utc_opt`, or with `rfc3339_with_offset` when the value is a calendar label in a \
         caller-requested time zone:\n{}",
        offenders.join("\n")
    );
}
