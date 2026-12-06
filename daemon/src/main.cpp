// lapsepilotd — CrSDK 전담 카메라 데몬 (계획 3장)
// 어떤 종료 경로에서도 Disconnect -> ReleaseDevice -> Release 순서를 지킨다
#include <atomic>
#include <cstdlib>
#include <chrono>
#include <csignal>
#include <cstdio>
#include <filesystem>
#include <string>
#include <system_error>
#include <thread>

#include "camera_controller.h"
#include "command_handler.h"
#include "control_server.h"

namespace {

std::atomic<bool> g_shutdown{false};

void onSignal(int) {
    g_shutdown = true;  // 시그널 핸들러에서는 플래그만 세운다
}

struct Options {
    int port = 47810;
    std::string saveDir = (std::filesystem::temp_directory_path() / "lapsepilot-images").string();
    std::string filePrefix = "CAM";
    bool autoConnect = true;
};

bool parseArgs(int argc, char** argv, Options& opts) {
    for (int i = 1; i < argc; ++i) {
        const std::string arg = argv[i];
        const bool hasValue = i + 1 < argc;
        if (arg == "--port" && hasValue) {
            opts.port = std::atoi(argv[++i]);
        } else if (arg == "--save-dir" && hasValue) {
            opts.saveDir = argv[++i];
        } else if (arg == "--no-connect") {
            opts.autoConnect = false;
        } else {
            std::fprintf(stderr,
                         "usage: lapsepilotd [--port N] [--save-dir PATH] [--no-connect]\n");
            return false;
        }
    }
    return true;
}

}  // namespace

int main(int argc, char** argv) {
    Options opts;
    if (!parseArgs(argc, argv, opts)) {
        return 2;
    }
    std::error_code ec;
    std::filesystem::create_directories(opts.saveDir, ec);
    if (ec) {
        std::fprintf(stderr, "[lapsepilotd] cannot create %s: %s\n", opts.saveDir.c_str(), ec.message().c_str());
        return 1;
    }

    std::signal(SIGINT, onSignal);
    std::signal(SIGTERM, onSignal);
#ifdef _WIN32
    std::signal(SIGBREAK, onSignal);  // 윈도우에서 서비스가 끄라고 보내는 신호 (Ctrl+Break)
#else
    std::signal(SIGPIPE, SIG_IGN);  // 클라이언트가 끊겨도 write가 EPIPE만 돌려주게
#endif

    lapsepilot::CameraController camera(opts.saveDir, opts.filePrefix);
    if (!camera.initSdk()) {
        std::fprintf(stderr, "[lapsepilotd] SDK Init failed\n");
        return 1;
    }

    lapsepilot::CommandHandler handler(camera, [] { g_shutdown = true; });
    lapsepilot::ControlServer server(opts.port, [&handler](const std::string& line) {
        return handler.handle(line);
    });
    camera.setEventSink([&server](const std::string& line) { server.pushEvent(line); });

    std::string error;
    if (!server.start(error)) {
        std::fprintf(stderr, "[lapsepilotd] control port: %s\n", error.c_str());
        camera.releaseSdk();
        return 1;
    }
    std::fprintf(stderr, "[lapsepilotd] listening on 127.0.0.1:%d\n", opts.port);

    // 종료 플래그를 카메라 쪽 대기(connect 최대 30초)로 전달한다
    std::thread watcher([&camera] {
        while (!g_shutdown) {
            std::this_thread::sleep_for(std::chrono::milliseconds(100));
        }
        camera.requestShutdown();
    });

    if (opts.autoConnect) {
        // 실패해도 살아서 reconnect 명령을 기다린다 (워치독 복구 경로)
        if (camera.connect(error)) {
            std::fprintf(stderr, "[lapsepilotd] connected: %s\n", camera.modelName().c_str());
        } else {
            std::fprintf(stderr, "[lapsepilotd] connect failed: %s\n", error.c_str());
        }
    }

    watcher.join();
    std::fprintf(stderr, "[lapsepilotd] shutting down\n");
    server.stop();
    if (!camera.disconnect(error)) {
        std::fprintf(stderr, "[lapsepilotd] disconnect: %s\n", error.c_str());
    }
    camera.releaseSdk();
    std::fprintf(stderr, "[lapsepilotd] bye\n");
    return 0;
}
