//! The editor's host session must not open a second renderer until something needs it.
use aether_host::app::{AppConfig, NativeAgentSession};

fn config() -> AppConfig {
    AppConfig {
        width: 64,
        height: 64,
        ..AppConfig::default()
    }
}

#[test]
fn lazy_session_opens_its_renderer_on_first_use_only() {
    let mut session = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| NativeAgentSession::open_lazy_renderer(config()).map(Box::new))
        .expect("spawn")
        .join()
        .expect("open thread")
        .expect("open lazy session");
    assert!(
        !session.host_renderer_open(),
        "opening the session must not create a renderer"
    );
    // Reading scene state through the unified bridge does not need the GPU renderer.
    let _ = session.unified_bridge();
    assert!(!session.host_renderer_open());
    let frame = session.renderer_mut().frame_stats();
    assert_eq!(frame.width, 64);
    assert!(session.host_renderer_open(), "first renderer use opens it");
}

#[test]
fn eager_session_has_its_renderer_at_once() {
    let session = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| NativeAgentSession::open(config()).map(Box::new))
        .expect("spawn")
        .join()
        .expect("open thread")
        .expect("open eager session");
    assert!(session.host_renderer_open());
}
