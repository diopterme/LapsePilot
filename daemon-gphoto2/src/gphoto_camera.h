// libgphoto2를 부르는 유일한 곳 — 연결·설정·촬영·사진 받기·다시 붙기
// libgphoto2는 카메라 하나를 여러 스레드가 같이 부르면 안 된다 -> 모든 호출을 camMutex_ 하나로 줄 세운다
// 소니 SDK가 알아서 하던 것(사진 받기, "찍혔다" 신호, 케이블 다시 꽂기)을 여기서 직접 한다 (docs/gphoto2_촬영과정.html)
#ifndef LAPSEPILOT_GP_CAMERA_H
#define LAPSEPILOT_GP_CAMERA_H

#include <atomic>
#include <chrono>
#include <cstdint>
#include <functional>
#include <map>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include <gphoto2/gphoto2.h>

namespace lapsepilot {

enum class ConnectionState { Disconnected, Connected, Reconnecting };

const char* toString(ConnectionState state);

struct WidgetValue {
    std::string current;
    std::vector<std::string> choices;   // 고르는 칸이 아니면 비어 있다
    bool readOnly = false;
};

class GphotoCamera {
public:
    using EventSink = std::function<void(const std::string& jsonLine)>;

    GphotoCamera(std::string saveDir, std::string filePrefix);
    ~GphotoCamera();

    bool connect(std::string& error);
    void disconnect();
    bool reconnect(std::string& error);
    void requestShutdown();

    ConnectionState state() const;
    std::string modelName() const;

    // gphoto2 설정 이름(shutterspeed 등) 하나. 노출 중이면 마지막에 읽은 값을 준다
    std::optional<WidgetValue> read(const std::string& widget, std::string& error);
    bool write(const std::string& widget, const std::string& value, std::string& error);
    // 이 바디가 가진 설정 전부 (이름 -> 지금 값)
    std::map<std::string, std::string> readAll(std::string& error);

    // 셔터만 누른다. 사진은 runEvents가 받아 온다
    bool capture(std::string& error);

    // 사건 스레드 본체. requestShutdown까지 돈다
    void runEvents();

    void setEventSink(EventSink sink);

private:
    using Clock = std::chrono::steady_clock;

    bool openLocked(std::string& error);
    void closeLocked();
    bool exposingLocked() const;
    void pollOnce();
    void tryReopen();
    void onLost(int result, Camera* lost);
    void saveImage(const CameraFilePath& from);
    std::string nextImagePath(const std::string& cameraName);
    void emitCapturedIfDue();
    void emitEvent(const std::string& jsonLine);

    const std::string saveDir_;
    const std::string filePrefix_;
    std::atomic<bool> shuttingDown_{false};

    // 아래 전부 camMutex_가 지킨다
    mutable std::mutex camMutex_;
    GPContext* context_ = nullptr;
    Camera* camera_ = nullptr;
    ConnectionState state_ = ConnectionState::Disconnected;
    std::string modelName_;
    bool firstImagePending_ = true;      // 연결 후 첫 사진은 자주 씹힌다 -> 표시해서 보낸다
    std::map<std::string, std::string> lastRead_;   // 노출 중에 읽기를 대신한다
    std::optional<Clock::time_point> capturedDue_;  // 누른 시각 + 실제 노출
    Clock::time_point exposingUntil_{};
    Clock::time_point nextReopen_{};
    unsigned imageNumber_ = 0;

    std::mutex sinkMutex_;
    EventSink eventSink_;
};

}  // namespace lapsepilot

#endif  // LAPSEPILOT_GP_CAMERA_H
