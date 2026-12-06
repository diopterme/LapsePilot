// lapsepilotd-gp — gphoto2 카메라 데몬. 소니 SDK판(daemon/)과 인자·명령·사건이 같아 서버가 구별하지 않는다
#include <atomic>
#include <chrono>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <string>
#include <system_error>
#include <thread>

#include "commands.h"
#include "control_server.h"
#include "gphoto_camera.h"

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
            std::fprintf(stderr, "usage: lapsepilotd-gp [--port N] [--save-dir PATH] [--no-connect]\n");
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
        std::fprintf(stderr, "[lapsepilotd-gp] cannot create %s: %s\n", opts.saveDir.c_str(), ec.message().c_str());
        return 1;
    }

    std::signal(SIGINT, onSignal);
    std::signal(SIGTERM, onSignal);
    std::signal(SIGPIPE, SIG_IGN);  // 클라이언트가 끊겨도 write가 EPIPE만 돌려주게

    lapsepilot::GphotoCamera camera(opts.saveDir, opts.filePrefix);
    lapsepilot::ControlServer server(opts.port, [&camera](const std::string& line) {
        return lapsepilot::handleCommand(camera, [] { g_shutdown = true; }, line);
    });
    camera.setEventSink([&server](const std::string& line) { server.pushEvent(line); });

    std::string error;
    if (!server.start(error)) {
        std::fprintf(stderr, "[lapsepilotd-gp] control port: %s\n", error.c_str());
        return 1;
    }
    std::fprintf(stderr, "[lapsepilotd-gp] listening on 127.0.0.1:%d\n", opts.port);

    std::thread events([&camera] { camera.runEvents(); });

    if (opts.autoConnect) {
        // 실패해도 살아서 reconnect 명령을 기다린다 (서버 워치독이 다시 부른다)
        if (camera.connect(error)) {
            std::fprintf(stderr, "[lapsepilotd-gp] connected: %s\n", camera.modelName().c_str());
        } else {
            std::fprintf(stderr, "[lapsepilotd-gp] connect failed: %s\n", error.c_str());
        }
    }

    while (!g_shutdown) {
        std::this_thread::sleep_for(std::chrono::milliseconds(100));
    }
    std::fprintf(stderr, "[lapsepilotd-gp] shutting down\n");
    camera.requestShutdown();
    events.join();
    server.stop();
    camera.disconnect();   // gp_camera_exit — 세션을 닫아야 다음 실행이 바로 붙는다
    std::fprintf(stderr, "[lapsepilotd-gp] bye\n");
    return 0;
}
