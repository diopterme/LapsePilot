#include "control_server.h"

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>
#endif

#include <cerrno>
#include <cstdio>
#include <cstring>

namespace lapsepilot {

namespace {

constexpr size_t kReadChunk = 4096;
// 받을 사람(서비스)이 멈추면 사건이 끝없이 쌓인다 — 무인으로 밤새 도는 기계라 언젠가 온다
constexpr size_t kMaxEvents = 1000;
constexpr size_t kMaxLineLength = 1 << 20;  // 비정상 클라이언트 방어
// Linux에서는 소켓을 닫아도 막힌 accept/read가 안 깨어난다 -> 짧게 poll 하면서 종료 플래그를 본다
constexpr int kPollTimeoutMs = 200;
// 서비스가 멈춰 안 읽으면 write가 영영 안 돌아오고, 쓰기 잠금을 쥔 채라 답도 사건도 다 막힌다
constexpr int kSendTimeoutS = 5;

#ifdef _WIN32
int pollOne(pollfd* pfd) { return ::WSAPoll(pfd, 1, kPollTimeoutMs); }
bool interrupted() { return false; }
bool acceptRetryable() { return false; }
std::string lastError() { return "winsock error " + std::to_string(::WSAGetLastError()); }
void closeSocket(SocketHandle fd) { ::closesocket(fd); }
void shutdownBoth(SocketHandle fd) { ::shutdown(fd, SD_BOTH); }
void setSendTimeout(SocketHandle fd) {
    const DWORD ms = kSendTimeoutS * 1000;
    ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, reinterpret_cast<const char*>(&ms), sizeof(ms));
}
// 윈도우의 SO_REUSEADDR는 남이 같은 번호를 가로채게 둔다 — 반대로 혼자 쓰겠다고 건다
void setBindOption(SocketHandle fd) {
    const BOOL on = TRUE;
    ::setsockopt(fd, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, reinterpret_cast<const char*>(&on), sizeof(on));
}
#else
int pollOne(pollfd* pfd) { return ::poll(pfd, 1, kPollTimeoutMs); }
bool interrupted() { return errno == EINTR; }
bool acceptRetryable() { return errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK; }
std::string lastError() { return std::strerror(errno); }
void closeSocket(SocketHandle fd) { ::close(fd); }
void shutdownBoth(SocketHandle fd) { ::shutdown(fd, SHUT_RDWR); }
void setSendTimeout(SocketHandle fd) {
    const timeval tv = {kSendTimeoutS, 0};
    ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
}
// 데몬을 다시 띄울 때 지난 연결이 TIME_WAIT로 남아 있어도 같은 번호에 바로 붙게
void setBindOption(SocketHandle fd) {
    const int on = 1;
    ::setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
}
#endif

#ifdef MSG_NOSIGNAL
constexpr int kSendFlags = MSG_NOSIGNAL;  // 리눅스: 끊긴 상대에 써도 SIGPIPE로 죽지 않게
#else
constexpr int kSendFlags = 0;             // 맥은 main에서 SIGPIPE를 무시한다, 윈도우는 SIGPIPE가 없다
#endif

bool waitReadable(SocketHandle fd, const std::atomic<bool>& running) {
    while (running) {
        pollfd pfd{};
        pfd.fd = fd;
        pfd.events = POLLIN;
        const int rc = pollOne(&pfd);
        if (rc > 0) {
            return true;
        }
        if (rc < 0 && !interrupted()) {
            return false;
        }
    }
    return false;
}

}  // namespace

ControlServer::ControlServer(int port, Handler handler) : port_(port), handler_(std::move(handler)) {}

ControlServer::~ControlServer() {
    stop();
}

bool ControlServer::start(std::string& error) {
#ifdef _WIN32
    WSADATA wsa;
    if (::WSAStartup(MAKEWORD(2, 2), &wsa) != 0) {
        error = "WSAStartup failed";
        return false;
    }
#endif
    const SocketHandle fd = ::socket(AF_INET, SOCK_STREAM, 0);
    if (fd == kInvalidSocket) {
        error = "socket: " + lastError();
        return false;
    }
    setBindOption(fd);
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(static_cast<uint16_t>(port_));
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);  // 같은 기계 안에서만 — 밖에서 카메라를 못 만지게
    if (::bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0 || ::listen(fd, 1) != 0) {
        error = "bind/listen 127.0.0.1:" + std::to_string(port_) + ": " + lastError();
        closeSocket(fd);
        return false;
    }
    listenFd_ = fd;
    running_ = true;
    acceptThread_ = std::thread(&ControlServer::acceptLoop, this);
    eventThread_ = std::thread(&ControlServer::eventLoop, this);
    return true;
}

