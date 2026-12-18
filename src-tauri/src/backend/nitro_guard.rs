// Installer and service check controller ownership. The desktop never takes
// termination handles to unrelated processes or runs a background sweep.
#[cfg(windows)]
pub fn check() -> std::io::Result<()> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE { return Err(std::io::Error::last_os_error()); }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Process32FirstW(snapshot, &mut entry);
        let mut conflict = false;
        while found != 0 {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if ["NitroSense.exe", "NitroSenseLauncher.exe", "NitroSenseService.exe"]
                .iter().any(|n| name.eq_ignore_ascii_case(n)) {
                conflict = true;
                break;
            }
            found = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        if conflict { return Err(std::io::Error::other("Close NitroSense before using PowerForge.")); }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn check() -> std::io::Result<()> { Ok(()) }
