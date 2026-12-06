#include "command_handler.h"

#include <map>
#include <utility>
#include <vector>

#include <nlohmann/json.hpp>

#include "CRSDK/CrDeviceProperty.h"
#include "property_codec.h"

namespace lapsepilot {

namespace {

using json = nlohmann::json;

// set_property로 바꿀 수 있는 속성
const std::map<std::string, uint32_t>& settableProperties() {
    static const std::map<std::string, uint32_t> kMap = {
        {"shutter_speed", SCRSDK::CrDeviceProperty_ShutterSpeed},
        {"f_number", SCRSDK::CrDeviceProperty_FNumber},
        {"iso", SCRSDK::CrDeviceProperty_IsoSensitivity},
        {"priority_key_settings", SCRSDK::CrDeviceProperty_PriorityKeySettings},
    };
    return kMap;
}

// get_status가 한 번에 읽는 점검 항목 (계획 8.1장)
const std::vector<std::pair<std::string, uint32_t>>& statusItems() {
    static const std::vector<std::pair<std::string, uint32_t>> kItems = {
        {"shutter_speed", SCRSDK::CrDeviceProperty_ShutterSpeed},
        {"f_number", SCRSDK::CrDeviceProperty_FNumber},
        {"iso", SCRSDK::CrDeviceProperty_IsoSensitivity},
        {"exposure_program_mode", SCRSDK::CrDeviceProperty_ExposureProgramMode},
        {"focus_mode", SCRSDK::CrDeviceProperty_FocusMode},
        {"drive_mode", SCRSDK::CrDeviceProperty_DriveMode},
        {"file_type", SCRSDK::CrDeviceProperty_FileType},
        {"still_image_store_destination", SCRSDK::CrDeviceProperty_StillImageStoreDestination},
        {"raw_j_pc_save_image", SCRSDK::CrDeviceProperty_RAW_J_PC_Save_Image},
        {"still_image_trans_size", SCRSDK::CrDeviceProperty_Still_Image_Trans_Size},
        {"priority_key_settings", SCRSDK::CrDeviceProperty_PriorityKeySettings},
        {"dro", SCRSDK::CrDeviceProperty_DRO},
        {"white_balance", SCRSDK::CrDeviceProperty_WhiteBalance},
        {"battery_remain", SCRSDK::CrDeviceProperty_BatteryRemain},
        {"media_slot1_status", SCRSDK::CrDeviceProperty_MediaSLOT1_Status},
        {"media_slot1_remaining_number", SCRSDK::CrDeviceProperty_MediaSLOT1_RemainingNumber},
        {"media_slot2_status", SCRSDK::CrDeviceProperty_MediaSLOT2_Status},
        {"media_slot2_remaining_number", SCRSDK::CrDeviceProperty_MediaSLOT2_RemainingNumber},
        {"long_exposure_nr", SCRSDK::CrDeviceProperty_LongExposureNR},
        {"steady_shot", SCRSDK::CrDeviceProperty_ImageStabilizationSteadyShot},
        {"auto_power_off_temperature", SCRSDK::CrDeviceProperty_AutoPowerOffTemperature},
        {"power_source", SCRSDK::CrDeviceProperty_PowerSource},
        {"overheating_state", SCRSDK::CrDeviceProperty_DeviceOverheatingState},
    };
    return kItems;
}

json ok(const json& request, json data = json::object()) {
    json res = {{"ok", true}, {"data", std::move(data)}};
    if (request.contains("id")) {
        res["id"] = request["id"];
    }
    return res;
}

json fail(const json& request, const std::string& message) {
    json res = {{"ok", false}, {"error", message}};
    if (request.is_object() && request.contains("id")) {
        res["id"] = request["id"];
    }
    return res;
}

json getStatus(CameraController& camera, const json& request) {
    json data = {{"connection", toString(camera.state())}, {"model", camera.modelName()},
                 {"properties", json::object()}};
    if (camera.state() != ConnectionState::Connected) {
        return ok(request, std::move(data));
    }
    std::vector<uint32_t> codes;
    for (const auto& item : statusItems()) {
        codes.push_back(item.second);
    }
    std::string error;
    const std::vector<PropertySnapshot> snaps = camera.getProperties(codes, error);
    if (!error.empty()) {
        return fail(request, error);
    }
    for (const auto& item : statusItems()) {
        json entry = nullptr;  // 카메라가 안 알려준 항목
        for (const auto& snap : snaps) {
            if (snap.code == item.second) {
                entry = codec::decodeValue(snap.code, snap.currentValue);
                break;
            }
        }
        data["properties"][item.first] = std::move(entry);
    }
    return ok(request, std::move(data));
}

json getCapabilities(CameraController& camera, const json& request) {
    json data = json::object();
    for (const char* name : {"shutter_speed", "f_number", "iso"}) {
        const uint32_t code = settableProperties().at(name);
        std::string error;
        const auto snap = camera.getProperty(code, error);
        if (!snap) {
            return fail(request, std::string(name) + ": " + error);
        }
        json values = json::array();
        for (const uint64_t raw : snap->candidates) {
            values.push_back(codec::decodeValue(code, raw));
        }
        data[name] = {{"current", codec::decodeValue(code, snap->currentValue)},
                      {"is_set_enabled", snap->isSetEnabled},
                      {"values", std::move(values)}};
    }
    return ok(request, std::move(data));
}

json setProperty(CameraController& camera, const json& request) {
    if (!request.contains("property") || !request["property"].is_string() ||
        !request.contains("value") || !request["value"].is_number_unsigned()) {
        return fail(request, "set_property requires string 'property' and unsigned 'value'");
    }
    const std::string name = request["property"].get<std::string>();
    const auto it = settableProperties().find(name);
    if (it == settableProperties().end()) {
        return fail(request, "unknown_property: " + name);
    }
    const bool verify = request.value("verify", false);  // 램핑 루프는 되읽지 않는다 (계획 6장)
    // 램핑은 다음 셔터까지 남은 시간만큼만 다시 보내게 한다 — 셔터가 먼저다 (계획 9장)
    const int windowMs = request.value("window_ms", CameraController::kDefaultSetWindowMs);
    const SetPropertyResult result =
        camera.setProperty(it->second, request["value"].get<uint64_t>(), verify, windowMs);
    if (!result.error.empty()) {
        return fail(request, result.error);
    }
    json data = {{"property", name},
                 {"requested", codec::decodeValue(it->second, result.requested)},
                 {"accepted", result.accepted},
                 {"tries", result.tries},
                 {"elapsed_ms", result.elapsedMs}};
    if (!result.sdkError.empty()) {
        data["sdk_error"] = result.sdkError;
    }
    if (verify) {
        data["actual"] = codec::decodeValue(it->second, result.actual);
        data["verified"] = result.verified;
    }
    return ok(request, std::move(data));
}

json dumpProperties(CameraController& camera, const json& request) {
    std::string error;
    const std::vector<PropertySnapshot> snaps = camera.allProperties(error);
    if (!error.empty()) {
        return fail(request, error);
    }
    json items = json::array();
    for (const auto& snap : snaps) {
        items.push_back({{"code", codec::hexCode(snap.code)},
                         {"value_type", snap.valueType},
                         {"set_enabled", snap.isSetEnabled},
                         {"current", snap.currentValue},
                         {"candidates", snap.candidates}});
    }
    // 점검 항목 이름으로도 한 번 더 — 파이썬이 16진수 코드를 다시 외우지 않게 한다
    json supported = json::array();
    for (const auto& item : statusItems()) {
        for (const auto& snap : snaps) {
            if (snap.code == item.second) {
                supported.push_back(item.first);
                break;
            }
        }
    }
    return ok(request, {{"model", camera.modelName()},
                        {"supported", std::move(supported)},
                        {"properties", std::move(items)}});
}

json getCameraTime(CameraController& camera, const json& request) {
    std::string error;
    const auto dateTime = camera.cameraTime(error);
    if (!dateTime) {
        // 지원 안 하는 기종(a7R4 등)은 오류가 아니다 — 서비스가 사진 EXIF로 넘어간다
        return ok(request, {{"supported", false}, {"detail", error}});
    }
    return ok(request, {{"supported", true}, {"date_time", *dateTime}});
}

json setCameraTime(CameraController& camera, const json& request) {
    if (!request.contains("epoch") || !request["epoch"].is_number()) {
        return fail(request, "set_camera_time requires number 'epoch'");
    }
    std::string error;
    const auto epoch = static_cast<uint64_t>(request["epoch"].get<double>());
    return camera.setCameraTime(epoch, error) ? ok(request) : fail(request, error);
}

}  // namespace

CommandHandler::CommandHandler(CameraController& camera, std::function<void()> onShutdown)
    : camera_(camera), onShutdown_(std::move(onShutdown)) {}

std::string CommandHandler::handle(const std::string& requestLine) {
    json request;
    try {
        request = json::parse(requestLine);
    } catch (const json::exception& e) {
        return fail(json(), std::string("invalid_json: ") + e.what()).dump();
    }
    if (!request.is_object()) {
        return fail(json(), "request_must_be_object").dump();
    }

    json response;
    try {
        const std::string cmd = request.value("cmd", "");
        std::string error;
        if (cmd == "get_status") {
            response = getStatus(camera_, request);
        } else if (cmd == "get_capabilities") {
            response = getCapabilities(camera_, request);
        } else if (cmd == "dump_properties") {
            response = dumpProperties(camera_, request);
        } else if (cmd == "set_property") {
            response = setProperty(camera_, request);
        } else if (cmd == "get_camera_time") {
            response = getCameraTime(camera_, request);
        } else if (cmd == "set_camera_time") {
            response = setCameraTime(camera_, request);
        } else if (cmd == "capture") {
            response = camera_.capture(error) ? ok(request) : fail(request, error);
        } else if (cmd == "reconnect") {
            response = camera_.reconnect(error) ? ok(request, {{"model", camera_.modelName()}})
                                                : fail(request, error);
        } else if (cmd == "shutdown") {
            response = ok(request);
            onShutdown_();
        } else {
            response = fail(request, "unknown_cmd: " + cmd);
        }
    } catch (const std::exception& e) {
        response = fail(request, std::string("internal_error: ") + e.what());
    }
    return response.dump(-1, ' ', false, json::error_handler_t::replace);
}

}  // namespace lapsepilot
