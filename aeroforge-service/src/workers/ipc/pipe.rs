use std::{io, os::windows::io::{FromRawHandle, OwnedHandle}, time::Instant};

use windows_sys::Win32::{
    Foundation::{
        CloseHandle, LocalFree, ERROR_PIPE_CONNECTED, ERROR_IO_PENDING, HANDLE, HLOCAL,
        INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
    System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
    System::Threading::{CreateEventW, INFINITE},
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PIPE_REJECT_REMOTE_CLIENTS,
    },
};

const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

pub fn create_pipe_instance(
    pipe_path: &str,
) -> Result<NamedPipeInstance, Box<dyn std::error::Error + Send + Sync>> {
    let name = to_wide_string(pipe_path);
    let security = PipeSecurityDescriptor::new(PIPE_SDDL)?;
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            16 * 1024,
            16 * 1024,
            0,
            security.attributes(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let error = std::io::Error::last_os_error();
        return Err(error.into());
    }

    Ok(NamedPipeInstance { handle })
}

pub fn connect_client(pipe: &NamedPipeInstance) -> io::Result<()> {
    match pipe.operation(INFINITE, |overlapped, _| unsafe {
        ConnectNamedPipe(pipe.handle, overlapped)
    }) {
        Ok(_) => Ok(()),
        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) => Ok(()),
        Err(e) => Err(e),
    }
}

fn remaining_ms(deadline: Instant) -> io::Result<u32> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() { return Err(io::ErrorKind::TimedOut.into()); }
    Ok(remaining.as_millis().clamp(1, (INFINITE - 1) as u128) as u32)
}

fn to_wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct NamedPipeInstance {
    handle: HANDLE,
}

struct PipeSecurityDescriptor {
    attributes: SECURITY_ATTRIBUTES,
    descriptor: *mut core::ffi::c_void,
}

impl PipeSecurityDescriptor {
    fn new(sddl: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut descriptor: *mut core::ffi::c_void = std::ptr::null_mut();
        let sddl_wide = to_wide_string(sddl);
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1 as u32,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };

        if converted == 0 {
            return Err(std::io::Error::last_os_error().into());
        }

        Ok(Self {
            attributes: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.cast(),
                bInheritHandle: 0,
            },
            descriptor,
        })
    }

    fn attributes(&self) -> *const SECURITY_ATTRIBUTES {
        &self.attributes
    }
}

impl Drop for PipeSecurityDescriptor {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe {
                let _ = LocalFree(self.descriptor as HLOCAL);
            }
        }
    }
}

impl NamedPipeInstance {
    fn operation(&self, timeout: u32, start: impl FnOnce(*mut OVERLAPPED, *mut u32) -> i32)
        -> io::Result<u32>
    {
        // Keep the buffer, event, and OVERLAPPED alive until cancellation completes.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() { return Err(io::Error::last_os_error()); }
        let _event = unsafe { OwnedHandle::from_raw_handle(event as _) };
        let mut operation = OVERLAPPED { hEvent: event, ..Default::default() };
        let mut transferred = 0;
        if start(&mut operation, &mut transferred) != 0 { return Ok(transferred); }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) { return Err(error); }
        unsafe {
            if GetOverlappedResultEx(self.handle, &operation, &mut transferred, timeout, 0) != 0 {
                return Ok(transferred);
            }
            let error = io::Error::last_os_error();
            CancelIoEx(self.handle, &operation);
            GetOverlappedResult(self.handle, &operation, &mut transferred, 1);
            Err(error)
        }
    }

    pub fn read_request(&self, deadline: Instant, max: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(256);
        let mut chunk = [0u8; 4096];
        loop {
            let n = self.operation(remaining_ms(deadline)?, |op, n| unsafe {
                ReadFile(self.handle, chunk.as_mut_ptr(), chunk.len() as u32, n, op)
            })? as usize;
            if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
            let part = &chunk[..n];
            if let Some(end) = part.iter().position(|b| *b == b'\n') {
                if bytes.len() + end > max { return Err(io::ErrorKind::InvalidData.into()); }
                bytes.extend_from_slice(&part[..end]);
                return Ok(bytes);
            }
            if bytes.len() + n > max { return Err(io::ErrorKind::InvalidData.into()); }
            bytes.extend_from_slice(part);
        }
    }

    pub fn write_response(&self, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            let n = self.operation(remaining_ms(deadline)?, |op, n| unsafe {
                WriteFile(self.handle, bytes.as_ptr(), bytes.len() as u32, n, op)
            })? as usize;
            if n == 0 { return Err(io::ErrorKind::WriteZero.into()); }
            bytes = &bytes[n..];
        }
        Ok(())
    }
}

impl Drop for NamedPipeInstance {
    fn drop(&mut self) {
        // Closing (rather than DisconnectNamedPipe) lets the client drain the response.
        unsafe { CloseHandle(self.handle); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, fs::OpenOptions, thread, time::Duration};

    fn test_pipe(tag: &str) -> String {
        format!(r"\\.\pipe\PowerForgeCI-{}-{tag}", std::process::id())
    }

    #[test]
    fn round_trip_preserves_full_response_after_server_closes() {
        let name = test_pipe("exchange");
        let pipe = create_pipe_instance(&name).unwrap();
        let mut client = OpenOptions::new().read(true).write(true).open(name).unwrap();
        let reader = thread::spawn(move || {
            client.write_all(b"request\n").unwrap();
            let mut response = Vec::new();
            client.read_to_end(&mut response).unwrap();
            response
        });
        connect_client(&pipe).unwrap();
        assert_eq!(pipe.read_request(Instant::now() + Duration::from_secs(2), 64).unwrap(), b"request");
        pipe.write_response(b"response\n", Instant::now() + Duration::from_secs(2)).unwrap();
        drop(pipe);
        assert_eq!(reader.join().unwrap(), b"response\n");
    }

    #[test]
    fn stalled_client_cannot_hold_pipe_open_indefinitely() {
        let name = test_pipe("stalled");
        let pipe = create_pipe_instance(&name).unwrap();
        let mut client = OpenOptions::new().read(true).write(true).open(name).unwrap();
        client.write_all(b"partial").unwrap();
        connect_client(&pipe).unwrap();
        let start = Instant::now();
        assert!(pipe.read_request(start + Duration::from_millis(100), 64).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
