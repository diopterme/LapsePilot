//! 컨트롤러 상태 — 온도·느려짐·전원·저장공간·CPU·메모리·켜진 시간 (웹화면 계획 11-1).
//!
//! 지금 값만 준다. 밤새 기록은 안 남긴다 — "켜진 뒤 느려진 적 있음"은 컨트롤러가 스스로 기억한다.
//! 리눅스는 /proc 파일과 vcgencmd를 읽고, /proc가 없는 윈도우·맥은 sysinfo로 CPU·메모리·켜진 시간을 읽는다.
//! 배터리는 노트북에만 있다. 못 읽는 값은 None — 온도는 윈도우·맥에서 관리자 권한 없이는 못 읽는다.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub const THERMAL: &str = "/sys/class/thermal/thermal_zone0/temp";
pub const PROC: &str = "/proc";
pub const THROTTLED_COMMAND: [&str; 2] = ["vcgencmd", "get_throttled"];
pub const THROTTLED_CACHE_S: f64 = 5.0; // 명령 실행은 파일 읽기보다 무겁다. 1초 폴링마다 부르지 않는다
pub const COMMAND_TIMEOUT_S: f64 = 2.0; // 답이 없어도 상태 물어보기가 멈추면 안 된다
pub const CPU_MIN_GAP_S: f64 = 0.5; // 여러 화면이 동시에 물어도 너무 짧은 간격으로는 안 잰다

// 판정 기준 (웹화면 계획 4장) — verdict와 점검이 같이 쓴다
pub const TEMP_WARN_C: f64 = 70.0;
pub const TEMP_BAD_C: f64 = 80.0; // 라즈베리파이 4는 80°C부터 스스로 느려진다
pub const DISK_WARN_BYTES: u64 = 1_000_000_000;
pub const DISK_BAD_BYTES: u64 = 200_000_000;

// vcgencmd get_throttled 비트 (라즈베리파이 문서). ponytail: 실제 라즈베리파이에서 값 확인 전 (Phase 6)
pub const UNDER_VOLTAGE_NOW: u64 = 1 << 0;
pub const THROTTLED_NOW: u64 = (1 << 1) | (1 << 2) | (1 << 3); // 클럭 제한 · 느려짐 · 온도 제한
pub const UNDER_VOLTAGE_PAST: u64 = 1 << 16;
pub const THROTTLED_PAST: u64 = (1 << 17) | (1 << 18) | (1 << 19);

const POLL: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Throttle {
    pub under_voltage_now: bool,
    pub throttled_now: bool,
    pub under_voltage_past: bool,
    pub throttled_past: bool,
}

/// (쉰 시간, 전체 시간)
pub type CpuTimes = (i64, i64);

pub fn parse_throttled(text: &str) -> Option<Throttle> {
    const PREFIX: &str = "throttled=0x";
    let bits = text.match_indices(PREFIX).find_map(|(at, _)| {
        let rest = &text[at + PREFIX.len()..];
        let end = rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len());
        u64::from_str_radix(&rest[..end], 16).ok()
    })?;
    Some(Throttle {
        under_voltage_now: bits & UNDER_VOLTAGE_NOW != 0,
        throttled_now: bits & THROTTLED_NOW != 0,
        under_voltage_past: bits & UNDER_VOLTAGE_PAST != 0,
        throttled_past: bits & THROTTLED_PAST != 0,
    })
}

pub fn parse_temp(text: &str) -> Option<f64> {
    let milli: i64 = text.trim().parse().ok()?;
    Some(round1(milli as f64 / 1000.0))
}

/// /proc/stat 첫 줄 -> (쉰 시간, 전체 시간). iowait도 쉰 것으로 센다.
pub fn parse_cpu_times(text: &str) -> Option<CpuTimes> {
    let line = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|f| f.first() == Some(&"cpu"))?;
    let values: Vec<i64> = line[1..].iter().map(|v| v.parse()).collect::<Result<_, _>>().ok()?;
    if values.len() < 5 {
        return None;
    }
    Some((values[3] + values[4], values.iter().sum()))
}

