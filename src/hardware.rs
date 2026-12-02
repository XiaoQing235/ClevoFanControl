use crate::{
    config::{CompatibilityConfig, Result},
    control::{to_percent, to_raw},
};
use libloading::Library;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Instant};
type GetBuffer = unsafe extern "system" fn(u32, *mut u8) -> i32;
type SetData = unsafe extern "system" fn(u32, *const u8, u32) -> i32;
#[derive(Clone, Debug)]
pub struct Reading {
    pub temperature: i32,
    pub duty: i32,
    pub rpm: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Sample {
    pub channels: Vec<Reading>,
    pub at: Instant,
}
pub trait Hardware: Send {
    fn sample(&mut self) -> Result<Sample>;
    fn write(&mut self, duties: &[i32]) -> Result<()>;
    fn automatic(&mut self) -> Result<()>;
    fn description(&self) -> String;
}
pub struct Insyde {
    get: GetBuffer,
    set: SetData,
    _library: Library,
    count: usize,
    description: String,
}
impl Insyde {
    pub fn connect(compatibility: &CompatibilityConfig) -> Result<(Self, Sample)> {
        compatibility.validate()?;
        if let Some(path) = &compatibility.dll_path {
            return Self::connect_path(path);
        }
        let (candidates, discovery_error) = crate::platform::dll_candidates();
        let mut errors = Vec::new();
        for path in candidates {
            match Self::connect_path(&path) {
                Ok(connection) => return Ok(connection),
                Err(error) => errors.push(error),
            }
        }
        if let Some(error) = discovery_error {
            errors.push(format!("查询 FnKey 安装包失败：{error}"));
        }
        if errors.is_empty() {
            Err("未找到 InsydeDCHU.dll，请安装本机的 Control Center 或指定 DLL 路径".into())
        } else {
            Err(format!("无法连接厂商 DLL：\n{}", errors.join("\n")))
        }
    }
    fn connect_path(path: &Path) -> Result<(Self, Sample)> {
        Self::load_and_probe(path).map_err(|error| format!("{}\n{error}", path.display()))
    }
    fn load_and_probe(path: &Path) -> Result<(Self, Sample)> {
        let bytes = std::fs::read(path).map_err(|e| format!("读取 DLL 失败：{e}"))?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        // Only the actual x64 FnKey/DriverStore binaries inspected on this machine are supported.
        if ![
            "75a47020d3a9d052e94dcb4e3ad61fb69f20177dd46e20c9a20883d92b83981b",
            "22fecadff27f4bf08cb4a17fe455ae490107b409e55827210f821947d65a9d47",
        ]
        .contains(&hash.as_str())
        {
            return Err(format!("DLL 版本尚未验证（SHA-256 {hash}）"));
        }
        let library =
            unsafe { libloading::os::windows::Library::load_with_flags(path, 0x100 | 0x800) }
                .map_err(|e| format!("加载 DLL 失败：{e}"))?;
        let library: Library = library.into();
        let get = unsafe {
            *library
                .get::<GetBuffer>(b"GetDCHU_Data_Buffer\0")
                .map_err(|e| format!("查找 DLL 导出 GetDCHU_Data_Buffer 失败：{e}"))?
        };
        let set = unsafe {
            *library
                .get::<SetData>(b"SetDCHU_Data\0")
                .map_err(|e| format!("查找 DLL 导出 SetDCHU_Data 失败：{e}"))?
        };
        let mut s = Self {
            get,
            set,
            _library: library,
            count: 0,
            description: format!("{}\nSHA-256 {hash}", path.display()),
        };
        let b = s.buffer(13)?;
        s.count = b[12] as usize;
        if !(1..=3).contains(&s.count) {
            return Err(format!("风扇数量未知：{}", s.count));
        }
        let sample = s.sample()?;
        Ok((s, sample))
    }
    pub fn connection_report(&self, sample: &Sample) -> String {
        let mut report = format!(
            "连接成功，已读取 {} 路风扇\n{}",
            sample.channels.len(),
            self.description
        );
        for (index, reading) in sample.channels.iter().enumerate() {
            let rpm = reading.rpm.map_or("—".into(), |rpm| format!("{rpm} RPM"));
            report.push_str(&format!(
                "\n风扇 {}：{} °C · {}% · {rpm}",
                index + 1,
                reading.temperature,
                reading.duty
            ));
        }
        report
    }
    fn buffer(&mut self, cmd: u32) -> Result<[u8; 4096]> {
        // DLL copies the ACPI buffer plus a trailing byte; allocate beyond its 256-byte payload.
        let mut b = [0xa5; 4096];
        let ret = unsafe { (self.get)(cmd, b.as_mut_ptr()) };
        if ret != cmd as i32 || b[..256].iter().all(|v| *v == 0xa5) {
            return Err(format!("读取 EC 命令 {cmd:#x} 失败（{ret:#x}）"));
        }
        Ok(b)
    }
}
impl Hardware for Insyde {
    fn sample(&mut self) -> Result<Sample> {
        let b = self.buffer(12)?;
        let mut channels = vec![];
        for i in 0..self.count {
            let temperature = b[18 + i * 3] as i32;
            if !(1..=125).contains(&temperature) {
                return Err(format!("通道 {} 温度无效：{temperature}", i + 1));
            }
            channels.push(Reading {
                temperature,
                duty: to_percent(b[16 + i * 3]),
                rpm: decode_rpm(u16::from_be_bytes([b[2 + i * 2], b[3 + i * 2]])),
            });
        }
        Ok(Sample {
            channels,
            at: Instant::now(),
        })
    }
    fn write(&mut self, duties: &[i32]) -> Result<()> {
        if duties.len() != self.count || duties.iter().any(|v| !(0..=100).contains(v)) {
            return Err("写入通道或占空比无效".into());
        }
        // PK04(1) forwards one EC C1 command. Unlike 0x68 this does not touch unknown channels.
        for (i, duty) in duties.iter().enumerate() {
            let mut b = [0u8; 256];
            b[0] = 1;
            b[1] = (i + 1) as u8;
            b[2] = to_raw(*duty);
            b[6] = 0xc1;
            let ret = unsafe { (self.set)(4, b.as_ptr(), 256) };
            if ret != 4 {
                return Err(format!("EC 风扇 {} 写入失败（{ret:#x}）", i + 1));
            }
        }
        Ok(())
    }
    fn automatic(&mut self) -> Result<()> {
        let mask = ((1u32 << self.count) - 1).to_le_bytes();
        let ret = unsafe { (self.set)(0x69, mask.as_ptr(), 4) };
        if ret != 0x69 {
            Err(format!("恢复固件自动失败（{ret:#x}）"))
        } else {
            Ok(())
        }
    }
    fn description(&self) -> String {
        self.description.clone()
    }
}
pub struct Demo {
    duty: [i32; 2],
    start: Instant,
}
impl Default for Demo {
    fn default() -> Self {
        Self {
            duty: [30, 30],
            start: Instant::now(),
        }
    }
}
impl Hardware for Demo {
    fn sample(&mut self) -> Result<Sample> {
        let t = self.start.elapsed().as_secs_f64();
        Ok(Sample {
            at: Instant::now(),
            channels: (0..2)
                .map(|i| Reading {
                    temperature: (55. + (t / 12. + i as f64).sin() * 10.) as i32,
                    duty: self.duty[i],
                    rpm: Some((self.duty[i] * 45) as u32),
                })
                .collect(),
        })
    }
    fn write(&mut self, d: &[i32]) -> Result<()> {
        self.duty.copy_from_slice(d);
        Ok(())
    }
    fn automatic(&mut self) -> Result<()> {
        self.duty = [30, 30];
        Ok(())
    }
    fn description(&self) -> String {
        "演示模式 · 模拟数据，不连接 EC".into()
    }
}

// Official FanSpeedSetting UI: round(60 / (counter * 5.565217391304348e-5) * 2).
pub fn decode_rpm(counter: u16) -> Option<u32> {
    if counter == 0 {
        return Some(0);
    }
    let rpm = (2_156_250.0 / f64::from(counter)).round() as u32;
    (rpm <= 20000).then_some(rpm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_connection_reports_missing_and_unverified_dlls() {
        let path = std::env::temp_dir().join(format!("clevo-connect-{}.dll", std::process::id()));
        let config = CompatibilityConfig {
            dll_path: Some(path.clone()),
        };
        assert!(
            Insyde::connect(&config)
                .err()
                .unwrap()
                .contains("读取 DLL 失败")
        );
        std::fs::write(&path, b"unverified DLL contents").unwrap();
        let result = Insyde::connect(&config);
        std::fs::remove_file(&path).unwrap();
        let error = result.err().unwrap();
        assert!(error.contains("DLL 版本尚未验证"));
        assert!(error.contains("SHA-256"));
    }
}
