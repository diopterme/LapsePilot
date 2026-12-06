//! 서비스가 바깥과 잇는 곳 — 데몬 통로, 데몬 프로세스, 잠자기 막기, 이 기계. 진짜 것과 시험용 가짜가 같은 모양을 쓴다.

use std::io;
use std::path::Path;
use std::process::Output;
use std::time::Duration;

use crate::awake::KeepAwake;
use crate::daemon_process::DaemonProcess;
use crate::ipc_control::{Camera, ControlClient, Event, IpcError};

/// 데몬 통로. ControlClient 또는 시험용 가짜.
pub trait Link: Camera {
    fn connect(&self) -> std::result::Result<(), IpcError>;
    fn close(&self);
    fn connected(&self) -> bool;
    /// 몇 번째 연결인가. 늦게 도착한 옛 연결의 통보를 걸러낼 때 쓴다.
    fn generation(&self) -> u64;
    fn next_event(&self, timeout: Duration) -> Option<Event>;
}

impl Link for ControlClient {
    fn connect(&self) -> std::result::Result<(), IpcError> {
        ControlClient::connect(self, crate::ipc_control::CONNECT_TIMEOUT)
    }
    fn close(&self) {
        ControlClient::close(self)
    }
    fn connected(&self) -> bool {
        ControlClient::connected(self)
    }
    fn generation(&self) -> u64 {
        ControlClient::generation(self)
    }
    fn next_event(&self, timeout: Duration) -> Option<Event> {
        ControlClient::next_event(self, timeout)
    }
}

/// 자식으로 띄운 C++ 데몬. DaemonProcess 또는 시험용 가짜.
pub trait Daemon: Send {
    fn alive(&mut self) -> bool;
    fn restart(&mut self) -> std::result::Result<bool, String>;
    fn stop(&mut self) -> bool;
    fn set_camera_connected(&mut self, connected: Box<dyn Fn() -> bool + Send + Sync>);
}

impl Daemon for DaemonProcess {
    fn alive(&mut self) -> bool {
        DaemonProcess::alive(self)
    }
    fn restart(&mut self) -> std::result::Result<bool, String> {
        DaemonProcess::restart(self).map_err(|exc| exc.to_string())
    }
    fn stop(&mut self) -> bool {
        DaemonProcess::stop(self)
    }
    fn set_camera_connected(&mut self, connected: Box<dyn Fn() -> bool + Send + Sync>) {
        DaemonProcess::set_camera_connected(self, connected)
    }
}

/// 노트북이 찍는 동안 잠들지 않게. KeepAwake 또는 시험용 가짜.
pub trait Awake: Send {
    fn hold(&mut self);
    fn release(&mut self);
}

impl Awake for KeepAwake {
    fn hold(&mut self) {
        KeepAwake::hold(self)
    }
    fn release(&mut self) {
        KeepAwake::release(self)
    }
}

/// 이 기계 — 라즈베리파이인가, 전원 끄기·USB 리셋 명령, 시계 맞추기. Host 또는 시험용 가짜.
pub trait Machine: Send + Sync {
    fn is_raspberry_pi(&self) -> bool;
    fn run(&self, command: &[&str], timeout: Duration) -> io::Result<Output>;
    /// 시계를 바꿨으면 true.
    fn set_clock(&self, epoch_s: f64) -> bool;
}

/// 서버가 도는 진짜 기계.
pub struct Host;

impl Machine for Host {
    fn is_raspberry_pi(&self) -> bool {
        crate::system::is_raspberry_pi(Path::new(crate::system::PROC))
    }
    fn run(&self, command: &[&str], timeout: Duration) -> io::Result<Output> {
        let (program, args) = command.split_first().ok_or_else(|| io::Error::other("빈 명령"))?;
        crate::system::run_timeout(program, args, timeout)
    }
    fn set_clock(&self, epoch_s: f64) -> bool {
        crate::timesync::set_system_clock(epoch_s)
    }
}
