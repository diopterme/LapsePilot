use std::fs;
use std::sync::Arc;

use tempfile::TempDir;

use super::*;

const STAT_BEFORE: &str = "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n";
const STAT_AFTER: &str = "cpu  150 0 150 1000 100 0 0 0 0 0\ncpu0 1 2 3 4\n";
const MEMINFO: &str = "MemTotal:        3884000 kB\nMemFree:          100000 kB\nMemAvailable:    2913000 kB\n";
const NO_COMMAND: &str = "no-such-command-lapsepilot";

fn command(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// 파일·명령이 하나도 없는 기기. 필요한 것만 바꿔 쓴다.
fn nothing(tmp: &TempDir) -> Sources {
    Sources {
        thermal: tmp.path().join("none"),
        proc: tmp.path().join("noproc"),
        command: command(&[NO_COMMAND]),
        usage: None,
        ..Sources::default()
    }
}

fn fake_clock() -> (Arc<Mutex<f64>>, Box<dyn Fn() -> f64 + Send + Sync>) {
    let now = Arc::new(Mutex::new(0.0));
    let read = now.clone();
    (now, Box::new(move || *read.lock()))
}

fn monitor(tmp: &TempDir, sources: Sources) -> SystemMonitor {
    SystemMonitor::with_sources(vec![tmp.path().to_path_buf()], sources)
}

fn fake_raspberry_pi(tmp: &TempDir) -> (PathBuf, PathBuf) {
    let proc = tmp.path().join("proc");
    fs::create_dir_all(&proc).unwrap();
    fs::write(proc.join("stat"), STAT_BEFORE).unwrap();
    fs::write(proc.join("meminfo"), MEMINFO).unwrap();
    fs::write(proc.join("uptime"), "100.0 50.0\n").unwrap();
    let thermal = tmp.path().join("temp");
    fs::write(&thermal, "71000\n").unwrap();
    (proc, thermal)
}

#[test]
fn throttled_비트를_읽는다() {
    let flags = parse_throttled("throttled=0x50005").unwrap();
    assert!(flags.under_voltage_now && flags.throttled_now);
    assert!(flags.under_voltage_past && flags.throttled_past);
}

#[test]
fn throttled_0이면_전부_아니다() {
    let flags = parse_throttled("throttled=0x0\n").unwrap();
    assert!(!(flags.under_voltage_now || flags.throttled_now || flags.under_voltage_past || flags.throttled_past));
}

#[test]
fn 켜진_뒤_뜨거웠던_적만_있으면_지금은_아니다() {
    let flags = parse_throttled("throttled=0x80000").unwrap(); // 19번 비트 = 온도 제한 걸렸던 적
    assert!(flags.throttled_past && !flags.throttled_now);
}

#[test]
fn throttled_글자가_이상하면_none이다() {
    assert_eq!(parse_throttled("VCHI initialization failed"), None);
}

#[test]
fn 온도는_천으로_나눈다() {
    assert_eq!(parse_temp("52345\n"), Some(52.3));
}

#[test]
fn 온도_글자가_이상하면_none이다() {
    assert_eq!(parse_temp(""), None);
}

#[test]
fn 소수_첫째_자리에서_반올림한다() {
    assert_eq!((round1(0.25), round1(52.345), round1(52.35)), (0.3, 52.3, 52.4));
}

#[test]
fn cpu는_두_번_읽은_차이로_계산한다() {
    // 바쁨 100 + 쉼 300 -> 25%. iowait(다섯째 칸)도 쉼으로 센다
    assert_eq!(cpu_percent(parse_cpu_times(STAT_BEFORE), parse_cpu_times(STAT_AFTER)), Some(25.0));
}

#[test]
fn cpu_시간이_안_흘렀으면_none이다() {
    let times = parse_cpu_times(STAT_BEFORE);
    assert_eq!(cpu_percent(times, times), None);
}

#[test]
fn 메모리는_쓸_수_있는_양으로_계산한다() {
    assert_eq!(parse_mem_percent(MEMINFO), Some(25.0));
}

#[test]
fn 켜진_시간을_읽는다() {
    assert_eq!(parse_uptime("18720.52 70000.10\n"), Some(18720.52));
}

#[test]
fn 파일도_대신_읽을_곳도_없으면_none이다() {
    let tmp = TempDir::new().unwrap();
    let snap = monitor(&tmp, nothing(&tmp)).snapshot();
    let numbers = [("temp_c", snap.temp_c), ("cpu_percent", snap.cpu_percent), ("mem_percent", snap.mem_percent)];
    for (key, value) in numbers.into_iter().chain([("uptime_s", snap.uptime_s)]) {
        assert!(value.is_none(), "{key}");
    }
    assert!(snap.throttled_now.is_none());
}

#[test]
fn 저장공간은_맥에서도_읽는다() {
    let tmp = TempDir::new().unwrap();
    let snap = monitor(&tmp, nothing(&tmp)).snapshot();
    let free = snap.disk_free_bytes.unwrap();
    assert!(free > 0 && snap.disk_total_bytes.unwrap() >= free);
}

#[test]
fn 폴더가_아직_없으면_위_폴더의_저장공간을_본다() {
    let tmp = TempDir::new().unwrap();
    let missing = tmp.path().join("not").join("yet");
    let snap = SystemMonitor::with_sources(vec![missing], nothing(&tmp)).snapshot();
    assert!(snap.disk_free_bytes.unwrap() > 0);
}

#[test]
fn 라즈베리파이면_전부_읽는다() {
    let tmp = TempDir::new().unwrap();
    let (proc, thermal) = fake_raspberry_pi(&tmp);
    let (now, clock) = fake_clock();
    let sources = Sources {
        thermal,
        proc: proc.clone(),
        command: command(&["echo", "throttled=0x20002"]),
        clock,
        ..nothing(&tmp)
    };
    let monitor = monitor(&tmp, sources);
    let first = monitor.snapshot();
    assert_eq!((first.temp_c, first.mem_percent), (Some(71.0), Some(25.0)));
    assert_eq!(first.uptime_s, Some(100.0));
    assert!(first.cpu_percent.is_none()); // 한 번만 읽어서는 차이를 모른다
    assert_eq!((first.throttled_now, first.throttled_past), (Some(true), Some(true)));
    assert_eq!(first.under_voltage_now, Some(false));

    fs::write(proc.join("stat"), STAT_AFTER).unwrap();
    *now.lock() = 1.0;
    assert_eq!(monitor.snapshot().cpu_percent, Some(25.0));
}

#[test]
fn 상태_글의_키와_순서가_정해져_있다() {
    let tmp = TempDir::new().unwrap();
    let snap = serde_json::to_value(monitor(&tmp, nothing(&tmp)).snapshot()).unwrap();
    let keys: Vec<&str> = snap.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "temp_c",
            "throttled_now",
            "throttled_past",
            "under_voltage_now",
            "under_voltage_past",
            "disk_free_bytes",
            "disk_total_bytes",
            "cpu_percent",
            "mem_percent",
            "uptime_s",
            "battery_percent",
            "battery_plugged",
            "raspberry_pi"
        ]
    );
}

