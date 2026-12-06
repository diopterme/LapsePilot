// 제어 통로: 127.0.0.1 TCP + 한 줄에 JSON 하나 (계획 5장)
// 윈도우·맥·리눅스가 같은 방식으로 돈다. 클라이언트는 한 번에 하나. 번호는 인자로 받는다
#ifndef LAPSEPILOT_CONTROL_SERVER_H
#define LAPSEPILOT_CONTROL_SERVER_H

#include <atomic>
#include <condition_variable>
#include <deque>
#include <functional>
#include <mutex>
#include <string>
#include <thread>

#ifdef _WIN32
#include <winsock2.h>
#endif

namespace lapsepilot {

#ifdef _WIN32
using SocketHandle = SOCKET;
constexpr SocketHandle kInvalidSocket = INVALID_SOCKET;
#else
using SocketHandle = int;
constexpr SocketHandle kInvalidSocket = -1;
#endif

class ControlServer {
public:
    // 요청 한 줄 -> 응답 한 줄
    using Handler = std::function<std::string(const std::string& requestLine)>;

    ControlServer(int port, Handler handler);
    ~ControlServer();

    bool start(std::string& error);
    void stop();

    // 사건 한 줄을 큐에 넣고 바로 돌아온다 (SDK 콜백 스레드에서 불린다). 클라이언트가 없으면 버려진다
    void pushEvent(const std::string& jsonLine);

private:
    void acceptLoop();
    void eventLoop();
    void serveClient(SocketHandle clientFd);
    static bool writeLine(SocketHandle fd, const std::string& line);

    const int port_;
    const Handler handler_;

    std::atomic<bool> running_{false};
    std::atomic<SocketHandle> listenFd_{kInvalidSocket};
    // stop()이 막힌 write를 깨우려면 락 없이 읽어야 한다
    std::atomic<SocketHandle> clientFd_{kInvalidSocket};
    std::mutex writeMutex_;

    std::mutex eventMutex_;
    std::condition_variable eventCv_;
    std::deque<std::string> events_;
    size_t dropped_ = 0;            // 대기줄이 꽉 차서 버린 사건 수

    std::thread acceptThread_;
    std::thread eventThread_;
};

}  // namespace lapsepilot

#endif  // LAPSEPILOT_CONTROL_SERVER_H
