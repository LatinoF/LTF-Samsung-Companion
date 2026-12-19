//! Shortcuts that work anywhere in Windows (`RegisterHotKey`), on a thread
//! of their own, and recording a new one with a low-level keyboard hook that
//! keeps the keys from reaching any window while it listens.

use crate::settings::Hotkey;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Asks the shortcut thread to register the wanted list again.
const RELOAD: u32 = WM_APP + 1;
/// Wakes the recording thread when the keys are known.
const RECORDED: u32 = WM_APP + 2;

/// What the shortcut thread reports.
#[derive(Clone, Debug)]
pub enum Event {
    /// The shortcut of this preset was pressed.
    Pressed(String),
    /// The list was registered; `Hotkeys::refused` is up to date.
    Registered,
}

/// The registered shortcuts, by preset id.
pub struct Hotkeys {
    thread: u32,
    wanted: Arc<Mutex<Vec<(String, Hotkey)>>>,
    refused: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<mpsc::Receiver<Event>>>,
}

impl Hotkeys {
    pub fn start() -> Option<Self> {
        let wanted: Arc<Mutex<Vec<(String, Hotkey)>>> = Arc::default();
        let refused: Arc<Mutex<Vec<String>>> = Arc::default();
        let (sender, events) = mpsc::channel();
        let (ready, thread) = mpsc::channel();
        let (list, refusals) = (Arc::clone(&wanted), Arc::clone(&refused));
        std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || unsafe {
                let mut message: MSG = std::mem::zeroed();
                // Creates the thread's message queue before anyone posts to it.
                PeekMessageW(&mut message, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
                let mut registered: Vec<(i32, String)> = Vec::new();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    match message.message {
                        WM_HOTKEY => {
                            let id = message.wParam as i32;
                            if let Some((_, preset)) = registered.iter().find(|(known, _)| *known == id) {
                                let _ = sender.send(Event::Pressed(preset.clone()));
                            }
                        }
                        RELOAD => {
                            for (id, _) in registered.drain(..) {
                                UnregisterHotKey(std::ptr::null_mut(), id);
                            }
                            let wanted = list.lock().map(|list| list.clone()).unwrap_or_default();
                            let mut refused = Vec::new();
                            for (index, (preset, hotkey)) in wanted.into_iter().enumerate() {
                                let id = index as i32 + 1;
                                if RegisterHotKey(
                                    std::ptr::null_mut(),
                                    id,
                                    hotkey.modifiers | MOD_NOREPEAT,
                                    hotkey.key,
                                ) != 0
                                {
                                    registered.push((id, preset));
                                } else {
                                    refused.push(preset);
                                }
                            }
                            if let Ok(mut list) = refusals.lock() {
                                *list = refused;
                            }
                            let _ = sender.send(Event::Registered);
                        }
                        _ => {}
                    }
                }
            })
            .ok()?;
        Some(Self {
            thread: thread.recv().ok()?,
            wanted,
            refused,
            events: Arc::new(Mutex::new(events)),
        })
    }

    /// Registers these shortcuts instead of the current ones.
    pub fn set(&self, list: Vec<(String, Hotkey)>) {
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = list;
        }
        unsafe {
            PostThreadMessageW(self.thread, RELOAD, 0, 0);
        }
    }

    /// Presets whose keys another program (or another preset) already uses.
    pub fn refused(&self) -> Vec<String> {
        self.refused.lock().map(|list| list.clone()).unwrap_or_default()
    }

    pub fn events(&self) -> Arc<Mutex<mpsc::Receiver<Event>>> {
        Arc::clone(&self.events)
    }
}

/// Waits for the next event of the shortcut thread.
pub fn next(events: &Arc<Mutex<mpsc::Receiver<Event>>>) -> Option<Event> {
    events.lock().ok()?.recv().ok()
}

/// What the recording hook has seen so far.
struct Recording {
    thread: u32,
    modifiers: u32,
    /// Set once done: the keys, or nothing when cancelled with Esc.
    result: Option<Option<Hotkey>>,
}

static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);