#[test]
fn vcgencmd는_5초에_한_번만_부른다() {
    let tmp = TempDir::new().unwrap();
    let (proc, thermal) = fake_raspberry_pi(&tmp);
    let calls = tmp.path().join("calls");
    let script = format!("echo x >> '{}'; echo throttled=0x0", calls.display());
    let (now, clock) = fake_clock();
    let sources = Sources { thermal, proc, command: command(&["sh", "-c", &script]), clock, ..nothing(&tmp) };
    let monitor = monitor(&tmp, sources);
    let count = || fs::read_to_string(&calls).map(|t| t.lines().count()).unwrap_or(0);
    for t in [0.0, 1.0, 4.9] {
        *now.lock() = t;
        monitor.snapshot();
    }
    assert_eq!(count(), 1);
    *now.lock() = 5.1;
    monitor.snapshot();
    assert_eq!(count(), 2);
}

#[test]
fn vcgencmd가_답이_없으면_포기한다() {
    let tmp = TempDir::new().unwrap();
    let started = Instant::now();
    let snap = monitor(&tmp, Sources { command: command(&["sleep", "30"]), ..nothing(&tmp) }).snapshot();
    assert!(snap.throttled_now.is_none());
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn 라즈베리파이인지_기기_이름으로_안다() {
    let tmp = TempDir::new().unwrap();
    let (proc, thermal) = fake_raspberry_pi(&tmp);
    fs::create_dir(proc.join("device-tree")).unwrap();
    fs::write(proc.join("device-tree").join("model"), "Raspberry Pi 4 Model B Rev 1.4\0").unwrap();
    let monitor = monitor(&tmp, Sources { thermal, proc, ..nothing(&tmp) });
    assert!(monitor.is_raspberry_pi() && monitor.snapshot().raspberry_pi);
}

#[test]
fn 기기_이름이_없으면_라즈베리파이가_아니다() {
    // 노트북·맥
    let tmp = TempDir::new().unwrap();
    let monitor = monitor(&tmp, nothing(&tmp));
    assert!(!monitor.is_raspberry_pi() && !monitor.snapshot().raspberry_pi);
}

/// sysinfo 흉내 — 윈도우·맥처럼 /proc가 없는 기기에서 대신 읽는 곳. 윈도우처럼 iowait 칸이 없다.
struct FakeUsage {
    times: Arc<Mutex<CpuTimes>>,
    prev: Option<CpuTimes>,
    battery: Option<Battery>,
}

impl Usage for FakeUsage {
    fn cpu_percent(&mut self) -> Option<f64> {
        let now = *self.times.lock();
        cpu_percent(self.prev.replace(now), Some(now))
    }
    fn mem_percent(&mut self) -> Option<f64> {
        Some(41.5)
    }
    fn uptime_s(&mut self) -> Option<f64> {
        Some(3600.0)
    }
    fn battery(&mut self) -> Option<Battery> {
        self.battery
    }
}

fn fake_usage(battery: Option<Battery>) -> (Arc<Mutex<CpuTimes>>, Box<dyn Usage>) {
    let times = Arc::new(Mutex::new((800, 1000))); // user 100 · system 100 · idle 800
    (times.clone(), Box::new(FakeUsage { times, prev: None, battery }))
}

#[test]
fn proc가_없는_기기는_대신_읽는다() {
    // 윈도우·맥
    let tmp = TempDir::new().unwrap();
    let (times, usage) = fake_usage(Some(Battery { percent: 62.0, power_plugged: Some(false) }));
    let (now, clock) = fake_clock();
    let monitor = monitor(&tmp, Sources { clock, usage: Some(usage), ..nothing(&tmp) });
    let first = monitor.snapshot();
    assert_eq!(first.mem_percent, Some(41.5));
    let uptime = first.uptime_s.unwrap();
    assert!(3590.0 < uptime && uptime < 3610.0);
    assert_eq!((first.battery_percent, first.battery_plugged), (Some(62.0), Some(false)));
    *times.lock() = (1100, 1400);
    *now.lock() = 1.0;
    assert_eq!(monitor.snapshot().cpu_percent, Some(25.0)); // 바쁨 100 + 쉼 300
}

#[test]
fn 배터리가_없는_기기는_none이다() {
    // 라즈베리파이·데스크톱
    let tmp = TempDir::new().unwrap();
    let (_, usage) = fake_usage(None);
    let snap = monitor(&tmp, Sources { usage: Some(usage), ..nothing(&tmp) }).snapshot();
    assert!(snap.battery_percent.is_none() && snap.battery_plugged.is_none());
}

#[test]
fn 폰_주소는_나가는_창구의_주소() {
    assert_eq!(lan_ip_from(|| Ok("192.168.0.12".parse().unwrap())).as_deref(), Some("192.168.0.12"));
}

#[test]
fn 네트워크가_없으면_폰_주소도_없다() {
    assert_eq!(lan_ip_from(|| Err(io::Error::other("Network is unreachable"))), None);
    assert_eq!(lan_ip_from(|| Ok("127.0.0.1".parse().unwrap())), None);
}
