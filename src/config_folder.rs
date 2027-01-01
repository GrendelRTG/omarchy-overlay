//! The config folder beside OmarchyOverlay.exe. your own copies of binds.conf,
//! menu.json, webapps.json, always-float.json and themes\*.toml are read from it;
//! config\examples holds the built-in versions and is the only part Omarchy Overlay writes
//! on start. A file with a mistake is skipped, its built-in version is used and the
//! file and line are reported.
use super::*;
use crate::{always_float, binds, menu_model, theme_files, webapps};

pub(super) struct Loaded {
    pub(super) binds: Vec<binds::Bind>,
    pub(super) menus: menu_model::Menus,
    pub(super) webapps: Vec<webapps::WebApp>,
    pub(super) always_float: always_float::List,
    /// One line per file that could not be used, naming the file and line.
    pub(super) errors: Vec<String>,
}

const EXAMPLES: [(&str, &str); 7] = [
    ("README.txt", include_str!("../config/examples/README.txt")),
    ("binds.conf", binds::DEFAULT),
    ("menu.json", menu_model::DEFAULT),
    ("webapps.json", webapps::DEFAULT),
    ("always-float.json", always_float::EXAMPLE),
    (
        "themes\\gruvbox.toml",
        include_str!("../config/examples/themes/gruvbox.toml"),
    ),
    (
        "themes\\everforest.toml",
        include_str!("../config/examples/themes/everforest.toml"),
    ),
];

pub(super) fn folder() -> PathBuf {
    if let Some(settings) = profile::settings() {
        return settings.join("config");
    }
    let exe = std::env::current_exe().ok();
    // The Admin install's own folder needs administrator rights to change, and winget
    // replaces its package folder on upgrade, so their config files live with the user's
    // settings instead.
    if exe
        .as_deref()
        .is_some_and(|e| crate::install::is_installed(e) || crate::install::winget_portable(e))
    {
        return data_directory().join("config");
    }
    exe.and_then(|exe| exe.parent().map(|d| d.join("config")))
        .unwrap_or_else(|| PathBuf::from("config"))
}

/// Refreshes config\examples. Only files whose text differs are written, and a
/// read-only folder is not an error: the built-in versions are used either way.
fn write_examples(folder: &Path) {
    for (name, text) in EXAMPLES {
        // A Windows checkout may embed CRLF text.
        let text = text.replace("\r\n", "\n");
        let path = folder.join("examples").join(name);
        if fs::read_to_string(&path).is_ok_and(|old| old.replace("\r\n", "\n") == text) {
            continue;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, text.replace('\n', "\r\n"));
    }
}

/// Brings new defaults into the user's own copy of a config file, keeping a copy of the
/// file as it was (`<name>.before-<version>`) the first time a version changes it.
fn merge_defaults(folder: &Path, name: &str, merge: impl Fn(&str) -> Option<String>) {
    let path = folder.join(name);
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let crlf = text.contains("\r\n");
    let Some(merged) = merge(&text.replace("\r\n", "\n")) else {
        return;
    };
    let backup = folder.join(format!("{name}.before-{}", env!("CARGO_PKG_VERSION")));
    if !backup.exists() && fs::write(&backup, &text).is_err() {
        return; // A read-only folder: leave the user's file alone.
    }
    let merged = if crlf { merged.replace('\n', "\r\n") } else { merged };
    match fs::write(&path, merged) {
        Ok(()) => log(&format!("{name}: added the new defaults; your earlier copy is {}", backup.display())),
        Err(error) => log(&format!("{name}: new defaults not added ({error})")),
    }
}
/// Reads one of the user's files. None when there is no copy, which is not an error.
fn read(folder: &Path, name: &str, errors: &mut Vec<String>) -> Option<String> {
    let path = folder.join(name);
    if !path.exists() {
        return None;
    }
    match profile::read_text(&path) {
        Ok(text) => Some(text),
        Err(error) => {
            errors.push(format!("{name}: {error}"));
            None
        }
    }
}

