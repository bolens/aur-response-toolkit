use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::Campaign;
use crate::support::toml::{self, Table};

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub dev_root: Option<PathBuf>,
    pub deps_search_paths: Vec<PathBuf>,
    pub helper_cache_roots: Vec<PathBuf>,
    pub makepkg_build_dirs: Vec<PathBuf>,
    pub pamac_build_globs: Vec<String>,
    pub pacman_log_dir: Option<PathBuf>,
    pub pacman_local_dir: Option<PathBuf>,
    pub history_helpers: Option<String>,
    pub atomic_arch_list_file: Option<PathBuf>,
    pub list_max_age_days: Option<u64>,
    pub list_url_arch: Option<String>,
    pub list_url_cscs: Option<String>,
    pub list_url_extra: Option<String>,
    pub similar_heuristics_pattern: Option<String>,
    pub similar_heuristics_noise_pattern: Option<String>,
    pub enable_chaos_rat: Option<bool>,
    pub chaos_rat_url_arch: Option<String>,
    pub chaos_rat_url_community: Option<String>,
    pub chaos_rat_url_extra: Option<String>,
    pub chaos_rat_list_file: Option<PathBuf>,
    pub enable_shai_hulud: Option<bool>,
    pub shai_hulud_list_file: Option<PathBuf>,
    pub shai_hulud_url: Option<String>,
    pub shai_hulud_window_log_re: Option<String>,
    pub shai_hulud_window_install_days_re: Option<String>,
    pub shai_hulud_window_install_month: Option<String>,
    pub shai_hulud_window_label: Option<String>,
    pub enable_openconnect_sso: Option<bool>,
    pub openconnect_sso_list_file: Option<PathBuf>,
    pub openconnect_sso_url: Option<String>,
    pub enable_browsh_linux_utils: Option<bool>,
    pub browsh_linux_utils_list_file: Option<PathBuf>,
    pub browsh_linux_utils_url: Option<String>,
    pub enable_xsnow_worm: Option<bool>,
    pub xsnow_worm_list_file: Option<PathBuf>,
    pub xsnow_worm_url: Option<String>,
    pub enable_xeactor: Option<bool>,
    pub xeactor_list_file: Option<PathBuf>,
    pub xeactor_url: Option<String>,
    pub xeactor_window_log_re: Option<String>,
    pub xeactor_window_label: Option<String>,
    pub reports_dir: Option<PathBuf>,
}

fn paths(texts: Vec<String>) -> Vec<PathBuf> {
    texts.into_iter().map(PathBuf::from).collect()
}

fn path_text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()))
}

fn path_texts(paths: &[PathBuf]) -> Result<Vec<String>, String> {
    paths.iter().map(|path| path_text(path)).collect()
}

fn put_text(output: &mut String, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        output.push_str(&format!("{key} = {}\n", toml::quote(value)));
    }
}

fn put_path(output: &mut String, key: &str, value: &Option<PathBuf>) -> Result<(), String> {
    if let Some(value) = value {
        put_text(output, key, &Some(path_text(value)?));
    }
    Ok(())
}

fn put_plain<T: std::fmt::Display>(output: &mut String, key: &str, value: &Option<T>) {
    if let Some(value) = value {
        output.push_str(&format!("{key} = {value}\n"));
    }
}

fn put_list(output: &mut String, key: &str, values: &[String]) {
    let quoted: Vec<String> = values.iter().map(|value| toml::quote(value)).collect();
    output.push_str(&format!("{key} = [{}]\n", quoted.join(", ")));
}

