use anyhow::Result;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// Threat levels for surveillance events and security notifications
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ThreatLevel {
    Seguro,
    Baixo,
    Medio,
    Alto,
    InvasaoCritica,
}

impl ThreatLevel {
    pub fn is_critical(&self) -> bool {
        matches!(self, ThreatLevel::InvasaoCritica)
    }

    pub fn requires_audible_alert(&self) -> bool {
        matches!(self, ThreatLevel::Alto | ThreatLevel::InvasaoCritica)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ThreatLevel::Seguro => "Seguro",
            ThreatLevel::Baixo => "Baixo",
            ThreatLevel::Medio => "Médio",
            ThreatLevel::Alto => "Alto",
            ThreatLevel::InvasaoCritica => "Invasão Crítica",
        }
    }
}

/// In-memory record of a dispatched notification
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationRecord {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub title: String,
    pub message: String,
    pub threat: ThreatLevel,
    pub delivered: bool,
    pub audible_alert: bool,
}

/// Universal trait for a desktop notification service
pub trait DesktopNotificationService: Send + Sync {
    fn send_notification(&self, title: &str, message: &str, threat: ThreatLevel) -> Result<()>;
}

// -----------------------------------------------------------------------------
// Windows native API FFI (zero-dependency user32.dll bindings for sound alerts)
#[cfg(target_os = "windows")]
#[allow(dead_code)]
mod win_ffi {
    pub const MB_ICONHAND: u32 = 0x0000_0010;
    pub const MB_ICONEXCLAMATION: u32 = 0x0000_0030;
    pub const MB_ICONASTERISK: u32 = 0x0000_0040;
    pub const MB_OK: u32 = 0x0000_0000;

    #[link(name = "user32")]
    extern "system" {
        pub fn MessageBeep(uType: u32) -> i32;
    }
}

/// Notificador de Desktop nativo do Windows (Toast + Alerta Sonoro MessageBeep)
pub struct WindowsToastNotifier {
    pub dry_run: bool,
    history: Arc<Mutex<Vec<NotificationRecord>>>,
}

impl WindowsToastNotifier {
    pub fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            history: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    pub fn history(&self) -> Vec<NotificationRecord> {
        self.history.lock().clone()
    }

    pub fn last_notification(&self) -> Option<NotificationRecord> {
        self.history.lock().last().cloned()
    }

    pub fn clear_history(&self) {
        self.history.lock().clear();
    }

    pub fn notification_count(&self) -> usize {
        self.history.lock().len()
    }
}

impl Default for WindowsToastNotifier {
    fn default() -> Self {
        Self::new(false)
    }
}

impl DesktopNotificationService for WindowsToastNotifier {
    fn send_notification(&self, title: &str, message: &str, threat: ThreatLevel) -> Result<()> {
        let audible_alert = threat.requires_audible_alert();
        let record = NotificationRecord {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            title: title.to_string(),
            message: message.to_string(),
            threat,
            delivered: true,
            audible_alert,
        };

        // Write to the auditable in-memory history
        self.history.lock().push(record);

        if self.dry_run {
            tracing::info!(
                title = %title,
                message = %message,
                threat = ?threat,
                "WindowsToastNotifier [DRY-RUN] Notificação registrada com sucesso"
            );
            return Ok(());
        }

        // Native execution on Windows
        #[cfg(target_os = "windows")]
        {
            // 1. Native synchronous sound alert through Win32 MessageBeep
            if audible_alert {
                unsafe {
                    let sound_type = if threat == ThreatLevel::InvasaoCritica {
                        win_ffi::MB_ICONHAND
                    } else if threat == ThreatLevel::Alto {
                        win_ffi::MB_ICONEXCLAMATION
                    } else {
                        win_ffi::MB_ICONASTERISK
                    };
                    let _ = win_ffi::MessageBeep(sound_type);
                }
            }

            // 2. Non-blocking Windows toast notification dispatch
            let title_owned = title.to_string();
            let msg_owned = message.to_string();
            std::thread::spawn(move || {
                let safe_title = title_owned.replace('"', "`\"");
                let safe_msg = msg_owned.replace('"', "`\"");
                let ps_script = format!(
                    "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
                     $template = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
                     $nodes = $template.GetElementsByTagName('text'); \
                     $nodes.Item(0).AppendChild($template.CreateTextNode(\"{safe_title}\")) > $null; \
                     $nodes.Item(1).AppendChild($template.CreateTextNode(\"{safe_msg}\")) > $null; \
                     $toast = [Windows.UI.Notifications.ToastNotification]::new($template); \
                     [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('ALR Surveillance').Show($toast);"
                );

                #[cfg(target_os = "windows")]
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("powershell");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    &ps_script,
                ]);
                #[cfg(target_os = "windows")]
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

                let _ = cmd.spawn();
            });
        }

        #[cfg(not(target_os = "windows"))]
        {
            let title_owned = title.to_string();
            let msg_owned = message.to_string();
            let urgency = match threat {
                ThreatLevel::InvasaoCritica | ThreatLevel::Alto => "critical",
                _ => "normal",
            };
            let _ = std::process::Command::new("notify-send")
                .arg("-u")
                .arg(urgency)
                .arg("-a")
                .arg("ALR Surveillance")
                .arg(&title_owned)
                .arg(&msg_owned)
                .spawn();

            tracing::info!(
                title = %title,
                message = %message,
                threat = ?threat,
                "DesktopNotificationService [NON-WINDOWS] Notificação enviada via notify-send ou log"
            );
        }
        Ok(())
    }
}
