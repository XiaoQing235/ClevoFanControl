use clevo_fan_control::platform::wide;
use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::Registry::*};

const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
const CPU: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

fn read_text(path: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn build_number() -> Option<String> {
    let mut build = read_text(WINDOWS, "CurrentBuildNumber")?;
    let mut revision = 0u32;
    let mut size = std::mem::size_of_val(&revision) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(WINDOWS).as_ptr(),
            wide("UBR").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut revision as *mut u32).cast(),
            &mut size,
        )
    };
    if status == ERROR_SUCCESS {
        build.push_str(&format!(".{revision}"));
    }
    Some(build)
}

pub(super) fn rows() -> Vec<(&'static str, String)> {
    let display = |value: Option<String>| value.unwrap_or_else(|| "—".into());
    vec![
        ("Windows", display(read_text(WINDOWS, "DisplayVersion"))),
        ("系统构建", display(build_number())),
        ("电脑型号", display(read_text(BIOS, "SystemProductName"))),
        ("BIOS 版本", display(read_text(BIOS, "BIOSVersion"))),
        ("处理器", display(read_text(CPU, "ProcessorNameString"))),
        ("程序架构", std::env::consts::ARCH.into()),
    ]
}