impl Config {
    fn from_toml(input: &str) -> Result<Self, String> {
        let table: Table = toml::parse(input)?;
        Ok(Self {
            dev_root: table.text("dev_root")?.map(PathBuf::from),
            deps_search_paths: paths(table.texts("deps_search_paths")?),
            helper_cache_roots: paths(table.texts("helper_cache_roots")?),
            makepkg_build_dirs: paths(table.texts("makepkg_build_dirs")?),
            pamac_build_globs: table.texts("pamac_build_globs")?,
            pacman_log_dir: table.text("pacman_log_dir")?.map(PathBuf::from),
            pacman_local_dir: table.text("pacman_local_dir")?.map(PathBuf::from),
            history_helpers: table.text("history_helpers")?,
            atomic_arch_list_file: table.text("atomic_arch_list_file")?.map(PathBuf::from),
            list_max_age_days: table.unsigned("list_max_age_days")?,
            list_url_arch: table.text("list_url_arch")?,
            list_url_cscs: table.text("list_url_cscs")?,
            list_url_extra: table.text("list_url_extra")?,
            similar_heuristics_pattern: table.text("similar_heuristics_pattern")?,
            similar_heuristics_noise_pattern: table.text("similar_heuristics_noise_pattern")?,
            enable_chaos_rat: table.boolean("enable_chaos_rat")?,
            chaos_rat_url_arch: table.text("chaos_rat_url_arch")?,
            chaos_rat_url_community: table.text("chaos_rat_url_community")?,
            chaos_rat_url_extra: table.text("chaos_rat_url_extra")?,
            chaos_rat_list_file: table.text("chaos_rat_list_file")?.map(PathBuf::from),
            enable_shai_hulud: table.boolean("enable_shai_hulud")?,
            shai_hulud_list_file: table.text("shai_hulud_list_file")?.map(PathBuf::from),
            shai_hulud_url: table.text("shai_hulud_url")?,
            shai_hulud_window_log_re: table.text("shai_hulud_window_log_re")?,
            shai_hulud_window_install_days_re: table.text("shai_hulud_window_install_days_re")?,
            shai_hulud_window_install_month: table.text("shai_hulud_window_install_month")?,
            shai_hulud_window_label: table.text("shai_hulud_window_label")?,
            enable_openconnect_sso: table.boolean("enable_openconnect_sso")?,
            openconnect_sso_list_file: table.text("openconnect_sso_list_file")?.map(PathBuf::from),
            openconnect_sso_url: table.text("openconnect_sso_url")?,
            enable_browsh_linux_utils: table.boolean("enable_browsh_linux_utils")?,
            browsh_linux_utils_list_file: table
                .text("browsh_linux_utils_list_file")?
                .map(PathBuf::from),
            browsh_linux_utils_url: table.text("browsh_linux_utils_url")?,
            enable_xsnow_worm: table.boolean("enable_xsnow_worm")?,
            xsnow_worm_list_file: table.text("xsnow_worm_list_file")?.map(PathBuf::from),
            xsnow_worm_url: table.text("xsnow_worm_url")?,
            enable_xeactor: table.boolean("enable_xeactor")?,
            xeactor_list_file: table.text("xeactor_list_file")?.map(PathBuf::from),
            xeactor_url: table.text("xeactor_url")?,
            xeactor_window_log_re: table.text("xeactor_window_log_re")?,
            xeactor_window_label: table.text("xeactor_window_label")?,
            reports_dir: table.text("reports_dir")?.map(PathBuf::from),
        })
    }