/// Listens for one key, alone or with Ctrl, Alt, Shift or Win, and returns
/// it, or nothing when Esc alone is pressed or no keys come within `wait`.
/// Blocks; run it in the background.
pub fn record(wait: Duration) -> Option<Hotkey> {
    unsafe {
        let thread = GetCurrentThreadId();
        let mut message: MSG = std::mem::zeroed();
        PeekMessageW(&mut message, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        if let Ok(mut recording) = RECORDING.lock() {
            *recording = Some(Recording { thread, modifiers: 0, result: None });
        }
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(listen), GetModuleHandleW(std::ptr::null()), 0);
        if hook.is_null() {
            return None;
        }
        let timer = SetTimer(std::ptr::null_mut(), 0, wait.as_millis() as u32, None);
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if message.message == RECORDED || message.message == WM_TIMER {
                break;
            }
        }
        KillTimer(std::ptr::null_mut(), timer);
        UnhookWindowsHookEx(hook);
        RECORDING
            .lock()
            .ok()
            .and_then(|mut recording| recording.take())
            .and_then(|recording| recording.result)
            .flatten()
    }
}

unsafe extern "system" fn listen(code: i32, wparam: usize, lparam: isize) -> isize {
    if code < 0 {
        return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
    }
    let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
    let down = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
    let key = info.vkCode;
    let Ok(mut recording) = RECORDING.lock() else {
        return 1;
    };
    let Some(state) = recording.as_mut() else {
        return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
    };
    if state.result.is_some() {
        return 1;
    }
    let modifier = match key as u16 {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => MOD_CONTROL,
        VK_MENU | VK_LMENU | VK_RMENU => MOD_ALT,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => MOD_SHIFT,
        VK_LWIN | VK_RWIN => MOD_WIN,
        _ => 0,
    };
    if modifier != 0 {
        if down {
            state.modifiers |= modifier;
        } else {
            state.modifiers &= !modifier;
        }
    } else if down {
        state.result = Some(if key == u32::from(VK_ESCAPE) && state.modifiers == 0 {
            None
        } else {
            Some(Hotkey { modifiers: state.modifiers, key })
        });
        unsafe {
            PostThreadMessageW(state.thread, RECORDED, 0, 0);
        }
    }
    // Swallowed: the keys only belong to the recording.
    1
}

/// The keys of a combination as shown, such as ["Ctrl", "Alt", "1"].
pub fn describe(hotkey: &Hotkey) -> Vec<String> {
    let mut keys = Vec::new();
    for (flag, name) in [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")] {
        if hotkey.modifiers & flag != 0 {
            keys.push(name.to_string());
        }
    }
    keys.push(key_name(hotkey.key));
    keys
}

/// One line, such as "Ctrl+Alt+1".
pub fn text(hotkey: &Hotkey) -> String {
    describe(hotkey).join("+")
}

