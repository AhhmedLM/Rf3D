pub mod app;
pub mod platform;
pub mod renderer;
pub mod ui;

pub use app::Rf3dApp;

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(android_app: android_activity::AndroidApp) {
    use winit::event_loop::EventLoop;
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("Rf3D"),
    );

    std::panic::set_hook(Box::new(|info| {
        log::error!("Rf3D PANIC: {info}");
    }));

    platform::android::init_from_android_app(&android_app);

    let event_loop = EventLoop::builder()
        .with_android_app(android_app)
        .build()
        .expect("Failed to create Android EventLoop");

    let mut app = Rf3dApp::new();
    let _ = event_loop.run_app(&mut app);
}
