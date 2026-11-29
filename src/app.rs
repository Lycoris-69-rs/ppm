use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::download::{DlCtx, DlOutcome, Downloader};
use crate::event::{AppEvent, Progress, ReloadKind};
use crate::exec::{self, CmdSpec, RunOutcome};
use crate::model::{
    CacheEntry, Package, PkgInfo, Source, Status, SystemInfo, UpdateEntry, format_bytes,
    status_for, vercmp,
};
use crate::repo::{Paths, aur, pacman};

const INFO_DEBOUNCE: Duration = Duration::from_millis(140);
const TOAST_LIFETIME: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    MainMenu,
    Browse,
    Orphans,
    CacheClean,
    SystemTools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseMode {
    Install,
    Remove,
    Update,
    Downgrade,
}

impl BrowseMode {
    pub fn title(self) -> &'static str {
        match self {
            BrowseMode::Install => "INSTALL PACKAGES",
            BrowseMode::Remove => "REMOVE PACKAGES",
            BrowseMode::Update => "UPDATE PACKAGES",
            BrowseMode::Downgrade => "DOWNGRADE PACKAGES",
        }
    }

    pub fn search_hint(self) -> &'static str {
        match self {
            BrowseMode::Install => "Search every package (pacman repositories + AUR)",
            BrowseMode::Remove => "Search installed packages",
            BrowseMode::Update => "Search available updates",
            BrowseMode::Downgrade => "Search cached package versions",
        }
    }

    pub fn primary_verb(self) -> &'static str {
        match self {
            BrowseMode::Install => "install",
            BrowseMode::Remove => "remove",
            BrowseMode::Update => "upgrade",
            BrowseMode::Downgrade => "reinstall cached version of",
        }
    }

    pub fn supports_download(self) -> bool {
        matches!(self, BrowseMode::Install | BrowseMode::Update)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveMode {
    Full,
    Standard,
    PackageAndConfigs,
    WithDependencies,
    PackageOnly,
    ForceIgnoreDependencies,
    ForceWithConfigs,
}

pub const REMOVE_MODES: [RemoveMode; 7] = [
    RemoveMode::Full,
    RemoveMode::Standard,
    RemoveMode::PackageAndConfigs,
    RemoveMode::WithDependencies,
    RemoveMode::PackageOnly,
    RemoveMode::ForceIgnoreDependencies,
    RemoveMode::ForceWithConfigs,
];

impl RemoveMode {
    pub fn flag(self) -> &'static str {
        match self {
            RemoveMode::Full => "Rnc",
            RemoveMode::Standard => "Rns",
            RemoveMode::PackageAndConfigs => "Rn",
            RemoveMode::WithDependencies => "Rs",
            RemoveMode::PackageOnly => "R",
            RemoveMode::ForceIgnoreDependencies => "Rdd",
            RemoveMode::ForceWithConfigs => "Rddn",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            RemoveMode::Full => "Full removal (package, deps, configs, and reverse deps)",
            RemoveMode::Standard => "Standard removal (package, deps, and configs)",
            RemoveMode::PackageAndConfigs => "Remove package and configs only",
            RemoveMode::WithDependencies => "Remove package and dependencies",
            RemoveMode::PackageOnly => "Remove package only",
            RemoveMode::ForceIgnoreDependencies => "Force removal ignoring dependencies",
            RemoveMode::ForceWithConfigs => "Force removal with configs",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            RemoveMode::Full => "full removal",
            RemoveMode::Standard => "standard removal",
            RemoveMode::PackageAndConfigs => "package + configs",
            RemoveMode::WithDependencies => "package + dependencies",
            RemoveMode::PackageOnly => "package only",
            RemoveMode::ForceIgnoreDependencies => "force, ignoring dependencies",
            RemoveMode::ForceWithConfigs => "force with configs",
        }
    }

    pub fn is_dangerous(self) -> bool {
        matches!(
            self,
            RemoveMode::ForceIgnoreDependencies | RemoveMode::ForceWithConfigs
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Install,
    Remove,
    Update,
    Downgrade,
    CleanOrphans,
    CleanCache,
    SystemTools,
    Exit,
}

pub const MENU_ITEMS: [MenuItem; 8] = [
    MenuItem::Install,
    MenuItem::Remove,
    MenuItem::Update,
    MenuItem::Downgrade,
    MenuItem::CleanOrphans,
    MenuItem::CleanCache,
    MenuItem::SystemTools,
    MenuItem::Exit,
];

impl MenuItem {
    pub fn title(self) -> &'static str {
        match self {
            MenuItem::Install => "Install Packages",
            MenuItem::Remove => "Remove Packages",
            MenuItem::Update => "Update Packages",
            MenuItem::Downgrade => "Downgrade Packages",
            MenuItem::CleanOrphans => "Clean Orphans",
            MenuItem::CleanCache => "Clean Package Cache",
            MenuItem::SystemTools => "System Tools",
            MenuItem::Exit => "Exit",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            MenuItem::Install => "browse, download and install packages",
            MenuItem::Remove => "uninstall packages and their dependencies",
            MenuItem::Update => "review and apply available upgrades",
            MenuItem::Downgrade => "restore an older version from the cache",
            MenuItem::CleanOrphans => "remove packages nothing depends on",
            MenuItem::CleanCache => "delete cached package tarballs",
            MenuItem::SystemTools => "pacman diagnostics and maintenance",
            MenuItem::Exit => "leave PPM",
        }
    }

    pub fn screen(self) -> Option<Screen> {
        match self {
            MenuItem::Install | MenuItem::Remove | MenuItem::Update | MenuItem::Downgrade => {
                Some(Screen::Browse)
            }
            MenuItem::CleanOrphans => Some(Screen::Orphans),
            MenuItem::CleanCache => Some(Screen::CacheClean),
            MenuItem::SystemTools => Some(Screen::SystemTools),
            MenuItem::Exit => None,
        }
    }

    pub fn browse_mode(self) -> Option<BrowseMode> {
        match self {
            MenuItem::Install => Some(BrowseMode::Install),
            MenuItem::Remove => Some(BrowseMode::Remove),
            MenuItem::Update => Some(BrowseMode::Update),
            MenuItem::Downgrade => Some(BrowseMode::Downgrade),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum InfoState {
    Loading,
    Ready(Box<PkgInfo>),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum RowKind {
    Package,
    Update {
        old: String,
        new: String,
    },
    Cached {
        path: PathBuf,
        size: u64,
        arch: String,
    },
}

#[derive(Debug, Clone)]
pub struct Row {
    pub name: String,
    pub source: Source,

    pub version: String,
    pub installed: Option<String>,
    pub kind: RowKind,
}

#[derive(Debug, Clone, Default)]
pub struct Data {
    pub pacman_packages: Vec<Package>,
    pub aur_names: Vec<String>,
    pub packages: Vec<Package>,
    pub by_name: HashMap<String, usize>,
    pub installed: HashMap<String, String>,
    pub foreign: Vec<String>,
    pub info: HashMap<String, InfoState>,
    pub aur_versions: HashMap<String, String>,
    pub updates: Vec<UpdateEntry>,
    pub cache: Vec<CacheEntry>,
    pub cache_size: u64,
    pub orphans: Vec<String>,
    pub system: Option<SystemInfo>,

    pub loading_pacman: bool,
    pub loading_installed: bool,
    pub loading_aur: bool,
    pub loading_updates: bool,
    pub loading_cache: bool,
    pub loading_orphans: bool,
    pub aur_updates_pending: bool,

    pub pacman_loaded: bool,
    pub installed_loaded: bool,
    pub aur_loaded: bool,
    pub updates_loaded: bool,
    pub cache_loaded: bool,
    pub orphan_loaded: bool,

    pub revision: u64,
}

impl Data {
    pub fn aur_contains(&self, name: &str) -> bool {
        self.aur_names
            .binary_search_by(|candidate| candidate.as_str().cmp(name))
            .is_ok()
    }

    pub fn package_count(&self) -> usize {
        self.packages.len()
    }

    pub fn installed_count(&self) -> usize {
        self.installed.len()
    }

    pub fn package(&self, name: &str) -> Option<&Package> {
        self.by_name
            .get(name)
            .and_then(|index| self.packages.get(*index))
    }

    pub fn package_source(&self, name: &str) -> Source {
        if let Some(package) = self.package(name) {
            package.source
        } else if self.aur_contains(name) {
            Source::Aur
        } else {
            Source::Pacman
        }
    }

    pub fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Debug)]
pub struct BrowseState {
    pub mode: BrowseMode,
    pub filter: String,
    pub rows: Vec<Row>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub offset: usize,
    pub marked: HashSet<String>,
    pub loading: bool,
    pub built_revision: u64,
    pub info_for: Option<String>,
}

impl Default for BrowseState {
    fn default() -> Self {
        Self {
            mode: BrowseMode::Install,
            filter: String::new(),
            rows: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            offset: 0,
            marked: HashSet::new(),
            loading: false,
            built_revision: u64::MAX,
            info_for: None,
        }
    }
}

impl BrowseState {
    pub fn new(mode: BrowseMode) -> Self {
        Self {
            mode,
            ..Default::default()
        }
    }

    pub fn current(&self) -> Option<&Row> {
        self.filtered
            .get(self.selected)
            .and_then(|index| self.rows.get(*index))
    }

    pub fn current_name(&self) -> Option<&str> {
        self.current().map(|row| row.name.as_str())
    }

    pub fn apply_filter(&mut self) {
        let query = self.filter.trim().to_ascii_lowercase();
        self.filtered.clear();
        if query.is_empty() {
            self.filtered.extend(0..self.rows.len());
        } else {
            let mut exact = Vec::new();
            let mut prefix = Vec::new();
            let mut contains = Vec::new();
            for (index, row) in self.rows.iter().enumerate() {
                let name = row.name.to_ascii_lowercase();
                if name == query {
                    exact.push(index);
                } else if name.starts_with(&query) {
                    prefix.push(index);
                } else if name.contains(&query) {
                    contains.push(index);
                }
            }
            self.filtered.extend(exact);
            self.filtered.extend(prefix);
            self.filtered.extend(contains);
        }

        self.selected = 0;
        self.offset = 0;
    }

    pub fn marked_or_current(&self) -> Vec<&Row> {
        if self.marked.is_empty() {
            self.current().into_iter().collect()
        } else {
            self.rows
                .iter()
                .filter(|row| self.marked.contains(&row.name))
                .collect()
        }
    }

    pub fn toggle_mark(&mut self) {
        if let Some(row) = self.current() {
            let name = row.name.clone();
            if !self.marked.remove(&name) {
                self.marked.insert(name);
            }
        }
    }
}

#[derive(Debug)]
pub struct Toast {
    pub text: String,
    pub created: Instant,
    pub error: bool,
}

#[derive(Debug)]
pub struct Operation {
    pub title: String,
    pub lines: Vec<(String, bool)>,
    pub progress: Option<Progress>,
    pub status: String,
    pub running: bool,
    pub result: Option<bool>,
    pub cancel: CancellationToken,
    pub started: Instant,
}

impl Operation {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            lines: Vec::new(),
            progress: None,
            status: String::new(),
            running: true,
            result: None,
            cancel: CancellationToken::new(),
            started: Instant::now(),
        }
    }

    pub fn push_line(&mut self, text: String, error: bool) {
        self.lines.push((text, error));
        if self.lines.len() > 2000 {
            self.lines.drain(..500);
        }
    }
}

#[derive(Debug)]
pub enum PendingAction {
    Install(Vec<(String, Source)>),
    Remove(Vec<String>, RemoveMode),
    Update(Vec<(String, Source)>),
    UpdateAll,
    Downgrade(Vec<PathBuf>),
    RemoveOrphans(Vec<String>),
    CleanCache,
    RefreshDatabases,
    FullUpgrade,
    UpdateAur,
    Download(Vec<(String, Source)>),
    ClearLock,
}

#[derive(Debug)]
pub struct ConfirmDialog {
    pub title: String,
    pub summary: Vec<String>,
    pub commands: Vec<String>,
    pub action: PendingAction,
    pub danger: bool,
    pub needs_sudo: bool,
    pub scroll: usize,
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub title: String,
    pub specs: Vec<CmdSpec>,
    pub reload: ReloadKind,
}

#[derive(Debug)]
pub struct PasswordPrompt {
    pub title: String,
    pub input: String,
    pub error: Option<String>,
    pub busy: bool,
    pub attempts: u8,
    pub run: RunRequest,
}

impl PasswordPrompt {
    pub fn new(run: RunRequest) -> Self {
        Self {
            title: run.title.clone(),
            input: String::new(),
            error: None,
            busy: false,
            attempts: 0,
            run,
        }
    }
}

#[derive(Debug)]
pub struct DownloadPicker {
    pub indices: Vec<usize>,
    pub selected: usize,
    pub offset: usize,
    pub checked: HashSet<String>,
}

impl DownloadPicker {
    pub fn current_name<'a>(&self, rows: &'a [Row]) -> Option<&'a str> {
        let index = self.indices.get(self.selected)?;
        rows.get(*index).map(|row| row.name.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    RefreshDatabases,
    FullUpgrade,
    UpdateAur,
    ReloadData,
    ClearAurCache,
}

pub const SYSTEM_ACTIONS: [SystemAction; 5] = [
    SystemAction::RefreshDatabases,
    SystemAction::FullUpgrade,
    SystemAction::UpdateAur,
    SystemAction::ReloadData,
    SystemAction::ClearAurCache,
];

impl SystemAction {
    pub fn title(self) -> &'static str {
        match self {
            SystemAction::RefreshDatabases => "Refresh package databases",
            SystemAction::FullUpgrade => "Full system upgrade (pacman -Syu)",
            SystemAction::UpdateAur => "Update AUR packages (AUR helper -Sua)",
            SystemAction::ReloadData => "Reload package data",
            SystemAction::ClearAurCache => "Clear cached AUR package list",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            SystemAction::RefreshDatabases => "download fresh sync databases with pacman -Sy",
            SystemAction::FullUpgrade => "upgrade every installed package (asks for confirmation)",
            SystemAction::UpdateAur => "upgrade foreign (AUR) packages through the AUR helper",
            SystemAction::ReloadData => "re-read pacman -Sl / -Q / -Qu and the AUR package list",
            SystemAction::ClearAurCache => "force the AUR package list to be downloaded again",
        }
    }
}

pub struct App {
    pub screen: Screen,
    pub should_quit: bool,
    pub dirty: bool,

    pub menu_index: usize,
    pub browse: BrowseState,
    pub data: Data,

    pub overlay: Option<Operation>,
    pub confirm: Option<ConfirmDialog>,
    pub password: Option<PasswordPrompt>,
    pub download_picker: Option<DownloadPicker>,
    pub remove_picker: Option<usize>,
    pub help_visible: bool,
    pub toast: Option<Toast>,

    pub system_action_index: usize,
    pub orphans_selected: usize,
    pub remove_mode: RemoveMode,

    pub pending_run: Option<RunRequest>,
    pub sudo_probe: bool,
    pub current_run: Option<RunRequest>,
    pub retry_run: Option<RunRequest>,
    pub retry_after_lock: Option<RunRequest>,
    pub lock_error: bool,
    pub lock_waited: bool,

    pub paths: Paths,
    pub tx: UnboundedSender<AppEvent>,
    pub client: reqwest::Client,

    pub spinner: u64,
    pub pending_info: Option<(String, Source, Instant)>,
    pub info_inflight: HashSet<String>,
    pub aur_updates_started: bool,
    pub last_tick: Instant,
}

impl App {
    pub fn new(tx: UnboundedSender<AppEvent>, paths: Paths, client: reqwest::Client) -> Self {
        exec::install_sudo_shim(&paths.cache_dir);
        Self {
            screen: Screen::MainMenu,
            should_quit: false,
            dirty: true,
            menu_index: 0,
            browse: BrowseState::default(),
            data: Data {
                loading_pacman: true,
                loading_installed: true,
                loading_aur: true,
                loading_updates: true,
                ..Default::default()
            },
            overlay: None,
            confirm: None,
            password: None,
            download_picker: None,
            remove_picker: None,
            help_visible: false,
            toast: None,
            system_action_index: 0,
            orphans_selected: 0,
            remove_mode: RemoveMode::Standard,
            pending_run: None,
            sudo_probe: false,
            current_run: None,
            retry_run: None,
            retry_after_lock: None,
            lock_error: false,
            lock_waited: false,
            paths,
            tx,
            client,
            spinner: 0,
            pending_info: None,
            info_inflight: HashSet::new(),
            aur_updates_started: false,
            last_tick: Instant::now(),
        }
    }

    pub fn start_loading(&mut self) {
        let tx = self.tx.clone();
        let tx_aur = self.tx.clone();
        let client = self.client.clone();
        let cache_dir = self.paths.cache_dir.clone();

        self.data.loading_pacman = true;
        self.data.loading_installed = true;
        self.data.loading_updates = true;
        self.dirty = true;

        tokio::spawn(async move {
            match pacman::list_available().await {
                Ok(packages) => {
                    let _ = tx.send(AppEvent::PacmanPackages(packages));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "pacman -Sl",
                        error: err,
                    });
                }
            }
            match pacman::list_installed().await {
                Ok(installed) => {
                    let _ = tx.send(AppEvent::Installed(installed));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "pacman -Q",
                        error: err,
                    });
                }
            }
            match pacman::list_foreign().await {
                Ok(foreign) => {
                    let _ = tx.send(AppEvent::Foreign(foreign));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "pacman -Qm",
                        error: err,
                    });
                }
            }
            match pacman::list_updates().await {
                Ok(updates) => {
                    let _ = tx.send(AppEvent::PacmanUpdates(updates));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "pacman -Qu",
                        error: err,
                    });
                }
            }
        });

        let tx_overview = self.tx.clone();
        tokio::spawn(async move {
            let dirs = pacman::cache_dirs().await;
            let (size, _count) = pacman::cache_stats(dirs).await;
            let _ = tx_overview.send(AppEvent::CacheSize(size));
            let info = pacman::system_info().await;
            let _ = tx_overview.send(AppEvent::SystemInfo(info));
        });

        self.data.loading_aur = true;
        tokio::spawn(async move {
            match aur::load_names(&client, &cache_dir).await {
                Ok(loaded) => {
                    if let Some(warning) = loaded.warning {
                        let _ = tx_aur.send(AppEvent::Toast(warning));
                    }
                    let _ = tx_aur.send(AppEvent::AurNames(loaded.names));
                }
                Err(err) => {
                    let _ = tx_aur.send(AppEvent::LoadError {
                        what: "AUR package list",
                        error: err,
                    });
                }
            }
        });
    }

    fn start_reload(&mut self) {
        self.start_loading();
        if self.data.cache_loaded {
            self.load_cache();
        }
        if self.data.orphan_loaded {
            self.load_orphans();
        }
    }

    fn load_cache(&mut self) {
        if self.data.loading_cache {
            return;
        }
        self.data.loading_cache = true;
        let tx = self.tx.clone();
        let installed = self.data.installed.clone();
        tokio::spawn(async move {
            let dirs = pacman::cache_dirs().await;
            let scan = pacman::scan_cache(dirs, installed).await;
            let _ = tx.send(AppEvent::CacheEntries(scan.entries));
            let _ = tx.send(AppEvent::CacheSize(scan.total_size));
        });
    }

    fn load_orphans(&mut self) {
        if self.data.loading_orphans {
            return;
        }
        self.data.loading_orphans = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            match pacman::list_orphans().await {
                Ok(orphans) => {
                    let _ = tx.send(AppEvent::Orphans(orphans));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "pacman -Qtdq",
                        error: err,
                    });
                }
            }
        });
    }

    fn load_system_info(&mut self) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let info = pacman::system_info().await;
            let _ = tx.send(AppEvent::SystemInfo(info));
        });
    }

    fn maybe_start_aur_update_check(&mut self) {
        if self.aur_updates_started
            || !self.data.installed_loaded
            || !self.data.aur_loaded
            || !self.data.updates_loaded
        {
            return;
        }
        self.aur_updates_started = true;
        let mut foreign: HashMap<String, String> = HashMap::new();
        for name in &self.data.foreign {
            if let Some(version) = self.data.installed.get(name) {
                foreign.insert(name.clone(), version.clone());
            }
        }
        if foreign.is_empty() {
            return;
        }
        self.data.aur_updates_pending = true;
        self.dirty = true;
        let tx = self.tx.clone();
        let client = self.client.clone();
        tokio::spawn(async move {
            match aur::updates(&client, &foreign).await {
                Ok(updates) => {
                    let _ = tx.send(AppEvent::AurUpdates(updates));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::LoadError {
                        what: "AUR update check",
                        error: err,
                    });
                }
            }
        });
    }

    pub fn row_version<'a>(&'a self, row: &'a Row) -> Option<&'a str> {
        match &row.kind {
            RowKind::Update { new, .. } => Some(new),
            RowKind::Cached { .. } => Some(&row.version),
            RowKind::Package => {
                if row.version.is_empty() {
                    self.data.aur_versions.get(&row.name).map(String::as_str)
                } else {
                    Some(&row.version)
                }
            }
        }
    }

    pub fn row_status(&self, row: &Row) -> Status {
        match &row.kind {
            RowKind::Update { .. } => Status::Upgrade,
            RowKind::Cached { .. } => status_for(Some(&row.version), row.installed.as_deref()),
            RowKind::Package => status_for(self.row_version(row), row.installed.as_deref()),
        }
    }

    pub fn row_display_version(&self, row: &Row) -> String {
        match &row.kind {
            RowKind::Update { new, .. } => new.clone(),
            RowKind::Cached { .. } => self.row_version(row).unwrap_or("").to_string(),
            RowKind::Package => self
                .row_version(row)
                .map(str::to_string)
                .unwrap_or_else(|| "—".to_string()),
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            created: Instant::now(),
            error: false,
        });
        self.dirty = true;
    }

    pub fn toast_error(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            created: Instant::now(),
            error: true,
        });
        self.dirty = true;
    }

    fn current_row(&self) -> Option<&Row> {
        self.browse.current()
    }

    fn sync_info_target(&mut self) {
        let Some(row) = self.current_row() else {
            self.pending_info = None;
            return;
        };
        let name = row.name.clone();
        let source = row.source;
        if self.data.info.contains_key(&name) || self.info_inflight.contains(&name) {
            self.pending_info = None;
            self.browse.info_for = Some(name);
            return;
        }
        self.pending_info = Some((name, source, Instant::now()));
    }

    fn request_info(&mut self, name: String, source: Source) {
        if self.data.info.contains_key(&name) || !self.info_inflight.insert(name.clone()) {
            return;
        }
        self.browse.info_for = Some(name.clone());
        self.data.info.insert(name.clone(), InfoState::Loading);
        let tx = self.tx.clone();
        let client = self.client.clone();
        tokio::spawn(async move {
            let result = match source {
                Source::Pacman => match pacman::info(&name).await {
                    Ok(info) => Ok(info),
                    Err(error) => pacman::installed_info(&name).await.map_err(|_| error),
                },
                Source::Aur => aur::info(&client, &name).await,
            };
            match result {
                Ok(info) => {
                    let _ = tx.send(AppEvent::Info {
                        name,
                        info: Box::new(info),
                    });
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::InfoFailed { name, error: err });
                }
            }
        });
    }

    pub fn handle_event(&mut self, event: AppEvent) {
        self.dirty = true;
        match event {
            AppEvent::Input(input) => self.handle_input(input),
            AppEvent::Tick => self.handle_tick(),
            AppEvent::PacmanPackages(packages) => {
                self.data.pacman_packages = packages;
                self.data.pacman_loaded = true;
                self.data.loading_pacman = false;
                self.rebuild_packages();
                self.maybe_start_aur_update_check();
            }
            AppEvent::AurNames(names) => {
                let mut names = names;
                names.sort_unstable();
                names.dedup();
                self.data.aur_names = names;
                self.data.aur_loaded = true;
                self.data.loading_aur = false;
                self.rebuild_packages();
                self.maybe_start_aur_update_check();
            }
            AppEvent::Installed(installed) => {
                self.data.installed = installed;
                self.data.installed_loaded = true;
                self.data.loading_installed = false;
                self.rebuild_packages();
                self.maybe_start_aur_update_check();
            }
            AppEvent::Foreign(foreign) => {
                self.data.foreign = foreign;
                self.maybe_start_aur_update_check();
            }
            AppEvent::PacmanUpdates(updates) => {
                self.data
                    .updates
                    .retain(|update| update.source != Source::Pacman);
                self.data.updates.extend(updates);
                self.data.updates.sort_by(|a, b| a.name.cmp(&b.name));
                self.data.updates_loaded = true;
                self.data.loading_updates = false;
                self.data.bump();
                self.maybe_start_aur_update_check();
            }
            AppEvent::AurUpdates(updates) => {
                self.data
                    .updates
                    .retain(|update| update.source != Source::Aur);
                self.data.updates.extend(updates);
                self.data.updates.sort_by(|a, b| a.name.cmp(&b.name));
                self.data.aur_updates_pending = false;
                self.data.bump();
            }
            AppEvent::Info { name, info } => {
                self.info_inflight.remove(&name);
                if info.source == Source::Aur {
                    self.data
                        .aur_versions
                        .insert(name.clone(), info.version.clone());
                }
                self.data.info.insert(name, InfoState::Ready(info));
                self.dirty = true;
            }
            AppEvent::InfoFailed { name, error } => {
                self.info_inflight.remove(&name);
                self.data.info.insert(name, InfoState::Failed(error));
            }
            AppEvent::CacheEntries(entries) => {
                self.data.cache = entries;
                self.data.cache_loaded = true;
                self.data.loading_cache = false;
                self.data.bump();
            }
            AppEvent::CacheSize(size) => {
                self.data.cache_size = size;
            }
            AppEvent::Orphans(orphans) => {
                self.data.orphans = orphans;
                self.data.orphan_loaded = true;
                self.data.loading_orphans = false;
            }
            AppEvent::SystemInfo(info) => {
                self.data.system = Some(info);
            }
            AppEvent::OpLine { text, error } => {
                if is_lock_error(&text) {
                    self.lock_error = true;
                }
                if is_lock_wait(&text)
                    && self
                        .overlay
                        .as_ref()
                        .is_some_and(|operation| operation.running)
                {
                    self.lock_waited = true;
                    if let Some(operation) = &self.overlay {
                        operation.cancel.cancel();
                    }
                    if let Some(operation) = &mut self.overlay {
                        operation.status =
                            "pacman database is locked — stopping the waiting command…".to_string();
                    }
                }
                if let Some(operation) = &mut self.overlay {
                    operation.push_line(text, error);
                }
            }
            AppEvent::OpProgress(progress) => {
                if let Some(operation) = &mut self.overlay {
                    operation.progress = Some(progress);
                }
            }
            AppEvent::OpStatus(status) => {
                if let Some(operation) = &mut self.overlay {
                    operation.status = status;
                }
            }
            AppEvent::OpDone {
                ok,
                message,
                reload,
            } => {
                if let Some(operation) = &mut self.overlay {
                    operation.running = false;
                    operation.result = Some(ok);
                    operation.status = message.clone();
                }
                let finished = self.current_run.take();
                let retry = self.retry_after_lock.take();
                let locked = std::mem::take(&mut self.lock_error);
                let waited = std::mem::take(&mut self.lock_waited);
                if ok {
                    match reload {
                        ReloadKind::None => {}
                        ReloadKind::Installed => self.start_loading(),
                        ReloadKind::All => self.start_reload(),
                    }
                }
                if ok {
                    self.toast(message);
                } else if !(locked && waited) {
                    self.toast_error(message);
                }
                if let Some(retry) = retry {
                    if ok {
                        self.begin_run(retry);
                    } else {
                        self.toast_error("The pacman lock file could not be removed");
                    }
                    return;
                }
                if !ok
                    && locked
                    && let Some(run) = finished
                {
                    self.offer_lock_fix(run, waited);
                }
            }
            AppEvent::SudoProbe { ready } => {
                self.sudo_probe = false;
                self.set_sudo_ready(ready);
                let Some(run) = self.pending_run.take() else {
                    return;
                };
                if ready {
                    self.start_commands(run.title, run.specs, run.reload);
                } else {
                    self.password = Some(PasswordPrompt::new(run));
                }
                self.dirty = true;
            }
            AppEvent::SudoChecked { result } => {
                self.dirty = true;
                match result {
                    Ok(()) => {
                        self.set_sudo_ready(true);
                        if let Some(prompt) = self.password.take() {
                            self.start_commands(
                                prompt.run.title,
                                prompt.run.specs,
                                prompt.run.reload,
                            );
                        }
                    }
                    Err(error) => {
                        self.set_sudo_ready(false);
                        if let Some(mut prompt) = self.password.take() {
                            prompt.busy = false;
                            prompt.attempts = prompt.attempts.saturating_add(1);
                            prompt.input.clear();
                            prompt.error = Some(error);
                            if prompt.attempts >= 3 {
                                let title = prompt.run.title.clone();
                                self.retry_after_lock = None;
                                self.toast_error(format!(
                                    "sudo authentication failed — {title} cancelled"
                                ));
                            } else {
                                self.password = Some(prompt);
                            }
                        }
                    }
                }
            }
            AppEvent::Toast(text) => self.toast(text),
            AppEvent::LoadError { what, error } => {
                self.toast_error(format!("{what}: {error}"));
            }
        }
    }

    fn set_sudo_ready(&mut self, ready: bool) {
        if let Some(info) = self.data.system.as_mut() {
            info.sudo_ready = ready;
        }
    }

    fn handle_tick(&mut self) {
        self.spinner = self.spinner.wrapping_add(1);
        self.last_tick = Instant::now();

        if let Some(toast) = &self.toast
            && toast.created.elapsed() > TOAST_LIFETIME
        {
            self.toast = None;
            self.dirty = true;
        }

        if let Some((name, source, at)) = self.pending_info.clone()
            && at.elapsed() >= INFO_DEBOUNCE
        {
            self.pending_info = None;
            self.request_info(name, source);
        }

        if self.screen == Screen::Browse && self.browse.built_revision != self.data.revision {
            self.rebuild_rows();
        }
    }

    fn rebuild_packages(&mut self) {
        let mut merged: Vec<Package> = self.data.pacman_packages.clone();
        let mut seen: HashSet<String> = merged.iter().map(|package| package.name.clone()).collect();
        for name in &self.data.aur_names {
            if seen.insert(name.clone()) {
                merged.push(Package::new(name.clone(), String::new(), Source::Aur));
            }
        }
        for (name, version) in &self.data.installed {
            if !seen.contains(name) {
                let source = if self.data.aur_contains(name) {
                    Source::Aur
                } else {
                    Source::Pacman
                };
                merged.push(Package::new(name.clone(), version.clone(), source));
            }
        }
        merged.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        self.data.by_name = merged
            .iter()
            .enumerate()
            .map(|(index, package)| (package.name.clone(), index))
            .collect();
        self.data.packages = merged;
        self.data.bump();
    }

    fn rows_for_mode(&self, mode: BrowseMode) -> Vec<Row> {
        match mode {
            BrowseMode::Install => self
                .data
                .packages
                .iter()
                .map(|package| Row {
                    name: package.name.clone(),
                    source: package.source,
                    version: package.version.clone(),
                    installed: self.data.installed.get(&package.name).cloned(),
                    kind: RowKind::Package,
                })
                .collect(),
            BrowseMode::Remove => {
                let mut rows: Vec<Row> = self
                    .data
                    .installed
                    .iter()
                    .map(|(name, version)| {
                        let package = self.data.package(name);
                        let source = package.map(|package| package.source).unwrap_or_else(|| {
                            if self.data.aur_contains(name) {
                                Source::Aur
                            } else {
                                Source::Pacman
                            }
                        });
                        Row {
                            name: name.clone(),
                            source,
                            version: package
                                .map(|package| package.version.clone())
                                .unwrap_or_else(|| version.clone()),
                            installed: Some(version.clone()),
                            kind: RowKind::Package,
                        }
                    })
                    .collect();
                rows.sort_by(|a, b| a.name.cmp(&b.name));
                rows
            }
            BrowseMode::Update => self
                .data
                .updates
                .iter()
                .map(|update| Row {
                    name: update.name.clone(),
                    source: update.source,
                    version: update.new.clone(),
                    installed: Some(update.old.clone()),
                    kind: RowKind::Update {
                        old: update.old.clone(),
                        new: update.new.clone(),
                    },
                })
                .collect(),
            BrowseMode::Downgrade => {
                let mut rows: Vec<Row> = self
                    .data
                    .cache
                    .iter()
                    .map(|entry| Row {
                        name: entry.name.clone(),
                        source: Source::Pacman,
                        version: entry.version.clone(),
                        installed: self.data.installed.get(&entry.name).cloned(),
                        kind: RowKind::Cached {
                            path: entry.path.clone(),
                            size: entry.size,
                            arch: entry.arch.clone(),
                        },
                    })
                    .collect();
                rows.sort_by(|a, b| {
                    a.name
                        .cmp(&b.name)
                        .then_with(|| vercmp(&b.version, &a.version))
                });
                rows
            }
        }
    }

    fn rebuild_rows(&mut self) {
        let previous_name = self.browse.current_name().map(str::to_string);
        self.browse.rows = self.rows_for_mode(self.browse.mode);
        self.browse.built_revision = self.data.revision;
        self.browse.loading = match self.browse.mode {
            BrowseMode::Install => !self.data.pacman_loaded && !self.data.aur_loaded,
            BrowseMode::Remove => !self.data.installed_loaded,
            BrowseMode::Update => !self.data.updates_loaded,
            BrowseMode::Downgrade => !self.data.cache_loaded,
        };
        let names: HashSet<String> = self
            .browse
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect();
        self.browse.marked.retain(|name| names.contains(name));
        self.browse.apply_filter();
        if let Some(name) = previous_name
            && let Some(position) = self
                .browse
                .filtered
                .iter()
                .position(|index| self.browse.rows[*index].name == name)
        {
            self.browse.selected = position;
        }
        self.clamp_selection();
        self.sync_info_target();
        if let Some(picker) = self.download_picker.as_mut() {
            picker.indices = self.browse.filtered.clone();
            picker.selected = picker.selected.min(picker.indices.len().saturating_sub(1));
        }
    }

    fn clamp_selection(&mut self) {
        if self.browse.filtered.is_empty() {
            self.browse.selected = 0;
            self.browse.offset = 0;
        } else {
            self.browse.selected = self.browse.selected.min(self.browse.filtered.len() - 1);
        }
    }

    fn handle_input(&mut self, event: Event) {
        let Event::Key(key) = event else {
            return;
        };
        if key.kind != KeyEventKind::Press {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }

        if self.password.is_some() {
            if let Some(prompt) = self.password.take() {
                self.handle_password_input(key, prompt);
            }
            return;
        }
        if self.sudo_probe {
            return;
        }
        if self.help_visible {
            self.help_visible = false;
            return;
        }
        if let Some(confirm) = self.confirm.take() {
            self.handle_confirm_input(key, confirm);
            return;
        }
        if self.overlay.is_some() {
            self.handle_overlay_input(key);
            return;
        }
        if self.remove_picker.is_some() {
            self.handle_remove_picker_input(key);
            return;
        }
        if self.download_picker.is_some() {
            self.handle_download_picker_input(key);
            return;
        }
        if key.code == KeyCode::F(1) {
            self.help_visible = true;
            return;
        }
        if key.code == KeyCode::Char('?') {
            self.help_visible = true;
            return;
        }
        match self.screen {
            Screen::MainMenu => self.handle_menu_input(key),
            Screen::Browse => self.handle_browse_input(key),
            Screen::Orphans => self.handle_orphans_input(key),
            Screen::CacheClean => self.handle_cache_input(key),
            Screen::SystemTools => self.handle_system_input(key),
        }
    }

    fn handle_remove_picker_input(&mut self, key: KeyEvent) {
        let Some(mut index) = self.remove_picker else {
            return;
        };
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.remove_picker = None,
            KeyCode::Up | KeyCode::Char('k') => {
                index = (index + REMOVE_MODES.len() - 1) % REMOVE_MODES.len();
                self.remove_picker = Some(index);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                index = (index + 1) % REMOVE_MODES.len();
                self.remove_picker = Some(index);
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.remove_picker = None;
                self.confirm_remove(REMOVE_MODES[index]);
            }
            KeyCode::Char(character) => {
                if let Some(digit) = character.to_digit(10)
                    && (1..=7).contains(&digit)
                {
                    self.remove_picker = None;
                    self.confirm_remove(REMOVE_MODES[digit as usize - 1]);
                }
            }
            _ => {}
        }
    }

    fn handle_confirm_input(&mut self, key: KeyEvent, mut dialog: ConfirmDialog) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                self.execute_action(dialog.action);
                return;
            }
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
                self.confirm = None;
                self.retry_run = None;
                self.retry_after_lock = None;
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                dialog.scroll = dialog.scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                dialog.scroll = dialog.scroll.saturating_add(1);
            }
            KeyCode::PageUp => dialog.scroll = dialog.scroll.saturating_sub(8),
            KeyCode::PageDown => dialog.scroll = dialog.scroll.saturating_add(8),
            KeyCode::Home => dialog.scroll = 0,
            KeyCode::End => dialog.scroll = usize::MAX / 2,
            _ => {}
        }
        self.confirm = Some(dialog);
    }

    fn handle_password_input(&mut self, key: KeyEvent, mut prompt: PasswordPrompt) {
        if prompt.busy {
            if key.code == KeyCode::Esc {
                self.password = None;
                self.pending_run = None;
                self.retry_after_lock = None;
                self.toast("Password prompt cancelled");
            } else {
                self.password = Some(prompt);
            }
            return;
        }
        match key.code {
            KeyCode::Enter => {
                if prompt.input.is_empty() {
                    prompt.error = Some("Enter your account password".to_string());
                    self.password = Some(prompt);
                    return;
                }
                let password = std::mem::take(&mut prompt.input);
                prompt.error = None;
                prompt.busy = true;
                self.password = Some(prompt);
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let result = exec::sudo_validate(&password).await;
                    drop(password);
                    let _ = tx.send(AppEvent::SudoChecked { result });
                });
            }
            KeyCode::Esc => {
                self.password = None;
                self.pending_run = None;
                self.retry_after_lock = None;
                self.toast("Password prompt cancelled");
            }
            KeyCode::Backspace => {
                prompt.input.pop();
                self.password = Some(prompt);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                prompt.input.clear();
                self.password = Some(prompt);
            }
            KeyCode::Char(character) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                prompt.input.push(character);
                prompt.error = None;
                self.password = Some(prompt);
            }
            _ => self.password = Some(prompt),
        }
    }

    fn handle_download_picker_input(&mut self, key: KeyEvent) {
        let Some(mut picker) = self.download_picker.take() else {
            return;
        };
        let len = picker.indices.len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.toast("Download cancelled");
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                picker.selected = picker.selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 {
                    picker.selected = (picker.selected + 1).min(len - 1);
                }
            }
            KeyCode::PageUp => picker.selected = picker.selected.saturating_sub(10),
            KeyCode::PageDown => {
                if len > 0 {
                    picker.selected = (picker.selected + 10).min(len - 1);
                }
            }
            KeyCode::Home => picker.selected = 0,
            KeyCode::End => picker.selected = len.saturating_sub(1),
            KeyCode::Char(' ') => {
                toggle_picker_row(&mut picker, &self.browse.rows);
            }
            KeyCode::Tab => {
                toggle_picker_row(&mut picker, &self.browse.rows);
                if len > 0 {
                    picker.selected = (picker.selected + 1).min(len - 1);
                }
            }
            KeyCode::BackTab => {
                toggle_picker_row(&mut picker, &self.browse.rows);
                picker.selected = picker.selected.saturating_sub(1);
            }
            KeyCode::Char('a') => {
                for index in &picker.indices {
                    if let Some(row) = self.browse.rows.get(*index) {
                        picker.checked.insert(row.name.clone());
                    }
                }
            }
            KeyCode::Char('c') => picker.checked.clear(),
            KeyCode::Enter => {
                let targets: Vec<(String, Source)> = self
                    .browse
                    .rows
                    .iter()
                    .filter(|row| picker.checked.contains(&row.name))
                    .map(|row| (row.name.clone(), row.source))
                    .collect();
                if targets.is_empty() {
                    self.toast("Mark at least one package with Space");
                    self.download_picker = Some(picker);
                    return;
                }
                if targets.len() > 25 {
                    let names: Vec<String> = targets
                        .iter()
                        .map(|(name, source)| {
                            if *source == Source::Aur {
                                format!("{name} (AUR)")
                            } else {
                                name.clone()
                            }
                        })
                        .collect();
                    let mut summary = summary_lines(&names);
                    summary.push(format!(
                        "Large batch: {} packages will be resolved and saved to {}.",
                        targets.len(),
                        self.paths.downloads_dir.display()
                    ));
                    self.confirm = Some(ConfirmDialog {
                        title: format!("Download {} packages", targets.len()),
                        summary,
                        commands: Vec::new(),
                        action: PendingAction::Download(targets),
                        danger: false,
                        needs_sudo: false,
                        scroll: 0,
                    });
                    return;
                }
                self.start_download(targets);
                return;
            }
            _ => {}
        }
        self.download_picker = Some(picker);
    }

    fn handle_overlay_input(&mut self, key: KeyEvent) {
        let Some(running) = self.overlay.as_ref().map(|operation| operation.running) else {
            return;
        };
        if running {
            if key.code == KeyCode::Esc {
                if let Some(operation) = &self.overlay {
                    operation.cancel.cancel();
                }
                if let Some(operation) = &mut self.overlay {
                    operation.status = "cancelling…".to_string();
                }
            }
            return;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = None;
            }
            _ => {}
        }
    }

    fn handle_menu_input(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.menu_index = (self.menu_index + MENU_ITEMS.len() - 1) % MENU_ITEMS.len();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.menu_index = (self.menu_index + 1) % MENU_ITEMS.len();
            }
            KeyCode::Home => self.menu_index = 0,
            KeyCode::End => self.menu_index = MENU_ITEMS.len() - 1,
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Char('l') => {
                self.activate_menu_item(MENU_ITEMS[self.menu_index]);
            }
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('R') => {
                self.toast("Reloading package data…");
                self.start_reload();
            }
            _ => {}
        }
    }

    fn activate_menu_item(&mut self, item: MenuItem) {
        match item {
            MenuItem::Exit => self.should_quit = true,
            MenuItem::Install => self.open_browse(BrowseMode::Install),
            MenuItem::Remove => self.open_browse(BrowseMode::Remove),
            MenuItem::Update => self.open_browse(BrowseMode::Update),
            MenuItem::Downgrade => self.open_browse(BrowseMode::Downgrade),
            MenuItem::CleanOrphans => {
                self.screen = Screen::Orphans;
                self.orphans_selected = 0;
                if !self.data.orphan_loaded {
                    self.load_orphans();
                }
            }
            MenuItem::CleanCache => {
                self.screen = Screen::CacheClean;
                self.load_cache();
            }
            MenuItem::SystemTools => {
                self.screen = Screen::SystemTools;
                self.system_action_index = 0;
                if self.data.system.is_none() {
                    self.load_system_info();
                }
            }
        }
    }

    fn open_browse(&mut self, mode: BrowseMode) {
        if mode == BrowseMode::Downgrade && !self.data.cache_loaded {
            self.load_cache();
        }
        if mode == BrowseMode::Install && !self.data.pacman_loaded && !self.data.loading_pacman {
            self.start_loading();
        }
        self.screen = Screen::Browse;
        self.browse = BrowseState::new(mode);
        self.browse.loading = true;
        self.rebuild_rows();
        self.schedule_selection_info();
    }

    fn back_to_menu(&mut self) {
        self.screen = Screen::MainMenu;
        self.pending_info = None;
        self.confirm = None;
    }

    fn handle_browse_input(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                if !self.browse.filter.is_empty() {
                    self.browse.filter.clear();
                    self.browse.apply_filter();
                    self.schedule_selection_info();
                } else {
                    self.back_to_menu();
                }
            }
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::PageUp => self.move_selection(-10),
            KeyCode::PageDown => self.move_selection(10),
            KeyCode::Home => self.set_selection(0),
            KeyCode::End => self.set_selection(self.browse.filtered.len().saturating_sub(1)),
            KeyCode::Left => {
                if !self.browse.marked.is_empty() {
                    self.browse.marked.clear();
                    self.toast("Selection cleared");
                }
            }
            KeyCode::Enter => self.ask_primary_action(),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.ask_download()
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.toast("Reloading package data…");
                self.start_reload();
            }
            KeyCode::Char(' ') => {
                self.browse.toggle_mark();
                self.dirty = true;
            }
            KeyCode::Tab => {
                self.browse.toggle_mark();
                self.move_selection(1);
            }
            KeyCode::BackTab => {
                self.browse.toggle_mark();
                self.move_selection(-1);
            }
            KeyCode::Backspace => {
                self.browse.filter.pop();
                self.browse.apply_filter();
                self.schedule_selection_info();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.browse.filter.clear();
                self.browse.apply_filter();
                self.schedule_selection_info();
            }
            KeyCode::Char(character) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.browse.filter.push(character);
                self.browse.apply_filter();
                self.schedule_selection_info();
            }
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.browse.filtered.is_empty() {
            return;
        }
        let len = self.browse.filtered.len() as isize;
        let next = (self.browse.selected as isize + delta).clamp(0, len - 1);
        self.browse.selected = next as usize;
        self.schedule_selection_info();
        self.dirty = true;
    }

    fn set_selection(&mut self, index: usize) {
        if self.browse.filtered.is_empty() {
            return;
        }
        self.browse.selected = index.min(self.browse.filtered.len() - 1);
        self.schedule_selection_info();
        self.dirty = true;
    }

    fn schedule_selection_info(&mut self) {
        self.browse.info_for = self.browse.current_name().map(str::to_string);
        self.sync_info_target();
    }

    fn handle_orphans_input(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.back_to_menu(),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.data.orphan_loaded = false;
                self.load_orphans();
                self.toast("Re-reading orphan list…");
            }
            KeyCode::Enter => self.ask_remove_orphans(),
            _ => {}
        }
    }

    fn handle_cache_input(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.back_to_menu(),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.load_cache();
                self.toast("Re-scanning package cache…");
            }
            KeyCode::Enter => self.ask_clean_cache(),
            _ => {}
        }
    }

    fn handle_system_input(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.back_to_menu(),
            KeyCode::Up | KeyCode::Char('k') => {
                self.system_action_index =
                    (self.system_action_index + SYSTEM_ACTIONS.len() - 1) % SYSTEM_ACTIONS.len();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.system_action_index = (self.system_action_index + 1) % SYSTEM_ACTIONS.len();
            }
            KeyCode::Enter => {
                let action = SYSTEM_ACTIONS[self.system_action_index];
                match action {
                    SystemAction::RefreshDatabases => self.ask_confirm(
                        "Refresh package databases",
                        vec!["Download fresh sync databases with pacman -Sy.".to_string()],
                        vec![CmdSpec::privileged(
                            "pacman",
                            ["-Sy", "--noconfirm", "--color=never", "--noprogressbar"],
                        )],
                        PendingAction::RefreshDatabases,
                        false,
                    ),
                    SystemAction::FullUpgrade => self.ask_full_upgrade(),
                    SystemAction::UpdateAur => self.ask_update_aur(),
                    SystemAction::ReloadData => {
                        self.toast("Reloading package data…");
                        self.start_reload();
                    }
                    SystemAction::ClearAurCache => {
                        let path = aur::cache_path(&self.paths.cache_dir);
                        match std::fs::remove_file(&path) {
                            Ok(()) => {
                                self.toast("Cached AUR package list removed");
                                self.data.aur_loaded = false;
                                self.data.loading_aur = false;
                                self.start_loading();
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                                self.toast("AUR cache is already empty");
                            }
                            Err(err) => self.toast_error(format!("Could not remove cache: {err}")),
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn selected_targets(&self) -> Vec<(String, Source)> {
        self.browse
            .marked_or_current()
            .into_iter()
            .map(|row| (row.name.clone(), row.source))
            .collect()
    }

    fn install_specs(&self, targets: &[(String, Source)]) -> Result<Vec<CmdSpec>, String> {
        let mut pacman_names = Vec::new();
        let mut aur_names = Vec::new();
        for (name, source) in targets {
            match source {
                Source::Pacman => pacman_names.push(name.clone()),
                Source::Aur => aur_names.push(name.clone()),
            }
        }
        let mut specs = Vec::new();
        if !pacman_names.is_empty() {
            if !exec::have_sudo() {
                return Err("sudo is not available: cannot install system packages".to_string());
            }
            push_batched(
                &mut specs,
                "pacman",
                &[
                    "-S",
                    "--needed",
                    "--noconfirm",
                    "--color=never",
                    "--noprogressbar",
                ],
                &pacman_names,
                BatchKind::Sudo,
            );
        }
        if !aur_names.is_empty() {
            let helper = exec::aur_helper().ok_or_else(|| {
                "no AUR helper found: install yay or paru to build AUR packages".to_string()
            })?;
            push_batched(
                &mut specs,
                &helper,
                &["-S", "--needed", "--noconfirm"],
                &aur_names,
                BatchKind::Helper,
            );
        }
        Ok(specs)
    }

    fn remove_specs(&self, names: &[String], mode: RemoveMode) -> Vec<CmdSpec> {
        let flag = format!("-{}", mode.flag());
        let mut specs = Vec::new();
        push_batched(
            &mut specs,
            "pacman",
            &[
                flag.as_str(),
                "--noconfirm",
                "--color=never",
                "--noprogressbar",
            ],
            names,
            BatchKind::Sudo,
        );
        specs
    }

    fn update_specs(&self, targets: &[(String, Source)]) -> Vec<CmdSpec> {
        let mut pacman_names = Vec::new();
        let mut aur_names = Vec::new();
        for (name, source) in targets {
            match source {
                Source::Pacman => pacman_names.push(name.clone()),
                Source::Aur => aur_names.push(name.clone()),
            }
        }
        let mut specs = Vec::new();
        if !pacman_names.is_empty() {
            push_batched(
                &mut specs,
                "pacman",
                &[
                    "-S",
                    "--needed",
                    "--noconfirm",
                    "--color=never",
                    "--noprogressbar",
                ],
                &pacman_names,
                BatchKind::Sudo,
            );
        }
        if !aur_names.is_empty()
            && let Some(helper) = exec::aur_helper()
        {
            push_batched(
                &mut specs,
                &helper,
                &["-S", "--needed", "--noconfirm"],
                &aur_names,
                BatchKind::Helper,
            );
        }
        specs
    }

    fn downgrade_specs(&self, paths: &[PathBuf]) -> Vec<CmdSpec> {
        let files: Vec<String> = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let mut specs = Vec::new();
        push_batched(
            &mut specs,
            "pacman",
            &["-U", "--noconfirm", "--color=never", "--noprogressbar"],
            &files,
            BatchKind::Sudo,
        );
        specs
    }

    fn ask_primary_action(&mut self) {
        match self.browse.mode {
            BrowseMode::Install => self.ask_install(),
            BrowseMode::Remove => self.ask_remove(),
            BrowseMode::Update => self.ask_update_selected(),
            BrowseMode::Downgrade => self.ask_downgrade(),
        }
    }

    fn ask_install(&mut self) {
        let targets = self.selected_targets();
        if targets.is_empty() {
            self.toast("Select a package first");
            return;
        }
        let specs = match self.install_specs(&targets) {
            Ok(specs) => specs,
            Err(err) => {
                self.toast_error(err);
                return;
            }
        };
        let names: Vec<String> = targets
            .iter()
            .map(|(name, source)| {
                if *source == Source::Aur {
                    format!("{name} (AUR)")
                } else {
                    name.clone()
                }
            })
            .collect();
        self.ask_confirm(
            &format!("Install {} package(s)", targets.len()),
            summary_lines(&names),
            specs,
            PendingAction::Install(targets),
            false,
        );
    }

    fn ask_remove(&mut self) {
        if self.selected_targets().is_empty() {
            self.toast("Select a package first");
            return;
        }
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: install sudo or run PPM as root");
            return;
        }
        let index = REMOVE_MODES
            .iter()
            .position(|mode| *mode == self.remove_mode)
            .unwrap_or(1);
        self.remove_picker = Some(index);
    }

    fn confirm_remove(&mut self, mode: RemoveMode) {
        let names: Vec<String> = self
            .selected_targets()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        if names.is_empty() {
            self.toast("Select a package first");
            return;
        }
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: install sudo or run PPM as root");
            return;
        }
        self.remove_mode = mode;
        let specs = self.remove_specs(&names, mode);
        let mut summary = vec![format!("Mode: {} (-{})", mode.summary(), mode.flag())];
        if mode.is_dangerous() {
            summary.push(
                "DANGEROUS: dependency checks are skipped, this can break the system.".to_string(),
            );
        }
        summary.extend(summary_lines(&names));
        self.ask_confirm(
            &format!("Remove {} package(s) · {}", names.len(), mode.summary()),
            summary,
            specs,
            PendingAction::Remove(names, mode),
            mode.is_dangerous(),
        );
    }

    fn ask_update_selected(&mut self) {
        let targets = self.selected_targets();
        if targets.is_empty() {
            self.toast("No updates selected");
            return;
        }
        if targets.iter().any(|(_, source)| *source == Source::Pacman) && !exec::have_sudo() {
            self.toast_error("sudo is not available: cannot upgrade system packages");
            return;
        }
        if targets.iter().any(|(_, source)| *source == Source::Aur) && exec::aur_helper().is_none()
        {
            self.toast_error("no AUR helper found: install yay or paru");
            return;
        }
        let specs = self.update_specs(&targets);
        let summary: Vec<String> = self
            .browse
            .marked_or_current()
            .into_iter()
            .map(|row| match &row.kind {
                RowKind::Update { old, new } => format!("{}: {old} → {new}", row.name),
                _ => row.name.clone(),
            })
            .collect();
        self.ask_confirm(
            &format!("Upgrade {} package(s)", targets.len()),
            summary,
            specs,
            PendingAction::Update(targets),
            false,
        );
    }

    fn ask_update_all(&mut self) {
        let specs = self.upgrade_all_specs();
        if specs.is_empty() {
            self.toast_error("sudo is not available: cannot upgrade the system");
            return;
        }
        self.ask_confirm(
            "Full system upgrade",
            vec![
                "This will upgrade every installed package and all AUR packages.".to_string(),
                "Make sure important work is saved before continuing.".to_string(),
            ],
            specs,
            PendingAction::UpdateAll,
            true,
        );
    }

    fn ask_downgrade(&mut self) {
        let rows = self.browse.marked_or_current();
        if rows.is_empty() {
            self.toast("Select a cached package first");
            return;
        }
        let mut paths = Vec::new();
        let mut summary = Vec::new();
        for row in rows {
            if let RowKind::Cached { path, size, .. } = &row.kind {
                paths.push(path.clone());
                let installed = row.installed.as_deref().unwrap_or("not installed");
                summary.push(format!(
                    "{} {} ({}), installed: {installed}",
                    row.name,
                    row.version,
                    format_bytes(*size)
                ));
            }
        }
        if paths.is_empty() {
            return;
        }
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: cannot reinstall cached packages");
            return;
        }
        self.ask_confirm(
            "Reinstall cached package version",
            summary,
            self.downgrade_specs(&paths),
            PendingAction::Downgrade(paths),
            true,
        );
    }

    fn ask_download(&mut self) {
        if !self.browse.mode.supports_download() {
            self.toast("Download is only available on install/update screens");
            return;
        }
        if self.browse.filtered.is_empty() {
            self.toast("Nothing to download: no package matches the search");
            return;
        }
        let mut checked = HashSet::new();
        for index in &self.browse.filtered {
            if let Some(row) = self.browse.rows.get(*index)
                && self.browse.marked.contains(&row.name)
            {
                checked.insert(row.name.clone());
            }
        }
        if checked.is_empty()
            && let Some(row) = self.browse.current()
        {
            checked.insert(row.name.clone());
        }
        let selected = self
            .browse
            .selected
            .min(self.browse.filtered.len().saturating_sub(1));
        self.download_picker = Some(DownloadPicker {
            indices: self.browse.filtered.clone(),
            selected,
            offset: self.browse.offset,
            checked,
        });
    }

    fn ask_remove_orphans(&mut self) {
        if self.data.orphans.is_empty() {
            self.toast("No orphans to remove");
            return;
        }
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: cannot remove orphan packages");
            return;
        }
        let orphans = self.data.orphans.clone();
        let specs = self.remove_specs(&orphans, RemoveMode::Standard);
        self.ask_confirm(
            &format!("Remove {} orphan(s)", orphans.len()),
            summary_lines(&orphans),
            specs,
            PendingAction::RemoveOrphans(orphans),
            true,
        );
    }

    fn ask_clean_cache(&mut self) {
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: cannot clean the package cache");
            return;
        }
        self.ask_confirm(
            "Clean package cache",
            vec![
                format!(
                    "pacman -Sc will remove cached tarballs that are no longer installed (cache is {}).",
                    format_bytes(self.data.cache_size)
                ),
                "Installed packages are not affected, but downgrades may become impossible.".to_string(),
            ],
            vec![CmdSpec::privileged(
                "pacman",
                ["-Sc", "--noconfirm", "--color=never", "--noprogressbar"],
            )],
            PendingAction::CleanCache,
            true,
        );
    }

    fn ask_full_upgrade(&mut self) {
        self.ask_update_all();
    }

    fn ask_update_aur(&mut self) {
        let Some(helper) = exec::aur_helper() else {
            self.toast_error("no AUR helper found: install yay or paru");
            return;
        };
        self.ask_confirm(
            "Update AUR packages",
            vec![format!(
                "Upgrade all foreign packages through {helper} -Sua."
            )],
            vec![CmdSpec::helper(helper, ["-Sua", "--noconfirm"])],
            PendingAction::UpdateAur,
            true,
        );
    }

    fn ask_confirm(
        &mut self,
        title: &str,
        summary: Vec<String>,
        specs: Vec<CmdSpec>,
        action: PendingAction,
        danger: bool,
    ) {
        if specs.is_empty() {
            self.toast_error("Nothing to run");
            return;
        }
        let needs_sudo = specs.iter().any(CmdSpec::needs_sudo);
        if needs_sudo && !exec::have_sudo() {
            self.toast_error(
                "sudo is required for pacman operations: install sudo or run PPM as root",
            );
            return;
        }
        let mut summary = summary;
        if needs_sudo {
            summary.push(
                "Administrator rights required: PPM will ask for your sudo password before running."
                    .to_string(),
            );
        }
        let commands = specs.iter().map(CmdSpec::human).collect();
        self.confirm = Some(ConfirmDialog {
            title: title.to_string(),
            summary,
            commands,
            action,
            danger,
            needs_sudo,
            scroll: 0,
        });
    }

    fn upgrade_all_specs(&self) -> Vec<CmdSpec> {
        let mut specs = Vec::new();
        if exec::have_sudo() {
            specs.push(CmdSpec::privileged(
                "pacman",
                ["-Syu", "--noconfirm", "--color=never", "--noprogressbar"],
            ));
        }
        if let Some(helper) = exec::aur_helper() {
            specs.push(CmdSpec::helper(helper, ["-Sua", "--noconfirm"]));
        }
        specs
    }

    fn execute_action(&mut self, action: PendingAction) {
        if let PendingAction::Download(targets) = action {
            self.start_download(targets);
            return;
        }
        let run = match action {
            PendingAction::Install(targets) => match self.install_specs(&targets) {
                Ok(specs) => RunRequest {
                    title: format!("Installing {} package(s)", targets.len()),
                    specs,
                    reload: ReloadKind::All,
                },
                Err(err) => {
                    self.toast_error(err);
                    return;
                }
            },
            PendingAction::Remove(names, mode) => RunRequest {
                title: format!("Removing {} package(s) (-{})", names.len(), mode.flag()),
                specs: self.remove_specs(&names, mode),
                reload: ReloadKind::All,
            },
            PendingAction::Update(targets) => RunRequest {
                title: format!("Upgrading {} package(s)", targets.len()),
                specs: self.update_specs(&targets),
                reload: ReloadKind::All,
            },
            PendingAction::UpdateAll | PendingAction::FullUpgrade => RunRequest {
                title: "Full system upgrade".to_string(),
                specs: self.upgrade_all_specs(),
                reload: ReloadKind::All,
            },
            PendingAction::Downgrade(paths) => RunRequest {
                title: "Reinstalling cached packages".to_string(),
                specs: self.downgrade_specs(&paths),
                reload: ReloadKind::All,
            },
            PendingAction::RemoveOrphans(orphans) => RunRequest {
                title: format!("Removing {} orphan(s)", orphans.len()),
                specs: self.remove_specs(&orphans, RemoveMode::Standard),
                reload: ReloadKind::All,
            },
            PendingAction::CleanCache => RunRequest {
                title: "Cleaning package cache".to_string(),
                specs: vec![CmdSpec::privileged(
                    "pacman",
                    ["-Sc", "--noconfirm", "--color=never", "--noprogressbar"],
                )],
                reload: ReloadKind::All,
            },
            PendingAction::RefreshDatabases => RunRequest {
                title: "Refreshing package databases".to_string(),
                specs: vec![CmdSpec::privileged(
                    "pacman",
                    ["-Sy", "--noconfirm", "--color=never", "--noprogressbar"],
                )],
                reload: ReloadKind::All,
            },
            PendingAction::UpdateAur => {
                let Some(helper) = exec::aur_helper() else {
                    self.toast_error("no AUR helper found: install yay or paru");
                    return;
                };
                RunRequest {
                    title: "Updating AUR packages".to_string(),
                    specs: vec![CmdSpec::helper(helper, ["-Sua", "--noconfirm"])],
                    reload: ReloadKind::All,
                }
            }
            PendingAction::ClearLock => {
                let lock_path = self.lock_path();
                self.retry_after_lock = self.retry_run.take();
                self.begin_run(RunRequest {
                    title: "Removing the pacman lock file".to_string(),
                    specs: vec![CmdSpec::privileged("rm", ["-f", lock_path.as_str()])],
                    reload: ReloadKind::None,
                });
                return;
            }
            PendingAction::Download(_) => return,
        };
        self.begin_run(run);
    }

    fn lock_path(&self) -> String {
        self.data
            .system
            .as_ref()
            .and_then(|info| info.db_path.as_deref())
            .map(|db_path| format!("{}/db.lck", db_path.trim_end_matches('/')))
            .unwrap_or_else(|| "/var/lib/pacman/db.lck".to_string())
    }

    fn offer_lock_fix(&mut self, run: RunRequest, waited: bool) {
        let lock_path = self.lock_path();
        if !exec::have_sudo() && !exec::is_root() {
            self.toast_error(format!(
                "pacman database is locked: remove {lock_path} manually with sudo"
            ));
            return;
        }
        let sudo_pending = !exec::is_root()
            && !self
                .data
                .system
                .as_ref()
                .is_some_and(|info| info.sudo_ready);
        let mut summary = vec![
            format!("`{lock_path}` exists, so pacman refused to start."),
            "Another package manager (pacman, pamac, yay, paru, octopi…) may still be running, or a previous transaction was interrupted.".to_string(),
            "Removing the lock while another transaction is running can corrupt the package database.".to_string(),
        ];
        if waited {
            summary.push(
                "The package manager was waiting for the lock forever, so PPM stopped it."
                    .to_string(),
            );
        }
        summary.push(format!(
            "If no package manager is running, PPM removes the lock and retries “{}”.",
            run.title
        ));
        self.retry_run = Some(run.clone());
        self.confirm = Some(ConfirmDialog {
            title: "Pacman database is locked".to_string(),
            summary,
            commands: vec![format!("sudo rm -f {lock_path}")],
            action: PendingAction::ClearLock,
            danger: false,
            needs_sudo: sudo_pending,
            scroll: 0,
        });
    }

    fn begin_run(&mut self, run: RunRequest) {
        if run.specs.is_empty() {
            self.toast_error("Nothing to run");
            return;
        }
        if !run.specs.iter().any(CmdSpec::needs_sudo) {
            self.start_commands(run.title, run.specs, run.reload);
            return;
        }
        if !exec::have_sudo() {
            self.toast_error("sudo is not available: install sudo or run PPM as root");
            return;
        }
        self.pending_run = Some(run);
        self.sudo_probe = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let ready = exec::sudo_ready().await;
            let _ = tx.send(AppEvent::SudoProbe { ready });
        });
    }

    fn start_commands(
        &mut self,
        title: impl Into<String>,
        specs: Vec<CmdSpec>,
        reload: ReloadKind,
    ) {
        if specs.is_empty() {
            self.toast_error("Nothing to run");
            return;
        }
        let title = title.into();
        self.current_run = Some(RunRequest {
            title: title.clone(),
            specs: specs.clone(),
            reload,
        });
        self.lock_error = false;
        self.lock_waited = false;
        let mut operation = Operation::new(title);
        operation
            .lines
            .push((format!("running {} command(s)…", specs.len()), false));
        let cancel = operation.cancel.clone();
        self.overlay = Some(operation);
        if specs.iter().any(CmdSpec::needs_sudo) {
            let keepalive = cancel.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(240));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                interval.tick().await;
                loop {
                    tokio::select! {
                        _ = keepalive.cancelled() => break,
                        _ = interval.tick() => {
                            let _ = exec::capture("sudo", &["-n", "-v"]).await;
                        }
                    }
                }
            });
        }
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut last_code = 0;
            let mut cancelled = false;
            let mut failures = 0;
            for spec in &specs {
                let _ = tx.send(AppEvent::OpLine {
                    text: format!("$ {}", spec.display()),
                    error: false,
                });
                let _ = tx.send(AppEvent::OpStatus(format!("running {}", spec.label())));
                match exec::run_streamed(spec, &tx, &cancel).await {
                    RunOutcome::Exited(0) => {}
                    RunOutcome::Exited(code) => {
                        last_code = code;
                        failures += 1;
                        let _ = tx.send(AppEvent::OpLine {
                            text: format!("command exited with code {code}"),
                            error: true,
                        });
                    }
                    RunOutcome::Cancelled => {
                        cancelled = true;
                        break;
                    }
                    RunOutcome::Failed(message) => {
                        last_code = -1;
                        failures += 1;
                        let _ = tx.send(AppEvent::OpLine {
                            text: message,
                            error: true,
                        });
                    }
                }
                if cancelled {
                    break;
                }
            }
            let ok = !cancelled && last_code == 0;
            let message = if cancelled {
                "Cancelled".to_string()
            } else if ok {
                format!("{}: done", specs.len())
            } else {
                format!(
                    "{} command(s) failed (exit code {last_code})",
                    failures.max(1)
                )
            };
            cancel.cancel();
            let _ = tx.send(AppEvent::OpDone {
                ok,
                message,
                reload: if cancelled { ReloadKind::None } else { reload },
            });
        });
    }

    fn start_download(&mut self, targets: Vec<(String, Source)>) {
        let count = targets.len();
        self.lock_error = false;
        self.lock_waited = false;
        let mut operation = Operation::new(format!("Downloading {count} package(s)"));
        operation.status = "resolving download URLs…".to_string();
        let cancel = operation.cancel.clone();
        self.overlay = Some(operation);

        let tx = self.tx.clone();
        let client = self.client.clone();
        let downloads_dir = self.paths.downloads_dir.clone();
        tokio::spawn(async move {
            let downloader = Downloader::new(client.clone());
            let mut completed = 0usize;
            let mut skipped = 0usize;
            let mut failed = 0usize;
            let mut total_files = 0usize;
            for (index, (name, source)) in targets.iter().enumerate() {
                if cancel.is_cancelled() {
                    break;
                }
                let _ = tx.send(AppEvent::OpStatus(format!("resolving {name}…")));
                let urls = match source {
                    Source::Pacman => match pacman::download_urls(name).await {
                        Ok(urls) => urls,
                        Err(err) => {
                            let _ = tx.send(AppEvent::OpLine {
                                text: format!("{name}: {err}"),
                                error: true,
                            });
                            failed += 1;
                            continue;
                        }
                    },
                    Source::Aur => {
                        let url = aur::snapshot_url(name, None);
                        vec![(url, 0u64)]
                    }
                };
                for (url, size) in urls {
                    total_files += 1;
                    let ctx = DlCtx {
                        name,
                        index,
                        count: targets.len(),
                    };
                    let outcome = downloader
                        .fetch(&url, &downloads_dir, size, &ctx, &tx, &cancel)
                        .await;
                    match outcome {
                        DlOutcome::Done(path) => {
                            completed += 1;
                            let _ = tx.send(AppEvent::OpLine {
                                text: format!("saved {}", path.display()),
                                error: false,
                            });
                        }
                        DlOutcome::Skipped(path) => {
                            skipped += 1;
                            let _ = tx.send(AppEvent::OpLine {
                                text: format!("already downloaded: {}", path.display()),
                                error: false,
                            });
                        }
                        DlOutcome::Cancelled => {
                            let _ = tx.send(AppEvent::OpDone {
                                ok: false,
                                message: "Download cancelled".to_string(),
                                reload: ReloadKind::None,
                            });
                            return;
                        }
                        DlOutcome::Failed(err) => {
                            failed += 1;
                            let _ = tx.send(AppEvent::OpLine {
                                text: format!("{name}: {err}"),
                                error: true,
                            });
                        }
                    }
                }
            }
            let _ = tx.send(AppEvent::OpDone {
                ok: failed == 0,
                message: format!(
                    "Downloaded {completed} file(s), {skipped} already present, {failed} failed (of {total_files})"
                ),
                reload: ReloadKind::None,
            });
        });
    }
}

