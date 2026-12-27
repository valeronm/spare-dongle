use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null, null_mut, without_provenance};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::thread::sleep;
use std::time::Duration;

use windows_reactor::WindowHandle;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, GlobalFree, HANDLE, HWND,
    LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, ChangeWindowMessageFilterEx, EnableMenuItem, GetSystemMenu,
    HWND_BROADCAST, ICON_BIG, ICON_SMALL, IMAGE_ICON, IsIconic, LR_DEFAULTCOLOR, LoadImageW,
    MB_ICONERROR, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, MSGFLT_ALLOW, MessageBoxW, PostMessageW,
    RegisterWindowMessageW, SC_CLOSE, SM_CXICON, SM_CXSMICON, SPI_GETHIGHCONTRAST, SW_RESTORE,
    SW_SHOWNORMAL, SendMessageW, SetForegroundWindow, ShowWindow, SystemParametersInfoW, WM_CLOSE,
    WM_DPICHANGED, WM_NCDESTROY, WM_SETICON,
};
use windows_sys::w;

const SUBCLASS: usize = 1;

/// The number `winresource` gives the icon in the program file.
const ICON: usize = 1;

/// Null until `attach`.
static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

static HELD: AtomicBool = AtomicBool::new(false);

/// Copies started while it exists find it and leave.
pub struct OnlyCopy(HANDLE);

impl Drop for OnlyCopy {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own, and nothing uses it afterwards.
        unsafe { CloseHandle(self.0) };
    }
}

/// `None` when another copy runs, which this has asked to come forward.
pub fn only_copy() -> Option<OnlyCopy> {
    // SAFETY: the name ends in a null, and no call comes between the mutex and its error.
    let (mutex, error) = unsafe {
        let mutex = CreateMutexW(null(), 0, w!("Local\\SpareDongle"));
        (mutex, GetLastError())
    };
    // Denied when the other copy runs as administrator.
    if !matches!(error, ERROR_ALREADY_EXISTS | ERROR_ACCESS_DENIED) {
        return Some(OnlyCopy(mutex));
    }
    // A broadcast, since a search by title would also match a folder of that name open in Explorer.
    // SAFETY: neither call reads memory of this program's.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(HWND_BROADCAST, show_message(), 0, 0);
    }
    None
}

/// Zero if Windows fails to register the message.
fn show_message() -> u32 {
    // SAFETY: the name ends in a null.
    unsafe { RegisterWindowMessageW(w!("SpareDongle.Show")) }
}

pub fn attach(window: &WindowHandle<'_>) {
    let window = window.as_raw();
    WINDOW.store(window, Ordering::Relaxed);
    // SAFETY: the library lends the handle of a live window on its own thread.
    let attached = unsafe {
        // Without it, a window run as administrator gets no message from a copy that isn't.
        ChangeWindowMessageFilterEx(window, show_message(), MSGFLT_ALLOW, null_mut());
        SetWindowSubclass(window, Some(procedure), SUBCLASS, show_message() as usize)
    };
    assert!(
        attached != 0,
        "nothing would keep the window open during a write"
    );
    set_icon(window);
    set_close_button(window);
}

fn set_icon(window: HWND) {
    for (which, width) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: a resource's number stands in for its name, and the window is a live one of this
        // thread. The icon is never freed, as the window uses it until the scale changes, which is
        // rare.
        unsafe {
            let size = GetSystemMetricsForDpi(width, GetDpiForWindow(window));
            let icon = LoadImageW(
                GetModuleHandleW(null()),
                without_provenance(ICON),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            );
            SendMessageW(window, WM_SETICON, which as WPARAM, icon as LPARAM);
        }
    }
}

/// While true, the window refuses to close and its close button is gray.
///
/// Before `attach`, it takes effect there. Windows still ends the program when the user signs out
/// or shuts down.
pub fn hold_open(hold: bool) {
    let window = WINDOW.load(Ordering::Relaxed);
    if HELD.swap(hold, Ordering::Relaxed) != hold && !window.is_null() {
        set_close_button(window);
    }
}

fn set_close_button(window: HWND) {
    let held = HELD.load(Ordering::Relaxed);
    let state = if held { MF_GRAYED } else { MF_ENABLED };
    // The close button follows the Close of the window's menu.
    // SAFETY: neither call reads memory of this program's.
    unsafe { EnableMenuItem(GetSystemMenu(window, 0), SC_CLOSE, MF_BYCOMMAND | state) };
}

/// `show` is the number of `show_message`.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    show: usize,
) -> LRESULT {
    // SAFETY: Windows calls this for a live window on its own thread, and the parameters go on as
    // they came.
    unsafe {
        if message != 0 && message as usize == show {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
            return 0;
        }
        if message == WM_CLOSE && HELD.load(Ordering::Relaxed) {
            return 0;
        }
        if message == WM_DPICHANGED {
            set_icon(window);
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(procedure), subclass);
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

/// Whether the user turned on one of Windows' contrast themes.
pub fn high_contrast() -> bool {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: the structure is as large as it says and outlives the call.
    let read =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut contrast).cast(), 0) };
    read != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Returns once the user closes the box.
pub fn show_error(title: &str, text: &str) {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both strings end in a null and outlive the call.
    unsafe {
        MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR);
    }
}

/// False when Windows can't open a browser.
pub fn open_page(address: &str) -> bool {
    let address = wide(address);
    // SAFETY: both strings end in a null and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            WINDOW.load(Ordering::Relaxed),
            w!("open"),
            address.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    // It returns a number, not a handle, and those up to 32 are errors.
    result as usize > 32
}

/// False when another program holds the clipboard, or Windows refuses the text.
pub fn copy(text: &str) -> bool {
    let text = wide(text);
    // SAFETY: the memory is as large as the text, and is freed here unless the clipboard took it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()));
        let to = GlobalLock(memory);
        if to.is_null() {
            GlobalFree(memory);
            return false;
        }
        copy_nonoverlapping(text.as_ptr(), to.cast(), text.len());
        GlobalUnlock(memory);
        // Without a window to own it, the clipboard takes no text.
        let window = WINDOW.load(Ordering::Relaxed);
        let opened = (0..5).any(|attempt| {
            if attempt > 0 {
                sleep(Duration::from_millis(25));
            }
            OpenClipboard(window) != 0
        });
        let taken = opened
            && EmptyClipboard() != 0
            && !SetClipboardData(CF_UNICODETEXT.into(), memory).is_null();
        if opened {
            CloseClipboard();
        }
        if !taken {
            GlobalFree(memory);
        }
        taken
    }
}
