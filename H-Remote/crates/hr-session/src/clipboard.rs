//! Windows clipboard monitor for embedded RDP sessions.
//!
//! `WinClipboard` owns a hidden window and only processes clipboard changes
//! when the owning thread dispatches Win32 messages. The RDP client runs on a
//! Tokio worker, which never pumps messages, so the monitor lives on its own
//! thread with a classic `GetMessage` loop and hands its backend factory to the
//! client. Remote→local writes and local→remote announcements then both flow
//! through that thread while the RDP engine stays responsive.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hr_core::{AppError, AppResult};
use ironrdp_client::rdp::RdpInputEvent;
use ironrdp_cliprdr::backend::{ClipboardMessage, ClipboardMessageProxy, CliprdrBackendFactory};
use ironrdp_cliprdr_native::WinClipboard;
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_QUIT,
};

/// How long the client waits for the monitor window and its backend factory.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Forwards CLIPRDR protocol messages into the RDP client's input queue.
#[derive(Debug, Clone)]
struct ClipboardProxy {
    input: UnboundedSender<RdpInputEvent>,
}

impl ClipboardProxy {
    fn new(input: UnboundedSender<RdpInputEvent>) -> Self {
        Self { input }
    }
}

impl ClipboardMessageProxy for ClipboardProxy {
    fn send_clipboard_message(&self, message: ClipboardMessage) {
        let _ = self.input.send(RdpInputEvent::Clipboard(message));
    }
}

/// A clipboard monitor thread plus the factory handed to the RDP client.
///
/// Dropping the monitor posts `WM_QUIT` to the thread and joins it, which also
/// releases the hidden clipboard window deterministically.
pub struct ClipboardMonitor {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl ClipboardMonitor {
    /// Starts the monitor and returns its factory for
    /// `RdpClient::with_clipboard_factory`.
    pub fn start(
        input: UnboundedSender<RdpInputEvent>,
    ) -> AppResult<(Self, Box<dyn CliprdrBackendFactory + Send>)> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (id_tx, id_rx) = mpsc::channel();
        let proxy = ClipboardProxy::new(input);

        let thread = thread::Builder::new()
            .name("hremote-clipboard".to_string())
            .spawn(move || {
                // SAFETY: no arguments; returns the id of the calling thread.
                let thread_id = unsafe { GetCurrentThreadId() };
                if id_tx.send(thread_id).is_err() {
                    return;
                }
                let clipboard = match WinClipboard::new(proxy) {
                    Ok(clipboard) => clipboard,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error.to_string()));
                        return;
                    }
                };
                if ready_tx.send(Ok(clipboard.backend_factory())).is_err() {
                    return;
                }
                let mut message = MSG::default();
                loop {
                    // SAFETY: a null window handle reads the calling thread's
                    // queue and fills `message`.
                    let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
                    if result.0 <= 0 {
                        break;
                    }
                    // SAFETY: `message` came from this thread's queue.
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                drop(clipboard);
            })
            .map_err(|error| {
                AppError::platform(format!("cannot start the clipboard monitor: {error}"))
            })?;

        let thread_id = match id_rx.recv_timeout(START_TIMEOUT) {
            Ok(thread_id) => thread_id,
            Err(_) => {
                // The thread never reported its id; detach rather than block.
                return Err(AppError::platform(
                    "the clipboard monitor did not start in time",
                ));
            }
        };

        let factory = match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(factory)) => factory,
            Ok(Err(message)) => {
                stop_thread(thread_id, thread);
                return Err(AppError::platform(format!(
                    "the Windows clipboard is unavailable: {message}"
                )));
            }
            Err(_) => {
                stop_thread(thread_id, thread);
                return Err(AppError::platform(
                    "the clipboard monitor did not initialise in time",
                ));
            }
        };

        Ok((
            Self {
                thread_id,
                thread: Some(thread),
            },
            factory,
        ))
    }
}

impl Drop for ClipboardMonitor {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            stop_thread(self.thread_id, thread);
        }
    }
}

fn stop_thread(thread_id: u32, thread: JoinHandle<()>) {
    // SAFETY: posting WM_QUIT to the monitor thread ends its GetMessage loop.
    unsafe {
        let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    let _ = thread.join();
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp_cliprdr::pdu::ClipboardFormatId;

    #[test]
    fn proxy_forwards_clipboard_messages_into_the_input_queue() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let proxy = ClipboardProxy::new(tx);

        proxy.send_clipboard_message(ClipboardMessage::SendInitiatePaste(
            ClipboardFormatId::CF_UNICODETEXT,
        ));

        match rx.try_recv() {
            Ok(RdpInputEvent::Clipboard(ClipboardMessage::SendInitiatePaste(format))) => {
                assert_eq!(format, ClipboardFormatId::CF_UNICODETEXT);
            }
            other => panic!("unexpected input event: {other:?}"),
        }
    }

    #[test]
    fn monitor_starts_and_stops_on_its_own_thread() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        match ClipboardMonitor::start(tx) {
            Ok((monitor, _factory)) => drop(monitor),
            Err(error) => {
                // Headless CI sessions may not expose a clipboard window
                // station; the monitor must fail closed, not panic.
                eprintln!("clipboard monitor unavailable here: {error}");
            }
        }
    }

    #[test]
    #[ignore = "writes to the OS clipboard; run on a desktop session with --ignored"]
    fn local_copy_is_announced_through_the_monitor() {
        use std::time::{Duration, Instant};
        use tokio::sync::mpsc::error::TryRecvError;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (monitor, _factory) = ClipboardMonitor::start(tx).expect("monitor starts");

        // Let the hidden window register before changing the clipboard.
        std::thread::sleep(Duration::from_millis(200));
        clipboard_win::set_clipboard_string("h-remote clipboard test")
            .expect("set the OS clipboard");

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match rx.try_recv() {
                Ok(RdpInputEvent::Clipboard(ClipboardMessage::SendInitiateCopy(formats))) => {
                    assert!(!formats.is_empty(), "announced an empty format list");
                    break;
                }
                Ok(_) => continue,
                Err(TryRecvError::Empty) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                other => panic!("no clipboard announcement observed: {other:?}"),
            }
        }

        drop(monitor);
    }
}
