//! 맥이 카메라를 먼저 잡는 것 치우기 — PTP 데몬 끄기와 남은 PTP 세션 닫기 (2026-09-19 실기).
//!
//! 맥 사진 가져오기(ptpcamerad)가 먼저 카메라를 잡아 세션을 열면, 그 프로세스를 죽여도 세션은 카메라에 남는다.
//! 그러면 CrSDK 연결이 0x8210(이미 열린 세션)으로 실패한다. USB 리셋으로는 안 풀렸고 PTP CloseSession은 풀었다.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use rusb::{Device, Direction, GlobalContext, TransferType, UsbContext};

pub const SONY_VENDOR_ID: u16 = 0x054C;
pub const PTP_INTERFACE_CLASS: u8 = 6; // still image
pub const PTP_COMMAND_BLOCK: u16 = 1;
pub const PTP_CLOSE_SESSION: u16 = 0x1003;
pub const PTP_OK: u16 = 0x2001;
pub const PTP_SESSION_NOT_OPEN: u16 = 0x2003;
pub const USB_TIMEOUT: Duration = Duration::from_millis(3000);
pub const RESPONSE_MAX_BYTES: usize = 512;
// 맥은 카메라를 꽂으면 이 프로세스들이 먼저 잡아서 CrSDK 연결이 0x8208(시간 초과)로 실패한다 (2026-09-19 실기).
// 죽여도 곧 다시 뜨므로 데몬이 도는 동안 계속 끈다 (overhead_tool과 같은 방식)
pub const PTP_DAEMONS: [&str; 3] = ["ptpcamerad", "mscamerad-xpc", "PTPCamera"];
pub const PTP_KILL_INTERVAL: Duration = Duration::from_millis(200);
// 붙은 뒤에는 뺏길 일이 없다 — pkill 세 번을 초당 다섯 번 돌릴 까닭이 없다
pub const PTP_KILL_CONNECTED: Duration = Duration::from_secs(2);
const RESPONSE_CODE_OFFSET: usize = 6;

fn bulk_endpoint(intf: &rusb::InterfaceDescriptor, direction: Direction) -> rusb::Result<u8> {
    intf.endpoint_descriptors()
        .find(|e| e.direction() == direction && e.transfer_type() == TransferType::Bulk)
        .map(|e| e.address())
        .ok_or(rusb::Error::NotFound)
}

fn close<T: UsbContext>(dev: &Device<T>) -> rusb::Result<String> {
    let config = dev.active_config_descriptor()?;
    let intf = config
        .interfaces()
        .flat_map(|i| i.descriptors())
        .find(|d| d.class_code() == PTP_INTERFACE_CLASS)
        .ok_or(rusb::Error::NotFound)?;
    let out_ep = bulk_endpoint(&intf, Direction::Out)?;
    let in_ep = bulk_endpoint(&intf, Direction::In)?;
    let number = intf.interface_number();
    let handle = dev.open()?;
    handle.claim_interface(number)?;
    let code = (|| {
        let mut packet = Vec::with_capacity(12);
        packet.extend(12u32.to_le_bytes());
        packet.extend(PTP_COMMAND_BLOCK.to_le_bytes());
        packet.extend(PTP_CLOSE_SESSION.to_le_bytes());
        packet.extend(1u32.to_le_bytes());
        handle.write_bulk(out_ep, &packet, USB_TIMEOUT)?;
        let mut response = [0u8; RESPONSE_MAX_BYTES];
        let len = handle.read_bulk(in_ep, &mut response, USB_TIMEOUT)?;
        if len < RESPONSE_CODE_OFFSET + 2 {
            return Err(rusb::Error::Io);
        }
        Ok(u16::from_le_bytes([response[RESPONSE_CODE_OFFSET], response[RESPONSE_CODE_OFFSET + 1]]))
    })();
    let _ = handle.release_interface(number); // 닫는 길 — 실패해도 handle을 버리면 풀린다
    Ok(match code? {
        PTP_OK => "closed".into(),
        PTP_SESSION_NOT_OPEN => "no session".into(),
        other => format!("response {other:#06x}"),
    })
}

fn find_sony() -> rusb::Result<Option<Device<GlobalContext>>> {
    for dev in rusb::devices()?.iter() {
        if dev.device_descriptor()?.vendor_id() == SONY_VENDOR_ID {
            return Ok(Some(dev));
        }
    }
    Ok(None)
}

/// 결과를 말로 돌려준다. 실패해도 던지지 않는다 — 연결은 어차피 데몬이 시도하고, 실패는 거기서 보인다.
pub fn close_stale_session() -> String {
    close_stale_session_with(find_sony)
}

pub fn close_stale_session_with<T: UsbContext>(find: impl FnOnce() -> rusb::Result<Option<Device<T>>>) -> String {
    // USB 권한·백엔드·장치 오류 전부. 데몬 기동을 막으면 안 된다
    match find().and_then(|dev| dev.map_or_else(|| Ok("no camera".into()), |dev| close(&dev))) {
        Ok(result) => result,
        Err(exc) => format!("failed: {exc:?}"),
    }
}

/// 버리면(drop) PTP 데몬 끄기가 멈춘다.
pub struct PtpStop {
    _stop: Sender<()>,
}

/// 맥에서 PTP 데몬을 주기적으로 끈다. 돌려준 것을 버리면 멈춘다. 맥이 아니면 아무것도 안 하고 None.
pub fn suppress_ptp_daemons(connected: impl Fn() -> bool + Send + 'static) -> Option<PtpStop> {
    let run = |cmd: &[&str]| {
        let _ = std::process::Command::new(cmd[0]).args(&cmd[1..]).output(); // 끌 것이 없으면 실패가 정상
    };
    suppress_ptp_daemons_with(run, connected)
}

pub fn suppress_ptp_daemons_with(
    run: impl Fn(&[&str]) + Send + 'static,
    connected: impl Fn() -> bool + Send + 'static,
) -> Option<PtpStop> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let (stop, stopped) = mpsc::channel();
    std::thread::spawn(move || {
        let interval = || if connected() { PTP_KILL_CONNECTED } else { PTP_KILL_INTERVAL };
        while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(interval()) {
            for name in PTP_DAEMONS {
                // -f 말고 -x: -f는 명령줄에 이름이 들어간 다른 프로세스까지 죽인다
                run(&["pkill", "-9", "-x", name]);
            }
        }
    });
    Some(PtpStop { _stop: stop })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 카메라가_없으면_아무것도_안_한다() {
        assert_eq!(close_stale_session_with(|| Ok(None::<Device<GlobalContext>>)), "no camera");
    }

    #[test]
    fn usb_오류가_나도_던지지_않는다() {
        let broken = || Err::<Option<Device<GlobalContext>>, _>(rusb::Error::Access);
        assert!(close_stale_session_with(broken).starts_with("failed"));
    }
}
