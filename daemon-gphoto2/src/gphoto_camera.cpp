#include "gphoto_camera.h"

#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <thread>

#include <nlohmann/json.hpp>

#include "exposure_codec.h"

namespace lapsepilot {

namespace {

using json = nlohmann::json;
using namespace std::chrono_literals;

// ponytail: 짧게 기다리며 돌린다. 셔터 명령은 이만큼 늦을 수 있다 — 더 줄이려면 libgphoto2 쪽 깨우기가 필요하다
constexpr int kEventPollMs = 30;
constexpr auto kYield = 2ms;                 // 놓은 잠금을 명령 스레드가 잡을 틈
constexpr auto kIdle = 100ms;
constexpr auto kReopenInterval = 1s;         // 케이블이 빠지면 1초마다 다시 붙어 본다 (gphoto2 실기: 1초 안에 붙음)
constexpr auto kTransferAllowance = 30s;     // 노출이 끝나고 사진이 올 때까지 넉넉히
constexpr int kImageNumberDigits = 5;
const char* const kShutterWidgets[] = {"shutterspeed", "shutterspeed2"};   // commands.cpp와 같은 목록

std::string dumpSafe(const json& j) {
    return j.dump(-1, ' ', false, json::error_handler_t::replace);
}

std::string resultText(int result) {
    return std::to_string(result) + " " + gp_result_as_string(result);
}

// 케이블이 빠지거나 카메라가 꺼진 것. 바쁨·시간 초과는 잠깐 기다리면 풀린다
bool isLost(int result) {
    return result < GP_OK && result != GP_ERROR_TIMEOUT && result != GP_ERROR_CAMERA_BUSY;
}

std::string widgetText(CameraWidget* widget) {
    CameraWidgetType type;
    gp_widget_get_type(widget, &type);
    switch (type) {
        case GP_WIDGET_TEXT:
        case GP_WIDGET_RADIO:
        case GP_WIDGET_MENU: {
            const char* value = nullptr;
            gp_widget_get_value(widget, &value);
            return value != nullptr ? value : "";
        }
        case GP_WIDGET_RANGE: {
            float value = 0;
            gp_widget_get_value(widget, &value);
            char buf[32];
            std::snprintf(buf, sizeof(buf), "%g", value);
            return buf;
        }
        case GP_WIDGET_TOGGLE:
        case GP_WIDGET_DATE: {
            int value = 0;
            gp_widget_get_value(widget, &value);
            return std::to_string(value);
        }
        default:
            return "";
    }
}

void collect(CameraWidget* widget, std::map<std::string, std::string>& out) {
    const int children = gp_widget_count_children(widget);
    if (children <= 0) {
        CameraWidgetType type;
        const char* name = nullptr;
        gp_widget_get_type(widget, &type);
        gp_widget_get_name(widget, &name);
        if (name != nullptr && type != GP_WIDGET_BUTTON && type != GP_WIDGET_WINDOW && type != GP_WIDGET_SECTION) {
            out[name] = widgetText(widget);
        }
        return;
    }
    for (int i = 0; i < children; ++i) {
        CameraWidget* child = nullptr;
        if (gp_widget_get_child(widget, i, &child) == GP_OK) {
            collect(child, out);
        }
    }
}

std::string upperExtension(const std::string& name) {
    std::string ext = std::filesystem::path(name).extension().string();
    std::transform(ext.begin(), ext.end(), ext.begin(), [](unsigned char c) { return std::toupper(c); });
    return ext.empty() ? ".JPG" : ext;
}

}  // namespace

const char* toString(ConnectionState state) {
    switch (state) {
        case ConnectionState::Disconnected: return "disconnected";
        case ConnectionState::Connected: return "connected";
        case ConnectionState::Reconnecting: return "reconnecting";
    }
    return "unknown";
}

GphotoCamera::GphotoCamera(std::string saveDir, std::string filePrefix)
    : saveDir_(std::move(saveDir)), filePrefix_(std::move(filePrefix)), context_(gp_context_new()) {}

GphotoCamera::~GphotoCamera() {
    disconnect();
    gp_context_unref(context_);
}

bool GphotoCamera::openLocked(std::string& error) {
    Camera* camera = nullptr;
    gp_camera_new(&camera);
    const int result = gp_camera_init(camera, context_);   // 처음 찾은 카메라 하나에 붙는다
    if (result < GP_OK) {
        gp_camera_unref(camera);
        error = "no_camera_found " + resultText(result);
        return false;
    }
    CameraAbilities abilities;
    gp_camera_get_abilities(camera, &abilities);
    camera_ = camera;
    modelName_ = abilities.model;
    state_ = ConnectionState::Connected;
    firstImagePending_ = true;
    capturedDue_.reset();
    exposingUntil_ = {};
    lastRead_.clear();
    return true;
}

void GphotoCamera::closeLocked() {
    if (camera_ == nullptr) {
        return;
    }
    gp_camera_exit(camera_, context_);
    gp_camera_unref(camera_);
    camera_ = nullptr;
}

bool GphotoCamera::connect(std::string& error) {
    std::string model;
    {
        std::lock_guard<std::mutex> lock(camMutex_);
        if (state_ == ConnectionState::Connected) {
            return true;
        }
        closeLocked();
        if (!openLocked(error)) {
            state_ = ConnectionState::Disconnected;
            return false;
        }
        model = modelName_;
    }
    emitEvent(dumpSafe(json{{"event", "connected"}, {"model", model}}));
    return true;
}

void GphotoCamera::disconnect() {
    std::lock_guard<std::mutex> lock(camMutex_);
    closeLocked();
    state_ = ConnectionState::Disconnected;
}

bool GphotoCamera::reconnect(std::string& error) {
    disconnect();
    return connect(error);
}

void GphotoCamera::requestShutdown() {
    shuttingDown_ = true;
}

ConnectionState GphotoCamera::state() const {
    std::lock_guard<std::mutex> lock(camMutex_);
    return state_;
}

std::string GphotoCamera::modelName() const {
    std::lock_guard<std::mutex> lock(camMutex_);
    return modelName_;
}

bool GphotoCamera::exposingLocked() const {
    return Clock::now() < exposingUntil_;
}

std::optional<WidgetValue> GphotoCamera::read(const std::string& widget, std::string& error) {
    std::lock_guard<std::mutex> lock(camMutex_);
    if (camera_ == nullptr || state_ != ConnectionState::Connected) {
        error = "not_connected";
        return std::nullopt;
    }
    // 노출 중에 설정을 읽으면 프로그램이 죽었다 (2026-10 gphoto2 실기) -> 마지막 값으로 답한다
    if (exposingLocked()) {
        const auto cached = lastRead_.find(widget);
        if (cached != lastRead_.end()) {
            return WidgetValue{cached->second, {}, true};
        }
        error = "busy_exposing";
        return std::nullopt;
    }
    CameraWidget* found = nullptr;
    const int result = gp_camera_get_single_config(camera_, widget.c_str(), &found, context_);
    if (result < GP_OK) {
        error = "widget_not_found " + widget + " " + resultText(result);
        return std::nullopt;
    }
    WidgetValue value;
    value.current = widgetText(found);
    int readOnly = 0;
    gp_widget_get_readonly(found, &readOnly);
    value.readOnly = readOnly != 0;
    const int count = gp_widget_count_choices(found);
    for (int i = 0; i < count; ++i) {
        const char* choice = nullptr;
        if (gp_widget_get_choice(found, i, &choice) == GP_OK && choice != nullptr) {
            value.choices.emplace_back(choice);
        }
    }
    gp_widget_free(found);
    lastRead_[widget] = value.current;
    return value;
}

bool GphotoCamera::write(const std::string& widget, const std::string& value, std::string& error) {
    std::lock_guard<std::mutex> lock(camMutex_);
    if (camera_ == nullptr || state_ != ConnectionState::Connected) {
        error = "not_connected";
        return false;
    }
    if (exposingLocked()) {   // 설정을 읽는 것부터 노출 중에 죽었다 — read()와 같은 까닭
        error = "busy_exposing";
        return false;
    }
    CameraWidget* found = nullptr;
    int result = gp_camera_get_single_config(camera_, widget.c_str(), &found, context_);
    if (result < GP_OK) {
        error = "widget_not_found " + widget + " " + resultText(result);
        return false;
    }
    result = gp_widget_set_value(found, value.c_str());
    if (result >= GP_OK) {
        result = gp_camera_set_single_config(camera_, widget.c_str(), found, context_);
    }
    gp_widget_free(found);
    if (result < GP_OK) {
        error = "set_failed " + resultText(result);
        return false;
    }
    lastRead_[widget] = value;
    return true;
}

std::map<std::string, std::string> GphotoCamera::readAll(std::string& error) {
    std::lock_guard<std::mutex> lock(camMutex_);
    if (camera_ == nullptr || state_ != ConnectionState::Connected) {
        error = "not_connected";
        return {};
    }
    if (exposingLocked()) {
        error = "busy_exposing";
        return {};
    }
    CameraWidget* root = nullptr;
    const int result = gp_camera_get_config(camera_, &root, context_);
    if (result < GP_OK) {
        error = "get_config_failed " + resultText(result);
        return {};
    }
    std::map<std::string, std::string> out;
    collect(root, out);
    gp_widget_free(root);
    return out;
}

bool GphotoCamera::capture(std::string& error) {
    std::lock_guard<std::mutex> lock(camMutex_);
    if (camera_ == nullptr || state_ != ConnectionState::Connected) {
        error = "not_connected";
        return false;
    }
    // "찍혔다" 신호가 없다 -> 누른 시각 + 실제 노출을 찍힌 시각으로 쓴다. 셔터값은 마지막에 읽거나 보낸 것
    std::optional<uint64_t> raw;
    for (const char* widget : kShutterWidgets) {
        const auto shutter = lastRead_.find(widget);
        if (shutter != lastRead_.end()) {
            raw = gp::encode("shutter_speed", shutter->second);
            break;
        }
    }
    const double exposureSeconds = raw ? gp::shutterSecondsTrue(*raw) : 0.0;
    const auto pressed = Clock::now();
    const int result = gp_camera_trigger_capture(camera_, context_);
    if (result < GP_OK) {
        error = "trigger_failed " + resultText(result);
        return false;
    }
    const auto due = pressed + std::chrono::duration_cast<Clock::duration>(std::chrono::duration<double>(exposureSeconds));
    capturedDue_ = due;
    exposingUntil_ = due + kTransferAllowance;
    return true;
}

void GphotoCamera::runEvents() {
    while (!shuttingDown_) {
        ConnectionState current;
        {
            std::lock_guard<std::mutex> lock(camMutex_);
            current = state_;
        }
        if (current == ConnectionState::Reconnecting) {
            tryReopen();
            std::this_thread::sleep_for(kIdle);
            continue;
        }
        if (current != ConnectionState::Connected) {
            std::this_thread::sleep_for(kIdle);
            continue;
        }
        emitCapturedIfDue();
        pollOnce();
        std::this_thread::sleep_for(kYield);
    }
}

void GphotoCamera::pollOnce() {
    CameraEventType type = GP_EVENT_TIMEOUT;
    void* data = nullptr;
    int result;
    Camera* polled;
    {
        std::lock_guard<std::mutex> lock(camMutex_);
        if (camera_ == nullptr) {
            return;
        }
        polled = camera_;
        result = gp_camera_wait_for_event(camera_, kEventPollMs, &type, &data, context_);
        if (result >= GP_OK && type == GP_EVENT_FILE_ADDED && data != nullptr) {
            saveImage(*static_cast<CameraFilePath*>(data));
        }
    }
    std::free(data);   // 사건마다 libgphoto2가 malloc한 것을 넘겨준다 (없으면 nullptr)
    if (isLost(result)) {
        onLost(result, polled);
    }
}

void GphotoCamera::saveImage(const CameraFilePath& from) {
    // camMutex_를 쥔 채로 불린다
    CameraFile* file = nullptr;
    gp_file_new(&file);
    int result = gp_camera_file_get(camera_, from.folder, from.name, GP_FILE_TYPE_NORMAL, file, context_);
    std::string path;
    if (result >= GP_OK) {
        path = nextImagePath(from.name);
        result = gp_file_save(file, path.c_str());
    }
    gp_file_unref(file);
    exposingUntil_ = {};   // 받든 못 받든 이 사진은 끝났다 — 읽기를 다시 연다
    if (result < GP_OK) {
        emitEvent(dumpSafe(json{{"event", "camera_error"}, {"code", "download_failed " + resultText(result)}}));
        return;
    }
    // ponytail: 카메라 쪽 사본은 안 지운다. 소니는 받으면 사라진다. 캐논 등 메모리에 쌓이는 기종은 gp_camera_file_delete가 필요하다
    const bool first = firstImagePending_;
    firstImagePending_ = false;
    if (capturedDue_) {
        // 노출 계산이 틀려 사진이 먼저 왔다 — 찍힌 것은 확실하니 지금 알린다
        capturedDue_.reset();
        emitEvent(dumpSafe(json{{"event", "captured"}}));
    }
    emitEvent(dumpSafe(json{{"event", "new_image"}, {"path", path}, {"first_after_connect", first}}));
}

std::string GphotoCamera::nextImagePath(const std::string& cameraName) {
    // 소니는 사진마다 이름이 capt0000.jpg로 같다 -> 소니판처럼 접두어 + 일련번호로 저장한다
    const std::string ext = upperExtension(cameraName);
    while (true) {
        ++imageNumber_;
        char number[16];
        std::snprintf(number, sizeof(number), "%0*u", kImageNumberDigits, imageNumber_);
        const auto path = std::filesystem::path(saveDir_) / (filePrefix_ + number + ext);
        std::error_code ec;
        if (!std::filesystem::exists(path, ec)) {
            return path.string();
        }
    }
}

void GphotoCamera::emitCapturedIfDue() {
    {
        std::lock_guard<std::mutex> lock(camMutex_);
        if (!capturedDue_ || Clock::now() < *capturedDue_) {
            return;
        }
        capturedDue_.reset();
    }
    emitEvent(dumpSafe(json{{"event", "captured"}}));
}

void GphotoCamera::onLost(int result, Camera* lost) {
    {
        std::lock_guard<std::mutex> lock(camMutex_);
        // 잠금을 놓은 사이 reconnect 명령이 새로 붙였으면 그 연결은 멀쩡하다
        if (state_ != ConnectionState::Connected || camera_ != lost) {
            return;
        }
        closeLocked();
        state_ = ConnectionState::Reconnecting;
        nextReopen_ = Clock::now() + kReopenInterval;
    }
    std::fprintf(stderr, "[lapsepilotd-gp] camera lost: %s\n", resultText(result).c_str());
    emitEvent(dumpSafe(json{{"event", "reconnecting"}}));
}

void GphotoCamera::tryReopen() {
    {
        std::lock_guard<std::mutex> lock(camMutex_);
        if (state_ != ConnectionState::Reconnecting || Clock::now() < nextReopen_) {
            return;
        }
        std::string error;
        if (!openLocked(error)) {
            nextReopen_ = Clock::now() + kReopenInterval;
            return;
        }
    }
    emitEvent(dumpSafe(json{{"event", "reconnected"}}));
}

void GphotoCamera::setEventSink(EventSink sink) {
    std::lock_guard<std::mutex> lock(sinkMutex_);
    eventSink_ = std::move(sink);
}

void GphotoCamera::emitEvent(const std::string& jsonLine) {
    std::lock_guard<std::mutex> lock(sinkMutex_);
    if (eventSink_) {
        eventSink_(jsonLine);
    }
}

}  // namespace lapsepilot
