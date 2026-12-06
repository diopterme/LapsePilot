#include "camera_controller.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <thread>

#include <nlohmann/json.hpp>

#include "native_text.h"
#include "property_codec.h"

namespace lapsepilot {

namespace {

using json = nlohmann::json;
using namespace std::chrono;
using namespace std::chrono_literals;

constexpr auto kConnectTimeout = 30s;       // 열거~연결 완료 (실측 ~12초)
constexpr auto kDisconnectTimeout = 10s;
constexpr auto kSetRetryWindow = milliseconds(CameraController::kDefaultSetWindowMs);
// ponytail: 거부(OnError)가 보낸 뒤 얼마 만에 오는지 아직 안 쟀다. 카메라 세션 ①에서 재고 고친다
constexpr auto kRejectWait = 300ms;
constexpr auto kRetryInterval = 100ms;
constexpr auto kReleaseHold = 150ms;        // SDK 샘플 권장 범위(35ms~1s) 안
constexpr auto kTimeZoneWait = 500ms;       // RequestTimeZoneSetting 뒤 카메라가 값을 올릴 때까지

using codec::hexCode;

std::string dumpSafe(const json& j) {
    // 파일 경로에 UTF-8 아닌 바이트가 섞여도 죽지 않게
    return j.dump(-1, ' ', false, json::error_handler_t::replace);
}

PropertySnapshot toSnapshot(SCRSDK::CrDeviceProperty& prop) {
    PropertySnapshot snap;
    snap.code = prop.GetCode();
    snap.valueType = prop.GetValueType();
    snap.currentValue = prop.GetCurrentValue();
    snap.isSetEnabled = prop.IsSetEnableCurrentValue();
    snap.candidates = codec::parseValueList(snap.valueType, prop.GetValues(), prop.GetValueSize());
    return snap;
}

}  // namespace

const char* toString(ConnectionState state) {
    switch (state) {
        case ConnectionState::Disconnected: return "disconnected";
        case ConnectionState::Connecting: return "connecting";
        case ConnectionState::Connected: return "connected";
        case ConnectionState::Reconnecting: return "reconnecting";
    }
    return "unknown";
}

CameraController::CameraController(std::string saveDir, std::string filePrefix)
    : saveDir_(std::move(saveDir)), filePrefix_(std::move(filePrefix)) {}

bool CameraController::initSdk() {
    std::lock_guard<std::mutex> lock(mutex_);
    if (!sdkInitialized_) {
        sdkInitialized_ = SCRSDK::Init(0);
    }
    return sdkInitialized_;
}

void CameraController::releaseSdk() {
    std::lock_guard<std::mutex> lock(mutex_);
    if (sdkInitialized_) {
        SCRSDK::Release();
        sdkInitialized_ = false;
    }
}

bool CameraController::connect(std::string& error) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        if (!sdkInitialized_) {
            error = "sdk_not_initialized";
            return false;
        }
        if (state_ == ConnectionState::Connected) {
            return true;
        }
        if (state_ == ConnectionState::Connecting) {
            error = "connect_already_in_progress";  // 답이 오기 전 Connect 재호출은 세션을 꼬이게 한다
            return false;
        }
        state_ = ConnectionState::Connecting;
    }

    SCRSDK::ICrEnumCameraObjectInfo* enumInfo = nullptr;
    SCRSDK::CrError err = SCRSDK::EnumCameraObjects(&enumInfo);
    if (codec::failed(err) || enumInfo == nullptr || enumInfo->GetCount() == 0) {
        if (enumInfo != nullptr) {
            enumInfo->Release();
        }
        setState(ConnectionState::Disconnected);
        error = "no_camera_found " + hexCode(err);
        return false;
    }

    const SCRSDK::ICrCameraObjectInfo* info = enumInfo->GetCameraObjectInfo(0);
    SCRSDK::CrDeviceHandle handle = 0;
    {
        std::lock_guard<std::mutex> lock(mutex_);
        modelName_ = toUtf8(info->GetModel());
        firstImagePending_ = true;
    }
    err = SCRSDK::Connect(const_cast<SCRSDK::ICrCameraObjectInfo*>(info), this, &handle,
                          SCRSDK::CrSdkControlMode_Remote, SCRSDK::CrReconnecting_ON);
    enumInfo->Release();
    if (codec::failed(err)) {
        setState(ConnectionState::Disconnected);
        error = "connect_failed " + hexCode(err);
        return false;
    }
    SCRSDK::CrDeviceHandle failed = 0;
    {
        std::unique_lock<std::mutex> lock(mutex_);
        handle_ = handle;
        const bool done = cv_.wait_for(lock, kConnectTimeout, [this] {
            return shuttingDown_ || state_ != ConnectionState::Connecting;
        });
        if (shuttingDown_ || !done || state_ != ConnectionState::Connected) {
            error = shuttingDown_ ? "shutdown_requested" : "connect_timeout_or_error " + hexCode(lastSdkError_);
            state_ = ConnectionState::Disconnected;
            failed = handle_;  // 핸들을 놓지 않으면 Disconnect -> ReleaseDevice -> Release 순서가 깨진다
            handle_ = 0;
        }
    }
    if (failed != 0) {
        SCRSDK::ReleaseDevice(failed);
        return false;
    }

    NativeString saveDir = toNative(saveDir_);
    NativeString filePrefix = toNative(filePrefix_);
    err = SCRSDK::SetSaveInfo(handle, saveDir.data(), filePrefix.data(), SCRSDK::CrSETSAVEINFO_AUTO_NUMBER);
    if (codec::failed(err)) {
        // 저장 경로가 없으면 찍어도 사진이 안 온다 — "연결됨"으로 두면 화면만 멀쩡해 보인다
        error = "set_save_info_failed " + hexCode(err);
        std::string ignored;
        disconnect(ignored);
        return false;
    }
    applyPriorityKey();
    // OnConnected 때 알리면 서비스가 PC 우선을 걸기 전 상태를 읽는다 (2026-09-19 실기) -> 준비를 다 끝내고 알린다
    emitEvent(dumpSafe(json{{"event", "connected"}, {"model", modelName()}}));
    return true;
}

