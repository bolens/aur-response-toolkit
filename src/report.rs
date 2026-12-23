use crate::config::atomic_write;
use crate::inspection::{self, Bounded};
use crate::integrity;
use crate::ioc;
use crate::model::{Campaign, ScanState};
use crate::support::clock::LocalTime;
use crate::support::json::Json;
use crate::VERSION;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn object(members: Vec<(&str, Json)>) -> Json {
    Json::Object(
        members
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

pub fn severity(code: i32) -> &'static str {
    match code {
        1 => "critical",
        2 => "warning",
        3 => "insufficient",
        _ => "clean",
    }
}

pub fn sha256(path: &Path) -> Option<String> {
    match inspection::sha256(path, inspection::MAX_ARTIFACT_BYTES).ok()? {
        Bounded::Value(hash) => Some(hash),
        Bounded::Oversize => None,
    }
}

fn hostname() -> String {
    std::env::var("HOSTNAME").unwrap_or_else(|_| {
        fs::read_to_string("/etc/hostname")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default()
    })
}

pub fn write_summary(
    reports_dir: &Path,
    state: &ScanState,
    exit_code: i32,
    lists: &[(Campaign, &Path)],
) -> io::Result<PathBuf> {
    let manifest = lists
        .iter()
        .find_map(|(_, path)| path.parent()?.parent())
        .and_then(|data| integrity::load(&data.join("integrity.toml")).ok());
    write_summary_with_manifest(
        reports_dir,
        state,
        exit_code,
        lists,
        manifest.as_ref(),
        &LocalTime::now(),
    )
}

pub fn write_summary_with_manifest(
    reports_dir: &Path,
    state: &ScanState,
    exit_code: i32,
    lists: &[(Campaign, &Path)],
    manifest: Option<&integrity::Manifest>,
    now: &LocalTime,
) -> io::Result<PathBuf> {
    fs::create_dir_all(reports_dir)?;
    let list_hash = |campaign| {
        lists
            .iter()
            .find(|(candidate, _)| *candidate == campaign)
            .and_then(|(_, path)| sha256(path))
    };
    let mut campaigns = Vec::new();
    for campaign in Campaign::ALL {
        let provenance = campaign.provenance();
        let (observed_start, observed_end) = campaign.observed_window();
        let (scan_start, scan_end, _) = campaign.window();
        let expected = manifest.and_then(|manifest| manifest.lists.get(campaign.slug()).cloned());
        campaigns.push(object(vec![
            ("slug", Json::text(campaign.slug())),
            ("source", Json::text(provenance.source)),
            ("retrieved", Json::text(provenance.retrieved)),
            ("observed_start", Json::text(observed_start)),
            ("observed_end", Json::text(observed_end)),
            ("scan_start", Json::text(scan_start)),
            ("scan_end", Json::text(scan_end)),
            ("list_sha256", Json::optional(list_hash(campaign))),
            ("expected_list_sha256", Json::optional(expected)),
        ]));
    }
    let mut findings = Vec::new();
    for (category, items) in &state.findings {
        let items = items.iter().map(|item| Json::text(item)).collect();
        findings.push((category.clone(), Json::List(items)));
    }
    let coverage_complete = !state.insufficient
        && state.counters.insufficient_data == 0
        && state.counters.roots_unreadable == 0
        && state.counters.files_skipped_oversize == 0
        && state.counters.runtime_adapters_unavailable == 0;
    let report_file = state
        .report_file
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut members = vec![
        ("timestamp", Json::Text(now.iso())),
        ("version", Json::text(VERSION)),
        ("host", Json::Text(hostname())),
        ("exit_code", Json::number(exit_code)),
        ("severity", Json::text(severity(exit_code))),
        (
            "ioc_registry_version",
            Json::text(ioc::IOC_REGISTRY_VERSION),
        ),
        ("ioc_registry_sha256", Json::Text(ioc::registry_sha256())),
        ("coverage_complete", Json::Bool(coverage_complete)),
    ];
    for (name, value) in state.counters.entries() {
        members.push((name, Json::number(value)));
    }
    let hash = |campaign| Json::optional(list_hash(campaign));
    members.extend([
        ("report_file", Json::Text(report_file)),
        ("list_sha256", hash(Campaign::AtomicArch)),
        ("chaos_rat_list_sha256", hash(Campaign::ChaosRat)),
        ("shai_hulud_list_sha256", hash(Campaign::ShaiHulud)),
        (
            "openconnect_sso_list_sha256",
            hash(Campaign::OpenconnectSso),
        ),
        (
            "openconnect_sso_list_source",
            Json::text("gist-firstp1ck:3ea306410a8894d28806a1629c67e825+arch-aur-general"),
        ),
        ("openconnect_sso_list_retrieved", Json::text("2026-08-24")),
        (
            "browsh_linux_utils_list_sha256",
            hash(Campaign::BrowshLinuxUtils),
        ),
        ("xsnow_worm_list_sha256", hash(Campaign::XsnowWorm)),
        ("xeactor_list_sha256", hash(Campaign::Xeactor)),
        ("campaigns", Json::List(campaigns)),
        ("findings", Json::Object(findings)),
    ]);
    let bytes = object(members).to_pretty().into_bytes();
    let path = reports_dir.join("latest-summary.json");
    atomic_write(&path, &bytes)?;
    atomic_write(&reports_dir.join(".scan-findings.json"), &bytes)?;
    Ok(path)
}

pub fn write_findings(
    reports_dir: &Path,
    findings: &BTreeMap<String, BTreeSet<String>>,
) -> io::Result<()> {
    let mut text = String::new();
    for (category, items) in findings {
        for item in items {
            text.push_str(category);
            text.push('\t');
            text.push_str(item);
            text.push('\n');
        }
    }
    atomic_write(&reports_dir.join(".scan-findings.list"), text.as_bytes())
}

pub fn write_state(reports_dir: &Path, state: &ScanState) -> io::Result<()> {
    let mut values = state
        .counters
        .entries()
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<BTreeMap<_, _>>();
    values.insert("compromised".into(), u64::from(state.compromise));
    let text = values
        .into_iter()
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect::<String>();
    atomic_write(&reports_dir.join(".scan-state"), text.as_bytes())
}