    fn to_toml(&self) -> Result<String, String> {
        let mut output = String::new();
        put_path(&mut output, "dev_root", &self.dev_root)?;
        put_list(
            &mut output,
            "deps_search_paths",
            &path_texts(&self.deps_search_paths)?,
        );
        put_list(
            &mut output,
            "helper_cache_roots",
            &path_texts(&self.helper_cache_roots)?,
        );
        put_list(
            &mut output,
            "makepkg_build_dirs",
            &path_texts(&self.makepkg_build_dirs)?,
        );
        put_list(&mut output, "pamac_build_globs", &self.pamac_build_globs);
        put_path(&mut output, "pacman_log_dir", &self.pacman_log_dir)?;
        put_path(&mut output, "pacman_local_dir", &self.pacman_local_dir)?;
        put_text(&mut output, "history_helpers", &self.history_helpers);
        put_path(
            &mut output,
            "atomic_arch_list_file",
            &self.atomic_arch_list_file,
        )?;
        put_plain(&mut output, "list_max_age_days", &self.list_max_age_days);
        put_text(&mut output, "list_url_arch", &self.list_url_arch);
        put_text(&mut output, "list_url_cscs", &self.list_url_cscs);
        put_text(&mut output, "list_url_extra", &self.list_url_extra);
        put_text(
            &mut output,
            "similar_heuristics_pattern",
            &self.similar_heuristics_pattern,
        );
        put_text(
            &mut output,
            "similar_heuristics_noise_pattern",
            &self.similar_heuristics_noise_pattern,
        );
        put_plain(&mut output, "enable_chaos_rat", &self.enable_chaos_rat);
        put_text(&mut output, "chaos_rat_url_arch", &self.chaos_rat_url_arch);
        put_text(
            &mut output,
            "chaos_rat_url_community",
            &self.chaos_rat_url_community,
        );
        put_text(
            &mut output,
            "chaos_rat_url_extra",
            &self.chaos_rat_url_extra,
        );
        put_path(
            &mut output,
            "chaos_rat_list_file",
            &self.chaos_rat_list_file,
        )?;
        put_plain(&mut output, "enable_shai_hulud", &self.enable_shai_hulud);
        put_path(
            &mut output,
            "shai_hulud_list_file",
            &self.shai_hulud_list_file,
        )?;
        put_text(&mut output, "shai_hulud_url", &self.shai_hulud_url);
        put_text(
            &mut output,
            "shai_hulud_window_log_re",
            &self.shai_hulud_window_log_re,
        );
        put_text(
            &mut output,
            "shai_hulud_window_install_days_re",
            &self.shai_hulud_window_install_days_re,
        );
        put_text(
            &mut output,
            "shai_hulud_window_install_month",
            &self.shai_hulud_window_install_month,
        );
        put_text(
            &mut output,
            "shai_hulud_window_label",
            &self.shai_hulud_window_label,
        );
        put_plain(
            &mut output,
            "enable_openconnect_sso",
            &self.enable_openconnect_sso,
        );
        put_path(
            &mut output,
            "openconnect_sso_list_file",
            &self.openconnect_sso_list_file,
        )?;
        put_text(
            &mut output,
            "openconnect_sso_url",
            &self.openconnect_sso_url,
        );
        put_plain(
            &mut output,
            "enable_browsh_linux_utils",
            &self.enable_browsh_linux_utils,
        );
        put_path(
            &mut output,
            "browsh_linux_utils_list_file",
            &self.browsh_linux_utils_list_file,
        )?;
        put_text(
            &mut output,
            "browsh_linux_utils_url",
            &self.browsh_linux_utils_url,
        );
        put_plain(&mut output, "enable_xsnow_worm", &self.enable_xsnow_worm);
        put_path(
            &mut output,
            "xsnow_worm_list_file",
            &self.xsnow_worm_list_file,
        )?;
        put_text(&mut output, "xsnow_worm_url", &self.xsnow_worm_url);
        put_plain(&mut output, "enable_xeactor", &self.enable_xeactor);
        put_path(&mut output, "xeactor_list_file", &self.xeactor_list_file)?;
        put_text(&mut output, "xeactor_url", &self.xeactor_url);
        put_text(
            &mut output,
            "xeactor_window_log_re",
            &self.xeactor_window_log_re,
        );
        put_text(
            &mut output,
            "xeactor_window_label",
            &self.xeactor_window_label,
        );
        put_path(&mut output, "reports_dir", &self.reports_dir)?;
        Ok(output)
    }

    pub fn campaign_enabled(&self, campaign: Campaign) -> bool {
        match campaign {
            Campaign::AtomicArch => true,
            Campaign::ChaosRat => self.enable_chaos_rat == Some(true),
            Campaign::ShaiHulud => self.enable_shai_hulud == Some(true),
            Campaign::OpenconnectSso => self.enable_openconnect_sso == Some(true),
            Campaign::BrowshLinuxUtils => self.enable_browsh_linux_utils == Some(true),
            Campaign::XsnowWorm => self.enable_xsnow_worm == Some(true),
            Campaign::Xeactor => self.enable_xeactor == Some(true),
        }
    }

    pub fn campaign_list_file(&self, campaign: Campaign) -> Option<PathBuf> {
        match campaign {
            Campaign::AtomicArch => self.atomic_arch_list_file.clone(),
            Campaign::ChaosRat => self.chaos_rat_list_file.clone(),
            Campaign::ShaiHulud => self.shai_hulud_list_file.clone(),
            Campaign::OpenconnectSso => self.openconnect_sso_list_file.clone(),
            Campaign::BrowshLinuxUtils => self.browsh_linux_utils_list_file.clone(),
            Campaign::XsnowWorm => self.xsnow_worm_list_file.clone(),
            Campaign::Xeactor => self.xeactor_list_file.clone(),
        }
    }
}

#[derive(Debug)]
pub struct LoadedConfig {
    pub config: Config,
}

fn env_bool(key: &str) -> Option<bool> {
    env::var(key)
        .ok()
        .map(|value| matches!(value.as_str(), "1" | "true" | "yes"))
}

