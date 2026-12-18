#![windows_subsystem = "windows"]
#[allow(dead_code)] // set_font is wired up once Settings has a font preference.
mod accent;
mod credentials;
mod idle;
mod overlay;
mod samsung;
mod session;
mod settings;
mod startup;
mod tray;
mod ui;
mod update;
mod wol;

/// After an update, the new copy starts while the old one is still closing.
fn wait_for_previous() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--after-update"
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

fn main() {
    wait_for_previous();
    if let Ok(executable) = std::env::current_exe() {
        update::clean_up(&executable);
    }
    if let Err(error) = windows_reactor::App::run_component::<ui::SamsungCompanion>(()) {
        eprintln!("Could not start LTF Samsung Companion: {error}");
    }
}
