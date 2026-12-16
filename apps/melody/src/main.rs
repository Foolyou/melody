#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
fn main() -> impl std::process::Termination {
    use nsh_platform_windows as platform;
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<melody_app::App>()),
        platform::AppOptions {
            title: "Melody".into(),
            app_id: "dev.melody.workstation".into(),
            size: (1160, 790),
            ..Default::default()
        },
    )
}
#[cfg(not(windows))]
fn main() {}
