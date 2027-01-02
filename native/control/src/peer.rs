//! Limit automation to the same non-elevated Windows user and interactive
//! logon. The pipe DACL controls connection. Both ends check the peer token.
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::{LocalFree, HANDLE, WAIT_TIMEOUT},
    Security::{Authorization::*, *},
    System::{Pipes::*, Threading::*},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Account {
    user: String,
    logon: String,
    session: u32,
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = windows_core::PCWSTR(text).to_string();
        LocalFree(text.cast());
        result.map_err(io::Error::other)
    }
}

impl Account {
    pub(super) fn current() -> io::Result<Self> {
        Self::of(unsafe { GetCurrentProcess() })
    }

    fn of(process: HANDLE) -> io::Result<Self> {
        unsafe {
            let mut raw = null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &mut raw) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = owned(raw)?;
            // The aligned buffer owns the SID. Convert it before reading the
            // next record. Unexpected sizes or token types fail closed.
            let mut storage = [0usize; 128];
            let capacity = size_of_val(&storage) as u32;
            let buf = storage.as_mut_ptr().cast::<std::ffi::c_void>();
            // Windows requires the exact DWORD size for fixed records.
            let read = |kind, size| {
                let mut bytes = 0;
                if GetTokenInformation(token.as_raw_handle(), kind, buf, size, &mut bytes) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            };
            read(TokenElevation, size_of::<TOKEN_ELEVATION>() as u32)?;
            if (*buf.cast::<TOKEN_ELEVATION>()).TokenIsElevated != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            read(TokenSessionId, size_of::<u32>() as u32)?;
            let session = *buf.cast::<u32>();
            read(TokenUser, capacity)?;
            let user = sid_string((*buf.cast::<TOKEN_USER>()).User.Sid)?;
            read(TokenLogonSid, capacity)?;
            let groups = &*buf.cast::<TOKEN_GROUPS>();
            if groups.GroupCount != 1 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let logon = sid_string(groups.Groups[0].Sid)?;
            if !logon.starts_with("S-1-5-5-") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(Self {
                user,
                logon,
                session,
            })
        }
    }

    fn name(&self) -> String {
        let name = format!(
            r"\\.\pipe\Bezoro.GameSessionOverlay.Native.{}.{}",
            self.session, self.logon
        );
        #[cfg(test)]
        let name = format!("{name}.test-{}", std::process::id());
        name
    }

    fn peer_process(&self, pid: u32) -> io::Result<OwnedHandle> {
        unsafe {
            let process = owned(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            ))?;
            if *self != Self::of(process.as_raw_handle())?
                || WaitForSingleObject(process.as_raw_handle(), 0) != WAIT_TIMEOUT
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(process)
        }
    }

    pub(super) fn connect(&self) -> io::Result<(NamedPipeClient, OwnedHandle)> {
        let pipe = ClientOptions::new().open(self.name())?;
        let mut pid = 0;
        if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((pipe, self.peer_process(pid)?))
    }

    pub(super) fn listen(&self, first: bool) -> io::Result<NamedPipeServer> {
        let acl: Vec<_> = format!("D:P(A;;GA;;;{})", self.logon)
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                acl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let pipe = ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(self.name(), (&raw mut attributes).cast());
            LocalFree(descriptor);
            pipe
        }
    }

    pub(super) fn authenticate(&self, pipe: &NamedPipeServer) -> io::Result<OwnedHandle> {
        let mut pid = 0;
        if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        self.peer_process(pid)
    }
}

pub(super) fn alive(pipe: &NamedPipeServer, process: &OwnedHandle) -> bool {
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
            && PeekNamedPipe(
                pipe.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
            ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a standard Windows logon"]
    fn local_transport_checks_both_ends_and_drops_disconnected_clients() {
        let account = Account::current().expect("standard interactive logon");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let server = account.listen(true).expect("create isolated pipe");
            assert!(account.listen(true).is_err(), "a second owner must fail");
            let (connection, _host) = account.connect().expect("verify server");
            server.connect().await.unwrap();
            let client = account.authenticate(&server).expect("verify client");
            assert!(alive(&server, &client));
            let mut other = Account::current().unwrap();
            other.session = other.session.wrapping_add(1);
            assert!(other.authenticate(&server).is_err());
            drop(connection);
            for _ in 0..100 {
                if !alive(&server, &client) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(4)).await;
            }
            panic!("closed client still authorized");
        });
    }
}