fn apply_environment(config: &mut Config) {
    macro_rules! path {
        ($field:ident, $key:literal) => {
            if let Some(value) = env::var_os($key) {
                config.$field = Some(PathBuf::from(value));
            }
        };
    }
    macro_rules! string {
        ($field:ident, $key:literal) => {
            if let Ok(value) = env::var($key) {
                config.$field = Some(value);
            }
        };
    }
    path!(dev_root, "AUR_DEV_ROOT");
    path!(pacman_log_dir, "AUR_PACMAN_LOG_DIR");
    path!(pacman_local_dir, "AUR_PACMAN_LOCAL_DIR");
    path!(atomic_arch_list_file, "AUR_ATOMIC_ARCH_LIST_FILE");
    path!(chaos_rat_list_file, "AUR_CHAOS_RAT_LIST_FILE");
    path!(shai_hulud_list_file, "AUR_SHAI_HULUD_LIST_FILE");
    path!(openconnect_sso_list_file, "AUR_OPENCONNECT_SSO_LIST_FILE");
    path!(
        browsh_linux_utils_list_file,
        "AUR_BROWSH_LINUX_UTILS_LIST_FILE"
    );
    path!(xeactor_list_file, "AUR_XEACTOR_LIST_FILE");
    path!(xsnow_worm_list_file, "AUR_XSNOW_WORM_LIST_FILE");
    path!(reports_dir, "AUR_REPORTS_DIR");
    string!(history_helpers, "AUR_HISTORY_HELPERS");
    string!(list_url_arch, "AUR_LIST_URL_ARCH");
    string!(list_url_cscs, "AUR_LIST_URL_CSCS");
    string!(list_url_extra, "AUR_LIST_URL_EXTRA");
    string!(similar_heuristics_pattern, "AUR_SIMILAR_HEURISTICS_PATTERN");
    string!(chaos_rat_url_arch, "AUR_CHAOS_RAT_URL_ARCH");
    string!(chaos_rat_url_community, "AUR_CHAOS_RAT_URL_COMMUNITY");
    string!(chaos_rat_url_extra, "AUR_CHAOS_RAT_URL_EXTRA");
    string!(shai_hulud_url, "AUR_SHAI_HULUD_URL");
    string!(shai_hulud_window_log_re, "AUR_SHAI_HULUD_WINDOW_LOG_RE");
    string!(
        shai_hulud_window_install_days_re,
        "AUR_SHAI_HULUD_WINDOW_INSTALL_DAYS_RE"
    );
    string!(
        shai_hulud_window_install_month,
        "AUR_SHAI_HULUD_WINDOW_INSTALL_MONTH"
    );
    string!(shai_hulud_window_label, "AUR_SHAI_HULUD_WINDOW_LABEL");
    string!(openconnect_sso_url, "AUR_OPENCONNECT_SSO_URL");
    string!(browsh_linux_utils_url, "AUR_BROWSH_LINUX_UTILS_URL");
    string!(xeactor_url, "AUR_XEACTOR_URL");
    string!(xsnow_worm_url, "AUR_XSNOW_WORM_URL");
    string!(xeactor_window_log_re, "AUR_XEACTOR_WINDOW_LOG_RE");
    string!(xeactor_window_label, "AUR_XEACTOR_WINDOW_LABEL");
    if let Ok(value) = env::var("AUR_LIST_MAX_AGE_DAYS") {
        config.list_max_age_days = value.parse().ok();
    }
    config.enable_chaos_rat = env_bool("AUR_ENABLE_CHAOS_RAT").or(config.enable_chaos_rat);
    config.enable_shai_hulud = env_bool("AUR_ENABLE_SHAI_HULUD").or(config.enable_shai_hulud);
    config.enable_openconnect_sso =
        env_bool("AUR_ENABLE_OPENCONNECT_SSO").or(config.enable_openconnect_sso);
    config.enable_browsh_linux_utils =
        env_bool("AUR_ENABLE_BROWSH_LINUX_UTILS").or(config.enable_browsh_linux_utils);
    config.enable_xeactor = env_bool("AUR_ENABLE_XEACTOR").or(config.enable_xeactor);
    config.enable_xsnow_worm = env_bool("AUR_ENABLE_XSNOW_WORM").or(config.enable_xsnow_worm);
    if let Some(value) = env::var_os("AUR_DEPS_SEARCH_PATHS") {
        config.deps_search_paths = env::split_paths(&value).collect();
    }
    if let Some(value) = env::var_os("AUR_HELPER_CACHE_ROOTS") {
        config.helper_cache_roots = env::split_paths(&value).collect();
    }
}

fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
        .join("aur-response")
}

fn expand_home(value: &str) -> String {
    let home = home().to_string_lossy().into_owned();
    value
        .replace("${HOME}", &home)
        .replace("$HOME", &home)
        .replace('~', &home)
}