fn key_name(key: u32) -> String {
    let Ok(code) = u16::try_from(key) else {
        return format!("Key {key}");
    };
    match code {
        0x30..=0x39 | 0x41..=0x5A => char::from(code as u8).to_string(),
        _ if (VK_F1..=VK_F24).contains(&code) => format!("F{}", code - VK_F1 + 1),
        _ if (VK_NUMPAD0..=VK_NUMPAD9).contains(&code) => format!("Num {}", code - VK_NUMPAD0),
        VK_SPACE => "Space".into(),
        VK_RETURN => "Enter".into(),
        VK_TAB => "Tab".into(),
        VK_BACK => "Backspace".into(),
        VK_ESCAPE => "Esc".into(),
        VK_LEFT => "Left".into(),
        VK_RIGHT => "Right".into(),
        VK_UP => "Up".into(),
        VK_DOWN => "Down".into(),
        VK_HOME => "Home".into(),
        VK_END => "End".into(),
        VK_PRIOR => "Page Up".into(),
        VK_NEXT => "Page Down".into(),
        VK_INSERT => "Insert".into(),
        VK_DELETE => "Delete".into(),
        VK_PAUSE => "Pause".into(),
        VK_SNAPSHOT => "Print Screen".into(),
        VK_MULTIPLY => "Num *".into(),
        VK_ADD => "Num +".into(),
        VK_SUBTRACT => "Num -".into(),
        VK_DIVIDE => "Num /".into(),
        VK_DECIMAL => "Num .".into(),
        _ => {
            // Punctuation, named by the keyboard layout.
            let mut name = [0u16; 32];
            let length = unsafe {
                let scan = MapVirtualKeyW(key, MAPVK_VK_TO_VSC);
                GetKeyNameTextW((scan << 16) as i32, name.as_mut_ptr(), name.len() as i32)
            };
            if length > 0 {
                String::from_utf16_lossy(&name[..length as usize])
            } else {
                format!("Key {key}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_combinations() {
        let hotkey = Hotkey { modifiers: MOD_CONTROL | MOD_ALT, key: u32::from(b'1') };
        assert_eq!(text(&hotkey), "Ctrl+Alt+1");
        let hotkey = Hotkey { modifiers: MOD_SHIFT | MOD_WIN, key: u32::from(VK_F5) };
        assert_eq!(text(&hotkey), "Shift+Win+F5");
    }

    fn press(keys: &[(u16, bool)]) {
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|(key, down)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: *key,
                        wScan: 0,
                        dwFlags: if *down { 0 } else { KEYEVENTF_KEYUP },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            })
            .collect();
        unsafe {
            SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
        }
    }

    /// Feeds key events straight to the recording hook, without a real
    /// keyboard or hook.
    fn feed(events: &[(u16, bool)]) -> Option<Option<Hotkey>> {
        *RECORDING.lock().unwrap() = Some(Recording { thread: 0, modifiers: 0, result: None });
        for (key, down) in events {
            let info = KBDLLHOOKSTRUCT { vkCode: u32::from(*key), scanCode: 0, flags: 0, time: 0, dwExtraInfo: 0 };
            let message = if *down { WM_KEYDOWN } else { WM_KEYUP };
            unsafe {
                listen(0, message as usize, &info as *const KBDLLHOOKSTRUCT as isize);
            }
        }
        RECORDING.lock().unwrap().take().and_then(|state| state.result)
    }

    #[test]
    fn records_single_keys_and_combinations() {
        let f24 = u32::from(VK_F24);
        assert_eq!(feed(&[(VK_F24, true)]), Some(Some(Hotkey { modifiers: 0, key: f24 })));
        assert_eq!(
            feed(&[(VK_LSHIFT, true), (VK_F24, true)]),
            Some(Some(Hotkey { modifiers: MOD_SHIFT, key: f24 }))
        );
        assert_eq!(
            feed(&[(VK_LCONTROL, true), (VK_LCONTROL, false), (VK_F24, true)]),
            Some(Some(Hotkey { modifiers: 0, key: f24 }))
        );
        assert_eq!(feed(&[(VK_ESCAPE, true)]), Some(None));
        assert_eq!(feed(&[(VK_LSHIFT, true)]), None);
    }

    /// Registers Shift+F24, a combination no app uses, and presses it with
    /// synthetic input, which Windows blocks while an elevated window is in
    /// front. Run with `--ignored`.
    #[test]
    #[ignore]
    fn registers_shortcuts() {
        let recorded = Some(Hotkey { modifiers: MOD_SHIFT, key: u32::from(VK_F24) });
        let hotkeys = Hotkeys::start().expect("thread");
        let events = hotkeys.events();
        hotkeys.set(vec![("test".into(), recorded.unwrap())]);
        assert!(matches!(next(&events), Some(Event::Registered)));
        assert!(hotkeys.refused().is_empty());
        press(&[(VK_SHIFT, true), (VK_F24, true), (VK_F24, false), (VK_SHIFT, false)]);
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(next(&events));
        });
        let pressed = receiver.recv_timeout(Duration::from_secs(3)).expect("no press");
        assert!(matches!(pressed, Some(Event::Pressed(id)) if id == "test"));
        hotkeys.set(Vec::new());
    }
}