pub fn cpu_percent(before: Option<CpuTimes>, after: Option<CpuTimes>) -> Option<f64> {
    let (before, after) = (before?, after?);
    let total = after.1 - before.1;
    if total <= 0 {
        return None;
    }
    Some(round1(100.0 * (1.0 - (after.0 - before.0) as f64 / total as f64)))
}

pub fn parse_mem_percent(text: &str) -> Option<f64> {
    let mut values = HashMap::new();
    for line in text.lines() {
        let (name, rest) = line.split_once(':').unwrap_or((line, ""));
        let Some(first) = rest.split_whitespace().next() else { continue };
        if first.bytes().all(|b| b.is_ascii_digit())
            && let Ok(value) = first.parse::<i64>()
        {
            values.insert(name.trim(), value);
        }
    }
    let total = *values.get("MemTotal").filter(|t| **t != 0)?;
    let available = *values.get("MemAvailable")?;
    Some(round1(100.0 * (1.0 - available as f64 / total as f64)))
}

pub fn parse_uptime(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

/// 같은 와이파이의 폰이 들어올 주소. UDP connect는 아무것도 안 보낸다 — 어느 창구로 나갈지만 정한다.
pub fn lan_ip() -> Option<String> {
    lan_ip_from(|| {
        let udp = UdpSocket::bind("0.0.0.0:0")?;
        udp.connect("8.8.8.8:80")?;
        Ok(udp.local_addr()?.ip())
    })
}

fn lan_ip_from(local: impl FnOnce() -> io::Result<IpAddr>) -> Option<String> {
    let ip = local().ok()?.to_string(); // 실패하면 네트워크가 없다
    (!ip.starts_with("127.")).then_some(ip)
}

/// 명령을 돌리되 `timeout` 안에 안 끝나면 죽이고 TimedOut을 돌려준다.
/// ponytail: 출력을 끝난 뒤에 읽는다 — 파이프(64KB)를 넘게 쓰는 명령은 시간 초과가 된다. 짧은 답을 주는 명령에만 쓴다
pub fn run_timeout(program: &str, args: &[&str], timeout: Duration) -> io::Result<Output> {
    let mut child =
        Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let deadline = Instant::now() + timeout;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{program} timed out after {timeout:?}")));
        }
        thread::sleep(POLL);
    }
    child.wait_with_output()
}