void CameraController::applyPriorityKey() {
    // 세션이 닫히면 풀린다 -> 연결마다 건다. 1(본체 우선)이면 USB 셔터·노출 변경이 안 먹는다
    const SetPropertyResult result =
        setProperty(SCRSDK::CrDeviceProperty_PriorityKeySettings, SCRSDK::CrPriorityKey_PCRemote, true);
    if (!result.verified) {
        const std::string detail = !result.error.empty() ? result.error : "not_verified " + result.sdkError;
        emitEvent(dumpSafe(json{{"event", "warning"}, {"reason", "priority_key_not_set"}, {"detail", detail}}));
    }
}

bool CameraController::disconnect(std::string& error) {
    SCRSDK::CrDeviceHandle handle = 0;
    {
        std::lock_guard<std::mutex> lock(mutex_);
        if (handle_ == 0) {
            return true;
        }
        handle = handle_;
    }
    const SCRSDK::CrError err = SCRSDK::Disconnect(handle);
    bool ok = !codec::failed(err);
    if (!ok) {
        error = "disconnect_failed " + hexCode(err);
    } else {
        // OnDisconnected 전에 ReleaseDevice 하면 안 된다
        std::unique_lock<std::mutex> lock(mutex_);
        ok = cv_.wait_for(lock, kDisconnectTimeout, [this] { return state_ == ConnectionState::Disconnected; });
        if (!ok) {
            error = "disconnect_timeout";
        }
    }
    // 실패해도 핸들은 반드시 놓는다. 안 그러면 Disconnect -> ReleaseDevice -> Release 순서가 깨진다
    SCRSDK::ReleaseDevice(handle);
    std::lock_guard<std::mutex> lock(mutex_);
    handle_ = 0;
    state_ = ConnectionState::Disconnected;
    return ok;
}

bool CameraController::reconnect(std::string& error) {
    std::string disconnectError;
    if (!disconnect(disconnectError)) {
        std::fprintf(stderr, "[lapsepilotd] reconnect: %s (continuing)\n", disconnectError.c_str());
    }
    return connect(error);
}

void CameraController::requestShutdown() {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        shuttingDown_ = true;
    }
    cv_.notify_all();
}

ConnectionState CameraController::state() const {
    std::lock_guard<std::mutex> lock(mutex_);
    return state_;
}

std::string CameraController::modelName() const {
    std::lock_guard<std::mutex> lock(mutex_);
    return modelName_;
}

std::vector<PropertySnapshot> CameraController::allProperties(std::string& error) {
    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, error)) {
        return {};
    }
    SCRSDK::CrDeviceProperty* props = nullptr;
    CrInt32 count = 0;
    const SCRSDK::CrError err = SCRSDK::GetDeviceProperties(handle, &props, &count);
    if (codec::failed(err)) {
        error = "get_all_properties_failed " + hexCode(err);
        return {};
    }
    std::vector<PropertySnapshot> result;
    result.reserve(static_cast<size_t>(count));
    for (CrInt32 i = 0; i < count; ++i) {
        result.push_back(toSnapshot(props[i]));
    }
    if (props != nullptr) {
        SCRSDK::ReleaseDeviceProperties(handle, props);
    }
    return result;
}

