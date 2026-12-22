use async_trait::async_trait;
use nagori_core::{ClipboardSequence, Result};
use serde::{Deserialize, Serialize};

use crate::RestoreTarget;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasteResult {
    /// The paste keystroke was posted. Not that it arrived: the OS calls that
    /// post keys report neither delivery nor what the target app did with
    /// them.
    pub pasted: bool,
    pub message: Option<String>,
}

#[async_trait]
pub trait PasteController: Send + Sync {
    async fn paste_frontmost(&self) -> Result<PasteResult>;

    /// [`Self::paste_frontmost`], synthesising only if `target` is still the
    /// foreground surface.
    ///
    /// A front-end that hands focus back to the source app and then waits
    /// before pasting cannot stop the user (or another app) from moving focus
    /// during the wait, and the keystroke goes to whatever is in front. The
    /// platform adapters that capture a restore target (macOS: bundle id;
    /// Windows: HWND + owning PID) compare it with the foreground inside the
    /// synthesis call itself, right before the key events are posted, and
    /// refuse with [`PasteFailureReason::PreviousAppLost`] on a mismatch.
    /// The default ignores `target`: platforms without one (Linux Wayland, the
    /// no-op controller) record no restore target to compare against.
    ///
    /// [`PasteFailureReason::PreviousAppLost`]: nagori_core::PasteFailureReason::PreviousAppLost
    async fn paste_frontmost_into(&self, target: Option<&RestoreTarget>) -> Result<PasteResult> {
        let _ = target;
        self.paste_frontmost().await
    }

    /// [`Self::paste_frontmost_into`], synthesising only while the system
    /// clipboard still holds the publish whose sequence is `clipboard`.
    ///
    /// The caller verifies its own publish before the call, but the adapter
    /// still has work to do before the first key event (initialising input
    /// synthesis, asking the OS about the grant and the frontmost app), and
    /// another app can copy meanwhile. An adapter that can read the sequence
    /// cheaply right before posting (macOS: the pasteboard `changeCount`)
    /// compares it there and refuses with
    /// [`PasteFailureReason::ClipboardChanged`] on a mismatch, without posting
    /// anything. A race between that last read and the target app reading the
    /// clipboard remains. The default ignores `clipboard`: the other adapters
    /// have no sequence that is cheap and authoritative at that point.
    ///
    /// [`PasteFailureReason::ClipboardChanged`]: nagori_core::PasteFailureReason::ClipboardChanged
    async fn paste_frontmost_checked(
        &self,
        target: Option<&RestoreTarget>,
        clipboard: Option<&ClipboardSequence>,
    ) -> Result<PasteResult> {
        let _ = clipboard;
        self.paste_frontmost_into(target).await
    }
}

#[derive(Debug, Default)]
pub struct NoopPasteController;

#[async_trait]
impl PasteController for NoopPasteController {
    async fn paste_frontmost(&self) -> Result<PasteResult> {
        Ok(PasteResult {
            pasted: false,
            message: Some("auto-paste is not enabled on this platform".to_owned()),
        })
    }
}
