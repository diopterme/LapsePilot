//! 기동 — 데몬을 자식으로 띄우고, 소켓이 열리면 웹 서버를 시작한다 (계획 Phase 4-6).
//!
//!   lapsepilot --daemon-bin target/daemon/lapsepilotd
//!   lapsepilot wifi <명령>        (root 쪽 와이파이 명령 — deploy/wifi.sh가 부른다)
//!
//! Ctrl+C 한 번이면 웹 서버가 멈추고, 데몬에 끄는 신호를 보내 정리를 기다린 뒤 끝난다.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use lapsepilot_server::daemon_process::DaemonProcess;
use lapsepilot_server::ipc_control::ControlClient;
use lapsepilot_server::service::{Daemon, Host, Parts, Service, Tune};
use lapsepilot_server::wifi::{self, WifiRemote};
use lapsepilot_server::{CONTROL_PORT, WEB_PORT, default_daemon_bin, default_data_dir, project_root, web, web_dir};

#[derive(Parser)]
#[command(name = "lapsepilot")]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(long, default_value_os_t = default_daemon_bin())]
    daemon_bin: PathBuf,
    /// 이미 떠 있는 데몬에 붙는다
    #[arg(long)]
    no_daemon: bool,
    /// 데몬과 주고받는 번호 (127.0.0.1)
    #[arg(long, default_value_t = CONTROL_PORT)]
    control_port: u16,
    #[arg(long, default_value_os_t = std::env::temp_dir().join("lapsepilot-images"))]
    save_dir: PathBuf,
    /// 설정·촬영 기록
    #[arg(long, default_value_os_t = default_data_dir())]
    data_dir: PathBuf,
    /// 화면 파일 (index.html이 있는 폴더)
    #[arg(long, default_value_os_t = web_dir())]
    web_dir: PathBuf,
    #[arg(long, default_value = "0.0.0.0")]
    host: String,
    #[arg(long, default_value_t = WEB_PORT)]
    port: u16,
    /// 내 컴퓨터 — 화면의 [프로그램 끄기]로 끈다
    #[arg(long)]
    desktop: bool,
}

#[derive(Subcommand)]
enum Command {
    /// 와이파이 명령 (root). 입력은 stdin JSON, 출력은 stdout JSON 한 줄
    Wifi {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = Args::parse();
    if let Some(Command::Wifi { args }) = &args.command {
        let code = wifi::run_cli(args, std::io::stdin().lock(), std::io::stdout().lock());
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    match serve(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            log::error!("{text}");
            ExitCode::FAILURE
        }
    }
}

fn serve(args: Args) -> Result<(), String> {
    let daemon: Option<Box<dyn Daemon>> = if args.no_daemon {
        None
    } else {
        let mut daemon = DaemonProcess::new(&args.daemon_bin, args.control_port, &args.save_dir);
        if let Err(exc) = daemon.start() {
            daemon.stop();
            return Err(format!("데몬을 못 띄웠다: {exc}"));
        }
        Some(Box::new(daemon))
    };
    let client = Arc::new(ControlClient::new(args.control_port));
    let parts = Parts { client, daemon, machine: Arc::new(Host), tune: Tune::default(), desktop: args.desktop };
    let service = Service::new(&args.data_dir, &args.save_dir, parts);
    let address: SocketAddr =
        format!("{}:{}", args.host, args.port).parse().map_err(|exc| format!("주소가 틀렸다 {}: {exc}", args.host))?;
    let runtime = tokio::runtime::Runtime::new().map_err(|exc| format!("런타임을 못 만들었다: {exc}"))?;
    let quit = Arc::new(tokio::sync::Notify::new());
    let on_quit = quit.clone();
    // Ctrl+C와 같은 길로 멈춘다
    service.set_on_quit(Box::new(move || on_quit.notify_one()));
    service.start();
    let wifi = Arc::new(WifiRemote::new(project_root().join("deploy").join("wifi.sh")));
    let app = web::router(service.clone(), wifi, &args.web_dir);
    let served = runtime.block_on(async move {
        let listener =
            tokio::net::TcpListener::bind(address).await.map_err(|exc| format!("{address} 를 못 열었다: {exc}"))?;
        log::info!("화면: http://{address}/");
        let stop = async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminated() => {}
                _ = quit.notified() => {}
            }
        };
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(stop)
            .await
            .map_err(|exc| format!("웹 서버가 멈췄다: {exc}"))
    });
    log::info!("종료 중 — 데몬 정리 기다림");
    service.close();
    served
}

/// systemd·앱 끄기·`kill`은 SIGTERM을 보낸다 — Ctrl+C와 같은 길로 데몬까지 정리하고 끝낸다.
#[cfg(unix)]
async fn terminated() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(exc) => {
            log::warn!("SIGTERM을 못 받는다: {exc}");
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending::<()>().await;
}
