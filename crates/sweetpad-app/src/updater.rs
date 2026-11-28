//! Checking for new SweetPad releases, downloading and verifying the signed installer,
//! and launching it silently with session hand-off.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, Global, Task};
use sweetpad_core::update::{
    MANIFEST_URL, PlatformAsset, asset_for_platform, is_newer, parse_manifest, verify_installer,
};

use crate::app_state::app_state;
use crate::update_key::PUBLIC_KEY;

pub const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(3);
pub const UP_TO_DATE_HIDE_DELAY: Duration = Duration::from_secs(4);
pub const RELEASES_URL: &str = "https://github.com/NathanGdS/sweetpad/releases/latest";

/// HTTP operations for the updater, behind a trait so tests never touch the network.
pub trait UpdateClient: Send + Sync + 'static {
    fn fetch_manifest(&self) -> Result<String, String>;
    fn download(&self, url: &str) -> Result<Vec<u8>, String>;
}

pub struct HttpUpdateClient {
    user_agent: String,
}

impl HttpUpdateClient {
    pub fn new(version: &str) -> Self {
        HttpUpdateClient {
            user_agent: format!("SweetPad/{version}"),
        }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .user_agent(&self.user_agent)
            .build()
    }
}

impl UpdateClient for HttpUpdateClient {
    fn fetch_manifest(&self) -> Result<String, String> {
        self.agent()
            .get(MANIFEST_URL)
            .call()
            .map_err(|e| format!("Couldn't check for updates: {e}"))?
            .into_string()
            .map_err(|e| format!("Couldn't read update response: {e}"))
    }

    fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        let resp = self
            .agent()
            .get(url)
            .call()
            .map_err(|e| format!("Couldn't download update: {e}"))?;
        let mut bytes = Vec::new();
        resp.into_reader()
            .take(64 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Couldn't read downloaded installer: {e}"))?;
        Ok(bytes)
    }
}

/// Launching the verified NSIS installer, behind a trait so tests never spawn processes.
pub trait InstallerSpawner: Send + Sync + 'static {
    fn spawn_installer(&self, installer: &Path, args: &[String]) -> Result<(), String>;
}

pub struct SystemInstallerSpawner;

impl InstallerSpawner for SystemInstallerSpawner {
    fn spawn_installer(&self, installer: &Path, args: &[String]) -> Result<(), String> {
        std::process::Command::new(installer)
            .args(args)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't start the installer: {e}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, notes: String },
    Downloading,
    ReadyToInstall { installer: PathBuf },
    Failed(String),
}

/// Global handle to the [`Updater`] entity.
#[derive(Clone)]
pub struct GlobalUpdater(pub Entity<Updater>);

impl Global for GlobalUpdater {}

pub struct Updater {
    pub status: UpdateStatus,
    pub dismissed: bool,
    pub installed: bool,
    client: Arc<dyn UpdateClient>,
    spawner: Arc<dyn InstallerSpawner>,
    public_key: [u8; 32],
    pending_asset: Option<(String, PlatformAsset)>,
    task: Option<Task<()>>,
    hide_task: Option<Task<()>>,
}

impl Updater {
    pub fn new(cx: &App) -> Updater {
        let version = app_state(cx).version;
        Updater {
            status: UpdateStatus::Idle,
            dismissed: false,
            installed: is_installed(),
            client: Arc::new(HttpUpdateClient::new(version)),
            spawner: Arc::new(SystemInstallerSpawner),
            public_key: PUBLIC_KEY,
            pending_asset: None,
            task: None,
            hide_task: None,
        }
    }

    pub fn with_deps(
        client: Arc<dyn UpdateClient>,
        spawner: Arc<dyn InstallerSpawner>,
        public_key: [u8; 32],
        installed: bool,
    ) -> Updater {
        Updater {
            status: UpdateStatus::Idle,
            dismissed: false,
            installed,
            client,
            spawner,
            public_key,
            pending_asset: None,
            task: None,
            hide_task: None,
        }
    }

    /// Installs the global updater and schedules the startup check (3 s after startup when
    /// running a release version with `settings.check_updates` enabled).
    pub fn init(cx: &mut App) -> Entity<Updater> {
        let entity = cx.new(|cx| Updater::new(cx));
        cx.set_global(GlobalUpdater(entity.clone()));
        entity.update(cx, |u, cx| u.schedule_startup_check(cx));
        entity
    }

