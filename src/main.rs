#![windows_subsystem = "windows"]
mod accent;
mod app_icon;
mod automation;
mod backup;
mod color;
mod credentials;
mod fonts;
mod hotkeys;
mod idle;
mod ipcontrol;
mod layout;
mod overlay;
mod picture_off;
mod presets;
mod samsung;
mod service;
mod session;
mod settings;
mod startup;
mod tray;
mod tray_icons;
mod ui;
mod update;
mod window_state;
mod wol;

/// After an update or an import, the new copy starts while the old one is
/// still closing.
fn wait_for_previous() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if (arg == "--after-import" || arg == "--after-update")
            && let Some(id) = args.next().and_then(|value| value.parse::<u32>().ok())
        {
            unsafe {
                let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
                if !process.is_null() {
                    WaitForSingleObject(process, 15_000);
                    CloseHandle(process);
                }
            }
        }
    }
}

/// Write what stopped the app to crash.log in its data folder, and say so,
/// since the app has no console to show it in.
fn report_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = format!(
            "{} — version {} — thread {}\n{info}\n{}\n\n",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_secs())
                .unwrap_or_default(),
            env!("CARGO_PKG_VERSION"),
            std::thread::current().name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture()
        );
        let log = settings::config_path()
            .ok()
            .and_then(|path| path.parent().map(|folder| folder.join("crash.log")));
        if let Some(log) = &log
            && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log)
        {
            let _ = std::io::Write::write_all(&mut file, text.as_bytes());
        }
        if std::thread::current().name() == Some("main") {
            let message: Vec<u16> = format!(
                "LTF Samsung Companion stopped because of an error:\n\n{info}\n\nDetails are in {}",
                log.as_ref().map_or("crash.log".into(), |log| log.display().to_string())
            )
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
            let title: Vec<u16> = "LTF Samsung Companion\0".encode_utf16().collect();
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                );
            }
        }
        default(info);
    }));
}

fn main() {
    if std::env::args().any(|arg| arg == "--secure-overlay") {
        service::run_secure_overlay();
        return;
    }
    if std::env::args().any(|arg| arg == "--service") {
        service::run();
        return;
    }
    report_panics();
    wait_for_previous();
    if let Ok(executable) = std::env::current_exe() {
        update::clean_up(&executable);
    }
    if let Some(last) = window_state::load() {
        windows_reactor::set_window_placement(
            last.left,
            last.top,
            last.right,
            last.bottom,
            last.maximized,
        );
    }
    if let Err(error) = windows_reactor::App::run_component::<ui::SamsungCompanion>(()) {
        eprintln!("Could not start LTF Samsung Companion: {error}");
    }
}