fn round1(x: f64) -> f64 {
    crate::numfmt::round_to(x, 1)
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn parse<T>(path: &Path, parser: impl Fn(&str) -> Option<T>) -> Option<T> {
    parser(&read(path)?)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: f64,
    pub power_plugged: Option<bool>,
}

/// /proc가 없을 때 대신 읽는 곳. 기기가 안 알려주는 값은 None.
pub trait Usage: Send {
    /// 지난번 부른 뒤로 CPU가 바빴던 비율(%). 처음 부를 때는 차이를 몰라 None.
    fn cpu_percent(&mut self) -> Option<f64>;
    fn mem_percent(&mut self) -> Option<f64>;
    fn uptime_s(&mut self) -> Option<f64>;
    fn battery(&mut self) -> Option<Battery>;
}

/// 실제 기기 — CPU·메모리·켜진 시간은 sysinfo, 배터리는 starship-battery.
pub struct SysUsage {
    system: sysinfo::System,
    cpu_primed: bool,
}

impl SysUsage {
    pub fn new() -> Option<SysUsage> {
        Some(SysUsage { system: sysinfo::System::new().ok()?, cpu_primed: false })
    }
}

impl Usage for SysUsage {
    fn cpu_percent(&mut self) -> Option<f64> {
        self.system.refresh_cpu_usage();
        if !std::mem::replace(&mut self.cpu_primed, true) {
            return None;
        }
        Some(round1(f64::from(self.system.global_cpu_usage())))
    }

    fn mem_percent(&mut self) -> Option<f64> {
        self.system.refresh_memory();
        let total = self.system.total_memory();
        if total == 0 {
            return None;
        }
        Some(round1(100.0 * (1.0 - self.system.available_memory() as f64 / total as f64)))
    }

    fn uptime_s(&mut self) -> Option<f64> {
        sysinfo::System::uptime().ok().map(|s| s as f64)
    }

    fn battery(&mut self) -> Option<Battery> {
        use starship_battery::{State, units::ratio::percent};
        let battery = starship_battery::Manager::new().ok()?.batteries().ok()?.next()?.ok()?;
        let power_plugged = match battery.state() {
            State::Charging | State::Full | State::Paused => Some(true),
            State::Discharging => Some(false),
            State::Unknown | State::Empty => None,
        };
        Some(Battery { percent: round1(f64::from(battery.state_of_charge().get::<percent>())), power_plugged })
    }
}

/// 어디서 읽나. 시험에서 가짜 파일·명령·시계를 끼운다.
pub struct Sources {
    pub thermal: PathBuf,
    pub proc: PathBuf,
    pub command: Vec<String>,
    pub clock: Box<dyn Fn() -> f64 + Send + Sync>,
    pub usage: Option<Box<dyn Usage>>,
}

impl Default for Sources {
    fn default() -> Self {
        let start = Instant::now();
        Sources {
            thermal: THERMAL.into(),
            proc: PROC.into(),
            command: THROTTLED_COMMAND.iter().map(|s| s.to_string()).collect(),
            clock: Box::new(move || start.elapsed().as_secs_f64()),
            usage: SysUsage::new().map(|u| Box::new(u) as Box<dyn Usage>),
        }
    }
}

#[derive(Default)]
struct Cache {
    throttle: Option<(f64, Option<Throttle>)>,
    cpu_prev: Option<(f64, Option<CpuTimes>)>,
    cpu_last: Option<f64>,
}

struct Inner {
    usage: Option<Box<dyn Usage>>,
    cache: Cache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiskUsage {
    free: u64,
    total: u64,
}

/// 컨트롤러 기계 상태. 못 읽은 칸은 None (맥은 온도·전압을 안 준다).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub temp_c: Option<f64>,
    pub throttled_now: Option<bool>,
    pub throttled_past: Option<bool>,
    pub under_voltage_now: Option<bool>,
    pub under_voltage_past: Option<bool>,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub mem_percent: Option<f64>,
    pub uptime_s: Option<f64>,
    pub battery_percent: Option<f64>,
    pub battery_plugged: Option<bool>,
    pub raspberry_pi: bool,
}

/// proc 폴더(보통 /proc)가 라즈베리파이의 것인가.
pub fn is_raspberry_pi(proc: &Path) -> bool {
    read(&proc.join("device-tree").join("model")).is_some_and(|m| m.contains("Raspberry Pi"))
}

pub struct SystemMonitor {
    disk_paths: Vec<PathBuf>,
    thermal: PathBuf,
    proc: PathBuf,
    command: Vec<String>,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    inner: Mutex<Inner>,
}

impl SystemMonitor {
    pub fn new(disk_paths: Vec<PathBuf>) -> SystemMonitor {
        SystemMonitor::with_sources(disk_paths, Sources::default())
    }

    pub fn with_sources(disk_paths: Vec<PathBuf>, sources: Sources) -> SystemMonitor {
        SystemMonitor {
            disk_paths,
            thermal: sources.thermal,
            proc: sources.proc,
            command: sources.command,
            clock: sources.clock,
            inner: Mutex::new(Inner { usage: sources.usage, cache: Cache::default() }),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut inner = self.inner.lock();
        let throttle = self.read_throttle(&mut inner.cache);
        let cpu = self.read_cpu(&mut inner);
        let disk = self.disk();
        let usage = &mut inner.usage;
        let mem = parse(&self.proc.join("meminfo"), parse_mem_percent)
            .filter(|v| *v != 0.0)
            .or_else(|| usage.as_mut()?.mem_percent());
        let uptime =
            parse(&self.proc.join("uptime"), parse_uptime).filter(|v| *v != 0.0).or_else(|| usage.as_mut()?.uptime_s());
        let battery = usage.as_mut().and_then(|u| u.battery());
        Snapshot {
            temp_c: parse(&self.thermal, parse_temp),
            throttled_now: throttle.map(|t| t.throttled_now),
            throttled_past: throttle.map(|t| t.throttled_past),
            under_voltage_now: throttle.map(|t| t.under_voltage_now),
            under_voltage_past: throttle.map(|t| t.under_voltage_past),
            disk_free_bytes: disk.map(|d| d.free),
            disk_total_bytes: disk.map(|d| d.total),
            cpu_percent: cpu,
            mem_percent: mem,
            uptime_s: uptime,
            battery_percent: battery.map(|b| b.percent),
            battery_plugged: battery.and_then(|b| b.power_plugged),
            raspberry_pi: self.is_raspberry_pi(),
        }
    }

    /// 끄기·다시 켜기는 라즈베리파이에서만 보인다. 노트북을 폰으로 끄는 건 바라는 일이 아니다.
    pub fn is_raspberry_pi(&self) -> bool {
        is_raspberry_pi(&self.proc)
    }

    fn read_throttle(&self, cache: &mut Cache) -> Option<Throttle> {
        let now = (self.clock)();
        if let Some((at, value)) = cache.throttle
            && now - at < THROTTLED_CACHE_S
        {
            return value;
        }
        let value = self.command.split_first().and_then(|(program, args)| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let output = run_timeout(program, &args, Duration::from_secs_f64(COMMAND_TIMEOUT_S)).ok()?;
            output.status.success().then(|| parse_throttled(&String::from_utf8_lossy(&output.stdout)))?
        });
        cache.throttle = Some((now, value));
        value
    }

    fn read_cpu(&self, inner: &mut Inner) -> Option<f64> {
        let now = (self.clock)();
        let cache = &mut inner.cache;
        if let Some((at, _)) = cache.cpu_prev
            && now - at < CPU_MIN_GAP_S
        {
            return cache.cpu_last;
        }
        let times = parse(&self.proc.join("stat"), parse_cpu_times);
        // 대신 읽는 곳은 스스로 지난번과의 차이를 잰다. /proc가 있으면 안 부른다
        let fallback = if times.is_none() { inner.usage.as_mut().and_then(|u| u.cpu_percent()) } else { None };
        if let Some((_, prev)) = cache.cpu_prev {
            cache.cpu_last = cpu_percent(prev, times).or(fallback);
        }
        cache.cpu_prev = Some((now, times));
        cache.cpu_last
    }

    /// 지켜보는 폴더들 중 남은 공간이 가장 적은 쪽. 어느 한 곳만 차도 촬영이 멈춘다.
    fn disk(&self) -> Option<DiskUsage> {
        self.disk_paths.iter().filter_map(|p| disk_usage(p)).min_by_key(|u| u.free)
    }
}

fn disk_usage(path: &Path) -> Option<DiskUsage> {
    let mut path = path;
    while !path.exists() {
        // 폴더가 아직 안 생겼으면 그 위 폴더로
        path = match path.parent() {
            Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
            Some(parent) => parent,
            None => break,
        };
    }
    // 일반 사용자가 쓸 수 있는 양 (root 몫 제외)
    let stats = fs4::statvfs(path).ok()?;
    Some(DiskUsage { free: stats.available_space(), total: stats.total_space() })
}

#[cfg(test)]
mod tests;
