use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE},
};

pub struct Activation(OwnedHandle);

impl Activation {
    // The first host owns the event for its lifetime. Auto-reset retains a launch
    // during WebView initialization and coalesces simultaneous show requests.
    pub fn claim(startup: bool) -> io::Result<Option<Self>> {
        Self::acquire(r"Local\Bezoro.GameSessionOverlay.Native.Show", startup)
    }

    fn acquire(name: &str, startup: bool) -> io::Result<Option<Self>> {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let event = CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr());
            let status = GetLastError();
            if event.is_null() {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            let handle = OwnedHandle::from_raw_handle(event);
            if status != ERROR_ALREADY_EXISTS {
                return Ok(Some(Self(handle)));
            }
            if !startup && SetEvent(handle.as_raw_handle()) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(None)
        }
    }

    pub fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) == WAIT_OBJECT_0 }
    }
}

#[test]
fn second_launch_signals_once_and_ownership_expires() {
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    let name = format!(r"Local\GsoTest.{}", std::process::id());
    let first = Activation::acquire(&name, true).unwrap().unwrap();
    let poll = || unsafe { WaitForSingleObject(first.0.as_raw_handle(), 0) };
    assert!(Activation::acquire(&name, true).unwrap().is_none());
    assert_eq!(poll(), WAIT_TIMEOUT);
    for _ in 0..2 {
        assert!(Activation::acquire(&name, false).unwrap().is_none());
    }
    assert_eq!(poll(), WAIT_OBJECT_0);
    assert_eq!(poll(), WAIT_TIMEOUT);
    drop(first);
    assert!(Activation::acquire(&name, false).unwrap().is_some());
}
