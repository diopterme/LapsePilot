// CrSDK를 부르는 유일한 곳 — 연결·속성·촬영·콜백 (계획 Phase 2-3)
// 카메라 한 대를 든다. 전역 핸들 없음 — 여러 대가 필요해지면 인스턴스를 늘린다 (계획 11장)
// 콜백은 SDK 스레드에서 불린다. 사건은 sink에 넣기만 하고 바로 돌아온다
#ifndef LAPSEPILOT_CAMERA_CONTROLLER_H
#define LAPSEPILOT_CAMERA_CONTROLLER_H

#include <condition_variable>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include "CRSDK/CameraRemote_SDK.h"
#include "CRSDK/IDeviceCallback.h"

namespace lapsepilot {

enum class ConnectionState { Disconnected, Connecting, Connected, Reconnecting };

const char* toString(ConnectionState state);

struct PropertySnapshot {
    uint32_t code = 0;
    SCRSDK::CrDataType valueType = SCRSDK::CrDataType_Undefined;
    uint64_t currentValue = 0;
    bool isSetEnabled = false;
    std::vector<uint64_t> candidates;
};

struct SetPropertyResult {
    std::string error;          // 비어 있으면 요청 자체는 유효했다
    uint64_t requested = 0;
    bool accepted = false;      // 카메라가 거부하지 않았다
    int tries = 0;              // 실제로 보낸 횟수
    int elapsedMs = 0;
    std::string sdkError;       // 마지막으로 받은 거부 코드 (없으면 빈 값)
    bool verified = false;      // verify=true일 때만 의미 있다
    uint64_t actual = 0;        // verify=true일 때 되읽은 값
};

class CameraController : public SCRSDK::IDeviceCallback {
public:
    using EventSink = std::function<void(const std::string& jsonLine)>;

    CameraController(std::string saveDir, std::string filePrefix);

    // Init/Release는 같은 스레드(main)에서 짝을 맞춘다
    bool initSdk();
    void releaseSdk();

    bool connect(std::string& error);
    bool disconnect(std::string& error);
    bool reconnect(std::string& error);
    void requestShutdown();  // 진행 중인 connect 대기를 깨운다

    ConnectionState state() const;
    std::string modelName() const;

    std::vector<PropertySnapshot> getProperties(const std::vector<uint32_t>& codes, std::string& error);
    // 이 바디가 내놓는 속성 전부. 카메라를 바꿨을 때 무엇을 가졌는지 알아내는 유일한 길이다
    std::vector<PropertySnapshot> allProperties(std::string& error);
    std::optional<PropertySnapshot> getProperty(uint32_t code, std::string& error);

    // 거부되면 첫 전송부터 최대 3초까지 다시 보낸다 — 컷 직후 거부 구간이 1.8~3.0초로 흔들린다
    // (계획 5장, overhead_tool 실기). verify=true면 되읽어 확인한다
    static constexpr int kDefaultSetWindowMs = 3000;
    SetPropertyResult setProperty(uint32_t code, uint64_t value, bool verify, int windowMs = kDefaultSetWindowMs);

    // USB 셔터: Release Down -> 150ms -> Up
    bool capture(std::string& error);

    // 카메라 시계. 읽기는 AreaTimeZoneSettingVersion이 있는 기종만 된다 (a7R4는 없다 — SDK 문서)
    std::optional<std::string> cameraTime(std::string& error);
    bool setCameraTime(uint64_t epochSeconds, std::string& error);

    void setEventSink(EventSink sink);

    // IDeviceCallback
    void OnConnected(SCRSDK::DeviceConnectionVersioin version) override;
    void OnDisconnected(CrInt32u error) override;
    void OnPropertyChangedCodes(CrInt32u num, CrInt32u* codes) override;
    void OnCompleteDownload(CrChar* filename, CrInt32u type) override;
    void OnWarning(CrInt32u warning) override;
    void OnError(CrInt32u error) override;

private:
    bool connectedHandle(SCRSDK::CrDeviceHandle& handle, std::string& error) const;
    // 카메라에서 받은 원본 속성 객체에 값만 덮어써서 되돌려 보낸다 (직접 만든 객체는 기종에 따라 거부된다)
    SCRSDK::CrError sendProperty(SCRSDK::CrDeviceHandle handle, uint32_t code, uint64_t value) const;
    void emitEvent(const std::string& jsonLine);
    void setState(ConnectionState next);
    void applyPriorityKey();

    const std::string saveDir_;
    const std::string filePrefix_;

    mutable std::mutex mutex_;
    std::condition_variable cv_;
    ConnectionState state_ = ConnectionState::Disconnected;
    bool sdkInitialized_ = false;
    bool shuttingDown_ = false;
    SCRSDK::CrDeviceHandle handle_ = 0;
    std::string modelName_;
    uint32_t lastSdkError_ = 0;
    uint64_t errorGeneration_ = 0;       // OnError가 올 때마다 증가 — 거부 감지용
    uint64_t propertyGeneration_ = 0;    // OnPropertyChangedCodes마다 증가 — 되읽기 대기용
    bool firstImagePending_ = true;      // 연결 후 첫 사진은 자주 씹힌다 -> 표시해서 보낸다

    std::mutex sinkMutex_;
    EventSink eventSink_;
};

}  // namespace lapsepilot

#endif  // LAPSEPILOT_CAMERA_CONTROLLER_H