fn shell_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                ' ' | '\t' if !current.is_empty() => {
                    words.push(std::mem::take(&mut current));
                }
                ' ' | '\t' => {}
                '#' => break,
                ';' | '|' | '&' | '(' | ')' => {
                    return Err("executable Fish syntax is unsupported".into())
                }
                _ => current.push(ch),
            }
        }
    }
    if quote.is_some() {
        return Err("unterminated quote".into());
    }
    if !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

pub fn parse_legacy(input: &str) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let mut values = BTreeMap::new();
    let mut warnings = Vec::new();
    for (idx, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match shell_words(line) {
            Ok(words) if words.len() >= 4 && words[0] == "set" && words[1] == "-g" => {
                values.insert(
                    words[2].clone(),
                    words[3..].iter().map(|v| expand_home(v)).collect(),
                );
            }
            Ok(_) => warnings.push(format!(
                "config.fish:{}: expected `set -g NAME VALUE`",
                idx + 1
            )),
            Err(reason) => warnings.push(format!("config.fish:{}: {reason}", idx + 1)),
        }
    }
    (values, warnings)
}

fn bool_value(values: &BTreeMap<String, Vec<String>>, key: &str) -> Option<bool> {
    values
        .get(key)?
        .first()
        .map(|v| matches!(v.as_str(), "1" | "true" | "yes"))
}

fn first(values: &BTreeMap<String, Vec<String>>, key: &str) -> Option<String> {
    values.get(key)?.first().cloned()
}

fn legacy_config(values: &BTreeMap<String, Vec<String>>) -> Config {
    Config {
        dev_root: first(values, "AUR_DEV_ROOT").map(PathBuf::from),
        deps_search_paths: values
            .get("AUR_DEPS_SEARCH_PATHS")
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        helper_cache_roots: values
            .get("AUR_HELPER_CACHE_ROOTS")
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        makepkg_build_dirs: values
            .get("AUR_MAKEPKG_BUILD_DIRS")
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        pamac_build_globs: values
            .get("AUR_PAMAC_BUILD_GLOBS")
            .cloned()
            .unwrap_or_default(),
        pacman_log_dir: first(values, "AUR_PACMAN_LOG_DIR").map(PathBuf::from),
        pacman_local_dir: first(values, "AUR_PACMAN_LOCAL_DIR").map(PathBuf::from),
        history_helpers: first(values, "AUR_HISTORY_HELPERS"),
        atomic_arch_list_file: first(values, "AUR_ATOMIC_ARCH_LIST_FILE").map(PathBuf::from),
        list_max_age_days: first(values, "AUR_LIST_MAX_AGE_DAYS").and_then(|v| v.parse().ok()),
        list_url_arch: first(values, "AUR_LIST_URL_ARCH"),
        list_url_cscs: first(values, "AUR_LIST_URL_CSCS"),
        list_url_extra: first(values, "AUR_LIST_URL_EXTRA"),
        similar_heuristics_pattern: first(values, "AUR_SIMILAR_HEURISTICS_PATTERN"),
        similar_heuristics_noise_pattern: first(values, "AUR_SIMILAR_HEURISTICS_NOISE_PATTERN"),
        enable_chaos_rat: bool_value(values, "AUR_ENABLE_CHAOS_RAT"),
        chaos_rat_url_arch: first(values, "AUR_CHAOS_RAT_URL_ARCH"),
        chaos_rat_url_community: first(values, "AUR_CHAOS_RAT_URL_COMMUNITY"),
        chaos_rat_url_extra: first(values, "AUR_CHAOS_RAT_URL_EXTRA"),
        chaos_rat_list_file: first(values, "AUR_CHAOS_RAT_LIST_FILE").map(PathBuf::from),
        enable_shai_hulud: bool_value(values, "AUR_ENABLE_SHAI_HULUD"),
        shai_hulud_list_file: first(values, "AUR_SHAI_HULUD_LIST_FILE").map(PathBuf::from),
        shai_hulud_url: first(values, "AUR_SHAI_HULUD_URL"),
        shai_hulud_window_log_re: first(values, "AUR_SHAI_HULUD_WINDOW_LOG_RE"),
        shai_hulud_window_install_days_re: first(values, "AUR_SHAI_HULUD_WINDOW_INSTALL_DAYS_RE"),
        shai_hulud_window_install_month: first(values, "AUR_SHAI_HULUD_WINDOW_INSTALL_MONTH"),
        shai_hulud_window_label: first(values, "AUR_SHAI_HULUD_WINDOW_LABEL"),
        enable_openconnect_sso: bool_value(values, "AUR_ENABLE_OPENCONNECT_SSO"),
        openconnect_sso_list_file: first(values, "AUR_OPENCONNECT_SSO_LIST_FILE")
            .map(PathBuf::from),
        openconnect_sso_url: first(values, "AUR_OPENCONNECT_SSO_URL"),
        enable_browsh_linux_utils: bool_value(values, "AUR_ENABLE_BROWSH_LINUX_UTILS"),
        browsh_linux_utils_list_file: first(values, "AUR_BROWSH_LINUX_UTILS_LIST_FILE")
            .map(PathBuf::from),
        browsh_linux_utils_url: first(values, "AUR_BROWSH_LINUX_UTILS_URL"),
        enable_xsnow_worm: bool_value(values, "AUR_ENABLE_XSNOW_WORM"),
        xsnow_worm_list_file: first(values, "AUR_XSNOW_WORM_LIST_FILE").map(PathBuf::from),
        xsnow_worm_url: first(values, "AUR_XSNOW_WORM_URL"),
        enable_xeactor: bool_value(values, "AUR_ENABLE_XEACTOR"),
        xeactor_list_file: first(values, "AUR_XEACTOR_LIST_FILE").map(PathBuf::from),
        xeactor_url: first(values, "AUR_XEACTOR_URL"),
        xeactor_window_log_re: first(values, "AUR_XEACTOR_WINDOW_LOG_RE"),
        xeactor_window_label: first(values, "AUR_XEACTOR_WINDOW_LABEL"),
        reports_dir: None,
    }
}

