//! Checking for a newer version, fetching it and handing over to Windows Installer.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use vbuild::update::{self, Releases, Update};
use vbuild::version::Version;

use super::{Dialog, Pending, VBuildApp};

enum Reply {
    Checked(Result<Releases, String>),
    Downloaded(Result<PathBuf, String>),
}

pub struct Updater {
    pub version: Version,
    /// The reply awaited from the background thread.
    task: Option<Receiver<Reply>>,
    /// Shown on the Updates page of the settings.
    pub status: String,
    /// Whether the user asked for the check under way, and so wants to hear back.
    asked: bool,
    /// Whether this version is among the releases, once GitHub has said.
    published: Option<bool>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            version: Version::installed(),
            task: None,
            status: String::new(),
            asked: false,
            published: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// Runs `work` in the background so the editor stays usable.
    fn start(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Reply + Send + 'static) {
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(work());
            ctx.request_repaint();
        });
        self.task = Some(receive);
    }

    pub fn check(&mut self, ctx: &egui::Context, asked: bool) {
        if self.busy() {
            return;
        }
        self.asked = asked;
        self.status = "Checking for updates...".into();
        let current = self.version;
        self.start(ctx, move || Reply::Checked(update::check(current)));
    }

    pub fn download(&mut self, ctx: &egui::Context, update: Update) {
        if self.busy() {
            return;
        }
        self.status = format!("Downloading VBuild {}...", update.version);
        let dir = std::env::temp_dir().join("VBuild-update");
        self.start(ctx, move || Reply::Downloaded(update::download(&update, &dir)));
    }
}

/// Starts the installer, which replaces this copy and opens the new one.
pub fn run_installer(path: &Path) -> std::io::Result<()> {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    std::process::Command::new(PathBuf::from(windows).join(r"System32\msiexec.exe"))
        .arg("/i")
        .arg(path)
        // Progress only, never restart the PC, and ask before closing other copies.
        .args(["/passive", "/norestart", "MSIRESTARTMANAGERCONTROL=Disable", "RELAUNCH=1"])
        .spawn()
        .map(drop)
}

impl VBuildApp {
    /// Whether to mark this copy as a development build: its version is not among
    /// the releases. Without an answer from GitHub, what it said last time counts.
    pub(super) fn is_devbuild(&self) -> bool {
        match self.updater.published {
            Some(published) => !published,
            // Say nothing while the question is still out.
            None => {
                !self.updater.busy() && self.settings.released != self.updater.version.to_string()
            }
        }
    }

    /// Acts on whatever the background thread has finished.
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        // Wait for a quiet moment, so nothing is interrupted.
        if self.dialog.is_some() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let Some(task) = &self.updater.task else { return };
        let reply = match task.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.updater.task = None;
                self.updater.status = "The update stopped unexpectedly.".into();
                return;
            }
        };
        self.updater.task = None;
        match reply {
            Reply::Checked(Ok(releases)) => {
                self.updater.published = Some(releases.published);
                // Remembered for starts without a connection.
                let version = self.updater.version.to_string();
                if releases.published {
                    self.settings.released = version;
                } else if self.settings.released == version {
                    self.settings.released.clear();
                }
                match releases.newer {
                    Some(update) => {
                        self.updater.status = format!("VBuild {} is available.", update.version);
                        self.dialog = Some(Dialog::Update(update));
                    }
                    None => {
                        self.updater.status = "No newer version has been published.".into();
                    }
                }
            }
            // Being offline at startup is not worth a message.
            Reply::Checked(Err(e)) => {
                self.updater.status = format!("Could not check for updates: {e}");
                if self.updater.asked {
                    self.status.clone_from(&self.updater.status);
                }
            }
            Reply::Downloaded(Ok(path)) => {
                self.updater.status = "Update downloaded.".into();
                self.request(Pending::Update(path));
            }
            Reply::Downloaded(Err(e)) => {
                self.updater.status = "The download failed.".into();
                self.message("Could not download the update", e);
            }
        }
    }
}
