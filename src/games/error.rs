use super::Game;

/// Why a run ended without achievements.
#[derive(Debug, PartialEq)]
pub enum ExportError {
    /// The user pressed stop. Not an error to them.
    Cancelled,
    KeyMissing {
        version: Option<u32>,
        saw_handshake: bool,
    },
    SessionSeedMissing,
    BruteforceFailed,
    SessionKeyLost,
    /// The game received packets that the capture missed.
    PacketsLost,
    /// The packets ran out before any achievements came by.
    CaptureEnded,
    #[cfg_attr(feature = "pktmon", allow(dead_code))]
    NoDevices,
    CaptureFailed(String),
    AchievementIds(String),
    /// A capture file that could not be read.
    CaptureUnreadable(String),
    Internal(String),
    Other(String),
}

impl From<anyhow::Error> for ExportError {
    fn from(e: anyhow::Error) -> Self {
        Self::Other(e.to_string())
    }
}

/// What to show the user about an [`ExportError`].
pub struct ErrorReport {
    pub title: String,
    pub detail: Option<String>,
    pub steps: Vec<String>,
    /// Whether to ask for a ticket if the steps don't help.
    pub support: bool,
    /// Whether a new live run could get past this.
    pub can_retry: bool,
}

const RESTART_STEPS: [&str; 3] = [
    "Close the game completely.",
    "Click Try again below and wait until the exporter says it's ready.",
    "Start the game and log in.",
];

const NEW_CAPTURE_STEPS: [&str; 4] = [
    "Close the game completely.",
    "Start a new capture, and only then start the game and log in.",
    "Wait until you're fully in the game before ending the capture.",
    "Load the new capture.",
];

/// The exporter downloads new keys by itself, see [`super::keys::Keys::latest`].
const KEY_NOT_OUT_STEP: &str = "If it keeps happening, the game has probably been updated and its new key isn't out yet. Try again later.";

const KEY_NOT_OUT_FILE_STEP: &str = "If it keeps happening, the game has probably been updated and its new key isn't out yet. Keep the capture and load it again later.";

fn restart_steps() -> Vec<String> {
    RESTART_STEPS.iter().map(|step| step.to_string()).collect()
}

impl ExportError {
    /// The report for a loaded capture, where only making a new one can help.
    pub fn file_report(&self, game: Game) -> ErrorReport {
        let mut report = self.report(game);
        // A ticket asks for the packets of the latest live run.
        report.support = false;
        report.can_retry = false;

        match self {
            Self::KeyMissing {
                saw_handshake: false,
                ..
            } => {
                report.title = "The capture started after the game".to_string();
                report.detail =
                    Some("The capture has to be running before the game logs in.".to_string());
            }
            Self::KeyMissing { .. }
            | Self::SessionSeedMissing
            | Self::BruteforceFailed
            | Self::SessionKeyLost
            | Self::PacketsLost => {}
            Self::CaptureEnded => {
                report.title = "The capture ended before any achievements".to_string();
            }
            // Nothing a new capture would change.
            _ => return report,
        }

        let update_step = report.steps.pop().and_then(|step| {
            if step == KEY_NOT_OUT_STEP {
                Some(KEY_NOT_OUT_FILE_STEP.to_string())
            } else {
                Some(step).filter(|step| step.contains("exporter update"))
            }
        });
        report.steps = NEW_CAPTURE_STEPS
            .iter()
            .map(|step| step.to_string())
            .chain(update_step)
            .collect();
        report
    }

    pub fn report(&self, game: Game) -> ErrorReport {
        let mut report = ErrorReport {
            title: String::new(),
            detail: None,
            steps: Vec::new(),
            support: true,
            can_retry: true,
        };

        match self {
            Self::Cancelled => report.title = "The run was stopped".to_string(),
            Self::KeyMissing { saw_handshake, .. } => {
                if *saw_handshake {
                    report.title = "Couldn't find the key for this game version".to_string();
                } else {
                    report.title = "The exporter started after the game".to_string();
                    report.detail =
                        Some("The exporter has to be running before the game logs in.".to_string());
                }
                report.steps = restart_steps();
                if game == Game::Hsr {
                    report.steps.push(KEY_NOT_OUT_STEP.to_string());
                }
            }
            Self::SessionSeedMissing => {
                report.title = "Couldn't find the session key's seed".to_string();
                report.steps = restart_steps();
                report.steps.push(
                    "If it keeps happening, the game has probably been updated. Wait for an exporter update."
                        .to_string(),
                );
            }
            Self::BruteforceFailed => {
                report.title = "Couldn't work out the session key".to_string();
                report.steps = restart_steps();
            }
            Self::SessionKeyLost => {
                report.title = "The session key stopped working".to_string();
                report.detail = Some(
                    "This can happen when the game reconnects while it's being read.".to_string(),
                );
                report.steps = restart_steps();
            }
            Self::PacketsLost => {
                report.title = "Some of the game's packets weren't captured".to_string();
                report.detail = Some(
                    "The game received them, but the exporter never got to see them.".to_string(),
                );
                report.steps = restart_steps();
                #[cfg(feature = "pktmon")]
                report.steps.insert(
                    2,
                    "This time the exporter captures in another way, which may get them all."
                        .to_string(),
                );
                report.steps.push(
                    "If it keeps happening on Wi-Fi, use an Ethernet cable if you can.".to_string(),
                );
                #[cfg(feature = "pktmon")]
                report.steps.push(
                    "Otherwise, try the pcap version of the exporter, which captures packets differently."
                        .to_string(),
                );
            }
            Self::CaptureEnded => {
                report.title = "Stopped receiving packets before any achievements".to_string();
                report.steps = restart_steps();
            }
            Self::NoDevices => {
                report.title = "No network devices found".to_string();
                report
                    .steps
                    .push("Make sure you are connected to the internet.".to_string());
                #[cfg(feature = "pcap")]
                report
                    .steps
                    .push("Make sure Npcap is installed.".to_string());
                report.support = false;
            }
            Self::CaptureFailed(e) => {
                report.title = "Couldn't capture packets".to_string();
                report.detail = (!e.is_empty()).then(|| e.clone());
                #[cfg(feature = "pcap")]
                report.steps.push(
                    "Make sure Npcap is installed, in WinPcap API-compatible mode.".to_string(),
                );
                #[cfg(feature = "pktmon")]
                report
                    .steps
                    .push("Make sure the exporter is running as administrator.".to_string());
                report.steps.push("Try again.".to_string());
                report.support = false;
            }
            Self::AchievementIds(e) => {
                report.title = "Couldn't download the achievement list".to_string();
                report.detail = Some(e.clone());
                report.steps = vec!["Check your internet connection and try again.".to_string()];
                report.support = false;
            }
            Self::CaptureUnreadable(e) => {
                report.title = "Couldn't read this capture".to_string();
                report.detail = Some(e.clone());
            }
            Self::Internal(e) => {
                report.title = "Something went wrong inside the exporter".to_string();
                report.detail = Some(e.clone());
                report.steps = vec!["Try again.".to_string()];
            }
            Self::Other(e) => {
                report.title = "Something went wrong".to_string();
                report.detail = Some(e.clone());
                report.steps = vec!["Try again.".to_string()];
            }
        }

        report
    }
}
