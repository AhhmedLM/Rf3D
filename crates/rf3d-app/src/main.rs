fn main() {
    #[cfg(not(target_os = "android"))]
    {
        let event_loop = winit::event_loop::EventLoop::new().expect("Failed to create EventLoop");
        let mut app = rf3d::Rf3dApp::new();
        let _ = event_loop.run_app(&mut app);
    }
}