void ControlServer::stop() {
    if (!running_.exchange(false)) {
        return;
    }
    const SocketHandle clientFd = clientFd_.load();
    if (clientFd != kInvalidSocket) {
        shutdownBoth(clientFd);  // 막힌 write를 깨운다. writeMutex_를 잡으면 안 된다
    }
    eventCv_.notify_all();
    if (acceptThread_.joinable()) {
        acceptThread_.join();
    }
    if (eventThread_.joinable()) {
        eventThread_.join();
    }
    const SocketHandle listenFd = listenFd_.exchange(kInvalidSocket);
    if (listenFd != kInvalidSocket) {
        closeSocket(listenFd);
    }
#ifdef _WIN32
    ::WSACleanup();
#endif
}

void ControlServer::pushEvent(const std::string& jsonLine) {
    {
        std::lock_guard<std::mutex> lock(eventMutex_);
        const bool wasFull = events_.size() >= kMaxEvents;
        while (events_.size() >= kMaxEvents) {
            events_.pop_front();
            ++dropped_;
        }
        // 다시 자리가 난 첫 순간에 한 번만 알린다 — 꽉 찬 동안은 세기만 한다
        if (!wasFull && dropped_ > 0) {
            events_.push_back(R"({"event":"events_dropped","count":)" + std::to_string(dropped_) + "}");
            dropped_ = 0;
        }
        events_.push_back(jsonLine);
    }
    eventCv_.notify_one();
}

void ControlServer::acceptLoop() {
    while (running_ && waitReadable(listenFd_.load(), running_)) {
        const SocketHandle fd = ::accept(listenFd_.load(), nullptr, nullptr);
        if (fd == kInvalidSocket) {
            if (acceptRetryable()) {
                continue;
            }
            std::fprintf(stderr, "[control] accept: %s\n", lastError().c_str());
            return;
        }
        {
            // 연결 전에 쌓인 사건은 받을 사람이 없던 것이다 (계획 5장: 버린다)
            std::lock_guard<std::mutex> lock(eventMutex_);
            events_.clear();
            dropped_ = 0;
        }
        setSendTimeout(fd);
        clientFd_ = fd;
        serveClient(fd);
        clientFd_ = kInvalidSocket;
        std::lock_guard<std::mutex> lock(writeMutex_);  // 사건 스레드가 닫힌 fd에 쓰지 않게
        closeSocket(fd);
    }
}

void ControlServer::serveClient(SocketHandle clientFd) {
    std::string pending;
    char buf[kReadChunk];
    while (running_ && waitReadable(clientFd, running_)) {
        const auto n = ::recv(clientFd, buf, sizeof(buf), 0);
        if (n < 0 && interrupted()) {
            continue;
        }
        if (n <= 0) {
            return;
        }
        pending.append(buf, static_cast<size_t>(n));
        if (pending.size() > kMaxLineLength) {
            std::fprintf(stderr, "[control] line too long, dropping client\n");
            return;
        }
        size_t newline;
        while ((newline = pending.find('\n')) != std::string::npos) {
            const std::string line = pending.substr(0, newline);
            pending.erase(0, newline + 1);
            if (line.empty()) {
                continue;
            }
            const std::string response = handler_(line);
            std::lock_guard<std::mutex> lock(writeMutex_);
            if (!writeLine(clientFd, response)) {
                return;
            }
        }
    }
}

void ControlServer::eventLoop() {
    while (running_) {
        std::string event;
        {
            std::unique_lock<std::mutex> lock(eventMutex_);
            eventCv_.wait(lock, [this] { return !events_.empty() || !running_; });
            if (!running_) {
                return;
            }
            event = std::move(events_.front());
            events_.pop_front();
        }
        std::lock_guard<std::mutex> lock(writeMutex_);
        const SocketHandle fd = clientFd_.load();
        if (fd != kInvalidSocket && !writeLine(fd, event)) {
            // 반쯤 쓴 줄 뒤로는 틀이 깨진다 — 끊어서 서비스가 다시 붙게 한다 (닫기는 acceptLoop가 한다)
            shutdownBoth(fd);
        }
    }
}

bool ControlServer::writeLine(SocketHandle fd, const std::string& line) {
    const std::string framed = line + "\n";
    size_t sent = 0;
    while (sent < framed.size()) {
        const auto n = ::send(fd, framed.data() + sent, static_cast<int>(framed.size() - sent), kSendFlags);
        if (n < 0 && interrupted()) {
            continue;
        }
        if (n <= 0) {
            return false;
        }
        sent += static_cast<size_t>(n);
    }
    return true;
}

}  // namespace lapsepilot