fn is_lock_wait(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("db.lck is present")
        || lower.contains("another pacman instance")
        || lower.contains("waiting for the lock")
}

fn is_lock_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("could not lock database")
        || lower.contains("unable to lock database")
        || lower.contains("failed to init transaction")
        || lower.contains("db.lck")
}

#[derive(Debug, Clone, Copy)]
enum BatchKind {
    Sudo,
    Helper,
}

fn push_batched(
    specs: &mut Vec<CmdSpec>,
    program: &str,
    base_args: &[&str],
    items: &[String],
    kind: BatchKind,
) {
    for chunk in items.chunks(100) {
        let mut args: Vec<String> = base_args.iter().map(|arg| arg.to_string()).collect();
        args.extend(chunk.iter().cloned());
        specs.push(match kind {
            BatchKind::Sudo => CmdSpec::privileged(program, args),
            BatchKind::Helper => CmdSpec::helper(program, args),
        });
    }
}

fn toggle_picker_row(picker: &mut DownloadPicker, rows: &[Row]) {
    if let Some(index) = picker.indices.get(picker.selected)
        && let Some(row) = rows.get(*index)
    {
        let name = row.name.clone();
        if !picker.checked.remove(&name) {
            picker.checked.insert(name);
        }
    }
}

fn summary_lines(items: &[String]) -> Vec<String> {
    const MAX: usize = 12;
    let mut lines: Vec<String> = items.iter().take(MAX).cloned().collect();
    if items.len() > MAX {
        lines.push(format!("… and {} more", items.len() - MAX));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_app() -> App {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        App::new(
            tx,
            Paths {
                cache_dir: PathBuf::from("/tmp/ppm-cache"),
                downloads_dir: PathBuf::from("/tmp/ppm-downloads"),
            },
            reqwest::Client::new(),
        )
    }

    #[test]
    fn filter_ranks_prefix_before_substring() {
        let mut state = BrowseState::new(BrowseMode::Install);
        state.rows = vec![
            Row {
                name: "my-linux".to_string(),
                source: Source::Pacman,
                version: "1".to_string(),
                installed: None,
                kind: RowKind::Package,
            },
            Row {
                name: "linux".to_string(),
                source: Source::Pacman,
                version: "2".to_string(),
                installed: None,
                kind: RowKind::Package,
            },
            Row {
                name: "linux-api-headers".to_string(),
                source: Source::Pacman,
                version: "3".to_string(),
                installed: None,
                kind: RowKind::Package,
            },
        ];
        state.filter = "linux".to_string();
        state.apply_filter();
        let names: Vec<&str> = state
            .filtered
            .iter()
            .map(|index| state.rows[*index].name.as_str())
            .collect();
        assert_eq!(names, ["linux", "linux-api-headers", "my-linux"]);
    }

    #[test]
    fn rows_are_built_from_merged_data() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("bash", "5.3.20-2", Source::Pacman),
            Package::new("linux", "7.3.6-1", Source::Pacman),
        ];
        app.data.aur_names = vec!["spotify".to_string()];
        app.data.aur_names.sort();
        app.data
            .installed
            .insert("bash".to_string(), "5.3.20-1".to_string());
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        assert_eq!(app.browse.rows.len(), 3);
        let bash = app
            .browse
            .rows
            .iter()
            .find(|row| row.name == "bash")
            .unwrap();
        assert_eq!(app.row_status(bash), Status::Upgrade);
    }

    #[test]
    fn status_uses_aur_versions_when_known() {
        let mut app = sample_app();
        app.data.aur_names = vec!["spotify".to_string()];
        app.data
            .installed
            .insert("spotify".to_string(), "1.2.0-1".to_string());
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        let row = app
            .browse
            .rows
            .iter()
            .find(|row| row.name == "spotify")
            .unwrap();
        assert_eq!(app.row_status(row), Status::Unknown);
        app.data
            .aur_versions
            .insert("spotify".to_string(), "1.3.0-1".to_string());
        let row = app
            .browse
            .rows
            .iter()
            .find(|row| row.name == "spotify")
            .unwrap();
        assert_eq!(app.row_status(row), Status::Upgrade);
    }

    #[test]
    fn marked_rows_are_used_as_action_targets() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("a", "1", Source::Pacman),
            Package::new("b", "1", Source::Pacman),
        ];
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        app.browse.marked.insert("a".to_string());
        app.browse.marked.insert("b".to_string());
        let targets = app.selected_targets();
        assert_eq!(targets.len(), 2);
    }

    #[test]
    fn tab_marks_packages_and_advances_the_cursor() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("a", "1", Source::Pacman),
            Package::new("b", "1", Source::Pacman),
            Package::new("c", "1", Source::Pacman),
        ];
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        assert_eq!(app.browse.selected, 0);
        app.handle_event(key(KeyCode::Tab));
        assert!(app.browse.marked.contains("a"));
        assert_eq!(app.browse.selected, 1);
        app.handle_event(key(KeyCode::Tab));
        assert!(app.browse.marked.contains("b"));
        assert_eq!(app.browse.selected, 2);
        app.handle_event(key(KeyCode::BackTab));
        assert!(app.browse.marked.contains("c"));
        assert_eq!(app.browse.selected, 1);
        assert_eq!(app.selected_targets().len(), 3);
    }

    #[test]
    fn tab_marks_in_the_download_picker_and_advances() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("a", "1", Source::Pacman),
            Package::new("b", "1", Source::Pacman),
            Package::new("c", "1", Source::Pacman),
        ];
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        app.ask_download();
        app.download_picker.as_mut().unwrap().checked.clear();
        app.handle_event(key(KeyCode::Tab));
        let picker = app.download_picker.as_ref().unwrap();
        assert!(picker.checked.contains("a"));
        assert_eq!(picker.selected, 1);
        app.handle_event(key(KeyCode::Tab));
        let picker = app.download_picker.as_ref().unwrap();
        assert!(picker.checked.contains("b"));
        assert_eq!(picker.checked.len(), 2);
        assert_eq!(picker.selected, 2);
    }

    #[test]
    fn removal_modes_expose_expected_pacman_flags() {
        let flags: Vec<&str> = REMOVE_MODES.iter().map(|mode| mode.flag()).collect();
        assert_eq!(flags, ["Rnc", "Rns", "Rn", "Rs", "R", "Rdd", "Rddn"]);
        assert!(RemoveMode::ForceIgnoreDependencies.is_dangerous());
        assert!(RemoveMode::ForceWithConfigs.is_dangerous());
        assert!(!RemoveMode::Standard.is_dangerous());
    }

    fn key(code: KeyCode) -> AppEvent {
        AppEvent::Input(Event::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }))
    }

    #[test]
    fn confirm_dialog_mentions_sudo_and_password_prompt() {
        if exec::is_root() || !exec::have_sudo() {
            return;
        }
        let mut app = sample_app();
        app.ask_confirm(
            "Test operation",
            vec!["package".to_string()],
            vec![CmdSpec::privileged("pacman", ["-S", "--needed", "package"])],
            PendingAction::CleanCache,
            false,
        );
        let dialog = app
            .confirm
            .as_ref()
            .expect("confirmation dialog should be open");
        assert!(dialog.needs_sudo);
        assert!(
            dialog
                .summary
                .iter()
                .any(|line| line.contains("Administrator rights")),
            "confirm dialog must mention the password prompt"
        );
        assert!(
            dialog
                .commands
                .iter()
                .all(|command| !command.contains("sudo -n")),
            "the dialog should show the human command, not sudo -n"
        );
        assert!(
            dialog
                .commands
                .iter()
                .any(|command| command.starts_with("sudo pacman"))
        );
    }

    #[test]
    fn download_picker_preselects_marked_packages() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("a", "1", Source::Pacman),
            Package::new("b", "1", Source::Pacman),
            Package::new("c", "1", Source::Pacman),
        ];
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        app.browse.marked.insert("a".to_string());
        app.browse.marked.insert("b".to_string());
        app.ask_download();
        let picker = app.download_picker.as_ref().expect("picker should be open");
        assert_eq!(picker.checked.len(), 2);
        assert!(picker.checked.contains("a"));
        assert!(picker.checked.contains("b"));
        assert!(!picker.checked.contains("c"));

        let position = picker
            .indices
            .iter()
            .position(|index| app.browse.rows[*index].name == "c")
            .unwrap();
        app.download_picker.as_mut().unwrap().selected = position;
        app.handle_event(key(KeyCode::Char(' ')));
        let picker = app.download_picker.as_ref().unwrap();
        assert!(picker.checked.contains("c"));
        assert_eq!(picker.checked.len(), 3);

        app.handle_event(key(KeyCode::Char(' ')));
        assert_eq!(app.download_picker.as_ref().unwrap().checked.len(), 2);
    }

    #[test]
    fn locked_database_offers_to_remove_the_lock_and_retry() {
        if !exec::have_sudo() && !exec::is_root() {
            return;
        }
        let mut app = sample_app();
        app.data.system = Some(SystemInfo {
            db_path: Some("/var/lib/pacman/".to_string()),
            ..Default::default()
        });
        app.current_run = Some(RunRequest {
            title: "Installing 1 package(s)".to_string(),
            specs: vec![CmdSpec::new("true", std::iter::empty::<&str>())],
            reload: ReloadKind::None,
        });
        app.handle_event(AppEvent::OpLine {
            text: "error: failed to init transaction (unable to lock database)".to_string(),
            error: true,
        });
        assert!(app.lock_error);
        app.handle_event(AppEvent::OpDone {
            ok: false,
            message: "1 command(s) failed (exit code 1)".to_string(),
            reload: ReloadKind::None,
        });
        let dialog = app
            .confirm
            .as_ref()
            .expect("a locked database should offer a fix");
        assert!(dialog.title.contains("locked"));
        assert!(matches!(dialog.action, PendingAction::ClearLock));
        assert!(
            dialog
                .commands
                .iter()
                .any(|command| command.contains("db.lck") && command.contains("rm -f"))
        );
        assert!(app.retry_run.is_some());
        assert!(!app.lock_error);
    }

    #[test]
    fn waiting_package_manager_is_stopped_and_offered_a_fix() {
        if !exec::have_sudo() && !exec::is_root() {
            return;
        }
        let mut app = sample_app();
        app.data.system = Some(SystemInfo {
            db_path: Some("/var/lib/pacman".to_string()),
            ..Default::default()
        });
        app.overlay = Some(Operation::new("Installing 1 package(s)"));
        app.current_run = Some(RunRequest {
            title: "Installing 1 package(s)".to_string(),
            specs: vec![CmdSpec::new("true", std::iter::empty::<&str>())],
            reload: ReloadKind::None,
        });
        app.handle_event(AppEvent::OpLine {
            text: "-> /var/lib/pacman/db.lck is present.".to_string(),
            error: false,
        });
        assert!(app.lock_waited);
        assert!(
            app.overlay
                .as_ref()
                .is_some_and(|operation| operation.cancel.is_cancelled()),
            "a command waiting for the lock must be stopped"
        );
        app.handle_event(AppEvent::OpDone {
            ok: false,
            message: "Cancelled".to_string(),
            reload: ReloadKind::None,
        });
        let dialog = app
            .confirm
            .as_ref()
            .expect("a waiting command should offer the lock fix");
        assert!(dialog.title.contains("locked"));
        assert!(
            dialog
                .summary
                .iter()
                .any(|line| line.contains("stopped it"))
        );
        assert!(app.retry_run.is_some());
    }

    #[test]
    fn unrelated_failures_do_not_offer_the_lock_fix() {
        let mut app = sample_app();
        app.current_run = Some(RunRequest {
            title: "Installing 1 package(s)".to_string(),
            specs: vec![CmdSpec::new("true", std::iter::empty::<&str>())],
            reload: ReloadKind::None,
        });
        app.handle_event(AppEvent::OpLine {
            text: "error: target not found: nope".to_string(),
            error: true,
        });
        app.handle_event(AppEvent::OpDone {
            ok: false,
            message: "1 command(s) failed (exit code 1)".to_string(),
            reload: ReloadKind::None,
        });
        assert!(app.confirm.is_none());
        assert!(app.retry_run.is_none());
    }

    #[test]
    fn cancelling_the_lock_dialog_drops_the_retry() {
        if !exec::have_sudo() && !exec::is_root() {
            return;
        }
        let mut app = sample_app();
        app.current_run = Some(RunRequest {
            title: "Installing 1 package(s)".to_string(),
            specs: vec![CmdSpec::new("true", std::iter::empty::<&str>())],
            reload: ReloadKind::None,
        });
        app.handle_event(AppEvent::OpLine {
            text: "error: could not lock database: File exists".to_string(),
            error: true,
        });
        app.handle_event(AppEvent::OpDone {
            ok: false,
            message: "1 command(s) failed (exit code 1)".to_string(),
            reload: ReloadKind::None,
        });
        app.handle_event(key(KeyCode::Esc));
        assert!(app.confirm.is_none());
        assert!(app.retry_run.is_none());
        assert!(app.retry_after_lock.is_none());
    }

    #[test]
    fn large_download_batches_ask_for_confirmation() {
        let mut app = sample_app();
        app.data.pacman_packages = (0..30)
            .map(|index| Package::new(format!("pkg{index}"), "1", Source::Pacman))
            .collect();
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        app.ask_download();
        app.handle_event(key(KeyCode::Char('a')));
        app.handle_event(key(KeyCode::Enter));
        let dialog = app
            .confirm
            .as_ref()
            .expect("a large download batch should ask for confirmation");
        assert!(dialog.title.contains("30"));
        assert!(dialog.commands.is_empty());
        assert!(matches!(dialog.action, PendingAction::Download(_)));
    }

    #[test]
    fn download_picker_defaults_to_the_current_row() {
        let mut app = sample_app();
        app.data.pacman_packages = vec![
            Package::new("a", "1", Source::Pacman),
            Package::new("b", "1", Source::Pacman),
        ];
        app.rebuild_packages();
        app.open_browse(BrowseMode::Install);
        app.browse.selected = 1;
        app.ask_download();
        let picker = app.download_picker.as_ref().expect("picker should be open");
        assert_eq!(picker.checked.len(), 1);
        assert!(picker.checked.contains("b"));
    }

    #[test]
    fn missing_sudo_credentials_open_the_password_prompt() {
        let mut app = sample_app();
        app.pending_run = Some(RunRequest {
            title: "Installing 1 package(s)".to_string(),
            specs: vec![CmdSpec::privileged("pacman", ["-S", "--needed", "a"])],
            reload: ReloadKind::All,
        });
        app.handle_event(AppEvent::SudoProbe { ready: false });
        let prompt = app.password.as_ref().expect("password prompt should open");
        assert_eq!(prompt.title, "Installing 1 package(s)");
        assert!(prompt.input.is_empty());

        for character in "hunter2".chars() {
            app.handle_event(key(KeyCode::Char(character)));
        }
        assert_eq!(app.password.as_ref().unwrap().input, "hunter2");
        assert!(!app.password.as_ref().unwrap().error.is_some());

        app.handle_event(key(KeyCode::Esc));
        assert!(app.password.is_none());
        assert!(app.pending_run.is_none());
    }

    #[test]
    fn cached_sudo_credentials_start_the_operation_without_a_prompt() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut app = sample_app();
        app.pending_run = Some(RunRequest {
            title: "Sudo probe test".to_string(),
            specs: vec![CmdSpec::privileged("true", std::iter::empty::<&str>())],
            reload: ReloadKind::None,
        });
        rt.block_on(async {
            app.handle_event(AppEvent::SudoProbe { ready: true });
        });
        assert!(app.password.is_none());
        assert!(app.overlay.is_some());
    }

    #[test]
    fn removal_command_uses_the_selected_mode() {
        let app = sample_app();
        let names = vec!["cowsay".to_string()];
        let standard = app.remove_specs(&names, RemoveMode::Standard);
        assert!(standard[0].args.iter().any(|arg| arg == "-Rns"));
        let forced = app.remove_specs(&names, RemoveMode::ForceWithConfigs);
        assert!(forced[0].args.iter().any(|arg| arg == "-Rddn"));
        assert!(forced[0].display().contains("pacman -Rddn"));
    }
}