/// config\themes\<id>.toml files and Omarchy-layout config\themes\<id>\colors.toml
/// folders (with an optional backgrounds folder). A user theme with a built-in id replaces it.
fn themes(folder: &Path, errors: &mut Vec<String>) -> Vec<theme_files::Theme> {
    let Ok(entries) = fs::read_dir(folder.join("themes")) else {
        return vec![];
    };
    let mut found: Vec<(String, PathBuf, Option<PathBuf>)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.is_dir() {
                let colors = path.join("colors.toml");
                let backgrounds = path.join("backgrounds");
                let id = path.file_name()?.to_string_lossy().into_owned();
                colors
                    .is_file()
                    .then(|| (id, colors, backgrounds.is_dir().then_some(backgrounds)))
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("toml"))
            {
                let id = path.file_stem()?.to_string_lossy().into_owned();
                Some((id, path, None))
            } else {
                None
            }
        })
        .collect();
    found.sort();
    let mut themes: Vec<theme_files::Theme> = vec![];
    for (id, path, backgrounds) in found.into_iter().take(64) {
        match profile::read_text(&path).and_then(|text| theme_files::parse(&id, &text)) {
            Ok(theme) if themes.iter().any(|t| t.id == theme.id) => {}
            Ok(theme) => themes.push(theme_files::Theme {
                backgrounds,
                ..theme
            }),
            Err(error) => errors.push(error),
        }
    }
    themes
}

/// Reads every config file. Each one falls back to its built-in version on its own.
pub(super) fn load() -> Loaded {
    let folder = folder();
    // The examples the last version wrote are the base for merging in new defaults.
    let base = |name: &str| {
        fs::read_to_string(folder.join("examples").join(name))
            .map(|t| t.replace("\r\n", "\n"))
            .unwrap_or_default()
    };
    let (binds_base, menu_base) = (base("binds.conf"), base("menu.json"));
    merge_defaults(&folder, "binds.conf", |user| {
        crate::defaults_merge::merge_binds(&binds_base, user, binds::DEFAULT, env!("CARGO_PKG_VERSION"))
    });
    merge_defaults(&folder, "menu.json", |user| {
        crate::defaults_merge::merge_menus(&menu_base, user, menu_model::DEFAULT)
            .filter(|merged| menu_model::parse(merged).is_ok())
    });
    write_examples(&folder);
    let mut errors = vec![];
    let binds = read(&folder, "binds.conf", &mut errors)
        .and_then(|text| binds::parse(&text).map_err(|e| errors.push(e)).ok())
        .unwrap_or_else(binds::defaults);
    let binds = if binds::shell_mode() { binds::with_shell_defaults(binds) } else { binds };
    let menus = read(&folder, "menu.json", &mut errors)
        .and_then(|text| menu_model::parse(&text).map_err(|e| errors.push(e)).ok())
        .unwrap_or_else(menu_model::defaults);
    let webapps = read(&folder, "webapps.json", &mut errors)
        .and_then(|text| webapps::parse(&text).map_err(|e| errors.push(e)).ok())
        .unwrap_or_else(webapps::defaults);
    let always_float = read(&folder, "always-float.json", &mut errors)
        .and_then(|text| always_float::parse(&text).map_err(|e| errors.push(e)).ok())
        .unwrap_or_default();
    theme_files::install(themes(&folder, &mut errors));
    for bind in &binds {
        if let Some(warning) = bind.key.warning() {
            log(&format!("binds.conf line {}: {} {warning}", bind.line, bind.key.label()));
        }
    }
    for error in &errors {
        log(&format!(
            "Config file skipped, using the built-in version. {error}"
        ));
    }
    Loaded {
        binds,
        menus,
        webapps,
        always_float,
        errors,
    }
}

/// Writes one of the user's config files after a change made in the menu.
pub(super) fn save(name: &str, text: &str) -> Result<(), String> {
    let folder = folder();
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(name);
    let temporary = folder.join(format!("{name}.tmp"));
    fs::write(&temporary, text.replace("\r\n", "\n").replace('\n', "\r\n"))
        .map_err(|e| format!("{name} could not be saved: {e}"))?;
    fs::rename(&temporary, &path).map_err(|e| format!("{name} could not be saved: {e}"))
}