SCRSDK::CrError CameraController::sendProperty(SCRSDK::CrDeviceHandle handle, uint32_t code,
                                               uint64_t value) const {
    // 직접 만든 CrDeviceProperty도 대개는 먹지만, 기종에 따라 "장치에서 받지 않은 객체"라고 거부한다
    // (우리가 못 채우는 내부 상태 비트를 대조한다). 그래서 받은 것을 그대로 돌려보낸다
    CrInt32u codes[1] = {code};
    SCRSDK::CrDeviceProperty* props = nullptr;
    CrInt32 count = 0;
    SCRSDK::CrError err = SCRSDK::GetSelectDeviceProperties(handle, 1, codes, &props, &count);
    if (codec::failed(err)) {
        return err;
    }
    err = SCRSDK::CrError_Api_InvalidCalled;   // 목록에 그 속성이 없으면 여기로 남는다
    for (CrInt32 i = 0; i < count; ++i) {
        if (props[i].GetCode() == code) {
            props[i].SetCurrentValue(value);
            err = SCRSDK::SetDeviceProperty(handle, &props[i]);
            break;
        }
    }
    if (props != nullptr) {
        SCRSDK::ReleaseDeviceProperties(handle, props);
    }
    return err;
}

bool CameraController::connectedHandle(SCRSDK::CrDeviceHandle& handle, std::string& error) const {
    std::lock_guard<std::mutex> lock(mutex_);
    if (state_ != ConnectionState::Connected || handle_ == 0) {
        error = "not_connected";
        return false;
    }
    handle = handle_;
    return true;
}

std::vector<PropertySnapshot> CameraController::getProperties(const std::vector<uint32_t>& codes,
                                                              std::string& error) {
    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, error)) {
        return {};
    }
    std::vector<CrInt32u> codesU(codes.begin(), codes.end());
    SCRSDK::CrDeviceProperty* props = nullptr;
    CrInt32 count = 0;
    const SCRSDK::CrError err = SCRSDK::GetSelectDeviceProperties(
        handle, static_cast<CrInt32u>(codesU.size()), codesU.data(), &props, &count);
    if (codec::failed(err)) {
        error = "get_properties_failed " + hexCode(err);  // 연결 직후 0x8402(캐시 미준비)가 흔하다
        return {};
    }
    std::vector<PropertySnapshot> result;
    for (CrInt32 i = 0; i < count; ++i) {
        result.push_back(toSnapshot(props[i]));
    }
    if (props != nullptr) {
        SCRSDK::ReleaseDeviceProperties(handle, props);
    }
    return result;
}

std::optional<PropertySnapshot> CameraController::getProperty(uint32_t code, std::string& error) {
    const std::vector<PropertySnapshot> snaps = getProperties({code}, error);
    if (snaps.empty()) {
        if (error.empty()) {
            error = "property_not_supported " + hexCode(code);
        }
        return std::nullopt;
    }
    return snaps.front();
}

