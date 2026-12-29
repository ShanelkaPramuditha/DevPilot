//! The icon in the notification area, on a thread and with a hidden window of its own. That window
//! also lets a second DevPilot find the one that is running.

use std::cell::RefCell;
use std::ptr::null;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::windows::wide;
use super::{TrayEvent, open_terminal};
use crate::wsl::{Distro, Wsl};

const CLASS: &str = "DevPilot.Rust.Tray";
const MUTEX: &str = r"Local\DevPilot.Rust.SingleInstance";

/// From the icon.
const ICON: u32 = WM_APP;
/// The first parameter is whether the icon is shown.
const SHOW_ICON: u32 = WM_APP + 1;
/// The second parameter is a boxed (title, text).
const NOTIFY: u32 = WM_APP + 2;
/// From a second DevPilot.
const OPEN: u32 = WM_APP + 3;

/// Brings the DevPilot that is running to the front. Returns false when this is the only one.
pub fn open_running_instance() -> bool {
    let (mutex, class) = (wide(MUTEX), wide(CLASS));
    // SAFETY: the texts end with a zero and outlive the calls. The mutex stays open until this
    // program ends, which is what marks it as running.
    unsafe {
        let mutex = CreateMutexW(null(), 0, mutex.as_ptr());
        if mutex.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        // The other one may still be starting.
        for _ in 0..20 {
            let window = FindWindowW(class.as_ptr(), null());
            if !window.is_null() {
                let mut process = 0;
                GetWindowThreadProcessId(window, &mut process);
                AllowSetForegroundWindow(process);
                PostMessageW(window, OPEN, 0, 0);
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    true
}

/// Controls the icon from any thread.
#[derive(Clone)]
pub struct Tray {
    /// The hidden window; a number, because pointers cannot move between threads.
    window: isize,
}

impl Tray {
    /// Starts without an icon. `None` when Windows refuses the hidden window.
    pub fn start(wsl: Arc<Wsl>, on_event: impl Fn(TrayEvent) + Send + Sync + 'static) -> Option<Self> {
        let (sender, receiver) = channel();
        thread::spawn(move || {
            let class = wide(CLASS);
            // SAFETY: the class name outlives the calls, and the window belongs to this thread,
            // which handles its messages until it ends.
            unsafe {
                let module = GetModuleHandleW(null());
                let description = WNDCLASSW {
                    lpfnWndProc: Some(on_message),
                    hInstance: module,
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                };
                RegisterClassW(&description);
                let none = std::ptr::null_mut();
                let window =
                    CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, none, none, module, null());
                // Explorer sends this after it restarted, when its icons are gone.
                let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
                // build.rs gives the icon the number 1.
                let size = GetSystemMetrics(SM_CXSMICON);
                let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, 0);
                let state = State { wsl, on_event: Arc::new(on_event), taskbar_created, icon, visible: false };
                STATE.set(Some(state));
                let _ = sender.send(window as isize);
                if window.is_null() {
                    return;
                }
                let mut message = MSG::default();
                while GetMessageW(&mut message, none, 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        });
        receiver.recv().ok().filter(|&window| window != 0).map(|window| Self { window })
    }

    pub fn show(&self, visible: bool) {
        self.post(SHOW_ICON, usize::from(visible), 0);
    }

    /// Shows a notification, when the icon is there.
    pub fn notify(&self, title: &str, text: &str) {
        let content = Box::new((title.to_string(), text.to_string()));
        self.post(NOTIFY, 0, Box::into_raw(content) as isize);
    }

    /// Takes the icon away at once; Windows would leave it until the mouse moves over it.
    pub fn remove(&self) {
        // SAFETY: a window handle that is no longer valid only makes the call fail.
        unsafe { SendMessageW(self.window as HWND, SHOW_ICON, 0, 0) };
    }

    fn post(&self, message: u32, first: WPARAM, second: LPARAM) {
        // SAFETY: a window handle that is no longer valid only makes the call fail.
        unsafe { PostMessageW(self.window as HWND, message, first, second) };
    }
}

struct State {
    wsl: Arc<Wsl>,
    on_event: Arc<dyn Fn(TrayEvent) + Send + Sync>,
    taskbar_created: u32,
    icon: *mut core::ffi::c_void,
    visible: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_message(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    let is_taskbar = |state: &State| message == state.taskbar_created;
    match message {
        ICON => match second as u32 {
            WM_LBUTTONUP | NIN_BALLOONUSERCLICK => send(TrayEvent::Open),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(window),
            _ => {}
        },
        OPEN => send(TrayEvent::Open),
        SHOW_ICON => {
            let change = with_state(|state| std::mem::replace(&mut state.visible, first != 0) != (first != 0));
            if change == Some(true) {
                change_icon(window, if first != 0 { NIM_ADD } else { NIM_DELETE }, None);
            }
        }
        NOTIFY => {
            // SAFETY: `Tray::notify` made this pointer from a box and sends it once.
            let content = unsafe { Box::from_raw(second as *mut (String, String)) };
            change_icon(window, NIM_MODIFY, Some(&content));
        }
        _ if with_state(|state| is_taskbar(state) && state.visible) == Some(true) => {
            change_icon(window, NIM_ADD, None);
        }
        // SAFETY: these are the values Windows passed in.
        _ => return unsafe { DefWindowProcW(window, message, first, second) },
    }
    0
}

/// The state must be free again before anything that handles messages runs: that comes back here.
fn with_state<T>(use_it: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with_borrow_mut(|state| state.as_mut().map(use_it))
}

fn send(event: TrayEvent) {
    if let Some(on_event) = with_state(|state| state.on_event.clone()) {
        on_event(event);
    }
}

fn change_icon(window: HWND, change: u32, notification: Option<&(String, String)>) {
    let Some(icon) = with_state(|state| state.icon) else {
        return;
    };
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: ICON,
        hIcon: icon,
        ..Default::default()
    };
    fill(&mut data.szTip, "DevPilot");
    if let Some((title, text)) = notification {
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, text);
    }
    // SAFETY: `data` has its size filled in and outlives the call.
    unsafe { Shell_NotifyIconW(change, &data) };
}

/// Copies as much of a text as fits, with a zero at the end.
fn fill(to: &mut [u16], text: &str) {
    let fits = to.len() - 1;
    for (to, unit) in to[..fits].iter_mut().zip(text.encode_utf16()) {
        *to = unit;
    }
}

enum Choice {
    Open,
    Exit,
    Terminal(String),
    Start(String),
    Stop(String),
    Shutdown,
}

fn show_menu(window: HWND) {
    let Some((wsl, on_event)) = with_state(|state| (state.wsl.clone(), state.on_event.clone())) else {
        return;
    };

    // The rest of the menu is still useful when WSL does not answer.
    let (sender, receiver) = channel();
    let list_wsl = wsl.clone();
    thread::spawn(move || sender.send(list_wsl.list().unwrap_or_default()));
    let distros = receiver.recv_timeout(Duration::from_secs(5)).unwrap_or_default();

    let mut choices = Vec::new();
    let Some(chosen) = ask(window, &distros, &mut choices) else {
        return;
    };
    let tray = Tray { window: window as isize };
    match choices.swap_remove(chosen) {
        Choice::Open => on_event(TrayEvent::Open),
        Choice::Exit => on_event(TrayEvent::Exit),
        choice => drop(thread::spawn(move || {
            let (title, result) = match choice {
                Choice::Terminal(name) => (name.clone(), open_terminal(&name, "~").map(|_| None)),
                Choice::Start(name) => (name.clone(), wsl.start(&name).map(|()| Some(format!("{name} is running.")))),
                Choice::Stop(name) => (name.clone(), wsl.stop(&name).map(|()| Some(format!("{name} was stopped.")))),
                _ => ("WSL".into(), wsl.shutdown().map(|()| Some("All distributions were stopped.".into()))),
            };
            match result {
                Ok(None) => {}
                Ok(Some(text)) | Err(text) => tray.notify(&title, &text),
            }
            on_event(TrayEvent::Changed);
        })),
    }
}

/// Shows the menu and returns the position of the chosen item in `choices`.
fn ask(window: HWND, distros: &[Distro], choices: &mut Vec<Choice>) -> Option<usize> {
    // SAFETY: the menu is used only here, on the thread of its window, and destroyed with its
    // submenus. The texts outlive the calls that copy them.
    unsafe {
        let mut add = |menu: HMENU, text: &str, choice: Choice| {
            choices.push(choice);
            AppendMenuW(menu, MF_STRING, choices.len(), wide(text).as_ptr());
        };
        let line = |menu: HMENU| AppendMenuW(menu, MF_SEPARATOR, 0, null());

        let menu = CreatePopupMenu();
        add(menu, "Open DevPilot", Choice::Open);
        SetMenuDefaultItem(menu, 0, 1);
        line(menu);
        for distro in distros {
            let actions = CreatePopupMenu();
            add(actions, "Open Terminal", Choice::Terminal(distro.name.clone()));
            if distro.running {
                add(actions, "Stop", Choice::Stop(distro.name.clone()));
            } else {
                add(actions, "Start", Choice::Start(distro.name.clone()));
            }
            // An "&" in a menu underlines the next letter; a name cannot have one.
            let text = format!("{}  ({})", distro.name, if distro.running { "running" } else { "stopped" });
            AppendMenuW(menu, MF_POPUP, actions as usize, wide(text).as_ptr());
        }
        if !distros.is_empty() {
            line(menu);
            add(menu, "Shut Down WSL", Choice::Shutdown);
            line(menu);
        }
        add(menu, "Exit DevPilot", Choice::Exit);

        let mut mouse = POINT::default();
        GetCursorPos(&mut mouse);
        // Without these two the menu would stay open after a click elsewhere.
        SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, mouse.x, mouse.y, 0, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        usize::try_from(chosen).ok()?.checked_sub(1)
    }
}
