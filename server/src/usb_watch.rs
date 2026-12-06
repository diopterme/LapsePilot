//! 카메라가 USB에 꽂히는 순간을 안다.
//!
//! 소니 SDK는 다시 붙기를 포기한 뒤에는 꽂아도 혼자 안 붙는다. 그렇다고 계속 물어보지 않는다 —
//! 커널이 보내는 "장치 꽂힘" 신호를 기다리기만 한다 (2026-10-02 파이 실기: 꽂는 순간 오고, 관리자 권한이 필요 없었다).
//! 리눅스(컨트롤러)에만 있는 신호다. 맥·윈도우에서는 아무것도 안 한다.

use std::collections::HashMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};

use log::{error, info, warn};

pub const NETLINK_KOBJECT_UEVENT: i32 = 15;
pub const KERNEL_GROUP: u32 = 1;
// PRODUCT=54c/e0c/100 — 앞이 소니 번호. 같은 a7R5가 d68·e0c 둘로 왔다 -> 기종 번호는 안 본다
pub const SONY_PRODUCT_PREFIX: &[u8] = b"54c/";
pub const RECV_BYTES: usize = 65536;

pub fn is_camera_added(message: &[u8]) -> bool {
    let fields: HashMap<&[u8], &[u8]> = message
        .split(|&b| b == 0)
        .filter_map(|f| f.iter().position(|&b| b == b'=').map(|at| (&f[..at], &f[at + 1..])))
        .collect();
    fields.get(&b"ACTION"[..]) == Some(&&b"add"[..])
        && fields.get(&b"DEVTYPE"[..]) == Some(&&b"usb_device"[..])
        && fields.get(&b"PRODUCT"[..]).is_some_and(|p| p.starts_with(SONY_PRODUCT_PREFIX))
}

/// 신호가 올 때까지 막혀 있는다. 따로 스레드에서 돌린다 — 프로그램이 끝나면 같이 끝난다.
pub fn watch_camera_plug(on_plug: impl FnMut()) {
    #[cfg(target_os = "linux")]
    {
        let sock = match linux::UeventSocket::open() {
            Ok(sock) => sock,
            Err(exc) => {
                warn!("USB 꽂힘 신호를 못 받는다 — 정해진 때에만 다시 붙는다: {exc}");
                return;
            }
        };
        watch(|buf| sock.recv(buf), on_plug);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = on_plug;
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn watch(mut recv: impl FnMut(&mut [u8]) -> io::Result<usize>, mut on_plug: impl FnMut()) {
    let mut buf = vec![0u8; RECV_BYTES];
    loop {
        let len = match recv(&mut buf) {
            Ok(len) => len,
            // 신호가 한꺼번에 몰려 일부를 놓쳤을 뿐 — 계속 받는다
            Err(exc) if exc.raw_os_error() == Some(libc::ENOBUFS) => {
                info!("USB 신호 일부 놓침");
                continue;
            }
            Err(exc) => {
                warn!("USB 꽂힘 감시 멈춤: {exc}");
                return;
            }
        };
        if !is_camera_added(&buf[..len]) {
            continue;
        }
        // 한 번 실패로 감시가 죽으면 다음 꽂힘을 모른다
        if catch_unwind(AssertUnwindSafe(&mut on_plug)).is_err() {
            error!("카메라 꽂힘 처리 실패");
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use super::{KERNEL_GROUP, NETLINK_KOBJECT_UEVENT};

    pub struct UeventSocket(OwnedFd);

    impl UeventSocket {
        pub fn open() -> io::Result<Self> {
            // SAFETY: 인자는 상수뿐이다. 돌려받은 fd는 바로 OwnedFd가 쥔다
            let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM, NETLINK_KOBJECT_UEVENT) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: 방금 연 fd이고 다른 누구도 갖지 않는다
            let sock = Self(unsafe { OwnedFd::from_raw_fd(fd) });
            // SAFETY: sockaddr_nl은 0으로 채워도 올바른 값이다
            let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
            addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            addr.nl_groups = KERNEL_GROUP;
            let len = std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t;
            // SAFETY: addr는 살아 있는 sockaddr_nl이고 len이 그 크기다
            let bound = unsafe { libc::bind(sock.0.as_raw_fd(), (&raw const addr).cast(), len) };
            if bound < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(sock)
        }

        pub fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
            // SAFETY: buf는 len 바이트까지 쓸 수 있는 살아 있는 조각이다
            let got = unsafe { libc::recv(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if got < 0 { Err(io::Error::last_os_error()) } else { Ok(got as usize) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-02 파이 실기에서 받은 신호 모양: "add@경로\0ACTION=add\0...\0PRODUCT=54c/e0c/100\0"
    fn uevent(action: &str, devtype: &str, product: &str) -> Vec<u8> {
        format!(
            "{action}@/devices/platform/usb/1-1\0ACTION={action}\0SUBSYSTEM=usb\0DEVTYPE={devtype}\0PRODUCT={product}\0"
        )
        .into_bytes()
    }

    #[test]
    fn 소니_카메라가_꽂히면_안다() {
        assert!(is_camera_added(&uevent("add", "usb_device", "54c/e0c/100")));
        assert!(is_camera_added(&uevent("add", "usb_device", "54c/d68/100"))); // 같은 a7R5가 다른 번호로도 왔다
    }

    #[test]
    fn 빠질_때나_다른_장치는_무시한다() {
        assert!(!is_camera_added(&uevent("remove", "usb_device", "54c/e0c/100")));
        assert!(!is_camera_added(&uevent("bind", "usb_device", "54c/e0c/100")));
        assert!(!is_camera_added(&uevent("add", "usb_interface", "54c/e0c/100")));
        assert!(!is_camera_added(&uevent("add", "usb_device", "46d/c52b/1211"))); // 소니가 아님
        assert!(!is_camera_added(&uevent("add", "usb_device", "54cd/1/1"))); // 앞자리만 같은 다른 회사
        assert!(!is_camera_added(b"libudev\0garbage"));
    }

    #[test]
    fn 신호가_몰려_넘쳐도_감시를_멈추지_않는다() {
        let mut replies = vec![
            Err(io::Error::from_raw_os_error(libc::ENOBUFS)),
            Ok(uevent("add", "usb_device", "54c/e0c/100")),
            Err(io::Error::from_raw_os_error(libc::EBADF)),
        ]
        .into_iter();
        let recv = |buf: &mut [u8]| {
            let reply = replies.next().unwrap()?;
            buf[..reply.len()].copy_from_slice(&reply);
            Ok(reply.len())
        };
        let mut plugs = 0;
        watch(recv, || plugs += 1);
        assert_eq!(plugs, 1);
    }
}