SetPropertyResult CameraController::setProperty(uint32_t code, uint64_t value, bool verify, int windowMs) {
    SetPropertyResult result;
    result.requested = value;
    const auto started = steady_clock::now();
    const auto deadline = started + milliseconds(std::clamp(windowMs, 0, kDefaultSetWindowMs));
    auto finish = [&]() -> SetPropertyResult {
        result.elapsedMs = static_cast<int>(duration_cast<milliseconds>(steady_clock::now() - started).count());
        return result;
    };

    // 현재 값·후보 목록 읽기. 캐시 미준비나 "설정 불가" 표시는 창 안에서 기다린다
    std::optional<PropertySnapshot> snap;
    std::string error;
    while (true) {
        error.clear();
        snap = getProperty(code, error);
        if (snap && snap->isSetEnabled) {
            break;
        }
        if (error == "not_connected" || steady_clock::now() + kRetryInterval >= deadline) {
            result.error = snap ? "property_not_writable " + hexCode(code) : error;
            return finish();
        }
        std::this_thread::sleep_for(kRetryInterval);
    }
    // Set은 목록에 없는 값을 조용히 무시한다 -> 미리 막는다
    if (!snap->candidates.empty() &&
        std::find(snap->candidates.begin(), snap->candidates.end(), value) == snap->candidates.end()) {
        result.error = "value_not_in_candidates";
        return finish();
    }
    if (snap->currentValue == value) {
        result.accepted = true;
        result.verified = true;
        result.actual = value;
        return finish();
    }

    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, result.error)) {
        return finish();
    }
    while (!result.accepted) {
        uint64_t generation;
        {
            std::lock_guard<std::mutex> lock(mutex_);
            generation = errorGeneration_;
        }
        const SCRSDK::CrError err = sendProperty(handle, code, value);
        ++result.tries;
        bool rejected = codec::failed(err);
        if (rejected) {
            result.sdkError = hexCode(err);
        } else {
            std::unique_lock<std::mutex> lock(mutex_);
            rejected = cv_.wait_for(lock, kRejectWait, [&] { return errorGeneration_ != generation; });
            if (rejected) {
                result.sdkError = hexCode(lastSdkError_);
            }
        }
        if (!rejected) {
            result.accepted = true;
            break;
        }
        if (steady_clock::now() + kRetryInterval >= deadline) {
            break;
        }
        std::this_thread::sleep_for(kRetryInterval);
    }

    if (verify && result.accepted) {
        // 되읽기: 점검 화면·연결 직후처럼 급하지 않은 곳에서만 쓴다 (계획 6장)
        const auto verifyDeadline = steady_clock::now() + kSetRetryWindow;
        result.actual = snap->currentValue;
        while (steady_clock::now() < verifyDeadline) {
            {
                std::unique_lock<std::mutex> lock(mutex_);
                const uint64_t generation = propertyGeneration_;
                cv_.wait_for(lock, kRetryInterval, [&] { return propertyGeneration_ != generation; });
            }
            error.clear();
            if (const auto after = getProperty(code, error)) {
                result.actual = after->currentValue;
                if (result.actual == value) {
                    result.verified = true;
                    break;
                }
            }
        }
    }
    return finish();
}

bool CameraController::capture(std::string& error) {
    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, error)) {
        return false;
    }
    SCRSDK::CrError err = SCRSDK::SendCommand(handle, SCRSDK::CrCommandId_Release, SCRSDK::CrCommandParam_Down);
    if (codec::failed(err)) {
        error = "release_down_failed " + hexCode(err);
        return false;
    }
    std::this_thread::sleep_for(kReleaseHold);
    // Down을 보냈으면 반드시 Up
    err = SCRSDK::SendCommand(handle, SCRSDK::CrCommandId_Release, SCRSDK::CrCommandParam_Up);
    if (codec::failed(err)) {
        error = "release_up_failed " + hexCode(err);
        return false;
    }
    return true;
}

std::optional<std::string> CameraController::cameraTime(std::string& error) {
    // GetTimeZoneSetting은 AreaTimeZoneSettingVersion이 있는 기종만 동작한다 (SDK 문서).
    // a7R4에는 그 속성이 없다 — 그런 기종은 사진 EXIF로 시각을 얻는다
    if (!getProperty(SCRSDK::CrDeviceProperty_AreaTimeZoneSettingVersion, error)) {
        return std::nullopt;
    }
    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, error)) {
        return std::nullopt;
    }
    SCRSDK::CrError err = SCRSDK::RequestTimeZoneSetting(handle);
    if (codec::failed(err)) {
        error = "request_timezone_failed " + hexCode(err);
        return std::nullopt;
    }
    std::this_thread::sleep_for(kTimeZoneWait);  // 카메라가 값을 올려 줄 때까지
    SCRSDK::CrTimeZoneSetting timezone;
    err = SCRSDK::GetTimeZoneSetting(handle, timezone);
    if (codec::failed(err)) {
        error = "get_timezone_failed " + hexCode(err);
        return std::nullopt;
    }
    const auto& setting = timezone.dateTimeSetting;
    if (setting.exists != SCRSDK::CrTimeZoneSettingExists_True) {
        error = "camera_time_missing";
        return std::nullopt;
    }
    return std::string(setting.dateTime, strnlen(setting.dateTime, sizeof(setting.dateTime)));
}

bool CameraController::setCameraTime(uint64_t epochSeconds, std::string& error) {
    // 쓰기 전용 속성이라 되읽을 수 없다. 결과는 OnWarning으로 따로 온다
    SCRSDK::CrDeviceHandle handle = 0;
    if (!connectedHandle(handle, error)) {
        return false;
    }
    SCRSDK::CrDeviceProperty prop;
    prop.SetCode(SCRSDK::CrDeviceProperty_DateTime_Settings);
    prop.SetValueType(SCRSDK::CrDataType_UInt64);
    prop.SetCurrentValue(epochSeconds);
    const SCRSDK::CrError err = SCRSDK::SetDeviceProperty(handle, &prop);
    if (codec::failed(err)) {
        error = "set_camera_time_failed " + hexCode(err);
        return false;
    }
    return true;
}

