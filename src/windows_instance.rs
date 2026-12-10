use std::{
    ffi::{OsString, c_void},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, absolute},
    ptr::null_mut,
    time::{Duration, Instant},
};

use async_channel::Sender;
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
        },
        GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
        SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_ANONYMOUS},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
            PIPE_REJECT_REMOTE_CLIENTS, WaitNamedPipeW,
        },
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

use crate::open_request::OpenRequest;

#[cfg(test)]
#[path = "../tests/windows_instance/mod.rs"]
mod tests;

const MAX_REQUEST: usize = 512 * 1024;
const ACCEPTED: u8 = 1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn acquire() -> io::Result<Option<File>> {
    let sid = user_sid()?;
    let name = format!(r"\\.\pipe\GitUI-{sid}");
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match create(&name, &sid) {
            Ok(pipe) => return Ok(Some(pipe)),
            Err(error)
                if matches!(
                    error.raw_os_error().map(|code| code as u32),
                    Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
                ) => {}
            Err(error) => return Err(error),
        }
        match connect(&name, &sid) {
            Ok(mut pipe) => {
                forward(&mut pipe, std::env::args_os().skip(1))?;
                return Ok(None);
            }
            Err(error)
                if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32)
                    && Instant::now() < deadline =>
            {
                // The primary may have quit between creation and connection.
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn listen(guard: &File, incoming: Sender<OpenRequest>) -> io::Result<()> {
    // Keep the original handle in main so even a listener failure cannot admit another UI.
    let pipe = guard.try_clone()?;
    std::thread::Builder::new()
        .name("gitui-open-requests".into())
        .spawn(move || serve(pipe, incoming))?;
    Ok(())
}

fn create(name: &str, sid: &str) -> io::Result<File> {
    let name = wide(name);
    let sddl = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})"));
    let mut descriptor = LocalMemory(null_mut());
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor.0,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

fn connect(name: &str, sid: &str) -> io::Result<File> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut options = OpenOptions::new();
    options.read(true).write(true).security_qos_flags(SECURITY_ANONYMOUS);
    let name_wide = wide(name);
    loop {
        match options.open(name) {
            Ok(pipe) => {
                // Do not send arguments to a pipe name claimed by another account.
                verify_owner(&pipe, sid)?;
                let mut pid = 0;
                unsafe {
                    if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) != 0 {
                        AllowSetForegroundWindow(pid);
                    }
                }
                return Ok(pipe);
            }
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, error));
                }
                if unsafe {
                    WaitNamedPipeW(name_wide.as_ptr(), remaining.as_millis().max(1) as u32)
                } == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Err(error) => return Err(error),
        }
    }
}

fn serve(mut pipe: File, incoming: Sender<OpenRequest>) {
    let handle = pipe.as_raw_handle();
    loop {
        if unsafe { ConnectNamedPipe(handle, null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_PIPE_CONNECTED) => {}
                Some(ERROR_NO_DATA) => {
                    unsafe { DisconnectNamedPipe(handle) };
                    continue;
                }
                _ => {
                    eprintln!("GitUI request listener stopped: {error}");
                    return;
                }
            }
        }
        if let Err(error) = receive(&mut pipe, &incoming) {
            eprintln!("GitUI request failed: {error}");
        }
        unsafe { DisconnectNamedPipe(handle) };
    }
}

fn forward(pipe: &mut File, args: impl IntoIterator<Item = OsString>) -> io::Result<()> {
    let args = args.into_iter().map(absolute_arg).collect::<io::Result<Vec<_>>>()?;
    let payload = serde_json::to_vec(&args)?;
    if payload.len() > MAX_REQUEST {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "GitUI request is too large"));
    }
    pipe.write_all(&(payload.len() as u32).to_le_bytes())?;
    pipe.write_all(&payload)?;
    let mut ack = [0];
    pipe.read_exact(&mut ack)?;
    if ack != [ACCEPTED] {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "GitUI did not accept the request"));
    }
    Ok(())
}

fn absolute_arg(arg: OsString) -> io::Result<OsString> {
    let path = Path::new(&arg);
    if arg.is_empty()
        || path.is_absolute()
        || arg.to_str().is_some_and(|arg| arg.starts_with("ssh://"))
    {
        Ok(arg)
    } else {
        Ok(absolute(path)?.into_os_string())
    }
}

fn receive(pipe: &mut File, incoming: &Sender<OpenRequest>) -> io::Result<()> {
    let mut len = [0; 4];
    pipe.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_REQUEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "GitUI request is too large"));
    }
    let mut payload = vec![0; len];
    pipe.read_exact(&mut payload)?;
    let args: Vec<OsString> = serde_json::from_slice(&payload)?;
    incoming.try_send(OpenRequest::from_args(args)).map_err(|_| {
        io::Error::new(io::ErrorKind::BrokenPipe, "GitUI is not accepting requests")
    })?;
    pipe.write_all(&[ACCEPTED])?;
    // DisconnectNamedPipe would discard an acknowledgement the client has not read yet.
    pipe.sync_all()
}

fn user_sid() -> io::Result<String> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    const WORDS: usize =
        (size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize).div_ceil(size_of::<usize>());
    // TOKEN_USER points to a SID in this same pointer-aligned buffer.
    let mut user = [0usize; WORDS];
    let mut len = 0;
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut len,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    sid_string(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

fn verify_owner(pipe: &File, expected: &str) -> io::Result<()> {
    let mut owner = null_mut();
    let mut descriptor = LocalMemory(null_mut());
    let status = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor.0,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    if sid_string(owner)? != expected {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "GitUI pipe belongs to another user",
        ));
    }
    Ok(())
}

fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let _memory = LocalMemory(text.cast());
    let len = (0..).take_while(|&i| unsafe { *text.add(i) != 0 }).count();
    Ok(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) }))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct LocalMemory(*mut c_void);

impl Drop for LocalMemory {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}