    pub fn schedule_startup_check(&mut self, cx: &mut Context<Self>) {
        let state = app_state(cx);
        if state.version == "0.0.0" || !state.settings.check_updates || self.public_key == [0u8; 32]
        {
            return;
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STARTUP_CHECK_DELAY).await;
            this.update(cx, |u, cx| u.check(false, cx)).ok();
        }));
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.dismissed = true;
        if matches!(
            self.status,
            UpdateStatus::UpToDate | UpdateStatus::Failed(_)
        ) {
            self.status = UpdateStatus::Idle;
        }
        cx.notify();
    }

    pub fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let current = app_state(cx).version.to_string();
        if !manual && (current == "0.0.0" || self.public_key == [0u8; 32]) {
            return;
        }
        self.hide_task = None;
        self.dismissed = false;
        if manual {
            self.status = UpdateStatus::Checking;
            cx.notify();
        }
        let client = self.client.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { client.fetch_manifest() })
                .await;
            this.update(cx, |u, cx| u.finish_check(res, &current, manual, cx))
                .ok();
        }));
    }

    fn finish_check(
        &mut self,
        res: Result<String, String>,
        current: &str,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        let fail = |u: &mut Self, msg: String, cx: &mut Context<Self>| {
            log::warn!("update check failed: {msg}");
            if manual {
                u.status = UpdateStatus::Failed(msg);
            } else {
                u.status = UpdateStatus::Idle;
            }
            cx.notify();
        };
        let body = match res {
            Ok(b) => b,
            Err(e) => return fail(self, e, cx),
        };
        let manifest = match parse_manifest(&body) {
            Ok(m) => m,
            Err(e) => return fail(self, e.to_string(), cx),
        };
        if !is_newer(current, &manifest.version) {
            if manual {
                self.status = UpdateStatus::UpToDate;
                self.hide_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(UP_TO_DATE_HIDE_DELAY).await;
                    this.update(cx, |u, cx| {
                        if u.status == UpdateStatus::UpToDate {
                            u.status = UpdateStatus::Idle;
                            cx.notify();
                        }
                    })
                    .ok();
                }));
            } else {
                self.status = UpdateStatus::Idle;
            }
            cx.notify();
            return;
        }
        let asset = match asset_for_platform(&manifest) {
            Ok(a) => a.clone(),
            Err(e) => return fail(self, e.to_string(), cx),
        };
        self.pending_asset = Some((manifest.version.clone(), asset));
        self.status = UpdateStatus::Available {
            version: manifest.version,
            notes: manifest.notes,
        };
        cx.notify();
    }

    /// Downloads, verifies and launches the installer (or opens the release page for
    /// portable runs).
    pub fn install(&mut self, cx: &mut Context<Self>) {
        if !self.installed {
            let url = match &self.status {
                UpdateStatus::Available { notes, .. }
                    if sweetpad_core::update::is_release_page(notes) =>
                {
                    notes.clone()
                }
                _ => RELEASES_URL.to_string(),
            };
            cx.open_url(&url);
            return;
        }
        let Some((version, asset)) = self.pending_asset.clone() else {
            return;
        };
        self.status = UpdateStatus::Downloading;
        self.dismissed = false;
        cx.notify();
        let client = self.client.clone();
        let public_key = self.public_key;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let bytes = client.download(&asset.url)?;
                    verify_installer(&bytes, &asset, &public_key).map_err(|e| e.to_string())?;
                    let dir = std::env::temp_dir().join("sweetpad-update");
                    std::fs::create_dir_all(&dir)
                        .map_err(|e| format!("Couldn't create temp folder: {e}"))?;
                    let installer = dir.join(format!("sweetpad-{version}-setup.exe"));
                    sweetpad_core::fsio::atomic_write(&installer, &bytes)
                        .map_err(|e| format!("Couldn't write installer: {e}"))?;
                    Ok::<PathBuf, String>(installer)
                })
                .await;
            this.update(cx, |u, cx| match res {
                Ok(installer) => {
                    u.status = UpdateStatus::ReadyToInstall {
                        installer: installer.clone(),
                    };
                    cx.notify();
                    if !crate::persistence::flush_and_check(cx) {
                        // Restarting now would lose the unsaved text.
                        u.status = UpdateStatus::Failed(
                            "Some changes aren't saved yet. Try again once they are.".into(),
                        );
                        cx.notify();
                        return;
                    }
                    let pid = std::process::id();
                    let args = vec![
                        "/S".to_string(),
                        format!("/WAITPID={pid}"),
                        "/RELAUNCH".to_string(),
                    ];
                    match u.spawner.spawn_installer(&installer, &args) {
                        Ok(()) => cx.quit(),
                        Err(e) => {
                            u.status = UpdateStatus::Failed(e);
                            cx.notify();
                        }
                    }
                }
                Err(e) => {
                    u.status = UpdateStatus::Failed(e);
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}

/// True when the running executable lives in `%LOCALAPPDATA%\Programs\SweetPad`.
pub fn is_installed() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    is_installed_at(&exe, Path::new(&local))
}

pub fn is_installed_at(exe: &Path, local_app_data: &Path) -> bool {
    let Some(parent) = exe.parent() else {
        return false;
    };
    let expected = local_app_data.join("Programs").join("SweetPad");
    parent.to_string_lossy().to_lowercase() == expected.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use gpui::TestAppContext;
    use std::sync::Mutex;
    use sweetpad_core::update::{DOWNLOAD_PREFIX, public_key_for, sha256_hex, sign_bytes};

    const SECRET: [u8; 32] = [11u8; 32];

    struct FakeClient {
        manifest: Mutex<Result<String, String>>,
        download: Mutex<Result<Vec<u8>, String>>,
        checks: Mutex<usize>,
    }

    impl FakeClient {
        fn new(manifest: Result<String, String>, download: Result<Vec<u8>, String>) -> Arc<Self> {
            Arc::new(FakeClient {
                manifest: Mutex::new(manifest),
                download: Mutex::new(download),
                checks: Mutex::new(0),
            })
        }

        fn check_count(&self) -> usize {
            *self.checks.lock().unwrap()
        }
    }

    impl UpdateClient for FakeClient {
        fn fetch_manifest(&self) -> Result<String, String> {
            *self.checks.lock().unwrap() += 1;
            self.manifest.lock().unwrap().clone()
        }

        fn download(&self, _url: &str) -> Result<Vec<u8>, String> {
            self.download.lock().unwrap().clone()
        }
    }

    #[derive(Default)]
    struct FakeSpawner {
        calls: Mutex<Vec<(PathBuf, Vec<String>)>>,
    }

    impl InstallerSpawner for FakeSpawner {
        fn spawn_installer(&self, installer: &Path, args: &[String]) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push((installer.to_path_buf(), args.to_vec()));
            Ok(())
        }
    }

    fn signed_manifest(version: &str, installer_bytes: &[u8], secret: &[u8; 32]) -> String {
        let sha = sha256_hex(installer_bytes);
        let sig = sign_bytes(installer_bytes, secret);
        let url = format!("{DOWNLOAD_PREFIX}v{version}/sweetpad-{version}-windows-amd64-setup.exe");
        format!(
            r#"{{"version":"{version}","notes":"https://github.com/NathanGdS/sweetpad/releases/tag/v{version}","pub_date":"2026-11-27T00:00:00Z","platforms":{{"windows-x86_64":{{"url":"{url}","sha256":"{sha}","signature":"{sig}"}}}}}}"#
        )
    }

    fn setup_updater(
        cx: &mut TestAppContext,
        version: &'static str,
        client: Arc<FakeClient>,
        spawner: Arc<FakeSpawner>,
    ) -> Entity<Updater> {
        let _dir = test_support::init(cx);
        cx.update(|cx| {
            cx.global_mut::<crate::app_state::AppState>().version = version;
            let pk = public_key_for(&SECRET);
            let entity = cx.new(|_| Updater::with_deps(client, spawner, pk, true));
            cx.set_global(GlobalUpdater(entity.clone()));
            entity
        })
    }

    #[test]
    fn is_installed_checks_localappdata_programs_sweetpad() {
        let local = Path::new(r"C:\Users\Alice\AppData\Local");
        assert!(is_installed_at(
            Path::new(r"c:\users\alice\appdata\local\programs\sweetpad\sweetpad.exe"),
            local
        ));
        assert!(!is_installed_at(
            Path::new(r"D:\Downloads\sweetpad.exe"),
            local
        ));
    }

    #[gpui::test]
    fn no_check_on_dev_version(cx: &mut TestAppContext) {
        let client = FakeClient::new(Ok(String::new()), Ok(Vec::new()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.0.0", client.clone(), spawner);
        updater.update(cx, |u, cx| u.schedule_startup_check(cx));
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        assert_eq!(client.check_count(), 0);
        assert_eq!(
            updater.read_with(cx, |u, _| u.status.clone()),
            UpdateStatus::Idle
        );
    }

    #[gpui::test]
    fn available_when_newer(cx: &mut TestAppContext) {
        let manifest = signed_manifest("0.2.0", b"setup-exe", &SECRET);
        let client = FakeClient::new(Ok(manifest), Ok(Vec::new()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner);
        updater.update(cx, |u, cx| u.check(false, cx));
        cx.run_until_parked();
        assert_eq!(
            updater.read_with(cx, |u, _| u.status.clone()),
            UpdateStatus::Available {
                version: "0.2.0".into(),
                notes: "https://github.com/NathanGdS/sweetpad/releases/tag/v0.2.0".into(),
            }
        );
    }

    #[gpui::test]
    fn up_to_date_when_same(cx: &mut TestAppContext) {
        let manifest = signed_manifest("0.1.0", b"setup-exe", &SECRET);
        let client = FakeClient::new(Ok(manifest), Ok(Vec::new()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner);
        updater.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        assert_eq!(
            updater.read_with(cx, |u, _| u.status.clone()),
            UpdateStatus::UpToDate
        );
    }

    #[gpui::test]
    fn auto_check_network_error_stays_idle(cx: &mut TestAppContext) {
        let client = FakeClient::new(Err("offline".into()), Ok(Vec::new()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner);
        updater.update(cx, |u, cx| u.check(false, cx));
        cx.run_until_parked();
        assert_eq!(
            updater.read_with(cx, |u, _| u.status.clone()),
            UpdateStatus::Idle
        );
    }

    #[gpui::test]
    fn manual_check_network_error_shows_failed(cx: &mut TestAppContext) {
        let client = FakeClient::new(Err("DNS lookup failed".into()), Ok(Vec::new()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner);
        updater.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        assert_eq!(
            updater.read_with(cx, |u, _| u.status.clone()),
            UpdateStatus::Failed("DNS lookup failed".into())
        );
    }

    #[gpui::test]
    fn install_refuses_bad_signature(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let wrong_secret = [99u8; 32];
        let bytes = b"tampered-installer".to_vec();
        let manifest = signed_manifest("9.9.1", &bytes, &wrong_secret);
        let client = FakeClient::new(Ok(manifest), Ok(bytes));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner.clone());

        let target = std::env::temp_dir()
            .join("sweetpad-update")
            .join("sweetpad-9.9.1-setup.exe");
        let _ = std::fs::remove_file(&target);

        updater.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        updater.update(cx, |u, cx| u.install(cx));
        cx.run_until_parked();

        let status = updater.read_with(cx, |u, _| u.status.clone());
        assert!(
            matches!(&status, UpdateStatus::Failed(msg) if msg.contains("signature")),
            "{status:?}"
        );
        assert!(!target.exists(), "unverified installer is never written");
        assert!(spawner.calls.lock().unwrap().is_empty());
    }

    #[gpui::test]
    fn install_waits_while_a_note_is_not_saved(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let bytes = b"valid-signed-installer-payload".to_vec();
        let manifest = signed_manifest("9.9.3", &bytes, &SECRET);
        let client = FakeClient::new(Ok(manifest), Ok(bytes));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner.clone());
        // A write that keeps failing (a folder where the file goes).
        let blocked = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            let writer = crate::app_state::app_state(cx).writer.clone();
            writer.write(blocked.path().to_path_buf(), b"x".to_vec());
            assert!(writer.flush(std::time::Duration::from_secs(5)));
        });

        updater.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        updater.update(cx, |u, cx| u.install(cx));
        cx.run_until_parked();

        assert!(spawner.calls.lock().unwrap().is_empty(), "no restart");
        let status = updater.read_with(cx, |u, _| u.status.clone());
        assert!(
            matches!(&status, UpdateStatus::Failed(m) if m.contains("saved")),
            "{status:?}"
        );
    }

    #[gpui::test]
    fn install_writes_verified_installer(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let bytes = b"valid-signed-installer-payload".to_vec();
        let manifest = signed_manifest("9.9.2", &bytes, &SECRET);
        let client = FakeClient::new(Ok(manifest), Ok(bytes.clone()));
        let spawner = Arc::new(FakeSpawner::default());
        let updater = setup_updater(cx, "0.1.0", client, spawner.clone());

        updater.update(cx, |u, cx| u.check(true, cx));
        cx.run_until_parked();
        updater.update(cx, |u, cx| u.install(cx));
        cx.run_until_parked();

        let calls = spawner.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        let (path, args) = &calls[0];
        assert!(path.ends_with("sweetpad-9.9.2-setup.exe"));
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        let pid = std::process::id();
        assert_eq!(
            args,
            &vec![
                "/S".to_string(),
                format!("/WAITPID={pid}"),
                "/RELAUNCH".to_string()
            ]
        );
        let _ = std::fs::remove_file(path);
    }
}