void CameraController::setEventSink(EventSink sink) {
    std::lock_guard<std::mutex> lock(sinkMutex_);
    eventSink_ = std::move(sink);
}

void CameraController::emitEvent(const std::string& jsonLine) {
    std::lock_guard<std::mutex> lock(sinkMutex_);
    if (eventSink_) {
        eventSink_(jsonLine);
    }
}

void CameraController::setState(ConnectionState next) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        state_ = next;
    }
    cv_.notify_all();
}

// --- IDeviceCallback (SDK 스레드. 넣기만 하고 바로 돌아온다) ---

void CameraController::OnConnected(SCRSDK::DeviceConnectionVersioin /*version*/) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        // connect()가 시간 초과로 핸들을 놓은 뒤에 늦게 오는 답 — 받으면 핸들 없는 "연결됨"이 된다
        if (handle_ == 0 && state_ != ConnectionState::Connecting) {
            return;
        }
        state_ = ConnectionState::Connected;
    }
    cv_.notify_all();
}

void CameraController::OnDisconnected(CrInt32u error) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        lastSdkError_ = error;
    }
    setState(ConnectionState::Disconnected);
    emitEvent(dumpSafe(json{{"event", "disconnected"}, {"sdk_error", hexCode(error)}}));
}

void CameraController::OnPropertyChangedCodes(CrInt32u /*num*/, CrInt32u* /*codes*/) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        ++propertyGeneration_;
    }
    cv_.notify_all();
}

void CameraController::OnCompleteDownload(CrChar* filename, CrInt32u type) {
    bool first;
    {
        std::lock_guard<std::mutex> lock(mutex_);
        first = firstImagePending_;
        firstImagePending_ = false;
    }
    // 사진 수신 완료 = 컷 신호. 연결 후 첫 사진은 표시해서 서비스가 램핑에 안 쓰게 한다
    emitEvent(dumpSafe(json{{"event", "new_image"},
                            {"path", toUtf8(filename)},
                            {"kind", type},
                            {"first_after_connect", first}}));
}

void CameraController::OnWarning(CrInt32u warning) {
    switch (warning) {
        case SCRSDK::CrNotify_Captured_Event:
            emitEvent(dumpSafe(json{{"event", "captured"}}));
            break;
        case SCRSDK::CrWarning_Connect_Reconnecting:
            setState(ConnectionState::Reconnecting);
            emitEvent(dumpSafe(json{{"event", "reconnecting"}}));
            break;
        case SCRSDK::CrWarning_Connect_Reconnected:
            setState(ConnectionState::Connected);
            {
                std::lock_guard<std::mutex> lock(mutex_);
                firstImagePending_ = true;
            }
            emitEvent(dumpSafe(json{{"event", "reconnected"}}));
            break;
        // 카메라 시계는 되읽을 수 없다 — 결과가 이 통보로만 온다
        case SCRSDK::CrWarning_DateTime_Setting_Result_OK:
            emitEvent(dumpSafe(json{{"event", "camera_time_set"}, {"ok", true}}));
            break;
        case SCRSDK::CrWarning_DateTime_Setting_Result_Invalid:
        case SCRSDK::CrWarning_DateTime_Setting_Result_Parameter_Error:
        case SCRSDK::CrWarning_DateTime_Setting_Result_Exclusion_Error:
        case SCRSDK::CrWarning_DateTime_Setting_Result_System_Error:
            emitEvent(dumpSafe(json{{"event", "camera_time_set"}, {"ok", false}, {"code", hexCode(warning)}}));
            break;
        case SCRSDK::CrWarning_File_StorageFull:
            emitEvent(dumpSafe(json{{"event", "storage_full"}}));
            break;
        default:
            break;
    }
}

void CameraController::OnError(CrInt32u error) {
    {
        std::lock_guard<std::mutex> lock(mutex_);
        lastSdkError_ = error;
        ++errorGeneration_;
        if (state_ == ConnectionState::Connecting) {
            state_ = ConnectionState::Disconnected;  // 연결 실패는 OnError로만 온다
        }
    }
    cv_.notify_all();
    emitEvent(dumpSafe(json{{"event", "camera_error"}, {"code", hexCode(error)}}));
}

}  // namespace lapsepilot