pub fn load() -> Result<LoadedConfig, String> {
    load_from_dir(&config_dir())
}

pub fn load_from_dir(dir: &Path) -> Result<LoadedConfig, String> {
    let toml_path = dir.join("config.toml");
    if toml_path.exists() {
        let input =
            fs::read_to_string(&toml_path).map_err(|e| format!("{}: {e}", toml_path.display()))?;
        let mut config =
            Config::from_toml(&input).map_err(|e| format!("{}: {e}", toml_path.display()))?;
        apply_environment(&mut config);
        return Ok(LoadedConfig { config });
    }
    let mut config = Config::default();
    apply_environment(&mut config);
    Ok(LoadedConfig { config })
}

pub fn migrate(source: &Path, destination: &Path) -> Result<Vec<String>, String> {
    let input = fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let (values, warnings) = parse_legacy(&input);
    if !warnings.is_empty() {
        return Err(warnings.join("\n"));
    }
    let encoded = legacy_config(&values).to_toml()?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    atomic_write(destination, encoded.as_bytes()).map_err(|e| e.to_string())?;
    Ok(warnings)
}

pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let permissions = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Some(metadata.permissions()),
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "atomic destination must be a regular file",
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    loop {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{name}.tmp-{}-{sequence}", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = match options.open(&tmp) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file
            .write_all(data)
            .and_then(|()| match &permissions {
                Some(permissions) => file.set_permissions(permissions.clone()),
                None => Ok(()),
            })
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
}

// These need `tempfile`, which Rattle can't compile.
#[cfg(all(test, not(feature = "rattle")))]
mod atomic_write_tests {
    use super::atomic_write;
    use std::fs;
    use std::sync::{Arc, Barrier};
    use std::thread;

    #[test]
    fn concurrent_writers_publish_only_complete_values() {
        let working = tempfile::tempdir().unwrap();
        let destination = working.path().join("state");
        let barrier = Arc::new(Barrier::new(9));
        let mut writers = Vec::new();
        let values = (0..8)
            .map(|index| format!("writer-{index}\n").repeat(4096))
            .collect::<Vec<_>>();

        for value in values.clone() {
            let destination = destination.clone();
            let barrier = Arc::clone(&barrier);
            writers.push(thread::spawn(move || {
                barrier.wait();
                atomic_write(&destination, value.as_bytes())
            }));
        }
        barrier.wait();
        for writer in writers {
            writer.join().unwrap().unwrap();
        }

        let published = fs::read_to_string(destination).unwrap();
        assert!(values.contains(&published));
        assert_eq!(fs::read_dir(working.path()).unwrap().count(), 1);
    }
    #[cfg(unix)]
    #[test]
    fn atomic_replacement_preserves_private_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        atomic_write(&path, b"redacted").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let new_path = dir.path().join("new-state");
        atomic_write(&new_path, b"private").unwrap();
        assert_eq!(
            fs::metadata(&new_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
